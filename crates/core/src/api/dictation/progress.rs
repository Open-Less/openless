//! Session-scoped engine progress and attached material changes.

use super::*;
use super::persistence::recording_history_entry;

struct BackendEngineProgress {
    trace: Arc<crate::main_dictation_trace::MainDictationTrace>,
    events: Arc<EventBus>,
    state: Arc<RwLock<MutableState>>,
    phase_changed: Arc<tokio::sync::Notify>,
    text_insertions: Arc<Mutex<HashMap<SessionId, TextInsertionPreparation>>>,
    raw_transcripts: Mutex<HashMap<SessionId, TranscriptAccumulator>>,
    input_history: Arc<crate::history::InputHistory>,
    clock: Arc<dyn Clock>,
    preferences: Arc<PreferencesStore>,
    text_inserter: Arc<dyn TextInserter>,
}

impl EngineProgressSink for BackendEngineProgress {
    fn dictation_references(
        &self,
        session_id: SessionId,
    ) -> Vec<crate::dictation_references::Reference> {
        self.text_inserter.dictation_references(session_id)
    }
    fn publish(&self, session_id: SessionId, progress: EngineProgress) -> Result<(), BackendError> {
        match progress {
            EngineProgress::CaptureReady => {
                let state = self.state.read().expect("backend state lock poisoned");
                ensure_capture_session(&state, session_id)?;
                self.phase_changed.notify_waiters();
            }
            EngineProgress::RecordingLevel { elapsed_ms, level } => {
                let mut state = self.state.write().expect("backend state lock poisoned");
                ensure_capture_session(&state, session_id)?;
                if !matches!(
                    state.dictation.phase,
                    DictationPhase::Starting | DictationPhase::Recording
                ) {
                    return Err(BackendError::new(
                        BackendErrorCode::InvalidState,
                        "recording progress arrived after recording stopped",
                    ));
                }
                let level = if level.is_finite() {
                    level.clamp(0.0, 1.0)
                } else {
                    0.0
                };
                let silence_decision = state
                    .silence_monitor
                    .as_mut()
                    .filter(|monitor| monitor.session_id == session_id)
                    .and_then(|monitor| {
                        monitor.detector.on_level(
                            level,
                            monitor.started_at + std::time::Duration::from_millis(elapsed_ms),
                        )
                    });
                let first_frame = !state.dictation.recording_ready;
                if first_frame
                    || state.dictation.elapsed_ms != elapsed_ms
                    || state.dictation.level != level
                {
                    // A silent first frame at 0 ms is still proof that capture
                    // is live. Do not deduplicate it against initial zeroes.
                    state.dictation.recording_ready = true;
                    state.dictation.elapsed_ms = elapsed_ms;
                    state.dictation.level = level;
                    self.events.publish(
                        Some(session_id),
                        BackendEventKind::DictationStateChanged(state.dictation.clone()),
                    );
                }
                drop(state);
                if first_frame {
                    self.trace
                        .record(session_id, format_args!("stage=audio_frame"));
                }
                if let Some(decision) = silence_decision {
                    self.trace.record(
                        session_id,
                        format_args!("stage=endpoint decision={decision:?} audio_ms={elapsed_ms}"),
                    );
                    let action = match decision {
                        crate::silence_auto_stop::SilenceDecision::Stop => {
                            crate::events::RecordingControlAction::Stop
                        }
                        crate::silence_auto_stop::SilenceDecision::Cancel => {
                            crate::events::RecordingControlAction::Cancel
                        }
                    };
                    self.events.publish(
                        Some(session_id),
                        BackendEventKind::RecordingControlRequested(
                            crate::events::RecordingControlRequest { session_id, action },
                        ),
                    );
                }
            }
            EngineProgress::CapturedDurationMs(duration_ms) => {
                let mut state = self.state.write().expect("backend state lock poisoned");
                ensure_active_session(&state, session_id)?;
                if let Some(snapshot) = state.session_mut(session_id) {
                    snapshot.elapsed_ms = duration_ms;
                }
            }
            EngineProgress::RecordingLimitReached => {
                let state = self.state.read().expect("backend state lock poisoned");
                ensure_capture_session(&state, session_id)?;
                if !matches!(
                    state.dictation.phase,
                    DictationPhase::Starting | DictationPhase::Recording
                ) {
                    return Err(BackendError::new(
                        BackendErrorCode::InvalidState,
                        "recording limit arrived after recording stopped",
                    ));
                }
                drop(state);
                self.events.publish(
                    Some(session_id),
                    BackendEventKind::RecordingControlRequested(
                        crate::events::RecordingControlRequest {
                            session_id,
                            action: crate::events::RecordingControlAction::Stop,
                        },
                    ),
                );
            }
            EngineProgress::RecordingFault(error) => {
                let mut state = self.state.write().expect("backend state lock poisoned");
                ensure_capture_session(&state, session_id)?;
                state.retire_dictation_style(session_id);
                state.dictation.phase = DictationPhase::Failed;
                state.dictation.message = Some(error.message);
                self.events.publish(
                    Some(session_id),
                    BackendEventKind::DictationStateChanged(state.dictation.clone()),
                );
                self.phase_changed.notify_waiters();
            }
            EngineProgress::Notification(notification) => {
                let state = self.state.read().expect("backend state lock poisoned");
                ensure_active_session(&state, session_id)?;
                drop(state);
                self.events.publish(
                    Some(session_id),
                    BackendEventKind::Notification(notification),
                );
            }
            EngineProgress::Stage(stage) => {
                let mut state = self.state.write().expect("backend state lock poisoned");
                ensure_active_session(&state, session_id)?;
                let phase = match stage {
                    EngineStage::Transcribing => DictationPhase::Transcribing,
                    EngineStage::Polishing => DictationPhase::Polishing,
                };
                self.trace
                    .record(session_id, format_args!("stage=engine phase={phase:?}"));
                if state.session(session_id).unwrap().phase != phase {
                    state.retire_dictation_style(session_id);
                    state.session_mut(session_id).unwrap().phase = phase;
                    self.events.publish(
                        Some(session_id),
                        BackendEventKind::DictationStateChanged(
                            state.session(session_id).unwrap().clone(),
                        ),
                    );
                    self.phase_changed.notify_waiters();
                }
            }
            EngineProgress::TranscriptDelta(mut delta) => {
                // Order concurrent finals before touching the transcript. A terminal can
                // publish its phase immediately but reconciles history behind this gate.
                let gate = delta
                    .is_final
                    .then(|| self.input_history.entries.recording_io(session_id));
                let _io = gate
                    .as_ref()
                    .map(|gate| gate.lock().expect("recording IO poisoned"));
                let mut state = self.state.write().expect("backend state lock poisoned");
                ensure_active_session(&state, session_id)?;
                if !matches!(
                    state.session(session_id).unwrap().phase,
                    DictationPhase::Starting
                        | DictationPhase::Recording
                        | DictationPhase::Transcribing
                ) {
                    return Err(BackendError::new(
                        BackendErrorCode::InvalidState,
                        "transcript delta arrived after transcription completed",
                    ));
                }
                // Traditional final text was cleaned before correction and polishing.
                let activation_phrases = state
                    .session_context(session_id)
                    .filter(|context| {
                        !delta.is_final
                            || context.pipeline_mode
                                == crate::shared_types::PipelineMode::Multimodal
                    })
                    .and_then(|context| context.voice_activation.clone());
                if let Some(commands) = activation_phrases {
                    let mut raw_transcripts = self
                        .raw_transcripts
                        .lock()
                        .expect("raw transcript lock poisoned");
                    let raw_transcript = raw_transcripts.entry(session_id).or_insert_with(|| {
                        state
                            .transcripts
                            .get(&session_id)
                            .cloned()
                            .unwrap_or_default()
                    });
                    raw_transcript.apply(&delta)?;
                    let cleaned = commands.clean(raw_transcript.text());
                    delta = crate::types::TranscriptDelta {
                        text: cleaned,
                        offset: 0,
                        is_final: delta.is_final,
                    };
                }
                let compose = !delta.is_final
                    && state
                        .session_context(session_id)
                        .is_some_and(|context| context.insertion.composition_input);
                let elapsed_ms = state.session(session_id).unwrap().elapsed_ms;
                let checkpoint =
                    if delta.is_final && elapsed_ms > crate::long_recording::THRESHOLD_MS {
                        state
                            .session_context(session_id)
                            .filter(|context| {
                                matches!(
                                    context.output_target,
                                    DictationOutputTarget::ForegroundApp
                                        | DictationOutputTarget::QuickNote
                                        | DictationOutputTarget::Undecided
                                )
                            })
                            .cloned()
                    } else {
                        None
                    };
                let transcript = state.transcripts.entry(session_id).or_default();
                transcript.apply(&delta)?;
                if self.trace.enabled() && !delta.text.trim().is_empty() {
                    self.trace.first_content(session_id, false);
                }
                let references = self.text_inserter.dictation_references(session_id);
                if !references.is_empty() {
                    delta.text =
                        crate::dictation_references::place(transcript.text(), &references, 0, &[]);
                    delta.offset = 0;
                }
                // Only native composition and durable checkpoints need an
                // owned snapshot. All other subscribers consume the delta.
                let partial = compose.then(|| {
                    if delta.offset == 0 {
                        delta.text.clone()
                    } else {
                        transcript.text().to_owned()
                    }
                });
                let checkpoint = checkpoint.map(|context| (context, transcript.text().to_owned()));
                self.events
                    .publish(Some(session_id), BackendEventKind::TranscriptDelta(delta));
                drop(state);
                if let Some((context, transcript)) = checkpoint {
                    // publish() is synchronous: the finalizer cannot start polishing until
                    // the checkpoint is durable. No global session lock is held during IO.
                    let prefs = self.preferences.get();
                    let mut entry = recording_history_entry(
                        &context,
                        session_id,
                        crate::timestamps::utc_text(self.clock.now_utc()),
                    );
                    entry.raw_transcript = transcript;
                    entry.duration_ms = Some(elapsed_ms);
                    if self.input_history.entries.save_recording_checkpoint(
                        entry,
                        prefs.history_retention_days,
                        prefs.history_max_entries,
                    )? {
                        self.input_history.publish_changed();
                    }
                }
                if let Some(partial) = partial {
                    let insertion = self
                        .text_insertions
                        .lock()
                        .expect("text insertion registry lock poisoned")
                        .get(&session_id)
                        .and_then(|preparation| preparation.peek())
                        .and_then(|result| result.as_ref().ok())
                        .cloned();
                    if let Some(insertion) = insertion {
                        insertion.push_partial(partial);
                    }
                }
            }
            EngineProgress::PolishDelta(delta) => {
                let state = self.state.read().expect("backend state lock poisoned");
                ensure_active_session(&state, session_id)?;
                if state.session(session_id).unwrap().phase != DictationPhase::Polishing {
                    return Err(BackendError::new(
                        BackendErrorCode::InvalidState,
                        "polish delta arrived outside the polishing phase",
                    ));
                }
                drop(state);
                if self.trace.enabled() && !delta.text.trim().is_empty() {
                    self.trace.first_content(session_id, true);
                }
                if let Some(insertion) = self
                    .text_insertions
                    .lock()
                    .expect("text insertion registry lock poisoned")
                    .get(&session_id)
                    .and_then(|preparation| preparation.peek())
                    .and_then(|result| result.as_ref().ok())
                    .cloned()
                {
                    insertion.push(&delta);
                }
                self.events
                    .publish(Some(session_id), BackendEventKind::PolishDelta(delta));
            }
        }
        Ok(())
    }
}

impl OpenLessBackend {
    pub(in crate::api) fn engine_progress_sink(&self) -> Arc<dyn EngineProgressSink> {
        Arc::new(BackendEngineProgress {
            trace: Arc::clone(&self.main_dictation_trace),
            events: Arc::clone(&self.events),
            state: Arc::clone(&self.state),
            phase_changed: Arc::clone(&self.phase_changed),
            text_insertions: Arc::clone(&self.text_insertions),
            raw_transcripts: Mutex::new(HashMap::new()),
            input_history: Arc::clone(&self.input_history),
            clock: Arc::clone(&self.clock),
            preferences: Arc::clone(&self.preferences),
            text_inserter: Arc::clone(&self.deps.text_inserter),
        })
    }

    pub fn dictation_references_enabled(&self) -> bool {
        self.preferences.dictation_references_enabled()
    }

    /// Keep the capture registered through delivery and failure archiving.
    /// Dropping the lease must not block on I/O or call back into Core.
    pub fn retain_dictation_references(
        &self,
        id: SessionId,
        lease: impl Send + Sync + 'static,
    ) -> bool {
        let mut state = self.state.write().expect("backend state lock poisoned");
        if state.dictation.session_id != Some(id)
            || !matches!(state.dictation.phase, DictationPhase::Starting | DictationPhase::Recording)
            || state.reference_lease.is_some()
        {
            return false;
        }
        state.reference_lease = Some(Box::new(lease));
        true
    }

    /// Cheap status for clipboard workers. Reading a flag must not clone
    /// channels, prompts, style packs and queued jobs on each polling tick.
    pub fn collecting_dictation_references(&self, id: SessionId) -> bool {
        if !self.dictation_references_enabled() {
            return false;
        }
        let state = self.state.read().expect("backend state lock poisoned");
        state.dictation.session_id == Some(id)
            && matches!(
                state.dictation.phase,
                DictationPhase::Starting | DictationPhase::Recording
            )
    }

    /// Speech coordinates exclude material text, so later copies cannot shift
    /// earlier anchors. A new recording has a valid empty (zero) coordinate.
    pub fn dictation_reference_anchor(&self, session_id: SessionId) -> Option<usize> {
        let state = self.state.read().expect("backend state lock poisoned");
        state.session(session_id)?;
        Some(
            state
                .transcripts
                .get(&session_id)
                .map_or(0, TranscriptAccumulator::char_len),
        )
    }

    /// Seed an already running caption view after a gap or a preference change.
    /// The read lock keeps the text and its event cursor on the same revision.
    pub fn dictation_transcript_snapshot(
        &self,
        id: SessionId,
    ) -> Option<(u64, TranscriptAccumulator)> {
        let state = self.state.read().expect("backend state lock poisoned");
        state.session(id)?;
        let transcript = state.transcripts.get(&id);
        let references = self.deps.text_inserter.dictation_references(id);
        let visible = if references.is_empty() {
            transcript.cloned().unwrap_or_default()
        } else {
            TranscriptAccumulator::from_text(crate::dictation_references::place(
                transcript.map_or("", TranscriptAccumulator::text),
                &references,
                0,
                &[],
            ))
        };
        Some((self.events.current_sequence(), visible))
    }

    /// Refresh even when ASR is silent. This never feeds material bytes back to
    /// the ASR accumulator and shares its ordering gate with transcript updates.
    pub fn refresh_dictation_references(&self, session_id: SessionId) {
        let state = self.state.write().expect("backend state lock poisoned");
        let Some(session) = state.session(session_id) else {
            return;
        };
        if !matches!(
            session.phase,
            DictationPhase::Starting | DictationPhase::Recording
        ) {
            return;
        }
        let text = state
            .transcripts
            .get(&session_id)
            .map_or("", |text| text.text());
        let references = self.deps.text_inserter.dictation_references(session_id);
        let text = crate::dictation_references::place(text, &references, 0, &[]);
        self.events.publish(
            Some(session_id),
            BackendEventKind::TranscriptDelta(crate::TranscriptDelta {
                text,
                offset: 0,
                is_final: false,
            }),
        );
        drop(state);
    }
}

#[cfg(test)]
mod tests;
