use openless_core::BackendEventKind;

pub(super) fn allowed(command: &str) -> bool {
    #[cfg(all(target_os = "linux", feature = "linux-host"))]
    if matches!(
        command,
        "get_linux_input_plugin_status"
            | "get_linux_global_shortcuts_status"
            | "enable_linux_global_shortcuts"
            | "disable_linux_global_shortcuts"
            | "get_linux_text_access_status"
            | "enable_linux_text_access"
            | "disable_linux_text_access"
            | "get_linux_ibus_status"
            | "enable_linux_ibus"
            | "disable_linux_ibus"
            | "get_linux_remote_desktop_status"
            | "enable_linux_remote_desktop"
            | "disable_linux_remote_desktop"
            | "check_network"
            | "set_qa_hotkey"
    ) {
        return true;
    }
    matches!(
        command,
        "get_desktop_onboarding_state"
            | "save_desktop_guide_progress"
            | "desktop_tutorial_video"
            | "desktop_tutorial_poster"
            | "desktop_about"
            | "desktop_set_typography"
            | "desktop_check_update"
            | "desktop_update_status"
            | "desktop_update_action"
            | "desktop_deepseek_status"
            | "desktop_deepseek_save"
            | "desktop_model_catalog"
            | "desktop_model_action"
            | "desktop_model_download"
            | "desktop_model_cancel"
            | "set_desktop_onboarding_finished"
            | "history"
            | "usage_history"
            | "begin_history_learning"
            | "submit_history_learning"
            | "accept_history_learning"
            | "cancel_history_learning"
            | "read_history_reference_image"
            | "delete_history_reference_image"
            | "pick_quick_note_directory"
            | "get_activity_stats"
            | "get_activity_apps"
            | "get_activity_app_icons"
            | "get_service_usage"
            | "clear_service_usage"
            | "delete_history_entry"
            | "clear_history"
            | "export_audio_recording"
            | "recording_playback"
            | "retranscribe_recording"
            | "repolish"
            | "apply_quick_note_repolish"
            | "get_settings_snapshot"
            | "update_setting_fields"
            | "get_platform_capabilities"
            | "get_hotkey_status"
            | "set_shortcut_recording_active"
            | "get_update_channel"
            | "set_update_channel"
            | "get_remote_input_status"
            | "regenerate_remote_pin"
            | "list_microphone_devices"
            | "preview_recording_cue"
            | "check_accessibility_permission"
            | "check_microphone_permission"
            | "request_accessibility_permission"
            | "request_microphone_permission"
            | "open_system_settings"
            | "plugin:autostart|disable"
            | "plugin:autostart|enable"
            | "plugin:autostart|is_enabled"
            | "set_dictation_hotkey"
            | "set_open_app_hotkey"
            | "set_quick_note_hotkey"
            | "set_selection_polish_hotkey"
            | "set_skip_auto_style_hotkey"
            | "set_switch_style_hotkey"
            | "set_style_pack_hotkeys"
            | "set_translation_hotkey"
            | "ask_window_open"
            | "voice_edit_window_open"
            | "ask_get_entry_settings"
            | "ask_set_entry_settings"
            | "ask_get_context_permission"
            | "ask_set_context_permission"
            | "ask_get_read_permissions"
            | "ask_set_read_permissions"
            | "list_vocab"
            | "pick_vocab_file"
            | "pick_style_pack_icon"
            | "update_vocab"
            | "remove_vocab"
            | "set_vocab_enabled"
            | "list_vocab_groups"
            | "list_vocab_presets"
            | "write_vocab_group"
            | "set_active_vocab_group"
            | "append_vocab_phrases"
            | "delete_vocab_group"
            | "list_pending_corrections"
            | "accept_pending_correction"
            | "reject_pending_correction"
            | "list_correction_rules"
            | "add_correction_rule"
            | "save_correction_rule"
            | "remove_correction_rule"
            | "set_correction_rule_enabled"
            | "list_style_packs"
            | "set_active_style_pack"
            | "set_style_pack_enabled"
            | "read_style_pack_icon"
            | "set_style_pack_icon"
            | "get_input_app_icons"
            | "save_style_pack"
            | "create_style_pack_from_template"
            | "delete_style_pack"
            | "reset_builtin_style_pack"
            | "preview_style_pack_runtime"
            | "import_style_pack_from_zip"
            | "export_style_pack_to_zip"
            | "get_app_style_routing"
            | "set_app_style_assignment"
            | "refresh_app_style_catalog"
            | "clear_input_app_history"
            | "marketplace_auth_status"
            | "marketplace_logout"
            | "marketplace_list"
            | "marketplace_detail"
            | "marketplace_install"
            | "marketplace_like"
            | "marketplace_delete"
            | "marketplace_my_likes"
            | "marketplace_my_packs"
            | "marketplace_upload"
            | "marketplace_download"
            | "github_device_flow_start"
            | "github_device_flow_poll"
            | "github_device_flow_cancel"
            | "get_credentials"
            | "read_channel_credentials"
            | "get_search_settings"
            | "save_search_settings"
            | "experimental_asr_status"
            | "experimental_asr_set_enabled"
            | "experimental_asr_delete"
            | "experimental_asr_acknowledge"
            | "set_credential"
            | "list_provider_descriptors"
            | "list_provider_models"
            | "validate_provider_credentials"
            | "list_channels"
            | "create_channel"
            | "rename_channel"
            | "set_channel_provider_type"
            | "reorder_channels"
            | "delete_channel"
            | "set_channel_enabled"
            | "record_channel_test"
            | "set_active_asr_provider"
            | "set_active_llm_provider"
            | "set_active_omni_provider"
            | "siwc_action"
            | "siwc_models"
            | "siwc_status"
            | "cloud_sync_e2ee_status"
            | "cloud_sync_e2ee_claim_setup_prompt"
            | "cloud_sync_e2ee_refresh_backup_metadata"
            | "cloud_sync_e2ee_get_ui_preferences_snapshot"
            | "cloud_sync_e2ee_set_ui_preferences_checked"
            | "cloud_sync_e2ee_configure_server"
            | "cloud_sync_e2ee_change_password"
            | "set_remote_locale"
            | "cloud_sync_e2ee_sign_in_with_token"
            | "cloud_sync_e2ee_sign_out"
            | "cloud_sync_e2ee_prepare_enable"
            | "cloud_sync_e2ee_create"
            | "cloud_sync_e2ee_unlock"
            | "cloud_sync_e2ee_lock"
            | "cloud_sync_e2ee_sync_now"
            | "cloud_sync_e2ee_set_enabled"
            | "cloud_sync_e2ee_preview_restore"
            | "cloud_sync_e2ee_apply_restore"
            | "cloud_sync_e2ee_delete_remote"
            | "cloud_sync_e2ee_cancel"
            | "debug_asr_hotwords"
            | "debug_read_cursor_context"
            | "export_error_log"
            | "delete_channel_if_blank"
            | "get_expression_profile"
            | "clear_expression_profile"
    )
}

pub(super) fn invalidations(event: &BackendEventKind) -> &'static [&'static str] {
    match event {
        BackendEventKind::BackendStarted | BackendEventKind::CloudSyncRestoreCompleted(_) => &["*"],
        BackendEventKind::PreferencesChanged(_) => &["get_settings_snapshot"],
        BackendEventKind::HistoryChanged(_) => &[
            "history",
            "usage_history",
            "get_activity_stats",
            "get_activity_apps",
            "get_activity_app_icons",
            "get_service_usage",
        ],
        BackendEventKind::VocabularyChanged(_)
        | BackendEventKind::VocabularySuggestionsChanged(_) => &[
            "list_vocab",
            "list_vocab_groups",
            "list_correction_rules",
            "list_pending_corrections",
        ],
        BackendEventKind::StylePacksChanged(_) => &["list_style_packs", "get_app_style_routing"],
        BackendEventKind::CredentialsChanged(_) => {
            &["get_credentials", "list_channels", "get_search_settings"]
        }
        BackendEventKind::LocalAsrEngineChanged(_) => &["experimental_asr_status", "list_channels"],
        BackendEventKind::MicrophoneDevicesChanged => &["list_microphone_devices"],
        BackendEventKind::PermissionChanged(_) => &[
            "check_microphone_permission",
            "check_accessibility_permission",
        ],
        BackendEventKind::HotkeyStatusChanged(_) => &["get_hotkey_status"],
        BackendEventKind::RemoteInputStatusChanged(_) => &["get_remote_input_status"],
        BackendEventKind::CloudSyncStateChanged(_) => &["cloud_sync_e2ee_status"],
        _ => &[],
    }
}
