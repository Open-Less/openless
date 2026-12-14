#[path = "../ask_voice_capture.rs"]
pub mod ask_voice_capture;
mod cloud_note;
mod cloud_sync_v1;
mod credentials_api;
mod dictation;
mod engine_progress;
#[path = "../cloud_sync_e2ee/api.rs"]
mod encrypted_sync_api;
#[path = "../history_learning.rs"]
pub mod history_learning;
mod hotkeys;
mod less_computer;
mod repositories_api;
mod text_insertion;
mod voice_activation;
mod voice_capture;

pub use engine_progress::{AsrRoute, AsrUsage};
pub use voice_capture::{
    LessComputerVoiceFinish, LessComputerVoiceOptions, LessComputerVoiceSession,
    QaVoiceCaptureResult, QaVoiceCaptureSession, VoiceTranscriptionSession,
};
use engine_progress::BackendEngineProgress;
use repositories_api::HistoryProviderAttribution;
#[cfg(test)]
use repositories_api::{
    queue_pending_correction_state, CombinedEditObservationSink, CoreEditObservationSink,
};
use text_insertion::{
    recording_history_entry, ActiveTextInsertion, CaptureStoppingGuard, OrderedDeliveryQueue,
    SilenceMonitor, TextInsertionPreparation,
};
use voice_capture::{
    discard_voice_capture, own_voice_effect, own_voice_start, stop_and_discard_recording,
    AuxiliaryOmniFinish, DiscardTextStream, LessComputerRecordingProgress, LessVoiceFeedback,
    LessVoiceFeedbackGuard, QaRecordingProgress, QaRecordingTerminalState,
    SelectionVoiceRecordingProgress, VoiceCaptureControl, VoiceCaptureLifecycle, VoiceControlGuard,
    VoiceTranscriptSink,
};
#[cfg(test)]
use voice_capture::VoiceRecordingProgress;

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
use crate::dictation_context::{
    DictationAudioSource, DictationContext, DictationOutputTarget, DictationProviderInvocations,
    DictationStartOptions, DictationStopOptions,
};
use crate::dictation_context::DictationStyleSelection;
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
    DictionaryEntry, HistoryChange, HistoryInsertStatus, HistorySource, PreferencesChange,
    SessionId, StylePackChange, TranscriptAccumulator, VocabPresetStore, VocabularyChange,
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
    inserter: Arc<dyn TextInserter>,
    insertion_preferences: Option<Box<UserPreferences>>,
    host_context: Arc<dyn HostContextAdapter>,
    capture_generation: Option<u64>,
    pending_capture: Option<Box<dyn PendingAudioCapture>>,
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
    expiry_task_active: bool,
}

const DICTATION_PROVIDER_WARMTH: std::time::Duration = std::time::Duration::from_millis(1500);

#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
enum PendingAudioCaptureKey {
    Hotkey(u64),
    VoiceActivation(u64),
}

/// Removes a provisional capture if the async hotkey dispatch is aborted before
/// it transfers ownership to a session reservation.
struct PendingAudioCaptureAbortGuard {
    captures: Arc<Mutex<HashMap<PendingAudioCaptureKey, Box<dyn PendingAudioCapture>>>>,
    task_spawner: Arc<dyn TaskSpawner>,
    key: PendingAudioCaptureKey,
}

impl Drop for PendingAudioCaptureAbortGuard {
    fn drop(&mut self) {
        let capture = self
            .captures
            .lock()
            .expect("pending audio capture lock poisoned")
            .remove(&self.key);
        let Some(capture) = capture else {
            return;
        };
        self.task_spawner.spawn(Box::pin(async move {
            let _ = capture.discard().await;
        }));
    }
}

/// Repository bundle shared by every host-facing facade in one process.
///
/// Tauri's compatibility coordinator and the new core facade must use the same
/// instances; opening the same JSON files twice would create divergent
/// in-memory snapshots even though the paths are identical.
#[derive(Clone)]
pub struct BackendRepositories {
    pub preferences: Arc<PreferencesStore>,
    pub history: Arc<HistoryStore>,
    pub activity: Arc<ActivityStore>,
    pub expression_profile: crate::expression_observation::SharedExpressionProfile,
    pub vocabulary: Arc<DictionaryStore>,
    pub correction_rules: Arc<CorrectionRuleStore>,
    pub style_packs: Arc<StylePackStore>,
}

impl BackendRepositories {
    pub fn open(
        data_dir: &std::path::Path,
        profile: &crate::PlatformProfile,
    ) -> Result<Self, BackendError> {
        Self::open_with_profile(data_dir, profile)
    }

    pub fn open_with_profile(
        data_dir: &std::path::Path,
        profile: &crate::PlatformProfile,
    ) -> Result<Self, BackendError> {
        let preferences = Arc::new(PreferencesStore::at_data_dir_with_profile(data_dir, profile)?);
        let style_packs = Arc::new(
            StylePackStore::at_data_dir_with_preferences(data_dir, &preferences.get())
                .unwrap_or_else(|_| StylePackStore::in_memory()),
        );
        let mut preference_snapshot = preferences.get();
        if !crate::cloud_sync_e2ee_store::gate::recovery_pending_for_path(
            &data_dir.join("preferences.json"),
        ) && sync_style_pack_preferences(&mut preference_snapshot, &style_packs.list()?)
        {
            preferences.set(preference_snapshot)?;
        }
        Ok(Self {
            preferences,
            history: Arc::new(HistoryStore::at_data_dir(data_dir)),
            activity: Arc::new(
                ActivityStore::at_data_dir_with_apps_file(data_dir, &profile.activity_apps_file)
                    .unwrap_or_else(|_| ActivityStore::in_memory(profile)),
            ),
            expression_profile:
                crate::expression_observation::open_shared_expression_profile_at_data_dir(data_dir),
            vocabulary: Arc::new(DictionaryStore::at_data_dir(data_dir)),
            correction_rules: Arc::new(CorrectionRuleStore::at_data_dir(data_dir)),
            style_packs,
        })
    }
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
    dictation_last_level_publish: Option<(SessionId, u64)>,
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
    fn advance_dictation_style_epoch(&mut self) {
        self.dictation_style_epoch = self.dictation_style_epoch.checked_add(1)
            .expect("dictation style epoch exhausted");
    }
    fn retire_dictation_style(&mut self, session: SessionId) {
        if self.dictation.session_id == Some(session)
            && matches!(self.dictation.phase, DictationPhase::Starting | DictationPhase::Recording) {
            self.advance_dictation_style_epoch();
        }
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

struct PendingDictationPersistence {
    count: Arc<std::sync::atomic::AtomicUsize>,
    drained: Arc<tokio::sync::Notify>,
}

impl Drop for PendingDictationPersistence {
    fn drop(&mut self) {
        if self.count.fetch_sub(1, Ordering::AcqRel) == 1 {
            self.drained.notify_waiters();
        }
    }
}

pub struct OpenLessBackend {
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
    vocabulary_revision: Arc<AtomicU64>,
    history: Arc<HistoryStore>,
    history_revision: Arc<AtomicU64>,
    main_dictation_trace: crate::main_dictation_trace::MainDictationTrace,
    activity: Arc<ActivityStore>,
    expression_profile: crate::expression_observation::SharedExpressionProfile,
    style_packs: Arc<StylePackStore>,
    style_pack_revision: Arc<AtomicU64>,
    app_styles: AppStyleStore,
    preferences: Arc<PreferencesStore>,
    preferences_revision: Arc<AtomicU64>,
    dictation_provider_warmth: Mutex<Option<DictationProviderWarmth>>,
    provider_credentials_revision: Arc<AtomicU64>,
    settings_write_gate: Arc<Mutex<()>>,
    // Serialize channel ownership changes through runtime cleanup, not status reads.
    local_asr_channel_gate: tokio::sync::Mutex<()>,
    dictation_delivery_queue: Arc<OrderedDeliveryQueue>,
    capture_stopping_count: Arc<std::sync::atomic::AtomicUsize>,
    pending_persistence_count: Arc<std::sync::atomic::AtomicUsize>,
    persistence_drained: Arc<tokio::sync::Notify>,
    cloud_sync: Option<crate::cloud_sync::CloudSyncService>,
    encrypted_sync: Option<crate::cloud_sync_e2ee::EncryptedSyncService>,
    encrypted_sync_store: Option<Arc<crate::cloud_sync_e2ee_store::CoreSyncStore>>,
    local_migration_store: Option<Arc<crate::cloud_sync_e2ee_store::CoreSyncStore>>,
    history_learning: Mutex<history_learning::LearningState>,
    pending_corrections: Arc<Mutex<Vec<PendingCorrection>>>,
    edit_observation_generation: Arc<AtomicU64>,
    text_insertions: Arc<Mutex<HashMap<SessionId, TextInsertionPreparation>>>,
    voice_sessions: Arc<crate::voice_session::VoiceSessionGate>,
    runtime_start_work: Arc<crate::voice_session::RuntimeActivityGate>,
    less_computer_voice_controls: Arc<Mutex<HashMap<SessionId, Arc<VoiceCaptureControl>>>>,
    voice_activation_handle: Arc<Mutex<Option<Arc<dyn crate::ports::VoiceActivationHandle>>>>,
    voice_activation_generation: Arc<AtomicU64>,
    voice_activation_handoff_generation: AtomicU64,
    voice_activation_configure_gate: tokio::sync::Mutex<()>,
    voice_activation_link: Mutex<crate::voice_activation_hotkey::VoiceActivationLink>,
    backend_lifecycle_gate: tokio::sync::Mutex<()>,
    backend_shutdown_requested: AtomicBool,
    voice_activation_session: Arc<Mutex<Option<crate::voice_activation::VoiceActivationSession>>>,
}

struct VoiceActivationHandoffGuard {
    backend: Arc<OpenLessBackend>,
    generation: u64,
}

impl Drop for VoiceActivationHandoffGuard {
    fn drop(&mut self) {
        let _ = self
            .backend
            .voice_activation_handoff_generation
            .compare_exchange(self.generation, 0, Ordering::AcqRel, Ordering::Acquire);
    }
}

impl OpenLessBackend {
    /// Construct an explicitly unavailable Core so the native shell can show
    /// its startup error instead of panicking before any window is visible.
    /// This path never opens the user's files or a credential store.
    pub fn blocked_startup(config: BackendConfig, error: BackendError) -> Self {
        let isolated_path =
            std::env::temp_dir().join(format!("openless-startup-blocked-{}", uuid::Uuid::new_v4()));
        Self::blocked_startup_at(config, error, isolated_path)
    }

    fn blocked_startup_at(
        mut config: BackendConfig,
        error: BackendError,
        isolated_path: std::path::PathBuf,
    ) -> Self {
        // A blocked backend must not touch either the failed data path or this placeholder.
        config.data_dir = isolated_path;
        let repositories = BackendRepositories {
            preferences: Arc::new(PreferencesStore::in_memory_with_profile(
                &config.platform_profile,
            )),
            history: Arc::new(HistoryStore::at_path(std::path::PathBuf::new())),
            activity: Arc::new(ActivityStore::in_memory(&config.platform_profile)),
            expression_profile: Arc::new(Mutex::new(None)),
            vocabulary: Arc::new(DictionaryStore::at_path(std::path::PathBuf::new())),
            correction_rules: Arc::new(CorrectionRuleStore::at_path(std::path::PathBuf::new())),
            style_packs: Arc::new(StylePackStore::in_memory()),
        };
        let denied = error.clone();
        let guard: crate::domains::RuntimeRestoreGuard = Arc::new(move || Err(denied.clone()));
        // The constructor binds the runtime guard for every runtime entry point.
        // Supply the blocked guard during construction so it is not replaced after
        // the OnceLock-based bindings have already been initialized.
        let mut backend = Self::new_with_repositories_and_clock_and_restore_guard(
            config,
            BackendDependencies::unsupported(),
            repositories,
            Arc::new(SystemClock),
            Some(Arc::clone(&guard)),
        )
        .expect("memory-only blocked backend is constructible");
        backend.startup_error = Some(error);
        backend
    }

    pub fn startup_error(&self) -> Option<BackendError> {
        self.startup_error.clone()
    }

    fn local_migration_store(
        &self,
    ) -> Result<&crate::cloud_sync_e2ee_store::CoreSyncStore, BackendError> {
        self.local_migration_store.as_deref().ok_or_else(|| {
            self.startup_error.clone().unwrap_or_else(|| {
                BackendError::new(
                    BackendErrorCode::InvalidState,
                    "local migration is unavailable",
                )
            })
        })
    }

    pub fn bind_restore_runtime_effects(
        &self,
        effects: Arc<dyn crate::config::RestoreRuntimeEffects>,
    ) -> Result<(), BackendError> {
        self.local_migration_store()?
            .bind_runtime_effects(effects)
            .map_err(|_| {
                BackendError::new(
                    BackendErrorCode::InvalidState,
                    "restore runtime effects binding failed",
                )
            })?;
        Ok(())
    }

    /// Called after a complete journal target has reached its Host effects.
    /// This resets ephemeral interpreters only; it never writes repositories.
    pub fn reset_restored_runtime_preferences(&self) {
        self.hotkey
            .lock()
            .expect("hotkey interpreter lock poisoned")
            .reset();
        self.disarm_edit_observation();
    }

    pub fn new(config: BackendConfig, deps: BackendDependencies) -> Result<Self, BackendError> {
        if config.data_dir.as_os_str().is_empty() {
            return Err(BackendError::new(
                BackendErrorCode::InvalidArgument,
                "data directory is required",
            ));
        }
        let repositories =
            BackendRepositories::open_with_profile(&config.data_dir, &config.platform_profile)?;
        Self::new_with_repositories_and_clock(config, deps, repositories, Arc::new(SystemClock))
    }

    #[cfg(test)]
    pub(crate) fn new_with_clock(
        config: BackendConfig,
        deps: BackendDependencies,
        clock: Arc<dyn Clock>,
    ) -> Result<Self, BackendError> {
        if config.data_dir.as_os_str().is_empty() {
            return Err(BackendError::new(
                BackendErrorCode::InvalidArgument,
                "data directory is required",
            ));
        }
        let repositories =
            BackendRepositories::open_with_profile(&config.data_dir, &config.platform_profile)?;
        Self::new_with_repositories_and_clock(config, deps, repositories, clock)
    }

    pub fn new_with_repositories(
        config: BackendConfig,
        deps: BackendDependencies,
        repositories: BackendRepositories,
    ) -> Result<Self, BackendError> {
        Self::new_with_repositories_and_clock(config, deps, repositories, Arc::new(SystemClock))
    }

    pub(crate) fn new_with_repositories_and_clock(
        config: BackendConfig,
        deps: BackendDependencies,
        repositories: BackendRepositories,
        clock: Arc<dyn Clock>,
    ) -> Result<Self, BackendError> {
        Self::new_with_repositories_and_clock_and_restore_guard(
            config,
            deps,
            repositories,
            clock,
            None,
        )
    }

    fn new_with_repositories_and_clock_and_restore_guard(
        mut config: BackendConfig,
        mut deps: BackendDependencies,
        repositories: BackendRepositories,
        clock: Arc<dyn Clock>,
        restore_guard: Option<crate::domains::RuntimeRestoreGuard>,
    ) -> Result<Self, BackendError> {
        if config.data_dir.as_os_str().is_empty() {
            return Err(BackendError::new(
                BackendErrorCode::InvalidArgument,
                "data directory is required",
            ));
        }
        // Both lists determine which extension names the settings decoder accepts.
        let store_profile = repositories.preferences.platform_profile();
        config
            .platform_profile
            .preference_extensions
            .clone_from(&store_profile.preference_extensions);
        config
            .platform_profile
            .deprecated_preference_keys
            .clone_from(&store_profile.deprecated_preference_keys);
        let config = Arc::new(config);
        let app_styles = if restore_guard.is_some() {
            AppStyleStore::in_memory()
        } else {
            AppStyleStore::open_with_profile(
                &config.data_dir,
                deps.marketplace_config
                    .as_ref()
                    .map(|config| config.base_url.clone()),
                &config.platform_profile,
            )
        };
        let events = Arc::new(EventBus::new(1024));
        // 保留裁剪与「最近 N 分钟」必须跟着注入的时钟走：同一个后端里
        // `created_at` 已经用 `clock` 生成，裁剪却偷读系统时钟的话，测试/
        // 回放的固定时钟下刚写入的条目会在写入瞬间被判超期。
        repositories.history.attach_clock(Arc::clone(&clock));
        let preferences_revision = Arc::new(AtomicU64::new(0));
        let style_pack_revision = Arc::new(AtomicU64::new(0));
        let history_revision = Arc::new(AtomicU64::new(0));
        let vocabulary_revision = Arc::new(AtomicU64::new(0));
        let settings_write_gate = Arc::new(Mutex::new(()));
        deps.services.less_computer.bind_testing_features(
            Arc::clone(&repositories.preferences),
            Arc::clone(&settings_write_gate),
        );
        let voice_sessions = Arc::clone(&deps.services.voice_sessions);
        let runtime_start_work = Arc::new(crate::voice_session::RuntimeActivityGate::default());
        deps.services.selection_voice =
            Arc::new(crate::selection_voice_service::SelectionVoiceService::new(
                Arc::clone(&config),
                BackendEventPublisher::new(Arc::clone(&events)),
                Arc::clone(&repositories.preferences),
                Arc::clone(&repositories.history),
                Arc::clone(&history_revision),
                Arc::clone(&clock),
                Arc::clone(&repositories.vocabulary),
                Arc::clone(&vocabulary_revision),
                Arc::clone(&repositories.correction_rules),
                Arc::clone(&repositories.activity),
                Arc::clone(&deps.credential_store),
                Arc::clone(&repositories.style_packs),
                deps.selection_polisher.clone(),
                Arc::clone(&voice_sessions),
                deps.selection_runtime.clone(),
            ));
        if let Some(process) = deps.services.take_coding_agent_process() {
            let runner = Arc::new(crate::coding_agent::CodingAgentRunner::new(Arc::clone(
                &process,
            )));
            deps.services.less_computer.bind_runner(Arc::clone(&runner));
            deps.services.coding_agent = Arc::new(crate::coding_agent::CodingAgentService::new(
                runner,
                process,
                Arc::clone(&deps.services.less_computer),
                BackendEventPublisher::new(Arc::clone(&events)),
                Arc::clone(&repositories.preferences),
                Arc::clone(&settings_write_gate),
            ));
        }
        if let Some(runtime) = deps.local_asr_runtime.take() {
            let model_store = match deps.services.model_store.clone() {
                Some(store) => store,
                None => {
                    let store = Arc::new(crate::model_store::ModelStore::new(
                        crate::model_store::ModelStoreConfig::new(config.data_dir.join("models"))?,
                    )?);
                    deps.services.configure_model_store(Arc::clone(&store));
                    store
                }
            };
            let legacy_root = config.data_dir.join("models");
            model_store.migrate_legacy_root(&legacy_root)?;
            let current_root = model_store.models_root_dir();
            if current_root != legacy_root {
                model_store.migrate_legacy_root(&current_root)?;
            }
            let model_events = BackendEventPublisher::new(Arc::clone(&events));
            model_store.set_progress_sink(Arc::new(
                move |progress: crate::ModelDownloadProgress| {
                    model_events.publish(
                        None,
                        BackendEventKind::LocalAsrDownloadProgress(
                            crate::events::LocalAsrDownloadProgress {
                                runtime: match progress.runtime {
                                    crate::LocalAsrRuntime::Generic => {
                                        crate::events::LocalAsrRuntimeKind::Generic
                                    }
                                    crate::LocalAsrRuntime::Foundry => {
                                        crate::events::LocalAsrRuntimeKind::Foundry
                                    }
                                    crate::LocalAsrRuntime::SherpaOnnx => {
                                        crate::events::LocalAsrRuntimeKind::SherpaOnnx
                                    }
                                },
                                model_id: progress.model_id,
                                file: progress.file,
                                file_index: progress.file_index,
                                file_count: progress.file_count,
                                bytes_downloaded: progress.bytes_downloaded,
                                bytes_total: progress.bytes_total,
                                phase: match progress.phase {
                                    crate::ModelDownloadPhase::Started => {
                                        crate::events::LocalAsrDownloadPhase::Started
                                    }
                                    crate::ModelDownloadPhase::Progress => {
                                        crate::events::LocalAsrDownloadPhase::Progress
                                    }
                                    crate::ModelDownloadPhase::Finished => {
                                        crate::events::LocalAsrDownloadPhase::Finished
                                    }
                                    crate::ModelDownloadPhase::Cancelled => {
                                        crate::events::LocalAsrDownloadPhase::Cancelled
                                    }
                                    crate::ModelDownloadPhase::Failed => {
                                        crate::events::LocalAsrDownloadPhase::Failed
                                    }
                                },
                                error: progress.error,
                            },
                        ),
                    );
                },
            ));
            deps.services.local_asr = Arc::new(
                crate::local_asr_service::LocalAsrService::new(
                    Arc::clone(&repositories.preferences),
                    runtime,
                    model_store,
                    config.data_dir.join("models"),
                    BackendEventPublisher::new(Arc::clone(&events)),
                    Arc::clone(&preferences_revision),
                    Arc::clone(&deps.credential_store),
                )
                .with_storage_namespace(&config.platform_profile.local_asr_storage_namespace)?,
            );
        }
        let mut encrypted_sync = None;
        let mut encrypted_sync_store = None;
        let cloud_sync = if let Some(mut marketplace_config) = deps.marketplace_config.take() {
            let github_client_id = marketplace_config.github_client_id.clone();
            let sync_config = marketplace_config.encrypted_sync_config.take();
            let mobile_product_whitelist = marketplace_config.mobile_product_whitelist;
            let marketplace = Arc::new(crate::marketplace::MarketplaceService::new(
                marketplace_config,
                Arc::clone(&deps.credential_store),
                Arc::clone(&repositories.preferences),
                Arc::clone(&repositories.style_packs),
                BackendEventPublisher::new(Arc::clone(&events)),
                Arc::clone(&style_pack_revision),
            )?);
            deps.services.marketplace = marketplace.clone();
            if let Some(sync_config) = sync_config {
                let (service, store) = crate::cloud_sync_e2ee::build(
                    sync_config,
                    mobile_product_whitelist,
                    &config.data_dir,
                    repositories.clone(),
                    Arc::clone(&deps.credential_store),
                    Arc::clone(&marketplace),
                    github_client_id,
                    BackendEventPublisher::new(Arc::clone(&events)),
                    Arc::clone(&deps.task_spawner),
                )?;
                encrypted_sync = Some(service);
                encrypted_sync_store = Some(store);
            }
            Some(crate::cloud_sync::CloudSyncService::new(
                Arc::clone(&config),
                marketplace,
                repositories.clone(),
                Arc::clone(&settings_write_gate),
                encrypted_sync.is_none(),
            ))
        } else {
            None
        };
        let local_migration_store = if restore_guard.is_some() {
            // Blocked startup must not depend on filesystem or credential availability.
            None
        } else if let Some(store) = &encrypted_sync_store {
            Some(Arc::clone(store))
        } else {
            Some(crate::cloud_sync_e2ee::build_local_store(
                &config.data_dir,
                repositories.clone(),
                Arc::clone(&deps.credential_store),
                env!("CARGO_PKG_VERSION").into(),
                Arc::clone(&deps.task_spawner),
            )?)
        };
        match (
            deps.selection_runtime.take(),
            deps.selection_polisher.take(),
        ) {
            (Some(runtime), Some(polisher)) => {
                deps.services.selection =
                    Arc::new(crate::selection_service::SelectionService::new(
                        crate::selection_service::SelectionServiceDependencies {
                            config: Arc::clone(&config),
                            preferences: Arc::clone(&repositories.preferences),
                            style_packs: Arc::clone(&repositories.style_packs),
                            runtime,
                            polisher,
                            host_actions: Arc::clone(&deps.host_actions),
                            events: BackendEventPublisher::new(Arc::clone(&events)),
                            history: Arc::clone(&repositories.history),
                            history_revision: Arc::clone(&history_revision),
                            clock: Arc::clone(&clock),
                            vocabulary: Arc::clone(&repositories.vocabulary),
                            vocabulary_revision: Arc::clone(&vocabulary_revision),
                            correction_rules: Arc::clone(&repositories.correction_rules),
                            activity: Arc::clone(&repositories.activity),
                            credential_store: Arc::clone(&deps.credential_store),
                        },
                    ));
            }
            (None, None) => {}
            _ => {
                return Err(BackendError::new(
                    BackendErrorCode::InvalidArgument,
                    "selection runtime and polisher must be configured together",
                ));
            }
        }
        if let Some(runtime) = deps.qa_runtime.take() {
            deps.services.qa = Arc::new(crate::qa_service::QaService::new_with_persistence(
                runtime,
                Arc::clone(&deps.host_actions),
                crate::qa_service::QaPersistence::new(
                    Arc::clone(&config),
                    Arc::clone(&repositories.preferences),
                    Arc::clone(&repositories.history),
                    Arc::clone(&history_revision),
                    Arc::clone(&clock),
                ),
                Arc::clone(&deps.services.selection_voice),
                Arc::clone(&voice_sessions),
            ));
        }
        deps.services
            .selection_voice
            .bind_qa(Arc::downgrade(&deps.services.qa));
        if let Some((polisher, transcription)) = deps.services.take_auxiliary_runtime() {
            deps.services.auxiliary = Arc::new(crate::auxiliary::AuxiliaryService::new(
                Arc::clone(&config),
                Arc::clone(&repositories.preferences),
                Arc::clone(&repositories.style_packs),
                Arc::clone(&repositories.vocabulary),
                Arc::clone(&deps.credential_store),
                polisher,
                transcription,
                Arc::clone(&deps.task_spawner),
            ));
        }
        deps.services
            .qa
            .bind_event_publisher(BackendEventPublisher::new(Arc::clone(&events)));
        deps.services
            .less_computer
            .bind_event_publisher(BackendEventPublisher::new(Arc::clone(&events)));
        deps.services
            .remote_input
            .bind_event_publisher(BackendEventPublisher::new(Arc::clone(&events)));
        {
            let guard: crate::domains::RuntimeRestoreGuard = if let Some(guard) = restore_guard {
                guard
            } else {
                let store = local_migration_store.as_ref().ok_or_else(|| {
                    BackendError::new(
                        BackendErrorCode::InvalidState,
                        "local migration is unavailable",
                    )
                })?;
                let weak_store = Arc::downgrade(store);
                Arc::new(move || {
                    let store = weak_store.upgrade().ok_or_else(|| {
                        BackendError::new(
                            BackendErrorCode::InvalidState,
                            "runtime restore source is unavailable",
                        )
                    })?;
                    store.ensure_runtime_available().map_err(|_| {
                        BackendError::new(
                            BackendErrorCode::Busy,
                            "encrypted sync restore must finish before starting runtime work",
                        )
                    })
                })
            };
            voice_sessions.bind_restore_guard(Arc::clone(&guard))?;
            runtime_start_work.bind(Arc::clone(&guard), Arc::clone(&deps.task_spawner))?;
            deps.services
                .qa
                .bind_runtime_restore_guard(Arc::clone(&guard), Arc::clone(&deps.task_spawner))?;
            deps.services
                .selection
                .bind_runtime_restore_guard(Arc::clone(&guard), Arc::clone(&deps.task_spawner))?;
            deps.services
                .selection_voice
                .bind_runtime_restore_guard(guard, Arc::clone(&deps.task_spawner))?;
            let voice = Arc::downgrade(&voice_sessions);
            let starts = Arc::downgrade(&runtime_start_work);
            let qa = Arc::downgrade(&deps.services.qa);
            let selection = Arc::downgrade(&deps.services.selection);
            let selection_voice = Arc::downgrade(&deps.services.selection_voice);
            // Each probe releases its lock before the next one. Starts check
            // Store's already-raised flag while holding the matching lock.
            // Both directions are weak, so neither binding owns the backend.
            if let Some(store) = &local_migration_store {
                store
                    .bind_runtime_idle_probe(Arc::new(move || {
                        voice
                            .upgrade()
                            .is_some_and(|gate| gate.runtime_restore_idle())
                            && starts
                                .upgrade()
                                .is_some_and(|gate| gate.runtime_restore_idle())
                            && qa
                                .upgrade()
                                .is_some_and(|service| service.runtime_restore_idle())
                            && selection
                                .upgrade()
                                .is_some_and(|service| service.runtime_restore_idle())
                            && selection_voice
                                .upgrade()
                                .is_some_and(|service| service.runtime_restore_idle())
                    }))
                    .map_err(|_| {
                        BackendError::new(
                            BackendErrorCode::InvalidState,
                            "failed to bind encrypted sync runtime barrier",
                        )
                    })?;
            }
        }
        Ok(Self {
            config,
            startup_error: None,
            deps,
            clock,
            events,
            state: Arc::new(RwLock::new(MutableState {
                running: false,
                dictation: DictationStateSnapshot::default(),
                processing_dictations: HashMap::new(),
                dictation_context: None,
                dictation_start_output_target: None,
                dictation_translation_requested: None,
                dictation_style_selection: None,
                dictation_style_epoch: 0,
                dictation_style_picker_enabled: repositories.preferences.get().skip_auto_style_picker_enabled,
                dictation_style_needs_update: false,
                dictation_destination_changed: false,
                credentials: CredentialsStatus::default(),
                transcripts: HashMap::new(),
                recording_fault_cleanup: None,
                silence_monitor: None,
                dictation_last_level_publish: None,
            })),
            phase_changed: Arc::new(tokio::sync::Notify::new()),
            hotkey: Mutex::new(crate::hotkey_interpreter::HotkeyInterpreter::default()),
            hotkey_dispatch_gate: tokio::sync::Mutex::new(()),
            pending_audio_captures: Arc::new(Mutex::new(HashMap::new())),
            less_computer_hotkey_press_at: Mutex::new(None),
            vocabulary: repositories.vocabulary,
            correction_rules: repositories.correction_rules,
            vocabulary_revision,
            history: repositories.history,
            history_revision,
            main_dictation_trace: Default::default(),
            activity: repositories.activity,
            expression_profile: repositories.expression_profile,
            style_packs: repositories.style_packs,
            style_pack_revision,
            app_styles,
            preferences: repositories.preferences,
            preferences_revision,
            dictation_provider_warmth: Mutex::new(None),
            provider_credentials_revision: Default::default(),
            settings_write_gate,
            local_asr_channel_gate: tokio::sync::Mutex::new(()),
            dictation_delivery_queue: Arc::new(OrderedDeliveryQueue::default()),
            capture_stopping_count: Arc::new(std::sync::atomic::AtomicUsize::new(0)),
            pending_persistence_count: Arc::new(std::sync::atomic::AtomicUsize::new(0)),
            persistence_drained: Arc::new(tokio::sync::Notify::new()),
            cloud_sync,
            encrypted_sync,
            encrypted_sync_store,
            local_migration_store,
            history_learning: Mutex::new(Default::default()),
            pending_corrections: Arc::new(Mutex::new(Vec::new())),
            edit_observation_generation: Arc::new(AtomicU64::new(0)),
            text_insertions: Arc::new(Mutex::new(HashMap::new())),
            voice_sessions,
            runtime_start_work,
            less_computer_voice_controls: Arc::new(Mutex::new(HashMap::new())),
            voice_activation_handle: Arc::new(Mutex::new(None)),
            voice_activation_generation: Arc::new(AtomicU64::new(0)),
            voice_activation_handoff_generation: AtomicU64::new(0),
            voice_activation_configure_gate: tokio::sync::Mutex::new(()),
            voice_activation_link: Mutex::new(
                crate::voice_activation_hotkey::VoiceActivationLink::default(),
            ),
            backend_lifecycle_gate: tokio::sync::Mutex::new(()),
            backend_shutdown_requested: AtomicBool::new(false),
            voice_activation_session: Arc::new(Mutex::new(None)),
        })
    }

    /// Hosts can inspect settings during recovery, but must defer runtime
    /// startup effects until this succeeds. Task admission itself is also
    /// guarded under Core's runtime locks; this check is not a session lease.
    pub fn ensure_runtime_ready(&self) -> Result<(), BackendError> {
        if let Some(error) = &self.startup_error {
            return Err(error.clone());
        }
        self.local_migration_store()?
            .ensure_runtime_available()
            .map_err(|_| {
                BackendError::new(
                    BackendErrorCode::Busy,
                    "encrypted sync restore must finish before starting runtime work",
                )
            })?;
        Ok(())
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
        self.deps.host_actions.request(action)
    }

    fn engine_progress_sink(&self) -> Arc<dyn EngineProgressSink> {
        Arc::new(BackendEngineProgress {
            events: Arc::clone(&self.events),
            state: Arc::clone(&self.state),
            phase_changed: Arc::clone(&self.phase_changed),
            text_insertions: Arc::clone(&self.text_insertions),
            raw_transcripts: Mutex::new(HashMap::new()),
            history: Arc::clone(&self.history),
            history_revision: Arc::clone(&self.history_revision),
            clock: Arc::clone(&self.clock),
            preferences: Arc::clone(&self.preferences),
            text_inserter: Arc::clone(&self.deps.text_inserter),
        })
    }

    pub async fn start(&self) -> Result<StartupSnapshot, BackendError> {
        let _lifecycle_gate = self.backend_lifecycle_gate.lock().await;
        self.backend_shutdown_requested
            .store(false, Ordering::Release);
        if let Some(error) = &self.startup_error {
            return Err(error.clone());
        }
        // Native status warms only through the already-bound sync gate. A
        // pending journal therefore uses the Host's read-only loader before
        // startup recovery/auto-sync tries to capture credentials.
        if !self.snapshot().running {
            let catalog = Arc::clone(&self.app_styles.catalog);
            self.deps.task_spawner.spawn(Box::pin(async move {
                if let Err(error) = catalog.refresh().await {
                    log::debug!("application catalog refresh unavailable: {error}");
                }
            }));
            self.recover_cloud_notes()?;
        }
        let before = self.get_preferences();
        let warmed =
            crate::deepseek_suite::credentials_status(self.deps.credential_store.as_ref(), before)
                .await;
        if let Some(sync) = &self.encrypted_sync {
            // Keep Settings available even after a denied/failed warm read.
            // The service records its own retryable recovery/storage error;
            // runtime admission remains fenced until recovery is complete.
            let _ = sync.start(Arc::clone(&self.deps.task_spawner)).await;
        } else {
            // Local migration has the same crash journal as cloud sync, but it
            // has no service startup hook when the user is signed out.
            let _ = self.local_migration_store()?.recover_registered().await;
        }
        let preferences = self.get_preferences();
        let status = match warmed {
            // Recovery can replace both preferences and credentials. Recompute
            // from the new in-memory target after it has settled.
            Ok(_) if self.encrypted_sync.is_some() => {
                crate::deepseek_suite::credentials_status(
                    self.deps.credential_store.as_ref(),
                    preferences.clone(),
                )
                .await
            }
            Ok(credentials) => Ok(credentials),
            Err(error) => Err(error),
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
            if state.running {
                return Ok(StartupSnapshot {
                    contract_version: crate::BACKEND_CONTRACT_VERSION.to_string(),
                    backend: BackendSnapshot {
                        running: true,
                        dictation: state.dictation.clone(),
                        processing_dictations: state.processing_snapshots(),
                        vocabulary_revision: self.vocabulary_revision.load(Ordering::Acquire),
                        history_revision: self.history_revision.load(Ordering::Acquire),
                        style_pack_revision: self.style_pack_revision.load(Ordering::Acquire),
                        preferences_revision: self.preferences_revision.load(Ordering::Acquire),
                        credentials: state.credentials.clone(),
                    },
                });
            }
            state.running = true;
            self.events.publish(None, BackendEventKind::BackendStarted);
            StartupSnapshot {
                contract_version: crate::BACKEND_CONTRACT_VERSION.to_string(),
                backend: BackendSnapshot {
                    running: true,
                    dictation: state.dictation.clone(),
                    processing_dictations: state.processing_snapshots(),
                    vocabulary_revision: self.vocabulary_revision.load(Ordering::Acquire),
                    history_revision: self.history_revision.load(Ordering::Acquire),
                    style_pack_revision: self.style_pack_revision.load(Ordering::Acquire),
                    preferences_revision: self.preferences_revision.load(Ordering::Acquire),
                    credentials: state.credentials.clone(),
                },
            }
        };
        if let Err(error) = self.configure_voice_activation().await {
            log::warn!("[voice-activation] startup configuration failed: {error}");
        }
        Ok(snapshot)
    }

    pub async fn shutdown(&self) -> Result<(), BackendError> {
        let _lifecycle_gate = self.backend_lifecycle_gate.lock().await;
        self.backend_shutdown_requested
            .store(true, Ordering::Release);
        let _ = self
            .stop_voice_activation(crate::voice_activation::VoiceActivationStopReason::Disabled)
            .await;
        if let Some(sync) = &self.encrypted_sync {
            sync.shutdown().await;
        }
        let (active_session, preserve_quick_note, was_running) = {
            let mut state = self.state.write().expect("backend state lock poisoned");
            if !state.running {
                (None, false, false)
            } else {
                let active_session = state.dictation.session_id;
                let preserve_quick_note = active_session.is_some()
                    && state.dictation_context.as_ref().is_some_and(|context| {
                        context.output_target == DictationOutputTarget::QuickNote
                    });
                self.events.publish(None, BackendEventKind::BackendStopping);
                if let Some(active) = active_session {
                    state.retire_dictation_style(active);
                    state.dictation.phase = DictationPhase::Cancelled;
                    self.events.publish(
                        state.dictation.session_id,
                        BackendEventKind::DictationStateChanged(state.dictation.clone()),
                    );
                }
                state.running = false;
                state.dictation = DictationStateSnapshot::default();
                state.dictation_context = None;
                state.dictation_style_selection = None;
                state.dictation_style_needs_update = false;
                state.dictation_start_output_target = None;
                state.silence_monitor = None;
                state.transcripts.clear();
                self.phase_changed.notify_waiters();
                (active_session, preserve_quick_note, true)
            }
        };
        let pending_captures = std::mem::take(
            &mut *self
                .pending_audio_captures
                .lock()
                .expect("pending audio capture lock poisoned"),
        );
        for capture in pending_captures.into_values() {
            let _ = capture.discard().await;
        }
        let submitted = self.snapshot().processing_dictations;
        for task in submitted {
            if let Some(id) = task.session_id {
                let _ = self.cancel_session_adapters(id).await;
                self.reset_dictation_session(id);
                self.remove_recording_draft(id);
            }
        }
        if !was_running {
            return Ok(());
        }
        // Mirror cancel_dictation: settle provisional recording drafts before
        // adapter teardown so shutdown cannot leave orphan `recording` rows
        // (including when no abandoned starter remains to reconcile them).
        if let Some(session_id) = active_session {
            let _ = self.settle_cancelled_history_off_thread(session_id, preserve_quick_note, CancelHistory::AbortedDraft, None).await;
        }
        self.disarm_edit_observation();
        // Start native teardown before awaiting unrelated domain shutdown.
        // This also retains a cleanup hold if the shutdown caller disappears.
        let dictation_cleanup =
            active_session.map(|session_id| self.cancel_session_adapters(session_id));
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

    /// Speech coordinates exclude material text, so later copies cannot shift
    /// earlier anchors. A new recording has a valid empty (zero) coordinate.
    pub fn dictation_reference_anchor(&self, session_id: SessionId) -> Option<usize> {
        let state = self.state.read().expect("backend state lock poisoned");
        state.session(session_id)?;
        Some(state.transcripts.get(&session_id).map_or(0, |text| text.text().chars().count()))
    }

    /// Refresh even when ASR is silent. This never feeds material bytes back to
    /// the ASR accumulator and shares its ordering gate with transcript updates.
    pub fn refresh_dictation_references(&self, session_id: SessionId) {
        let state = self.state.write().expect("backend state lock poisoned");
        let Some(session) = state.session(session_id) else { return; };
        if !matches!(session.phase, DictationPhase::Starting | DictationPhase::Recording) { return; }
        let text = state.transcripts.get(&session_id).map_or("", |text| text.text());
        let references = self.deps.text_inserter.dictation_references(session_id);
        let text = crate::dictation_references::place(text, &references, 0, &[]);
        self.events.publish(Some(session_id), BackendEventKind::TranscriptDelta(crate::TranscriptDelta {
            text, offset: 0, is_final: false,
        }));
        drop(state);
    }

    pub fn snapshot(&self) -> BackendSnapshot {
        let state = self.state.read().expect("backend state lock poisoned");
        BackendSnapshot {
            running: state.running,
            dictation: state.dictation.clone(),
            processing_dictations: state.processing_snapshots(),
            vocabulary_revision: self.vocabulary_revision.load(Ordering::Acquire),
            history_revision: self.history_revision.load(Ordering::Acquire),
            style_pack_revision: self.style_pack_revision.load(Ordering::Acquire),
            preferences_revision: self.preferences_revision.load(Ordering::Acquire),
            credentials: state.credentials.clone(),
        }
    }

    pub fn latest_voice_activation_state(
        &self,
    ) -> Option<crate::voice_activation::VoiceActivationStateSnapshot> {
        self.events.latest_voice_activation_state()
    }

    pub fn dictation_output_target(&self) -> Option<DictationOutputTarget> {
        let state = self.state.read().expect("backend state lock poisoned");
        state
            .dictation_context
            .as_ref()
            .map(|context| context.output_target)
            .or(state.dictation_start_output_target)
    }

    /// Immutable final mode, language, context and materials for a submitted segment.
    pub(crate) fn submitted_dictation_context(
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
            tokio::pin!(changed);
            changed.as_mut().enable();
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
