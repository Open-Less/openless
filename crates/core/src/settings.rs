use serde::{Deserialize, Serialize};

use crate::errors::BackendError;
use crate::platform_profile::PlatformProfile;
use crate::shared_types::{
    AndroidInsertStrategy, HotkeyMode, MacosNewlineMode, PasteShortcut, ShortcutBinding,
    StylePackHotkey, UserPreferences, WindowsInsertionMode, WindowsSendInputNewlineMode,
};

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct DictationInsertionContext {
    pub enabled: bool,
    pub allow_streaming: bool,
    pub observe_edits: bool,
    pub streaming: bool,
    pub save_streamed_text_to_clipboard: bool,
    /// Show the live transcript as an underlined composition in the target (Windows TSF).
    pub composition_input: bool,
    pub insert_at_current_cursor: bool,
    pub auto_enter_after_insert: bool,
    pub auto_enter_after_insert_delay_ms: u32,
    pub restore_clipboard_after_paste: bool,
    pub paste_shortcut: PasteShortcut,
    pub windows_insertion_mode: WindowsInsertionMode,
    pub windows_sendinput_newline_mode: WindowsSendInputNewlineMode,
    pub macos_newline_mode: MacosNewlineMode,
    pub allow_non_tsf_fallback: bool,
    pub android_insert_strategy: AndroidInsertStrategy,
}

impl DictationInsertionContext {
    pub(crate) fn from_preferences(
        preferences: &UserPreferences,
        insertion_preferences: &UserPreferences,
        options: &crate::DictationStartOptions,
        insertion: crate::InsertionSessionPolicy,
    ) -> Self {
        use crate::DictationOutputTarget;
        let foreground_ordinary = options.insert_text
            && options.output_target == DictationOutputTarget::ForegroundApp;
        Self {
            allow_streaming: insertion.allow_streaming,
            enabled: options.insert_text
                && !matches!(
                    options.output_target,
                    DictationOutputTarget::QuickNote
                        | DictationOutputTarget::Qa
                        | DictationOutputTarget::VoiceEdit
                        | DictationOutputTarget::AskComposer
                ),
            observe_edits: preferences.vocabulary_learning_enabled
                || preferences.expression_learning_enabled,
            // An undecided Android capture must not stream text into the
            // foreground app before the terminal gesture classifies it.
            streaming: !matches!(
                options.output_target,
                DictationOutputTarget::Undecided
                    | DictationOutputTarget::QuickNote
                    | DictationOutputTarget::Qa
                    | DictationOutputTarget::VoiceEdit
                    | DictationOutputTarget::AskComposer
            ) && insertion_preferences.streaming_insert,
            save_streamed_text_to_clipboard: insertion_preferences.streaming_insert_save_clipboard,
            composition_input: insertion.composition_input,
            insert_at_current_cursor: insertion_preferences.insert_at_current_cursor,
            auto_enter_after_insert: foreground_ordinary
                && !insertion.composition_input
                && insertion_preferences.auto_enter_after_insert,
            auto_enter_after_insert_delay_ms: insertion_preferences
                .auto_enter_after_insert_delay_ms
                .min(crate::shared_types::AUTO_ENTER_AFTER_INSERT_MAX_DELAY_MS),
            restore_clipboard_after_paste: insertion_preferences.restore_clipboard_after_paste,
            paste_shortcut: insertion_preferences.paste_shortcut,
            windows_insertion_mode: insertion_preferences.windows_insertion_mode,
            windows_sendinput_newline_mode: insertion_preferences.windows_sendinput_newline_mode,
            macos_newline_mode: resolve_macos_newline_mode(
                insertion_preferences.macos_newline_mode,
                options.front_app.as_deref(),
            ),
            allow_non_tsf_fallback: insertion_preferences.allow_non_tsf_insertion_fallback,
            android_insert_strategy: insertion_preferences.android_insert_strategy,
        }
    }
}

pub fn resolve_macos_newline_mode(
    configured: MacosNewlineMode,
    front_app: Option<&str>,
) -> MacosNewlineMode {
    crate::platform_policy::policy().insertion_newline(configured, front_app)
}

pub(crate) fn ensure_testing_features_enabled(
    preferences: &UserPreferences,
) -> Result<(), BackendError> {
    if preferences.testing_features_enabled {
        Ok(())
    } else {
        Err(BackendError::new(
            crate::BackendErrorCode::PermissionDenied,
            "Enable features under testing in Advanced settings first",
        )
        .retryable(false))
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum SettingsCollisionPolicy {
    Reject,
    Reconcile,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct SettingsUpdateOptions {
    pub preserve_current_style: bool,
    pub collision_policy: SettingsCollisionPolicy,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub expected_preferences_revision: Option<u64>,
}

impl SettingsUpdateOptions {
    pub const STRICT: Self = Self {
        preserve_current_style: false,
        collision_policy: SettingsCollisionPolicy::Reject,
        expected_preferences_revision: None,
    };

    pub const SETTINGS_DOCUMENT: Self = Self {
        preserve_current_style: true,
        collision_policy: SettingsCollisionPolicy::Reconcile,
        expected_preferences_revision: None,
    };

    pub const fn at_revision(mut self, revision: u64) -> Self {
        self.expected_preferences_revision = Some(revision);
        self
    }
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct HotkeyRuntimeTarget {
    pub dictation: ShortcutBinding,
    pub dictation_mode: HotkeyMode,
    pub qa: Option<ShortcutBinding>,
    #[serde(default)]
    pub qa_companion_key: String,
    pub quick_note: Option<ShortcutBinding>,
    pub translation: ShortcutBinding,
    #[serde(default = "crate::shared_types::default_skip_auto_style_hotkey")]
    pub skip_auto_style: ShortcutBinding,
    pub switch_style: Option<ShortcutBinding>,
    pub open_app: Option<ShortcutBinding>,
    pub selection_polish: Option<ShortcutBinding>,
    pub coding_agent_enabled: bool,
    pub coding_agent_voice: Option<ShortcutBinding>,
    #[serde(default)]
    pub coding_agent_panel: Option<ShortcutBinding>,
    #[serde(default)]
    pub coding_agent_quick: Option<ShortcutBinding>,
    pub style_packs: Vec<StylePackHotkey>,
}

impl HotkeyRuntimeTarget {
    pub fn from_preferences(preferences: &UserPreferences, profile: &PlatformProfile) -> Self {
        Self {
            dictation: preferences.dictation_hotkey.clone(),
            dictation_mode: preferences.hotkey.mode,
            qa: if profile.hotkeys.supports_qa_hotkey {
                preferences.qa_hotkey.clone()
            } else {
                None
            },
            qa_companion_key: if profile.hotkeys.supports_qa_hotkey {
                preferences.qa_companion_key.clone()
            } else {
                String::new()
            },
            quick_note: preferences.quick_note_hotkey.clone(),
            translation: preferences.translation_hotkey.clone(),
            skip_auto_style: preferences.skip_auto_style_hotkey.clone(),
            switch_style: preferences.switch_style_hotkey.clone(),
            open_app: preferences.open_app_hotkey.clone(),
            selection_polish: preferences.selection_polish_hotkey.clone(),
            coding_agent_enabled: preferences.less_computer_available(),
            coding_agent_voice: profile.hotkeys.supports_less_computer_hotkeys
                .then(|| preferences.coding_agent_voice_hotkey.clone()).flatten(),
            coding_agent_panel: profile.hotkeys.supports_less_computer_hotkeys
                .then(|| preferences.coding_agent_panel_hotkey.clone()).flatten(),
            coding_agent_quick: profile.hotkeys.supports_less_computer_hotkeys
                .then(|| preferences.coding_agent_quick_hotkey.clone()).flatten(),
            style_packs: preferences.style_pack_hotkeys.clone(),
        }
    }
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct WindowsKeyboardRuntimeTarget {
    /// Selecting TSF after a repair must recheck activation even when the
    /// persistent preference also enables it for other insertion methods.
    #[serde(default)]
    pub tsf_selected: bool,
    pub openless_language_profile_enabled: bool,
}

impl From<&UserPreferences> for WindowsKeyboardRuntimeTarget {
    fn from(preferences: &UserPreferences) -> Self {
        crate::platform_policy::policy().keyboard_target(preferences)
    }
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct SettingsValueChange<T> {
    pub previous: T,
    pub next: T,
}

#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct SettingsEffectPlan {
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub hotkeys: Option<SettingsValueChange<HotkeyRuntimeTarget>>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub active_asr_provider: Option<SettingsValueChange<String>>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub launch_at_login: Option<SettingsValueChange<bool>>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub windows_keyboard: Option<SettingsValueChange<WindowsKeyboardRuntimeTarget>>,
}

impl SettingsEffectPlan {
    pub fn between(
        previous: &UserPreferences,
        next: &UserPreferences,
        profile: &PlatformProfile,
    ) -> Self {
        Self::between_with_profile(previous, next, profile)
    }

    pub fn between_with_profile(
        previous: &UserPreferences,
        next: &UserPreferences,
        profile: &PlatformProfile,
    ) -> Self {
        fn changed<T: PartialEq>(previous: T, next: T) -> Option<SettingsValueChange<T>> {
            (previous != next).then_some(SettingsValueChange { previous, next })
        }

        Self {
            hotkeys: changed(
                HotkeyRuntimeTarget::from_preferences(previous, profile),
                HotkeyRuntimeTarget::from_preferences(next, profile),
            ),
            active_asr_provider: changed(
                previous.active_asr_provider.clone(),
                next.active_asr_provider.clone(),
            ),
            launch_at_login: changed(previous.launch_at_login, next.launch_at_login),
            windows_keyboard: changed(previous.into(), next.into()),
        }
    }

    pub fn is_empty(&self) -> bool {
        self.hotkeys.is_none()
            && self.active_asr_provider.is_none()
            && self.launch_at_login.is_none()
            && self.windows_keyboard.is_none()
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum SettingsEffectKind {
    WindowsKeyboard,
    ActiveAsrProvider,
    LaunchAtLogin,
    Hotkeys,
}

#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct SettingsEffectReceipt {
    pub applied: Vec<SettingsEffectKind>,
}

#[derive(Debug, Clone)]
pub struct SettingsEffectFailure {
    pub error: Box<BackendError>,
    pub receipt: SettingsEffectReceipt,
}

impl SettingsEffectFailure {
    pub fn before_side_effect(error: BackendError) -> Self {
        Self {
            error: Box::new(error),
            receipt: SettingsEffectReceipt::default(),
        }
    }

    pub fn after_side_effect(error: BackendError, receipt: SettingsEffectReceipt) -> Self {
        Self {
            error: Box::new(error),
            receipt,
        }
    }

    pub fn into_error(self) -> BackendError {
        *self.error
    }
}

/// Platform adapter for the settings transaction.
pub trait SettingsRuntime: Send + Sync {
    fn prepare(
        &self,
        _plan: &SettingsEffectPlan,
    ) -> Result<SettingsEffectReceipt, SettingsEffectFailure> {
        Ok(SettingsEffectReceipt::default())
    }

    fn commit(
        &self,
        _plan: &SettingsEffectPlan,
        _receipt: &mut SettingsEffectReceipt,
    ) -> Result<(), SettingsEffectFailure> {
        Ok(())
    }

    fn restore(
        &self,
        _plan: &SettingsEffectPlan,
        _receipt: &SettingsEffectReceipt,
    ) -> Result<(), BackendError> {
        Ok(())
    }
}

#[derive(Debug, Default)]
pub struct NoopSettingsRuntime;

impl SettingsRuntime for NoopSettingsRuntime {}

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct SettingsUpdateOutcome {
    pub preferences: UserPreferences,
    pub reconciled_hotkey_count: usize,
    pub effects: SettingsEffectPlan,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct StylePackRemovalOutcome {
    pub effects: SettingsEffectPlan,
}

/// Canonicalizes a translation target name or language code using the shared
/// language catalog, falling back to the trimmed input for historical custom names.
pub fn canonical_translation_target(raw: &str) -> String {
    let trimmed = raw.trim();
    if trimmed.is_empty() {
        return String::new();
    }
    crate::language_catalog::native_language_name(trimmed).unwrap_or_else(|| trimmed.to_owned())
}

/// Validates a newly added translation target against the built-in language catalog.
pub fn validate_new_translation_target(raw: &str) -> Result<String, BackendError> {
    let trimmed = raw.trim();
    if trimmed.is_empty() {
        return Err(BackendError::new(
            crate::BackendErrorCode::InvalidArgument,
            "translation target language must not be blank",
        ));
    }
    crate::language_catalog::native_language_name(trimmed).ok_or_else(|| {
        BackendError::new(
            crate::BackendErrorCode::InvalidArgument,
            "unsupported translation language",
        )
    })
}

/// Canonicalizes and deduplicates an ordered list of translation target languages.
pub fn ordered_translation_targets(targets: Vec<String>) -> Vec<String> {
    let mut ordered = Vec::new();
    for raw in targets {
        let canonical = canonical_translation_target(&raw);
        if !canonical.is_empty() && !ordered.contains(&canonical) {
            ordered.push(canonical);
        }
    }
    ordered
}

/// Returns the effective ordered list of configured translation targets,
/// migrating legacy single-value `translation_target_language` when the list is empty.
pub fn effective_translation_targets(preferences: &UserPreferences) -> Vec<String> {
    let mut targets = ordered_translation_targets(preferences.translation_target_languages.clone());
    let selected = canonical_translation_target(&preferences.translation_target_language);
    if !selected.is_empty() && !targets.contains(&selected) {
        targets.push(selected);
    }
    targets
}

#[cfg(test)]
mod tests {
    use crate::host_profiles::HostProfileFactories as _;
    use super::*;

    fn preferences(mode: WindowsInsertionMode, show: bool) -> UserPreferences {
        UserPreferences {
            windows_insertion_mode: mode,
            windows_sendinput_insertion_only: mode == WindowsInsertionMode::SendInput,
            windows_show_openless_in_keyboard_list: show,
            ..UserPreferences::default()
        }
    }

    #[test]
    fn windows_keyboard_effect_tracks_the_effective_profile_state() {
        let profile = PlatformProfile::windows();
        let cases = [
            (WindowsInsertionMode::Tsf, true, true),
            (WindowsInsertionMode::Tsf, false, true),
            (WindowsInsertionMode::SendInput, true, true),
            (WindowsInsertionMode::SendInput, false, false),
            (WindowsInsertionMode::Paste, true, true),
            (WindowsInsertionMode::Paste, false, false),
        ];
        for (mode, show, enabled) in cases {
            let previous = preferences(mode, show);
            assert_eq!(
                WindowsKeyboardRuntimeTarget::from(&previous).openless_language_profile_enabled,
                enabled,
                "mode={mode:?} show={show}"
            );
            for (next_mode, next_show, next_enabled) in cases {
                let next = preferences(next_mode, next_show);
                let plan = SettingsEffectPlan::between_with_profile(&previous, &next, &profile);
                assert_eq!(
                    plan.windows_keyboard.map(|change| (
                        change.previous.openless_language_profile_enabled,
                        change.next.openless_language_profile_enabled,
                    )),
                    (enabled != next_enabled
                        || (mode == WindowsInsertionMode::Tsf) != (next_mode == WindowsInsertionMode::Tsf))
                        .then_some((enabled, next_enabled))
                );
            }
        }
    }

    #[test]
    fn qa_registration_uses_the_host_profile() {
        let previous = UserPreferences {
            qa_hotkey: None,
            ..UserPreferences::default()
        };
        let next = UserPreferences {
            qa_hotkey: Some(ShortcutBinding::default_qa(
                &crate::PlatformProfile::portable(),
            )),
            ..previous.clone()
        };
        let mut with_panel = PlatformProfile::linux();
        with_panel.hotkeys.supports_qa_hotkey = true;
        for (profile, registers) in [
            (with_panel, true),
            (PlatformProfile::linux(), false),
            (PlatformProfile::macos(false), false),
            (PlatformProfile::windows(), false),
            (PlatformProfile::android(true), false),
            (PlatformProfile::harmony(), false),
        ] {
            let target = HotkeyRuntimeTarget::from_preferences(&next, &profile);
            assert_eq!(
                target.qa,
                if registers {
                    next.qa_hotkey.clone()
                } else {
                    None
                }
            );
            assert_eq!(
                SettingsEffectPlan::between_with_profile(&previous, &next, &profile)
                    .hotkeys
                    .is_some(),
                registers
            );
        }
    }

    #[test]
    fn settings_effect_failure_stays_compact_and_preserves_error_and_receipt() {
        assert!(std::mem::size_of::<SettingsEffectFailure>() < 128);
        let mut error = BackendError::new(crate::BackendErrorCode::Platform, "apply failed")
            .retryable(true);
        error.details = Some(serde_json::json!({"effect": "hotkeys"}));
        let receipt = SettingsEffectReceipt {
            applied: vec![SettingsEffectKind::ActiveAsrProvider],
        };
        let failure = SettingsEffectFailure::after_side_effect(error.clone(), receipt.clone());
        assert_eq!(failure.receipt, receipt);
        assert_eq!(failure.error.as_ref(), &error);
        assert_eq!(failure.into_error(), error);

        let before = SettingsEffectFailure::before_side_effect(
            BackendError::new(crate::BackendErrorCode::Unsupported, "unsupported"),
        );
        assert!(before.receipt.applied.is_empty());
        assert_eq!(before.error.code, crate::BackendErrorCode::Unsupported);
    }
}
