use crate::{
    dictation_references::Registry,
    text_access::{InsertionTarget, TextAccess},
    Fcitx5TextInserter,
};
use futures_util::future::BoxFuture;
use openless_core::{
    ports::CapturedTextTarget, BackendError, BackendErrorCode, DictationContext, InsertOutcome,
    InsertWriteResult, SessionId, TextInserter, TextInsertionSession,
};
use std::sync::{
    atomic::{AtomicBool, Ordering},
    Arc,
};

fn second_ime<T>(fcitx_ready: bool, capture: impl FnOnce() -> Option<T>) -> Option<T> {
    if fcitx_ready { None } else { capture() }
}
#[cfg(test)]
mod arbitration_tests {
    #[test]
    fn two_input_managers_never_compete_for_one_commit() {
        assert_eq!(super::second_ime::<()>(true,||panic!("must not capture another IME")),None);
        assert_eq!(super::second_ime(false,||Some("ibus")),Some("ibus"));
    }
}
pub struct LinuxTextInserter {
    references: Registry,
    clipboard: crate::LinuxClipboard,
    fcitx: Fcitx5TextInserter,
    accessibility: Arc<TextAccess>,
}
impl LinuxTextInserter {
    pub fn new(
        accessibility: Arc<TextAccess>,
        clipboard: crate::LinuxClipboard,
        references: Registry,
    ) -> Self {
        Self {
            fcitx: Fcitx5TextInserter::with_text_access(
                accessibility.clone(),
                clipboard.clone(),
                references.clone(),
            ),
            clipboard,
            references,
            accessibility,
        }
    }
}
impl TextInserter for LinuxTextInserter {
    fn enrich_dictation_text(&self, session: SessionId, text: String, duration_ms: u64) -> String {
        self.references.enrich(session, text, duration_ms)
    }
    fn dictation_references(
        &self,
        session: SessionId,
    ) -> Vec<openless_core::dictation_references::Reference> {
        self.references.references(session)
    }
    fn discard_unpublished_references(&self, id: SessionId) -> BoxFuture<'static, ()> {
        self.references.discard_unpublished(id)
    }
    fn capture_target_for_session(&self, session: SessionId) -> Option<CapturedTextTarget> {
        let fcitx_ready = crate::fcitx5_available();
        if fcitx_ready {
            if let Some(target) = self.fcitx.capture_target_for_session(session) {
                return Some(target);
            }
        }
        match self.accessibility.capture_insertion() {
            Ok(target) => {
                log::debug!("[text-target] froze editable field");
                let target = Arc::new(target);
                return Some(CapturedTextTarget {
                    inserter: Arc::new(FrozenInserter {
                        target: Some(target.clone()),
                        clipboard: self.clipboard.clone(),
                        references: self.references.clone(),
                    }),
                    host_context: target,
                });
            }
            Err(error) if error.code == BackendErrorCode::PermissionDenied => {
                return Some(openless_core::text_delivery::refused_target(error));
            }
            Err(error) => log::debug!("[text-target] no frozen field: {:?}", error.code),
        }
        if let Some(target) =
            second_ime(fcitx_ready, || crate::ibus::capture(self.clipboard.clone()))
        {
            return Some(target);
        }
        if let Some(target) =
            crate::remote_desktop::capture(&self.accessibility, self.clipboard.clone())
        {
            return Some(target);
        }
        let app = crate::active_window::active_input_app(&self.accessibility)?;
        Some(CapturedTextTarget {
            inserter: Arc::new(FrozenInserter {
                target: None,
                clipboard: self.clipboard.clone(),
                references: self.references.clone(),
            }),
            host_context: Arc::new(ActiveAppFallbackContext(app)),
        })
    }
    fn begin(
        &self,
        session: SessionId,
        context: Arc<DictationContext>,
    ) -> BoxFuture<'static, Result<Arc<dyn TextInsertionSession>, BackendError>> {
        let _ = (session, context);
        let clipboard = self.clipboard.clone();
        Box::pin(async move {
            Ok(Arc::new(AccessibilitySession::new(None, clipboard))
                as Arc<dyn TextInsertionSession>)
        })
    }
}
struct ActiveAppFallbackContext(openless_core::app_style_routing::InputApp);
impl openless_core::ports::HostContextAdapter for ActiveAppFallbackContext {
    fn input_app(&self) -> Option<openless_core::app_style_routing::InputApp> {
        Some(self.0.clone())
    }
    fn capture(
        &self,
        _include_cursor: bool,
    ) -> BoxFuture<'static, Result<openless_core::HostContextCapture, BackendError>> {
        let front_app = Some(self.0.name.clone());
        Box::pin(async move {
            Ok(openless_core::HostContextCapture {
                front_app,
                cursor_context: None,
            })
        })
    }
}
struct FrozenInserter {
    target: Option<Arc<InsertionTarget>>,
    clipboard: crate::LinuxClipboard,
    references: Registry,
}
impl TextInserter for FrozenInserter {
    fn enrich_dictation_text(&self, session: SessionId, text: String, duration_ms: u64) -> String {
        self.references.enrich(session, text, duration_ms)
    }
    fn dictation_references(
        &self,
        session: SessionId,
    ) -> Vec<openless_core::dictation_references::Reference> {
        self.references.references(session)
    }
    fn begin(
        &self,
        _: SessionId,
        _: Arc<DictationContext>,
    ) -> BoxFuture<'static, Result<Arc<dyn TextInsertionSession>, BackendError>> {
        let target = self.target.clone();
        let clipboard = self.clipboard.clone();
        Box::pin(async move {
            Ok(Arc::new(AccessibilitySession::new(target, clipboard))
                as Arc<dyn TextInsertionSession>)
        })
    }
}
#[derive(Clone)]
struct AccessibilitySession {
    clipboard: crate::clipboard::DictationClipboard,
    target: Option<Arc<InsertionTarget>>,
    closed: Arc<AtomicBool>,
    finished: Arc<AtomicBool>,
    delivery: Arc<tokio::sync::Mutex<Option<BackendError>>>,
}
impl AccessibilitySession {
    fn new(target: Option<Arc<InsertionTarget>>, clipboard: crate::LinuxClipboard) -> Self {
        Self {
            target,
            clipboard: clipboard.for_dictation(),
            closed: Arc::default(),
            finished: Arc::default(),
            delivery: Arc::default(),
        }
    }
    async fn deliver(&self, text: String) -> Result<InsertOutcome, BackendError> {
        let result = if let Some(target) = self.target.clone() {
            let closed = self.closed.clone();
            let insertion_text = text.clone();
            tokio::task::spawn_blocking(move || target.insert(&insertion_text, &closed))
                .await
                .map_err(|_| {
                    BackendError::new(
                        BackendErrorCode::OutcomeUnknown,
                        "AT-SPI write result is unknown; inspect the original field",
                    )
                })?
                .map(|()| InsertOutcome::Inserted)
        } else {
            Err(BackendError::new(
                BackendErrorCode::Unsupported,
                "no captured text target",
            ))
        };
        openless_core::text_delivery::recover_rejected(
            result,
            !self.closed.load(Ordering::Acquire),
            || {
                self.clipboard
                    .clone()
                    .recover_text(text, self.closed.clone())
            },
        )
        .await
    }
}
fn unacknowledged() -> BackendError {
    BackendError::new(
        BackendErrorCode::OutcomeUnknown,
        "Write acknowledgement not received; inspect the original application",
    )
}
impl TextInsertionSession for AccessibilitySession {
    fn supports_streaming(&self) -> bool {
        false
    }
    fn write(&self, _: String) -> BoxFuture<'static, Result<InsertWriteResult, BackendError>> {
        Box::pin(async { Ok(InsertWriteResult { written_chars: 0 }) })
    }
    fn copy(&self, text: String) -> BoxFuture<'static, Result<(), BackendError>> {
        let session = self.clone();
        Box::pin(async move {
            let mut delivery = session.delivery.lock().await;
            if let Some(error) = delivery.as_ref() {
                return Err(error.clone());
            }
            *delivery = Some(unacknowledged());
            let result = session
                .clipboard
                .clone()
                .recover_text(text, session.closed.clone())
                .await;
            *delivery = result
                .as_ref()
                .err()
                .filter(|error| error.code == BackendErrorCode::OutcomeUnknown)
                .cloned();
            result
        })
    }
    fn finish(&self, text: String) -> BoxFuture<'static, Result<InsertOutcome, BackendError>> {
        let session = self.clone();
        Box::pin(async move {
            let mut delivery = session.delivery.lock().await;
            if let Some(error) = delivery.as_ref() {
                return Err(error.clone());
            }
            if session.closed.load(Ordering::Acquire)
                || session.finished.swap(true, Ordering::AcqRel)
            {
                return Err(BackendError::new(
                    BackendErrorCode::Cancelled,
                    "Insertion target is closed",
                ));
            }
            *delivery = Some(unacknowledged());
            let result = session.deliver(text).await;
            *delivery = result
                .as_ref()
                .err()
                .filter(|error| error.code == BackendErrorCode::OutcomeUnknown)
                .cloned();
            result
        })
    }
    fn request_cancel(&self) {
        self.closed.store(true, Ordering::Release);
    }
    fn cancel(&self) -> BoxFuture<'static, Result<(), BackendError>> {
        self.closed.store(true, Ordering::Release);
        Box::pin(async { Ok(()) })
    }
}
