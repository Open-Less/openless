use futures_util::future::BoxFuture;
use openless_core::{
    ports::CapturedTextTarget, BackendError, BackendErrorCode, DictationContext, InsertOutcome,
    InsertWriteResult, SessionId, TextInserter, TextInsertionSession,
};
use std::sync::{
    atomic::{AtomicBool, Ordering},
    Arc, Mutex,
};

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
    /// The field is unchanged, so the route silently dropped the write.
    Missed,
    /// No trustworthy read-back (focus moved, app without AT-SPI, a rewrite).
    Unknown,
}

pub(crate) type Verifier = Arc<dyn Fn(&str) -> WriteVerification + Send + Sync>;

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
        let text = text.to_owned();
        tokio::task::spawn_blocking(move || verify(&text))
            .await
            .unwrap_or(WriteVerification::Unknown)
    }
}
impl TextInsertionSession for Session {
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
                // Only a definite non-write may move to the next route: an
                // explicit `Unsupported`, an unavailable captured target, or a success whose read-back shows the
                // field is still untouched. Anything uncertain stops here so the
                // text can never be inserted twice.
                let unsupported =
                    matches!(&result, Err(e) if e.code == BackendErrorCode::Unsupported
                        || (e.code != BackendErrorCode::OutcomeUnknown && e.is_target_unavailable()));
                let claimed_write = matches!(
                    &result,
                    Ok(InsertOutcome::Inserted | InsertOutcome::PasteSent)
                );
                let missed =
                    claimed_write && this.verified(&text).await == WriteVerification::Missed;
                // After the first streamed chunk the tail already lives in the
                // original field, so a miss may only be reported, never retried.
                let retry = missed && !streamed;
                last = Some((result, missed));
                if last_route || streamed || (!retry && !unsupported) {
                    break;
                }
            }
            let Some((result, missed)) = last else {
                crate::dictation_references::retire(this.session_id);
                return Err(BackendError::new(
                    BackendErrorCode::Unsupported,
                    "No connected insertion backend",
                ));
            };
            if missed {
                crate::dictation_references::retire(this.session_id);
                return Err(BackendError::new(
                    BackendErrorCode::Unsupported,
                    "No insertion route wrote the text; the focused field is unchanged",
                ));
            }
            crate::dictation_references::retire(this.session_id);
            result
        })
    }
    fn cancel(&self) -> BoxFuture<'static, Result<(), BackendError>> {
        self.cancelled.store(true, Ordering::Release);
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
    struct Fake(Option<BackendErrorCode>, Arc<AtomicUsize>);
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
            Box::pin(async move {
                match code {
                    Some(code) => Err(BackendError::new(code, "offline")),
                    None => Ok(InsertOutcome::Inserted),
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
            Ok(InsertOutcome::Inserted)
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
            Some(Arc::new(move |_: &str| {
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
            .map(|code| Arc::new(Fake(*code, calls.clone())) as Arc<dyn TextInsertionSession>)
            .collect();
        (
            Session {
                session_id: SessionId::new(),
                retention: Default::default(),
                sessions,
                verify,
                cancelled: Default::default(),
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
        for code in [BackendErrorCode::InvalidState, BackendErrorCode::OutcomeUnknown] {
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
    async fn silent_miss_falls_back_to_the_next_route() {
        // The first route says "inserted" but the field is untouched; the
        // second route actually writes and the read-back confirms it.
        let script = Scripted::new(
            &[WriteVerification::Missed, WriteVerification::Written],
            WriteVerification::Written,
        );
        let (session, calls) = session(&[None, None, None], script.verifier(), false);
        assert_eq!(
            session.finish("补插".into()).await,
            Ok(InsertOutcome::Inserted)
        );
        assert_eq!(calls.load(Ordering::Relaxed), 2);
    }

    #[tokio::test]
    async fn verified_or_unknown_writes_are_never_duplicated() {
        for verification in [WriteVerification::Written, WriteVerification::Unknown] {
            let script = Scripted::new(&[], verification);
            let (session, calls) = session(&[None, None, None], script.verifier(), false);
            assert_eq!(
                session.finish("text".into()).await,
                Ok(InsertOutcome::Inserted)
            );
            assert_eq!(calls.load(Ordering::Relaxed), 1);
        }
    }

    #[tokio::test]
    async fn streamed_text_is_never_reinserted_by_another_route() {
        // A streamed tail already belongs to the original field: a read-back
        // miss may be reported, but another route must never be tried.
        let script = Scripted::new(&[], WriteVerification::Missed);
        let (session, calls) = session(&[None, None], script.verifier(), true);
        let error = session.finish("streamed".into()).await.unwrap_err();
        assert_eq!(error.code, BackendErrorCode::Unsupported);
        assert_eq!(calls.load(Ordering::Relaxed), 1);
    }

    #[tokio::test]
    async fn last_route_silent_miss_surfaces_a_non_write() {
        let script = Scripted::new(&[], WriteVerification::Missed);
        let (session, calls) = session(&[None], script.verifier(), false);
        let error = session.finish("lost".into()).await.unwrap_err();
        assert_eq!(error.code, BackendErrorCode::Unsupported);
        assert_eq!(calls.load(Ordering::Relaxed), 1);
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
        let script = Scripted::new(&[], WriteVerification::Missed);
        let session = Session {
            session_id: SessionId::new(),
            retention: Default::default(),
            sessions: vec![Arc::new(Copied(calls.clone())) as Arc<dyn TextInsertionSession>],
            verify: script.verifier(),
            cancelled: Default::default(),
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
