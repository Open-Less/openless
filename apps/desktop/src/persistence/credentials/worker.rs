//! Single-owner credential I/O worker with bounded queue, executor-agnostic
//! async completion, and pre-commit vs in-flight timeout classification.

use std::cell::Cell;
use std::cmp::Ordering as CmpOrdering;
use std::collections::BinaryHeap;
use std::sync::atomic::{AtomicU8, Ordering};
use std::sync::{mpsc, Arc, OnceLock};
#[cfg(windows)]
use std::time::Duration;
use std::time::Instant;

use anyhow::Result;
use futures_util::future::BoxFuture;
use openless_core::{BackendError, BackendErrorCode};
use parking_lot::{Condvar, Mutex};

use super::storage::VaultCommitFailure;

const QUEUE_CAPACITY: usize = 64;

const PHASE_PENDING: u8 = 0;
const PHASE_EXPIRED: u8 = 1;
const PHASE_COMMITTING: u8 = 2;
const PHASE_COMPLETED: u8 = 3;
const PHASE_COMMITTED: u8 = 4;

thread_local! {
    static IN_CREDENTIAL_WORKER: Cell<bool> = const { Cell::new(false) };
}

type Job = Box<dyn FnOnce() + Send>;

pub(super) struct WorkerRequest {
    deadline: Instant,
    phase: AtomicU8,
}

impl WorkerRequest {
    pub(super) fn new(deadline: Instant) -> Self {
        Self {
            deadline,
            phase: AtomicU8::new(PHASE_PENDING),
        }
    }

    pub(super) fn is_expired(&self) -> bool {
        self.phase.load(Ordering::Acquire) == PHASE_EXPIRED || Instant::now() >= self.deadline
    }

    #[cfg(windows)]
    pub(super) fn remaining(&self) -> Option<Duration> {
        if self.phase.load(Ordering::Acquire) == PHASE_EXPIRED {
            return None;
        }
        let now = Instant::now();
        (now < self.deadline).then(|| self.deadline.saturating_duration_since(now))
    }

    pub(super) fn was_expired(&self) -> bool {
        self.phase.load(Ordering::Acquire) == PHASE_EXPIRED
    }

    fn is_done(&self) -> bool {
        matches!(
            self.phase.load(Ordering::Acquire),
            PHASE_EXPIRED | PHASE_COMPLETED | PHASE_COMMITTED
        )
    }

    fn mark_completed(&self) {
        let _ = self.phase.compare_exchange(
            PHASE_PENDING,
            PHASE_COMPLETED,
            Ordering::AcqRel,
            Ordering::Acquire,
        );
        let _ = self.phase.compare_exchange(
            PHASE_COMMITTING,
            PHASE_COMMITTED,
            Ordering::AcqRel,
            Ordering::Acquire,
        );
    }

    /// Gate an irreversible native vault mutation. If the deadline has already
    /// elapsed before commit starts, refuses to touch the vault (`Unchanged`).
    /// If the caller times out while `work` is running, the caller receives
    /// `OutcomeUnknown` and `on_late_finish` runs after `work` returns.
    pub(super) fn commit<T>(
        &self,
        work: impl FnOnce() -> Result<T>,
        on_late_finish: impl FnOnce(),
    ) -> Result<T> {
        if Instant::now() >= self.deadline
            || self
                .phase
                .compare_exchange(
                    PHASE_PENDING,
                    PHASE_COMMITTING,
                    Ordering::AcqRel,
                    Ordering::Acquire,
                )
                .is_err()
        {
            return Err(VaultCommitFailure::Unchanged.into());
        }
        let result = work();
        if self
            .phase
            .compare_exchange(
                PHASE_COMMITTING,
                PHASE_COMMITTED,
                Ordering::AcqRel,
                Ordering::Acquire,
            )
            .is_err()
        {
            on_late_finish();
        }
        result
    }

    fn expire(&self) -> BackendError {
        let previous = self.phase.swap(PHASE_EXPIRED, Ordering::AcqRel);
        if matches!(previous, PHASE_COMMITTING | PHASE_COMMITTED) {
            BackendError::new(
                BackendErrorCode::OutcomeUnknown,
                "credential vault stopped responding during commit; verify saved credentials before retrying",
            )
        } else {
            timeout_unchanged_error()
        }
    }
}

pub(super) fn busy_error() -> BackendError {
    BackendError::new(
        BackendErrorCode::Busy,
        "credential vault is busy; try again shortly",
    )
    .retryable(true)
}

pub(super) fn timeout_unchanged_error() -> BackendError {
    BackendError::new(
        BackendErrorCode::Persistence,
        "credential vault timed out before changing saved credentials",
    )
    .retryable(true)
}

struct DeadlineEntry {
    deadline: Instant,
    seq: u64,
    request: Arc<WorkerRequest>,
    on_timeout: Box<dyn FnOnce(BackendError) + Send>,
}

impl PartialEq for DeadlineEntry {
    fn eq(&self, other: &Self) -> bool {
        self.deadline == other.deadline && self.seq == other.seq
    }
}

impl Eq for DeadlineEntry {}

impl PartialOrd for DeadlineEntry {
    fn partial_cmp(&self, other: &Self) -> Option<CmpOrdering> {
        Some(self.cmp(other))
    }
}

impl Ord for DeadlineEntry {
    fn cmp(&self, other: &Self) -> CmpOrdering {
        // Reverse order for min-heap behavior in BinaryHeap.
        other
            .deadline
            .cmp(&self.deadline)
            .then_with(|| other.seq.cmp(&self.seq))
    }
}

struct DeadlineWatchState {
    next_seq: u64,
    entries: BinaryHeap<DeadlineEntry>,
}

struct DeadlineWatch {
    state: Mutex<DeadlineWatchState>,
    wake: Condvar,
}

static DEADLINE_WATCH: OnceLock<Arc<DeadlineWatch>> = OnceLock::new();

fn deadline_watch() -> &'static Arc<DeadlineWatch> {
    DEADLINE_WATCH.get_or_init(|| {
        let watch = Arc::new(DeadlineWatch {
            state: Mutex::new(DeadlineWatchState {
                next_seq: 0,
                entries: BinaryHeap::new(),
            }),
            wake: Condvar::new(),
        });
        let worker_watch = Arc::clone(&watch);
        let _ = std::thread::Builder::new()
            .name("openless-credential-deadline".into())
            .spawn(move || run_deadline_watch(worker_watch));
        watch
    })
}

fn run_deadline_watch(watch: Arc<DeadlineWatch>) {
    let mut state = watch.state.lock();
    loop {
        while let Some(top) = state.entries.peek() {
            if top.request.is_done() {
                state.entries.pop();
                continue;
            }
            let now = Instant::now();
            if now >= top.deadline {
                let entry = state.entries.pop().expect("peeked entry");
                drop(state);
                if !entry.request.is_done() {
                    let error = entry.request.expire();
                    (entry.on_timeout)(error);
                }
                state = watch.state.lock();
            } else {
                let wait = top.deadline.saturating_duration_since(now);
                watch.wake.wait_for(&mut state, wait);
                break;
            }
        }
        if state.entries.is_empty() {
            watch.wake.wait(&mut state);
        }
    }
}

fn schedule_deadline(
    deadline: Instant,
    request: Arc<WorkerRequest>,
    on_timeout: impl FnOnce(BackendError) + Send + 'static,
) {
    let watch = deadline_watch();
    let mut state = watch.state.lock();
    let seq = state.next_seq;
    state.next_seq = state.next_seq.wrapping_add(1);
    let earlier = state
        .entries
        .peek()
        .is_none_or(|top| deadline < top.deadline);
    state.entries.push(DeadlineEntry {
        deadline,
        seq,
        request,
        on_timeout: Box::new(on_timeout),
    });
    if earlier {
        watch.wake.notify_one();
    }
}

pub(super) struct CredentialWorker {
    name: &'static str,
    sender: Mutex<Option<mpsc::SyncSender<Job>>>,
}

impl CredentialWorker {
    pub(super) const fn new(name: &'static str) -> Self {
        Self {
            name,
            sender: Mutex::new(None),
        }
    }

    fn submit(&self, mut job: Job) -> Result<()> {
        let mut guard = self.sender.lock();
        if let Some(sender) = guard.as_ref() {
            match sender.try_send(job) {
                Ok(()) => return Ok(()),
                Err(mpsc::TrySendError::Full(_)) => return Err(busy_error().into()),
                Err(mpsc::TrySendError::Disconnected(pending)) => job = pending,
            }
        }
        let (sender, receiver) = mpsc::sync_channel::<Job>(QUEUE_CAPACITY);
        std::thread::Builder::new()
            .name(self.name.into())
            .spawn(move || {
                IN_CREDENTIAL_WORKER.with(|flag| flag.set(true));
                for request in receiver {
                    request();
                }
                IN_CREDENTIAL_WORKER.with(|flag| flag.set(false));
            })
            .map_err(|_| anyhow::Error::new(timeout_unchanged_error()))?;
        sender
            .try_send(job)
            .map_err(|_| anyhow::Error::new(busy_error()))?;
        *guard = Some(sender);
        Ok(())
    }

    pub(super) fn run_sync<T: Send + 'static>(
        &self,
        deadline: Instant,
        operation: impl FnOnce(&WorkerRequest) -> Result<T> + Send + 'static,
    ) -> Result<T> {
        let request = Arc::new(WorkerRequest::new(deadline));
        if IN_CREDENTIAL_WORKER.with(Cell::get) {
            let outcome = operation(&request);
            request.mark_completed();
            return outcome;
        }
        if Instant::now() >= deadline {
            return Err(timeout_unchanged_error().into());
        }
        let pending = Arc::clone(&request);
        let (reply, receive) = mpsc::sync_channel(1);
        self.submit(Box::new(move || {
            if pending.is_expired() {
                return;
            }
            let outcome = operation(&pending);
            pending.mark_completed();
            let _ = reply.send(outcome);
        }))?;
        let remaining = deadline.saturating_duration_since(Instant::now());
        match receive.recv_timeout(remaining) {
            Ok(outcome) => outcome,
            Err(mpsc::RecvTimeoutError::Timeout) => Err(request.expire().into()),
            Err(mpsc::RecvTimeoutError::Disconnected) => Err(timeout_unchanged_error().into()),
        }
    }

    pub(super) fn run_async<T: Send + 'static>(
        &self,
        deadline: Instant,
        operation: impl FnOnce(&WorkerRequest) -> Result<T> + Send + 'static,
    ) -> BoxFuture<'static, Result<T>> {
        if Instant::now() >= deadline {
            return Box::pin(async { Err(timeout_unchanged_error().into()) });
        }
        let request = Arc::new(WorkerRequest::new(deadline));
        let (sender, receiver) = async_channel::bounded::<Result<T>>(1);
        let shared_sender = Arc::new(Mutex::new(Some(sender)));

        let worker_request = Arc::clone(&request);
        let worker_sender = Arc::clone(&shared_sender);
        let submitted = self.submit(Box::new(move || {
            let dropped_caller = worker_sender
                .lock()
                .as_ref()
                .is_none_or(async_channel::Sender::is_closed);
            if dropped_caller || worker_request.is_expired() {
                worker_request.mark_completed();
                worker_sender.lock().take();
                return;
            }
            let outcome = operation(&worker_request);
            worker_request.mark_completed();
            if let Some(tx) = worker_sender.lock().take() {
                let _ = tx.try_send(outcome);
            }
        }));
        if let Err(error) = submitted {
            request.mark_completed();
            shared_sender.lock().take();
            return Box::pin(async move { Err(error) });
        }

        let timeout_sender = Arc::clone(&shared_sender);
        schedule_deadline(deadline, Arc::clone(&request), move |error| {
            if let Some(tx) = timeout_sender.lock().take() {
                let _ = tx.try_send(Err(error.into()));
            }
        });

        Box::pin(async move {
            match receiver.recv().await {
                Ok(outcome) => outcome,
                Err(_) => Err(timeout_unchanged_error().into()),
            }
        })
    }
}

#[cfg(test)]
pub(super) fn submit_blocking_test_job(worker: &CredentialWorker, job: impl FnOnce() + Send + 'static) -> Result<()> {
    worker.submit(Box::new(job))
}
