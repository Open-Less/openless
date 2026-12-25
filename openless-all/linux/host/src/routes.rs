use futures_util::future::BoxFuture;
use openless_core::{
    ports::CapturedTextTarget, BackendError, BackendErrorCode, DictationContext, InsertOutcome,
    InsertWriteResult, SessionId, TextInserter, TextInsertionSession,
};
use std::sync::{
    atomic::{AtomicBool, Ordering},
    Arc, Mutex, OnceLock,
};
use std::time::{Duration, Instant};
use tokio::sync::{Notify, Semaphore};

pub(crate) type Probe<'a, T> = Box<dyn FnOnce() -> Option<T> + 'a>;

pub(crate) fn probe_all<'a, T>(probes: Vec<Probe<'a, T>>) -> Vec<T> {
    probes.into_iter().filter_map(|probe| probe()).collect()
}

/// Result of reading the destination field back after a route claimed success.
/// `Unknown` must never trigger a retry: the text may already be present and a
/// second write would duplicate it.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum WriteVerification {
    /// The field holds the expected text.
    Written,
    /// No trustworthy read-back (focus moved, app without AT-SPI, a rewrite).
    Unknown,
}

pub(crate) type Verifier = Arc<dyn Fn(&str, &dyn Fn() -> bool) -> WriteVerification + Send + Sync>;

/// Short-lived, session-bound "real finish dispatched" flag. Set only after
/// a route's `session.finish` returned Ok (Inserted|PasteSent) and before
/// read-back verification begins, so the capsule can show "已发送" during the
/// verification wait without fabricating a verified result. Cleared when
/// verification completes, on cancel, or after `INSERTION_SENT_TTL`.
const INSERTION_SENT_TTL: Duration = Duration::from_secs(3);
fn insertion_sent() -> &'static Mutex<std::collections::HashMap<SessionId, Instant>> {
    static SENT: OnceLock<Mutex<std::collections::HashMap<SessionId, Instant>>> = OnceLock::new();
    SENT.get_or_init(|| Mutex::new(std::collections::HashMap::new()))
}
/// Mark `id` as dispatched. Only callable after a real Ok finish.
fn mark_insertion_sent(id: SessionId, cancelled: &AtomicBool) {
    let mut sent = insertion_sent().lock().unwrap();
    if cancelled.load(Ordering::Acquire) {
        return;
    }
    let now = Instant::now();
    sent.retain(|_, at| now.duration_since(*at) < INSERTION_SENT_TTL);
    sent.insert(id, now);
}
/// True only if `id` was marked and the mark has not expired; expired marks
/// are dropped. Bound to the exact session id — never a global flag.
pub fn insertion_sent_for(id: SessionId) -> bool {
    let mut sent = insertion_sent().lock().unwrap();
    match sent.get(&id) {
        Some(at) if Instant::now().duration_since(*at) < INSERTION_SENT_TTL => true,
        Some(_) => {
            sent.remove(&id);
            false
        }
        None => false,
    }
}
pub(crate) fn clear_insertion_sent(id: SessionId) {
    insertion_sent().lock().unwrap().remove(&id);
}

// 24 x 60 ms of polling delays plus some IPC headroom. This is a
// confirmation budget, never a timeout on the actual insertion.
const READBACK_TIMEOUT: Duration = Duration::from_secs(2);
static READBACK_SLOTS: Semaphore = Semaphore::const_new(4);

struct StopReadback(Arc<AtomicBool>);
impl Drop for StopReadback {
    fn drop(&mut self) {
        self.0.store(true, Ordering::Release);
    }
}

struct SentGuard(SessionId);
impl Drop for SentGuard {
    fn drop(&mut self) {
        clear_insertion_sent(self.0);
    }
}

struct Routes {
    routes: Vec<Arc<dyn TextInserter>>,
    verify: Option<Verifier>,
}
pub(crate) fn bind(
    targets: Vec<CapturedTextTarget>,
    verify: Option<Verifier>,
) -> Option<CapturedTextTarget> {
    let mut targets = targets.into_iter();
    let mut primary = targets.next()?;
    let first = primary.inserter.clone();
    let mut routes = vec![first];
    routes.extend(targets.map(|t| t.inserter));
    // Own reference cleanup for every route, including a single backend.
    primary.inserter = Arc::new(Routes { routes, verify });
    Some(primary)
}

impl TextInserter for Routes {
    fn resolve_session_policy(
        &self,
        preferences: &openless_core::shared_types::UserPreferences,
        front_app: Option<&str>,
    ) -> openless_core::ports::InsertionSessionPolicy {
        self.routes[0].resolve_session_policy(preferences, front_app)
    }

    fn enrich_dictation_text(&self, id: SessionId, text: String, ms: u64) -> String {
        self.routes[0].enrich_dictation_text(id, text, ms)
    }
    fn dictation_references(
        &self,
        id: SessionId,
    ) -> Vec<openless_core::dictation_references::Reference> {
        self.routes[0].dictation_references(id)
    }
    fn begin(
        &self,
        id: SessionId,
        context: Arc<DictationContext>,
    ) -> BoxFuture<'static, Result<Arc<dyn TextInsertionSession>, BackendError>> {
        let routes = self.routes.clone();
        let verify = self.verify.clone();
        Box::pin(async move {
            let retention = crate::dictation_references::Retention::new(id);
            let mut sessions = Vec::new();
            for route in routes {
                match route.begin(id, context.clone()).await {
                    Ok(session) => sessions.push(session),
                    Err(e) if e.code == BackendErrorCode::Unsupported => continue,
                    Err(e) => {
                        crate::dictation_references::retire(id);
                        return Err(e);
                    }
                }
            }
            if sessions.is_empty() {
                crate::dictation_references::retire(id);
                return Err(BackendError::new(
                    BackendErrorCode::Unsupported,
                    "No connected insertion backend",
                ));
            }
            Ok(Arc::new(Session {
                session_id: id,
                retention: Arc::new(Mutex::new(Some(retention))),
                sessions,
                verify,
                cancelled: Default::default(),
                cancel_readback: Default::default(),
                readback_slots: &READBACK_SLOTS,
                finished: Default::default(),
                streamed: Default::default(),
            }) as Arc<dyn TextInsertionSession>)
        })
    }
}

#[derive(Clone)]
struct Session {
    session_id: SessionId,
    retention: Arc<Mutex<Option<crate::dictation_references::Retention>>>,
    sessions: Vec<Arc<dyn TextInsertionSession>>,
    verify: Option<Verifier>,
    cancelled: Arc<AtomicBool>,
    cancel_readback: Arc<Notify>,
    readback_slots: &'static Semaphore,
    finished: Arc<AtomicBool>,
    streamed: Arc<AtomicBool>,
}

impl Session {
    /// Read the destination field back for a route that returned success.
    /// Runs off the async reactor because AT-SPI is a blocking D-Bus client.
    async fn verified(&self, text: &str) -> WriteVerification {
        let Some(verify) = self.verify.clone() else {
            return WriteVerification::Unknown;
        };
        // Never queue behind a stuck verifier. Dropping the JoinSet aborts
        // queued work, but cannot interrupt an already running blocking call.
        // That call must own its slot until it actually returns.
        let Ok(slot) = self.readback_slots.try_acquire() else {
            return WriteVerification::Unknown;
        };
        let deadline = tokio::time::Instant::now() + READBACK_TIMEOUT;
        let cancelled = self.cancelled.clone();
        let stopped = Arc::new(AtomicBool::new(false));
        let _stop = StopReadback(stopped.clone());
        let text = text.to_owned();
        let mut jobs = tokio::task::JoinSet::new();
        jobs.spawn_blocking(move || {
            let _slot = slot;
            let stop = || {
                stopped.load(Ordering::Acquire)
                    || cancelled.load(Ordering::Acquire)
                    || tokio::time::Instant::now() >= deadline
                    || crate::session_lifecycle::capture_blocked()
            };
            if stop() {
                return WriteVerification::Unknown;
            }
            verify(&text, &stop)
        });
        tokio::select! {
            biased;
            _ = self.cancel_readback.notified() => WriteVerification::Unknown,
            _ = tokio::time::sleep_until(deadline) => WriteVerification::Unknown,
            result = jobs.join_next() => match result {
                Some(Ok(v)) if tokio::time::Instant::now() < deadline => v,
                _ => WriteVerification::Unknown,
            },
        }
    }
}
impl TextInsertionSession for Session {
    fn supports_polish_preview(&self) -> bool {
        self.sessions[0].supports_polish_preview()
    }
    fn supports_streaming(&self) -> bool {
        self.sessions[0].supports_streaming()
    }
    fn update_composition(&self, text: String) -> BoxFuture<'static, Result<(), BackendError>> {
        let this = self.clone();
        Box::pin(async move {
            if this.cancelled.load(Ordering::Acquire)
                || this.finished.load(Ordering::Acquire)
                || crate::session_lifecycle::capture_blocked()
            {
                return Err(BackendError::new(BackendErrorCode::Cancelled, "Insertion closed"));
            }
            // Only the primary session is guaranteed to receive finish. Never
            // leave a composition on a fallback route or mark it as committed.
            this.sessions[0].update_composition(text).await
        })
    }
    fn write(&self, text: String) -> BoxFuture<'static, Result<InsertWriteResult, BackendError>> {
        // Never move the tail of an already-started stream to another field.
        self.streamed.store(true, Ordering::Release);
        self.sessions[0].write(text)
    }
    fn copy(&self, text: String) -> BoxFuture<'static, Result<(), BackendError>> {
        self.sessions[0].copy(text)
    }
    fn finish(&self, text: String) -> BoxFuture<'static, Result<InsertOutcome, BackendError>> {
        let this = self.clone();
        Box::pin(async move {
            if this.finished.swap(true, Ordering::AcqRel) {
                return Err(BackendError::new(
                    BackendErrorCode::InvalidState,
                    "Insertion already finished",
                ));
            }
            let _retention = this.retention.lock().unwrap().take();
            let routes = this.sessions.len();
            let mut last = None;
            for (index, session) in this.sessions.iter().enumerate() {
                if this.cancelled.load(Ordering::Acquire)
                    || crate::session_lifecycle::capture_blocked()
                {
                    return Err(BackendError::new(
                        BackendErrorCode::Cancelled,
                        "Insertion cancelled",
                    ));
                }
                let result = session.finish(text.clone()).await;
                let last_route = index + 1 == routes;
                let streamed = this.streamed.load(Ordering::Acquire);
                // An unchanged snapshot cannot exclude a pending IME commit.
                // Only an explicit pre-dispatch rejection permits another route.
                let unsupported =
                    matches!(&result, Err(e) if e.code == BackendErrorCode::Unsupported
                        || (e.code == BackendErrorCode::InvalidState && e.is_target_unavailable()));
                last = Some(match result {
                    Ok(InsertOutcome::Inserted | InsertOutcome::PasteSent) => {
                        mark_insertion_sent(this.session_id, &this.cancelled);
                        let _sent = SentGuard(this.session_id);
                        // PasteSent is the existing dispatch-only receipt. No
                        // verifier, a timeout or a focus change is not proof.
                        // Focus loss / lock screen must not be read as
                        // verified: skip read-back entirely and keep the
                        // dispatch-only receipt without re-dispatching.
                        // Cancelled / lock-screen after a real dispatch must
                        // not read back as verified, and must not re-dispatch:
                        // keep the dispatch-only receipt as the final result
                        // (it is already sent; only confirmation is unknown).
                        let blocked = this.cancelled.load(Ordering::Acquire)
                            || crate::session_lifecycle::capture_blocked();
                        let verification = if blocked {
                            WriteVerification::Unknown
                        } else {
                            this.verified(&text).await
                        };
                        let believed = verification == WriteVerification::Written
                            && !this.cancelled.load(Ordering::Acquire)
                            && !crate::session_lifecycle::capture_blocked();
                        Ok(if believed {
                            InsertOutcome::Inserted
                        } else {
                            InsertOutcome::PasteSent
                        })
                    }
                    other => other,
                });
                if last_route || streamed || !unsupported {
                    break;
                }
            }
            let Some(result) = last else {
                clear_insertion_sent(this.session_id);
                crate::dictation_references::retire(this.session_id);
                return Err(BackendError::new(
                    BackendErrorCode::Unsupported,
                    "No connected insertion backend",
                ));
            };
            crate::dictation_references::retire(this.session_id);
            result
        })
    }
    fn cancel(&self) -> BoxFuture<'static, Result<(), BackendError>> {
        self.cancelled.store(true, Ordering::Release);
        // Only one finish can win; notify_one also covers cancel before await.
        self.cancel_readback.notify_one();
        clear_insertion_sent(self.session_id);
        let sessions = self.sessions.clone();
        let session_id = self.session_id;
        let retention = self.retention.clone();
        Box::pin(async move {
            let _retention = retention.lock().unwrap().take();
            let mut result = Ok(());
            for session in sessions {
                result = result.and(session.cancel().await);
            }
            crate::dictation_references::retire(session_id);
            result
        })
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::sync::{
        atomic::{AtomicUsize, Ordering},
        Mutex,
    };
    #[test]
    fn probes_all_backends_even_after_failure() {
        let calls = AtomicUsize::new(0);
        let probes = [None, Some(2), None, Some(4)]
            .into_iter()
            .map(|value| {
                let calls = &calls;
                Box::new(move || {
                    calls.fetch_add(1, Ordering::Relaxed);
                    value
                }) as Box<dyn FnOnce() -> Option<i32> + '_>
            })
            .collect();
        assert_eq!(probe_all(probes), vec![2, 4]);
        assert_eq!(calls.load(Ordering::Relaxed), 4);
    }
    struct Fake(Option<BackendErrorCode>, Arc<AtomicUsize>, InsertOutcome);
    impl TextInsertionSession for Fake {
        fn write(&self, _: String) -> BoxFuture<'static, Result<InsertWriteResult, BackendError>> {
            unreachable!()
        }
        fn copy(&self, _: String) -> BoxFuture<'static, Result<(), BackendError>> {
            unreachable!()
        }
        fn cancel(&self) -> BoxFuture<'static, Result<(), BackendError>> {
            Box::pin(async { Ok(()) })
        }
        fn finish(&self, _: String) -> BoxFuture<'static, Result<InsertOutcome, BackendError>> {
            self.1.fetch_add(1, Ordering::Relaxed);
            let code = self.0;
            let outcome = self.2;
            Box::pin(async move {
                match code {
                    Some(code) => Err(BackendError::new(code, "offline")),
                    None => Ok(outcome),
                }
            })
        }
    }

    struct LifecycleRoute {
        begin_error: Option<BackendErrorCode>,
        finish_error: Option<BackendErrorCode>,
    }
    impl TextInserter for LifecycleRoute {
        fn begin(
            &self,
            id: SessionId,
            _: Arc<DictationContext>,
        ) -> BoxFuture<'static, Result<Arc<dyn TextInsertionSession>, BackendError>> {
            let begin_error = self.begin_error;
            let finish_error = self.finish_error;
            Box::pin(async move {
                assert!(crate::dictation_references::contains_session(id));
                if let Some(code) = begin_error {
                    crate::dictation_references::retire(id);
                    return Err(BackendError::new(code, "begin failed"));
                }
                Ok(Arc::new(LifecycleSession(id, finish_error)) as Arc<dyn TextInsertionSession>)
            })
        }
    }
    struct LifecycleSession(SessionId, Option<BackendErrorCode>);
    impl TextInsertionSession for LifecycleSession {
        fn write(&self, _: String) -> BoxFuture<'static, Result<InsertWriteResult, BackendError>> {
            unreachable!()
        }
        fn copy(&self, _: String) -> BoxFuture<'static, Result<(), BackendError>> {
            unreachable!()
        }
        fn finish(&self, _: String) -> BoxFuture<'static, Result<InsertOutcome, BackendError>> {
            let id = self.0;
            let code = self.1;
            Box::pin(async move {
                assert!(crate::dictation_references::contains_session(id));
                crate::dictation_references::retire(id);
                match code {
                    Some(code) => Err(BackendError::new(code, "finish failed")),
                    None => Ok(InsertOutcome::Inserted),
                }
            })
        }
        fn cancel(&self) -> BoxFuture<'static, Result<(), BackendError>> {
            let id = self.0;
            Box::pin(async move {
                assert!(crate::dictation_references::contains_session(id));
                crate::dictation_references::retire(id);
                Ok(())
            })
        }
    }
    fn lifecycle_routes(codes: &[(Option<BackendErrorCode>, Option<BackendErrorCode>)]) -> Routes {
        Routes {
            routes: codes
                .iter()
                .map(|(begin_error, finish_error)| {
                    Arc::new(LifecycleRoute {
                        begin_error: *begin_error,
                        finish_error: *finish_error,
                    }) as Arc<dyn TextInserter>
                })
                .collect(),
            verify: None,
        }
    }
    #[tokio::test]
    async fn route_begin_failures_retire_references() {
        for codes in [
            vec![],
            vec![(Some(BackendErrorCode::Unsupported), None)],
            vec![(None, None), (Some(BackendErrorCode::Internal), None)],
        ] {
            let dir = tempfile::tempdir().unwrap();
            let id = SessionId::new();
            let _lease = crate::dictation_references::seed_session(id, dir.path().into());
            assert!(lifecycle_routes(&codes)
                .begin(id, Arc::new(DictationContext::default()))
                .await
                .is_err());
            assert!(!crate::dictation_references::contains_session(id));
        }
    }
    #[tokio::test]
    async fn fallback_keeps_references_until_last_route_finishes() {
        let dir = tempfile::tempdir().unwrap();
        let id = SessionId::new();
        let _lease = crate::dictation_references::seed_session(id, dir.path().into());
        let routes = lifecycle_routes(&[
            (Some(BackendErrorCode::Unsupported), None),
            (None, Some(BackendErrorCode::Unsupported)),
            (None, None),
        ]);
        let session = routes
            .begin(id, Arc::new(DictationContext::default()))
            .await
            .unwrap();
        assert_eq!(
            session.finish("reference".into()).await,
            Ok(InsertOutcome::PasteSent)
        );
        assert!(!crate::dictation_references::contains_session(id));
    }
    #[tokio::test]
    async fn dropped_insertion_and_failed_finish_retire_references() {
        for finish in [false, true] {
            let dir = tempfile::tempdir().unwrap();
            let id = SessionId::new();
            let _lease = crate::dictation_references::seed_session(id, dir.path().into());
            let routes = lifecycle_routes(&[(None, Some(BackendErrorCode::Internal))]);
            let session = routes
                .begin(id, Arc::new(DictationContext::default()))
                .await
                .unwrap();
            if finish {
                assert_eq!(
                    session.finish("text".into()).await.unwrap_err().code,
                    BackendErrorCode::Internal
                );
            }
            drop(session);
            assert!(!crate::dictation_references::contains_session(id));
        }
    }

    #[tokio::test]
    async fn cancel_and_cancelled_finish_retire_references() {
        for finish in [false, true] {
            let dir = tempfile::tempdir().unwrap();
            let id = SessionId::new();
            let _lease = crate::dictation_references::seed_session(id, dir.path().into());
            let session = Session {
                session_id: id,
                retention: Arc::new(Mutex::new(Some(
                    crate::dictation_references::Retention::new(id),
                ))),
                sessions: vec![
                    Arc::new(LifecycleSession(id, None)),
                    Arc::new(LifecycleSession(id, None)),
                ],
                verify: None,
                cancelled: Arc::new(AtomicBool::new(true)),
                cancel_readback: Default::default(),
                readback_slots: &READBACK_SLOTS,
                finished: Default::default(),
                streamed: Default::default(),
            };
            if finish {
                assert_eq!(
                    session.finish("text".into()).await.unwrap_err().code,
                    BackendErrorCode::Cancelled
                );
            } else {
                session.cancel().await.unwrap();
            }
            assert!(!crate::dictation_references::contains_session(id));
        }
    }

    /// One verifier answer per call, defaulting to the last answer.
    struct Scripted {
        answers: Mutex<Vec<WriteVerification>>,
        fallback: WriteVerification,
    }
    impl Scripted {
        fn new(answers: &[WriteVerification], fallback: WriteVerification) -> Arc<Self> {
            Arc::new(Self {
                answers: Mutex::new(answers.to_vec()),
                fallback,
            })
        }
        fn verifier(self: &Arc<Self>) -> Option<Verifier> {
            let this = self.clone();
            Some(Arc::new(move |_: &str, _: &dyn Fn() -> bool| {
                let mut answers = this.answers.lock().unwrap();
                if answers.is_empty() {
                    this.fallback
                } else {
                    answers.remove(0)
                }
            }) as Verifier)
        }
    }

    fn session(
        codes: &[Option<BackendErrorCode>],
        verify: Option<Verifier>,
        streamed: bool,
    ) -> (Session, Arc<AtomicUsize>) {
        let calls = Arc::new(AtomicUsize::new(0));
        let sessions = codes
            .iter()
            .map(|code| {
                Arc::new(Fake(*code, calls.clone(), InsertOutcome::Inserted))
                    as Arc<dyn TextInsertionSession>
            })
            .collect();
        (
            Session {
                session_id: SessionId::new(),
                retention: Default::default(),
                sessions,
                verify,
                cancelled: Default::default(),
                cancel_readback: Default::default(),
                readback_slots: &READBACK_SLOTS,
                finished: Default::default(),
                streamed: Arc::new(AtomicBool::new(streamed)),
            },
            calls,
        )
    }

    #[tokio::test]
    async fn failed_primary_falls_back_only_on_known_non_write() {
        for (code, expected) in [
            (BackendErrorCode::Unsupported, 2),
            (BackendErrorCode::OutcomeUnknown, 1),
            (BackendErrorCode::Cancelled, 1),
        ] {
            let (session, calls) = session(&[Some(code), None, None], None, false);
            assert_eq!(session.finish("text".into()).await.is_ok(), expected == 2);
            assert_eq!(calls.load(Ordering::Relaxed), expected);
        }
    }

    #[tokio::test]
    async fn unavailable_target_advances_but_unknown_target_never_does() {
        struct Unavailable(BackendErrorCode);
        impl TextInsertionSession for Unavailable {
            fn write(&self, _: String) -> BoxFuture<'static, Result<InsertWriteResult, BackendError>> { unreachable!() }
            fn copy(&self, _: String) -> BoxFuture<'static, Result<(), BackendError>> { unreachable!() }
            fn cancel(&self) -> BoxFuture<'static, Result<(), BackendError>> { Box::pin(async { Ok(()) }) }
            fn finish(&self, _: String) -> BoxFuture<'static, Result<InsertOutcome, BackendError>> {
                let code = self.0;
                Box::pin(async move { Err(BackendError::new(code, "captured target unavailable").target_unavailable()) })
            }
        }
        for code in [
            BackendErrorCode::InvalidState,
            BackendErrorCode::OutcomeUnknown,
            BackendErrorCode::Cancelled,
        ] {
            let (mut route, calls) = session(&[None], None, false);
            route.sessions.insert(0, Arc::new(Unavailable(code)));
            let result = route.finish("text".into()).await;
            assert_eq!(result.is_ok(), code == BackendErrorCode::InvalidState);
            assert_eq!(calls.load(Ordering::Relaxed), usize::from(code == BackendErrorCode::InvalidState));
        }
    }

    #[tokio::test]
    async fn focus_loss_stops_before_other_routes_and_clipboard() {
        let (route, calls) = session(&[Some(BackendErrorCode::Cancelled), None, None], None, false);
        assert_eq!(route.finish("text".into()).await.unwrap_err().code, BackendErrorCode::Cancelled);
        assert_eq!(calls.load(Ordering::Relaxed), 1);
    }

    #[tokio::test]
    async fn streamed_unsupported_never_moves_to_another_route() {
        let (route, calls) = session(&[Some(BackendErrorCode::Unsupported), None], None, true);
        assert_eq!(route.finish("tail".into()).await.unwrap_err().code, BackendErrorCode::Unsupported);
        assert_eq!(calls.load(Ordering::Relaxed), 1);
    }

    #[tokio::test]
    async fn delayed_commit_does_not_trigger_another_route() {
        let script = Scripted::new(
            &[WriteVerification::Unknown, WriteVerification::Written],
            WriteVerification::Written,
        );
        let (session, calls) = session(&[None, None, None], script.verifier(), false);
        assert_eq!(
            session.finish("补插".into()).await,
            Ok(InsertOutcome::PasteSent)
        );
        assert_eq!(calls.load(Ordering::Relaxed), 1);
        assert_eq!(script.answers.lock().unwrap().len(), 1);
    }

    #[tokio::test]
    async fn verified_or_unknown_writes_are_never_duplicated() {
        for (verification, expected) in [
            (WriteVerification::Written, InsertOutcome::Inserted),
            (WriteVerification::Unknown, InsertOutcome::PasteSent),
        ] {
            let script = Scripted::new(&[], verification);
            for receipt in [InsertOutcome::Inserted, InsertOutcome::PasteSent] {
                let (mut route, calls) = session(&[None, None], script.verifier(), false);
                route.sessions[0] = Arc::new(Fake(None, calls.clone(), receipt));
                assert_eq!(route.finish("text".into()).await, Ok(expected));
                assert_eq!(calls.load(Ordering::Relaxed), 1);
            }
        }
    }

    #[tokio::test]
    async fn streamed_text_is_never_reinserted_by_another_route() {
        let script = Scripted::new(&[], WriteVerification::Unknown);
        let (session, calls) = session(&[None, None], script.verifier(), true);
        assert_eq!(session.finish("streamed".into()).await, Ok(InsertOutcome::PasteSent));
        assert_eq!(calls.load(Ordering::Relaxed), 1);
    }

    #[tokio::test]
    async fn no_verifier_means_dispatch_only() {
        let (session, calls) = session(&[None, None], None, false);
        assert_eq!(session.finish("text".into()).await, Ok(InsertOutcome::PasteSent));
        assert_eq!(calls.load(Ordering::Relaxed), 1);
    }

    #[test]
    fn insertion_sent_is_session_bound_and_expires() {
        let a = SessionId::new();
        let b = SessionId::new();
        assert!(!insertion_sent_for(a));
        mark_insertion_sent(a, &AtomicBool::new(true));
        assert!(!insertion_sent_for(a));
        mark_insertion_sent(a, &AtomicBool::new(false));
        assert!(insertion_sent_for(a));
        assert!(!insertion_sent_for(b), "flag is bound to its session id");
        clear_insertion_sent(a);
        assert!(!insertion_sent_for(a));
        // An expired mark reads as not sent and is dropped.
        insertion_sent().lock().unwrap().insert(b, Instant::now() - Duration::from_secs(10));
        assert!(!insertion_sent_for(b));
        assert!(!insertion_sent().lock().unwrap().contains_key(&b));
    }

    #[tokio::test]
    async fn dispatched_flag_visible_during_verification_only() {
        let id = SessionId::new();
        let during = Arc::new(Mutex::new(None));
        let seen = during.clone();
        let verify: Option<Verifier> = Some(Arc::new(move |_: &str, _: &dyn Fn() -> bool| {
            *seen.lock().unwrap() = Some(insertion_sent_for(id));
            WriteVerification::Written
        }) as Verifier);
        let (mut session, calls) = session(&[None, None], verify, false);
        session.session_id = id;
        session.sessions[0] = Arc::new(Fake(None, calls.clone(), InsertOutcome::PasteSent));
        assert_eq!(
            session.finish("text".into()).await,
            Ok(InsertOutcome::Inserted)
        );
        assert_eq!(
            *during.lock().unwrap(),
            Some(true),
            "real Ok finish marks sent before read-back"
        );
        assert!(
            !insertion_sent_for(id),
            "flag cleared once verification completes"
        );
    }

    #[tokio::test]
    async fn blocked_readback_times_out_cancels_or_drops_without_retry() {
        use tokio::time::timeout;
        // Isolate saturation checks from other tests running in parallel.
        static SLOT: Semaphore = Semaphore::const_new(1);
        enum Exit {
            Timeout,
            Cancel,
            Drop,
        }
        for exit in [Exit::Timeout, Exit::Cancel, Exit::Drop] {
            let entered = Arc::new(Notify::new());
            let signal = entered.clone();
            let (release, wait) = std::sync::mpsc::channel::<()>();
            let wait = Mutex::new(wait);
            let stopped = Arc::new(AtomicBool::new(false));
            let observed = stopped.clone();
            let verify: Verifier = Arc::new(move |_, stop| {
                signal.notify_one();
                // Finite even if a test assertion fails before release.
                let _ = wait.lock().unwrap().recv_timeout(Duration::from_secs(5));
                observed.store(stop(), Ordering::Release);
                WriteVerification::Written
            });
            let (mut route, calls) = session(&[None, None], Some(verify), false);
            route.readback_slots = &SLOT;
            let id = route.session_id;
            let mut finish = route.finish("fake".into());
            let start = tokio::time::Instant::now();
            tokio::select! {
                _ = entered.notified() => {}
                result = &mut finish => panic!("unexpected early receipt: {result:?}"),
                _ = tokio::time::sleep(Duration::from_secs(1)) => panic!("no read-back"),
            }
            assert!(insertion_sent_for(id));
            let short = Duration::from_millis(500);
            match exit {
                Exit::Timeout => {
                    let result = timeout(READBACK_TIMEOUT + short, finish).await.unwrap();
                    assert_eq!(result, Ok(InsertOutcome::PasteSent));
                    assert!(start.elapsed() >= READBACK_TIMEOUT);
                }
                Exit::Cancel => {
                    timeout(short, route.cancel()).await.unwrap().unwrap();
                    assert!(!insertion_sent_for(id));
                    let result = timeout(short, finish).await.unwrap();
                    assert_eq!(result, Ok(InsertOutcome::PasteSent));
                }
                Exit::Drop => drop(finish),
            }
            assert!(!insertion_sent_for(id));
            assert_eq!(calls.load(Ordering::Relaxed), 1);

            // A still-running job keeps its slot. No queue or optimistic success.
            assert_eq!(SLOT.available_permits(), 0);
            let verify: Verifier = Arc::new(|_, _| WriteVerification::Written);
            let (mut next, next_calls) = session(&[None, None], Some(verify), false);
            next.readback_slots = &SLOT;
            let result = timeout(short, next.finish("other".into())).await.unwrap();
            assert_eq!(result, Ok(InsertOutcome::PasteSent));
            assert_eq!(next_calls.load(Ordering::Relaxed), 1);
            assert!(!insertion_sent_for(next.session_id));

            release.send(()).unwrap();
            let _returned = timeout(short, SLOT.acquire()).await.unwrap().unwrap();
            assert!(stopped.load(Ordering::Acquire));
            assert!(!insertion_sent_for(id));
            assert_eq!(calls.load(Ordering::Relaxed), 1);
        }
    }

    #[tokio::test]
    async fn no_dispatch_on_failure_never_marks_sent() {
        let id = SessionId::new();
        let (mut session, _calls) = session(&[Some(BackendErrorCode::Internal)], None, false);
        session.session_id = id;
        assert!(session.finish("text".into()).await.is_err());
        assert!(!insertion_sent_for(id));
    }

    #[tokio::test]
    async fn clipboard_fallback_is_not_treated_as_a_missed_write() {
        struct Copied(Arc<AtomicUsize>);
        impl TextInsertionSession for Copied {
            fn write(
                &self,
                _: String,
            ) -> BoxFuture<'static, Result<InsertWriteResult, BackendError>> {
                unreachable!()
            }
            fn copy(&self, _: String) -> BoxFuture<'static, Result<(), BackendError>> {
                unreachable!()
            }
            fn cancel(&self) -> BoxFuture<'static, Result<(), BackendError>> {
                Box::pin(async { Ok(()) })
            }
            fn finish(&self, _: String) -> BoxFuture<'static, Result<InsertOutcome, BackendError>> {
                self.0.fetch_add(1, Ordering::Relaxed);
                Box::pin(async { Ok(InsertOutcome::CopiedFallback) })
            }
        }
        let calls = Arc::new(AtomicUsize::new(0));
        let script = Scripted::new(&[], WriteVerification::Written);
        let session = Session {
            session_id: SessionId::new(),
            retention: Default::default(),
            sessions: vec![Arc::new(Copied(calls.clone())) as Arc<dyn TextInsertionSession>],
            verify: script.verifier(),
            cancelled: Default::default(),
            cancel_readback: Default::default(),
            readback_slots: &READBACK_SLOTS,
            finished: Default::default(),
            streamed: Default::default(),
        };
        assert_eq!(
            session.finish("copied".into()).await,
            Ok(InsertOutcome::CopiedFallback)
        );
        assert_eq!(calls.load(Ordering::Relaxed), 1);
    }
}
