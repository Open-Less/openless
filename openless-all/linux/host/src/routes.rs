use futures_util::future::BoxFuture;
use openless_core::{
    ports::CapturedTextTarget, BackendError, BackendErrorCode, DictationContext, InsertOutcome,
    InsertWriteResult, SessionId, TextInserter, TextInsertionSession,
};
use std::sync::{
    atomic::{AtomicBool, Ordering},
    Arc,
};

pub(crate) fn probe_all<'a, T>(probes: Vec<Box<dyn FnOnce() -> Option<T> + 'a>>) -> Vec<T> {
    probes.into_iter().filter_map(|probe| probe()).collect()
}

struct Routes(Vec<Arc<dyn TextInserter>>);
pub(crate) fn bind(targets: Vec<CapturedTextTarget>) -> Option<CapturedTextTarget> {
    let mut targets = targets.into_iter();
    let mut primary = targets.next()?;
    if targets.len() > 0 {
        let mut routes = vec![primary.inserter];
        routes.extend(targets.map(|t| t.inserter));
        primary.inserter = Arc::new(Routes(routes));
    }
    Some(primary)
}

impl TextInserter for Routes {
    fn enrich_dictation_text(&self, id: SessionId, text: String, ms: u64) -> String {
        self.0[0].enrich_dictation_text(id, text, ms)
    }
    fn dictation_references(
        &self,
        id: SessionId,
    ) -> Vec<openless_core::dictation_references::Reference> {
        self.0[0].dictation_references(id)
    }
    fn begin(
        &self,
        id: SessionId,
        context: Arc<DictationContext>,
    ) -> BoxFuture<'static, Result<Arc<dyn TextInsertionSession>, BackendError>> {
        let routes = self.0.clone();
        Box::pin(async move {
            let mut sessions = Vec::new();
            for route in routes {
                match route.begin(id, context.clone()).await {
                    Ok(session) => sessions.push(session),
                    Err(e) if e.code == BackendErrorCode::Unsupported => continue,
                    Err(e) => return Err(e),
                }
            }
            if sessions.is_empty() {
                return Err(BackendError::new(
                    BackendErrorCode::Unsupported,
                    "No connected insertion backend",
                ));
            }
            Ok(Arc::new(Session {
                sessions,
                cancelled: Default::default(),
                finished: Default::default(),
                streamed: Default::default(),
            }) as Arc<dyn TextInsertionSession>)
        })
    }
}

#[derive(Clone)]
struct Session {
    sessions: Vec<Arc<dyn TextInsertionSession>>,
    cancelled: Arc<AtomicBool>,
    finished: Arc<AtomicBool>,
    streamed: Arc<AtomicBool>,
}
impl TextInsertionSession for Session {
    fn supports_streaming(&self) -> bool {
        self.sessions[0].supports_streaming()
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
                // Only retry a definite non-write, never revocation or lost acknowledgement.
                if index + 1 == this.sessions.len()
                    || this.streamed.load(Ordering::Acquire)
                    || !matches!(&result, Err(e) if e.code == BackendErrorCode::Unsupported)
                {
                    return result;
                }
            }
            unreachable!("nonempty session list")
        })
    }
    fn cancel(&self) -> BoxFuture<'static, Result<(), BackendError>> {
        self.cancelled.store(true, Ordering::Release);
        let sessions = self.sessions.clone();
        Box::pin(async move {
            let mut result = Ok(());
            for session in sessions {
                result = result.and(session.cancel().await);
            }
            result
        })
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::sync::atomic::AtomicUsize;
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
            let code = self.0.clone();
            Box::pin(async move {
                match code {
                    Some(code) => Err(BackendError::new(code, "offline")),
                    None => Ok(InsertOutcome::Inserted),
                }
            })
        }
    }
    #[tokio::test]
    async fn failed_primary_falls_back_only_on_known_non_write() {
        for (code, expected) in [
            (BackendErrorCode::Unsupported, 2),
            (BackendErrorCode::OutcomeUnknown, 1),
            (BackendErrorCode::Cancelled, 1),
        ] {
            let calls = Arc::new(AtomicUsize::new(0));
            let session = Session {
                sessions: vec![
                    Arc::new(Fake(Some(code), calls.clone())),
                    Arc::new(Fake(None, calls.clone())),
                    Arc::new(Fake(None, calls.clone())),
                ],
                cancelled: Default::default(),
                finished: Default::default(),
                streamed: Default::default(),
            };
            assert_eq!(session.finish("text".into()).await.is_ok(), expected == 2);
            assert_eq!(calls.load(Ordering::Relaxed), expected);
        }
    }
}
