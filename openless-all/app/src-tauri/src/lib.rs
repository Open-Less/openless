#![cfg(target_os = "android")]
//! Android application entry point.
mod android;
mod asr;
mod audio_mute;
mod cli;
#[path = "mobile_stubs/combo_hotkey.rs"]
mod combo_hotkey;
mod commands;
mod coordinator;
mod coordinator_state;
mod core_adapters;
mod correction;
mod dictation_references;
mod endpoint_security;
mod external_url;
mod host_document;
#[path = "mobile_stubs/hotkey.rs"]
mod hotkey;
mod insertion;
mod issue1266_debug;
mod llm_gemini;
mod mobile_runtime;
#[path = "mobile_stubs/mouse_dictation.rs"]
mod mouse_dictation;
mod net;
mod omni;
mod permissions;
mod persistence;
mod polish;
mod qa_adapter;
mod recorder;
#[path = "mobile_stubs/selection.rs"]
mod selection;
#[path = "mobile_stubs/shortcut_binding.rs"]
mod shortcut_binding;
#[path = "mobile_stubs/side_aware_combo.rs"]
mod side_aware_combo;
mod style_zip_transfer;
mod tauri_coordinator_host;
mod tauri_events;
mod tls_crypto;
mod types;
#[path = "mobile_stubs/unicode_keystroke.rs"]
mod unicode_keystroke;
mod update_source;

mod build_identity;

use std::sync::Arc;
use tauri::{AppHandle, Emitter, Manager, Runtime};

const LOG_ROTATE_LIMIT_BYTES: u64 = 10 * 1024 * 1024;

#[cfg(test)]
pub(crate) fn set_backend_preferences_for_test(
    backend: &openless_core::OpenLessBackend,
    preferences: crate::types::UserPreferences,
) {
    backend
        .update_settings(
            preferences,
            openless_core::SettingsUpdateOptions::STRICT,
            &openless_core::NoopSettingsRuntime,
        )
        .expect("test preferences must satisfy the public settings contract");
}

#[path = "../../hosts/filesystem.rs"]
mod filesystem;

#[tauri::mobile_entry_point]
pub fn run() {
    filesystem::install();
    issue1266_debug::initialize();
    tls_crypto::install_tls_crypto_provider();
    mobile_runtime::run();
}

#[macro_export]
macro_rules! app_invoke_handler_mobile {
    () => {
        tauri::generate_handler![
            $crate::commands::get_startup_snapshot,
            $crate::commands::get_settings,
            $crate::commands::get_android_audio_effects_status,
            $crate::commands::set_android_audio_monitoring,
            $crate::commands::get_settings_snapshot,
            $crate::commands::get_voice_activation_state,
            $crate::commands::update_setting_fields,
            $crate::commands::get_default_style_system_prompts,
            $crate::commands::set_settings,
            $crate::commands::check_network,
            $crate::commands::take_splash_playback,
            $crate::commands::get_desktop_onboarding_state,
            $crate::commands::set_desktop_onboarding_finished,
            $crate::commands::mark_tutorial_seen,
            $crate::commands::get_platform_capabilities,
            $crate::commands::get_android_overlay_status,
            $crate::commands::request_android_overlay_permission,
            $crate::commands::show_android_overlay,
            $crate::commands::open_android_local_migration,
            $crate::commands::hide_android_overlay,
            $crate::commands::get_android_accessibility_status,
            $crate::commands::request_android_accessibility_permission,
            $crate::commands::get_android_shizuku_status,
            $crate::commands::request_android_shizuku_permission,
            $crate::commands::open_shizuku_app,
            $crate::commands::recover_android_accessibility,
            $crate::commands::open_external_url,
            $crate::commands::list_microphone_devices,
            $crate::commands::start_microphone_level_monitor,
            $crate::commands::stop_microphone_level_monitor,
            $crate::commands::get_credentials,
            $crate::commands::set_credential,
            $crate::commands::read_credential,
            $crate::commands::set_active_asr_provider,
            $crate::commands::set_active_llm_provider,
            $crate::commands::list_channels,
            $crate::commands::create_channel,
            $crate::commands::rename_channel,
            $crate::commands::set_channel_provider_type,
            $crate::commands::delete_channel_if_blank,
            $crate::commands::delete_channel,
            $crate::commands::set_channel_enabled,
            $crate::commands::reorder_channels,
            $crate::commands::record_channel_test,
            $crate::commands::set_active_omni_provider,
            $crate::commands::list_provider_descriptors,
            $crate::commands::validate_provider_credentials,
            $crate::commands::list_provider_models,
            $crate::commands::siwc_status,
            $crate::commands::siwc_models,
            $crate::commands::siwc_action,
            $crate::commands::list_history,
            $crate::commands::begin_history_learning,
            $crate::commands::submit_history_learning,
            $crate::commands::accept_history_learning,
            $crate::commands::cancel_history_learning,
            $crate::commands::delete_history_entry,
            $crate::commands::clear_history,
            $crate::commands::get_activity_stats,
            $crate::commands::get_activity_apps,
            $crate::commands::get_activity_app_icons,
            $crate::commands::read_audio_recording,
            $crate::commands::read_history_reference_image,
            $crate::commands::delete_history_reference_image,
            $crate::commands::export_audio_recording,
            $crate::commands::retranscribe_recording,
            $crate::commands::apply_quick_note_repolish,
            $crate::commands::marketplace_list,
            $crate::commands::marketplace_detail,
            $crate::commands::marketplace_install,
            $crate::commands::marketplace_download,
            $crate::commands::marketplace_upload,
            $crate::commands::marketplace_like,
            $crate::commands::marketplace_my_likes,
            $crate::commands::marketplace_my_packs,
            $crate::commands::marketplace_delete,
            $crate::commands::github_device_flow_start,
            $crate::commands::github_device_flow_poll,
            $crate::commands::github_device_flow_cancel,
            $crate::commands::marketplace_auth_status,
            $crate::commands::cloud_sync_status,
            $crate::commands::cloud_sync_upload,
            $crate::commands::cloud_sync_restore,
            $crate::commands::cloud_sync_delete,
            $crate::commands::cloud_sync_e2ee_status,
            $crate::commands::cloud_sync_e2ee_refresh_backup_metadata,
            $crate::commands::cloud_sync_e2ee_claim_setup_prompt,
            $crate::commands::cloud_sync_e2ee_prepare_enable,
            $crate::commands::cloud_sync_e2ee_create,
            $crate::commands::cloud_sync_e2ee_unlock,
            $crate::commands::cloud_sync_e2ee_lock,
            $crate::commands::cloud_sync_e2ee_set_enabled,
            $crate::commands::cloud_sync_e2ee_sync_now,
            $crate::commands::cloud_sync_e2ee_cancel,
            $crate::commands::cloud_sync_e2ee_preview_restore,
            $crate::commands::cloud_sync_e2ee_apply_restore,
            $crate::commands::cloud_sync_e2ee_change_password,
            $crate::commands::cloud_sync_e2ee_delete_remote,
            $crate::commands::cloud_sync_e2ee_sign_out,
            $crate::commands::cloud_sync_e2ee_sign_in_with_token,
            $crate::commands::cloud_sync_e2ee_configure_server,
            $crate::commands::cloud_sync_e2ee_begin_sign_in,
            $crate::commands::cloud_sync_e2ee_poll_sign_in,
            $crate::commands::cloud_sync_e2ee_cancel_sign_in,
            $crate::commands::cloud_sync_e2ee_get_ui_preferences,
            $crate::commands::cloud_sync_e2ee_get_ui_preferences_snapshot,
            $crate::commands::cloud_sync_e2ee_set_ui_preferences_checked,
            $crate::commands::marketplace_logout,
            $crate::commands::list_vocab,
            $crate::commands::add_vocab,
            $crate::commands::add_learned_vocab,
            $crate::commands::remove_vocab,
            $crate::commands::set_vocab_enabled,
            $crate::commands::update_vocab,
            $crate::commands::list_correction_rules,
            $crate::commands::get_expression_profile,
            $crate::commands::clear_expression_profile,
            $crate::commands::get_service_usage,
            $crate::commands::clear_service_usage,
            $crate::commands::add_correction_rule,
            $crate::commands::remove_correction_rule,
            $crate::commands::set_correction_rule_enabled,
            $crate::commands::list_vocab_presets,
            $crate::commands::save_vocab_presets,
            $crate::commands::list_vocab_groups,
            $crate::commands::set_active_vocab_group,
            $crate::commands::write_vocab_group,
            $crate::commands::append_vocab_phrases,
            $crate::commands::start_dictation,
            $crate::commands::stop_dictation,
            $crate::commands::cancel_dictation,
            $crate::commands::start_voice_edit_session,
            $crate::commands::finalize_voice_edit_dictation,
            $crate::commands::start_voice_edit_instruction,
            $crate::commands::finalize_voice_edit_instruction,
            $crate::commands::stop_voice_edit_instruction,
            $crate::commands::commit_voice_edit_session,
            $crate::commands::commit_voice_edit,
            $crate::commands::cancel_voice_edit_session,
            $crate::commands::get_voice_edit_state,
            $crate::commands::voice_edit_window_open,
            $crate::commands::voice_edit_window_close,
            $crate::commands::repolish,
            $crate::commands::list_style_packs,
            $crate::commands::get_app_style_routing,
            $crate::commands::refresh_app_style_catalog,
            $crate::commands::set_app_style_assignment,
            $crate::commands::clear_input_app_history,
            $crate::commands::get_input_app_icons,
            $crate::commands::create_style_pack_from_template,
            $crate::commands::save_style_pack,
            $crate::commands::set_style_pack_icon,
            $crate::commands::read_style_pack_icon,
            $crate::commands::preview_style_pack_runtime,
            $crate::commands::set_active_style_pack,
            $crate::commands::set_style_pack_enabled,
            $crate::commands::reset_builtin_style_pack,
            $crate::commands::delete_style_pack,
            $crate::commands::import_style_pack_from_zip,
            $crate::commands::export_style_pack_to_zip,
            $crate::commands::set_default_polish_mode,
            $crate::commands::set_style_enabled,
            $crate::commands::check_accessibility_permission,
            $crate::commands::request_accessibility_permission,
            $crate::commands::check_microphone_permission,
            $crate::commands::request_microphone_permission,
            $crate::commands::open_system_settings,
            $crate::commands::trigger_microphone_prompt,
            $crate::commands::export_error_log,
            #[cfg(target_os = "android")]
            $crate::commands::export_error_log_to_downloads,
            $crate::commands::get_update_channel,
            $crate::commands::set_update_channel,
            $crate::commands::fetch_latest_beta_release,
            $crate::commands::app_check_update_with_channel,
            $crate::commands::app_update_github_fallback,
            $crate::commands::app_download_and_install_android_update,
            $crate::restart_app,
            $crate::reset_accessibility_permission_and_restart_app,
            $crate::log_client_error,
            #[cfg(local_asr_sherpa)]
            $crate::commands::local_asr_get_settings,
            #[cfg(local_asr_sherpa)]
            $crate::commands::local_asr_storage_settings,
            #[cfg(local_asr_sherpa)]
            $crate::commands::local_asr_set_models_base_dir,
            #[cfg(local_asr_sherpa)]
            $crate::commands::local_asr_activate,
            #[cfg(local_asr_sherpa)]
            $crate::commands::local_asr_set_active_model,
            #[cfg(local_asr_sherpa)]
            $crate::commands::local_asr_set_mirror,
            #[cfg(local_asr_sherpa)]
            $crate::commands::local_asr_list_models,
            #[cfg(local_asr_sherpa)]
            $crate::commands::local_asr_fetch_remote_info,
            #[cfg(local_asr_sherpa)]
            $crate::commands::local_asr_fetch_hf_card,
            #[cfg(local_asr_sherpa)]
            $crate::commands::local_asr_download_model,
            #[cfg(local_asr_sherpa)]
            $crate::commands::local_asr_cancel_download,
            #[cfg(local_asr_sherpa)]
            $crate::commands::local_asr_delete_model,
            #[cfg(local_asr_sherpa)]
            $crate::commands::local_asr_cleanup_incomplete,
            #[cfg(local_asr_sherpa)]
            $crate::commands::local_asr_model_dir,
            #[cfg(local_asr_sherpa)]
            $crate::commands::local_asr_reveal_model_dir,
            #[cfg(local_asr_sherpa)]
            $crate::commands::local_asr_reveal_models_root,
            #[cfg(local_asr_sherpa)]
            $crate::commands::local_asr_test_model,
            #[cfg(local_asr_sherpa)]
            $crate::commands::local_asr_test_channel,
            #[cfg(local_asr_sherpa)]
            $crate::commands::local_asr_engine_status,
            #[cfg(local_asr_sherpa)]
            $crate::commands::local_asr_release_engine,
            #[cfg(local_asr_sherpa)]
            $crate::commands::local_asr_preload,
            #[cfg(local_asr_sherpa)]
            $crate::commands::local_asr_set_keep_loaded_secs,
            #[cfg(local_asr_sherpa)]
            $crate::commands::sherpa_onnx_asr_status,
            #[cfg(local_asr_sherpa)]
            $crate::commands::sherpa_onnx_asr_catalog,
            #[cfg(local_asr_sherpa)]
            $crate::commands::sherpa_onnx_asr_fetch_remote_info,
            #[cfg(local_asr_sherpa)]
            $crate::commands::sherpa_onnx_asr_download_model,
            #[cfg(local_asr_sherpa)]
            $crate::commands::sherpa_onnx_asr_cancel_download,
            #[cfg(local_asr_sherpa)]
            $crate::commands::sherpa_onnx_asr_set_model,
            #[cfg(local_asr_sherpa)]
            $crate::commands::sherpa_onnx_asr_set_language_hint,
            #[cfg(local_asr_sherpa)]
            $crate::commands::sherpa_onnx_asr_prepare,
            #[cfg(local_asr_sherpa)]
            $crate::commands::sherpa_onnx_asr_cancel_prepare,
            #[cfg(local_asr_sherpa)]
            $crate::commands::sherpa_onnx_asr_release,
            #[cfg(local_asr_sherpa)]
            $crate::commands::sherpa_onnx_asr_model_dir,
            #[cfg(local_asr_sherpa)]
            $crate::commands::sherpa_onnx_asr_delete_model,
            #[cfg(local_asr_sherpa)]
            $crate::commands::sherpa_onnx_asr_reveal_model_dir,
        ]
    };
}

#[tauri::command]
fn restart_app(app: AppHandle) {
    restart_on_main_thread(app);
}

fn restart_on_main_thread(app: AppHandle) {
    let handle = app.clone();
    let _ = app.run_on_main_thread(move || handle.restart());
}

#[tauri::command]
fn reset_accessibility_permission_and_restart_app(app: AppHandle) {
    app.restart();
}

#[tauri::command]
fn log_client_error(message: String) {
    const MAX_LEN: usize = 2048;
    let mut sanitized = message.replace(['\n', '\r'], " ");
    if sanitized.len() > MAX_LEN {
        let mut end = MAX_LEN;
        while !sanitized.is_char_boundary(end) {
            end -= 1;
        }
        sanitized.truncate(end);
        sanitized.push_str("…(truncated)");
    }
    log::error!("[client] {sanitized}");
}

pub(crate) fn init_file_logger() {
    use simplelog::{
        ColorChoice, CombinedLogger, ConfigBuilder, LevelFilter, TermLogger, TerminalMode,
        WriteLogger,
    };
    let log_dir = log_dir_path();
    if let Err(e) = std::fs::create_dir_all(&log_dir) {
        eprintln!(
            "[logger] WARN create log dir failed path={}: {e}",
            log_dir.display()
        );
    }
    let log_file = log_dir.join("openless.log");
    if let Err(e) = rotate_log_if_too_large(&log_file) {
        eprintln!("[logger] WARN 日志轮转失败: {e}");
    }
    let config = ConfigBuilder::new().set_time_format_rfc3339().build();
    let mut loggers: Vec<Box<dyn simplelog::SharedLogger>> = vec![TermLogger::new(
        LevelFilter::Info,
        config.clone(),
        TerminalMode::Mixed,
        ColorChoice::Auto,
    )];
    match std::fs::OpenOptions::new()
        .create(true)
        .append(true)
        .open(&log_file)
    {
        Ok(file) => {
            loggers.push(WriteLogger::new(LevelFilter::Info, config, file));
            eprintln!("[logger] file logger ready path={}", log_file.display());
        }
        Err(e) => {
            eprintln!(
                "[logger] ERROR open log file failed path={}: {e}",
                log_file.display()
            );
        }
    }
    let _ = CombinedLogger::init(loggers);
}

fn rotate_log_if_too_large(path: &std::path::Path) -> std::io::Result<()> {
    let Ok(metadata) = std::fs::metadata(path) else {
        return Ok(());
    };
    if metadata.len() <= LOG_ROTATE_LIMIT_BYTES {
        return Ok(());
    }

    let archive = path.with_file_name("openless.log.1");
    match std::fs::remove_file(&archive) {
        Ok(()) => {}
        Err(e) if e.kind() == std::io::ErrorKind::NotFound => {}
        Err(e) => return Err(e),
    }
    std::fs::rename(path, archive)
}

pub fn log_dir_path() -> std::path::PathBuf {
    {
        if let Ok(dir) = crate::persistence::android_log_dir() {
            return dir;
        }
        eprintln!("[logger] ERROR android_log_dir unavailable; file logging disabled");
        return std::path::PathBuf::from("/__openless_android_log_uninitialized__");
    }
}

pub(crate) fn show_main_window<R: Runtime>(app: &AppHandle<R>) {
    if let Some(window) = app.get_webview_window("main") {
        let _ = window.show();
        let _ = window.set_focus();
    }
}

pub(crate) fn request_microphone_from_foreground<R: Runtime>(
    app: &AppHandle<R>,
) -> permissions::PermissionStatus {
    show_main_window(app);
    permissions::request_microphone()
}

pub(crate) fn show_voice_edit_window<R: tauri::Runtime>(app: &AppHandle<R>) -> Result<(), String> {
    if let Err(error) = crate::android::jni::android::with_android_env(|env, context| {
        crate::android::jni::android::open_qa_host(env, context)
    }) {
        log::warn!("[voice-edit] failed to foreground WarmupActivity: {error}");
    }
    app.emit_to("main", "voice-edit:show", serde_json::json!({}))
        .map_err(|e| e.to_string())
}

pub(crate) fn hide_voice_edit_window<R: Runtime>(app: &AppHandle<R>) {
    let _ = app.emit_to("main", "voice-edit:dismiss", serde_json::json!({}));
}

mod capsule_feedback;
mod vocab_card_placement;
