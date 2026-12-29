//! Bind a stop to one capture, even if recording has not started yet.

use super::*;

pub(super) struct FinalizingCapture {
    pub(super) session_id: SessionId,
    pub(super) context: Arc<DictationContext>,
    pub(super) context_changed: bool,
}

impl OpenLessBackend {
    pub(super) async fn begin_finalization(
        &self,
        mut expected_session_id: Option<SessionId>,
        options: DictationStopOptions,
        output_target: Option<DictationOutputTarget>,
    ) -> Result<FinalizingCapture, BackendError> {
        loop {
            // Register before inspecting the phase so a Starting -> Recording
            // transition cannot be lost between the state read and await.
            let changed = self.phase_changed.notified();
            let mut stop_before_permission = false;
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
                    DictationPhase::Starting => {
                        if let Some(pending) = &state.microphone_authorization {
                            // Nothing has been captured yet. Releasing Hold or
                            // pressing Stop must revoke this attempt immediately.
                            pending.cancel();
                            stop_before_permission = true;
                        }
                        None
                    }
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
                        let translation_changed =
                            state.dictation_translation_requested.take().is_some();
                        let context_changed =
                            std::mem::take(&mut state.dictation_destination_changed)
                                | std::mem::take(&mut state.dictation_style_needs_update)
                                || translation_changed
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
                        Some(FinalizingCapture {
                            session_id,
                            context,
                            context_changed,
                        })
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
                return Ok(session);
            }
            let session_id = expected_session_id.expect("stop is bound to an active session");
            if stop_before_permission {
                self.cancel_dictation(Some(session_id)).await?;
                return Err(VoiceCaptureLifecycle::cancelled_error());
            }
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
                        match engine.stop_recording(session_id).await {
                            Ok(false) => {}
                            // finish() reports cached stop errors without discarding recovery audio.
                            Ok(true) | Err(_) => return Ok(()),
                        }
                        {
                            let state = state.read().expect("backend state lock poisoned");
                            if state.dictation.session_id != Some(session_id)
                                || state.dictation.phase != DictationPhase::Starting
                                || state.microphone_authorization.is_some()
                            {
                                return Ok(());
                            }
                        }
                        tokio::select! {
                            _ = changed => {}
                            _ = _resources.cancel.cancelled() => return Ok(()),
                        }
                    }
                }),
            )
            .await?;
            changed.await;
        }
    }

    pub(super) async fn apply_stop_context(
        &self,
        session_id: SessionId,
        context: &Arc<DictationContext>,
        context_changed: bool,
    ) -> Result<(), BackendError> {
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
                .update_context(session_id, Arc::clone(context))
                .await
            {
                let duration_ms = self
                    .state
                    .read()
                    .expect("backend state lock poisoned")
                    .session(session_id)
                    .map(|snapshot| snapshot.elapsed_ms);
                if !self.mark_dictation_failed(session_id, &error) {
                    return Err(VoiceCaptureLifecycle::cancelled_error());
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
                let _ = self.cancel_session_adapters(session_id).await;
                self.persist_failed_dictation(
                    context,
                    session_id,
                    FailedDictation {
                        error_code: "polishFailed",
                        duration_ms,
                        has_audio_recording: archive.as_ref().map(|archive| {
                            archive.is_available() && archive.write_error().is_none()
                        }),
                        provider_failure: error.provider_failure(),
                        ..Default::default()
                    },
                );
                let _ = self.hide_dictation_feedback(session_id);
                self.reset_dictation_session(session_id);
                self.cleanup_voice_activation_after_dictation(session_id)
                    .await;
                return Err(error);
            }
        }

        Ok(())
    }
}
