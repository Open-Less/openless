mod activation;
pub mod ask_voice_capture;
mod cloud_note;
mod composition;
mod corrections;
mod dictation;
mod history;
mod hotkeys;
mod providers;
mod restore;
mod settings;
mod styles;
mod sync;
mod vocabulary;
mod voice;
pub mod workspace;

pub use composition::BackendRepositories;
use dictation::TextInsertionPreparation;
use voice::{own_voice_effect, VoiceCaptureControl, VoiceCaptureLifecycle};
pub use voice::{
    LessComputerVoiceFinish, LessComputerVoiceOptions, LessComputerVoiceSession,
    QaVoiceCaptureResult, QaVoiceCaptureSession, VoiceTranscriptionSession,
};

use futures_util::future::BoxFuture;
use std::collections::HashMap;
use std::sync::atomic::{AtomicBool, AtomicU64, AtomicU8, Ordering};
use std::sync::{Arc, Mutex, RwLock};

use crate::activity::ActivityDay;
use crate::app_style_routing::{AppStyleAssignment, AppStyleRouting, AppStyleStore};
use crate::coding_agent::{
    normalize_coding_agent_executable, normalize_coding_agent_workdir,
    normalize_less_computer_permission_mode, resolve_coding_agent_model, CodingAgentProvider,
};
use crate::config::{BackendConfig, BackendDependencies, Clock, SystemClock, TaskSpawner};
use crate::correction::apply_correction_rules;
use crate::credentials::{
    ChannelKind, ChannelMutation, ChannelMutationResult, ChannelSummary, CredentialKey,
    CredentialStore, ProviderSlot, SecretValue,
};
use crate::dictation_context::DictationStyleSelection;
use crate::dictation_context::{
    DictationAudioSource, DictationContext, DictationOutputTarget, DictationProviderInvocations,
    DictationStartOptions, DictationStopOptions,
};
use crate::domains::{LessComputerRunRequest, LessComputerRunResult};
use crate::errors::{BackendError, BackendErrorCode};
use crate::events::{
    BackendEventKind, BackendEventPublisher, EventBus, EventReplay, EventSubscription,
};
use crate::ports::{
    ActiveRecording, AudioConsumer, CaptureStartRequest, CapturedPcm, EditObservationSink,
    EngineFailureStage, EngineProgress, EngineProgressSink, EngineStage, HostAction,
    HostContextAdapter, InsertOutcome, PendingAudioCapture, TextInserter, TextInsertionSession,
    TextStreamChunk, TextStreamSink, TranscriptionSession,
};
use crate::shared_types::{
    CredentialsStatus, PendingCorrection, UserPreferences, LEARNED_VOCAB_NOTE,
    MAX_PENDING_CORRECTIONS,
};
use crate::style_pack_store::sync_style_pack_preferences;
use crate::style_packs::StylePack;
use crate::types::{
    CorrectionRule, DictationPhase, DictationResult, DictationSession, DictationStateSnapshot,
    DictionaryEntry, HistoryInsertStatus, HistorySource, PreferencesChange, SessionId,
    StylePackChange, TranscriptAccumulator, VocabPresetStore,
};
use crate::vocabulary::DictionaryStore;
use crate::{ActivityStore, CorrectionRuleStore, HistoryStore, PreferencesStore, StylePackStore};

#[derive(Debug, Clone, Default, PartialEq, serde::Serialize, serde::Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct BackendSnapshot {
    pub running: bool,
    pub dictation: DictationStateSnapshot,
    #[serde(default)]
    pub processing_dictations: Vec<DictationStateSnapshot>,
    #[serde(default)]
    pub vocabulary_revision: u64,
    #[serde(default)]
    pub history_revision: u64,
    #[serde(default)]
    pub style_pack_revision: u64,
    #[serde(default)]
    pub preferences_revision: u64,
    #[serde(default)]
    pub credentials: CredentialsStatus,
}

/// Session-bound translation picker. Working languages come from the frozen recording context.
#[derive(Debug, Clone, PartialEq, serde::Serialize, serde::Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct DictationTranslationTarget {
    pub session_id: SessionId,
    pub target_language: String,
    pub working_languages: Vec<String>,
    pub mutable: bool,
}

#[derive(Debug, Clone, PartialEq, serde::Serialize, serde::Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct DictationStyleTarget {
    pub session_id: SessionId,
    pub selection: DictationStyleSelection,
    pub skip_auto_style: bool,
    pub style_pack_id: Option<String>,
    pub style_pack_name: Option<String>,
    pub polish_style_pack_id: Option<String>,
    pub available_styles: Vec<StylePack>,
    pub mutable: bool,
}

/// Small snapshot for input hooks. Never clone style packs or prompts on a key edge.
#[derive(Debug, Clone, Copy)]
pub struct DictationPickerState {
    pub session_id: SessionId,
    pub epoch: u64,
    pub mutable: bool,
    pub skip_auto: bool,
    pub enabled: bool,
}

#[derive(Debug, Clone, PartialEq, serde::Serialize, serde::Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct StartupSnapshot {
    pub contract_version: String,
    pub backend: BackendSnapshot,
}

#[derive(Debug, Clone, PartialEq, serde::Serialize, serde::Deserialize)]
#[serde(tag = "type", content = "payload", rename_all = "snake_case")]
pub enum CliDispatchOutcome {
    DictationStarted(SessionId),
    DictationCompleted(DictationResult),
    QaToggled,
    DictationCancelled,
    Noop,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum DictationHotkeyEdge {
    Pressed {
        press_id: u64,
        at: std::time::Instant,
    },
    Released {
        press_id: u64,
        at: std::time::Instant,
    },
    Combined {
        press_id: u64,
        at: std::time::Instant,
    },
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum LessComputerHotkeyAction {
    Start,
    Finish,
    Cancel,
    Noop,
}

#[derive(Debug, Clone, Default, PartialEq)]
pub struct DictationHotkeyDispatchOptions {
    pub start: DictationStartOptions,
    pub stop: DictationStopOptions,
}

#[derive(Clone, Copy, PartialEq, Eq)]
enum DictationContextPurpose {
    Dictation,
    /// Selection Voice + Less Computer: respect `effective_pipeline_mode`, but
    /// skip resolving an unused LLM at capture time (intent/EditPlan/Agent run
    /// later). Replaces the old `AsrOnly` force-Traditional gate (#1119 B).
    AuxiliaryVoice,
    QaText,
    QaVoice,
}

struct DictationReservation {
    session_id: SessionId,
    resources: Arc<crate::voice_session::VoiceResourceHold>,
    destination: DictationDestination,
    capture_generation: Option<u64>,
    hotkey_press: Option<(u64, std::time::Instant)>,
    feedback_requested: bool,
    pending_capture: Option<ReservedCapture>,
}

/// Unclaimed staged audio must outlive neither cancellation nor the caller.
/// Keep microphone ownership through the host's asynchronous close.
struct ReservedCapture {
    capture: Option<Box<dyn PendingAudioCapture>>,
    resources: Arc<crate::voice_session::VoiceResourceHold>,
    spawner: Arc<dyn TaskSpawner>,
}

impl ReservedCapture {
    fn claim(mut self) -> Box<dyn PendingAudioCapture> {
        self.capture.take().expect("capture is claimed once")
    }
}

impl Drop for ReservedCapture {
    fn drop(&mut self) {
        if let Some(capture) = self.capture.take() {
            let resources = Arc::clone(&self.resources);
            self.spawner.spawn(Box::pin(async move {
                let _hold = resources;
                if let Err(error) = capture.discard().await {
                    log::warn!("failed to discard provisional dictation capture: {error}");
                }
            }));
        }
    }
}

/// The target and its matching context reader always travel as a pair.
/// A slow foreground query never takes the session's audio/resource guards.
struct DictationDestination {
    target: crate::ports::CapturedTextTarget,
    preferences: Option<Box<UserPreferences>>,
}

impl DictationDestination {
    fn freeze(mut self, session: SessionId) -> Self {
        if let Some(captured) = self.preferences.as_deref().and_then(|preferences| {
            self.target
                .inserter
                .capture_target_with_preferences(session, preferences)
        }) {
            self.target = captured;
        }
        self
    }
}

#[derive(Clone)]
struct ResolvedDictationProviders {
    asr: crate::dictation_context::ProviderInvocation,
    llm: crate::dictation_context::ProviderInvocation,
    omni: crate::dictation_context::ProviderInvocation,
    llm_error: Option<BackendError>,
}

struct DictationProviderWarmth {
    token: Arc<()>,
    revision: (u64, u64),
    until: std::time::Instant,
    providers: Option<ResolvedDictationProviders>,
}

const DICTATION_PROVIDER_WARMTH: std::time::Duration = std::time::Duration::from_millis(1500);

#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
enum PendingAudioCaptureKey {
    Hotkey(u64),
    VoiceActivation(u64),
}

struct MutableState {
    running: bool,
    dictation: DictationStateSnapshot,
    processing_dictations: HashMap<SessionId, SubmittedDictation>,
    dictation_context: Option<Arc<DictationContext>>,
    /// The requested output target is published before async context capture
    /// completes, so a second quick-note hotkey edge can still resolve the
    /// Starting session instead of being swallowed.
    dictation_start_output_target: Option<DictationOutputTarget>,
    /// Stop while permission is pending must never open a microphone later.
    microphone_authorization: Option<crate::CancellationToken>,
    /// Session-local intent, including a modifier pressed while AX/credentials
    /// are still being captured. The accepted request is applied before finish
    /// by every stop entry; no Host latch survives into the next session.
    dictation_translation_requested: Option<bool>,
    dictation_style_selection: Option<DictationStyleSelection>,
    /// Internal host-intent fence. Never reset or serialized into a UI frame.
    dictation_style_epoch: u64,
    dictation_style_picker_enabled: bool,
    /// Style intent not yet included in the snapshot handed to engine.start.
    /// The current selection above also exists for an unchanged initial choice.
    dictation_style_needs_update: bool,
    dictation_destination_changed: bool,
    credentials: CredentialsStatus,
    transcripts: HashMap<SessionId, crate::types::TranscriptAccumulator>,
    recording_fault_cleanup: Option<SessionId>,
    silence_monitor: Option<SilenceMonitor>,
}

#[derive(Clone, Copy, PartialEq, Eq)]
enum CancelHistory {
    Active,
    Submitted,
    AbortedDraft,
}

struct SubmittedDictation {
    snapshot: DictationStateSnapshot,
    context: Arc<DictationContext>,
    submitted_at: std::time::Instant,
}

impl MutableState {
    fn output_target(&self) -> Option<DictationOutputTarget> {
        self.dictation_context
            .as_ref()
            .map(|context| context.output_target)
            .or(self.dictation_start_output_target)
    }

    fn clear_capture(&mut self) {
        self.dictation = DictationStateSnapshot::default();
        self.dictation_context = None;
        self.dictation_style_selection = None;
        self.dictation_style_needs_update = false;
        self.dictation_start_output_target = None;
        self.microphone_authorization = None;
        self.dictation_destination_changed = false;
        self.dictation_translation_requested = None;
        self.silence_monitor = None;
        self.recording_fault_cleanup = None;
    }

    fn advance_dictation_style_epoch(&mut self) {
        self.dictation_style_epoch = self
            .dictation_style_epoch
            .checked_add(1)
            .expect("dictation style epoch exhausted");
    }
    fn retire_dictation_style(&mut self, session: SessionId) {
        if self.dictation.session_id == Some(session)
            && matches!(
                self.dictation.phase,
                DictationPhase::Starting | DictationPhase::Recording
            )
        {
            self.advance_dictation_style_epoch();
        }
    }
    fn unfinished_dictations(&self) -> Vec<SessionId> {
        self.dictation
            .session_id
            .into_iter()
            .chain(self.processing_dictations.keys().copied())
            .filter(|id| ensure_active_session(self, *id).is_ok())
            .collect()
    }

    fn processing_snapshots(&self) -> Vec<DictationStateSnapshot> {
        let mut tasks: Vec<_> = self.processing_dictations.values().collect();
        tasks.sort_by_key(|task| task.submitted_at);
        tasks
            .into_iter()
            .map(|task| task.snapshot.clone())
            .collect()
    }
    fn session(&self, id: SessionId) -> Option<&DictationStateSnapshot> {
        if self.dictation.session_id == Some(id) {
            Some(&self.dictation)
        } else {
            self.processing_dictations
                .get(&id)
                .map(|task| &task.snapshot)
        }
    }

    fn session_mut(&mut self, id: SessionId) -> Option<&mut DictationStateSnapshot> {
        if self.dictation.session_id == Some(id) {
            Some(&mut self.dictation)
        } else {
            self.processing_dictations
                .get_mut(&id)
                .map(|task| &mut task.snapshot)
        }
    }

    fn session_context(&self, id: SessionId) -> Option<&Arc<DictationContext>> {
        if self.dictation.session_id == Some(id) {
            self.dictation_context.as_ref()
        } else {
            self.processing_dictations
                .get(&id)
                .map(|task| &task.context)
        }
    }
}

struct SilenceMonitor {
    session_id: SessionId,
    started_at: std::time::Instant,
    detector: crate::silence_auto_stop::SilenceAutoStop,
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

pub mod history_learning;

pub struct OpenLessBackend(Arc<BackendInner>);

impl std::ops::Deref for OpenLessBackend {
    type Target = BackendInner;

    fn deref(&self) -> &Self::Target {
        &self.0
    }
}

// Fixtures replace ports before handing the backend to a running session.
#[cfg(test)]
impl std::ops::DerefMut for OpenLessBackend {
    fn deref_mut(&mut self) -> &mut Self::Target {
        Arc::get_mut(&mut self.0).expect("fixture backend already shared")
    }
}

#[doc(hidden)]
pub struct BackendInner {
    config: Arc<BackendConfig>,
    startup_error: Option<BackendError>,
    deps: BackendDependencies,
    clock: Arc<dyn Clock>,
    events: Arc<EventBus>,
    state: Arc<RwLock<MutableState>>,
    phase_changed: Arc<tokio::sync::Notify>,
    hotkey: Mutex<crate::hotkey_interpreter::HotkeyInterpreter>,
    hotkey_dispatch_gate: tokio::sync::Mutex<()>,
    pending_audio_captures:
        Arc<Mutex<HashMap<PendingAudioCaptureKey, Box<dyn PendingAudioCapture>>>>,
    less_computer_hotkey_press_at: Mutex<Option<std::time::Instant>>,
    vocabulary: Arc<DictionaryStore>,
    correction_rules: Arc<CorrectionRuleStore>,
    input_history: Arc<crate::history::InputHistory>,
    history: Arc<HistoryStore>,
    main_dictation_trace: Arc<crate::main_dictation_trace::MainDictationTrace>,
    activity: Arc<ActivityStore>,
    expression_profile: crate::expression_observation::SharedExpressionProfile,
    style_packs: Arc<StylePackStore>,
    style_pack_revision: Arc<AtomicU64>,
    app_styles: AppStyleStore,
    preferences: Arc<PreferencesStore>,
    dictation_provider_warmth: Mutex<Option<DictationProviderWarmth>>,
    provider_credentials_revision: Arc<AtomicU64>,
    settings_write_gate: Arc<Mutex<()>>,
    // Serialize channel ownership changes through runtime cleanup, not status reads.
    local_asr_channel_gate: tokio::sync::Mutex<()>,
    dictation_delivery_queue: openless_application::dictation::DeliveryOrder,
    capture_stopping_count: Arc<std::sync::atomic::AtomicUsize>,
    pending_persistence_count: Arc<std::sync::atomic::AtomicUsize>,
    persistence_drained: Arc<tokio::sync::Notify>,
    sync_service: crate::sync::SyncService,
    github_identity: Arc<crate::github_identity::GithubIdentity>,
    local_migration_store: Option<Arc<crate::local_store::CoreSyncStore>>,
    history_learning: Mutex<history_learning::LearningState>,
    pending_corrections: Arc<Mutex<Vec<PendingCorrection>>>,
    edit_observation_generation: Arc<AtomicU64>,
    text_insertions: Arc<Mutex<HashMap<SessionId, TextInsertionPreparation>>>,
    voice_sessions: Arc<crate::voice_session::VoiceSessionGate>,
    runtime_activity: Arc<crate::voice_session::RuntimeActivityGate>,
    less_computer_voice_controls: Arc<Mutex<HashMap<SessionId, Arc<VoiceCaptureControl>>>>,
    voice_activation_handle: Arc<Mutex<Option<Arc<dyn crate::ports::VoiceActivationHandle>>>>,
    voice_activation_generation: Arc<AtomicU64>,
    voice_activation_handoff_generation: AtomicU64,
    voice_activation_configure_gate: tokio::sync::Mutex<()>,
    voice_activation_link: Mutex<crate::voice_activation_hotkey::VoiceActivationLink>,
    backend_lifecycle_gate: tokio::sync::Mutex<Option<crate::app_catalog::StartupRefresh>>,
    backend_shutdown_requested: AtomicBool,
    voice_activation_session: Arc<Mutex<Option<crate::voice_activation::VoiceActivationSession>>>,
}

impl OpenLessBackend {
    pub fn startup_error(&self) -> Option<BackendError> {
        self.startup_error.clone()
    }

    pub fn platform_profile(&self) -> &crate::PlatformProfile {
        &self.config.platform_profile
    }

    pub fn platform_capabilities(&self) -> &crate::PlatformCapabilities {
        self.config.platform_capabilities()
    }

    pub fn config(&self) -> &BackendConfig {
        &self.config
    }

    /// Return the versioned domain interfaces.
    ///
    /// Each service is an independently replaceable port.  A missing adapter
    /// returns `BackendErrorCode::Unsupported`; callers never need to inspect
    /// the concrete implementation.
    pub fn services(&self) -> &crate::domains::BackendServices {
        &self.deps.services
    }

    #[cfg(feature = "ask-attachments")]
    pub fn create_standalone_ask(
        &self,
        context: Arc<dyn crate::ask::ContextProvider>,
        assistant_context: Arc<dyn crate::assistant_api::AssistantContextProvider>,
        attachments: Arc<dyn crate::ask::AttachmentReader>,
    ) -> crate::ask::StandaloneQaService {
        use crate::ask::{AskUsagePersistence, ConfiguredAskModels, StandaloneQaDependencies};
        let models = Arc::new(ConfiguredAskModels::new(
            self.deps.credential_store.clone(),
            self.preferences.clone(),
        ));
        let search = Arc::new(crate::ask_search::WebSearchTool::new(
            self.deps.credential_store.clone(),
        ));
        let usage = self
            .deps
            .services
            .usage_recorder
            .clone()
            .map(|recorder| AskUsagePersistence {
                recorder,
                clock: self.clock.clone(),
            });
        let assistant = Arc::new(crate::assistant::PersonalAssistant::new(
            crate::assistant::AssistantDependencies {
                models: models.clone(),
                context: assistant_context,
                search: search.clone(),
                usage: usage.as_ref().map(|usage| AskUsagePersistence {
                    recorder: usage.recorder.clone(),
                    clock: usage.clock.clone(),
                }),
            },
        ));
        crate::ask::StandaloneQaService::new(StandaloneQaDependencies {
            assistant,
            models,
            context,
            search,
            attachments,
            spawner: self.deps.task_spawner.clone(),
            history: self.deps.services.qa.ask_history_sink(),
            usage,
        })
    }

    /// Capture the immutable response-provider/preferences snapshot for a QA
    /// text turn. ASR is not required; QA voice captures both stages through
    /// `start_qa_voice_capture`. This is an adapter seam, not a UI use-case.
    #[doc(hidden)]
    pub async fn capture_host_dictation_context(
        &self,
        options: DictationStartOptions,
    ) -> Result<Arc<DictationContext>, BackendError> {
        Ok(Arc::new(
            self.capture_dictation_context(&options, DictationContextPurpose::QaText)
                .await?,
        ))
    }

    pub fn subscribe(&self) -> EventSubscription {
        self.events.subscribe()
    }

    /// Replay the bounded instance-local event tail after `sequence`.
    ///
    /// Hosts use this after a cold UI mount or a lag notification. A truncated
    /// result means the caller must rebuild its complete view model from the
    /// current snapshots before applying the returned tail.
    pub fn replay_events_after(&self, sequence: u64) -> EventReplay {
        self.events.replay_after(sequence)
    }

    /// Return a typed publisher for platform/transport Adapters that need to
    /// report progress or capability changes on the backend event stream.
    pub fn event_publisher(&self) -> BackendEventPublisher {
        BackendEventPublisher::new(Arc::clone(&self.events))
    }

    pub fn request_host_action(&self, action: HostAction) -> Result<(), BackendError> {
        if let HostAction::OpenExternalUrl(url) = &action {
            crate::ports::validate_external_url(url)
                .map_err(|error| BackendError::new(BackendErrorCode::InvalidArgument, error))?;
        }
        self.deps.host_actions.request(action)
    }

    /// Publishes a system notification through the standard backend event stream.
    pub fn publish_system_notification(&self, payload: crate::types::NotificationPayload) {
        self.events.publish(None, BackendEventKind::Notification(payload));
    }

    /// Checks for a release through the injected platform service port.
    pub fn check_release(
        &self,
        channel: crate::shared_types::UpdateChannel,
    ) -> BoxFuture<'static, Result<Option<crate::updates::Release>, BackendError>> {
        self.services().platform.check_release(channel)
    }

    /// Whether autostart currently requires manual approval in system Login Items.
    pub fn startup_requires_approval(&self) -> bool {
        self.services().platform.startup_requires_approval()
    }

    /// Starts an explicit, user-requested cleanup of stale Accessibility records.
    pub fn repair_accessibility_records(&self) {
        self.services().platform.repair_accessibility_records();
    }

    pub async fn start(&self) -> Result<StartupSnapshot, BackendError> {
        let mut startup_refresh = self.backend_lifecycle_gate.lock().await;
        self.backend_shutdown_requested
            .store(false, Ordering::Release);
        if let Some(error) = &self.startup_error {
            return Err(error.clone());
        }
        // Native status warms only through the already-bound sync gate. A
        // pending journal therefore uses the Host's read-only loader before
        // startup recovery/auto-sync tries to capture credentials.
        if !self
            .state
            .read()
            .expect("backend state lock poisoned")
            .running
        {
            self.recover_cloud_notes()?;
            self.retry_recording_cleanup();
        }
        let before = self.get_preferences();
        let warmed = crate::provider_resolution::credentials_status(
            self.deps.credential_store.as_ref(),
            before,
        )
        .await;
        let recovery_was_pending = self
            .local_migration_store
            .as_deref()
            .is_some_and(|store| store.is_recovering());
        let recovery_settled = if let Some(store) = self.local_migration_store.as_deref() {
            store.recover_registered().await.is_ok()
        } else {
            false
        };
        let applied_projection = if let Some(store) = self.local_migration_store.as_deref() {
            recovery_settled
                && self.sync_service.can_resume().unwrap_or(false)
                && self.sync_service.resume_local(store).await.is_ok()
        } else {
            false
        };
        let preferences = self.get_preferences();
        // A settled restore can replace credentials even if the preferences
        // compare equal. Healthy startup needs only the one warm read above.
        let status = if applied_projection || (recovery_was_pending && recovery_settled) {
            crate::provider_resolution::credentials_status(
                self.deps.credential_store.as_ref(),
                preferences.clone(),
            )
            .await
        } else {
            warmed
        };
        let credentials = match status {
            Ok(credentials) => credentials,
            Err(error) => {
                log::warn!(
                    "[core] startup credential status unavailable: {:?}",
                    error.code
                );
                CredentialsStatus {
                    pipeline_mode: crate::shared_types::effective_pipeline_mode(
                        preferences.multimodal_pipeline_enabled,
                        preferences.pipeline_mode,
                    ),
                    ..CredentialsStatus::default()
                }
            }
        };
        let snapshot = {
            let mut state = self.state.write().expect("backend state lock poisoned");
            state.credentials = credentials;
            let started = !state.running;
            if started {
                state.running = true;
                self.events.publish(None, BackendEventKind::BackendStarted);
            }
            let snapshot = StartupSnapshot {
                contract_version: crate::BACKEND_CONTRACT_VERSION.to_string(),
                backend: self.snapshot_locked(&state),
            };
            if !started {
                return Ok(snapshot);
            }
            snapshot
        };
        *startup_refresh = self
            .app_styles
            .catalog
            .refresh_on_start(self.deps.task_spawner.as_ref());
        if let Err(error) = self.configure_voice_activation().await {
            log::warn!("[voice-activation] startup configuration failed: {error}");
        }
        Ok(snapshot)
    }

    pub async fn shutdown(&self) -> Result<(), BackendError> {
        self.backend_shutdown_requested
            .store(true, Ordering::Release);
        let mut startup_refresh = match self.backend_lifecycle_gate.try_lock() {
            Ok(gate) => gate,
            Err(_) => {
                // Startup may still be warming credentials. Fence native work
                // immediately, without releasing the resources owned by cleanup.
                let ids = {
                    let state = self.state.read().expect("backend state lock poisoned");
                    state.unfinished_dictations()
                };
                for id in ids {
                    if let Ok(hold) = self.voice_sessions.hold_resources(id) {
                        hold.cancel.cancel();
                    }
                    self.request_insertion_cancel(id);
                }
                let gate = self.backend_lifecycle_gate.lock().await;
                self.backend_shutdown_requested
                    .store(true, Ordering::Release);
                gate
            }
        };
        let (active_session, submitted, preserve_quick_note, was_running) = {
            let mut state = self.state.write().expect("backend state lock poisoned");
            if !state.running {
                (None, Vec::new(), false, false)
            } else {
                let mut submitted = state.unfinished_dictations();
                let active_session = state
                    .dictation
                    .session_id
                    .filter(|id| submitted.contains(id));
                let preserve_quick_note = active_session.is_some()
                    && state.dictation_context.as_ref().is_some_and(|context| {
                        context.output_target == DictationOutputTarget::QuickNote
                    });
                self.events.publish(None, BackendEventKind::BackendStopping);
                for &id in &submitted {
                    state.retire_dictation_style(id);
                    let snapshot = state.session_mut(id).expect("unfinished session");
                    snapshot.phase = DictationPhase::Cancelled;
                    self.events.publish(
                        Some(id),
                        BackendEventKind::DictationStateChanged(snapshot.clone()),
                    );
                }
                submitted.retain(|id| Some(*id) != active_session);
                state.running = false;
                state.clear_capture();
                state.transcripts.clear();
                self.phase_changed.notify_waiters();
                (active_session, submitted, preserve_quick_note, true)
            }
        };
        // Stop intake and dispatch native cancellation before the first
        // cleanup await. The adapter owns teardown if this caller disappears.
        let dictation_cleanup =
            active_session.map(|session_id| self.cancel_session_adapters(session_id));
        let submitted_cleanup = submitted
            .into_iter()
            .map(|id| (id, self.cancel_session_adapters(id)))
            .collect::<Vec<_>>();
        let stop_sync = self.sync_service.shutdown();
        let settle = async {
            if let Some(refresh) = startup_refresh.as_ref() {
                refresh.stop().await;
                *startup_refresh = None;
            }
            self.flush_pending_persistence().await;
            self.input_history.recovery.discard(None);
        };
        let _ = tokio::join!(
            stop_sync,
            settle,
            self.stop_voice_activation(
                crate::voice_activation::VoiceActivationStopReason::Disabled
            ),
        );
        let pending_captures = std::mem::take(
            &mut *self
                .pending_audio_captures
                .lock()
                .expect("pending audio capture lock poisoned"),
        );
        for capture in pending_captures.into_values() {
            let _ = capture.discard().await;
        }
        for (id, cleanup) in submitted_cleanup {
            let _ = cleanup.await;
            self.reset_dictation_session(id);
            self.remove_recording_draft(id);
        }
        if !was_running {
            return Ok(());
        }
        // Settle provisional drafts even when no abandoned starter remains.
        if let Some(session_id) = active_session {
            let _ = self
                .settle_cancelled_history_off_thread(
                    session_id,
                    preserve_quick_note,
                    CancelHistory::AbortedDraft,
                    None,
                )
                .await;
        }
        self.disarm_edit_observation();
        let selection_result = match self.deps.services.selection.snapshot().await {
            Ok(snapshot)
                if matches!(
                    snapshot.phase,
                    crate::domains::SelectionPhase::Capturing
                        | crate::domains::SelectionPhase::Preview
                        | crate::domains::SelectionPhase::Applying
                ) =>
            {
                self.deps
                    .services
                    .selection
                    .cancel(snapshot.session_id)
                    .await
            }
            Ok(_) => Ok(()),
            Err(error) if error.code == BackendErrorCode::Unsupported => Ok(()),
            Err(error) => Err(error),
        };
        let selection_voice_result = match self.deps.services.selection_voice.snapshot().await {
            Ok(snapshot)
                if matches!(
                    snapshot.phase,
                    crate::domains::SelectionVoicePhase::Recording
                        | crate::domains::SelectionVoicePhase::Processing
                        | crate::domains::SelectionVoicePhase::AwaitingIntent
                        | crate::domains::SelectionVoicePhase::Preview
                        | crate::domains::SelectionVoicePhase::Applying
                ) =>
            {
                self.deps
                    .services
                    .selection_voice
                    .cancel(snapshot.session_id)
                    .await
            }
            Ok(_) => Ok(()),
            Err(error) if error.code == BackendErrorCode::Unsupported => Ok(()),
            Err(error) => Err(error),
        };
        let qa_result = match self.deps.services.qa.snapshot().await {
            Ok(snapshot)
                if matches!(
                    snapshot.phase,
                    crate::domains::QaPhase::Recording
                        | crate::domains::QaPhase::Thinking
                        | crate::domains::QaPhase::AwaitingApproval
                ) =>
            {
                self.deps.services.qa.cancel(snapshot.session_id).await
            }
            Ok(_) => Ok(()),
            Err(error) if error.code == BackendErrorCode::Unsupported => Ok(()),
            Err(error) => Err(error),
        };
        let remote_input_result = match self.deps.services.remote_input.status() {
            Ok(status) if status.enabled || status.running => {
                self.deps
                    .services
                    .remote_input
                    .configure(crate::domains::RemoteInputConfig {
                        enabled: false,
                        port: status.port,
                    })
                    .await
            }
            Ok(_) => Ok(()),
            Err(error) if error.code == BackendErrorCode::Unsupported => Ok(()),
            Err(error) => Err(error),
        };
        if let Some(cleanup) = dictation_cleanup {
            let cancel_result = cleanup.await;
            let host_result = active_session
                .map(|session_id| self.hide_dictation_feedback(session_id))
                .unwrap_or(Ok(()));
            cancel_result?;
            host_result?;
        }
        selection_result?;
        selection_voice_result?;
        qa_result?;
        self.cancel_less_computer(None).await?;
        self.deps.services.less_computer.dismiss();
        self.dismiss_pending_corrections();
        remote_input_result
    }

    pub fn snapshot(&self) -> BackendSnapshot {
        let state = self.state.read().expect("backend state lock poisoned");
        self.snapshot_locked(&state)
    }

    fn snapshot_locked(&self, state: &MutableState) -> BackendSnapshot {
        BackendSnapshot {
            running: state.running,
            dictation: state.dictation.clone(),
            processing_dictations: state.processing_snapshots(),
            vocabulary_revision: self
                .input_history
                .vocabulary_revision
                .load(Ordering::Acquire),
            history_revision: self.input_history.revision.load(Ordering::Acquire),
            style_pack_revision: self.style_pack_revision.load(Ordering::Acquire),
            preferences_revision: self.preferences.revision(),
            credentials: state.credentials.clone(),
        }
    }

    pub fn dictation_output_target(&self) -> Option<DictationOutputTarget> {
        self.state
            .read()
            .expect("backend state lock poisoned")
            .output_target()
    }

    /// Restore the original processing clock when a queued segment returns to the foreground.
    pub fn dictation_submitted_at(&self, id: SessionId) -> Option<std::time::Instant> {
        self.state
            .read()
            .expect("backend state lock poisoned")
            .processing_dictations
            .get(&id)
            .map(|task| task.submitted_at)
    }

    /// Immutable final mode, language, context and materials for a submitted segment.
    pub fn submitted_dictation_context(
        &self,
        session_id: SessionId,
    ) -> Option<Arc<DictationContext>> {
        self.state
            .read()
            .expect("backend state lock poisoned")
            .processing_dictations
            .get(&session_id)
            .map(|task| Arc::clone(&task.context))
    }

    /// Resolves only after the device stop joined and this segment became a job.
    /// Callers race this with the terminal result for cancelled/failed startup.
    pub async fn wait_for_dictation_submission(&self, session_id: SessionId) {
        loop {
            let changed = self.phase_changed.notified();
            if self.submitted_dictation_context(session_id).is_some() {
                return;
            }
            changed.await;
        }
    }

    /// Resolve an explicit owner before a UI/CLI cancellation crosses an await.
    pub fn dictation_cancel_target(&self) -> Option<SessionId> {
        let state = self.state.read().expect("backend state lock poisoned");
        state.dictation.session_id.or_else(|| {
            state
                .processing_snapshots()
                .first()
                .and_then(|task| task.session_id)
        })
    }

    /// Apply the device's shortcut behavior only to physical Ask shortcuts.
    /// The CLI toggle always controls a recording, regardless of this setting.
    pub async fn dispatch_qa_shortcut(&self) -> Result<(), BackendError> {
        use crate::shared_types::QaShortcutBehavior;
        let qa = &self.deps.services.qa;
        let behavior = self
            .get_preferences()
            .qa_shortcut_behavior
            .unwrap_or_else(|| qa.default_shortcut_behavior());
        match behavior {
            QaShortcutBehavior::Draft => qa.show().await,
            QaShortcutBehavior::Open if !qa.snapshot().await?.panel_open => qa.show().await,
            _ => self
                .dispatch_cli_intent(crate::cli::CliIntent::ToggleQa)
                .await
                .map(|_| ()),
        }
    }

    /// Dispatch a launcher/single-instance intent through the same state
    /// machine and domain Interfaces used by normal host calls.
    pub async fn dispatch_cli_intent(
        &self,
        intent: crate::cli::CliIntent,
    ) -> Result<CliDispatchOutcome, BackendError> {
        match intent {
            crate::cli::CliIntent::ToggleDictation => match self.snapshot().dictation.phase {
                DictationPhase::Idle => self
                    .start_dictation()
                    .await
                    .map(CliDispatchOutcome::DictationStarted),
                DictationPhase::Starting | DictationPhase::Recording => self
                    .stop_dictation()
                    .await
                    .map(CliDispatchOutcome::DictationCompleted),
                DictationPhase::Transcribing
                | DictationPhase::Polishing
                | DictationPhase::Inserting
                | DictationPhase::Completed
                | DictationPhase::Cancelled
                | DictationPhase::Failed => Ok(CliDispatchOutcome::Noop),
            },
            crate::cli::CliIntent::ToggleQa => {
                let qa = &self.deps.services.qa;
                qa.ensure_voice_questions_available()?;
                let snapshot = qa.snapshot().await?;
                match (snapshot.phase, snapshot.session_id) {
                    (crate::QaPhase::Recording, Some(session_id)) => {
                        qa.stop_recording(session_id).await?
                    }
                    (crate::QaPhase::Thinking | crate::QaPhase::AwaitingApproval, _) => {
                        return Ok(CliDispatchOutcome::Noop)
                    }
                    _ => qa.start_question().await?,
                }
                Ok(CliDispatchOutcome::QaToggled)
            }
            crate::cli::CliIntent::CancelDictation => {
                if let Some(session_id) = self.dictation_cancel_target() {
                    self.cancel_dictation(Some(session_id)).await?;
                } else if let Some(session_id) = self.less_computer_active_session() {
                    // 1.x voice_agent shared the dictation cancellation scope.
                    // Keep the separate QA domain outside this launcher intent.
                    self.cancel_less_computer(Some(session_id)).await?;
                } else {
                    return Ok(CliDispatchOutcome::Noop);
                }
                Ok(CliDispatchOutcome::DictationCancelled)
            }
        }
    }

    pub fn publish_local_asr_prepare_progress(&self, progress: crate::LocalAsrPrepareProgress) {
        self.events
            .publish(None, BackendEventKind::LocalAsrPrepareProgress(progress));
    }

    pub fn publish_local_migration_state_changed(&self) {
        self.publish_preferences_changed();
        self.publish_vocabulary_changed();
        self.publish_style_packs_changed();
    }

    pub fn data_dir(&self) -> &std::path::Path {
        &self.config.data_dir
    }
}

fn ensure_running(state: &MutableState) -> Result<(), BackendError> {
    if state.running {
        Ok(())
    } else {
        Err(BackendError::new(
            BackendErrorCode::InvalidState,
            "backend is not started",
        ))
    }
}

fn ensure_capture_session(state: &MutableState, session_id: SessionId) -> Result<(), BackendError> {
    ensure_active_session(state, session_id)?;
    if state.dictation.session_id == Some(session_id) {
        Ok(())
    } else {
        Err(BackendError::new(
            BackendErrorCode::Cancelled,
            "recording progress belongs to a submitted segment",
        ))
    }
}

fn ensure_active_session(state: &MutableState, session_id: SessionId) -> Result<(), BackendError> {
    ensure_running(state)?;
    if state.session(session_id).is_some_and(|snapshot| {
        !matches!(
            snapshot.phase,
            DictationPhase::Idle
                | DictationPhase::Completed
                | DictationPhase::Cancelled
                | DictationPhase::Failed
        )
    }) {
        Ok(())
    } else {
        Err(BackendError::new(
            BackendErrorCode::Cancelled,
            "dictation progress belongs to an inactive session",
        ))
    }
}

#[cfg(test)]
mod tests;
