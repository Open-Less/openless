use super::*;

/// Core-owned audio-to-Agent session shared by native hosts.
///
/// Hosts feed only canonical PCM and observe the existing `TranscriptDelta` /
/// `LessComputerEvent` stream. Provider/model selection, cancellation and Agent
/// submission stay inside Core so Tauri and Linux cannot drift apart.
pub struct LessComputerVoiceSession {
    pub(super) session_id: SessionId,
    pub(super) control: Arc<VoiceCaptureControl>,
    pub(super) controls: Arc<Mutex<HashMap<SessionId, Arc<VoiceCaptureControl>>>>,
    pub(super) less_computer: Arc<dyn crate::domains::LessComputerApi>,
    pub(super) request: crate::domains::LessComputerRunRequest,
    pub(super) partials: Arc<VoiceTranscriptSink>,
    pub(super) archive_successful_recording: bool,
    pub(super) mode: crate::events::LessComputerVoiceMode,
    pub(super) feedback: Arc<LessVoiceFeedback>,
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

pub struct VoiceTranscriptionSession {
    pub(super) session_id: SessionId,
    /// Traditional ASR session. Absent when multimodal Omni will produce text.
    pub(super) transcription: Option<Arc<dyn TranscriptionSession>>,
    /// Multimodal PCM buffer filled by `start_audio_capture` (or host feed).
    pub(super) pcm: Option<Arc<CapturedPcm>>,
    /// Credentials + context + prompt for Omni finish. Present with `pcm`.
    pub(super) omni: Option<AuxiliaryOmniFinish>,
    pub(super) recording: Mutex<Option<Box<dyn crate::ports::ActiveRecording>>>,
    pub(super) partials: Arc<VoiceTranscriptSink>,
    pub(super) lifecycle: Arc<VoiceCaptureLifecycle>,
    pub(super) task_spawner: Arc<dyn TaskSpawner>,
}

/// Shared Omni finish inputs for Selection Voice / Less Computer multimodal.
#[derive(Clone)]
pub(super) struct AuxiliaryOmniFinish {
    pub(super) credentials: Arc<dyn CredentialStore>,
    pub(super) context: Arc<DictationContext>,
    pub(super) system_prompt: String,
}

pub struct QaVoiceCaptureSession {
    pub(super) context: Arc<DictationContext>,
    pub(super) recording: Mutex<Option<Box<dyn ActiveRecording>>>,
    pub(super) transcription: Option<Arc<dyn TranscriptionSession>>,
    pub(super) pcm: Option<Arc<CapturedPcm>>,
    pub(super) recording_progress: Arc<QaRecordingProgress>,
    pub(super) lifecycle: Arc<VoiceCaptureLifecycle>,
    pub(super) task_spawner: Arc<dyn TaskSpawner>,
}

#[derive(Default, PartialEq, Eq)]
pub(super) enum VoiceCapturePhase {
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
    pub(super) phase: Mutex<VoiceCapturePhase>,
    pub(super) resources: Mutex<Option<Arc<crate::voice_session::VoiceResourceHold>>>,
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

    pub(super) fn settle<T>(&self, result: Result<T, BackendError>) -> (Result<T, BackendError>, bool) {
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

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct QaVoiceCaptureResult {
    pub transcript: Option<String>,
    pub audio_wav: Option<Vec<u8>>,
    pub duration_ms: u64,
}

/// Core-side recording observer for Selection Voice.
///
/// The audio adapter reports only measurements and typed faults. This observer
/// owns the silence state machine and asks the host to close its opaque capture
/// only after Core has chosen the product-level Stop/Cancel outcome.
pub(super) struct SelectionVoiceRecordingProgress {
    pub(super) session_id: SessionId,
    pub(super) selection_voice: Arc<dyn crate::domains::SelectionVoiceApi>,
    pub(super) control: Arc<dyn crate::ports::RecordingControlSink>,
    pub(super) events: BackendEventPublisher,
    pub(super) task_spawner: Arc<dyn TaskSpawner>,
    pub(super) started_at: std::time::Instant,
    pub(super) silence: Mutex<Option<crate::silence_auto_stop::SilenceAutoStop>>,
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

/// Core policy wrapper for Less Computer capture. As with Selection Voice,
/// Stop/Cancel are decisions; closing the platform-owned capture is a narrow
/// host effect requested through `RecordingControlSink`.
pub(super) struct LessComputerRecordingProgress {
    pub(super) session_id: SessionId,
    pub(super) less_computer: Arc<dyn crate::domains::LessComputerApi>,
    pub(super) control: Arc<dyn crate::ports::RecordingControlSink>,
    pub(super) task_spawner: Arc<dyn TaskSpawner>,
    pub(super) started_at: std::time::Instant,
    pub(super) silence: Mutex<Option<crate::silence_auto_stop::SilenceAutoStop>>,
    pub(super) feedback: Arc<LessVoiceFeedback>,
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

/// Core policy wrapper for a QA microphone stream. Meter rendering remains a
/// Host effect delegated to `progress`; fault, silence and terminal routing do
/// not leave Core and therefore cannot drift between desktop frontends.
pub(super) struct QaRecordingProgress {
    pub(super) session_id: SessionId,
    pub(super) qa: Arc<dyn crate::domains::QaApi>,
    pub(super) progress: Arc<dyn crate::ports::RecordingProgressSink>,
    pub(super) task_spawner: Arc<dyn TaskSpawner>,
    pub(super) started_at: std::time::Instant,
    pub(super) silence: Mutex<Option<crate::silence_auto_stop::SilenceAutoStop>>,
    pub(super) terminal: Mutex<QaRecordingTerminalState>,
}

pub(super) enum QaRecordingTerminal {
    Stop,
    Cancel,
    Fault(BackendError),
}

#[derive(Default)]
pub(super) struct QaRecordingTerminalState {
    pub(super) armed: bool,
    pub(super) dispatched: bool,
    pub(super) pending: Option<QaRecordingTerminal>,
}

impl QaRecordingProgress {
    pub(super) fn submit_terminal(&self, terminal: QaRecordingTerminal) {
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

    pub(super) fn arm(&self) {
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

    pub(super) fn spawn_terminal(&self, terminal: QaRecordingTerminal) {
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

pub(super) struct VoiceTranscriptSink {
    pub(super) publisher: crate::events::BackendEventPublisher,
    pub(super) session_id: SessionId,
    pub(super) transcript: Mutex<crate::types::TranscriptAccumulator>,
    /// Less Computer mirrors the accumulated transcript into its voice
    /// projection; other voice surfaces only publish `TranscriptDelta`.
    pub(super) feedback: Option<Arc<LessVoiceFeedback>>,
}

pub(super) struct VoiceCaptureControl {
    pub(super) transcription: Option<Arc<dyn TranscriptionSession>>,
    pub(super) pcm: Option<Arc<CapturedPcm>>,
    pub(super) omni: Option<AuxiliaryOmniFinish>,
    pub(super) recording: Mutex<Option<Box<dyn crate::ports::ActiveRecording>>>,
    pub(super) closed: std::sync::atomic::AtomicBool,
    pub(super) resources: Mutex<Option<Arc<crate::voice_session::VoiceResourceHold>>>,
    pub(super) task_spawner: Arc<dyn TaskSpawner>,
    pub(super) feedback: Mutex<Option<LessVoiceFeedbackGuard>>,
}

pub(super) struct LessVoiceFeedback {
    pub(super) publisher: BackendEventPublisher,
    pub(super) session_id: SessionId,
    pub(super) mode: crate::events::LessComputerVoiceMode,
    pub(super) state: Mutex<LessVoiceFeedbackState>,
}

pub(super) struct LessVoiceFeedbackState {
    pub(super) phase: crate::events::LessComputerVoicePhase,
    pub(super) elapsed_ms: u64,
    pub(super) level: f32,
    pub(super) transcript: String,
    pub(super) outcome: Option<crate::events::LessComputerVoiceOutcome>,
}

impl LessVoiceFeedbackState {
    pub(super) fn new(phase: crate::events::LessComputerVoicePhase) -> Self {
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
    pub(super) fn new(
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

    pub(super) fn phase(&self, phase: crate::events::LessComputerVoicePhase) {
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

    pub(super) fn level(&self, elapsed_ms: u64, level: f32) {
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
    pub(super) fn settle(&self, outcome: crate::events::LessComputerVoiceOutcome, transcript: Option<String>) {
        let mut state = self.state.lock().expect("voice feedback lock poisoned");
        if state.phase == crate::events::LessComputerVoicePhase::Idle || state.outcome.is_some() {
            return;
        }
        state.outcome = Some(outcome);
        if let Some(transcript) = transcript {
            state.transcript = transcript;
        }
    }

    pub(super) fn emit(&self, state: &LessVoiceFeedbackState) {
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

pub(super) struct LessVoiceFeedbackGuard(pub(super) Arc<LessVoiceFeedback>);
impl Drop for LessVoiceFeedbackGuard {
    fn drop(&mut self) {
        self.0.phase(crate::events::LessComputerVoicePhase::Idle);
    }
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

pub(super) async fn fail_less_voice_capture(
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
    pub(super) fn take_recording(&self) -> Option<Box<dyn crate::ports::ActiveRecording>> {
        self.recording
            .lock()
            .expect("voice recording lock poisoned")
            .take()
    }

    pub(super) fn cancel_resources(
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

pub(super) struct VoiceControlGuard {
    pub(super) session_id: SessionId,
    pub(super) control: Arc<VoiceCaptureControl>,
    pub(super) controls: Arc<Mutex<HashMap<SessionId, Arc<VoiceCaptureControl>>>>,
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
    pub(super) fn publish_final(&self, transcript: String) -> Result<(), BackendError> {
        let mut current = self
            .transcript
            .lock()
            .expect("voice transcript lock poisoned");
        let (offset, text) = match transcript.strip_prefix(current.text()) {
            Some(suffix) => (current.text().chars().count() as u64, suffix.to_string()),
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
                        BackendError::new(
                            BackendErrorCode::Provider,
                            "transcription provider returned an empty transcript",
                        ),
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
pub(super) async fn fail_less_voice_finish(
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
                        return Err(BackendError::new(
                            BackendErrorCode::Provider,
                            "transcription provider returned an empty transcript",
                        ));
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
                                return Err(BackendError::new(
                                    BackendErrorCode::Provider,
                                    "transcription provider returned an empty transcript",
                                ));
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

impl AudioConsumer for LessComputerVoiceSession {
    fn consume_pcm_chunk(&self, pcm: &[u8]) {
        let _ = self.feed_pcm(pcm);
    }
}
