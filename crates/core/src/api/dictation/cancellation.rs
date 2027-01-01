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
        state.clear_capture();
        state.transcripts.remove(&session_id);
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
        if !already_failed && !self.mark_dictation_failed(session_id, &error) {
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
        // A submitted recording may move out of capture just as its cancel
        // arrives. Resolve and claim the terminal state under the same locks
        // as submission. A newer recording never inherits this cancellation.
        let (active, preserve_quick_note, submitted, inserting, _settling, references) = {
            let mut hotkey = self
                .hotkey
                .lock()
                .expect("hotkey interpreter lock poisoned");
            let mut state = self.state.write().expect("backend state lock poisoned");
            ensure_running(&state)?;
            let (active, submitted) = match session_id {
                Some(id) if state.processing_dictations.contains_key(&id) => (id, true),
                requested => {
                    let current = state.dictation.session_id.ok_or_else(|| {
                        BackendError::new(
                            BackendErrorCode::InvalidState,
                            "no active dictation session",
                        )
                    })?;
                    if requested.is_some_and(|id| id != current) {
                        return Err(BackendError::new(
                            BackendErrorCode::InvalidArgument,
                            "session id does not match the active session",
                        ));
                    }
                    (current, false)
                }
            };
            // Hosts can acknowledge a late Cancel after receiving Completed.
            // Preserve the idempotent reply without changing the winning result.
            if state.session(active).is_some_and(|snapshot| {
                matches!(
                    snapshot.phase,
                    DictationPhase::Completed | DictationPhase::Cancelled
                )
            }) {
                return Ok(());
            }
            ensure_active_session(&state, active)?;
            let preserve_quick_note = state
                .session_context(active)
                .is_some_and(|context| context.output_target == DictationOutputTarget::QuickNote);
            // Restore must also wait for activation and cloud-note cleanup.
            // This gate does not delay a new capture once the native mic closes.
            let settling = self.runtime_activity.existing_work();
            state.retire_dictation_style(active);
            let snapshot = state
                .session_mut(active)
                .expect("active session was checked");
            let inserting = snapshot.phase == DictationPhase::Inserting;
            snapshot.phase = DictationPhase::Cancelled;
            self.main_dictation_trace
                .record(active, format_args!("stage=terminal phase=cancelled"));
            self.events.publish(
                Some(active),
                BackendEventKind::DictationStateChanged(snapshot.clone()),
            );
            let references = if !submitted {
                hotkey.submitted();
                let references = state.reference_lease.take();
                state.clear_capture();
                state.transcripts.remove(&active);
                references
            } else {
                None
            };
            self.phase_changed.notify_waiters();
            (active, preserve_quick_note, submitted, inserting, settling, references)
        };
        // An in-flight paste can already have exposed file URLs to the editor.
        let discard = (!inserting).then(|| {
            self.deps
                .text_inserter
                .discard_unpublished_references(active)
        });
        drop(references);
        let history_hold = self.voice_sessions.hold_resources(active).ok();
        let cleanup = self.cancel_session_adapters(active);
        if let Some(discard) = discard {
            discard.await;
        }
        if submitted {
            let result = cleanup.await;
            let _ = self.hide_dictation_feedback(active);
            self.reset_dictation_session(active);
            self.cleanup_voice_activation_after_dictation(active).await;
            let history = self
                .settle_cancelled_history_off_thread(
                    active,
                    preserve_quick_note,
                    CancelHistory::Submitted,
                    history_hold,
                )
                .await;
            return result.and(history);
        }
        // Revoke native capture now. The session IO gate orders abandoned starters,
        // final checkpoints and cancellation without making audio wait for disk.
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
        let host_result = self.hide_dictation_feedback(active);
        // Each independent cleanup must run even if an earlier one failed.
        let note_result = self.cleanup_cloud_note(active, false);
        cancel_result
            .and(host_result)
            .and(history_result)
            .and(note_result)
    }

    /// Only the first terminal transition may publish an error or settle
    /// history. A late adapter failure after cancellation has no ownership.
    pub(in crate::api) fn mark_dictation_failed(
        &self,
        session_id: SessionId,
        error: &BackendError,
    ) -> bool {
        let mut state = self.state.write().expect("backend state lock poisoned");
        if ensure_active_session(&state, session_id).is_err() {
            return false;
        }
        log::warn!(
            "[dictation] session {} failed: code={:?} reason={:?} status={:?}",
            session_id,
            error.code,
            error.provider_reason(),
            error.http_status()
        );
        state.retire_dictation_style(session_id);
        let snapshot = state
            .session_mut(session_id)
            .expect("active session was checked");
        let inserting = snapshot.phase == DictationPhase::Inserting;
        snapshot.phase = DictationPhase::Failed;
        snapshot.message = Some(if inserting {
            insertion_failure_code(error).to_string()
        } else if error.is_empty_transcript() {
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
        true
    }
}
