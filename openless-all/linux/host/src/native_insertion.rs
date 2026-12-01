//! Prefer a focused fcitx5 ticket; otherwise use an explicitly enabled AT-SPI
//! editable target. No synthetic Ctrl+A/Ctrl+V, IME switching or focus stealing.
use std::sync::{atomic::{AtomicBool, Ordering}, Arc};
use futures_util::future::BoxFuture;
use openless_core::{ports::CapturedTextTarget, BackendError, BackendErrorCode, DictationContext, InsertOutcome, InsertWriteResult, SessionId, TextInserter, TextInsertionSession};
use crate::{Fcitx5TextInserter, text_access::{InsertionTarget, TextAccess}};

pub struct LinuxTextInserter { fcitx: Fcitx5TextInserter, accessibility: Arc<TextAccess> }
impl LinuxTextInserter {
    pub fn new(accessibility: Arc<TextAccess>) -> Self { Self { fcitx: Fcitx5TextInserter::new(false), accessibility } }
}
impl TextInserter for LinuxTextInserter {
    fn enrich_dictation_text(&self, session: SessionId, text: String, duration_ms: u64) -> String {
        crate::dictation_references::enrich(session, text, duration_ms)
    }
    fn dictation_references(&self, session: SessionId) -> Vec<openless_core::dictation_references::Reference> {
        crate::dictation_references::references(session)
    }
    fn capture_target_for_session(&self, session: SessionId) -> Option<CapturedTextTarget> {
        if crate::fcitx5_available() {
            if let Some(target) = self.fcitx.capture_target_for_session(session) { return Some(target); }
        }
        if let Ok(target) = self.accessibility.capture_insertion() {
            let target = Arc::new(target);
            return Some(CapturedTextTarget { inserter: Arc::new(FrozenInserter(Some(target.clone()))), host_context: target });
        }
        // Neither Fcitx5 nor AT-SPI captured a direct target: still capture the
        // active front-app identity (Hyprland / Sway / X11) so automatic app
        // style routing continues working alongside clipboard fallback delivery.
        let app = crate::active_window::detect_active_input_app()?;
        Some(CapturedTextTarget {
            inserter: Arc::new(FrozenInserter(None)),
            host_context: Arc::new(ActiveAppFallbackContext(app)),
        })
    }
    fn begin(&self, session: SessionId, context: Arc<DictationContext>) -> BoxFuture<'static, Result<Arc<dyn TextInsertionSession>, BackendError>> {
        // Core already attempted capture. Never query current focus a second time.
        let _ = (session, context);
        Box::pin(async { Ok(Arc::new(AccessibilitySession { target: None, closed: Arc::new(AtomicBool::new(false)), finished: Arc::new(AtomicBool::new(false)) }) as Arc<dyn TextInsertionSession>) })
    }
}
struct ActiveAppFallbackContext(openless_core::app_style_routing::InputApp);
impl openless_core::ports::HostContextAdapter for ActiveAppFallbackContext {
    fn input_app(&self) -> Option<openless_core::app_style_routing::InputApp> {
        Some(self.0.clone())
    }
    fn capture(&self, _include_cursor: bool) -> BoxFuture<'static, Result<openless_core::HostContextCapture, BackendError>> {
        let front_app = Some(self.0.name.clone());
        Box::pin(async move { Ok(openless_core::HostContextCapture { front_app, cursor_context: None }) })
    }
}
struct FrozenInserter(Option<Arc<InsertionTarget>>);
impl TextInserter for FrozenInserter {
    fn enrich_dictation_text(&self, session: SessionId, text: String, duration_ms: u64) -> String {
        crate::dictation_references::enrich(session, text, duration_ms)
    }
    fn dictation_references(&self, session: SessionId) -> Vec<openless_core::dictation_references::Reference> {
        crate::dictation_references::references(session)
    }
    fn begin(&self, _: SessionId, _: Arc<DictationContext>) -> BoxFuture<'static, Result<Arc<dyn TextInsertionSession>, BackendError>> {
        let target = self.0.clone();
        Box::pin(async move { Ok(Arc::new(AccessibilitySession { target, closed: Arc::new(AtomicBool::new(false)), finished: Arc::new(AtomicBool::new(false)) }) as Arc<dyn TextInsertionSession>) })
    }
}
struct AccessibilitySession { target: Option<Arc<InsertionTarget>>, closed: Arc<AtomicBool>, finished: Arc<AtomicBool> }
impl TextInsertionSession for AccessibilitySession {
    fn supports_streaming(&self) -> bool { false }
    fn write(&self, _: String) -> BoxFuture<'static, Result<InsertWriteResult, BackendError>> {
        Box::pin(async { Ok(InsertWriteResult { written_chars: 0 }) })
    }
    fn copy(&self, text: String) -> BoxFuture<'static, Result<(), BackendError>> {
        Box::pin(async move {
            tokio::task::spawn_blocking(move || crate::clipboard_fallback::copy_to_system_clipboard(&text))
                .await
                .map_err(|_| BackendError::new(BackendErrorCode::Platform, "Clipboard fallback task failed"))??;
            Ok(())
        })
    }
    fn finish(&self, text: String) -> BoxFuture<'static, Result<InsertOutcome, BackendError>> {
        let target = self.target.clone(); let closed = self.closed.clone(); let finished = self.finished.clone();
        Box::pin(async move {
            if closed.load(Ordering::Acquire) || finished.swap(true, Ordering::AcqRel) { return Err(BackendError::new(BackendErrorCode::Cancelled, "Insertion target is closed")); }
            if let Some(target) = target {
                tokio::task::spawn_blocking(move || target.insert(&text, &closed)).await
                    .map_err(|_| BackendError::new(BackendErrorCode::Platform, "AT-SPI insertion task failed"))??;
                return Ok(InsertOutcome::Inserted);
            }
            // No direct Fcitx5 or AT-SPI target was captured (e.g. GNOME/IBus,
            // terminal, or non-AT-SPI app): fall back safely to the session
            // clipboard (wl-copy / xclip / xsel / running Fcitx5) without
            // stealing focus or sending synthetic keystrokes.
            tokio::task::spawn_blocking(move || crate::clipboard_fallback::copy_to_system_clipboard(&text))
                .await
                .map_err(|_| BackendError::new(BackendErrorCode::Platform, "Clipboard fallback task failed"))??;
            Ok(InsertOutcome::CopiedFallback)
        })
    }
    fn cancel(&self) -> BoxFuture<'static, Result<(), BackendError>> {
        self.closed.store(true, Ordering::Release); Box::pin(async { Ok(()) })
    }
}
