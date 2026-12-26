//! Release capture, wait for delivery and settle a submitted dictation.

use super::*;

struct PendingDictationPersistence {
    count: Arc<std::sync::atomic::AtomicUsize>,
    drained: Arc<tokio::sync::Notify>,
}

impl Drop for PendingDictationPersistence {
    fn drop(&mut self) {
        if self.count.fetch_sub(1, Ordering::AcqRel) == 1 {
            self.drained.notify_waiters();
        }
    }
}

impl OpenLessBackend {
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
    /// on a background blocking thread. History readers can call
    /// `flush_pending_persistence()`. Shutdown drains outstanding commits.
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
    pub async fn stop_dictation_for_qa(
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
        expected_session_id: Option<SessionId>,
        options: DictationStopOptions,
        output_target: Option<DictationOutputTarget>,
        defer_persistence_host: Option<Arc<Self>>,
    ) -> Result<DictationResult, BackendError> {
        let finalization::FinalizingCapture {
            session_id,
            context,
            context_changed,
        } = self
            .begin_finalization(expected_session_id, options, output_target)
            .await?;
        // Hold through terminal history settlement, including deferred iOS writes.
        let finalization_resources = self.voice_sessions.hold_resources(session_id)?;
        self.apply_stop_context(session_id, &context, context_changed)
            .await?;
        let (before_polish, delivery_lease) = self
            .claim_delivery(session_id, &context, finalization_resources.cancel.clone())
            .await?;
        let resources = self.voice_sessions.hold_resources(session_id)?;
        let mut engine_result = match self
            .finish_engine(session_id, resources, before_polish)
            .await
        {
            Ok(result) => result,
            Err(failure) => {
                return self
                    .recover_engine_failure(session_id, &context, *failure)
                    .await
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
            if !self.mark_dictation_failed(session_id, &error) {
                return Err(VoiceCaptureLifecycle::cancelled_error());
            }
            let _ = self.hide_dictation_feedback(session_id);
            self.reset_dictation_session(session_id);
            self.cleanup_voice_activation_after_dictation(session_id)
                .await;
            self.cleanup_cloud_note(session_id, true)?;
            return Err(error);
        }

        if engine_result.raw_text.trim().is_empty() {
            let error = BackendError::empty_transcript();
            if !self.mark_dictation_failed(session_id, &error) {
                return Err(VoiceCaptureLifecycle::cancelled_error());
            }
            self.persist_failed_dictation(
                &context,
                session_id,
                FailedDictation {
                    error_code: "emptyTranscript",
                    raw_text: engine_result.raw_text.clone(),
                    duration_ms: Some(engine_result.duration_ms),
                    asr_ms: engine_result.asr_ms,
                    has_audio_recording: engine_result.has_audio_recording,
                    asr_call_label: engine_result.asr_call_label.clone(),
                    llm_call_label: engine_result.llm_call_label.clone(),
                    ..Default::default()
                },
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
            &engine_result.polished_text,
            &references,
            |text| {
                crate::streaming_insert::apply_chinese_script_preference(
                    text,
                    context.polish.chinese_script_preference,
                )
            },
        );
        let correction_rules = &context.correction_rules;
        // The pipeline already applied the rules before passing ASR text to the polisher.
        // A raw passthrough or failure fallback must not expand an identical result twice.
        let already_corrected = engine_result.asr_transcript.is_some()
            && engine_result.raw_text == engine_result.polished_text;
        if !correction_rules.is_empty() && !already_corrected {
            engine_result.polished_text = crate::dictation_references::map_speech(
                &engine_result.polished_text,
                &references,
                |text| apply_correction_rules(text, correction_rules),
            );
        }

        engine_result.polished_text = self.deps.text_inserter.enrich_dictation_text(
            session_id,
            engine_result.polished_text,
            engine_result.duration_ms,
        );

        if context.insertion.enabled && !self.begin_insertion(session_id) {
            self.cleanup_voice_activation_after_dictation(session_id)
                .await;
            return Err(BackendError::new(
                BackendErrorCode::Cancelled,
                "dictation session was cancelled before insertion",
            ));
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
            let allow_auto_enter = context.output_target == DictationOutputTarget::ForegroundApp
                && context.insertion.auto_enter_after_insert
                && references.is_empty()
                && !engine_result.polished_text.trim().is_empty();
            match self
                .finish_text_insertion_with_auto_enter(
                    session_id,
                    engine_result.polished_text.clone(),
                    allow_auto_enter,
                )
                .await
            {
                Ok(outcome) => Some(outcome),
                Err(error) => {
                    if !self.mark_dictation_failed(session_id, &error) {
                        return Err(VoiceCaptureLifecycle::cancelled_error());
                    }
                    let archive = self.persist_failed_dictation(
                        &context,
                        session_id,
                        FailedDictation {
                            error_code: insertion_failure_code(&error),
                            raw_text: engine_result.raw_text.clone(),
                            final_text: engine_result.polished_text.clone(),
                            polish_source: engine_result.polish_source.clone(),
                            duration_ms: Some(engine_result.duration_ms),
                            asr_ms: engine_result.asr_ms,
                            polish_ms: engine_result.polish_ms,
                            has_audio_recording: engine_result.has_audio_recording,
                            llm_used: context.uses_llm_polisher()
                                && !context.skips_polish_for_short_text(&engine_result.raw_text),
                            asr_call_label: engine_result.asr_call_label.clone(),
                            llm_call_label: engine_result.llm_call_label.clone(),
                            captured_references: Some(&references),
                            provider_failure: engine_result.provider_failure,
                        },
                    );
                    if archive == persistence::ArchiveOutcome::Unconfirmed
                        && context.output_target == DictationOutputTarget::ForegroundApp
                        && !self.backend_shutdown_requested.load(Ordering::Acquire)
                        && self.input_history.recovery.keep(
                            session_id,
                            engine_result.raw_text,
                            engine_result.polished_text,
                        )
                    {
                        self.events.publish(
                            Some(session_id),
                            BackendEventKind::InsertFallback(crate::types::InsertFallbackPayload {
                                reason: crate::history::UNSAVED_DICTATION.into(),
                                copied_text: None,
                            }),
                        );
                        let inputs = Arc::downgrade(&self.input_history);
                        self.deps.task_spawner.spawn(Box::pin(async move {
                            tokio::time::sleep(crate::history::recovery::LIFETIME).await;
                            if let Some(inputs) = inputs.upgrade() {
                                inputs.recovery.discard(Some(session_id));
                            }
                        }));
                    }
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
            provider_failure: engine_result.provider_failure,
            polish_failed: engine_result.polish_failed,
            polish_source: engine_result.polish_source.clone(),
            duration_ms: engine_result.duration_ms,
            inserted: insert_outcome
                .map(InsertOutcome::into_status)
                .unwrap_or(crate::types::InsertStatus::NotRequested),
        };

        if !self.publish_completed_dictation(&result, insert_outcome) {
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
        self.reset_dictation_session(session_id);
        self.cleanup_voice_activation_after_dictation(session_id)
            .await;
        if let Some((host, pending)) = deferred {
            let result_clone = result.clone();
            tokio::task::spawn_blocking(move || {
                let _pending = pending;
                // The keyboard can return immediately. The next segment and
                // an exclusive restore must wait for this commit and cleanup.
                let _delivery = delivery_lease;
                let _resources = finalization_resources;
                host.persist_completed_dictation(
                    &context,
                    &result_clone,
                    insert_outcome,
                    &engine_result,
                    &references,
                );
                let _ = host.cleanup_cloud_note(session_id, true);
            });
            host_result?;
            Ok(result)
        } else {
            self.persist_completed_dictation(
                &context,
                &result,
                insert_outcome,
                &engine_result,
                &references,
            );
            self.cleanup_cloud_note(session_id, true)?;
            host_result?;
            Ok(result)
        }
    }

    // Check identity and claim the next phase together. Cancellation or a late
    // adapter callback between two locks must not resurrect a terminal session.
    fn begin_insertion(&self, session_id: SessionId) -> bool {
        let mut state = self.state.write().expect("backend state lock poisoned");
        let Some(snapshot) = state.session_mut(session_id) else {
            return false;
        };
        if !matches!(
            snapshot.phase,
            DictationPhase::Transcribing | DictationPhase::Polishing
        ) {
            return false;
        }
        snapshot.phase = DictationPhase::Inserting;
        self.events.publish(
            Some(session_id),
            BackendEventKind::DictationStateChanged(snapshot.clone()),
        );
        self.phase_changed.notify_waiters();
        true
    }

    fn publish_completed_dictation(
        &self,
        result: &DictationResult,
        outcome: Option<InsertOutcome>,
    ) -> bool {
        let session_id = result.session_id;
        let mut state = self.state.write().expect("backend state lock poisoned");
        let Some(snapshot) = state.session_mut(session_id) else {
            return false;
        };
        // No-insertion destinations complete here directly. Publishing a
        // provisional Completed would allow two terminal notifications.
        let ready = match outcome {
            Some(_) => snapshot.phase == DictationPhase::Inserting,
            None => matches!(
                snapshot.phase,
                DictationPhase::Transcribing | DictationPhase::Polishing
            ),
        };
        if !ready {
            return false;
        }
        snapshot.phase = DictationPhase::Completed;
        self.main_dictation_trace
            .record(session_id, format_args!("stage=terminal phase=completed"));
        snapshot.message = Some(
            match outcome {
                Some(InsertOutcome::Inserted) => "inserted",
                Some(InsertOutcome::PasteSent) => "paste_sent",
                Some(InsertOutcome::CopiedFallback) => "copied_fallback",
                None => "insertion_not_requested",
            }
            .to_owned(),
        );
        if matches!(outcome, Some(InsertOutcome::CopiedFallback)) {
            self.events.publish(
                Some(session_id),
                BackendEventKind::InsertFallback(crate::types::InsertFallbackPayload {
                    reason: "clipboard_fallback".to_string(),
                    copied_text: Some(result.polished_text.clone()),
                }),
            );
        }
        self.events.publish(
            Some(session_id),
            BackendEventKind::DictationCompleted(result.clone()),
        );
        self.events.publish(
            Some(session_id),
            BackendEventKind::DictationStateChanged(snapshot.clone()),
        );
        self.phase_changed.notify_waiters();
        true
    }
}
