use std::sync::{Arc, LazyLock, Mutex, RwLock};

use futures_util::future::BoxFuture;
use openless_core::{
    BackendError, BackendErrorCode, InsertOutcome, LinuxSelectionBackend, SelectionCapture,
    SelectionRuntimeAdapter, SessionId, default_linux_selection_backend_priority,
    normalize_linux_selection_backend_priority,
};

/// Live, user-reorderable selected-text source priority. Updated by the Linux
/// runtime whenever preferences change; every selection capture follows the
/// stored order (default: fcitx5 -> AT-SPI2 -> foreign-toplevel -> PRIMARY).
#[derive(Clone)]
pub struct SelectionBackendPriorityHandle {
    inner: Arc<RwLock<Vec<LinuxSelectionBackend>>>,
}
impl Default for SelectionBackendPriorityHandle {
    fn default() -> Self {
        Self {
            inner: Arc::new(RwLock::new(default_linux_selection_backend_priority())),
        }
    }
}
impl SelectionBackendPriorityHandle {
    pub fn new(initial: Vec<LinuxSelectionBackend>) -> Self {
        Self {
            inner: Arc::new(RwLock::new(normalize_linux_selection_backend_priority(
                &initial,
            ))),
        }
    }
    pub fn set(&self, priority: &[LinuxSelectionBackend]) {
        if let Ok(mut guard) = self.inner.write() {
            *guard = normalize_linux_selection_backend_priority(priority);
        }
    }
    pub fn get(&self) -> Vec<LinuxSelectionBackend> {
        self.inner
            .read()
            .map(|guard| normalize_linux_selection_backend_priority(&guard))
            .unwrap_or_else(|_| default_linux_selection_backend_priority())
    }
}
static SELECTION_BACKEND_PRIORITY: LazyLock<SelectionBackendPriorityHandle> =
    LazyLock::new(SelectionBackendPriorityHandle::default);

/// Process-wide live selection-source priority handle updated by the runtime
/// when preferences change.
pub fn selection_backend_priority() -> SelectionBackendPriorityHandle {
    SELECTION_BACKEND_PRIORITY.clone()
}

trait LinuxSelectionBridge: Send + Sync + 'static {
    fn transfer_qa_target(&self, _from: SessionId, _to: SessionId) -> Result<(), BackendError> {
        Err(BackendError::new(
            BackendErrorCode::Unsupported,
            "No captured Ask target",
        ))
    }
    fn capture_target(&self, session_id: SessionId) -> Result<String, BackendError>;
    fn apply_target(
        &self,
        session_id: SessionId,
        source: &str,
        replacement: &str,
    ) -> Result<InsertOutcome, BackendError>;
    fn revert_target(&self, session_id: SessionId) -> Result<(), BackendError>;
    fn cancel_target(&self, session_id: SessionId) -> Result<(), BackendError>;
}

enum NativeSelectionKind {
    Fcitx5,
    #[cfg(target_os = "linux")]
    AtSpi(crate::text_access::EditableSelection),
    PrimaryClipboard,
}

struct Fcitx5SelectionBridge {
    require_focus: bool,
    #[cfg(target_os = "linux")]
    text_access: Option<Arc<crate::text_access::TextAccess>>,
    priority: SelectionBackendPriorityHandle,
    active: Mutex<Option<(SessionId, NativeSelectionKind, Option<String>)>>,
}

impl LinuxSelectionBridge for Fcitx5SelectionBridge {
    fn transfer_qa_target(&self, from: SessionId, to: SessionId) -> Result<(), BackendError> {
        let mut active = self.active.lock().unwrap();
        crate::fcitx5::rekey_selection_target(&from.to_string(), &to.to_string())?;
        *active = Some((to, NativeSelectionKind::Fcitx5, None));
        Ok(())
    }

    fn capture_target(&self, session_id: SessionId) -> Result<String, BackendError> {
        for backend in self.priority.get() {
            match backend {
                LinuxSelectionBackend::Fcitx5 => {
                    let fcitx_result = if crate::fcitx5::available() {
                        if self.require_focus {
                            crate::fcitx5::capture_focused_selection_target(&session_id.to_string())
                        } else {
                            crate::fcitx5::capture_selection_target(&session_id.to_string())
                        }
                    } else {
                        Err(BackendError::new(
                            BackendErrorCode::Unsupported,
                            "fcitx5 is unavailable",
                        ))
                    };
                    if let Ok(text) = fcitx_result {
                        if text.trim().is_empty() {
                            continue;
                        }
                        *self.active.lock().unwrap() =
                            Some((session_id, NativeSelectionKind::Fcitx5, None));
                        return Ok(text);
                    }
                }
                LinuxSelectionBackend::AtSpi2 =>
                {
                    #[cfg(target_os = "linux")]
                    if let Some(access) = &self.text_access {
                        if let Ok(selection) = access.capture_selection() {
                            let text = selection.original().to_string();
                            if text.trim().is_empty() {
                                continue;
                            }
                            *self.active.lock().unwrap() =
                                Some((session_id, NativeSelectionKind::AtSpi(selection), None));
                            return Ok(text);
                        }
                    }
                }
                LinuxSelectionBackend::ForeignToplevel => {
                    // Carries no selection text: probing confirms a focused
                    // toplevel exists before later fallback sources; it never
                    // fabricates text.
                    #[cfg(target_os = "linux")]
                    let _ = crate::foreign_toplevel::protocols();
                }
                LinuxSelectionBackend::Primary =>
                {
                    #[cfg(target_os = "linux")]
                    match crate::clipboard_fallback::read_primary_selection() {
                        Ok(Some(text)) if !text.trim().is_empty() => {
                            *self.active.lock().unwrap() =
                                Some((session_id, NativeSelectionKind::PrimaryClipboard, None));
                            return Ok(text);
                        }
                        Err(error) if error.code == BackendErrorCode::PermissionDenied => {
                            return Err(BackendError::new(
                                BackendErrorCode::InvalidArgument,
                                "selectionPolishSecureInputBlocked",
                            ));
                        }
                        _ => {}
                    }
                }
            }
        }
        Err(BackendError::new(
            BackendErrorCode::InvalidArgument,
            "selectionPolishNoSelection",
        ))
    }

    fn apply_target(
        &self,
        session_id: SessionId,
        source: &str,
        replacement: &str,
    ) -> Result<InsertOutcome, BackendError> {
        let mut guard = self.active.lock().unwrap();
        let Some((active_id, kind, applied)) = guard.as_mut() else {
            return Err(BackendError::new(
                BackendErrorCode::Cancelled,
                "the Linux selection target is no longer active",
            ));
        };
        if *active_id != session_id {
            return Err(BackendError::new(
                BackendErrorCode::Cancelled,
                "the Linux selection target is stale",
            ));
        }
        match kind {
            NativeSelectionKind::Fcitx5 => {
                let result = if self.require_focus {
                    crate::fcitx5::apply_focused_selection_target(
                        &session_id.to_string(),
                        source,
                        replacement,
                    )
                    .or_else(|error| {
                        // The target is captured and session-bound. After the user
                        // returns from another app, the focused-only bridge can
                        // reject a stale focus snapshot even though fcitx5 still
                        // owns the same valid target. Retry the ordinary bound
                        // target before declaring insertion unavailable.
                        if error.code == BackendErrorCode::OutcomeUnknown {
                            Err(error)
                        } else {
                            crate::fcitx5::apply_selection_target(
                                &session_id.to_string(),
                                source,
                                replacement,
                            )
                        }
                    })
                } else {
                    crate::fcitx5::apply_selection_target(
                        &session_id.to_string(),
                        source,
                        replacement,
                    )
                };
                match result {
                    Ok(()) => {
                        *applied = Some(replacement.to_string());
                        Ok(InsertOutcome::Inserted)
                    }
                    Err(error) if error.code == BackendErrorCode::OutcomeUnknown => Err(error),
                    Err(_error) => {
                        #[cfg(target_os = "linux")]
                        {
                            crate::clipboard_fallback::copy_to_system_clipboard(replacement)?;
                            *kind = NativeSelectionKind::PrimaryClipboard;
                            *applied = Some(replacement.to_string());
                            Ok(InsertOutcome::CopiedFallback)
                        }
                        #[cfg(not(target_os = "linux"))]
                        {
                            Err(_error)
                        }
                    }
                }
            }
            #[cfg(target_os = "linux")]
            NativeSelectionKind::AtSpi(_) => {
                let result = match kind {
                    NativeSelectionKind::AtSpi(selection) => selection.replace(source, replacement),
                    _ => unreachable!(),
                };
                match result {
                    Ok(()) => {
                        *applied = Some(replacement.to_string());
                        Ok(InsertOutcome::Inserted)
                    }
                    Err(error) if error.code == BackendErrorCode::OutcomeUnknown => Err(error),
                    Err(_) => {
                        crate::clipboard_fallback::copy_to_system_clipboard(replacement)?;
                        *kind = NativeSelectionKind::PrimaryClipboard;
                        *applied = Some(replacement.to_string());
                        Ok(InsertOutcome::CopiedFallback)
                    }
                }
            }
            NativeSelectionKind::PrimaryClipboard => {
                #[cfg(target_os = "linux")]
                {
                    crate::clipboard_fallback::copy_to_system_clipboard(replacement)?;
                    *applied = Some(replacement.to_string());
                    Ok(InsertOutcome::CopiedFallback)
                }
                #[cfg(not(target_os = "linux"))]
                {
                    Err(BackendError::new(
                        BackendErrorCode::Unsupported,
                        "clipboard selection fallback is only available on Linux",
                    ))
                }
            }
        }
    }

    fn revert_target(&self, session_id: SessionId) -> Result<(), BackendError> {
        let mut guard = self.active.lock().unwrap();
        let Some((active_id, kind, applied)) = guard.as_ref() else {
            return Err(BackendError::new(
                BackendErrorCode::Cancelled,
                "the Linux selection target is no longer active",
            ));
        };
        let _ = applied;
        if *active_id != session_id {
            return Err(BackendError::new(
                BackendErrorCode::Cancelled,
                "the Linux selection target is stale",
            ));
        }
        let result = match kind {
            NativeSelectionKind::Fcitx5 => {
                crate::fcitx5::revert_selection_target(&session_id.to_string())
            }
            #[cfg(target_os = "linux")]
            NativeSelectionKind::AtSpi(selection) => {
                let expected = applied.as_deref().ok_or_else(|| {
                    BackendError::new(
                        BackendErrorCode::InvalidState,
                        "the Linux selection has not been applied",
                    )
                })?;
                selection.revert(expected)
            }
            NativeSelectionKind::PrimaryClipboard => Err(BackendError::new(
                BackendErrorCode::Unsupported,
                "Revert is unavailable for clipboard-delivered selections; undo directly in the target app",
            )),
        };
        if result.is_ok() {
            *guard = None;
        }
        result
    }

    fn cancel_target(&self, session_id: SessionId) -> Result<(), BackendError> {
        let mut guard = self.active.lock().unwrap();
        if guard.as_ref().is_some_and(|(id, _, _)| *id == session_id)
            && matches!(guard.take(), Some((_, NativeSelectionKind::Fcitx5, _)))
        {
            return crate::fcitx5::cancel_selection_target(&session_id.to_string());
        }
        Ok(())
    }
}

#[derive(Clone)]
struct LinuxSelectionTarget {
    voice: bool,
    session_id: SessionId,
    source_text: String,
    replacement_text: Option<String>,
    uncertain_write: Option<BackendError>,
}

#[derive(Clone)]
pub struct LinuxSelectionRuntime {
    bridge: Arc<dyn LinuxSelectionBridge>,
    target: Arc<Mutex<Option<LinuxSelectionTarget>>>,
}

impl Default for LinuxSelectionRuntime {
    fn default() -> Self {
        Self::new()
    }
}

struct GuardedBridge {
    inner: Arc<dyn LinuxSelectionBridge>,
    claim: Arc<dyn Fn() -> bool + Send + Sync>,
}
impl LinuxSelectionBridge for GuardedBridge {
    fn capture_target(&self, id: SessionId) -> Result<String, BackendError> {
        self.inner.capture_target(id)
    }
    fn apply_target(
        &self,
        id: SessionId,
        source: &str,
        replacement: &str,
    ) -> Result<InsertOutcome, BackendError> {
        if !(self.claim)() {
            return Err(BackendError::new(
                BackendErrorCode::Cancelled,
                "Selection operation was revoked before dispatch",
            ));
        }
        self.inner.apply_target(id, source, replacement)
    }
    fn revert_target(&self, id: SessionId) -> Result<(), BackendError> {
        self.inner.revert_target(id)
    }
    fn cancel_target(&self, id: SessionId) -> Result<(), BackendError> {
        self.inner.cancel_target(id)
    }
}
impl LinuxSelectionRuntime {
    pub fn apply_guarded(
        &self,
        id: SessionId,
        source: String,
        replacement: String,
        claim: Arc<dyn Fn() -> bool + Send + Sync>,
    ) -> BoxFuture<'static, Result<InsertOutcome, BackendError>> {
        let guarded = Self {
            bridge: Arc::new(GuardedBridge {
                inner: self.bridge.clone(),
                claim,
            }),
            target: self.target.clone(),
        };
        guarded.apply(id, source, replacement)
    }
    pub fn new() -> Self {
        Self::with_bridge(Arc::new(Fcitx5SelectionBridge {
            require_focus: false,
            #[cfg(target_os = "linux")]
            text_access: None,
            priority: selection_backend_priority(),
            active: Mutex::new(None),
        }))
    }

    pub fn focused_only() -> Self {
        Self::with_bridge(Arc::new(Fcitx5SelectionBridge {
            require_focus: true,
            #[cfg(target_os = "linux")]
            text_access: None,
            priority: selection_backend_priority(),
            active: Mutex::new(None),
        }))
    }

    #[cfg(target_os = "linux")]
    pub fn with_text_access(text_access: Arc<crate::text_access::TextAccess>) -> Self {
        Self::with_bridge(Arc::new(Fcitx5SelectionBridge {
            require_focus: false,
            text_access: Some(text_access),
            priority: selection_backend_priority(),
            active: Mutex::new(None),
        }))
    }

    #[cfg(target_os = "linux")]
    pub fn focused_with_text_access(text_access: Arc<crate::text_access::TextAccess>) -> Self {
        Self::with_bridge(Arc::new(Fcitx5SelectionBridge {
            require_focus: true,
            text_access: Some(text_access),
            priority: selection_backend_priority(),
            active: Mutex::new(None),
        }))
    }

    pub(crate) fn transfer_qa_target(
        &self,
        from: SessionId,
        to: SessionId,
        source_text: String,
    ) -> Result<(), BackendError> {
        let mut target = self
            .target
            .lock()
            .expect("Linux selection target lock poisoned");
        if let Some(active) = target.as_ref() {
            if active.replacement_text.is_none() {
                return Err(BackendError::new(
                    BackendErrorCode::Busy,
                    "Another Linux selection is active",
                ));
            }
            self.bridge.cancel_target(active.session_id)?;
            *target = None;
        }
        self.bridge.transfer_qa_target(from, to)?;
        *target = Some(LinuxSelectionTarget {
            voice: true,
            session_id: to,
            source_text,
            replacement_text: None,
            uncertain_write: None,
        });
        Ok(())
    }

    pub(crate) fn release_target(&self, id: SessionId) -> Result<(), BackendError> {
        let mut target = self
            .target
            .lock()
            .expect("Linux selection target lock poisoned");
        if target
            .as_ref()
            .is_some_and(|active| active.session_id == id)
        {
            *target = None;
            return self.bridge.cancel_target(id);
        }
        Ok(())
    }

    fn capture_live(
        &self,
        session_id: SessionId,
        supplied_text: Option<String>,
        voice: bool,
        authority: Option<openless_core::SelectionCaptureAuthorization>,
    ) -> BoxFuture<'static, Result<SelectionCapture, BackendError>> {
        let bridge = Arc::clone(&self.bridge);
        let target = Arc::clone(&self.target);
        Box::pin(async move {
            if supplied_text.is_some() {
                return Err(BackendError::new(
                    BackendErrorCode::Unsupported,
                    "Linux selection replacement requires a live fcitx5 target",
                ));
            }
            tokio::task::spawn_blocking(move || {
                let mut target = target.lock().expect("Linux selection target lock poisoned");
                if crate::session_lifecycle::capture_blocked() {
                    return Err(BackendError::new(
                        BackendErrorCode::Cancelled,
                        "selection capture revoked",
                    ));
                }
                let revoked = || authority.as_ref().is_some_and(|a| !a.allows(session_id));
                if revoked() {
                    return Err(BackendError::new(
                        BackendErrorCode::Cancelled,
                        "selection capture revoked",
                    ));
                }
                if target.as_ref().is_some_and(|active| {
                    active.session_id == session_id
                        || ((voice || active.voice) && active.replacement_text.is_none())
                }) {
                    return Err(BackendError::new(
                        BackendErrorCode::Busy,
                        "Another Linux selection is active",
                    ));
                }
                if let Some(previous) = target.take() {
                    let _ = bridge.cancel_target(previous.session_id);
                }
                let text = bridge.capture_target(session_id)?;
                if revoked() {
                    let _ = bridge.cancel_target(session_id);
                    return Err(BackendError::new(
                        BackendErrorCode::Cancelled,
                        "selection capture revoked",
                    ));
                }
                #[cfg(target_os = "linux")]
                let source_app = crate::active_window::detect_active_program();
                #[cfg(not(target_os = "linux"))]
                let source_app = None;
                *target = Some(LinuxSelectionTarget {
                    voice,
                    session_id,
                    source_text: text.clone(),
                    replacement_text: None,
                    uncertain_write: None,
                });
                Ok(SelectionCapture { text, source_app })
            })
            .await
            .map_err(|error| {
                BackendError::new(
                    BackendErrorCode::Platform,
                    format!("Linux selection capture task failed: {error}"),
                )
            })?
        })
    }

    fn with_bridge(bridge: Arc<dyn LinuxSelectionBridge>) -> Self {
        Self {
            bridge,
            target: Arc::new(Mutex::new(None)),
        }
    }
}

impl SelectionRuntimeAdapter for LinuxSelectionRuntime {
    fn protect_original(
        &self,
        _: SessionId,
        text: String,
    ) -> BoxFuture<'static, Result<Option<u64>, BackendError>> {
        Box::pin(async move {
            #[cfg(target_os = "linux")]
            let result = tokio::task::spawn_blocking(move || {
                crate::clipboard_fallback::copy_to_system_clipboard(&text)
            })
            .await
            .map_err(|error| {
                log::warn!("[selection] Linux protect_original task failed: {error}");
                BackendError::new(BackendErrorCode::Platform, "selectionOriginalCopyFailed")
            })?;
            #[cfg(not(target_os = "linux"))]
            let result =
                tokio::task::spawn_blocking(move || crate::fcitx5::copy_to_clipboard(&text))
                    .await
                    .map_err(|error| {
                        log::warn!("[selection] Linux protect_original task failed: {error}");
                        BackendError::new(BackendErrorCode::Platform, "selectionOriginalCopyFailed")
                    })?;
            match result {
                Ok(_) => Ok(None),
                Err(error) if error.code == BackendErrorCode::OutcomeUnknown => Err(error),
                Err(error) => {
                    log::warn!("[selection] Linux protect_original failed: {error}");
                    Err(BackendError::new(
                        BackendErrorCode::Platform,
                        "selectionOriginalCopyFailed",
                    ))
                }
            }
        })
    }
    fn capture(
        &self,
        session_id: SessionId,
        supplied_text: Option<String>,
    ) -> BoxFuture<'static, Result<SelectionCapture, BackendError>> {
        self.capture_live(session_id, supplied_text, false, None)
    }

    fn capture_authorized(
        &self,
        session_id: SessionId,
        supplied_text: Option<String>,
        authority: openless_core::SelectionCaptureAuthorization,
    ) -> BoxFuture<'static, Result<SelectionCapture, BackendError>> {
        self.capture_live(session_id, supplied_text, false, Some(authority))
    }

    fn capture_for_voice(
        &self,
        session_id: SessionId,
    ) -> BoxFuture<'static, Result<SelectionCapture, BackendError>> {
        self.capture_live(session_id, None, true, None)
    }

    fn apply(
        &self,
        session_id: SessionId,
        source_text: String,
        replacement_text: String,
    ) -> BoxFuture<'static, Result<InsertOutcome, BackendError>> {
        let bridge = Arc::clone(&self.bridge);
        let target = Arc::clone(&self.target);
        Box::pin(async move {
            tokio::task::spawn_blocking(move || {
                let mut target = target.lock().expect("Linux selection target lock poisoned");
                let Some(active) = target.as_mut() else {
                    return Err(BackendError::new(
                        BackendErrorCode::Cancelled,
                        "the Linux selection target is no longer active",
                    ));
                };
                if active.session_id != session_id || active.source_text != source_text {
                    return Err(BackendError::new(
                        BackendErrorCode::Cancelled,
                        "the Linux selection changed before replacement",
                    ));
                }
                if let Some(error) = &active.uncertain_write {
                    return Err(error.clone());
                }
                match bridge.apply_target(session_id, &source_text, &replacement_text) {
                    Ok(outcome) => {
                        active.replacement_text = Some(replacement_text);
                        Ok(outcome)
                    }
                    Err(error) => {
                        if error.code == BackendErrorCode::OutcomeUnknown {
                            active.uncertain_write = Some(error.clone());
                        }
                        Err(error)
                    }
                }
            })
            .await
            .map_err(|error| {
                BackendError::new(
                    BackendErrorCode::OutcomeUnknown,
                    format!("Linux selection write result is unknown: {error}"),
                )
            })?
        })
    }

    fn prepare_preview(
        &self,
        session_id: SessionId,
    ) -> BoxFuture<'static, Result<(), BackendError>> {
        let target = Arc::clone(&self.target);
        Box::pin(async move {
            let target = target.lock().expect("Linux selection target lock poisoned");
            if target
                .as_ref()
                .is_some_and(|active| active.session_id == session_id)
            {
                Ok(())
            } else {
                Err(BackendError::new(
                    BackendErrorCode::Cancelled,
                    "the Linux selection preview target is stale",
                ))
            }
        })
    }

    fn revert(
        &self,
        session_id: SessionId,
    ) -> BoxFuture<'static, Result<InsertOutcome, BackendError>> {
        let bridge = Arc::clone(&self.bridge);
        let target = Arc::clone(&self.target);
        Box::pin(async move {
            tokio::task::spawn_blocking(move || {
                let mut target = target.lock().expect("Linux selection target lock poisoned");
                let active = target.as_ref().ok_or_else(|| {
                    BackendError::new(
                        BackendErrorCode::Cancelled,
                        "the Linux selection target is no longer active",
                    )
                })?;
                if active.session_id != session_id {
                    return Err(BackendError::new(
                        BackendErrorCode::Cancelled,
                        "the Linux selection revert ticket is stale",
                    ));
                }
                if let Some(error) = &active.uncertain_write {
                    return Err(error.clone());
                }
                active.replacement_text.as_deref().ok_or_else(|| {
                    BackendError::new(
                        BackendErrorCode::InvalidState,
                        "the Linux selection has not been applied",
                    )
                })?;
                let result = bridge.revert_target(session_id);
                if result
                    .as_ref()
                    .is_err_and(|error| error.code == BackendErrorCode::OutcomeUnknown)
                {
                    target.as_mut().unwrap().uncertain_write = result.as_ref().err().cloned();
                }
                result?;
                *target = None;
                Ok(InsertOutcome::Inserted)
            })
            .await
            .map_err(|error| {
                BackendError::new(
                    BackendErrorCode::OutcomeUnknown,
                    format!("Linux selection revert result is unknown: {error}"),
                )
            })?
        })
    }

    fn cancel(&self, session_id: SessionId) -> BoxFuture<'static, Result<(), BackendError>> {
        let runtime = self.clone();
        Box::pin(async move {
            tokio::task::spawn_blocking(move || runtime.release_target(session_id))
                .await
                .map_err(|error| {
                    BackendError::new(
                        BackendErrorCode::Platform,
                        format!("Linux selection cancel task failed: {error}"),
                    )
                })?
        })
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[derive(Default)]
    struct TestSelectionBridge {
        selected_text: Mutex<String>,
        committed: Mutex<Vec<String>>,
        reverted: Mutex<Vec<(String, String)>>,
    }

    impl LinuxSelectionBridge for TestSelectionBridge {
        fn capture_target(
            &self,
            _session_id: SessionId,
        ) -> Result<String, openless_core::BackendError> {
            Ok(self.selected_text.lock().unwrap().clone())
        }

        fn apply_target(
            &self,
            _session_id: SessionId,
            source: &str,
            replacement: &str,
        ) -> Result<InsertOutcome, openless_core::BackendError> {
            if *self.selected_text.lock().unwrap() != source {
                return Err(BackendError::new(
                    BackendErrorCode::Cancelled,
                    "selection changed",
                ));
            }
            self.committed.lock().unwrap().push(replacement.to_string());
            Ok(InsertOutcome::Inserted)
        }

        fn revert_target(&self, _session_id: SessionId) -> Result<(), openless_core::BackendError> {
            let original = self.selected_text.lock().unwrap().clone();
            let replacement = self.committed.lock().unwrap().last().cloned().unwrap();
            self.reverted.lock().unwrap().push((original, replacement));
            Ok(())
        }

        fn cancel_target(&self, _session_id: SessionId) -> Result<(), openless_core::BackendError> {
            Ok(())
        }
    }

    #[tokio::test]
    async fn direct_apply_revalidates_the_selection_before_committing() {
        let bridge = Arc::new(TestSelectionBridge {
            selected_text: Mutex::new("source".to_string()),
            committed: Mutex::new(Vec::new()),
            reverted: Mutex::new(Vec::new()),
        });
        let runtime = LinuxSelectionRuntime::with_bridge(bridge.clone());
        let session_id = SessionId::new();
        runtime.capture(session_id, None).await.unwrap();

        let outcome = runtime
            .apply(session_id, "source".to_string(), "replacement".to_string())
            .await
            .unwrap();

        assert_eq!(outcome, InsertOutcome::Inserted);
        assert_eq!(
            bridge.committed.lock().unwrap().as_slice(),
            &["replacement"]
        );
    }

    #[tokio::test]
    async fn changed_selection_is_rejected_without_committing() {
        let bridge = Arc::new(TestSelectionBridge {
            selected_text: Mutex::new("source".to_string()),
            committed: Mutex::new(Vec::new()),
            reverted: Mutex::new(Vec::new()),
        });
        let runtime = LinuxSelectionRuntime::with_bridge(bridge.clone());
        let session_id = SessionId::new();
        runtime.capture(session_id, None).await.unwrap();
        *bridge.selected_text.lock().unwrap() = "changed".to_string();

        let error = runtime
            .apply(session_id, "source".to_string(), "replacement".to_string())
            .await
            .expect_err("a changed selection must not be replaced");

        assert_eq!(error.code, BackendErrorCode::Cancelled);
        assert!(bridge.committed.lock().unwrap().is_empty());
    }

    #[tokio::test]
    async fn cancelled_selection_is_rejected_without_committing() {
        let bridge = Arc::new(TestSelectionBridge {
            selected_text: Mutex::new("source".to_string()),
            committed: Mutex::new(Vec::new()),
            reverted: Mutex::new(Vec::new()),
        });
        let runtime = LinuxSelectionRuntime::with_bridge(bridge.clone());
        let session_id = SessionId::new();
        runtime.capture(session_id, None).await.unwrap();
        runtime.cancel(session_id).await.unwrap();

        let error = runtime
            .apply(session_id, "source".to_string(), "replacement".to_string())
            .await
            .expect_err("a cancelled selection must not be replaced");

        assert_eq!(error.code, BackendErrorCode::Cancelled);
        assert!(bridge.committed.lock().unwrap().is_empty());
    }

    #[tokio::test]
    async fn a_new_capture_invalidates_the_previous_session_target() {
        let bridge = Arc::new(TestSelectionBridge {
            selected_text: Mutex::new("first".to_string()),
            committed: Mutex::new(Vec::new()),
            reverted: Mutex::new(Vec::new()),
        });
        let runtime = LinuxSelectionRuntime::with_bridge(bridge.clone());
        let first = SessionId::new();
        let second = SessionId::new();
        runtime.capture(first, None).await.unwrap();
        *bridge.selected_text.lock().unwrap() = "second".to_string();
        runtime.capture(second, None).await.unwrap();

        let error = runtime
            .apply(first, "first".to_string(), "replacement".to_string())
            .await
            .expect_err("the previous session must lose target ownership");

        assert_eq!(error.code, BackendErrorCode::Cancelled);
        assert!(bridge.committed.lock().unwrap().is_empty());
        runtime
            .apply(second, "second".to_string(), "replacement".to_string())
            .await
            .expect("stale apply must not discard the new session target");
        assert_eq!(
            bridge.committed.lock().unwrap().as_slice(),
            &["replacement"]
        );
    }

    #[tokio::test]
    async fn duplicate_capture_is_busy_and_preserves_the_original_target() {
        let bridge = Arc::new(TestSelectionBridge {
            selected_text: Mutex::new("original".to_string()),
            committed: Mutex::new(Vec::new()),
            reverted: Mutex::new(Vec::new()),
        });
        let runtime = LinuxSelectionRuntime::with_bridge(bridge.clone());
        let session_id = SessionId::new();
        runtime.capture(session_id, None).await.unwrap();
        *bridge.selected_text.lock().unwrap() = "changed".to_string();

        let error = runtime
            .capture(session_id, None)
            .await
            .expect_err("duplicate capture must be rejected");

        assert_eq!(error.code, BackendErrorCode::Busy);
        *bridge.selected_text.lock().unwrap() = "original".to_string();
        runtime
            .apply(
                session_id,
                "original".to_string(),
                "replacement".to_string(),
            )
            .await
            .expect("duplicate capture must not overwrite the original target");
        assert_eq!(
            bridge.committed.lock().unwrap().as_slice(),
            &["replacement"]
        );
    }

    #[tokio::test]
    async fn supplied_text_without_a_live_target_is_unsupported() {
        let bridge = Arc::new(TestSelectionBridge::default());
        let runtime = LinuxSelectionRuntime::with_bridge(bridge);

        let error = runtime
            .capture(SessionId::new(), Some("detached text".to_string()))
            .await
            .expect_err("detached text cannot prove a Linux replacement target");

        assert_eq!(error.code, BackendErrorCode::Unsupported);
    }

    #[tokio::test]
    async fn preview_retains_only_the_captured_session_target() {
        let bridge = Arc::new(TestSelectionBridge {
            selected_text: Mutex::new("source".to_string()),
            ..TestSelectionBridge::default()
        });
        let runtime = LinuxSelectionRuntime::with_bridge(bridge);
        let session_id = SessionId::new();
        runtime.capture(session_id, None).await.unwrap();

        runtime.prepare_preview(session_id).await.unwrap();
        assert_eq!(
            runtime
                .prepare_preview(SessionId::new())
                .await
                .unwrap_err()
                .code,
            BackendErrorCode::Cancelled
        );
    }

    #[test]
    fn selection_priority_handle_normalizes_and_updates_live() {
        let handle = SelectionBackendPriorityHandle::new(vec![
            openless_core::LinuxSelectionBackend::Primary,
            openless_core::LinuxSelectionBackend::Primary,
        ]);
        assert_eq!(
            handle.get(),
            vec![
                openless_core::LinuxSelectionBackend::Primary,
                openless_core::LinuxSelectionBackend::Fcitx5,
                openless_core::LinuxSelectionBackend::AtSpi2,
            ]
        );
        handle.set(&[
            openless_core::LinuxSelectionBackend::ForeignToplevel,
            openless_core::LinuxSelectionBackend::Fcitx5,
            openless_core::LinuxSelectionBackend::AtSpi2,
            openless_core::LinuxSelectionBackend::Primary,
        ]);
        assert_eq!(
            handle.get()[0],
            openless_core::LinuxSelectionBackend::Fcitx5
        );
        assert_eq!(
            SelectionBackendPriorityHandle::default().get(),
            openless_core::default_linux_selection_backend_priority()
        );
    }

    #[tokio::test]
    async fn revert_uses_the_same_session_and_exact_applied_text() {
        let bridge = Arc::new(TestSelectionBridge {
            selected_text: Mutex::new("source".to_string()),
            ..TestSelectionBridge::default()
        });
        let runtime = LinuxSelectionRuntime::with_bridge(bridge.clone());
        let session_id = SessionId::new();
        runtime.capture(session_id, None).await.unwrap();
        runtime
            .apply(session_id, "source".into(), "replacement".into())
            .await
            .unwrap();

        assert_eq!(
            runtime.revert(session_id).await.unwrap(),
            InsertOutcome::Inserted
        );
        assert_eq!(
            bridge.reverted.lock().unwrap().as_slice(),
            &[("source".to_string(), "replacement".to_string())]
        );
    }

    #[tokio::test]
    async fn apply_propagates_copied_fallback_and_keeps_session_on_failed_revert() {
        struct FallbackAndFailRevertBridge;
        impl LinuxSelectionBridge for FallbackAndFailRevertBridge {
            fn capture_target(&self, _session_id: SessionId) -> Result<String, BackendError> {
                Ok("source".to_string())
            }
            fn apply_target(
                &self,
                _session_id: SessionId,
                _source: &str,
                _replacement: &str,
            ) -> Result<InsertOutcome, BackendError> {
                Ok(InsertOutcome::CopiedFallback)
            }
            fn revert_target(&self, _session_id: SessionId) -> Result<(), BackendError> {
                Err(BackendError::new(
                    BackendErrorCode::Unsupported,
                    "clipboard fallback cannot revert",
                ))
            }
            fn cancel_target(&self, _session_id: SessionId) -> Result<(), BackendError> {
                Ok(())
            }
        }

        let runtime = LinuxSelectionRuntime::with_bridge(Arc::new(FallbackAndFailRevertBridge));
        let session_id = SessionId::new();
        runtime.capture(session_id, None).await.unwrap();
        let outcome = runtime
            .apply(session_id, "source".into(), "polished".into())
            .await
            .unwrap();
        assert_eq!(outcome, InsertOutcome::CopiedFallback);
        let err = runtime.revert(session_id).await.unwrap_err();
        assert_eq!(err.code, BackendErrorCode::Unsupported);
    }
}
