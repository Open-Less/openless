//! Ownership shared by all auxiliary voice captures and the selection recorder.

mod less_computer;
mod qa;

use super::*;
use less_computer::LessVoiceFeedback;
pub(super) use less_computer::VoiceCaptureControl;
pub use less_computer::{LessComputerVoiceFinish, LessComputerVoiceOptions, LessComputerVoiceSession};
pub use qa::{QaVoiceCaptureResult, QaVoiceCaptureSession};

pub struct VoiceTranscriptionSession {
    session_id: SessionId,
    /// Traditional ASR session. Absent when multimodal Omni will produce text.
    transcription: Option<Arc<dyn TranscriptionSession>>,
    /// Multimodal PCM buffer filled by `start_audio_capture` (or host feed).
    pcm: Option<Arc<CapturedPcm>>,
    /// Credentials + context + prompt for Omni finish. Present with `pcm`.
    omni: Option<AuxiliaryOmniFinish>,
    recording: Mutex<Option<Box<dyn crate::ports::ActiveRecording>>>,
    partials: Arc<VoiceTranscriptSink>,
    lifecycle: Arc<VoiceCaptureLifecycle>,
    task_spawner: Arc<dyn TaskSpawner>,
}

/// Shared Omni finish inputs for Selection Voice / Less Computer multimodal.
#[derive(Clone)]
pub(super) struct AuxiliaryOmniFinish {
    pub(super) credentials: Arc<dyn CredentialStore>,
    pub(super) context: Arc<DictationContext>,
    pub(super) system_prompt: String,
}

#[derive(Default, PartialEq, Eq)]
enum VoiceCapturePhase {
    #[default]
    Recording,
    Finishing,
    Completed,
    Cancelled,
}

/// Stopping the microphone begins provider finalization; it does not close
/// the cancellation window. Both voice entry points retain this shared state
/// until the provider result is committed or cancellation wins.
#[derive(Default)]
pub(super) struct VoiceCaptureLifecycle {
    phase: Mutex<VoiceCapturePhase>,
    resources: Mutex<Option<Arc<crate::voice_session::VoiceResourceHold>>>,
}

impl VoiceCaptureLifecycle {
    pub(super) fn with_resources(resources: Arc<crate::voice_session::VoiceResourceHold>) -> Self {
        Self {
            phase: Mutex::default(),
            resources: Mutex::new(Some(resources)),
        }
    }

    pub(super) fn resources(&self) -> Option<Arc<crate::voice_session::VoiceResourceHold>> {
        self.resources
            .lock()
            .expect("voice resource lock poisoned")
            .clone()
    }

    pub(super) fn release_resources(&self) {
        self.resources
            .lock()
            .expect("voice resource lock poisoned")
            .take();
    }

    pub(super) fn begin_finish(&self) -> Result<(), BackendError> {
        let mut phase = self
            .phase
            .lock()
            .expect("voice capture lifecycle lock poisoned");
        match *phase {
            VoiceCapturePhase::Recording => {
                *phase = VoiceCapturePhase::Finishing;
                Ok(())
            }
            VoiceCapturePhase::Cancelled => Err(Self::cancelled_error()),
            _ => Err(BackendError::new(
                BackendErrorCode::InvalidState,
                "voice capture is already finishing or completed",
            )),
        }
    }

    pub(super) fn is_cancelled(&self) -> bool {
        *self
            .phase
            .lock()
            .expect("voice capture lifecycle lock poisoned")
            == VoiceCapturePhase::Cancelled
    }

    /// The winner alone owns provider cancellation. Recorder ownership is
    /// independently transferred with take(), so concurrent finish/cancel can
    /// never stop the native recorder or discard its archive twice.
    pub(super) fn claim_cancel(&self) -> bool {
        let mut phase = self
            .phase
            .lock()
            .expect("voice capture lifecycle lock poisoned");
        if matches!(
            *phase,
            VoiceCapturePhase::Completed | VoiceCapturePhase::Cancelled
        ) {
            return false;
        }
        *phase = VoiceCapturePhase::Cancelled;
        true
    }

    pub(super) fn settle<T>(
        &self,
        result: Result<T, BackendError>,
    ) -> (Result<T, BackendError>, bool) {
        let mut phase = self
            .phase
            .lock()
            .expect("voice capture lifecycle lock poisoned");
        if *phase == VoiceCapturePhase::Cancelled {
            return (Err(Self::cancelled_error()), false);
        }
        let cancel_provider = result.is_err();
        *phase = if cancel_provider {
            VoiceCapturePhase::Cancelled
        } else {
            VoiceCapturePhase::Completed
        };
        (result, cancel_provider)
    }

    pub(super) fn cancelled_error() -> BackendError {
        BackendError::new(BackendErrorCode::Cancelled, "voice capture was cancelled")
    }
}

/// Core-side recording observer for Selection Voice.
///
/// The audio adapter reports only measurements and typed faults. This observer
/// owns the silence state machine and asks the host to close its opaque capture
/// only after Core has chosen the product-level Stop/Cancel outcome.
struct SelectionVoiceRecordingProgress {
    session_id: SessionId,
    selection_voice: Arc<dyn crate::domains::SelectionVoiceApi>,
    control: Arc<dyn crate::ports::RecordingControlSink>,
    events: BackendEventPublisher,
    task_spawner: Arc<dyn TaskSpawner>,
    started_at: std::time::Instant,
    silence: Mutex<Option<crate::silence_auto_stop::SilenceAutoStop>>,
}

/// Voice entries without a product-specific level surface intentionally drop
/// meter updates; their capture/session state is still owned by Core.
#[cfg(test)]
pub(super) struct VoiceRecordingProgress;

#[cfg(test)]
impl crate::ports::RecordingProgressSink for VoiceRecordingProgress {
    fn publish_level(&self, _elapsed_ms: u64, _level: f32) -> Result<(), BackendError> {
        Ok(())
    }
}

impl crate::ports::RecordingProgressSink for SelectionVoiceRecordingProgress {
    fn publish_level(&self, elapsed_ms: u64, level: f32) -> Result<(), BackendError> {
        let level = if level.is_finite() {
            level.clamp(0.0, 1.0)
        } else {
            0.0
        };
        // Shared capsule (Siri / bars) needs live meter updates; silence policy
        // alone previously swallowed every level and left the waveform flat.
        self.events.publish(
            Some(self.session_id),
            BackendEventKind::SelectionVoiceLevel(crate::events::SelectionVoiceRecordingLevel {
                session_id: self.session_id.to_string(),
                level,
                elapsed_ms,
            }),
        );
        let decision = self
            .silence
            .lock()
            .expect("selection voice silence lock poisoned")
            .as_mut()
            .and_then(|detector| {
                let now = self
                    .started_at
                    .checked_add(std::time::Duration::from_millis(elapsed_ms))
                    .unwrap_or_else(std::time::Instant::now);
                detector.on_level(level, now)
            });
        let Some(decision) = decision else {
            return Ok(());
        };

        let session_id = self.session_id;
        let selection_voice = Arc::clone(&self.selection_voice);
        let control = Arc::clone(&self.control);
        self.task_spawner.spawn(Box::pin(async move {
            let action = match decision {
                crate::silence_auto_stop::SilenceDecision::Stop => {
                    crate::events::RecordingControlAction::Stop
                }
                crate::silence_auto_stop::SilenceDecision::Cancel => {
                    // No-speech is a Core terminal state. Publish it before
                    // telling the host to tear down capture so a late native
                    // callback cannot revive the same generation.
                    if let Err(error) = selection_voice.cancel(Some(session_id)).await {
                        log::warn!("failed to cancel silent selection voice session: {error}");
                    }
                    return;
                }
            };
            if let Err(error) = control.request(session_id, action) {
                log::warn!("failed to apply selection voice recording directive: {error}");
            }
        }));
        Ok(())
    }

    fn publish(&self, event: crate::ports::RecordingEvent) -> Result<(), BackendError> {
        match event {
            crate::ports::RecordingEvent::Level { elapsed_ms, level } => {
                self.publish_level(elapsed_ms, level)
            }
            crate::ports::RecordingEvent::SmartMic(status) => {
                self.events.publish(
                    Some(self.session_id),
                    BackendEventKind::SmartMicStatusChanged(status),
                );
                Ok(())
            }
            crate::ports::RecordingEvent::LimitReached => {
                let session_id = self.session_id;
                let control = Arc::clone(&self.control);
                self.task_spawner.spawn(Box::pin(async move {
                    if let Err(error) =
                        control.request(session_id, crate::events::RecordingControlAction::Stop)
                    {
                        log::warn!("failed to stop selection voice at PCM limit: {error}");
                    }
                }));
                Ok(())
            }
            crate::ports::RecordingEvent::Fatal(error) => {
                let session_id = self.session_id;
                let selection_voice = Arc::clone(&self.selection_voice);
                self.task_spawner.spawn(Box::pin(async move {
                    // The service owns both the terminal state and its one
                    // registered Host cleanup callback, including cold starts.
                    match selection_voice.recording_fault(session_id, error).await {
                        Ok(()) => {}
                        Err(error) if error.code == BackendErrorCode::Cancelled => {}
                        Err(error) => {
                            log::warn!("failed to record selection voice capture fault: {error}")
                        }
                    }
                }));
                Ok(())
            }
        }
    }
}

struct VoiceTranscriptSink {
    publisher: crate::events::BackendEventPublisher,
    session_id: SessionId,
    transcript: Mutex<crate::types::TranscriptAccumulator>,
    /// Less Computer mirrors the accumulated transcript into its voice
    /// projection; other voice surfaces only publish `TranscriptDelta`.
    feedback: Option<Arc<LessVoiceFeedback>>,
}

/// Committed native effects outlive the caller waiting on their reply. In
/// particular, dropping an IPC future cannot release a hold while a native
/// spawn_blocking recorder stop or decoder is still running.
pub(super) fn own_voice_effect<T: Send + 'static>(
    spawner: &Arc<dyn TaskSpawner>,
    effect: futures_util::future::BoxFuture<'static, Result<T, BackendError>>,
) -> futures_util::future::BoxFuture<'static, Result<T, BackendError>> {
    let (sender, receiver) = tokio::sync::oneshot::channel();
    spawner.spawn(Box::pin(async move {
        let _ = sender.send(effect.await);
    }));
    Box::pin(async move {
        receiver.await.map_err(|_| {
            BackendError::new(
                BackendErrorCode::Internal,
                "voice task did not return a result",
            )
        })?
    })
}

pub(super) async fn own_voice_start<T: Send + 'static>(
    spawner: &Arc<dyn TaskSpawner>,
    resources: Arc<crate::voice_session::VoiceResourceHold>,
    start: futures_util::future::BoxFuture<'static, Result<T, BackendError>>,
    cleanup: impl FnOnce(T) -> futures_util::future::BoxFuture<'static, Result<(), BackendError>>
        + Send
        + 'static,
) -> Result<T, BackendError> {
    let (sender, receiver) = tokio::sync::oneshot::channel();
    let (claimed, claim) = tokio::sync::oneshot::channel();
    let slot = Arc::new(Mutex::new(None));
    let task_slot = Arc::clone(&slot);
    let cancel = resources.cancel.clone();
    spawner.spawn(Box::pin(async move {
        if resources.cancel.is_cancelled() {
            let _ = sender.send(Err(VoiceCaptureLifecycle::cancelled_error()));
            return;
        }
        let result = start.await;
        // Even an adapter which cannot interrupt initialization must close a
        // late handle. The resource hold remains live through this cleanup.
        if resources.cancel.is_cancelled() {
            if let Ok(resource) = result {
                let _ = cleanup(resource).await;
            }
            let _ = sender.send(Err(VoiceCaptureLifecycle::cancelled_error()));
        } else {
            match result {
                Ok(resource) => {
                    *task_slot
                        .lock()
                        .expect("voice startup handoff lock poisoned") = Some(resource);
                    // Keep the native handle here until the caller actually
                    // claims it. Sending a handle through oneshot directly can
                    // drop it without stop() if the reply is never consumed.
                    if sender.send(Ok(())).is_err() || claim.await.is_err() {
                        let resource = task_slot
                            .lock()
                            .expect("voice startup handoff lock poisoned")
                            .take();
                        if let Some(resource) = resource {
                            let _ = cleanup(resource).await;
                        }
                    }
                }
                Err(error) => {
                    let _ = sender.send(Err(error));
                }
            }
        }
        drop(resources);
    }));
    receiver.await.map_err(|_| {
        BackendError::new(
            BackendErrorCode::Internal,
            "voice startup task did not return a result",
        )
    })??;
    if cancel.is_cancelled() {
        return Err(VoiceCaptureLifecycle::cancelled_error());
    }
    let resource = slot
        .lock()
        .expect("voice startup handoff lock poisoned")
        .take()
        .ok_or_else(|| {
            BackendError::new(
                BackendErrorCode::Internal,
                "voice startup handle is unavailable",
            )
        })?;
    let _ = claimed.send(());
    Ok(resource)
}

pub(super) fn discard_voice_capture(
    capture: crate::ports::VoiceCapture,
) -> futures_util::future::BoxFuture<'static, Result<(), BackendError>> {
    Box::pin(async move {
        let stopped = capture.recording.stop().await;
        let cancelled = capture.transcription.cancel().await;
        stopped.and(cancelled)
    })
}

impl TextStreamSink for VoiceTranscriptSink {
    fn publish(&self, chunk: TextStreamChunk) -> Result<(), BackendError> {
        let delta = crate::types::TranscriptDelta {
            text: chunk.text,
            offset: chunk.offset,
            is_final: false,
        };
        let mut transcript = self
            .transcript
            .lock()
            .expect("voice transcript lock poisoned");
        transcript.apply(&delta)?;
        if let Some(feedback) = &self.feedback {
            feedback.transcript(transcript.text());
        }
        drop(transcript);
        self.publisher.publish(
            Some(self.session_id),
            BackendEventKind::TranscriptDelta(delta),
        );
        Ok(())
    }
}

impl VoiceTranscriptSink {
    fn publish_final(&self, transcript: String) -> Result<(), BackendError> {
        let mut current = self
            .transcript
            .lock()
            .expect("voice transcript lock poisoned");
        let (offset, text) = match transcript.strip_prefix(current.text()) {
            Some(suffix) => (current.char_len() as u64, suffix.to_string()),
            None => (0, transcript),
        };
        let delta = crate::types::TranscriptDelta {
            text,
            offset,
            is_final: true,
        };
        current.apply(&delta)?;
        drop(current);
        self.publisher.publish(
            Some(self.session_id),
            BackendEventKind::TranscriptDelta(delta),
        );
        Ok(())
    }
}

impl VoiceTranscriptionSession {
    pub fn session_id(&self) -> SessionId {
        self.session_id
    }

    pub fn finish(&self) -> futures_util::future::BoxFuture<'static, Result<String, BackendError>> {
        if let Err(error) = self.lifecycle.begin_finish() {
            return Box::pin(async move { Err(error) });
        }
        let recording = self
            .recording
            .lock()
            .expect("voice transcription recording lock poisoned")
            .take();
        let transcription = self.transcription.clone();
        let pcm = self.pcm.clone();
        let omni = self.omni.clone();
        let partials = Arc::clone(&self.partials);
        let lifecycle = Arc::clone(&self.lifecycle);
        let resources = lifecycle.resources();
        let omni_task_spawner = Arc::clone(&self.task_spawner);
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
                    let transcript = match (&transcription, &pcm, &omni) {
                        (Some(transcription), _, _) => {
                            transcription.finish().await?.text.trim().to_string()
                        }
                        (None, Some(pcm), Some(omni)) => {
                            // #1119 B: multimodal first stage — Omni audio→instruction text.
                            // Host keeps finish() -> String so selection_voice_session stays thin.
                            let wav = crate::audio::encode_dictation_wav(&pcm.snapshot())?;
                            crate::cloud_providers::complete_omni_instruction_from_wav(
                                omni.credentials.as_ref(),
                                omni.context.as_ref(),
                                &wav,
                                &omni.system_prompt,
                                omni_task_spawner,
                            )
                            .await?
                        }
                        _ => {
                            return Err(BackendError::new(
                                BackendErrorCode::Internal,
                                "voice transcription capture has an invalid pipeline shape",
                            ));
                        }
                    };
                    if transcript.is_empty() {
                        return Err(BackendError::empty_transcript());
                    }
                    Ok(transcript)
                }
                .await;
                let (result, cancel_provider) = lifecycle.settle(result);
                if cancel_provider {
                    if let Some(transcription) = transcription.as_ref() {
                        let _ = transcription.cancel().await;
                    }
                }
                lifecycle.release_resources();
                let transcript = result?;
                partials.publish_final(transcript.clone())?;
                Ok(transcript)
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
            .expect("voice transcription recording lock poisoned")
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

pub(super) async fn stop_and_discard_recording(
    recording: Box<dyn ActiveRecording>,
) -> Result<(), BackendError> {
    let archive = recording.archive();
    let stop_result = recording.stop().await;
    let discard_result = match archive.filter(|archive| archive.is_available()) {
        Some(archive) => archive.discard().await,
        None => Ok(()),
    };
    stop_result.and(discard_result)
}

pub(super) struct DiscardTextStream;

impl TextStreamSink for DiscardTextStream {
    fn publish(&self, _chunk: TextStreamChunk) -> Result<(), BackendError> {
        Ok(())
    }
}

impl OpenLessBackend {
    pub(super) fn guide_microphone_access(&self) {
        if let Err(error) = self
            .deps
            .host_actions
            .request(HostAction::OpenSystemSettings("microphone".into()))
        {
            log::warn!(
                "[recording] cannot open microphone settings: {:?}",
                error.code
            );
        }
    }

    pub(super) async fn authorize_voice_capture(
        &self,
        source: DictationAudioSource,
        resources: &crate::voice_session::VoiceResourceHold,
    ) -> Result<(), BackendError> {
        use crate::PermissionState;
        if source != DictationAudioSource::Microphone {
            return Ok(());
        }
        let decision = tokio::select! {
            biased;
            _ = resources.cancel.cancelled() => return Err(VoiceCaptureLifecycle::cancelled_error()),
            result = self.deps.services.platform.microphone_access_for_recording() => result?,
        };
        if resources.cancel.is_cancelled() {
            return Err(VoiceCaptureLifecycle::cancelled_error());
        }
        match decision {
            None | Some(PermissionState::Granted) => Ok(()),
            Some(PermissionState::NoDevice) => Err(BackendError::new(
                BackendErrorCode::Platform,
                "No microphone is connected",
            )),
            Some(PermissionState::Unsupported) => Err(BackendError::new(
                BackendErrorCode::Unsupported,
                "Microphone access is unavailable on this device",
            )),
            Some(
                PermissionState::Denied | PermissionState::Restricted | PermissionState::Unknown,
            ) => {
                self.guide_microphone_access();
                Err(BackendError::new(
                    BackendErrorCode::PermissionDenied,
                    "Allow microphone access in System Settings, then try recording again",
                )
                .retryable(true))
            }
        }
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
        self.authorize_voice_capture(DictationAudioSource::Microphone, &resources)
            .await?;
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
