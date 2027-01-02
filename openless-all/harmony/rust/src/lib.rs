#[path = "../../../app/hosts/profiles/mod.rs"]
pub mod host_profiles;
use host_profiles::HostProfileFactories as _;
mod credentials;
mod encrypted_sync;
mod history;
pub mod ime_actor;
mod ime_style_catalog;
mod native_candidate_filesystem;
mod omni_channels;
#[path = "../../../app/shared/remote_tls/mobile_host.rs"]
mod remote_microphone;
mod remote_text;
mod self_test;
mod siwc;
mod sync_log;
mod update;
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
    polisher: Arc<dyn openless_core::TextPolisher>,
}
static HOST: OnceLock<Mutex<Host>> = OnceLock::new();
static VOICE_CONTROL: Mutex<()> = Mutex::new(());
// Bind translation reads and preference patches to the same revision boundary.
static PREFERENCES_CONTROL: Mutex<()> = Mutex::new(());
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
    CString::new(value.to_string()).unwrap().into_raw()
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
    sync_log::initialize();
    response(
        std::panic::catch_unwind(|| {
            if HOST.get().is_some() {
                return Ok(json!(true));
            }
            initialize_backend(PathBuf::from(text(data)?), PathBuf::from(text(cache)?))
        })
        .unwrap_or_else(|_| Err("native initialization failed".into())),
    )
}
// Every publishing path (C init and lazy AI/translation) uses this lock. VOICE_CONTROL
// also serializes voice/settings work, but is not the initialization authority.
static BACKEND_INIT: Mutex<()> = Mutex::new(());
#[cfg(test)]
static BACKEND_BUILDS: std::sync::atomic::AtomicUsize = std::sync::atomic::AtomicUsize::new(0);
fn initialize_backend(data: PathBuf, cache: PathBuf) -> Result<Value, String> {
    let _initialization = BACKEND_INIT
        .lock()
        .map_err(|_| "backend initialization lock")?;
    if HOST.get().is_some() {
        return Ok(json!(true));
    }
    std::fs::create_dir_all(&data).map_err(|e| e.to_string())?;
    std::fs::create_dir_all(&cache).map_err(|e| e.to_string())?;
    // Retire only the temporary value-free recovery probe from diagnostic builds.
    let _ = std::fs::remove_file(cache.join("sync-recovery.log"));
    let runtime = Arc::new(tokio::runtime::Runtime::new().map_err(|e| e.to_string())?);
    #[cfg(test)]
    BACKEND_BUILDS.fetch_add(1, std::sync::atomic::Ordering::SeqCst);
    let host = build_unstarted_host(data, cache, runtime)?;
    let snapshot = serde_json::to_value(host.backend.snapshot()).map_err(|e| e.to_string())?;
    HOST.set(Mutex::new(host))
        .map_err(|_| "backend already initialized".to_string())?;
    Ok(snapshot)
}
#[cfg(test)]
fn build_host(
    data: PathBuf,
    cache: PathBuf,
    runtime: Arc<tokio::runtime::Runtime>,
) -> Result<Host, String> {
    let host = build_unstarted_host(data, cache, runtime)?;
    host.runtime
        .block_on(host.backend.start())
        .map_err(|e| e.to_string())?;
    Ok(host)
}

fn build_unstarted_host(
    data: PathBuf,
    cache: PathBuf,
    runtime: Arc<tokio::runtime::Runtime>,
) -> Result<Host, String> {
    let mut dependencies = BackendDependencies::unsupported();
    dependencies.marketplace_config = Some(
        openless_core::MarketplaceConfig::production().with_encrypted_sync(
            openless_core::cloud_sync_e2ee::EncryptedSyncConfig {
                service_origin: openless_core::cloud_sync_e2ee::DEFAULT_SYNC_SERVICE_ORIGIN.into(),
                app_version: env!("CARGO_PKG_VERSION").into(),
            },
        ),
    );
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
            polisher.clone(),
        )),
        transcription,
    );
    dependencies.services.provider = Arc::new(
        openless_core::ProviderService::new(credentials.clone(), dependencies.task_spawner.clone())
            .with_scoped_omni_providers(),
    );
    // Repository opening checks recovery state before registering mutations.
    // Keep the gate alive across both operations: a previous backend's final
    // background task may otherwise release the registry's last strong owner
    // between that check and the mutation, producing spurious recovery_required.
    let _sync_gate = openless_core::cloud_sync_e2ee_store::gate::open_for_data_dir(&data)
        .map_err(|e| e.to_string())?;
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
    // Bind before __credentials_ready starts journal recovery. A restore is
    // deliberately rejected by Core when a host has no convergence hook.
    backend
        .bind_restore_runtime_effects(Arc::new(encrypted_sync::HarmonyRestoreEffects {
            backend: Arc::downgrade(&backend),
        }))
        .map_err(|e| e.to_string())?;
    let host = Host {
        runtime,
        backend,
        credentials,
        polisher,
    };
    if let Err(error) = history::purge_legacy_playback(&host) {
        eprintln!("legacy recording cache cleanup incomplete: {error}");
    }
    Ok(host)
}
fn required<'a>(args: &'a Value, field: &str) -> Result<&'a str, String> {
    args[field]
        .as_str()
        .ok_or_else(|| format!("{field} required"))
}
fn channel_kind(args: &Value) -> Result<openless_core::ChannelKind, String> {
    openless_core::ChannelKind::parse(required(args, "kind")?).map_err(|e| e.to_string())
}
fn credential_key(args: &Value) -> Result<openless_core::CredentialKey, String> {
    let account = required(args, "account")?;
    let namespace = if account == openless_core::MARKETPLACE_GITHUB_TOKEN_ACCOUNT
        || account == "github_pending_device_flow"
    {
        openless_core::CredentialNamespace::Marketplace
    } else if account == openless_core::web_search::CONFIG_ACCOUNT
        || account == openless_core::deepseek_suite::CONFIG_ACCOUNT
        || account == openless_core::credentials::CLOUD_SYNC_CUSTOM_TOKEN_ACCOUNT
        || account.starts_with("cloud-sync.e2ee.")
    {
        openless_core::CredentialNamespace::Application
    } else if account.starts_with("ark.") {
        openless_core::CredentialNamespace::Llm
    } else if account.starts_with("omni.") {
        openless_core::CredentialNamespace::Omni
    } else {
        openless_core::CredentialNamespace::Asr
    };
    openless_core::CredentialKey::new(
        namespace,
        args["provider"].as_str().map(str::to_owned),
        account,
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
    if args["kind"] == "omni"
        && matches!(
            command,
            "list_channels"
                | "create_channel"
                | "rename_channel"
                | "delete_channel"
                | "set_channel_enabled"
                | "record_channel_test"
        )
    {
        return omni_channels::dispatch(host, command, &args);
    }
    let value = match command {
        "__export_voice_configuration" => voice_configuration::export(host)?,
        "__import_voice_configuration" => voice_configuration::import(host, args)?,
        "__import_ime_styles" => ime_style_catalog::import(host, args)?,
        "ime_list_style_packs" => ime_style_catalog::list(host)?,
        "ime_repolish" => ime_style_catalog::repolish(host, &args)?,
        "ime_dictionary_select" => json!(openless_core::ime_dictionary::select(
            &ime_dictionary_base(host)
        )),
        "ime_dictionary_reject" => json!(openless_core::ime_dictionary::reject(
            &ime_dictionary_base(host)
        )),
        "ime_dictionary_update" => {
            json!(host
                .runtime
                .block_on(openless_core::ime_dictionary::update(
                    &ime_dictionary_base(host),
                    args["force"].as_bool().unwrap_or(false)
                ))?)
        }
        "ime_cloud_candidates" => json!(host
            .runtime
            .block_on(openless_core::ime_cloud::query(required(&args, "pinyin")?))),
        "pending_corrections" => json!(b.pending_corrections()),
        "complete_external_transcription" => json!(host
            .runtime
            .block_on(b.complete_external_transcription(
                required(&args, "text")?.into(),
                openless_core::DictationStartOptions {
                    insert_text: false,
                    translation_requested: args["translationRequested"].as_bool().unwrap_or_else(
                        || {
                            !b.get_preferences()
                                .translation_target_language
                                .trim()
                                .is_empty()
                        }
                    ),
                    ..Default::default()
                },
                host.polisher.as_ref()
            ))
            .map_err(|e| e.to_string())?),
        "accept_pending_correction" => {
            b.accept_pending_correction(required(&args, "id")?)
                .map_err(|e| e.to_string())?;
            Value::Null
        }
        "reject_pending_correction" => {
            b.reject_pending_correction(required(&args, "id")?);
            Value::Null
        }
        "dismiss_vocab_suggestions" => {
            b.dismiss_pending_corrections();
            Value::Null
        }
        "record_channel_test" => {
            host.runtime
                .block_on(b.record_channel_test(
                    channel_kind(&args)?,
                    required(&args, "id")?.into(),
                    args["ok"].as_bool().ok_or("ok required")?,
                    serde_json::from_value(args["latencyMs"].clone()).map_err(|e| e.to_string())?,
                    args["error"].as_str().map(str::to_owned),
                ))
                .map_err(|e| e.to_string())?;
            Value::Null
        }
        command if command.starts_with("cloud_sync_e2ee_") => {
            encrypted_sync::dispatch(&host, command, &args)?
        }
        "cloud_sync_status" => json!(host
            .runtime
            .block_on(b.cloud_sync_status())
            .map_err(|e| e.to_string())?),
        "cloud_sync_upload" => json!(host
            .runtime
            .block_on(
                b.cloud_sync_upload(
                    args["baseRevision"]
                        .as_u64()
                        .ok_or("baseRevision required")?,
                    serde_json::from_value(args["uiPreferences"].clone())
                        .map_err(|e| e.to_string())?
                )
            )
            .map_err(|e| e.to_string())?),
        "cloud_sync_restore" => json!(host
            .runtime
            .block_on(b.cloud_sync_restore())
            .map_err(|e| e.to_string())?),
        "cloud_sync_delete" => json!(host
            .runtime
            .block_on(
                b.cloud_sync_delete(
                    args["baseRevision"]
                        .as_u64()
                        .ok_or("baseRevision required")?
                )
            )
            .map_err(|e| e.to_string())?),
        "__marketplace_download_archive" => {
            use base64::Engine;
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
            json!(base64::engine::general_purpose::STANDARD.encode(bytes))
        }
        "read_audio_recording" => history::read(host, &args)?,
        "retranscribe_recording" => history::retranscribe(host, &args)?,
        "apply_quick_note_repolish" => json!(b
            .apply_history_repolish(
                required(&args, "sessionId")?,
                required(&args, "text")?.into(),
                args["stylePackId"].as_str().map(str::to_owned)
            )
            .map_err(|e| e.to_string())?),
        "repolish" => json!(host
            .runtime
            .block_on(
                b.services()
                    .auxiliary
                    .repolish(openless_core::RepolishRequest {
                        raw_text: required(&args, "rawText")?.into(),
                        style_pack_id: args["stylePackId"].as_str().map(str::to_owned),
                        front_app: None,
                    })
            )
            .map_err(|e| e.to_string())?),
        "start_dictation" => json!(host
            .runtime
            .block_on(b.start_external_dictation_with_options(
                openless_core::DictationStartOptions {
                    insert_text: false,
                    skip_auto_style: args["streaming"].as_bool().unwrap_or(false),
                    ..Default::default()
                }
            ))
            .map_err(|e| e.to_string())?),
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
        "ime_recording_styles" => {
            let target = b.dictation_style_target().ok_or("录音未就绪")?;
            if json!(target.session_id) != args["session"] {
                return Err("录音已结束".into());
            }
            json!(target.available_styles.iter().filter(|p| p.enabled)
                .map(|p| json!({"id":p.id,"name":p.name})).collect::<Vec<_>>())
        }
        "ime_recording_choice" => {
            let id = serde_json::from_value(args["session"].clone()).map_err(|e| e.to_string())?;
            if let Some(language) = args["language"].as_str() {
                let target = b.dictation_translation_target().filter(|t| t.session_id == id)
                    .ok_or("录音已结束")?;
                if !target.mutable {
                    b.toggle_dictation_translation_for_session(id).map_err(|e| e.to_string())?;
                }
                b.select_dictation_translation_target(id, language.to_owned()).map_err(|e| e.to_string())?;
            } else {
                let style_pack_id = required(&args, "style")?.to_owned();
                b.update_dictation_style(id, openless_core::DictationStyleSelection::StylePack { style_pack_id })
                    .map_err(|e| e.to_string())?;
            }
            json!(true)
        }
        "stop_dictation" => json!(host
            .runtime
            .block_on(b.stop_dictation_session_with_options(
                Some(serde_json::from_value(args["session"].clone()).map_err(|e| e.to_string())?),
                openless_core::DictationStopOptions {
                    translation_requested: args["translate"].as_bool(),
                    raw_requested: if args["rawRequested"].as_bool() == Some(true)
                        && args["translate"].as_bool() == Some(false)
                    {
                        Some(true)
                    } else if args["translate"].is_boolean() {
                        Some(false)
                    } else {
                        args["streaming"].as_bool().filter(|v| *v)
                    },
                    ..Default::default()
                },
                None
            ))
            .map_err(|e| e.to_string())?),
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
            Value::Null
        }
        "get_startup_snapshot" => {
            json!({"contractVersion":openless_core::BACKEND_CONTRACT_VERSION,"backend":b.snapshot()})
        }
        "__test_style_pack_roundtrip" => self_test::styles(host)?,
        "__test_voice_roundtrip" => self_test::voice(host)?,
        "__revision_snapshot" => json!(b.snapshot()),
        "get_platform_capabilities" => json!(capabilities()),
        "check_network" => host.runtime.block_on(async {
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
                Ok(_) => json!({"online":true,"latencyMs":start.elapsed().as_millis() as u64}),
                Err(_) => json!({"online":false,"latencyMs":null}),
            }
        }),
        "siwc_status" | "siwc_models" | "siwc_action" | "__siwc_begin" => {
            host.runtime.block_on(async {
                let channel = required(&args, "channelId")?.to_string();
                let service = b
                    .siwc_for_channel(&channel)
                    .await
                    .map_err(|e| e.to_string())?;
                if command == "__siwc_begin"
                    || (command == "siwc_action"
                        && matches!(args["action"].as_str(), Some("select" | "disconnect")))
                {
                    b.invalidate_channel_test(openless_core::ChannelKind::Llm, channel.clone())
                        .await
                        .map_err(|e| e.to_string())?;
                }
                let result = match command {
                    "siwc_status" => {
                        json!(service.status(&channel).await.map_err(|e| e.to_string())?)
                    }
                    "siwc_models" => json!(service
                        .list_models(&channel)
                        .await
                        .map_err(|e| e.to_string())?),
                    "__siwc_begin" => {
                        let action = required(&args, "action")?;
                        let launch = b
                            .begin_siwc_sign_in(
                                channel,
                                action == "add_account",
                                action == "enable_usage",
                            )
                            .await
                            .map_err(|e| e.to_string())?;
                        json!({"attemptId": launch.attempt_id, "url": launch.authorization_url()})
                    }
                    _ => match required(&args, "action")? {
                        "cancel" => {
                            service
                                .cancel_sign_in(&channel)
                                .await
                                .map_err(|e| e.to_string())?;
                            Value::Null
                        }
                        "select" => {
                            service
                                .select_account(
                                    channel,
                                    required(&args, "registrationId")?.to_string(),
                                )
                                .await
                                .map_err(|e| e.to_string())?;
                            Value::Null
                        }
                        "disconnect" => json!(service
                            .disconnect(&channel)
                            .await
                            .map_err(|e| e.to_string())?),
                        "acknowledge" => {
                            service
                                .acknowledge_welcome(channel)
                                .await
                                .map_err(|e| e.to_string())?;
                            Value::Null
                        }
                        "retry" => {
                            service
                                .retry_usage(channel)
                                .await
                                .map_err(|e| e.to_string())?;
                            Value::Null
                        }
                        _ => return Err("unsupported SIWC action".into()),
                    },
                };
                b.refresh_and_publish_credentials()
                    .await
                    .map_err(|e| e.to_string())?;
                Ok::<_, String>(result)
            })?
        }
        "get_settings" => json!(b.get_preferences()),
        "get_credentials" => {
            let mut status = json!(host
                .runtime
                .block_on(b.get_credentials_status())
                .map_err(|e| e.to_string())?);
            let legacy = host
                .credentials
                .legacy_omni_selection()
                .map_err(|e| e.to_string())?;
            status["activeOmniProvider"] = json!(host.credentials.omni.load()?.selected(&legacy));
            status
        }
        "get_settings_snapshot" => {
            let (preferences, revision) = b.settings_snapshot();
            json!({"preferences": preferences, "revision": revision})
        }
        "list_history" => json!(b.list_history().map_err(|e| e.to_string())?),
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
            let cleanup_failed = history::remove_audio(host, id).is_err()
                | history::purge_legacy_playback(host).is_err();
            json!({"cleanupFailed": cleanup_failed})
        }
        "clear_history" => {
            if b.snapshot().dictation.session_id.is_some() {
                return Err("stop the active recording before clearing history".into());
            }
            let entries = b.list_history().map_err(|e| e.to_string())?;
            b.clear_history().map_err(|e| e.to_string())?;
            let remaining = b.list_history().map_err(|e| e.to_string());
            let mut cleanup_failed = history::purge_legacy_playback(host).is_err();
            for entry in entries {
                if entry.source != openless_core::HistorySource::QuickNote {
                    cleanup_failed |= history::remove_audio(host, &entry.id).is_err();
                }
            }
            json!({"cleanupFailed": cleanup_failed, "remaining": remaining.ok()})
        }
        "list_vocab" => json!(b.list_vocabulary().map_err(|e| e.to_string())?),
        "get_activity_stats" => json!(b.list_activity().map_err(|e| e.to_string())?),
        "get_activity_apps" => {
            let year = args["year"]
                .as_u64()
                .and_then(|value| u32::try_from(value).ok())
                .ok_or("invalid activity year")?;
            json!(b.list_activity_apps(year).map_err(|e| e.to_string())?)
        }
        "list_correction_rules" => json!(b.list_correction_rules().map_err(|e| e.to_string())?),
        "add_learned_vocab" => {
            b.add_learned_vocabulary(required(&args, "phrase")?.into())
                .map_err(|e| e.to_string())?;
            Value::Null
        }
        "add_correction_rule" => json!(b
            .add_correction_rule(
                required(&args, "pattern")?.into(),
                required(&args, "replacement")?.into()
            )
            .map_err(|e| e.to_string())?),
        "remove_correction_rule" => {
            b.remove_correction_rule(required(&args, "id")?)
                .map_err(|e| e.to_string())?;
            Value::Null
        }
        "set_correction_rule_enabled" => {
            b.set_correction_rule_enabled(
                required(&args, "id")?,
                args["enabled"].as_bool().ok_or("enabled required")?,
            )
            .map_err(|e| e.to_string())?;
            Value::Null
        }
        "list_vocab_presets" => json!(b.list_vocabulary_presets().map_err(|e| e.to_string())?),
        "save_vocab_presets" => {
            let store = serde_json::from_value(args["store"].clone()).map_err(|e| e.to_string())?;
            b.save_vocabulary_presets(&store)
                .map_err(|e| e.to_string())?;
            Value::Null
        }
        "add_vocab" => json!(b
            .add_vocabulary(
                args["phrase"].as_str().ok_or("phrase required")?.to_owned(),
                args["note"].as_str().map(str::to_owned)
            )
            .map_err(|e| e.to_string())?),
        "remove_vocab" => {
            b.remove_vocabulary(args["id"].as_str().ok_or("id required")?)
                .map_err(|e| e.to_string())?;
            Value::Null
        }
        "set_vocab_enabled" => {
            b.set_vocabulary_enabled(
                args["id"].as_str().ok_or("id required")?,
                args["enabled"].as_bool().ok_or("enabled required")?,
            )
            .map_err(|e| e.to_string())?;
            Value::Null
        }
        "update_vocab" => {
            b.update_vocabulary_phrase(
                args["id"].as_str().ok_or("id required")?,
                args["phrase"].as_str().ok_or("phrase required")?.into(),
            )
            .map_err(|e| e.to_string())?;
            Value::Null
        }
        "list_style_packs" => json!(b
            .list_style_packs(&b.get_preferences().active_style_pack_id)
            .map_err(|e| e.to_string())?),
        "create_style_pack_from_template" => json!(b
            .create_style_pack(
                serde_json::from_value(args["template"].clone()).map_err(|e| e.to_string())?
            )
            .map_err(|e| e.to_string())?),
        "save_style_pack" => json!(b
            .update_style_pack(
                serde_json::from_value(args["stylePack"].clone()).map_err(|e| e.to_string())?
            )
            .map_err(|e| e.to_string())?),
        "preview_style_pack_runtime" => json!(b.preview_style_pack_runtime(
            &serde_json::from_value(args["stylePack"].clone()).map_err(|e| e.to_string())?
        )),
        "set_active_style_pack" => json!(b
            .activate_style_pack(required(&args, "id")?)
            .map_err(|e| e.to_string())?),
        "set_style_pack_enabled" => {
            b.set_style_pack_enabled(
                required(&args, "id")?,
                args["enabled"].as_bool().ok_or("enabled required")?,
            )
            .map_err(|e| e.to_string())?;
            json!(b
                .list_style_packs(&b.get_preferences().active_style_pack_id)
                .map_err(|e| e.to_string())?)
        }
        "read_style_pack_icon" => json!(b
            .read_style_pack_icon(required(&args, "id")?)
            .map_err(|e| e.to_string())?),
        "set_style_pack_icon" => {
            let png: Option<Vec<u8>> =
                serde_json::from_value(args["png"].clone()).map_err(|e| e.to_string())?;
            json!(b
                .set_style_pack_icon(required(&args, "id")?, png.as_deref())
                .map_err(|e| e.to_string())?)
        }
        "reset_builtin_style_pack" => json!(b
            .reset_builtin_style_pack(required(&args, "id")?)
            .map_err(|e| e.to_string())?),
        "delete_style_pack" => {
            b.remove_style_pack(required(&args, "id")?)
                .map_err(|e| e.to_string())?;
            Value::Null
        }
        "set_default_polish_mode" | "set_style_enabled" => {
            let mode = serde_json::from_value(args["mode"].clone()).map_err(|e| e.to_string())?;
            let id = openless_core::style_packs::builtin_style_pack_id(mode);
            if command == "set_default_polish_mode" {
                b.activate_style_pack(id).map_err(|e| e.to_string())?;
            } else {
                b.set_style_pack_enabled(id, args["enabled"].as_bool().ok_or("enabled required")?)
                    .map_err(|e| e.to_string())?;
            }
            Value::Null
        }
        "import_style_pack_from_zip" => json!(b
            .import_style_pack_path(std::path::Path::new(required(&args, "zipPath")?))
            .map_err(|e| e.to_string())?),
        "export_style_pack_to_zip" => {
            b.export_style_pack_path(
                required(&args, "id")?,
                std::path::Path::new(required(&args, "targetPath")?),
            )
            .map_err(|e| e.to_string())?;
            json!(required(&args, "targetPath")?)
        }
        "take_splash_playback" => json!(b.take_splash_playback("2")),
        "set_settings" => {
            let prefs = openless_core::UserPreferences::decode_value_with_profile(
                args["prefs"].clone(),
                b.platform_profile(),
            )
            .map_err(|e| e.to_string())?;
            let _entered = host.runtime.enter();
            json!(
                b.update_settings(
                    prefs,
                    openless_core::SettingsUpdateOptions::SETTINGS_DOCUMENT,
                    &openless_core::settings::NoopSettingsRuntime
                )
                .map_err(|e| e.to_string())?
                .preferences
            )
        }
        "get_native_translation_config" => {
            let _guard = PREFERENCES_CONTROL
                .lock()
                .map_err(|_| "preference gate poisoned")?;
            let catalog: Value =
                serde_json::from_str(include_str!("../../../app/contract/language-catalog.json"))
                    .map_err(|e| e.to_string())?;
            let (prefs, revision) = b.settings_snapshot();
            json!({"catalog": catalog, "targetLanguage": prefs.translation_target_language,
                "effective": openless_core::style_packs::translation_effective(true,
                    &prefs.translation_target_language, &prefs.working_languages),
                "revision": revision, "writable": true})
        }
        "update_setting_fields" => {
            let _guard = PREFERENCES_CONTROL
                .lock()
                .map_err(|_| "preference gate poisoned")?;
            let (base, revision) = b.settings_snapshot();
            if let Some(expected) = args.get("expectedRevision") {
                if expected.as_u64() != Some(revision) {
                    return Err("设置已在其他页面更新，请重新读取后重试".into());
                }
            }
            if let Some(target) = args["edits"].get("/translationTargetLanguage") {
                let target = target.as_str().ok_or("invalid translation target")?;
                if !target.is_empty()
                    && openless_core::language_catalog::native_language_name(target).as_deref()
                        != Some(target)
                {
                    return Err("请选择语言目录中的目标语言".into());
                }
            }
            let edits = serde_json::from_value(args["edits"].clone()).map_err(|e| e.to_string())?;
            let mut preferences = openless_core::preference_patch::patch_preferences_with_profile(
                &base,
                &edits,
                b.platform_profile(),
            )
            .map_err(|e| e.to_string())?;
            if openless_core::shared_types::effective_pipeline_mode(
                preferences.multimodal_pipeline_enabled,
                preferences.pipeline_mode,
            ) == openless_core::shared_types::PipelineMode::Multimodal
            {
                preferences.harmony_system_speech_enabled = false;
            }
            let _entered = host.runtime.enter();
            b.update_settings(
                preferences,
                openless_core::SettingsUpdateOptions::STRICT.at_revision(revision),
                &openless_core::settings::NoopSettingsRuntime,
            )
            .map_err(|e| e.to_string())?;
            let (preferences, revision) = b.settings_snapshot();
            json!({"preferences": preferences, "revision": revision})
        }
        "get_default_style_system_prompts" => json!(openless_core::StyleSystemPrompts::default()),
        "list_provider_models" | "validate_provider_credentials" => {
            let kind = match required(&args, "kind")? {
                "asr" => openless_core::ProviderKind::Asr,
                "llm" => openless_core::ProviderKind::Llm,
                "omni" => openless_core::ProviderKind::Omni,
                _ => return Err("invalid provider kind".into()),
            };
            let request = openless_core::ProviderRequest {
                kind,
                channel_id: args["channelId"].as_str().map(str::to_owned),
                thinking_enabled: b.get_preferences().llm_thinking_enabled,
            };
            if command == "list_provider_models" {
                json!(host
                    .runtime
                    .block_on(b.services().provider.list_models(request))
                    .map_err(|e| e.to_string())?)
            } else {
                json!(host
                    .runtime
                    .block_on(b.services().provider.validate(request))
                    .map_err(|e| e.to_string())?)
            }
        }
        "github_device_flow_resume" => json!(host
            .runtime
            .block_on(b.services().marketplace.resume_device_flow())
            .map_err(|e| e.to_string())?),
        "github_device_flow_start" => {
            let flow = host
                .runtime
                .block_on(b.services().marketplace.start_device_flow())
                .map_err(|e| e.to_string())?;
            json!({"flowId":flow.flow_id,"userCode":flow.user_code,"verificationUri":flow.verification_uri,"interval":flow.interval_secs,"expiresIn":flow.expires_in_secs})
        }
        "github_device_flow_poll" => json!(host
            .runtime
            .block_on(
                b.services()
                    .marketplace
                    .poll_device_flow(required(&args, "flowId")?.into())
            )
            .map_err(|e| e.to_string())?),
        "github_device_flow_cancel" => {
            host.runtime
                .block_on(
                    b.services()
                        .marketplace
                        .cancel_device_flow(args["flowId"].as_str().map(str::to_owned)),
                )
                .map_err(|e| e.to_string())?;
            Value::Null
        }
        "marketplace_auth_status" => json!(host
            .runtime
            .block_on(b.services().marketplace.auth_status())
            .map_err(|e| e.to_string())?),
        "marketplace_logout" => {
            host.runtime
                .block_on(b.sign_out_account())
                .map_err(|e| e.to_string())?;
            Value::Null
        }
        "marketplace_upload" => json!(host
            .runtime
            .block_on(b.services().marketplace.upload(
                required(&args, "packId")?.into(),
                args["originPackId"].as_str().map(str::to_owned)
            ))
            .map_err(|e| e.to_string())?),
        "marketplace_like" => json!(host
            .runtime
            .block_on(
                b.services()
                    .marketplace
                    .toggle_like(required(&args, "packId")?.into())
            )
            .map_err(|e| e.to_string())?),
        "marketplace_my_likes" => json!(host
            .runtime
            .block_on(b.services().marketplace.my_likes())
            .map_err(|e| e.to_string())?),
        "marketplace_my_packs" => json!(host
            .runtime
            .block_on(b.services().marketplace.my_packs())
            .map_err(|e| e.to_string())?),
        "marketplace_delete" => {
            host.runtime
                .block_on(
                    b.services()
                        .marketplace
                        .delete(required(&args, "packId")?.into()),
                )
                .map_err(|e| e.to_string())?;
            Value::Null
        }
        "marketplace_list" => json!(host
            .runtime
            .block_on(
                b.services()
                    .marketplace
                    .list(openless_core::MarketplaceQuery {
                        query: args["query"].as_str().map(str::to_owned),
                        sort: args["sort"].as_str().map(str::to_owned),
                        limit: args["limit"].as_u64().map(|v| v as u32)
                    })
            )
            .map_err(|e| e.to_string())?),
        "marketplace_detail" => json!(host
            .runtime
            .block_on(
                b.services()
                    .marketplace
                    .detail(required(&args, "packId")?.into())
            )
            .map_err(|e| e.to_string())?),
        "marketplace_install" => json!(host
            .runtime
            .block_on(
                b.services()
                    .marketplace
                    .install(required(&args, "packId")?.into())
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
        "debug_asr_hotwords" => json!(openless_core::asr::hotword_trace::control(
            required(&args, "action")?,
            required(&args, "captureId")?,
        )?),
        "list_channels" => json!(host
            .runtime
            .block_on(b.list_channels(channel_kind(&args)?))
            .map_err(|e| e.to_string())?),
        "create_channel" => json!(host
            .runtime
            .block_on(b.create_channel(
                channel_kind(&args)?,
                required(&args, "providerType")?.into(),
                args["name"].as_str().unwrap_or("").into()
            ))
            .map_err(|e| e.to_string())?),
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
                    args["enabled"].as_bool().ok_or("enabled required")?,
                ))
                .map_err(|e| e.to_string())?;
            Value::Null
        }
        "set_channel_provider_type" => {
            host.runtime
                .block_on(b.set_channel_provider_type(
                    channel_kind(&args)?,
                    required(&args, "id")?.into(),
                    required(&args, "providerType")?.into(),
                ))
                .map_err(|e| e.to_string())?;
            Value::Null
        }
        "reorder_channels" => {
            host.runtime
                .block_on(b.reorder_channels(
                    channel_kind(&args)?,
                    serde_json::from_value(args["ids"].clone()).map_err(|e| e.to_string())?,
                ))
                .map_err(|e| e.to_string())?;
            Value::Null
        }
        "read_credential" => {
            let value = host
                .runtime
                .block_on(b.read_credential(credential_key(&args)?))
                .map_err(|e| e.to_string())?;
            if args["presenceOnly"] == true {
                json!(value.is_some_and(|v| !v.expose_secret().trim().is_empty()))
            } else {
                json!(value.map(|v| v.into_exposed()))
            }
        }
        "set_credential" => json!(host
            .runtime
            .block_on(b.set_credential(
                credential_key(&args)?,
                openless_core::SecretValue::new(required(&args, "value")?)
            ))
            .map_err(|e| e.to_string())?),
        "__hydrate_credential" => {
            host.credentials
                .hydrate(
                    credential_key(&args)?,
                    openless_core::SecretValue::new(required(&args, "value")?),
                )
                .map_err(|e| e.to_string())?;
            json!(host
                .runtime
                .block_on(b.refresh_and_publish_credentials())
                .map_err(|e| e.to_string())?)
        }
        "__credential_writes" => host
            .credentials
            .dirty_records()
            .map_err(|e| e.to_string())?,
        "__credentials_ready" => json!(host
            .runtime
            .block_on(b.start())
            .map_err(|e| e.to_string())?),
        "__ack_credential_writes" => {
            host.credentials
                .acknowledge_dirty(&args["records"])
                .map_err(|e| e.to_string())?;
            Value::Null
        }
        // Non-sensitive read: provider ids with saved `omni.*` fields only.
        "list_configured_omni_providers" => json!(host
            .credentials
            .configured_omni_providers()
            .map_err(|e| e.to_string())?),
        "get_update_channel" => update::get_channel(host),
        "set_update_channel" => update::set_channel(host, &args)?,
        "fetch_latest_beta_release" => update::fetch_latest_beta(host)?,
        "app_check_update_with_channel" => update::check_update(host, &args)?,
        "set_active_asr_provider" | "set_active_llm_provider" | "set_active_omni_provider" => {
            let slot = match command {
                "set_active_asr_provider" => openless_core::ProviderSlot::Asr,
                "set_active_llm_provider" => openless_core::ProviderSlot::Llm,
                _ => openless_core::ProviderSlot::Omni,
            };
            let _guard = PREFERENCES_CONTROL
                .lock()
                .map_err(|_| "preference gate poisoned")?;
            let previous = if slot == openless_core::ProviderSlot::Omni {
                Some(host.credentials.omni.load()?)
            } else {
                None
            };
            let status = host
                .runtime
                .block_on(b.set_active_provider(slot, required(&args, "provider")?.into()))
                .map_err(|e| e.to_string())?;
            if slot == openless_core::ProviderSlot::Omni {
                let (mut preferences, revision) = b.settings_snapshot();
                preferences.harmony_system_speech_enabled = false;
                let _entered = host.runtime.enter();
                if let Err(error) = b.update_settings(
                    preferences,
                    openless_core::SettingsUpdateOptions::STRICT.at_revision(revision),
                    &openless_core::settings::NoopSettingsRuntime,
                ) {
                    if let Some(previous) = previous {
                        host.credentials
                            .omni
                            .update(|metadata| {
                                *metadata = previous;
                                Ok(())
                            })
                            .map_err(|rollback| format!("{error}; rollback: {rollback}"))?;
                        host.runtime
                            .block_on(b.refresh_and_publish_credentials())
                            .map_err(|e| e.to_string())?;
                    }
                    return Err(error.to_string());
                }
            }
            json!(status)
        }
        _ => return Err(format!("HarmonyOS command not implemented: {command}")),
    };
    Ok(value)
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
            let args: Value = serde_json::from_str(&text(args)?).map_err(|e| e.to_string())?;
            if command == "remote_text" {
                return remote_text::call(args);
            }
            if command == "remote_microphone" {
                return remote_microphone::call(args);
            }
            if command == "ime_ai" {
                let request = openless_core::ime_live_host::native_ai_work(
                    required(&args, "handle")?,
                    required(&args, "frame")?,
                )?;
                let _gate = VOICE_CONTROL
                    .lock()
                    .map_err(|_| "IME initialization lock")?;
                if HOST.get().is_none() {
                    initialize_backend(
                        PathBuf::from(required(&args, "dataDir")?),
                        PathBuf::from(required(&args, "cacheDir")?),
                    )?;
                }
                let host = HOST
                    .get()
                    .ok_or("backend unavailable")?
                    .lock()
                    .map_err(|_| "backend lock")?
                    .clone();
                drop(_gate);
                return host
                    .runtime
                    .block_on(host.backend.services().auxiliary.ime_ai(request))
                    .map(|s| json!(s))
                    .map_err(|_| "IME AI failed".into());
            }
            if command == "ime_translate" {
                let request = openless_core::ime_live_host::native_translation_work(
                    required(&args, "handle")?,
                    required(&args, "frame")?,
                )?;
                if !request.cloud {
                    return Err("IME cloud translation not enabled".into());
                }
                let _gate = VOICE_CONTROL
                    .lock()
                    .map_err(|_| "IME initialization lock")?;
                if HOST.get().is_none() {
                    initialize_backend(
                        PathBuf::from(required(&args, "dataDir")?),
                        PathBuf::from(required(&args, "cacheDir")?),
                    )?;
                }
                let host = HOST
                    .get()
                    .ok_or("backend unavailable")?
                    .lock()
                    .map_err(|_| "backend lock")?
                    .clone();
                drop(_gate);
                return host
                    .runtime
                    .block_on(host.backend.services().auxiliary.ime_translate(request))
                    .map(|s| json!(s))
                    .map_err(|_| "IME translation failed".into());
            }
            let _voice_control = if matches!(
                command.as_str(),
                "__reload_voice_backend"
                    | "__import_voice_configuration"
                    | "__import_ime_styles"
                    | "start_dictation"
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
                host.runtime
                    .block_on(host.backend.shutdown())
                    .map_err(|e| e.to_string())?;
                let refreshed = build_unstarted_host(
                    config.data_dir.clone(),
                    config.cache_dir.clone(),
                    host.runtime.clone(),
                )?;
                *HOST
                    .get()
                    .unwrap()
                    .lock()
                    .map_err(|_| "backend lock poisoned")? = refreshed;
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
mod channel_probe_tests;
#[cfg(test)]
mod pass1_tests;

#[cfg(test)]
mod translation_tests {
    use super::*;

    #[test]
    fn target_is_revision_bound_canonical_and_persisted() {
        let directory = std::env::temp_dir().join(format!(
            "openless-harmony-translation-{}-{}",
            std::process::id(),
            std::time::SystemTime::now()
                .duration_since(std::time::UNIX_EPOCH)
                .unwrap()
                .as_nanos()
        ));
        let runtime = Arc::new(tokio::runtime::Runtime::new().unwrap());
        let host = build_host(
            directory.join("data"),
            directory.join("cache"),
            runtime.clone(),
        )
        .unwrap();
        let config = dispatch(&host, "get_native_translation_config", json!({})).unwrap();
        assert!(config["catalog"].as_array().unwrap().len() > 4);
        assert_eq!(config["writable"], true);
        let revision = config["revision"].as_u64().unwrap();
        let write = |revision, target| {
            dispatch(
                &host,
                "update_setting_fields",
                json!({"expectedRevision": revision, "edits": {"/translationTargetLanguage": target}}),
            )
        };
        assert!(write(revision, "ja").is_err());
        let saved = write(revision, "日本語").unwrap();
        assert_eq!(saved["preferences"]["translationTargetLanguage"], "日本語");
        assert!(saved["revision"].as_u64().unwrap() > revision);
        assert!(write(revision, "English").is_err());
        let current = dispatch(&host, "get_native_translation_config", json!({})).unwrap();
        assert_eq!(current["targetLanguage"], "日本語");
        assert_eq!(current["revision"], saved["revision"]);
        let reopened = build_host(
            directory.join("data"),
            directory.join("cache"),
            runtime.clone(),
        )
        .unwrap();
        assert_eq!(
            dispatch(&reopened, "get_native_translation_config", json!({})).unwrap()
                ["targetLanguage"],
            "日本語"
        );
        let cleared = write(saved["revision"].as_u64().unwrap(), "").unwrap();
        assert_eq!(cleared["preferences"]["translationTargetLanguage"], "");
        drop(reopened);
        drop(host);
        drop(runtime);
        std::fs::remove_dir_all(directory).unwrap();
    }
}

#[cfg(test)]
mod web_search_config_tests {
    #[test]
    fn concurrent_c_and_lazy_initialization_builds_only_once() {
        use std::sync::{atomic::Ordering, Arc, Barrier};
        // Isolate global HOST from unrelated tests and real provider fixtures.
        const CHILD: &str = "OPENLESS_INIT_RACE_CHILD";
        if std::env::var_os(CHILD).is_none() {
            let status = std::process::Command::new(std::env::current_exe().unwrap())
                .args(["--exact", "web_search_config_tests::concurrent_c_and_lazy_initialization_builds_only_once", "--nocapture"])
                .env(CHILD, "1").status().unwrap();
            assert!(status.success());
            return;
        }
        super::filesystem::install();
        let root = std::env::temp_dir().join(format!("openless-init-race-{}", std::process::id()));
        let barrier = Arc::new(Barrier::new(8));
        std::thread::scope(|scope| {
            for index in 0..8 {
                let barrier = barrier.clone();
                let root = &root;
                scope.spawn(move || {
                    let data = root.join("data");
                    let cache = root.join("cache");
                    barrier.wait();
                    if index % 2 == 0 {
                        let data = std::ffi::CString::new(data.to_str().unwrap()).unwrap();
                        let cache = std::ffi::CString::new(cache.to_str().unwrap()).unwrap();
                        unsafe {
                            let reply = super::openless_init(data.as_ptr(), cache.as_ptr());
                            let text = std::ffi::CStr::from_ptr(reply).to_str().unwrap().to_owned();
                            super::openless_free(reply);
                            assert!(
                                serde_json::from_str::<serde_json::Value>(&text).unwrap()["ok"]
                                    .as_bool()
                                    .unwrap(),
                                "{text}"
                            );
                        }
                    } else {
                        let _voice = super::VOICE_CONTROL.lock().unwrap();
                        super::initialize_backend(data, cache).unwrap();
                    }
                });
            }
        });
        assert_eq!(super::BACKEND_BUILDS.load(Ordering::SeqCst), 1);
        let _ = std::fs::remove_dir_all(root);
    }
    #[test]
    fn search_settings_share_the_core_application_namespace() {
        let key = super::credential_key(&serde_json::json!({
            "account": openless_core::web_search::CONFIG_ACCOUNT
        }))
        .unwrap();
        assert_eq!(
            key.namespace,
            openless_core::CredentialNamespace::Application
        );
        assert!(key.provider_id.is_none());
    }
}
