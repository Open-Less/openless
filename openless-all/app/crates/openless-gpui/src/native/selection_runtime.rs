#[derive(Clone)]
struct DesktopSelectionTarget {
    target: crate::selection::SelectionInsertionTarget,
    preview: bool,
}

trait SelectionPlatformBridge: Send + Sync {
    fn capture(
        &self,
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
        crate::selection::protect_selection_original(target, text).map_err(|_| {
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

struct NativeSelectionPlatformBridge;

impl SelectionPlatformBridge for NativeSelectionPlatformBridge {
    fn capture(
        &self,
    ) -> Result<
        (
            openless_core::SelectionCapture,
            crate::selection::SelectionInsertionTarget,
        ),
        BackendError,
    > {
        let (selection, target) = crate::selection::resolve_selection_workspace_capture();
        let selection = selection.ok_or_else(|| {
            BackendError::new(
                BackendErrorCode::InvalidArgument,
                "selectionPolishNoSelection",
            )
        })?;
        // A head/tail stand-in must never become the source of a paste. The
        // final validation also compares against the full live selection, but
        // refusing here avoids sending the omitted middle's absence to the model.
        if selection.omits_middle {
            return Err(BackendError::new(
                BackendErrorCode::InvalidArgument,
                "selectionPolishSelectionTooLong",
            ));
        }
        if !crate::selection::selection_insertion_target_is_captured(&target) {
            return Err(BackendError::new(
                BackendErrorCode::Platform,
                "selectionPolishTargetUnavailable",
            ));
        }
        Ok((
            openless_core::SelectionCapture {
                text: selection.text,
                source_app: selection.source_app,
            },
            target,
        ))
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
        let validation = crate::selection::validate_selection_insertion_target(target, source_text);
        if validation.error_code().is_some() {
            return crate::selection::selection_result_fallback(target, replacement_text);
        }
        crate::selection::insert_selection_result(target, source_text, replacement_text)
    }
}

struct DesktopSelectionSlot {
    generation: u64,
    cancelled: Arc<AtomicBool>,
    ready: Option<DesktopSelectionTarget>,
}

struct DesktopSelectionCaptureReservation {
    targets: Arc<Mutex<HashMap<SessionId, DesktopSelectionSlot>>>,
    session_id: SessionId,
    generation: u64,
    cancelled: Arc<AtomicBool>,
    armed: bool,
}

impl Drop for DesktopSelectionCaptureReservation {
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

struct DesktopSelectionRuntime {
    bridge: Arc<dyn SelectionPlatformBridge>,
    targets: Arc<Mutex<HashMap<SessionId, DesktopSelectionSlot>>>,
    next_capture_generation: AtomicU64,
}

impl DesktopSelectionRuntime {
    fn new() -> Self {
        Self::with_bridge(Arc::new(NativeSelectionPlatformBridge))
    }

    fn with_bridge(bridge: Arc<dyn SelectionPlatformBridge>) -> Self {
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
        authorization: Option<openless_core::SelectionCaptureAuthorization>,
    ) -> BoxFuture<'static, Result<openless_core::SelectionCapture, BackendError>> {
        if supplied_text.is_some() {
            return Box::pin(async {
                Err(BackendError::new(
                    BackendErrorCode::Unsupported,
                    "Desktop selection capture does not accept injected text",
                ))
            });
        }
        let bridge = Arc::clone(&self.bridge);
        // Reserve before returning the future: pending/unpolled capture is
        // already cancellable, and can never publish over a later generation.
        let mut reservation = {
            let mut targets = self.targets.lock();
            // Core revokes A before making cancellation/B visible. Check under
            // the same lock that serializes A/B reservation, before touching B.
            // An unlocked "still active" check before this section is not enough.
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
            let generation = match self.next_capture_generation.fetch_update(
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
            for slot in targets.values() {
                slot.cancelled.store(true, Ordering::Release);
            }
            targets.clear();
            let cancelled = Arc::new(AtomicBool::new(false));
            targets.insert(
                session_id,
                DesktopSelectionSlot {
                    generation,
                    cancelled: Arc::clone(&cancelled),
                    ready: None,
                },
            );
            DesktopSelectionCaptureReservation {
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
            let (capture, mut target) = executor()
                .spawn_blocking(move || {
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
                    bridge.capture()
                })
                .await
                .map_err(|error| {
                    BackendError::new(BackendErrorCode::Platform, error.to_string())
                })??;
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
            slot.ready = Some(DesktopSelectionTarget {
                target,
                preview: false,
            });
            drop(targets);
            reservation.armed = false;
            Ok(capture)
        })
    }
}

impl openless_core::SelectionRuntimeAdapter for DesktopSelectionRuntime {
    fn capture(
        &self,
        session_id: SessionId,
        supplied_text: Option<String>,
    ) -> BoxFuture<'static, Result<openless_core::SelectionCapture, BackendError>> {
        self.capture_with_authorization(session_id, supplied_text, None)
    }

    fn capture_authorized(
        &self,
        session_id: SessionId,
        supplied_text: Option<String>,
        authorization: openless_core::SelectionCaptureAuthorization,
    ) -> BoxFuture<'static, Result<openless_core::SelectionCapture, BackendError>> {
        self.capture_with_authorization(session_id, supplied_text, Some(authorization))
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
            executor()
                .spawn_blocking(move || {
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
            executor()
                .spawn_blocking(move || {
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
        // Invalidate immediately, even when the caller has not polled cancel's
        // completion future or the native capture/protection worker is queued.
        if let Some(slot) = self.targets.lock().remove(&session_id) {
            slot.cancelled.store(true, Ordering::Release);
        }
        Box::pin(async { Ok(()) })
    }
}

/// Native options belong to the target captured at the recording edge, even
/// when Core defers preparing insertion until the recording stops.
#[allow(dead_code)]
#[derive(Clone, Debug, PartialEq, Eq)]
struct FrozenNativeInsertionParams {
    macos_newline_mode: openless_core::shared_types::MacosNewlineMode,
    windows_insertion_mode: openless_core::shared_types::WindowsInsertionMode,
    windows_sendinput_newline_mode: openless_core::shared_types::WindowsSendInputNewlineMode,
    windows_composition_input: bool,
    insert_at_current_cursor: bool,
    allow_non_tsf_fallback: bool,
    restore_clipboard_after_paste: bool,
    paste_shortcut: openless_core::shared_types::PasteShortcut,
}

impl FrozenNativeInsertionParams {
    fn retains_cleanup_on_terminal_error(&self) -> bool {
        cfg!(windows)
    }

    fn from_preferences(
        preferences: &crate::types::UserPreferences,
        front_app: Option<&str>,
    ) -> Self {
        Self {
            macos_newline_mode: openless_core::streaming_insert::resolve_macos_newline_mode(
                preferences.macos_newline_mode,
                front_app,
            ),
            windows_insertion_mode: preferences.windows_insertion_mode,
            windows_sendinput_newline_mode: preferences.windows_sendinput_newline_mode,
            windows_composition_input: preferences.windows_composition_input,
            insert_at_current_cursor: preferences.insert_at_current_cursor,
            allow_non_tsf_fallback: preferences.allow_non_tsf_insertion_fallback,
            restore_clipboard_after_paste: preferences.restore_clipboard_after_paste,
            paste_shortcut: preferences.paste_shortcut,
        }
    }

    fn from_context(context: &DictationContext) -> Self {
        Self {
            macos_newline_mode: context.insertion.macos_newline_mode,
            windows_insertion_mode: context.insertion.windows_insertion_mode,
            windows_sendinput_newline_mode: context.insertion.windows_sendinput_newline_mode,
            windows_composition_input: context.insertion.composition_input,
            insert_at_current_cursor: context.insertion.insert_at_current_cursor,
            allow_non_tsf_fallback: context.insertion.allow_non_tsf_fallback,
            restore_clipboard_after_paste: context.insertion.restore_clipboard_after_paste,
            paste_shortcut: context.insertion.paste_shortcut,
        }
    }
}
