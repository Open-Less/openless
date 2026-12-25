//! Cancel a recording or submission and retire its resources.

use super::*;

impl OpenLessBackend {
    pub(in crate::api) fn hide_dictation_feedback(
        &self,
        session_id: SessionId,
    ) -> Result<(), BackendError> {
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

    pub(in crate::api) fn reset_dictation_session(&self, session_id: SessionId) {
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

    pub(in crate::api) fn cancel_session_adapters(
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
            FailedDictation {
                error_code: "recordingFailed",
                raw_text,
                duration_ms: Some(duration_ms),
                has_audio_recording: archive
                    .as_ref()
                    .map(|archive| archive.is_available() && archive.write_error().is_none()),
                ..Default::default()
            },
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
                let history = self
                    .settle_cancelled_history_off_thread(
                        id,
                        preserve_quick_note,
                        CancelHistory::Submitted,
                        history_hold,
                    )
                    .await;
                return result.and(history);
            }
        }
        let (active, preserve_quick_note) = {
            // Keep the same lock order as reservation and capture handoff.
            let mut hotkey = self
                .hotkey
                .lock()
                .expect("hotkey interpreter lock poisoned");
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
            hotkey.submitted();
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
        let history_result = self
            .settle_cancelled_history_off_thread(
                active,
                preserve_quick_note,
                CancelHistory::Active,
                history_hold,
            )
            .await;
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

    pub(in crate::api) fn mark_dictation_failed(
        &self,
        session_id: SessionId,
        error: &BackendError,
    ) {
        log::warn!(
            "[dictation] session {} failed: code={:?} reason={:?} status={:?}",
            session_id,
            error.code,
            error.provider_reason(),
            error.http_status()
        );
        let mut state = self.state.write().expect("backend state lock poisoned");
        state.retire_dictation_style(session_id);
        let Some(snapshot) = state.session_mut(session_id) else {
            return;
        };
        snapshot.phase = DictationPhase::Failed;
        snapshot.message = Some(if error.is_empty_transcript() {
            "empty_transcript".to_string()
        } else if error.code == BackendErrorCode::InvalidState && error.is_target_unavailable() {
            "input_target_changed".to_string()
        } else {
            format!("{:?}", error.code)
        });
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
