use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{mpsc, Arc, OnceLock};

use openless_core::ports::InsertWriteResult;
use openless_core::{BackendError, BackendErrorCode};
use parking_lot::Mutex;
use tokio::sync::{oneshot, Notify};

use crate::host_document::macos::{RollbackOutcome, RollbackSkipReason};
use crate::host_document::{KeyboardDelivery, KeyboardDeliveryOutcome};
use crate::types::MacosNewlineMode;

#[derive(Debug, Default, Clone, Copy, PartialEq, Eq)]
pub(crate) struct StreamingFinishSummary {
    pub(crate) emitted_chars: usize,
    pub(crate) rollback: Option<RollbackOutcome>,
}

impl StreamingFinishSummary {
    pub(crate) fn has_unreverted_output(&self) -> bool {
        self.emitted_chars > 0 && self.rollback != Some(RollbackOutcome::RolledBack)
    }
}

#[derive(Clone)]
pub(crate) struct MacStreamingInput {
    inner: Arc<WorkerHandle>,
}

struct WorkerHandle {
    commands: Mutex<Option<mpsc::Sender<Command>>>,
    completion: Arc<Completion>,
    closed: Arc<AtomicBool>,
    committed: AtomicBool,
}

enum Command {
    Write {
        text: String,
        reply: oneshot::Sender<Result<InsertWriteResult, BackendError>>,
    },
    Commit,
    Abort,
}

#[derive(Default)]
struct Completion {
    result: OnceLock<Result<StreamingFinishSummary, BackendError>>,
    ready: Notify,
}

impl Completion {
    fn settle(&self, result: Result<StreamingFinishSummary, BackendError>) {
        if self.result.set(result).is_ok() {
            self.ready.notify_waiters();
        }
    }

    async fn wait(&self) -> Result<StreamingFinishSummary, BackendError> {
        loop {
            let notified = self.ready.notified();
            if let Some(result) = self.result.get() {
                return result.clone();
            }
            notified.await;
        }
    }
}

struct WorkerExit(Arc<Completion>);

impl Drop for WorkerExit {
    fn drop(&mut self) {
        self.0.settle(Err(worker_stopped()));
    }
}

impl Drop for WorkerHandle {
    fn drop(&mut self) {
        if let Some(sender) = self.commands.get_mut().take() {
            // A dropped handle has no confirmed terminal intent.
            self.closed.store(true, Ordering::Release);
            if sender.send(Command::Abort).is_err() {
                self.completion.settle(Err(worker_stopped()));
            }
        }
    }
}

impl MacStreamingInput {
    pub(crate) fn spawn(
        delivery: KeyboardDelivery,
        newline_mode: MacosNewlineMode,
        closed: Arc<AtomicBool>,
    ) -> Result<Self, BackendError> {
        Self::spawn_with_backend(
            move || NativeInput {
                initial_delivery: Some(delivery),
                newline_mode,
            },
            closed,
        )
    }

    fn spawn_with_backend<B: InputBackend + 'static>(
        create: impl FnOnce() -> B + Send + 'static,
        closed: Arc<AtomicBool>,
    ) -> Result<Self, BackendError> {
        let (sender, receiver) = mpsc::channel();
        let completion = Arc::new(Completion::default());
        let worker_completion = Arc::clone(&completion);
        let worker_closed = Arc::clone(&closed);
        std::thread::Builder::new()
            .name("openless-macos-stream-input".into())
            .spawn(move || {
                let _exit = WorkerExit(Arc::clone(&worker_completion));
                let mut input = InputState::new(create());
                let mut failed: Option<BackendError> = None;
                let mut terminal_command: Option<bool> = None;
                while let Ok(command) = receiver.recv() {
                    match command {
                        Command::Write { text, reply } => {
                            let result = if let Some(error) = &failed {
                                Err(error.clone())
                            } else {
                                input.write(&text, &worker_closed)
                            };
                            match &result {
                                Err(error) => {
                                    failed = Some(error.clone());
                                }
                                Ok(result) => {
                                    if result.written_chars < text.chars().count() {
                                        let err = if worker_closed.load(Ordering::Acquire) {
                                            input_closed()
                                        } else {
                                            BackendError::new(
                                                BackendErrorCode::Platform,
                                                "native keyboard insertion stopped after a partial write",
                                            )
                                        };
                                        failed = Some(err);
                                    }
                                }
                            }
                            let _ = reply.send(result);
                        }
                        Command::Commit => {
                            terminal_command = Some(false);
                            break;
                        }
                        Command::Abort => {
                            terminal_command = Some(true);
                            break;
                        }
                    }
                }
                let abort_on_exit =
                    terminal_command.unwrap_or(true);
                let result = if abort_on_exit {
                    input.finish_abort()
                } else {
                    input.finish_commit()
                };
                worker_completion.settle(result);
            })
            .map_err(|error| {
                BackendError::new(
                    BackendErrorCode::Platform,
                    format!("start macOS streaming input worker: {error}"),
                )
            })?;
        Ok(Self {
            inner: Arc::new(WorkerHandle {
                commands: Mutex::new(Some(sender)),
                completion,
                closed,
                committed: AtomicBool::new(false),
            }),
        })
    }

    pub(crate) async fn write(&self, text: String) -> Result<InsertWriteResult, BackendError> {
        let (reply, receiver) = oneshot::channel();
        {
            let commands = self.inner.commands.lock();
            if self.inner.closed.load(Ordering::Acquire) {
                return Err(input_closed());
            }
            let sender = commands.as_ref().ok_or_else(input_closed)?;
            sender
                .send(Command::Write { text, reply })
                .map_err(|_| worker_stopped())?;
        }
        receiver.await.map_err(|_| worker_stopped())?
    }

    pub(crate) async fn commit(&self) -> Result<StreamingFinishSummary, BackendError> {
        {
            let mut commands = self.inner.commands.lock();
            if let Some(sender) = commands.take() {
                self.inner.committed.store(true, Ordering::Release);
                if sender.send(Command::Commit).is_err() {
                    self.inner.completion.settle(Err(worker_stopped()));
                }
            }
        }
        self.inner.completion.wait().await
    }

    pub(crate) async fn abort(&self) -> Result<StreamingFinishSummary, BackendError> {
        {
            let mut commands = self.inner.commands.lock();
            if !self.inner.committed.load(Ordering::Acquire) {
                self.inner.closed.store(true, Ordering::Release);
                if let Some(sender) = commands.take() {
                    if sender.send(Command::Abort).is_err() {
                        self.inner.completion.settle(Err(worker_stopped()));
                    }
                }
            }
        }
        self.inner.completion.wait().await
    }
}

fn input_closed() -> BackendError {
    BackendError::new(
        BackendErrorCode::Cancelled,
        "macOS streaming insertion is closed",
    )
}

fn worker_stopped() -> BackendError {
    BackendError::new(
        BackendErrorCode::Internal,
        "macOS streaming input worker stopped",
    )
}

trait InputBackend {
    type Delivery;
    fn capture_delivery(&mut self) -> Option<Self::Delivery>;
    fn is_ready_for_write(&mut self, delivery: &mut Self::Delivery) -> bool;
    fn post(&mut self, delivery: &mut Self::Delivery, text: &str, closed: &AtomicBool) -> usize;
    fn emitted_chars(&self, delivery: &Self::Delivery) -> usize;
    fn commit_delivery(&mut self, delivery: Self::Delivery) -> Result<(), BackendError>;
    fn abort_delivery(&mut self, delivery: Self::Delivery)
        -> Result<RollbackOutcome, BackendError>;
}

struct InputState<B: InputBackend> {
    backend: B,
    captured: bool,
    delivery: Option<B::Delivery>,
}

impl<B: InputBackend> InputState<B> {
    fn new(backend: B) -> Self {
        Self {
            backend,
            captured: false,
            delivery: None,
        }
    }

    fn write(
        &mut self,
        text: &str,
        closed: &AtomicBool,
    ) -> Result<InsertWriteResult, BackendError> {
        if closed.load(Ordering::Acquire) {
            return Err(input_closed());
        }
        if text.is_empty() {
            return Ok(InsertWriteResult { written_chars: 0 });
        }
        if !self.captured {
            self.delivery = self.backend.capture_delivery();
            self.captured = true;
        }
        let Some(delivery) = self.delivery.as_mut() else {
            return Err(BackendError::new(
                BackendErrorCode::Platform,
                "transactional text insertion target is unavailable",
            ));
        };
        if !self.backend.is_ready_for_write(delivery) {
            return Err(BackendError::new(
                BackendErrorCode::Platform,
                "original text insertion control lost focus or changed",
            ));
        }
        if closed.load(Ordering::Acquire) {
            return Err(input_closed());
        }
        let written_chars = self.backend.post(delivery, text, closed);
        if written_chars == 0 && closed.load(Ordering::Acquire) {
            return Err(input_closed());
        }
        Ok(InsertWriteResult { written_chars })
    }

    fn finish_commit(mut self) -> Result<StreamingFinishSummary, BackendError> {
        let emitted_chars = self
            .delivery
            .as_ref()
            .map_or(0, |delivery| self.backend.emitted_chars(delivery));
        if let Some(delivery) = self.delivery.take() {
            self.backend.commit_delivery(delivery)?;
        }
        Ok(StreamingFinishSummary {
            emitted_chars,
            rollback: None,
        })
    }

    fn finish_abort(mut self) -> Result<StreamingFinishSummary, BackendError> {
        let emitted_chars = self
            .delivery
            .as_ref()
            .map_or(0, |delivery| self.backend.emitted_chars(delivery));
        let rollback = if emitted_chars == 0 {
            RollbackOutcome::NothingToRollback
        } else {
            match self.delivery.take() {
                Some(delivery) => self.backend.abort_delivery(delivery)?,
                None => RollbackOutcome::Skipped(RollbackSkipReason::NoBaseline),
            }
        };
        Ok(StreamingFinishSummary {
            emitted_chars,
            rollback: Some(rollback),
        })
    }
}

struct NativeInput {
    initial_delivery: Option<KeyboardDelivery>,
    newline_mode: MacosNewlineMode,
}

impl InputBackend for NativeInput {
    type Delivery = KeyboardDelivery;

    fn capture_delivery(&mut self) -> Option<Self::Delivery> {
        self.initial_delivery.take()
    }

    fn is_ready_for_write(&mut self, delivery: &mut Self::Delivery) -> bool {
        delivery.is_ready_for_write()
    }

    fn post(&mut self, delivery: &mut Self::Delivery, text: &str, closed: &AtomicBool) -> usize {
        use crate::insertion::unicode_keystroke::{
            post_keystroke, type_unicode_chunk_with_sender_and_cancel, TypeError,
        };
        // InputState verified the first event. Each subsequent CGEvent must
        // still belong to the same focused control, at the exact new caret.
        let mut first = true;
        let result = type_unicode_chunk_with_sender_and_cancel(
            text,
            self.newline_mode,
            || closed.load(Ordering::Acquire),
            |chunk, kind| {
                if (!first && !delivery.is_ready_for_write()) || closed.load(Ordering::Acquire) {
                    return Err(TypeError::Cancelled);
                }
                first = false;
                post_keystroke(chunk, kind)?;
                delivery.record_posted(chunk, self.newline_mode);
                Ok(())
            },
        );
        match result {
            Ok(written) => written,
            Err(error) => {
                let written = error.typed_chars();
                log::warn!("[insertion] keyboard posting stopped after {written} chars: {error}");
                written
            }
        }
    }

    fn emitted_chars(&self, delivery: &Self::Delivery) -> usize {
        delivery.emitted_chars()
    }

    fn commit_delivery(&mut self, delivery: Self::Delivery) -> Result<(), BackendError> {
        let outcome = delivery.finish();
        if outcome != KeyboardDeliveryOutcome::Delivered {
            return Err(BackendError::new(
                BackendErrorCode::OutcomeUnknown,
                "The editor did not confirm the streamed text. Check the input before retrying.",
            ));
        }
        Ok(())
    }

    fn abort_delivery(
        &mut self,
        delivery: Self::Delivery,
    ) -> Result<RollbackOutcome, BackendError> {
        Ok(delivery.abort_and_rollback())
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::rc::Rc;
    use std::time::Duration;

    struct FakeInput {
        events: mpsc::Sender<String>,
        target_current: bool,
        ready: bool,
        observable: bool,
        limit: usize,
        stop_on_close_after: Option<usize>,
        post_gate: Option<mpsc::Receiver<()>>,
        finish_gate: Option<mpsc::Receiver<()>>,
        cancel_during_target_check: Option<Arc<AtomicBool>>,
        rollback_outcome: RollbackOutcome,
    }

    impl FakeInput {
        fn new(events: mpsc::Sender<String>) -> Self {
            Self {
                events,
                target_current: true,
                ready: true,
                observable: true,
                limit: usize::MAX,
                stop_on_close_after: None,
                post_gate: None,
                finish_gate: None,
                cancel_during_target_check: None,
                rollback_outcome: RollbackOutcome::RolledBack,
            }
        }
    }

    impl InputBackend for FakeInput {
        type Delivery = (Rc<()>, String);
        fn capture_delivery(&mut self) -> Option<Self::Delivery> {
            self.events.send("capture".into()).unwrap();
            self.observable.then(|| (Rc::new(()), String::new()))
        }
        fn is_ready_for_write(&mut self, _: &mut Self::Delivery) -> bool {
            if let Some(closed) = &self.cancel_during_target_check {
                closed.store(true, Ordering::Release);
            }
            self.ready && self.target_current
        }
        fn post(
            &mut self,
            delivery: &mut Self::Delivery,
            text: &str,
            closed: &AtomicBool,
        ) -> usize {
            self.events.send(format!("post:{text}")).unwrap();
            if let Some(gate) = self.post_gate.take() {
                gate.recv_timeout(Duration::from_secs(2)).unwrap();
            }
            let limit = if closed.load(Ordering::Acquire) {
                self.stop_on_close_after.unwrap_or(self.limit)
            } else {
                self.limit
            };
            let count = text.chars().count().min(limit);
            delivery.1.extend(text.chars().take(count));
            count
        }
        fn emitted_chars(&self, delivery: &Self::Delivery) -> usize {
            delivery.1.chars().count()
        }
        fn commit_delivery(&mut self, delivery: Self::Delivery) -> Result<(), BackendError> {
            self.events.send(format!("ack:{}", delivery.1)).unwrap();
            if let Some(gate) = self.finish_gate.take() {
                gate.recv_timeout(Duration::from_secs(2)).unwrap();
            }
            self.events.send("finished".into()).unwrap();
            Ok(())
        }
        fn abort_delivery(
            &mut self,
            delivery: Self::Delivery,
        ) -> Result<RollbackOutcome, BackendError> {
            self.events
                .send(format!("rollback:{}", delivery.1))
                .unwrap();
            if let Some(gate) = self.finish_gate.take() {
                gate.recv_timeout(Duration::from_secs(2)).unwrap();
            }
            self.events.send("aborted".into()).unwrap();
            Ok(self.rollback_outcome)
        }
    }

    fn event(events: &mpsc::Receiver<String>) -> String {
        events.recv_timeout(Duration::from_secs(2)).unwrap()
    }

    #[tokio::test]
    async fn writes_do_not_wait_for_ack_and_commit_waits_for_the_combined_receipt() {
        let (tx, events) = mpsc::channel();
        let (release, gate) = mpsc::channel();
        let input = MacStreamingInput::spawn_with_backend(
            move || {
                let mut backend = FakeInput::new(tx);
                backend.finish_gate = Some(gate);
                backend
            },
            Arc::new(AtomicBool::new(false)),
        )
        .unwrap();
        assert_eq!(input.write("A🙂".into()).await.unwrap().written_chars, 2);
        assert_eq!(input.write("B".into()).await.unwrap().written_chars, 1);
        assert_eq!(event(&events), "capture");
        assert_eq!(event(&events), "post:A🙂");
        assert_eq!(event(&events), "post:B");
        assert!(events.try_recv().is_err());
        let mut commit = std::pin::pin!(input.commit());
        assert!(futures_util::poll!(commit.as_mut()).is_pending());
        assert_eq!(event(&events), "ack:A🙂B");
        assert!(futures_util::poll!(commit.as_mut()).is_pending());
        release.send(()).unwrap();
        let summary = commit.await.unwrap();
        assert_eq!(summary.emitted_chars, 3);
        assert_eq!(summary.rollback, None);
        assert_eq!(input.commit().await.unwrap(), summary);
        assert_eq!(event(&events), "finished");
        assert_eq!(
            input.write("late".into()).await.unwrap_err().code,
            BackendErrorCode::Cancelled
        );
    }

    #[tokio::test]
    async fn commit_is_never_rolled_back_by_concurrent_or_late_abort() {
        let (tx, events) = mpsc::channel();
        let (release, gate) = mpsc::channel();
        let input = MacStreamingInput::spawn_with_backend(
            move || {
                let mut backend = FakeInput::new(tx);
                backend.finish_gate = Some(gate);
                backend
            },
            Arc::new(AtomicBool::new(false)),
        )
        .unwrap();
        assert_eq!(input.write("done".into()).await.unwrap().written_chars, 4);
        assert_eq!(event(&events), "capture");
        assert_eq!(event(&events), "post:done");
        let mut commit = std::pin::pin!(input.commit());
        assert!(futures_util::poll!(commit.as_mut()).is_pending());
        assert_eq!(event(&events), "ack:done");
        // Racing abort after commit was claimed must join commit and never trigger rollback.
        let mut late_abort = std::pin::pin!(input.abort());
        assert!(futures_util::poll!(late_abort.as_mut()).is_pending());
        release.send(()).unwrap();
        let committed = commit.await.unwrap();
        assert_eq!(committed.rollback, None);
        assert_eq!(late_abort.await.unwrap(), committed);
        assert_eq!(event(&events), "finished");
        assert!(events.try_iter().all(|e| !e.starts_with("rollback:")));
    }

    #[tokio::test]
    async fn a_dropped_write_and_commit_future_do_not_abandon_queued_input() {
        let (tx, events) = mpsc::channel();
        let (release, gate) = mpsc::channel();
        let input = MacStreamingInput::spawn_with_backend(
            move || {
                let mut backend = FakeInput::new(tx);
                backend.post_gate = Some(gate);
                backend
            },
            Arc::new(AtomicBool::new(false)),
        )
        .unwrap();
        {
            let mut write = std::pin::pin!(input.write("committed".into()));
            assert!(futures_util::poll!(write.as_mut()).is_pending());
            assert_eq!(event(&events), "capture");
            assert_eq!(event(&events), "post:committed");
        }
        {
            let mut commit = std::pin::pin!(input.commit());
            assert!(futures_util::poll!(commit.as_mut()).is_pending());
        }
        release.send(()).unwrap();
        let summary = input.commit().await.unwrap();
        assert_eq!(summary.emitted_chars, 9);
        assert_eq!(summary.rollback, None);
        assert_eq!(event(&events), "ack:committed");
        assert_eq!(event(&events), "finished");
    }

    #[tokio::test]
    async fn abort_rejects_queued_writes_and_rolls_back_the_started_prefix() {
        let (tx, events) = mpsc::channel();
        let (release, gate) = mpsc::channel();
        let closed = Arc::new(AtomicBool::new(false));
        let input = MacStreamingInput::spawn_with_backend(
            move || {
                let mut backend = FakeInput::new(tx);
                backend.post_gate = Some(gate);
                backend
            },
            Arc::clone(&closed),
        )
        .unwrap();
        let mut first = std::pin::pin!(input.write("first".into()));
        assert!(futures_util::poll!(first.as_mut()).is_pending());
        assert_eq!(event(&events), "capture");
        assert_eq!(event(&events), "post:first");
        let mut second = std::pin::pin!(input.write("cancelled".into()));
        assert!(futures_util::poll!(second.as_mut()).is_pending());
        let mut abort = std::pin::pin!(input.abort());
        assert!(futures_util::poll!(abort.as_mut()).is_pending());
        assert!(closed.load(Ordering::Acquire));
        release.send(()).unwrap();
        assert_eq!(first.await.unwrap().written_chars, 5);
        assert_eq!(second.await.unwrap_err().code, BackendErrorCode::Cancelled);
        let summary = abort.await.unwrap();
        assert_eq!(summary.emitted_chars, 5);
        assert_eq!(summary.rollback, Some(RollbackOutcome::RolledBack));
        assert!(!summary.has_unreverted_output());
        assert_eq!(event(&events), "rollback:first");
        assert_eq!(event(&events), "aborted");
        assert!(events.try_iter().all(|e| !e.contains("cancelled")));
    }

    #[tokio::test]
    async fn mid_chunk_abort_stops_remaining_chars_and_rolls_back_only_emitted_prefix() {
        let (tx, events) = mpsc::channel();
        let (release, gate) = mpsc::channel();
        let closed = Arc::new(AtomicBool::new(false));
        let input = MacStreamingInput::spawn_with_backend(
            move || {
                let mut backend = FakeInput::new(tx);
                backend.post_gate = Some(gate);
                backend.stop_on_close_after = Some(2);
                backend
            },
            closed.clone(),
        )
        .unwrap();
        let mut first = std::pin::pin!(input.write("A🙂rest".into()));
        assert!(futures_util::poll!(first.as_mut()).is_pending());
        assert_eq!(event(&events), "capture");
        assert_eq!(event(&events), "post:A🙂rest");
        let mut queued = std::pin::pin!(input.write("queued".into()));
        assert!(futures_util::poll!(queued.as_mut()).is_pending());
        let mut abort = std::pin::pin!(input.abort());
        assert!(futures_util::poll!(abort.as_mut()).is_pending());
        assert!(closed.load(Ordering::Acquire));
        release.send(()).unwrap();
        assert_eq!(first.await.unwrap().written_chars, 2);
        assert_eq!(queued.await.unwrap_err().code, BackendErrorCode::Cancelled);
        let summary = abort.await.unwrap();
        assert_eq!(summary.emitted_chars, 2);
        assert_eq!(summary.rollback, Some(RollbackOutcome::RolledBack));
        assert_eq!(event(&events), "rollback:A🙂");
        assert_eq!(event(&events), "aborted");
    }

    #[tokio::test]
    async fn target_failure_prevents_posting_and_does_not_block_cleanup() {
        for target_failure in [true, false] {
            let (tx, events) = mpsc::channel();
            let input = MacStreamingInput::spawn_with_backend(
                move || {
                    let mut backend = FakeInput::new(tx);
                    backend.target_current = !target_failure;
                    backend.ready = false;
                    backend
                },
                Arc::new(AtomicBool::new(false)),
            )
            .unwrap();
            assert_eq!(
                input.write("must not post".into()).await.unwrap_err().code,
                BackendErrorCode::Platform
            );
            let summary = input.abort().await.unwrap();
            assert_eq!(summary.emitted_chars, 0);
            assert_eq!(summary.rollback, Some(RollbackOutcome::NothingToRollback));
            assert!(events.try_iter().all(|event| !event.starts_with("post:")));
        }
    }

    #[tokio::test]
    async fn cancellation_during_target_check_is_checked_before_posting() {
        let (tx, events) = mpsc::channel();
        let closed = Arc::new(AtomicBool::new(false));
        let cancel = Arc::clone(&closed);
        let input = MacStreamingInput::spawn_with_backend(
            move || {
                let mut backend = FakeInput::new(tx);
                backend.cancel_during_target_check = Some(cancel);
                backend
            },
            closed,
        )
        .unwrap();
        assert_eq!(
            input.write("must not post".into()).await.unwrap_err().code,
            BackendErrorCode::Cancelled
        );
        let summary = input.abort().await.unwrap();
        assert_eq!(summary.emitted_chars, 0);
        assert_eq!(summary.rollback, Some(RollbackOutcome::NothingToRollback));
        assert!(events.try_iter().all(|event| !event.starts_with("post:")));
    }

    #[tokio::test]
    async fn unobservable_targets_refuse_blind_posting() {
        let (tx, events) = mpsc::channel();
        let input = MacStreamingInput::spawn_with_backend(
            move || {
                let mut backend = FakeInput::new(tx);
                backend.observable = false;
                backend
            },
            Arc::new(AtomicBool::new(false)),
        )
        .unwrap();
        assert_eq!(
            input.write("one".into()).await.unwrap_err().code,
            BackendErrorCode::Platform
        );
        assert!(input.write("two".into()).await.is_err());
        let summary = input.abort().await.unwrap();
        assert_eq!(summary.emitted_chars, 0);
        assert_eq!(events.try_iter().collect::<Vec<_>>(), ["capture"]);
    }

    #[tokio::test]
    async fn partial_writes_account_only_for_the_posted_prefix_and_stop_later_input() {
        let (tx, events) = mpsc::channel();
        let input = MacStreamingInput::spawn_with_backend(
            move || {
                let mut backend = FakeInput::new(tx);
                backend.limit = 2;
                backend.rollback_outcome =
                    RollbackOutcome::Skipped(RollbackSkipReason::TargetUnavailable);
                backend
            },
            Arc::new(AtomicBool::new(false)),
        )
        .unwrap();
        assert_eq!(input.write("A🙂B".into()).await.unwrap().written_chars, 2);
        assert!(input.write("duplicate".into()).await.is_err());
        let summary = input.abort().await.unwrap();
        assert_eq!(summary.emitted_chars, 2);
        assert_eq!(
            summary.rollback,
            Some(RollbackOutcome::Skipped(
                RollbackSkipReason::TargetUnavailable
            ))
        );
        assert!(summary.has_unreverted_output());
        assert_eq!(
            events.try_iter().collect::<Vec<_>>(),
            ["capture", "post:A🙂B", "rollback:A🙂", "aborted"]
        );
    }

    #[tokio::test]
    async fn last_handle_drop_aborts_uncommitted_input() {
        let (tx, events) = mpsc::channel();
        let input = MacStreamingInput::spawn_with_backend(
            move || FakeInput::new(tx),
            Arc::new(AtomicBool::new(false)),
        )
        .unwrap();
        input.write("done".into()).await.unwrap();
        let completion = Arc::clone(&input.inner.completion);
        drop(input);
        let summary = completion.wait().await.unwrap();
        assert_eq!(summary.emitted_chars, 4);
        assert_eq!(summary.rollback, Some(RollbackOutcome::RolledBack));
        assert_eq!(
            events.try_iter().collect::<Vec<_>>(),
            ["capture", "post:done", "rollback:done", "aborted"]
        );
    }

    #[tokio::test]
    async fn worker_start_panic_wakes_write_and_finish_waiters() {
        let input = MacStreamingInput::spawn_with_backend(
            || -> FakeInput { panic!("test worker initialization failure") },
            Arc::new(AtomicBool::new(false)),
        )
        .unwrap();
        assert_eq!(
            input.write("not posted".into()).await.unwrap_err().code,
            BackendErrorCode::Internal
        );
        assert_eq!(
            input.commit().await.unwrap_err().code,
            BackendErrorCode::Internal
        );
    }
}
