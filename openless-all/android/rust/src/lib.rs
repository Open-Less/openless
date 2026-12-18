//! Android-only standalone Core/JNI host. No Tauri/Wry/embedded browser.
//! Incremental native ports: repositories/v2 credentials are implemented; unported runtime effects return Unsupported.
mod account_sync;
mod login;
#[path = "../../../app/hosts/profiles/mod.rs"]
pub mod host_profiles;
use host_profiles::HostProfileFactories as _;
pub mod asr;
pub mod audio;
mod bundled_asr;
pub mod capture_host;
pub mod capture_lease;
mod context;
mod credentials;
mod host_graph;
mod local_models;
pub mod ime_actor;
mod sync_diagnostics;
mod restore_runtime;
pub mod insertion;
#[path = "../../../app/shared/remote_tls/mobile_host.rs"]
mod remote_microphone;
use futures_util::future::BoxFuture;
use jni::{
    objects::{JClass, JObject, JString},
    sys::{jboolean, jlong, jstring},
    JNIEnv,
};
use openless_core::{BackendConfig, BackendEventKind, OpenLessBackend};
use serde_json::{json, Value};
use std::{
    path::PathBuf,
    sync::{Arc, Mutex, OnceLock},
};

type ClipboardPolishJob = (String, tokio::task::JoinHandle<Result<Value, String>>);

struct Host {
    runtime: Arc<tokio::runtime::Runtime>,
    backend: Arc<OpenLessBackend>,
    data: PathBuf,
    preferences_command_gate: Mutex<()>,
    capture: Arc<capture_host::CaptureHost>,
    models: Arc<openless_core::ModelStore>,
    model_operations: local_models::ModelOperations,
    omni_operations: tokio::sync::Mutex<()>,
    clipboard_polish: Mutex<Option<ClipboardPolishJob>>,
}
static HOST: OnceLock<Arc<Host>> = OnceLock::new();
static INITIALIZING: Mutex<()> = Mutex::new(());

macro_rules! declare_host_metadata {
    ($phase:literal, $ready:literal) => {
        #[used]
        static HOST_BINARY_METADATA: &[u8] = concat!(
            "OPENLESS_ANDROID_HOST_META_V1:",
            "{\"schemaVersion\":1,\"phase\":\"",
            $phase,
            "\",\"readyForDistribution\":",
            stringify!($ready),
            "}\0"
        )
        .as_bytes();
    };
}
declare_host_metadata!("repository-bootstrap", false);
const HOST_METADATA_PREFIX_LEN: usize = b"OPENLESS_ANDROID_HOST_META_V1:".len();
fn host_metadata() -> Value {
    let bytes = &HOST_BINARY_METADATA[HOST_METADATA_PREFIX_LEN..HOST_BINARY_METADATA.len() - 1];
    serde_json::from_slice(bytes).expect("compile-time host metadata must be valid JSON")
}

/// Exports the NUL-terminated `OPENLESS_ANDROID_HOST_META_V1:` metadata string.
#[no_mangle]
pub extern "C" fn openless_android_host_metadata() -> *const std::ffi::c_char {
    HOST_BINARY_METADATA.as_ptr().cast()
}

struct Spawner(Arc<tokio::runtime::Runtime>);
impl openless_core::TaskSpawner for Spawner {
    fn spawn(&self, task: BoxFuture<'static, ()>) {
        self.0.spawn(task);
    }
}
fn account_sync_status(status: openless_core::cloud_sync_e2ee::EncryptedSyncStatus) -> Value {
    // Match Core's metadata-only protocol gate. Full-snapshot consent does not
    // authorize this legacy metadata route. Full sync uses prepare_enable instead.
    let allowed = status.auth_state == openless_core::cloud_sync_e2ee::AuthState::SignedIn
        && status.consent_version.as_deref().is_some_and(|version| {
            !version.is_empty() && version != openless_core::cloud_sync_e2ee::CONSENT_VERSION
        });
    let mut value = json!(status);
    value["canCheckBackupMetadata"] = json!(allowed);
    value
}
fn unavailable(feature: &str) -> String {
    format!(
        "Unsupported: standalone Android {feature} has not been ported; operation not performed"
    )
}
fn capabilities() -> openless_core::PlatformCapabilities {
    let mut caps = openless_core::PlatformCapabilities::default();
    caps.platform = "android".into();
    caps.supports_in_app_dictation = true;
    caps.supports_overlay = cfg!(target_os = "android");
    caps.supports_local_asr = cfg!(all(target_os = "android", target_arch = "aarch64"));
    caps
}
/// Android owns architecture detection and configuration defaults before Core opens files.
fn platform_profile() -> openless_core::PlatformProfile {
    openless_core::PlatformProfile::android(cfg!(target_arch = "aarch64"))
        .with_capabilities(capabilities())
}
fn build(data: PathBuf) -> Result<Arc<Host>, String> {
    let credentials = Arc::new(credentials::AndroidCredentials::new(&data));
    build_with_credentials_and_models(data, credentials.clone(), Some(credentials))
}
fn build_with_credentials(
    data: PathBuf,
    credentials: Arc<dyn openless_core::CredentialStore>,
) -> Result<Arc<Host>, String> {
    build_with_credentials_and_models(data, credentials, None)
}
fn build_with_credentials_and_models(
    data: PathBuf,
    credentials: Arc<dyn openless_core::CredentialStore>,
    local: Option<Arc<credentials::AndroidCredentials>>,
) -> Result<Arc<Host>, String> {
    let runtime = Arc::new(
        tokio::runtime::Runtime::new().map_err(|_| "native executor initialization failed")?,
    );
    let bundle_enabled = local.is_some() && capabilities().supports_local_asr;
    let fresh_install = bundle_enabled
        && !data.join("preferences.json").exists()
        && !data.join("credentials.enc.json").exists();
    let graph = {
        let _entered = runtime.enter();
        host_graph::construct(
            BackendConfig {
                data_dir: data.clone(),
                cache_dir: data.join("cache"),
                locale: "zh-CN".into(),
                ..BackendConfig::for_profile(platform_profile())
            },
            credentials,
            Arc::new(Spawner(runtime.clone())),
        )
        .map_err(|e| e.to_string())?
    };
    if let Some(local) = local {
        local
            .bind_local_models(graph.models.clone(), graph.model_runtime.clone())
            .map_err(|e| e.to_string())?;
    }
    let should_seed_bundle = bundle_enabled
        && match bundled_asr::opted_out(&data) {
            Ok(opted_out) => !opted_out,
            Err(error) => {
                log::warn!("Cannot read bundled ASR opt-out; skipping pre-seed: {error}");
                false
            }
        };
    let bundled = if should_seed_bundle {
        match seed_bundled_asr(&graph.models) {
            Ok(target) => Some(target),
            Err(error) => {
                log::warn!("Bundled ASR pre-seed failed: {error}");
                None
            }
        }
    } else {
        None
    };
    runtime
        .block_on(graph.backend.start())
        .map_err(|e| e.to_string())?;
    if let Some(target) = bundled {
        if fresh_install {
            if let Err(error) = runtime.block_on(graph.backend.activate_local_asr(
                openless_core::domains::LocalAsrActivationRequest {
                    target,
                    provider_id: asr::sherpa::PROVIDER_ID.into(),
                },
            )) {
                log::warn!("Bundled ASR channel activation failed: {error}");
            }
        }
        // The service verifies the selected, enabled channel. Its recognizer is
        // shared with dictation; each recording still gets its own stream.
        let backend = graph.backend.clone();
        runtime.spawn(async move {
            if backend.get_preferences().sherpa_onnx_model == openless_core::SHERPA_ZIPFORMER_ZH_14M_ID
            {
                if let Err(error) = backend
                    .services()
                    .local_asr
                    .preload(openless_core::LocalAsrRuntime::SherpaOnnx)
                    .await
                {
                    log::debug!("Bundled ASR preload skipped: {error}");
                }
            }
        });
    }
    Ok(Arc::new(Host {
        runtime,
        backend: graph.backend,
        data,
        capture: graph.capture,
        models: graph.models,
        model_operations: Default::default(),
        omni_operations: Default::default(),
        clipboard_polish: Default::default(),
        preferences_command_gate: Mutex::new(()),
    }))
}
fn seed_bundled_asr(
    store: &openless_core::ModelStore,
) -> Result<openless_core::LocalAsrTarget, String> {
    let target = openless_core::LocalAsrTarget::parse(
        openless_core::LocalAsrRuntime::SherpaOnnx,
        openless_core::SHERPA_ZIPFORMER_ZH_14M_ID,
    )
    .map_err(|e| e.to_string())?;
    let directory = store.model_dir(&target).map_err(|e| e.to_string())?;
    if directory
        .join(".openless-model-installing")
        .try_exists()
        .map_err(|e| e.to_string())?
        || !store.is_installed(&target).map_err(|e| e.to_string())?
    {
        context::install_bundled_asr(&directory)?;
        if !store.is_installed(&target).map_err(|e| e.to_string())? {
            return Err("Bundled ASR not recognized by ModelStore".into());
        }
    }
    Ok(target)
}

#[path = "../../../app/hosts/filesystem.rs"]
mod filesystem;

fn initialize(files: PathBuf) -> Result<Value, String> {
    filesystem::install();
    let _lock = INITIALIZING
        .lock()
        .map_err(|_| "Core initialization lock poisoned")?;
    let data = files.join("OpenLess");
    if let Some(host) = HOST.get() {
        if host.data != data {
            return Err("Core already initialized against a different private data root".into());
        }
        return startup(host);
    }
    let host = build(data)?;
    let mut events = host.backend.subscribe();
    HOST.set(host.clone())
        .map_err(|_| "Core singleton publication failed")?;
    let backend = host.backend.clone();
    host.runtime.spawn(async move {
        use openless_core::EventRecvError;
        loop {
            match events.recv().await {
                Ok(event) => {
                    let _ = context::emit(
                        "backend:event",
                        &serde_json::to_string(&event).unwrap_or_default(),
                    );
                    if let BackendEventKind::DictationStateChanged(snapshot) = &event.kind {
                        let state = match snapshot.phase {
                            openless_core::DictationPhase::Idle => "idle",
                            openless_core::DictationPhase::Starting
                            | openless_core::DictationPhase::Recording => "recording",
                            openless_core::DictationPhase::Transcribing => "transcribing",
                            openless_core::DictationPhase::Polishing
                            | openless_core::DictationPhase::Inserting => "polishing",
                            openless_core::DictationPhase::Completed => "done",
                            openless_core::DictationPhase::Cancelled => "cancelled",
                            openless_core::DictationPhase::Failed => "error",
                        };
                        let _ = context::legacy_capsule(
                            state,
                            snapshot.message.as_deref().unwrap_or(""),
                            snapshot.level,
                            &snapshot
                                .session_id
                                .map(|id| id.to_string())
                                .unwrap_or_default(),
                        );
                    }
                }
                Err(EventRecvError::Lagged(_)) => {
                    let _ = context::emit(
                        "backend:resync",
                        &serde_json::to_string(&backend.snapshot()).unwrap_or_default(),
                    );
                }
                Err(EventRecvError::Closed) => break,
                Err(EventRecvError::Empty) => continue,
            }
        }
    });
    startup(&host)
}
fn startup(host: &Host) -> Result<Value, String> {
    let _preferences = host
        .preferences_command_gate
        .lock()
        .map_err(|_| "preferences command gate poisoned")?;
    Ok(
        json!({"contractVersion":openless_core::BACKEND_CONTRACT_VERSION,"backend":host.backend.snapshot(),"preferences":host.backend.get_preferences(),"platform":capabilities(),"portStatus":port_status()}),
    )
}
const SUPPORTED: &[&str] = &[
    "ime_translate",
    "ime_ai",
    "ime_speech_create",
    "ime_speech_poll",
    "ime_speech_polish",
    "ime_clipboard_polish",
    "ime_clipboard_polish_control",
    "get_startup_snapshot",
    "startup",
    "get_backend_snapshot",
    "get_native_capabilities",
    "capture_start",
    "get_host_port_status",
    "get_settings",
    "get_settings_snapshot",
    "get_history",
    "get_history_page",
    "list_history",
    "get_activity_stats",
    "get_history_count",
    "delete_native_history_entry",
    "list_vocab",
    "get_native_vocabulary_page",
    "get_native_translation_config",
    "add_vocab",
    "remove_vocab",
    "update_vocab",
    "update_native_vocabulary_entry",
    "set_vocab_enabled",
    "list_correction_rules",
    "list_style_packs",
    "list_channels",
    "list_provider_descriptors",
    "list_local_models",
    "update_setting_fields",
    "get_credentials",
    "set_credential",
    "remove_credential",
    "create_channel",
    "rename_channel",
    "delete_channel",
    "delete_channel_if_blank",
    "set_channel_enabled",
    "reorder_channels",
    "record_channel_test",
    "validate_native_channel",
    "get_native_omni_status",
    "set_native_omni_provider",
    "list_provider_models",
    "get_native_channel_fields",
    "get_native_account_status",
    "restore_native_sign_in",
    "sign_out_native_account",
    "cloud_sync_e2ee_status",
    "cloud_sync_e2ee_begin_sign_in",
    "cloud_sync_e2ee_poll_sign_in",
    "cloud_sync_e2ee_cancel_sign_in",
    "cloud_sync_e2ee_sign_out",
    "cloud_sync_e2ee_refresh_backup_metadata",
    "cloud_sync_e2ee_configure_server",
    "cloud_sync_e2ee_sign_in_with_token",
    "list_native_marketplace",
    "get_native_marketplace_detail",
    "install_native_marketplace_pack",
    "activate_native_style",
    "get_native_styles_snapshot",
    "get_native_style_detail",
    "set_native_style_enabled",
    "reset_native_style_pack",
    "remove_native_style_pack",
    "import_native_style_pack",
];
fn port_status() -> Value {
    let mut status = host_metadata();
    let ports = json!({"repositories":"native-core-existing-format","credentials":"v2-status-verified-mutations-and-core-e2ee-restore; legacy-migration-unavailable","accountSync":"core-oauth-persistent-keystore-and-full-snapshot-e2ee; server-acceptance-untested","recorder":"native-audio-adapter-and-session-identity-implemented; device-untested","localAsr":"native-provider-graph-partial; readiness-and-device-untested","textInsertion":"strict-captured-insertion-implemented; device-untested","overlayControl":"native-owner-and-gesture-path-implemented; distribution-or-local-acceptance-gated; device-untested","voiceEdit":"unsupported","providerNetwork":"saved-channel-validation; device-untested","migration":"partial-native-main-ui; legacy-UI-resources-retained"});
    status
        .as_object_mut()
        .expect("metadata object")
        .extend(ports.as_object().expect("ports object").clone());
    status
}
fn native_capabilities() -> Value {
    let mut status = host_metadata();
    let platform = capabilities();
    let mut commands = SUPPORTED.to_vec();
    commands.extend_from_slice(account_sync::COMMANDS);
    if platform.supports_local_asr { commands.extend_from_slice(local_models::COMMANDS); }
    let capabilities = json!({"contractVersion":openless_core::BACKEND_CONTRACT_VERSION,"platform":platform,"supportedCommands":commands,"writableSettingFields":["/themeMode","/historyRetentionDays","/historyMaxEntries","/recordAudioForDebug","/androidOverlayTrigger","/androidOverlayActivationMode","/androidOverlaySizeDp","/translationTargetLanguage","/pipelineMode","/multimodalPipelineEnabled","/localAsrFallbackEnabled"],"portStatus":port_status()});
    status.as_object_mut().expect("metadata object").extend(
        capabilities
            .as_object()
            .expect("capabilities object")
            .clone(),
    );
    status
}
fn required<'a>(args: &'a Value, key: &str) -> Result<&'a str, String> {
    args[key]
        .as_str()
        .filter(|s| !s.is_empty())
        .ok_or_else(|| format!("missing {key}"))
}
fn channel_kind(args: &Value) -> Result<openless_core::ChannelKind, String> {
    openless_core::ChannelKind::parse(required(args, "kind")?).map_err(|e| e.to_string())
}
fn credential_key(args: &Value) -> Result<openless_core::CredentialKey, String> {
    let account = required(args, "account")?;
    let namespace = if account.starts_with("asr.")
        || account.starts_with("volcengine.")
        || account.starts_with("xfyun.")
        || account.starts_with("tencent_cloud.")
    {
        openless_core::CredentialNamespace::Asr
    } else if account.starts_with("ark.") {
        openless_core::CredentialNamespace::Llm
    } else if account.starts_with("omni.") {
        openless_core::CredentialNamespace::Omni
    } else {
        return Err(unavailable("requested credential namespace"));
    };
    openless_core::CredentialKey::new(namespace, Some(required(args, "provider")?.into()), account)
        .map_err(|e| e.to_string())
}
/// Readiness is credential-based, not a cached test result: failed probes must
/// remain visible so users can repair them. Never send secrets to the UI.
async fn language_provider_configured(b: &OpenLessBackend, id: &str, provider: &str, omni: bool) -> Result<bool, String> {
    use openless_core::{CredentialKey, CredentialNamespace, ProviderKind};
    use openless_core::provider_rules::{api_key_required, llm_configured, omni_configured, CredentialConfiguration};
    let namespace = if omni { CredentialNamespace::Omni } else { CredentialNamespace::Llm };
    let accounts = if omni { ["omni.api_key", "omni.endpoint", "omni.model"] } else { ["ark.api_key", "ark.endpoint", "ark.model_id"] };
    let mut values = Vec::new();
    for account in accounts {
        let key = CredentialKey::new(namespace, Some(id.into()), account).map_err(|_| "Invalid channel key")?;
        values.push(b.read_credential(key).await.map_err(|_| "Could not read channel readiness")?);
    }
    let present = |i: usize| values[i].as_ref().is_some_and(|v| !v.expose_secret().trim().is_empty());
    // An untouched preset must never become a configured card merely because
    // its descriptor has defaults or permits unauthenticated access.
    let headers_auth = if omni && openless_core::provider_rules::is_realtime_omni_provider(provider) {
        let key = CredentialKey::new(namespace, Some(id.into()), openless_core::credentials::OMNI_REALTIME_OPTIONS_ACCOUNT).map_err(|_| "Invalid channel key")?;
        b.read_credential(key).await.map_err(|_| "Could not read channel readiness")?
            .is_some_and(|value| openless_core::omni::realtime_options::RealtimeOptions::parse(value.expose_secret())
                .is_ok_and(|options| options.auth_mode == openless_core::omni::realtime_options::RealtimeAuthMode::Headers))
    } else { false };
    if !headers_auth && !values.iter().any(Option::is_some) { return Ok(false); }
    let config = CredentialConfiguration {
        llm_api_key: present(0), llm_endpoint: present(1), llm_model: present(2),
        llm_api_key_required: api_key_required(if omni { ProviderKind::Omni } else { ProviderKind::Llm }, provider, values[1].as_ref().map(|v| v.expose_secret())),
        omni_api_key: present(0) || headers_auth, omni_endpoint: present(1), omni_model: present(2),
        ..Default::default()
    };
    Ok(if omni { omni_configured(provider, &config) } else { llm_configured(provider, &config) })
}

fn dispatch(host: &Host, command: &str, args: Value) -> Result<Value, String> {
    if command == "ime_ai" {
        let request = openless_core::ime_live_host::native_ai_work(
            required(&args, "handle")?,
            required(&args, "frame")?,
        )?;
        return host
            .runtime
            .block_on(host.backend.services().auxiliary.ime_ai(request))
            .map(|s| json!(s))
            .map_err(|_| "IME AI failed".into());
    }
    if command == "ime_translate" {
        let request = openless_core::ime_live_host::native_translation_work(
            args["handle"].as_str().ok_or("IME handle")?,
            args["frame"].as_str().ok_or("IME frame")?,
        )?;
        if !request.cloud {
            return Err("IME cloud translation not enabled".into());
        }
        return host
            .runtime
            .block_on(host.backend.services().auxiliary.ime_translate(request))
            .map(|s| json!(s))
            .map_err(|_| "IME translation failed".into());
    }
    if !args.is_object() {
        return Err("command arguments must be a JSON object".into());
    }
    let b = &host.backend;
    if account_sync::COMMANDS.contains(&command) {
        return host.runtime.block_on(account_sync::dispatch(b, command, args));
    }
    Ok(match command {
        "ime_speech_create" => openless_core::ime_sixteen::runtime::create_backend(
            b,
            args["generation"].as_u64().ok_or("generation")?,
        )?,
        "ime_speech_poll" => {
            openless_core::ime_sixteen::runtime::poll_backend(b, required(&args, "handle")?)?
        }
        "ime_speech_polish" => {
            let handle = required(&args, "handle")?;
            let source = openless_core::ime_sixteen::runtime::claim_polish(handle)?;
            let result = host
                .runtime
                .block_on(b.services().auxiliary.ime_speech_polish(source));
            openless_core::ime_sixteen::runtime::finish_polish(handle, result.as_deref().ok())?
        }
        "ime_clipboard_polish" => {
            let text = required(&args, "text")?.to_owned();
            let style = match &args["styleId"] {
                Value::Null => None,
                Value::String(id) if !id.is_empty() => Some(id.clone()),
                _ => return Err("Invalid clipboard style ID".into()),
            };
            json!(host.runtime.block_on(b.services().auxiliary.ime_clipboard_polish(text, style))
                .map_err(|_| "IME clipboard polish failed")?)
        }
        "ime_clipboard_polish_control" => {
            let id = required(&args, "id")?;
            let mut slot = host
                .clipboard_polish
                .lock()
                .map_err(|_| "Clipboard polish unavailable")?;
            match required(&args, "action")? {
                "start" => {
                    if slot.as_ref().is_some_and(|(_, job)| !job.is_finished()) {
                        return Err("Clipboard polish already running".into());
                    }
                    let text = required(&args, "text")?.to_owned();
                    let style = match &args["styleId"] {
                        Value::Null => None,
                        Value::String(id) if !id.is_empty() => Some(id.clone()),
                        _ => return Err("Invalid clipboard style ID".into()),
                    };
                    let backend = host.backend.clone();
                    let job = host.runtime.spawn(async move {
                        backend
                            .services()
                            .auxiliary
                            .ime_clipboard_polish(text, style)
                            .await
                            .map(|value| json!(value))
                            .map_err(|_| "IME clipboard polish failed".to_owned())
                    });
                    *slot = Some((id.to_owned(), job));
                    Value::Null
                }
                "cancel" => {
                    if let Some((_, job)) = slot.as_ref().filter(|(owner, _)| owner == id) {
                        // Keep the cancelled task in the slot until it has actually stopped.
                        job.abort();
                        if job.is_finished() {
                            slot.take();
                        }
                    }
                    Value::Null
                }
                "poll" => {
                    let (_, job) = slot
                        .as_ref()
                        .filter(|(owner, _)| owner == id)
                        .ok_or("Unknown clipboard polish request")?;
                    if !job.is_finished() {
                        Value::Null
                    } else {
                        let (_, job) = slot.take().expect("checked under lock");
                        host.runtime.block_on(job).map_err(|_| "Clipboard polish cancelled")??
                    }
                }
                _ => return Err("Invalid clipboard polish action".into()),
            }
        }
        "get_startup_snapshot" | "startup" => startup(host)?,
        "capture_finish" => host
            .runtime
            .block_on(host.capture.finish(&args))
            .map_err(|e| e.to_string())?,
        "capture_cloud" => host.capture.cloud(&args).map_err(|e| e.to_string())?,
        "capture_previous_style" => {
            let _guard = host
                .preferences_command_gate
                .lock()
                .map_err(|_| "preferences command lock poisoned")?;
            host.capture
                .previous_style(&args)
                .map_err(|e| e.to_string())?
        }
        "capture_start" => {
            let raw = args["admissionId"]
                .as_u64()
                .ok_or("missing capture admission")?;
            let admission = capture_lease::AdmissionId::from_raw(raw).map_err(|e| e.to_string())?;
            for key in ["undecided", "translation", "cloud", "raw"] {
                if args.get(key).is_some_and(|v| !v.is_boolean()) {
                    return Err("capture options must be booleans".into());
                }
            }
            let mut options = openless_core::DictationStartOptions::default();
            let overlay = host
                .capture
                .origin_for(admission)
                .map_err(|e| e.to_string())?
                == capture_lease::CaptureOrigin::Overlay;
            options.insert_text = overlay;
            options.output_target = if overlay || args["undecided"].as_bool().unwrap_or(false) {
                openless_core::DictationOutputTarget::Undecided
            } else {
                openless_core::DictationOutputTarget::ForegroundApp
            };
            options.translation_requested = args["translation"].as_bool().unwrap_or(false);
            options.skip_auto_style = args["raw"].as_bool().unwrap_or(false);
            if args["cloud"].as_bool() == Some(true) {
                options.output_target = openless_core::DictationOutputTarget::CloudNote;
            }
            options.front_app = args["frontApp"]
                .as_str()
                .filter(|s| s.len() <= 1024)
                .map(str::to_owned);
            options.cursor_context = openless_core::host_document::window_from_split(
                args["cursorBefore"].as_str().unwrap_or_default(),
                args["cursorAfter"].as_str().unwrap_or_default(),
                600,
            )
            .map(|w| openless_core::prompts::cursor_context_input(w.before(), w.after()));
            json!(host
                .runtime
                .block_on(host.capture.start(admission, options))
                .map_err(|e| e.to_string())?)
        }
        "get_backend_snapshot" => json!(b.snapshot()),
        "get_host_port_status" => port_status(),
        "get_native_capabilities" => native_capabilities(),
        "get_settings" => json!(b.get_preferences()),
        "get_settings_snapshot" => {
            let _preferences = host
                .preferences_command_gate
                .lock()
                .map_err(|_| "preferences command gate poisoned")?;
            json!({"preferences":b.get_preferences(),"revision":b.snapshot().preferences_revision})
        }
        "get_history" | "list_history" => json!(b.list_history().map_err(|e| e.to_string())?),
        "get_history_page" => {
            let offset = args["offset"]
                .as_u64()
                .ok_or("offset must be an unsigned integer")? as usize;
            let limit = args["limit"]
                .as_u64()
                .ok_or("limit must be an unsigned integer")? as usize;
            if limit == 0 || limit > 100 {
                return Err("limit must be between 1 and 100".into());
            }
            let records = b.list_history().map_err(|e| e.to_string())?;
            let items = records.iter().skip(offset).take(limit).collect::<Vec<_>>();
            json!({"total":records.len(),"items":items})
        }
        "delete_native_history_entry" => {
            let id = required(&args, "id")?;
            let uuid: openless_core::SessionId = serde_json::from_value(json!(id)).map_err(|_| "Invalid history identity")?;
            if uuid.to_string() != id { return Err("Non-canonical history identity".into()); }
            if b.snapshot().dictation.session_id == Some(uuid) { return Err("Cannot delete an active recording".into()); }
            b.delete_history(id).map_err(|e| e.to_string())?;
            let mut cleaned = true;
            for directory in ["recordings", "quick-notes/recordings"] {
                for suffix in [".wav", ".raw.wav"] {
                    if let Err(error) = std::fs::remove_file(host.data.join(directory).join(format!("{id}{suffix}"))) {
                        if error.kind() != std::io::ErrorKind::NotFound { cleaned = false; }
                    }
                }
            }
            json!({"recordingFilesRemoved":cleaned})
        }
        "get_history_count" => json!(b.list_history().map_err(|e| e.to_string())?.len()),
        "get_activity_stats" => json!(b.list_activity().map_err(|e| e.to_string())?),
        "get_native_translation_config" => {
            #[derive(serde::Deserialize, serde::Serialize)]
            #[serde(rename_all = "camelCase")]
            struct Language { code: String, native_name: String }
            let catalog: Vec<Language> = serde_json::from_str(include_str!("../../../app/contract/language-catalog.json"))
                .map_err(|_| "Invalid bundled language catalog")?;
            let _preferences = host.preferences_command_gate.lock().map_err(|_| "Preference gate unavailable")?;
            let prefs = b.get_preferences();
            json!({"catalog": catalog, "targetLanguage": prefs.translation_target_language,
                "effective": openless_core::style_packs::translation_effective(true,
                    &prefs.translation_target_language, &prefs.working_languages),
                "revision": b.snapshot().preferences_revision, "writable": true})
        }
        "get_native_vocabulary_page" => {
            let source = required(&args, "source")?;
            if !matches!(source, "all" | "manual" | "learned") { return Err("Invalid vocabulary source".into()); }
            let offset = args["offset"].as_u64().and_then(|n| usize::try_from(n).ok()).ok_or("Invalid offset")?;
            let limit = args["limit"].as_u64().filter(|n| (1..=100).contains(n)).ok_or("Invalid limit")? as usize;
            let query = args["query"].as_str().unwrap_or_default().trim().chars().take(160).collect::<String>().to_lowercase();
            let entries = b.list_vocabulary().map_err(|e| e.to_string())?;
            let mut total = 0usize;
            let mut items = Vec::with_capacity(limit);
            for entry in &entries {
                let classified = if entry.note.as_deref() == Some(openless_core::shared_types::LEARNED_VOCAB_NOTE) { "learned" } else { "manual" };
                if source != "all" && source != classified { continue; }
                if !query.is_empty() && !entry.phrase.to_lowercase().contains(&query)
                    && !entry.note.as_deref().is_some_and(|note| note.to_lowercase().contains(&query)) { continue; }
                if total >= offset && items.len() < limit {
                    let mut value = json!(entry);
                    value["source"] = json!(classified);
                    items.push(value);
                }
                total += 1;
            }
            json!({"total":total,"items":items})
        }
        "list_vocab" => json!(b.list_vocabulary().map_err(|e| e.to_string())?),
        "add_vocab" => json!(b
            .add_vocabulary(
                required(&args, "phrase")?.into(),
                args["note"].as_str().map(str::to_owned)
            )
            .map_err(|e| e.to_string())?),
        "remove_vocab" => {
            b.remove_vocabulary(required(&args, "id")?)
                .map_err(|e| e.to_string())?;
            Value::Null
        }
        "update_native_vocabulary_entry" => {
            let phrase = required(&args, "phrase")?.trim();
            let note = args["note"].as_str().ok_or("Expected vocabulary note")?.trim();
            if phrase.is_empty() || phrase.len() > 512 || phrase.contains(['\r','\n']) || note.len() > 4096 {
                return Err("Vocabulary phrase or note is invalid".into());
            }
            b.update_vocabulary_entry(required(&args,"id")?, phrase.into(), (!note.is_empty()).then(|| note.into()))
                .map_err(|e|e.to_string())?;
            Value::Null
        }
        "update_vocab" => {
            b.update_vocabulary_phrase(required(&args, "id")?, required(&args, "phrase")?.into())
                .map_err(|e| e.to_string())?;
            Value::Null
        }
        "set_vocab_enabled" => {
            b.set_vocabulary_enabled(
                required(&args, "id")?,
                args["enabled"].as_bool().ok_or("enabled must be boolean")?,
            )
            .map_err(|e| e.to_string())?;
            Value::Null
        }
        "update_setting_fields" => {
            let edits: std::collections::BTreeMap<String, Value> =
                serde_json::from_value(args["edits"].clone())
                    .map_err(|_| "edits must be an object")?;
            if edits.is_empty()
                || edits.keys().any(|key| {
                    !matches!(
                        key.as_str(),
                        "/themeMode" | "/historyRetentionDays" | "/historyMaxEntries" | "/recordAudioForDebug" | "/androidOverlayTrigger" | "/androidOverlayActivationMode" | "/androidOverlaySizeDp" | "/translationTargetLanguage"
                            | "/pipelineMode" | "/multimodalPipelineEnabled" | "/localAsrFallbackEnabled"
                            | "/cursorContextEnabled" | "/polishSkipMaxChars" | "/polishContextWindowMinutes" | "/polishStrategyEnabled"
                            | "/audioEnhancementEnabled" | "/audioDsp/noiseReduction" | "/audioDsp/agcEnabled" | "/audioDsp/dereverbLevel"
                    )
                })
            {
                return Err(unavailable("requested setting runtime effects"));
            }
            if edits.get("/historyMaxEntries").is_some_and(|v| !v.is_null() && !v.as_u64().is_some_and(|n| (5..=200).contains(&n))) {
                return Err("History count must be from 5 to 200".into());
            }
            if let Some(mode) = edits.get("/androidOverlayTrigger") {
                if !matches!(mode.as_str(), Some("always" | "background" | "never")) {
                    return Err("Invalid overlay display mode".into());
                }
            }
            if edits.get("/androidOverlayActivationMode").is_some_and(|mode| !matches!(mode.as_str(), Some("tap" | "long_press"))) {
                return Err("Invalid overlay activation mode".into());
            }
            if edits.get("/androidOverlaySizeDp").is_some_and(|size| !size.as_u64().is_some_and(|n| (48..=120).contains(&n))) {
                return Err("Invalid overlay size".into());
            }
            if edits.get("/pipelineMode").is_some_and(|mode| !matches!(mode.as_str(), Some("traditional" | "multimodal"))) {
                return Err("Unsupported Android pipeline mode".into());
            }
            if edits.get("/audioDsp/noiseReduction").is_some_and(|v| !matches!(v.as_str(), Some("off" | "rnnoise"))) {
                return Err("Invalid Android noise reduction mode".into());
            }
            if edits.get("/audioDsp/dereverbLevel").is_some_and(|v| !v.as_u64().is_some_and(|n| n <= 100)) {
                return Err("Dereverb level must be an integer from 0 to 100".into());
            }
            for key in ["/cursorContextEnabled", "/polishStrategyEnabled", "/multimodalPipelineEnabled", "/localAsrFallbackEnabled", "/audioEnhancementEnabled", "/audioDsp/agcEnabled"] {
                if edits.get(key).is_some_and(|value| !value.is_boolean()) { return Err("Expected a boolean setting".into()); }
            }
            for (key, max) in [("/polishSkipMaxChars", 50), ("/polishContextWindowMinutes", 60)] {
                if edits.get(key).is_some_and(|value| !value.as_u64().is_some_and(|n| n <= max)) {
                    return Err(format!("{key} must be an integer from 0 to {max}"));
                }
            }
            let revision = args["expectedRevision"]
                .as_u64()
                .ok_or("expectedRevision is required")?;
            let _preferences = host
                .preferences_command_gate
                .lock()
                .map_err(|_| "preferences command gate poisoned")?;
            let current = b.get_preferences();
            if edits.get("/localAsrFallbackEnabled").and_then(Value::as_bool) == Some(true) {
                let runtime = openless_core::LocalAsrRuntime::SherpaOnnx;
                let target = openless_core::LocalAsrTarget::parse(runtime, &current.sherpa_onnx_model).map_err(|e| e.to_string())?;
                if !b.services().local_asr.engine_available(runtime) || !host.models.is_installed(&target).map_err(|e| e.to_string())? {
                    return Err("Install the selected Sherpa model before enabling cloud ASR fallback".into());
                }
            }
            if let Some(target) = edits.get("/translationTargetLanguage") {
                let target = target.as_str().ok_or("Invalid translation target")?;
                if !target.is_empty() && target != current.translation_target_language
                    && openless_core::language_catalog::native_language_name(target).as_deref() != Some(target) {
                    return Err("Choose a canonical translation language".into());
                }
            }
            let prefs =
                openless_core::preference_patch::patch_preferences_with_profile(&current, &edits, b.platform_profile())
                    .map_err(|e| e.to_string())?;
            let _entered = host.runtime.enter();
            let result = b
                .update_settings(
                    prefs,
                    openless_core::SettingsUpdateOptions::STRICT.at_revision(revision),
                    &openless_core::settings::NoopSettingsRuntime,
                )
                .map_err(|e| e.to_string())?;
            json!({"preferences":result.preferences,"revision":b.snapshot().preferences_revision})
        }
        "list_correction_rules" => json!(b.list_correction_rules().map_err(|e| e.to_string())?),
        "list_style_packs" => json!(b
            .list_style_packs(&b.get_preferences().active_style_pack_id)
            .map_err(|e| e.to_string())?),
        "list_channels" => host.runtime.block_on(async {
            let kind = channel_kind(&args)?;
            let channels = b.list_channels(kind).await.map_err(|e| e.to_string())?;
            let slot = match kind { openless_core::ChannelKind::Asr => openless_core::ProviderSlot::Asr, openless_core::ChannelKind::Llm => openless_core::ProviderSlot::Llm };
            // Match Core provider_resolution: execution uses the full enabled order, never the filtered UI list.
            let active = if channels.is_empty() { Some(b.active_provider(slot).await.map_err(|e| e.to_string())?) }
                else { channels.iter().find(|channel| channel.enabled).map(|channel| channel.id.clone()) };
            let mut visible = Vec::new();
            let mut active_ready = false;
            for channel in channels {
                let ready = kind != openless_core::ChannelKind::Llm || language_provider_configured(b, &channel.id, &channel.provider_type, false).await?;
                if Some(&channel.id) == active.as_ref() { active_ready = ready && channel.enabled; }
                if args["configuredOnly"] != true || ready || Some(&channel.id) == active.as_ref() {
                    visible.push(channel);
                }
            }
            Ok::<_, String>(json!({"items":visible,"total":visible.len(),"activeChannelId":active,"activeChannelReady":active_ready}))
        })?,
        "list_provider_descriptors" => {
            let kind = match required(&args, "kind")? {
                "asr" => openless_core::ProviderKind::Asr,
                "llm" => openless_core::ProviderKind::Llm,
                "omni" => openless_core::ProviderKind::Omni,
                _ => return Err("invalid provider kind".into()),
            };
            json!(openless_core::provider_rules::provider_descriptors(kind))
        }
        "list_local_models" => {
            let runtimes = [
                openless_core::LocalAsrRuntime::Generic,
                openless_core::LocalAsrRuntime::Foundry,
                openless_core::LocalAsrRuntime::SherpaOnnx,
            ];
            let mut models = Vec::new();
            for runtime in runtimes {
                models.extend(host.runtime.block_on(b.services().local_asr.list_models(runtime)).map_err(|e| e.to_string())?);
            }
            json!(models)
        }
        "get_credentials" => json!(host
            .runtime
            .block_on(b.get_credentials_status())
            .map_err(|e| e.to_string())?),
        "set_credential" => json!(host
            .runtime
            .block_on(b.set_credential(
                credential_key(&args)?,
                openless_core::SecretValue::new(required(&args, "value")?)
            ))
            .map_err(|e| e.to_string())?),
        "remove_credential" => json!(host
            .runtime
            .block_on(b.remove_credential(credential_key(&args)?))
            .map_err(|e| e.to_string())?),
        "create_channel" => {
            let provider = required(&args, "providerType")?;
            if provider == openless_core::siwc::PROVIDER_ID {
                return Err(unavailable("SIWC channel"));
            }
            json!(host
                .runtime
                .block_on(b.create_channel(
                    channel_kind(&args)?,
                    provider.into(),
                    args["name"].as_str().unwrap_or("").into()
                ))
                .map_err(|e| e.to_string())?)
        }
        "rename_channel" => {
            host.runtime
                .block_on(b.rename_channel(
                    channel_kind(&args)?,
                    required(&args, "id")?.into(),
                    required(&args, "name")?.into(),
                ))
                .map_err(|e| e.to_string())?;
            Value::Null
        }
        "delete_channel" => {
            host.runtime
                .block_on(b.delete_channel(channel_kind(&args)?, required(&args, "id")?.into()))
                .map_err(|e| e.to_string())?;
            Value::Null
        }
        "delete_channel_if_blank" => json!(host
            .runtime
            .block_on(
                b.delete_channel_if_blank(channel_kind(&args)?, required(&args, "id")?.into())
            )
            .map_err(|e| e.to_string())?),
        "set_channel_enabled" => {
            host.runtime
                .block_on(b.set_channel_enabled(
                    channel_kind(&args)?,
                    required(&args, "id")?.into(),
                    args["enabled"].as_bool().ok_or("enabled must be boolean")?,
                ))
                .map_err(|e| e.to_string())?;
            Value::Null
        }
        "reorder_channels" => {
            let ids = serde_json::from_value(args["ids"].clone())
                .map_err(|_| "ids must be a string array")?;
            host.runtime
                .block_on(b.reorder_channels(channel_kind(&args)?, ids))
                .map_err(|e| e.to_string())?;
            Value::Null
        }
        command if local_models::COMMANDS.contains(&command) => return local_models::dispatch(host, command, &args),
        "get_native_omni_status" => host.runtime.block_on(async {
            let active = b.active_provider(openless_core::ProviderSlot::Omni).await.map_err(|_| "Could not read active Omni provider")?;
            let mut configured = Vec::new();
            for provider in openless_core::provider_rules::provider_descriptors(openless_core::ProviderKind::Omni) {
                if credentials::supported_omni(provider.provider_type.as_str()) && language_provider_configured(b, provider.provider_type.as_str(), provider.provider_type.as_str(), true).await? {
                    configured.push(provider.provider_type);
                }
            }
            Ok::<_, String>(json!({"activeOmniProvider":active,"configuredProviders":configured}))
        })?,
        "set_native_omni_provider" => host.runtime.block_on(async {
            let id = required(&args, "id")?;
            if !credentials::supported_omni(id) { return Err("Unknown Omni provider".into()); }
            // The vault is authoritative for session routing. Do not mutate the legacy preference fallback independently.
            let _guard = host.omni_operations.lock().await;
            b.set_active_provider(openless_core::ProviderSlot::Omni, id.into()).await.map_err(|_| "Could not select Omni provider")?;
            Ok::<_, String>(json!({"activeOmniProvider":id}))
        })?,
        "get_native_channel_fields" => host.runtime.block_on(async {
            let id = required(&args, "id")?;
            let fields = if args["kind"] == "omni" {
                if !credentials::supported_omni(id) { return Err("Unknown Omni provider".into()); }
                (openless_core::CredentialNamespace::Omni, "omni.endpoint", "omni.model")
            } else {
                let kind = channel_kind(&args)?;
                let channel = b.list_channels(kind).await.map_err(|_| "Could not read channel")?.into_iter()
                    .find(|item| item.id == id).ok_or("Unknown channel")?;
                if matches!(channel.provider_type.as_str(), "chatgpt_siwc" | "codex_oauth") { return Err("Login-bound channel".into()); }
                match kind {
                    openless_core::ChannelKind::Asr => (openless_core::CredentialNamespace::Asr, "asr.endpoint", "asr.model"),
                    openless_core::ChannelKind::Llm => (openless_core::CredentialNamespace::Llm, "ark.endpoint", "ark.model_id"),
                }
            };
            let read = |account| openless_core::CredentialKey::new(fields.0, Some(id.into()), account).map_err(|_| "Invalid channel key");
            let endpoint = b.read_credential(read(fields.1)?).await.map_err(|_| "Could not read channel endpoint")?;
            let model = b.read_credential(read(fields.2)?).await.map_err(|_| "Could not read channel model")?;
            // Endpoint UI must not echo embedded authorization, query tokens or URL fragments.
            let safe_endpoint = endpoint.as_ref().map(|v| v.expose_secret()).filter(|v| {
                !v.contains(['@', '?', '#', '\r', '\n'])
            });
            Ok::<_, String>(json!({"endpoint":safe_endpoint,"model":model.as_ref().map(|v|v.expose_secret())}))
        })?,
        "list_provider_models" | "validate_native_channel" if command == "list_provider_models" || args["kind"] == "omni" => host.runtime.block_on(async {
            let id = required(&args, "id")?;
            let kind = match required(&args, "kind")? {
                "asr" => openless_core::ProviderKind::Asr,
                "llm" => openless_core::ProviderKind::Llm,
                "omni" => openless_core::ProviderKind::Omni,
                _ => return Err("Invalid provider kind".into()),
            };
            let omni = kind == openless_core::ProviderKind::Omni;
            let _guard = if omni { Some(host.omni_operations.lock().await) } else { None };
            if omni && (!credentials::supported_omni(id) || (command == "list_provider_models" && b.active_provider(openless_core::ProviderSlot::Omni).await.map_err(|_| "Could not read active Omni provider")? != id)) {
                return Err("Select this Omni provider before listing or testing its models".into());
            }
            let request = openless_core::domains::ProviderRequest { kind, channel_id: Some(id.to_owned()), thinking_enabled: false };
            if command == "list_provider_models" {
                let result = tokio::time::timeout(std::time::Duration::from_secs(45), b.services().provider.list_remote_models(request))
                    .await.map_err(|_| "Model lookup timed out")?.map_err(|_| "Provider model lookup failed")?;
                return Ok::<_, String>(json!({"models":result.models.into_iter().take(500).collect::<Vec<_>>()}));
            }
            let start = std::time::Instant::now();
            let reply = tokio::time::timeout(std::time::Duration::from_secs(45), b.services().provider.validate(request)).await;
            Ok(json!({"ok": matches!(reply, Ok(Ok(ref check)) if check.ok), "latencyMs":start.elapsed().as_millis() as u64}))
        })?,
        "validate_native_channel" => host.runtime.block_on(async {
            let kind = channel_kind(&args)?;
            let id = required(&args, "id")?.to_owned();
            let provider_kind = match kind {
                openless_core::ChannelKind::Asr => openless_core::ProviderKind::Asr,
                openless_core::ChannelKind::Llm => openless_core::ProviderKind::Llm,
            };
            let start = std::time::Instant::now();
            let request = openless_core::domains::ProviderRequest { kind: provider_kind, channel_id: Some(id.clone()), thinking_enabled: false };
            let check = tokio::time::timeout(std::time::Duration::from_secs(45), b.services().provider.validate(request)).await;
            let ok = matches!(check, Ok(Ok(ref reply)) if reply.ok);
            let latency = start.elapsed().as_millis().min(u32::MAX as u128) as u32;
            b.record_channel_test(kind, id, ok, Some(latency), (!ok).then(|| "provider_check_failed".into()))
                .await.map_err(|_| "Could not save channel validation status")?;
            Ok::<_, String>(json!({"ok":ok,"latencyMs":latency}))
        })?,
        "get_native_account_status" => {
            let auth = host.runtime.block_on(b.services().marketplace.auth_status()).map_err(|e| e.to_string())?;
            // This is the Marketplace/OAuth credential authority, not full-sync auth.
            // A display login is never used as authorization and no token crosses IPC.
            json!({"signedIn":auth.signed_in,"login":if auth.signed_in {b.get_preferences().marketplace_dev_login} else {String::new()}})
        },
        "sign_out_native_account" => {
            let status = b.cloud_sync_e2ee_status().map_err(|e| e.to_string())?;
            if status.service_origin == openless_core::cloud_sync_e2ee::DEFAULT_SYNC_SERVICE_ORIGIN
                && (status.auth_state == openless_core::cloud_sync_e2ee::AuthState::SignedIn || status.enabled) {
                host.runtime.block_on(b.sign_out_account()).map_err(|e| e.to_string())?;
            } else {
                // A GitHub-only session has no full-sync unlock material to clean.
                // Custom sync is also a separate identity: revoke only GitHub here.
                host.runtime.block_on(b.services().marketplace.logout()).map_err(|e| e.to_string())?;
            }
            Value::Null
        },
        "cloud_sync_e2ee_status" => account_sync_status(b.cloud_sync_e2ee_status().map_err(|e| e.to_string())?),
        "restore_native_sign_in" | "cloud_sync_e2ee_begin_sign_in" | "cloud_sync_e2ee_poll_sign_in" | "cloud_sync_e2ee_cancel_sign_in" =>
            host.runtime.block_on(login::dispatch(b, command, &args))?,
        "cloud_sync_e2ee_sign_out" => account_sync_status(host.runtime.block_on(b.cloud_sync_e2ee_sign_out()).map_err(|e| e.to_string())?),
        "cloud_sync_e2ee_refresh_backup_metadata" => account_sync_status(host.runtime.block_on(b.cloud_sync_e2ee_refresh_backup_metadata()).map_err(|e| e.to_string())?),
        "cloud_sync_e2ee_configure_server" => {
            let origin = match args.get("origin") {
                Some(Value::Null) => None,
                Some(Value::String(origin)) => Some(origin.clone()),
                _ => return Err("origin must be an explicit HTTPS address or null".into()),
            };
            let token = args["token"].as_str().ok_or("token must be a string")?.to_owned();
            account_sync_status(host.runtime.block_on(b.cloud_sync_e2ee_configure_server(origin, token)).map_err(|e| e.to_string())?)
        },
        "cloud_sync_e2ee_sign_in_with_token" => account_sync_status(host.runtime.block_on(b.cloud_sync_e2ee_sign_in_with_token()).map_err(|e| e.to_string())?),
        "list_native_marketplace" => {
            let request: openless_core::domains::MarketplaceQuery = serde_json::from_value(args).map_err(|_| "Invalid marketplace query")?;
            if request.limit.is_some_and(|limit| !(1..=200).contains(&limit)) || request.sort.as_deref().is_some_and(|sort| !matches!(sort,"new"|"popular")) || request.query.as_ref().is_some_and(|query| query.chars().count() > 160) {
                return Err("Unsupported marketplace query options".into());
            }
            json!(host.runtime.block_on(b.services().marketplace.list(request)).map_err(|e| e.to_string())?)
        }
        "get_native_marketplace_detail" => json!(host.runtime.block_on(b.services().marketplace.detail(required(&args,"id")?.into())).map_err(|e| e.to_string())?),
        "install_native_marketplace_pack" => json!(host.runtime.block_on(b.services().marketplace.install(required(&args,"id")?.into())).map_err(|e| e.to_string())?),
        "activate_native_style" => {
            let _preferences = host.preferences_command_gate.lock().map_err(|_| "Preference gate unavailable")?;
            json!(b.activate_style_pack(required(&args,"id")?).map_err(|e|e.to_string())?)
        }
        "get_native_styles_snapshot" => {
            let _preferences = host.preferences_command_gate.lock().map_err(|_| "Preference gate unavailable")?;
            json!(b.list_style_packs(&b.get_preferences().active_style_pack_id).map_err(|e| e.to_string())?)
        }
        "get_native_style_detail" => {
            let _preferences = host.preferences_command_gate.lock().map_err(|_| "Preference gate unavailable")?;
            let mut pack = b.get_style_pack(required(&args, "id")?).map_err(|e| e.to_string())?;
            pack.active = b.get_preferences().active_style_pack_id == pack.id;
            json!(pack)
        }
        "set_native_style_enabled" | "reset_native_style_pack" | "remove_native_style_pack" => {
            let _preferences = host.preferences_command_gate.lock().map_err(|_| "Preference gate unavailable")?;
            let id = required(&args, "id")?;
            match command {
                "set_native_style_enabled" => { b.set_style_pack_enabled(id, args["enabled"].as_bool().ok_or("Expected enabled boolean")?).map_err(|e| e.to_string())?; }
                "reset_native_style_pack" => { b.reset_builtin_style_pack(id).map_err(|e| e.to_string())?; }
                _ => { b.remove_style_pack(id).map_err(|e| e.to_string())?; }
            }
            json!(b.list_style_packs(&b.get_preferences().active_style_pack_id).map_err(|e| e.to_string())?)
        }
        "import_native_style_pack" => {
            use base64::Engine;
            const MAX_ZIP: usize = 4 * 1024 * 1024;
            let encoded = required(&args, "archiveBase64")?;
            if encoded.len() > 4 * ((MAX_ZIP + 2) / 3) { return Err("Style archive exceeds 4 MiB".into()); }
            let bytes = base64::engine::general_purpose::STANDARD.decode(encoded).map_err(|_| "Invalid archive encoding")?;
            if bytes.is_empty() || bytes.len() > MAX_ZIP { return Err("Invalid style archive size".into()); }
            let _preferences = host.preferences_command_gate.lock().map_err(|_| "Preference gate unavailable")?;
            let pack = b.import_style_pack_bytes(&bytes).map_err(|e| e.to_string())?;
            json!({"pack":pack,"styles":b.list_style_packs(&b.get_preferences().active_style_pack_id).map_err(|e| e.to_string())?})
        }
        "record_channel_test" => {
            let latency = if args["latencyMs"].is_null() {
                None
            } else {
                Some(
                    u32::try_from(args["latencyMs"].as_u64().ok_or("invalid latencyMs")?)
                        .map_err(|_| "invalid latencyMs")?,
                )
            };
            if !args["error"].is_null() && !args["error"].is_string() {
                return Err("error must be a string or null".into());
            }
            host.runtime
                .block_on(b.record_channel_test(
                    channel_kind(&args)?,
                    required(&args, "id")?.into(),
                    args["ok"].as_bool().ok_or("ok must be boolean")?,
                    latency,
                    args["error"].as_str().map(str::to_owned),
                ))
                .map_err(|e| e.to_string())?;
            Value::Null
        }
        _ => return Err(unavailable(command)),
    })
}
fn envelope(result: Result<Value, String>) -> String {
    match result {
        Ok(value) => json!({"ok":true,"value":value}).to_string(),
        Err(error) => json!({"ok":false,"error":error}).to_string(),
    }
}
fn guarded(f: impl FnOnce() -> Result<Value, String>) -> String {
    envelope(
        std::panic::catch_unwind(std::panic::AssertUnwindSafe(f))
            .unwrap_or_else(|_| Err("native operation failed unexpectedly".into())),
    )
}
fn export(env: &mut JNIEnv, value: &str) -> jstring {
    match env.new_string(value) {
        Ok(s) => s.into_raw(),
        Err(_) => std::ptr::null_mut(),
    }
}
fn text(env: &mut JNIEnv, value: &JString) -> Result<String, String> {
    env.get_string(value)
        .map(Into::into)
        .map_err(|_| "invalid JNI string".into())
}
fn throw(env: &mut JNIEnv, feature: &str) {
    let _ = env.throw_new("java/lang/IllegalStateException", unavailable(feature));
}

#[no_mangle]
pub extern "system" fn Java_com_openless_app_OpenLessNative_nativeInitialize(
    mut env: JNIEnv,
    _class: JClass,
    ctx: JObject,
) -> jstring {
    let value = guarded(|| {
        sync_diagnostics::install();
        context::register(&mut env, ctx)?;
        context::reject_main_thread()?;
        initialize(context::files_dir()?)
    });
    export(&mut env, &value)
}
#[no_mangle]
pub extern "system" fn Java_com_openless_app_OpenLessNative_nativeInvoke(
    mut env: JNIEnv,
    _class: JClass,
    command: JString,
    args: JString,
) -> jstring {
    let value = guarded(|| {
        context::reject_main_thread()?;
        let command = text(&mut env, &command)?;
        let args: Value =
            serde_json::from_str(&text(&mut env, &args)?).map_err(|_| "invalid command JSON")?;
        if command == "remote_microphone" {
            return remote_microphone::call(args);
        }
        dispatch(HOST.get().ok_or("Core not initialized")?, &command, args)
    });
    export(&mut env, &value)
}
/// Isolated native sender entry also usable by host JNI contract tests.
#[no_mangle]
pub extern "system" fn Java_com_openless_app_OpenLessNative_nativeRemoteMicrophoneCall(
    mut env: JNIEnv,
    _class: JClass,
    args: JString,
) -> jstring {
    let value = guarded(|| {
        let args = serde_json::from_str(&text(&mut env, &args)?)
            .map_err(|_| "invalid remote microphone JSON")?;
        remote_microphone::call(args)
    });
    export(&mut env, &value)
}
#[no_mangle]
pub extern "system" fn Java_com_openless_app_mainui_capture_CaptureNative_nativeControl(
    mut env: JNIEnv,
    _class: JClass,
    request: JString,
) -> jstring {
    let value = guarded(|| {
        let raw = text(&mut env, &request)?;
        if raw.len() > 131072 {
            return Err("capture request too large".into());
        }
        let args: Value = serde_json::from_str(&raw).map_err(|_| "invalid capture control JSON")?;
        HOST.get()
            .ok_or("native capture host not initialized")?
            .capture
            .control(&args)
            .map_err(|e| e.to_string())
    });
    export(&mut env, &value)
}

#[no_mangle]
pub extern "system" fn Java_com_openless_app_OpenLessNative_nativeBackendSnapshot(
    mut env: JNIEnv,
    _class: JClass,
) -> jstring {
    let value = match HOST.get() {
        Some(h) => {
            json!({"contractVersion":openless_core::BACKEND_CONTRACT_VERSION,"ok":h.backend.snapshot().running,"payload":h.backend.snapshot(),"error":Value::Null})
        }
        None => {
            json!({"contractVersion":openless_core::BACKEND_CONTRACT_VERSION,"ok":false,"payload":Value::Null,"error":"Core not initialized"})
        }
    };
    export(&mut env, &value.to_string())
}
#[no_mangle]
pub extern "system" fn Java_com_openless_app_OpenLessNative_nativeRegisterActivityContext(
    mut env: JNIEnv,
    _class: JClass,
    ctx: JObject,
) {
    if let Err(e) = context::register(&mut env, ctx) {
        let _ = env.throw_new("java/lang/IllegalStateException", e);
    }
}
#[no_mangle]
pub extern "system" fn Java_com_openless_app_OpenLessNative_nativeUnregisterActivityContext(
    _env: JNIEnv,
    _class: JClass,
    _ctx: JObject,
) {
}
#[no_mangle]
pub extern "system" fn Java_com_openless_app_OpenLessNative_nativeHasRegisteredActivityContext(
    _env: JNIEnv,
    _class: JClass,
) -> jboolean {
    context::present() as jboolean
}

macro_rules! unavailable_void {($($name:ident),+)=>{$(#[no_mangle]pub extern "system" fn $name(mut env:JNIEnv,_class:JClass){throw(&mut env,stringify!($name));})+};}
unavailable_void!(
    Java_com_openless_app_OpenLessNative_nativeStartDictation,
    Java_com_openless_app_OpenLessNative_nativeStopDictation,
    Java_com_openless_app_OpenLessNative_nativeStopDictationAsQuickNote,
    Java_com_openless_app_OpenLessNative_nativeCancelDictation,
    Java_com_openless_app_OpenLessNative_nativeSwitchStylePack,
    Java_com_openless_app_OpenLessNative_nativeFinalizeVoiceEditFromOverlay
);
macro_rules! unavailable_boolarg {($($name:ident),+)=>{$(#[no_mangle]pub extern "system" fn $name(mut env:JNIEnv,_class:JClass,_flag:jboolean){throw(&mut env,stringify!($name));})+};}
unavailable_boolarg!(
    Java_com_openless_app_OpenLessNative_nativeStartDictationWithTranslation,
    Java_com_openless_app_OpenLessNative_nativeStopDictationWithTranslation
);
#[no_mangle]
pub extern "system" fn Java_com_openless_app_OpenLessNative_nativeNotifyOverlayDestroyed(
    _env: JNIEnv,
    _class: JClass,
) {
}
#[no_mangle]
pub extern "system" fn Java_com_openless_app_OpenLessNative_nativeImeCommand(
    mut env: JNIEnv,
    _class: JClass,
    command: JString,
) -> jstring {
    let parsed = text(&mut env, &command)
        .and_then(|s| serde_json::from_str::<Value>(&s).map_err(|_| "invalid IME JSON".into()));
    if let Ok(v) = parsed {
        let _ = context::ime_event(
            &json!({"kind":"error","requestId":v["requestId"],"sessionId":v["sessionId"],"error":"Unsupported"}),
        );
    }
    export(
        &mut env,
        &json!({"ok":false,"error":unavailable("IME voice")}).to_string(),
    )
}
#[no_mangle]
pub extern "system" fn Java_com_openless_app_OpenLessNative_nativeCloudPinyin(
    mut env: JNIEnv,
    _class: JClass,
    _query: JString,
) -> jstring {
    throw(&mut env, "cloud pinyin");
    std::ptr::null_mut()
}
#[no_mangle]
pub extern "system" fn Java_com_openless_app_OpenLessNative_nativePublicDictionary(
    mut env: JNIEnv,
    _class: JClass,
    _base: JString,
    _action: JString,
) -> jstring {
    throw(&mut env, "public dictionary");
    std::ptr::null_mut()
}

macro_rules! unavailable_string0 {($($name:ident),+)=>{$(#[no_mangle]pub extern "system" fn $name(mut env:JNIEnv,_class:JClass)->jstring{throw(&mut env,stringify!($name));std::ptr::null_mut()})+};}
unavailable_string0!(
    Java_com_openless_app_OpenLessNative_nativeAsrRoute,
    Java_com_openless_app_OpenLessNative_nativeAsrUsage,
    Java_com_openless_app_OpenLessNative_nativePendingVocabularySuggestions
);
macro_rules! unavailable_voidstring {($($name:ident),+)=>{$(#[no_mangle]pub extern "system" fn $name(mut env:JNIEnv,_class:JClass,_value:JString){throw(&mut env,stringify!($name));})+};}
unavailable_voidstring!(
    Java_com_openless_app_OpenLessNative_nativeRemoveCorrectionRule
);
#[no_mangle]
pub extern "system" fn Java_com_openless_app_OpenLessNative_nativeAddCorrectionRule(
    mut env: JNIEnv,
    _class: JClass,
    _pattern: JString,
    _replacement: JString,
) {
    throw(&mut env, "correction mutation");
}
unavailable_string0!(
    Java_com_openless_app_OpenLessNative_nativeCorrectionRulePatterns
);
fn clipboard_vocabulary(b: &OpenLessBackend, action: &str, phrase: Option<String>) -> Result<Value, String> {
    match action {
        "list" => Ok(json!(b.list_vocabulary().map_err(|e| e.to_string())?.into_iter().map(|entry| entry.phrase).collect::<Vec<_>>())),
        "add" => {
            let phrase = phrase.ok_or("Missing phrase")?;
            if phrase.trim().is_empty() || phrase.len() > 512 || phrase.contains(['\r', '\n']) { return Err("Invalid vocabulary phrase".into()); }
            b.add_vocabulary(phrase, None).map_err(|e| e.to_string())?;
            Ok(Value::Null)
        }
        "remove" => {
            let phrase = phrase.ok_or("Missing phrase")?;
            for entry in b.list_vocabulary().map_err(|e| e.to_string())? {
                if entry.phrase == phrase { b.remove_vocabulary(&entry.id).map_err(|e| e.to_string())?; }
            }
            Ok(Value::Null)
        }
        _ => Err("Unknown vocabulary action".into()),
    }
}
#[no_mangle]
pub extern "system" fn Java_com_openless_app_OpenLessNative_nativeVocabularyPhrases(mut env: JNIEnv, _class: JClass) -> jstring {
    match HOST.get().ok_or_else(|| "Core not initialized".to_owned()).and_then(|host| clipboard_vocabulary(&host.backend, "list", None)) {
        Ok(value) => export(&mut env, &value.to_string()),
        Err(error) => { let _ = env.throw_new("java/lang/IllegalStateException", error); std::ptr::null_mut() }
    }
}
macro_rules! vocabulary_mutation {
    ($name:ident, $action:literal) => {
        #[no_mangle]
        pub extern "system" fn $name(mut env: JNIEnv, _class: JClass, phrase: JString) {
            let result = text(&mut env, &phrase).and_then(|phrase| {
                let host = HOST.get().ok_or("Core not initialized")?;
                clipboard_vocabulary(&host.backend, $action, Some(phrase))
            });
            if let Err(error) = result { let _ = env.throw_new("java/lang/IllegalStateException", error); }
        }
    };
}
vocabulary_mutation!(Java_com_openless_app_OpenLessNative_nativeAddVocabularyWord, "add");
vocabulary_mutation!(Java_com_openless_app_OpenLessNative_nativeRemoveVocabularyWord, "remove");
#[no_mangle]
pub extern "system" fn Java_com_openless_app_OpenLessNative_nativeAddLearnedVocabulary(
    mut env: JNIEnv,
    _class: JClass,
    _phrase: JString,
) -> jboolean {
    throw(&mut env, "vocabulary learning");
    0
}
#[no_mangle]
pub extern "system" fn Java_com_openless_app_OpenLessNative_nativeResolveVocabularySuggestion(
    mut env: JNIEnv,
    _class: JClass,
    _id: JString,
    _accept: jboolean,
) -> jboolean {
    throw(&mut env, "vocabulary suggestions");
    0
}
#[no_mangle]
pub extern "system" fn Java_com_openless_app_OpenLessNative_nativeObserveVocabularyText(
    mut env: JNIEnv,
    _class: JClass,
    _generation: jlong,
    _text: JString,
) -> jboolean {
    throw(&mut env, "vocabulary observation");
    0
}
#[no_mangle]
pub extern "system" fn Java_com_openless_app_OpenLessNative_nativeVocabularyObservationActive(
    _env: JNIEnv,
    _class: JClass,
    _generation: jlong,
) -> jboolean {
    0
}
#[no_mangle]
pub extern "system" fn Java_com_openless_app_OpenLessNative_nativeVocabularyObservationRemainingMs(
    _env: JNIEnv,
    _class: JClass,
    _generation: jlong,
) -> jlong {
    0
}
#[no_mangle]
pub extern "system" fn Java_com_openless_app_OpenLessNative_nativeCurrentVocabularyObservation(
    _env: JNIEnv,
    _class: JClass,
) -> jlong {
    0
}
#[no_mangle]
pub extern "system" fn Java_com_openless_app_OpenLessNative_nativeStopVocabularyObservation(
    _env: JNIEnv,
    _class: JClass,
    _generation: jlong,
) {
}
#[no_mangle]
pub extern "system" fn Java_com_openless_app_OpenLessNative_nativeExportProviderSettings(
    mut env: JNIEnv,
    _class: JClass,
    _secrets: jboolean,
) -> jstring {
    export(&mut env, &envelope(Err(unavailable("provider export"))))
}
#[no_mangle]
pub extern "system" fn Java_com_openless_app_OpenLessNative_nativeImportProviderSettings(
    mut env: JNIEnv,
    _class: JClass,
    _json: JString,
    _selection: jboolean,
    _secrets: jboolean,
) -> jstring {
    export(&mut env, &envelope(Err(unavailable("provider import"))))
}
#[no_mangle]
pub extern "system" fn Java_com_openless_app_OpenLessNative_nativeExportLocalMigrationBundle(
    mut env: JNIEnv,
    _class: JClass,
    _mode: JString,
    _secrets: jboolean,
    _password: JString,
) -> jstring {
    export(&mut env, &envelope(Err(unavailable("migration export"))))
}
#[no_mangle]
pub extern "system" fn Java_com_openless_app_OpenLessNative_nativeInspectLocalMigrationBundle(
    mut env: JNIEnv,
    _class: JClass,
    _bundle: JString,
) -> jstring {
    export(&mut env, &envelope(Err(unavailable("migration inspect"))))
}
#[no_mangle]
pub extern "system" fn Java_com_openless_app_OpenLessNative_nativePreviewLocalMigrationBundle(
    mut env: JNIEnv,
    _class: JClass,
    _bundle: JString,
    _password: JString,
    _mode: JString,
) -> jstring {
    export(&mut env, &envelope(Err(unavailable("migration preview"))))
}
#[no_mangle]
pub extern "system" fn Java_com_openless_app_OpenLessNative_nativeImportLocalMigrationBundle(
    mut env: JNIEnv,
    _class: JClass,
    _bundle: JString,
    _password: JString,
    _mode: JString,
    _choices: JString,
    _generation: JString,
    _revision: JString,
) -> jstring {
    export(&mut env, &envelope(Err(unavailable("migration import"))))
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn binary_metadata_is_ascii_nul_terminated_and_not_distribution_ready() {
        assert!(HOST_BINARY_METADATA.is_ascii());
        assert_eq!(HOST_BINARY_METADATA.last(), Some(&0));
        assert!(!HOST_BINARY_METADATA[..HOST_BINARY_METADATA.len() - 1].contains(&0));
        assert!(HOST_BINARY_METADATA.starts_with(b"OPENLESS_ANDROID_HOST_META_V1:"));
        let exported = unsafe { std::ffi::CStr::from_ptr(openless_android_host_metadata()) };
        assert_eq!(exported.to_bytes_with_nul(), HOST_BINARY_METADATA);
        let meta = host_metadata();
        assert_eq!(
            meta,
            json!({"schemaVersion":1,"phase":"repository-bootstrap","readyForDistribution":false})
        );
        for status in [
            port_status(),
            native_capabilities(),
            native_capabilities()["portStatus"].clone(),
        ] {
            for key in ["schemaVersion", "phase", "readyForDistribution"] {
                assert_eq!(status[key], meta[key], "metadata drift: {key}");
            }
        }
        assert!(port_status()["recorder"]
            .as_str()
            .unwrap()
            .contains("implemented"));
        assert!(port_status()["textInsertion"]
            .as_str()
            .unwrap()
            .contains("implemented"));
        assert_eq!(port_status()["voiceEdit"], "unsupported");
    }
    #[test]
    fn native_styles_use_core_snapshots_and_preserve_disable_restore_and_archive_validation() {
        use base64::Engine;
        let host = preferences_fixture("style-library");
        let snapshot = || dispatch(&host, "get_native_styles_snapshot", json!({})).unwrap();
        let initial = snapshot();
        let id = initial.as_array().unwrap().iter().find(|p| p["id"] != "builtin.raw").unwrap()["id"].as_str().unwrap().to_owned();
        assert!(dispatch(&host, "get_native_style_detail", json!({"id":id})).unwrap()["examples"].is_array());
        dispatch(&host, "activate_native_style", json!({"id":id})).unwrap();
        let disabled = dispatch(&host, "set_native_style_enabled", json!({"id":id,"enabled":false})).unwrap();
        let pack = disabled.as_array().unwrap().iter().find(|p| p["id"] == id).unwrap();
        assert_eq!(pack["enabled"], false); assert_eq!(pack["active"], false);
        assert!(disabled.as_array().unwrap().iter().any(|p| p["active"] == true && p["enabled"] == true));
        dispatch(&host, "set_native_style_enabled", json!({"id":id,"enabled":true})).unwrap();
        dispatch(&host, "activate_native_style", json!({"id":id})).unwrap();
        assert_eq!(dispatch(&host, "get_native_style_detail", json!({"id":id})).unwrap()["active"], true);
        assert!(dispatch(&host, "set_native_style_enabled", json!({"id":id,"enabled":"false"})).is_err());
        assert!(dispatch(&host, "remove_native_style_pack", json!({"id":"builtin.raw"})).is_err());
        dispatch(&host, "reset_native_style_pack", json!({"id":id})).unwrap();
        let before = snapshot();
        for bytes in [b"not a zip".as_slice(), b"PK\x03\x04".as_slice()] {
            assert!(dispatch(&host, "import_native_style_pack", json!({"archiveBase64":base64::engine::general_purpose::STANDARD.encode(bytes)})).is_err());
        }
        assert_eq!(snapshot(), before);
        let archive = host.backend.export_style_pack_bytes(&id).unwrap();
        let imported = dispatch(&host, "import_native_style_pack", json!({"archiveBase64":base64::engine::general_purpose::STANDARD.encode(archive)})).unwrap();
        let imported_id = imported["pack"]["id"].as_str().unwrap();
        assert_eq!(imported["pack"]["kind"], "imported");
        assert!(dispatch(&host, "reset_native_style_pack", json!({"id":imported_id})).is_err());
        dispatch(&host, "remove_native_style_pack", json!({"id":imported_id})).unwrap();
        assert_eq!(snapshot().as_array().unwrap().len(), before.as_array().unwrap().len());
        assert_eq!(host_metadata()["readyForDistribution"], false);
        close_preferences_fixture(host);
    }
    #[test]
    fn unknown_commands_are_not_success() {
        let out: Value =
            serde_json::from_str(&guarded(|| Err(unavailable("start_dictation")))).unwrap();
        assert_eq!(out["ok"], false);
        assert!(out.get("value").is_none());
    }
    #[test]
    fn panic_is_contained() {
        let out: Value = serde_json::from_str(&guarded(|| panic!("fixture"))).unwrap();
        assert_eq!(out["ok"], false);
        assert_eq!(out["error"], "native operation failed unexpectedly");
    }
    #[test]
    fn main_capture_capability_keeps_distribution_closed_and_overlay_android_only() {
        let caps = capabilities();
        assert_eq!(caps.supports_overlay, cfg!(target_os = "android"));
        assert!(caps.supports_in_app_dictation);
        assert_eq!(host_metadata()["readyForDistribution"], false);
        assert_eq!(caps.supports_local_asr, cfg!(all(target_os = "android", target_arch = "aarch64")));
    }
    fn preferences_fixture(label: &str) -> Arc<Host> {
        let path = std::env::temp_dir().join(format!(
            "android-host-pref-test-{}-{}-{}",
            label,
            std::process::id(),
            std::time::SystemTime::now()
                .duration_since(std::time::UNIX_EPOCH)
                .unwrap()
                .as_nanos()
        ));
        build(path).unwrap()
    }
    fn close_preferences_fixture(host: Arc<Host>) {
        host.runtime.block_on(host.backend.shutdown()).unwrap();
        let path = host.data.clone();
        drop(host);
        assert!(path.is_absolute());
        assert_eq!(path.parent(), Some(std::env::temp_dir().as_path()));
        assert!(!path.is_symlink());
        assert!(path
            .file_name()
            .unwrap()
            .to_string_lossy()
            .starts_with("android-host-pref-test-"));
        std::fs::remove_dir_all(path).unwrap();
    }
    #[test]
    fn account_sync_exports_reject_missing_proofs_without_mutating_preferences() {
        let host = preferences_fixture("account-sync-exports");
        let before = host.backend.get_preferences();
        let ports = native_capabilities().to_string();
        for command in account_sync::COMMANDS {
            assert!(ports.contains(command), "missing capability {command}");
        }
        for (command, args) in [
            ("cloud_sync_e2ee_create", json!({"password":"never-echo-this"})),
            ("cloud_sync_e2ee_unlock", json!({"password":"never-echo-this"})),
            ("cloud_sync_e2ee_change_password", json!({})),
            ("cloud_sync_e2ee_apply_restore", json!({"mode":"merge"})),
            ("cloud_sync_e2ee_preview_restore", json!({})),
            ("cloud_sync_e2ee_delete_remote", json!({"confirmed":true})),
            ("cloud_sync_e2ee_set_enabled", json!({"enabled":"true"})),
            ("cloud_sync_e2ee_cancel", json!({})),
            ("cloud_sync_e2ee_prepare_enable", json!({})),
            ("cloud_sync_e2ee_configure_server", json!({"origin":false,"token":""})),
            ("cloud_sync_e2ee_configure_server", json!({"origin":null,"token":false})),
        ] {
            let error = dispatch(&host, command, args).unwrap_err();
            assert!(!error.contains("never-echo-this"));
            assert!(!error.contains("has not been ported"));
        }
        assert_eq!(serde_json::to_value(before).unwrap(), serde_json::to_value(host.backend.get_preferences()).unwrap());
        // Desktop host tests have no Java Keystore; reaching Core must fail closed,
        // not claim this is an unported command or invent a locked success.
        if let Err(error) = dispatch(&host, "cloud_sync_e2ee_lock", json!({})) {
            assert!(!error.contains("has not been ported"));
        }
        assert!(!host.backend.cloud_sync_e2ee_status().unwrap().enabled);
        close_preferences_fixture(host);
    }
    #[test]
    fn backup_metadata_capability_respects_cores_explicit_protocol_consent_gate() {
        use openless_core::cloud_sync_e2ee::{AuthState, CONSENT_VERSION};
        let host = preferences_fixture("backup-consent-gate");
        let mut status = host.backend.cloud_sync_e2ee_status().unwrap();
        status.auth_state = AuthState::SignedIn;
        for consent in [None, Some(""), Some(CONSENT_VERSION)] {
            status.consent_version = consent.map(String::from);
            assert_eq!(account_sync_status(status.clone())["canCheckBackupMetadata"], false);
        }
        status.consent_version = Some("legacy-metadata-consent".into());
        assert_eq!(account_sync_status(status.clone())["canCheckBackupMetadata"], true);
        status.auth_state = AuthState::SignedOut;
        assert_eq!(account_sync_status(status)["canCheckBackupMetadata"], false);
        assert_eq!(host.backend.cloud_sync_e2ee_status().unwrap().enabled, false);
        close_preferences_fixture(host);
    }
    #[test]
    fn dispatcher_concurrent_readers_and_two_writers_return_coherent_pairs() {
        use std::sync::{
            atomic::{AtomicUsize, Ordering},
            Barrier,
        };
        const WRITES_PER_WORKER: usize = 64;
        struct Finished(Arc<AtomicUsize>);
        impl Drop for Finished {
            fn drop(&mut self) {
                self.0.fetch_add(1, Ordering::Release);
            }
        }
        let host = preferences_fixture("pairs");
        let initial = dispatch(&host, "get_settings_snapshot", json!({})).unwrap();
        let initial_revision = initial["revision"].as_u64().unwrap();
        let initial_recording = initial["preferences"]["recordAudioForDebug"]
            .as_bool()
            .unwrap();
        let expected_value =
            move |revision: u64| initial_recording ^ ((revision - initial_revision) % 2 == 1);
        let ready = Arc::new(Barrier::new(6));
        let finished = Arc::new(AtomicUsize::new(0));
        std::thread::scope(|scope| {
            for _ in 0..2 {
                let host = host.clone();
                let ready = ready.clone();
                let finished = finished.clone();
                scope.spawn(move || {
                    let _finished = Finished(finished);
                    ready.wait();
                    let mut committed = 0;
                    while committed < WRITES_PER_WORKER {
                        let current = dispatch(&host, "get_settings_snapshot", json!({})).unwrap();
                        let revision = current["revision"].as_u64().unwrap();
                        let result = dispatch(
                            &host,
                            "update_setting_fields",
                            json!({
                                "edits":{"/recordAudioForDebug":expected_value(revision+1)},
                                "expectedRevision":revision
                            }),
                        );
                        match result {
                            Ok(result) => {
                                let returned = result["revision"].as_u64().unwrap();
                                assert_eq!(
                                    returned,
                                    revision + 1,
                                    "response revision must belong to THIS transaction"
                                );
                                assert_eq!(
                                    result["preferences"]["recordAudioForDebug"],
                                    expected_value(returned)
                                );
                                committed += 1;
                            }
                            Err(_) => {
                                let latest =
                                    dispatch(&host, "get_settings_snapshot", json!({})).unwrap();
                                assert!(latest["revision"].as_u64().unwrap() > revision);
                            }
                        }
                        std::thread::yield_now();
                    }
                });
            }
            for _ in 0..4 {
                let host = host.clone();
                let ready = ready.clone();
                let finished = finished.clone();
                scope.spawn(move || {
                    ready.wait();
                    let mut reads = 0;
                    while finished.load(Ordering::Acquire) < 2 || reads < 1000 {
                        let snapshot = dispatch(&host, "get_settings_snapshot", json!({})).unwrap();
                        let revision = snapshot["revision"].as_u64().unwrap();
                        assert_eq!(
                            snapshot["preferences"]["recordAudioForDebug"],
                            expected_value(revision),
                            "reader observed a mixed prefs/revision identity"
                        );
                        if reads % 16 == 0 {
                            let startup =
                                dispatch(&host, "get_startup_snapshot", json!({})).unwrap();
                            let revision =
                                startup["backend"]["preferencesRevision"].as_u64().unwrap();
                            assert_eq!(
                                startup["preferences"]["recordAudioForDebug"],
                                expected_value(revision)
                            );
                        }
                        reads += 1;
                        std::thread::yield_now();
                    }
                });
            }
        });
        let final_state = dispatch(&host, "get_settings_snapshot", json!({})).unwrap();
        assert_eq!(
            final_state["revision"],
            initial_revision + 2 * WRITES_PER_WORKER as u64
        );
        assert_eq!(
            final_state["preferences"]["recordAudioForDebug"],
            initial_recording
        );
        close_preferences_fixture(host);
    }
    #[test]
    fn history_count_and_audio_duration_are_independent_persisted_cas_fields() {
        let host = preferences_fixture("retention-count");
        let before = dispatch(&host, "get_settings_snapshot", json!({})).unwrap();
        let revision = before["revision"].as_u64().unwrap();
        for value in [json!(0), json!(4), json!(201), json!("20"), json!(true)] {
            assert!(dispatch(&host, "update_setting_fields", json!({"edits":{"/historyMaxEntries":value},"expectedRevision":revision})).is_err());
        }
        let saved = dispatch(&host, "update_setting_fields", json!({"edits":{"/historyMaxEntries":25,"/historyRetentionDays":14,"/recordAudioForDebug":true},"expectedRevision":revision})).unwrap();
        assert_eq!(saved["preferences"]["historyMaxEntries"], 25);
        assert_eq!(saved["preferences"]["historyRetentionDays"], 14);
        assert!(dispatch(&host, "update_setting_fields", json!({"edits":{"/historyMaxEntries":30},"expectedRevision":revision})).is_err());
        assert_eq!(saved, dispatch(&host, "get_settings_snapshot", json!({})).unwrap());
        let data = host.data.clone();
        host.runtime.block_on(host.backend.shutdown()).unwrap();
        drop(host);
        let reopened = build(data).unwrap();
        let persisted = dispatch(&reopened, "get_settings_snapshot", json!({})).unwrap();
        assert_eq!(persisted["preferences"]["historyMaxEntries"], 25);
        assert_eq!(persisted["preferences"]["historyRetentionDays"], 14);
        close_preferences_fixture(reopened);
    }
    #[test]
    fn dispatcher_competing_cas_writers_return_only_their_committed_outcome() {
        use std::sync::Barrier;
        let host = preferences_fixture("cas");
        for round in 0..32 {
            let revision = dispatch(&host, "get_settings_snapshot", json!({})).unwrap()["revision"]
                .as_u64()
                .unwrap();
            let start = Arc::new(Barrier::new(2));
            let outcomes = std::thread::scope(|scope| {
                let mut handles = Vec::new();
                for writer in 0..2 {
                    let host = host.clone();
                    let start = start.clone();
                    handles.push(scope.spawn(move || {
                        let days=10+2*round+writer;
                        start.wait();
                        (days,dispatch(&host,"update_setting_fields",json!({"edits":{"/historyRetentionDays":days},"expectedRevision":revision})))
                    }));
                }
                handles
                    .into_iter()
                    .map(|h| h.join().unwrap())
                    .collect::<Vec<_>>()
            });
            let successes = outcomes
                .iter()
                .filter(|(_, v)| v.is_ok())
                .collect::<Vec<_>>();
            assert_eq!(
                successes.len(),
                1,
                "exactly one competing writer may commit"
            );
            let (days, result) = successes[0];
            let result = result.as_ref().unwrap();
            assert_eq!(result["revision"], revision + 1);
            assert_eq!(result["preferences"]["historyRetentionDays"], *days);
            let read = dispatch(&host, "get_settings_snapshot", json!({})).unwrap();
            assert_eq!(read, *result);
        }
        close_preferences_fixture(host);
    }
    #[test]
    fn native_speech_dispatch_uses_one_admission_and_retains_local_on_unconfigured_provider() {
        let host = preferences_fixture("speech-final");
        let created = dispatch(&host, "ime_speech_create", json!({"generation":41})).unwrap();
        let handle = created["handle"].as_str().unwrap();
        let final_frame: Value =
            serde_json::from_str(&openless_core::ime_live_host::native_live_call(
                "speech_final",
                handle,
                r#"{"text":"本地草稿"}"#,
            ))
            .unwrap();
        assert_eq!(final_frame["text"], "本地草稿");
        let result = dispatch(&host, "ime_speech_polish", json!({"handle":handle})).unwrap();
        assert_eq!(result["settled"], true);
        assert_eq!(result["target"], "本地草稿");
        assert!(dispatch(&host, "ime_speech_polish", json!({"handle":handle})).is_err());
        openless_core::ime_live_host::native_live_call("speech_destroy", handle, "{}");
        close_preferences_fixture(host);
    }
    #[test]
    fn preferences_gate_does_not_cover_provider_or_capability_reads() {
        let host = preferences_fixture("narrow");
        {
            let _preferences = host.preferences_command_gate.lock().unwrap();
            assert!(dispatch(&host, "get_native_capabilities", json!({})).is_ok());
            assert!(
                dispatch(&host, "list_provider_descriptors", json!({"kind":"llm"}))
                    .unwrap()
                    .is_array()
            );
            assert!(dispatch(&host, "list_channels", json!({"kind":"llm"}))
                .unwrap()["items"]
                .is_array());
            assert!(dispatch(&host, "list_local_models", json!({}))
                .unwrap()
                .is_array());
        }
        close_preferences_fixture(host);
    }

    #[test]
    fn native_translation_keeps_the_real_single_target_and_rejects_stale_or_invalid_writes() {
        let host = preferences_fixture("native-translation");
        let config = dispatch(&host, "get_native_translation_config", json!({})).unwrap();
        assert_eq!(config["writable"], true);
        assert!(config["catalog"].as_array().unwrap().iter().any(|item| item["nativeName"] == "日本語"));
        let rev = config["revision"].as_u64().unwrap();
        let write = |revision, target| dispatch(&host, "update_setting_fields",
            json!({"edits": {"/translationTargetLanguage":target}, "expectedRevision":revision}));
        assert!(write(rev, "ja").is_err(), "write canonical labels, not aliases");
        let saved = write(rev, "日本語").unwrap();
        let current = dispatch(&host, "get_native_translation_config", json!({})).unwrap();
        assert_eq!(current["targetLanguage"], "日本語");
        assert_eq!(current["revision"], saved["revision"]);
        assert!(write(rev, "English").is_err());
        assert_eq!(write(saved["revision"].as_u64().unwrap(), "").unwrap()["preferences"]["translationTargetLanguage"], "");
        close_preferences_fixture(host);
    }

    #[test]
    fn clipboard_vocabulary_uses_core_and_removes_by_exact_phrase() {
        let host = preferences_fixture("clipboard-vocabulary");
        let b = &host.backend;
        clipboard_vocabulary(b, "add", Some("Exact phrase".into())).unwrap();
        clipboard_vocabulary(b, "add", Some("Exact phrase extra".into())).unwrap();
        assert_eq!(clipboard_vocabulary(b, "list", None).unwrap().as_array().unwrap().len(), 2);
        clipboard_vocabulary(b, "remove", Some("Exact phrase".into())).unwrap();
        assert_eq!(clipboard_vocabulary(b, "list", None).unwrap(), json!(["Exact phrase extra"]));
        assert!(clipboard_vocabulary(b, "add", Some("".into())).is_err());
        close_preferences_fixture(host);
    }
    #[test]
    fn native_privacy_and_polish_settings_are_validated_revisioned_and_persisted() {
        let host = preferences_fixture("privacy-polish");
        let before = dispatch(&host, "get_settings_snapshot", json!({})).unwrap();
        let rev = before["revision"].as_u64().unwrap();
        for (key, invalid) in [("/cursorContextEnabled", json!(1)), ("/polishStrategyEnabled", json!("true")),
            ("/polishSkipMaxChars", json!(51)), ("/polishSkipMaxChars", json!(-1)),
            ("/polishContextWindowMinutes", json!(61)), ("/polishContextWindowMinutes", json!(1.5))] {
            assert!(dispatch(&host, "update_setting_fields", json!({"edits":{key:invalid},"expectedRevision":rev})).is_err());
        }
        let edits = json!({"/cursorContextEnabled":false,"/polishSkipMaxChars":8,"/polishContextWindowMinutes":17,"/polishStrategyEnabled":true});
        let saved = dispatch(&host, "update_setting_fields", json!({"edits":edits,"expectedRevision":rev})).unwrap();
        for (key, value) in edits.as_object().unwrap() { assert_eq!(&saved["preferences"][&key[1..]], value); }
        assert!(dispatch(&host, "update_setting_fields", json!({"edits":edits,"expectedRevision":rev})).is_err());
        let data = host.data.clone();
        host.runtime.block_on(host.backend.shutdown()).unwrap();
        drop(host);
        let reopened = build(data).unwrap();
        let persisted = dispatch(&reopened, "get_settings_snapshot", json!({})).unwrap();
        for (key, value) in edits.as_object().unwrap() { assert_eq!(&persisted["preferences"][&key[1..]], value); }
        close_preferences_fixture(reopened);
    }
    #[test]
    fn native_vocabulary_pages_filter_by_core_marker_before_offsets() {
        let host = preferences_fixture("native-vocabulary");
        for (phrase, note) in [("Term one", ""), ("Term two", openless_core::shared_types::LEARNED_VOCAB_NOTE),
            ("Term three", openless_core::shared_types::LEARNED_VOCAB_NOTE)] {
            dispatch(&host, "add_vocab", json!({"phrase":phrase,"note":note})).unwrap();
        }
        let page = |source, offset| dispatch(&host, "get_native_vocabulary_page", json!({"source":source,"offset":offset,"limit":1}));
        let first = page("learned", 0).unwrap();
        let second = page("learned", 1).unwrap();
        assert_eq!(first["total"], 2);
        assert_eq!(second["items"][0]["source"], "learned");
        assert_ne!(first["items"][0]["id"], second["items"][0]["id"]);
        assert_eq!(page("manual", 0).unwrap()["items"][0]["phrase"], "Term one");
        assert!(page("unknown", 0).is_err());
        close_preferences_fixture(host);
    }

    #[test]
    fn dictionary_note_edit_is_atomic_preserves_identity_and_searches_notes_before_pagination() {
        let host = preferences_fixture("vocab-notes");
        let row = dispatch(&host, "add_vocab", json!({"phrase":"Term one","note":"old note"})).unwrap();
        let id = row["id"].as_str().unwrap();
        dispatch(&host,"set_vocab_enabled", json!({"id":id,"enabled":false})).unwrap();
        dispatch(&host, "update_native_vocabulary_entry", json!({"id":id,"phrase":"Term renamed","note":"needle note"})).unwrap();
        let result = dispatch(&host, "get_native_vocabulary_page", json!({"source":"all","offset":0,"limit":50,"query":"NEEDLE"})).unwrap();
        assert_eq!(result["total"], 1);
        assert_eq!(result["items"][0]["id"], id);
        assert_eq!(result["items"][0]["enabled"], false);
        dispatch(&host,"add_vocab",json!({"phrase":"Existing","note":""})).unwrap();
        assert!(dispatch(&host,"update_native_vocabulary_entry",json!({"id":id,"phrase":"Existing","note":"must not replace"})).is_err());
        let rows = host.backend.list_vocabulary().unwrap();
        assert_eq!(rows.iter().find(|entry|entry.id == id).unwrap().note.as_deref(), Some("needle note"));
        close_preferences_fixture(host);
    }

    #[test]
    fn history_delete_rejects_path_input_and_only_removes_owned_archive_names() {
        let host = preferences_fixture("history-delete");
        let id = openless_core::SessionId::new().to_string();
        let folder = host.data.join("recordings");
        std::fs::create_dir_all(&folder).unwrap();
        let archive = folder.join(format!("{id}.wav"));
        std::fs::write(&archive, b"test-owned archive").unwrap();
        let neighbor = folder.join("unrelated.wav");
        std::fs::write(&neighbor,b"keep").unwrap();
        assert!(dispatch(&host,"delete_native_history_entry",json!({"id":"../unrelated"})).is_err());
        assert!(archive.exists());
        let reply = dispatch(&host,"delete_native_history_entry",json!({"id":id})).unwrap();
        assert_eq!(reply["recordingFilesRemoved"], true);
        assert!(!archive.exists());
        assert!(neighbor.exists());
        close_preferences_fixture(host);
    }

    #[test]
    fn android_audio_controls_persist_validate_and_drive_core_dsp() {
        let host = preferences_fixture("audio-enhancement");
        let initial = dispatch(&host, "get_settings_snapshot", json!({})).unwrap();
        let revision = initial["revision"].as_u64().unwrap();
        let edits = json!({"/audioEnhancementEnabled":true,"/audioDsp/noiseReduction":"off",
            "/audioDsp/agcEnabled":false,"/audioDsp/dereverbLevel":35});
        let saved = dispatch(&host, "update_setting_fields", json!({"expectedRevision":revision,"edits":edits})).unwrap();
        assert_eq!(saved["preferences"]["audioDsp"]["dereverbLevel"], 35);
        assert!(dispatch(&host, "update_setting_fields", json!({"expectedRevision":revision,"edits":{"/audioEnhancementEnabled":false}})).is_err());
        let revision = saved["revision"].as_u64().unwrap();
        for invalid in [json!({"/audioEnhancementEnabled":"true"}), json!({"/audioDsp/agcEnabled":1}),
            json!({"/audioDsp/dereverbLevel":101}), json!({"/audioDsp/dereverbLevel":-1}),
            json!({"/audioDsp/dereverbLevel":1.5}), json!({"/audioDsp/noiseReduction":"unknown"})] {
            assert!(dispatch(&host, "update_setting_fields", json!({"expectedRevision":revision,"edits":invalid})).is_err());
        }
        let path = host.data.clone();
        host.runtime.block_on(host.backend.shutdown()).unwrap();
        drop(host);
        let host = build(path).unwrap();
        let prefs = host.backend.get_preferences();
        assert!(prefs.audio_enhancement_enabled);
        assert_eq!(prefs.audio_dsp.noise_reduction, openless_core::NoiseReduction::Off);
        assert!(!prefs.audio_dsp.agc_enabled);
        assert_eq!(prefs.audio_dsp.dereverb_level, 35);
        let input: Vec<f32> = (0..48_000).map(|i| (i as f32 * 0.073).sin() * 0.02).collect();
        let render = |enhancement, dsp| {
            let mut processor = openless_core::AudioProcessor::new(openless_core::AudioProcessingConfig {
                enhancement_enabled: enhancement, echo_cancellation_enabled: false, dsp,
            });
            let mut output = Vec::new();
            for block in input.chunks(480) {
                if let Some(chunk) = processor.process(block, 1, 48_000) { output.extend(chunk.pcm_i16_le); }
            }
            if let Some(chunk) = processor.finish() { output.extend(chunk.pcm_i16_le); }
            output
        };
        let dereverb = render(true, prefs.audio_dsp);
        let mut plain = prefs.audio_dsp; plain.dereverb_level = 0;
        let dry = render(true, plain);
        assert_eq!(dereverb.len(), dry.len());
        assert_ne!(dereverb, dry, "dereverb must change actual PCM");
        let mut agc = plain; agc.agc_enabled = true;
        assert_ne!(render(true, agc), dry, "volume leveling must change actual PCM");
        assert_eq!(render(false, prefs.audio_dsp), render(false, agc), "master off bypasses all DSP");
        let mut noise = plain; noise.noise_reduction = openless_core::NoiseReduction::Rnnoise;
        assert_ne!(render(true, noise), dry, "noise reduction must change actual PCM");
        close_preferences_fixture(host);
    }

    #[test]
    fn core_reads_existing_history_without_changing_its_format() {
        let path = std::env::temp_dir().join(format!(
            "android-host-test-{}-{}",
            std::process::id(),
            std::time::SystemTime::now()
                .duration_since(std::time::UNIX_EPOCH)
                .unwrap()
                .as_nanos()
        ));
        let host = build(path.clone()).unwrap();
        let value = dispatch(&host, "get_settings_snapshot", json!({})).unwrap();
        assert!(value["preferences"].is_object());
        for command in ["get_host_port_status", "get_native_capabilities"] {
            let actual = dispatch(&host, command, json!({})).unwrap();
            for key in ["schemaVersion", "phase", "readyForDistribution"] {
                assert_eq!(
                    actual[key],
                    host_metadata()[key],
                    "dispatcher metadata drift"
                );
            }
            assert_eq!(actual["readyForDistribution"], false);
        }
        assert!(dispatch(&host, "list_history", json!({}))
            .unwrap()
            .is_array());
        assert!(dispatch(&host, "start_dictation", json!({})).is_err());
        let word = dispatch(
            &host,
            "add_vocab",
            json!({"phrase":"fixture-only","note":"test"}),
        )
        .unwrap();
        let id = word["id"].as_str().unwrap();
        dispatch(
            &host,
            "update_vocab",
            json!({"id":id,"phrase":"fixture-updated"}),
        )
        .unwrap();
        dispatch(&host, "set_vocab_enabled", json!({"id":id,"enabled":false})).unwrap();
        assert_eq!(
            dispatch(&host, "list_vocab", json!({})).unwrap()[0]["enabled"],
            false
        );
        dispatch(&host, "remove_vocab", json!({"id":id})).unwrap();
        assert!(dispatch(&host, "list_vocab", json!({}))
            .unwrap()
            .as_array()
            .unwrap()
            .is_empty());
        let rev = host.backend.snapshot().preferences_revision;
        dispatch(
            &host,
            "update_setting_fields",
            json!({"edits":{"/themeMode":"light"},"expectedRevision":rev}),
        )
        .unwrap();
        assert_eq!(
            dispatch(&host, "get_settings", json!({})).unwrap()["themeMode"],
            "light"
        );
        assert!(dispatch(
            &host,
            "update_setting_fields",
            json!({"edits":{"/androidOverlayTrigger":"invalid"},"expectedRevision":rev})
        )
        .is_err());
        assert!(
            dispatch(
                &host,
                "update_setting_fields",
                json!({"edits":{"/themeMode":"dark"},"expectedRevision":rev})
            )
            .is_err(),
            "stale CAS must not save"
        );
        assert_eq!(
            dispatch(&host, "get_settings", json!({})).unwrap()["themeMode"],
            "light"
        );
        assert!(dispatch(&host, "get_history_count", json!({}))
            .unwrap()
            .is_u64());
        assert!(dispatch(&host, "get_activity_stats", json!({}))
            .unwrap()
            .is_array());
        host.runtime.block_on(host.backend.shutdown()).unwrap();
        drop(host);
        assert!(path
            .file_name()
            .unwrap()
            .to_string_lossy()
            .starts_with("android-host-test-"));
        std::fs::remove_dir_all(path).unwrap();
    }
}
