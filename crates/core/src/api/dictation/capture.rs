//! Capture reservations, startup and provisional audio ownership.

use super::*;

impl OpenLessBackend {
    async fn arm_reserved_audio_capture(
        &self,
        press: Option<(u64, std::time::Instant)>,
        audio_source: DictationAudioSource,
        resources: Arc<crate::voice_session::VoiceResourceHold>,
    ) -> Result<Option<ReservedCapture>, BackendError> {
        let Some((press_id, pressed_at)) = press else {
            return Ok(None);
        };
        if audio_source != DictationAudioSource::Microphone || resources.cancel.is_cancelled() {
            return Ok(None);
        }
        let preferences = self.get_preferences();
        let feedback = crate::CaptureFeedback::microphone(
            preferences.audio_cue_on_record,
            preferences.mute_during_recording,
        );
        if !feedback.allows_early_capture(preferences.low_latency_dictation_enabled) {
            return Ok(None);
        }
        let request = CaptureStartRequest {
            press_id,
            pressed_at,
            microphone_device_name: (!preferences.microphone_device_name.trim().is_empty())
                .then(|| preferences.microphone_device_name.clone()),
            smart_microphone: crate::audio::SmartMicConfig {
                enabled: preferences.smart_microphone_enabled,
                excluded_devices: preferences.smart_microphone_excluded_devices.clone(),
            },
            low_latency: preferences.low_latency_dictation_enabled,
            pre_roll_ms: 2_000,
            audio_processing: crate::audio::AudioProcessingConfig {
                enhancement_enabled: preferences.audio_enhancement_enabled,
                echo_cancellation_enabled: preferences.echo_cancellation_enabled,
                dsp: preferences.audio_dsp,
            },
        };
        let engine = Arc::clone(&self.deps.dictation_engine);
        // The reservation already owns the microphone. A late native open
        // must retain that hold even if the caller drops its start future.
        let armed = crate::api::voice::own_voice_start(
            &self.deps.task_spawner,
            Arc::clone(&resources),
            Box::pin(async move {
                tokio::task::spawn_blocking(move || engine.arm_audio_capture(request))
                    .await
                    .map_err(|error| {
                        BackendError::new(BackendErrorCode::Internal, error.to_string())
                    })?
            }),
            |capture| capture.discard(),
        );
        match armed.await {
            Ok(capture) => Ok(Some(self.reserve_capture(capture, resources))),
            Err(error) if error.code == BackendErrorCode::PermissionDenied => {
                if !resources.cancel.is_cancelled() {
                    self.guide_microphone_access();
                }
                Err(error)
            }
            Err(error)
                if matches!(
                    error.code,
                    BackendErrorCode::Unsupported | BackendErrorCode::Cancelled
                ) =>
            {
                Ok(None)
            }
            Err(error) => {
                log::warn!("provisional dictation capture unavailable: {error}");
                Ok(None)
            }
        }
    }

    fn reserve_capture(
        &self,
        capture: Box<dyn PendingAudioCapture>,
        resources: Arc<crate::voice_session::VoiceResourceHold>,
    ) -> ReservedCapture {
        ReservedCapture {
            capture: Some(capture),
            resources,
            spawner: Arc::clone(&self.deps.task_spawner),
        }
    }

    fn take_pending_audio_capture(
        &self,
        key: PendingAudioCaptureKey,
    ) -> Option<Box<dyn PendingAudioCapture>> {
        self.pending_audio_captures
            .lock()
            .expect("pending audio capture lock poisoned")
            .remove(&key)
    }

    pub(in crate::api) async fn discard_pending_audio_capture(
        &self,
        key: PendingAudioCaptureKey,
    ) -> Result<(), BackendError> {
        let capture = self.take_pending_audio_capture(key);
        match capture {
            Some(capture) => capture.discard().await,
            None => Ok(()),
        }
    }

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

    pub(in crate::api) fn reserve_dictation_session(
        &self,
        options: &DictationStartOptions,
        capture_key: Option<PendingAudioCaptureKey>,
    ) -> Result<DictationReservation, BackendError> {
        self.reserve_dictation_session_with_id(SessionId::new(), options, capture_key)
    }

    fn reserve_dictation_session_with_id(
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
        let mut destination = DictationDestination {
            preferences: options
                .insert_text
                .then(|| Box::new(self.get_preferences())),
            target: crate::ports::CapturedTextTarget {
                inserter: Arc::clone(&self.deps.text_inserter),
                host_context: Arc::clone(&self.deps.services.host_context),
            },
        };
        // Public reservation observers must see the captured destination. The
        // physical key route freezes it off the input thread, before feedback.
        if !matches!(capture_key, Some(PendingAudioCaptureKey::Hotkey(_))) {
            destination = destination.freeze(session_id);
            self.disarm_edit_observation();
        }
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
        let pending_capture = capture_key
            .and_then(|key| self.take_pending_audio_capture(key))
            .map(|capture| self.reserve_capture(capture, Arc::clone(&starting_resources)));
        let capture_generation = pending_capture
            .as_ref()
            .map(|_| capture_generation.expect("capture key was checked"));
        Ok(DictationReservation {
            session_id,
            resources: starting_resources,
            destination,
            capture_generation,
            hotkey_press: None,
            feedback_requested: false,
            pending_capture,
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
        self.start_dictation_with_translation_target_and_observer(options, target_language, |_| {
            Ok(())
        })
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
        let reservation = self.reserve_dictation_session(&options, None)?;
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
            let _ = self.cancel_dictation(Some(session_id)).await;
            return Err(error);
        }
        self.start_reserved_dictation_policy(reservation, options, None, target_language)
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
        let reservation = self.reserve_dictation_session(&options, None)?;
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
            // Core owns cleanup/lease retirement. If another path already
            // cancelled this identity, the session-bound request cannot touch it.
            let _ = self.cancel_dictation(Some(session_id)).await;
            return Err(error);
        }
        self.start_reserved_dictation(reservation, options).await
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
        let reservation = self.reserve_dictation_session_with_id(session_id, &options, None)?;
        if !is_current() {
            let _ = self.cancel_dictation(Some(session_id)).await;
            return Err(VoiceCaptureLifecycle::cancelled_error());
        }
        self.start_reserved_dictation(reservation, options).await
    }

    /// A terminal owns the session before feedback starts. Disconnects
    /// cancel only that reservation, even during device or provider startup.
    pub async fn start_terminal_dictation(
        &self,
        mut options: DictationStartOptions,
        cues: bool,
        disconnected: impl std::future::Future<Output = ()>,
    ) -> Result<SessionId, BackendError> {
        options.insert_text = false;
        let reservation = self.reserve_dictation_session(&options, None)?;
        let id = reservation.session_id;
        let cue = if cues {
            crate::StartCue::Required
        } else {
            crate::StartCue::Off
        };
        tokio::select! {
            biased;
            _ = disconnected => {
                let _ = self.cancel_dictation(Some(id)).await;
                Err(BackendError::new(BackendErrorCode::Cancelled, "terminal client disconnected"))
            }
            result = self.start_reserved_dictation_policy(reservation, options, Some(cue), None) => result,
        }
    }

    pub(in crate::api) async fn start_reserved_dictation(
        &self,
        reservation: DictationReservation,
        options: DictationStartOptions,
    ) -> Result<SessionId, BackendError> {
        self.start_reserved_dictation_policy(reservation, options, None, None)
            .await
    }

    pub(in crate::api) fn request_recording_feedback(
        &self,
        id: SessionId,
    ) -> Result<(), BackendError> {
        let result = {
            let state = self.state.read().expect("backend state lock poisoned");
            if state.dictation.session_id != Some(id)
                || state.dictation.phase != DictationPhase::Starting
            {
                return Err(VoiceCaptureLifecycle::cancelled_error());
            }
            self.deps
                .host_actions
                .request(HostAction::ShowDictationFeedback)
        };
        if let Err(error) = result {
            self.mark_dictation_failed(id, &error);
            self.reset_dictation_session(id);
            return Err(error);
        }
        self.main_dictation_trace
            .record(id, format_args!("stage=feedback_requested"));
        Ok(())
    }

    async fn authorize_dictation_microphone(
        &self,
        id: SessionId,
        source: DictationAudioSource,
        resources: &crate::voice_session::VoiceResourceHold,
    ) -> Result<(), BackendError> {
        let permission = self.authorize_voice_capture(source, resources);
        tokio::pin!(permission);
        if let std::task::Poll::Ready(result) = futures_util::poll!(permission.as_mut()) {
            return result;
        }
        {
            let mut state = self.state.write().expect("backend state lock poisoned");
            if state.dictation.session_id != Some(id)
                || state.dictation.phase != DictationPhase::Starting
            {
                return Err(VoiceCaptureLifecycle::cancelled_error());
            }
            state.microphone_authorization = Some(resources.cancel.clone());
            self.phase_changed.notify_waiters();
        }
        let result = permission.await;
        let mut state = self.state.write().expect("backend state lock poisoned");
        if state.dictation.session_id == Some(id) {
            state.microphone_authorization = None;
        }
        if resources.cancel.is_cancelled() {
            return Err(VoiceCaptureLifecycle::cancelled_error());
        }
        result
    }

    async fn start_reserved_dictation_policy(
        &self,
        reservation: DictationReservation,
        options: DictationStartOptions,
        terminal_cue: Option<crate::StartCue>,
        session_translation_target: Option<String>,
    ) -> Result<SessionId, BackendError> {
        let DictationReservation {
            session_id,
            resources: starting_resources,
            destination:
                DictationDestination {
                    target:
                        crate::ports::CapturedTextTarget {
                            inserter,
                            host_context,
                        },
                    preferences: insertion_preferences,
                },
            mut capture_generation,
            hotkey_press,
            feedback_requested,
            mut pending_capture,
        } = reservation;
        if options.output_target == DictationOutputTarget::CloudNote {
            if let Err(error) = self.set_dictation_cloud_note(session_id, true) {
                self.reset_dictation_session(session_id);
                return Err(error);
            }
        }
        if !feedback_requested {
            self.request_recording_feedback(session_id)?;
        }
        if let Err(error) = self
            .authorize_dictation_microphone(session_id, options.audio_source, &starting_resources)
            .await
        {
            if !starting_resources.cancel.is_cancelled()
                && self.mark_dictation_failed(session_id, &error)
            {
                let _ = self.hide_dictation_feedback(session_id);
                self.reset_dictation_session(session_id);
            }
            return Err(error);
        }
        self.main_dictation_trace
            .record(session_id, format_args!("stage=permission_ready"));
        // Publish Starting and request the pill before opening a device.
        // Fixed destinations have already been bound on the foreground worker.
        let arm = self.arm_reserved_audio_capture(
            hotkey_press,
            options.audio_source,
            Arc::clone(&starting_resources),
        );
        let context = self.capture_dictation_context_with_host(
            &options,
            DictationContextPurpose::Dictation,
            if options.output_target == DictationOutputTarget::AskComposer {
                &crate::ports::NoopHostContextAdapter
            } else {
                host_context.as_ref()
            },
            inserter.as_ref(),
            insertion_preferences.as_deref(),
        );
        // Dropping the join discards even an already-ready arm while context
        // is pending. An in-flight native open is owned by own_voice_start.
        let captured = tokio::select! {
            biased;
            _ = starting_resources.cancel.cancelled() => return Err(VoiceCaptureLifecycle::cancelled_error()),
            pair = async { tokio::try_join!(arm, context) } => pair,
        };
        let context = match captured {
            Ok((armed, mut context)) => {
                if let Some(capture) = armed {
                    capture_generation = hotkey_press.map(|(press_id, _)| press_id);
                    pending_capture = Some(capture);
                }
                if let Some(cue) = terminal_cue {
                    context.recording.silence_after_ms = Some(15_000);
                    if context.audio_source == DictationAudioSource::Microphone {
                        context.recording.feedback.cue = cue;
                    }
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
        self.main_dictation_trace
            .record(session_id, format_args!("stage=context_ready"));
        let context = {
            let mut state = self.state.write().expect("backend state lock poisoned");
            if let Err(error) = ensure_running(&state) {
                self.voice_sessions.release(session_id);
                return Err(error);
            }
            if state.dictation.session_id != Some(session_id)
                || state.dictation.phase != DictationPhase::Starting
            {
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
                    Arc::new(context.with_style_selection(selection)?)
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
            state.dictation.skip_auto_style =
                context.style_choices.selection != DictationStyleSelection::Automatic;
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
                        if !self.mark_dictation_failed(session_id, &error) {
                            return Err(VoiceCaptureLifecycle::cancelled_error());
                        }
                        self.persist_failed_dictation(
                            &context,
                            session_id,
                            FailedDictation {
                                error_code: insertion_failure_code(&error),
                                has_audio_recording: Some(false),
                                ..Default::default()
                            },
                        );
                        let _ = self.hide_dictation_feedback(session_id);
                        self.reset_dictation_session(session_id);
                        return Err(error);
                    }
                }
            }
        }
        if context.output_target != DictationOutputTarget::ForegroundApp {
            self.persist_recording_started_if_starting(
                Arc::clone(&context),
                session_id,
                Arc::clone(&starting_resources),
            )
            .await?;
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
                    return Err(VoiceCaptureLifecycle::cancelled_error());
                }
                let result = match pending_capture.take() {
                    Some(capture) => {
                        engine
                            .start_with_audio_capture(
                                session_id,
                                engine_context,
                                progress,
                                capture.claim(),
                            )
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
                if !self.mark_dictation_failed(session_id, &error) {
                    return Err(VoiceCaptureLifecycle::cancelled_error());
                }
                self.persist_failed_dictation(
                    &context,
                    session_id,
                    FailedDictation {
                        error_code: "transcribeFailed",
                        has_audio_recording: Some(false),
                        provider_failure: error.provider_failure(),
                        ..Default::default()
                    },
                );
            } else {
                self.reconcile_aborted_recording_draft(session_id, &context)
                    .await;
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
            self.reconcile_aborted_recording_draft(session_id, &context)
                .await;
            self.cleanup_cloud_note(session_id, true)?;
            return Err(BackendError::new(
                BackendErrorCode::Cancelled,
                "dictation session was cancelled while the engine was starting",
            ));
        }
        Ok(session_id)
    }
}
