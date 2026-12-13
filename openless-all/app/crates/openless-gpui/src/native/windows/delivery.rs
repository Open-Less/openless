#[derive(Clone)]
pub(crate) struct DesktopTextInserter {
    placement: Arc<EditTargets>,
    backend: BackendSlot,
    insertion_target: Option<crate::selection::SelectionInsertionTarget>,
    frozen_params: Option<FrozenNativeInsertionParams>,
    ime_target: Option<crate::windows_ime_ipc::ImeSubmitTarget>,
    windows_ime: Arc<crate::windows_ime_session::WindowsImeSessionController>,
}

impl DesktopTextInserter {
    fn new(placement: Arc<EditTargets>, backend: BackendSlot) -> Self {
        Self {
            placement,
            backend,
            insertion_target: None,
            frozen_params: None,
            ime_target: None,
            windows_ime: Arc::new(crate::windows_ime_session::WindowsImeSessionController::new()),
        }
    }

    fn native_params(&self, context: &DictationContext) -> FrozenNativeInsertionParams {
        self.frozen_params
            .clone()
            .unwrap_or_else(|| FrozenNativeInsertionParams::from_context(context))
    }
}

impl DesktopTextInserter {
    fn capture_bound_target(
        &self,
        session_id: Option<SessionId>,
        preferences: Option<&crate::types::UserPreferences>,
    ) -> Option<CapturedTextTarget> {
        let insertion_target = crate::selection::capture_selection_insertion_target();
        let front_app = crate::selection::front_app_for_target(&insertion_target);
        let freeze = |prefs: &crate::types::UserPreferences| {
            FrozenNativeInsertionParams::from_preferences(prefs, front_app.as_deref())
        };
        let frozen = preferences.map(freeze).or_else(|| {
            self.backend
                .lock()
                .as_ref()
                .and_then(std::sync::Weak::upgrade)
                .map(|backend| freeze(&backend.get_preferences()))
        });
        if crate::selection::selection_insertion_target_is_captured(&insertion_target) {
            if let Some(id) = session_id {
                crate::dictation_references::bind_target(id);
            }
        }
        let ime_target = insertion_target.ime_submit_target();
        Some(CapturedTextTarget {
            inserter: Arc::new(Self {
                insertion_target: Some(insertion_target.clone()),
                frozen_params: frozen,
                ime_target,
                ..self.clone()
            }),
            host_context: Arc::new(DesktopHostContextAdapter::for_target(
                insertion_target,
                self.backend.clone(),
            )),
        })
    }
}
impl CoreTextInserter for DesktopTextInserter {
    fn resolve_session_policy(
        &self,
        preferences: &crate::types::UserPreferences,
        _front_app: Option<&str>,
    ) -> openless_core::InsertionSessionPolicy {
        {
            use openless_core::shared_types::WindowsInsertionMode;
            let mode = self
                .frozen_params
                .as_ref()
                .map_or(preferences.windows_insertion_mode, |params| {
                    params.windows_insertion_mode
                });
            let composition = self
                .frozen_params
                .as_ref()
                .map_or(preferences.windows_composition_input, |params| {
                    params.windows_composition_input
                });
            let insert_at_current_cursor = self
                .frozen_params
                .as_ref()
                .map_or(preferences.insert_at_current_cursor, |params| {
                    params.insert_at_current_cursor
                });
            openless_core::InsertionSessionPolicy {
                allow_streaming: mode == WindowsInsertionMode::SendInput,
                composition_input: composition
                    && mode == WindowsInsertionMode::Tsf
                    && !insert_at_current_cursor,
            }
        }
    }

    fn dictation_references(
        &self,
        session_id: SessionId,
    ) -> Vec<openless_core::dictation_references::Reference> {
        crate::dictation_references::references(session_id)
    }
    fn enrich_dictation_text(
        &self,
        session_id: SessionId,
        text: String,
        duration_ms: u64,
    ) -> String {
        crate::dictation_references::enrich(session_id, text, duration_ms)
    }
    fn defer_preparation_until_stop(&self) -> bool {
        true
    }
    fn capture_target(&self) -> Option<CapturedTextTarget> {
        self.capture_bound_target(None, None)
    }
    fn capture_target_for_session(&self, session_id: SessionId) -> Option<CapturedTextTarget> {
        self.capture_bound_target(Some(session_id), None)
    }
    fn capture_target_with_preferences(
        &self,
        session_id: SessionId,
        preferences: &crate::types::UserPreferences,
    ) -> Option<CapturedTextTarget> {
        self.capture_bound_target(Some(session_id), Some(preferences))
    }

    fn begin(
        &self,
        session_id: SessionId,
        context: Arc<DictationContext>,
    ) -> BoxFuture<'static, Result<Arc<dyn TextInsertionSession>, BackendError>> {
        let placement = Arc::clone(&self.placement);
        let backend = Arc::clone(&self.backend);
        let insertion_target = self.insertion_target.clone();
        let frozen_params = self.native_params(&context);
        let ime_target = self.ime_target;
        let windows_ime = Arc::clone(&self.windows_ime);
        Box::pin(async move {
            // Keep the stable capture-time target while preparing native resources
            // only when this session owns Core's ordered finalization.
            let insertion_target = insertion_target
                .unwrap_or_else(crate::selection::capture_selection_insertion_target);
            let ime_target = ime_target.or_else(|| insertion_target.ime_submit_target());
            placement
                .lock()
                .remember(session_id, insertion_target.clone());
            let session = Arc::new(DesktopTextInsertionSession {
                session_id,
                backend,
                context,
                insertion_target,
                frozen_params,
                finished: Arc::new(AtomicBool::new(false)),
                finish_claimed: Arc::default(),
                windows_ime,
                ime_target,
                composition: Arc::new(WindowsComposition::new()),
            });
            if session.context.insertion.composition_input
                && !crate::dictation_references::active(session_id)
            {
                log::info!(
                    "[core-adapter] TSF composition enabled mode={:?} target={:?} stable_transcription={}",
                    session.frozen_params.windows_insertion_mode,
                    session.ime_target,
                    session.context.recording.transcribe_after_stop,
                );
                // Re-activate the captured control immediately before the posted native prime. The
                // DLL also validates the captured focus handle at dispatch time, so a focus change
                // during the IPC round-trip cannot prime a different document.
                if let Err(error) = session.restore_insertion_target() {
                    log::warn!(
                        "[core-adapter] could not reactivate TSF composition target: {error}"
                    );
                } else if let Err(error) = session.update_composition_text(String::new()).await {
                    log::warn!("[core-adapter] could not prime TSF composition context: {error}");
                } else {
                    log::info!("[core-adapter] TSF composition context primed");
                }
            } else {
                log::info!(
                    "[core-adapter] TSF composition disabled mode={:?} stable_transcription={}",
                    session.frozen_params.windows_insertion_mode,
                    session.context.recording.transcribe_after_stop,
                );
            }
            Ok(session as Arc<dyn TextInsertionSession>)
        })
    }
}

#[derive(Clone)]
struct DesktopTextInsertionSession {
    session_id: SessionId,
    backend: BackendSlot,
    context: Arc<DictationContext>,
    insertion_target: crate::selection::SelectionInsertionTarget,
    frozen_params: FrozenNativeInsertionParams,
    finished: Arc<AtomicBool>,
    finish_claimed: Arc<AtomicBool>,
    windows_ime: Arc<crate::windows_ime_session::WindowsImeSessionController>,
    ime_target: Option<crate::windows_ime_ipc::ImeSubmitTarget>,
    composition: Arc<WindowsComposition>,
}

/// Composition ownership is stable for one insertion session while submit tokens change per request.
/// Seed the sequence from a fresh UUID so a restart cannot reliably reuse an owner that a host still
/// associates with an abandoned native composition.
static NEXT_COMPOSITION_OWNER: AtomicU32 = AtomicU32::new(0);

static COMPOSITION_OWNER_START: std::sync::OnceLock<u32> = std::sync::OnceLock::new();

fn composition_process_instance_id() -> u32 {
    *COMPOSITION_OWNER_START.get_or_init(|| (uuid::Uuid::new_v4().as_u128() as u32).max(1))
}

fn next_composition_owner() -> u32 {
    let start = composition_process_instance_id();
    let sequence = NEXT_COMPOSITION_OWNER.fetch_add(1, Ordering::Relaxed);
    start.wrapping_add(sequence).max(1)
}

/// Live composition state of one Windows TSF dictation.
#[derive(Default)]
struct WindowsComposition {
    /// Stable owner for the composition across per-request IPC tokens.
    owner: u32,
    /// An update was sent, so the host may hold a composition or leftover DLL state. The
    /// dictation must then end with a Finish, even if that update failed, so the next
    /// dictation never inherits it.
    attempted: AtomicBool,
    /// At least one update was accepted and completed by the native host.
    succeeded: AtomicBool,
    /// The host refused or lost an update; the composition can no longer be trusted.
    broken: AtomicBool,
    /// Another insertion owns the native composition. This session never acquired native
    /// ownership and must not attempt cleanup or use non-TSF fallback beside it.
    conflicted: AtomicBool,
    /// A plain TSF commit discovered native composition state that must be canceled before this
    /// insertion can be released. Unlike `attempted`, this does not claim the current owner.
    cleanup_required: AtomicBool,
}

impl WindowsComposition {
    fn new() -> Self {
        Self {
            owner: next_composition_owner(),
            ..Self::default()
        }
    }
}

enum WindowsCompositionSubmitResult {
    Status(crate::types::InsertStatus),
    NotDispatched,
    DefiniteFailure(BackendError),
    CompositionConflict(BackendError),
    CompositionRecoveryRequired(BackendError),
}

impl DesktopTextInsertionSession {
    fn composition_in_use(&self) -> bool {
        self.composition.attempted.load(Ordering::Acquire)
    }

    fn composition_conflicted(&self) -> bool {
        self.composition.conflicted.load(Ordering::Acquire)
    }

    fn composition_cleanup_required(&self) -> bool {
        self.composition.cleanup_required.load(Ordering::Acquire)
    }

    fn composition_conflict_error() -> BackendError {
        BackendError::new(
            BackendErrorCode::Platform,
            "another dictation owns a live TSF composition",
        )
    }

    async fn submit_composition_outcome(
        &self,
        op: crate::windows_ime_protocol::ImeSubmitOp,
        text: String,
        allow_same_process_fallback: bool,
    ) -> Result<WindowsCompositionSubmitResult, BackendError> {
        if !matches!(op, crate::windows_ime_protocol::ImeSubmitOp::Cancel)
            && crate::selection::selection_insertion_target_is_cancelled(&self.insertion_target)
        {
            return Err(BackendError::new(
                BackendErrorCode::Cancelled,
                "TSF insertion cancelled",
            ));
        }
        let request = crate::windows_ime_ipc::ImeSubmitRequest {
            session_id: self.session_id.to_string(),
            text,
            created_at: chrono::Utc::now().to_rfc3339(),
            target: self.ime_target,
            op,
            composition_owner: self.composition.owner,
            composition_process_id: composition_process_instance_id(),
            allow_same_process_fallback,
        };
        match self.windows_ime.submit(request).await {
            Ok(status) => Ok(WindowsCompositionSubmitResult::Status(status)),
            Err(error) if error.is_outcome_unknown() => Err(BackendError::new(
                BackendErrorCode::OutcomeUnknown,
                error.to_string(),
            )),
            Err(error) if error.is_not_dispatched() => {
                Ok(WindowsCompositionSubmitResult::NotDispatched)
            }
            Err(error) if error.is_composition_conflict() => {
                Ok(WindowsCompositionSubmitResult::CompositionConflict(
                    BackendError::new(BackendErrorCode::Platform, error.to_string()),
                ))
            }
            Err(error) if error.is_composition_recovery_required() => {
                Ok(WindowsCompositionSubmitResult::CompositionRecoveryRequired(
                    BackendError::new(BackendErrorCode::Platform, error.to_string()),
                ))
            }
            Err(error) if error.is_target_unavailable() => {
                Ok(WindowsCompositionSubmitResult::DefiniteFailure(
                    BackendError::new(BackendErrorCode::Platform, error.to_string())
                        .target_unavailable(),
                ))
            }
            Err(error) => Ok(WindowsCompositionSubmitResult::DefiniteFailure(
                BackendError::new(BackendErrorCode::Platform, error.to_string()),
            )),
        }
    }

    async fn submit_composition(
        &self,
        op: crate::windows_ime_protocol::ImeSubmitOp,
        text: String,
    ) -> Result<crate::types::InsertStatus, BackendError> {
        match self.submit_composition_outcome(op, text, false).await? {
            WindowsCompositionSubmitResult::Status(status) => Ok(status),
            WindowsCompositionSubmitResult::NotDispatched => Ok(crate::types::InsertStatus::Failed),
            WindowsCompositionSubmitResult::CompositionConflict(error) => Err(error),
            WindowsCompositionSubmitResult::CompositionRecoveryRequired(error) => Err(error),
            WindowsCompositionSubmitResult::DefiniteFailure(_) => {
                Ok(crate::types::InsertStatus::Failed)
            }
        }
    }

    async fn clear_composition(
        &self,
        allow_same_process_fallback: bool,
    ) -> Result<(), BackendError> {
        let mut last_error = BackendError::new(
            BackendErrorCode::Platform,
            "the host refused to clear the live composition",
        );
        for attempt in 0..3 {
            match self
                .submit_composition_outcome(
                    crate::windows_ime_protocol::ImeSubmitOp::Cancel,
                    String::new(),
                    allow_same_process_fallback,
                )
                .await
            {
                Ok(WindowsCompositionSubmitResult::Status(
                    crate::types::InsertStatus::Inserted,
                ))
                | Ok(WindowsCompositionSubmitResult::NotDispatched) => {
                    self.composition.attempted.store(false, Ordering::Release);
                    self.composition.succeeded.store(false, Ordering::Release);
                    self.composition.broken.store(false, Ordering::Release);
                    self.composition.conflicted.store(false, Ordering::Release);
                    self.composition
                        .cleanup_required
                        .store(false, Ordering::Release);
                    return Ok(());
                }
                Ok(WindowsCompositionSubmitResult::Status(_)) => {
                    last_error = BackendError::new(
                        BackendErrorCode::Platform,
                        "the host refused to clear the live composition",
                    );
                }
                Ok(WindowsCompositionSubmitResult::CompositionConflict(error))
                | Ok(WindowsCompositionSubmitResult::CompositionRecoveryRequired(error))
                | Ok(WindowsCompositionSubmitResult::DefiniteFailure(error)) => {
                    last_error = error;
                }
                Err(error) => last_error = error,
            }
            if attempt < 2 {
                tokio::time::sleep(std::time::Duration::from_millis(25)).await;
            }
        }
        Err(last_error)
    }

    /// Shows `text` as the live composition, replacing the previous update.
    async fn update_composition_text(&self, text: String) -> Result<(), BackendError> {
        if crate::dictation_references::active(self.session_id) {
            return Err(BackendError::new(
                BackendErrorCode::Unsupported,
                "materials require ordered final delivery",
            ));
        }
        if self.finished.load(Ordering::Acquire) {
            return Err(BackendError::new(
                BackendErrorCode::Cancelled,
                "text insertion session is closed",
            ));
        }
        if self.composition.broken.load(Ordering::Acquire) {
            return Err(BackendError::new(
                BackendErrorCode::Platform,
                "the previous TSF composition submit failed",
            ));
        }
        if self.composition_conflicted() {
            return Err(Self::composition_conflict_error());
        }
        if self.frozen_params.windows_insertion_mode
            != openless_core::shared_types::WindowsInsertionMode::Tsf
        {
            return Err(BackendError::new(
                BackendErrorCode::Unsupported,
                "composition display requires TSF insertion",
            ));
        }

        // A restarted OpenLess process may need one native cancel before the new process can open
        // its composition. Keep this retry iterative: recursive async self-awaits do not compile
        // because they create an infinitely sized future.
        let mut recovered = false;
        loop {
            if self.finished.load(Ordering::Acquire) {
                return Err(BackendError::new(
                    BackendErrorCode::Cancelled,
                    "text insertion session is closed",
                ));
            }
            let had_succeeded = self.composition.succeeded.load(Ordering::Acquire);
            // Record the attempt before sending it: an outcome-unknown update may have reached the
            // host, so the final write has to close it. A definite rejection before dispatch is
            // distinguishable below and can still use the normal non-TSF fallback.
            self.composition.attempted.store(true, Ordering::Release);
            match self
                .submit_composition_outcome(
                    crate::windows_ime_protocol::ImeSubmitOp::Update,
                    text.clone(),
                    false,
                )
                .await
            {
                Ok(WindowsCompositionSubmitResult::Status(
                    crate::types::InsertStatus::Inserted,
                )) => {
                    self.composition.succeeded.store(true, Ordering::Release);
                    return Ok(());
                }
                Ok(WindowsCompositionSubmitResult::Status(_)) => {
                    // The native request was dispatched. StartComposition may have succeeded before
                    // a later range/edit operation rejected the update, so retain the cleanup latch.
                    self.composition.broken.store(true, Ordering::Release);
                    return Err(BackendError::new(
                        BackendErrorCode::Platform,
                        "the host refused the composition update",
                    ));
                }
                Ok(WindowsCompositionSubmitResult::CompositionRecoveryRequired(_)) => {
                    if recovered {
                        self.composition.broken.store(true, Ordering::Release);
                        return Err(BackendError::new(
                            BackendErrorCode::Platform,
                            "the host still owns an abandoned TSF composition after recovery",
                        ));
                    }
                    // Native recovery first cancels the prior process's context. Retry the same
                    // update so the new composition is resolved from the current focused TSF context.
                    self.clear_composition(false).await?;
                    recovered = true;
                }
                Ok(WindowsCompositionSubmitResult::NotDispatched) => {
                    // No native edit session started, so no composition cleanup is required.
                    self.composition.attempted.store(false, Ordering::Release);
                    self.composition.broken.store(true, Ordering::Release);
                    return Err(BackendError::new(
                        BackendErrorCode::Platform,
                        "the host rejected the composition before dispatch",
                    ));
                }
                Ok(WindowsCompositionSubmitResult::DefiniteFailure(error)) => {
                    // A message rejected before dispatch cannot have opened a native composition. If
                    // no earlier update succeeded, normal non-TSF fallback remains safe.
                    if !had_succeeded {
                        self.composition.attempted.store(false, Ordering::Release);
                    }
                    self.composition.broken.store(true, Ordering::Release);
                    return Err(error);
                }
                Ok(WindowsCompositionSubmitResult::CompositionConflict(error)) => {
                    // Another insertion owns native composition state. This insertion never
                    // acquired ownership, so it must not retry cleanup with its owner or fall back
                    // beside the other insertion's live composition.
                    self.composition.attempted.store(false, Ordering::Release);
                    self.composition.succeeded.store(false, Ordering::Release);
                    self.composition.conflicted.store(true, Ordering::Release);
                    self.composition.broken.store(true, Ordering::Release);
                    return Err(error);
                }
                Err(error) => {
                    // An outcome-unknown request may already have reached the host.
                    self.composition.broken.store(true, Ordering::Release);
                    return Err(error);
                }
            }
        }
    }

    fn restore_insertion_target(&self) -> Result<(), BackendError> {
        if self.frozen_params.insert_at_current_cursor {
            if crate::selection::selection_insertion_target_is_cancelled(&self.insertion_target) {
                return Err(BackendError::new(
                    BackendErrorCode::Cancelled,
                    "dictation was cancelled before text insertion",
                ));
            }
            return Ok(());
        }
        crate::selection::reactivate_dictation_insertion_target(&self.insertion_target)
            .then_some(())
            .ok_or_else(|| {
                BackendError::new(
                    BackendErrorCode::Platform,
                    "original text insertion target is unavailable",
                )
            })
    }

    async fn write_chunk(&self, text: String) -> Result<InsertWriteResult, BackendError> {
        if crate::dictation_references::active(self.session_id) {
            return Err(BackendError::new(
                BackendErrorCode::Unsupported,
                "materials require ordered final delivery",
            ));
        }
        self.restore_insertion_target()?;
        {
            // Defense in depth: composition owns the document until Finish. Typing
            // Unicode keystrokes now would leave the raw transcript behind.
            if self.composition_in_use() {
                return Err(BackendError::new(
                    BackendErrorCode::Unsupported,
                    "streaming insertion is disabled while a composition is open",
                ));
            }
            let chunk = text.clone();
            let newline_mode = self.frozen_params.windows_sendinput_newline_mode;
            let finished = Arc::clone(&self.finished);
            let target = self.insertion_target.clone();
            let current_cursor = self.frozen_params.insert_at_current_cursor;
            let written = executor()
                .spawn_blocking(move || {
                    if finished.load(Ordering::Acquire)
                        || !windows_paste_target_allows(current_cursor, &target)
                    {
                        return 0;
                    }
                    let result = crate::unicode_keystroke::type_unicode_chunk_with_options(
                        &chunk,
                        crate::unicode_keystroke::WindowsSendInputOptions { newline_mode },
                    );
                    let written = match result {
                        Ok(written) => written,
                        Err(error) => error.typed_chars(),
                    };
                    written
                })
                .await
                .map_err(|error| {
                    BackendError::new(
                        BackendErrorCode::Internal,
                        format!("join Desktop streaming insertion task: {error}"),
                    )
                })?;
            Ok(InsertWriteResult {
                written_chars: written,
            })
        }
    }

    async fn insert_final(&self, text: String) -> Result<InsertOutcome, BackendError> {
        {
            let parts = crate::dictation_references::delivery_plan(self.session_id, &text);
            if let Some(parts) = crate::insertion::material_delivery::prepare(parts, || {
                self.restore_insertion_target()
            })? {
                let target = self.insertion_target.clone();
                let restore = self.frozen_params.restore_clipboard_after_paste;
                let shortcut = self.frozen_params.paste_shortcut;
                let insert_at_current_cursor = self.frozen_params.insert_at_current_cursor;
                return executor()
                    .spawn_blocking(move || {
                        if crate::selection::selection_insertion_target_is_cancelled(&target) {
                            return Err(BackendError::new(
                                BackendErrorCode::Cancelled,
                                "dictation was cancelled before material delivery",
                            ));
                        }
                        if !insert_at_current_cursor
                            && !crate::selection::material_insertion_target_is_current(&target)
                        {
                            return Err(BackendError::new(
                                BackendErrorCode::InvalidState,
                                "original material target changed",
                            )
                            .target_unavailable());
                        }
                        let expected_position = if insert_at_current_cursor {
                            None
                        } else {
                            crate::host_document::focused_input_position()
                        };
                        let continuity = crate::insertion::material_delivery::TargetContinuity::new(
                            expected_position,
                            || {
                                if insert_at_current_cursor {
                                    !crate::selection::selection_insertion_target_is_cancelled(
                                        &target,
                                    )
                                } else {
                                    crate::selection::material_insertion_target_is_current(&target)
                                }
                            },
                            crate::host_document::focused_input_position,
                            openless_core::dictation_references::observed_input_epoch,
                        );
                        map_insert_status(
                            crate::insertion::TextInserter::new()
                                .insert_materials(&parts, restore, shortcut, continuity),
                        )
                    })
                    .await
                    .map_err(|error| {
                        BackendError::new(BackendErrorCode::Internal, error.to_string())
                    })?;
            }
        }
        {
            if self.composition_conflicted() {
                return Err(Self::composition_conflict_error());
            }
            if self.composition_in_use() {
                // An empty final result cancels the composition rather than deleting the text
                // that was selected when dictation began.
                if text.is_empty() {
                    self.clear_composition(false).await?;
                    return Ok(InsertOutcome::Inserted);
                }
                // A composition owns its original TSF context. Revalidating the foreground
                // selection first would reject a valid finish after the user changed focus.
                let status = self
                    .submit_composition(
                        crate::windows_ime_protocol::ImeSubmitOp::Finish,
                        text.clone(),
                    )
                    .await?;
                if status == crate::types::InsertStatus::Inserted {
                    return map_insert_status(status);
                }
                // Do not report a successful clipboard fallback while the raw composition is
                // still visible. The caller retains the session and retries cleanup on cancel.
                self.clear_composition(false).await?;
                if self.frozen_params.allow_non_tsf_fallback {
                    return self.paste_fallback_if_same_window(text).await;
                }
                return map_insert_status(status);
            }
            if self.composition.broken.load(Ordering::Acquire) {
                // A composition update that was rejected before dispatch leaves no native range,
                // but retrying a plain TSF commit could select an unrelated same-process thread.
                // Reactivate the captured target and use the configured Windows fallback instead.
                match self.restore_insertion_target() {
                    Ok(()) => {}
                    Err(error) => {
                        if self.frozen_params.allow_non_tsf_fallback {
                            return self.paste_fallback_if_same_window(text).await;
                        }
                        return Err(error);
                    }
                }
                if self.frozen_params.allow_non_tsf_fallback {
                    let params = self.frozen_params.clone();
                    let target = self.insertion_target.clone();
                    let status = executor()
                        .spawn_blocking(move || windows_unicode_fallback(&params, &target, &text))
                        .await
                        .map_err(|error| {
                            BackendError::new(BackendErrorCode::Internal, error.to_string())
                        })?;
                    return map_insert_status(status);
                }
                return Err(BackendError::new(
                    BackendErrorCode::Platform,
                    "TSF composition could not be established on the captured target thread",
                ));
            }
        }
        if let Err(error) = self.restore_insertion_target() {
            // When the original target is unavailable, only paste if the exact same top-level
            // Windows window is still foreground; otherwise copy only without sending keystrokes.
            if self.frozen_params.allow_non_tsf_fallback {
                return self.paste_fallback_if_same_window(text).await;
            }
            return Err(error);
        }
        {
            let status = match self.frozen_params.windows_insertion_mode {
                openless_core::shared_types::WindowsInsertionMode::Tsf => {
                    let request = crate::windows_ime_ipc::ImeSubmitRequest::plain_commit(
                        self.session_id.to_string(),
                        text.clone(),
                        self.ime_target,
                        composition_process_instance_id(),
                    );
                    let mut recovered = false;
                    let status = loop {
                        if crate::selection::selection_insertion_target_is_cancelled(
                            &self.insertion_target,
                        ) {
                            return Err(BackendError::new(
                                BackendErrorCode::Cancelled,
                                "TSF commit cancelled",
                            ));
                        }
                        match self.windows_ime.submit(request.clone()).await {
                            Ok(status) => break status,
                            Err(error) if error.is_outcome_unknown() => {
                                log::warn!("[core-adapter] TSF outcome is unknown: {error}");
                                return Err(BackendError::new(
                                    BackendErrorCode::OutcomeUnknown,
                                    error.to_string(),
                                ));
                            }
                            Err(error) if error.is_composition_conflict() => {
                                // A same-process insertion owns the native composition. This
                                // session never acquired ownership, so it must not send a
                                // wrong-owner Cancel.
                                self.composition.conflicted.store(true, Ordering::Release);
                                return Err(BackendError::new(
                                    BackendErrorCode::Platform,
                                    error.to_string(),
                                ));
                            }
                            Err(error) if error.is_composition_recovery_required() => {
                                if recovered {
                                    self.composition
                                        .cleanup_required
                                        .store(true, Ordering::Release);
                                    self.composition.conflicted.store(true, Ordering::Release);
                                    return Err(BackendError::new(
                                        BackendErrorCode::Platform,
                                        "the prior TSF composition could not be recovered",
                                    ));
                                }
                                // Cancel the prior process's context, reactivate the captured
                                // target, and retry this same plain commit exactly once.
                                self.composition
                                    .cleanup_required
                                    .store(true, Ordering::Release);
                                self.clear_composition(true).await?;
                                if let Err(error) = self.restore_insertion_target() {
                                    if self.frozen_params.allow_non_tsf_fallback {
                                        return self.paste_fallback_if_same_window(text).await;
                                    }
                                    return Err(error);
                                }
                                recovered = true;
                            }
                            Err(error) => {
                                log::warn!("[core-adapter] TSF submit failed: {error}");
                                break crate::types::InsertStatus::Failed;
                            }
                        }
                    };
                    if status == crate::types::InsertStatus::Failed
                        && self.frozen_params.allow_non_tsf_fallback
                    {
                        let params = self.frozen_params.clone();
                        let target = self.insertion_target.clone();
                        executor()
                            .spawn_blocking(move || {
                                windows_unicode_fallback(&params, &target, &text)
                            })
                            .await
                            .map_err(|error| {
                                BackendError::new(BackendErrorCode::Internal, error.to_string())
                            })?
                    } else {
                        status
                    }
                }
                openless_core::shared_types::WindowsInsertionMode::SendInput => {
                    let params = self.frozen_params.clone();
                    let target = self.insertion_target.clone();
                    executor()
                        .spawn_blocking(move || windows_unicode_fallback(&params, &target, &text))
                        .await
                        .map_err(|error| {
                            BackendError::new(BackendErrorCode::Internal, error.to_string())
                        })?
                }
                openless_core::shared_types::WindowsInsertionMode::Paste => {
                    let backend = Arc::clone(&self.backend);
                    let observe = self.context.insertion.observe_edits;
                    let restore = self.frozen_params.restore_clipboard_after_paste;
                    let shortcut = self.frozen_params.paste_shortcut;
                    let target = self.insertion_target.clone();
                    let insert_at_current_cursor = self.frozen_params.insert_at_current_cursor;
                    executor()
                        .spawn_blocking(move || {
                            crate::host_document::insert_with_delivery_check(
                                &text,
                                || {
                                    observe
                                        && backend
                                            .lock()
                                            .as_ref()
                                            .and_then(|b| b.upgrade())
                                            .is_some_and(|b| {
                                                let prefs = b.get_preferences();
                                                prefs.vocabulary_learning_enabled
                                                    || prefs.expression_learning_enabled
                                            })
                                },
                                || {
                                    let inserter = crate::insertion::TextInserter::new();
                                    inserter.insert_guarded(&text, restore, shortcut, None, || {
                                        windows_paste_target_allows(
                                            insert_at_current_cursor,
                                            &target,
                                        )
                                    })
                                },
                            )
                        })
                        .await
                        .map_err(|error| {
                            BackendError::new(BackendErrorCode::Internal, error.to_string())
                        })?
                }
            };
            return map_insert_status(status);
        }
    }

    async fn copy_fallback(&self, text: String) -> Result<InsertOutcome, BackendError> {
        let target = self.insertion_target.clone();
        executor()
            .spawn_blocking(move || guarded_copy(&target, &text))
            .await
            .map_err(|error| {
                BackendError::new(
                    BackendErrorCode::Internal,
                    format!("join Desktop clipboard fallback task: {error}"),
                )
            })?
    }

    async fn paste_fallback_if_same_window(
        &self,
        text: String,
    ) -> Result<InsertOutcome, BackendError> {
        let target = self.insertion_target.clone();
        let params = self.frozen_params.clone();
        executor().spawn_blocking(move || {
            let allow_paste = windows_paste_target_allows(params.insert_at_current_cursor, &target);
            if allow_paste {
                log::info!(
                    "[core-adapter] Windows target guard passed (insert_at_current_cursor={}); falling back to guarded clipboard paste",
                    params.insert_at_current_cursor
                );
                map_insert_status(windows_clipboard_paste_fallback_guarded(
                    &params,
                    &text,
                    || windows_paste_target_allows(params.insert_at_current_cursor, &target),
                ))
            } else {
                log::info!(
                    "[core-adapter] Windows foreground window changed; copying transcript to clipboard without pasting"
                );
                guarded_copy(&target, &text)
            }
        })
        .await
        .map_err(|error| {
            BackendError::new(
                BackendErrorCode::Internal,
                format!("join Desktop clipboard paste fallback task: {error}"),
            )
        })?
    }

    async fn restore_platform_state(&self) -> Result<(), BackendError> {
        Ok(())
    }
}

impl TextInsertionSession for DesktopTextInsertionSession {
    fn retains_cleanup_on_terminal_error(&self) -> bool {
        self.frozen_params.retains_cleanup_on_terminal_error()
    }

    fn supports_streaming(&self) -> bool {
        {
            true
        }
    }

    fn supports_zero_typed_final_fallback(&self) -> bool {
        true
    }

    fn write(&self, text: String) -> BoxFuture<'static, Result<InsertWriteResult, BackendError>> {
        if self.finished.load(Ordering::Acquire) {
            return Box::pin(async {
                Err(BackendError::new(
                    BackendErrorCode::Cancelled,
                    "text insertion session is closed",
                ))
            });
        }
        let session = self.clone();
        Box::pin(async move { session.write_chunk(text).await })
    }

    fn update_composition(&self, text: String) -> BoxFuture<'static, Result<(), BackendError>> {
        let session = self.clone();
        Box::pin(async move { session.update_composition_text(text).await })
    }

    fn copy(&self, text: String) -> BoxFuture<'static, Result<(), BackendError>> {
        let session = self.clone();
        Box::pin(async move { session.copy_fallback(text).await.map(|_| ()) })
    }

    fn finish(
        &self,
        final_text: String,
    ) -> BoxFuture<'static, Result<InsertOutcome, BackendError>> {
        let session = self.clone();
        Box::pin(async move {
            {
                // Cleanup can be retried. A commit (including an uncertain TSF reply) cannot.
                if session.finish_claimed.swap(true, Ordering::AcqRel)
                    || session.finished.swap(true, Ordering::AcqRel)
                {
                    return Err(BackendError::new(
                        BackendErrorCode::InvalidState,
                        "text insertion session is already closed",
                    ));
                }
                // An empty final text still has to clear a live composition.
                let result = if final_text.is_empty()
                    && !session.composition_in_use()
                    && !session.composition_conflicted()
                {
                    Ok(InsertOutcome::Inserted)
                } else {
                    session.insert_final(final_text).await
                };
                if let Err(error) = session.restore_platform_state().await {
                    // A failed input-source restore cannot undo text already inserted. Keep the
                    // real delivery outcome — historically a false failure prompted retries that
                    // duplicated text; log the restore error regardless of insertion success.
                    log::warn!(
                        "[core-adapter] restore input state after insertion failed: {error}"
                    );
                }
                if result.is_err() {
                    // Keep the session cancellable so a failed or uncertain composition finish
                    // can still clear native TSF state before the registry entry is removed.
                    session.finished.store(false, Ordering::Release);
                }
                result
            }
        })
    }

    fn cancel(&self) -> BoxFuture<'static, Result<(), BackendError>> {
        self.insertion_target
            .cancelled
            .store(true, Ordering::Release);
        let session = self.clone();
        Box::pin(async move {
            {
                if session.finished.swap(true, Ordering::AcqRel) {
                    return Ok(());
                }
                let result = async {
                    {
                        if session.composition_in_use() || session.composition_cleanup_required() {
                            // Cancelled dictation must not leave its transcript in the document.
                            // A plain TSF commit can also discover an orphaned composition before
                            // this session has sent any update; clear that recovery obligation here.
                            let allow_same_process_fallback =
                                session.composition_cleanup_required();
                            session
                                .clear_composition(allow_same_process_fallback)
                                .await?;
                        }
                    }
                    session.restore_platform_state().await
                }
                .await;
                if result.is_err() {
                    // Keep a failed cancellation retryable so a transient native cleanup or
                    // platform restore failure cannot strand the composition permanently.
                    session.finished.store(false, Ordering::Release);
                }
                result
            }
        })
    }
}

const WINDOWS_LONG_FALLBACK_PASTE_THRESHOLD: usize = 120;

fn windows_paste_target_allows(
    insert_at_current_cursor: bool,
    target: &crate::selection::SelectionInsertionTarget,
) -> bool {
    !crate::selection::selection_insertion_target_is_cancelled(target)
        && (insert_at_current_cursor || crate::selection::windows_foreground_window_matches(target))
}

fn windows_clipboard_paste_fallback_guarded(
    params: &FrozenNativeInsertionParams,
    text: &str,
    still_current: impl FnMut() -> bool,
) -> crate::types::InsertStatus {
    let inserter = crate::insertion::TextInserter::new();
    let status = inserter.insert_via_clipboard_fallback_guarded(
        text,
        params.restore_clipboard_after_paste,
        params.paste_shortcut,
        still_current,
    );
    log::info!(
        "[core-adapter] Windows clipboard paste fallback finished status={status:?} shortcut={:?}",
        params.paste_shortcut
    );
    if matches!(
        status,
        crate::types::InsertStatus::Failed | crate::types::InsertStatus::NotRequested
    ) {
        inserter.copy_fallback(text)
    } else {
        status
    }
}

fn windows_unicode_fallback(
    params: &FrozenNativeInsertionParams,
    target: &crate::selection::SelectionInsertionTarget,
    text: &str,
) -> crate::types::InsertStatus {
    // When TSF fails on a long or multiline prompt, prefer an atomic clipboard paste over slow
    // char-by-char SendInput (which can drop characters or turn newlines into premature Enter).
    if params.windows_insertion_mode == openless_core::shared_types::WindowsInsertionMode::Tsf
        && params.allow_non_tsf_fallback
        && (text.chars().count() >= WINDOWS_LONG_FALLBACK_PASTE_THRESHOLD || text.contains('\n'))
    {
        log::info!(
            "[core-adapter] Windows TSF failed on long/multiline text ({} chars); using guarded clipboard paste fallback",
            text.chars().count()
        );
        return windows_clipboard_paste_fallback_guarded(params, text, || {
            windows_paste_target_allows(params.insert_at_current_cursor, target)
        });
    }

    // A TSF probe and the blocking queue can both outlive the original foreground.
    // Recheck at dispatch, including the explicit SendInput path.
    if !windows_paste_target_allows(params.insert_at_current_cursor, target) {
        return crate::types::InsertStatus::Failed;
    }
    let inserter = crate::insertion::TextInserter::new();
    let status = inserter.insert_via_unicode_keystrokes(
        text,
        crate::unicode_keystroke::WindowsSendInputOptions {
            newline_mode: params.windows_sendinput_newline_mode,
        },
    );
    if matches!(
        status,
        crate::types::InsertStatus::Inserted | crate::types::InsertStatus::PasteSent
    ) || !params.allow_non_tsf_fallback
    {
        status
    } else {
        windows_clipboard_paste_fallback_guarded(params, text, || {
            windows_paste_target_allows(params.insert_at_current_cursor, target)
        })
    }
}

fn map_insert_status(status: crate::types::InsertStatus) -> Result<InsertOutcome, BackendError> {
    match status {
        crate::types::InsertStatus::Inserted => Ok(InsertOutcome::Inserted),
        crate::types::InsertStatus::PasteSent => Ok(InsertOutcome::PasteSent),
        crate::types::InsertStatus::CopiedFallback => Ok(InsertOutcome::CopiedFallback),
        crate::types::InsertStatus::Failed | crate::types::InsertStatus::NotRequested => Err(
            BackendError::new(BackendErrorCode::Platform, "Desktop text insertion failed"),
        ),
    }
}

#[derive(Default)]
struct DesktopHostContextAdapter {
    target: Option<crate::selection::SelectionInsertionTarget>,
}

impl DesktopHostContextAdapter {
    fn for_target(
        target: crate::selection::SelectionInsertionTarget,
        backend: BackendSlot,
    ) -> Self {
        let _ = backend;
        Self {
            target: Some(target),
        }
    }
}

impl openless_core::HostContextAdapter for DesktopHostContextAdapter {
    fn target_identity(&self) -> Option<openless_core::host_document::target::HostTargetIdentity> {
        crate::selection::target_identity(self.target.as_ref()?)
    }

    fn validate_target(
        &self,
    ) -> BoxFuture<'static, openless_core::host_document::target::HostTargetValidation> {
        let target = self.target.clone();
        Box::pin(async move {
            use openless_core::host_document::target::HostTargetValidation;
            let Some(target) = target else {
                return HostTargetValidation::Unavailable;
            };
            executor()
                .spawn_blocking(move || crate::selection::validate_target(&target))
                .await
                .unwrap_or(HostTargetValidation::Unavailable)
        })
    }

    fn input_app(&self) -> Option<openless_core::app_style_routing::InputApp> {
        crate::selection::input_app_for_target(self.target.as_ref()?)
    }

    fn capture(
        &self,
        include_cursor: bool,
    ) -> BoxFuture<'static, Result<openless_core::HostContextCapture, BackendError>> {
        let target = self.target.clone();

        Box::pin(async move {
            let front_app = match target.as_ref() {
                Some(target) => crate::selection::front_app_for_target(target),
                None => crate::selection::current_front_app(),
            };

            // macOS text is read only through the structured frozen-owner
            // method. Failure must not retry via a freshly focused element.
            let cursor_context = if include_cursor {
                let started = std::time::Instant::now();
                let window = match target {
                    Some(target) => {
                        crate::host_document::read_around_cursor_for_target(
                            crate::host_document::DEFAULT_BUDGET_CHARS,
                            target,
                        )
                        .await
                    }
                    None => {
                        crate::host_document::read_around_cursor(
                            crate::host_document::DEFAULT_BUDGET_CHARS,
                        )
                        .await
                    }
                };

                // Metadata only — never the document body (design doc §18/§19). Do not include
                // the foreground window title here; Windows titles can contain document paths,
                // URLs, subjects, customer names, or account identifiers.
                match &window {
                    Some(window) => log::info!(
                        "[cursor-context] status=ok chars_before={} chars_after={} elapsed_ms={}",
                        window.before().chars().count(),
                        window.after().chars().count(),
                        started.elapsed().as_millis(),
                    ),
                    None => log::info!(
                        "[cursor-context] status=none elapsed_ms={}",
                        started.elapsed().as_millis(),
                    ),
                }
                window.map(|window| {
                    let before = window.text.chars().take(window.cursor).collect::<String>();
                    let after = window.text.chars().skip(window.cursor).collect::<String>();
                    openless_core::prompts::cursor_context_input(&before, &after)
                })
            } else {
                None
            };
            Ok(openless_core::HostContextCapture {
                front_app,
                cursor_context,
            })
        })
    }
}
