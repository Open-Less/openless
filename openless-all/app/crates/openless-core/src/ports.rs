use std::future::Future;
use std::path::{Component, Path, PathBuf};
use std::sync::Arc;

use futures_util::future::BoxFuture;

use crate::audio::AudioProcessingConfig;
use crate::dictation_context::DictationContext;
use crate::errors::{BackendError, BackendErrorCode};
use crate::types::{InsertStatus, PolishDelta, SessionId, TranscriptDelta};
use crate::voice_activation::{VoiceActivationConfig, VoiceActivationSignal};

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum HostAction {
    ShowMain,
    FocusMain,
    ShowDictationFeedback,
    HideDictationFeedback,
    ShowSelectionPreview,
    HideSelectionPreview,
    ShowQa,
    HideQa,
    ShowLessComputer,
    OpenExternalUrl(String),
    OpenSystemSettings(String),
    RequestRestart,
    Notify(String),
}

pub trait HostActions: Send + Sync {
    fn request(&self, action: HostAction) -> Result<(), BackendError>;
}

#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct HostContextCapture {
    pub front_app: Option<String>,
    pub cursor_context: Option<String>,
}

/// Native destination and host-context reader captured from one foreground snapshot.
pub struct CapturedTextTarget {
    pub inserter: Arc<dyn TextInserter>,
    pub host_context: Arc<dyn HostContextAdapter>,
}

pub trait HostContextAdapter: Send + Sync {
    /// Captures bounded structured text around the cursor from the frozen control.
    fn capture_document_context(
        &self,
    ) -> BoxFuture<'static, Option<crate::host_document::CursorContext>> {
        Box::pin(async { None })
    }
    /// Local destination identity captured from the focused target.
    fn target_identity(&self) -> Option<crate::host_document::target::HostTargetIdentity> {
        None
    }
    fn validate_target(
        &self,
    ) -> BoxFuture<'static, crate::host_document::target::HostTargetValidation> {
        Box::pin(async { crate::host_document::target::HostTargetValidation::Unavailable })
    }
    fn input_app(&self) -> Option<crate::app_style_routing::InputApp> {
        None
    }
    /// Trusted control role/location label from the frozen insertion target.
    fn input_location(&self) -> Option<String> {
        None
    }
    fn capture_input_location(&self) -> BoxFuture<'static, Option<String>> {
        let location = self.input_location();
        Box::pin(async move { location })
    }
    /// Captures foreground app metadata (without document text when include_cursor is false).
    fn capture(
        &self,
        include_cursor: bool,
    ) -> BoxFuture<'static, Result<HostContextCapture, BackendError>>;
}

pub struct NoopHostContextAdapter;

impl HostContextAdapter for NoopHostContextAdapter {
    fn capture(
        &self,
        _include_cursor: bool,
    ) -> BoxFuture<'static, Result<HostContextCapture, BackendError>> {
        Box::pin(async { Ok(HostContextCapture::default()) })
    }
}

pub struct NoopHostActions;

impl HostActions for NoopHostActions {
    fn request(&self, _action: HostAction) -> Result<(), BackendError> {
        Ok(())
    }
}

/// Sink for semantic wake/finish voice-activation signals.
pub trait VoiceActivationSink: Send + Sync {
    fn publish(&self, signal: VoiceActivationSignal) -> Result<(), BackendError>;
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum VoiceActivationError {
    Unsupported,
    ModelMissing,
    PermissionDenied,
    MicBusy,
    InvalidConfig(String),
    Runtime(String),
}

impl std::fmt::Display for VoiceActivationError {
    fn fmt(&self, formatter: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        match self {
            Self::Unsupported => formatter.write_str("voice activation is unsupported"),
            Self::ModelMissing => formatter.write_str("voice activation model is not installed"),
            Self::PermissionDenied => formatter.write_str("microphone permission was denied"),
            Self::MicBusy => formatter.write_str("microphone is already in use"),
            Self::InvalidConfig(message) | Self::Runtime(message) => formatter.write_str(message),
        }
    }
}

impl std::error::Error for VoiceActivationError {}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct VoiceDictationHandoffRequest {
    pub activation_generation: u64,
}

pub struct VoiceDictationHandoff {
    pub capture: Box<dyn PendingAudioCapture>,
}

/// Host-owned microphone/runtime seam for voice activation.
pub trait VoiceActivationRuntime: Send + Sync + 'static {
    fn set_capture_paused(&self, _revision: u64, _paused: bool) {}

    fn configure(
        &self,
        config: VoiceActivationConfig,
        sink: Arc<dyn VoiceActivationSink>,
    ) -> BoxFuture<'static, Result<Box<dyn VoiceActivationHandle>, VoiceActivationError>>;
}

pub trait VoiceActivationHandle: Send + Sync {
    /// Binds the Core-owned dictation SessionId to the standby runtime.
    fn bind_dictation_session(&self, _session_id: SessionId) {}

    fn handoff_to_dictation(
        &self,
        request: VoiceDictationHandoffRequest,
    ) -> BoxFuture<'static, Result<VoiceDictationHandoff, VoiceActivationError>>;

    fn stop(
        &self,
        reason: crate::voice_activation::VoiceActivationStopReason,
    ) -> BoxFuture<'static, Result<(), VoiceActivationError>>;
}

pub struct UnsupportedVoiceActivationRuntime;

impl VoiceActivationRuntime for UnsupportedVoiceActivationRuntime {
    fn configure(
        &self,
        _config: VoiceActivationConfig,
        _sink: Arc<dyn VoiceActivationSink>,
    ) -> BoxFuture<'static, Result<Box<dyn VoiceActivationHandle>, VoiceActivationError>> {
        Box::pin(async { Err(VoiceActivationError::Unsupported) })
    }
}

/// Resolves a packaged resource path relative to the host bundle.
pub trait ResourceResolver: Send + Sync {
    fn resolve(&self, relative: &Path) -> Result<PathBuf, BackendError>;
}

#[derive(Debug, Clone)]
pub struct DirectoryResourceResolver {
    root: PathBuf,
}

impl DirectoryResourceResolver {
    pub fn new(root: PathBuf) -> Result<Self, BackendError> {
        if root.as_os_str().is_empty() {
            return Err(BackendError::new(
                crate::errors::BackendErrorCode::InvalidArgument,
                "resource root must not be empty",
            ));
        }
        Ok(Self { root })
    }

    pub fn root(&self) -> &Path {
        &self.root
    }
}

impl ResourceResolver for DirectoryResourceResolver {
    fn resolve(&self, relative: &Path) -> Result<PathBuf, BackendError> {
        if relative.as_os_str().is_empty()
            || relative.is_absolute()
            || relative.components().any(|component| {
                matches!(
                    component,
                    Component::ParentDir | Component::RootDir | Component::Prefix(_)
                )
            })
        {
            return Err(BackendError::new(
                crate::errors::BackendErrorCode::InvalidArgument,
                "resource path must be a non-empty relative path without parent traversal",
            ));
        }
        Ok(self.root.join(relative))
    }
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct EngineResult {
    pub raw_text: String,
    pub asr_transcript: Option<String>,
    pub polished_text: String,
    pub polish_source: Option<String>,
    pub duration_ms: u64,
    pub polish_failed: bool,
    pub asr_ms: Option<u64>,
    pub polish_ms: Option<u64>,
    pub has_audio_recording: Option<bool>,
    pub asr_call_label: Option<crate::auxiliary::AsrCallLabel>,
    pub llm_call_label: Option<crate::polish::LlmCallLabel>,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum EngineFailureStage {
    Transcribing,
    Polishing,
}

#[derive(Debug, Clone)]
pub struct EngineFailure {
    pub error: BackendError,
    pub stage: EngineFailureStage,
    pub raw_text: Option<String>,
    pub duration_ms: Option<u64>,
    pub asr_ms: Option<u64>,
    pub polish_ms: Option<u64>,
    pub has_audio_recording: Option<bool>,
    pub asr_call_label: Option<crate::auxiliary::AsrCallLabel>,
    pub llm_call_label: Option<crate::polish::LlmCallLabel>,
}

impl EngineFailure {
    pub fn new(error: BackendError, stage: EngineFailureStage) -> Self {
        Self {
            error,
            stage,
            raw_text: None,
            duration_ms: None,
            asr_ms: None,
            polish_ms: None,
            has_audio_recording: None,
            asr_call_label: None,
            llm_call_label: None,
        }
    }
}

impl From<BackendError> for EngineFailure {
    fn from(error: BackendError) -> Self {
        Self::new(error, EngineFailureStage::Transcribing)
    }
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct PolishOutput {
    pub text: String,
    pub source_text: Option<String>,
    pub llm_call_label: Option<crate::polish::LlmCallLabel>,
}

impl PolishOutput {
    pub fn text(text: impl Into<String>) -> Self {
        Self {
            text: text.into(),
            source_text: None,
            llm_call_label: None,
        }
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum EngineStage {
    Transcribing,
    Polishing,
}

#[derive(Debug, Clone, PartialEq)]
pub enum EngineProgress {
    /// The recorder is registered; provider preparation may still be pending.
    CaptureReady,
    RecordingLevel {
        elapsed_ms: u64,
        level: f32,
    },
    CapturedDurationMs(u64),
    RecordingLimitReached,
    RecordingFault(BackendError),
    Notification(crate::types::NotificationPayload),
    Stage(EngineStage),
    TranscriptDelta(TranscriptDelta),
    PolishDelta(PolishDelta),
}

pub trait EngineProgressSink: Send + Sync {
    /// Snapshot after recorder stop has frozen the last clipboard revision.
    fn dictation_references(&self, _session_id: SessionId) -> Vec<crate::dictation_references::Reference> { Vec::new() }
    fn publish(&self, session_id: SessionId, progress: EngineProgress) -> Result<(), BackendError>;
}

/// Async hook run after ASR and before polish to acquire the FIFO delivery turn.
pub type BeforePolishHook = Box<
    dyn FnOnce(
            SessionId,
        ) -> BoxFuture<'static, Result<Option<Arc<DictationContext>>, BackendError>>
        + Send,
>;

pub trait DictationEngine: Send + Sync + 'static {
    /// Arms provisional memory-only audio capture for a physical hotkey generation.
    fn arm_audio_capture(
        &self,
        _request: CaptureStartRequest,
    ) -> Result<Box<dyn PendingAudioCapture>, BackendError> {
        Err(BackendError::new(
            BackendErrorCode::Unsupported,
            "dictation engine does not expose provisional capture",
        ))
    }

    /// Starts a session by promoting a provisionally armed audio capture.
    fn start_with_audio_capture(
        &self,
        _session_id: SessionId,
        _context: Arc<DictationContext>,
        _progress: Arc<dyn EngineProgressSink>,
        capture: Box<dyn PendingAudioCapture>,
    ) -> BoxFuture<'static, Result<(), BackendError>> {
        Box::pin(async move {
            let _ = capture.discard().await;
            Err(BackendError::new(
                BackendErrorCode::Unsupported,
                "dictation engine does not support provisional capture",
            ))
        })
    }

    fn start(
        &self,
        session_id: SessionId,
        context: Arc<DictationContext>,
        progress: Arc<dyn EngineProgressSink>,
    ) -> BoxFuture<'static, Result<(), BackendError>>;

    fn finish(
        &self,
        session_id: SessionId,
        progress: std::sync::Arc<dyn EngineProgressSink>,
    ) -> BoxFuture<'static, Result<EngineResult, EngineFailure>>;

    /// Finalizes transcription and runs before_polish to enter the FIFO delivery turn.
    fn finish_with_polish_gate(
        self: Arc<Self>,
        session_id: SessionId,
        progress: std::sync::Arc<dyn EngineProgressSink>,
        before_polish: BeforePolishHook,
    ) -> BoxFuture<'static, Result<EngineResult, EngineFailure>> {
        Box::pin(async move {
            if let Some(refreshed) = before_polish(session_id)
                .await
                .map_err(EngineFailure::from)?
            {
                match self.update_context(session_id, refreshed).await {
                    Ok(()) => {}
                    Err(error) if error.code == BackendErrorCode::Unsupported => {}
                    Err(error) => return Err(EngineFailure::from(error)),
                }
            }
            self.finish(session_id, progress).await
        })
    }

    /// Stops recording early while preserving PCM and stop errors for finish().
    fn stop_recording(
        &self,
        _session_id: SessionId,
    ) -> BoxFuture<'static, Result<bool, BackendError>> {
        Box::pin(async { Ok(false) })
    }

    /// Updates the session context before finalization when user intent changes.
    fn update_context(
        &self,
        _session_id: SessionId,
        _context: Arc<DictationContext>,
    ) -> BoxFuture<'static, Result<(), BackendError>> {
        Box::pin(async {
            Err(BackendError::new(
                BackendErrorCode::Unsupported,
                "dictation engine does not support session context updates",
            ))
        })
    }

    /// Starts a provider-only transcription session for externally fed PCM.
    fn start_transcription(
        &self,
        _session_id: SessionId,
        _context: Arc<DictationContext>,
        _partials: Arc<dyn TextStreamSink>,
    ) -> BoxFuture<'static, Result<Arc<dyn TranscriptionSession>, BackendError>> {
        Box::pin(async {
            Err(BackendError::new(
                BackendErrorCode::Unsupported,
                "dictation engine does not expose a standalone transcription session",
            ))
        })
    }

    /// Resolves provider configuration before recording starts without connecting yet.
    fn prepare_transcription(
        self: Arc<Self>,
        session_id: SessionId,
        context: Arc<DictationContext>,
    ) -> BoxFuture<'static, Result<Arc<dyn PreparedTranscription>, BackendError>> {
        Box::pin(async move {
            Ok(Arc::new(DeferredDictationPrepared {
                engine: self,
                session_id,
                context,
            }) as Arc<dyn PreparedTranscription>)
        })
    }

    /// Starts provider-only transcription with progress callbacks.
    fn start_transcription_with_progress(
        self: Arc<Self>,
        task_spawner: Arc<dyn crate::TaskSpawner>,
        session_id: SessionId,
        context: Arc<DictationContext>,
        partials: Arc<dyn TextStreamSink>,
        progress: Arc<dyn RecordingProgressSink>,
    ) -> BoxFuture<'static, Result<Arc<dyn TranscriptionSession>, BackendError>> {
        let preparation = self.prepare_transcription(session_id, Arc::clone(&context));
        Box::pin(async move {
            let prepared = preparation.await?;
            Ok(crate::dictation_engine::buffered_transcription_session(
                prepared,
                context,
                partials,
                progress,
                task_spawner,
            ))
        })
    }

    /// Starts voice capture and buffers PCM while the provider connects.
    fn start_voice_capture(
        &self,
        _session_id: SessionId,
        _context: Arc<DictationContext>,
        _partials: Arc<dyn TextStreamSink>,
        _progress: Arc<dyn RecordingProgressSink>,
        _cancel: crate::CancellationToken,
    ) -> BoxFuture<'static, Result<VoiceCapture, BackendError>> {
        Box::pin(async {
            Err(BackendError::new(
                BackendErrorCode::Unsupported,
                "dictation engine does not expose a voice capture session",
            ))
        })
    }

    #[doc(hidden)]
    fn start_audio_capture(
        &self,
        _session_id: SessionId,
        _context: Arc<DictationContext>,
        _progress: Arc<dyn RecordingProgressSink>,
        _cancel: crate::CancellationToken,
    ) -> BoxFuture<'static, Result<AudioCapture, BackendError>> {
        Box::pin(async {
            Err(BackendError::new(
                BackendErrorCode::Unsupported,
                "dictation engine does not expose a recorder-only voice capture",
            ))
        })
    }

    fn feed_audio(&self, _session_id: SessionId, _pcm: &[u8]) -> Result<(), BackendError> {
        Err(BackendError::new(
            BackendErrorCode::Unsupported,
            "dictation engine does not support external audio",
        ))
    }

    /// Retains an available recording archive during fault cleanup.
    fn retain_failed_recording(&self, _session_id: SessionId) -> Option<Arc<dyn RecordingArchive>> {
        None
    }

    fn cancel(&self, session_id: SessionId) -> BoxFuture<'static, Result<(), BackendError>>;
}

pub struct VoiceCapture {
    pub recording: Box<dyn ActiveRecording>,
    pub transcription: Arc<dyn TranscriptionSession>,
}

pub struct AudioCapture {
    pub recording: Box<dyn ActiveRecording>,
    pub pcm: Arc<CapturedPcm>,
}

#[derive(Default)]
pub struct CapturedPcm {
    bytes: std::sync::Mutex<Vec<u8>>,
}

impl CapturedPcm {
    pub fn snapshot(&self) -> Vec<u8> {
        self.bytes
            .lock()
            .expect("captured PCM lock poisoned")
            .clone()
    }

    pub fn duration_ms(&self) -> u64 {
        (self.bytes.lock().expect("captured PCM lock poisoned").len() as u64).saturating_mul(1_000)
            / (u64::from(crate::DICTATION_SAMPLE_RATE) * 2)
    }
}

impl AudioConsumer for CapturedPcm {
    fn consume_pcm_chunk(&self, pcm: &[u8]) {
        self.bytes
            .lock()
            .expect("captured PCM lock poisoned")
            .extend_from_slice(pcm);
    }
}

/// Sink for canonical 16 kHz / mono / signed 16-bit little-endian PCM chunks.
pub trait AudioConsumer: Send + Sync {
    fn consume_pcm_chunk(&self, pcm: &[u8]);
}

#[derive(Debug, Clone)]
pub enum RecordingEvent {
    Level { elapsed_ms: u64, level: f32 },
    LimitReached,
    Fatal(BackendError),
}

pub trait RecordingProgressSink: Send + Sync {
    fn publish_level(&self, elapsed_ms: u64, level: f32) -> Result<(), BackendError>;

    fn publish(&self, event: RecordingEvent) -> Result<(), BackendError> {
        match event {
            RecordingEvent::Level { elapsed_ms, level } => self.publish_level(elapsed_ms, level),
            RecordingEvent::LimitReached => Err(BackendError::new(
                BackendErrorCode::Unsupported,
                "recording limit stop is not supported",
            )),
            RecordingEvent::Fatal(error) => Err(error),
        }
    }
}

/// Host callback allowing Core recording policy to stop or cancel capture.
pub trait RecordingControlSink: Send + Sync {
    fn request(
        &self,
        session_id: SessionId,
        action: crate::events::RecordingControlAction,
    ) -> Result<(), BackendError>;
}

/// Recoverable recording archive owned by the platform adapter.
pub trait RecordingArchive: Send + Sync {
    fn is_available(&self) -> bool;

    /// Returns the canonical PCM byte length of the finalized archive.
    fn pcm_byte_len(&self) -> BoxFuture<'static, Result<u64, BackendError>> {
        let read = self.read_pcm();
        Box::pin(async move { read.await.map(|pcm| pcm.len() as u64) })
    }

    /// Promotes an undecided capture into the permanent quick-note archive.
    fn promote_to_quick_note(&self) -> BoxFuture<'static, Result<(), BackendError>> {
        Box::pin(async { Ok(()) })
    }

    fn demote_to_ordinary_recording(&self) -> BoxFuture<'static, Result<(), BackendError>> {
        Box::pin(async { Ok(()) })
    }

    fn read_pcm(&self) -> BoxFuture<'static, Result<Vec<u8>, BackendError>> {
        Box::pin(async {
            Err(BackendError::new(
                BackendErrorCode::Unsupported,
                "recording archive cannot provide canonical PCM",
            ))
        })
    }

    fn read_pcm_range(
        &self,
        offset: u64,
        len: usize,
    ) -> BoxFuture<'static, Result<Vec<u8>, BackendError>> {
        let read = self.read_pcm();
        Box::pin(async move {
            let pcm = read.await?;
            let start = usize::try_from(offset).unwrap_or(usize::MAX).min(pcm.len());
            let end = start.saturating_add(len).min(pcm.len());
            Ok(pcm[start..end].to_vec())
        })
    }

    fn write_error(&self) -> Option<String> {
        None
    }

    fn discard(&self) -> BoxFuture<'static, Result<(), BackendError>>;
}

/// Physical hotkey generation request for provisional audio capture.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct CaptureStartRequest {
    pub press_id: u64,
    pub pressed_at: std::time::Instant,
    pub microphone_device_name: Option<String>,
    pub low_latency: bool,
    pub pre_roll_ms: u16,
    pub audio_processing: AudioProcessingConfig,
}

/// Provisional in-memory audio capture awaiting Core promotion or discard.
pub trait PendingAudioCapture: Send {
    fn commit(
        self: Box<Self>,
        session_id: SessionId,
        context: Arc<DictationContext>,
        consumer: Arc<dyn AudioConsumer>,
        progress: Arc<dyn RecordingProgressSink>,
    ) -> BoxFuture<'static, Result<Box<dyn ActiveRecording>, BackendError>>;

    fn discard(self: Box<Self>) -> BoxFuture<'static, Result<(), BackendError>>;
}

/// Platform audio capture adapter producing canonical 16 kHz / mono / s16le PCM.
pub trait AudioRecorder: Send + Sync {
    /// Arms provisional memory-only capture (returns Unsupported if unimplemented).
    fn arm_capture(
        &self,
        _request: CaptureStartRequest,
    ) -> Result<Box<dyn PendingAudioCapture>, BackendError> {
        Err(BackendError::new(
            BackendErrorCode::Unsupported,
            "audio recorder does not support provisional capture",
        ))
    }

    /// Discards a previously armed capture and stops any late native stream.
    fn discard_capture(&self, _press_id: u64) -> BoxFuture<'static, Result<(), BackendError>> {
        Box::pin(async {
            Err(BackendError::new(
                BackendErrorCode::Unsupported,
                "audio recorder does not support provisional capture",
            ))
        })
    }

    fn start(
        &self,
        session_id: SessionId,
        context: Arc<DictationContext>,
        consumer: Arc<dyn AudioConsumer>,
        progress: Arc<dyn RecordingProgressSink>,
    ) -> BoxFuture<'static, Result<Box<dyn ActiveRecording>, BackendError>>;

    fn feed_pcm(&self, _session_id: SessionId, _pcm: &[u8]) -> Result<(), BackendError> {
        Err(BackendError::new(
            BackendErrorCode::Unsupported,
            "audio recorder does not support external PCM",
        ))
    }
}

/// Active recording handle consumed once by stop.
pub trait ActiveRecording: Send {
    fn archive(&self) -> Option<Arc<dyn RecordingArchive>> {
        None
    }

    fn stop(self: Box<Self>) -> BoxFuture<'static, Result<(), BackendError>>;
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct TextStreamChunk {
    pub text: String,
    pub offset: u64,
}

/// Sink for non-final streaming transcript deltas.
pub trait TextStreamSink: Send + Sync {
    fn publish(&self, chunk: TextStreamChunk) -> Result<(), BackendError>;
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct TranscriptOutput {
    pub text: String,
    pub duration_ms: u64,
}

#[derive(Debug, Clone, Default, PartialEq)]
pub struct TranscriptMetadata {
    pub language: Option<String>,
    pub confidence: Option<f32>,
}

pub trait TranscriptionSession: AudioConsumer {
    fn asr_call_label(&self) -> Option<crate::auxiliary::AsrCallLabel> {
        None
    }

    fn transcript_metadata(&self) -> TranscriptMetadata {
        TranscriptMetadata::default()
    }

    /// Drains provider notices discovered during finalization.
    fn take_progress_notifications(&self) -> Vec<crate::types::NotificationPayload> {
        Vec::new()
    }

    fn finish(&self) -> BoxFuture<'static, Result<TranscriptOutput, BackendError>>;
    fn cancel(&self) -> BoxFuture<'static, Result<(), BackendError>>;
}

/// Deferred provider configuration started when recording stops.
pub trait PreparedTranscription: Send + Sync {
    fn start(
        &self,
        partials: Arc<dyn TextStreamSink>,
    ) -> BoxFuture<'static, Result<Arc<dyn TranscriptionSession>, BackendError>>;
}

pub trait TranscriptionEngine: Send + Sync + 'static {
    fn prepare(
        self: Arc<Self>,
        session_id: SessionId,
        context: Arc<DictationContext>,
    ) -> BoxFuture<'static, Result<Arc<dyn PreparedTranscription>, BackendError>> {
        Box::pin(async move {
            Ok(Arc::new(DeferredPreparedTranscription {
                engine: self,
                session_id,
                context,
            }) as Arc<dyn PreparedTranscription>)
        })
    }

    fn start(
        &self,
        session_id: SessionId,
        context: Arc<DictationContext>,
        partials: Arc<dyn TextStreamSink>,
    ) -> BoxFuture<'static, Result<Arc<dyn TranscriptionSession>, BackendError>>;
}

struct DeferredPreparedTranscription<T: TranscriptionEngine + ?Sized> {
    engine: Arc<T>,
    session_id: SessionId,
    context: Arc<DictationContext>,
}

impl<T: TranscriptionEngine + ?Sized> PreparedTranscription for DeferredPreparedTranscription<T> {
    fn start(
        &self,
        partials: Arc<dyn TextStreamSink>,
    ) -> BoxFuture<'static, Result<Arc<dyn TranscriptionSession>, BackendError>> {
        self.engine
            .start(self.session_id, Arc::clone(&self.context), partials)
    }
}

struct DeferredDictationPrepared<T: DictationEngine + ?Sized> {
    engine: Arc<T>,
    session_id: SessionId,
    context: Arc<DictationContext>,
}

impl<T: DictationEngine + ?Sized> PreparedTranscription for DeferredDictationPrepared<T> {
    fn start(
        &self,
        partials: Arc<dyn TextStreamSink>,
    ) -> BoxFuture<'static, Result<Arc<dyn TranscriptionSession>, BackendError>> {
        self.engine
            .start_transcription(self.session_id, Arc::clone(&self.context), partials)
    }
}

pub trait TextPolisher: Send + Sync {
    fn polish(
        &self,
        session_id: SessionId,
        context: Arc<DictationContext>,
        raw_text: String,
        partials: Arc<dyn TextStreamSink>,
    ) -> BoxFuture<'static, Result<PolishOutput, BackendError>>;

    fn cancel(&self, session_id: SessionId) -> BoxFuture<'static, Result<(), BackendError>>;
}

pub trait TextInserter: Send + Sync {
    fn dictation_references(&self, _session_id: SessionId) -> Vec<crate::dictation_references::Reference> { Vec::new() }
    /// Optional post-processing enrichment before history and delivery.
    fn enrich_dictation_text(&self, _session_id: SessionId, text: String, _duration_ms: u64) -> String { text }
    fn defer_preparation_until_stop(&self) -> bool {
        false
    }
    /// Freezes the foreground insertion target and context reader at session start.
    fn capture_target(&self) -> Option<CapturedTextTarget> {
        None
    }

    fn capture_target_for_session(&self, _session_id: SessionId) -> Option<CapturedTextTarget> {
        self.capture_target()
    }

    fn begin(
        &self,
        session_id: SessionId,
        context: Arc<DictationContext>,
    ) -> BoxFuture<'static, Result<Arc<dyn TextInsertionSession>, BackendError>>;
}

pub trait TextInsertionSession: Send + Sync {
    /// Returns whether streaming insertion is supported for the current input state.
    fn supports_streaming(&self) -> bool {
        true
    }

    fn write(&self, text: String) -> BoxFuture<'static, Result<InsertWriteResult, BackendError>>;
    /// Updates the in-place underlined composition text in the target document.
    fn update_composition(&self, text: String) -> BoxFuture<'static, Result<(), BackendError>> {
        let _ = text;
        Box::pin(async {
            Err(BackendError::new(
                BackendErrorCode::Unsupported,
                "composition display is unavailable on this platform",
            ))
        })
    }
    fn copy(&self, text: String) -> BoxFuture<'static, Result<(), BackendError>>;
    fn finish(&self, final_text: String)
        -> BoxFuture<'static, Result<InsertOutcome, BackendError>>;
    fn cancel(&self) -> BoxFuture<'static, Result<(), BackendError>>;
}

/// Core-side sink deciding whether a native document edit matches an insertion.
pub trait EditObservationSink: Send + Sync {
    fn publish_vocabulary_only(&self, edit: crate::host_document::EditPair) -> bool {
        let _ = edit;
        false
    }

    fn observation_id(&self) -> Option<u64> {
        None
    }

    fn session_id(&self) -> Option<SessionId> {
        None
    }

    fn observation_duration(&self) -> std::time::Duration {
        std::time::Duration::from_secs(60)
    }

    fn publish(&self, edit: crate::host_document::EditPair) -> bool;
}

pub trait EditObservationAdapter: Send + Sync {
    fn arm(
        &self,
        typed_text: String,
        sink: Arc<dyn EditObservationSink>,
    ) -> Result<(), BackendError>;

    fn disarm(&self);
}

pub struct NoopEditObservationAdapter;

impl EditObservationAdapter for NoopEditObservationAdapter {
    fn arm(
        &self,
        _typed_text: String,
        _sink: Arc<dyn EditObservationSink>,
    ) -> Result<(), BackendError> {
        Ok(())
    }

    fn disarm(&self) {}
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct InsertWriteResult {
    pub written_chars: usize,
}

pub struct UnsupportedTextInserter;

impl TextInserter for UnsupportedTextInserter {
    fn begin(
        &self,
        _session_id: SessionId,
        _context: Arc<DictationContext>,
    ) -> BoxFuture<'static, Result<Arc<dyn TextInsertionSession>, BackendError>> {
        Box::pin(async {
            Err(BackendError::new(
                crate::errors::BackendErrorCode::Unsupported,
                "text inserter is not configured",
            ))
        })
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, serde::Serialize, serde::Deserialize)]
#[serde(rename_all = "camelCase")]
pub enum InsertOutcome {
    Inserted,
    PasteSent,
    CopiedFallback,
}

impl InsertOutcome {
    pub fn into_status(self) -> InsertStatus {
        match self {
            Self::Inserted => InsertStatus::Inserted,
            Self::PasteSent => InsertStatus::PasteSent,
            Self::CopiedFallback => InsertStatus::CopiedFallback,
        }
    }
}

pub fn boxed<F, T>(future: F) -> BoxFuture<'static, T>
where
    F: Future<Output = T> + Send + 'static,
{
    Box::pin(future)
}

#[cfg(test)]
mod resource_tests {
    use super::*;

    #[test]
    fn directory_resolver_rejects_absolute_and_parent_paths() {
        let resolver = DirectoryResourceResolver::new(PathBuf::from("resources")).unwrap();
        assert_eq!(
            resolver.resolve(Path::new("models/card.json")).unwrap(),
            PathBuf::from("resources/models/card.json")
        );
        assert_eq!(
            resolver.resolve(Path::new("../secret")).unwrap_err().code,
            crate::errors::BackendErrorCode::InvalidArgument
        );
        let absolute = if cfg!(windows) {
            PathBuf::from("C:/secret")
        } else {
            PathBuf::from("/secret")
        };
        assert_eq!(
            resolver.resolve(&absolute).unwrap_err().code,
            crate::errors::BackendErrorCode::InvalidArgument
        );
    }
}
