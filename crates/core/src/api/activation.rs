//! Voice-activation lifecycle, native events and session handoff.

use super::*;

struct VoiceActivationHandoffGuard {
    backend: Arc<OpenLessBackend>,
    generation: u64,
}

impl Drop for VoiceActivationHandoffGuard {
    fn drop(&mut self) {
        let _ = self
            .backend
            .voice_activation_handoff_generation
            .compare_exchange(self.generation, 0, Ordering::AcqRel, Ordering::Acquire);
    }
}

struct CoreVoiceActivationSink {
    events: Arc<EventBus>,
}

impl crate::ports::VoiceActivationSink for CoreVoiceActivationSink {
    fn publish(
        &self,
        signal: crate::voice_activation::VoiceActivationSignal,
    ) -> Result<(), BackendError> {
        use crate::voice_activation::{VoiceActivationPhase, VoiceActivationSignal};
        let (generation, phase, session_id) = match signal {
            VoiceActivationSignal::WakeDetected {
                activation_generation,
            } => (
                activation_generation,
                VoiceActivationPhase::WakeDetected,
                None,
            ),
            VoiceActivationSignal::FinishDetected {
                activation_generation,
                session_id,
            } => (
                activation_generation,
                VoiceActivationPhase::Finishing,
                Some(session_id),
            ),
            VoiceActivationSignal::RuntimeStateChanged {
                activation_generation,
                phase,
            } => (activation_generation, phase, None),
        };
        self.events.publish(
            None,
            BackendEventKind::VoiceActivationStateChanged(
                crate::voice_activation::VoiceActivationStateSnapshot {
                    phase,
                    activation_generation: generation,
                    session_id,
                    message: None,
                },
            ),
        );
        Ok(())
    }
}

pub(in crate::api) fn map_voice_activation_error(
    error: crate::ports::VoiceActivationError,
) -> BackendError {
    let (code, message) = match error {
        crate::ports::VoiceActivationError::Unsupported => (
            BackendErrorCode::Unsupported,
            "voice activation is unsupported".into(),
        ),
        crate::ports::VoiceActivationError::ModelMissing => (
            BackendErrorCode::InvalidState,
            "voice activation model is not installed".into(),
        ),
        crate::ports::VoiceActivationError::PermissionDenied => (
            BackendErrorCode::PermissionDenied,
            "microphone permission was denied".into(),
        ),
        crate::ports::VoiceActivationError::MicBusy => (
            BackendErrorCode::Busy,
            "microphone is already in use".into(),
        ),
        crate::ports::VoiceActivationError::InvalidConfig(message)
        | crate::ports::VoiceActivationError::Runtime(message) => {
            (BackendErrorCode::InvalidState, message)
        }
    };
    BackendError::new(code, message)
}

pub(in crate::api) fn voice_activation_failure_phase(
    code: BackendErrorCode,
) -> crate::voice_activation::VoiceActivationPhase {
    match code {
        BackendErrorCode::Unsupported => crate::voice_activation::VoiceActivationPhase::Unavailable,
        BackendErrorCode::PermissionDenied => {
            crate::voice_activation::VoiceActivationPhase::PermissionDenied
        }
        BackendErrorCode::Busy => crate::voice_activation::VoiceActivationPhase::MicBusy,
        _ => crate::voice_activation::VoiceActivationPhase::Failed,
    }
}

impl OpenLessBackend {
    fn voice_activation_intent(&self) -> (bool, bool, u64) {
        let prefs = self.get_preferences();
        let linked = prefs.voice_activation_enabled
            && prefs.voice_activation_hotkey_linked
            && self.deps.voice_activation_runtime.is_some();
        let (requested, revision) = {
            let mut state = self
                .voice_activation_link
                .lock()
                .expect("voice link lock poisoned");
            state.configure(linked);
            (state.requested, state.revision)
        };
        let paused = linked && !requested;
        if let Some(runtime) = &self.deps.voice_activation_runtime {
            runtime.set_capture_paused(revision, paused);
        }
        (prefs.voice_activation_enabled && !paused, paused, revision)
    }

    fn pause_linked_voice_activation_after_failure(&self, generation: u64) {
        let prefs = self.get_preferences();
        if !prefs.voice_activation_enabled || !prefs.voice_activation_hotkey_linked {
            return;
        }
        let revision = {
            let mut state = self
                .voice_activation_link
                .lock()
                .expect("voice link lock poisoned");
            if self.voice_activation_generation.load(Ordering::Acquire) != generation {
                return;
            }
            state.pause();
            state.revision
        };
        if let Some(runtime) = &self.deps.voice_activation_runtime {
            runtime.set_capture_paused(revision, true);
        }
    }

    async fn recover_voice_activation_failure(&self, generation: u64, error: BackendError) {
        self.pause_linked_voice_activation_after_failure(generation);
        match self
            .stop_voice_activation_if_current(
                generation,
                crate::voice_activation::VoiceActivationStopReason::RuntimeFailure,
            )
            .await
        {
            Ok(true) => {
                if self.voice_activation_intent().1 {
                    self.events.publish(
                        None,
                        BackendEventKind::VoiceActivationStateChanged(
                            crate::voice_activation::VoiceActivationStateSnapshot {
                                phase: voice_activation_failure_phase(error.code),
                                activation_generation: self
                                    .voice_activation_generation
                                    .load(Ordering::Acquire),
                                session_id: None,
                                message: Some(error.message),
                            },
                        ),
                    );
                } else if self.voice_activation_is_requested() {
                    let _ = self.configure_voice_activation().await;
                }
            }
            Ok(false) => {}
            Err(error) => log::warn!("voice activation recovery stop failed: {error}"),
        }
    }

    fn voice_activation_is_requested(&self) -> bool {
        self.voice_activation_intent().0
    }

    /// Accept clicks synchronously so native FIFO delivery never waits for ASR startup.
    /// Some(false) consumes an edge; Some(true) schedules reconciliation.
    pub fn accept_voice_activation_hotkey_edge(&self, edge: DictationHotkeyEdge) -> Option<bool> {
        self.voice_activation_intent();
        let prefs = self.get_preferences();
        if !prefs.voice_activation_enabled
            || !prefs.voice_activation_hotkey_linked
            || self.deps.voice_activation_runtime.is_none()
        {
            return None;
        }
        // Linking voice activation mid-hold must not steal the old recording's key-up.
        if !matches!(edge, DictationHotkeyEdge::Pressed { .. })
            && self
                .hotkey
                .lock()
                .expect("hotkey interpreter lock poisoned")
                .owns_edge(edge)
        {
            return None;
        }
        let (changed, paused, revision, generation) = {
            let mut state = self
                .voice_activation_link
                .lock()
                .expect("voice link lock poisoned");
            let changed = state.edge(edge);
            let generation = if changed {
                let handoff = self
                    .voice_activation_handoff_generation
                    .load(Ordering::Acquire);
                if !state.requested {
                    state.finalize_session = self
                        .voice_activation_session
                        .lock()
                        .expect("voice activation session lock poisoned")
                        .as_ref()
                        .map(|s| s.session_id);
                    if handoff != 0 {
                        state.finalize_generation = Some(handoff);
                    }
                }
                // A handoff may already own staged body PCM before it has a
                // session ID. Keep its ticket valid until that body can finish.
                if handoff != 0 && state.finalize_generation == Some(handoff) {
                    self.voice_activation_generation.load(Ordering::Acquire)
                } else {
                    self.voice_activation_generation
                        .fetch_add(1, Ordering::AcqRel)
                        + 1
                }
            } else {
                self.voice_activation_generation.load(Ordering::Acquire)
            };
            (changed, !state.requested, state.revision, generation)
        };
        if changed {
            if let Some(runtime) = &self.deps.voice_activation_runtime {
                runtime.set_capture_paused(revision, paused);
            }
            self.events.publish(
                None,
                BackendEventKind::VoiceActivationStateChanged(
                    crate::voice_activation::VoiceActivationStateSnapshot {
                        phase: if paused {
                            crate::voice_activation::VoiceActivationPhase::Pausing
                        } else {
                            crate::voice_activation::VoiceActivationPhase::Starting
                        },
                        activation_generation: generation,
                        session_id: None,
                        message: None,
                    },
                ),
            );
        }
        Some(changed)
    }

    /// Runtime-only intent token for host feedback; never changes saved preferences.
    pub fn voice_activation_hotkey_intent(&self) -> Option<(bool, u64)> {
        let preferences = self.get_preferences();
        if !preferences.voice_activation_enabled || !preferences.voice_activation_hotkey_linked {
            return None;
        }
        let state = self
            .voice_activation_link
            .lock()
            .expect("voice link lock poisoned");
        Some((state.requested, state.revision))
    }

    pub async fn reconcile_voice_activation_hotkey(&self) -> Result<(), BackendError> {
        let paused_session = self
            .voice_activation_link
            .lock()
            .expect("voice link lock poisoned")
            .finalize_session;
        let session_id = paused_session.or_else(|| {
            self.voice_activation_intent()
                .1
                .then(|| {
                    self.voice_activation_session
                        .lock()
                        .expect("voice activation session lock poisoned")
                        .as_ref()
                        .map(|s| s.session_id)
                })
                .flatten()
        });
        if let Some(session_id) = session_id {
            // Recorder stop can reconfigure activation: never hold configure_gate here.
            if let Err(error) = self.stop_dictation_session(session_id).await {
                if !matches!(
                    error.code,
                    BackendErrorCode::InvalidState | BackendErrorCode::Busy
                ) {
                    return Err(error);
                }
            }
        }
        self.configure_voice_activation().await
    }

    async fn settle_stale_voice_dictation(&self, session_id: SessionId) {
        let must_finalize = self
            .voice_activation_link
            .lock()
            .expect("voice link lock poisoned")
            .finalize_session
            == Some(session_id);
        if must_finalize || self.voice_activation_intent().1 {
            let _ = self.stop_dictation_session(session_id).await;
            let _ = self.configure_voice_activation().await;
        } else {
            let _ = self.cancel_dictation(Some(session_id)).await;
        }
    }

    /// Configure the opt-in local voice activation listener from the current
    /// preference snapshot. Reconfiguration replaces the previous native
    /// handle only after it has been stopped, so one process owns one mic.
    pub async fn configure_voice_activation(&self) -> Result<(), BackendError> {
        self.voice_activation_intent();
        let _configure_gate = self.voice_activation_configure_gate.lock().await;
        let (effective, paused, revision) = self.voice_activation_intent();
        let preferences = self.get_preferences();
        let pending_body = self
            .voice_activation_link
            .lock()
            .expect("voice link lock poisoned")
            .finalize_generation;
        if pending_body.is_some_and(|generation| {
            self.voice_activation_handoff_generation
                .load(Ordering::Acquire)
                == generation
        }) {
            return Ok(());
        }
        if self
            .voice_activation_session
            .lock()
            .expect("voice activation session lock poisoned")
            .is_some()
            && preferences.voice_activation_enabled
        {
            return Ok(());
        }
        // Invalidate callbacks before awaiting the old runtime. Sherpa may have
        // queued a final callback while its cancellation is being observed.
        let generation = self
            .voice_activation_generation
            .fetch_add(1, Ordering::AcqRel)
            + 1;
        self.voice_activation_handoff_generation
            .store(0, Ordering::Release);
        self.voice_activation_session
            .lock()
            .expect("voice activation session lock poisoned")
            .take();
        let previous = self
            .voice_activation_handle
            .lock()
            .expect("voice activation handle lock poisoned")
            .take();
        let had_previous_handle = previous.is_some();
        if let Some(previous) = previous {
            let _ = previous
                .stop(crate::voice_activation::VoiceActivationStopReason::Disabled)
                .await;
        }
        if !effective
            || self.backend_shutdown_requested.load(Ordering::Acquire)
            || !self.snapshot().running
        {
            // Do not add a synthetic event to the first startup transition when
            // activation was never enabled. Existing subscribers expect
            // BackendStarted to be the first startup event; later disable/error
            // transitions still publish Disabled below when a visible state exists.
            let should_publish_disabled = paused
                || had_previous_handle
                || self
                    .events
                    .latest_voice_activation_state()
                    .map(|state| {
                        state.phase != crate::voice_activation::VoiceActivationPhase::Disabled
                    })
                    .unwrap_or(false);
            if should_publish_disabled {
                self.events.publish(
                    None,
                    BackendEventKind::VoiceActivationStateChanged(
                        crate::voice_activation::VoiceActivationStateSnapshot {
                            phase: if paused {
                                crate::voice_activation::VoiceActivationPhase::Paused
                            } else {
                                crate::voice_activation::VoiceActivationPhase::Disabled
                            },
                            activation_generation: generation,
                            session_id: None,
                            message: None,
                        },
                    ),
                );
            }
            return Ok(());
        }
        let Some(runtime) = self.deps.voice_activation_runtime.as_ref() else {
            self.events.publish(
                None,
                BackendEventKind::VoiceActivationStateChanged(
                    crate::voice_activation::VoiceActivationStateSnapshot {
                        phase: crate::voice_activation::VoiceActivationPhase::Unavailable,
                        activation_generation: generation,
                        session_id: None,
                        message: Some("voice activation host runtime is unavailable".into()),
                    },
                ),
            );
            return if preferences.voice_activation_enabled {
                Err(BackendError::new(
                    BackendErrorCode::Unsupported,
                    "voice activation host runtime is unavailable",
                ))
            } else {
                Ok(())
            };
        };

        let config = crate::voice_activation::VoiceActivationConfig::from_preferences(
            &preferences,
            generation,
        )
        .normalized()
        .map_err(|error| BackendError::new(BackendErrorCode::InvalidArgument, error.to_string()))?;
        self.events.publish(
            None,
            BackendEventKind::VoiceActivationStateChanged(
                crate::voice_activation::VoiceActivationStateSnapshot {
                    phase: crate::voice_activation::VoiceActivationPhase::Starting,
                    activation_generation: generation,
                    session_id: None,
                    message: None,
                },
            ),
        );
        let sink: Arc<dyn crate::ports::VoiceActivationSink> = Arc::new(CoreVoiceActivationSink {
            events: Arc::clone(&self.events),
        });
        let configured = if preferences.voice_activation_hotkey_linked && !config.wake_enabled {
            Err(crate::ports::VoiceActivationError::InvalidConfig(
                "enable the wake phrase before linking the recording shortcut".into(),
            ))
        } else {
            runtime.configure(config, sink).await
        };
        match configured {
            Ok(handle) => {
                let stale_handle = {
                    let mut slot = self
                        .voice_activation_handle
                        .lock()
                        .expect("voice activation handle lock poisoned");
                    if self.voice_activation_generation.load(Ordering::Acquire) != generation
                        || self
                            .voice_activation_link
                            .lock()
                            .expect("voice link lock poisoned")
                            .revision
                            != revision
                    {
                        Some(handle)
                    } else {
                        *slot = Some(handle.into());
                        None
                    }
                };
                if let Some(handle) = stale_handle {
                    let _ = handle
                        .stop(crate::voice_activation::VoiceActivationStopReason::Cancelled)
                        .await;
                    return Err(BackendError::new(
                        BackendErrorCode::Cancelled,
                        "voice activation configuration became stale",
                    ));
                }
                self.events.publish(
                    None,
                    BackendEventKind::VoiceActivationStateChanged(
                        crate::voice_activation::VoiceActivationStateSnapshot {
                            phase: crate::voice_activation::VoiceActivationPhase::ListeningForWake,
                            activation_generation: generation,
                            session_id: None,
                            message: None,
                        },
                    ),
                );
                Ok(())
            }
            Err(error) => {
                if self.voice_activation_generation.load(Ordering::Acquire) != generation {
                    return Ok(());
                }
                let error = map_voice_activation_error(error);
                self.pause_linked_voice_activation_after_failure(generation);
                self.events.publish(
                    None,
                    BackendEventKind::VoiceActivationStateChanged(
                        crate::voice_activation::VoiceActivationStateSnapshot {
                            phase: voice_activation_failure_phase(error.code),
                            activation_generation: generation,
                            session_id: None,
                            message: Some(error.message.clone()),
                        },
                    ),
                );
                Err(error)
            }
        }
    }

    pub async fn stop_voice_activation(
        &self,
        reason: crate::voice_activation::VoiceActivationStopReason,
    ) -> Result<(), BackendError> {
        let _configure_gate = self.voice_activation_configure_gate.lock().await;
        let handle = self
            .voice_activation_handle
            .lock()
            .expect("voice activation handle lock poisoned")
            .take();
        self.voice_activation_session
            .lock()
            .expect("voice activation session lock poisoned")
            .take();
        let next_generation = self
            .voice_activation_generation
            .fetch_add(1, Ordering::AcqRel)
            + 1;
        self.voice_activation_handoff_generation
            .store(0, Ordering::Release);
        let should_publish_disabled = handle.is_some()
            || self
                .events
                .latest_voice_activation_state()
                .map(|state| state.phase != crate::voice_activation::VoiceActivationPhase::Disabled)
                .unwrap_or(false);
        if let Some(handle) = handle {
            handle
                .stop(reason)
                .await
                .map_err(map_voice_activation_error)?;
        }
        if should_publish_disabled {
            self.events.publish(
                None,
                BackendEventKind::VoiceActivationStateChanged(
                    crate::voice_activation::VoiceActivationStateSnapshot {
                        phase: crate::voice_activation::VoiceActivationPhase::Disabled,
                        activation_generation: next_generation,
                        session_id: None,
                        message: None,
                    },
                ),
            );
        }
        Ok(())
    }

    pub async fn stop_voice_activation_if_current(
        &self,
        generation: u64,
        reason: crate::voice_activation::VoiceActivationStopReason,
    ) -> Result<bool, BackendError> {
        let _configure_gate = self.voice_activation_configure_gate.lock().await;
        if self.voice_activation_generation.load(Ordering::Acquire) != generation {
            return Ok(false);
        }
        let handle = self
            .voice_activation_handle
            .lock()
            .expect("voice activation handle lock poisoned")
            .take();
        self.voice_activation_session
            .lock()
            .expect("voice activation session lock poisoned")
            .take();
        let next_generation = self
            .voice_activation_generation
            .fetch_add(1, Ordering::AcqRel)
            + 1;
        self.voice_activation_handoff_generation
            .store(0, Ordering::Release);
        let should_publish_disabled = handle.is_some()
            || self
                .events
                .latest_voice_activation_state()
                .map(|state| state.phase != crate::voice_activation::VoiceActivationPhase::Disabled)
                .unwrap_or(false);
        if let Some(handle) = handle {
            handle
                .stop(reason)
                .await
                .map_err(map_voice_activation_error)?;
        }
        if should_publish_disabled {
            self.events.publish(
                None,
                BackendEventKind::VoiceActivationStateChanged(
                    crate::voice_activation::VoiceActivationStateSnapshot {
                        phase: crate::voice_activation::VoiceActivationPhase::Disabled,
                        activation_generation: next_generation,
                        session_id: None,
                        message: None,
                    },
                ),
            );
        }
        Ok(true)
    }

    pub fn voice_activation_generation_is_current(&self, generation: u64) -> bool {
        self.voice_activation_generation.load(Ordering::Acquire) == generation
    }

    /// Called by the host runtime after it recognizes a semantic command. The
    /// host callback is synchronous, so the actual handoff/finalization is
    /// owned by Core's task spawner and survives a dropped IPC request.
    pub fn handle_voice_activation_signal(
        self: &Arc<Self>,
        signal: crate::voice_activation::VoiceActivationSignal,
    ) {
        use crate::voice_activation::VoiceActivationSignal;
        let generation = self.voice_activation_generation.load(Ordering::Acquire);
        let signal_generation = match signal {
            VoiceActivationSignal::WakeDetected {
                activation_generation,
            }
            | VoiceActivationSignal::FinishDetected {
                activation_generation,
                ..
            }
            | VoiceActivationSignal::RuntimeStateChanged {
                activation_generation,
                ..
            } => activation_generation,
        };
        if signal_generation != generation {
            return;
        }
        match signal {
            VoiceActivationSignal::WakeDetected { .. } => {
                if self.snapshot().dictation.session_id.is_some()
                    || self
                        .voice_activation_session
                        .lock()
                        .expect("voice activation session lock poisoned")
                        .is_some()
                {
                    return;
                }
                let handle = self
                    .voice_activation_handle
                    .lock()
                    .expect("voice activation handle lock poisoned")
                    .clone();
                let Some(handle) = handle else {
                    return;
                };
                if self
                    .voice_activation_handoff_generation
                    .compare_exchange(0, signal_generation, Ordering::AcqRel, Ordering::Acquire)
                    .is_err()
                {
                    return;
                }
                let backend = Arc::clone(self);
                self.deps.task_spawner.spawn(Box::pin(async move {
                    let _handoff_guard = VoiceActivationHandoffGuard {
                        backend: Arc::clone(&backend),
                        generation: signal_generation,
                    };
                    if backend
                        .voice_activation_generation
                        .load(Ordering::Acquire)
                        != signal_generation
                    {
                        return;
                    }
                    let handoff = match handle
                        .handoff_to_dictation(
                            crate::ports::VoiceDictationHandoffRequest {
                                activation_generation: signal_generation,
                            },
                        )
                        .await
                    {
                        Ok(handoff) => handoff,
                        Err(error) => {
                            let paused_handoff = {
                                let mut link = backend.voice_activation_link.lock()
                                    .expect("voice link lock poisoned");
                                if link.finalize_generation == Some(signal_generation) {
                                    link.finalize_generation = None;
                                    true
                                } else { false }
                            };
                            if paused_handoff {
                                drop(_handoff_guard);
                                let _ = backend.configure_voice_activation().await;
                                return;
                            }
                            log::warn!("voice activation handoff failed: {error}");
                            backend.recover_voice_activation_failure(signal_generation,
                                map_voice_activation_error(error)).await;
                            return;
                        }
                    };
                    if backend
                        .voice_activation_generation
                        .load(Ordering::Acquire)
                        != signal_generation
                    {
                        let _ = handoff.capture.discard().await;
                        return;
                    }
                    match backend
                        .start_voice_dictation_with_capture(handoff.capture, signal_generation)
                        .await
                    {
                        Ok(session_id) => {
                            let must_finalize = backend.voice_activation_link.lock()
                                .expect("voice link lock poisoned").finalize_session == Some(session_id);
                            if must_finalize || backend
                                .voice_activation_generation
                                .load(Ordering::Acquire)
                                != signal_generation
                            {
                                backend.settle_stale_voice_dictation(session_id).await;
                                return;
                            }
                            let committed = {
                                let _configure_gate =
                                    backend.voice_activation_configure_gate.lock().await;
                                let session_is_current = backend
                                    .state
                                    .read()
                                    .expect("backend state lock poisoned")
                                    .dictation
                                    .session_id
                                    == Some(session_id);
                                if backend.voice_activation_generation.load(Ordering::Acquire)
                                    != signal_generation
                                    || !session_is_current
                                {
                                    false
                                } else {
                                    handle.bind_dictation_session(session_id);
                                    true
                                }
                            };
                            if !committed {
                                backend.settle_stale_voice_dictation(session_id).await;
                                return;
                            }
                            backend.events.publish(
                                None,
                                BackendEventKind::VoiceActivationStateChanged(
                                    crate::voice_activation::VoiceActivationStateSnapshot {
                                        phase: crate::voice_activation::VoiceActivationPhase::ListeningForFinish,
                                        activation_generation: signal_generation,
                                        session_id: Some(session_id),
                                        message: None,
                                    },
                                ),
                            );
                        }
                        Err(error) => {
                            log::warn!("voice dictation start failed: {error}");
                            backend.recover_voice_activation_failure(signal_generation, error).await;
                        }
                    }
                }));
            }
            VoiceActivationSignal::FinishDetected {
                session_id,
                activation_generation,
            } => {
                let backend = Arc::clone(self);
                self.deps.task_spawner.spawn(Box::pin(async move {
                    backend
                        .finish_voice_activation(
                            activation_generation,
                            session_id,
                            crate::voice_activation::VoiceActivationStopReason::FinishPhrase,
                        )
                        .await;
                }));
            }
            VoiceActivationSignal::RuntimeStateChanged {
                activation_generation,
                phase: crate::voice_activation::VoiceActivationPhase::Failed,
            } => {
                let backend = Arc::clone(self);
                self.deps.task_spawner.spawn(Box::pin(async move {
                    backend
                        .recover_voice_activation_failure(
                            activation_generation,
                            BackendError::new(
                                BackendErrorCode::Platform,
                                "voice activation microphone capture failed",
                            ),
                        )
                        .await;
                }));
            }
            VoiceActivationSignal::RuntimeStateChanged { .. } => {}
        }
    }

    pub(in crate::api) async fn start_voice_dictation_with_capture(
        &self,
        capture: Box<dyn PendingAudioCapture>,
        generation: u64,
    ) -> Result<SessionId, BackendError> {
        if self.voice_activation_generation.load(Ordering::Acquire) != generation {
            let _ = capture.discard().await;
            return Err(BackendError::new(
                BackendErrorCode::Cancelled,
                "voice activation generation is stale",
            ));
        }
        let preferences = self.get_preferences();
        let activation_config = match (crate::voice_activation::VoiceActivationConfig {
            wake_phrase: preferences.voice_activation_wake_phrase.clone(),
            finish_enabled: preferences.voice_activation_finish_enabled,
            finish_phrase: preferences.voice_activation_finish_phrase.clone(),
            timeout_enabled: preferences.voice_activation_timeout_enabled,
            timeout_seconds: preferences.voice_activation_timeout_seconds,
            ..crate::voice_activation::VoiceActivationConfig::default()
        })
        .normalized()
        {
            Ok(config) => config,
            Err(error) => {
                let _ = capture.discard().await;
                return Err(BackendError::new(
                    BackendErrorCode::InvalidArgument,
                    error.to_string(),
                ));
            }
        };
        self.pending_audio_captures
            .lock()
            .expect("pending audio capture lock poisoned")
            .insert(PendingAudioCaptureKey::VoiceActivation(generation), capture);
        let mut reservation = match self.reserve_dictation_session(
            &DictationStartOptions::default(),
            Some(PendingAudioCaptureKey::VoiceActivation(generation)),
        ) {
            Ok(reservation) => reservation,
            Err(error) => {
                self.discard_pending_audio_capture(PendingAudioCaptureKey::VoiceActivation(
                    generation,
                ))
                .await?;
                return Err(error);
            }
        };
        let session_id = reservation.session_id;
        {
            let _configure_gate = self.voice_activation_configure_gate.lock().await;
            if self.voice_activation_generation.load(Ordering::Acquire) != generation {
                if let Some(capture) = reservation.pending_capture.take() {
                    if let Err(error) = capture.claim().discard().await {
                        log::warn!("discard stale voice capture failed: {error}");
                    }
                }
                self.reset_dictation_session(session_id);
                return Err(BackendError::new(
                    BackendErrorCode::Cancelled,
                    "voice activation generation became stale while starting dictation",
                ));
            }
            *self
                .voice_activation_session
                .lock()
                .expect("voice activation session lock poisoned") =
                Some(crate::voice_activation::VoiceActivationSession {
                    generation: crate::voice_activation::VoiceActivationGeneration(generation),
                    session_id,
                    timeout: activation_config.timeout(),
                    commands: crate::voice_activation::VoiceActivationTextPolicy {
                        wake_phrase: activation_config.wake_phrase.clone(),
                        finish_phrase: activation_config
                            .finish_enabled
                            .then(|| activation_config.finish_phrase.clone()),
                    },
                });
        }
        {
            let mut link = self
                .voice_activation_link
                .lock()
                .expect("voice link lock poisoned");
            if link.finalize_generation == Some(generation) {
                link.finalize_session = Some(session_id);
            }
        }
        match self
            .start_reserved_dictation(reservation, DictationStartOptions::default())
            .await
        {
            Ok(session_id) => Ok(session_id),
            Err(error) => {
                let mut session = self
                    .voice_activation_session
                    .lock()
                    .expect("voice activation session lock poisoned");
                if session.as_ref().is_some_and(|session| {
                    session.generation.0 == generation && session.session_id == session_id
                }) {
                    session.take();
                }
                Err(error)
            }
        }
    }

    pub(in crate::api) async fn cleanup_voice_activation_after_dictation(
        &self,
        session_id: SessionId,
    ) {
        let is_voice_session = self
            .voice_activation_session
            .lock()
            .expect("voice activation session lock poisoned")
            .as_ref()
            .is_some_and(|session| session.session_id == session_id);
        if !is_voice_session {
            return;
        }
        {
            let mut link = self
                .voice_activation_link
                .lock()
                .expect("voice link lock poisoned");
            if link.finalize_session == Some(session_id) {
                link.finalize_session = None;
                link.finalize_generation = None;
            }
        }
        let _ = self
            .stop_voice_activation(crate::voice_activation::VoiceActivationStopReason::Cancelled)
            .await;
        // Paused is a durable enabled-but-idle state, not Disabled.
        let _ = self.configure_voice_activation().await;
    }

    pub(in crate::api) async fn finish_voice_activation(
        &self,
        generation: u64,
        session_id: SessionId,
        reason: crate::voice_activation::VoiceActivationStopReason,
    ) {
        let accepted = self
            .voice_activation_session
            .lock()
            .expect("voice activation session lock poisoned")
            .as_ref()
            .is_some_and(|session| {
                session.accepts(
                    crate::voice_activation::VoiceActivationGeneration(generation),
                    session_id,
                )
            });
        if !accepted {
            return;
        }
        if self.stop_dictation_session(session_id).await.is_err() {
            return;
        }
        let still_voice_session = self
            .voice_activation_session
            .lock()
            .expect("voice activation session lock poisoned")
            .as_ref()
            .is_some_and(|session| session.session_id == session_id);
        if still_voice_session {
            let _ = self.stop_voice_activation(reason).await;
            if self.voice_activation_is_requested() {
                let _ = self.configure_voice_activation().await;
            }
        }
    }

    pub fn latest_smart_mic_status(
        &self,
    ) -> Option<(Option<SessionId>, crate::audio::SmartMicStatus)> {
        self.events.latest_smart_mic_status()
    }

    pub fn latest_voice_activation_state(
        &self,
    ) -> Option<crate::voice_activation::VoiceActivationStateSnapshot> {
        self.events.latest_voice_activation_state()
    }
}
