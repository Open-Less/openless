//! Less Computer microphone sessions and transfer into the active conversation.

use super::*;

/// Core-owned audio-to-Agent session shared by native hosts.
///
/// Hosts feed only canonical PCM and observe the existing `TranscriptDelta` /
/// `LessComputerEvent` stream. Provider/model selection, cancellation and Agent
/// submission stay inside Core.
pub struct LessComputerVoiceSession {
    session_id: SessionId,
    control: Arc<VoiceCaptureControl>,
    controls: Arc<Mutex<HashMap<SessionId, Arc<VoiceCaptureControl>>>>,
    less_computer: Arc<dyn crate::domains::LessComputerApi>,
    request: crate::domains::LessComputerRunRequest,
    partials: Arc<VoiceTranscriptSink>,
    archive_successful_recording: bool,
    mode: crate::events::LessComputerVoiceMode,
    feedback: Arc<LessVoiceFeedback>,
}

/// Start options for a Core-owned Less Computer voice capture.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct LessComputerVoiceOptions {
    pub mode: crate::events::LessComputerVoiceMode,
    /// Hotkey captures surface start failures in the conversation stream. A
    /// panel request receives the error from its command and shows it inline.
    pub publish_start_error: bool,
}

impl Default for LessComputerVoiceOptions {
    fn default() -> Self {
        Self {
            mode: crate::events::LessComputerVoiceMode::Submit,
            publish_start_error: true,
        }
    }
}

/// How a finished Less Computer capture was delivered.
#[derive(Debug, Clone, PartialEq)]
pub enum LessComputerVoiceFinish {
    /// The transcript became an Agent turn (hotkey / voice-mode semantics).
    Submitted(crate::domains::LessComputerRunResult),
    /// Dictation only: the transcript was published for the host composer.
    /// An empty transcript means nothing was recognized.
    Dictated { transcript: String },
}

/// Core policy wrapper for Less Computer capture. As with Selection Voice,
/// Stop/Cancel are decisions; closing the platform-owned capture is a narrow
/// host effect requested through `RecordingControlSink`.
struct LessComputerRecordingProgress {
    session_id: SessionId,
    less_computer: Arc<dyn crate::domains::LessComputerApi>,
    control: Arc<dyn crate::ports::RecordingControlSink>,
    task_spawner: Arc<dyn TaskSpawner>,
    started_at: std::time::Instant,
    silence: Mutex<Option<crate::silence_auto_stop::SilenceAutoStop>>,
    feedback: Arc<LessVoiceFeedback>,
}

impl crate::ports::RecordingProgressSink for LessComputerRecordingProgress {
    fn publish_level(&self, elapsed_ms: u64, level: f32) -> Result<(), BackendError> {
        if self.less_computer.capture_cancelled(self.session_id) {
            return Ok(());
        }
        self.feedback.level(elapsed_ms, level);
        let decision = self
            .silence
            .lock()
            .expect("Less Computer silence lock poisoned")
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
        let less_computer = Arc::clone(&self.less_computer);
        let control = Arc::clone(&self.control);
        self.task_spawner.spawn(Box::pin(async move {
            if less_computer.capture_cancelled(session_id) {
                return;
            }
            let action = match decision {
                crate::silence_auto_stop::SilenceDecision::Stop => {
                    crate::events::RecordingControlAction::Stop
                }
                crate::silence_auto_stop::SilenceDecision::Cancel => {
                    if let Err(error) = less_computer.cancel(Some(session_id)).await {
                        log::warn!("failed to cancel silent Less Computer capture: {error}");
                    }
                    crate::events::RecordingControlAction::Cancel
                }
            };
            if let Err(error) = control.request(session_id, action) {
                log::warn!("failed to apply Less Computer recording directive: {error}");
            }
        }));
        Ok(())
    }

    fn publish(&self, event: crate::ports::RecordingEvent) -> Result<(), BackendError> {
        match event {
            crate::ports::RecordingEvent::Level { elapsed_ms, level } => {
                self.publish_level(elapsed_ms, level)
            }
            crate::ports::RecordingEvent::SmartMic(_) => Ok(()),
            crate::ports::RecordingEvent::LimitReached => {
                let session_id = self.session_id;
                let less_computer = Arc::clone(&self.less_computer);
                let control = Arc::clone(&self.control);
                self.task_spawner.spawn(Box::pin(async move {
                    if less_computer.capture_cancelled(session_id) {
                        return;
                    }
                    if let Err(error) =
                        control.request(session_id, crate::events::RecordingControlAction::Stop)
                    {
                        log::warn!("failed to stop Less Computer capture at PCM limit: {error}");
                    }
                }));
                Ok(())
            }
            crate::ports::RecordingEvent::Fatal(error) => {
                let session_id = self.session_id;
                let less_computer = Arc::clone(&self.less_computer);
                let control = Arc::clone(&self.control);
                self.task_spawner.spawn(Box::pin(async move {
                    match less_computer.capture_fault(session_id, error).await {
                        Ok(()) => {
                            if let Err(error) = control
                                .request(session_id, crate::events::RecordingControlAction::Cancel)
                            {
                                log::warn!(
                                    "failed to close faulted Less Computer capture: {error}"
                                );
                            }
                        }
                        Err(error) if error.code == BackendErrorCode::Cancelled => {}
                        Err(error) => {
                            log::warn!("failed to record Less Computer capture fault: {error}")
                        }
                    }
                }));
                Ok(())
            }
        }
    }
}

pub(in crate::api) struct VoiceCaptureControl {
    transcription: Option<Arc<dyn TranscriptionSession>>,
    pcm: Option<Arc<CapturedPcm>>,
    omni: Option<AuxiliaryOmniFinish>,
    recording: Mutex<Option<Box<dyn crate::ports::ActiveRecording>>>,
    closed: std::sync::atomic::AtomicBool,
    resources: Mutex<Option<Arc<crate::voice_session::VoiceResourceHold>>>,
    task_spawner: Arc<dyn TaskSpawner>,
    feedback: Mutex<Option<LessVoiceFeedbackGuard>>,
}

pub(super) struct LessVoiceFeedback {
    publisher: BackendEventPublisher,
    session_id: SessionId,
    mode: crate::events::LessComputerVoiceMode,
    state: Mutex<LessVoiceFeedbackState>,
}

struct LessVoiceFeedbackState {
    phase: crate::events::LessComputerVoicePhase,
    elapsed_ms: u64,
    level: f32,
    transcript: String,
    outcome: Option<crate::events::LessComputerVoiceOutcome>,
}

impl LessVoiceFeedbackState {
    fn new(phase: crate::events::LessComputerVoicePhase) -> Self {
        Self {
            phase,
            elapsed_ms: 0,
            level: 0.0,
            transcript: String::new(),
            outcome: None,
        }
    }
}

impl LessVoiceFeedback {
    fn new(
        publisher: BackendEventPublisher,
        session_id: SessionId,
        mode: crate::events::LessComputerVoiceMode,
        phase: crate::events::LessComputerVoicePhase,
    ) -> Self {
        Self {
            publisher,
            session_id,
            mode,
            state: Mutex::new(LessVoiceFeedbackState::new(phase)),
        }
    }

    fn phase(&self, phase: crate::events::LessComputerVoicePhase) {
        let mut state = self.state.lock().expect("voice feedback lock poisoned");
        if state.phase == crate::events::LessComputerVoicePhase::Idle {
            return;
        }
        state.phase = phase;
        state.level = 0.0;
        // Only a delivered transcript survives into the terminal snapshot;
        // cancelled or failed captures must not leave partial text behind.
        if phase == crate::events::LessComputerVoicePhase::Idle
            && !matches!(
                state.outcome,
                Some(
                    crate::events::LessComputerVoiceOutcome::Committed
                        | crate::events::LessComputerVoiceOutcome::Submitted
                )
            )
        {
            state.transcript.clear();
        }
        self.emit(&state);
    }

    fn level(&self, elapsed_ms: u64, level: f32) {
        let mut state = self.state.lock().expect("voice feedback lock poisoned");
        if !matches!(
            state.phase,
            crate::events::LessComputerVoicePhase::Starting
                | crate::events::LessComputerVoicePhase::Recording
        ) {
            return;
        }
        // AudioRecorder reports levels only after consuming a non-empty PCM
        // frame. A native start receipt alone cannot make capture look ready.
        state.phase = crate::events::LessComputerVoicePhase::Recording;
        state.elapsed_ms = elapsed_ms;
        state.level = level.clamp(0.0, 1.0);
        self.emit(&state);
    }

    /// Mirror the accumulated live transcript while the capture is still open.
    pub(super) fn transcript(&self, text: &str) {
        let mut state = self.state.lock().expect("voice feedback lock poisoned");
        if state.phase == crate::events::LessComputerVoicePhase::Idle || state.transcript == text {
            return;
        }
        state.transcript = text.to_string();
        self.emit(&state);
    }

    /// Record how the capture ends. The terminal `idle` snapshot emitted when
    /// the feedback guard drops carries it; the first recorded outcome wins.
    fn settle(&self, outcome: crate::events::LessComputerVoiceOutcome, transcript: Option<String>) {
        let mut state = self.state.lock().expect("voice feedback lock poisoned");
        if state.phase == crate::events::LessComputerVoicePhase::Idle || state.outcome.is_some() {
            return;
        }
        state.outcome = Some(outcome);
        if let Some(transcript) = transcript {
            state.transcript = transcript;
        }
    }

    fn emit(&self, state: &LessVoiceFeedbackState) {
        let idle = state.phase == crate::events::LessComputerVoicePhase::Idle;
        self.publisher.publish(
            Some(self.session_id),
            BackendEventKind::LessComputerEvent(crate::events::LessComputerEvent {
                seq: None,
                kind: crate::events::LessComputerEventKind::VoiceState {
                    session_id: self.session_id,
                    phase: state.phase,
                    level: state.level,
                    elapsed_ms: state.elapsed_ms,
                    mode: self.mode,
                    transcript: state.transcript.clone(),
                    outcome: if idle { state.outcome } else { None },
                },
            }),
        );
    }
}

struct LessVoiceFeedbackGuard(Arc<LessVoiceFeedback>);
impl Drop for LessVoiceFeedbackGuard {
    fn drop(&mut self) {
        self.0.phase(crate::events::LessComputerVoicePhase::Idle);
    }
}

async fn fail_less_voice_capture(
    less_computer: &Arc<dyn crate::domains::LessComputerApi>,
    session_id: SessionId,
    error: BackendError,
) -> BackendError {
    if error.code == BackendErrorCode::Cancelled {
        let _ = less_computer.abort_capture(session_id);
        return VoiceCaptureLifecycle::cancelled_error();
    }
    // Use the service's atomic terminal claim, shared with native faults and
    // user cancellation. Never expose provider URLs, headers or raw errors.
    let public = BackendError::new(error.code, crate::less_computer::VOICE_CAPTURE_FAILED)
        .retryable(error.retryable);
    match less_computer
        .capture_fault(session_id, public.clone())
        .await
    {
        Err(error) if error.code == BackendErrorCode::Cancelled => {
            VoiceCaptureLifecycle::cancelled_error()
        }
        _ => public,
    }
}

impl VoiceCaptureControl {
    fn take_recording(&self) -> Option<Box<dyn crate::ports::ActiveRecording>> {
        self.recording
            .lock()
            .expect("voice recording lock poisoned")
            .take()
    }

    fn cancel_resources(
        self: &Arc<Self>,
    ) -> futures_util::future::BoxFuture<'static, Result<(), BackendError>> {
        self.closed.store(true, Ordering::Release);
        let control = Arc::clone(self);
        let resources = self
            .resources
            .lock()
            .expect("voice resource lock poisoned")
            .take();
        own_voice_effect(
            &self.task_spawner,
            Box::pin(async move {
                let _resources = resources;
                let recording = match control.take_recording() {
                    Some(recording) => recording.stop().await,
                    None => Ok(()),
                };
                let transcription = match control.transcription.as_ref() {
                    Some(transcription) => transcription.cancel().await,
                    None => Ok(()),
                };
                control
                    .feedback
                    .lock()
                    .expect("voice feedback lock poisoned")
                    .take();
                recording.and(transcription)
            }),
        )
    }
}

struct VoiceControlGuard {
    session_id: SessionId,
    control: Arc<VoiceCaptureControl>,
    controls: Arc<Mutex<HashMap<SessionId, Arc<VoiceCaptureControl>>>>,
}

impl Drop for VoiceControlGuard {
    fn drop(&mut self) {
        // Release the hold first: observers of the terminal idle snapshot may
        // immediately start another capture or text turn.
        self.control
            .resources
            .lock()
            .expect("voice resource lock poisoned")
            .take();
        self.control
            .feedback
            .lock()
            .expect("voice feedback lock poisoned")
            .take();
        let mut controls = self.controls.lock().expect("voice control lock poisoned");
        if controls
            .get(&self.session_id)
            .is_some_and(|current| Arc::ptr_eq(current, &self.control))
        {
            controls.remove(&self.session_id);
        }
    }
}

impl LessComputerVoiceSession {
    pub fn session_id(&self) -> SessionId {
        self.session_id
    }

    /// Feed one 16 kHz / mono / signed 16-bit little-endian PCM frame.
    pub fn feed_pcm(&self, pcm: &[u8]) -> Result<(), BackendError> {
        if self
            .control
            .closed
            .load(std::sync::atomic::Ordering::Acquire)
        {
            return Err(BackendError::new(
                BackendErrorCode::InvalidState,
                "Less Computer voice session is closed",
            ));
        }
        if self.less_computer.capture_cancelled(self.session_id) {
            return Err(BackendError::new(
                BackendErrorCode::Cancelled,
                "Less Computer voice session was cancelled",
            ));
        }
        if pcm.is_empty() || !pcm.len().is_multiple_of(2) {
            return Err(BackendError::new(
                BackendErrorCode::InvalidArgument,
                "Less Computer PCM must be non-empty and contain complete 16-bit samples",
            ));
        }
        if let Some(transcription) = self.control.transcription.as_ref() {
            transcription.consume_pcm_chunk(pcm);
        }
        if let Some(buffer) = self.control.pcm.as_ref() {
            buffer.consume_pcm_chunk(pcm);
        }
        Ok(())
    }

    pub fn cancel(&self) -> futures_util::future::BoxFuture<'static, Result<(), BackendError>> {
        if self
            .control
            .closed
            .swap(true, std::sync::atomic::Ordering::AcqRel)
        {
            return Box::pin(async { Ok(()) });
        }
        self.feedback
            .settle(crate::events::LessComputerVoiceOutcome::Cancelled, None);
        let control = Arc::clone(&self.control);
        let controls = Arc::clone(&self.controls);
        let less_computer = Arc::clone(&self.less_computer);
        let session_id = self.session_id;
        own_voice_effect(
            &self.control.task_spawner,
            Box::pin(async move {
                let guard = VoiceControlGuard {
                    session_id,
                    control: Arc::clone(&control),
                    controls,
                };
                let resource_result = control.cancel_resources().await;
                drop(guard);
                let service_result = less_computer.cancel(Some(session_id)).await;
                let _ = less_computer.abort_capture(session_id);
                resource_result.and(service_result)
            }),
        )
    }

    pub fn mode(&self) -> crate::events::LessComputerVoiceMode {
        self.mode
    }

    /// Stop capture and deliver the transcript according to the session mode:
    /// `Submit` starts an Agent turn, `Dictate` only publishes the text.
    pub fn finish(
        self,
    ) -> futures_util::future::BoxFuture<'static, Result<LessComputerVoiceFinish, BackendError>>
    {
        use crate::events::{LessComputerVoiceMode, LessComputerVoiceOutcome};
        if self
            .control
            .closed
            .swap(true, std::sync::atomic::Ordering::AcqRel)
        {
            return Box::pin(async {
                Err(BackendError::new(
                    BackendErrorCode::Busy,
                    "Less Computer voice session has already been finalized",
                ))
            });
        }
        let control = Arc::clone(&self.control);
        let controls = Arc::clone(&self.controls);
        let transcription = control.transcription.clone();
        let pcm = control.pcm.clone();
        let omni = control.omni.clone();
        let recording = control.take_recording();
        let archive = recording.as_ref().and_then(|recording| recording.archive());
        let archive_successful_recording = self.archive_successful_recording;
        let less_computer = Arc::clone(&self.less_computer);
        let request = self.request;
        let partials = Arc::clone(&self.partials);
        let session_id = self.session_id;
        let mode = self.mode;
        let feedback = Arc::clone(&self.feedback);
        let resources = control
            .resources
            .lock()
            .expect("voice resource lock poisoned")
            .take();
        let task_spawner = Arc::clone(&control.task_spawner);
        let omni_task_spawner = Arc::clone(&task_spawner);
        if let Some(feedback) = control
            .feedback
            .lock()
            .expect("voice feedback lock poisoned")
            .as_ref()
        {
            feedback
                .0
                .phase(crate::events::LessComputerVoicePhase::Transcribing);
        }
        own_voice_effect(
            &task_spawner,
            Box::pin(async move {
                let resources = resources;
                let _guard = VoiceControlGuard {
                    session_id,
                    control,
                    controls,
                };
                if less_computer.capture_cancelled(session_id) {
                    feedback.settle(LessComputerVoiceOutcome::Cancelled, None);
                    if let Some(recording) = recording {
                        let _ = recording.stop().await;
                    }
                    if let Some(transcription) = transcription.as_ref() {
                        let _ = transcription.cancel().await;
                    }
                    drop(resources);
                    drop(_guard);
                    let _ = less_computer.abort_capture(session_id);
                    return Err(BackendError::new(
                        BackendErrorCode::Cancelled,
                        "Less Computer voice session was cancelled",
                    ));
                }
                if let Some(recording) = recording {
                    if let Err(error) = recording.stop().await {
                        if let Some(transcription) = transcription.as_ref() {
                            let _ = transcription.cancel().await;
                        }
                        return Err(fail_less_voice_finish(
                            &less_computer,
                            session_id,
                            &feedback,
                            mode,
                            error,
                        )
                        .await);
                    }
                }
                let transcript = match (&transcription, &pcm, &omni) {
                    (Some(transcription), _, _) => match transcription.finish().await {
                        Ok(output) => output.text,
                        Err(error) => {
                            let _ = transcription.cancel().await;
                            return Err(fail_less_voice_finish(
                                &less_computer,
                                session_id,
                                &feedback,
                                mode,
                                error,
                            )
                            .await);
                        }
                    },
                    (None, Some(pcm), Some(omni)) => {
                        let wav = match crate::audio::encode_dictation_wav(&pcm.snapshot()) {
                            Ok(wav) => wav,
                            Err(error) => {
                                return Err(fail_less_voice_finish(
                                    &less_computer,
                                    session_id,
                                    &feedback,
                                    mode,
                                    error,
                                )
                                .await);
                            }
                        };
                        match crate::cloud_providers::complete_omni_instruction_from_wav(
                            omni.credentials.as_ref(),
                            omni.context.as_ref(),
                            &wav,
                            &omni.system_prompt,
                            omni_task_spawner,
                        )
                        .await
                        {
                            Ok(text) => text,
                            Err(error) => {
                                return Err(fail_less_voice_finish(
                                    &less_computer,
                                    session_id,
                                    &feedback,
                                    mode,
                                    error,
                                )
                                .await);
                            }
                        }
                    }
                    _ => {
                        return Err(fail_less_voice_finish(
                            &less_computer,
                            session_id,
                            &feedback,
                            mode,
                            BackendError::new(
                                BackendErrorCode::Internal,
                                "Less Computer voice capture has an invalid pipeline shape",
                            ),
                        )
                        .await);
                    }
                };
                if less_computer.capture_cancelled(session_id) {
                    feedback.settle(LessComputerVoiceOutcome::Cancelled, None);
                    if let Some(transcription) = transcription.as_ref() {
                        let _ = transcription.cancel().await;
                    }
                    drop(resources);
                    drop(_guard);
                    let _ = less_computer.abort_capture(session_id);
                    return Err(BackendError::new(
                        BackendErrorCode::Cancelled,
                        "Less Computer voice session was cancelled while transcribing",
                    ));
                }
                let transcript = transcript.trim().to_string();
                if transcript.is_empty() {
                    if mode == LessComputerVoiceMode::Dictate {
                        // Silence is not an error for dictation; the composer shows a hint.
                        drop(resources);
                        let _ = less_computer.abort_capture(session_id);
                        feedback.settle(LessComputerVoiceOutcome::Empty, Some(String::new()));
                        drop(_guard);
                        return Ok(LessComputerVoiceFinish::Dictated {
                            transcript: String::new(),
                        });
                    }
                    return Err(fail_less_voice_finish(
                        &less_computer,
                        session_id,
                        &feedback,
                        mode,
                        BackendError::empty_transcript(),
                    )
                    .await);
                }
                // Preserve failed/debug audio, but successful voice-agent ASR obeys
                // the same retention switch as ordinary 1.x dictation. Agent failure
                // after this point is not an ASR failure and must not retain the WAV.
                if !archive_successful_recording {
                    if let Some(archive) = archive.filter(|archive| archive.is_available()) {
                        if let Err(error) = archive.discard().await {
                            log::warn!(
                                "failed to discard successful Less Computer recording: {error}"
                            );
                        }
                    }
                }
                if less_computer.capture_cancelled(session_id) {
                    feedback.settle(LessComputerVoiceOutcome::Cancelled, None);
                    return Err(VoiceCaptureLifecycle::cancelled_error());
                }
                if let Err(error) = partials.publish_final(transcript.clone()) {
                    feedback.settle(LessComputerVoiceOutcome::Failed, None);
                    if mode == LessComputerVoiceMode::Dictate {
                        let _ = less_computer.abort_capture(session_id);
                    }
                    return Err(error);
                }
                if mode == LessComputerVoiceMode::Dictate {
                    // Release the capture and voice hold before the terminal snapshot
                    // so a text submit triggered by the composer never observes it as busy.
                    drop(resources);
                    let _ = less_computer.abort_capture(session_id);
                    feedback.settle(
                        LessComputerVoiceOutcome::Committed,
                        Some(transcript.clone()),
                    );
                    drop(_guard);
                    return Ok(LessComputerVoiceFinish::Dictated { transcript });
                }
                feedback.settle(
                    LessComputerVoiceOutcome::Submitted,
                    Some(transcript.clone()),
                );
                drop(_guard);
                // Keep the hold through capture -> run promotion. If cancellation
                // won immediately before submit, acquire() must reject this old id
                // instead of treating its removed capture as a fresh text request.
                let _resources = resources;
                let mut request = request;
                request.transcript = transcript;
                match less_computer.submit(request).await {
                    Ok(result) => Ok(LessComputerVoiceFinish::Submitted(result)),
                    Err(error) => {
                        let _ = less_computer.abort_capture(session_id);
                        Err(error)
                    }
                }
            }),
        )
    }
}

/// Terminal failure while finishing a capture. Agent-bound captures keep the
/// existing conversation error; dictation never became a turn, so it only
/// releases the capture and reports through its idle snapshot.
async fn fail_less_voice_finish(
    less_computer: &Arc<dyn crate::domains::LessComputerApi>,
    session_id: SessionId,
    feedback: &LessVoiceFeedback,
    mode: crate::events::LessComputerVoiceMode,
    error: BackendError,
) -> BackendError {
    use crate::events::LessComputerVoiceOutcome;
    if mode == crate::events::LessComputerVoiceMode::Dictate {
        let cancelled = error.code == BackendErrorCode::Cancelled
            || less_computer.capture_cancelled(session_id);
        feedback.settle(
            if cancelled {
                LessComputerVoiceOutcome::Cancelled
            } else {
                LessComputerVoiceOutcome::Failed
            },
            None,
        );
        let _ = less_computer.abort_capture(session_id);
        return if cancelled {
            VoiceCaptureLifecycle::cancelled_error()
        } else {
            BackendError::new(error.code, crate::less_computer::VOICE_CAPTURE_FAILED)
                .retryable(error.retryable)
        };
    }
    let public = fail_less_voice_capture(less_computer, session_id, error).await;
    feedback.settle(
        if public.code == BackendErrorCode::Cancelled {
            LessComputerVoiceOutcome::Cancelled
        } else {
            LessComputerVoiceOutcome::Failed
        },
        None,
    );
    public
}

impl AudioConsumer for LessComputerVoiceSession {
    fn consume_pcm_chunk(&self, pcm: &[u8]) {
        let _ = self.feed_pcm(pcm);
    }
}

impl OpenLessBackend {
    /// Reserve one Less Computer voice-capture session before a host starts
    /// its recorder/native ASR resources.
    ///
    /// Core owns the session lease and cancellation identity; the host owns
    /// only the platform capture handles.  The same `session_id` must later be
    /// passed to [`Self::submit_less_computer_with_session`], or released with
    /// [`Self::abort_less_computer_capture`].
    pub fn begin_less_computer_capture(&self, session_id: SessionId) -> Result<(), BackendError> {
        let _runtime = self.runtime_activity.acquire()?;
        if !self.get_preferences().less_computer_available() {
            return Err(BackendError::new(
                BackendErrorCode::PermissionDenied,
                "Less Computer is disabled",
            )
            .retryable(false));
        }
        let dictation_phase = self.snapshot().dictation.phase;
        if dictation_phase != DictationPhase::Idle {
            return Err(BackendError::new(
                BackendErrorCode::Busy,
                "dictation is already active",
            ));
        }
        self.deps.services.less_computer.begin_capture(session_id)
    }

    /// Require this device's explicit opt-in for unfinished features.
    pub fn ensure_testing_features_enabled(&self) -> Result<(), BackendError> {
        crate::settings::ensure_testing_features_enabled(&self.get_preferences())
    }

    /// Return the current Less Computer capture/run session, if any.
    pub fn less_computer_active_session(&self) -> Option<SessionId> {
        self.deps.services.less_computer.active_session()
    }

    #[cfg(test)]
    pub fn voice_sessions_idle_for_test(&self) -> bool {
        self.voice_sessions.runtime_restore_idle()
    }

    /// A host capture is invalid after cancellation, release, replacement or
    /// promotion to an Agent run; only its matching live capture may continue.
    pub fn less_computer_capture_cancelled(&self, session_id: SessionId) -> bool {
        self.deps
            .services
            .less_computer
            .capture_cancelled(session_id)
    }

    /// Release a capture lease that did not reach Agent submission.
    pub fn abort_less_computer_capture(&self, session_id: SessionId) -> Result<(), BackendError> {
        self.deps.services.less_computer.abort_capture(session_id)
    }

    /// Start a Core-owned voice session. The host only needs to feed PCM and
    /// call `finish`/`cancel`; all provider and Agent policy is snapshotted here.
    pub async fn start_less_computer_voice(
        &self,
        session_id: SessionId,
        recording_control: Arc<dyn crate::ports::RecordingControlSink>,
    ) -> Result<LessComputerVoiceSession, BackendError> {
        self.start_less_computer_voice_with(
            session_id,
            recording_control,
            LessComputerVoiceOptions::default(),
        )
        .await
    }

    /// Same as [`Self::start_less_computer_voice`], with an explicit delivery
    /// mode and start-error surface (panel requests report errors inline).
    pub async fn start_less_computer_voice_with(
        &self,
        session_id: SessionId,
        recording_control: Arc<dyn crate::ports::RecordingControlSink>,
        options: LessComputerVoiceOptions,
    ) -> Result<LessComputerVoiceSession, BackendError> {
        let _runtime = self.runtime_activity.acquire()?;
        let preferences = self.get_preferences();
        if !preferences.less_computer_available() {
            return Err(BackendError::new(
                BackendErrorCode::PermissionDenied,
                "Less Computer is disabled",
            )
            .retryable(false));
        }
        if self.snapshot().dictation.phase != DictationPhase::Idle {
            return Err(BackendError::new(
                BackendErrorCode::Busy,
                "dictation is already active",
            ));
        }
        self.deps.services.less_computer.begin_capture(session_id)?;
        let resources = self.voice_sessions.hold_resources(session_id)?;
        let feedback = Arc::new(LessVoiceFeedback::new(
            self.event_publisher(),
            session_id,
            options.mode,
            crate::events::LessComputerVoicePhase::Starting,
        ));
        feedback.phase(crate::events::LessComputerVoicePhase::Starting);
        let feedback_guard = LessVoiceFeedbackGuard(Arc::clone(&feedback));
        let result = async {
            // Reserve before the first await so Esc can revoke even a cold start.
            let ensure_capture = || {
                if self.less_computer_capture_cancelled(session_id) {
                    let _ = self.deps.services.less_computer.abort_capture(session_id);
                    return Err(BackendError::new(
                        BackendErrorCode::Cancelled,
                        "Less Computer voice session was cancelled while starting",
                    ));
                }
                Ok(())
            };
            let qa = self.deps.services.qa.snapshot().await;
            ensure_capture()?;
            if qa.is_ok_and(|snapshot| {
                matches!(
                    snapshot.phase,
                    crate::domains::QaPhase::Recording
                        | crate::domains::QaPhase::Thinking
                        | crate::domains::QaPhase::AwaitingApproval
                )
            }) {
                let _ = self.deps.services.less_computer.abort_capture(session_id);
                return Err(BackendError::new(
                    BackendErrorCode::Busy,
                    "QA voice session is already active",
                ));
            }
            let selection_voice = self.deps.services.selection_voice.snapshot().await;
            ensure_capture()?;
            if selection_voice.is_ok_and(|snapshot| {
                matches!(
                    snapshot.phase,
                    crate::domains::SelectionVoicePhase::Recording
                        | crate::domains::SelectionVoicePhase::Processing
                        | crate::domains::SelectionVoicePhase::AwaitingIntent
                        | crate::domains::SelectionVoicePhase::Applying
                )
            }) {
                let _ = self.deps.services.less_computer.abort_capture(session_id);
                return Err(BackendError::new(
                    BackendErrorCode::Busy,
                    "selection voice session is already active",
                ));
            }
            if let Err(error) = self.deps.host_actions.request(HostAction::ShowLessComputer) {
                let _ = self.deps.services.less_computer.abort_capture(session_id);
                return Err(error);
            }
            if let Err(error) = self
                .authorize_voice_capture(DictationAudioSource::Microphone, &resources)
                .await
            {
                let _ = self.deps.services.less_computer.abort_capture(session_id);
                return Err(error);
            }
            ensure_capture()?;
            let context = match self
                .capture_dictation_context(
                    &DictationStartOptions::default(),
                    DictationContextPurpose::AuxiliaryVoice,
                )
                .await
            {
                Ok(context) => Arc::new(context),
                Err(error) => {
                    let _ = self.deps.services.less_computer.abort_capture(session_id);
                    return Err(error);
                }
            };
            ensure_capture()?;
            let partials = Arc::new(VoiceTranscriptSink {
                publisher: self.event_publisher(),
                session_id,
                transcript: Mutex::new(crate::types::TranscriptAccumulator::default()),
                feedback: Some(Arc::clone(&feedback)),
            });
            let started_at = std::time::Instant::now();
            let recording_progress = Arc::new(LessComputerRecordingProgress {
                session_id,
                less_computer: Arc::clone(&self.deps.services.less_computer),
                control: recording_control,
                task_spawner: Arc::clone(&self.deps.task_spawner),
                started_at,
                silence: Mutex::new(context.recording.silence_after_ms.map(|silence_ms| {
                    crate::silence_auto_stop::SilenceAutoStop::new(
                        std::time::Duration::from_millis(silence_ms),
                        started_at,
                    )
                })),
                feedback: Arc::clone(&feedback),
            });
            let omni_finish = AuxiliaryOmniFinish {
                credentials: Arc::clone(&self.deps.credential_store),
                context: Arc::clone(&context),
                system_prompt: crate::prompts::auxiliary_voice_omni_instruction_prompt(),
            };
            let (transcription, recording, pcm, omni) = if context.pipeline_mode
                == crate::shared_types::PipelineMode::Multimodal
            {
                let audio_capture = own_voice_start(
                    &self.deps.task_spawner,
                    Arc::clone(&resources),
                    self.deps.dictation_engine.start_audio_capture(
                        session_id,
                        Arc::clone(&context),
                        Arc::clone(&recording_progress)
                            as Arc<dyn crate::ports::RecordingProgressSink>,
                        resources.cancel.clone(),
                    ),
                    |capture| {
                        Box::pin(async move { stop_and_discard_recording(capture.recording).await })
                    },
                )
                .await;
                match audio_capture {
                    Ok(capture) => (
                        None,
                        Some(capture.recording),
                        Some(capture.pcm),
                        Some(omni_finish),
                    ),
                    Err(error) if error.code == BackendErrorCode::Unsupported => {
                        // Host/external PCM feed path (same seam as ASR Unsupported).
                        ensure_capture()?;
                        (
                            None,
                            None,
                            Some(Arc::new(CapturedPcm::default())),
                            Some(omni_finish),
                        )
                    }
                    Err(error) => {
                        let _ = self.deps.services.less_computer.abort_capture(session_id);
                        return Err(error);
                    }
                }
            } else {
                let voice_capture = own_voice_start(
                    &self.deps.task_spawner,
                    Arc::clone(&resources),
                    self.deps.dictation_engine.start_voice_capture(
                        session_id,
                        Arc::clone(&context),
                        Arc::clone(&partials) as Arc<dyn TextStreamSink>,
                        Arc::clone(&recording_progress)
                            as Arc<dyn crate::ports::RecordingProgressSink>,
                        resources.cancel.clone(),
                    ),
                    discard_voice_capture,
                )
                .await;
                match voice_capture {
                    Ok(capture) => (
                        Some(capture.transcription),
                        Some(capture.recording),
                        None,
                        None,
                    ),
                    Err(error) if error.code == BackendErrorCode::Unsupported => {
                        ensure_capture()?;
                        match own_voice_start(
                            &self.deps.task_spawner,
                            Arc::clone(&resources),
                            Arc::clone(&self.deps.dictation_engine)
                                .start_transcription_with_progress(
                                    Arc::clone(&self.deps.task_spawner),
                                    session_id,
                                    Arc::clone(&context),
                                    Arc::clone(&partials) as Arc<dyn TextStreamSink>,
                                    Arc::clone(&recording_progress)
                                        as Arc<dyn crate::ports::RecordingProgressSink>,
                                ),
                            |transcription| transcription.cancel(),
                        )
                        .await
                        {
                            Ok(session) => (Some(session), None, None, None),
                            Err(error) => {
                                let _ = self.deps.services.less_computer.abort_capture(session_id);
                                return Err(error);
                            }
                        }
                    }
                    Err(error) => {
                        let _ = self.deps.services.less_computer.abort_capture(session_id);
                        return Err(error);
                    }
                }
            };
            let request = if self.less_computer_capture_cancelled(session_id) {
                Err(BackendError::new(
                    BackendErrorCode::Cancelled,
                    "Less Computer voice session was cancelled while starting",
                ))
            } else {
                self.build_less_computer_request(session_id, String::new(), &preferences)
            };
            let request = match request {
                Ok(request) => request,
                Err(error) => {
                    let less_computer = Arc::clone(&self.deps.services.less_computer);
                    let transcription = transcription.clone();
                    let _ = own_voice_effect(
                        &self.deps.task_spawner,
                        Box::pin(async move {
                            let _resources = resources;
                            if let Some(recording) = recording {
                                let _ = recording.stop().await;
                            }
                            if let Some(transcription) = transcription {
                                let _ = transcription.cancel().await;
                            }
                            less_computer.abort_capture(session_id)
                        }),
                    )
                    .await;
                    return Err(error);
                }
            };
            let control = Arc::new(VoiceCaptureControl {
                transcription,
                pcm,
                omni,
                recording: Mutex::new(recording),
                closed: std::sync::atomic::AtomicBool::new(false),
                resources: Mutex::new(Some(resources)),
                task_spawner: Arc::clone(&self.deps.task_spawner),
                feedback: Mutex::new(Some(feedback_guard)),
            });
            self.less_computer_voice_controls
                .lock()
                .expect("voice control lock poisoned")
                .insert(session_id, Arc::clone(&control));
            if let Err(error) = ensure_capture() {
                let _guard = VoiceControlGuard {
                    session_id,
                    control: Arc::clone(&control),
                    controls: Arc::clone(&self.less_computer_voice_controls),
                };
                let _ = control.cancel_resources().await;
                return Err(error);
            }
            Ok(LessComputerVoiceSession {
                session_id,
                control,
                controls: Arc::clone(&self.less_computer_voice_controls),
                less_computer: Arc::clone(&self.deps.services.less_computer),
                request,
                partials,
                archive_successful_recording: context.recording.archive_successful_recording,
                mode: options.mode,
                feedback: Arc::clone(&feedback),
            })
        }
        .await;
        if let Err(error) = &result {
            if options.publish_start_error && error.code != BackendErrorCode::Cancelled {
                self.event_publisher().publish(
                    Some(session_id),
                    BackendEventKind::LessComputerEvent(crate::events::LessComputerEvent {
                        seq: None,
                        kind: crate::events::LessComputerEventKind::Error {
                            message: error.message.clone(),
                        },
                    }),
                );
            }
        }
        result
    }

    /// Interpret Less Computer hotkey edges with the same Hold/Toggle/Auto
    /// preference used by the other voice entry points.
    pub fn dispatch_less_computer_hotkey_edge(
        &self,
        edge: DictationHotkeyEdge,
    ) -> LessComputerHotkeyAction {
        use crate::shared_types::HotkeyMode;

        const AUTO_HOLD_THRESHOLD: std::time::Duration = std::time::Duration::from_millis(350);
        let mode = self.get_preferences().hotkey.mode;
        let active = self.less_computer_active_session().is_some();
        match edge {
            DictationHotkeyEdge::Combined { .. } => {
                let created_by_press = self
                    .less_computer_hotkey_press_at
                    .lock()
                    .expect("Less Computer hotkey timestamp lock poisoned")
                    .take()
                    .is_some();
                if active && created_by_press {
                    LessComputerHotkeyAction::Cancel
                } else {
                    LessComputerHotkeyAction::Noop
                }
            }
            DictationHotkeyEdge::Pressed { at, .. } if !active => {
                *self
                    .less_computer_hotkey_press_at
                    .lock()
                    .expect("Less Computer hotkey timestamp lock poisoned") = Some(at);
                LessComputerHotkeyAction::Start
            }
            DictationHotkeyEdge::Pressed { .. } => match mode {
                HotkeyMode::Toggle | HotkeyMode::DoubleClick | HotkeyMode::Auto => {
                    *self
                        .less_computer_hotkey_press_at
                        .lock()
                        .expect("Less Computer hotkey timestamp lock poisoned") = None;
                    LessComputerHotkeyAction::Finish
                }
                HotkeyMode::Hold => LessComputerHotkeyAction::Noop,
            },
            DictationHotkeyEdge::Released { at, .. } => {
                let pressed_at = self
                    .less_computer_hotkey_press_at
                    .lock()
                    .expect("Less Computer hotkey timestamp lock poisoned")
                    .take();
                match mode {
                    HotkeyMode::Hold if active => LessComputerHotkeyAction::Finish,
                    HotkeyMode::Auto
                        if active
                            && pressed_at.is_some_and(|pressed| {
                                at.saturating_duration_since(pressed) >= AUTO_HOLD_THRESHOLD
                            }) =>
                    {
                        LessComputerHotkeyAction::Finish
                    }
                    HotkeyMode::Toggle
                    | HotkeyMode::DoubleClick
                    | HotkeyMode::Auto
                    | HotkeyMode::Hold => LessComputerHotkeyAction::Noop,
                }
            }
        }
    }

    /// Run one Less Computer turn using the preferences snapshot owned by
    /// Core. Hosts pass only user text; provider, model, permission, workdir,
    /// continuation and guard policy are resolved here before reaching the
    /// native runtime Adapter.
    pub async fn submit_less_computer(
        &self,
        transcript: String,
    ) -> Result<LessComputerRunResult, BackendError> {
        self.submit_less_computer_with_session(SessionId::new(), transcript)
            .await
    }

    /// Run one Less Computer turn with a host-owned session identifier.
    ///
    /// Audio-capable hosts use this overload so a physical hotkey release or
    /// Esc can cancel the same Core run that owns the transcript.  The host
    /// still supplies no provider policy; all preferences and safety rules are
    /// resolved here exactly as in [`Self::submit_less_computer`].
    pub async fn submit_less_computer_with_session(
        &self,
        session_id: SessionId,
        transcript: String,
    ) -> Result<LessComputerRunResult, BackendError> {
        let _runtime = self.runtime_activity.acquire()?;
        let preferences = self.get_preferences();
        if !preferences.less_computer_available() {
            return Err(BackendError::new(
                BackendErrorCode::PermissionDenied,
                "Less Computer is disabled",
            )
            .retryable(false));
        }
        self.deps
            .host_actions
            .request(HostAction::ShowLessComputer)?;
        let request = self.build_less_computer_request(session_id, transcript, &preferences)?;
        self.deps.services.less_computer.submit(request).await
    }

    fn build_less_computer_request(
        &self,
        session_id: SessionId,
        transcript: String,
        preferences: &UserPreferences,
    ) -> Result<LessComputerRunRequest, BackendError> {
        let provider = CodingAgentProvider::from_pref(&preferences.coding_agent_provider);
        Ok(LessComputerRunRequest {
            session_id,
            transcript,
            provider,
            executable: Some(normalize_coding_agent_executable(
                provider,
                preferences.coding_agent_exe.clone(),
            )?),
            model: resolve_coding_agent_model(provider, preferences.coding_agent_model.clone()),
            permission_mode: normalize_less_computer_permission_mode(
                provider,
                &preferences.coding_agent_permission_mode,
            ),
            workdir: normalize_coding_agent_workdir(
                preferences.coding_agent_workdir.clone(),
                self.config.home_dir.clone(),
            )?,
            continue_session: false,
            continuation_context: None,
            approved_patterns: Vec::new(),
        })
    }

    /// Cancel a Less Computer run through its instance-local Core state.
    pub async fn cancel_less_computer(
        &self,
        session_id: Option<SessionId>,
    ) -> Result<(), BackendError> {
        let Some(session_id) = session_id.or_else(|| self.less_computer_active_session()) else {
            return Ok(());
        };
        own_voice_effect(
            &self.deps.task_spawner,
            self.less_computer_cancellation(session_id),
        )
        .await
    }

    pub(in crate::api) fn less_computer_cancellation(
        &self,
        session_id: SessionId,
    ) -> BoxFuture<'static, Result<(), BackendError>> {
        let control = self
            .less_computer_voice_controls
            .lock()
            .expect("voice control lock poisoned")
            .get(&session_id)
            .cloned();
        let controls = Arc::clone(&self.less_computer_voice_controls);
        let less_computer = Arc::clone(&self.deps.services.less_computer);
        Box::pin(async move {
            let service_result = less_computer.cancel(Some(session_id)).await;
            let resource_result = match control {
                Some(control) => {
                    let _guard = VoiceControlGuard {
                        session_id,
                        control: Arc::clone(&control),
                        controls,
                    };
                    control.cancel_resources().await
                }
                None => Ok(()),
            };
            let _ = less_computer.abort_capture(session_id);
            resource_result.and(service_result)
        })
    }
}

#[cfg(test)]
mod tests;
