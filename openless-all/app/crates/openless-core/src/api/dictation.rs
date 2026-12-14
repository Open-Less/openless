use super::*;

impl OpenLessBackend {
    pub async fn start_dictation(&self) -> Result<SessionId, BackendError> {
        self.start_dictation_with_options(DictationStartOptions::default())
            .await
    }

    pub async fn start_external_dictation(&self) -> Result<SessionId, BackendError> {
        self.start_external_dictation_with_options(DictationStartOptions::default())
            .await
    }

    pub async fn start_external_dictation_with_options(
        &self,
        mut options: DictationStartOptions,
    ) -> Result<SessionId, BackendError> {
        options.audio_source = DictationAudioSource::External;
        self.start_dictation_with_options(options).await
    }

    pub fn feed_external_pcm(&self, session_id: SessionId, pcm: &[u8]) -> Result<(), BackendError> {
        {
            let state = self.state.read().expect("backend state lock poisoned");
            ensure_running(&state)?;
            if state.dictation.session_id != Some(session_id) {
                return Err(BackendError::new(
                    BackendErrorCode::InvalidState,
                    "external PCM targets an inactive dictation session",
                ));
            }
            if !matches!(
                state.dictation.phase,
                DictationPhase::Starting | DictationPhase::Recording
            ) {
                return Err(BackendError::new(
                    BackendErrorCode::InvalidState,
                    "external PCM is only accepted while recording",
                ));
            }
            if state
                .dictation_context
                .as_ref()
                .is_none_or(|context| context.audio_source != DictationAudioSource::External)
            {
                return Err(BackendError::new(
                    BackendErrorCode::InvalidState,
                    "active dictation session does not use external audio",
                ));
            }
        }
        self.deps.dictation_engine.feed_audio(session_id, pcm)
    }

    pub(super) fn reserve_dictation_session(
        &self,
        options: &DictationStartOptions,
        capture_key: Option<PendingAudioCaptureKey>,
    ) -> Result<DictationReservation, BackendError> {
        self.reserve_dictation_session_with_id(SessionId::new(), options, capture_key)
    }

    pub(super) fn reserve_dictation_session_with_id(
        &self,
        session_id: SessionId,
        options: &DictationStartOptions,
        capture_key: Option<PendingAudioCaptureKey>,
    ) -> Result<DictationReservation, BackendError> {
        {
            let state = self.state.read().expect("backend state lock poisoned");
            ensure_running(&state)?;
            if state.dictation.session_id.is_some() {
                return Err(BackendError::new(
                    BackendErrorCode::Busy,
                    "a dictation session is already active",
                ));
            }
        }
        self.voice_sessions.acquire(
            session_id,
            crate::voice_session::VoiceSessionKind::Dictation,
        )?;
        let starting_resources = self.voice_sessions.hold_resources(session_id)?;
        // Freeze the destination and its matching host-context reader before context/credential
        // awaits or feedback can change foreground focus. No native preparation happens yet.
        let insertion_preferences = options.insert_text.then(|| Box::new(self.get_preferences()));
        let (inserter, host_context) = if let Some(preferences) = insertion_preferences.as_deref() {
            match self
                .deps
                .text_inserter
                .capture_target_with_preferences(session_id, preferences)
            {
                Some(captured) => (captured.inserter, captured.host_context),
                None => (
                    Arc::clone(&self.deps.text_inserter),
                    Arc::clone(&self.deps.services.host_context),
                ),
            }
        } else {
            (
                Arc::clone(&self.deps.text_inserter),
                Arc::clone(&self.deps.services.host_context),
            )
        };
        self.disarm_edit_observation();
        // Context capture can await AX, a keyring, or another host service.
        // Publish ownership before that first await so Esc/stop see Starting
        // instead of an invisible lease which would begin recording later.
        {
            let mut state = self.state.write().expect("backend state lock poisoned");
            if let Err(error) = ensure_running(&state) {
                self.voice_sessions.release(session_id);
                return Err(error);
            }
            state.dictation = DictationStateSnapshot {
                phase: DictationPhase::Starting,
                session_id: Some(session_id),
                skip_auto_style: options.skip_auto_style,
                ..DictationStateSnapshot::default()
            };
            state.dictation_start_output_target = Some(options.output_target);
            state.advance_dictation_style_epoch();
            state.dictation_translation_requested = None;
            // Publish the actual initial choice with Starting, before host or
            // credential capture can suspend and a style gesture can overtake it.
            state.dictation_style_selection = Some(if options.skip_auto_style {
                DictationStyleSelection::SkipAuto
            } else {
                DictationStyleSelection::Automatic
            });
            state.dictation_style_needs_update = false;
            state.dictation_destination_changed = false;
            if options.output_target == DictationOutputTarget::ForegroundApp {
                self.main_dictation_trace.begin(session_id);
            }
            self.events.publish(
                Some(session_id),
                BackendEventKind::DictationStateChanged(state.dictation.clone()),
            );
            self.phase_changed.notify_waiters();
        }
        let capture_generation = capture_key.map(|key| match key {
            PendingAudioCaptureKey::Hotkey(generation)
            | PendingAudioCaptureKey::VoiceActivation(generation) => generation,
        });
        let pending_capture = capture_key.and_then(|key| self.take_pending_audio_capture(key));
        let capture_generation = pending_capture
            .as_ref()
            .map(|_| capture_generation.expect("capture key was checked"));
        Ok(DictationReservation {
            session_id,
            resources: starting_resources,
            inserter,
            insertion_preferences,
            capture_generation,
            pending_capture,
            host_context,
        })
    }

    pub async fn start_dictation_with_options(
        &self,
        options: DictationStartOptions,
    ) -> Result<SessionId, BackendError> {
        self.start_dictation_with_reservation_observer(options, |_| Ok(()))
            .await
    }

    /// Starts a dictation session with an explicit session-local translation
    /// target language override without mutating persisted user preferences.
    pub async fn start_dictation_with_translation_target(
        &self,
        options: DictationStartOptions,
        target_language: Option<String>,
    ) -> Result<SessionId, BackendError> {
        self.start_dictation_with_translation_target_and_observer(
            options,
            target_language,
            |_| Ok(()),
        )
        .await
    }

    /// Starts a dictation session with an explicit session-local translation
    /// target language override AND invokes `on_reserved(session_id)` BEFORE
    /// any recorder or transcription engine starts.
    pub async fn start_dictation_with_translation_target_and_observer(
        &self,
        options: DictationStartOptions,
        target_language: Option<String>,
        on_reserved: impl FnOnce(SessionId) -> Result<(), BackendError> + Send,
    ) -> Result<SessionId, BackendError> {
        let mut reservation = self.reserve_dictation_session(&options, None)?;
        let session_id = reservation.session_id;
        let admission =
            std::panic::catch_unwind(std::panic::AssertUnwindSafe(|| on_reserved(session_id)))
                .unwrap_or_else(|_| {
                    Err(BackendError::new(
                        BackendErrorCode::Platform,
                        "host reservation observer failed",
                    ))
                });
        if let Err(error) = admission {
            self.schedule_pending_audio_capture_discard(reservation.pending_capture.take());
            let _ = self.cancel_dictation(Some(session_id)).await;
            return Err(error);
        }
        self.start_reserved_dictation_policy(reservation, options, false, target_language)
            .await
    }

    /// Bind a host's already-authorized request to the actual Core session before
    /// context/credential awaits or any recording engine can run. The observer is
    /// synchronous bookkeeping only: it must not call platform/UI services or
    /// wait for another task. It does not itself grant platform permission.
    ///
    /// Unlike inspecting a first-poll snapshot, this boundary also works when all
    /// preparation futures are immediately ready. Rejection/panic cancels only
    /// this reservation, never a successor, and no engine start is issued.
    pub async fn start_dictation_with_reservation_observer(
        &self,
        options: DictationStartOptions,
        on_reserved: impl FnOnce(SessionId) -> Result<(), BackendError> + Send,
    ) -> Result<SessionId, BackendError> {
        self.start_dictation_with_translation_target_and_observer(options, None, on_reserved)
            .await
    }

    pub async fn start_dictation_for_ask_composer(
        &self,
        session_id: SessionId,
        is_current: impl Fn() -> bool,
    ) -> Result<SessionId, BackendError> {
        if !is_current() {
            return Err(VoiceCaptureLifecycle::cancelled_error());
        }
        let options = DictationStartOptions {
            insert_text: false,
            output_target: DictationOutputTarget::AskComposer,
            ..Default::default()
        };
        let reservation =
            self.reserve_dictation_session_with_id(session_id, &options, None)?;
        if !is_current() {
            let _ = self.cancel_dictation(Some(session_id)).await;
            return Err(VoiceCaptureLifecycle::cancelled_error());
        }
        self.start_reserved_dictation(reservation, options).await
    }

    /// Terminal-only policy: no persistent preference mutation and no effect on
    /// desktop, remote-input, QA, or wake-word recordings.
    #[cfg(test)]
    pub(crate) async fn start_terminal_dictation(&self, options: DictationStartOptions) -> Result<SessionId, BackendError> {
        self.start_terminal_dictation_with_feedback(options, || async { Ok(()) }).await
    }

    /// Reserve capture ownership before pre-capture feedback, preventing a
    /// second start chime from leaking into another session's microphone.
    pub async fn start_terminal_dictation_with_feedback<F, Fut>(&self, mut options: DictationStartOptions, feedback: F) -> Result<SessionId, BackendError>
    where F: FnOnce() -> Fut, Fut: std::future::Future<Output = Result<(), BackendError>> {
        options.insert_text = false;
        let reservation = self.reserve_dictation_session(&options, None)?;
        if let Err(error) = feedback().await {
            let _ = self.cancel_dictation(Some(reservation.session_id)).await;
            return Err(error);
        }
        self.start_reserved_dictation_policy(reservation, options, true, None)
            .await
    }

    pub(super) async fn start_reserved_dictation(
        &self,
        reservation: DictationReservation,
        options: DictationStartOptions,
    ) -> Result<SessionId, BackendError> {
        self.start_reserved_dictation_policy(reservation, options, false, None)
            .await
    }

    pub(super) async fn start_reserved_dictation_policy(
        &self,
        reservation: DictationReservation,
        options: DictationStartOptions,
        terminal_silence_stop: bool,
        session_translation_target: Option<String>,
    ) -> Result<SessionId, BackendError> {
        let DictationReservation {
            session_id,
            resources: starting_resources,
            inserter,
            insertion_preferences,
            capture_generation,
            mut pending_capture,
            host_context,
        } = reservation;
        if options.output_target == DictationOutputTarget::CloudNote {
            if let Err(error) = self.set_dictation_cloud_note(session_id, true) {
                self.schedule_pending_audio_capture_discard(pending_capture.take());
                self.reset_dictation_session(session_id);
                return Err(error);
            }
        }
        if let Err(error) = self
            .deps
            .host_actions
            .request(HostAction::ShowDictationFeedback)
        {
            self.schedule_pending_audio_capture_discard(pending_capture.take());
            self.mark_dictation_failed(session_id, &error);
            self.reset_dictation_session(session_id);
            return Err(error);
        }
        let context = match self
            .capture_dictation_context_with_host(
                &options,
                DictationContextPurpose::Dictation,
                if options.output_target == DictationOutputTarget::AskComposer {
                    &crate::ports::NoopHostContextAdapter
                } else {
                    host_context.as_ref()
                },
                inserter.as_ref(),
                insertion_preferences.as_deref(),
            )
            .await
        {
            Ok(mut context) => {
                if terminal_silence_stop {
                    context.recording.silence_after_ms = Some(15_000);
                }
                if let Some(target) = session_translation_target
                    .as_deref()
                    .map(crate::settings::canonical_translation_target)
                    .filter(|value| !value.is_empty())
                {
                    context.apply_session_translation_target(target, options.translation_requested);
                }
                Arc::new(context)
            }
            Err(error) => {
                self.schedule_pending_audio_capture_discard(pending_capture.take());
                self.mark_dictation_failed(session_id, &error);
                let _ = self.hide_dictation_feedback(session_id);
                self.reset_dictation_session(session_id);
                return Err(error);
            }
        };
        let activation = self
            .voice_activation_session
            .lock()
            .expect("voice activation session lock poisoned")
            .as_ref()
            .filter(|session| session.session_id == session_id)
            .cloned();
        let context = if let Some(activation) = activation {
            let mut context = (*context).clone();
            context.voice_activation = Some(activation.commands);
            if let Some(timeout) = activation.timeout {
                let timeout_ms = timeout.as_millis() as u64;
                context.recording.silence_after_ms = Some(
                    context
                        .recording
                        .silence_after_ms
                        .map_or(timeout_ms, |general| general.min(timeout_ms)),
                );
            }
            Arc::new(context)
        } else {
            context
        };
        let context = {
            let mut state = self.state.write().expect("backend state lock poisoned");
            if let Err(error) = ensure_running(&state) {
                self.schedule_pending_audio_capture_discard(pending_capture.take());
                self.voice_sessions.release(session_id);
                return Err(error);
            }
            if state.dictation.session_id != Some(session_id)
                || state.dictation.phase != DictationPhase::Starting
            {
                self.schedule_pending_audio_capture_discard(pending_capture.take());
                self.voice_sessions.release(session_id);
                return Err(BackendError::new(
                    BackendErrorCode::Cancelled,
                    "dictation was cancelled while capturing its context",
                ));
            }
            let context = match state.dictation_translation_requested {
                Some(requested) => Arc::new(context.with_translation_requested(requested)),
                None => context,
            };
            // An unchanged initial choice already belongs to the captured context;
            // keep its prompt additions and fallback state intact.
            let context = match state.dictation_style_selection.clone() {
                Some(selection) if selection != context.style_choices.selection => {
                    match context.with_style_selection(selection) {
                        Ok(updated) => Arc::new(updated),
                        Err(error) => {
                            state.retire_dictation_style(session_id);
                            state.dictation = DictationStateSnapshot::default();
                            state.dictation_context = None;
                            state.dictation_style_selection = None;
                            state.dictation_style_needs_update = false;
                            state.dictation_start_output_target = None;
                            state.silence_monitor = None;
                            state.transcripts.remove(&session_id);
                            self.phase_changed.notify_waiters();
                            drop(state);
                            let _ = self.hide_dictation_feedback(session_id);
                            self.schedule_pending_audio_capture_discard(pending_capture.take());
                            self.voice_sessions.release(session_id);
                            return Err(error);
                        }
                    }
                }
                _ => context,
            };
            state.silence_monitor = context.recording.silence_after_ms.map(|silence_ms| {
                let started_at = std::time::Instant::now();
                SilenceMonitor {
                    session_id,
                    started_at,
                    detector: if context.voice_activation.is_some() {
                        crate::silence_auto_stop::SilenceAutoStop::after_speech(
                            std::time::Duration::from_millis(silence_ms),
                            started_at,
                        )
                    } else {
                        crate::silence_auto_stop::SilenceAutoStop::new(
                            std::time::Duration::from_millis(silence_ms),
                            started_at,
                        )
                    },
                }
            });
            let context = match state.dictation_start_output_target {
                Some(target) => Arc::new(context.with_output_target(target)),
                None => context,
            };
            let context = Arc::new(context.with_capture_generation(capture_generation));
            state.dictation.translation_active = context.polish.translation_active;
            state.dictation.skip_auto_style = context.style_choices.selection != DictationStyleSelection::Automatic;
            state.dictation.style_pack_id = Some(context.polish.style_pack_id.clone());
            state.dictation.style_pack_name = Some(context.polish.style_pack_name.clone());
            state.dictation_context = Some(Arc::clone(&context));
            // This exact local snapshot will be passed to engine.start, even if
            // insertion preparation or engine startup suspends. Consume only the
            // changes it includes, under the same lock as style requests; later
            // changes must survive through startup and be synchronized at stop.
            state.dictation_style_needs_update = false;
            state.dictation_start_output_target = None;
            context
        };

        // 一次听写的起点。日志从「按下热键」到第一条识别结果之间原本是空白，
        // 于是「按了没反应」与「录上了但没识别」在日志里长得一样。
        log::info!(
            "[dictation] start session_id={} target={:?} asr={} insert={} translate={} silence_after_ms={:?}",
            session_id,
            context.output_target,
            context.asr.provider_type,
            context.insertion.enabled,
            context.polish.translation_active,
            context.recording.silence_after_ms,
        );
        if context.insertion.enabled {
            let defer_preparation = inserter.defer_preparation_until_stop();
            let insertion_context = Arc::clone(&context);
            let task_spawner = Arc::clone(&self.deps.task_spawner);
            let resources = Arc::clone(&starting_resources);
            let preparation_state = Arc::clone(&self.state);
            let preparing: futures_util::future::BoxFuture<
                'static,
                Result<Arc<ActiveTextInsertion>, BackendError>,
            > = Box::pin(async move {
                if resources.cancel.is_cancelled() {
                    return Err(VoiceCaptureLifecycle::cancelled_error());
                }
                // Shift and stop options are sealed before deferred preparation.
                // Use this session's submitted context, never the next capture's.
                let insertion_context = if defer_preparation {
                    preparation_state
                        .read()
                        .expect("backend state lock poisoned")
                        .session_context(session_id)
                        .cloned()
                        .ok_or_else(VoiceCaptureLifecycle::cancelled_error)?
                } else {
                    insertion_context
                };
                let platform = inserter
                    .begin(session_id, Arc::clone(&insertion_context))
                    .await?;
                Ok(ActiveTextInsertion::new(
                    session_id,
                    platform,
                    &insertion_context,
                    task_spawner,
                    resources,
                ))
            });
            let preparation = futures_util::FutureExt::shared(preparing);
            {
                // Publish preparation while ownership is still checked under
                // the same state lock cancellation uses. No native effect is
                // polled before its cancellable registry entry exists.
                let state = self.state.read().expect("backend state lock poisoned");
                if let Err(error) = ensure_active_session(&state, session_id) {
                    drop(state);
                    self.schedule_pending_audio_capture_discard(pending_capture.take());
                    return Err(error);
                }
                self.text_insertions
                    .lock()
                    .expect("text insertion registry lock poisoned")
                    .insert(session_id, preparation.clone());
            }
            if !defer_preparation {
                let prepared = preparation.await;
                let still_active = self
                    .state
                    .read()
                    .expect("backend state lock poisoned")
                    .dictation
                    .session_id
                    == Some(session_id);
                if !still_active {
                    let cleanup_result = self.cancel_text_insertion(session_id).await;
                    self.schedule_pending_audio_capture_discard(pending_capture.take());
                    return match cleanup_result {
                        Ok(()) => Err(BackendError::new(
                            BackendErrorCode::Cancelled,
                            "dictation session was cancelled while insertion was starting",
                        )),
                        Err(error) => Err(error),
                    };
                }
                match prepared {
                    Ok(_) => {}
                    Err(error) => {
                        self.text_insertions
                            .lock()
                            .expect("text insertion registry lock poisoned")
                            .remove(&session_id);
                        self.mark_dictation_failed(session_id, &error);
                        self.persist_failed_dictation(
                            &context,
                            session_id,
                            if error.code == BackendErrorCode::OutcomeUnknown {
                                "insertOutcomeUnknown"
                            } else if error.is_target_unavailable() {
                                "insertTargetChanged"
                            } else {
                                "insertFailed"
                            },
                            String::new(),
                            String::new(),
                            None,
                            None,
                            None,
                            None,
                            Some(false),
                            false,
                            None,
                            None,
                        );
                        let _ = self.hide_dictation_feedback(session_id);
                        self.schedule_pending_audio_capture_discard(pending_capture.take());
                        self.reset_dictation_session(session_id);
                        return Err(error);
                    }
                }
            }
        }
        if context.output_target != DictationOutputTarget::ForegroundApp {
            if let Err(error) = self.persist_recording_started_if_starting(
                Arc::clone(&context), session_id, Arc::clone(&starting_resources),
            ).await {
                if context.insertion.enabled {
                    let _ = self.cancel_text_insertion(session_id).await;
                }
                self.schedule_pending_audio_capture_discard(pending_capture.take());
                return Err(error);
            }
        }
        let engine = Arc::clone(&self.deps.dictation_engine);
        let engine_context = Arc::clone(&context);
        let progress = self.engine_progress_sink();
        let resources = Arc::clone(&starting_resources);
        // Recorder startup can own a blocking native operation even when the
        // start caller disappears. Keep its hold in the executor, and perform
        // late cancellation here rather than relying on that caller to resume.
        let starting = own_voice_effect(
            &self.deps.task_spawner,
            Box::pin(async move {
                let _resources = resources;
                if _resources.cancel.is_cancelled() {
                    if let Some(capture) = pending_capture.take() {
                        let _ = capture.discard().await;
                    }
                    return Err(VoiceCaptureLifecycle::cancelled_error());
                }
                let result = match pending_capture.take() {
                    Some(capture) => {
                        engine
                            .start_with_audio_capture(session_id, engine_context, progress, capture)
                            .await
                    }
                    None => engine.start(session_id, engine_context, progress).await,
                };
                if _resources.cancel.is_cancelled() {
                    let _ = engine.cancel(session_id).await;
                    return Err(VoiceCaptureLifecycle::cancelled_error());
                }
                result
            }),
        );
        if let Err(error) = starting.await {
            if error.code != BackendErrorCode::Cancelled {
                self.mark_dictation_failed(session_id, &error);
                self.persist_failed_dictation(
                    &context,
                    session_id,
                    "transcribeFailed",
                    String::new(),
                    String::new(),
                    None,
                    None,
                    None,
                    None,
                    Some(false),
                    false,
                    None,
                    None,
                );
            } else {
                self.reconcile_aborted_recording_draft(session_id, &context).await;
            }
            let _ = self.cancel_session_adapters(session_id).await;
            let _ = self.hide_dictation_feedback(session_id);
            self.reset_dictation_session(session_id);
            return Err(error);
        }
        let started = {
            let mut state = self.state.write().expect("backend state lock poisoned");
            if state.dictation.session_id == Some(session_id)
                && state.dictation.phase == DictationPhase::Starting
            {
                state.dictation.phase = DictationPhase::Recording;
                self.events.publish(
                    Some(session_id),
                    BackendEventKind::DictationStateChanged(state.dictation.clone()),
                );
                self.phase_changed.notify_waiters();
                true
            } else {
                false
            }
        };
        if !started {
            let _ = self.cancel_session_adapters(session_id).await;
            self.reconcile_aborted_recording_draft(session_id, &context).await;
            self.cleanup_cloud_note(session_id, true)?;
            return Err(BackendError::new(
                BackendErrorCode::Cancelled,
                "dictation session was cancelled while the engine was starting",
            ));
        }
        Ok(session_id)
    }

    pub async fn stop_dictation(&self) -> Result<DictationResult, BackendError> {
        self.stop_dictation_session_with_options(None, DictationStopOptions::default(), None)
            .await
    }

    /// Transfer finalization to an owned task and return once capture is released.
    /// Terminal result/history/events still use this session's identity; dropping
    /// an IPC reply cannot abandon that work. Legacy stop APIs keep awaiting it.
    pub async fn submit_dictation_session(
        self: &Arc<Self>,
        session_id: SessionId,
        options: DictationStopOptions,
    ) -> Result<SessionId, BackendError> {
        let backend = Arc::clone(self);
        let (send, receive) = tokio::sync::oneshot::channel();
        self.deps.task_spawner.spawn(Box::pin(async move {
            let result = backend
                .stop_dictation_session_with_options(Some(session_id), options, None)
                .await;
            if let Err(error) = &result {
                log::warn!("[dictation] submitted segment {session_id}: {error}");
            }
            let _ = send.send(result);
        }));
        tokio::select! {
            _ = self.wait_for_dictation_submission(session_id) => Ok(session_id),
            result = receive => result.map_err(|_| BackendError::new(BackendErrorCode::Cancelled,
                "dictation finalization task stopped"))?.map(|result| result.session_id),
        }
    }

    pub async fn stop_dictation_with_options(
        &self,
        options: DictationStopOptions,
    ) -> Result<DictationResult, BackendError> {
        self.stop_dictation_session_with_options(None, options, None)
            .await
    }

    pub async fn stop_dictation_session(
        &self,
        session_id: SessionId,
    ) -> Result<DictationResult, BackendError> {
        self.stop_dictation_session_with_options(
            Some(session_id),
            DictationStopOptions::default(),
            None,
        )
        .await
    }

    /// Stops a dictation session and returns the completed transcript immediately
    /// while committing history, vocabulary hits, and activity stats asynchronously
    /// on a background blocking thread. Call `flush_pending_persistence()` before
    /// reading history/activity or shutting down to observe all committed writes.
    pub async fn stop_dictation_session_fast(
        self: &Arc<Self>,
        session_id: SessionId,
    ) -> Result<DictationResult, BackendError> {
        self.stop_dictation_session_inner(
            Some(session_id),
            DictationStopOptions::default(),
            None,
            Some(Arc::clone(self)),
        )
        .await
    }

    /// Waits for any background `stop_dictation_session_fast` persistence tasks
    /// to finish committing to SQLite.
    pub async fn flush_pending_persistence(&self) {
        loop {
            let notified = self.persistence_drained.notified();
            tokio::pin!(notified);
            notified.as_mut().enable();
            if self
                .pending_persistence_count
                .load(std::sync::atomic::Ordering::Acquire)
                == 0
            {
                return;
            }
            notified.await;
        }
    }

    /// Preserve the recorded question while releasing Dictation before QA takes over.
    #[cfg(test)]
    pub(crate) async fn stop_dictation_for_qa(
        &self,
        session_id: SessionId,
    ) -> Result<DictationResult, BackendError> {
        self.stop_dictation_session_with_options(
            Some(session_id),
            DictationStopOptions::default(),
            Some(DictationOutputTarget::Qa),
        )
        .await
    }

    pub async fn stop_dictation_session_with_options(
        &self,
        expected_session_id: Option<SessionId>,
        options: DictationStopOptions,
        output_target: Option<DictationOutputTarget>,
    ) -> Result<DictationResult, BackendError> {
        self.stop_dictation_session_inner(expected_session_id, options, output_target, None)
            .await
    }

    async fn stop_dictation_session_inner(
        &self,
        mut expected_session_id: Option<SessionId>,
        options: DictationStopOptions,
        output_target: Option<DictationOutputTarget>,
        defer_persistence_host: Option<Arc<Self>>,
    ) -> Result<DictationResult, BackendError> {
        let (session_id, context, context_changed) = loop {
            // Register before inspecting the phase so a Starting -> Recording
            // transition cannot be lost between the state read and await.
            let changed = self.phase_changed.notified();
            tokio::pin!(changed);
            changed.as_mut().enable();
            let ready = {
                let mut state = self.state.write().expect("backend state lock poisoned");
                ensure_running(&state)?;
                let session_id = state.dictation.session_id.ok_or_else(|| {
                    BackendError::new(
                        BackendErrorCode::InvalidState,
                        "no active dictation session",
                    )
                })?;
                // A caller without an explicit ID means "stop this session",
                // not "stop whichever session exists after Starting wakes".
                // Bind under the state lock before the first await: cancelling
                // A and starting B must never retarget A's queued stop to B.
                if *expected_session_id.get_or_insert(session_id) != session_id {
                    return Err(BackendError::new(
                        BackendErrorCode::InvalidState,
                        "dictation stop targets a different session",
                    ));
                }
                match state.dictation.phase {
                    DictationPhase::Starting => None,
                    DictationPhase::Recording => {
                        let captured = state.dictation_context.clone().ok_or_else(|| {
                            BackendError::new(
                                BackendErrorCode::Internal,
                                "active dictation session has no captured context",
                            )
                        })?;
                        if captured.output_target == DictationOutputTarget::AskComposer
                            && (output_target.is_some() || options.quick_note.is_some())
                        {
                            return Err(BackendError::new(
                                BackendErrorCode::InvalidState,
                                "Ask composer dictation cannot change destinations",
                            ));
                        }
                        let target = output_target.unwrap_or_else(|| match options.quick_note {
                            Some(true) => DictationOutputTarget::QuickNote,
                            Some(false)
                                if captured.output_target != DictationOutputTarget::CloudNote =>
                            {
                                DictationOutputTarget::ForegroundApp
                            }
                            None if captured.output_target == DictationOutputTarget::Undecided => {
                                DictationOutputTarget::ForegroundApp
                            }
                            None | Some(false) => captured.output_target,
                        });
                        let targeted = captured.with_output_target(target);
                        let context = match options.translation_requested {
                            Some(requested) => {
                                Arc::new(targeted.with_translation_requested(requested))
                            }
                            None => Arc::new(targeted),
                        };
                        let context = match options.raw_requested {
                            Some(true) => Arc::new(context.with_raw_requested(true)),
                            _ => context,
                        };
                        let context_changed =
                            std::mem::take(&mut state.dictation_destination_changed)
                                | std::mem::take(&mut state.dictation_style_needs_update)
                                || state.dictation_translation_requested.take().is_some()
                                || state.dictation_context.as_ref().is_some_and(|previous| {
                                    previous.polish.translation_active
                                        != context.polish.translation_active
                                        || previous.polish.mode != context.polish.mode
                                        || previous.polish.style_system_prompt
                                            != context.polish.style_system_prompt
                                        || previous.output_target != context.output_target
                                });
                        state.dictation_context = Some(Arc::clone(&context));
                        state.dictation.translation_active = context.polish.translation_active;
                        state.retire_dictation_style(session_id);
                        state.dictation.phase = DictationPhase::Transcribing;
                        self.main_dictation_trace
                            .record(session_id, format_args!("stage=finalization_started"));
                        self.events.publish(
                            Some(session_id),
                            BackendEventKind::DictationStateChanged(state.dictation.clone()),
                        );
                        self.phase_changed.notify_waiters();
                        Some((session_id, context, context_changed))
                    }
                    _ => {
                        return Err(BackendError::new(
                            BackendErrorCode::Busy,
                            "dictation session is already being finalized",
                        ));
                    }
                }
            };
            if let Some(session) = ready {
                break session;
            }
            let session_id = expected_session_id.expect("stop is bound to an active session");
            let resources = self.voice_sessions.hold_resources(session_id)?;
            let engine = Arc::clone(&self.deps.dictation_engine);
            let state = Arc::clone(&self.state);
            let phase_changed = Arc::clone(&self.phase_changed);
            own_voice_effect(
                &self.deps.task_spawner,
                Box::pin(async move {
                    let _resources = resources;
                    loop {
                        let changed = phase_changed.notified();
                        tokio::pin!(changed);
                        changed.as_mut().enable();
                        match engine.stop_recording(session_id).await {
                            Ok(false) => {}
                            // finish() reports cached stop errors without discarding recovery audio.
                            Ok(true) | Err(_) => return Ok(()),
                        }
                        {
                            let state = state.read().expect("backend state lock poisoned");
                            if state.dictation.session_id != Some(session_id)
                                || state.dictation.phase != DictationPhase::Starting
                            {
                                return Ok(());
                            }
                        }
                        tokio::select! {
                            _ = &mut changed => {}
                            _ = _resources.cancel.cancelled() => return Ok(()),
                        }
                    }
                }),
            )
            .await?;
            changed.await;
        };

        // Reset removes the visible job before terminal history is persisted.
        // Keep restore admission busy until every finalization write has ended.
        let _finalization_resources = self.voice_sessions.hold_resources(session_id)?;

        // Android's undecided capture prepared a non-streaming insertion
        // resource so an ordinary tap can still finish normally. A quick-note
        // gesture changes the target at the stop boundary, so cancel that
        // unused foreground insertion before the engine finalizes.
        if !context.insertion.enabled {
            let _ = self.cancel_text_insertion(session_id).await;
        }

        if context_changed {
            if let Err(error) = self
                .deps
                .dictation_engine
                .update_context(session_id, Arc::clone(&context))
                .await
            {
                let duration_ms = self
                    .state
                    .read()
                    .expect("backend state lock poisoned")
                    .session(session_id)
                    .map(|snapshot| snapshot.elapsed_ms);
                self.mark_dictation_failed(session_id, &error);
                let archive = if context.output_target == DictationOutputTarget::CloudNote
                    || self.is_cloud_note(session_id)
                {
                    None
                } else {
                    self.deps
                        .dictation_engine
                        .retain_failed_recording(session_id)
                };
                let _ = self.cancel_session_adapters(session_id).await;
                self.persist_failed_dictation(
                    &context,
                    session_id,
                    "polishFailed",
                    String::new(),
                    String::new(),
                    None,
                    duration_ms,
                    None,
                    None,
                    archive
                        .as_ref()
                        .map(|archive| archive.is_available() && archive.write_error().is_none()),
                    false,
                    None,
                    None,
                );
                let _ = self.hide_dictation_feedback(session_id);
                self.reset_dictation_session(session_id);
                self.cleanup_voice_activation_after_dictation(session_id)
                    .await;
                return Err(error);
            }
        }

        // Native stop joins the audio producer before capture can be reassigned.
        // An error cannot prove release; keep the capture lease through cleanup.
        let stopping_guard = CaptureStoppingGuard::enter(
            Arc::clone(&self.capture_stopping_count),
            Arc::clone(&self.phase_changed),
        );
        let capture_released = self
            .deps
            .dictation_engine
            .stop_recording(session_id)
            .await
            .unwrap_or(false);
        // Claim the strict FIFO delivery ticket at submission order so
        // concurrent Stage A ASR completions can never overtake an earlier
        // segment during polishing, text insertion, or history persistence.
        let (delivery_waiter, _delivery_release_guard) = if capture_released {
            let claimed = {
                let mut hotkey = self
                    .hotkey
                    .lock()
                    .expect("hotkey interpreter lock poisoned");
                let mut state = self.state.write().expect("backend state lock poisoned");
                match ensure_active_session(&state, session_id) {
                    Ok(()) => {
                        let ticket = self.dictation_delivery_queue.claim();
                        let snapshot = std::mem::take(&mut state.dictation);
                        state.processing_dictations.insert(
                            session_id,
                            SubmittedDictation {
                                snapshot: snapshot.clone(),
                                context: Arc::clone(&context),
                                submitted_at: std::time::Instant::now(),
                            },
                        );
                        state.dictation_context = None;
                        state.dictation_style_selection = None;
                        state.dictation_style_needs_update = false;
                        state.dictation_start_output_target = None;
                        state.silence_monitor = None;
                        hotkey.submitted();
                        self.voice_sessions.submit(session_id);
                        // Reuse the semantic event; consumers re-read the capture and job snapshots.
                        self.events.publish(
                            Some(session_id),
                            BackendEventKind::DictationJobsChanged(state.processing_snapshots()),
                        );
                        self.phase_changed.notify_waiters();
                        Ok(ticket)
                    }
                    Err(error) => Err(error),
                }
            };
            match claimed {
                Ok(ticket) => ticket,
                Err(error) => {
                    let _ = self.hide_dictation_feedback(session_id);
                    self.cleanup_voice_activation_after_dictation(session_id)
                        .await;
                    return Err(error);
                }
            }
        } else {
            self.dictation_delivery_queue.claim()
        };
        stopping_guard.finish();

        let progress = self.engine_progress_sink();
        let resources = self.voice_sessions.hold_resources(session_id)?;
        let delivery_cancel = resources.cancel.clone();
        let delivery_state = Arc::clone(&self.state);
        let delivery_history = Arc::clone(&self.history);
        let delivery_insertions = Arc::clone(&self.text_insertions);
        let delivery_fallback_context = Arc::clone(&context);
        let before_polish: crate::ports::BeforePolishHook = Box::new(move |session_id| {
            Box::pin(async move {
                tokio::select! {
                    biased;
                    _ = delivery_cancel.cancelled() => {
                        return Err(VoiceCaptureLifecycle::cancelled_error());
                    }
                    _ = delivery_waiter.wait_for_turn() => {}
                }
                if delivery_cancel.is_cancelled() {
                    return Err(VoiceCaptureLifecycle::cancelled_error());
                }
                // Refresh `prior_turns` now that every earlier submitted segment has
                // finished polishing, insertion, and history persistence. The static
                // system prompt prefix stays intact to preserve Prompt Cache routing.
                let mut refreshed_context: Option<Arc<DictationContext>> = None;
                let current_context = {
                    let guard = delivery_state
                        .read()
                        .expect("backend state lock poisoned");
                    guard
                        .session_context(session_id)
                        .cloned()
                        .unwrap_or_else(|| Arc::clone(&delivery_fallback_context))
                };
                if current_context.output_target != DictationOutputTarget::AskComposer
                    && current_context.polish.context_window_minutes > 0
                {
                    match delivery_history
                        .recent_within_minutes(current_context.polish.context_window_minutes)
                    {
                        Ok(sessions) => {
                            let refreshed_turns =
                                crate::dictation_context::eligible_polish_context_turns(
                                    sessions,
                                    &current_context.polish.style_pack_id,
                                    current_context.polish.translation_active,
                                );
                            if refreshed_turns != current_context.polish.prior_turns {
                                let mut updated = (*current_context).clone();
                                updated.polish.prior_turns = refreshed_turns;
                                let updated = Arc::new(updated);
                                let mut guard = delivery_state
                                    .write()
                                    .expect("backend state lock poisoned");
                                if let Some(task) =
                                    guard.processing_dictations.get_mut(&session_id)
                                {
                                    task.context = Arc::clone(&updated);
                                } else if guard.dictation.session_id == Some(session_id) {
                                    guard.dictation_context = Some(Arc::clone(&updated));
                                }
                                refreshed_context = Some(updated);
                            }
                        }
                        Err(error) => {
                            log::warn!(
                                "failed to refresh polish history context before Stage B: {error}"
                            );
                        }
                    }
                }
                // Prepare the captured destination only after the predecessor has fully
                // delivered. This enables stable polish streaming/TSF composition without
                // acquiring native input resources during an overlapping recording.
                let preparation = delivery_insertions
                    .lock()
                    .expect("text insertion registry lock poisoned")
                    .get(&session_id)
                    .cloned();
                if let Some(preparation) = preparation {
                    // Final insertion reports preparation errors after retaining the transcript.
                    let _ = preparation.await;
                }
                Ok(refreshed_context)
            })
        });
        let finishing = Arc::clone(&self.deps.dictation_engine).finish_with_polish_gate(
            session_id,
            progress,
            before_polish,
        );
        // finish() has taken the recorder out of the engine's registry. Cancel
        // can no longer join that stop through engine.cancel(), so its original
        // owner must retain the shared lease even without a text insertion.
        let mut engine_result = match own_voice_effect(
            &self.deps.task_spawner,
            Box::pin(async move {
                if resources.cancel.is_cancelled() {
                    return Ok(Err(crate::ports::EngineFailure::from(
                        VoiceCaptureLifecycle::cancelled_error(),
                    )));
                }
                let result = finishing.await;
                Ok(if resources.cancel.is_cancelled() {
                    Err(crate::ports::EngineFailure::from(
                        VoiceCaptureLifecycle::cancelled_error(),
                    ))
                } else {
                    result
                })
            }),
        )
        .await
        .map_err(crate::ports::EngineFailure::from)
        .and_then(std::convert::identity)
        {
            Ok(result) => result,
            Err(failure) => {
                let asr_call_label = failure.asr_call_label.clone();
                let llm_call_label = failure.llm_call_label.clone();
                let error = failure.error;
                if error.code != BackendErrorCode::Cancelled {
                    self.mark_dictation_failed(session_id, &error);
                    let raw_text = failure
                        .raw_text
                        .filter(|text| !text.trim().is_empty())
                        .unwrap_or_else(|| {
                            self.state
                                .read()
                                .expect("backend state lock poisoned")
                                .transcripts
                                .get(&session_id)
                                .map(|transcript| transcript.text().to_owned())
                                .unwrap_or_default()
                        });
                    let (error_code, final_text, llm_used) = match failure.stage {
                        EngineFailureStage::Transcribing => {
                            ("transcribeFailed", String::new(), false)
                        }
                        EngineFailureStage::Polishing => ("polishFailed", raw_text.clone(), true),
                    };
                    self.persist_failed_dictation(
                        &context,
                        session_id,
                        error_code,
                        raw_text,
                        final_text,
                        None,
                        failure.duration_ms,
                        failure.asr_ms,
                        failure.polish_ms,
                        failure.has_audio_recording,
                        llm_used,
                        asr_call_label,
                        llm_call_label,
                    );
                }
                // A failed finish can leave provider/recorder state in the engine.
                // Close both adapters before releasing this session's voice lease.
                let _ = self.cancel_session_adapters(session_id).await;
                let _ = self.hide_dictation_feedback(session_id);
                self.reset_dictation_session(session_id);
                self.cleanup_voice_activation_after_dictation(session_id)
                    .await;
                return Err(error);
            }
        };

        if context.pipeline_mode == crate::shared_types::PipelineMode::Multimodal {
            if let Some(commands) = context.voice_activation.as_ref() {
                engine_result.raw_text = commands.clean(&engine_result.raw_text);
                engine_result.polished_text = commands.clean(&engine_result.polished_text);
                for text in [
                    engine_result.asr_transcript.as_mut(),
                    engine_result.polish_source.as_mut(),
                ]
                .into_iter()
                .flatten()
                {
                    *text = commands.clean(text);
                }
            }
        }

        if context.output_target == DictationOutputTarget::CloudNote && engine_result.polish_failed
        {
            let error =
                BackendError::new(BackendErrorCode::Provider, "cloud note polishing failed");
            self.mark_dictation_failed(session_id, &error);
            let _ = self.hide_dictation_feedback(session_id);
            self.reset_dictation_session(session_id);
            self.cleanup_voice_activation_after_dictation(session_id)
                .await;
            self.cleanup_cloud_note(session_id, true)?;
            return Err(error);
        }

        if engine_result.raw_text.trim().is_empty() {
            let error = BackendError::new(
                BackendErrorCode::Provider,
                "transcription provider returned an empty transcript",
            );
            self.mark_dictation_failed(session_id, &error);
            self.persist_failed_dictation(
                &context,
                session_id,
                "emptyTranscript",
                engine_result.raw_text.clone(),
                String::new(),
                None,
                Some(engine_result.duration_ms),
                engine_result.asr_ms,
                None,
                engine_result.has_audio_recording,
                false,
                engine_result.asr_call_label.clone(),
                engine_result.llm_call_label.clone(),
            );
            let _ = self.cancel_text_insertion(session_id).await;
            let _ = self.hide_dictation_feedback(session_id);
            self.reset_dictation_session(session_id);
            self.cleanup_voice_activation_after_dictation(session_id)
                .await;
            return Err(error);
        }

        let references = self.deps.text_inserter.dictation_references(session_id);
        engine_result.polished_text = crate::dictation_references::map_speech(
            &engine_result.polished_text, &references, |text| crate::streaming_insert::apply_chinese_script_preference(text, context.polish.chinese_script_preference),
        );
        let correction_rules = &context.correction_rules;
        let streamed_text_is_visible = self
            .text_insertions
            .lock()
            .expect("text insertion registry lock poisoned")
            .get(&session_id)
            .and_then(|preparation| preparation.peek())
            .and_then(|result| result.as_ref().ok())
            .is_some_and(|insertion| insertion.has_written_text());
        if !correction_rules.is_empty() && !streamed_text_is_visible {
            engine_result.polished_text = crate::dictation_references::map_speech(
                &engine_result.polished_text, &references, |text| apply_correction_rules(text, correction_rules),
            );
        }

        engine_result.polished_text = self.deps.text_inserter.enrich_dictation_text(
            session_id, engine_result.polished_text, engine_result.duration_ms,
        );

        // Cancellation may happen while ASR/LLM work is in flight. Never
        // insert a result after the session has been cancelled or replaced.
        let cancelled_before_insertion = {
            let state = self.state.read().expect("backend state lock poisoned");
            state.session(session_id).is_none()
                || !matches!(
                    state
                        .session(session_id)
                        .map(|snapshot| snapshot.phase)
                        .unwrap_or(DictationPhase::Idle),
                    DictationPhase::Transcribing | DictationPhase::Polishing
                )
        };
        if cancelled_before_insertion {
            self.cleanup_voice_activation_after_dictation(session_id)
                .await;
            return Err(BackendError::new(
                BackendErrorCode::Cancelled,
                "dictation session was cancelled before insertion",
            ));
        }

        let active_check = {
            let mut state = self.state.write().expect("backend state lock poisoned");
            match ensure_active_session(&state, session_id) {
                Ok(()) => {
                    state.session_mut(session_id).unwrap().phase = if context.insertion.enabled {
                        DictationPhase::Inserting
                    } else {
                        DictationPhase::Completed
                    };
                    self.events.publish(
                        Some(session_id),
                        BackendEventKind::DictationStateChanged(
                            state.session(session_id).unwrap().clone(),
                        ),
                    );
                    self.phase_changed.notify_waiters();
                    Ok(())
                }
                Err(error) => Err(error),
            }
        };
        if let Err(error) = active_check {
            let _ = self.hide_dictation_feedback(session_id);
            self.cleanup_voice_activation_after_dictation(session_id)
                .await;
            return Err(error);
        }

        let insert_outcome = if context.insertion.enabled {
            log::info!(
                "[insert-diagnostics] session_id={} phase=finalizing raw_chars={} raw_hash={} final_chars={} final_hash={} polish_failed={}",
                session_id,
                engine_result.raw_text.chars().count(),
                crate::output_cleaning::privacy_text_hash(&engine_result.raw_text),
                engine_result.polished_text.chars().count(),
                crate::output_cleaning::privacy_text_hash(&engine_result.polished_text),
                engine_result.polish_failed,
            );
            match self
                .finish_text_insertion(session_id, engine_result.polished_text.clone())
                .await
            {
                Ok(outcome) => Some(outcome),
                Err(error) => {
                    self.mark_dictation_failed(session_id, &error);
                    self.persist_failed_dictation_with_references(
                        &context,
                        session_id,
                        if error.code == BackendErrorCode::OutcomeUnknown {
                            "insertOutcomeUnknown"
                        } else if error.is_target_unavailable() {
                            "insertTargetChanged"
                        } else {
                            "insertFailed"
                        },
                        engine_result.raw_text.clone(),
                        engine_result.polished_text.clone(),
                        engine_result.polish_source.clone(),
                        Some(engine_result.duration_ms),
                        engine_result.asr_ms,
                        engine_result.polish_ms,
                        engine_result.has_audio_recording,
                        context.uses_llm_polisher()
                            && !context.skips_polish_for_short_text(&engine_result.raw_text),
                        engine_result.asr_call_label.clone(),
                        engine_result.llm_call_label.clone(),
                        Some(&references),
                    );
                    let _ = self.cancel_text_insertion(session_id).await;
                    let _ = self.hide_dictation_feedback(session_id);
                    self.reset_dictation_session(session_id);
                    self.cleanup_voice_activation_after_dictation(session_id)
                        .await;
                    return Err(error);
                }
            }
        } else {
            None
        };
        if let Some(outcome) = insert_outcome {
            log::info!(
                "[insert-diagnostics] session_id={} phase=completed outcome={:?}",
                session_id,
                outcome,
            );
        }
        let result = DictationResult {
            session_id,
            raw_text: engine_result.raw_text.clone(),
            polished_text: engine_result.polished_text.clone(),
            polish_source: engine_result.polish_source.clone(),
            duration_ms: engine_result.duration_ms,
            inserted: insert_outcome
                .map(InsertOutcome::into_status)
                .unwrap_or(crate::types::InsertStatus::NotRequested),
        };

        let session_replaced = {
            let mut state = self.state.write().expect("backend state lock poisoned");
            let replaced = state.session(session_id).is_none()
                || state
                    .session(session_id)
                    .map(|snapshot| snapshot.phase)
                    .unwrap_or(DictationPhase::Idle)
                    != if context.insertion.enabled {
                        DictationPhase::Inserting
                    } else {
                        DictationPhase::Completed
                    };
            if !replaced {
                state.session_mut(session_id).unwrap().phase = DictationPhase::Completed;
                self.main_dictation_trace
                    .record(session_id, format_args!("stage=terminal phase=completed"));
                state.session_mut(session_id).unwrap().message = Some(match insert_outcome {
                    Some(InsertOutcome::Inserted) => "inserted".to_string(),
                    Some(InsertOutcome::PasteSent) => "paste_sent".to_string(),
                    Some(InsertOutcome::CopiedFallback) => "copied_fallback".to_string(),
                    None => "insertion_not_requested".to_string(),
                });
                if matches!(insert_outcome, Some(InsertOutcome::CopiedFallback)) {
                    self.events.publish(
                        Some(session_id),
                        BackendEventKind::InsertFallback(crate::types::InsertFallbackPayload {
                            reason: "clipboard_fallback".to_string(),
                            copied_text: Some(engine_result.polished_text.clone()),
                        }),
                    );
                }
                self.events.publish(
                    Some(session_id),
                    BackendEventKind::DictationCompleted(result.clone()),
                );
                self.events.publish(
                    Some(session_id),
                    BackendEventKind::DictationStateChanged(
                        state.session(session_id).unwrap().clone(),
                    ),
                );
                self.phase_changed.notify_waiters();
            }
            replaced
        };
        if session_replaced {
            self.cleanup_voice_activation_after_dictation(session_id)
                .await;
            return Err(BackendError::new(
                BackendErrorCode::Cancelled,
                "dictation session was replaced before completion",
            ));
        }
        self.arm_edit_observation(
            session_id,
            context.insertion.observe_edits,
            insert_outcome,
            &result.polished_text,
        );
        let host_result = self.hide_dictation_feedback(session_id);
        // Reuse the same identity-checked reset as failure/cancellation. A
        // delayed successful completion must not clear its successor's state,
        // transcript, silence detector or physical-hotkey generation.
        // Register before releasing the session: a new start can flush as soon
        // as it observes Idle, including while async cleanup is still running.
        let deferred = defer_persistence_host.map(|host| {
            self.pending_persistence_count
                .fetch_add(1, Ordering::AcqRel);
            let pending = PendingDictationPersistence {
                count: Arc::clone(&self.pending_persistence_count),
                drained: Arc::clone(&self.persistence_drained),
            };
            (host, pending)
        });
        // The active voice resource hold stays alive through terminal history
        // persistence below (`voice_sessions.runtime_restore_idle() == false`).
        self.reset_dictation_session(session_id);
        if let Some((host, pending)) = deferred {
            let result_clone = result.clone();
            tokio::task::spawn_blocking(move || {
                let _pending = pending;
                let _resources = _finalization_resources;
                host.persist_completed_dictation(
                    &context,
                    &result_clone,
                    insert_outcome,
                    &engine_result,
                    &references,
                );
                let _ = host.cleanup_cloud_note(session_id, true);
            });
            self.cleanup_voice_activation_after_dictation(session_id).await;
            host_result?;
            return Ok(result);
        }
        self.persist_completed_dictation(
            &context,
            &result,
            insert_outcome,
            &engine_result,
            &references,
        );
        self.cleanup_voice_activation_after_dictation(session_id)
            .await;
        self.cleanup_cloud_note(session_id, true)?;
        host_result?;
        Ok(result)
    }

    #[cfg(feature = "qa-harness")]
    pub(crate) fn voice_runtime_idle(&self) -> bool {
        self.voice_sessions.runtime_restore_idle()
    }

    pub(super) fn history_source_for_context(context: &DictationContext) -> HistorySource {
        if context.output_target == DictationOutputTarget::QuickNote {
            HistorySource::QuickNote
        } else {
            HistorySource::Voice
        }
    }

    pub(super) async fn persist_recording_started_if_starting(
        &self,
        context: Arc<DictationContext>,
        session_id: SessionId,
        resources: Arc<crate::voice_session::VoiceResourceHold>,
    ) -> Result<(), BackendError> {
        let state = Arc::clone(&self.state);
        let history = Arc::clone(&self.history);
        let events = Arc::clone(&self.events);
        let revision = Arc::clone(&self.history_revision);
        let marker = self.cloud_note_marker(session_id);
        let prefs = self.get_preferences();
        let now = self.clock.now_utc();
        tokio::task::spawn_blocking(move || {
            // Keep restore/admission fenced even if the async caller is dropped.
            let _resources = resources;
            let gate = history.recording_io(session_id);
            let _io = gate.lock().expect("recording IO poisoned");
            {
                let state = state.read().expect("backend state lock poisoned");
                if state.dictation.session_id != Some(session_id)
                    || state.dictation.phase != DictationPhase::Starting
                {
                    return Err(VoiceCaptureLifecycle::cancelled_error());
                }
            }
            if !matches!(
                context.output_target,
                DictationOutputTarget::CloudNote | DictationOutputTarget::AskComposer
            ) && !crate::fs_ops::is_file(&marker)
            {
                let row = recording_history_entry(&context, session_id, now.to_rfc3339());
                match history.upsert_with_retention(
                    row,
                    prefs.history_retention_days,
                    prefs.history_max_entries,
                ) {
                    Ok(()) => {
                        let revision = revision.fetch_add(1, Ordering::AcqRel) + 1;
                        events.publish(
                            None,
                            BackendEventKind::HistoryChanged(HistoryChange { revision }),
                        );
                    }
                    Err(error) => log::warn!("failed to persist recording-start history: {error}"),
                }
            }
            ensure_capture_session(
                &state.read().expect("backend state lock poisoned"),
                session_id,
            )
        })
        .await
        .map_err(|_| {
            BackendError::new(
                BackendErrorCode::Internal,
                "recording draft task interrupted",
            )
        })??;
        self.trace_main_dictation_history(session_id, "draft");
        Ok(())
    }

    pub(super) fn remove_recording_draft(&self, session_id: SessionId) {
        let gate = self.history.recording_io(session_id);
        let _io = gate.lock().expect("recording IO poisoned");
        self.remove_recording_draft_locked(session_id);
    }

    pub(super) fn remove_recording_draft_locked(&self, session_id: SessionId) {
        let id = session_id.to_string();
        if self
            .list_history()
            .ok()
            .and_then(|entries| entries.into_iter().find(|entry| entry.id == id))
            .is_some_and(|entry| entry.error_code.as_deref() == Some("recording"))
        {
            let _ = self.delete_history(&id);
        }
    }

    pub(super) async fn reconcile_aborted_recording_draft(
        &self,
        session_id: SessionId,
        context: &DictationContext,
    ) {
        let _ = self
            .settle_cancelled_history_off_thread(
                session_id,
                context.output_target == DictationOutputTarget::QuickNote,
                CancelHistory::AbortedDraft, None,
            )
            .await;
    }

    pub(super) async fn settle_cancelled_history_off_thread(
        &self,
        id: SessionId,
        keep_note: bool,
        disposition: CancelHistory,
        resources: Option<Arc<crate::voice_session::VoiceResourceHold>>,
    ) -> Result<(), BackendError> {
        let history = Arc::clone(&self.history);
        let revision = Arc::clone(&self.history_revision);
        let events = Arc::clone(&self.events);
        tokio::task::spawn_blocking(move || {
            let _resources = resources;
            if Self::settle_cancelled_row(&history, id, keep_note, disposition)? {
                let revision = revision.fetch_add(1, Ordering::AcqRel) + 1;
                events.publish(
                    None,
                    BackendEventKind::HistoryChanged(HistoryChange { revision }),
                );
            }
            Ok(())
        })
        .await
        .map_err(|_| {
            BackendError::new(
                BackendErrorCode::Internal,
                "cancelled history task interrupted",
            )
        })?
    }

    pub(super) fn settle_cancelled_row(
        history: &HistoryStore,
        session_id: SessionId,
        keep_note: bool,
        disposition: CancelHistory,
    ) -> Result<bool, BackendError> {
        let gate = history.recording_io(session_id);
        let _io = gate.lock().expect("recording IO poisoned");
        let id = session_id.to_string();
        if !keep_note && disposition != CancelHistory::AbortedDraft {
            history.delete(&id)?;
            return Ok(true);
        }
        if let Some(mut entry) = history.read_entry(&id)? {
            if disposition != CancelHistory::AbortedDraft
                || entry.error_code.as_deref() == Some("recording")
            {
                if keep_note {
                    entry.error_code = Some("cancelled".into());
                    if disposition != CancelHistory::Submitted {
                        entry.has_audio_recording = Some(true);
                    }
                    return history.update_entry(entry);
                } else {
                    history.delete(&id)?;
                    return Ok(true);
                }
            }
        }
        Ok(false)
    }

    pub(super) fn history_created_at(&self, session_id: &str) -> String {
        self.list_history()
            .ok()
            .and_then(|entries| entries.into_iter().find(|entry| entry.id == session_id))
            .map(|entry| entry.created_at)
            .unwrap_or_else(|| self.clock.now_utc().to_rfc3339())
    }

    pub(super) fn persist_completed_dictation(
        &self,
        context: &DictationContext,
        result: &DictationResult,
        insert_outcome: Option<InsertOutcome>,
        engine_result: &crate::ports::EngineResult,
        references: &[crate::dictation_references::Reference],
    ) {
        let gate = self.history.recording_io(result.session_id);
        let _io = gate.lock().expect("recording IO poisoned");
        if context.output_target == DictationOutputTarget::Qa
            || context.output_target == DictationOutputTarget::VoiceEdit
            || context.output_target == DictationOutputTarget::AskComposer
            || context.output_target == DictationOutputTarget::CloudNote
            || self.is_cloud_note(result.session_id)
        {
            self.remove_recording_draft_locked(result.session_id);
            self.trace_main_dictation_history(result.session_id, "destination_excluded");
            return;
        }
        let preferences = self.get_preferences();
        let dictionary_entry_count = match self.record_vocabulary_hits(&result.polished_text) {
            Ok(hits) => Some(hits.min(u32::MAX as u64) as u32),
            Err(error) => {
                log::warn!("failed to record vocabulary hits for completed dictation: {error}");
                None
            }
        };
        let front_app = context.captured_front_app();
        let insert_status = match insert_outcome {
            Some(InsertOutcome::Inserted) => HistoryInsertStatus::Inserted,
            Some(InsertOutcome::PasteSent) => HistoryInsertStatus::PasteSent,
            Some(InsertOutcome::CopiedFallback) => HistoryInsertStatus::CopiedFallback,
            None => HistoryInsertStatus::NotRequested,
        };
        let pipeline_mode = match context.pipeline_mode {
            crate::shared_types::PipelineMode::Traditional => "traditional",
            crate::shared_types::PipelineMode::Deepseek => "deepseek",
            crate::shared_types::PipelineMode::Multimodal => "multimodal",
        };
        let llm_used = context.uses_llm_polisher()
            && !context.skips_polish_for_short_text(&engine_result.raw_text);
        let attribution = HistoryProviderAttribution::from_context(
            context,
            llm_used,
            engine_result.asr_ms,
            engine_result.polish_ms,
            engine_result.asr_call_label.as_ref(),
            engine_result.llm_call_label.as_ref(),
        );
        let archived_references = crate::history::archive_history_references(
            &self.config.data_dir,
            &result.session_id.to_string(),
            references,
        );
        let session = DictationSession {
            id: result.session_id.to_string(),
            created_at: self.history_created_at(&result.session_id.to_string()),
            source: Self::history_source_for_context(context),
            raw_transcript: result.raw_text.clone(),
            asr_transcript: engine_result.asr_transcript.clone(),
            final_text: result.polished_text.clone(),
            mode: context.polish.mode,
            style_pack_id: Some(context.polish.style_pack_id.clone()),
            translation_active: context.polish.translation_active,
            polish_source: result.polish_source.clone(),
            app_bundle_id: front_app.bundle_id,
            app_name: front_app.name,
            insert_status,
            error_code: engine_result
                .polish_failed
                .then(|| "polishFailed".to_string()),
            duration_ms: Some(result.duration_ms),
            dictionary_entry_count,
            has_audio_recording: engine_result.has_audio_recording,
            asr_provider: attribution.asr_provider,
            asr_model: attribution.asr_model,
            llm_provider: attribution.llm_provider,
            llm_model: attribution.llm_model,
            pipeline_mode: Some(pipeline_mode.to_string()),
            asr_ms: attribution.asr_ms,
            polish_ms: attribution.polish_ms,
            references: archived_references,
        };
        let activity_app = session.app_name.clone();
        if matches!(
            insert_outcome,
            Some(InsertOutcome::Inserted | InsertOutcome::PasteSent)
        ) {
            if let Some(app) = &context.input_app {
                if let Err(error) = self.app_styles.observe(app) {
                    log::warn!("failed to persist input application: {error}");
                }
            }
        }
        if let Err(error) = self.upsert_history(
            session,
            preferences.history_retention_days,
            preferences.history_max_entries,
        ) {
            log::warn!("failed to persist completed dictation history: {error}");
        }
        self.trace_main_dictation_history(result.session_id, "completed");
        if let Err(error) = self.activity.bump_app(
            &self.clock.today_local().format("%Y-%m-%d").to_string(),
            activity_app.as_deref(),
        ) {
            log::warn!("failed to persist application activity: {error}");
        }
        if let Err(error) = self.record_activity(
            &self.clock.today_local().format("%Y-%m-%d").to_string(),
            result.polished_text.chars().count() as u64,
            result.duration_ms,
        ) {
            log::warn!("failed to persist completed dictation activity: {error}");
        }
    }

    #[allow(clippy::too_many_arguments)]
    pub(super) fn persist_failed_dictation(
        &self,
        context: &DictationContext,
        session_id: SessionId,
        error_code: &str,
        raw_text: String,
        final_text: String,
        polish_source: Option<String>,
        duration_ms: Option<u64>,
        asr_ms: Option<u64>,
        polish_ms: Option<u64>,
        has_audio_recording: Option<bool>,
        llm_used: bool,
        asr_call_label: Option<crate::auxiliary::AsrCallLabel>,
        llm_call_label: Option<crate::polish::LlmCallLabel>,
    ) {
        self.persist_failed_dictation_with_references(
            context,
            session_id,
            error_code,
            raw_text,
            final_text,
            polish_source,
            duration_ms,
            asr_ms,
            polish_ms,
            has_audio_recording,
            llm_used,
            asr_call_label,
            llm_call_label,
            None,
        );
    }

    #[allow(clippy::too_many_arguments)]
    pub(super) fn persist_failed_dictation_with_references(
        &self,
        context: &DictationContext,
        session_id: SessionId,
        error_code: &str,
        raw_text: String,
        final_text: String,
        polish_source: Option<String>,
        duration_ms: Option<u64>,
        asr_ms: Option<u64>,
        polish_ms: Option<u64>,
        has_audio_recording: Option<bool>,
        llm_used: bool,
        asr_call_label: Option<crate::auxiliary::AsrCallLabel>,
        llm_call_label: Option<crate::polish::LlmCallLabel>,
        captured_references: Option<&[crate::dictation_references::Reference]>,
    ) {
        let gate = self.history.recording_io(session_id);
        let _io = gate.lock().expect("recording IO poisoned");
        if matches!(
            context.output_target,
            DictationOutputTarget::CloudNote | DictationOutputTarget::AskComposer
        ) || self.is_cloud_note(session_id)
        {
            return;
        }
        let preferences = self.get_preferences();
        let front_app = context.captured_front_app();
        let pipeline_mode = match context.pipeline_mode {
            crate::shared_types::PipelineMode::Traditional => "traditional",
            crate::shared_types::PipelineMode::Deepseek => "deepseek",
            crate::shared_types::PipelineMode::Multimodal => "multimodal",
        };
        let attribution = HistoryProviderAttribution::from_context(
            context,
            llm_used,
            asr_ms,
            polish_ms,
            asr_call_label.as_ref(),
            llm_call_label.as_ref(),
        );
        let fallback_references;
        let refs_slice = match captured_references {
            Some(refs) => refs,
            None => {
                fallback_references = self.deps.text_inserter.dictation_references(session_id);
                &fallback_references
            }
        };
        let failed_references = crate::history::archive_history_references(
            &self.config.data_dir,
            &session_id.to_string(),
            refs_slice,
        );
        let session = DictationSession {
            id: session_id.to_string(),
            created_at: self.history_created_at(&session_id.to_string()),
            source: Self::history_source_for_context(context),
            raw_transcript: raw_text.clone(),
            asr_transcript: Some(raw_text),
            final_text,
            mode: context.polish.mode,
            style_pack_id: Some(context.polish.style_pack_id.clone()),
            translation_active: context.polish.translation_active,
            polish_source,
            app_bundle_id: front_app.bundle_id,
            app_name: front_app.name,
            insert_status: if context.insertion.enabled {
                HistoryInsertStatus::Failed
            } else {
                HistoryInsertStatus::NotRequested
            },
            error_code: Some(error_code.to_string()),
            duration_ms,
            dictionary_entry_count: None,
            has_audio_recording,
            asr_provider: attribution.asr_provider,
            asr_model: attribution.asr_model,
            llm_provider: attribution.llm_provider,
            llm_model: attribution.llm_model,
            pipeline_mode: Some(pipeline_mode.to_string()),
            asr_ms: attribution.asr_ms,
            polish_ms: attribution.polish_ms,
            references: failed_references,
        };
        if let Err(error) = self.upsert_history(
            session,
            preferences.history_retention_days,
            preferences.history_max_entries,
        ) {
            log::warn!("failed to persist dictation failure history: {error}");
        }
        self.trace_main_dictation_history(session_id, "failed");
    }

    pub(super) fn hide_dictation_feedback(&self, session_id: SessionId) -> Result<(), BackendError> {
        let state = self.state.read().expect("backend state lock poisoned");
        if state
            .dictation
            .session_id
            .is_some_and(|current| current != session_id)
            || state
                .processing_dictations
                .keys()
                .any(|id| *id != session_id)
        {
            return Ok(());
        }
        // Cancellation resets its snapshot before awaiting native cleanup, so
        // Idle still permits its Hide. Any live successor suppresses it. Keep
        // the check and synchronous Host enqueue under one read guard so the
        // successor's Show cannot overtake an old terminal action. All success,
        // failure, cancellation and shutdown exits share this same boundary.
        self.deps
            .host_actions
            .request(HostAction::HideDictationFeedback)
    }

    pub(super) fn reset_dictation_session(&self, session_id: SessionId) {
        // Match modifier-grace dispatch's hotkey -> state lock order. Clearing
        // the physical generation must precede exposing Idle/releasing audio;
        // otherwise an accepted successor press can be erased by this terminal.
        let mut hotkey = self
            .hotkey
            .lock()
            .expect("hotkey interpreter lock poisoned");
        let mut state = self.state.write().expect("backend state lock poisoned");
        if state.processing_dictations.remove(&session_id).is_some() {
            state.transcripts.remove(&session_id);
            self.voice_sessions.release(session_id);
            self.events.publish(
                Some(session_id),
                BackendEventKind::DictationJobsChanged(state.processing_snapshots()),
            );
            self.phase_changed.notify_waiters();
            drop(state);
            drop(hotkey);
            if let Err(error) = self.cleanup_cloud_note(session_id, false) {
                log::warn!("{error}");
            }
            return;
        }
        if state.dictation.session_id != Some(session_id) {
            return;
        }
        state.retire_dictation_style(session_id);
        state.dictation = DictationStateSnapshot::default();
        state.dictation_context = None;
        state.dictation_style_selection = None;
        state.dictation_style_needs_update = false;
        state.dictation_start_output_target = None;
        state.silence_monitor = None;
        state.transcripts.remove(&session_id);
        state.recording_fault_cleanup = None;
        hotkey.terminal(std::time::Instant::now());
        self.phase_changed.notify_waiters();
        drop(state);
        drop(hotkey);
        if let Err(error) = self.cleanup_cloud_note(session_id, false) {
            log::warn!("{error}");
        }
        self.voice_sessions.release(session_id);
    }

    pub(super) fn cancel_session_adapters(
        &self,
        session_id: SessionId,
    ) -> futures_util::future::BoxFuture<'static, Result<(), BackendError>> {
        let engine = Arc::clone(&self.deps.dictation_engine);
        let resources = self.voice_sessions.hold_resources(session_id).ok();
        let insertion = self.cancel_text_insertion(session_id);
        // Revoke startup before scheduling cleanup. A queued engine.start must
        // observe cancellation even when its original caller has disappeared.
        // The owned cleanup hold keeps Busy until native stop/restore settles.
        self.voice_sessions.release(session_id);
        own_voice_effect(
            &self.deps.task_spawner,
            Box::pin(async move {
                let _resources = resources;
                let engine_result = engine.cancel(session_id).await;
                let inserter_result = insertion.await;
                engine_result?;
                inserter_result
            }),
        )
    }

    pub(super) async fn finish_text_insertion(
        &self,
        session_id: SessionId,
        final_text: String,
    ) -> Result<InsertOutcome, BackendError> {
        let insertion = self
            .text_insertions
            .lock()
            .expect("text insertion registry lock poisoned")
            .get(&session_id)
            .cloned()
            .ok_or_else(|| {
                BackendError::new(
                    BackendErrorCode::InvalidState,
                    "text insertion session is not active",
                )
            })?;
        let insertion = insertion.await?;
        let result = insertion.finish(final_text).await;
        let keep_for_cleanup =
            result.is_err() && insertion.platform.retains_cleanup_on_terminal_error();
        let mut insertions = self
            .text_insertions
            .lock()
            .expect("text insertion registry lock poisoned");
        if !keep_for_cleanup
            && insertions
                .get(&session_id)
                .and_then(|preparation| preparation.peek())
                .is_some_and(
                    |current| matches!(current, Ok(current) if Arc::ptr_eq(current, &insertion)),
                )
        {
            insertions.remove(&session_id);
        }
        result
    }

    pub(super) fn cancel_text_insertion(
        &self,
        session_id: SessionId,
    ) -> futures_util::future::BoxFuture<'static, Result<(), BackendError>> {
        let preparation = self
            .text_insertions
            .lock()
            .expect("text insertion registry lock poisoned")
            .get(&session_id)
            .cloned();
        let text_insertions = Arc::clone(&self.text_insertions);
        let task_spawner = Arc::clone(&self.deps.task_spawner);
        Box::pin(async move {
            let Some(preparation) = preparation else {
                return Ok(());
            };
            let insertion = match preparation.await {
                Ok(insertion) => insertion,
                Err(error) => {
                    // Preparation never created a native session, so there is nothing to retry.
                    let mut insertions = text_insertions
                        .lock()
                        .expect("text insertion registry lock poisoned");
                    if insertions
                        .get(&session_id)
                        .and_then(|current| current.peek())
                        .is_some_and(|current| {
                            matches!(current, Err(current_error) if current_error == &error)
                        })
                    {
                        insertions.remove(&session_id);
                    }
                    return if error.code == BackendErrorCode::Cancelled {
                        Ok(())
                    } else {
                        Err(error)
                    };
                }
            };
            let result = insertion.cancel().await;
            if result.is_ok() || !insertion.platform.retains_cleanup_on_terminal_error() {
                // Never remove a newer replacement session.
                let mut insertions = text_insertions
                    .lock()
                    .expect("text insertion registry lock poisoned");
                if insertions
                    .get(&session_id)
                    .and_then(|current| current.peek())
                    .is_some_and(
                        |current| matches!(current, Ok(current) if Arc::ptr_eq(current, &insertion)),
                    )
                {
                    insertions.remove(&session_id);
                }
            } else if insertion.try_start_cleanup_retry() {
                let retry_insertion = Arc::clone(&insertion);
                let retry_map = Arc::clone(&text_insertions);
                let retry_session_id = session_id;
                task_spawner.spawn(Box::pin(async move {
                    const CLEANUP_RETRY_WINDOW: std::time::Duration =
                        std::time::Duration::from_secs(30);
                    const CLEANUP_MAX_TOTAL_WINDOW: std::time::Duration =
                        std::time::Duration::from_secs(120);
                    let started_at = std::time::Instant::now();
                    let mut target_unavailable_since = None;
                    let mut delay_ms = 50u64;
                    loop {
                        tokio::time::sleep(std::time::Duration::from_millis(delay_ms)).await;
                        match retry_insertion.cancel().await {
                            Ok(()) => {
                                let mut insertions = retry_map
                                    .lock()
                                    .expect("text insertion registry lock poisoned");
                                if insertions
                                    .get(&retry_session_id)
                                    .and_then(|current| current.peek())
                                    .is_some_and(|current| {
                                        matches!(current, Ok(current) if Arc::ptr_eq(current, &retry_insertion))
                                    })
                                {
                                    insertions.remove(&retry_session_id);
                                }
                                retry_insertion.finish_cleanup_retry();
                                return;
                            }
                            Err(error) if error.is_target_unavailable() => {
                                let unavailable_since = *target_unavailable_since
                                    .get_or_insert_with(std::time::Instant::now);
                                if unavailable_since.elapsed() < CLEANUP_RETRY_WINDOW {
                                    delay_ms = delay_ms.saturating_mul(2).min(30_000);
                                    continue;
                                }
                                log::error!(
                                    "[insertion] abandoning native cleanup after target remained unavailable"
                                );
                                let mut insertions = retry_map
                                    .lock()
                                    .expect("text insertion registry lock poisoned");
                                if insertions
                                    .get(&retry_session_id)
                                    .and_then(|current| current.peek())
                                    .is_some_and(|current| {
                                        matches!(current, Ok(current) if Arc::ptr_eq(current, &retry_insertion))
                                    })
                                {
                                    insertions.remove(&retry_session_id);
                                }
                                retry_insertion.abandon_cleanup_retry();
                                return;
                            }
                            Err(error) => {
                                target_unavailable_since = None;
                                if started_at.elapsed() >= CLEANUP_MAX_TOTAL_WINDOW {
                                    log::error!(
                                        "[insertion] abandoning native cleanup after {}s: {error}",
                                        CLEANUP_MAX_TOTAL_WINDOW.as_secs()
                                    );
                                    let mut insertions = retry_map
                                        .lock()
                                        .expect("text insertion registry lock poisoned");
                                    if insertions
                                        .get(&retry_session_id)
                                        .and_then(|current| current.peek())
                                        .is_some_and(|current| {
                                            matches!(current, Ok(current) if Arc::ptr_eq(current, &retry_insertion))
                                        })
                                    {
                                        insertions.remove(&retry_session_id);
                                    }
                                    retry_insertion.abandon_cleanup_retry();
                                    return;
                                }
                                delay_ms = delay_ms.saturating_mul(2).min(30_000);
                            }
                        }
                    }
                }));
            }
            result
        })
    }

    pub async fn report_recording_fault(
        &self,
        session_id: SessionId,
        error: BackendError,
    ) -> Result<(), BackendError> {
        let (context, duration_ms, already_failed, raw_text) = {
            let mut state = self.state.write().expect("backend state lock poisoned");
            ensure_running(&state)?;
            if state.dictation.session_id != Some(session_id) {
                return Err(BackendError::new(
                    BackendErrorCode::InvalidState,
                    "recording fault belongs to an inactive session",
                ));
            }
            if state.recording_fault_cleanup == Some(session_id) {
                return Ok(());
            }
            let context = state.dictation_context.clone().ok_or_else(|| {
                BackendError::new(
                    BackendErrorCode::Internal,
                    "active recording fault has no captured context",
                )
            })?;
            state.recording_fault_cleanup = Some(session_id);
            (
                context,
                state.dictation.elapsed_ms,
                state.dictation.phase == DictationPhase::Failed,
                state
                    .transcripts
                    .get(&session_id)
                    .map(|transcript| transcript.text().to_owned())
                    .unwrap_or_default(),
            )
        };
        // RecordingProgressForwarder marks the state Failed immediately so UI
        // feedback is real-time. The adapter then calls this method to perform
        // async cancellation/persistence; accepting that already-Failed phase
        // closes the two halves without emitting a second terminal event.
        if !already_failed {
            self.mark_dictation_failed(session_id, &error);
        }
        let archive = if context.output_target == DictationOutputTarget::CloudNote
            || self.is_cloud_note(session_id)
        {
            None
        } else {
            self.deps
                .dictation_engine
                .retain_failed_recording(session_id)
        };
        let cancel_result = self.cancel_session_adapters(session_id).await;
        self.persist_failed_dictation(
            &context,
            session_id,
            "recordingFailed",
            raw_text,
            String::new(),
            None,
            Some(duration_ms),
            None,
            None,
            archive
                .as_ref()
                .map(|archive| archive.is_available() && archive.write_error().is_none()),
            false,
            None,
            None,
        );
        let _ = self.hide_dictation_feedback(session_id);
        self.reset_dictation_session(session_id);
        self.cleanup_voice_activation_after_dictation(session_id)
            .await;
        cancel_result
    }

    pub async fn cancel_dictation(
        &self,
        session_id: Option<SessionId>,
    ) -> Result<(), BackendError> {
        if let Some(id) = session_id {
            let submitted = {
                let mut state = self.state.write().expect("backend state lock poisoned");
                if let Some(task) = state.processing_dictations.get_mut(&id) {
                    task.snapshot.phase = DictationPhase::Cancelled;
                    self.events.publish(
                        Some(id),
                        BackendEventKind::DictationStateChanged(task.snapshot.clone()),
                    );
                    Some(task.context.output_target == DictationOutputTarget::QuickNote)
                } else {
                    None
                }
            };
            if let Some(preserve_quick_note) = submitted {
                let history_hold = self.voice_sessions.hold_resources(id).ok();
                let result = self.cancel_session_adapters(id).await;
                let _ = self.hide_dictation_feedback(id);
                self.reset_dictation_session(id);
                self.cleanup_voice_activation_after_dictation(id).await;
                let history = self.settle_cancelled_history_off_thread(id, preserve_quick_note, CancelHistory::Submitted, history_hold).await;
                return result.and(history);
            }
        }
        let (active, preserve_quick_note) = {
            let mut state = self.state.write().expect("backend state lock poisoned");
            ensure_running(&state)?;
            let active = state.dictation.session_id.ok_or_else(|| {
                BackendError::new(
                    BackendErrorCode::InvalidState,
                    "no active dictation session",
                )
            })?;
            if session_id.is_some() && session_id != Some(active) {
                return Err(BackendError::new(
                    BackendErrorCode::InvalidArgument,
                    "session id does not match the active session",
                ));
            }
            let preserve_quick_note = state
                .dictation_context
                .as_ref()
                .is_some_and(|context| context.output_target == DictationOutputTarget::QuickNote);
            state.retire_dictation_style(active);
            state.dictation.phase = DictationPhase::Cancelled;
            self.main_dictation_trace
                .record(active, format_args!("stage=terminal phase=cancelled"));
            self.events.publish(
                Some(active),
                BackendEventKind::DictationStateChanged(state.dictation.clone()),
            );
            state.dictation = DictationStateSnapshot::default();
            state.dictation_context = None;
            state.dictation_style_selection = None;
            state.dictation_style_needs_update = false;
            state.dictation_start_output_target = None;
            state.silence_monitor = None;
            state.transcripts.remove(&active);
            self.phase_changed.notify_waiters();
            (active, preserve_quick_note)
        };
        // Revoke native capture now. The session IO gate orders abandoned starters,
        // final checkpoints and cancellation without making audio wait for disk.
        let history_hold = self.voice_sessions.hold_resources(active).ok();
        let cleanup = self.cancel_session_adapters(active);
        let history_result = self.settle_cancelled_history_off_thread(active, preserve_quick_note, CancelHistory::Active, history_hold).await;
        self.trace_main_dictation_history(active, "cancelled");
        let cancel_result = cleanup.await;
        self.cleanup_voice_activation_after_dictation(active).await;
        // The state can already display cancellation, but native audio/input
        // cleanup still owns the shared resource. Reject new capture until that
        // cleanup finishes, including on its error path.
        self.voice_sessions.release(active);
        let host_result = self.hide_dictation_feedback(active);
        let first_error = cancel_result
            .err()
            .or_else(|| host_result.err())
            .or_else(|| history_result.err())
            .or_else(|| self.cleanup_cloud_note(active, false).err());
        match first_error {
            Some(error) => Err(error),
            None => Ok(()),
        }
    }

    pub(super) async fn capture_dictation_context(
        &self,
        options: &DictationStartOptions,
        purpose: DictationContextPurpose,
    ) -> Result<DictationContext, BackendError> {
        self.capture_dictation_context_with_host(
            options,
            purpose,
            self.deps.services.host_context.as_ref(),
            self.deps.text_inserter.as_ref(),
            None,
        )
        .await
    }

    pub(super) async fn capture_dictation_context_with_host(
        &self,
        options: &DictationStartOptions,
        purpose: DictationContextPurpose,
        host_context: &dyn HostContextAdapter,
        inserter: &dyn crate::TextInserter,
        reservation_insertion_preferences: Option<&UserPreferences>,
    ) -> Result<DictationContext, BackendError> {
        let revision = self.dictation_provider_revision();
        // Freeze data consent before any capture/configuration await. The
        // permission belongs to this request, not to mutable style preferences.
        let (preferences, document_permission) = self.preferences.capture_document_permission();
        let foreground_output = purpose == DictationContextPurpose::Dictation
            && options.insert_text
            && options.output_target == DictationOutputTarget::ForegroundApp;
        let input_app = if foreground_output {
            host_context.input_app()
        } else {
            None
        };
        let explicit_style = options
            .style_pack_id
            .as_deref()
            .filter(|id| !id.trim().is_empty());
        // Capture target metadata and optional AX context in parallel so slow UI
        // accessibility trees do not serialize ahead of microphone promotion.
        let allow_document_context = document_permission
            .as_ref()
            .is_some_and(|permit| permit.is_valid());
        let need_host_capture = options.front_app.is_none()
            || (preferences.cursor_context_enabled && options.cursor_context.is_none());
        let (input_location, document_context, host_capture) = tokio::join!(
            async {
                if foreground_output && preferences.cursor_context_enabled {
                    host_context.capture_input_location().await
                } else {
                    None
                }
            },
            async {
                if foreground_output && allow_document_context {
                    host_context.capture_document_context().await
                } else {
                    None
                }
            },
            async {
                if need_host_capture {
                    Some(host_context.capture(allow_document_context).await)
                } else {
                    None
                }
            },
        );
        let (mut assigned_ids, input_scene_prefix) = input_app
            .as_ref()
            .map(|app| self.app_styles.selection(app, input_location.as_deref()))
            .unwrap_or_else(|| {
                (
                    Vec::new(),
                    crate::app_style_routing::input_scene_prefix(
                        None,
                        None,
                        None,
                        None,
                        input_location.as_deref(),
                    ),
                )
            });
        // Caller-supplied app context preserves the existing manual-style fallback.
        // The actual target still supplies scene metadata independently of style routing.
        if explicit_style.is_some() || options.front_app.is_some() {
            assigned_ids.clear();
        }
        let active_id = explicit_style.unwrap_or(&preferences.active_style_pack_id);
        let (style_pack, polish_style, available_styles) = self.style_packs.capture_dictation_styles(
            assigned_ids.iter().map(String::as_str), active_id, &preferences.active_style_pack_id,
        )?;
        let mut captured_options = options.clone();
        if !allow_document_context {
            // This switch controls document text, including text supplied by
            // callers. Front-application metadata is still needed for history,
            // application-aware polish, and macOS Auto newline selection.
            captured_options.cursor_context = None;
        }
        if let Some(capture_result) = host_capture {
            match capture_result {
                Ok(capture) => {
                    captured_options.front_app = captured_options.front_app.or(capture.front_app);
                    if preferences.cursor_context_enabled {
                        captured_options.cursor_context =
                            captured_options.cursor_context.or(capture.cursor_context);
                    }
                }
                Err(error) => log::warn!("host context capture failed: {error}"),
            }
        }
        let options = &captured_options;
        let insertion_preferences = reservation_insertion_preferences.unwrap_or(&preferences);
        let insertion_policy =
            inserter.resolve_session_policy(insertion_preferences, options.front_app.as_deref());
        let hotwords = self.vocabulary.effective_phrases()?;
        let pipeline_mode = crate::shared_types::effective_pipeline_mode(
            preferences.multimodal_pipeline_enabled,
            preferences.pipeline_mode,
        );
        let traditional = pipeline_mode != crate::shared_types::PipelineMode::Multimodal;
        let warmed = (purpose == DictationContextPurpose::Dictation)
            .then(|| self.warmed_dictation_providers(revision))
            .flatten();
        let providers = match warmed {
            Some(providers) => providers,
            None => {
                self.resolve_dictation_providers(&preferences, purpose, pipeline_mode)
                    .await?
            }
        };
        let deferred_llm_error = providers.llm_error;
        let recent_history = if options.output_target == DictationOutputTarget::AskComposer
            || preferences.polish_context_window_minutes == 0
        {
            Vec::new()
        } else {
            match self
                .history
                .recent_within_minutes(preferences.polish_context_window_minutes)
            {
                Ok(sessions) => sessions,
                Err(error) => {
                    log::warn!(
                        "failed to capture polish history context; using a single turn: {error}"
                    );
                    Vec::new()
                }
            }
        };
        let mut context = DictationContext::capture_with_policy(
            &preferences,
            &style_pack,
            DictationProviderInvocations::new(providers.asr, providers.llm, providers.omni),
            hotwords,
            recent_history,
            options,
            crate::dictation_context::DictationCapturePolicy {
                profile: self.platform_profile(),
                insertion: insertion_policy,
                insertion_preferences,
            },
        );
        context.style_choices.automatic = style_pack;
        context.style_choices.polish = polish_style;
        context.style_choices.available = available_styles;
        if options.skip_auto_style {
            context = context.with_style_selection(DictationStyleSelection::SkipAuto)?;
        }
        context.polish.document_context = document_context;
        context.document_permission = document_permission;
        if foreground_output {
            context.polish.input_scene_prefix = Some(input_scene_prefix);
        }
        context.input_app = input_app;
        context.pipeline_mode = pipeline_mode;
        if purpose == DictationContextPurpose::Dictation
            && crate::channel_failover::eligible(&context)
            && (!preferences.asr_failover_channels.is_empty()
                || !preferences.llm_failover_channels.is_empty())
        {
            context.failover = crate::channel_failover::Plan::freeze(
                &self.deps.credential_store,
                &preferences,
                &context,
                revision,
                Arc::clone(&self.preferences_revision),
                Arc::clone(&self.provider_credentials_revision),
            )
            .await;
        }
        if purpose == DictationContextPurpose::Dictation
            && options.output_target != DictationOutputTarget::AskComposer
            && preferences.expression_learning_enabled
        {
            if let Ok(_guard) = self.settings_write_gate.try_lock() {
                if self.get_preferences().expression_learning_enabled {
                    if let Some(profile) = self
                        .expression_profile
                        .lock()
                        .ok()
                        .and_then(|profile| profile.clone())
                    {
                        match profile.stable_directions() {
                            Ok(directions) => {
                                if let Some(instructions) =
                                    crate::expression_observation::prompt_instructions(&directions)
                                {
                                    context = context.with_expression_instructions(instructions);
                                }
                            }
                            Err(error) => log::warn!("expression profile unavailable: {error}"),
                        }
                    }
                }
            }
        }
        // Issue #1032: when the LLM channel is not configured, mark the
        // session as eligible for the Raw fallback instead of dispatching a
        // polish request that cannot succeed. The context keeps its original
        // style until the destination is known, so a later Cloud Note or
        // translation choice can still take the polish path. A configured
        // channel whose call fails still takes the polish fallback path below.
        if purpose == DictationContextPurpose::Dictation
            && traditional
            && deferred_llm_error.is_none()
            && context.uses_llm_polisher()
            && !crate::cloud_providers::llm_channel_configured(
                self.deps.credential_store.as_ref(),
                &context.llm.provider_id,
                &context.llm.provider_type,
                context.llm.model.as_deref(),
            )
            .await
        {
            context = context.with_unconfigured_llm_raw();
        }
        // Pure local: recognition runs on this device and the polish channel
        // is turned off too — output the raw transcript instead of refusing to
        // start. The error is kept below for a later translation request.
        if purpose == DictationContextPurpose::Dictation
            && traditional
            && deferred_llm_error.is_some()
            && context.uses_llm_polisher()
            && crate::dictation_context::is_local_asr_provider(&context.asr.provider_type)
        {
            context = context.with_unconfigured_llm_raw();
        }
        if let Some(error) = deferred_llm_error {
            if purpose != DictationContextPurpose::Dictation || context.uses_llm_polisher() {
                return Err(error);
            }
            context.deferred_llm_error = Some(error);
        }
        context.correction_rules = self
            .correction_rules
            .list()?
            .into_iter()
            .filter(|rule| rule.enabled)
            .collect();
        // Must follow llm_channel_configured and every other capture await.
        // Retain the invalid token so a later grant cannot revive old data.
        context.discard_invalid_document_context();
        Ok(context)
    }

    pub(super) fn dictation_provider_revision(&self) -> (u64, u64) {
        (
            self.preferences_revision.load(Ordering::Acquire),
            self.provider_credentials_revision.load(Ordering::Acquire),
        )
    }

    pub(super) fn warmed_dictation_providers(
        &self,
        revision: (u64, u64),
    ) -> Option<ResolvedDictationProviders> {
        let warm = self.dictation_provider_warmth.lock().unwrap();
        let warm = warm.as_ref()?;
        (warm.revision == revision
            && self.dictation_provider_revision() == revision
            && warm.until > std::time::Instant::now())
        .then(|| warm.providers.clone())
        .flatten()
    }

    pub async fn warm_dictation_provider(self: &Arc<Self>) {
        let revision = self.dictation_provider_revision();
        let until = std::time::Instant::now() + DICTATION_PROVIDER_WARMTH;
        let (token, should_spawn_expiry) = {
            let mut warm = self.dictation_provider_warmth.lock().unwrap();
            if let Some(existing) = warm
                .as_mut()
                .filter(|warm| warm.revision == revision && warm.until > std::time::Instant::now())
            {
                existing.until = until;
                let spawn = !existing.expiry_task_active;
                if spawn {
                    existing.expiry_task_active = true;
                }
                drop(warm);
                if spawn {
                    self.expire_dictation_warmth();
                }
                return;
            }
            let token = Arc::new(());
            let expiry_task_active = warm
                .as_ref()
                .is_some_and(|existing| existing.expiry_task_active);
            *warm = Some(DictationProviderWarmth {
                token: token.clone(),
                revision,
                until,
                providers: None,
                expiry_task_active: true,
            });
            (token, !expiry_task_active)
        };
        if should_spawn_expiry {
            self.expire_dictation_warmth();
        }
        let preferences = self.get_preferences();
        let mode = crate::shared_types::effective_pipeline_mode(
            preferences.multimodal_pipeline_enabled,
            preferences.pipeline_mode,
        );
        let result = tokio::time::timeout(
            DICTATION_PROVIDER_WARMTH,
            self.resolve_dictation_providers(
                &preferences,
                DictationContextPurpose::Dictation,
                mode,
            ),
        )
        .await;
        let mut slot = self.dictation_provider_warmth.lock().unwrap();
        if slot
            .as_ref()
            .is_some_and(|warm| Arc::ptr_eq(&warm.token, &token))
        {
            match (result, self.dictation_provider_revision() == revision) {
                (Ok(Ok(providers)), true) => slot.as_mut().unwrap().providers = Some(providers),
                _ => {
                    slot.take();
                }
            }
        }
    }

    pub fn retain_dictation_warmth(self: &Arc<Self>) {
        let should_spawn = {
            let mut guard = self.dictation_provider_warmth.lock().unwrap();
            let Some(warm) = guard.as_mut() else {
                return;
            };
            let now = std::time::Instant::now();
            if warm.until <= now || warm.revision != self.dictation_provider_revision() {
                return;
            }
            warm.until = now + DICTATION_PROVIDER_WARMTH;
            if warm.expiry_task_active {
                false
            } else {
                warm.expiry_task_active = true;
                true
            }
        };
        if should_spawn {
            self.expire_dictation_warmth();
        }
    }

    pub(super) fn expire_dictation_warmth(self: &Arc<Self>) {
        let backend = Arc::downgrade(self);
        self.deps.task_spawner.spawn(Box::pin(async move {
            loop {
                let next_until = {
                    let Some(backend) = backend.upgrade() else {
                        return;
                    };
                    let mut warm = backend.dictation_provider_warmth.lock().unwrap();
                    let Some(entry) = warm.as_mut() else {
                        return;
                    };
                    let now = std::time::Instant::now();
                    if entry.until <= now {
                        warm.take();
                        return;
                    }
                    entry.until
                };
                tokio::time::sleep_until(next_until.into()).await;
            }
        }));
    }

    pub(super) async fn resolve_dictation_providers(
        &self,
        preferences: &crate::UserPreferences,
        purpose: DictationContextPurpose,
        mode: crate::shared_types::PipelineMode,
    ) -> Result<ResolvedDictationProviders, BackendError> {
        use crate::{dictation_context::ProviderInvocation, shared_types::PipelineMode};
        let traditional = mode != PipelineMode::Multimodal;
        let asr = if traditional && purpose != DictationContextPurpose::QaText {
            self.resolve_dictation_asr_provider(preferences).await?
        } else {
            ProviderInvocation::for_provider(&preferences.active_asr_provider)
        };
        let omni = if traditional {
            ProviderInvocation::for_provider(&preferences.active_omni_provider)
        } else {
            self.resolve_session_provider(ProviderSlot::Omni, &preferences.active_omni_provider)
                .await?
        };
        let qa_uses_text_provider = matches!(
            purpose,
            DictationContextPurpose::QaText | DictationContextPurpose::QaVoice
        ) && crate::provider_rules::omni_uses_text_provider_for_auxiliary(
            &omni.provider_type,
        );
        let mut llm_error = None;
        let llm = if mode == PipelineMode::Deepseek {
            crate::deepseek_suite::invocation(false)
        } else if (traditional || qa_uses_text_provider)
            && purpose != DictationContextPurpose::AuxiliaryVoice
        {
            match self
                .resolve_session_provider(ProviderSlot::Llm, &preferences.active_llm_provider)
                .await
            {
                Ok(provider) => provider,
                Err(error) => {
                    llm_error = Some(error);
                    ProviderInvocation::for_provider(&preferences.active_llm_provider)
                }
            }
        } else {
            ProviderInvocation::for_provider(&preferences.active_llm_provider)
        };
        Ok(ResolvedDictationProviders {
            asr,
            llm,
            omni,
            llm_error,
        })
    }

    pub(super) async fn resolve_session_provider(
        &self,
        slot: ProviderSlot,
        preference_fallback: &str,
    ) -> Result<crate::dictation_context::ProviderInvocation, BackendError> {
        crate::provider_resolution::resolve_session_provider(
            &self.deps.credential_store,
            slot,
            preference_fallback,
        )
        .await
    }

    pub(super) fn mark_dictation_failed(&self, session_id: SessionId, error: &BackendError) {
        // 诊断：失败只写 errorCode 时无法定位是录音停止、转写还是插入哪一步出的错。
        log::warn!(
            "[dictation] session {} failed: code={:?} message={}",
            session_id,
            error.code,
            error.message
        );
        let mut state = self.state.write().expect("backend state lock poisoned");
        state.retire_dictation_style(session_id);
        let Some(snapshot) = state.session_mut(session_id) else {
            return;
        };
        snapshot.phase = DictationPhase::Failed;
        snapshot.message = Some(
            if error.message == "transcription provider returned an empty transcript" {
                "empty_transcript".to_string()
            } else if error.code == BackendErrorCode::InvalidState && error.is_target_unavailable()
            {
                "input_target_changed".to_string()
            } else {
                format!("{:?}", error.code)
            },
        );
        self.main_dictation_trace.record(
            session_id,
            format_args!("stage=terminal phase=failed code={:?}", error.code),
        );
        let snapshot = state.session(session_id).unwrap().clone();
        self.events.publish(
            Some(session_id),
            BackendEventKind::DictationStateChanged(snapshot),
        );
        self.phase_changed.notify_waiters();
    }
}
