use crate::desktop_host::runtime;
use crate::selection::{self, SelectionInsertionTarget};
use futures_util::future::BoxFuture;
use openless_core::text_delivery::{
    clipboard_delivery::{CopyMode, PasteMode},
    direct_delivery, needs_receipt, Permission,
};
use openless_core::{BackendError, BackendErrorCode, InsertOutcome, SessionId};
use parking_lot::Mutex;
use std::{
    collections::HashMap,
    sync::{
        atomic::{AtomicBool, AtomicU64, Ordering},
        Arc,
    },
};

#[derive(Clone)]
pub(super) struct SelectionTarget {
    target: crate::selection::SelectionInsertionTarget,
    preview: bool,
}

pub(super) trait SelectionPlatformBridge: Send + Sync {
    fn capture(
        &self,
        allow_caret: bool,
    ) -> Result<
        (
            openless_core::SelectionCapture,
            crate::selection::SelectionInsertionTarget,
        ),
        BackendError,
    >;
    fn protect_original(
        &self,
        target: &crate::selection::SelectionInsertionTarget,
        text: &str,
    ) -> Result<(), BackendError>;
    fn apply(
        &self,
        target: &crate::selection::SelectionInsertionTarget,
        source_text: &str,
        replacement_text: &str,
        reactivate: bool,
    ) -> Result<InsertOutcome, BackendError>;
    fn revert(
        &self,
        _target: &crate::selection::SelectionInsertionTarget,
    ) -> Result<InsertOutcome, BackendError> {
        Err(BackendError::new(
            BackendErrorCode::Unsupported,
            "selection replacement cannot be reverted by this platform adapter",
        ))
    }
}

struct NativeSelectionPlatformBridge {
    preferences: Arc<openless_core::PreferencesStore>,
    clipboard: crate::insertion::Clipboard,
}

impl SelectionPlatformBridge for NativeSelectionPlatformBridge {
    fn protect_original(
        &self,
        target: &crate::selection::SelectionInsertionTarget,
        text: &str,
    ) -> Result<(), BackendError> {
        let original = *target.original_clipboard.lock();
        let revision = self
            .clipboard
            .copy(text, CopyMode::Recovery(original), || {
                !selection::selection_insertion_target_is_cancelled(target)
                    && !selection::secure_input_focused()
            })
            .map_err(|error| {
                log::warn!("[selection] original copy failed: {error}");
                BackendError::new(BackendErrorCode::Platform, "selectionOriginalCopyFailed")
            })?
            .ok_or_else(|| {
                BackendError::new(
                    BackendErrorCode::InvalidState,
                    "selectionOriginalCopyFailed",
                )
            })?;
        *target.original_clipboard.lock() = Some(revision);
        Ok(())
    }
    fn capture(
        &self,
        allow_caret: bool,
    ) -> Result<
        (
            openless_core::SelectionCapture,
            crate::selection::SelectionInsertionTarget,
        ),
        BackendError,
    > {
        let original = crate::insertion::clipboard_sequence();
        let mut target = crate::selection::capture_selection_insertion_target();
        *target.original_clipboard.lock() = original;
        if !crate::selection::selection_insertion_target_is_captured(&target)
            || !crate::selection::capture_is_current(&target)
        {
            return Err(BackendError::new(
                BackendErrorCode::Platform,
                "selectionPolishTargetUnavailable",
            ));
        }
        let source_app = crate::selection::front_app_for_target(&target);
        let text = crate::selection::capture_selection_text(&self.clipboard, &mut target)?;
        if !crate::selection::capture_is_current(&target) {
            return Err(BackendError::new(
                BackendErrorCode::Cancelled,
                "selectionPolishTargetChanged",
            ));
        }
        let text = match text {
            Some(text) if !text.is_empty() => text,
            _ if allow_caret && crate::selection::verified_caret(&target) => {
                String::new()
            }
            _ => {
                return Err(BackendError::new(
                    BackendErrorCode::InvalidArgument,
                    "selectionPolishNoSelection",
                ))
            }
        };
        Ok((openless_core::SelectionCapture { text, source_app }, target))
    }

    fn apply(
        &self,
        target: &crate::selection::SelectionInsertionTarget,
        source_text: &str,
        replacement_text: &str,
        reactivate: bool,
    ) -> Result<InsertOutcome, BackendError> {
        let backup = || selection_result_fallback(&self.clipboard, target, replacement_text);
        if (reactivate && !selection::reactivate_selection_insertion_target(target))
            || selection::is_read_only_target(target)
        {
            return backup();
        }
        let caret = source_text.is_empty();
        if (caret && !selection::verified_caret(target))
            || (!caret
                && selection::validate_selection_insertion_target(
                    &self.clipboard,
                    target,
                    source_text,
                )
                .error_code()
                .is_some())
        {
            return backup();
        }
        // A clipboard re-probe can have restored the original under a new revision.
        let expected = *target.original_clipboard.lock();
        let mode = PasteMode::for_selection(expected).map_err(|_| {
            BackendError::new(BackendErrorCode::InvalidState, "selectionResultInHistory")
                .target_unavailable()
        })?;
        let prefs = self.preferences.get();
        apply_with_receipt(
            &self.clipboard,
            target,
            source_text,
            replacement_text,
            |current| {
                let native = target.is_native_bound();
                let paste = || {
                    self.clipboard.paste(
                        Some(target),
                        replacement_text,
                        caret && prefs.restore_clipboard_after_paste,
                        if caret {
                            prefs.paste_shortcut
                        } else {
                            crate::types::PasteShortcut::CtrlV
                        },
                        mode,
                        || {
                            if selection::selection_insertion_target_is_cancelled(target) {
                                Permission::Cancelled
                            } else if selection::secure_input_focused() {
                                Permission::Secure
                            } else if current()
                                && (if native {
                                    selection::selection_insertion_target_is_current(target)
                                } else {
                                    selection::non_native_paste_is_current(target)
                                })
                            {
                                Permission::Allowed
                            } else {
                                Permission::Moved
                            }
                        },
                    )
                };
                if caret || !native {
                    return direct_delivery::finish_selection_paste(paste(), backup);
                }
                direct_delivery::deliver(
                    || {
                        let session = self.clipboard.session();
                        let _delivery = session.lock();
                        direct_delivery::native_result(
                            crate::host_document::replace_selection_direct(
                                source_text,
                                replacement_text,
                                || {
                                    current()
                                        && selection::selection_insertion_target_is_current(target)
                                },
                                target,
                            ),
                        )
                    },
                    |error| {
                        direct_delivery::after_selection_rejection(
                            error,
                            || paste().outcome(),
                            backup,
                        )
                    },
                )
            },
        )
    }
}

fn selection_result_fallback(
    clipboard: &crate::insertion::Clipboard,
    target: &SelectionInsertionTarget,
    text: &str,
) -> Result<InsertOutcome, BackendError> {
    let expected = *target.original_clipboard.lock();
    let receipt = clipboard
        .copy(text, CopyMode::IfCurrent(expected), || {
            !selection::selection_insertion_target_is_cancelled(target)
                && !selection::secure_input_focused()
        })
        .map_err(super::platform_error)?;
    if receipt.is_some() {
        Ok(InsertOutcome::CopiedFallback)
    } else if selection::selection_insertion_target_is_cancelled(target) {
        Err(BackendError::new(
            BackendErrorCode::Cancelled,
            "selection session cancelled",
        ))
    } else {
        Err(
            BackendError::new(BackendErrorCode::InvalidState, "selectionResultInHistory")
                .target_unavailable(),
        )
    }
}

/// Selection edits and caret-only voice actions need the same before/after
/// evidence as ordinary dictation. The writer is consumed exactly once.
fn apply_with_receipt(
    _clipboard: &crate::insertion::Clipboard,
    target: &crate::selection::SelectionInsertionTarget,
    _source: &str,
    text: &str,
    write: impl FnOnce(&dyn Fn() -> bool) -> Result<InsertOutcome, BackendError>,
) -> Result<InsertOutcome, BackendError> {
    let epoch = openless_core::dictation_references::observed_input_epoch();
    let current = || {
        !crate::selection::selection_insertion_target_is_cancelled(target)
            && openless_core::dictation_references::observed_input_epoch() == epoch
    };
    let guarded_write = |guard: &dyn Fn() -> bool| {
        if !current() {
            return Err(BackendError::new(
                BackendErrorCode::Cancelled,
                "selectionPolishTargetChanged",
            ));
        }
        write(guard)
    };
    #[cfg(target_os = "macos")]
    let (result, confirmed) = {
        let Some(proof) =
            crate::host_document::macos::paste_baseline(target, _source, text).map(Arc::new)
        else {
            return selection_result_fallback(_clipboard, target, text);
        };
        let result = guarded_write(&|| {
            current() && crate::host_document::macos::unchanged_before_write(target, &proof)
        });
        let reported_success = matches!(result, Ok(InsertOutcome::Inserted));
        let confirmed = (reported_success || needs_receipt(&result))
            && crate::host_document::macos::observe_paste_receipt(target, text, &proof, epoch);
        if reported_success && (!confirmed || !current()) {
            return Err(BackendError::new(
                BackendErrorCode::OutcomeUnknown,
                "selectionPolishWriteUnconfirmed",
            ));
        }
        (result, confirmed)
    };
    #[cfg(windows)]
    let (result, confirmed) = {
        let (result, caret) =
            crate::host_document::insert_with_delivery_check(target, text, current, || {
                let result = guarded_write(&current);
                let verify = needs_receipt(&result);
                (result, verify)
            });
        (result, caret.is_some())
    };
    if confirmed && current() {
        Ok(InsertOutcome::Inserted)
    } else {
        result
    }
}

pub(super) struct SelectionSlot {
    voice: bool,
    generation: u64,
    pub(super) cancelled: Arc<AtomicBool>,
    pub(super) ready: Option<SelectionTarget>,
}

struct SelectionCaptureReservation {
    targets: Arc<Mutex<HashMap<SessionId, SelectionSlot>>>,
    session_id: SessionId,
    generation: u64,
    cancelled: Arc<AtomicBool>,
    armed: bool,
}

impl SelectionCaptureReservation {
    fn commit(mut self) {
        self.armed = false;
    }
}

impl Drop for SelectionCaptureReservation {
    fn drop(&mut self) {
        if !self.armed {
            return;
        }
        let mut targets = self.targets.lock();
        if targets
            .get(&self.session_id)
            .is_some_and(|slot| slot.generation == self.generation)
        {
            if let Some(slot) = targets.remove(&self.session_id) {
                slot.cancelled.store(true, Ordering::Release);
            }
        }
    }
}

pub(super) struct NativeSelectionRuntime {
    bridge: Arc<dyn SelectionPlatformBridge>,
    pub(super) targets: Arc<Mutex<HashMap<SessionId, SelectionSlot>>>,
    pub(super) next_capture_generation: AtomicU64,
}

impl NativeSelectionRuntime {
    pub(super) fn new(
        preferences: Arc<openless_core::PreferencesStore>,
        clipboard: crate::insertion::Clipboard,
    ) -> Self {
        Self::with_bridge(Arc::new(NativeSelectionPlatformBridge {
            preferences,
            clipboard,
        }))
    }

    pub(super) fn with_bridge(bridge: Arc<dyn SelectionPlatformBridge>) -> Self {
        Self {
            bridge,
            targets: Arc::new(Mutex::new(HashMap::new())),
            next_capture_generation: AtomicU64::new(1),
        }
    }
    fn capture_with_authorization(
        &self,
        session_id: SessionId,
        supplied_text: Option<String>,
        voice: bool,
        authorization: Option<openless_core::SelectionCaptureAuthorization>,
    ) -> BoxFuture<'static, Result<openless_core::SelectionCapture, BackendError>> {
        if supplied_text.is_some() {
            return Box::pin(async {
                Err(BackendError::new(
                    BackendErrorCode::Unsupported,
                    "Native selection capture does not accept injected text",
                ))
            });
        }
        let bridge = Arc::clone(&self.bridge);
        let reservation = {
            let mut targets = self.targets.lock();
            if authorization
                .as_ref()
                .is_some_and(|authority| !authority.allows(session_id))
            {
                return Box::pin(async {
                    Err(BackendError::new(
                        BackendErrorCode::Cancelled,
                        "selection capture revoked",
                    ))
                });
            }
            if targets.contains_key(&session_id) {
                return Box::pin(async {
                    Err(BackendError::new(
                        BackendErrorCode::Busy,
                        "selection target is already reserved for this session",
                    ))
                });
            }
            let generation = match self.next_capture_generation.try_update(
                Ordering::Relaxed,
                Ordering::Relaxed,
                |generation| generation.checked_add(1),
            ) {
                Ok(generation) => generation,
                Err(_) => {
                    return Box::pin(async {
                        Err(BackendError::new(
                            BackendErrorCode::Internal,
                            "selection capture generation exhausted",
                        ))
                    })
                }
            };
            targets.retain(|_, slot| {
                if slot.voice == voice {
                    slot.cancelled.store(true, Ordering::Release);
                    false
                } else {
                    true
                }
            });
            let cancelled = Arc::new(AtomicBool::new(false));
            targets.insert(
                session_id,
                SelectionSlot {
                    voice,
                    generation,
                    cancelled: Arc::clone(&cancelled),
                    ready: None,
                },
            );
            SelectionCaptureReservation {
                targets: Arc::clone(&self.targets),
                session_id,
                generation,
                armed: true,
                cancelled,
            }
        };
        Box::pin(async move {
            if reservation.cancelled.load(Ordering::Acquire)
                || authorization
                    .as_ref()
                    .is_some_and(|authority| !authority.allows(session_id))
            {
                return Err(BackendError::new(
                    BackendErrorCode::Cancelled,
                    "selection capture expired",
                ));
            }
            let cancelled = Arc::clone(&reservation.cancelled);
            let worker_authorization = authorization.clone();
            let (capture, mut target) = runtime::spawn_blocking(move || {
                if cancelled.load(Ordering::Acquire)
                    || worker_authorization
                        .as_ref()
                        .is_some_and(|authority| !authority.allows(session_id))
                {
                    return Err(BackendError::new(
                        BackendErrorCode::Cancelled,
                        "selection capture expired",
                    ));
                }
                bridge.capture(voice)
            })
            .await
            .map_err(|error| BackendError::new(BackendErrorCode::Platform, error.to_string()))??;
            let mut targets = reservation.targets.lock();
            let slot = targets.get_mut(&session_id).filter(|slot| {
                slot.generation == reservation.generation
                    && !slot.cancelled.load(Ordering::Acquire)
                    && authorization
                        .as_ref()
                        .is_none_or(|authority| authority.allows(session_id))
            });
            let Some(slot) = slot else {
                target.cancelled.store(true, Ordering::Release);
                drop(targets);
                return Err(BackendError::new(
                    BackendErrorCode::Cancelled,
                    "selection capture expired",
                ));
            };
            if target.cancelled.load(Ordering::Acquire) {
                drop(targets);
                return Err(BackendError::new(
                    BackendErrorCode::Cancelled,
                    "selection capture cancelled",
                ));
            }
            target.cancelled = Arc::clone(&slot.cancelled);
            slot.ready = Some(SelectionTarget {
                target,
                preview: false,
            });
            drop(targets);
            reservation.commit();
            Ok(capture)
        })
    }
}

impl openless_core::SelectionRuntimeAdapter for NativeSelectionRuntime {
    fn capture(
        &self,
        session_id: SessionId,
        supplied_text: Option<String>,
    ) -> BoxFuture<'static, Result<openless_core::SelectionCapture, BackendError>> {
        self.capture_with_authorization(session_id, supplied_text, false, None)
    }

    fn capture_for_voice(
        &self,
        session_id: SessionId,
    ) -> BoxFuture<'static, Result<openless_core::SelectionCapture, BackendError>> {
        self.capture_with_authorization(session_id, None, true, None)
    }

    fn capture_authorized(
        &self,
        session_id: SessionId,
        supplied_text: Option<String>,
        authorization: openless_core::SelectionCaptureAuthorization,
    ) -> BoxFuture<'static, Result<openless_core::SelectionCapture, BackendError>> {
        self.capture_with_authorization(session_id, supplied_text, false, Some(authorization))
    }

    fn protect_original(
        &self,
        session_id: SessionId,
        text: String,
    ) -> BoxFuture<'static, Result<Option<u64>, BackendError>> {
        let bridge = Arc::clone(&self.bridge);
        let target = self
            .targets
            .lock()
            .get(&session_id)
            .and_then(|slot| slot.ready.as_ref())
            .map(|target| target.target.clone());
        Box::pin(async move {
            let target = target.ok_or_else(|| {
                BackendError::new(
                    BackendErrorCode::Cancelled,
                    "selection target is no longer active",
                )
            })?;
            runtime::spawn_blocking(move || {
                if target.cancelled.load(Ordering::Acquire) {
                    return Err(BackendError::new(
                        BackendErrorCode::Cancelled,
                        "selection session cancelled",
                    ));
                }
                bridge.protect_original(&target, &text)?;
                let revision = *target.original_clipboard.lock();
                Ok(revision)
            })
            .await
            .map_err(|error| BackendError::new(BackendErrorCode::Platform, error.to_string()))?
        })
    }

    fn apply(
        &self,
        session_id: SessionId,
        source_text: String,
        replacement_text: String,
    ) -> BoxFuture<'static, Result<InsertOutcome, BackendError>> {
        let bridge = Arc::clone(&self.bridge);
        let targets = Arc::clone(&self.targets);
        Box::pin(async move {
            let target = targets
                .lock()
                .get(&session_id)
                .and_then(|slot| slot.ready.clone())
                .ok_or_else(|| {
                    BackendError::new(
                        BackendErrorCode::Cancelled,
                        "selection target is no longer active",
                    )
                })?;
            runtime::spawn_blocking(move || {
                if target.target.cancelled.load(Ordering::Acquire) {
                    return Err(BackendError::new(
                        BackendErrorCode::Cancelled,
                        "selection session cancelled",
                    ));
                }
                bridge.apply(
                    &target.target,
                    &source_text,
                    &replacement_text,
                    target.preview,
                )
            })
            .await
            .map_err(|error| BackendError::new(BackendErrorCode::Platform, error.to_string()))?
        })
    }

    fn prepare_preview(
        &self,
        session_id: SessionId,
    ) -> BoxFuture<'static, Result<(), BackendError>> {
        let targets = Arc::clone(&self.targets);
        Box::pin(async move {
            let mut targets = targets.lock();
            let target = targets
                .get_mut(&session_id)
                .and_then(|slot| slot.ready.as_mut())
                .ok_or_else(|| {
                    BackendError::new(
                        BackendErrorCode::Cancelled,
                        "selection target is no longer active",
                    )
                })?;
            target.preview = true;
            Ok(())
        })
    }

    fn revert(
        &self,
        session_id: SessionId,
    ) -> BoxFuture<'static, Result<InsertOutcome, BackendError>> {
        let bridge = Arc::clone(&self.bridge);
        let targets = Arc::clone(&self.targets);
        Box::pin(async move {
            let target = targets
                .lock()
                .get(&session_id)
                .and_then(|slot| slot.ready.clone())
                .ok_or_else(|| {
                    BackendError::new(
                        BackendErrorCode::Cancelled,
                        "selection target is no longer active",
                    )
                })?;
            if target.target.cancelled.load(Ordering::Acquire) {
                return Err(BackendError::new(
                    BackendErrorCode::Cancelled,
                    "selection session cancelled",
                ));
            }
            bridge.revert(&target.target)
        })
    }

    fn cancel(&self, session_id: SessionId) -> BoxFuture<'static, Result<(), BackendError>> {
        if let Some(slot) = self.targets.lock().remove(&session_id) {
            slot.cancelled.store(true, Ordering::Release);
        }
        Box::pin(async { Ok(()) })
    }
}
