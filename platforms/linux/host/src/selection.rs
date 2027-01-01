use std::sync::{Arc, Mutex};

use futures_util::future::BoxFuture;
use openless_core::{
    BackendError, BackendErrorCode, InsertOutcome, SelectionCapture, SelectionRuntimeAdapter,
    SessionId,
};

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
        let fcitx = crate::fcitx5::available();
        if fcitx {
            let text = crate::fcitx5::capture_selection_target(
                &session_id.to_string(),
                self.require_focus,
            )?;
            if !text.trim().is_empty() {
                *self.active.lock().unwrap() =
                    Some((session_id, NativeSelectionKind::Fcitx5, None));
                return Ok(text);
            }
        }
        #[cfg(target_os = "linux")]
        // Fcitx has already checked PRIMARY for non-focused capture. A
        // focused capture may only use a live editor as its alternative.
        if let Some(access) = self
            .text_access
            .as_ref()
            .filter(|_| !fcitx || self.require_focus)
        {
            match access.capture_selection() {
                Ok(selection) if !selection.original().trim().is_empty() => {
                    let text = selection.original().to_string();
                    *self.active.lock().unwrap() =
                        Some((session_id, NativeSelectionKind::AtSpi(selection), None));
                    return Ok(text);
                }
                Err(error) if error.code != BackendErrorCode::Unsupported => return Err(error),
                _ => {}
            }
        }
        #[cfg(target_os = "linux")]
        if !fcitx && !self.require_focus {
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
                Err(error) if error.code != BackendErrorCode::Unsupported => return Err(error),
                _ => {}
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
        let outcome = match kind {
            NativeSelectionKind::Fcitx5 => crate::fcitx5::apply_selection_target(
                &session_id.to_string(),
                source,
                replacement,
                self.require_focus,
            )?,
            #[cfg(target_os = "linux")]
            NativeSelectionKind::AtSpi(selection) => {
                selection.replace(source, replacement)?;
                InsertOutcome::Inserted
            }
            NativeSelectionKind::PrimaryClipboard => {
                return Err(BackendError::new(
                    BackendErrorCode::Unsupported,
                    "PRIMARY does not identify an editable selection",
                ))
            }
        };
        *applied = Some(replacement.to_string());
        Ok(outcome)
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

enum SelectionDelivery {
    Captured(Option<u64>),
    Original(crate::clipboard::Receipt),
    Applied(InsertOutcome),
    Uncertain(BackendError),
}

struct LinuxSelectionTarget {
    voice: bool,
    session_id: SessionId,
    source_text: String,
    delivery: SelectionDelivery,
}

impl LinuxSelectionTarget {
    fn apply(
        &mut self,
        write: impl FnOnce() -> Result<InsertOutcome, BackendError>,
        copy: impl FnOnce(&crate::clipboard::Receipt) -> Result<(), BackendError>,
    ) -> Result<InsertOutcome, BackendError> {
        let receipt = match &self.delivery {
            SelectionDelivery::Captured(_) => None,
            SelectionDelivery::Original(receipt) => Some(receipt),
            SelectionDelivery::Uncertain(error) => return Err(error.clone()),
            SelectionDelivery::Applied(_) => {
                return Err(BackendError::new(
                    BackendErrorCode::InvalidState,
                    "the Linux selection has already been applied",
                ))
            }
        };
        let result = match (write(), receipt) {
            (Err(error), Some(original))
                if openless_core::text_delivery::preflight_rejected(&error) =>
            {
                copy(original).map(|()| InsertOutcome::CopiedFallback)
            }
            (result, _) => result,
        };
        match &result {
            Ok(outcome) => self.delivery = SelectionDelivery::Applied(*outcome),
            Err(error) if error.code == BackendErrorCode::OutcomeUnknown => {
                self.delivery = SelectionDelivery::Uncertain(error.clone())
            }
            Err(_) => {}
        }
        result
    }
}

fn copy_replacement(
    clipboard: &crate::clipboard::LinuxClipboard,
    text: &str,
    original: &crate::clipboard::Receipt,
) -> Result<(), BackendError> {
    let _guard = clipboard.session.lock();
    if text.is_empty() || crate::session_lifecycle::capture_blocked() {
        return Err(BackendError::new(
            BackendErrorCode::Cancelled,
            "selection delivery revoked",
        ));
    }
    clipboard
        .write_text(text, crate::clipboard::WriteGuard::Owned(original.clone()))?
        .ok_or_else(|| {
            BackendError::new(BackendErrorCode::InvalidState, "insert_clipboard_protected")
        })?;
    Ok(())
}

#[derive(Clone)]
pub struct LinuxSelectionRuntime {
    clipboard: crate::LinuxClipboard,
    bridge: Arc<dyn LinuxSelectionBridge>,
    target: Arc<Mutex<Option<LinuxSelectionTarget>>>,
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
            clipboard: self.clipboard.clone(),
            bridge: Arc::new(GuardedBridge {
                inner: self.bridge.clone(),
                claim,
            }),
            target: self.target.clone(),
        };
        guarded.apply(id, source, replacement)
    }
    pub fn new(
        clipboard: crate::LinuxClipboard,
        #[cfg(target_os = "linux")] text_access: Option<Arc<crate::text_access::TextAccess>>,
        require_focus: bool,
    ) -> Self {
        Self::with_bridge(
            clipboard,
            Arc::new(Fcitx5SelectionBridge {
                require_focus,
                #[cfg(target_os = "linux")]
                text_access,
                active: Mutex::new(None),
            }),
        )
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
            if !matches!(active.delivery, SelectionDelivery::Applied(_)) {
                return Err(BackendError::new(
                    BackendErrorCode::Busy,
                    "Another Linux selection is active",
                ));
            }
            self.bridge.cancel_target(active.session_id)?;
            *target = None;
        }
        let captured = self.clipboard.observed_revision();
        self.bridge.transfer_qa_target(from, to)?;
        *target = Some(LinuxSelectionTarget {
            voice: true,
            session_id: to,
            source_text,
            delivery: SelectionDelivery::Captured(captured),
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
        let captured = self.clipboard.observed_revision();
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
                        || ((voice || active.voice)
                            && !matches!(active.delivery, SelectionDelivery::Applied(_)))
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
                    delivery: SelectionDelivery::Captured(captured),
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

    fn with_bridge(
        clipboard: crate::LinuxClipboard,
        bridge: Arc<dyn LinuxSelectionBridge>,
    ) -> Self {
        Self {
            clipboard,
            bridge,
            target: Arc::new(Mutex::new(None)),
        }
    }
}

impl SelectionRuntimeAdapter for LinuxSelectionRuntime {
    fn protect_original(
        &self,
        session_id: SessionId,
        text: String,
    ) -> BoxFuture<'static, Result<Option<u64>, BackendError>> {
        #[cfg(target_os = "linux")]
        let (target, clipboard) = (self.target.clone(), self.clipboard.clone());
        Box::pin(async move {
            #[cfg(target_os = "linux")]
            {
                tokio::task::spawn_blocking(move || {
                    let mut target = target.lock().expect("Linux selection target lock poisoned");
                    let active = target
                        .as_mut()
                        .filter(|active| {
                            active.session_id == session_id && active.source_text == text
                        })
                        .ok_or_else(|| {
                            BackendError::new(
                                BackendErrorCode::Cancelled,
                                "selection protection expired",
                            )
                        })?;
                    let SelectionDelivery::Captured(captured) = active.delivery else {
                        return Err(BackendError::new(
                            BackendErrorCode::Cancelled,
                            "selection protection revoked",
                        ));
                    };
                    let receipt = clipboard.preserve(&text, captured, None).map_err(|error| {
                        if matches!(
                            error.code,
                            BackendErrorCode::Cancelled | BackendErrorCode::OutcomeUnknown
                        ) {
                            return error;
                        }
                        log::warn!("[selection] Linux protect_original failed: {error}");
                        BackendError::new(BackendErrorCode::Platform, "selectionOriginalCopyFailed")
                    })?;
                    let revision = receipt.revision;
                    active.delivery = SelectionDelivery::Original(receipt);
                    Ok(Some(revision))
                })
                .await
                .map_err(|error| {
                    log::warn!("[selection] Linux protect_original task failed: {error}");
                    BackendError::new(
                        BackendErrorCode::OutcomeUnknown,
                        "selectionOriginalCopyFailed",
                    )
                })?
            }
            #[cfg(not(target_os = "linux"))]
            {
                let _ = (session_id, text);
                Err(BackendError::new(
                    BackendErrorCode::Unsupported,
                    "Linux clipboard unavailable",
                ))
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
        let clipboard = self.clipboard.clone();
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
                active.apply(
                    || bridge.apply_target(session_id, &source_text, &replacement_text),
                    |original| copy_replacement(&clipboard, &replacement_text, original),
                )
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
                match &active.delivery {
                    SelectionDelivery::Uncertain(error) => return Err(error.clone()),
                    SelectionDelivery::Captured(_) | SelectionDelivery::Original(_) => {
                        return Err(BackendError::new(
                            BackendErrorCode::InvalidState,
                            "the Linux selection has not been applied",
                        ))
                    }
                    SelectionDelivery::Applied(InsertOutcome::CopiedFallback) => {
                        return Err(BackendError::new(
                            BackendErrorCode::Unsupported,
                            "clipboard delivery did not edit the selection",
                        ))
                    }
                    SelectionDelivery::Applied(_) => {}
                }
                let result = bridge.revert_target(session_id);
                if let Some(error) = result
                    .as_ref()
                    .err()
                    .filter(|error| error.code == BackendErrorCode::OutcomeUnknown)
                {
                    target.as_mut().unwrap().delivery = SelectionDelivery::Uncertain(error.clone());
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

    #[test]
    fn only_a_known_refusal_with_owned_original_can_copy_once() {
        let receipt = crate::clipboard::Receipt {
            revision: 7,
            token: "proof".into(),
        };
        let pending = |proof| LinuxSelectionTarget {
            voice: false,
            session_id: SessionId::new(),
            source_text: "source".into(),
            delivery: match proof {
                Some(receipt) => SelectionDelivery::Original(receipt),
                None => SelectionDelivery::Captured(None),
            },
        };
        let rejected = || Err(BackendError::new(BackendErrorCode::InvalidState, "changed"));
        let mut target = pending(Some(receipt.clone()));
        assert_eq!(
            target.apply(rejected, |proof| {
                assert_eq!(proof, &receipt);
                Ok(())
            }),
            Ok(InsertOutcome::CopiedFallback)
        );
        assert!(target
            .apply(|| panic!("no resubmit"), |_| panic!("no repeat copy"))
            .is_err());
        assert_eq!(
            pending(None).apply(rejected, |_| panic!("no missing-proof copy")),
            rejected()
        );
        let protected = BackendError::new(BackendErrorCode::InvalidState, "newer copy");
        assert_eq!(
            pending(Some(receipt.clone())).apply(rejected, |_| Err(protected.clone())),
            Err(protected)
        );
        let mut target = pending(Some(receipt));
        let unknown = BackendError::new(BackendErrorCode::OutcomeUnknown, "sent");
        assert_eq!(
            target.apply(|| Err(unknown.clone()), |_| panic!("no backup")),
            Err(unknown.clone())
        );
        assert_eq!(
            target.apply(|| panic!("no resubmit"), |_| panic!("no repeat copy")),
            Err(unknown)
        );
    }

    #[tokio::test]
    async fn direct_apply_revalidates_the_selection_before_committing() {
        let bridge = Arc::new(TestSelectionBridge {
            selected_text: Mutex::new("source".to_string()),
            committed: Mutex::new(Vec::new()),
            reverted: Mutex::new(Vec::new()),
        });
        let runtime = LinuxSelectionRuntime::with_bridge(Default::default(), bridge.clone());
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
        let runtime = LinuxSelectionRuntime::with_bridge(Default::default(), bridge.clone());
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
        let runtime = LinuxSelectionRuntime::with_bridge(Default::default(), bridge.clone());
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
        let runtime = LinuxSelectionRuntime::with_bridge(Default::default(), bridge.clone());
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
        let runtime = LinuxSelectionRuntime::with_bridge(Default::default(), bridge.clone());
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
        let runtime = LinuxSelectionRuntime::with_bridge(Default::default(), bridge);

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
        let runtime = LinuxSelectionRuntime::with_bridge(Default::default(), bridge);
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

    #[tokio::test]
    async fn revert_uses_the_same_session_and_exact_applied_text() {
        let bridge = Arc::new(TestSelectionBridge {
            selected_text: Mutex::new("source".to_string()),
            ..TestSelectionBridge::default()
        });
        let runtime = LinuxSelectionRuntime::with_bridge(Default::default(), bridge.clone());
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

        let runtime = LinuxSelectionRuntime::with_bridge(
            Default::default(),
            Arc::new(FallbackAndFailRevertBridge),
        );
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
