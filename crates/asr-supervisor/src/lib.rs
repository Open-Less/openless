//! Supervises one local model worker per independently releasable engine.
//! The process handle is never locked across native work or pipe I/O.
mod process;
mod wire;
pub use wire::{serve, Progress, MAX_AUDIO as MAX_PCM_BYTES};

use parking_lot::Mutex;
use process::Process;
use serde::{de::DeserializeOwned, Serialize};
use std::{sync::Arc, time::Duration};
use tokio::time::{timeout_at, Instant};
use wire::Pipes;

const WORKER_FLAG: &str = "--openless-local-asr-worker";

/// Called by the composition root before single-instance checks and UI setup.
pub fn requested_worker() -> Option<String> {
    let mut args = std::env::args_os().skip(1);
    if args.next()?.as_os_str() != WORKER_FLAG {
        return None;
    }
    Some(
        args.next()
            .and_then(|arg| arg.into_string().ok())
            .unwrap_or_default(),
    )
}

#[cfg(unix)]
fn watch_parent() -> bool {
    let Some(parent) = std::env::args()
        .nth(3)
        .and_then(|s| s.parse::<libc::pid_t>().ok())
    else {
        return false;
    };
    // SAFETY: getppid has no preconditions. A separate thread also handles
    // orphaned workers that are stuck in a blocking native decode.
    let attached = move || parent > 1 && unsafe { libc::getppid() } == parent;
    attached()
        && std::thread::Builder::new()
            .name("asr-parent".into())
            .spawn(move || loop {
                std::thread::sleep(Duration::from_secs(1));
                if !attached() {
                    // SAFETY: exit only this orphan. Native destructors can also hang.
                    unsafe { libc::_exit(1) }
                }
            })
            .is_ok()
}

#[derive(Debug, thiserror::Error)]
pub enum WorkerError {
    #[error("local inference timed out")]
    Timeout,
    #[error("local inference was cancelled")]
    Stopped,
    #[error("local inference worker unavailable: {0}")]
    Unavailable(#[from] std::io::Error),
    #[error("invalid local inference worker reply")]
    Protocol,
    #[error("invalid local inference request")]
    InvalidRequest,
    #[error("{0}")]
    Failed(String),
}

impl WorkerError {
    pub fn is_process_failure(&self) -> bool {
        matches!(self, Self::Timeout | Self::Unavailable(_) | Self::Protocol)
    }
}

#[derive(Default)]
struct Slot {
    epoch: u64,
    id: u64,
    process: Option<Process>,
    idle: Option<Pipes>,
    expiry: Option<tokio::task::AbortHandle>,
}

impl Slot {
    // Internal retirement invalidates the transport only. Queued requests
    // still belong to this engine unless its owner explicitly called stop().
    fn retire(&mut self) {
        if let Some(timer) = self.expiry.take() {
            timer.abort();
        }
        self.process = None;
        self.idle = None;
    }
}

struct Inner {
    backend: &'static str,
    program: Option<std::path::PathBuf>,
    slot: Mutex<Slot>,
    lane: tokio::sync::Mutex<()>,
}

#[derive(Clone)]
pub struct LocalAsrSupervisor(Arc<Inner>);

/// A cancelled future may leave a partially written frame or unread reply.
/// Never return that pair of pipes to another caller.
struct Request<'a> {
    supervisor: &'a LocalAsrSupervisor,
    epoch: u64,
    pipes: Option<Pipes>,
}

impl Drop for Request<'_> {
    fn drop(&mut self) {
        if self.pipes.is_some() {
            let mut slot = self.supervisor.0.slot.lock();
            if slot.epoch == self.epoch {
                slot.retire();
            }
        }
    }
}

impl LocalAsrSupervisor {
    pub fn new(backend: &'static str) -> Self {
        Self::with_program(backend, None)
    }

    /// Native engine tests run inside libtest, which does not dispatch
    /// worker arguments. Exercise the actual sibling desktop executable.
    #[cfg(feature = "host-tests")]
    pub fn for_desktop_test(backend: &'static str) -> Self {
        let test = std::env::current_exe().expect("test executable");
        let root = test
            .parent()
            .and_then(|dir| dir.parent())
            .expect("Cargo test directory");
        Self::with_program(
            backend,
            Some(root.join(format!("openless{}", std::env::consts::EXE_SUFFIX))),
        )
    }

    fn with_program(backend: &'static str, program: Option<std::path::PathBuf>) -> Self {
        Self(Arc::new(Inner {
            backend,
            program,
            slot: Mutex::default(),
            lane: tokio::sync::Mutex::new(()),
        }))
    }

    pub fn stop(&self) {
        let mut slot = self.0.slot.lock();
        slot.epoch = slot.epoch.wrapping_add(1);
        slot.retire();
    }

    pub fn is_running(&self) -> bool {
        self.0
            .slot
            .lock()
            .process
            .as_mut()
            .is_some_and(Process::running)
    }

    /// Arm only an idle worker. A new request invalidates its timer under
    /// the same lock used to take ownership of the pipes.
    pub fn release_after(&self, delay: Duration) {
        let mut slot = self.0.slot.lock();
        if slot.idle.is_none() {
            return;
        }
        if delay.is_zero() {
            return slot.retire();
        }
        if let Some(timer) = slot.expiry.take() {
            timer.abort();
        }
        let owner = Arc::downgrade(&self.0);
        let id = slot.id;
        let timer = tokio::spawn(async move {
            tokio::time::sleep(delay).await;
            if let Some(owner) = owner.upgrade() {
                let mut slot = owner.slot.lock();
                if slot.id == id && slot.idle.is_some() {
                    slot.expiry = None;
                    slot.retire();
                }
            }
        });
        slot.expiry = Some(timer.abort_handle());
    }

    pub async fn call<Q: Serialize, R: DeserializeOwned>(
        &self,
        request: &Q,
        pcm: &[u8],
        timeout: Duration,
    ) -> Result<R, WorkerError> {
        self.call_with_progress(request, pcm, timeout, |_| {}).await
    }

    pub async fn call_with_progress<Q: Serialize, R: DeserializeOwned>(
        &self,
        request: &Q,
        pcm: &[u8],
        timeout: Duration,
        progress: impl FnMut(serde_json::Value) + Send,
    ) -> Result<R, WorkerError> {
        if pcm.len() > wire::MAX_AUDIO {
            return Err(WorkerError::InvalidRequest);
        }
        let deadline = Instant::now() + timeout;
        let epoch = self.0.slot.lock().epoch;
        let payload = serde_json::to_vec(request).map_err(|_| WorkerError::InvalidRequest)?;
        let _lane = timeout_at(deadline, self.0.lane.lock())
            .await
            .map_err(|_| WorkerError::Timeout)?;
        let (id, pipes) = {
            let mut slot = self.0.slot.lock();
            if slot.epoch != epoch {
                return Err(WorkerError::Stopped);
            }
            if let Some(timer) = slot.expiry.take() {
                timer.abort();
            }
            if slot.idle.is_some() && !slot.process.as_mut().is_some_and(Process::running) {
                slot.retire();
            }
            let pipes = if let Some(pipes) = slot.idle.take() {
                pipes
            } else {
                let (child, pipes) = Process::spawn(self.0.backend, self.0.program.as_deref())?;
                slot.process = Some(child);
                pipes
            };
            slot.id = slot.id.wrapping_add(1);
            (slot.id, pipes)
        };
        let mut in_flight = Request {
            supervisor: self,
            epoch,
            pipes: Some(pipes),
        };
        let pipes = in_flight.pipes.as_mut().expect("active request");
        let outcome = timeout_at(deadline, pipes.exchange(id, &payload, pcm, progress))
            .await
            .unwrap_or(Err(WorkerError::Timeout));
        let mut slot = self.0.slot.lock();
        if slot.epoch != epoch {
            return Err(WorkerError::Stopped);
        }
        if matches!(outcome, Ok(_) | Err(WorkerError::Failed(_))) {
            slot.idle = in_flight.pipes.take();
        }
        outcome
    }
}
