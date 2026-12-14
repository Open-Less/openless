use crate::commands::{self, CoordinatorOpsState, CoreState};
use openless_core::{rpc, OpenLessBackend};
use openless_desktop_bridge::host::NativeWindow;
pub use openless_desktop_bridge::host::{owns_process, track_helper, HelperLease};
use serde::de::DeserializeOwned;
use serde_json::Value;
use std::path::PathBuf;
use std::sync::Arc;
use tauri::{AppHandle, Listener, Manager, Runtime};
use tauri_plugin_autostart::ManagerExt;
use tauri_plugin_dialog::DialogExt;

mod models;
pub mod panels;
mod updates;

type PlatformCommand = fn(&AppHandle, &str, &Value) -> Result<Value, String>;

struct MainWindow(parking_lot::Mutex<Option<NativeWindow>>);

pub fn helper_path() -> Option<PathBuf> {
    let helper = format!("openless-native-capsule{}", std::env::consts::EXE_SUFFIX);
    let executable = std::env::current_exe().ok()?;
    let executable_dir = executable.parent()?;
    let candidates = [
        Some(executable_dir.join(&helper)),
        Some(executable_dir.join("resources").join(&helper)),
        cfg!(debug_assertions).then(|| {
            PathBuf::from(env!("CARGO_MANIFEST_DIR"))
                .join("../openless-native-capsule/target/debug")
                .join(&helper)
        }),
    ];
    candidates.into_iter().flatten().find(|path| path.is_file())
}

pub fn desktop_helper(context: &tauri::Context<tauri::Wry>) -> Option<PathBuf> {
    if std::env::var("OPENLESS_DESKTOP_UI").is_ok_and(|renderer| renderer != "egui") {
        return None;
    }
    let Some(path) = helper_path() else {
        log::warn!("native desktop helper unavailable");
        return None;
    };
    context
        .config()
        .app
        .windows
        .iter()
        .find(|window| window.label == "main")?;
    Some(path)
}

pub fn install(
    app: &AppHandle,
    backend: Arc<OpenLessBackend>,
    path: PathBuf,
    platform: PlatformCommand,
) {
    let locale = app
        .path()
        .app_config_dir()
        .ok()
        .and_then(|directory| std::fs::read_to_string(directory.join("native-capsule.locale")).ok())
        .or_else(|| std::env::var("LANG").ok())
        .unwrap_or_else(|| "en".into());
    let runtime = tauri::async_runtime::handle().inner().clone();
    panels::install(app, path.clone(), locale.clone(), platform);
    let handle = app.clone();
    let fallback = app.clone();
    let window = NativeWindow::new(
        runtime.clone(),
        path,
        locale,
        backend,
        move |command, args| {
            if updates::handles(command) {
                return runtime.block_on(updates::dispatch(&handle, command, args, platform));
            }
            if command.starts_with("ask_") || command == "debug_read_cursor_context" {
                return platform(&handle, command, args);
            }
            if command == "set_remote_locale" {
                panels::update_interface(&handle, args["locale"].as_str(), None);
                platform(&handle, "native_capsule_set_locale", args)?;
            }
            runtime.block_on(dispatch(&handle, command, args))
        },
        move || {
            let main = fallback.clone();
            let _ = fallback.run_on_main_thread(move || {
                if main
                    .try_state::<MainWindow>()
                    .is_some_and(|state| state.inner().0.lock().is_some())
                {
                    crate::hooks::hooks().show_main_window(&main);
                }
            });
        },
    );
    app.manage(MainWindow(parking_lot::Mutex::new(Some(window))));
    let host = app.clone();
    app.listen("fn-shortcut-pressed", move |_| {
        let main = host.state::<MainWindow>();
        if let Some(window) = main.inner().0.lock().as_ref() {
            window.fn_pressed();
        };
    });
}

pub fn show<RuntimeType: Runtime>(app: &AppHandle<RuntimeType>) -> bool {
    let Some(state) = app.try_state::<MainWindow>() else {
        return false;
    };
    let guard = state.inner().0.lock();
    let Some(window) = guard.as_ref() else {
        return false;
    };
    if let Err(error) = window.show() {
        log::warn!("native desktop launch failed: {error}");
        return false;
    }
    true
}

pub fn stop(app: &AppHandle) {
    panels::stop(app);
    if let Some(window) = app
        .try_state::<MainWindow>()
        .and_then(|state| state.inner().0.lock().take())
    {
        window.stop();
    }
}

fn argument<Arg: DeserializeOwned>(args: &Value, name: &str) -> Result<Arg, String> {
    let value = args.get(name).ok_or_else(|| format!("missing {name}"))?;
    Arg::deserialize(value).map_err(|error| error.to_string())
}

fn reply(result: Result<impl serde::Serialize, String>) -> Result<Value, String> {
    serde_json::to_value(result?).map_err(|error| error.to_string())
}

async fn dispatch(app: &AppHandle, command: &str, args: &Value) -> Result<Value, String> {
    let core: CoreState<'_> = app.state();
    let coord: CoordinatorOpsState<'_> = app.state();
    match command {
        "preview_recording_cue" => {
            openless_tauri_shared::native_audio_cue::play_start();
            Ok(Value::Null)
        }
        "desktop_about"
        | "desktop_model_catalog"
        | "desktop_model_action"
        | "desktop_model_download"
        | "desktop_model_cancel" => models::dispatch(app, command, args).await,
        "voice_edit_window_open" => reply(coord.show_voice_edit()),
        "get_voice_edit_state" => reply(Ok(coord.voice_edit_session_snapshot())),
        "start_voice_edit_session" => reply(coord.start_voice_edit_session().await),
        "finalize_voice_edit_dictation" => reply(
            coord
                .finish_voice_edit_dictation(argument(args, "sessionId")?)
                .await,
        ),
        "start_voice_edit_instruction" => reply(
            coord
                .start_voice_edit_instruction(argument(args, "sessionId")?)
                .await,
        ),
        "finalize_voice_edit_instruction" => reply(
            coord
                .finish_voice_edit_instruction(argument(args, "sessionId")?)
                .await,
        ),
        "commit_voice_edit_session" => reply(
            coord
                .commit_voice_edit_session(argument(args, "sessionId")?)
                .await,
        ),
        "cancel_voice_edit_session" => {
            let session: Option<openless_core::SessionId> = argument(args, "sessionId")?;
            if session.is_none() && coord.voice_edit_session_snapshot().is_some() {
                return Err("Voice edit session changed".into());
            }
            reply(coord.cancel_voice_edit_session(session).await)
        }
        "voice_edit_window_close" => {
            coord.voice_edit_session_can_close(argument(args, "sessionId")?)?;
            coord.hide_voice_edit();
            Ok(Value::Null)
        }
        "set_shortcut_recording_active" => {
            let active: bool = argument(args, "active")?;
            if (active && coord.dictation_shortcut_is_busy())
                || !coord.set_shortcut_recording_active(active)
            {
                return Err("macDictationKey.Busy".into());
            }
            // Fn is delivered exclusively by the event tap. A suspended
            // interpreter alone cannot acknowledge a working recorder.
            if cfg!(target_os = "macos") && active {
                use openless_core::shared_types::HotkeyStatusState;
                let status = core.services().platform.hotkey_status().await;
                if !status.is_ok_and(|status| matches!(status.state, HotkeyStatusState::Installed)) {
                    coord.set_shortcut_recording_active(false);
                    return Err("settings.permissions.hotkeyFailed".into());
                }
            }
            Ok(Value::Null)
        }
        "get_desktop_onboarding_state" => reply(commands::get_desktop_onboarding_state()),
        "set_desktop_onboarding_finished" => {
            let finished = argument(args, "finished")?;
            if args["markTutorial"].as_bool().unwrap_or(finished) {
                let manifest: Value = serde_json::from_str(include_str!(
                    "../../../src/features/onboarding/tutorials/desktop-guide.json"
                ))
                .map_err(|error| error.to_string())?;
                if let Err(error) = commands::mark_tutorial_seen(
                    argument(&manifest, "id")?,
                    argument(&manifest, "revision")?,
                    crate::hooks::hooks().app_version().to_owned(),
                    !finished,
                    chrono::Utc::now().to_rfc3339(),
                ) {
                    log::warn!("Unable to record tutorial completion: {error}");
                }
            }
            reply(commands::set_desktop_onboarding_finished(finished))
        }
        "plugin:autostart|is_enabled" => reply(
            app.autolaunch()
                .is_enabled()
                .map_err(|error| error.to_string()),
        ),
        "plugin:autostart|enable" => {
            reply(app.autolaunch().enable().map_err(|error| error.to_string()))
        }
        "plugin:autostart|disable" => reply(
            app.autolaunch()
                .disable()
                .map_err(|error| error.to_string()),
        ),
        "get_settings_snapshot" => reply(commands::get_settings_snapshot(core)),
        "pick_vocab_file" | "pick_style_pack_icon" => {
            let dialog = app.dialog().file();
            let dialog = if command == "pick_vocab_file" {
                dialog.add_filter("CSV / Excel", &["csv", "xlsx"])
            } else {
                dialog.add_filter("SVG", &["svg"])
            };
            let selected = dialog
                .blocking_pick_file()
                .map(|path| path.into_path().map_err(|error| error.to_string()))
                .transpose()?;
            reply(Ok(selected))
        }
        "pick_quick_note_directory" => {
            let folder = app
                .dialog()
                .file()
                .blocking_pick_folder()
                .map(|path| path.into_path().map_err(|error| error.to_string()))
                .transpose()?;
            reply(Ok(folder))
        }
        "pick_style_pack_zip" | "pick_style_pack_zip_target" => {
            let file = app.dialog().file().add_filter("Style Pack ZIP", &["zip"]);
            let selected = if command == "pick_style_pack_zip_target" {
                file.set_file_name(args["fileName"].as_str().unwrap_or("style-pack.zip"))
                    .blocking_save_file()
            } else {
                file.blocking_pick_file()
            };
            selected
                .map(|path| path.into_path().map_err(|error| error.to_string()))
                .transpose()
                .and_then(|path| reply(Ok(path)))
        }
        "pick_error_log_target" => {
            let selected = app
                .dialog()
                .file()
                .add_filter("Log", &["log", "txt"])
                .set_file_name(args["fileName"].as_str().unwrap_or("openless.log"))
                .blocking_save_file();
            selected
                .map(|path| path.into_path().map_err(|error| error.to_string()))
                .transpose()
                .and_then(|path| reply(Ok(path)))
        }
        "export_error_log" => reply(commands::export_error_log(argument(args, "targetPath")?)),
        "experimental_asr_status" => reply(commands::experimental_asr::model_status(&core)),
        "experimental_asr_set_enabled" => reply(
            commands::experimental_asr::service(&core)?
                .set_enabled(argument(args, "model")?, argument(args, "enabled")?)
                .map_err(|error| error.to_string()),
        ),
        "experimental_asr_delete" => reply(
            commands::experimental_asr::service(&core)?
                .delete_model(argument(args, "model")?)
                .await
                .map_err(|error| error.to_string()),
        ),
        "experimental_asr_acknowledge" => reply(
            commands::experimental_asr::service(&core)?
                .acknowledge(argument(args, "model")?)
                .map_err(|error| error.to_string()),
        ),
        "update_setting_fields" => reply(
            commands::update_setting_fields(coord, app.clone(), argument(args, "edits")?).await,
        ),
        "get_update_channel" => reply(Ok(commands::get_update_channel(core))),
        "set_update_channel" => reply(commands::set_update_channel(
            coord,
            argument(args, "channel")?,
        )),
        "get_platform_capabilities" => reply(commands::get_platform_capabilities(core).await),
        "get_hotkey_status" => reply(commands::get_hotkey_status(core).await),
        "list_microphone_devices" => reply(commands::list_microphone_devices(core).await),
        "get_remote_input_status" => reply(commands::get_remote_input_status(core).await),
        "set_remote_locale" => {
            reply(commands::set_remote_locale(app.clone(), core, argument(args, "locale")?).await)
        }
        "regenerate_remote_pin" => reply(commands::regenerate_remote_pin(core).await),
        "check_microphone_permission" => reply(commands::check_microphone_permission(core).await),
        "check_accessibility_permission" => {
            reply(commands::check_accessibility_permission(core).await)
        }
        "request_microphone_permission" => {
            reply(commands::request_microphone_permission(core).await)
        }
        "request_accessibility_permission" => {
            reply(commands::request_accessibility_permission(core).await)
        }
        "open_system_settings" => reply(commands::open_system_settings(argument(args, "pane")?)),
        "set_dictation_hotkey" => {
            reply(commands::set_dictation_hotkey(coord, argument(args, "binding")?).await)
        }
        "set_translation_hotkey" => reply(commands::set_translation_hotkey(
            coord,
            argument(args, "binding")?,
        )),
        "set_selection_polish_hotkey" => reply(commands::set_selection_polish_hotkey(
            coord,
            argument(args, "binding")?,
        )),
        "set_quick_note_hotkey" => reply(commands::set_quick_note_hotkey(
            coord,
            argument(args, "binding")?,
        )),
        "set_skip_auto_style_hotkey" => reply(commands::set_skip_auto_style_hotkey(
            coord,
            argument(args, "binding")?,
        )),
        "set_switch_style_hotkey" => reply(commands::set_switch_style_hotkey(
            coord,
            argument(args, "binding")?,
        )),
        "set_open_app_hotkey" => reply(commands::set_open_app_hotkey(
            coord,
            argument(args, "binding")?,
        )),
        "set_style_pack_hotkeys" => reply(commands::set_style_pack_hotkeys(
            coord,
            argument(args, "hotkeys")?,
        )),
        "get_service_usage" => reply(commands::dictionary::usage_snapshot(core).await),
        "accept_pending_correction" => reply(commands::accept_pending_correction(
            core,
            coord,
            argument(args, "id")?,
        )),
        "reject_pending_correction" => {
            commands::reject_pending_correction(core, coord, argument(args, "id")?);
            Ok(Value::Null)
        }
        "clear_service_usage" => reply(commands::dictionary::clear_usage(core).await),
        "get_activity_apps" => reply(commands::get_activity_apps(core, argument(args, "year")?)),
        "get_activity_app_icons" => reply(
            commands::get_activity_app_icons(app.clone(), core, argument(args, "year")?).await,
        ),
        "cloud_sync_e2ee_status" => reply(
            core.cloud_sync_e2ee_status()
                .map_err(|error| error.to_string()),
        ),
        "siwc_action" => {
            commands::siwc::run_action(
                core,
                app.clone(),
                argument(args, "channelId")?,
                argument(args, "action")?,
                args["registrationId"].as_str().map(str::to_owned),
            )
            .await
        }
        "siwc_status" | "siwc_models" => rpc::dispatch_siwc_common(&core, command, args)
            .await
            .ok_or("unknown account command")?,
        "delete_history_entry" => {
            reply(commands::delete_history_entry(core, argument(args, "id")?))
        }
        "clear_history" => reply(commands::clear_history(core)),
        "read_history_reference_image" => reply(
            commands::read_history_reference_image(
                core,
                argument(args, "sessionId")?,
                argument(args, "fileName")?,
            )
            .await,
        ),
        "delete_history_reference_image" => reply(commands::delete_history_reference_image(
            core,
            argument(args, "sessionId")?,
            argument(args, "sequence")?,
        )),
        "export_audio_recording" => reply(
            commands::export_audio_recording(app.clone(), core, argument(args, "sessionId")?).await,
        ),
        "retranscribe_recording" => {
            reply(commands::retranscribe_recording(core, argument(args, "sessionId")?).await)
        }
        "apply_quick_note_repolish" => reply(commands::apply_quick_note_repolish(
            core,
            argument(args, "sessionId")?,
            argument(args, "text")?,
            args["stylePackId"].as_str().map(str::to_owned),
        )),
        "get_app_style_routing" => reply(commands::get_app_style_routing(core)),
        "get_input_app_icons" => reply(commands::get_input_app_icons(app.clone(), core).await),
        "refresh_app_style_catalog" => reply(commands::refresh_app_style_catalog(core).await),
        "set_app_style_assignment" => reply(commands::set_app_style_assignment(
            core,
            argument(args, "assignment")?,
        )),
        "clear_input_app_history" => reply(commands::clear_input_app_history(core)),
        "set_active_style_pack" => reply(commands::set_active_style_pack(
            coord,
            app.clone(),
            argument(args, "id")?,
        )),
        "set_style_pack_enabled" => reply(commands::set_style_pack_enabled(
            core,
            app.clone(),
            argument(args, "id")?,
            argument(args, "enabled")?,
        )),
        "save_style_pack" => reply(commands::save_style_pack(
            core,
            app.clone(),
            argument(args, "stylePack")?,
        )),
        "create_style_pack_from_template" => reply(commands::create_style_pack_from_template(
            core,
            app.clone(),
            argument(args, "template")?,
        )),
        "reset_builtin_style_pack" => reply(commands::reset_builtin_style_pack(
            core,
            app.clone(),
            argument(args, "id")?,
        )),
        "delete_style_pack" => reply(commands::delete_style_pack(
            coord,
            core,
            app.clone(),
            argument(args, "id")?,
        )),
        "marketplace_download" => reply(
            commands::marketplace_download(
                core,
                argument(args, "packId")?,
                argument(args, "targetPath")?,
            )
            .await,
        ),
        "set_credential" => reply(
            commands::credentials::write_provider_credential(
                core,
                argument(args, "account")?,
                argument(args, "value")?,
                args["provider"].as_str().map(str::to_owned),
            )
            .await,
        ),
        "set_active_asr_provider" => {
            reply(commands::set_active_asr_provider(core, argument(args, "provider")?).await)
        }
        "set_active_llm_provider" => {
            reply(commands::set_active_llm_provider(core, argument(args, "provider")?).await)
        }
        "set_active_omni_provider" => {
            reply(commands::set_active_omni_provider(core, argument(args, "provider")?).await)
        }
        "get_credentials"
        | "list_provider_models"
        | "validate_provider_credentials"
        | "repolish" => rpc::dispatch_providers(&core, command, args)
            .await
            .ok_or("unknown provider command")?,
        _ => {
            if let Some(result) = rpc::dispatch_provider_descriptors(command, args)
                .or_else(|| rpc::dispatch_vocabulary_full(&core, command, args))
                .or_else(|| rpc::dispatch_style_packs_full(&core, command, args))
                .or_else(|| rpc::dispatch_history_basic(&core, command, args))
            {
                return result;
            }
            if let Some(result) = rpc::dispatch_channels_full(&core, command, args).await {
                return result;
            }
            if let Some(result) = rpc::dispatch_marketplace(&core, command, args).await {
                return result;
            }
            if let Some(result) = rpc::dispatch_cloud_sync_e2ee(&core, command, args).await {
                return result;
            }
            Err(format!("unknown desktop command: {command}"))
        }
    }
}
