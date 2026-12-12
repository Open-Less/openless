use super::*;

impl OpenLessBackend {
    /// Dispatch a launcher/single-instance intent through the same state
    /// machine and domain Interfaces used by normal host calls.
    pub async fn dispatch_cli_intent(
        &self,
        intent: crate::cli::CliIntent,
    ) -> Result<CliDispatchOutcome, BackendError> {
        match intent {
            crate::cli::CliIntent::ToggleDictation => match self.snapshot().dictation.phase {
                DictationPhase::Idle => self
                    .start_dictation()
                    .await
                    .map(CliDispatchOutcome::DictationStarted),
                DictationPhase::Starting | DictationPhase::Recording => self
                    .stop_dictation()
                    .await
                    .map(CliDispatchOutcome::DictationCompleted),
                DictationPhase::Transcribing
                | DictationPhase::Polishing
                | DictationPhase::Inserting
                | DictationPhase::Completed
                | DictationPhase::Cancelled
                | DictationPhase::Failed => Ok(CliDispatchOutcome::Noop),
            },
            crate::cli::CliIntent::ToggleQa => {
                let qa = &self.deps.services.qa;
                qa.ensure_questions_available()?;
                let snapshot = qa.snapshot().await?;
                match (snapshot.phase, snapshot.session_id) {
                    (crate::QaPhase::Recording, Some(session_id)) => {
                        qa.stop_recording(session_id).await?
                    }
                    (crate::QaPhase::Thinking | crate::QaPhase::AwaitingApproval, _) => {
                        return Ok(CliDispatchOutcome::Noop)
                    }
                    _ => qa.start_question().await?,
                }
                Ok(CliDispatchOutcome::QaToggled)
            }
            crate::cli::CliIntent::CancelDictation => {
                if let Some(session_id) = self.dictation_cancel_target() {
                    self.cancel_dictation(Some(session_id)).await?;
                } else if let Some(session_id) = self.less_computer_active_session() {
                    // 1.x voice_agent shared the dictation cancellation scope.
                    // Keep the separate QA domain outside this launcher intent.
                    self.cancel_less_computer(Some(session_id)).await?;
                } else {
                    return Ok(CliDispatchOutcome::Noop);
                }
                Ok(CliDispatchOutcome::DictationCancelled)
            }
        }
    }

    pub(super) async fn arm_pending_audio_capture(
        &self,
        press_id: u64,
        pressed_at: std::time::Instant,
        audio_source: DictationAudioSource,
    ) -> bool {
        if audio_source != DictationAudioSource::Microphone {
            return false;
        }
        if self
            .state
            .read()
            .expect("backend state lock poisoned")
            .dictation
            .session_id
            .is_some()
        {
            return false;
        }
        let preferences = self.get_preferences();
        let request = CaptureStartRequest {
            press_id,
            pressed_at,
            microphone_device_name: (!preferences.microphone_device_name.trim().is_empty())
                .then(|| preferences.microphone_device_name.clone()),
            low_latency: preferences.low_latency_dictation_enabled,
            pre_roll_ms: 2_000,
            audio_processing: crate::audio::AudioProcessingConfig {
                enhancement_enabled: preferences.audio_enhancement_enabled,
                echo_cancellation_enabled: preferences.echo_cancellation_enabled,
                dsp: preferences.audio_dsp,
            },
        };
        let engine = Arc::clone(&self.deps.dictation_engine);
        let armed = tokio::task::spawn_blocking(move || engine.arm_audio_capture(request)).await;
        match armed {
            Ok(Ok(capture)) => {
                let replaced = self
                    .pending_audio_captures
                    .lock()
                    .expect("pending audio capture lock poisoned")
                    .insert(PendingAudioCaptureKey::Hotkey(press_id), capture);
                if let Some(replaced) = replaced {
                    self.deps.task_spawner.spawn(Box::pin(async move {
                        if let Err(error) = replaced.discard().await {
                            log::warn!("failed to discard replaced provisional capture: {error}");
                        }
                    }));
                }
                true
            }
            Ok(Err(error)) if error.code == BackendErrorCode::Unsupported => false,
            Ok(Err(error)) => {
                log::warn!("provisional dictation capture unavailable: {error}");
                false
            }
            Err(error) => {
                log::warn!("provisional dictation capture task failed: {error}");
                false
            }
        }
    }

    pub(super) fn take_pending_audio_capture(
        &self,
        key: PendingAudioCaptureKey,
    ) -> Option<Box<dyn PendingAudioCapture>> {
        self.pending_audio_captures
            .lock()
            .expect("pending audio capture lock poisoned")
            .remove(&key)
    }

    pub(super) async fn discard_pending_audio_capture(
        &self,
        key: PendingAudioCaptureKey,
    ) -> Result<(), BackendError> {
        let capture = self.take_pending_audio_capture(key);
        match capture {
            Some(capture) => capture.discard().await,
            None => Ok(()),
        }
    }

    pub(super) fn schedule_pending_audio_capture_discard(
        &self,
        capture: Option<Box<dyn PendingAudioCapture>>,
    ) {
        let Some(capture) = capture else {
            return;
        };
        self.deps.task_spawner.spawn(Box::pin(async move {
            if let Err(error) = capture.discard().await {
                log::warn!("failed to discard provisional dictation capture: {error}");
            }
        }));
    }

    /// Apply physical dictation-key edges using the shared hotkey-mode rules.
    ///
    /// Native listeners provide a stable physical-press id plus monotonic event
    /// timestamps; Core owns deduplication, arbitration, duration and cooldown.
    pub async fn dispatch_dictation_hotkey_edge(
        &self,
        edge: DictationHotkeyEdge,
    ) -> Result<CliDispatchOutcome, BackendError> {
        self.dispatch_dictation_hotkey_edge_with_session_options(
            edge,
            DictationHotkeyDispatchOptions::default(),
        )
        .await
    }

    /// Apply a physical dictation-key edge with host-captured start options.
    ///
    /// This is primarily used by native hotkey adapters that receive a
    /// translation modifier before the dictation press. The options are only
    /// consumed when this edge actually starts a new session.
    pub async fn dispatch_dictation_hotkey_edge_with_options(
        &self,
        edge: DictationHotkeyEdge,
        options: DictationStartOptions,
    ) -> Result<CliDispatchOutcome, BackendError> {
        self.dispatch_dictation_hotkey_edge_with_session_options(
            edge,
            DictationHotkeyDispatchOptions {
                start: options,
                stop: DictationStopOptions::default(),
            },
        )
        .await
    }

    /// Apply a physical hotkey edge with host-captured start and stop options.
    ///
    /// Start options are consumed only when the edge creates a session. Stop
    /// options are consumed only when it finalizes one. This preserves desktop
    /// translation-modifier semantics without making the host duplicate the
    /// Toggle/Hold/Auto state machine.
    pub(crate) async fn dispatch_dictation_hotkey_edge_with_session_options(
        &self,
        edge: DictationHotkeyEdge,
        options: DictationHotkeyDispatchOptions,
    ) -> Result<CliDispatchOutcome, BackendError> {
        self.dispatch_dictation_hotkey_edge_inner(edge, options, None)
            .await
    }

    pub async fn dispatch_arbitrated_dictation_hotkey_press(
        &self,
        edge: DictationHotkeyEdge,
        still_held: impl Fn() -> bool + Send + Sync,
    ) -> Result<CliDispatchOutcome, BackendError> {
        self.dispatch_dictation_hotkey_edge_inner(
            edge,
            DictationHotkeyDispatchOptions::default(),
            Some(&still_held),
        )
        .await
    }

    pub(super) async fn dispatch_dictation_hotkey_edge_inner(
        &self,
        edge: DictationHotkeyEdge,
        options: DictationHotkeyDispatchOptions,
        still_held: Option<&(dyn Fn() -> bool + Send + Sync)>,
    ) -> Result<CliDispatchOutcome, BackendError> {
        use crate::hotkey_interpreter::HotkeyIntent;

        if still_held.is_some_and(|check| !check()) {
            return Ok(CliDispatchOutcome::Noop);
        }
        if let Some(changed) = self.accept_voice_activation_hotkey_edge(edge) {
            if changed {
                self.reconcile_voice_activation_hotkey().await?;
            }
            return Ok(CliDispatchOutcome::Noop);
        }

        // Pressed and Released stay FIFO for toggle-like modes even though start/finalize await
        // native work. Hold-mode release deliberately bypasses the gate so a physical key-up can
        // cancel native startup instead of waiting for the recorder to become live. Combined also
        // bypasses this gate because it has a dedicated low-latency host bridge.
        let preferences = self.get_preferences();
        let mode = preferences.hotkey.mode;
        let bypass_dispatch_gate = matches!(edge, DictationHotkeyEdge::Combined { .. })
            || (matches!(edge, DictationHotkeyEdge::Released { .. })
                && matches!(mode, crate::shared_types::HotkeyMode::Hold));
        let _dispatch_guard = if bypass_dispatch_gate {
            None
        } else {
            Some(self.hotkey_dispatch_gate.lock().await)
        };
        if still_held.is_some_and(|check| !check()) {
            return Ok(CliDispatchOutcome::Noop);
        }
        // If a previous segment is in the brief millisecond window closing the
        // physical microphone before moving into `processing_dictations`, wait
        // for that release so rapid Hold re-presses are admitted cleanly.
        if matches!(edge, DictationHotkeyEdge::Pressed { .. })
            && self.capture_stopping_count.load(Ordering::Acquire) > 0
        {
            let deadline =
                tokio::time::Instant::now() + std::time::Duration::from_millis(200);
            while self.capture_stopping_count.load(Ordering::Acquire) > 0 {
                let notified = self.phase_changed.notified();
                tokio::pin!(notified);
                notified.as_mut().enable();
                if self.capture_stopping_count.load(Ordering::Acquire) == 0 {
                    break;
                }
                if tokio::time::timeout_at(deadline, notified).await.is_err() {
                    break;
                }
            }
            if still_held.is_some_and(|check| !check()) {
                return Ok(CliDispatchOutcome::Noop);
            }
        }
        let modifier_only = still_held.is_none()
            && (crate::shortcut_types::is_modifier_chord_binding(&preferences.dictation_hotkey)
                || crate::hotkey_interpreter::modifier_arbitration_required(
                    crate::shortcut_types::legacy_modifier_trigger(&preferences.dictation_hotkey),
                    mode,
                    &self.platform_profile().hotkeys,
                ));
        let intent = {
            let mut hotkey = self
                .hotkey
                .lock()
                .expect("hotkey interpreter lock poisoned");
            let phase = self.snapshot().dictation.phase;
            match edge {
                DictationHotkeyEdge::Pressed { press_id, at } => {
                    hotkey.press(press_id, at, mode, phase, modifier_only)
                }
                DictationHotkeyEdge::Released { press_id, at } => {
                    hotkey.release(press_id, at, mode, phase)
                }
                DictationHotkeyEdge::Combined { press_id, at: _ } => hotkey.combined(press_id),
            }
        };
        let _pending_capture_guard = if let DictationHotkeyEdge::Pressed { press_id, at } = edge {
            if matches!(
                intent,
                HotkeyIntent::Start { .. } | HotkeyIntent::WaitForModifierGrace { .. }
            ) && options.start.audio_source == DictationAudioSource::Microphone
                && self
                    .arm_pending_audio_capture(press_id, at, options.start.audio_source)
                    .await
            {
                Some(PendingAudioCaptureAbortGuard {
                    captures: Arc::clone(&self.pending_audio_captures),
                    task_spawner: Arc::clone(&self.deps.task_spawner),
                    key: PendingAudioCaptureKey::Hotkey(press_id),
                })
            } else {
                None
            }
        } else {
            None
        };
        if let DictationHotkeyEdge::Combined { press_id, .. } = edge {
            let _ = self
                .discard_pending_audio_capture(PendingAudioCaptureKey::Hotkey(press_id))
                .await;
        }
        let (intent, reservation) = if let HotkeyIntent::WaitForModifierGrace { press_id } = intent
        {
            // Only modifier-only triggers pay this delay. The separate Combined
            // bridge can mark the same generation while this task is sleeping.
            let remaining_grace = match edge {
                DictationHotkeyEdge::Pressed { at, .. } => {
                    crate::hotkey_interpreter::HotkeyInterpreter::MODIFIER_ARBITRATION_GRACE
                        .saturating_sub(at.elapsed())
                }
                _ => crate::hotkey_interpreter::HotkeyInterpreter::MODIFIER_ARBITRATION_GRACE,
            };
            if !remaining_grace.is_zero() {
                tokio::time::sleep(remaining_grace).await;
            }
            let (intent, reservation) = {
                let mut hotkey = self
                    .hotkey
                    .lock()
                    .expect("hotkey interpreter lock poisoned");
                let intent = hotkey.after_modifier_grace(press_id, self.snapshot().dictation.phase);
                let reservation = if matches!(intent, HotkeyIntent::Start { .. }) {
                    Some(self.reserve_dictation_session(
                        &options.start,
                        Some(PendingAudioCaptureKey::Hotkey(press_id)),
                    ))
                } else {
                    None
                };
                (intent, reservation)
            };
            if !matches!(intent, HotkeyIntent::Start { .. }) {
                let _ = self
                    .discard_pending_audio_capture(PendingAudioCaptureKey::Hotkey(press_id))
                    .await;
            }
            (intent, reservation)
        } else {
            match intent {
                HotkeyIntent::Start { press_id } => {
                    let reservation = {
                        let hotkey = self
                            .hotkey
                            .lock()
                            .expect("hotkey interpreter lock poisoned");
                        hotkey.start_is_current(press_id).then(|| {
                            self.reserve_dictation_session(
                                &options.start,
                                Some(PendingAudioCaptureKey::Hotkey(press_id)),
                            )
                        })
                    };
                    if reservation.is_some() {
                        (intent, reservation)
                    } else {
                        let _ = self
                            .discard_pending_audio_capture(PendingAudioCaptureKey::Hotkey(press_id))
                            .await;
                        self.hotkey
                            .lock()
                            .expect("hotkey interpreter lock poisoned")
                            .combo_cancelled(press_id);
                        (HotkeyIntent::Noop, None)
                    }
                }
                _ => (intent, None),
            }
        };

        match intent {
            HotkeyIntent::Noop | HotkeyIntent::WaitForModifierGrace { .. } => {
                Ok(CliDispatchOutcome::Noop)
            }
            HotkeyIntent::Start { press_id } => {
                // Reservation already claimed the session slot; release the
                // hotkey dispatch gate before awaiting platform startup so a
                // Toggle stop or cancel edge is never blocked behind startup.
                drop(_dispatch_guard);
                let result = match reservation.expect("Start intent must claim its session") {
                    Ok(reservation) => {
                        self.start_reserved_dictation(reservation, options.start)
                            .await
                    }
                    Err(error) => {
                        let _ = self
                            .discard_pending_audio_capture(PendingAudioCaptureKey::Hotkey(press_id))
                            .await;
                        Err(error)
                    }
                };
                // Microphone and ASR startup can take long enough for Combined
                // to overtake this task. Re-check before reporting a live session.
                let combined = self
                    .hotkey
                    .lock()
                    .expect("hotkey interpreter lock poisoned")
                    .start_finished(press_id, result.is_ok());
                match result {
                    Ok(session_id) if combined => {
                        self.cancel_dictation(Some(session_id)).await?;
                        self.hotkey
                            .lock()
                            .expect("hotkey interpreter lock poisoned")
                            .combo_cancelled(press_id);
                        Ok(CliDispatchOutcome::DictationCancelled)
                    }
                    Ok(session_id) => Ok(CliDispatchOutcome::DictationStarted(session_id)),
                    Err(error) => {
                        if combined {
                            self.hotkey
                                .lock()
                                .expect("hotkey interpreter lock poisoned")
                                .combo_cancelled(press_id);
                        }
                        Err(error)
                    }
                }
            }
            HotkeyIntent::Stop => {
                let session = self.snapshot().dictation.session_id;
                drop(_dispatch_guard);
                self.stop_dictation_session_with_options(session, options.stop, None)
                    .await
                    .map(CliDispatchOutcome::DictationCompleted)
            }
            HotkeyIntent::Cancel { press_id } => {
                let active = self.snapshot().dictation.session_id;
                if active.is_none() {
                    return Ok(CliDispatchOutcome::Noop);
                }
                self.cancel_dictation(active).await?;
                self.hotkey
                    .lock()
                    .expect("hotkey interpreter lock poisoned")
                    .combo_cancelled(press_id);
                Ok(CliDispatchOutcome::DictationCancelled)
            }
        }
    }

    /// Transfer the recording-key prefix into a fresh voice question. Serialize
    /// with physical dictation edges so a delayed prefix release cannot restart
    /// dictation after QA has acquired the microphone.
    #[cfg(test)]
    pub(crate) async fn start_voice_question_from_recording_key(&self) -> Result<(), BackendError> {
        self.deps.services.qa.ensure_questions_available()?;
        let _dispatch = self.hotkey_dispatch_gate.lock().await;
        let snapshot = self.snapshot().dictation;
        if let Some(session_id) = snapshot.session_id {
            if !matches!(
                snapshot.phase,
                DictationPhase::Starting | DictationPhase::Recording
            ) {
                return Err(BackendError::new(
                    BackendErrorCode::Busy,
                    "dictation is finalizing",
                ));
            }
            if let Err(error) = self.cancel_dictation(Some(session_id)).await {
                // The independent combo-abort bridge may have claimed this same
                // prefix already. Its native cleanup still owns the voice lease.
                if self.snapshot().dictation.session_id.is_some()
                    || error.code != BackendErrorCode::InvalidState
                {
                    return Err(error);
                }
            }
        }
        let provisional = std::mem::take(
            &mut *self
                .pending_audio_captures
                .lock()
                .expect("pending audio capture lock poisoned"),
        );
        for capture in provisional.into_values() {
            capture.discard().await?;
        }
        self.hotkey
            .lock()
            .expect("hotkey interpreter lock poisoned")
            .reset();
        // Logical cancellation can precede the final native cleanup hold. Never
        // cancel another domain or open a second microphone during that interval.
        for _ in 0..25 {
            if self.voice_sessions.runtime_restore_idle() {
                return self.deps.services.qa.start_question().await;
            }
            tokio::time::sleep(std::time::Duration::from_millis(20)).await;
        }
        Err(BackendError::new(
            BackendErrorCode::Busy,
            "microphone is still being released",
        ))
    }

    /// Accept the only mutable dictation intent into the current session. The
    /// engine only uses it during final polish, so synchronize at the common
    /// stop boundary instead of racing engine registration during Starting.
    pub async fn update_dictation_translation_requested(
        &self,
        requested: bool,
    ) -> Result<(), BackendError> {
        self.change_dictation_translation(None, Some(requested))
    }

    /// Toggle only the capture that owned the completed native Shift gesture.
    /// Startup retains raw intent until context capture resolves the effective mode.
    pub fn toggle_dictation_translation_for_session(
        &self,
        session_id: SessionId,
    ) -> Result<(), BackendError> {
        self.change_dictation_translation(Some(session_id), None)
    }

    pub(super) fn change_dictation_translation(
        &self,
        expected_session_id: Option<SessionId>,
        requested: Option<bool>,
    ) -> Result<(), BackendError> {
        let preferences = self.get_preferences();
        {
            let mut state = self.state.write().expect("backend state lock poisoned");
            ensure_running(&state)?;
            if !matches!(
                state.dictation.phase,
                DictationPhase::Starting | DictationPhase::Recording
            ) {
                return Err(BackendError::new(
                    BackendErrorCode::InvalidState,
                    "dictation translation can only change before finalization",
                ));
            }
            let session_id = state.dictation.session_id.ok_or_else(|| {
                BackendError::new(
                    BackendErrorCode::InvalidState,
                    "no active dictation session",
                )
            })?;
            if expected_session_id.is_some_and(|expected| expected != session_id) {
                return Err(BackendError::new(
                    BackendErrorCode::InvalidState,
                    "translation gesture belongs to a recording that has ended",
                ));
            }
            let requested = requested.unwrap_or_else(|| {
                !state
                    .dictation_translation_requested
                    .unwrap_or(state.dictation.translation_active)
            });
            state.dictation_translation_requested = Some(requested);
            let effective = if let Some(context) = state.dictation_context.as_ref() {
                let updated = Arc::new(context.with_translation_requested(requested));
                let effective = updated.polish.translation_active;
                state.dictation_context = Some(updated);
                effective
            } else {
                // Startup has not frozen its context yet. Retain the raw intent
                // above; capture completion resolves it against the frozen
                // target/working languages, rather than losing this key edge.
                crate::shared_types::translation_effective(
                    requested,
                    &preferences.translation_target_language,
                    &preferences.working_languages,
                )
            };
            if state.dictation.translation_active != effective {
                state.dictation.translation_active = effective;
                self.events.publish(
                    Some(session_id),
                    BackendEventKind::DictationStateChanged(state.dictation.clone()),
                );
            }
        }
        Ok(())
    }

    pub fn dictation_translation_target(&self) -> Option<DictationTranslationTarget> {
        let state = self.state.read().expect("backend state lock poisoned");
        let context = state.dictation_context.as_ref()?;
        Some(DictationTranslationTarget {
            session_id: state.dictation.session_id?,
            target_language: context.polish.translation_target_language.clone(),
            working_languages: context.polish.working_languages.clone(),
            mutable: state.running
                && state.dictation.phase == DictationPhase::Recording
                && context.polish.translation_active,
        })
    }

    /// Returns start-time styles, including installed packs. No picker choice
    /// mutates global preferences or the original insertion target.
    pub fn dictation_style_target(&self) -> Option<DictationStyleTarget> {
        let state = self.state.read().expect("backend state lock poisoned");
        Self::style_target(&state)
    }

    /// Rust host-only receipt/view; the public style DTO and IPC stay unchanged.
    /// Target, epoch and picker eligibility come from the same state lock.
    pub fn dictation_style_target_with_epoch(&self) -> Option<(DictationStyleTarget, u64, bool)> {
        let state = self.state.read().expect("backend state lock poisoned");
        Some((Self::style_target(&state)?, state.dictation_style_epoch,
            state.dictation_style_picker_enabled))
    }

    /// Also available when the session has ended, to fence an absent host view.
    pub fn dictation_style_epoch(&self) -> u64 {
        self.state.read().expect("backend state lock poisoned").dictation_style_epoch
    }

    pub(super) fn style_target(state: &MutableState) -> Option<DictationStyleTarget> {
        let context = state.dictation_context.as_ref();
        let selection = state.dictation_style_selection.clone()
            .or_else(|| context.map(|c| c.style_choices.selection.clone())).unwrap_or_default();
        Some(DictationStyleTarget {
            session_id: state.dictation.session_id?,
            skip_auto_style: selection != DictationStyleSelection::Automatic,
            selection,
            style_pack_id: context.map(|c| c.polish.style_pack_id.clone()),
            style_pack_name: context.map(|c| c.polish.style_pack_name.clone()),
            polish_style_pack_id: context.map(|c| c.style_choices.polish.id.clone()),
            available_styles: context.map(|c| c.style_choices.available.clone()).unwrap_or_default(),
            mutable: state.running && context.is_some() && matches!(state.dictation.phase,
                DictationPhase::Starting | DictationPhase::Recording),
        })
    }

    pub fn update_dictation_style(
        &self,
        session_id: SessionId,
        selection: DictationStyleSelection,
    ) -> Result<DictationStyleTarget, BackendError> {
        self.change_dictation_style(session_id, Some(selection)).map(|(target, _)| target)
    }

    pub fn toggle_dictation_style_for_session(
        &self,
        session_id: SessionId,
    ) -> Result<DictationStyleTarget, BackendError> {
        self.toggle_dictation_style_with_epoch(session_id).map(|(target, _)| target)
    }

    /// A true hotkey must use this receipt, never mutate then read a newer epoch.
    pub fn toggle_dictation_style_with_epoch(
        &self,
        session_id: SessionId,
    ) -> Result<(DictationStyleTarget, u64), BackendError> {
        self.change_dictation_style(session_id, None)
    }

    pub(super) fn change_dictation_style(
        &self,
        session_id: SessionId,
        selection: Option<DictationStyleSelection>,
    ) -> Result<(DictationStyleTarget, u64), BackendError> {
        let mut state = self.state.write().expect("backend state lock poisoned");
        ensure_running(&state)?;
        if state.dictation.session_id != Some(session_id)
            || !matches!(state.dictation.phase, DictationPhase::Starting | DictationPhase::Recording) {
            return Err(BackendError::new(BackendErrorCode::InvalidState,
                "style picker belongs to a recording that has ended"));
        }
        let previous = state.dictation_style_selection.clone()
            .or_else(|| state.dictation_context.as_ref().map(|c| c.style_choices.selection.clone()))
            .unwrap_or_default();
        let selection = selection.unwrap_or_else(|| if previous == DictationStyleSelection::Automatic {
            DictationStyleSelection::SkipAuto
        } else { DictationStyleSelection::Automatic });
        if let Some(context) = state.dictation_context.as_ref() {
            let updated = Arc::new(context.with_style_selection(selection.clone())?);
            state.dictation.style_pack_id = Some(updated.polish.style_pack_id.clone());
            state.dictation.style_pack_name = Some(updated.polish.style_pack_name.clone());
            state.dictation_context = Some(updated);
        } else if matches!(&selection, DictationStyleSelection::StylePack { .. }) {
            return Err(BackendError::new(BackendErrorCode::InvalidState, "recording style list is not ready"));
        }
        if previous != selection { state.advance_dictation_style_epoch(); }
        state.dictation.skip_auto_style = selection != DictationStyleSelection::Automatic;
        state.dictation_style_selection = Some(selection);
        state.dictation_style_needs_update = true;
        let result = Self::style_target(&state).expect("checked active session");
        self.events.publish(Some(session_id),
            BackendEventKind::DictationStateChanged(state.dictation.clone()));
        Ok((result, state.dictation_style_epoch))
    }

    /// Explicitly retarget this recording and remember the choice. Ordinary settings
    /// edits still leave an in-flight recording's frozen context untouched.
    pub fn select_dictation_translation_target(
        &self,
        session_id: SessionId,
        target_language: String,
    ) -> Result<DictationTranslationTarget, BackendError> {
        let target =
            crate::language_catalog::native_language_name(&target_language).ok_or_else(|| {
                BackendError::new(
                    BackendErrorCode::InvalidArgument,
                    "unsupported translation language",
                )
            })?;
        let _write_guard = self
            .settings_write_gate
            .lock()
            .unwrap_or_else(std::sync::PoisonError::into_inner);
        let result = {
            let state = self.state.read().expect("backend state lock poisoned");
            ensure_running(&state)?;
            if state.dictation.session_id != Some(session_id)
                || state.dictation.phase != DictationPhase::Recording
            {
                return Err(BackendError::new(
                    BackendErrorCode::InvalidState,
                    "translation picker belongs to a recording that has ended",
                ));
            }
            let context = state.dictation_context.as_ref().ok_or_else(|| {
                BackendError::new(
                    BackendErrorCode::InvalidState,
                    "recording context is not ready",
                )
            })?;
            if !context.polish.translation_active
                || !crate::shared_types::translation_effective(
                    true,
                    &target,
                    &context.polish.working_languages,
                )
            {
                return Err(BackendError::new(
                    BackendErrorCode::InvalidArgument,
                    "translation is inactive or the target matches the only working language",
                ));
            }
            DictationTranslationTarget {
                session_id,
                target_language: target.clone(),
                working_languages: context.polish.working_languages.clone(),
                mutable: true,
            }
        };
        // Persist outside `self.state.write()` so disk fsyncs never block real-time
        // audio progress updates, hotkeys, or snapshot readers.
        self.preferences.update(|preferences| {
            if !preferences.translation_target_languages.is_empty()
                && !preferences.translation_target_languages.contains(&target)
            {
                preferences.translation_target_languages.push(target.clone());
            }
            preferences.translation_target_language = target.clone();
        })?;
        {
            let mut state = self.state.write().expect("backend state lock poisoned");
            if state.dictation.session_id == Some(session_id)
                && state.dictation.phase == DictationPhase::Recording
            {
                if let Some(context) = state.dictation_context.as_ref() {
                    let mut updated = (**context).clone();
                    updated.polish.translation_target_language = target;
                    state.dictation_context = Some(Arc::new(updated));
                    // The common stop boundary must also send the changed context to a streaming engine.
                    state.dictation_translation_requested = Some(true);
                }
            }
        }
        self.publish_preferences_changed();
        Ok(result)
    }
}
