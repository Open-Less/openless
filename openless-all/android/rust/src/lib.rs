#[path = "../../../app/hosts/profiles/mod.rs"]
pub mod host_profiles;
use host_profiles::HostProfileFactories as _;
pub mod asr;
pub mod audio;
pub mod capture_host;
pub mod capture_lease;
mod context;
mod credentials;
mod host_graph;
pub mod ime_actor;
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

struct Host {
    runtime: Arc<tokio::runtime::Runtime>,
    backend: Arc<OpenLessBackend>,
    data: PathBuf,
    preferences_command_gate: Mutex<()>,
    capture: Arc<capture_host::CaptureHost>,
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
fn unavailable(feature: &str) -> String {
    format!(
        "Unsupported: standalone Android {feature} has not been ported; operation not performed"
    )
}
fn capabilities() -> openless_core::PlatformCapabilities {
    let mut caps = openless_core::PlatformCapabilities::default();
    caps.platform = "android".into();
    caps.supports_in_app_dictation = true;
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
    runtime
        .block_on(graph.backend.start())
        .map_err(|e| e.to_string())?;
    Ok(Arc::new(Host {
        runtime,
        backend: graph.backend,
        data,
        capture: graph.capture,
        preferences_command_gate: Mutex::new(()),
    }))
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
    "list_vocab",
    "add_vocab",
    "remove_vocab",
    "update_vocab",
    "set_vocab_enabled",
    "list_correction_rules",
    "list_style_packs",
    "list_channels",
    "list_provider_descriptors",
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
];
#[cfg(test)]
const INTERNAL_CAPTURE_COMMANDS: &[&str] = &[
    "capture_finish",
    "capture_cloud",
    "capture_previous_style",
];
fn port_status() -> Value {
    let mut status = host_metadata();
    let ports = json!({"repositories":"native-core-existing-format","credentials":"v2-status-and-verified-mutations; activation/legacy/restore unavailable","recorder":"native-audio-adapter-and-session-identity-implemented; device-untested","localAsr":"native-provider-graph-partial; readiness-and-device-untested","textInsertion":"strict-captured-insertion-implemented; device-untested","overlayControl":"native-owner-and-gesture-path-implemented; distribution-gated; device-untested","voiceEdit":"unsupported","providerNetwork":"metadata-and-credential-status-only; provider-runtime-partial","migration":"partial-native-main-ui; legacy-UI-resources-retained"});
    status
        .as_object_mut()
        .expect("metadata object")
        .extend(ports.as_object().expect("ports object").clone());
    status
}
fn native_capabilities() -> Value {
    let mut status = host_metadata();
    let capabilities = json!({"contractVersion":openless_core::BACKEND_CONTRACT_VERSION,"platform":capabilities(),"supportedCommands":SUPPORTED,"writableSettingFields":["/themeMode","/historyRetentionDays","/recordAudioForDebug"],"portStatus":port_status()});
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
            let (source, control) = openless_core::ime_sixteen::runtime::claim_provider(handle)?;
            let result = host
                .runtime
                .block_on(b.services().auxiliary.ime_speech_controlled(source, Some(control)));
            openless_core::ime_sixteen::runtime::finish_polish(handle, result.as_deref().ok())?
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
        "get_history_count" => json!(b.list_history().map_err(|e| e.to_string())?.len()),
        "get_activity_stats" => json!(b.list_activity().map_err(|e| e.to_string())?),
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
                        "/themeMode" | "/historyRetentionDays" | "/recordAudioForDebug"
                    )
                })
            {
                return Err(unavailable("requested setting runtime effects"));
            }
            let revision = args["expectedRevision"]
                .as_u64()
                .ok_or("expectedRevision is required")?;
            let _preferences = host
                .preferences_command_gate
                .lock()
                .map_err(|_| "preferences command gate poisoned")?;
            let prefs = openless_core::preference_patch::patch_preferences_with_profile(
                &b.get_preferences(),
                &edits,
                b.platform_profile(),
            )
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
        "list_channels" => json!(host
            .runtime
            .block_on(
                b.list_channels(
                    openless_core::ChannelKind::parse(required(&args, "kind")?)
                        .map_err(|e| e.to_string())?
                )
            )
            .map_err(|e| e.to_string())?),
        "list_provider_descriptors" => {
            let kind = match required(&args, "kind")? {
                "asr" => openless_core::ProviderKind::Asr,
                "llm" => openless_core::ProviderKind::Llm,
                "omni" => openless_core::ProviderKind::Omni,
                _ => return Err("invalid provider kind".into()),
            };
            json!(openless_core::provider_rules::provider_descriptors(kind))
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
    Java_com_openless_app_OpenLessNative_nativeAddVocabularyWord,
    Java_com_openless_app_OpenLessNative_nativeRemoveVocabularyWord,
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
    Java_com_openless_app_OpenLessNative_nativeCorrectionRulePatterns,
    Java_com_openless_app_OpenLessNative_nativeVocabularyPhrases
);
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
pub extern "system" fn Java_com_openless_app_OpenLessNative_nativeEnsureMainWebviewWindow(
    mut env: JNIEnv,
    _class: JClass,
) -> jboolean {
    throw(&mut env, "WebView removed; use native Activity routing");
    0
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
    fn main_capture_capability_does_not_pretend_overlay_or_distribution_ready() {
        let caps = capabilities();
        assert!(!caps.supports_overlay);
        assert!(caps.supports_in_app_dictation);
        assert_eq!(host_metadata()["readyForDistribution"], false);
        assert!(!caps.supports_local_asr);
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
                .unwrap()
                .is_array());
        }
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
            json!({"edits":{"/androidOverlayTrigger":"always"},"expectedRevision":rev})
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

    #[test]
    fn dispatch_commands_match_declared_command_tables() {
        use std::collections::BTreeSet;
        let src = include_str!("lib.rs");
        let dispatch_start = src
            .find("fn dispatch(")
            .expect("dispatch function exists");
        let match_start = src[dispatch_start..]
            .find("Ok(match command {")
            .expect("match command exists")
            + dispatch_start;
        let match_end = src[match_start..]
            .find("_ => return Err(unavailable(")
            .expect("outer dispatch wildcard arm exists")
            + match_start;
        let body = &src[match_start..match_end];
        let mut matched = BTreeSet::new();
        for line in body.lines() {
            // Outer `match command` arms are indented by 8 spaces.
            if let Some(rest) = line.strip_prefix("        \"") {
                if let Some((lhs, _)) = rest.split_once("=>") {
                    for part in format!("\"{lhs}").split('|') {
                        let token = part.trim();
                        if let Some(name) = token.strip_prefix('"').and_then(|s| s.strip_suffix('"'))
                        {
                            matched.insert(name.to_owned());
                        }
                    }
                }
            }
        }
        let declared: BTreeSet<String> = SUPPORTED
            .iter()
            .chain(INTERNAL_CAPTURE_COMMANDS.iter())
            .map(|s| (*s).to_owned())
            .collect();
        assert_eq!(
            matched, declared,
            "dispatch() command arms must stay synchronized with SUPPORTED + INTERNAL_CAPTURE_COMMANDS"
        );
    }
}
