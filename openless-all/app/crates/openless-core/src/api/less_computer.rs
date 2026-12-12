use super::*;

impl OpenLessBackend {
    /// Reserve one Less Computer voice-capture session before a host starts
    /// its recorder/native ASR resources.
    ///
    /// Core owns the session lease and cancellation identity; the host owns
    /// only the platform capture handles.  The same `session_id` must later be
    /// passed to [`Self::submit_less_computer_with_session`], or released with
    /// [`Self::abort_less_computer_capture`].
    pub fn begin_less_computer_capture(&self, session_id: SessionId) -> Result<(), BackendError> {
        let _runtime = self.runtime_start_work.acquire()?;
        if !self.get_preferences().less_computer_available() {
            return Err(BackendError::new(
                BackendErrorCode::PermissionDenied,
                "Less Computer is disabled",
            )
            .retryable(false));
        }
        let dictation_phase = self.snapshot().dictation.phase;
        if dictation_phase != DictationPhase::Idle {
            return Err(BackendError::new(
                BackendErrorCode::Busy,
                "dictation is already active",
            ));
        }
        self.deps.services.less_computer.begin_capture(session_id)
    }

    /// Require this device's explicit opt-in for unfinished features.
    pub fn ensure_testing_features_enabled(&self) -> Result<(), BackendError> {
        crate::settings::ensure_testing_features_enabled(&self.get_preferences())
    }

    /// Return the current Less Computer capture/run session, if any.
    pub fn less_computer_active_session(&self) -> Option<SessionId> {
        self.deps.services.less_computer.active_session()
    }

    #[cfg(any(test, feature = "test-filesystem"))]
    pub fn voice_sessions_idle_for_test(&self) -> bool {
        self.voice_sessions.runtime_restore_idle()
    }

    /// A host capture is invalid after cancellation, release, replacement or
    /// promotion to an Agent run; only its matching live capture may continue.
    pub fn less_computer_capture_cancelled(&self, session_id: SessionId) -> bool {
        self.deps
            .services
            .less_computer
            .capture_cancelled(session_id)
    }

    /// Release a capture lease that did not reach Agent submission.
    pub fn abort_less_computer_capture(&self, session_id: SessionId) -> Result<(), BackendError> {
        self.deps.services.less_computer.abort_capture(session_id)
    }

    /// Start a Core-owned voice session. The host only needs to feed PCM and
    /// call `finish`/`cancel`; all provider and Agent policy is snapshotted here.
    pub async fn start_less_computer_voice(
        &self,
        session_id: SessionId,
        recording_control: Arc<dyn crate::ports::RecordingControlSink>,
    ) -> Result<LessComputerVoiceSession, BackendError> {
        self.start_less_computer_voice_with(
            session_id,
            recording_control,
            LessComputerVoiceOptions::default(),
        )
        .await
    }

    /// Same as [`Self::start_less_computer_voice`], with an explicit delivery
    /// mode and start-error surface (panel requests report errors inline).
    pub async fn start_less_computer_voice_with(
        &self,
        session_id: SessionId,
        recording_control: Arc<dyn crate::ports::RecordingControlSink>,
        options: LessComputerVoiceOptions,
    ) -> Result<LessComputerVoiceSession, BackendError> {
        let _runtime = self.runtime_start_work.acquire()?;
        let preferences = self.get_preferences();
        if !preferences.less_computer_available() {
            return Err(BackendError::new(
                BackendErrorCode::PermissionDenied,
                "Less Computer is disabled",
            )
            .retryable(false));
        }
        if self.snapshot().dictation.phase != DictationPhase::Idle {
            return Err(BackendError::new(
                BackendErrorCode::Busy,
                "dictation is already active",
            ));
        }
        self.deps.services.less_computer.begin_capture(session_id)?;
        let resources = self.voice_sessions.hold_resources(session_id)?;
        let feedback = Arc::new(LessVoiceFeedback::new(
            self.event_publisher(),
            session_id,
            options.mode,
            crate::events::LessComputerVoicePhase::Starting,
        ));
        feedback.phase(crate::events::LessComputerVoicePhase::Starting);
        let feedback_guard = LessVoiceFeedbackGuard(Arc::clone(&feedback));
        let result = async {
            // Reserve before the first await so Esc can revoke even a cold start.
            let ensure_capture = || {
                if self.less_computer_capture_cancelled(session_id) {
                    let _ = self.deps.services.less_computer.abort_capture(session_id);
                    return Err(BackendError::new(
                        BackendErrorCode::Cancelled,
                        "Less Computer voice session was cancelled while starting",
                    ));
                }
                Ok(())
            };
            let qa = self.deps.services.qa.snapshot().await;
            ensure_capture()?;
            if qa.is_ok_and(|snapshot| {
                matches!(
                    snapshot.phase,
                    crate::domains::QaPhase::Recording
                        | crate::domains::QaPhase::Thinking
                        | crate::domains::QaPhase::AwaitingApproval
                )
            }) {
                let _ = self.deps.services.less_computer.abort_capture(session_id);
                return Err(BackendError::new(
                    BackendErrorCode::Busy,
                    "QA voice session is already active",
                ));
            }
            let selection_voice = self.deps.services.selection_voice.snapshot().await;
            ensure_capture()?;
            if selection_voice.is_ok_and(|snapshot| {
                matches!(
                    snapshot.phase,
                    crate::domains::SelectionVoicePhase::Recording
                        | crate::domains::SelectionVoicePhase::Processing
                        | crate::domains::SelectionVoicePhase::AwaitingIntent
                        | crate::domains::SelectionVoicePhase::Applying
                )
            }) {
                let _ = self.deps.services.less_computer.abort_capture(session_id);
                return Err(BackendError::new(
                    BackendErrorCode::Busy,
                    "selection voice session is already active",
                ));
            }
            if let Err(error) = self.deps.host_actions.request(HostAction::ShowLessComputer) {
                let _ = self.deps.services.less_computer.abort_capture(session_id);
                return Err(error);
            }
            let context = match self
                .capture_dictation_context(
                    &DictationStartOptions::default(),
                    DictationContextPurpose::AuxiliaryVoice,
                )
                .await
            {
                Ok(context) => Arc::new(context),
                Err(error) => {
                    let _ = self.deps.services.less_computer.abort_capture(session_id);
                    return Err(error);
                }
            };
            ensure_capture()?;
            let partials = Arc::new(VoiceTranscriptSink {
                publisher: self.event_publisher(),
                session_id,
                transcript: Mutex::new(crate::types::TranscriptAccumulator::default()),
                feedback: Some(Arc::clone(&feedback)),
            });
            let started_at = std::time::Instant::now();
            let recording_progress = Arc::new(LessComputerRecordingProgress {
                session_id,
                less_computer: Arc::clone(&self.deps.services.less_computer),
                control: recording_control,
                task_spawner: Arc::clone(&self.deps.task_spawner),
                started_at,
                silence: Mutex::new(context.recording.silence_after_ms.map(|silence_ms| {
                    crate::silence_auto_stop::SilenceAutoStop::new(
                        std::time::Duration::from_millis(silence_ms),
                        started_at,
                    )
                })),
                feedback: Arc::clone(&feedback),
            });
            let omni_finish = AuxiliaryOmniFinish {
                credentials: Arc::clone(&self.deps.credential_store),
                context: Arc::clone(&context),
                system_prompt: crate::prompts::auxiliary_voice_omni_instruction_prompt(),
            };
            let (transcription, recording, pcm, omni) = if context.pipeline_mode
                == crate::shared_types::PipelineMode::Multimodal
            {
                let audio_capture = own_voice_start(
                    &self.deps.task_spawner,
                    Arc::clone(&resources),
                    self.deps.dictation_engine.start_audio_capture(
                        session_id,
                        Arc::clone(&context),
                        Arc::clone(&recording_progress)
                            as Arc<dyn crate::ports::RecordingProgressSink>,
                        resources.cancel.clone(),
                    ),
                    |capture| {
                        Box::pin(async move { stop_and_discard_recording(capture.recording).await })
                    },
                )
                .await;
                match audio_capture {
                    Ok(capture) => (
                        None,
                        Some(capture.recording),
                        Some(capture.pcm),
                        Some(omni_finish),
                    ),
                    Err(error) if error.code == BackendErrorCode::Unsupported => {
                        // Host/external PCM feed path (same seam as ASR Unsupported).
                        ensure_capture()?;
                        (
                            None,
                            None,
                            Some(Arc::new(CapturedPcm::default())),
                            Some(omni_finish),
                        )
                    }
                    Err(error) => {
                        let _ = self.deps.services.less_computer.abort_capture(session_id);
                        return Err(error);
                    }
                }
            } else {
                let voice_capture = own_voice_start(
                    &self.deps.task_spawner,
                    Arc::clone(&resources),
                    self.deps.dictation_engine.start_voice_capture(
                        session_id,
                        Arc::clone(&context),
                        Arc::clone(&partials) as Arc<dyn TextStreamSink>,
                        Arc::clone(&recording_progress)
                            as Arc<dyn crate::ports::RecordingProgressSink>,
                        resources.cancel.clone(),
                    ),
                    discard_voice_capture,
                )
                .await;
                match voice_capture {
                    Ok(capture) => (
                        Some(capture.transcription),
                        Some(capture.recording),
                        None,
                        None,
                    ),
                    Err(error) if error.code == BackendErrorCode::Unsupported => {
                        ensure_capture()?;
                        match own_voice_start(
                            &self.deps.task_spawner,
                            Arc::clone(&resources),
                            Arc::clone(&self.deps.dictation_engine)
                                .start_transcription_with_progress(
                                    Arc::clone(&self.deps.task_spawner),
                                    session_id,
                                    Arc::clone(&context),
                                    Arc::clone(&partials) as Arc<dyn TextStreamSink>,
                                    Arc::clone(&recording_progress)
                                        as Arc<dyn crate::ports::RecordingProgressSink>,
                                ),
                            |transcription| transcription.cancel(),
                        )
                        .await
                        {
                            Ok(session) => (Some(session), None, None, None),
                            Err(error) => {
                                let _ = self.deps.services.less_computer.abort_capture(session_id);
                                return Err(error);
                            }
                        }
                    }
                    Err(error) => {
                        let _ = self.deps.services.less_computer.abort_capture(session_id);
                        return Err(error);
                    }
                }
            };
            let request = if self.less_computer_capture_cancelled(session_id) {
                Err(BackendError::new(
                    BackendErrorCode::Cancelled,
                    "Less Computer voice session was cancelled while starting",
                ))
            } else {
                self.build_less_computer_request(session_id, String::new(), &preferences)
            };
            let request = match request {
                Ok(request) => request,
                Err(error) => {
                    let less_computer = Arc::clone(&self.deps.services.less_computer);
                    let transcription = transcription.clone();
                    let _ = own_voice_effect(
                        &self.deps.task_spawner,
                        Box::pin(async move {
                            let _resources = resources;
                            if let Some(recording) = recording {
                                let _ = recording.stop().await;
                            }
                            if let Some(transcription) = transcription {
                                let _ = transcription.cancel().await;
                            }
                            less_computer.abort_capture(session_id)
                        }),
                    )
                    .await;
                    return Err(error);
                }
            };
            let control = Arc::new(VoiceCaptureControl {
                transcription,
                pcm,
                omni,
                recording: Mutex::new(recording),
                closed: std::sync::atomic::AtomicBool::new(false),
                resources: Mutex::new(Some(resources)),
                task_spawner: Arc::clone(&self.deps.task_spawner),
                feedback: Mutex::new(Some(feedback_guard)),
            });
            self.less_computer_voice_controls
                .lock()
                .expect("voice control lock poisoned")
                .insert(session_id, Arc::clone(&control));
            if let Err(error) = ensure_capture() {
                let _guard = VoiceControlGuard {
                    session_id,
                    control: Arc::clone(&control),
                    controls: Arc::clone(&self.less_computer_voice_controls),
                };
                let _ = control.cancel_resources().await;
                return Err(error);
            }
            Ok(LessComputerVoiceSession {
                session_id,
                control,
                controls: Arc::clone(&self.less_computer_voice_controls),
                less_computer: Arc::clone(&self.deps.services.less_computer),
                request,
                partials,
                archive_successful_recording: context.recording.archive_successful_recording,
                mode: options.mode,
                feedback: Arc::clone(&feedback),
            })
        }
        .await;
        if let Err(error) = &result {
            if options.publish_start_error && error.code != BackendErrorCode::Cancelled {
                self.event_publisher().publish(
                    Some(session_id),
                    BackendEventKind::LessComputerEvent(crate::events::LessComputerEvent {
                        seq: None,
                        kind: crate::events::LessComputerEventKind::Error {
                            message: error.message.clone(),
                        },
                    }),
                );
            }
        }
        result
    }

    pub async fn start_selection_voice_capture(
        &self,
        session_id: SessionId,
        control: Arc<dyn crate::ports::RecordingControlSink>,
    ) -> Result<VoiceTranscriptionSession, BackendError> {
        let resources = self.voice_sessions.hold_resources(session_id)?;
        self.deps
            .services
            .selection_voice
            .bind_recording_control(session_id, Arc::clone(&control))?;
        if self.snapshot().dictation.phase != DictationPhase::Idle
            || self.less_computer_active_session().is_some()
        {
            return Err(BackendError::new(
                BackendErrorCode::Busy,
                "another voice session is already active",
            ));
        }
        let snapshot = self.deps.services.selection_voice.snapshot().await?;
        if snapshot.session_id != Some(session_id)
            || snapshot.phase != crate::domains::SelectionVoicePhase::Recording
        {
            return Err(BackendError::new(
                BackendErrorCode::InvalidState,
                "selection voice session is not recording",
            ));
        }
        let mut context = self
            .capture_dictation_context(
                &DictationStartOptions::default(),
                DictationContextPurpose::AuxiliaryVoice,
            )
            .await?;
        context.recording.archive_enabled = false;
        let context = Arc::new(context);
        let started_at = std::time::Instant::now();
        let silence = context.recording.silence_after_ms.map(|silence_ms| {
            crate::silence_auto_stop::SilenceAutoStop::new(
                std::time::Duration::from_millis(silence_ms),
                started_at,
            )
        });
        let partials = Arc::new(VoiceTranscriptSink {
            publisher: self.event_publisher(),
            session_id,
            transcript: Mutex::new(crate::types::TranscriptAccumulator::default()),
            feedback: None,
        });
        let recording_progress = Arc::new(SelectionVoiceRecordingProgress {
            events: self.event_publisher(),
            session_id,
            selection_voice: Arc::clone(&self.deps.services.selection_voice),
            control,
            task_spawner: Arc::clone(&self.deps.task_spawner),
            started_at,
            silence: Mutex::new(silence),
        });
        if context.pipeline_mode == crate::shared_types::PipelineMode::Multimodal {
            let capture = own_voice_start(
                &self.deps.task_spawner,
                Arc::clone(&resources),
                self.deps.dictation_engine.start_audio_capture(
                    session_id,
                    Arc::clone(&context),
                    Arc::clone(&recording_progress) as Arc<dyn crate::ports::RecordingProgressSink>,
                    resources.cancel.clone(),
                ),
                |capture| {
                    Box::pin(async move { stop_and_discard_recording(capture.recording).await })
                },
            )
            .await?;
            Ok(VoiceTranscriptionSession {
                session_id,
                transcription: None,
                pcm: Some(capture.pcm),
                omni: Some(AuxiliaryOmniFinish {
                    credentials: Arc::clone(&self.deps.credential_store),
                    context,
                    system_prompt: crate::prompts::auxiliary_voice_omni_instruction_prompt(),
                }),
                recording: Mutex::new(Some(capture.recording)),
                partials,
                lifecycle: Arc::new(VoiceCaptureLifecycle::with_resources(resources)),
                task_spawner: Arc::clone(&self.deps.task_spawner),
            })
        } else {
            let capture = own_voice_start(
                &self.deps.task_spawner,
                Arc::clone(&resources),
                self.deps.dictation_engine.start_voice_capture(
                    session_id,
                    Arc::clone(&context),
                    Arc::clone(&partials) as Arc<dyn TextStreamSink>,
                    Arc::clone(&recording_progress) as Arc<dyn crate::ports::RecordingProgressSink>,
                    resources.cancel.clone(),
                ),
                discard_voice_capture,
            )
            .await?;
            Ok(VoiceTranscriptionSession {
                session_id,
                transcription: Some(capture.transcription),
                pcm: None,
                omni: None,
                recording: Mutex::new(Some(capture.recording)),
                partials,
                lifecycle: Arc::new(VoiceCaptureLifecycle::with_resources(resources)),
                task_spawner: Arc::clone(&self.deps.task_spawner),
            })
        }
    }

    #[doc(hidden)]
    pub async fn start_qa_voice_capture(
        &self,
        session_id: SessionId,
        options: DictationStartOptions,
        progress: Arc<dyn crate::ports::RecordingProgressSink>,
    ) -> Result<QaVoiceCaptureSession, BackendError> {
        let resources = self.voice_sessions.hold_resources(session_id)?;
        let mut context = self
            .capture_dictation_context(&options, DictationContextPurpose::QaVoice)
            .await?;
        // QA audio is private and memory-only in both ASR and Omni modes,
        // independent of the main dictation debug-recording preference.
        context.recording.archive_enabled = false;
        let context = Arc::new(context);
        let started_at = std::time::Instant::now();
        let recording_progress = Arc::new(QaRecordingProgress {
            session_id,
            qa: Arc::clone(&self.deps.services.qa),
            progress,
            task_spawner: Arc::clone(&self.deps.task_spawner),
            started_at,
            silence: Mutex::new(context.recording.silence_after_ms.map(|silence_ms| {
                crate::silence_auto_stop::SilenceAutoStop::new(
                    std::time::Duration::from_millis(silence_ms),
                    started_at,
                )
            })),
            terminal: Mutex::new(QaRecordingTerminalState::default()),
        });
        let progress =
            Arc::clone(&recording_progress) as Arc<dyn crate::ports::RecordingProgressSink>;
        if context.pipeline_mode == crate::shared_types::PipelineMode::Multimodal {
            let capture = own_voice_start(
                &self.deps.task_spawner,
                Arc::clone(&resources),
                self.deps.dictation_engine.start_audio_capture(
                    session_id,
                    Arc::clone(&context),
                    progress,
                    resources.cancel.clone(),
                ),
                |capture| {
                    Box::pin(async move { stop_and_discard_recording(capture.recording).await })
                },
            )
            .await?;
            Ok(QaVoiceCaptureSession {
                context,
                recording: Mutex::new(Some(capture.recording)),
                transcription: None,
                pcm: Some(capture.pcm),
                recording_progress,
                lifecycle: Arc::new(VoiceCaptureLifecycle::with_resources(resources)),
                task_spawner: Arc::clone(&self.deps.task_spawner),
            })
        } else {
            let capture = own_voice_start(
                &self.deps.task_spawner,
                Arc::clone(&resources),
                self.deps.dictation_engine.start_voice_capture(
                    session_id,
                    Arc::clone(&context),
                    Arc::new(DiscardTextStream),
                    progress,
                    resources.cancel.clone(),
                ),
                discard_voice_capture,
            )
            .await?;
            Ok(QaVoiceCaptureSession {
                context,
                recording: Mutex::new(Some(capture.recording)),
                transcription: Some(capture.transcription),
                pcm: None,
                recording_progress,
                lifecycle: Arc::new(VoiceCaptureLifecycle::with_resources(resources)),
                task_spawner: Arc::clone(&self.deps.task_spawner),
            })
        }
    }

    /// Interpret Less Computer hotkey edges with the same Hold/Toggle/Auto
    /// preference used by the other voice entry points.
    pub fn dispatch_less_computer_hotkey_edge(
        &self,
        edge: DictationHotkeyEdge,
    ) -> LessComputerHotkeyAction {
        use crate::shared_types::HotkeyMode;

        const AUTO_HOLD_THRESHOLD: std::time::Duration = std::time::Duration::from_millis(350);
        let mode = self.get_preferences().hotkey.mode;
        let active = self.less_computer_active_session().is_some();
        match edge {
            DictationHotkeyEdge::Combined { .. } => {
                let created_by_press = self
                    .less_computer_hotkey_press_at
                    .lock()
                    .expect("Less Computer hotkey timestamp lock poisoned")
                    .take()
                    .is_some();
                if active && created_by_press {
                    LessComputerHotkeyAction::Cancel
                } else {
                    LessComputerHotkeyAction::Noop
                }
            }
            DictationHotkeyEdge::Pressed { at, .. } if !active => {
                *self
                    .less_computer_hotkey_press_at
                    .lock()
                    .expect("Less Computer hotkey timestamp lock poisoned") = Some(at);
                LessComputerHotkeyAction::Start
            }
            DictationHotkeyEdge::Pressed { .. } => match mode {
                HotkeyMode::Toggle | HotkeyMode::DoubleClick | HotkeyMode::Auto => {
                    *self
                        .less_computer_hotkey_press_at
                        .lock()
                        .expect("Less Computer hotkey timestamp lock poisoned") = None;
                    LessComputerHotkeyAction::Finish
                }
                HotkeyMode::Hold => LessComputerHotkeyAction::Noop,
            },
            DictationHotkeyEdge::Released { at, .. } => {
                let pressed_at = self
                    .less_computer_hotkey_press_at
                    .lock()
                    .expect("Less Computer hotkey timestamp lock poisoned")
                    .take();
                match mode {
                    HotkeyMode::Hold if active => LessComputerHotkeyAction::Finish,
                    HotkeyMode::Auto
                        if active
                            && pressed_at.is_some_and(|pressed| {
                                at.saturating_duration_since(pressed) >= AUTO_HOLD_THRESHOLD
                            }) =>
                    {
                        LessComputerHotkeyAction::Finish
                    }
                    HotkeyMode::Toggle
                    | HotkeyMode::DoubleClick
                    | HotkeyMode::Auto
                    | HotkeyMode::Hold => LessComputerHotkeyAction::Noop,
                }
            }
        }
    }

    /// Run one Less Computer turn using the preferences snapshot owned by
    /// Core. Hosts pass only user text; provider, model, permission, workdir,
    /// continuation and guard policy are resolved here before reaching the
    /// native runtime Adapter.
    pub async fn submit_less_computer(
        &self,
        transcript: String,
    ) -> Result<LessComputerRunResult, BackendError> {
        self.submit_less_computer_with_session(SessionId::new(), transcript)
            .await
    }

    /// Run one Less Computer turn with a host-owned session identifier.
    ///
    /// Audio-capable hosts use this overload so a physical hotkey release or
    /// Esc can cancel the same Core run that owns the transcript.  The host
    /// still supplies no provider policy; all preferences and safety rules are
    /// resolved here exactly as in [`Self::submit_less_computer`].
    pub(crate) async fn submit_less_computer_with_session(
        &self,
        session_id: SessionId,
        transcript: String,
    ) -> Result<LessComputerRunResult, BackendError> {
        let _runtime = self.runtime_start_work.acquire()?;
        let preferences = self.get_preferences();
        if !preferences.less_computer_available() {
            return Err(BackendError::new(
                BackendErrorCode::PermissionDenied,
                "Less Computer is disabled",
            )
            .retryable(false));
        }
        self.deps
            .host_actions
            .request(HostAction::ShowLessComputer)?;
        let request = self.build_less_computer_request(session_id, transcript, &preferences)?;
        self.deps.services.less_computer.submit(request).await
    }

    pub(super) fn build_less_computer_request(
        &self,
        session_id: SessionId,
        transcript: String,
        preferences: &UserPreferences,
    ) -> Result<LessComputerRunRequest, BackendError> {
        let provider = CodingAgentProvider::from_pref(&preferences.coding_agent_provider);
        Ok(LessComputerRunRequest {
            session_id,
            transcript,
            provider,
            executable: Some(normalize_coding_agent_executable(
                provider,
                preferences.coding_agent_exe.clone(),
            )?),
            model: resolve_coding_agent_model(provider, preferences.coding_agent_model.clone()),
            permission_mode: normalize_less_computer_permission_mode(
                provider,
                &preferences.coding_agent_permission_mode,
            ),
            workdir: normalize_coding_agent_workdir(
                preferences.coding_agent_workdir.clone(),
                self.config.home_dir.clone(),
            )?,
            continue_session: false,
            continuation_context: None,
            approved_patterns: Vec::new(),
        })
    }

    /// Cancel a Less Computer run through its instance-local Core state.
    pub async fn cancel_less_computer(
        &self,
        session_id: Option<SessionId>,
    ) -> Result<(), BackendError> {
        let Some(session_id) = session_id.or_else(|| self.less_computer_active_session()) else {
            return Ok(());
        };
        own_voice_effect(
            &self.deps.task_spawner,
            self.less_computer_cancellation(session_id),
        )
        .await
    }

    pub(super) fn less_computer_cancellation(
        &self,
        session_id: SessionId,
    ) -> BoxFuture<'static, Result<(), BackendError>> {
        let control = self
            .less_computer_voice_controls
            .lock()
            .expect("voice control lock poisoned")
            .get(&session_id)
            .cloned();
        let controls = Arc::clone(&self.less_computer_voice_controls);
        let less_computer = Arc::clone(&self.deps.services.less_computer);
        Box::pin(async move {
            let service_result = less_computer.cancel(Some(session_id)).await;
            let resource_result = match control {
                Some(control) => {
                    let _guard = VoiceControlGuard {
                        session_id,
                        control: Arc::clone(&control),
                        controls,
                    };
                    control.cancel_resources().await
                }
                None => Ok(()),
            };
            let _ = less_computer.abort_capture(session_id);
            resource_result.and(service_result)
        })
    }

    pub async fn cancel_active_voice_session(
        &self,
        expected_session_id: Option<SessionId>,
    ) -> Result<(), BackendError> {
        if let Some(session_id) = self.snapshot().dictation.session_id {
            if expected_session_id.is_some_and(|expected| expected != session_id) {
                return Err(BackendError::new(
                    BackendErrorCode::InvalidArgument,
                    "voice cancellation targets a different session",
                ));
            }
            return self.cancel_dictation(Some(session_id)).await;
        }

        if let Some(session_id) = self.less_computer_active_session() {
            if expected_session_id.is_some_and(|expected| expected != session_id) {
                return Err(BackendError::new(
                    BackendErrorCode::InvalidArgument,
                    "voice cancellation targets a different session",
                ));
            }
            return self.cancel_less_computer(Some(session_id)).await;
        }

        if self
            .deps
            .services
            .qa
            .snapshot()
            .await
            .is_ok_and(|snapshot| {
                matches!(
                    snapshot.phase,
                    crate::domains::QaPhase::Recording
                        | crate::domains::QaPhase::Thinking
                        | crate::domains::QaPhase::AwaitingApproval
                )
            })
        {
            return self.deps.services.qa.cancel(expected_session_id).await;
        }
        if self
            .deps
            .services
            .selection_voice
            .snapshot()
            .await
            .is_ok_and(|snapshot| snapshot.phase != crate::domains::SelectionVoicePhase::Idle)
        {
            return self
                .deps
                .services
                .selection_voice
                .cancel(expected_session_id)
                .await;
        }
        Err(BackendError::new(
            BackendErrorCode::InvalidState,
            "no active voice session",
        ))
    }
}
