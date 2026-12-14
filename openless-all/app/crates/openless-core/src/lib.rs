//! Framework-independent OpenLess application core.

#[cfg(any(test, feature = "test-filesystem"))]
extern crate self as openless_core;

#[cfg(test)]
#[path = "../../../hosts/profiles/mod.rs"]
mod host_profiles;

pub mod activity;
pub mod app_catalog;
pub mod app_style_routing;
pub mod input_scene;
pub mod browser_scene;
mod android_types;
pub mod api;
pub mod main_dictation_trace;
#[cfg(feature = "ask-attachments")]
pub mod ask_attachment;
pub mod ask_context;
#[cfg_attr(not(any(test, feature = "ask-attachments")), allow(dead_code))]
mod ask_search;
pub mod asr;
pub mod audio;
pub mod audio_dsp;
pub use audio_dsp::{AecMode, AudioDspConfig, AudioDspStage, NoiseReduction};
pub mod auxiliary;
mod channel_failover;
pub mod cli;
mod cloud_providers;
pub use cloud_providers::parse_temperature;
pub mod cloud_sync;
pub mod cloud_sync_e2ee;
pub mod cloud_sync_e2ee_documents;
mod cloud_sync_e2ee_protocol;
pub mod cloud_sync_e2ee_store;
mod long_recording;
mod cloud_sync_transaction;
mod cloud_sync_types;
mod cloud_sync_validation;
pub mod coding_agent;
mod correction_observation;
mod coding_agent_guard;
mod compat_v1_wire;
pub mod config;
pub mod correction;
pub mod credential_accounts;
pub mod credentials;
pub mod credentials_legacy;
pub mod deepseek_suite;
pub mod dictation_context;
pub mod dictation_engine;
pub mod domains;
pub mod edit_plan;
pub mod endpoint_security;
pub mod errors;
pub mod events;
pub mod expression_observation;
pub mod experimental_asr;
mod external_audio;
pub mod fs_ops;
pub mod filesystem;
pub mod history;
pub mod history_retranscription;
pub mod host_document;
mod hotkey_interpreter;
pub mod language_catalog;
mod less_computer;
pub mod llm_gemini;
pub mod llm_protocol;
pub mod local_migration_bundle;
mod marketplace;
pub mod model_store;
pub mod net;
pub mod omni;
pub mod output_cleaning;
mod persistence;
pub mod platform_profile;
pub mod platform_policy;
pub use platform_profile::{
    HotkeyPlatformProfile, PlatformProfile, PreferenceExtensionSpec,
    ShortcutPlatformRules,
};
pub mod polish;
pub mod polish_strategy;
pub mod ports;
pub mod preferences;
mod prompt_cache;
pub mod prompt_compose;
pub mod prompts;
mod provider_registry;
mod provider_resolution;
pub mod provider_rules;
pub mod web_search;
pub mod deepseek_tts;
mod provider_service;
pub mod provider_transport;
#[cfg(feature = "qa-harness")]
pub mod qa_harness;
mod qa_service;
pub mod recording_retention;
pub mod assistant_api;
pub mod assistant;
mod remote_input_service;
pub mod rpc;
mod selection_service;
mod selection_voice_intent;
mod selection_voice_service;
pub mod settings;
pub mod shared_types;
mod silence_auto_stop;
pub mod siwc;
pub mod streaming_insert;
mod style_pack_archive;
pub mod store;
pub mod style_pack_store;
pub mod style_packs;
#[cfg(any(test, feature = "test-support"))]
pub mod testing;
pub mod types;
pub mod usage_ledger;
pub mod vocabulary;
pub mod voice_activation;
mod voice_activation_hotkey;
pub mod voice_edit_session;
mod voice_session;
pub mod wav_archive;

mod local_asr_catalog;
mod local_asr_service;
mod shortcut_types;

/// Version of the public host-facing DTO/event/lifecycle contract.
pub const BACKEND_CONTRACT_VERSION: &str = "2.0.0";

pub use cloud_sync::{
    CloudSyncCounts, CloudSyncRestoreResult, CloudSyncStatus, CloudSyncUiPreferences,
    SyncFontScale, SyncLocale,
};

pub fn require_backend_contract_version(version: &str) -> Result<(), errors::BackendError> {
    if version == BACKEND_CONTRACT_VERSION {
        Ok(())
    } else {
        Err(errors::BackendError::new(
            errors::BackendErrorCode::InvalidArgument,
            format!("unsupported backend contract version: {version}"),
        ))
    }
}

pub use activity::{ActivityDay, ActivityStore, DayStats};
pub use api::{
    AsrRoute, BackendRepositories, BackendSnapshot, CliDispatchOutcome, DictationHotkeyEdge,
    DictationStyleTarget, DictationTranslationTarget, LessComputerHotkeyAction,
    LessComputerVoiceOptions, LessComputerVoiceSession, OpenLessBackend, QaVoiceCaptureSession,
    StartupSnapshot, VoiceTranscriptionSession,
};
pub use audio::{
    encode_dictation_wav, pcm_f32_to_i16_le, AudioProcessingConfig, AudioProcessor, FarEndQueue,
    NormalizedPcmChunk, PcmNormalizer, ReferenceAudioBuffer,
};
pub(crate) use audio::DICTATION_SAMPLE_RATE;
pub use auxiliary::{AsrCallLabel, RepolishRequest, RetranscriptionChannel, RetranscriptionFailure, RetranscriptionResult};
pub use cli::{
    decode_launch_intent, encode_launch_intent, parse_cli_intent, CliIntent, LaunchIntent,
};
pub use cloud_providers::{
    answer_qa_with_context, SharedAuxiliaryTextPolisher, SharedCloudTextPolisher,
    SharedCloudTranscriptionEngine, SharedOmniDictationEngine, SHARED_CLOUD_ASR_PROVIDER_TYPES,
    SHARED_CLOUD_LLM_PROVIDER_TYPES, SHARED_OMNI_PROVIDER_TYPES,
};
pub(crate) use coding_agent::CancellationToken;
pub use config::{BackendConfig, BackendDependencies, TaskSpawner, TokioTaskSpawner};
pub(crate) use config::Clock;
#[cfg(test)]
pub(crate) use config::SystemClock;
pub use correction::{apply_correction_rules, CorrectionRuleStore};
pub use credentials::{
    ChannelKind, ChannelMutation, ChannelMutationResult, ChannelSummary, ChannelTestSummary,
    CredentialDirectory, CredentialKey, CredentialMetadata, CredentialMetadataStore,
    CredentialNamespace, CredentialStore, InMemoryCredentialStore, ProviderSlot, SecretValue,
    UnsupportedCredentialStore,
};
pub use dictation_context::{
    DictationAudioSource, DictationContext, DictationOutputTarget, DictationStartOptions,
    DictationStopOptions, DictationStyleSelection, PolishHistoryTurn, ProviderInvocation,
    RecordingPlan,
};
pub use dictation_engine::{PipelineDictationEngine, PolishFailurePolicy};
pub use domains::*;
pub use edit_plan::{parse_edit_plan_json, EditOperation, EditPlan, EditPlanFormat};
pub use errors::{BackendError, BackendErrorCode};
pub use events::{
    BackendEvent, BackendEventKind, CodingAgentStreamEvent, EventRecvError, EventSubscription,
    LessComputerEvent, LessComputerEventKind, LessComputerVoiceMode, LessComputerVoiceOutcome,
    LessComputerVoicePhase, LocalAsrDownloadPhase, LocalAsrDownloadProgress, LocalAsrPreparePhase,
    LocalAsrPrepareProgress, LocalAsrRuntimeKind, QaRecordingLevel, QaStateEvent, QaStateKind,
    RecordingControlAction, RemoteInputRuntimeEvent,
};
pub use external_audio::{AudioRecorderRouter, ExternalAudioRecorder};
pub use history::{HistoryStore, HISTORY_CAP};
pub use local_asr_catalog::{
    normalize_foundry_language_hint, normalize_sherpa_language_hint, FoundryRuntimeSource,
    LocalAsrExecutionMode, LocalAsrMirror, LocalAsrRuntime, LocalAsrTarget, SherpaModelFamily,
};
pub(crate) use local_asr_catalog::LocalAsrModelId;
pub use local_asr_service::{
    LocalAsrRuntimeLease, ModelPrepareProgressSink, ModelRuntimeAdapter, NativeModelState,
    StorageRebind,
};
pub use marketplace::{
    MarketplaceConfig, CLOUD_SYNC_BASE_URL, MARKETPLACE_BASE_URL, MARKETPLACE_GITHUB_TOKEN_ACCOUNT,
};
pub use model_store::{
    extract_archive_safely, validate_model_id, ModelContentRange, ModelHttpMetadata, ModelStore,
    ModelStoreConfig, ModelTransport, ModelTransportRequest, ModelTransportResponse,
    ReqwestModelTransport, MODEL_READY_SENTINEL,
};
pub(crate) use model_store::{ModelDownloadPhase, ModelDownloadProgress};
#[cfg(test)]
pub(crate) use model_store::{ModelCatalog, ModelManifest};
pub use polish_strategy::{PolishStrategyConfig, PolishStrategyDecision, PolishStrategyInput};
pub use ports::{
    ActiveRecording, AudioConsumer, AudioRecorder, CaptureStartRequest, CapturedTextTarget,
    DictationEngine, DirectoryResourceResolver, EditObservationAdapter, EditObservationSink,
    EngineFailure, EngineProgress, EngineProgressSink, EngineResult, HostAction, HostActions,
    HostContextAdapter, HostContextCapture, InsertOutcome, InsertWriteResult,
    InsertionSessionPolicy, NoopHostActions, NoopHostContextAdapter, PendingAudioCapture,
    PolishOutput, RecordingArchive, RecordingControlSink, RecordingEvent, RecordingProgressSink,
    ResourceResolver, TextInserter, TextInsertionSession, TextPolisher, TextStreamChunk,
    TextStreamSink, TranscriptOutput, TranscriptionEngine, TranscriptionSession,
    UnsupportedTextInserter, VoiceActivationError, VoiceActivationHandle, VoiceActivationRuntime,
    VoiceActivationSink, VoiceDictationHandoff, VoiceDictationHandoffRequest,
};
pub use preferences::PreferencesStore;
pub use prompt_compose::{
    build_polish_translate_system_prompt, compile_dictation_prompt, compose_polish_prompts,
    compose_system_prompt, compose_translate_prompts, select_relevant_hotwords,
    split_polish_translate_output, PromptCompileRequest, PromptInputKind,
    POLISH_TRANSLATE_SRC_MARKER, POLISH_TRANSLATE_TGT_MARKER,
};
pub(crate) use prompt_compose::compose_qa_system_prompt;
pub use provider_registry::{DictationEngineRouter, TextPolisherRouter, TranscriptionRouter};
pub use provider_rules::{AuthRequirement, ProviderDescriptor};
pub use provider_service::ProviderService;
pub use qa_service::QaService;
pub use qa_service::standalone as ask;
pub use remote_input_service::{
    finish_remote_input_connection, RemoteFrameCodec, RemoteInputService,
    REMOTE_INPUT_MAX_PCM_FRAME_BYTES,
};
pub use selection_voice_intent::SelectionVoiceIntent;
pub use settings::*;
pub use shared_types::{
    CapsuleDisplayMode, CapsulePayload, CapsuleState, CapsuleStyle, CredentialsStatus, HotkeyMode,
    HotkeyStatus, PlatformCapabilities, SelectionPolishOutputMode, ShortcutBinding,
    UserPreferences, LOCAL_ASR_KEEP_LOADED_FOREVER_SECS,
};
pub use shortcut_types::{
    binding_requires_mouse_hook, binding_requires_side_aware_hook, bindings_overlap,
    is_modifier_chord_binding, is_side_specific_modifier_tag, legacy_modifier_trigger,
    normalize_side_modifier_tag, reconcile_hotkey_collisions, reject_bare_shift_dictation_shortcut,
    reject_dictation_qa_hotkey_overlap, reject_dictation_translation_hotkey_overlap,
    reject_hotkey_collisions, reject_hotkey_collisions_with_rules,
    reject_modifier_only_action_shortcut, reject_non_dictation_side_specific_shortcuts,
    reject_side_specific_non_dictation, reject_style_pack_hotkey_conflicts,
    reject_style_pack_hotkey_conflicts_with_rules, sync_dictation_hotkey_legacy_fields,
    validate_shortcut_binding, validate_shortcut_binding_with_rules, ShortcutBindingError,
    SIDE_SPECIFIC_NON_DICTATION_MSG,
};
pub(crate) use shortcut_types::reconcile_hotkey_collisions_with_rules;
pub use streaming_insert::streaming_insert_eligible;
pub use style_pack_archive::{
    validate_style_pack_archive_bytes, STYLE_PACK_ARCHIVE_MAX_COMPRESSED_BYTES,
};
pub use style_pack_store::{
    enabled_modes_from_style_packs, sync_style_pack_preferences, StylePackStore,
};
pub use style_packs::*;
pub use types::InsertStatus as DictationInsertStatus;
pub use types::{
    CorrectionRule, DictationPhase, DictationResult, DictationSession, DictationStateSnapshot,
    DictionaryEntry, DownloadProgress, HistoryChange, HistoryInsertStatus, HistorySource,
    NotificationLevel, NotificationPayload, PermissionSnapshot, PermissionState, PolishDelta,
    PolishMode, SelectionVoiceIntentMode, SelectionVoiceManualIntent, SessionId,
    TranscriptAccumulator, TranscriptDelta, VocabPreset, VocabPresetStore, VocabularyChange,
};
pub(crate) use types::RuleSource;
pub use vocabulary::{builtin_vocab_presets, list_vocab_presets, save_vocab_presets, DictionaryStore};
pub use voice_activation::{
    VoiceActivationCommand, VoiceActivationConfig, VoiceActivationPhase, VoiceActivationSignal,
    VoiceActivationStateSnapshot, VoiceActivationStopReason, VoiceCommandRecognizer,
};
pub use voice_edit_session::{
    TextSelection, VoiceEditError, VoiceEditPhase, VoiceEditSession, VoiceEditSnapshot,
    VoiceEditTarget,
};

pub mod ime_cloud;
pub mod ime_dictionary;
pub mod preference_patch;
pub mod dictation_references;
