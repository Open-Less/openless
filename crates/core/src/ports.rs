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
    OpenSystemSettings(SettingsPane),
    RevealPath(PathBuf),
    RequestRestart,
    Notify(String),
}


/// Type-safe system settings destination shared by all desktop hosts and UI.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum SettingsPane {
    Microphone,
    Accessibility,
    InputMonitoring,
    Speech,
    Shortcuts,
    LoginItems,
    Privacy,
}

impl SettingsPane {
    /// Linux `permissions.rs` pane name accepted by `open_permission_settings_async`.
    pub fn as_linux_name(self) -> &'static str {
        match self {
            Self::Microphone => "microphone",
            Self::Accessibility => "accessibility",
            Self::InputMonitoring => "input_monitoring",
            Self::Speech => "privacy",
            Self::Shortcuts => "shortcuts",
            Self::LoginItems => "privacy",
            Self::Privacy => "privacy",
        }
    }
}

/// Only `http:` and `https:` URLs with a host and no control characters are allowed.
pub fn validate_external_url(url: &str) -> Result<(), String> {
    if url.chars().any(char::is_control) {
        return Err("external URL contains a control character".into());
    }
    let parsed = url::Url::parse(url).map_err(|error| format!("invalid external URL: {error}"))?;
    match parsed.scheme() {
        "http" | "https" if parsed.host_str().is_some_and(|host| !host.is_empty()) => Ok(()),
        scheme => Err(format!("unsupported external URL scheme: {scheme}")),
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum CapsuleMenu {
    Language,
    Style,
}

#[derive(Clone, Copy, Debug)]
pub enum WindowCommand {
    Snapshot,
    FocusAsk,
    ExpandAsk(bool),
    Menu {
        session: SessionId,
        kind: CapsuleMenu,
        open: bool,
    },
    Transcript {
        session: SessionId,
        visible: bool,
    },
    DismissFallback {
        presentation: Option<u64>,
    },
}

#[derive(Default)]
pub struct WindowState {
    pub session: Option<SessionId>,
    pub transcript_visible: bool,
    pub menu: Option<CapsuleMenu>,
    pub fallback: Option<(u64, f32)>,
}

/// Commands expire in the queue. Only the window owner acknowledges a change.
pub struct WindowRequest {
    pub command: WindowCommand,
    pub deadline: std::time::Instant,
    pub reply: std::sync::mpsc::SyncSender<Result<WindowState, String>>,
}

pub trait HostActions: Send + Sync {
    /// Only hosts whose recording overlay never activates a window may
    /// reveal it while the foreground editor is still being identified.
    fn nonactivating_dictation_feedback(&self) -> bool {
        false
    }

    fn request(&self, action: HostAction) -> Result<(), BackendError>;
}

#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct HostContextCapture {
    pub front_app: Option<String>,
    pub cursor_context: Option<String>,
}

/// The native destination and host-context reader captured from one foreground-target snapshot.
/// Keeping the two adapters together prevents an asynchronous dictation start from reading
/// context from a different application than the one that will receive the insertion.
pub struct CapturedTextTarget {
    pub inserter: Arc<dyn TextInserter>,
    pub host_context: Arc<dyn HostContextAdapter>,
}

pub type BackgroundInputContext = (Option<crate::host_document::CursorContext>, Option<String>);

pub trait HostContextAdapter: Send + Sync {
    /// An optional recording-time document and semantic location that can
    /// arrive after microphone admission. Only for delivery-time destinations.
    fn background_input_context(
        &self,
        _deadline: std::time::Instant,
    ) -> Option<BoxFuture<'static, BackgroundInputContext>> {
        None
    }

    /// Optional structured text from this session's frozen original control.
    /// Called only with cursor-context consent. No native identity or scene
    /// metadata belongs in this value. Legacy hosts keep the existing capture.
    fn capture_document_context(
        &self,
    ) -> BoxFuture<'static, Option<crate::host_document::CursorContext>> {
        Box::pin(async { None })
    }
    /// Local destination evidence from capture time. This is deliberately kept
    /// separate from HostContextCapture, whose text may be sent to a model.
    fn target_identity(&self) -> Option<crate::host_document::target::HostTargetIdentity> {
        None
    }
    /// Native checks may block; hosts must run them off the async worker.
    fn validate_target(
        &self,
    ) -> BoxFuture<'static, crate::host_document::target::HostTargetValidation> {
        Box::pin(async { crate::host_document::target::HostTargetValidation::Unavailable })
    }
    /// Stable identity, when this adapter is attached to a frozen insertion target.
    fn input_app(&self) -> Option<crate::app_style_routing::InputApp> {
        None
    }
    /// Reliable semantic location from the same frozen insertion target, never inferred
    /// from document text or window titles. Called only with cursor context enabled.
    /// Hosts without a trusted control label/role leave this unavailable.
    fn input_location(&self) -> Option<String> {
        None
    }
    /// Optional blocking-host implementation. The result is trusted semantic
    /// vocabulary only; URL/title/page text require a separate per-turn grant.
    fn capture_input_location(&self) -> BoxFuture<'static, Option<String>> {
        let location = self.input_location();
        Box::pin(async move { location })
    }
    /// Capture foreground application metadata for attribution and input policy.
    /// `include_cursor=false` forbids reading document/AX text, not querying the
    /// application identity. Hosts must honor this before any document access.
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

/// Host-owned sink for semantic voice activation signals. Standby recognition
/// must only publish wake/finish commands and runtime state; it must never
/// publish the recognized standby text as a normal transcript delta.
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

/// A single host-owned microphone/runtime seam for voice activation. The Core
/// decides lifecycle and stale-event policy; the host decides how local ASR and
/// the native capture stream are implemented.
pub trait VoiceActivationRuntime: Send + Sync + 'static {
    /// Apply runtime-only standby intent even before a recognizer exists.
    fn set_capture_paused(&self, _revision: u64, _paused: bool) {}

    fn configure(
        &self,
        config: VoiceActivationConfig,
        sink: Arc<dyn VoiceActivationSink>,
    ) -> BoxFuture<'static, Result<Box<dyn VoiceActivationHandle>, VoiceActivationError>>;
}

pub trait VoiceActivationHandle: Send + Sync {
    /// Bind the Core-owned dictation session so finish signals can carry the
    /// same session identity even though the host performs recognition.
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

/// Resolve a packaged resource without exposing a framework-specific resource
/// directory object to the core or UI.
pub trait ResourceResolver: Send + Sync {
    fn resolve(&self, relative: &Path) -> Result<PathBuf, BackendError>;
}

/// Directory-backed resolver shared by native hosts and tests.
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
    /// The final speech already passed through the captured correction rules.
    pub corrections_applied: bool,
    pub raw_text: String,
    pub asr_transcript: Option<String>,
    pub polished_text: String,
    pub polish_source: Option<String>,
    pub duration_ms: u64,
    pub polish_failed: bool,
    pub provider_failure: Option<crate::ProviderFailure>,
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

/// Async hook invoked by two-stage [`DictationEngine`] implementations after
/// transcription completes and before polishing begins.
///
/// The hook acquires the backend's strict FIFO delivery turn (waiting for all
/// earlier submitted segments to complete polishing, insertion, and history
/// persistence), refreshes the session context (e.g., latest `prior_turns`),
/// prepares deferred text insertion, and returns `Some(context)` only when the
/// session context actually changed (or `None` when unchanged).
pub type BeforePolishHook = Box<
    dyn FnOnce(
            SessionId,
        ) -> BoxFuture<'static, Result<Option<Arc<DictationContext>>, BackendError>>
        + Send,
>;

pub trait DictationEngine: Send + Sync + 'static {
    /// Begin host-owned, memory-only capture as soon as a physical generation
    /// is accepted. The returned ticket must be committed or discarded exactly
    /// once by the Core session lifecycle.
    fn arm_audio_capture(
        &self,
        _request: CaptureStartRequest,
    ) -> Result<Box<dyn PendingAudioCapture>, BackendError> {
        Err(BackendError::new(
            BackendErrorCode::Unsupported,
            "dictation engine does not expose provisional capture",
        ))
    }

    /// Start a session by promoting a capture that was armed for the same
    /// physical hotkey generation. The default preserves compatibility with
    /// engines that do not implement provisional capture and discards the
    /// ticket instead of leaking native resources.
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

    /// Finalize transcription concurrently when supported, then invoke
    /// `before_polish` to enter the backend's strict FIFO delivery turn and
    /// receive refreshed context (such as newly persisted `prior_turns`) before
    /// polishing begins.
    ///
    /// Engines that do not split transcription and polishing (such as Omni or
    /// legacy test doubles) inherit this default, which acquires the FIFO turn
    /// first, refreshes context when supported, and delegates to [`Self::finish`].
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

    /// Retain an early stop request, preserving PCM and stop errors for finish().
    /// Returns false until the session is registered, or for legacy engines.
    fn stop_recording(
        &self,
        _session_id: SessionId,
    ) -> BoxFuture<'static, Result<bool, BackendError>> {
        Box::pin(async { Ok(false) })
    }

    /// Replace the immutable session snapshot before finalization when a host
    /// action (translation, destination or output-style selection) changes the
    /// final polish intent. Implementations that retain the context must override this
    /// method; settings are never re-read here.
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

    /// Start only the provider-facing transcription side of a session.
    ///
    /// Voice Agent hosts feed canonical PCM themselves and therefore do not
    /// need the normal recorder/polisher pipeline. Implementations that own a
    /// transcription router can expose the same session-pinned provider here.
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

    /// Resolve the provider-facing side before the host starts recording.
    /// Legacy implementations defer their existing provider-only start until
    /// the returned prepared session is actually started.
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

    /// Provider-only capture variant used by hosts that own the microphone.
    /// It uses the same buffered lifecycle as normal voice capture.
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

    /// Start the microphone before ASR and buffer PCM while the provider connects.
    /// Stable sessions defer provider startup until `TranscriptionSession::finish`.
    /// A handle produced after cancellation must be stopped before this future
    /// settles; Core keeps the voice resource hold for that lifetime.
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
    /// Recorder-only variant with the same cancellation and cleanup contract.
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

    /// Feed canonical PCM into an active externally sourced session.
    fn feed_audio(&self, _session_id: SessionId, _pcm: &[u8]) -> Result<(), BackendError> {
        Err(BackendError::new(
            BackendErrorCode::Unsupported,
            "dictation engine does not support external audio",
        ))
    }

    /// Retain an existing archive during fault cleanup. Availability must be
    /// checked after cancellation has drained the recorder. This never enables
    /// recording storage for a session whose policy did not already allow it.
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

/// Recording-time progress. Implementations must keep callbacks non-blocking.
#[derive(Debug, Clone)]
pub enum RecordingEvent {
    Level { elapsed_ms: u64, level: f32 },
    LimitReached,
    Fatal(BackendError),
}

pub trait RecordingProgressSink: Send + Sync {
    /// A host waiting for a cue or audio route checks this before committing
    /// each irreversible step. Existing observers without a session never cancel.
    fn startup_cancelled(&self) -> bool {
        false
    }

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

/// Narrow callback for a Core-owned recording policy to request a platform
/// effect. The Core decides *when* silence means stop/cancel; the host only
/// closes the opaque microphone/transcription handles it already owns.
pub trait RecordingControlSink: Send + Sync {
    fn request(
        &self,
        session_id: SessionId,
        action: crate::events::RecordingControlAction,
    ) -> Result<(), BackendError>;
}

/// A recoverable recording archive owned by the platform adapter.
///
/// The handle outlives [`ActiveRecording::stop`] so the pipeline can preserve
/// failed recordings while discarding successful recordings according to the
/// immutable session policy.
pub trait RecordingArchive: Send + Sync {
    fn is_available(&self) -> bool;

    /// Validate the finalized canonical archive without loading all audio when
    /// the host can inspect its header and file metadata directly.
    fn pcm_byte_len(&self) -> BoxFuture<'static, Result<u64, BackendError>> {
        let read = self.read_pcm();
        Box::pin(async move { read.await.map(|pcm| pcm.len() as u64) })
    }

    /// Move an undecided capture into the permanent quick-note archive.
    /// Hosts that do not need separate storage can keep the default no-op.
    fn promote_to_quick_note(&self) -> BoxFuture<'static, Result<(), BackendError>> {
        Box::pin(async { Ok(()) })
    }

    /// Move a retained undecided capture back into ordinary debug storage.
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

/// A physical hotkey generation that may begin microphone capture before the
/// Core session has finished preparing its provider and insertion context.
///
/// Hosts must keep the timestamp monotonic and must never reuse a press id for
/// another physical generation.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct CaptureStartRequest {
    pub press_id: u64,
    pub pressed_at: std::time::Instant,
    pub microphone_device_name: Option<String>,
    pub low_latency: bool,
    pub pre_roll_ms: u16,
    pub audio_processing: AudioProcessingConfig,
}

/// An optional host-owned capture that starts before the engine is ready.
/// The host keeps PCM in memory until Core promotes or discards this generation.
/// No archive or provider may observe it before promotion.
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

/// Platform audio capture adapter. The core owns the canonical PCM contract;
/// each host owns device selection, permissions, resampling and the native
/// stream implementation.
pub trait AudioRecorder: Send + Sync {
    /// Arm memory-only capture for a physical hotkey generation. Hosts that do
    /// not support provisional capture keep the existing start path by
    /// returning Unsupported.
    fn arm_capture(
        &self,
        _request: CaptureStartRequest,
    ) -> Result<Box<dyn PendingAudioCapture>, BackendError> {
        Err(BackendError::new(
            BackendErrorCode::Unsupported,
            "audio recorder does not support provisional capture",
        ))
    }

    /// Discard a previously armed generation. This is deliberately async so a
    /// host can join a native startup thread and stop a late stream.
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

    /// Feed canonical PCM into an active externally sourced recording.
    fn feed_pcm(&self, _session_id: SessionId, _pcm: &[u8]) -> Result<(), BackendError> {
        Err(BackendError::new(
            BackendErrorCode::Unsupported,
            "audio recorder does not support external PCM",
        ))
    }
}

/// One active recording resource. `stop` consumes the handle so release can
/// happen at most once even when finish and cancel race.
pub trait ActiveRecording: Send {
    /// Returns the exact archive created for this recording. `None` means the
    /// adapter does not expose archive capability.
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

/// Optional non-final provider deltas. The pipeline owns the final delta so
/// every implementation has identical terminal-event semantics.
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
    /// Detected language, when the ASR provider reports one.
    pub language: Option<String>,
    /// Provider confidence in the final transcript, when available.
    pub confidence: Option<f32>,
}

/// One provider transcription session that receives PCM while recording.
pub trait TranscriptionSession: AudioConsumer {
    fn asr_call_label(&self) -> Option<crate::auxiliary::AsrCallLabel> {
        None
    }

    fn transcript_metadata(&self) -> TranscriptMetadata {
        TranscriptMetadata::default()
    }

    /// Drain provider notices discovered during finalization. This lets a
    /// native adapter report facts such as Foundry GPU-to-CPU fallback without
    /// publishing UI events or inventing host-only callback policy.
    fn take_progress_notifications(&self) -> Vec<crate::types::NotificationPayload> {
        Vec::new()
    }

    fn finish(&self) -> BoxFuture<'static, Result<TranscriptOutput, BackendError>>;
    fn cancel(&self) -> BoxFuture<'static, Result<(), BackendError>>;
}

/// Provider/channel configuration fixed before recording starts. Creating this
/// object must not open a network connection; [`Self::start`] is the delayed
/// provider startup point.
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

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct InsertionSessionPolicy {
    pub allow_streaming: bool,
    pub composition_input: bool,
}

impl Default for InsertionSessionPolicy {
    fn default() -> Self {
        Self {
            allow_streaming: true,
            composition_input: false,
        }
    }
}

pub trait TextInserter: Send + Sync {
    /// Core calls this on the captured inserter, or on the host inserter when capture returns None.
    fn resolve_session_policy(
        &self,
        _preferences: &crate::shared_types::UserPreferences,
        _front_app: Option<&str>,
    ) -> InsertionSessionPolicy {
        InsertionSessionPolicy::default()
    }

    fn dictation_references(&self, _session_id: SessionId) -> Vec<crate::dictation_references::Reference> { Vec::new() }
    /// Revoke the cancelled capture immediately. The returned work releases
    /// only its unpublished copies after any in-flight clipboard read settles.
    fn discard_unpublished_references(&self, _session_id: SessionId) -> BoxFuture<'static, ()> {
        Box::pin(async {})
    }
    /// Optional desktop reference enrichment after all text processing, before history/delivery.
    /// Other hosts retain exact legacy behavior without implementing this hook.
    fn enrich_dictation_text(&self, _session_id: SessionId, text: String, _duration_ms: u64) -> String { text }
    /// Desktop keyboard/input-source preparation must run in the serialized
    /// processing lane, so a recording never owns another segment's native state.
    fn defer_preparation_until_stop(&self) -> bool {
        false
    }
    /// Freeze the native destination and its matching host-context reader before context or
    /// credentials can await. The returned `CapturedTextTarget.inserter` freezes native settings
    /// (such as newline mode, TSF fallback or Android strategy) alongside that identity for
    /// both `resolve_session_policy` and `begin`. Later focus and settings changes apply to new
    /// captures. Input-source changes belong to `begin` and its cancellation cleanup.
    fn capture_target(&self) -> Option<CapturedTextTarget> {
        None
    }

    /// Host-owned editors can bind feedback to this exact recording before Starting is emitted.
    fn capture_target_for_session(&self, _session_id: SessionId) -> Option<CapturedTextTarget> {
        self.capture_target()
    }

    /// Bind native insertion parameters to the same snapshot Core uses for this reservation.
    fn capture_target_with_preferences(
        &self,
        session_id: SessionId,
        _preferences: &crate::UserPreferences,
    ) -> Option<CapturedTextTarget> {
        self.capture_target_for_session(session_id)
    }

    fn begin(
        &self,
        session_id: SessionId,
        context: Arc<DictationContext>,
    ) -> BoxFuture<'static, Result<Arc<dyn TextInsertionSession>, BackendError>>;
}

pub trait TextInsertionSession: Send + Sync {
    /// Whether terminal delivery or cancellation errors leave native state requiring cleanup.
    fn retains_cleanup_on_terminal_error(&self) -> bool {
        false
    }

    /// Native preparation can decline streaming while retaining final paste
    /// support (for example when macOS cannot switch the keyboard input source).
    /// Core owns the fallback decision; adapters must never acknowledge chunks
    /// they did not consume just to keep the stream alive.
    fn supports_streaming(&self) -> bool {
        true
    }

    /// True only when a successful cancellation guarantees removal of all
    /// previously committed characters. Closing an IME ticket alone cannot
    /// undo text already inserted into the application.
    fn rolls_back_stream_on_cancel(&self) -> bool {
        false
    }

    /// Whether a zero-typed streaming session whose reconciliation requested
    /// `CopyFallback` (without cancellation) should still run `finish`'s
    /// final insertion/paste path on this host instead of copy-only fallback.
    fn supports_zero_typed_final_fallback(&self) -> bool {
        false
    }

    fn write(&self, text: String) -> BoxFuture<'static, Result<InsertWriteResult, BackendError>>;
    /// Shows the transcript so far as an in-place composition (underlined, not yet
    /// committed) in the target document. Each call replaces the previous one; the
    /// final text still arrives through `finish`, which replaces the composition.
    fn update_composition(&self, text: String) -> BoxFuture<'static, Result<(), BackendError>> {
        let _ = text;
        Box::pin(async {
            Err(BackendError::new(
                BackendErrorCode::Unsupported,
                "composition display is unavailable on this platform",
            ))
        })
    }
    /// A clipboard transfer is independent of any native composition. Core
    /// settles the edit first and never copies after an uncertain edit.
    fn copy(&self, text: String) -> BoxFuture<'static, Result<(), BackendError>>;
    fn finish(&self, final_text: String)
        -> BoxFuture<'static, Result<InsertOutcome, BackendError>>;
    /// Optionally send a single plain Return keystroke after an ordinary
    /// non-streaming whole-text foreground insertion succeeded.
    ///
    /// Core enforces the preference, non-streaming, non-material, non-empty,
    /// delay, and session-continuity policy before calling this. Adapters must
    /// additionally verify that the preceding whole-text insertion completed
    /// cleanly without uncertainty, that the target/focus has not changed and
    /// was not cancelled, and that at most one Return is ever sent per session.
    /// Return `Ok(false)` when safely skipped or unsupported by the backend.
    fn send_return_after_insert(&self) -> BoxFuture<'static, Result<bool, BackendError>> {
        Box::pin(async { Ok(false) })
    }
    /// Signal a pending native write to stop at its next safe boundary.
    /// This method must not block, restore state or claim finalization.
    fn request_cancel(&self) {}
    /// Drain and, where supported, roll back only this session's output.
    fn cancel(&self) -> BoxFuture<'static, Result<(), BackendError>>;
}

/// Core-side decision point for a native document edit observation.
///
/// The boolean is an acknowledgement: `true` means Core accepted the edit as
/// belonging to the inserted text, so the native watcher may advance its
/// document baseline. Keeping that decision here prevents macOS AX code from
/// owning vocabulary policy or accepting a report from a stale generation.
pub trait EditObservationSink: Send + Sync {
    /// Snapshot-based native evidence may propose confirmed words only.
    /// Expression samples need the explicit history feedback choice.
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

/// Narrow native watcher seam. Hosts observe document changes and own the
/// platform resource; Core owns arming policy, generation and deduplication.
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
    fn resolve_session_policy(
        &self,
        _preferences: &crate::shared_types::UserPreferences,
        _front_app: Option<&str>,
    ) -> InsertionSessionPolicy {
        InsertionSessionPolicy {
            allow_streaming: false,
            composition_input: false,
        }
    }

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
        let absolute = std::env::current_dir().unwrap().join("secret");
        assert_eq!(
            resolver.resolve(&absolute).unwrap_err().code,
            crate::errors::BackendErrorCode::InvalidArgument
        );
    }
}

#[cfg(test)]
mod external_url_validation_tests {
    use super::*;

    #[test]
    fn only_http_https_urls_pass_validation() {
        assert!(validate_external_url("https://github.com/Open-Less/openless/releases").is_ok());
        assert!(validate_external_url("http://127.0.0.1:8080/page").is_ok());
        for bad in [
            "file:///etc/passwd",
            "javascript:alert(1)",
            "x-apple.systempreferences:com.apple.settings.PrivacySecurity.extension?Privacy",
            "ms-settings:privacy-microphone",
            "https://example.com/\nfoo",
            "https://",
            "not a url",
        ] {
            assert!(validate_external_url(bad).is_err(), "{bad} must be rejected");
        }
    }

    #[test]
    fn settings_pane_linux_names_match_permissions_parser() {
        assert_eq!(SettingsPane::Microphone.as_linux_name(), "microphone");
        assert_eq!(SettingsPane::Accessibility.as_linux_name(), "accessibility");
        assert_eq!(SettingsPane::InputMonitoring.as_linux_name(), "input_monitoring");
        assert_eq!(SettingsPane::Speech.as_linux_name(), "privacy");
        assert_eq!(SettingsPane::Shortcuts.as_linux_name(), "shortcuts");
        assert_eq!(SettingsPane::LoginItems.as_linux_name(), "privacy");
        assert_eq!(SettingsPane::Privacy.as_linux_name(), "privacy");
    }
}
