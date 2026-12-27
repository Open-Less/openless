//! Native hotkey admission and the transition from a physical press to a
//! reserved dictation session. No host waits for ASR before it can send key-up.
use super::*;
use futures_util::FutureExt;

impl OpenLessBackend {
    /// Submit in receiver order, from a thread that has entered the runtime.
    /// One nonblocking poll joins the FIFO gate (or handles an interrupt)
    /// before the next edge can arrive. The returned continuation owns all
    /// waiting, including the modifier grace period and recorder startup.
    #[must_use = "drive the returned continuation on the host runtime"]
    pub fn submit_dictation_hotkey_edge(
        self: &Arc<Self>,
        edge: DictationHotkeyEdge,
        start: DictationStartOptions,
    ) -> BoxFuture<'static, Result<CliDispatchOutcome, BackendError>> {
        let core = Arc::clone(self);
        let mut task = Box::pin(async move {
            core.dispatch_dictation_hotkey_edge_with_options(edge, start)
                .await
        });
        match task.as_mut().now_or_never() {
            Some(result) => Box::pin(std::future::ready(result)),
            None => task,
        }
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
    pub async fn dispatch_dictation_hotkey_edge_with_session_options(
        &self,
        edge: DictationHotkeyEdge,
        mut options: DictationHotkeyDispatchOptions,
    ) -> Result<CliDispatchOutcome, BackendError> {
        use crate::hotkey_interpreter::HotkeyIntent;

        if let Some(changed) = self.accept_voice_activation_hotkey_edge(edge) {
            if changed {
                self.reconcile_voice_activation_hotkey().await?;
            }
            return Ok(CliDispatchOutcome::Noop);
        }

        // Hold key-up and companion interrupts can revoke provisional capture
        // during the grace period. Other edges enter the same FIFO as key-down.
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
        // If a previous segment is in the brief millisecond window closing the
        // physical microphone before moving into `processing_dictations`, wait
        // for that release so rapid Hold re-presses are admitted cleanly.
        if matches!(edge, DictationHotkeyEdge::Pressed { .. })
            && self.capture_stopping_count.load(Ordering::Acquire) > 0
        {
            let deadline = tokio::time::Instant::now() + std::time::Duration::from_millis(200);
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
        }
        let modifier_only =
            crate::shortcut_types::is_modifier_chord_binding(&preferences.dictation_hotkey)
                || crate::hotkey_interpreter::modifier_arbitration_required(
                    crate::shortcut_types::legacy_modifier_trigger(&preferences.dictation_hotkey),
                    mode,
                    &self.platform_profile().hotkeys,
                );
        let (intent, target_session) = {
            let mut hotkey = self
                .hotkey
                .lock()
                .expect("hotkey interpreter lock poisoned");
            // Bind the action to the session visible when this edge wins.
            // Provisional teardown below can outlive this entire session.
            if matches!(edge, DictationHotkeyEdge::Pressed { .. }) {
                // The gate can span a grace period or a prior microphone release.
                // Never give an old binding a new meaning while it is queued.
                let current = self.get_preferences();
                if current.dictation_hotkey != preferences.dictation_hotkey
                    || current.hotkey.mode != mode
                    || current.voice_activation_enabled != preferences.voice_activation_enabled
                    || current.voice_activation_hotkey_linked
                        != preferences.voice_activation_hotkey_linked
                {
                    return Ok(CliDispatchOutcome::Noop);
                }
            }
            let snapshot = self
                .state
                .read()
                .expect("backend state lock poisoned")
                .dictation
                .clone();
            let intent = hotkey.interpret(edge, mode, &snapshot, modifier_only, &mut options);
            (intent, snapshot.session_id)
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
        if let HotkeyIntent::WaitForModifierGrace { .. } = intent {
            if let DictationHotkeyEdge::Pressed { at, .. } = edge {
                let grace =
                    crate::hotkey_interpreter::HotkeyInterpreter::MODIFIER_ARBITRATION_GRACE
                        .saturating_sub(at.elapsed());
                if !grace.is_zero() {
                    tokio::time::sleep(grace).await;
                }
            }
        }
        match intent {
            HotkeyIntent::Noop => Ok(CliDispatchOutcome::Noop),
            HotkeyIntent::Start { press_id } | HotkeyIntent::WaitForModifierGrace { press_id } => {
                let reservation = {
                    let mut keys = self
                        .hotkey
                        .lock()
                        .expect("hotkey interpreter lock poisoned");
                    if matches!(intent, HotkeyIntent::WaitForModifierGrace { .. }) {
                        let phase = self
                            .state
                            .read()
                            .expect("backend state lock poisoned")
                            .dictation
                            .phase;
                        keys.after_modifier_grace(press_id, phase);
                    }
                    // Claim and bind atomically. Native focus capture runs later.
                    if !keys.start_is_current(press_id) {
                        None
                    } else {
                        let claimed = self.reserve_dictation_session(
                            &options.start,
                            Some(PendingAudioCaptureKey::Hotkey(press_id)),
                        );
                        match &claimed {
                            Ok(session) => keys.bind(press_id, session.session_id),
                            Err(_) => keys.combo_cancelled(press_id),
                        }
                        Some(claimed)
                    }
                };
                drop(_dispatch_guard);
                match reservation {
                    Some(Ok(session)) => {
                        if let DictationHotkeyEdge::Pressed { at, .. } = edge {
                            self.main_dictation_trace.record(
                                session.session_id,
                                format_args!(
                                    "stage=hotkey press_to_reservation_us={}",
                                    at.elapsed().as_micros()
                                ),
                            );
                        }
                        self.start_hotkey_dictation(session, options.start)
                            .await
                            .map(CliDispatchOutcome::DictationStarted)
                    }
                    failed => {
                        let _ = self
                            .discard_pending_audio_capture(PendingAudioCaptureKey::Hotkey(press_id))
                            .await;
                        failed.transpose().map(|_| CliDispatchOutcome::Noop)
                    }
                }
            }
            HotkeyIntent::Stop => {
                let Some(session) = target_session else {
                    return Ok(CliDispatchOutcome::Noop);
                };
                drop(_dispatch_guard);
                self.stop_dictation_session_with_options(Some(session), options.stop, None)
                    .await
                    .map(CliDispatchOutcome::DictationCompleted)
            }
            HotkeyIntent::Cancel { press_id } => {
                let Some(session) = target_session else {
                    return Ok(CliDispatchOutcome::Noop);
                };
                self.cancel_dictation(Some(session)).await?;
                self.hotkey
                    .lock()
                    .expect("hotkey interpreter lock poisoned")
                    .combo_cancelled(press_id);
                Ok(CliDispatchOutcome::DictationCancelled)
            }
        }
    }

    async fn start_hotkey_dictation(
        &self,
        mut reservation: DictationReservation,
        options: DictationStartOptions,
    ) -> Result<SessionId, BackendError> {
        // submit_dictation_hotkey_edge polls once on the native receiver.
        // Leave that thread before calling any potentially blocking host code.
        tokio::task::yield_now().await;
        let id = reservation.session_id;
        let still_starting = || {
            let state = self.state.read().expect("backend state lock poisoned");
            state.dictation.session_id == Some(id)
                && state.dictation.phase == DictationPhase::Starting
        };
        if still_starting() && reservation.destination.preferences.is_some() {
            let destination = reservation.destination;
            let capture = tokio::task::spawn_blocking(move || destination.freeze(id));
            reservation.destination = tokio::select! {
                biased;
                _ = reservation.resources.cancel.cancelled() => {
                    self.schedule_pending_audio_capture_discard(reservation.pending_capture.take());
                    return Err(BackendError::new(BackendErrorCode::Cancelled, "cancelled during foreground capture"));
                }
                result = capture => match result {
                    Ok(frozen) => frozen,
                    Err(_) => {
                        self.schedule_pending_audio_capture_discard(reservation.pending_capture.take());
                        let error = BackendError::new(BackendErrorCode::Internal, "foreground capture failed");
                        self.mark_dictation_failed(id, &error);
                        self.reset_dictation_session(id);
                        return Err(error);
                    }
                }
            };
        }
        if !still_starting() {
            self.schedule_pending_audio_capture_discard(reservation.pending_capture.take());
            return Err(BackendError::new(
                BackendErrorCode::Cancelled,
                "dictation cancelled before feedback",
            ));
        }
        self.disarm_edit_observation();
        self.main_dictation_trace
            .record(id, format_args!("stage=target_bound"));
        self.start_reserved_dictation(reservation, options).await
    }

    /// Resolve the active dictation session eligible for optional plain-Enter
    /// finish. Strictly requires opt-in preference, Toggle hotkey mode, and an
    /// active `Starting | Recording` foreground dictation session (never
    /// Ask/QA/VoiceEdit/QuickNote/CloudNote).
    pub fn dictation_enter_finish_target(&self) -> Option<SessionId> {
        let (session_id, output_target) = {
            let state = self.state.read().expect("backend state lock poisoned");
            let session_id = matches!(
                state.dictation.phase,
                DictationPhase::Starting | DictationPhase::Recording
            )
            .then_some(state.dictation.session_id)
            .flatten()?;
            let output_target = state
                .dictation_context
                .as_ref()
                .map(|context| context.output_target)
                .or(state.dictation_start_output_target);
            (session_id, output_target)
        };
        if output_target != Some(DictationOutputTarget::ForegroundApp) {
            return None;
        }
        let preferences = self.get_preferences();
        if !preferences.enter_to_finish_recording
            || preferences.hotkey.mode != crate::shared_types::HotkeyMode::Toggle
        {
            return None;
        }
        // If bare Enter is explicitly bound as the dictation hotkey itself, let
        // the normal dictation hotkey path own it without double-dispatch.
        if preferences.dictation_hotkey.modifiers.is_empty()
            && crate::shortcut_types::canonical_shortcut_primary(
                &preferences.dictation_hotkey.primary,
            ) == "enter"
        {
            return None;
        }
        Some(session_id)
    }

    /// Finish an active Toggle-mode dictation session triggered by plain Enter.
    /// Re-validates the session identity, opt-in preference, and Toggle mode so
    /// stale or late key edges remain safe no-ops.
    pub async fn finish_dictation_by_enter(
        &self,
        session_id: SessionId,
    ) -> Result<CliDispatchOutcome, BackendError> {
        if self.dictation_enter_finish_target() != Some(session_id) {
            return Ok(CliDispatchOutcome::Noop);
        }
        match self
            .stop_dictation_session_with_options(
                Some(session_id),
                DictationStopOptions::default(),
                None,
            )
            .await
        {
            Ok(result) => Ok(CliDispatchOutcome::DictationCompleted(result)),
            Err(error)
                if matches!(
                    error.code,
                    BackendErrorCode::InvalidState | BackendErrorCode::Cancelled
                ) =>
            {
                Ok(CliDispatchOutcome::Noop)
            }
            Err(error) => Err(error),
        }
    }
}
