//! Release the microphone in submission order. Serialize only the work that
//! depends on the preceding segment's delivery and durable history.

use openless_application::dictation::DeliveryLease;
use crate::ports::{BeforePolishHook, EngineFailure, EngineResult};
use crate::voice_session::VoiceResourceHold;
use super::*;

struct CaptureStoppingGuard {
    count: Arc<std::sync::atomic::AtomicUsize>,
    phase_changed: Arc<tokio::sync::Notify>,
}

impl CaptureStoppingGuard {
    fn enter(
        count: Arc<std::sync::atomic::AtomicUsize>,
        phase_changed: Arc<tokio::sync::Notify>,
    ) -> Self {
        count.fetch_add(1, Ordering::AcqRel);
        Self { count, phase_changed }
    }
}

impl Drop for CaptureStoppingGuard {
    fn drop(&mut self) {
        self.count.fetch_sub(1, Ordering::AcqRel);
        self.phase_changed.notify_waiters();
    }
}

impl OpenLessBackend {
    pub(super) async fn claim_delivery(
        &self,
        session_id: SessionId,
        context: &Arc<DictationContext>,
        delivery_cancel: crate::CancellationToken,
    ) -> Result<(BeforePolishHook, DeliveryLease), BackendError> {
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
        self.main_dictation_trace.record(
            session_id,
            format_args!("stage=capture_stop released={capture_released}"),
        );
        // Claim the strict FIFO delivery ticket at submission order so
        // concurrent Stage A ASR completions can never overtake an earlier
        // segment during polishing, text insertion, or history persistence.
        let (delivery_waiter, lease) = if capture_released {
            let mut hotkey = self
                .hotkey
                .lock()
                .expect("hotkey interpreter lock poisoned");
            let mut state = self.state.write().expect("backend state lock poisoned");
            ensure_active_session(&state, session_id)?;
            let ticket = self.dictation_delivery_queue.claim();
            let snapshot = std::mem::take(&mut state.dictation);
            let reference_lease = state.reference_lease.take();
            state.clear_capture();
            state.processing_dictations.insert(
                session_id,
                SubmittedDictation {
                    snapshot,
                    _reference_lease: reference_lease,
                    context: Arc::clone(context),
                    submitted_at: std::time::Instant::now(),
                },
            );
            hotkey.submitted();
            self.voice_sessions.submit(session_id);
            // Reuse the semantic event; consumers re-read the capture and job snapshots.
            self.events.publish(
                Some(session_id),
                BackendEventKind::DictationJobsChanged(state.processing_snapshots()),
            );
            self.phase_changed.notify_waiters();
            ticket
        } else {
            self.dictation_delivery_queue.claim()
        };
        drop(stopping_guard);

        let delivery_state = Arc::clone(&self.state);
        let delivery_history = Arc::clone(&self.history);
        let delivery_insertions = Arc::clone(&self.text_insertions);
        let delivery_fallback_context = Arc::clone(context);
        let before_polish: crate::ports::BeforePolishHook = Box::new(move |session_id| {
            Box::pin(async move {
                tokio::select! {
                    biased;
                    _ = delivery_cancel.cancelled() => {
                        return Err(VoiceCaptureLifecycle::cancelled_error());
                    }
                    active = delivery_waiter => {
                        if !active {
                            return Err(VoiceCaptureLifecycle::cancelled_error());
                        }
                    }
                }
                if delivery_cancel.is_cancelled() {
                    return Err(VoiceCaptureLifecycle::cancelled_error());
                }
                // Refresh `prior_turns` now that every earlier submitted segment has
                // finished polishing, insertion, and history persistence. The static
                // system prompt prefix stays intact to preserve Prompt Cache routing.
                let mut refreshed_context: Option<Arc<DictationContext>> = None;
                let current_context = {
                    let guard = delivery_state.read().expect("backend state lock poisoned");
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
                                let mut guard =
                                    delivery_state.write().expect("backend state lock poisoned");
                                if let Some(task) = guard.processing_dictations.get_mut(&session_id)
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
                if delivery_cancel.is_cancelled() {
                    return Err(VoiceCaptureLifecycle::cancelled_error());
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
                    tokio::select! {
                        biased;
                        _ = delivery_cancel.cancelled() => return Err(VoiceCaptureLifecycle::cancelled_error()),
                        _ = preparation => {}
                    }
                }
                if delivery_cancel.is_cancelled() {
                    return Err(VoiceCaptureLifecycle::cancelled_error());
                }
                Ok(refreshed_context)
            })
        });
        Ok((before_polish, lease))
    }

    pub(super) async fn finish_engine(
        &self,
        session_id: SessionId,
        resources: Arc<VoiceResourceHold>,
        before_polish: BeforePolishHook,
    ) -> Result<EngineResult, Box<EngineFailure>> {
        let finishing = Arc::clone(&self.deps.dictation_engine).finish_with_polish_gate(
            session_id,
            self.engine_progress_sink(),
            before_polish,
        );
        // finish() has taken the recorder out of the engine's registry. Cancel
        // can no longer join that stop through engine.cancel(), so its original
        // owner must retain the shared lease even without a text insertion.
        own_voice_effect(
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
        .map_err(Box::new)
    }

    pub(super) async fn recover_engine_failure(
        &self,
        session_id: SessionId,
        context: &DictationContext,
        failure: EngineFailure,
    ) -> Result<DictationResult, BackendError> {
        let asr_call_label = failure.asr_call_label;
        let llm_call_label = failure.llm_call_label;
        let error = failure.error;
        let mut recovered = None;
        if error.code != BackendErrorCode::Cancelled {
            if !self.mark_dictation_failed(session_id, &error) {
                return Err(VoiceCaptureLifecycle::cancelled_error());
            }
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
                    let code = if error.is_empty_transcript() {
                        "emptyTranscript"
                    } else {
                        "transcribeFailed"
                    };
                    (code, String::new(), false)
                }
                EngineFailureStage::Polishing => {
                    // An external keyboard owns insertion. Keep its transcript even when
                    // history is disabled or the polisher rejects the request outright.
                    if context.audio_source == DictationAudioSource::External
                        && context.output_target == DictationOutputTarget::ForegroundApp
                        && !context.insertion.enabled
                        && !raw_text.trim().is_empty()
                    {
                        recovered = Some(DictationResult {
                            session_id,
                            raw_text: raw_text.clone(),
                            polished_text: raw_text.clone(),
                            provider_failure: error.provider_failure(),
                            polish_failed: true,
                            polish_source: None,
                            duration_ms: failure.duration_ms.unwrap_or_default(),
                            inserted: crate::types::InsertStatus::NotRequested,
                        });
                    }
                    ("polishFailed", raw_text.clone(), true)
                }
            };
            self.persist_failed_dictation(
                context,
                session_id,
                FailedDictation {
                    error_code,
                    raw_text,
                    final_text,
                    duration_ms: failure.duration_ms,
                    asr_ms: failure.asr_ms,
                    polish_ms: failure.polish_ms,
                    has_audio_recording: failure.has_audio_recording,
                    llm_used,
                    asr_call_label,
                    llm_call_label,
                    provider_failure: error.provider_failure(),
                    ..Default::default()
                },
            );
        }
        // A failed finish can leave provider/recorder state in the engine.
        // Close both adapters before releasing this session's voice lease.
        let _ = self.cancel_session_adapters(session_id).await;
        let _ = self.hide_dictation_feedback(session_id);
        self.reset_dictation_session(session_id);
        self.cleanup_voice_activation_after_dictation(session_id)
            .await;
        recovered.ok_or(error)
    }
}
