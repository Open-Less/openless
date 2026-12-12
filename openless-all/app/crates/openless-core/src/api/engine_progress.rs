use super::*;

pub(super) struct BackendEngineProgress {
    pub(super) events: Arc<EventBus>,
    pub(super) state: Arc<RwLock<MutableState>>,
    pub(super) phase_changed: Arc<tokio::sync::Notify>,
    pub(super) text_insertions: Arc<Mutex<HashMap<SessionId, TextInsertionPreparation>>>,
    pub(super) raw_transcripts: Mutex<HashMap<SessionId, TranscriptAccumulator>>,
    pub(super) history: Arc<HistoryStore>,
    pub(super) history_revision: Arc<AtomicU64>,
    pub(super) clock: Arc<dyn Clock>,
    pub(super) preferences: Arc<PreferencesStore>,
    pub(super) text_inserter: Arc<dyn TextInserter>,
}

impl EngineProgressSink for BackendEngineProgress {
    fn dictation_references(&self, session_id: SessionId) -> Vec<crate::dictation_references::Reference> {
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
                let was_ready = state.dictation.recording_ready;
                let prev_level = state.dictation.level;
                let changed_values = !was_ready
                    || state.dictation.elapsed_ms != elapsed_ms
                    || prev_level != level;
                let publish_event = if changed_values {
                    // A silent first frame at 0 ms is still proof that capture
                    // is live. Do not deduplicate it against initial zeroes.
                    state.dictation.recording_ready = true;
                    state.dictation.elapsed_ms = elapsed_ms;
                    state.dictation.level = level;
                    let should_broadcast = if !was_ready {
                        true
                    } else {
                        let last_ms = state
                            .dictation_last_level_publish
                            .filter(|(id, _)| *id == session_id)
                            .map(|(_, ms)| ms);
                        let silence_edge = (prev_level == 0.0) != (level == 0.0);
                        silence_edge
                            || last_ms.is_none_or(|prev| elapsed_ms.saturating_sub(prev) >= 33)
                    };
                    if should_broadcast {
                        state.dictation_last_level_publish = Some((session_id, elapsed_ms));
                        Some((!was_ready, state.dictation.clone()))
                    } else {
                        None
                    }
                } else {
                    None
                };
                drop(state);
                if let Some((durable, snapshot)) = publish_event {
                    let kind = BackendEventKind::DictationStateChanged(snapshot);
                    if durable {
                        self.events.publish(Some(session_id), kind);
                    } else {
                        self.events
                            .publish_coalesced_dictation_level(Some(session_id), kind);
                    }
                }
                if let Some(decision) = silence_decision {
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
                let gate = delta.is_final.then(|| self.history.recording_io(session_id));
                let _io = gate.as_ref().map(|gate| gate.lock().expect("recording IO poisoned"));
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
                        let mut transcript = TranscriptAccumulator::default();
                        if let Some(existing) = state.transcripts.get(&session_id) {
                            let seed = crate::types::TranscriptDelta {
                                text: existing.text().to_string(),
                                offset: 0,
                                is_final: false,
                            };
                            let _ = transcript.apply(&seed);
                        }
                        transcript
                    });
                    raw_transcript.apply(&delta)?;
                    let cleaned = commands.clean(raw_transcript.text());
                    delta = crate::types::TranscriptDelta {
                        text: cleaned,
                        offset: 0,
                        is_final: delta.is_final,
                    };
                }
                let transcript = {
                    let accumulator = state.transcripts.entry(session_id).or_default();
                    accumulator.apply(&delta)?;
                    accumulator.text().to_string()
                };
                let is_partial = !delta.is_final;
                let transcript_chars = transcript.chars().count();
                let elapsed_ms = state.session(session_id).unwrap().elapsed_ms;
                let checkpoint = if delta.is_final && elapsed_ms > crate::long_recording::THRESHOLD_MS {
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
                let references = self.text_inserter.dictation_references(session_id);
                let displayed_transcript = crate::dictation_references::place(&transcript, &references, 0, &[]);
                if !references.is_empty() {
                    delta.text = displayed_transcript.clone();
                    delta.offset = 0;
                }
                self.events
                    .publish(Some(session_id), BackendEventKind::TranscriptDelta(delta.clone()));
                drop(state);
                if let Some(context) = checkpoint {
                    // publish() is synchronous: the finalizer cannot start polishing until
                    // the checkpoint is durable. No global session lock is held during IO.
                    let prefs = self.preferences.get();
                    let mut entry =
                        recording_history_entry(&context, session_id, self.clock.now_utc().to_rfc3339());
                    entry.raw_transcript = transcript;
                    entry.duration_ms = Some(elapsed_ms);
                    if self.history.save_recording_checkpoint(
                        entry,
                        prefs.history_retention_days,
                        prefs.history_max_entries,
                    )? {
                        let revision = self.history_revision.fetch_add(1, Ordering::AcqRel) + 1;
                        self.events.publish(
                            None,
                            BackendEventKind::HistoryChanged(HistoryChange { revision }),
                        );
                    }
                }
                if is_partial {
                    let insertion = self
                        .text_insertions
                        .lock()
                        .expect("text insertion registry lock poisoned")
                        .get(&session_id)
                        .and_then(|preparation| preparation.peek())
                        .and_then(|result| result.as_ref().ok())
                        .cloned();
                    log::info!(
                        "[transcript] partial routed session={} offset={} delta_chars={} accumulated_chars={} insertion_ready={}",
                        session_id,
                        delta.offset,
                        delta.text.chars().count(),
                        transcript_chars,
                        insertion.is_some(),
                    );
                    if let Some(insertion) = insertion {
                        insertion.push_partial(displayed_transcript);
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

/// Which kind of recognizer the next dictation uses — see OpenLessBackend::asr_route().
#[derive(Debug, Clone, Copy, PartialEq, Eq, serde::Serialize)]
#[serde(rename_all = "camelCase")]
pub enum AsrRoute {
    Cloud,
    Local,
    /// Local recognition with no usable polish channel: the raw transcript
    /// is the output (see capture_dictation_context_with_host).
    LocalRaw,
    /// No usable channel: the next dictation would fail to start.
    Unavailable,
}

/// Which recognizer produced the dictations in history — see
/// OpenLessBackend::asr_usage().
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
pub struct AsrUsage {
    pub local: u64,
    pub cloud: u64,
    /// Whether the latest dictation was recognized locally; None without history.
    pub last_local: Option<bool>,
}
