//! Question recording and recognition, including late native terminal events.

use super::*;

pub struct QaVoiceCaptureSession {
    context: Arc<DictationContext>,
    recording: Mutex<Option<Box<dyn ActiveRecording>>>,
    transcription: Option<Arc<dyn TranscriptionSession>>,
    pcm: Option<Arc<CapturedPcm>>,
    recording_progress: Arc<QaRecordingProgress>,
    lifecycle: Arc<VoiceCaptureLifecycle>,
    task_spawner: Arc<dyn TaskSpawner>,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct QaVoiceCaptureResult {
    pub transcript: Option<String>,
    pub audio_wav: Option<Vec<u8>>,
    pub duration_ms: u64,
}

/// Core policy wrapper for a QA microphone stream. Meter rendering remains a
/// Host effect delegated to `progress`; fault, silence and terminal routing do
/// not leave Core and therefore cannot drift between desktop frontends.
struct QaRecordingProgress {
    session_id: SessionId,
    qa: Arc<dyn crate::domains::QaApi>,
    progress: Arc<dyn crate::ports::RecordingProgressSink>,
    task_spawner: Arc<dyn TaskSpawner>,
    started_at: std::time::Instant,
    silence: Mutex<Option<crate::silence_auto_stop::SilenceAutoStop>>,
    terminal: Mutex<QaRecordingTerminalState>,
}

enum QaRecordingTerminal {
    Stop,
    Cancel,
    Fault(BackendError),
}

#[derive(Default)]
struct QaRecordingTerminalState {
    armed: bool,
    dispatched: bool,
    pending: Option<QaRecordingTerminal>,
}

impl QaRecordingProgress {
    fn submit_terminal(&self, terminal: QaRecordingTerminal) {
        {
            let mut state = self.terminal.lock().expect("QA terminal lock poisoned");
            if state.dispatched {
                return;
            }
            if !state.armed {
                // The recorder may fail while `start_qa_voice_capture` is
                // still returning. Keep the first terminal until the Host has
                // installed the capture handle that the Core action will use.
                state.pending.get_or_insert(terminal);
                return;
            }
            state.dispatched = true;
        }
        self.spawn_terminal(terminal);
    }

    fn arm(&self) {
        let pending = {
            let mut state = self.terminal.lock().expect("QA terminal lock poisoned");
            state.armed = true;
            let pending = state.pending.take();
            if pending.is_some() {
                state.dispatched = true;
            }
            pending
        };
        if let Some(terminal) = pending {
            self.spawn_terminal(terminal);
        }
    }

    fn spawn_terminal(&self, terminal: QaRecordingTerminal) {
        let session_id = self.session_id;
        let qa = Arc::clone(&self.qa);
        self.task_spawner.spawn(Box::pin(async move {
            let result = match terminal {
                QaRecordingTerminal::Stop => qa.stop_recording(session_id).await,
                QaRecordingTerminal::Cancel => qa.cancel(Some(session_id)).await,
                QaRecordingTerminal::Fault(error) => qa.recording_fault(session_id, error).await,
            };
            if let Err(error) = result {
                if error.code != BackendErrorCode::Cancelled {
                    log::warn!("failed to apply QA recording terminal: {error}");
                }
            }
        }));
    }
}

impl crate::ports::RecordingProgressSink for QaRecordingProgress {
    fn publish_level(&self, elapsed_ms: u64, level: f32) -> Result<(), BackendError> {
        self.progress.publish_level(elapsed_ms, level)?;
        let decision = self
            .silence
            .lock()
            .expect("QA silence lock poisoned")
            .as_mut()
            .and_then(|detector| {
                // Recorder elapsed time is monotonic and testable; anchoring it
                // here also avoids wall-clock adjustments changing silence
                // semantics midway through a capture.
                let now = self
                    .started_at
                    .checked_add(std::time::Duration::from_millis(elapsed_ms))
                    .unwrap_or_else(std::time::Instant::now);
                detector.on_level(level, now)
            });
        let Some(decision) = decision else {
            return Ok(());
        };

        // `Stop` performs the ordinary finish/transcribe/answer path. A
        // ten-second no-speech result is cancellation, so it must never
        // manufacture an empty QA question.
        self.submit_terminal(match decision {
            crate::silence_auto_stop::SilenceDecision::Stop => QaRecordingTerminal::Stop,
            crate::silence_auto_stop::SilenceDecision::Cancel => QaRecordingTerminal::Cancel,
        });
        Ok(())
    }

    fn publish(&self, event: crate::ports::RecordingEvent) -> Result<(), BackendError> {
        match event {
            crate::ports::RecordingEvent::Level { elapsed_ms, level } => {
                self.publish_level(elapsed_ms, level)
            }
            crate::ports::RecordingEvent::SmartMic(_) => Ok(()),
            crate::ports::RecordingEvent::LimitReached => {
                self.submit_terminal(QaRecordingTerminal::Stop);
                Ok(())
            }
            crate::ports::RecordingEvent::Fatal(error) => {
                self.submit_terminal(QaRecordingTerminal::Fault(error));
                Ok(())
            }
        }
    }
}

impl QaVoiceCaptureSession {
    pub fn context(&self) -> Arc<DictationContext> {
        Arc::clone(&self.context)
    }

    /// Allow queued silence/fault decisions to enter the QA state machine only
    /// after the Host has installed this capture in its session registry.
    #[doc(hidden)]
    pub fn arm_recording_progress(&self) {
        self.recording_progress.arm();
    }

    pub fn finish(
        &self,
    ) -> futures_util::future::BoxFuture<'static, Result<QaVoiceCaptureResult, BackendError>> {
        if let Err(error) = self.lifecycle.begin_finish() {
            return Box::pin(async move { Err(error) });
        }
        let recording = self
            .recording
            .lock()
            .expect("QA voice recording lock poisoned")
            .take();
        let transcription = self.transcription.clone();
        let pcm = self.pcm.clone();
        let lifecycle = Arc::clone(&self.lifecycle);
        let resources = lifecycle.resources();
        own_voice_effect(
            &self.task_spawner,
            Box::pin(async move {
                let _resources = resources;
                let result = async {
                    if let Some(recording) = recording {
                        stop_and_discard_recording(recording).await?;
                    }
                    if lifecycle.is_cancelled() {
                        return Err(VoiceCaptureLifecycle::cancelled_error());
                    }
                    match (&transcription, pcm) {
                        (Some(transcription), None) => {
                            let output = transcription.finish().await?;
                            let transcript = output.text.trim().to_string();
                            if transcript.is_empty() {
                                return Err(BackendError::empty_transcript());
                            }
                            Ok(QaVoiceCaptureResult {
                                transcript: Some(transcript),
                                audio_wav: None,
                                duration_ms: output.duration_ms,
                            })
                        }
                        (None, Some(pcm)) => Ok(QaVoiceCaptureResult {
                            transcript: None,
                            audio_wav: Some(crate::audio::encode_dictation_wav(&pcm.snapshot())?),
                            duration_ms: pcm.duration_ms(),
                        }),
                        _ => Err(BackendError::new(
                            BackendErrorCode::Internal,
                            "QA voice capture has an invalid pipeline shape",
                        )),
                    }
                }
                .await;
                let (result, cancel_provider) = lifecycle.settle(result);
                if cancel_provider {
                    if let Some(transcription) = transcription {
                        let _ = transcription.cancel().await;
                    }
                }
                lifecycle.release_resources();
                result
            }),
        )
    }

    pub fn cancel(&self) -> futures_util::future::BoxFuture<'static, Result<(), BackendError>> {
        if !self.lifecycle.claim_cancel() {
            return Box::pin(async { Ok(()) });
        }
        let recording = self
            .recording
            .lock()
            .expect("QA voice recording lock poisoned")
            .take();
        let transcription = self.transcription.clone();
        let lifecycle = Arc::clone(&self.lifecycle);
        let resources = lifecycle.resources();
        own_voice_effect(
            &self.task_spawner,
            Box::pin(async move {
                let _resources = resources;
                let (recording_result, transcription_result) = futures_util::future::join(
                    async move {
                        match recording {
                            Some(recording) => stop_and_discard_recording(recording).await,
                            None => Ok(()),
                        }
                    },
                    async move {
                        match transcription {
                            Some(transcription) => transcription.cancel().await,
                            None => Ok(()),
                        }
                    },
                )
                .await;
                lifecycle.release_resources();
                recording_result.and(transcription_result)
            }),
        )
    }
}

impl OpenLessBackend {
    #[doc(hidden)]
    pub async fn start_qa_voice_capture(
        &self,
        session_id: SessionId,
        options: DictationStartOptions,
        progress: Arc<dyn crate::ports::RecordingProgressSink>,
    ) -> Result<QaVoiceCaptureSession, BackendError> {
        let resources = self.voice_sessions.hold_resources(session_id)?;
        self.authorize_voice_capture(options.audio_source, &resources)
            .await?;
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

    /// Transfer the recording-key prefix into a fresh voice question. Serialize
    /// with physical dictation edges so a delayed prefix release cannot restart
    /// dictation after QA has acquired the microphone.
    pub async fn start_voice_question_from_recording_key(&self) -> Result<(), BackendError> {
        self.deps.services.qa.ensure_voice_questions_available()?;
        let _dispatch = self.hotkey_dispatch_gate.lock().await;
        let snapshot = self.snapshot().dictation;
        if let Some(session_id) = snapshot.session_id {
            if !matches!(
                snapshot.phase,
                DictationPhase::Starting | DictationPhase::Recording
            ) {
                return Err(BackendError::new(
                    BackendErrorCode::Busy,
                    "dictation is finalizing",
                ));
            }
            if let Err(error) = self.cancel_dictation(Some(session_id)).await {
                // The independent combo-abort bridge may have claimed this same
                // prefix already. Its native cleanup still owns the voice lease.
                if self.snapshot().dictation.session_id.is_some()
                    || error.code != BackendErrorCode::InvalidState
                {
                    return Err(error);
                }
            }
        }
        let provisional = std::mem::take(
            &mut *self
                .pending_audio_captures
                .lock()
                .expect("pending audio capture lock poisoned"),
        );
        for capture in provisional.into_values() {
            capture.discard().await?;
        }
        self.hotkey
            .lock()
            .expect("hotkey interpreter lock poisoned")
            .reset();
        // Logical cancellation can precede the final native cleanup hold. Never
        // cancel another domain or open a second microphone during that interval.
        for _ in 0..25 {
            if self.voice_sessions.runtime_restore_idle() {
                return self.deps.services.qa.start_question().await;
            }
            tokio::time::sleep(std::time::Duration::from_millis(20)).await;
        }
        Err(BackendError::new(
            BackendErrorCode::Busy,
            "microphone is still being released",
        ))
    }
}

#[cfg(test)]
mod tests;
