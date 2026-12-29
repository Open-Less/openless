use super::{map_insert_status, BackendSlot};
use crate::desktop_host::runtime;
use futures_util::future::BoxFuture;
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
    ) -> Result<(), BackendError> {
        crate::selection::protect_selection_original(target, text).map_err(|error| {
            log::warn!("[selection] protect_selection_original failed: {error}");
            BackendError::new(BackendErrorCode::Platform, "selectionOriginalCopyFailed")
        })
    }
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

struct NativeSelectionPlatformBridge(BackendSlot);

impl SelectionPlatformBridge for NativeSelectionPlatformBridge {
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
        let mut target = crate::selection::capture_selection_insertion_target();
        if !crate::selection::selection_insertion_target_is_captured(&target)
            || !crate::selection::capture_is_current(&target)
        {
            return Err(BackendError::new(
                BackendErrorCode::Platform,
                "selectionPolishTargetUnavailable",
            ));
        }
        let source_app = crate::selection::front_app_for_target(&target);
        let text = crate::selection::capture_selection_text(&mut target)?;
        if !crate::selection::capture_is_current(&target) {
            return Err(BackendError::new(
                BackendErrorCode::Cancelled,
                "selectionPolishTargetChanged",
            ));
        }
        let text = match text {
            Some(text) if !text.is_empty() => text,
            _ if allow_caret && crate::selection::verified_caret(&target) => {
                *target.original_clipboard.lock() = crate::insertion::clipboard_sequence();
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
        if reactivate && !crate::selection::reactivate_selection_insertion_target(target) {
            return crate::selection::selection_result_fallback(target, replacement_text);
        }
        if source_text.is_empty() {
            let Some(core) = self.0.lock().as_ref().and_then(std::sync::Weak::upgrade) else {
                return Err(BackendError::new(
                    BackendErrorCode::Cancelled,
                    "Core unavailable",
                ));
            };
            let prefs = core.get_preferences();
            let expected = *target.original_clipboard.lock();
            if expected.is_none() || !crate::selection::verified_caret(target) {
                return crate::selection::selection_result_fallback(target, replacement_text);
            }
            return apply_with_receipt(target, source_text, replacement_text, |inserter| {
                map_insert_status(inserter.insert_guarded(
                    replacement_text,
                    prefs.restore_clipboard_after_paste,
                    prefs.paste_shortcut,
                    expected,
                    || crate::selection::verified_caret(target),
                ))
            });
        }
        let validation = crate::selection::validate_selection_insertion_target(target, source_text);
        if validation.error_code().is_some() {
            return crate::selection::selection_result_fallback(target, replacement_text);
        }
        let result = apply_with_receipt(target, source_text, replacement_text, |_inserter| {
            crate::selection::insert_selection_result(
                target,
                source_text,
                replacement_text,
                #[cfg(target_os = "macos")]
                _inserter,
            )
        });
        match result {
            Err(error) if error.code == BackendErrorCode::OutcomeUnknown => {
                // Only a guarded clipboard backup remains safe after submission.
                openless_desktop_host::selection::direct_delivery::fallback_result(
                    error,
                    crate::selection::selection_result_fallback(target, replacement_text),
                )
            }
            other => other,
        }
    }
}

fn needs_receipt(result: &Result<InsertOutcome, BackendError>) -> bool {
    matches!(result, Ok(InsertOutcome::PasteSent))
        || result
            .as_ref()
            .is_err_and(|error| error.code == BackendErrorCode::OutcomeUnknown)
}

/// Selection edits and caret-only voice actions need the same before/after
/// evidence as ordinary dictation. The writer is consumed exactly once.
fn apply_with_receipt(
    target: &crate::selection::SelectionInsertionTarget,
    _source: &str,
    text: &str,
    write: impl FnOnce(&crate::insertion::TextInserter) -> Result<InsertOutcome, BackendError>,
) -> Result<InsertOutcome, BackendError> {
    let epoch = openless_core::dictation_references::observed_input_epoch();
    let current = || {
        !crate::selection::selection_insertion_target_is_cancelled(target)
            && openless_core::dictation_references::observed_input_epoch() == epoch
    };
    let guarded_write = |inserter: &crate::insertion::TextInserter| {
        if !current() {
            return Err(BackendError::new(
                BackendErrorCode::Cancelled,
                "selectionPolishTargetChanged",
            ));
        }
        write(inserter)
    };
    #[cfg(target_os = "macos")]
    let (result, confirmed) = {
        let Some(proof) = crate::host_document::macos::paste_baseline(target, _source, text)
            .filter(|proof| crate::host_document::macos::unchanged_before_write(target, proof))
            .map(Arc::new)
        else {
            return crate::selection::selection_result_fallback(target, text);
        };
        let inserter = crate::insertion::TextInserter::for_selection(target, epoch, proof.clone());
        let result = guarded_write(&inserter);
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
                let result = guarded_write(&crate::insertion::TextInserter::new());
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
    pub(super) fn new(backend: BackendSlot) -> Self {
        Self::with_bridge(Arc::new(NativeSelectionPlatformBridge(backend)))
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
