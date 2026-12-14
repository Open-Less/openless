#[path = "../../../app/hosts/profiles/mod.rs"]
pub mod host_profiles;
use host_profiles::HostProfileFactories as _;
mod credentials;
mod history;
mod self_test;
mod siwc;
mod voice_configuration;
use openless_core::{BackendConfig, BackendDependencies, OpenLessBackend};
use serde_json::{json, Value};
use std::{
    ffi::{CStr, CString},
    os::raw::c_char,
    path::PathBuf,
    sync::{Arc, Mutex, OnceLock},
};

#[derive(Clone)]
struct Host {
    runtime: Arc<tokio::runtime::Runtime>,
    backend: Arc<OpenLessBackend>,
    credentials: std::sync::Arc<credentials::HarmonyCredentials>,
}
static HOST: OnceLock<Mutex<Host>> = OnceLock::new();
static INIT_LOCK: Mutex<()> = Mutex::new(());
static VOICE_CONTROL: Mutex<()> = Mutex::new(());
fn capabilities() -> openless_core::shared_types::PlatformCapabilities {
    openless_core::shared_types::PlatformCapabilities {
        platform: "harmony".into(),
        supports_ime_input: true,
        supports_overlay: false,
        supports_desktop_hotkey: false,
        supports_tray: false,
        supports_local_asr: false,
        supports_local_qwen3_mlx: false,
        supports_in_app_dictation: true,
        supports_auto_update: false,
        supports_voice_edit: false,
    }
}
/// Harmony selects its policies; Core never infers OHOS from the build target.
#[path = "../../../app/hosts/filesystem.rs"]
mod filesystem;

fn platform_profile() -> openless_core::PlatformProfile {
    openless_core::PlatformProfile::harmony().with_capabilities(capabilities())
}
fn response(result: Result<Value, String>) -> *mut c_char {
    let value = match result {
        Ok(value) => json!({"ok":true,"value":value}),
        Err(error) => json!({"ok":false,"error":error}),
    };
    CString::new(value.to_string())
        .unwrap_or_else(|_| {
            CString::new(r#"{"ok":false,"error":"native response encoding failed"}"#)
                .expect("static JSON has no interior NUL")
        })
        .into_raw()
}
unsafe fn text(ptr: *const c_char) -> Result<String, String> {
    if ptr.is_null() {
        return Err("null argument".into());
    }
    CStr::from_ptr(ptr)
        .to_str()
        .map(str::to_owned)
        .map_err(|e| e.to_string())
}
/// # Safety
/// `data` and `cache` must point to valid NUL-terminated strings for this call.
#[no_mangle]
pub unsafe extern "C" fn openless_init(data: *const c_char, cache: *const c_char) -> *mut c_char {
    filesystem::install();
    response(
        std::panic::catch_unwind(|| {
            let _init = INIT_LOCK
                .lock()
                .map_err(|_| "initialization lock poisoned".to_string())?;
            if HOST.get().is_some() {
                return Ok(json!(true));
            }
            let data = PathBuf::from(text(data)?);
            let cache = PathBuf::from(text(cache)?);
            std::fs::create_dir_all(&data).map_err(|e| e.to_string())?;
            std::fs::create_dir_all(&cache).map_err(|e| e.to_string())?;
            let runtime = Arc::new(tokio::runtime::Runtime::new().map_err(|e| e.to_string())?);
            let host = build_host(data, cache, runtime)?;
            let snapshot =
                serde_json::to_value(host.backend.snapshot()).map_err(|e| e.to_string())?;
            HOST.set(Mutex::new(host))
                .map_err(|_| "backend already initialized".to_string())?;
            Ok(snapshot)
        })
        .unwrap_or_else(|_| Err("native initialization failed".into())),
    )
}
fn build_host(
    data: PathBuf,
    cache: PathBuf,
    runtime: Arc<tokio::runtime::Runtime>,
) -> Result<Host, String> {
    let mut dependencies = BackendDependencies::unsupported();
    dependencies.marketplace_config = Some(openless_core::MarketplaceConfig::production());
    let credentials = Arc::new(credentials::HarmonyCredentials::new(
        data.join("channels.json"),
    ));
    dependencies.credential_store = credentials.clone();
    let transcription = Arc::new(openless_core::TranscriptionRouter::default());
    let cloud: Arc<dyn openless_core::TranscriptionEngine> = Arc::new(
        openless_core::SharedCloudTranscriptionEngine::with_task_spawner(
            credentials.clone(),
            dependencies.task_spawner.clone(),
        ),
    );
    for provider in openless_core::SHARED_CLOUD_ASR_PROVIDER_TYPES {
        transcription
            .register(*provider, cloud.clone())
            .map_err(|e| e.to_string())?;
    }
    let polisher = Arc::new(openless_core::TextPolisherRouter::default());
    let cloud_polisher: Arc<dyn openless_core::TextPolisher> = Arc::new(
        openless_core::SharedCloudTextPolisher::new(credentials.clone()),
    );
    for provider in openless_core::SHARED_CLOUD_LLM_PROVIDER_TYPES {
        polisher
            .register(*provider, cloud_polisher.clone())
            .map_err(|e| e.to_string())?;
    }
    let recorder: Arc<dyn openless_core::AudioRecorder> = Arc::new(
        openless_core::ExternalAudioRecorder::with_recordings_directory(data.join("recordings")),
    );
    let traditional = Arc::new(openless_core::PipelineDictationEngine::new(
        recorder.clone(),
        transcription.clone(),
        polisher.clone(),
    ));
    let engine = Arc::new(openless_core::DictationEngineRouter::new(traditional));
    let omni: Arc<dyn openless_core::DictationEngine> = Arc::new(
        openless_core::SharedOmniDictationEngine::new(credentials.clone(), recorder),
    );
    for provider in openless_core::SHARED_OMNI_PROVIDER_TYPES {
        engine
            .register_omni(*provider, omni.clone())
            .map_err(|e| e.to_string())?;
    }
    dependencies.dictation_engine = engine;
    dependencies.services.configure_auxiliary_runtime(
        Arc::new(openless_core::SharedAuxiliaryTextPolisher::new(
            credentials.clone(),
            polisher,
        )),
        transcription,
    );
    dependencies.services.provider = Arc::new(openless_core::ProviderService::new(
        credentials.clone(),
        dependencies.task_spawner.clone(),
    ));
    let backend = Arc::new(
        OpenLessBackend::new(
            BackendConfig {
                data_dir: data,
                cache_dir: cache,
                locale: "zh-CN".into(),
                ..BackendConfig::for_profile(platform_profile())
            },
            dependencies,
        )
        .map_err(|e| e.to_string())?,
    );
    runtime
        .block_on(backend.start())
        .map_err(|e| e.to_string())?;
    Ok(Host {
        runtime,
        backend,
        credentials,
    })
}
fn required<'a>(args: &'a Value, field: &str) -> Result<&'a str, String> {
    args[field]
        .as_str()
        .ok_or_else(|| format!("{field} required"))
}
fn credential_key(args: &Value) -> Result<openless_core::CredentialKey, String> {
    openless_core::credential_accounts::credential_key(
        required(args, "account")?,
        args["provider"].as_str().map(str::to_owned),
    )
    .map_err(|e| e.to_string())
}

fn ime_dictionary_base(host: &Host) -> PathBuf {
    let config = host.backend.config();
    config
        .data_dir
        .parent()
        .unwrap_or(&config.data_dir)
        .join(openless_core::ime_dictionary::BUNDLED_DIRECTORY)
}

fn dispatch(host: &Host, command: &str, args: Value) -> Result<Value, String> {
    let b = &host.backend;
    match command {
        "__export_voice_configuration" => return voice_configuration::export(host),
        "__import_voice_configuration" => return voice_configuration::import(host, args),
        "ime_dictionary_select" => {
            return Ok(json!(openless_core::ime_dictionary::select(
                &ime_dictionary_base(host)
            )));
        }
        "ime_dictionary_reject" => {
            return Ok(json!(openless_core::ime_dictionary::reject(
                &ime_dictionary_base(host)
            )));
        }
        "ime_dictionary_update" => {
            return Ok(json!(host
                .runtime
                .block_on(openless_core::ime_dictionary::update(
                    &ime_dictionary_base(host),
                    args["force"].as_bool().unwrap_or(false)
                ))?));
        }
        "ime_cloud_candidates" => {
            return Ok(json!(host.runtime.block_on(
                openless_core::ime_cloud::query(required(&args, "pinyin")?)
            )));
        }
        "__marketplace_download_archive" => {
            let bytes = host
                .runtime
                .block_on(
                    b.services()
                        .marketplace
                        .download_archive(required(&args, "packId")?.into()),
                )
                .map_err(|e| e.to_string())?;
            if bytes.len() > 512 * 1024 {
                return Err("风格包 ZIP 最大为 512 KiB".into());
            }
            return Ok(json!(
                openless_core::history_retranscription::encode_base64_standard(&bytes)
            ));
        }
        "read_audio_recording" => return history::read(host, &args),
        "retranscribe_recording" => return history::retranscribe(host, &args),
        "start_dictation" => {
            return Ok(json!(host
                .runtime
                .block_on(b.start_external_dictation_with_options(
                    openless_core::DictationStartOptions {
                        insert_text: false,
                        ..Default::default()
                    }
                ))
                .map_err(|e| e.to_string())?));
        }
        "stop_dictation" => {
            return Ok(json!(host
                .runtime
                .block_on(b.stop_dictation_session(
                    serde_json::from_value(args["session"].clone()).map_err(|e| e.to_string())?
                ))
                .map_err(|e| e.to_string())?));
        }
        "cancel_dictation" => {
            let id = serde_json::from_value(args["session"].clone()).map_err(|e| e.to_string())?;
            if let Err(error) = host.runtime.block_on(b.cancel_dictation(id)) {
                if error.code != openless_core::BackendErrorCode::InvalidState
                    || error.message != "no active dictation session"
                    || b.snapshot().dictation.session_id.is_some()
                {
                    return Err(error.to_string());
                }
            }
            return Ok(Value::Null);
        }
        "get_startup_snapshot" => {
            return Ok(json!({
                "contractVersion": openless_core::BACKEND_CONTRACT_VERSION,
                "backend": b.snapshot(),
            }));
        }
        "__test_style_pack_roundtrip" => return self_test::styles(host),
        "__test_voice_roundtrip" => return self_test::voice(host),
        "__revision_snapshot" => return Ok(json!(b.snapshot())),
        "get_platform_capabilities" => return Ok(json!(capabilities())),
        "check_network" => {
            return Ok(host.runtime.block_on(async {
                let start = std::time::Instant::now();
                let probe = openless_core::net::http()
                    .get(format!(
                        "{}/packs?limit=1",
                        openless_core::MARKETPLACE_BASE_URL
                    ))
                    .timeout(std::time::Duration::from_secs(8))
                    .send()
                    .await;
                match probe {
                    Ok(_) => {
                        json!({"online":true,"latencyMs":start.elapsed().as_millis() as u64})
                    }
                    Err(_) => json!({"online":false,"latencyMs":null}),
                }
            }));
        }
        "__siwc_begin" => {
            return host.runtime.block_on(async {
                let channel = required(&args, "channelId")?.to_string();
                let _service = b
                    .siwc_for_channel(&channel)
                    .await
                    .map_err(|e| e.to_string())?;
                b.invalidate_channel_test(openless_core::ChannelKind::Llm, channel.clone())
                    .await
                    .map_err(|e| e.to_string())?;
                let action = required(&args, "action")?;
                let launch = b
                    .begin_siwc_sign_in(
                        channel,
                        action == "add_account",
                        action == "enable_usage",
                    )
                    .await
                    .map_err(|e| e.to_string())?;
                b.refresh_and_publish_credentials()
                    .await
                    .map_err(|e| e.to_string())?;
                Ok(json!({"attemptId": launch.attempt_id, "url": launch.authorization_url()}))
            });
        }
        "get_settings" => return Ok(json!(b.get_preferences())),
        "get_settings_snapshot" => {
            return Ok(json!({
                "preferences": b.get_preferences(),
                "revision": b.snapshot().preferences_revision,
            }));
        }
        "delete_history_entry" => {
            let id = required(&args, "id")?;
            if b.snapshot()
                .dictation
                .session_id
                .is_some_and(|session| session.to_string() == id)
            {
                return Err("stop the active recording before deleting it".into());
            }
            b.delete_history(id).map_err(|e| e.to_string())?;
            history::remove_audio(host, id)?;
            return Ok(Value::Null);
        }
        "clear_history" => {
            if b.snapshot().dictation.session_id.is_some() {
                return Err("stop the active recording before clearing history".into());
            }
            let entries = b.list_history().map_err(|e| e.to_string())?;
            b.clear_history().map_err(|e| e.to_string())?;
            for entry in entries {
                if entry.source != openless_core::HistorySource::QuickNote {
                    history::remove_audio(host, &entry.id)?;
                }
            }
            return Ok(Value::Null);
        }
        "take_splash_playback" => return Ok(json!(b.take_splash_playback("2"))),
        "set_settings" => {
            let prefs = openless_core::UserPreferences::decode_value_with_profile(
                args["prefs"].clone(),
                b.platform_profile(),
            )
            .map_err(|e| e.to_string())?;
            let _entered = host.runtime.enter();
            return Ok(json!(
                b.update_settings(
                    prefs,
                    openless_core::SettingsUpdateOptions::SETTINGS_DOCUMENT,
                    &openless_core::settings::NoopSettingsRuntime
                )
                .map_err(|e| e.to_string())?
                .preferences
            ));
        }
        "update_setting_fields" => {
            let edits =
                serde_json::from_value(args["edits"].clone()).map_err(|e| e.to_string())?;
            let preferences = openless_core::preference_patch::patch_preferences_with_profile(
                &b.get_preferences(),
                &edits,
                b.platform_profile(),
            )
            .map_err(|e| e.to_string())?;
            let _entered = host.runtime.enter();
            let outcome = b
                .update_settings(
                    preferences,
                    openless_core::SettingsUpdateOptions::STRICT
                        .at_revision(b.snapshot().preferences_revision),
                    &openless_core::settings::NoopSettingsRuntime,
                )
                .map_err(|e| e.to_string())?;
            return Ok(json!({
                "preferences": outcome.preferences,
                "revision": b.snapshot().preferences_revision,
            }));
        }
        "marketplace_logout" => {
            host.runtime
                .block_on(b.sign_out_account())
                .map_err(|e| e.to_string())?;
            return Ok(Value::Null);
        }
        "debug_asr_hotwords" => json!(openless_core::asr::hotword_trace::control(
            required(&args, "action")?,
            required(&args, "captureId")?,
        )?),
        "__hydrate_credential" => {
            host.credentials
                .hydrate(
                    credential_key(&args)?,
                    openless_core::SecretValue::new(required(&args, "value")?),
                )
                .map_err(|e| e.to_string())?;
            return Ok(json!(host
                .runtime
                .block_on(b.refresh_and_publish_credentials())
                .map_err(|e| e.to_string())?));
        }
        "__credential_writes" => {
            return host.credentials.dirty_records().map_err(|e| e.to_string());
        }
        "__ack_credential_writes" => {
            host.credentials
                .acknowledge_dirty()
                .map_err(|e| e.to_string())?;
            return Ok(Value::Null);
        }
        _ => {}
    }
    if let Some(res) = openless_core::rpc::dispatch_vocabulary_full(b, command, &args)
        .or_else(|| openless_core::rpc::dispatch_style_packs_full(b, command, &args))
        .or_else(|| openless_core::rpc::dispatch_history_and_state_full(b, command, &args))
        .or_else(|| openless_core::rpc::dispatch_provider_descriptors(command, &args))
    {
        return res;
    }
    if let Some(res) = host.runtime.block_on(async {
        if let Some(r) = openless_core::rpc::dispatch_channels_full(b, command, &args).await {
            return Some(r);
        }
        if let Some(r) = openless_core::rpc::dispatch_providers(b, command, &args).await {
            return Some(r);
        }
        if let Some(r) = openless_core::rpc::dispatch_marketplace(b, command, &args).await {
            return Some(r);
        }
        if let Some(r) = openless_core::rpc::dispatch_cloud_sync_v1(b, command, &args).await {
            return Some(r);
        }
        openless_core::rpc::dispatch_siwc_common(b, command, &args).await
    }) {
        return res;
    }
    if command == "siwc_action" {
        return Err("unsupported SIWC action".into());
    }
    Err(format!("HarmonyOS command not implemented: {command}"))
}
/// # Safety
/// `command` and `args` must point to valid NUL-terminated strings for this call.
#[no_mangle]
pub unsafe extern "C" fn openless_invoke(
    command: *const c_char,
    args: *const c_char,
) -> *mut c_char {
    response(
        std::panic::catch_unwind(|| {
            let command = text(command)?;
            let args = serde_json::from_str(&text(args)?).map_err(|e| e.to_string())?;
            let _voice_control = if matches!(
                command.as_str(),
                "__reload_voice_backend" | "__import_voice_configuration" | "start_dictation"
            ) {
                Some(
                    VOICE_CONTROL
                        .lock()
                        .map_err(|_| "voice control lock poisoned")?,
                )
            } else {
                None
            };
            let host = HOST
                .get()
                .ok_or("backend unavailable")?
                .lock()
                .map_err(|_| "backend lock poisoned")?
                .clone();
            if command == "__reload_voice_backend" {
                if !matches!(
                    host.backend.snapshot().dictation.phase,
                    openless_core::DictationPhase::Idle
                        | openless_core::DictationPhase::Completed
                        | openless_core::DictationPhase::Cancelled
                        | openless_core::DictationPhase::Failed
                ) {
                    return Err("voice backend is busy".into());
                }
                let config = host.backend.config();
                let refreshed = build_host(
                    config.data_dir.clone(),
                    config.cache_dir.clone(),
                    host.runtime.clone(),
                )?;
                let previous = {
                    let mut guard = HOST
                        .get()
                        .ok_or("backend unavailable")?
                        .lock()
                        .map_err(|_| "backend lock poisoned")?;
                    std::mem::replace(&mut *guard, refreshed)
                };
                // Shut down the replaced OpenLessBackend outside the HOST lock so
                // background tasks, watchers, and file handles are reclaimed cleanly.
                let _ = host.runtime.block_on(previous.backend.shutdown());
                return Ok(Value::Null);
            }
            dispatch(&host, &command, args)
        })
        .unwrap_or_else(|_| Err("native command failed".into())),
    )
}
/// # Safety
/// `session` must be a valid NUL-terminated string and non-null `pcm` must
/// reference at least `length` readable bytes for the duration of this call.
#[no_mangle]
pub unsafe extern "C" fn openless_feed_pcm(
    session: *const c_char,
    pcm: *const u8,
    length: usize,
) -> *mut c_char {
    response(
        std::panic::catch_unwind(|| {
            if pcm.is_null() || length == 0 || length > 32768 || !length.is_multiple_of(2) {
                return Err("invalid PCM frame".into());
            }
            let id = serde_json::from_value(json!(text(session)?)).map_err(|e| e.to_string())?;
            let host = HOST
                .get()
                .ok_or("backend unavailable")?
                .lock()
                .map_err(|_| "backend lock poisoned")?
                .clone();
            host.backend
                .feed_external_pcm(id, std::slice::from_raw_parts(pcm, length))
                .map_err(|e| e.to_string())?;
            Ok(Value::Null)
        })
        .unwrap_or_else(|_| Err("PCM delivery failed".into())),
    )
}
/// # Safety
/// `ptr` must be null or an unfreed string returned by this library. After
/// this call it must not be accessed or freed again.
#[no_mangle]
pub unsafe extern "C" fn openless_free(ptr: *mut c_char) {
    if !ptr.is_null() {
        drop(CString::from_raw(ptr));
    }
}

#[cfg(test)]
mod web_search_config_tests {
    #[test]
    fn search_settings_share_the_core_application_namespace() {
        let key = super::credential_key(&serde_json::json!({
            "account": openless_core::web_search::CONFIG_ACCOUNT
        }))
        .unwrap();
        assert_eq!(key.namespace, openless_core::CredentialNamespace::Application);
        assert!(key.provider_id.is_none());
    }
}
