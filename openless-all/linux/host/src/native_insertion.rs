//! Prefer a focused fcitx5 ticket; otherwise use an explicitly enabled AT-SPI
//! editable target. No synthetic Ctrl+A/Ctrl+V, IME switching or focus stealing.
use crate::{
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

// Do not let a failed Fcitx capture redirect output into another IME's
// retained context. A readable AT-SPI proof is independent; a second IME is not.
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
    fcitx: Fcitx5TextInserter,
    accessibility: Arc<TextAccess>,
}
impl LinuxTextInserter {
    pub fn new(accessibility: Arc<TextAccess>) -> Self {
        Self {
            fcitx: Fcitx5TextInserter::new(false),
            accessibility,
        }
    }
}
impl TextInserter for LinuxTextInserter {
    fn enrich_dictation_text(&self, session: SessionId, text: String, duration_ms: u64) -> String {
        crate::dictation_references::enrich(session, text, duration_ms)
    }
    fn dictation_references(
        &self,
        session: SessionId,
    ) -> Vec<openless_core::dictation_references::Reference> {
        crate::dictation_references::references(session)
    }
    fn capture_target_for_session(&self, session: SessionId) -> Option<CapturedTextTarget> {
        let fcitx_ready = crate::fcitx5_available();
        if fcitx_ready {
            if let Some(target) = self.fcitx.capture_target_for_session(session) {
                return Some(target);
            }
        }
        if let Ok(target) = self.accessibility.capture_insertion() {
            let target = Arc::new(target);
            return Some(CapturedTextTarget {
                inserter: Arc::new(FrozenInserter(Some(target.clone()))),
                host_context: target,
            });
        }
        // IBus is usable only when our explicitly registered engine owns a
        // verified input context. A running daemon alone is not a write grant.
        if let Some(target) = second_ime(fcitx_ready,crate::ibus::capture) { return Some(target); }
        // Authorized Portal keyboard input is last, and still needs a live
        // readable AT-SPI field proof; a session grant alone is never focus.
        if let Some(target) = crate::remote_desktop::capture(&self.accessibility) { return Some(target); }
        // Neither Fcitx5 nor AT-SPI/IBus captured a direct target: still capture the
        // active front-app identity (Hyprland / Sway / X11) so automatic app
        // style routing continues working alongside clipboard fallback delivery.
        let app = crate::active_window::active_input_app(&self.accessibility)?;
        Some(CapturedTextTarget {
            inserter: Arc::new(FrozenInserter(None)),
            host_context: Arc::new(ActiveAppFallbackContext(app)),
        })
    }
    fn begin(
        &self,
        session: SessionId,
        context: Arc<DictationContext>,
    ) -> BoxFuture<'static, Result<Arc<dyn TextInsertionSession>, BackendError>> {
        // Core already attempted capture. Never query current focus a second time.
        let _ = (session, context);
        Box::pin(async {
            Ok(Arc::new(AccessibilitySession::new(None)) as Arc<dyn TextInsertionSession>)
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
struct FrozenInserter(Option<Arc<InsertionTarget>>);
impl TextInserter for FrozenInserter {
    fn enrich_dictation_text(&self, session: SessionId, text: String, duration_ms: u64) -> String {
        crate::dictation_references::enrich(session, text, duration_ms)
    }
    fn dictation_references(
        &self,
        session: SessionId,
    ) -> Vec<openless_core::dictation_references::Reference> {
        crate::dictation_references::references(session)
    }
    fn begin(
        &self,
        _: SessionId,
        _: Arc<DictationContext>,
    ) -> BoxFuture<'static, Result<Arc<dyn TextInsertionSession>, BackendError>> {
        let target = self.0.clone();
        Box::pin(async move {
            Ok(Arc::new(AccessibilitySession::new(target)) as Arc<dyn TextInsertionSession>)
        })
    }
}
#[derive(Clone)]
struct AccessibilitySession {
    target: Option<Arc<InsertionTarget>>,
    closed: Arc<AtomicBool>,
    finished: Arc<AtomicBool>,
    delivery: Arc<tokio::sync::Mutex<Option<BackendError>>>,
}
impl AccessibilitySession {
    fn new(target: Option<Arc<InsertionTarget>>) -> Self {
        Self {
            target,
            closed: Arc::default(),
            finished: Arc::default(),
            delivery: Arc::default(),
        }
    }
    async fn deliver(&self, text: String) -> Result<InsertOutcome, BackendError> {
        if let Some(target) = self.target.clone() {
            let closed = self.closed.clone();
            tokio::task::spawn_blocking(move || target.insert(&text, &closed))
                .await
                .map_err(|_| {
                    BackendError::new(
                        BackendErrorCode::OutcomeUnknown,
                        "AT-SPI write result is unknown; inspect the original field",
                    )
                })??;
            return Ok(InsertOutcome::Inserted);
        }
        // No native write was dispatched: clipboard fallback cannot duplicate it.
        self.copy_text(text).await?;
        Ok(InsertOutcome::CopiedFallback)
    }
    async fn copy_text(&self, text: String) -> Result<(), BackendError> {
        let closed = self.closed.clone();
        tokio::task::spawn_blocking(move || {
            if closed.load(Ordering::Acquire) {
                return Err(BackendError::new(BackendErrorCode::Cancelled, "Insertion target is closed"));
            }
            crate::clipboard_fallback::copy_to_system_clipboard(&text)
        })
        .await
        .map_err(|_| {
            BackendError::new(
                BackendErrorCode::OutcomeUnknown,
                "Clipboard write result is unknown",
            )
        })??;
        Ok(())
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
            let result = session.copy_text(text).await;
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
    fn cancel(&self) -> BoxFuture<'static, Result<(), BackendError>> {
        self.closed.store(true, Ordering::Release);
        Box::pin(async { Ok(()) })
    }
}
