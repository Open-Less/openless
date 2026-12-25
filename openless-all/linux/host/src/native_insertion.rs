use crate::{
    text_access::{InsertionTarget, TextAccess},
    Fcitx5TextInserter,
};
use futures_util::future::BoxFuture;
use openless_core::{
    ports::CapturedTextTarget, BackendError, BackendErrorCode, DictationContext, InsertOutcome,
    InsertWriteResult, LinuxInsertionBackend, SessionId, TextInserter, TextInsertionSession,
};
use std::sync::{
    atomic::{AtomicBool, Ordering},
    Arc, RwLock,
};

/// Live, user-reorderable insertion-backend priority. Updated whenever
/// preferences change (`PreferencesChanged` listener in the Linux runtime);
/// `capture_target_for_session` re-reads it on every dictation so a drag in
/// Settings takes effect on the next insertion without a restart.
#[derive(Clone, Default)]
pub struct InsertionBackendPriorityHandle {
    inner: Arc<RwLock<Vec<LinuxInsertionBackend>>>,
}
impl InsertionBackendPriorityHandle {
    pub fn new(initial: Vec<LinuxInsertionBackend>) -> Self {
        Self {
            inner: Arc::new(RwLock::new(
                openless_core::normalize_linux_insertion_backend_priority(&initial),
            )),
        }
    }
    pub fn set(&self, priority: &[LinuxInsertionBackend]) {
        if let Ok(mut guard) = self.inner.write() {
            *guard = openless_core::normalize_linux_insertion_backend_priority(priority);
        }
    }
    pub fn get(&self) -> Vec<LinuxInsertionBackend> {
        let saved = self.inner
            .read()
            .map(|guard| {
                openless_core::normalize_linux_insertion_backend_priority(&guard)
            })
            .unwrap_or_else(|_| openless_core::default_linux_insertion_backend_priority());
        crate::backend_options::ordered("insertion", saved, |b| b.id())
    }
}

use crate::routes;
pub struct LinuxTextInserter {
    fcitx: Fcitx5TextInserter,
    accessibility: Arc<TextAccess>,
    priority: InsertionBackendPriorityHandle,
}
impl LinuxTextInserter {
    pub fn new(accessibility: Arc<TextAccess>) -> Self {
        Self::with_priority(
            accessibility,
            InsertionBackendPriorityHandle::default(),
        )
    }
    pub fn with_priority(
        accessibility: Arc<TextAccess>,
        priority: InsertionBackendPriorityHandle,
    ) -> Self {
        Self {
            fcitx: Fcitx5TextInserter::new(false),
            accessibility,
            priority,
        }
    }
    pub fn priority_handle(&self) -> InsertionBackendPriorityHandle {
        self.priority.clone()
    }
}
// Synthetic paste overwrites the clipboard before dispatch. A saved priority
// from an earlier release is not consent; require an explicit opt-in as well.
fn insertion_routes(
    priority: Vec<LinuxInsertionBackend>,
    allow_paste: bool,
) -> impl Iterator<Item = LinuxInsertionBackend> {
    priority.into_iter().enumerate().filter_map(move |(index, backend)| {
        ((allow_paste && index == 0) || backend != LinuxInsertionBackend::SyntheticCtrlV)
            .then_some(backend)
    })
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
            .map(|(target, writable)| (Arc::new(target), writable));
        let verify: Option<routes::Verifier> = accessible.clone().map(|(target, _)| {
            Arc::new(move |text: &str, stop: &dyn Fn() -> bool| target.verify(text, stop))
                as routes::Verifier
        });
        // A read-only verification capability must never add a write route.
        let accessible_target = accessible
            .filter(|(_, writable)| *writable)
            .map(|(target, _)| CapturedTextTarget {
                inserter: Arc::new(FrozenInserter(Some(target.clone()))),
                host_context: target,
            });
        let accessible_target = std::sync::Arc::new(std::sync::Mutex::new(accessible_target));
        // Insertion priority is the user's drag-reordered
        // `linuxInsertionBackendPriority` (default: fcitx5 ->
        // KDE/RemoteDesktop keyboard -> AT-SPI -> IBus).
        // AT-SPI is still captured first (above) purely as the read-back
        // verifier; its *write* position follows the configured order.
        // RemoteDesktop capture is probed at most once per dictation.
        let fcitx = self.fcitx.clone();
        let accessibility = self.accessibility.clone();
        let mut probes: Vec<routes::Probe<'_, CapturedTextTarget>> = Vec::with_capacity(5);
        let allow_paste = std::env::var("OPENLESS_LINUX_ALLOW_SYNTHETIC_PASTE").as_deref() == Ok("1");
        for backend in insertion_routes(self.priority.get(), allow_paste) {
            match backend {
                LinuxInsertionBackend::Fcitx5 => {
                    let fcitx = fcitx.clone();
                    probes.push(Box::new(move || fcitx.capture_target_for_session(session)));
                }
                LinuxInsertionBackend::RemoteDesktop => {
                    let accessibility = accessibility.clone();
                    probes.push(Box::new(move || {
                        crate::remote_desktop::capture(&accessibility)
                    }));
                }
                LinuxInsertionBackend::AtSpi => {
                    let accessible_target = accessible_target.clone();
                    probes.push(Box::new(move || {
                        accessible_target.lock().ok().and_then(|mut guard| guard.take())
                    }));
                }
                LinuxInsertionBackend::Ibus => {
                    probes.push(Box::new(crate::ibus::capture));
                }
                LinuxInsertionBackend::SyntheticCtrlV => {
                    let accessibility = accessibility.clone();
                    probes.push(Box::new(move || {
                        crate::remote_desktop::capture_synthetic_paste(&accessibility)
                    }));
                }
            }
        }
        let targets = routes::probe_all(probes);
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
            Ok(Arc::new(AccessibilitySession::new(None, false)) as Arc<dyn TextInsertionSession>)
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
        context: Arc<DictationContext>,
    ) -> BoxFuture<'static, Result<Arc<dyn TextInsertionSession>, BackendError>> {
        let target = self.0.clone();
        Box::pin(async move {
            Ok(Arc::new(AccessibilitySession::new(target, context.insertion.insert_at_current_cursor)) as Arc<dyn TextInsertionSession>)
        })
    }
}
#[derive(Clone)]
struct AccessibilitySession {
    follow_cursor: bool,
    target: Option<Arc<InsertionTarget>>,
    closed: Arc<AtomicBool>,
    finished: Arc<AtomicBool>,
    delivery: Arc<tokio::sync::Mutex<Option<BackendError>>>,
}
impl AccessibilitySession {
    fn new(target: Option<Arc<InsertionTarget>>, follow_cursor: bool) -> Self {
        Self {
            follow_cursor,
            target,
            closed: Arc::default(),
            finished: Arc::default(),
            delivery: Arc::default(),
        }
    }
    async fn deliver(&self, text: String) -> Result<InsertOutcome, BackendError> {
        if let Some(target) = self.target.clone() {
            let closed = self.closed.clone();
            let follow = self.follow_cursor;
            tokio::task::spawn_blocking(move || target.insert(&text, &closed, follow))
                .await
                .map_err(|_| {
                    BackendError::new(
                        BackendErrorCode::OutcomeUnknown,
                        "AT-SPI write result is unknown; inspect the original field",
                    )
                })??;
            return Ok(InsertOutcome::Inserted);
        }
        Err(BackendError::new(
            BackendErrorCode::Unsupported,
            "No writable input target; clipboard unchanged",
        ))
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

#[cfg(test)]
mod tests {
    use super::*;
    use openless_core::LinuxInsertionBackend as Backend;

    #[test]
    fn priority_handle_normalizes_and_updates_live() {
        let handle = InsertionBackendPriorityHandle::new(vec![Backend::Ibus, Backend::Ibus]);
        assert_eq!(
            handle.get(),
            vec![
                Backend::Ibus,
                Backend::Fcitx5,
                Backend::AtSpi,
                Backend::RemoteDesktop,
                Backend::SyntheticCtrlV,
            ]
        );
        handle.set(&[
            Backend::SyntheticCtrlV,
            Backend::AtSpi,
            Backend::Ibus,
            Backend::RemoteDesktop,
            Backend::Fcitx5,
        ]);
        assert_eq!(handle.get()[0], Backend::SyntheticCtrlV);
        assert_eq!(handle.get().len(), 5);
    }

    #[tokio::test]
    async fn missing_target_is_a_non_write_not_a_clipboard_operation() {
        let session = AccessibilitySession::new(None, true);
        let error = session.finish("不要覆盖剪贴板".into()).await.unwrap_err();
        assert_eq!(error.code, BackendErrorCode::Unsupported);
        assert!(!error.is_target_unavailable());
    }

    #[tokio::test]
    async fn unsupported_no_writable_target_does_not_write_clipboard() {
        let session = AccessibilitySession::new(None, true);
        let error = session.finish("不得写剪贴板 transcript-295".into()).await.unwrap_err();
        assert_eq!(error.code, BackendErrorCode::Unsupported);
        assert!(error.message.contains("No writable input target"));
        assert!(error.message.contains("clipboard unchanged"));
        assert!(!error.message.contains("不得写剪贴板"));
    }

    #[test]
    fn synthetic_paste_is_never_an_automatic_fallback() {
        let priority = InsertionBackendPriorityHandle::default();
        assert!(!insertion_routes(priority.get(), false).any(|b| b == Backend::SyntheticCtrlV));
        assert!(!insertion_routes(priority.get(), true).any(|b| b == Backend::SyntheticCtrlV));
        priority.set(&[Backend::SyntheticCtrlV]);
        assert!(!insertion_routes(priority.get(), false).any(|b| b == Backend::SyntheticCtrlV));
        assert_eq!(insertion_routes(priority.get(), true).next(), Some(Backend::SyntheticCtrlV));
    }

    #[test]
    fn priority_handle_default_is_historical_order() {
        let handle = InsertionBackendPriorityHandle::default();
        assert_eq!(
            handle.get(),
            openless_core::default_linux_insertion_backend_priority()
        );
    }
}
