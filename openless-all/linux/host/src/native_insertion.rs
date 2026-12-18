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

use crate::routes;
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
        // Capture the AT-SPI field before building the routes so the same
        // target can also serve as the read-back verifier. The verifier never
        // writes; it only proves whether a route that claimed success actually
        // reached the field.
        let accessible = self
            .accessibility
            .capture_insertion()
            .ok()
            .map(Arc::new);
        let verify: Option<routes::Verifier> = accessible.clone().map(|target| {
            Arc::new(move |text: &str| target.verify(text)) as routes::Verifier
        });
        let accessible_target = accessible.map(|target| CapturedTextTarget {
            inserter: Arc::new(FrozenInserter(Some(target.clone()))),
            host_context: target,
        });
        // Confirmed insertion priority: fcitx5 -> KDE/RemoteDesktop keyboard
        // -> AT-SPI -> IBus -> synthetic Ctrl+V (clipboard + portal keysym).
        // AT-SPI is still captured first (above) purely as the read-back
        // verifier; its position as a *write* route is third.
        let targets = routes::probe_all(vec![
            Box::new(|| self.fcitx.capture_target_for_session(session)),
            Box::new(|| crate::remote_desktop::capture(&self.accessibility)),
            Box::new(move || accessible_target),
            Box::new(|| crate::ibus::capture()),
            Box::new(|| crate::remote_desktop::capture_synthetic_paste(&self.accessibility)),
        ]);
        if let Some(target) = routes::bind(targets, verify) {
            return Some(target);
        }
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
        self.copy_text(text).await?;
        Ok(InsertOutcome::CopiedFallback)
    }
    async fn copy_text(&self, text: String) -> Result<(), BackendError> {
        tokio::task::spawn_blocking(move || {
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
