//! Clean-slate OpenLess iOS Rust CoreHost FFI entry point.
//!
//! Owns ONLY the C ABI surface (`OpenLessCore.h`), a bounded Tokio
//! runtime, iOS Keychain `CredentialStore`, native capture/ASR callback bridges,
//! and JSON command dispatch over the shared `openless-core` engine.

#[path = "../../shared/filesystem.rs"]
mod host_filesystem;
#[path = "../../shared/profiles/mod.rs"]
mod host_profiles;

mod account_sync;
mod credentials;
mod library;
mod providers;
mod voice;

use std::collections::{BTreeMap, HashMap};
use std::ffi::CStr;
use std::os::raw::c_char;
use std::path::PathBuf;
use std::sync::atomic::{AtomicU64, Ordering};
use std::sync::{Arc, Mutex, OnceLock};
use std::time::{Duration, Instant};

use host_profiles::HostProfiles;
use openless_core::cloud_sync_e2ee::{EncryptedSyncConfig, DEFAULT_SYNC_SERVICE_ORIGIN};
use openless_core::errors::{BackendError, BackendErrorCode};
use openless_core::{
    BackendConfig, BackendDependencies, BackendRepositories, DictationEngine, DictationEngineRouter,
    HostAction, HostActions, MarketplaceConfig, NoopSettingsRuntime, OpenLessBackend,
    PipelineDictationEngine, ProviderService, SettingsUpdateOptions, SharedAuxiliaryTextPolisher,
    SharedCloudTextPolisher, SharedCloudTranscriptionEngine, SharedOmniDictationEngine, TextPolisher,
    TextPolisherRouter, TranscriptionEngine, TranscriptionRouter,
    SHARED_CLOUD_ASR_PROVIDER_TYPES, SHARED_CLOUD_LLM_PROVIDER_TYPES, SHARED_OMNI_PROVIDER_TYPES,
};
use serde::Deserialize;
use serde_json::{json, Value};
use tokio::runtime::Runtime;

use crate::account_sync::AccountSyncController;
use crate::credentials::{
    IosCredentialStore, APPLE_SPEECH_PROVIDER_TYPE, IOS_SENSEVOICE_CHANNEL_ID,
    IOS_SENSEVOICE_PROVIDER_TYPE,
};
use crate::voice::{
    EventCallback, IosAudioRecorder, NativeBroker, NativeCallbacks, NativeTranscriptionEngine,
    PcmCallback, SessionRegistry, VoiceController,
};

const CONTRACT_VERSION: u32 = 1;
const MAX_JSON_BYTES: usize = 4 * 1024 * 1024;
const MAX_PCM_CHUNK_BYTES: usize = 256 * 1024;

static NEXT_HOST_ID: AtomicU64 = AtomicU64::new(1);
static HOSTS: OnceLock<Mutex<HashMap<u64, CoreHostHandle>>> = OnceLock::new();
static LAST_CREATE_ERROR: OnceLock<Mutex<String>> = OnceLock::new();

fn hosts() -> &'static Mutex<HashMap<u64, CoreHostHandle>> {
    HOSTS.get_or_init(|| Mutex::new(HashMap::new()))
}

fn set_last_create_error(message: impl Into<String>) {
    if let Ok(mut slot) = LAST_CREATE_ERROR
        .get_or_init(|| Mutex::new(String::new()))
        .lock()
    {
        *slot = message.into();
    }
}

fn clear_last_create_error() {
    set_last_create_error(String::new());
}

/// Repairs an orphaned `encrypted-sync` directory where `device-id` is missing or
/// malformed while `protected/` or `*.enc` ciphertext exists (e.g. left over from an
/// earlier reset while `LocalStorage` was still active). Only clears local sync cache
/// metadata — never touches `openless.sqlite3`, styles, dictionary, history, or recordings.
fn sanitize_corrupt_sync_dir_before_open(data_dir: &std::path::Path) {
    let sync_dir = data_dir.join("encrypted-sync");
    if !sync_dir.is_dir() {
        return;
    }
    let device_id_path = sync_dir.join("device-id");
    let has_valid_device_id = std::fs::read_to_string(&device_id_path)
        .ok()
        .is_some_and(|raw| uuid::Uuid::parse_str(raw.trim()).is_ok());
    if has_valid_device_id {
        return;
    }
    let has_orphan_ciphertext = std::fs::read_dir(&sync_dir)
        .ok()
        .into_iter()
        .flatten()
        .flatten()
        .any(|entry| {
            let name = entry.file_name();
            let name_str = name.to_string_lossy();
            let path = entry.path();
            if path.is_dir()
                && matches!(
                    name_str.as_ref(),
                    "protected" | "local-migration-protected"
                )
            {
                std::fs::read_dir(&path)
                    .ok()
                    .and_then(|mut it| it.next())
                    .is_some()
            } else {
                name_str.ends_with(".enc")
                    || (name_str.starts_with("restore-") && name_str.ends_with(".bin"))
            }
        });
    if has_orphan_ciphertext || device_id_path.exists() {
        eprintln!(
            "[CoreHost] detected corrupt encrypted-sync state without valid device-id at {}; clearing local sync cache to recover boot",
            sync_dir.display()
        );
        let _ = std::fs::remove_dir_all(&sync_dir);
    }
}

fn is_recoverable_sync_boot_error(err: &BackendError) -> bool {
    let msg = err.message.to_ascii_lowercase();
    msg.contains("recovery_required")
        || msg.contains("local_storage_unavailable")
        || msg.contains("sync_journal_unavailable")
        || msg.contains("device-id")
}

struct IosHostActions;

impl HostActions for IosHostActions {
    fn request(&self, action: HostAction) -> Result<(), BackendError> {
        match action {
            HostAction::ShowDictationFeedback
            | HostAction::HideDictationFeedback
            | HostAction::ShowSelectionPreview
            | HostAction::HideSelectionPreview => Ok(()),
            _ => Err(BackendError::new(
                BackendErrorCode::Unsupported,
                "desktop host action is unsupported on iOS",
            )),
        }
    }
}

struct IosRestoreRuntimeEffects {
    backend: std::sync::Weak<OpenLessBackend>,
}

impl openless_core::config::RestoreRuntimeEffects for IosRestoreRuntimeEffects {
    fn apply_target(
        &self,
        target: openless_core::shared_types::UserPreferences,
    ) -> futures_util::future::BoxFuture<'static, Result<(), BackendError>> {
        let weak = self.backend.clone();
        Box::pin(async move {
            openless_core::net::set_use_system_proxy(target.use_system_proxy);
            if let Some(backend) = weak.upgrade() {
                backend.reset_restored_runtime_preferences();
            }
            Ok(())
        })
    }
}

#[derive(Deserialize)]
#[serde(rename_all = "camelCase")]
struct InitConfig {
    #[serde(alias = "data_dir")]
    data_dir: String,
    #[serde(alias = "cache_dir")]
    cache_dir: String,
    #[serde(default = "default_locale")]
    locale: String,
    #[serde(default = "default_app_version", alias = "app_version")]
    app_version: String,
    #[serde(default, alias = "developer_mode")]
    developer_mode: bool,
    #[serde(default, alias = "sync_origin")]
    sync_origin: Option<String>,
}

fn default_locale() -> String {
    "zh-CN".into()
}

fn default_app_version() -> String {
    env!("CARGO_PKG_VERSION").into()
}

#[derive(Deserialize)]
struct CommandEnvelope {
    id: String,
    action: String,
    #[serde(default)]
    payload: Option<Value>,
    #[serde(flatten)]
    extra: serde_json::Map<String, Value>,
}

impl CommandEnvelope {
    fn args(&self) -> Value {
        if let Some(payload) = &self.payload {
            if payload.is_object() {
                return payload.clone();
            }
        }
        Value::Object(self.extra.clone())
    }
}

struct CoreHostHandle {
    runtime: Runtime,
    inner: Arc<CoreHost>,
}

struct CoreHost {
    backend: Arc<OpenLessBackend>,
    credentials: Arc<IosCredentialStore>,
    broker: Arc<NativeBroker>,
    voice: Arc<VoiceController>,
    account_sync: Arc<AccountSyncController>,
}

impl CoreHost {
    fn create(
        config: InitConfig,
        callbacks: NativeCallbacks,
    ) -> Result<CoreHostHandle, BackendError> {
        host_filesystem::install();
        let data_dir = PathBuf::from(config.data_dir.trim());
        let cache_dir = PathBuf::from(config.cache_dir.trim());
        if data_dir.as_os_str().is_empty() || cache_dir.as_os_str().is_empty() {
            return Err(BackendError::new(
                BackendErrorCode::InvalidArgument,
                "dataDir and cacheDir must not be empty",
            ));
        }
        std::fs::create_dir_all(&data_dir).map_err(|err| {
            BackendError::new(
                BackendErrorCode::Persistence,
                format!("create dataDir failed: {err}"),
            )
        })?;
        std::fs::create_dir_all(&cache_dir).map_err(|err| {
            BackendError::new(
                BackendErrorCode::Persistence,
                format!("create cacheDir failed: {err}"),
            )
        })?;

        let credentials = Arc::new(IosCredentialStore::open_keychain(config.developer_mode)?);
        Self::create_with_credentials(config, callbacks, credentials)
    }

    fn create_with_credentials(
        config: InitConfig,
        callbacks: NativeCallbacks,
        credentials: Arc<IosCredentialStore>,
    ) -> Result<CoreHostHandle, BackendError> {
        host_filesystem::install();
        host_profiles::platform_policy::install();
        let data_dir = PathBuf::from(config.data_dir.trim());
        let cache_dir = PathBuf::from(config.cache_dir.trim());
        std::fs::create_dir_all(&data_dir).map_err(|err| {
            BackendError::new(
                BackendErrorCode::Persistence,
                format!("create dataDir failed: {err}"),
            )
        })?;
        std::fs::create_dir_all(&cache_dir).map_err(|err| {
            BackendError::new(
                BackendErrorCode::Persistence,
                format!("create cacheDir failed: {err}"),
            )
        })?;

        let runtime = tokio::runtime::Builder::new_multi_thread()
            .worker_threads(4)
            .thread_name("openless-ios-core")
            .enable_all()
            .build()
            .map_err(|err| {
                BackendError::new(
                    BackendErrorCode::Platform,
                    format!("failed to start CoreHost Tokio runtime: {err}"),
                )
            })?;

        sanitize_corrupt_sync_dir_before_open(&data_dir);

        let broker = Arc::new(NativeBroker::new(callbacks));
        let sessions = Arc::new(SessionRegistry::default());

        let sync_origin = config
            .sync_origin
            .filter(|s| !s.trim().is_empty())
            .unwrap_or_else(|| DEFAULT_SYNC_SERVICE_ORIGIN.to_owned());

        let build_backend = |data_dir: &PathBuf,
                             cache_dir: &PathBuf,
                             locale: &str,
                             app_version: &str,
                             sync_origin: &str|
         -> Result<
            (
                Arc<OpenLessBackend>,
                Arc<SharedAuxiliaryTextPolisher>,
            ),
            BackendError,
        > {
            let profile = HostProfiles::ios();
            let backend_config = BackendConfig {
                data_dir: data_dir.clone(),
                cache_dir: cache_dir.clone(),
                locale: locale.to_owned(),
                ..BackendConfig::for_profile(profile)
            };
            let repositories = BackendRepositories::open_with_profile(
                &backend_config.data_dir,
                &backend_config.platform_profile,
            )?;

            let mut deps = BackendDependencies::unsupported();
            deps.credential_store = credentials.clone();
            deps.host_actions = Arc::new(IosHostActions);
            deps.marketplace_config = Some(
                MarketplaceConfig::production()
                    .with_encrypted_sync(EncryptedSyncConfig {
                        service_origin: sync_origin.to_owned(),
                        app_version: app_version.to_owned(),
                    })
                    .with_mobile_product_whitelist(true),
            );

            // Transcription router: Cloud ASR + Native dual local engines (`ios-sensevoice` & `apple-speech`).
            let transcription = Arc::new(TranscriptionRouter::default());
            let cloud_asr: Arc<dyn TranscriptionEngine> = Arc::new(
                SharedCloudTranscriptionEngine::with_task_spawner(
                    credentials.clone(),
                    deps.task_spawner.clone(),
                ),
            );
            for provider in SHARED_CLOUD_ASR_PROVIDER_TYPES {
                transcription.register(*provider, cloud_asr.clone())?;
            }
            let native_asr: Arc<dyn TranscriptionEngine> = Arc::new(
                NativeTranscriptionEngine::new(Arc::clone(&broker), Arc::clone(&sessions)),
            );
            transcription.register(IOS_SENSEVOICE_PROVIDER_TYPE, native_asr.clone())?;
            transcription.register(IOS_SENSEVOICE_CHANNEL_ID, native_asr.clone())?;
            transcription.register(APPLE_SPEECH_PROVIDER_TYPE, native_asr)?;

            // Text polisher router: Cloud LLMs (including OpenAI Fast polish, Anthropic, Gemini, Ark, DeepSeek).
            let polisher_router = Arc::new(TextPolisherRouter::default());
            let cloud_llm: Arc<dyn TextPolisher> =
                Arc::new(SharedCloudTextPolisher::new(credentials.clone()));
            for provider in SHARED_CLOUD_LLM_PROVIDER_TYPES {
                polisher_router.register(*provider, cloud_llm.clone())?;
            }

            // Audio recorder wrapping openless-core's ExternalAudioRecorder + native live capture bridge.
            let recorder: Arc<dyn openless_core::AudioRecorder> = Arc::new(IosAudioRecorder::new(
                data_dir.join("recordings"),
                Arc::clone(&broker),
                Arc::clone(&sessions),
            ));

            // Traditional ASR -> LLM pipeline + Multimodal Omni (including Native Realtime protocols).
            let transcription_port: Arc<dyn TranscriptionEngine> = transcription.clone();
            let polisher_port: Arc<dyn TextPolisher> = polisher_router.clone();
            let traditional = Arc::new(
                PipelineDictationEngine::new(
                    Arc::clone(&recorder),
                    Arc::clone(&transcription_port),
                    Arc::clone(&polisher_port),
                )
                .with_async_startup_spawner(deps.task_spawner.clone()),
            );
            let engine_router = Arc::new(DictationEngineRouter::new(traditional));
            let omni_engine: Arc<dyn DictationEngine> = Arc::new(SharedOmniDictationEngine::new(
                credentials.clone(),
                recorder,
            ));
            for provider in SHARED_OMNI_PROVIDER_TYPES {
                engine_router.register_omni(*provider, omni_engine.clone())?;
            }

            let auxiliary_polisher = Arc::new(SharedAuxiliaryTextPolisher::new(
                credentials.clone(),
                polisher_router,
            ));
            deps.dictation_engine = engine_router;
            deps.services.configure_auxiliary_runtime(
                auxiliary_polisher.clone(),
                transcription_port.clone(),
            );
            deps.services.provider = Arc::new(
                ProviderService::new(credentials.clone(), deps.task_spawner.clone())
                    .with_native_transcription(transcription_port),
            );

            let backend = Arc::new(OpenLessBackend::new_with_repositories(
                backend_config,
                deps,
                repositories,
            )?);
            backend.bind_restore_runtime_effects(Arc::new(IosRestoreRuntimeEffects {
                backend: Arc::downgrade(&backend),
            }))?;
            Ok((backend, auxiliary_polisher))
        };

        let (backend, auxiliary_polisher) = match build_backend(
            &data_dir,
            &cache_dir,
            &config.locale,
            &config.app_version,
            &sync_origin,
        ) {
            Ok(pair) => pair,
            Err(err) if is_recoverable_sync_boot_error(&err) => {
                eprintln!(
                    "[CoreHost] recoverable sync boot error ({:?}): {}; resetting encrypted-sync cache and retrying once",
                    err.code, err.message
                );
                let _ = std::fs::remove_dir_all(data_dir.join("encrypted-sync"));
                build_backend(
                    &data_dir,
                    &cache_dir,
                    &config.locale,
                    &config.app_version,
                    &sync_origin,
                )?
            }
            Err(err) => return Err(err),
        };

        runtime.block_on(async {
            if let Err(err) = backend.start().await {
                eprintln!(
                    "[CoreHost] backend.start warning ({:?}): {}",
                    err.code, err.message
                );
            }
            if let Err(err) =
                providers::ensure_initial_provider_defaults(&backend, &credentials).await
            {
                eprintln!(
                    "[CoreHost] ensure_initial_provider_defaults warning ({:?}): {}",
                    err.code, err.message
                );
            }
        });

        // Forward live streaming ASR (`TranscriptDelta`) and streaming LLM polish (`PolishDelta`)
        // events from `openless-core` to Swift so both cloud WS ASR and LLM polish stream in real time.
        {
            let mut subscription = backend.subscribe();
            let broker_for_events = Arc::clone(&broker);
            let sessions_for_events = Arc::clone(&sessions);
            runtime.spawn(async move {
                let mut accumulators: HashMap<openless_core::types::SessionId, String> = HashMap::new();
                loop {
                    let event = match subscription.recv().await {
                        Ok(event) => event,
                        Err(
                            openless_core::EventRecvError::Lagged(_)
                            | openless_core::EventRecvError::Empty,
                        ) => continue,
                        Err(openless_core::EventRecvError::Closed) => break,
                    };
                    match event.kind {
                        openless_core::BackendEventKind::DictationStateChanged(state) => {
                            use openless_core::types::DictationPhase;
                            match state.phase {
                                DictationPhase::Starting | DictationPhase::Idle => {
                                    accumulators.clear()
                                }
                                DictationPhase::Cancelled
                                | DictationPhase::Failed
                                | DictationPhase::Completed => {
                                    if let Some(id) = state.session_id.or(event.session_id) {
                                        accumulators.remove(&id);
                                    }
                                }
                                _ => {}
                            }
                        }
                        openless_core::BackendEventKind::TranscriptDelta(delta) => {
                            let Some(session_id) = event.session_id else {
                                continue;
                            };
                            let text = accumulators.entry(session_id).or_default();
                            let offset = usize::try_from(delta.offset).unwrap_or(0);
                            let mut next: String = text.chars().take(offset).collect();
                            next.push_str(&delta.text);
                            *text = next.clone();
                            let label = sessions_for_events.client_label(session_id);
                            if !next.trim().is_empty() {
                                broker_for_events.emit_event(
                                    "partialTranscript",
                                    json!({ "session": label, "text": next }),
                                );
                            }
                            if delta.is_final {
                                accumulators.remove(&session_id);
                            }
                        }
                        openless_core::BackendEventKind::PolishDelta(delta) => {
                            let Some(session_id) = event.session_id else {
                                continue;
                            };
                            let text = accumulators.entry(session_id).or_default();
                            let offset = usize::try_from(delta.offset).unwrap_or(0);
                            let mut next: String = text.chars().take(offset).collect();
                            next.push_str(&delta.text);
                            *text = next.clone();
                            let label = sessions_for_events.client_label(session_id);
                            if !next.trim().is_empty() {
                                broker_for_events.emit_event(
                                    "partialTranscript",
                                    json!({ "session": label, "text": next }),
                                );
                            }
                            if delta.is_final {
                                accumulators.remove(&session_id);
                            }
                        }
                        _ => {}
                    }
                }
            });
        }

        let voice = Arc::new(VoiceController::new(
            Arc::clone(&backend),
            Arc::clone(&credentials),
            Arc::clone(&broker),
            sessions,
            auxiliary_polisher,
        ));
        let account_sync = Arc::new(AccountSyncController::new(
            Arc::clone(&backend),
            credentials.clone(),
        ));

        Ok(CoreHostHandle {
            runtime,
            inner: Arc::new(Self {
                backend,
                credentials,
                broker,
                voice,
                account_sync,
            }),
        })
    }

    async fn dispatch(&self, action: &str, args: Value) -> Result<Value, BackendError> {
        if matches!(
            action,
            "bootstrapSnapshot"
                | "startDictation"
                | "processStagedAudio"
                | "polishText"
                | "listVocabulary"
                | "listVocabularyGroups"
                | "exportKeyboardVocabularySnapshot"
                | "enableEncryptedSync"
                | "unlockEncryptedSync"
                | "syncNow"
                | "previewSyncConflicts"
                | "resolveSyncConflicts"
                | "resetLocalSyncState"
        ) {
            self.backend.flush_pending_persistence().await;
        }
        match action {
            // Bootstrap & Preferences
            "bootstrapSnapshot" => self.bootstrap_snapshot().await,
            "getPreferences" => serde_json::to_value(self.backend.get_preferences()).map_err(|_| {
                BackendError::new(BackendErrorCode::Internal, "encode preferences failed")
            }),
            "updatePreferences" => self.update_preferences(args),

            // Voice Dictation & Post-Processing
            "startDictation" => self.voice.start_dictation(args).await,
            "finishDictation" => self.voice.finish_dictation(args).await,
            "cancelDictation" => self.voice.cancel_dictation(args).await,
            "processStagedAudio" => self.voice.process_staged_audio(args).await,
            "polishText" => self.voice.polish_text(args).await,

            // Providers (ASR / LLM / Omni / Realtime / Local)
            "listProviders" => providers::list_providers(&self.backend, &self.credentials).await,
            "getProviderSummary" => {
                providers::get_provider_summary(&self.backend, &self.credentials).await
            }
            "setActiveProvider" => {
                providers::set_active_provider(&self.backend, &self.credentials, args).await
            }
            "setPipelineMode" => {
                providers::set_pipeline_mode(&self.backend, &self.credentials, args).await
            }
            "setAutoPolish" => {
                providers::set_auto_polish(&self.backend, &self.credentials, args).await
            }
            "upsertChannel" => {
                providers::upsert_channel(&self.backend, &self.credentials, args).await
            }
            "deleteChannel" => {
                providers::delete_channel(&self.backend, &self.credentials, args).await
            }
            "setChannelCredential" => providers::set_channel_credential(&self.backend, args).await,
            "deleteChannelCredential" => {
                providers::delete_channel_credential(&self.backend, args).await
            }
            "testChannel" => providers::test_channel(&self.backend, args).await,
            "fetchChannelModels" => providers::fetch_channel_models(&self.backend, args).await,

            // History & Activity (ensure any deferred stop_dictation_session_fast commits are visible)
            "listHistory" => {
                self.backend.flush_pending_persistence().await;
                library::list_history(&self.backend, args)
            }
            "getHistoryDetail" => {
                self.backend.flush_pending_persistence().await;
                library::get_history_detail(&self.backend, args)
            }
            "getHistoryAudioPath" => {
                self.backend.flush_pending_persistence().await;
                library::get_history_audio_path(&self.backend, args)
            }
            "retranscribeHistory" => {
                self.backend.flush_pending_persistence().await;
                library::retranscribe_history(&self.backend, args).await
            }
            "repolishHistory" => {
                self.backend.flush_pending_persistence().await;
                library::repolish_history(&self.backend, args).await
            }
            "deleteHistory" => {
                self.backend.flush_pending_persistence().await;
                library::delete_history(&self.backend, args)
            }
            "clearHistory" => {
                self.backend.flush_pending_persistence().await;
                library::clear_history(&self.backend)
            }
            "getActivityStats" => {
                self.backend.flush_pending_persistence().await;
                library::get_activity_stats(&self.backend)
            }

            // Vocabulary & Corrections
            "listVocabulary" => library::list_vocabulary(&self.backend, args),
            "saveVocabulary" => library::save_vocabulary(&self.backend, args),
            "setVocabularyEnabled" => library::set_vocabulary_enabled(&self.backend, args),
            "deleteVocabulary" => library::delete_vocabulary(&self.backend, args),
            "clearVocabulary" => library::clear_vocabulary(&self.backend),
            "listVocabularyGroups" => library::list_vocabulary_groups(&self.backend),
            "setActiveVocabularyGroup" => library::set_active_vocabulary_group(&self.backend, args),
            "saveVocabularyGroup" => library::save_vocabulary_group(&self.backend, args),
            "deleteVocabularyGroup" => library::delete_vocabulary_group(&self.backend, args),
            "appendVocabularyGroupPhrases" => {
                library::append_vocabulary_group_phrases(&self.backend, args)
            }
            "removeVocabularyGroupPhrase" => {
                library::remove_vocabulary_group_phrase(&self.backend, args)
            }
            "exportKeyboardVocabularySnapshot" => {
                library::export_keyboard_vocabulary_snapshot(&self.backend)
            }
            "listCorrections" => library::list_corrections(&self.backend),
            "saveCorrection" => library::save_correction(&self.backend, args),
            "deleteCorrection" => library::delete_correction(&self.backend, args),

            // Style Packs, Style Market, Translation Targets
            "listStylePacks" => library::list_style_packs(&self.backend),
            "setActiveStylePack" => library::set_active_style_pack(&self.backend, args),
            "saveStylePack" => library::save_style_pack(&self.backend, args),
            "deleteStylePacks" => library::delete_style_packs(&self.backend, args),
            "importStyleArchive" => library::import_style_archive(&self.backend, args),
            "exportStyleArchive" => library::export_style_archive(&self.backend, args),
            "listMarketStyles" => library::list_market_styles(&self.backend, args).await,
            "listMarketLikes" => library::list_market_likes(&self.backend).await,
            "getMarketStyleDetail" => library::get_market_style_detail(&self.backend, args).await,
            "installMarketStyle" => library::install_market_style(&self.backend, args).await,
            "toggleMarketLike" => library::toggle_market_like(&self.backend, args).await,
            "listTranslationTargets" => library::list_translation_targets(&self.backend),
            "setTranslationDefault" => library::set_translation_default(&self.backend, args),
            "addTranslationTarget" => library::add_translation_target(&self.backend, args),
            "deleteTranslationTarget" => library::delete_translation_target(&self.backend, args),
            "reorderTranslationTargets" => {
                library::reorder_translation_targets(&self.backend, args)
            }

            // Account & 8-Class Whitelist E2EE Cloud Sync
            "getAuthStatus" => self.account_sync.get_auth_status().await,
            "startGithubDeviceFlow" => self.account_sync.start_github_device_flow().await,
            "pollGithubDeviceFlow" => self.account_sync.poll_github_device_flow(args).await,
            "signOutGithub" => self.account_sync.sign_out_github().await,
            "getSyncStatus" => {
                let force_refresh = args["refresh"].as_bool().unwrap_or(false);
                self.account_sync
                    .get_sync_status_with_probe(force_refresh)
                    .await
            }
            "setSyncServerOrigin" => self.account_sync.set_sync_server_origin(args).await,
            "enableEncryptedSync" => self.account_sync.enable_encrypted_sync(args).await,
            "unlockEncryptedSync" => self.account_sync.unlock_encrypted_sync(args).await,
            "lockEncryptedSync" => self.account_sync.lock_encrypted_sync().await,
            "changeSyncPassword" => self.account_sync.change_sync_password(args).await,
            "syncNow" => self.account_sync.sync_now().await,
            "previewSyncConflicts" => self.account_sync.preview_sync_conflicts(args).await,
            "resolveSyncConflicts" => self.account_sync.resolve_sync_conflicts(args).await,
            "resetLocalSyncState" => self.account_sync.reset_local_sync_state().await,

            other => Err(BackendError::new(
                BackendErrorCode::Unsupported,
                format!("unknown CoreHost action: {other}"),
            )),
        }
    }

    async fn bootstrap_snapshot(&self) -> Result<Value, BackendError> {
        let preferences = self.backend.get_preferences();
        let provider_summary =
            providers::get_provider_summary(&self.backend, &self.credentials).await?;
        let providers_list = providers::list_providers(&self.backend, &self.credentials).await?;
        let style_packs = library::list_style_packs(&self.backend)?;
        let translation = library::list_translation_targets(&self.backend)?;
        let activity = library::get_activity_stats(&self.backend)?;
        let sync_status = self.account_sync.get_sync_status_local().ok();
        let vocabulary_snapshot = library::export_keyboard_vocabulary_snapshot(&self.backend)?;
        Ok(json!({
            "contractVersion": CONTRACT_VERSION,
            "preferences": preferences,
            "providerSummary": provider_summary,
            "providers": providers_list,
            "stylePacks": style_packs,
            "translation": translation,
            "activity": activity,
            "syncStatus": sync_status,
            "vocabularySnapshot": vocabulary_snapshot,
        }))
    }

    fn update_preferences(&self, args: Value) -> Result<Value, BackendError> {
        if let Some(patch) = args.get("patch").and_then(Value::as_object) {
            let mut edits = BTreeMap::new();
            for (k, v) in patch {
                let pointer = if k.starts_with('/') {
                    k.clone()
                } else {
                    format!("/{k}")
                };
                edits.insert(pointer, v.clone());
            }
            let outcome = openless_core::preference_patch::update_fields_with_profile(
                &edits,
                || {
                    let (prefs, rev) = self.backend.settings_snapshot();
                    (rev, prefs)
                },
                |draft, rev| {
                    self.backend.update_settings(
                        draft,
                        SettingsUpdateOptions::SETTINGS_DOCUMENT.at_revision(rev),
                        &NoopSettingsRuntime,
                    )
                },
                self.backend.platform_profile(),
            )?;
            return serde_json::to_value(outcome.preferences).map_err(|_| {
                BackendError::new(BackendErrorCode::Internal, "encode preferences failed")
            });
        }

        // Also accept direct top-level preference fields (camelCase) as a convenience patch.
        if let Some(obj) = args.as_object() {
            let mut edits = BTreeMap::new();
            for (k, v) in obj {
                if matches!(k.as_str(), "id" | "action" | "payload") {
                    continue;
                }
                let pointer = if k.starts_with('/') {
                    k.clone()
                } else {
                    format!("/{k}")
                };
                edits.insert(pointer, v.clone());
            }
            if !edits.is_empty() {
                let outcome = openless_core::preference_patch::update_fields_with_profile(
                    &edits,
                    || {
                        let (prefs, rev) = self.backend.settings_snapshot();
                        (rev, prefs)
                    },
                    |draft, rev| {
                        self.backend.update_settings(
                            draft,
                            SettingsUpdateOptions::SETTINGS_DOCUMENT.at_revision(rev),
                            &NoopSettingsRuntime,
                        )
                    },
                    self.backend.platform_profile(),
                )?;
                return serde_json::to_value(outcome.preferences).map_err(|_| {
                    BackendError::new(BackendErrorCode::Internal, "encode preferences failed")
                });
            }
        }

        serde_json::to_value(self.backend.get_preferences()).map_err(|_| {
            BackendError::new(BackendErrorCode::Internal, "encode preferences failed")
        })
    }

}

impl CoreHostHandle {
    fn shutdown(self) {
        let deadline = Instant::now() + Duration::from_secs(2);
        self.inner.broker.close();
        let _ = self.runtime.block_on(async {
            tokio::time::timeout(Duration::from_secs(1), async {
                self.inner.backend.flush_pending_persistence().await;
                self.inner.backend.shutdown().await
            })
            .await
        });
        self.runtime
            .shutdown_timeout(deadline.saturating_duration_since(Instant::now()));
    }
}

unsafe fn slice_from_raw<'a>(ptr: *const u8, len: usize, max_len: usize) -> Option<&'a [u8]> {
    if ptr.is_null() || len == 0 || len > max_len {
        return None;
    }
    Some(std::slice::from_raw_parts(ptr, len))
}

#[no_mangle]
pub extern "C" fn ol_ios_contract_version() -> u32 {
    CONTRACT_VERSION
}

/// Copies the last `ol_ios_create` diagnostic UTF-8 message (if any) into `buf`.
///
/// # Safety
/// If `buf` is non-null, it must point to at least `cap` writable bytes.
#[no_mangle]
pub unsafe extern "C" fn ol_ios_last_error(buf: *mut u8, cap: usize) -> usize {
    std::panic::catch_unwind(|| {
        let msg = LAST_CREATE_ERROR
            .get_or_init(|| Mutex::new(String::new()))
            .lock()
            .map(|guard| guard.clone())
            .unwrap_or_default();
        let bytes = msg.as_bytes();
        if buf.is_null() || cap == 0 {
            return bytes.len();
        }
        let mut copy_len = bytes.len().min(cap);
        while !msg.is_char_boundary(copy_len) {
            copy_len -= 1;
        }
        std::ptr::copy_nonoverlapping(bytes.as_ptr(), buf, copy_len);
        copy_len
    })
    .unwrap_or(0)
}

/// # Safety
/// `json` must point to `length` readable bytes containing UTF-8 JSON.
#[no_mangle]
pub unsafe extern "C" fn ol_ios_create(
    json: *const u8,
    length: usize,
    event: Option<EventCallback>,
    audio: Option<PcmCallback>,
    context: u64,
) -> u64 {
    clear_last_create_error();
    match std::panic::catch_unwind(|| {
        let Some(bytes) = slice_from_raw(json, length, MAX_JSON_BYTES) else {
            set_last_create_error("invalid_argument: init JSON slice out of bounds");
            return 0;
        };
        let config = match serde_json::from_slice::<InitConfig>(bytes) {
            Ok(cfg) => cfg,
            Err(err) => {
                set_last_create_error(format!("invalid_argument: init JSON parse failed: {err}"));
                return 0;
            }
        };
        let callbacks = NativeCallbacks {
            event,
            audio,
            context,
        };
        let host = match CoreHost::create(config, callbacks) {
            Ok(host) => host,
            Err(err) => {
                let msg = format!("{:?}: {}", err.code, err.message);
                eprintln!("[CoreHost] ol_ios_create failed ({msg})");
                set_last_create_error(msg);
                return 0;
            }
        };
        let handle = NEXT_HOST_ID.fetch_add(1, Ordering::AcqRel);
        hosts()
            .lock()
            .unwrap_or_else(|e| e.into_inner())
            .insert(handle, host);
        handle
    }) {
        Ok(handle) => handle,
        Err(_) => {
            set_last_create_error("internal_panic: ol_ios_create panicked");
            0
        }
    }
}

/// # Safety
/// `json` must point to `length` readable bytes containing UTF-8 JSON.
#[no_mangle]
pub unsafe extern "C" fn ol_ios_command(host: u64, json: *const u8, length: usize) -> i32 {
    std::panic::catch_unwind(|| {
        let Some(bytes) = slice_from_raw(json, length, MAX_JSON_BYTES) else {
            return -1;
        };
        let Ok(envelope) = serde_json::from_slice::<CommandEnvelope>(bytes) else {
            return -2;
        };
        let (runtime, instance) = {
            let hosts = hosts().lock().unwrap_or_else(|e| e.into_inner());
            let Some(host) = hosts.get(&host) else {
                return -3;
            };
            (host.runtime.handle().clone(), Arc::clone(&host.inner))
        };
        let request_id = envelope.id.clone();
        let action = envelope.action.clone();
        let args = envelope.args();
        runtime.spawn(async move {
            let result = instance.dispatch(&action, args).await;
            instance.broker.emit_response(&request_id, result);
        });
        0
    })
    .unwrap_or(-99)
}

/// # Safety
/// `json` must point to `length` readable bytes containing UTF-8 JSON.
#[no_mangle]
pub unsafe extern "C" fn ol_ios_reply(host: u64, json: *const u8, length: usize) -> i32 {
    std::panic::catch_unwind(|| {
        let Some(bytes) = slice_from_raw(json, length, MAX_JSON_BYTES) else {
            return -1;
        };
        let Some(instance) = hosts()
            .lock()
            .unwrap_or_else(|e| e.into_inner())
            .get(&host)
            .map(|host| Arc::clone(&host.inner))
        else {
            return -3;
        };
        if instance.broker.handle_reply(bytes) {
            0
        } else {
            -4
        }
    })
    .unwrap_or(-99)
}

/// # Safety
/// `session` must be a valid NUL-terminated UTF-8 string (or null to target active session),
/// and `pcm` must point to `length` readable bytes of 16kHz Int16 mono PCM.
#[no_mangle]
pub unsafe extern "C" fn ol_ios_feed_pcm(
    host: u64,
    session: *const c_char,
    pcm: *const u8,
    length: usize,
) -> i32 {
    std::panic::catch_unwind(|| {
        let Some(bytes) = slice_from_raw(pcm, length, MAX_PCM_CHUNK_BYTES) else {
            return -1;
        };
        let session_str = if session.is_null() {
            ""
        } else {
            match CStr::from_ptr(session).to_str() {
                Ok(s) => s,
                Err(_) => return -2,
            }
        };
        let Some(instance) = hosts()
            .lock()
            .unwrap_or_else(|e| e.into_inner())
            .get(&host)
            .map(|host| Arc::clone(&host.inner))
        else {
            return -3;
        };
        match instance.voice.feed_pcm(session_str, bytes) {
            Ok(()) => 0,
            Err(_) => -5,
        }
    })
    .unwrap_or(-99)
}

#[no_mangle]
pub extern "C" fn ol_ios_destroy(host: u64) {
    let _ = std::panic::catch_unwind(|| {
        let removed = hosts()
            .lock()
            .unwrap_or_else(|e| e.into_inner())
            .remove(&host);
        if let Some(instance) = removed {
            instance.shutdown();
        }
    });
}

#[cfg(test)]
mod a_bootstrap {
    #[test]
    fn installs_ios_host_ports() {
        crate::host_filesystem::install();
        crate::host_profiles::platform_policy::install();
        let profile = crate::host_profiles::HostProfiles::ios();
        assert_eq!(profile.capabilities.platform, "ios");
        assert!(profile.capabilities.supports_local_asr);
        assert!(profile.capabilities.supports_ime_input);
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::credentials::{MemoryVaultStorage, APPLE_SPEECH_CHANNEL_ID};
    use openless_core::cloud_sync_e2ee_documents::{
        mobile_whitelist::{
            is_mobile_whitelisted, overlay_desktop_passthrough_for_upload,
            overlay_local_settings_for_restore, project_mobile_whitelist, MOBILE_EXCLUDED_KINDS,
            MOBILE_WHITELIST_KINDS,
        },
        DocumentKind, DocumentSet, LogicalDocument, Revision, SourceDevice,
    };
    use std::sync::atomic::AtomicUsize;

    fn temp_dir(label: &str) -> PathBuf {
        let dir = std::env::temp_dir().join(format!(
            "openless-ios-corehost-{label}-{}",
            uuid::Uuid::new_v4()
        ));
        std::fs::create_dir_all(&dir).unwrap();
        dir
    }

    fn make_test_host(root: &std::path::Path, storage: Arc<MemoryVaultStorage>) -> CoreHostHandle {
        let creds = Arc::new(IosCredentialStore::with_storage(storage, None).unwrap());
        let cfg = InitConfig {
            data_dir: root.join("data").to_string_lossy().into_owned(),
            cache_dir: root.join("cache").to_string_lossy().into_owned(),
            locale: "zh-CN".into(),
            app_version: "2.0.3-test".into(),
            developer_mode: false,
            sync_origin: None,
        };
        let callbacks = NativeCallbacks {
            event: None,
            audio: None,
            context: 0,
        };
        CoreHost::create_with_credentials(cfg, callbacks, creds).unwrap()
    }

    #[test]
    fn destroy_with_inflight_native_request_releases_host_and_closes_broker() {
        let root = temp_dir("destroy-inflight");
        let host = make_test_host(&root, Arc::new(MemoryVaultStorage::default()));
        let id = NEXT_HOST_ID.fetch_add(1, Ordering::Relaxed);
        let inner = Arc::clone(&host.inner);
        let weak = Arc::downgrade(&inner);
        let (started, wait) = std::sync::mpsc::channel();
        host.runtime.spawn(async move {
            started.send(()).unwrap();
            let _ = inner.broker.request("nativeCaptureStart", json!({})).await;
        });
        hosts().lock().unwrap().insert(id, host);
        wait.recv_timeout(Duration::from_secs(5)).unwrap();
        ol_ios_destroy(id);
        assert!(weak.upgrade().is_none());
        assert!(!hosts().lock().unwrap().contains_key(&id));
        std::fs::remove_dir_all(root).unwrap();
    }

    #[test]
    fn same_language_translation_does_not_require_a_model() {
        let root = temp_dir("same-language");
        let host = make_test_host(&root, Arc::new(MemoryVaultStorage::default()));
        host.runtime.block_on(async {
            host.inner
                .dispatch(
                    "updatePreferences",
                    json!({"workingLanguages": ["English"]}),
                )
                .await
                .unwrap();
            let result = host
                .inner
                .dispatch(
                    "polishText",
                    json!({
                        "text": "hello", "mode": "translation", "targetLanguage": "English",
                        "stylePackId": "builtin.raw", "recordHistory": false,
                    }),
                )
                .await
                .unwrap();
            assert_eq!(result["finalText"], "hello");
        });
        host.shutdown();
        std::fs::remove_dir_all(root).unwrap();
    }

    #[test]
    fn cold_boot_initializes_apple_speech_and_subsequent_restart_preserves_user_selection() {
        let root = temp_dir("provider-persist");
        let storage = Arc::new(MemoryVaultStorage::default());

        // First cold boot: no active ASR -> defaults to apple-speech.
        {
            let host = make_test_host(&root, Arc::clone(&storage));
            let summary = host
                .runtime
                .block_on(host.inner.dispatch("getProviderSummary", json!({})))
                .unwrap();
            assert_eq!(summary["activeProviderID"], APPLE_SPEECH_CHANNEL_ID);
            assert_eq!(summary["isLocalProvider"], true);

            // Switch to ios-sensevoice.
            let switched = host
                .runtime
                .block_on(host.inner.dispatch(
                    "setActiveProvider",
                    json!({ "kind": "asr", "channelId": IOS_SENSEVOICE_CHANNEL_ID }),
                ))
                .unwrap();
            assert_eq!(switched["activeProviderID"], IOS_SENSEVOICE_CHANNEL_ID);
            host.shutdown();
        }

        // Second boot with persisted data + keychain storage: selection MUST stay ios-sensevoice!
        {
            let host = make_test_host(&root, Arc::clone(&storage));
            let summary = host
                .runtime
                .block_on(host.inner.dispatch("getProviderSummary", json!({})))
                .unwrap();
            assert_eq!(summary["activeProviderID"], IOS_SENSEVOICE_CHANNEL_ID);

            // Create and switch to a cloud ASR provider and restart again.
            let upserted = host
                .runtime
                .block_on(host.inner.dispatch(
                    "upsertChannel",
                    json!({
                        "kind": "asr",
                        "providerType": "openai",
                        "name": "OpenAI Whisper",
                        "credentials": { "asr.api_key": "sk-test-asr" },
                        "activate": true
                    }),
                ))
                .unwrap();
            let cloud_id = upserted["channelId"].as_str().unwrap().to_owned();
            host.shutdown();

            let host2 = make_test_host(&root, Arc::clone(&storage));
            let summary2 = host2
                .runtime
                .block_on(host2.inner.dispatch("getProviderSummary", json!({})))
                .unwrap();
            assert_eq!(summary2["activeProviderID"], cloud_id);
            assert_eq!(summary2["isLocalProvider"], false);
            host2.shutdown();
        }

        let _ = std::fs::remove_dir_all(root);
    }

    #[test]
    fn intent_policy_enables_polish_and_translation_when_any_llm_or_omni_configured() {
        let root = temp_dir("intent-policy");
        let storage = Arc::new(MemoryVaultStorage::default());
        let host = make_test_host(&root, Arc::clone(&storage));

        // Initially no LLM or Omni configured -> canPolish & canTranslate false.
        let initial = host
            .runtime
            .block_on(host.inner.dispatch("getProviderSummary", json!({})))
            .unwrap();
        assert_eq!(initial["canPolish"], false);
        assert_eq!(initial["canTranslate"], false);

        // Configure an LLM channel (even without switching away from local ASR).
        host.runtime
            .block_on(host.inner.dispatch(
                "upsertChannel",
                json!({
                    "kind": "llm",
                    "providerType": "openai",
                    "name": "OpenAI Fast",
                    "credentials": { "ark.api_key": "sk-test-llm", "ark.model_id": "gpt-4o-mini" },
                    "activate": true
                }),
            ))
            .unwrap();

        let with_llm = host
            .runtime
            .block_on(host.inner.dispatch("getProviderSummary", json!({})))
            .unwrap();
        assert_eq!(with_llm["canPolish"], true);
        assert_eq!(with_llm["canTranslate"], true);

        // Delete LLM, configure Omni instead -> polish & translate MUST still be enabled!
        let llm_id = with_llm["activeLLM"]["channelID"]
            .as_str()
            .unwrap()
            .to_owned();
        host.runtime
            .block_on(host.inner.dispatch(
                "deleteChannel",
                json!({ "kind": "llm", "channelId": llm_id }),
            ))
            .unwrap();
        let after_del = host
            .runtime
            .block_on(host.inner.dispatch("getProviderSummary", json!({})))
            .unwrap();
        assert_eq!(after_del["canPolish"], false);

        host.runtime
            .block_on(host.inner.dispatch(
                "upsertChannel",
                json!({
                    "kind": "omni",
                    "id": "openai-realtime",
                    "providerType": "openai-realtime",
                    "name": "OpenAI Realtime",
                    "credentials": { "omni.api_key": "sk-test-omni", "omni.model": "gpt-4o-realtime-preview" },
                    "activate": true
                }),
            ))
            .unwrap();
        // In Traditional mode with no LLM configured, configuring only an Omni channel
        // must NOT falsely advertise polish/translate capability until switched to Multimodal.
        let with_omni_in_traditional = host
            .runtime
            .block_on(host.inner.dispatch("getProviderSummary", json!({})))
            .unwrap();
        assert_eq!(with_omni_in_traditional["canPolish"], false);
        assert_eq!(with_omni_in_traditional["canTranslate"], false);

        host.runtime
            .block_on(
                host.inner
                    .dispatch("setPipelineMode", json!({ "mode": "multimodal" })),
            )
            .unwrap();
        let with_omni = host
            .runtime
            .block_on(host.inner.dispatch("getProviderSummary", json!({})))
            .unwrap();
        assert_eq!(with_omni["canPolish"], true);
        assert_eq!(with_omni["canTranslate"], true);

        host.shutdown();
        let _ = std::fs::remove_dir_all(root);
    }

    #[test]
    fn vocabulary_case_insensitive_dedupe_and_keyboard_snapshot_export() {
        let root = temp_dir("vocab-dedupe");
        let storage = Arc::new(MemoryVaultStorage::default());
        let host = make_test_host(&root, Arc::clone(&storage));

        let saved = host
            .runtime
            .block_on(
                host.inner
                    .dispatch("saveVocabulary", json!({ "phrase": "OpenLess" })),
            )
            .unwrap();
        let id = saved["entry"]["id"].as_str().unwrap().to_owned();

        // Case-insensitive duplicate MUST be rejected!
        let dup = host.runtime.block_on(
            host.inner
                .dispatch("saveVocabulary", json!({ "phrase": "openless" })),
        );
        assert!(dup.is_err());
        assert!(dup.unwrap_err().message.contains("duplicate_vocabulary"));

        // Updating the same entry with different casing succeeds.
        let updated = host
            .runtime
            .block_on(host.inner.dispatch(
                "saveVocabulary",
                json!({ "id": id, "phrase": "OpenLess iOS" }),
            ))
            .unwrap();
        assert_eq!(updated["entry"]["phrase"], "OpenLess iOS");

        let snapshot = host
            .runtime
            .block_on(
                host.inner
                    .dispatch("exportKeyboardVocabularySnapshot", json!({})),
            )
            .unwrap();
        let phrases = snapshot["phrases"].as_array().unwrap();
        assert!(phrases.iter().any(|v| v == "OpenLess iOS"));

        host.shutdown();
        let _ = std::fs::remove_dir_all(root);
    }

    #[test]
    fn translation_targets_crud_and_direct_polish_text_correction_route() {
        let root = temp_dir("translation-polish");
        let storage = Arc::new(MemoryVaultStorage::default());
        let host = make_test_host(&root, Arc::clone(&storage));

        // Translation target CRUD
        let added = host
            .runtime
            .block_on(
                host.inner
                    .dispatch("addTranslationTarget", json!({ "language": "en" })),
            )
            .unwrap();
        assert_eq!(added["languages"], json!(["English"]));
        assert_eq!(added["defaultLanguage"], "English");

        host.runtime
            .block_on(
                host.inner
                    .dispatch("addTranslationTarget", json!({ "language": "ja" })),
            )
            .unwrap();
        let reordered = host
            .runtime
            .block_on(host.inner.dispatch(
                "reorderTranslationTargets",
                json!({ "languages": ["ja", "en"] }),
            ))
            .unwrap();
        assert_eq!(reordered["languages"], json!(["日本語", "English"]));

        let defaulted = host
            .runtime
            .block_on(
                host.inner
                    .dispatch("setTranslationDefault", json!({ "language": "ja" })),
            )
            .unwrap();
        assert_eq!(defaulted["defaultLanguage"], "日本語");

        let deleted = host
            .runtime
            .block_on(
                host.inner
                    .dispatch("deleteTranslationTarget", json!({ "language": "ja" })),
            )
            .unwrap();
        assert_eq!(deleted["languages"], json!(["English"]));
        assert_eq!(deleted["defaultLanguage"], "English");

        // Correction rule + direct polishText (raw mode with no LLM configured -> applies correction + logs history!)
        host.runtime
            .block_on(host.inner.dispatch(
                "saveCorrection",
                json!({ "pattern": "open less", "replacement": "OpenLess" }),
            ))
            .unwrap();
        let polished = host
            .runtime
            .block_on(host.inner.dispatch(
                "polishText",
                json!({ "text": "hello open less", "mode": "dictation" }),
            ))
            .unwrap();
        assert_eq!(polished["rawText"], "hello open less");
        assert_eq!(polished["finalText"], "hello OpenLess");
        assert!(polished["historyId"].as_str().is_some());

        // Translation without any configured LLM/Omni MUST return a clear error.
        let trans_err = host.runtime.block_on(host.inner.dispatch(
            "polishText",
            json!({ "text": "hello", "mode": "translation", "targetLanguage": "English" }),
        ));
        assert!(trans_err.is_err());

        host.shutdown();
        let _ = std::fs::remove_dir_all(root);
    }

    #[test]
    fn mobile_e2ee_whitelist_enforces_eight_classes_and_desktop_passthrough() {
        assert_eq!(MOBILE_WHITELIST_KINDS.len(), 8);
        assert_eq!(MOBILE_EXCLUDED_KINDS.len(), 3);
        for kind in MOBILE_WHITELIST_KINDS {
            assert!(is_mobile_whitelisted(kind));
        }
        for kind in MOBILE_EXCLUDED_KINDS {
            assert!(!is_mobile_whitelisted(kind));
        }

        let mac = SourceDevice {
            id: "aaaaaaaa-aaaa-4aaa-8aaa-aaaaaaaaaaaa".into(),
            os: "macos".into(),
            arch: "aarch64".into(),
            app_version: "2.0.3".into(),
        };
        let ios = SourceDevice {
            id: "bbbbbbbb-bbbb-4bbb-8bbb-bbbbbbbbbbbb".into(),
            os: "ios".into(),
            arch: "aarch64".into(),
            app_version: "2.0.3".into(),
        };
        let rev = Revision::new(2);

        let remote_full = DocumentSet {
            schema_version: 1,
            exported_at: "2026-12-09T10:00:00Z".into(),
            source_device: mac.clone(),
            documents: vec![
                LogicalDocument {
                    id: "defaultMode".into(),
                    kind: DocumentKind::Preferences,
                    schema_version: 1,
                    value: json!("formal"),
                },
                LogicalDocument {
                    id: "locale".into(),
                    kind: DocumentKind::UiPreferences,
                    schema_version: 1,
                    value: json!("en"),
                },
                LogicalDocument {
                    id: mac.id.clone(),
                    kind: DocumentKind::DeviceProfile,
                    schema_version: 1,
                    value: json!({
                        "device": mac,
                        "preferences": { "useSystemProxy": false },
                        "channels": [],
                        "providerCredentials": [],
                        "windowPositions": []
                    }),
                },
                LogicalDocument {
                    id: "w-1".into(),
                    kind: DocumentKind::Dictionary,
                    schema_version: 1,
                    value: json!({
                        "id": "w-1",
                        "phrase": "DesktopWord",
                        "createdAt": "2026-12-09T09:00:00Z",
                        "enabled": true,
                        "hits": 0,
                        "sortIndex": 0
                    }),
                },
            ],
            tombstones: vec![],
        };

        let local_full = DocumentSet {
            schema_version: 1,
            exported_at: "2026-12-09T10:05:00Z".into(),
            source_device: ios.clone(),
            documents: vec![
                LogicalDocument {
                    id: "defaultMode".into(),
                    kind: DocumentKind::Preferences,
                    schema_version: 1,
                    value: json!("raw"),
                },
                LogicalDocument {
                    id: "locale".into(),
                    kind: DocumentKind::UiPreferences,
                    schema_version: 1,
                    value: json!("zh-CN"),
                },
                LogicalDocument {
                    id: "w-2".into(),
                    kind: DocumentKind::Dictionary,
                    schema_version: 1,
                    value: json!({
                        "id": "w-2",
                        "phrase": "iOSWord",
                        "createdAt": "2026-12-09T09:05:00Z",
                        "enabled": true,
                        "hits": 0,
                        "sortIndex": 0
                    }),
                },
            ],
            tombstones: vec![],
        };

        let ios_scoped = project_mobile_whitelist(local_full.clone(), rev).unwrap();
        assert!(ios_scoped
            .documents()
            .documents
            .iter()
            .all(|d| is_mobile_whitelisted(d.kind)));

        let upload = overlay_desktop_passthrough_for_upload(&ios_scoped, &remote_full).unwrap();
        assert!(upload
            .documents()
            .documents
            .iter()
            .any(|d| d.kind == DocumentKind::Preferences && d.value == json!("formal")));
        assert!(upload
            .documents()
            .documents
            .iter()
            .any(|d| d.kind == DocumentKind::DeviceProfile && d.id == mac.id));
        assert!(upload
            .documents()
            .documents
            .iter()
            .any(|d| d.kind == DocumentKind::Dictionary && d.id == "w-2"));

        let remote_scoped = project_mobile_whitelist(remote_full, rev).unwrap();
        let restored = overlay_local_settings_for_restore(&remote_scoped, &local_full).unwrap();
        assert!(restored
            .documents()
            .documents
            .iter()
            .any(|d| d.kind == DocumentKind::Preferences && d.value == json!("raw")));
        assert!(restored
            .documents()
            .documents
            .iter()
            .any(|d| d.kind == DocumentKind::UiPreferences && d.value == json!("zh-CN")));
        assert!(restored
            .documents()
            .documents
            .iter()
            .any(|d| d.kind == DocumentKind::Dictionary && d.id == "w-1"));
    }

    #[test]
    fn c_abi_contract_version_and_staged_pcm_extractor() {
        assert_eq!(ol_ios_contract_version(), 1);
        let raw_pcm = vec![1u8, 2, 3, 4, 5, 6];
        assert_eq!(
            crate::voice::extract_pcm_from_bytes(raw_pcm.clone()).unwrap(),
            raw_pcm
        );
        assert!(crate::voice::extract_pcm_from_bytes(vec![]).is_err());
        assert!(crate::voice::extract_pcm_from_bytes(vec![1, 2, 3]).is_err());

        // Minimal valid WAV header with 4-byte PCM payload
        let mut wav = Vec::new();
        wav.extend_from_slice(b"RIFF");
        wav.extend_from_slice(&40u32.to_le_bytes());
        wav.extend_from_slice(b"WAVE");
        wav.extend_from_slice(b"fmt ");
        wav.extend_from_slice(&16u32.to_le_bytes());
        wav.extend_from_slice(&[0u8; 16]);
        wav.extend_from_slice(b"data");
        wav.extend_from_slice(&4u32.to_le_bytes());
        wav.extend_from_slice(&[10, 20, 30, 40]);
        assert_eq!(
            crate::voice::extract_pcm_from_bytes(wav).unwrap(),
            vec![10, 20, 30, 40]
        );

        static CALLBACK_COUNT: AtomicUsize = AtomicUsize::new(0);
        extern "C" fn on_event(_ctx: u64, _json: *const u8, _len: usize) {
            CALLBACK_COUNT.fetch_add(1, Ordering::Relaxed);
        }
        let root = temp_dir("c-abi-smoke");
        let init = serde_json::to_vec(&json!({
            "dataDir": root.join("data").to_string_lossy(),
            "cacheDir": root.join("cache").to_string_lossy(),
        }))
        .unwrap();
        let handle = unsafe { ol_ios_create(init.as_ptr(), init.len(), Some(on_event), None, 42) };
        assert!(handle > 0);
        let cmd = serde_json::to_vec(&json!({
            "id": "req-1",
            "action": "getSyncStatus"
        }))
        .unwrap();
        let rc = unsafe { ol_ios_command(handle, cmd.as_ptr(), cmd.len()) };
        assert_eq!(rc, 0);
        // Wait briefly for async response emission.
        for _ in 0..50 {
            if CALLBACK_COUNT.load(Ordering::Relaxed) > 0 {
                break;
            }
            std::thread::sleep(std::time::Duration::from_millis(10));
        }
        assert!(CALLBACK_COUNT.load(Ordering::Relaxed) >= 1);
        ol_ios_destroy(handle);
        let _ = std::fs::remove_dir_all(root);
    }

    #[test]
    fn staged_audio_pipeline_bridges_native_sensevoice_pcm_and_persists_history() {
        use std::sync::atomic::{AtomicBool, AtomicU64};

        static PCM_BYTES_RECEIVED: AtomicUsize = AtomicUsize::new(0);
        static TEST_HOST_HANDLE: AtomicU64 = AtomicU64::new(0);
        static CORR_SAVED: AtomicBool = AtomicBool::new(false);
        static RESPONSE_TEXT: OnceLock<Mutex<Option<String>>> = OnceLock::new();
        let slot = RESPONSE_TEXT.get_or_init(|| Mutex::new(None));
        *slot.lock().unwrap() = None;
        PCM_BYTES_RECEIVED.store(0, Ordering::SeqCst);
        CORR_SAVED.store(false, Ordering::SeqCst);

        extern "C" fn on_pcm(_ctx: u64, _session: *const c_char, _pcm: *const u8, len: usize) {
            PCM_BYTES_RECEIVED.fetch_add(len, Ordering::SeqCst);
        }

        extern "C" fn on_event(_ctx: u64, ptr: *const u8, len: usize) {
            let bytes = unsafe { std::slice::from_raw_parts(ptr, len) };
            let Ok(msg) = serde_json::from_slice::<Value>(bytes) else {
                return;
            };
            let handle = TEST_HOST_HANDLE.load(Ordering::Acquire);
            if msg["kind"] == "event" {
                let event = msg["event"].as_str().unwrap_or("");
                let req_id = msg["payload"]["requestId"].as_str().unwrap_or("");
                if event == "nativeTranscribeStart" && !req_id.is_empty() {
                    let reply = serde_json::to_vec(&json!({
                        "requestId": req_id,
                        "ok": true,
                        "value": { "started": true }
                    }))
                    .unwrap();
                    unsafe {
                        let _ = ol_ios_reply(handle, reply.as_ptr(), reply.len());
                    }
                } else if event == "nativeTranscribeFinish" && !req_id.is_empty() {
                    let reply = serde_json::to_vec(&json!({
                        "requestId": req_id,
                        "ok": true,
                        "text": "hello open less"
                    }))
                    .unwrap();
                    unsafe {
                        let _ = ol_ios_reply(handle, reply.as_ptr(), reply.len());
                    }
                }
            } else if msg["kind"] == "response" && msg["id"] == "corr-1" {
                CORR_SAVED.store(true, Ordering::Release);
            } else if msg["kind"] == "response" && msg["id"] == "staged-1" {
                if let Some(final_text) = msg["value"]["finalText"].as_str() {
                    *RESPONSE_TEXT.get().unwrap().lock().unwrap() = Some(final_text.to_owned());
                }
            }
        }

        let root = temp_dir("staged-audio-e2e");
        let init = serde_json::to_vec(&json!({
            "dataDir": root.join("data").to_string_lossy(),
            "cacheDir": root.join("cache").to_string_lossy(),
        }))
        .unwrap();
        let handle =
            unsafe { ol_ios_create(init.as_ptr(), init.len(), Some(on_event), Some(on_pcm), 1) };
        assert!(handle > 0);
        TEST_HOST_HANDLE.store(handle, Ordering::Release);

        // Add correction rule via C ABI first and wait deterministically for its response
        let corr = serde_json::to_vec(&json!({
            "id": "corr-1",
            "action": "saveCorrection",
            "pattern": "open less",
            "replacement": "OpenLess"
        }))
        .unwrap();
        assert_eq!(unsafe { ol_ios_command(handle, corr.as_ptr(), corr.len()) }, 0);
        for _ in 0..200 {
            if CORR_SAVED.load(Ordering::Acquire) {
                break;
            }
            std::thread::sleep(std::time::Duration::from_millis(10));
        }
        assert!(CORR_SAVED.load(Ordering::Acquire), "saveCorrection response timed out");

        // Write 0.5 second of 16kHz Int16 mono PCM (16,000 bytes)
        let staged_path = root.join("sample.pcm");
        std::fs::write(&staged_path, vec![0x10u8; 16_000]).unwrap();

        let cmd = serde_json::to_vec(&json!({
            "id": "staged-1",
            "action": "processStagedAudio",
            "session": "sess-staged-1",
            "audioPath": staged_path.to_string_lossy(),
            "mode": "dictation"
        }))
        .unwrap();
        assert_eq!(unsafe { ol_ios_command(handle, cmd.as_ptr(), cmd.len()) }, 0);

        for _ in 0..200 {
            if RESPONSE_TEXT.get().unwrap().lock().unwrap().is_some() {
                break;
            }
            std::thread::sleep(std::time::Duration::from_millis(20));
        }

        assert_eq!(
            RESPONSE_TEXT.get().unwrap().lock().unwrap().as_deref(),
            Some("hello OpenLess")
        );
        assert!(PCM_BYTES_RECEIVED.load(Ordering::SeqCst) >= 16_000);

        ol_ios_destroy(handle);
        let _ = std::fs::remove_dir_all(root);
    }

    #[test]
    fn sync_status_reports_mobile_whitelist_and_history_activity_roundtrip() {
        let root = temp_dir("sync-status-history");
        let storage = Arc::new(MemoryVaultStorage::default());
        let host = make_test_host(&root, Arc::clone(&storage));

        let sync = host
            .runtime
            .block_on(host.inner.dispatch("getSyncStatus", json!({})))
            .unwrap();
        assert_eq!(sync["mobileWhitelistEnabled"], true);
        let whitelist = sync["whitelistedDocuments"].as_array().unwrap();
        assert_eq!(whitelist.len(), 8);
        assert!(whitelist.iter().any(|v| v == "stylePacks"));
        assert!(whitelist.iter().any(|v| v == "providerCredentials"));
        assert!(whitelist.iter().any(|v| v == "history"));
        assert!(whitelist.iter().any(|v| v == "activity"));

        let polished = host
            .runtime
            .block_on(host.inner.dispatch(
                "polishText",
                json!({ "text": "hello world", "mode": "dictation", "durationMs": 2000 }),
            ))
            .unwrap();
        let history_id = polished["historyId"].as_str().unwrap().to_owned();

        let history = host
            .runtime
            .block_on(
                host.inner
                    .dispatch("listHistory", json!({ "query": "hello" })),
            )
            .unwrap();
        assert_eq!(history["total"], 1);
        assert_eq!(history["items"][0]["id"], history_id);

        let stats = host
            .runtime
            .block_on(host.inner.dispatch("getActivityStats", json!({})))
            .unwrap();
        assert_eq!(stats["totalCount"], 1);
        assert!(stats["totalChars"].as_u64().unwrap() >= 11);

        // Date range validation rejects inverted dates
        let bad_dates = host.runtime.block_on(host.inner.dispatch(
            "listHistory",
            json!({ "fromDate": "2026-12-10", "toDate": "2026-12-01" }),
        ));
        assert!(bad_dates.is_err());

        host.shutdown();
        let _ = std::fs::remove_dir_all(root);
    }

    #[test]
    fn history_date_filter_honors_local_day_timestamp_boundaries_and_auxiliary_retranscribe() {
        use openless_core::types::{
            DictationSession, HistoryInsertStatus, HistorySource, PolishMode,
        };
        use std::sync::atomic::AtomicBool;

        static RETRANSCRIBE_AUXILIARY_FLAG: AtomicBool = AtomicBool::new(false);
        static AUDIO: Mutex<(Vec<u8>, usize)> = Mutex::new((Vec::new(), 0));
        extern "C" fn capture(_: u64, _: *const std::ffi::c_char, ptr: *const u8, len: usize) {
            // SAFETY: NativeBroker keeps the source slice alive throughout the callback.
            let chunk = unsafe { std::slice::from_raw_parts(ptr, len) };
            let mut audio = AUDIO.lock().unwrap();
            audio.0.extend_from_slice(chunk);
            audio.1 = audio.1.max(len);
        }
        static RETRANSCRIBE_BROKER: OnceLock<Mutex<Option<Arc<NativeBroker>>>> = OnceLock::new();
        RETRANSCRIBE_AUXILIARY_FLAG.store(false, Ordering::SeqCst);

        extern "C" fn on_event(_ctx: u64, ptr: *const u8, len: usize) {
            let bytes = unsafe { std::slice::from_raw_parts(ptr, len) };
            let Ok(msg) = serde_json::from_slice::<Value>(bytes) else {
                return;
            };
            if msg["kind"] != "event" {
                return;
            }
            let event = msg["event"].as_str().unwrap_or("");
            let req_id = msg["payload"]["requestId"].as_str().unwrap_or("");
            if req_id.is_empty() {
                return;
            }
            let Some(broker) = RETRANSCRIBE_BROKER
                .get()
                .and_then(|m| m.lock().unwrap().clone())
            else {
                return;
            };
            if event == "nativeTranscribeStart" {
                if msg["payload"]["auxiliary"].as_bool() == Some(true) {
                    RETRANSCRIBE_AUXILIARY_FLAG.store(true, Ordering::SeqCst);
                }
                let reply = serde_json::to_vec(&json!({
                    "requestId": req_id,
                    "ok": true,
                    "value": { "started": true }
                }))
                .unwrap();
                let _ = broker.handle_reply(&reply);
            } else if event == "nativeTranscribeFinish" {
                let reply = serde_json::to_vec(&json!({
                    "requestId": req_id,
                    "ok": true,
                    "text": "retranscribed ok"
                }))
                .unwrap();
                let _ = broker.handle_reply(&reply);
            }
        }

        let root = temp_dir("history-tz-and-aux");
        let storage = Arc::new(MemoryVaultStorage::default());
        let creds = Arc::new(IosCredentialStore::with_storage(storage, None).unwrap());
        let cfg = InitConfig {
            data_dir: root.join("data").to_string_lossy().into_owned(),
            cache_dir: root.join("cache").to_string_lossy().into_owned(),
            locale: "zh-CN".into(),
            app_version: "1.0.0".into(),
            developer_mode: false,
            sync_origin: None,
        };
        let callbacks = NativeCallbacks {
            event: Some(on_event),
            audio: Some(capture),
            context: 0,
        };
        let host = CoreHost::create_with_credentials(cfg, callbacks, creds).unwrap();
        let slot = RETRANSCRIBE_BROKER.get_or_init(|| Mutex::new(None));
        *slot.lock().unwrap() = Some(Arc::clone(&host.inner.broker));

        // Seed 4 entries spanning Dec 15-17 in UTC+8 (midnight Dec 16 UTC+8 = 2026-12-15T16:00:00Z).
        let make_entry = |id: &str, created_at: &str| DictationSession {
            id: id.into(),
            created_at: created_at.into(),
            source: HistorySource::default(),
            raw_transcript: id.into(),
            asr_transcript: Some(id.into()),
            final_text: id.into(),
            mode: PolishMode::Raw,
            style_pack_id: None,
            translation_active: false,
            polish_source: None,
            app_bundle_id: None,
            app_name: None,
            insert_status: HistoryInsertStatus::Inserted,
            error_code: None,
            duration_ms: Some(1000),
            dictionary_entry_count: None,
            has_audio_recording: Some(false),
            asr_provider: None,
            asr_model: None,
            llm_provider: None,
            llm_model: None,
            pipeline_mode: None,
            asr_ms: None,
            polish_ms: None,
            references: Vec::new(),
        };
        for (id, ts) in [
            ("before-day", "2026-12-15T15:59:59Z"),
            ("start-of-day", "2026-12-15T16:00:00Z"),
            ("noon-of-day", "2026-12-16T04:00:00Z"),
            ("next-day-midnight", "2026-12-16T16:00:00Z"),
        ] {
            host.inner
                .backend
                .append_history(make_entry(id, ts), 0, Some(100))
                .unwrap();
        }

        let filtered = host
            .runtime
            .block_on(host.inner.dispatch(
                "listHistory",
                json!({
                    "fromDate": "2026-12-15T16:00:00Z",
                    "toDateExclusive": "2026-12-16T16:00:00Z"
                }),
            ))
            .unwrap();
        let ids: Vec<&str> = filtered["items"]
            .as_array()
            .unwrap()
            .iter()
            .filter_map(|item| item["id"].as_str())
            .collect();
        assert_eq!(filtered["total"], 2);
        assert!(ids.contains(&"start-of-day"));
        assert!(ids.contains(&"noon-of-day"));
        assert!(!ids.contains(&"before-day"));
        assert!(!ids.contains(&"next-day-midnight"));

        let bad_exclusive = host.runtime.block_on(host.inner.dispatch(
            "listHistory",
            json!({
                "fromDate": "2026-12-16T16:00:00Z",
                "toDateExclusive": "2026-12-16T16:00:00Z"
            }),
        ));
        assert!(bad_exclusive.is_err());

        // Retranscribing a history recording with Apple Speech marks nativeTranscribeStart as auxiliary.
        let recordings_dir = host.inner.backend.data_dir().join("recordings");
        std::fs::create_dir_all(&recordings_dir).unwrap();
        // The entire five-minute clip reaches the native adapter at once.
        let pcm: Vec<_> = (0..=250u8).cycle().take(5 * 60 * 32_000).collect();
        let wav = openless_core::audio::encode_dictation_wav(&pcm).unwrap();
        std::fs::write(recordings_dir.join("noon-of-day.wav"), wav).unwrap();
        let retried = host
            .runtime
            .block_on(host.inner.dispatch(
                "retranscribeHistory",
                json!({ "id": "noon-of-day" }),
            ))
            .unwrap();
        let (received, largest) = std::mem::take(&mut *AUDIO.lock().unwrap());
        assert!(largest <= 64 * 1024, "oversized PCM callback ({largest} bytes)");
        assert!(received == pcm, "history audio was lost or reordered");
        assert!(RETRANSCRIBE_AUXILIARY_FLAG.load(Ordering::SeqCst));
        assert_eq!(retried["entry"]["finalText"], "retranscribed ok");

        *slot.lock().unwrap() = None;
        host.shutdown();
        let _ = std::fs::remove_dir_all(root);
    }

    #[test]
    fn encode_sync_status_includes_next_step_and_get_sync_status_falls_back_when_offline() {
        use openless_core::cloud_sync_e2ee::{
            AuthState, EnableStep, EncryptedSyncStatus, KeyState, SyncState,
        };
        use openless_core::credentials::{
            CredentialKey, CredentialNamespace, CredentialStore, SecretValue,
            CLOUD_SYNC_CUSTOM_TOKEN_ACCOUNT,
        };

        let root = temp_dir("sync-probe-fallback");
        let storage = Arc::new(MemoryVaultStorage::default());
        let creds = Arc::new(IosCredentialStore::with_storage(storage, None).unwrap());
        let cfg = InitConfig {
            data_dir: root.join("data").to_string_lossy().into_owned(),
            cache_dir: root.join("cache").to_string_lossy().into_owned(),
            locale: "zh-CN".into(),
            app_version: "2.0.3-test".into(),
            developer_mode: false,
            sync_origin: Some("https://127.0.0.1:1".into()),
        };
        let callbacks = NativeCallbacks {
            event: None,
            audio: None,
            context: 0,
        };
        let host = CoreHost::create_with_credentials(cfg, callbacks, creds).unwrap();

        // 1. encode_sync_status serializes nextStep & mobile whitelist fields accurately.
        let sample = EncryptedSyncStatus {
            sequence: "1".into(),
            enabled: false,
            auth_state: AuthState::SignedIn,
            key_state: KeyState::Locked,
            sync_state: SyncState::Disabled,
            account: None,
            vault_id: Some("vault-123".into()),
            key_id: Some("key-456".into()),
            local_generation: "0".into(),
            last_synced_local_generation: None,
            remote_revision: Some("7".into()),
            last_successful_sync_at: None,
            pending_operation_id: None,
            last_error: None,
            recovery_required: false,
            has_cloud_snapshot: Some(true),
            task_id: None,
            service_origin: "https://127.0.0.1:1".into(),
            consent_version: Some(openless_core::cloud_sync_e2ee::CONSENT_VERSION.into()),
            backup_retention_days: Some(30),
            key_remembered: false,
        };

        let encoded_unlock = host
            .inner
            .account_sync
            .encode_sync_status(sample.clone(), Some(EnableStep::Unlock))
            .unwrap();
        assert_eq!(encoded_unlock["mobileWhitelistEnabled"], true);
        assert_eq!(encoded_unlock["whitelistedDocuments"].as_array().unwrap().len(), 8);
        assert_eq!(encoded_unlock["hasCloudSnapshot"], true);
        assert_eq!(encoded_unlock["vaultId"], "vault-123");
        assert_eq!(encoded_unlock["nextStep"], "unlock");

        let encoded_restore = host
            .inner
            .account_sync
            .encode_sync_status(sample.clone(), Some(EnableStep::RestoreReview))
            .unwrap();
        assert_eq!(encoded_restore["nextStep"], "restore_review");

        let encoded_none = host
            .inner
            .account_sync
            .encode_sync_status(sample, None)
            .unwrap();
        assert!(encoded_none.get("nextStep").is_none());

        // 2. Without credentials, getSyncStatus(refresh: true) skips probing and succeeds locally.
        let no_cred = host
            .runtime
            .block_on(
                host.inner
                    .dispatch("getSyncStatus", json!({ "refresh": true })),
            )
            .unwrap();
        assert_eq!(no_cred["syncState"], "disabled");
        assert_eq!(no_cred["mobileWhitelistEnabled"], true);
        assert!(no_cred.get("nextStep").is_none());

        // 3. With a credential present against an unreachable server, getSyncStatus probes
        //    and gracefully falls back instead of failing the command.
        let token_key = CredentialKey::new(
            CredentialNamespace::Application,
            None,
            CLOUD_SYNC_CUSTOM_TOKEN_ACCOUNT,
        )
        .unwrap();
        host.runtime
            .block_on(
                host.inner
                    .credentials
                    .write(token_key, SecretValue::new("offline-test-token")),
            )
            .unwrap();

        let offline_probe = host
            .runtime
            .block_on(
                host.inner
                    .dispatch("getSyncStatus", json!({ "refresh": true })),
            )
            .unwrap();
        assert_eq!(offline_probe["mobileWhitelistEnabled"], true);
        assert!(offline_probe["whitelistedDocuments"].is_array());

        host.shutdown();
        let _ = std::fs::remove_dir_all(root);
    }

    #[test]
    fn ios_sync_restore_binds_runtime_effects_and_preserves_channel_order_losslessly() {
        use openless_core::credentials::{
            ChannelKind, CredentialKey, CredentialNamespace, CredentialStore, ProviderSlot,
            SecretValue, SyncChannel, SyncCredentialRecord, SyncCredentials, SyncNamespace,
        };
        use openless_core::local_migration_bundle::{
            BundleExportOptions, BundleMode, BundlePassword, CredentialPolicy, RestoreMode,
        };

        let src_root = temp_dir("sync-restore-src");
        let dst_root = temp_dir("sync-restore-dst");

        let src_storage = Arc::new(MemoryVaultStorage::default());
        let src_host = make_test_host(&src_root, Arc::clone(&src_storage));

        // Seed realistic desktop-style channels with non-contiguous orders, a disabled
        // channel with lower order, an Omni channel, and an empty-string account value.
        src_host.runtime.block_on(async {
            let _ = src_host
                .inner
                .dispatch(
                    "saveVocabulary",
                    json!({ "phrase": "OpenLessCloud", "note": "sync" }),
                )
                .await
                .unwrap();

            let mut seeded = src_host
                .inner
                .credentials
                .export_sync_credentials_readonly()
                .await
                .unwrap();
            // Deactivate local ASR since cloud ASR will be active in this snapshot.
            for ch in &mut seeded.channels {
                if ch.namespace == SyncNamespace::Asr {
                    ch.active = false;
                }
            }
            seeded.channels.push(SyncChannel {
                id: "volc-main".into(),
                namespace: SyncNamespace::Asr,
                provider_type: "volcengine".into(),
                name: "Volcengine Main".into(),
                enabled: true,
                order: 5,
                active: true,
                configuration: BTreeMap::new(),
            });
            seeded.credentials.push(SyncCredentialRecord {
                channel_id: "volc-main".into(),
                namespace: SyncNamespace::Asr,
                accounts: BTreeMap::from([
                    ("volcengine.app_key".into(), "app-123".into()),
                    ("volcengine.access_key".into(), "acc-456".into()),
                    ("asr.vocabulary_id".into(), "".into()),
                ]),
            });
            seeded.channels.push(SyncChannel {
                id: "asr-disabled".into(),
                namespace: SyncNamespace::Asr,
                provider_type: "openai".into(),
                name: "Disabled ASR".into(),
                enabled: false,
                order: 1,
                active: false,
                configuration: BTreeMap::new(),
            });
            seeded.credentials.push(SyncCredentialRecord {
                channel_id: "asr-disabled".into(),
                namespace: SyncNamespace::Asr,
                accounts: BTreeMap::new(),
            });
            seeded.channels.push(SyncChannel {
                id: "llm-main".into(),
                namespace: SyncNamespace::Llm,
                provider_type: "openai".into(),
                name: "OpenAI Fast".into(),
                enabled: true,
                order: 3,
                active: true,
                configuration: BTreeMap::from([("ark.model_id".into(), "gpt-4o-mini".into())]),
            });
            seeded.credentials.push(SyncCredentialRecord {
                channel_id: "llm-main".into(),
                namespace: SyncNamespace::Llm,
                accounts: BTreeMap::from([
                    ("ark.api_key".into(), "sk-test-123456".into()),
                    ("ark.model_id".into(), "gpt-4o-mini".into()),
                ]),
            });

            let gate = openless_core::cloud_sync_e2ee_store::gate::open_for_data_dir(
                src_host.inner.backend.data_dir(),
            )
            .unwrap();
            let permit = gate.try_exclusive().unwrap();
            src_host
                .inner
                .credentials
                .replace_sync_credentials(seeded, &permit)
                .await
                .unwrap();
            drop(permit);
        });

        // Export a real local migration bundle and import it into a fresh iOS CoreHost.
        // This exercises the exact same CoreSyncStore::restore_scope -> runtime_effects() ->
        // apply_sync_restore -> replace_and_verify pipeline used by E2EE cloud sync.
        let password = BundlePassword::new("SyncTestPass!2026").unwrap();
        let artifact =
            src_host
                .runtime
                .block_on(src_host.inner.backend.export_local_migration_bundle(
                    BundleExportOptions {
                        mode: BundleMode::PersonalMigration,
                        credential_policy: CredentialPolicy::PasswordEncrypted,
                        password: Some(password.clone()),
                        app_version: "2.0.3-test".into(),
                        portable_android_preferences: None,
                    }),
            )
            .unwrap();

        let dst_storage = Arc::new(MemoryVaultStorage::default());
        let dst_host = make_test_host(&dst_root, Arc::clone(&dst_storage));
        let preview = dst_host
            .runtime
            .block_on(dst_host.inner.backend.preview_local_migration_bundle(
                &artifact.bytes,
                Some(password.clone()),
                RestoreMode::Replace,
            ))
            .expect("preview_local_migration_bundle failed");
        let choices: Vec<openless_core::cloud_sync_e2ee_documents::ConflictChoice> = preview
            .conflicts
            .iter()
            .map(|c| openless_core::cloud_sync_e2ee_documents::ConflictChoice {
                conflict_id: c.conflict_id.clone(),
                side: openless_core::cloud_sync_e2ee_documents::ConflictSide::Remote,
            })
            .collect();
        dst_host
            .runtime
            .block_on(dst_host.inner.backend.import_local_migration_bundle(
                &artifact.bytes,
                Some(password),
                RestoreMode::Replace,
                &choices,
                Some(preview.observed_generation),
                preview.observed_android_revision,
            ))
            .unwrap();

        // Verify synced data, exact channel orders, and secret credentials survived restore_scope.
        let vocab = dst_host
            .runtime
            .block_on(dst_host.inner.dispatch("listVocabulary", json!({})))
            .unwrap();
        assert!(vocab["items"]
            .as_array()
            .unwrap()
            .iter()
            .any(|item| item["phrase"] == "OpenLessCloud"));

        let exported: SyncCredentials = dst_host
            .runtime
            .block_on(
                dst_host
                    .inner
                    .credentials
                    .export_sync_credentials_readonly(),
            )
            .unwrap();
        let volc = exported
            .channels
            .iter()
            .find(|c| c.id == "volc-main")
            .expect("volc-main restored");
        assert_eq!(volc.order, 5);
        assert!(volc.active);
        let disabled = exported
            .channels
            .iter()
            .find(|c| c.id == "asr-disabled")
            .expect("asr-disabled restored");
        assert_eq!(disabled.order, 1);
        assert!(!disabled.enabled);
        let llm = exported
            .channels
            .iter()
            .find(|c| c.id == "llm-main")
            .expect("llm-main restored");
        assert_eq!(llm.order, 3);
        assert!(llm.active);
        // iOS local ASR channels must NEVER be exported to cross-device E2EE cloud sync,
        // while remaining intact in the restored device's local channel list.
        assert!(!exported
            .channels
            .iter()
            .any(|c| c.id == IOS_SENSEVOICE_CHANNEL_ID || c.id == APPLE_SPEECH_CHANNEL_ID));
        let local_asr = dst_host
            .runtime
            .block_on(dst_host.inner.credentials.list_channels(ChannelKind::Asr))
            .unwrap();
        assert!(local_asr.iter().any(|c| c.id == IOS_SENSEVOICE_CHANNEL_ID));
        assert!(local_asr.iter().any(|c| c.id == APPLE_SPEECH_CHANNEL_ID));
        let api_key = dst_host
            .runtime
            .block_on(
                dst_host.inner.credentials.read(
                    CredentialKey::new(
                        CredentialNamespace::Llm,
                        Some("llm-main".into()),
                        "ark.api_key",
                    )
                    .unwrap(),
                ),
            )
            .unwrap()
            .expect("restored API key");
        assert_eq!(api_key.expose_secret(), "sk-test-123456");

        // Also confirm regular list_channels and active_provider still work seamlessly.
        let asr_channels = dst_host
            .runtime
            .block_on(dst_host.inner.credentials.list_channels(ChannelKind::Asr))
            .unwrap();
        assert!(asr_channels.iter().any(|c| c.id == "volc-main"));
        let active_asr = dst_host
            .runtime
            .block_on(
                dst_host
                    .inner
                    .credentials
                    .active_provider(ProviderSlot::Asr),
            )
            .unwrap();
        assert_eq!(active_asr, "volc-main");

        let _ = SecretValue::new("ok");
        src_host.shutdown();
        dst_host.shutdown();
        let _ = std::fs::remove_dir_all(src_root);
        let _ = std::fs::remove_dir_all(dst_root);
    }

    #[test]
    fn emit_response_propagates_structured_sync_reason_code() {
        static CAPTURED: OnceLock<Mutex<Vec<Value>>> = OnceLock::new();
        extern "C" fn capture(_ctx: u64, ptr: *const u8, len: usize) {
            let bytes = unsafe { std::slice::from_raw_parts(ptr, len) };
            if let Ok(val) = serde_json::from_slice::<Value>(bytes) {
                CAPTURED
                    .get_or_init(|| Mutex::new(Vec::new()))
                    .lock()
                    .unwrap()
                    .push(val);
            }
        }
        let broker = NativeBroker::new(NativeCallbacks {
            event: Some(capture),
            audio: None,
            context: 1,
        });
        let mut err = BackendError::new(
            BackendErrorCode::InvalidState,
            "invalid_password_or_ciphertext",
        );
        err.details = Some(json!({ "reason": "invalid_password_or_ciphertext" }));
        broker.emit_response("req-sync-1", Err(err));

        let events = CAPTURED.get().unwrap().lock().unwrap();
        let last = events.last().unwrap();
        assert_eq!(last["id"], "req-sync-1");
        assert_eq!(last["ok"], false);
        assert_eq!(last["code"], "invalid_password_or_ciphertext");
        assert_eq!(last["errorCode"], "invalid_state");
    }

    #[test]
    fn recovers_from_missing_device_id_with_orphan_protected_ciphertext() {
        let root = std::env::temp_dir().join(format!("ol-ios-corrupt-sync-{}", uuid::Uuid::new_v4()));
        let data_dir = root.join("data");
        let cache_dir = root.join("cache");
        // Reproduce exact real-device broken sync directory: protected/*.enc + generation.json
        // exist without `device-id`, which previously made `ol_ios_create` fail with
        // `recovery_required` and brick the entire app with "共享核心尚未就绪".
        let protected_dir = data_dir.join("encrypted-sync").join("protected");
        std::fs::create_dir_all(&protected_dir).unwrap();
        std::fs::write(protected_dir.join("9d31f22d.enc"), b"orphan-ciphertext").unwrap();
        std::fs::write(
            data_dir.join("encrypted-sync").join("generation.json"),
            br#"{"schemaVersion":1,"generation":"35","incompleteMutations":[],"pendingRestore":null,"completedRestores":{}}"#,
        )
        .unwrap();

        let host = CoreHost::create_with_credentials(
            InitConfig {
                data_dir: data_dir.to_string_lossy().into(),
                cache_dir: cache_dir.to_string_lossy().into(),
                locale: "zh-CN".into(),
                app_version: "0.1.0".into(),
                developer_mode: true,
                sync_origin: None,
            },
            NativeCallbacks {
                event: None,
                audio: None,
                context: 0,
            },
            Arc::new(IosCredentialStore::in_memory().unwrap()),
        )
        .expect("CoreHost must self-heal orphan encrypted-sync without device-id");

        // Builtin official styles and vocabulary must load normally after self-heal.
        let styles = host
            .runtime
            .block_on(host.inner.dispatch("listStylePacks", json!({})))
            .expect("listStylePacks must succeed");
        let packs = styles["items"].as_array().expect("items array");
        assert!(packs.len() >= 4, "expected official builtin styles, got {}", packs.len());

        let vocab = host
            .runtime
            .block_on(host.inner.dispatch("listVocabulary", json!({})))
            .expect("listVocabulary must succeed");
        assert!(vocab["items"].is_array());

        let device_id = std::fs::read_to_string(data_dir.join("encrypted-sync").join("device-id"))
            .expect("device-id recreated");
        assert!(uuid::Uuid::parse_str(device_id.trim()).is_ok());

        host.shutdown();
        let _ = std::fs::remove_dir_all(root);
    }

    #[test]
    fn reset_local_sync_state_preserves_device_id_across_restarts() {
        let root = std::env::temp_dir().join(format!("ol-ios-reset-sync-{}", uuid::Uuid::new_v4()));
        let data_dir = root.join("data");
        let cache_dir = root.join("cache");
        let make_host = || {
            CoreHost::create_with_credentials(
                InitConfig {
                    data_dir: data_dir.to_string_lossy().into(),
                    cache_dir: cache_dir.to_string_lossy().into(),
                    locale: "zh-CN".into(),
                    app_version: "0.1.0".into(),
                    developer_mode: true,
                    sync_origin: None,
                },
                NativeCallbacks {
                    event: None,
                    audio: None,
                    context: 0,
                },
                Arc::new(IosCredentialStore::in_memory().unwrap()),
            )
            .expect("CoreHost boot")
        };

        let host = make_host();
        let original_device_id =
            std::fs::read_to_string(data_dir.join("encrypted-sync").join("device-id")).unwrap();
        let protected_dir = data_dir.join("encrypted-sync").join("protected");
        std::fs::create_dir_all(&protected_dir).unwrap();
        std::fs::write(protected_dir.join("sample.enc"), b"ciphertext").unwrap();

        let reset = host
            .runtime
            .block_on(host.inner.dispatch("resetLocalSyncState", json!({})))
            .expect("resetLocalSyncState must succeed");
        assert_eq!(reset["reset"], true);
        assert!(!protected_dir.exists(), "protected cache should be cleared");
        let preserved_device_id =
            std::fs::read_to_string(data_dir.join("encrypted-sync").join("device-id")).unwrap();
        assert_eq!(preserved_device_id, original_device_id);

        // Even if the live session writes new ciphertext after reset, restarting CoreHost succeeds.
        std::fs::create_dir_all(&protected_dir).unwrap();
        std::fs::write(protected_dir.join("post-reset.enc"), b"ciphertext").unwrap();
        host.shutdown();

        let restarted = make_host();
        let styles = restarted
            .runtime
            .block_on(restarted.inner.dispatch("listStylePacks", json!({})))
            .expect("listStylePacks after restart");
        assert!(styles["items"].as_array().is_some_and(|p| p.len() >= 4));
        restarted.shutdown();
        let _ = std::fs::remove_dir_all(root);
    }

    #[test]
    fn end_to_end_translation_style_switch_custom_prompt_and_omni_send_exact_http_requests() {
        use std::io::{Read, Write};
        use std::net::TcpListener;

        // Spin up a real local HTTP server that captures every JSON request body sent by
        // `openless-core` to the configured LLM / Omni endpoint and returns OpenAI-compatible
        // chat completions (both SSE streaming and non-streaming JSON).
        let listener = TcpListener::bind("127.0.0.1:0").expect("bind mock LLM server");
        let addr = listener.local_addr().unwrap();
        let captured_requests: Arc<Mutex<Vec<Value>>> = Arc::new(Mutex::new(Vec::new()));
        let captured_clone = Arc::clone(&captured_requests);
        let server_stop = Arc::new(std::sync::atomic::AtomicBool::new(false));
        let stop_clone = Arc::clone(&server_stop);
        listener.set_nonblocking(true).unwrap();

        let server_thread = std::thread::spawn(move || {
            let mut counter = 0usize;
            while !stop_clone.load(Ordering::Acquire) {
                match listener.accept() {
                    Ok((mut stream, _)) => {
                        let _ = stream.set_nonblocking(false);
                        let _ = stream.set_read_timeout(Some(std::time::Duration::from_secs(5)));
                        let mut buf = Vec::new();
                        let mut tmp = [0u8; 4096];
                        let mut content_length: Option<usize> = None;
                        let mut header_end: Option<usize> = None;
                        loop {
                            match stream.read(&mut tmp) {
                                Ok(0) => break,
                                Ok(n) => {
                                    buf.extend_from_slice(&tmp[..n]);
                                    if header_end.is_none() {
                                        if let Some(pos) =
                                            buf.windows(4).position(|w| w == b"\r\n\r\n")
                                        {
                                            header_end = Some(pos + 4);
                                            let headers =
                                                String::from_utf8_lossy(&buf[..pos]).to_lowercase();
                                            for line in headers.lines() {
                                                if let Some(rest) = line.strip_prefix("content-length:")
                                                {
                                                    content_length = rest.trim().parse().ok();
                                                }
                                            }
                                        }
                                    }
                                    if let (Some(h_end), Some(cl)) = (header_end, content_length) {
                                        if buf.len() >= h_end + cl {
                                            break;
                                        }
                                    }
                                }
                                Err(_) => break,
                            }
                        }
                        let body_bytes = header_end
                            .map(|h| &buf[h..])
                            .unwrap_or(&[]);
                        let req_json: Value = serde_json::from_slice(body_bytes).unwrap_or(json!({}));
                        let is_stream = req_json["stream"].as_bool().unwrap_or(false);
                        let system_text = req_json["messages"]
                            .as_array()
                            .and_then(|arr| arr.first())
                            .and_then(|m| m["content"].as_str())
                            .unwrap_or("")
                            .to_owned();
                        captured_clone.lock().unwrap().push(req_json);
                        counter += 1;

                        let reply_content = if system_text.contains("[[OPENLESS_TRANSLATION]]") {
                            if system_text.contains("「English」") {
                                "[[OPENLESS_POLISHED_SOURCE]]\n今天天气很好，我们去开会吧。\n[[OPENLESS_TRANSLATION]]\nTranslated to English output.".to_owned()
                            } else if system_text.contains("「简体中文」") {
                                "[[OPENLESS_POLISHED_SOURCE]]\nThe weather is great today.\n[[OPENLESS_TRANSLATION]]\n已翻译为简体中文。".to_owned()
                            } else {
                                "[[OPENLESS_POLISHED_SOURCE]]\nsource\n[[OPENLESS_TRANSLATION]]\nTRANSLATED_OTHER".to_owned()
                            }
                        } else if system_text.contains("CUSTOM_PROMPT_ALPHA_999") {
                            "ALPHA_STYLED_OUTPUT".to_owned()
                        } else if system_text.contains("CUSTOM_PROMPT_BETA_777") {
                            "BETA_STYLED_OUTPUT".to_owned()
                        } else if system_text.contains("English") || system_text.contains("英文翻译") {
                            "Translated to English output.".to_owned()
                        } else {
                            format!("MOCK_REPLY_{counter}")
                        };

                        if is_stream {
                            let chunk = json!({
                                "id": format!("chatcmpl-{counter}"),
                                "object": "chat.completion.chunk",
                                "choices": [{
                                    "index": 0,
                                    "delta": { "content": reply_content },
                                    "finish_reason": "stop"
                                }]
                            });
                            let sse = format!(
                                "data: {}\n\ndata: [DONE]\n\n",
                                serde_json::to_string(&chunk).unwrap()
                            );
                            let resp = format!(
                                "HTTP/1.1 200 OK\r\nContent-Type: text/event-stream\r\nContent-Length: {}\r\nConnection: close\r\n\r\n{}",
                                sse.len(),
                                sse
                            );
                            let _ = stream.write_all(resp.as_bytes());
                        } else {
                            let payload = serde_json::to_string(&json!({
                                "id": format!("chatcmpl-{counter}"),
                                "object": "chat.completion",
                                "choices": [{
                                    "index": 0,
                                    "message": { "role": "assistant", "content": reply_content },
                                    "finish_reason": "stop"
                                }]
                            }))
                            .unwrap();
                            let resp = format!(
                                "HTTP/1.1 200 OK\r\nContent-Type: application/json\r\nContent-Length: {}\r\nConnection: close\r\n\r\n{}",
                                payload.len(),
                                payload
                            );
                            let _ = stream.write_all(resp.as_bytes());
                        }
                        let _ = stream.flush();
                    }
                    Err(ref e) if e.kind() == std::io::ErrorKind::WouldBlock => {
                        std::thread::sleep(std::time::Duration::from_millis(5));
                    }
                    Err(_) => break,
                }
            }
        });

        let root = std::env::temp_dir().join(format!("ol-ios-e2e-http-{}", uuid::Uuid::new_v4()));
        let data_dir = root.join("data");
        let cache_dir = root.join("cache");
        let credentials = Arc::new(IosCredentialStore::in_memory().unwrap());

        static LIVE_BROKER: OnceLock<Mutex<Option<Arc<NativeBroker>>>> = OnceLock::new();
        let slot = LIVE_BROKER.get_or_init(|| Mutex::new(None));
        *slot.lock().unwrap() = None;

        extern "C" fn auto_reply_event(_ctx: u64, ptr: *const u8, len: usize) {
            let bytes = unsafe { std::slice::from_raw_parts(ptr, len) };
            let Ok(msg) = serde_json::from_slice::<Value>(bytes) else {
                return;
            };
            if msg["kind"] != "event" {
                return;
            }
            let event = msg["event"].as_str().unwrap_or("");
            let req_id = msg["payload"]["requestId"].as_str().unwrap_or("");
            if req_id.is_empty() {
                return;
            }
            let broker_opt = LIVE_BROKER.get().and_then(|m| m.lock().unwrap().clone());
            let Some(broker) = broker_opt else { return };
            if event == "nativeTranscribeStart" {
                let reply = serde_json::to_vec(&json!({
                    "requestId": req_id,
                    "ok": true,
                    "value": { "started": true }
                }))
                .unwrap();
                let _ = broker.handle_reply(&reply);
            } else if event == "nativeTranscribeFinish" {
                let reply = serde_json::to_vec(&json!({
                    "requestId": req_id,
                    "ok": true,
                    "text": "今天天气很好，我们去开会吧"
                }))
                .unwrap();
                let _ = broker.handle_reply(&reply);
            }
        }

        let host = CoreHost::create_with_credentials(
            InitConfig {
                data_dir: data_dir.to_string_lossy().into(),
                cache_dir: cache_dir.to_string_lossy().into(),
                locale: "zh-CN".into(),
                app_version: "1.0.0".into(),
                developer_mode: true,
                sync_origin: None,
            },
            NativeCallbacks {
                event: Some(auto_reply_event),
                audio: None,
                context: 1,
            },
            Arc::clone(&credentials),
        )
        .expect("CoreHost boot");
        *slot.lock().unwrap() = Some(Arc::clone(&host.inner.broker));

        // 0. Before configuring LLM, verify Traditional mode reports canPolish=false, canTranslate=false
        //    EVEN IF an Omni channel is configured (no cross-pipeline false positive).
        let mock_base = format!("http://{addr}/v1");
        host.runtime
            .block_on(host.inner.dispatch(
                "upsertChannel",
                json!({
                    "kind": "omni",
                    "id": "dashscope-omni",
                    "providerType": "dashscope-omni",
                    "name": "Mock Omni",
                    "activate": true,
                    "credentials": {
                        "omni.endpoint": mock_base,
                        "omni.model": "qwen-omni-mock",
                        "omni.api_key": "sk-mock-omni"
                    }
                }),
            ))
            .expect("upsert omni");
        let providers_before_llm = host
            .runtime
            .block_on(host.inner.dispatch("listProviders", json!({})))
            .expect("listProviders");
        assert_eq!(providers_before_llm["pipelineMode"], "traditional");
        assert_eq!(
            providers_before_llm["canPolish"], false,
            "Traditional mode must NOT advertise canPolish when only Omni is configured"
        );
        assert_eq!(
            providers_before_llm["canTranslate"], false,
            "Traditional mode must NOT advertise canTranslate when only Omni is configured"
        );

        // 1. Configure a real custom OpenAI-compatible LLM pointing to our local mock server.
        host.runtime
            .block_on(host.inner.dispatch(
                "upsertChannel",
                json!({
                    "kind": "llm",
                    "providerType": "custom",
                    "name": "Mock LLM",
                    "activate": true,
                    "credentials": {
                        "ark.endpoint": mock_base,
                        "ark.model_id": "mock-llm-1",
                        "ark.api_key": "sk-mock-llm"
                    }
                }),
            ))
            .expect("upsert llm");

        let providers_after_llm = host
            .runtime
            .block_on(host.inner.dispatch("listProviders", json!({})))
            .expect("listProviders after llm");
        assert_eq!(providers_after_llm["canPolish"], true);
        assert_eq!(providers_after_llm["canTranslate"], true);

        // 2. Verify custom prompt creation, activation, actual HTTP injection, and live prompt update!
        let saved_alpha = host
            .runtime
            .block_on(host.inner.dispatch(
                "saveStylePack",
                json!({
                    "name": "测试自定义风格",
                    "baseMode": "light",
                    "prompt": "请严格遵循自定义规则 CUSTOM_PROMPT_ALPHA_999 润色文本。",
                    "activate": true
                }),
            ))
            .expect("create custom style pack");
        let custom_id = saved_alpha["stylePack"]["id"]
            .as_str()
            .expect("custom id")
            .to_owned();
        assert_eq!(saved_alpha["activeStylePackId"], custom_id);

        let staged_pcm = root.join("sample.pcm");
        std::fs::write(&staged_pcm, vec![0x12u8; 16_000]).unwrap();

        let alpha_outcome = host
            .runtime
            .block_on(host.inner.dispatch(
                "processStagedAudio",
                json!({
                    "session": uuid::Uuid::new_v4().to_string(),
                    "audioPath": staged_pcm.to_string_lossy(),
                    "mode": "dictation",
                    "stylePackId": custom_id
                }),
            ))
            .expect("staged dictation with custom prompt ALPHA");
        assert_eq!(alpha_outcome["finalText"], "ALPHA_STYLED_OUTPUT");
        {
            let reqs = captured_requests.lock().unwrap();
            let last_sys = reqs.last().unwrap()["messages"][0]["content"]
                .as_str()
                .unwrap();
            assert!(
                last_sys.contains("CUSTOM_PROMPT_ALPHA_999"),
                "LLM HTTP system prompt must contain CUSTOM_PROMPT_ALPHA_999, got: {last_sys}"
            );
        }

        // Update prompt to BETA and update baseMode to formal, confirm StylePackStore::update persists both!
        let saved_beta = host
            .runtime
            .block_on(host.inner.dispatch(
                "saveStylePack",
                json!({
                    "id": custom_id,
                    "name": "测试自定义风格",
                    "baseMode": "formal",
                    "enabled": true,
                    "prompt": "请严格遵循更新后的规则 CUSTOM_PROMPT_BETA_777 润色文本。"
                }),
            ))
            .expect("update custom style pack");
        assert_eq!(saved_beta["stylePack"]["baseMode"], "formal");

        let beta_outcome = host
            .runtime
            .block_on(host.inner.dispatch(
                "processStagedAudio",
                json!({
                    "session": uuid::Uuid::new_v4().to_string(),
                    "audioPath": staged_pcm.to_string_lossy(),
                    "mode": "dictation",
                    "stylePackId": custom_id
                }),
            ))
            .expect("staged dictation with custom prompt BETA");
        assert_eq!(beta_outcome["finalText"], "BETA_STYLED_OUTPUT");
        {
            let reqs = captured_requests.lock().unwrap();
            let last_sys = reqs.last().unwrap()["messages"][0]["content"]
                .as_str()
                .unwrap();
            assert!(
                last_sys.contains("CUSTOM_PROMPT_BETA_777")
                    && !last_sys.contains("CUSTOM_PROMPT_ALPHA_999"),
                "Updated prompt must replace old prompt in real HTTP request, got: {last_sys}"
            );
        }

        // Both targets are effective when the user works in multiple languages.
        host.runtime
            .block_on(host.inner.dispatch(
                "updatePreferences",
                json!({"workingLanguages": ["简体中文", "English"]}),
            ))
            .unwrap();
        let en_outcome = host
            .runtime
            .block_on(host.inner.dispatch(
                "processStagedAudio",
                json!({
                    "session": uuid::Uuid::new_v4().to_string(),
                    "audioPath": staged_pcm.to_string_lossy(),
                    "mode": "translation",
                    "targetLanguage": "English"
                }),
            ))
            .expect("staged translation to English");
        assert_eq!(en_outcome["finalText"], "Translated to English output.");
        {
            let reqs = captured_requests.lock().unwrap();
            let last_sys = reqs.last().unwrap()["messages"][0]["content"]
                .as_str()
                .unwrap();
            assert!(
                last_sys.contains("English"),
                "Translation HTTP request must include target language English, got: {last_sys}"
            );
        }

        let zh_outcome = host
            .runtime
            .block_on(host.inner.dispatch(
                "processStagedAudio",
                json!({
                    "session": uuid::Uuid::new_v4().to_string(),
                    "audioPath": staged_pcm.to_string_lossy(),
                    "mode": "translation",
                    "targetLanguage": "简体中文"
                }),
            ))
            .expect("staged translation to Simplified Chinese");
        assert_eq!(zh_outcome["finalText"], "已翻译为简体中文。");

        // 4. Verify Multimodal / Omni `polishText` translation actually compiles translation prompt!
        host.runtime
            .block_on(
                host.inner
                    .dispatch("setPipelineMode", json!({ "mode": "multimodal" })),
            )
            .expect("switch to multimodal");
        let omni_tr = host
            .runtime
            .block_on(host.inner.dispatch(
                "polishText",
                json!({
                    "text": "你好世界",
                    "mode": "translation",
                    "targetLanguage": "English",
                    "recordHistory": false
                }),
            ))
            .expect("omni polishText translation");
        assert_eq!(omni_tr["finalText"], "Translated to English output.");
        {
            let reqs = captured_requests.lock().unwrap();
            let last_sys = reqs.last().unwrap()["messages"][0]["content"]
                .as_str()
                .unwrap();
            assert!(
                last_sys.contains("English"),
                "Omni polishText translation MUST compile translation target English into system prompt, got: {last_sys}"
            );
        }

        // 5. Verify iOS-local ASR engines are NEVER exported to E2EE cloud sync credentials!
        let exported = credentials.export_sync_credentials_inner();
        assert!(
            !exported.channels.iter().any(|c| {
                c.id == IOS_SENSEVOICE_CHANNEL_ID
                    || c.id == crate::credentials::APPLE_SPEECH_CHANNEL_ID
            }),
            "iOS-local ASR channels must never be exported to cross-device E2EE sync"
        );

        // 6. Verify listTranslationTargets returns full canonical catalog!
        let targets = host
            .runtime
            .block_on(host.inner.dispatch("listTranslationTargets", json!({})))
            .expect("listTranslationTargets");
        assert!(
            targets["catalog"].as_array().is_some_and(|c| c.len() >= 20),
            "listTranslationTargets must expose canonical catalog from language-catalog.json"
        );

        *slot.lock().unwrap() = None;
        server_stop.store(true, Ordering::Release);
        let _ = server_thread.join();
        host.shutdown();
        let _ = std::fs::remove_dir_all(root);
    }

    #[test]
    #[ignore]
    fn bench_ios_voice_pipeline_latency() {
        use std::io::Write;
        use std::sync::atomic::AtomicBool;
        use std::time::Instant;

        let root = std::env::temp_dir().join(format!("ol-ios-bench-{}", uuid::Uuid::new_v4()));
        let data_dir = root.join("data");
        let cache_dir = root.join("cache");
        let recordings_dir = data_dir.join("recordings");
        std::fs::create_dir_all(&recordings_dir).unwrap();
        // Seed 50 historical WAV files to simulate real user device state
        let dummy_wav = openless_core::audio::encode_dictation_wav(&vec![0u8; 3200]).unwrap();
        for _ in 0..50 {
            let p = recordings_dir.join(format!("{}.wav", uuid::Uuid::new_v4()));
            std::fs::write(p, &dummy_wav).unwrap();
        }

        let credentials = Arc::new(IosCredentialStore::in_memory().unwrap());

        static BENCH_BROKER: OnceLock<Mutex<Option<Arc<NativeBroker>>>> = OnceLock::new();
        static TRANSCRIBE_START_DELAY_MS: AtomicU64 = AtomicU64::new(0);
        static OBSERVED_SESSION_MATCH: AtomicBool = AtomicBool::new(false);
        static EXPECTED_CLIENT_SESSION: OnceLock<Mutex<String>> = OnceLock::new();

        let slot = BENCH_BROKER.get_or_init(|| Mutex::new(None));
        *slot.lock().unwrap() = None;

        extern "C" fn bench_event(_ctx: u64, ptr: *const u8, len: usize) {
            let bytes = unsafe { std::slice::from_raw_parts(ptr, len) };
            let Ok(msg) = serde_json::from_slice::<Value>(bytes) else {
                return;
            };
            if msg["kind"] != "event" {
                return;
            }
            let event = msg["event"].as_str().unwrap_or("");
            let req_id = msg["payload"]["requestId"].as_str().unwrap_or("").to_owned();
            if req_id.is_empty() {
                return;
            }
            let broker_opt = BENCH_BROKER.get().and_then(|m| m.lock().unwrap().clone());
            let Some(broker) = broker_opt else { return };
            match event {
                "nativeCaptureStart" | "nativeCaptureStop" => {
                    let reply = serde_json::to_vec(&json!({
                        "requestId": req_id,
                        "ok": true,
                        "value": {}
                    }))
                    .unwrap();
                    broker.handle_reply(&reply);
                }
                "nativeTranscribeStart" => {
                    if let Some(sess) = msg["payload"]["session"].as_str() {
                        if let Some(expected) = EXPECTED_CLIENT_SESSION.get() {
                            if expected.lock().unwrap().as_str() == sess {
                                OBSERVED_SESSION_MATCH.store(true, Ordering::Release);
                            }
                        }
                    }
                    let delay = TRANSCRIBE_START_DELAY_MS.load(Ordering::Acquire);
                    if delay > 0 {
                        std::thread::spawn(move || {
                            std::thread::sleep(std::time::Duration::from_millis(delay));
                            let reply = serde_json::to_vec(&json!({
                                "requestId": req_id,
                                "ok": true,
                                "value": {}
                            }))
                            .unwrap();
                            broker.handle_reply(&reply);
                        });
                    } else {
                        let reply = serde_json::to_vec(&json!({
                            "requestId": req_id,
                            "ok": true,
                            "value": {}
                        }))
                        .unwrap();
                        broker.handle_reply(&reply);
                    }
                }
                "nativeTranscribeFinish" => {
                    let reply = serde_json::to_vec(&json!({
                        "requestId": req_id,
                        "ok": true,
                        "value": { "text": "今天天气很好，测试语音性能基准。" }
                    }))
                    .unwrap();
                    broker.handle_reply(&reply);
                }
                _ => {}
            }
        }

        let host = CoreHost::create_with_credentials(
            InitConfig {
                data_dir: data_dir.to_string_lossy().into_owned(),
                cache_dir: cache_dir.to_string_lossy().into_owned(),
                locale: "zh-Hans".into(),
                app_version: "1.0.0".into(),
                developer_mode: true,
                sync_origin: None,
            },
            NativeCallbacks {
                event: Some(bench_event),
                audio: None,
                context: 1,
            },
            credentials,
        )
        .expect("create bench host");
        *slot.lock().unwrap() = Some(Arc::clone(&host.inner.broker));

        // Seed 150 history entries + 100 vocabulary entries
        for i in 0..100 {
            let _ = host.runtime.block_on(host.inner.dispatch(
                "addVocabulary",
                json!({ "phrase": format!("词条测试Term{i}") }),
            ));
        }
        let now_rfc3339 = chrono::Utc::now().to_rfc3339();
        for i in 0..150 {
            let entry = openless_core::types::DictationSession {
                id: uuid::Uuid::new_v4().to_string(),
                created_at: now_rfc3339.clone(),
                source: openless_core::types::HistorySource::Voice,
                raw_transcript: format!("历史记录原文第 {i} 条用于模拟真实用户数据库"),
                asr_transcript: None,
                final_text: format!("历史记录润色第 {i} 条用于模拟真实用户数据库"),
                mode: openless_core::types::PolishMode::Raw,
                style_pack_id: Some("builtin.raw".into()),
                translation_active: false,
                polish_source: None,
                app_bundle_id: None,
                app_name: None,
                insert_status: openless_core::types::HistoryInsertStatus::Inserted,
                error_code: None,
                duration_ms: Some(2500),
                dictionary_entry_count: None,
                has_audio_recording: Some(false),
                asr_provider: Some("ios-sensevoice".into()),
                asr_model: None,
                llm_provider: None,
                llm_model: None,
                pipeline_mode: Some("traditional".into()),
                asr_ms: Some(25),
                polish_ms: None,
                references: Vec::new(),
            };
            let _ = host.inner.backend.append_history(entry, 30, Some(200));
        }

        // Enable RNNoise DSP matching iOS default
        let _ = host.runtime.block_on(host.inner.dispatch(
            "updatePreferences",
            json!({
                "audioEnhancementEnabled": true,
                "audioDsp": {
                    "aecMode": "off",
                    "noiseReduction": "rnnoise",
                    "noiseStrength": 92,
                    "gainDb": 0,
                    "agcEnabled": true,
                    "agcTarget": 62,
                    "agcAttack": 40,
                    "agcDecay": 55,
                    "vadEnabled": false,
                    "vadThresholdDb": -50,
                    "dereverbLevel": 22,
                    "equalizerEnabled": true,
                    "equalizerPreampDb": 0,
                    "equalizerBandsDb": [-6, -3, 0, 1, 2, 3, 2, 1, 0, -2]
                }
            }),
        ));

        // 3 seconds of 16kHz Int16 mono PCM in 10ms chunks (300 chunks x 320 bytes)
        let chunk_10ms: Vec<u8> = (0..160)
            .flat_map(|i| (((i as f32 * 0.1).sin() * 8000.0) as i16).to_le_bytes())
            .collect();

        // Warm 1 iteration
        let warm_id = uuid::Uuid::new_v4().to_string();
        host.runtime
            .block_on(host.inner.dispatch(
                "startDictation",
                json!({ "session": warm_id, "stylePackId": "builtin.raw" }),
            ))
            .unwrap();
        for _ in 0..25 {
            host.inner.voice.feed_pcm(&warm_id, &chunk_10ms).unwrap();
        }
        host.runtime
            .block_on(
                host.inner
                    .dispatch("finishDictation", json!({ "session": warm_id })),
            )
            .unwrap();

        // Measure 5 iterations with 150ms simulated ASR startup (e.g. SpeechAnalyzer / Cloud WS)
        TRANSCRIBE_START_DELAY_MS.store(150, Ordering::Release);
        let mut start_ms = Vec::new();
        let mut feed_rnnoise_ms = Vec::new();
        let mut finish_ms = Vec::new();

        for _ in 0..5 {
            let sid = uuid::Uuid::new_v4().to_string();
            *EXPECTED_CLIENT_SESSION
                .get_or_init(|| Mutex::new(String::new()))
                .lock()
                .unwrap() = sid.clone();
            OBSERVED_SESSION_MATCH.store(false, Ordering::Release);

            let t0 = Instant::now();
            host.runtime
                .block_on(host.inner.dispatch(
                    "startDictation",
                    json!({ "session": sid, "stylePackId": "builtin.raw" }),
                ))
                .unwrap();
            start_ms.push(t0.elapsed().as_secs_f64() * 1000.0);

            let t1 = Instant::now();
            for _ in 0..300 {
                host.inner.voice.feed_pcm(&sid, &chunk_10ms).unwrap();
            }
            feed_rnnoise_ms.push(t1.elapsed().as_secs_f64() * 1000.0);

            let t2 = Instant::now();
            host.runtime
                .block_on(
                    host.inner
                        .dispatch("finishDictation", json!({ "session": sid })),
                )
                .unwrap();
            finish_ms.push(t2.elapsed().as_secs_f64() * 1000.0);
        }

        // Also measure steady-state start/feed/finish when ASR startup already completed during speech
        let _ = host.runtime.block_on(host.inner.dispatch(
            "updatePreferences",
            json!({ "audioEnhancementEnabled": false }),
        ));
        TRANSCRIBE_START_DELAY_MS.store(0, Ordering::Release);
        let mut start_no_delay_ms = Vec::new();
        let mut feed_raw_ms = Vec::new();
        let mut finish_steady_ms = Vec::new();
        for _ in 0..5 {
            let sid = uuid::Uuid::new_v4().to_string();
            let t0 = Instant::now();
            host.runtime
                .block_on(host.inner.dispatch(
                    "startDictation",
                    json!({ "session": sid, "stylePackId": "builtin.raw" }),
                ))
                .unwrap();
            start_no_delay_ms.push(t0.elapsed().as_secs_f64() * 1000.0);

            let t1 = Instant::now();
            for _ in 0..300 {
                host.inner.voice.feed_pcm(&sid, &chunk_10ms).unwrap();
            }
            feed_raw_ms.push(t1.elapsed().as_secs_f64() * 1000.0);

            let t2 = Instant::now();
            host.runtime
                .block_on(
                    host.inner
                        .dispatch("finishDictation", json!({ "session": sid })),
                )
                .unwrap();
            finish_steady_ms.push(t2.elapsed().as_secs_f64() * 1000.0);
        }

        // Measure staged audio (3s PCM file)
        let staged_path = root.join("bench_3s.pcm");
        {
            let mut f = std::fs::File::create(&staged_path).unwrap();
            for _ in 0..300 {
                f.write_all(&chunk_10ms).unwrap();
            }
        }
        let mut staged_ms = Vec::new();
        for _ in 0..5 {
            let sid = uuid::Uuid::new_v4().to_string();
            let t0 = Instant::now();
            host.runtime
                .block_on(host.inner.dispatch(
                    "processStagedAudio",
                    json!({
                        "session": sid,
                        "audioPath": staged_path.to_string_lossy(),
                        "mode": "dictation",
                        "stylePackId": "builtin.raw"
                    }),
                ))
                .unwrap();
            staged_ms.push(t0.elapsed().as_secs_f64() * 1000.0);
        }

        fn median(v: &mut [f64]) -> f64 {
            v.sort_by(|a, b| a.total_cmp(b));
            v[v.len() / 2]
        }

        println!("\n=== RUST COREHOST PIPELINE BENCHMARK ===");
        println!("nativeTranscribeStart session matched client UUID: {}", OBSERVED_SESSION_MATCH.load(Ordering::Acquire));
        println!("startDictation (150ms ASR init)  median = {:7.2} ms", median(&mut start_ms));
        println!("startDictation (0ms ASR init)    median = {:7.2} ms", median(&mut start_no_delay_ms));
        println!("feed_pcm 3s (300x10ms, RNNoise)  median = {:7.2} ms", median(&mut feed_rnnoise_ms));
        println!("feed_pcm 3s (300x10ms, no DSP)   median = {:7.2} ms", median(&mut feed_raw_ms));
        println!("finishDictation (raw, 150 hist)  median = {:7.2} ms (with overlap wait: {:7.2} ms)", median(&mut finish_steady_ms), median(&mut finish_ms));
        println!("processStagedAudio 3s (no DSP)   median = {:7.2} ms", median(&mut staged_ms));

        *slot.lock().unwrap() = None;
        host.shutdown();
        let _ = std::fs::remove_dir_all(root);
    }
}
