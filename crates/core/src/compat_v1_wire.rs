//! Version-one preference decoding and migrations, shared by every host.
use std::collections::BTreeMap;

use serde::Deserialize;

use crate::android_types::{
    default_android_insert_strategy, default_android_overlay_activation_mode,
    default_android_overlay_cancel_swipe_direction, default_android_overlay_left_swipe_action,
    default_android_overlay_size_dp, default_android_overlay_trigger,
    normalize_android_insert_strategy, normalize_android_overlay_size_dp,
};
use crate::platform_profile::PlatformProfile;
use crate::shared_types::*;

#[derive(Deserialize)]
#[serde(rename_all = "camelCase")]
struct UserPreferencesWire {
    #[serde(default)]
    hotkey: LegacyHotkeyWire,
    dictation_hotkey: Option<ShortcutBinding>,
    #[serde(default, deserialize_with = "present")]
    default_mode: Option<PolishMode>,
    #[serde(default, deserialize_with = "present")]
    enabled_modes: Option<Vec<PolishMode>>,
    #[serde(default)]
    active_style_pack_id: Option<String>,
    #[serde(default)]
    style_system_prompts: StyleSystemPrompts,
    #[serde(default)]
    custom_style_prompts: CustomStylePrompts,
    #[serde(default = "default_true")]
    launch_at_login: bool,
    #[serde(default = "default_true")]
    show_capsule: bool,
    #[serde(default)]
    capsule_style: CapsuleStyle,
    #[serde(default)]
    capsule_display_mode: CapsuleDisplayMode,
    capsule_display_mode_v2: Option<CapsuleDisplayMode>,
    #[serde(skip_serializing_if = "Option::is_none")]
    translation_shift_tap_count: Option<std::num::NonZeroU8>,
    #[serde(default = "default_true")]
    capsule_transcript_enabled: bool,
    #[serde(default = "default_capsule_transcript_font_size")]
    capsule_transcript_font_size: u8,
    #[serde(default)]
    capsule_transcript_style: CapsuleTranscriptStyle,
    #[serde(default)]
    mute_during_recording: bool,
    #[serde(default)]
    audio_enhancement_enabled: bool,
    #[serde(default)]
    echo_cancellation_enabled: bool,
    #[serde(default)]
    audio_dsp: crate::audio_dsp::AudioDspConfig,
    #[serde(default)]
    stable_transcription_enabled: bool,
    #[serde(default)]
    low_latency_dictation_enabled: bool,
    #[serde(default = "default_true")]
    audio_cue_on_record: bool,
    #[serde(default)]
    silence_auto_stop_enabled: bool,
    #[serde(default = "default_silence_auto_stop_seconds")]
    silence_auto_stop_seconds: f32,
    #[serde(default)]
    enter_to_finish_recording: bool,
    #[serde(default)]
    microphone_device_name: String,
    #[serde(default)]
    smart_microphone_enabled: bool,
    #[serde(default)]
    smart_microphone_excluded_devices: Vec<String>,
    #[serde(default)]
    voice_activation_enabled: bool,
    #[serde(default)]
    voice_activation_hotkey_linked: bool,
    #[serde(default = "default_true")]
    voice_activation_wake_enabled: bool,
    #[serde(default = "default_true")]
    voice_activation_finish_enabled: bool,
    #[serde(default = "default_voice_activation_wake_phrase")]
    voice_activation_wake_phrase: String,
    #[serde(default = "default_voice_activation_finish_phrase")]
    voice_activation_finish_phrase: String,
    #[serde(default = "default_true")]
    voice_activation_timeout_enabled: bool,
    #[serde(default = "default_voice_activation_timeout_seconds")]
    voice_activation_timeout_seconds: u32,
    #[serde(default, deserialize_with = "present")]
    active_asr_provider: Option<String>,
    #[serde(default, deserialize_with = "present")]
    active_llm_provider: Option<String>,
    #[serde(default = "default_pipeline_mode")]
    pipeline_mode: PipelineMode,
    #[serde(default = "default_multimodal_pipeline_enabled")]
    multimodal_pipeline_enabled: bool,
    #[serde(default = "default_active_omni_provider")]
    active_omni_provider: String,
    #[serde(default)]
    llm_thinking_enabled: bool,
    #[serde(default = "default_true")]
    use_system_proxy: bool,
    #[serde(default, deserialize_with = "present")]
    insert_at_current_cursor: Option<bool>,
    #[serde(default)]
    auto_enter_after_insert: bool,
    #[serde(default)]
    auto_enter_after_insert_delay_ms: u32,
    #[serde(default = "default_true")]
    restore_clipboard_after_paste: bool,
    #[serde(default)]
    paste_shortcut: PasteShortcut,
    #[serde(default = "default_true")]
    allow_non_tsf_insertion_fallback: bool,
    #[serde(default)]
    windows_insertion_mode: WindowsInsertionMode,
    #[serde(
        default,
        rename = "windowsSendInputNewlineMode",
        alias = "windowsSendinputNewlineMode"
    )]
    windows_sendinput_newline_mode: WindowsSendInputNewlineMode,
    #[serde(default)]
    macos_newline_mode: MacosNewlineMode,
    #[serde(
        default,
        rename = "windowsSendInputInsertionOnly",
        alias = "windowsSendinputInsertionOnly"
    )]
    windows_sendinput_insertion_only: bool,
    #[serde(default = "default_true", rename = "windowsShowOpenlessInKeyboardList")]
    windows_show_openless_in_keyboard_list: bool,
    #[serde(default = "default_working_languages")]
    working_languages: Vec<String>,
    #[serde(default)]
    translation_target_language: String,
    #[serde(default)]
    translation_target_languages: Vec<String>,
    #[serde(default)]
    chinese_script_preference: ChineseScriptPreference,
    #[serde(default)]
    output_language_preference: OutputLanguagePreference,
    #[serde(default, deserialize_with = "present")]
    qa_hotkey: Option<Option<ShortcutBinding>>,
    #[serde(default = "default_qa_companion_key")]
    qa_companion_key: String,
    #[serde(default = "default_true")]
    dictation_references_enabled: bool,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    qa_shortcut_behavior: Option<QaShortcutBehavior>,
    #[serde(default)]
    quick_note_hotkey: Option<ShortcutBinding>,
    /// Outer `None` means the field was absent in a pre-Selection-Polish file;
    /// `Some(None)` means the user explicitly disabled it.
    #[serde(default, deserialize_with = "present")]
    selection_polish_hotkey: Option<Option<ShortcutBinding>>,
    #[serde(default = "default_active_style_pack_id")]
    selection_polish_style_pack_id: String,
    #[serde(default)]
    selection_polish_output_mode: SelectionPolishOutputMode,
    #[serde(default)]
    selection_voice_enabled: bool,
    #[serde(default)]
    voice_edit_enabled: bool,
    #[serde(default)]
    selection_voice_intent_mode: SelectionVoiceIntentMode,
    #[serde(default)]
    selection_voice_manual_intent: SelectionVoiceManualIntent,
    #[serde(default = "default_selection_voice_edit_keywords")]
    selection_voice_edit_keywords: Vec<String>,
    #[serde(default)]
    selection_voice_edit_plan_format: crate::edit_plan::EditPlanFormat,
    #[serde(default)]
    selection_voice_edit_system_prompt: String,
    #[serde(default)]
    qa_save_history: bool,
    custom_combo_hotkey: Option<ComboBinding>,
    translation_hotkey: Option<ShortcutBinding>,
    skip_auto_style_hotkey: Option<ShortcutBinding>,
    #[serde(default)]
    skip_auto_style_picker_enabled: bool,
    #[serde(default, deserialize_with = "present")]
    switch_style_hotkey: Option<Option<ShortcutBinding>>,
    #[serde(default, deserialize_with = "present")]
    open_app_hotkey: Option<Option<ShortcutBinding>>,
    #[serde(default)]
    style_pack_hotkeys: Vec<StylePackHotkey>,
    #[serde(default)]
    testing_features_enabled: bool,
    #[serde(default)]
    coding_agent_enabled: bool,
    #[serde(default = "default_coding_agent_provider")]
    coding_agent_provider: String,
    #[serde(default)]
    coding_agent_model: Option<String>,
    #[serde(default = "default_coding_agent_permission_mode")]
    coding_agent_permission_mode: String,
    #[serde(default)]
    coding_agent_workdir: Option<String>,
    #[serde(default)]
    coding_agent_exe: Option<String>,
    #[serde(default = "default_coding_agent_voice_hotkey")]
    coding_agent_voice_hotkey: Option<ShortcutBinding>,
    #[serde(default = "default_coding_agent_panel_hotkey")]
    coding_agent_panel_hotkey: Option<ShortcutBinding>,
    #[serde(default)]
    coding_agent_quick_hotkey: Option<ShortcutBinding>,
    #[serde(default)]
    remote_input_enabled: bool,
    #[serde(default = "default_remote_input_port")]
    remote_input_port: u16,
    #[serde(default)]
    remote_input_pin: String,
    #[serde(default = "default_remote_input_mode")]
    remote_input_default_mode: String,
    #[serde(default = "default_local_asr_model")]
    local_asr_active_model: String,
    /// `None` preserves "the field was absent in the old config" for local ASR model preference migration.
    #[serde(default)]
    local_whisper_active_model: Option<String>,
    #[serde(default = "default_local_asr_mirror")]
    local_asr_mirror: String,
    #[serde(default = "default_local_asr_keep_loaded_secs")]
    local_asr_keep_loaded_secs: u32,
    #[serde(default)]
    local_asr_models_base_dir: String,
    #[serde(default = "default_foundry_local_asr_model")]
    foundry_local_asr_model: String,
    #[serde(default = "default_foundry_local_runtime_source")]
    foundry_local_runtime_source: String,
    #[serde(default)]
    foundry_local_asr_language_hint: String,
    #[serde(default = "default_local_asr_keep_loaded_secs")]
    foundry_local_asr_keep_loaded_secs: u32,
    #[serde(default = "default_sherpa_onnx_model")]
    sherpa_onnx_model: String,
    #[serde(default)]
    sherpa_onnx_language_hint: String,
    #[serde(default = "default_local_asr_keep_loaded_secs")]
    sherpa_onnx_keep_loaded_secs: u32,
    #[serde(default)]
    local_asr_fallback_enabled: bool,
    #[serde(default)]
    asr_failover_channels: Vec<BackupChannel>,
    #[serde(default)]
    llm_failover_channels: Vec<BackupChannel>,
    #[serde(default)]
    update_channel: UpdateChannel,
    #[serde(default)]
    update_channel_explicit: Option<bool>,
    #[serde(default = "default_history_retention_days")]
    history_retention_days: u32,
    #[serde(default = "default_polish_context_window_minutes")]
    polish_context_window_minutes: u32,
    #[serde(default = "default_polish_skip_max_chars")]
    polish_skip_max_chars: u32,
    #[serde(default)]
    polish_strategy_enabled: bool,
    #[serde(default)]
    polish_strategy_script: String,
    #[serde(default = "default_true")]
    start_minimized: bool,
    #[serde(default)]
    theme_mode: ThemeMode,
    #[serde(default = "default_true")]
    streaming_insert: bool,
    #[serde(default)]
    streaming_insert_default_migrated: bool,
    #[serde(default = "default_true")]
    streaming_insert_save_clipboard: bool,
    #[serde(default)]
    windows_composition_input: bool,
    #[serde(default)]
    macos_composition_input: bool,
    #[serde(default = "default_true")]
    cursor_context_enabled: bool,
    #[serde(default = "default_true")]
    vocabulary_learning_enabled: bool,
    #[serde(default = "default_true")]
    expression_learning_enabled: bool,
    #[serde(default)]
    vocabulary_learning_settings: VocabularyLearningSettings,
    #[serde(default = "default_true")]
    show_overview_activity_heatmap: bool,
    #[serde(default)]
    stacked_row_layout: bool,
    #[serde(default)]
    conservative_layout: bool,
    #[serde(default = "default_true")]
    auto_update_check: bool,
    #[serde(default)]
    history_max_entries: Option<u32>,
    #[serde(default = "default_true")]
    record_audio_for_debug: bool,
    #[serde(default = "default_true")]
    debug_archive_processed: bool,
    #[serde(default)]
    debug_archive_raw: bool,
    #[serde(default)]
    aec_reference_device_name: String,
    #[serde(default)]
    audio_recording_max_entries: Option<u32>,
    #[serde(default)]
    quick_note_export_directory: String,
    #[serde(default)]
    marketplace_base_url: String,
    #[serde(default)]
    marketplace_dev_login: String,
    #[serde(default = "default_android_insert_strategy")]
    android_insert_strategy: AndroidInsertStrategy,
    #[serde(default = "default_android_overlay_trigger")]
    android_overlay_trigger: AndroidOverlayTrigger,
    #[serde(default = "default_android_overlay_activation_mode")]
    android_overlay_activation_mode: AndroidOverlayActivationMode,
    #[serde(default = "default_android_overlay_left_swipe_action")]
    android_overlay_left_swipe_action: AndroidOverlayLeftSwipeAction,
    #[serde(default = "default_android_overlay_cancel_swipe_direction")]
    android_overlay_cancel_swipe_direction: AndroidOverlayCancelSwipeDirection,
    #[serde(default)]
    android_overlay_gesture_actions: Option<AndroidOverlayGestureActions>,
    #[serde(default = "default_android_overlay_size_dp")]
    android_overlay_size_dp: u32,
    #[serde(default)]
    splash_seen_version: String,
    #[serde(default)]
    sync_custom_server_origin: Option<String>,
    #[serde(flatten)]
    extensions: UniqueExtensions,
}

struct UniqueExtensions(BTreeMap<String, serde_json::Value>);

impl<'de> Deserialize<'de> for UniqueExtensions {
    fn deserialize<D: serde::Deserializer<'de>>(deserializer: D) -> Result<Self, D::Error> {
        struct ExtensionsVisitor;

        impl<'de> serde::de::Visitor<'de> for ExtensionsVisitor {
            type Value = UniqueExtensions;

            fn expecting(&self, formatter: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
                formatter.write_str("unique preference keys")
            }

            fn visit_map<A: serde::de::MapAccess<'de>>(
                self,
                mut map: A,
            ) -> Result<Self::Value, A::Error> {
                let mut extensions = BTreeMap::new();
                while let Some(key) = map.next_key::<String>()? {
                    if extensions.contains_key(&key) {
                        return Err(serde::de::Error::custom(format!(
                            "duplicate preference key: {key}"
                        )));
                    }
                    extensions.insert(key, map.next_value()?);
                }
                Ok(UniqueExtensions(extensions))
            }
        }

        deserializer.deserialize_map(ExtensionsVisitor)
    }
}

// Distinguish an absent field (use the supplied profile/default) from a present
// value, including explicit null on clearable shortcuts.
fn present<'de, D, T>(deserializer: D) -> Result<Option<T>, D::Error>
where
    D: serde::Deserializer<'de>,
    T: Deserialize<'de>,
{
    T::deserialize(deserializer).map(Some)
}

#[derive(Default, Deserialize)]
struct LegacyHotkeyWire {
    #[serde(default, deserialize_with = "present")]
    trigger: Option<HotkeyTrigger>,
    #[serde(default, deserialize_with = "present")]
    mode: Option<HotkeyMode>,
    keys: Option<Vec<HotkeyKey>>,
}

/// Migrates the legacy shared `localAsrActiveModel` into the separate Qwen /
/// Whisper preferences.
///
/// The old field was shared by both providers, so a straight string copy is
/// wrong: a Qwen legacy value leaves Whisper at its default; a legacy value
/// mistakenly stored as a Whisper id migrates to Whisper and Qwen resets to
/// its default. When the new field exists explicitly it wins, but only
/// Whisper model ids are accepted.
fn migrate_local_asr_models(
    legacy_model: String,
    whisper_model: Option<String>,
) -> (String, String) {
    let legacy_id = crate::local_asr_catalog::LocalAsrModelId::from_wire_id(&legacy_model);
    let qwen_model = legacy_id
        .filter(|id| id.is_qwen())
        .map(|id| id.as_str().to_string())
        .unwrap_or_else(default_local_asr_model);
    let migrated_whisper = match whisper_model {
        Some(model) => crate::local_asr_catalog::LocalAsrModelId::from_wire_id(&model)
            .filter(|id| id.is_whisper())
            .map(|id| id.as_str().to_string())
            .unwrap_or_else(default_local_whisper_model),
        None => legacy_id
            .filter(|id| id.is_whisper())
            .map(|id| id.as_str().to_string())
            .unwrap_or_else(default_local_whisper_model),
    };
    (qwen_model, migrated_whisper)
}

impl UserPreferencesWire {
    fn resolve(self, profile: &PlatformProfile) -> Result<UserPreferences, serde_json::Error> {
        let wire = self;
        let defaults = UserPreferences::default_for_profile(profile);
        let hotkey = HotkeyBinding {
            trigger: wire.hotkey.trigger.unwrap_or(defaults.hotkey.trigger),
            mode: wire.hotkey.mode.unwrap_or(defaults.hotkey.mode),
            keys: wire.hotkey.keys,
        };
        let default_mode = wire.default_mode.unwrap_or(defaults.default_mode);
        let qa_hotkey = wire.qa_hotkey.unwrap_or(defaults.qa_hotkey);
        let switch_style_hotkey = wire
            .switch_style_hotkey
            .unwrap_or(defaults.switch_style_hotkey);
        let open_app_hotkey = wire.open_app_hotkey.unwrap_or(defaults.open_app_hotkey);
        let dictation_hotkey = match wire.dictation_hotkey {
            Some(binding) => binding,
            None => default_dictation_hotkey_from_legacy(&hotkey, &wire.custom_combo_hotkey)
                .map_err(<serde_json::Error as serde::de::Error>::custom)?,
        };
        let selection_polish_hotkey_was_missing = wire.selection_polish_hotkey.is_none();
        let mut selection_polish_hotkey = wire
            .selection_polish_hotkey
            .unwrap_or(defaults.selection_polish_hotkey);
        if selection_polish_hotkey_was_missing {
            // The 1.3.15 selection-polish default key (Windows = right Alt)
            // must not steal or collide with an existing user binding:
            // - Users who never customized the recording key (still the
            //   historical Right Control default): keep the new feature off
            //   so the right Alt global key doesn't disturb existing habits;
            // - Overlap with the recording key (strings may differ but the
            //   physical key matches, e.g. legacy rightAlt derives
            //   RightOption while the default is RightAlt): disable as well,
            //   otherwise every settings save is rejected by hotkey-conflict
            //   validation and all changes are lost (#904).
            let legacy_default_user = profile
                .hotkeys
                .migrate_legacy_default_right_control_on_empty_selection
                && is_right_control_modifier_shortcut(&dictation_hotkey);
            let default_taken_by_dictation =
                selection_polish_hotkey.as_ref().is_some_and(|binding| {
                    crate::shortcut_types::bindings_overlap_with_rules(
                        binding,
                        &dictation_hotkey,
                        profile.shortcut_rules.as_ref(),
                    )
                });
            if legacy_default_user || default_taken_by_dictation {
                selection_polish_hotkey = None;
            }
        }
        let streaming_insert_default_migrated = wire.streaming_insert_default_migrated;
        let streaming_insert = if streaming_insert_default_migrated {
            wire.streaming_insert
        } else {
            true
        };
        let (local_asr_active_model, local_whisper_active_model) =
            migrate_local_asr_models(wire.local_asr_active_model, wire.local_whisper_active_model);
        let update_channel_explicit = wire
            .update_channel_explicit
            .unwrap_or(matches!(wire.update_channel, UpdateChannel::Beta));
        let android_overlay_gesture_actions =
            wire.android_overlay_gesture_actions
                .unwrap_or_else(|| AndroidOverlayGestureActions {
                    up: if wire.android_overlay_cancel_swipe_direction
                        == AndroidOverlayCancelSwipeDirection::Up
                    {
                        AndroidOverlayGestureAction::Cancel
                    } else {
                        AndroidOverlayGestureAction::None
                    },
                    down: if wire.android_overlay_cancel_swipe_direction
                        == AndroidOverlayCancelSwipeDirection::Down
                    {
                        AndroidOverlayGestureAction::Cancel
                    } else {
                        AndroidOverlayGestureAction::None
                    },
                    left: match wire.android_overlay_left_swipe_action {
                        AndroidOverlayLeftSwipeAction::Translation => {
                            AndroidOverlayGestureAction::Translation
                        }
                        AndroidOverlayLeftSwipeAction::StylePack => {
                            AndroidOverlayGestureAction::StylePack
                        }
                    },
                    right: AndroidOverlayGestureAction::None,
                });

        let skip_auto_style_hotkey = wire.skip_auto_style_hotkey.clone().unwrap_or_else(|| {
            let proposed = defaults.skip_auto_style_hotkey;
            // A newly introduced default must never steal an existing user's key.
            let occupied = [
                Some(&dictation_hotkey),
                wire.translation_hotkey.as_ref(),
                qa_hotkey.as_ref().filter(|_| profile.hotkeys.supports_qa_hotkey),
                switch_style_hotkey.as_ref(),
                open_app_hotkey.as_ref(),
                wire.quick_note_hotkey.as_ref(),
                wire.coding_agent_voice_hotkey.as_ref()
                    .filter(|_| profile.hotkeys.supports_less_computer_hotkeys),
                wire.coding_agent_panel_hotkey.as_ref()
                    .filter(|_| profile.hotkeys.supports_less_computer_hotkeys),
                wire.coding_agent_quick_hotkey.as_ref()
                    .filter(|_| profile.hotkeys.supports_less_computer_hotkeys),
                selection_polish_hotkey.as_ref(),
            ]
            .into_iter()
            .flatten()
            .any(|other| {
                crate::shortcut_types::bindings_overlap_with_rules(
                    &proposed,
                    other,
                    profile.shortcut_rules.as_ref(),
                )
            });
            if occupied {
                ShortcutBinding::unassigned()
            } else {
                proposed
            }
        });
        // Older previews assigned bare Alt on Windows. Until a paired,
        // menu-safe native implementation is verified, migrate modifier taps
        // to unassigned; custom global combinations remain available.
        let skip_auto_style_hotkey = if profile
            .shortcut_rules
            .rejects_single_modifier_skip_auto_style()
            && crate::shortcut_types::legacy_modifier_trigger(&skip_auto_style_hotkey).is_some()
        {
            ShortcutBinding::unassigned()
        } else {
            skip_auto_style_hotkey
        };
        Ok(UserPreferences {
            hotkey,
            dictation_hotkey,
            default_mode,
            enabled_modes: wire.enabled_modes.unwrap_or(defaults.enabled_modes),
            active_style_pack_id: wire
                .active_style_pack_id
                .filter(|id| !id.trim().is_empty())
                .unwrap_or_else(|| builtin_style_pack_id(default_mode).to_string()),
            style_system_prompts: wire
                .style_system_prompts
                .with_legacy_custom_prompts(&wire.custom_style_prompts),
            custom_style_prompts: wire.custom_style_prompts,
            launch_at_login: wire.launch_at_login,
            show_capsule: wire.show_capsule,
            capsule_style: wire.capsule_style,
            capsule_display_mode: wire
                .capsule_display_mode_v2
                .unwrap_or(wire.capsule_display_mode),
            capsule_display_mode_v2: wire
                .capsule_display_mode_v2
                .or_else(|| wire.capsule_display_mode.extended_sync_mode()),
            translation_shift_tap_count: wire.translation_shift_tap_count,
            capsule_transcript_enabled: wire.capsule_transcript_enabled,
            capsule_transcript_font_size: wire.capsule_transcript_font_size.clamp(12, 20),
            capsule_transcript_style: wire.capsule_transcript_style,
            mute_during_recording: wire.mute_during_recording,
            audio_enhancement_enabled: wire.audio_enhancement_enabled,
            echo_cancellation_enabled: wire.echo_cancellation_enabled,
            audio_dsp: wire.audio_dsp.normalized(),
            stable_transcription_enabled: wire.stable_transcription_enabled,
            low_latency_dictation_enabled: wire.low_latency_dictation_enabled,
            audio_cue_on_record: wire.audio_cue_on_record,
            silence_auto_stop_enabled: wire.silence_auto_stop_enabled,
            silence_auto_stop_seconds: wire.silence_auto_stop_seconds,
            enter_to_finish_recording: wire.enter_to_finish_recording,
            microphone_device_name: wire.microphone_device_name,
            smart_microphone_enabled: wire.smart_microphone_enabled,
            smart_microphone_excluded_devices: wire.smart_microphone_excluded_devices,
            voice_activation_enabled: wire.voice_activation_enabled,
            voice_activation_hotkey_linked: wire.voice_activation_hotkey_linked,
            voice_activation_wake_enabled: wire.voice_activation_wake_enabled,
            voice_activation_finish_enabled: wire.voice_activation_finish_enabled,
            voice_activation_wake_phrase: wire.voice_activation_wake_phrase,
            voice_activation_finish_phrase: wire.voice_activation_finish_phrase,
            voice_activation_timeout_enabled: wire.voice_activation_timeout_enabled,
            voice_activation_timeout_seconds: wire.voice_activation_timeout_seconds.clamp(
                crate::voice_activation::MIN_TIMEOUT_SECONDS,
                crate::voice_activation::MAX_TIMEOUT_SECONDS,
            ),
            active_asr_provider: wire
                .active_asr_provider
                .unwrap_or(defaults.active_asr_provider),
            active_llm_provider: wire
                .active_llm_provider
                .unwrap_or(defaults.active_llm_provider),
            pipeline_mode: wire.pipeline_mode,
            multimodal_pipeline_enabled: wire.multimodal_pipeline_enabled,
            active_omni_provider: wire.active_omni_provider,
            llm_thinking_enabled: wire.llm_thinking_enabled,
            use_system_proxy: wire.use_system_proxy,
            insert_at_current_cursor: wire
                .insert_at_current_cursor
                .unwrap_or(defaults.insert_at_current_cursor),
            auto_enter_after_insert: wire.auto_enter_after_insert,
            auto_enter_after_insert_delay_ms: wire
                .auto_enter_after_insert_delay_ms
                .min(AUTO_ENTER_AFTER_INSERT_MAX_DELAY_MS),
            restore_clipboard_after_paste: wire.restore_clipboard_after_paste,
            paste_shortcut: wire.paste_shortcut,
            allow_non_tsf_insertion_fallback: wire.allow_non_tsf_insertion_fallback,
            windows_insertion_mode: resolve_windows_insertion_mode(
                wire.windows_insertion_mode,
                wire.windows_sendinput_insertion_only,
            ),
            windows_sendinput_newline_mode: wire.windows_sendinput_newline_mode,
            macos_newline_mode: wire.macos_newline_mode,
            windows_sendinput_insertion_only: resolve_windows_sendinput_insertion_only_legacy(
                wire.windows_insertion_mode,
                wire.windows_sendinput_insertion_only,
            ),
            windows_show_openless_in_keyboard_list: wire.windows_show_openless_in_keyboard_list,
            working_languages: wire.working_languages,
            translation_target_language: wire.translation_target_language,
            translation_target_languages: wire.translation_target_languages,
            chinese_script_preference: wire.chinese_script_preference,
            output_language_preference: wire.output_language_preference,
            // Capability gates affect registration only. An older or different
            // host can still own this user's configured shortcut.
            qa_hotkey,
            qa_companion_key: wire.qa_companion_key,
            dictation_references_enabled: wire.dictation_references_enabled,
            qa_shortcut_behavior: wire.qa_shortcut_behavior,
            quick_note_hotkey: wire.quick_note_hotkey,
            selection_polish_hotkey,
            selection_polish_style_pack_id: wire.selection_polish_style_pack_id,
            selection_polish_output_mode: wire.selection_polish_output_mode,
            selection_voice_enabled: wire.selection_voice_enabled,
            voice_edit_enabled: wire.voice_edit_enabled,
            selection_voice_intent_mode: wire.selection_voice_intent_mode,
            selection_voice_manual_intent: wire.selection_voice_manual_intent,
            selection_voice_edit_keywords: wire.selection_voice_edit_keywords,
            selection_voice_edit_plan_format: wire.selection_voice_edit_plan_format,
            selection_voice_edit_system_prompt: wire.selection_voice_edit_system_prompt,
            qa_save_history: wire.qa_save_history,
            testing_features_enabled: wire.testing_features_enabled,
            coding_agent_enabled: wire.coding_agent_enabled,
            coding_agent_provider: wire.coding_agent_provider,
            coding_agent_model: wire.coding_agent_model,
            coding_agent_permission_mode: wire.coding_agent_permission_mode,
            coding_agent_workdir: wire.coding_agent_workdir,
            coding_agent_exe: wire.coding_agent_exe,
            coding_agent_voice_hotkey: wire.coding_agent_voice_hotkey,
            coding_agent_panel_hotkey: wire.coding_agent_panel_hotkey,
            coding_agent_quick_hotkey: wire.coding_agent_quick_hotkey,
            remote_input_enabled: wire.remote_input_enabled,
            remote_input_port: wire.remote_input_port,
            remote_input_pin: wire.remote_input_pin,
            remote_input_default_mode: wire.remote_input_default_mode,
            custom_combo_hotkey: wire.custom_combo_hotkey,
            translation_hotkey: wire
                .translation_hotkey
                .unwrap_or_else(default_translation_hotkey),
            skip_auto_style_hotkey,
            skip_auto_style_picker_enabled: wire.skip_auto_style_picker_enabled,
            switch_style_hotkey,
            open_app_hotkey,
            style_pack_hotkeys: wire.style_pack_hotkeys,
            local_asr_active_model,
            local_whisper_active_model,
            local_asr_mirror: wire.local_asr_mirror,
            local_asr_keep_loaded_secs: wire.local_asr_keep_loaded_secs,
            local_asr_models_base_dir: wire.local_asr_models_base_dir,
            foundry_local_asr_model: wire.foundry_local_asr_model,
            foundry_local_runtime_source:
                crate::local_asr_catalog::normalize_foundry_runtime_source(
                    &wire.foundry_local_runtime_source,
                ),
            foundry_local_asr_language_hint: wire.foundry_local_asr_language_hint,
            foundry_local_asr_keep_loaded_secs: wire.foundry_local_asr_keep_loaded_secs,
            sherpa_onnx_model: wire.sherpa_onnx_model,
            sherpa_onnx_language_hint: wire.sherpa_onnx_language_hint,
            sherpa_onnx_keep_loaded_secs: wire.sherpa_onnx_keep_loaded_secs,
            local_asr_fallback_enabled: wire.local_asr_fallback_enabled,
            asr_failover_channels: wire.asr_failover_channels,
            llm_failover_channels: wire.llm_failover_channels,
            update_channel: wire.update_channel,
            update_channel_explicit,
            history_retention_days: wire.history_retention_days,
            polish_context_window_minutes: wire.polish_context_window_minutes,
            polish_skip_max_chars: wire.polish_skip_max_chars,
            polish_strategy_enabled: wire.polish_strategy_enabled,
            polish_strategy_script: wire.polish_strategy_script,
            start_minimized: wire.start_minimized,
            theme_mode: wire.theme_mode,
            streaming_insert,
            streaming_insert_default_migrated: true,
            streaming_insert_save_clipboard: wire.streaming_insert_save_clipboard,
            windows_composition_input: wire.windows_composition_input,
            macos_composition_input: wire.macos_composition_input,
            cursor_context_enabled: wire.cursor_context_enabled,
            vocabulary_learning_enabled: wire.vocabulary_learning_enabled,
            expression_learning_enabled: wire.expression_learning_enabled,
            vocabulary_learning_settings: wire.vocabulary_learning_settings.normalized(),
            show_overview_activity_heatmap: wire.show_overview_activity_heatmap,
            stacked_row_layout: wire.stacked_row_layout,
            conservative_layout: wire.conservative_layout,
            auto_update_check: wire.auto_update_check,
            history_max_entries: wire.history_max_entries,
            record_audio_for_debug: wire.record_audio_for_debug,
            debug_archive_processed: wire.debug_archive_processed,
            debug_archive_raw: wire.debug_archive_raw,
            aec_reference_device_name: wire.aec_reference_device_name,
            audio_recording_max_entries: wire.audio_recording_max_entries,
            quick_note_export_directory: wire.quick_note_export_directory,
            marketplace_base_url: wire.marketplace_base_url,
            marketplace_dev_login: wire.marketplace_dev_login,
            android_insert_strategy: normalize_android_insert_strategy(
                wire.android_insert_strategy,
            ),
            android_overlay_trigger: wire.android_overlay_trigger.normalized(),
            android_overlay_activation_mode: wire.android_overlay_activation_mode,
            android_overlay_left_swipe_action: wire.android_overlay_left_swipe_action,
            android_overlay_cancel_swipe_direction: wire.android_overlay_cancel_swipe_direction,
            android_overlay_gesture_actions,
            android_overlay_size_dp: normalize_android_overlay_size_dp(
                wire.android_overlay_size_dp,
            ),
            splash_seen_version: wire.splash_seen_version,
            sync_custom_server_origin: wire.sync_custom_server_origin,
            host_extensions: wire
                .extensions
                .0
                .into_iter()
                .filter(|(key, _)| profile.preference_extension(key).is_some())
                .collect(),
        })
    }
}

impl UserPreferences {
    pub fn decode_with_profile(
        bytes: &[u8],
        profile: &PlatformProfile,
    ) -> Result<Self, serde_json::Error> {
        serde_json::from_slice::<UserPreferencesWire>(bytes)?.resolve(profile)
    }

    pub fn decode_value_with_profile(
        value: serde_json::Value,
        profile: &PlatformProfile,
    ) -> Result<Self, serde_json::Error> {
        serde_json::from_value::<UserPreferencesWire>(value)?.resolve(profile)
    }

    pub fn salvage_from_json_bytes(bytes: &[u8], profile: &PlatformProfile) -> Self {
        Self::salvage_from_json_bytes_with_profile(bytes, profile)
    }

    /// Rescue valid fields independently, then run the normal cross-field migrations.
    pub fn salvage_from_json_bytes_with_profile(bytes: &[u8], profile: &PlatformProfile) -> Self {
        let Ok(serde_json::Value::Object(mut map)) =
            serde_json::from_slice::<serde_json::Value>(bytes)
        else {
            return Self::default_for_profile(profile);
        };

        normalize_preference_aliases(&mut map);

        let mut cleaned = serde_json::Map::new();
        for (key, value) in map {
            if preference_field_is_valid(&key, &value) {
                cleaned.insert(key, value);
            } else {
                log::warn!("[prefs] salvage dropping unparseable field: {key}");
            }
        }

        match Self::decode_value_with_profile(serde_json::Value::Object(cleaned.clone()), profile) {
            Ok(prefs) => prefs,
            Err(err) => {
                if let Some(prefs) = salvage_without_incomplete_legacy_hotkey(cleaned, profile) {
                    return prefs;
                }
                log::warn!(
                    "[prefs] salvage still failed after field filtering: {err}; using defaults"
                );
                Self::default_for_profile(profile)
            }
        }
    }
}

fn preference_field_is_valid(key: &str, value: &serde_json::Value) -> bool {
    let probe =
        serde_json::Value::Object(std::iter::once((key.to_string(), value.clone())).collect());
    serde_json::from_value::<UserPreferencesWire>(probe).is_ok()
}

const PREFERENCE_ALIASES: [(&str, &str); 2] = [
    ("windowsSendInputNewlineMode", "windowsSendinputNewlineMode"),
    (
        "windowsSendInputInsertionOnly",
        "windowsSendinputInsertionOnly",
    ),
];

pub(crate) fn is_preference_alias(key: &str) -> bool {
    PREFERENCE_ALIASES.iter().any(|(_, alias)| *alias == key)
}

pub(crate) fn is_retired_preference_key(key: &str) -> bool {
    matches!(key, "dictationReferenceKey" | "lowMemoryBackgroundEnabled")
}

fn normalize_preference_aliases(map: &mut serde_json::Map<String, serde_json::Value>) {
    for (canonical, alias) in PREFERENCE_ALIASES {
        let Some(alias_value) = map.remove(alias) else {
            continue;
        };
        let canonical_valid = map
            .get(canonical)
            .map(|value| preference_field_is_valid(canonical, value));
        let alias_valid = preference_field_is_valid(canonical, &alias_value);

        match canonical_valid {
            None => {
                map.insert(canonical.to_string(), alias_value);
            }
            Some(true) => log::warn!(
                "[prefs] salvage dropping duplicate legacy alias {alias}; canonical {canonical} wins"
            ),
            Some(false) if alias_valid => {
                log::warn!(
                    "[prefs] salvage replacing invalid canonical {canonical} with valid legacy alias {alias}"
                );
                map.insert(canonical.to_string(), alias_value);
            }
            Some(false) => {}
        }
    }
}

fn salvage_without_incomplete_legacy_hotkey(
    mut map: serde_json::Map<String, serde_json::Value>,
    profile: &PlatformProfile,
) -> Option<UserPreferences> {
    let is_custom_legacy_hotkey = map
        .get("hotkey")
        .and_then(|value| value.get("trigger"))
        .and_then(serde_json::Value::as_str)
        == Some("custom");
    if !is_custom_legacy_hotkey {
        return None;
    }

    let has_dictation_hotkey = map
        .get("dictationHotkey")
        .and_then(|value| serde_json::from_value::<Option<ShortcutBinding>>(value.clone()).ok())
        .flatten()
        .is_some();
    let has_custom_combo_hotkey = map
        .get("customComboHotkey")
        .and_then(|value| serde_json::from_value::<Option<ComboBinding>>(value.clone()).ok())
        .flatten()
        .is_some();
    if has_dictation_hotkey || has_custom_combo_hotkey {
        return None;
    }

    map.remove("hotkey");
    UserPreferences::decode_value_with_profile(serde_json::Value::Object(map), profile).ok()
}

impl<'de> Deserialize<'de> for UserPreferences {
    fn deserialize<D>(deserializer: D) -> Result<Self, D::Error>
    where
        D: serde::Deserializer<'de>,
    {
        UserPreferencesWire::deserialize(deserializer)?
            .resolve(&PlatformProfile::portable())
            .map_err(serde::de::Error::custom)
    }
}

fn resolve_windows_insertion_mode(
    mode: WindowsInsertionMode,
    legacy_sendinput_only: bool,
) -> WindowsInsertionMode {
    if mode != WindowsInsertionMode::Tsf {
        mode
    } else if legacy_sendinput_only {
        WindowsInsertionMode::SendInput
    } else {
        WindowsInsertionMode::Tsf
    }
}

fn resolve_windows_sendinput_insertion_only_legacy(
    mode: WindowsInsertionMode,
    legacy_sendinput_only: bool,
) -> bool {
    resolve_windows_insertion_mode(mode, legacy_sendinput_only) == WindowsInsertionMode::SendInput
}

fn default_dictation_hotkey_from_legacy(
    hotkey: &HotkeyBinding,
    custom_combo_hotkey: &Option<ComboBinding>,
) -> Result<ShortcutBinding, String> {
    if hotkey.trigger == HotkeyTrigger::Custom {
        if let Some(combo) = custom_combo_hotkey {
            return Ok(ShortcutBinding {
                primary: combo.primary.clone(),
                modifiers: combo.modifiers.clone(),
            });
        }
        return Err(
            "hotkey.trigger is custom but dictationHotkey/customComboHotkey is missing".into(),
        );
    }
    Ok(crate::shortcut_types::binding_from_legacy_trigger(
        hotkey.trigger,
    ))
}

fn is_right_control_modifier_shortcut(binding: &ShortcutBinding) -> bool {
    binding.modifiers.is_empty() && binding.primary.eq_ignore_ascii_case("RightControl")
}

#[cfg(test)]
mod tests {
    use crate::host_profiles::HostProfileFactories as _;
    use super::*;
    use serde_json::json;

    #[test]
    fn current_cursor_defaults_only_on_supported_hosts_and_preserves_saved_choices() {
        for (profile, default) in [
            (PlatformProfile::macos(false), true),
            (PlatformProfile::windows(), true),
            (PlatformProfile::linux(), false),
            (PlatformProfile::portable(), false),
        ] {
            let prefs = UserPreferences::default_for_profile(&profile);
            assert_eq!(prefs.insert_at_current_cursor, default);
            assert!(!prefs.auto_enter_after_insert);
            for (doc, expected) in [
                (json!({}), default),
                (json!({"insertAtCurrentCursor": false}), false),
                (json!({"insertAtCurrentCursor": true}), true),
            ] {
                let mut damaged = doc.clone();
                damaged["defaultMode"] = json!(false);
                for decoded in [
                    UserPreferences::decode_value_with_profile(doc, &profile).unwrap(),
                    UserPreferences::salvage_from_json_bytes_with_profile(
                        &serde_json::to_vec(&damaged).unwrap(),
                        &profile,
                    ),
                ] {
                    assert_eq!(decoded.insert_at_current_cursor, expected);
                    assert!(!decoded.auto_enter_after_insert);
                    let saved = serde_json::to_value(&decoded).unwrap();
                    assert_eq!(saved["insertAtCurrentCursor"], expected);
                }
            }
            assert!(UserPreferences::decode_value_with_profile(
                json!({"insertAtCurrentCursor": null}),
                &profile,
            )
            .is_err());
        }
    }

    #[test]
    fn partial_hotkeys_and_salvaged_fields_use_the_supplied_profile() {
        let input = json!({"hotkey": {"mode": "hold"}, "future": [1], "visible": null});
        for profile in [
            PlatformProfile::windows(),
            PlatformProfile::macos(false),
            PlatformProfile::linux(),
        ] {
            let profile =
                profile.with_preference_extensions(vec![crate::PreferenceExtensionSpec {
                    key: "visible".into(),
                    editable: false,
                    syncable: false,
                }]);
            let defaults = UserPreferences::default_for_profile(&profile);
            let strict =
                UserPreferences::decode_value_with_profile(input.clone(), &profile).unwrap();
            let mut damaged = input.clone();
            damaged["defaultMode"] = json!(false);
            let salvaged = UserPreferences::salvage_from_json_bytes_with_profile(
                &serde_json::to_vec(&damaged).unwrap(),
                &profile,
            );
            for decoded in [strict, salvaged] {
                assert_eq!(decoded.active_asr_provider, defaults.active_asr_provider);
                assert_eq!(decoded.hotkey.trigger, defaults.hotkey.trigger);
                assert_eq!(decoded.hotkey.mode, HotkeyMode::Hold);
                assert_eq!(decoded.dictation_hotkey, defaults.dictation_hotkey);
                assert_eq!(decoded.switch_style_hotkey, defaults.switch_style_hotkey);
                assert_eq!(decoded.qa_hotkey, defaults.qa_hotkey);
                let ipc = serde_json::to_value(decoded).unwrap();
                assert_eq!(ipc.get("visible"), Some(&serde_json::Value::Null));
                assert!(!ipc.as_object().unwrap().contains_key("future"));
            }
        }
        let transitional: UserPreferences = serde_json::from_value(input).unwrap();
        assert!(transitional.host_extensions.is_empty());
        let canonical = serde_json::to_value(transitional).unwrap();
        assert!(canonical.get("visible").is_none() && canonical.get("hostExtensions").is_none());
    }
}
