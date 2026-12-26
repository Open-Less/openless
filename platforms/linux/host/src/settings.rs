use std::sync::Arc;

use openless_core::shared_types::{HotkeyTrigger, ShortcutBinding};
use openless_core::{
    is_side_specific_modifier_tag, legacy_modifier_trigger, BackendError, BackendErrorCode,
    HotkeyRuntimeTarget, ProviderSlot, SettingsEffectFailure, SettingsEffectKind,
    SettingsEffectPlan, SettingsEffectReceipt, SettingsRuntime,
};

use crate::LinuxCredentialStore;

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Fcitx5HotkeyApplyStatus {
    Applied {
        skipped_optional_methods: Vec<&'static str>,
    },
    NotReady {
        daemon_running: bool,
        loaded: bool,
        missing_members: Vec<String>,
    },
}

fn normalized_primary_key(primary: &str) -> String {
    primary
        .trim()
        .chars()
        .filter(|character| !matches!(character, ' ' | '-' | '_'))
        .collect::<String>()
        .to_ascii_lowercase()
}

fn bare_modifier_info(binding: &ShortcutBinding) -> Option<(u32, &'static str)> {
    if !binding.modifiers.is_empty() {
        return None;
    }
    match normalized_primary_key(&binding.primary).as_str() {
        "rightcontrol" | "rightctrl" | "controlright" | "ctrlright" => Some((0xffe4, "Right Ctrl")),
        "leftcontrol" | "leftctrl" | "controlleft" | "ctrlleft" => Some((0xffe3, "Left Ctrl")),
        "rightoption" | "rightalt" | "optionright" | "altright" => Some((0xffea, "Right Alt")),
        "leftoption" | "leftalt" | "optionleft" | "altleft" => Some((0xffe9, "Left Alt")),
        "rightcommand" | "rightcmd" | "rightsuper" | "rightmeta" | "rightos" | "rightwin"
        | "commandright" | "cmdright" | "superright" | "metaright" | "osright" | "winright" => {
            Some((0xffec, "Right Super"))
        }
        "leftcommand" | "leftcmd" | "leftsuper" | "leftmeta" | "leftos" | "leftwin"
        | "commandleft" | "cmdleft" | "superleft" | "metaleft" | "osleft" | "winleft" => {
            Some((0xffeb, "Left Super"))
        }
        "leftshift" | "shiftleft" => Some((0xffe1, "Left Shift")),
        "rightshift" | "shiftright" => Some((0xffe2, "Right Shift")),
        _ => None,
    }
}

pub fn shortcut_display_label(binding: &ShortcutBinding) -> String {
    let Some((_, primary)) = bare_modifier_info(binding) else {
        return binding.display_label(&crate::default_linux_platform_profile());
    };
    ShortcutBinding {
        primary: primary.to_string(),
        modifiers: binding.modifiers.clone(),
    }
    .display_label(&crate::default_linux_platform_profile())
}

pub trait LinuxSettingsEffects: Send + Sync {
    fn apply_hotkeys(&self, target: &HotkeyRuntimeTarget) -> Result<(), BackendError>;

    fn set_active_asr_provider(&self, provider_id: &str) -> Result<(), BackendError>;

    fn set_launch_at_login(&self, _enabled: bool) -> Result<(), BackendError> {
        Err(BackendError::new(
            BackendErrorCode::Unsupported,
            "launch-at-login is unavailable",
        ))
    }
}

pub struct LinuxSettingsRuntime {
    effects: Arc<dyn LinuxSettingsEffects>,
}

impl LinuxSettingsRuntime {
    pub fn new(credentials: LinuxCredentialStore) -> Self {
        Self::with_effects(Arc::new(Fcitx5SettingsEffects {
            credentials: Some(credentials),
            autostart: production_autostart(),
        }))
    }

    pub fn reapply_hotkeys_status(
        preferences: &openless_core::UserPreferences,
    ) -> Result<Fcitx5HotkeyApplyStatus, BackendError> {
        let target = HotkeyRuntimeTarget::from_preferences(
            preferences,
            &crate::default_linux_platform_profile(),
        );
        let diagnostics = crate::fcitx5::plugin_diagnostics();
        apply_target_with_diagnostics(
            &target,
            &diagnostics,
            crate::fcitx5::set_raw_hotkey,
            crate::fcitx5::set_style_pack_hotkeys,
        )
    }

    pub fn hotkeys_only() -> Self {
        Self::with_effects(Arc::new(Fcitx5SettingsEffects {
            credentials: None,
            autostart: production_autostart(),
        }))
    }

    pub fn with_effects(effects: Arc<dyn LinuxSettingsEffects>) -> Self {
        Self { effects }
    }
}

impl SettingsRuntime for LinuxSettingsRuntime {
    fn prepare(
        &self,
        plan: &SettingsEffectPlan,
    ) -> Result<SettingsEffectReceipt, SettingsEffectFailure> {
        if plan.windows_keyboard.as_ref().is_some_and(|change| {
            change.previous.openless_language_profile_enabled
                != change.next.openless_language_profile_enabled
        }) {
            return Err(SettingsEffectFailure::before_side_effect(
                BackendError::new(
                    BackendErrorCode::Unsupported,
                    "Windows keyboard settings are unavailable on the Linux host",
                ),
            ));
        }

        let mut receipt = SettingsEffectReceipt::default();
        if let Some(change) = &plan.launch_at_login {
            if let Err(error) = self.effects.set_launch_at_login(change.next) {
                return Err(SettingsEffectFailure::after_side_effect(error, receipt));
            }
            receipt.applied.push(SettingsEffectKind::LaunchAtLogin);
        }
        if let Some(change) = &plan.active_asr_provider {
            if let Err(error) = self.effects.set_active_asr_provider(&change.next) {
                return Err(SettingsEffectFailure::after_side_effect(error, receipt));
            }
            receipt.applied.push(SettingsEffectKind::ActiveAsrProvider);
        }
        Ok(receipt)
    }

    fn commit(
        &self,
        plan: &SettingsEffectPlan,
        receipt: &mut SettingsEffectReceipt,
    ) -> Result<(), SettingsEffectFailure> {
        let Some(change) = &plan.hotkeys else {
            return Ok(());
        };
        if !receipt.applied.contains(&SettingsEffectKind::Hotkeys) {
            receipt.applied.push(SettingsEffectKind::Hotkeys);
        }
        self.effects
            .apply_hotkeys(&change.next)
            .map_err(|error| SettingsEffectFailure::after_side_effect(error, receipt.clone()))
    }

    fn restore(
        &self,
        plan: &SettingsEffectPlan,
        receipt: &SettingsEffectReceipt,
    ) -> Result<(), BackendError> {
        let mut failures = Vec::new();
        for effect in receipt.applied.iter().rev() {
            let result = match effect {
                SettingsEffectKind::LaunchAtLogin => plan
                    .launch_at_login
                    .as_ref()
                    .map(|change| self.effects.set_launch_at_login(change.previous))
                    .unwrap_or(Ok(())),
                SettingsEffectKind::Hotkeys => plan
                    .hotkeys
                    .as_ref()
                    .map(|change| self.effects.apply_hotkeys(&change.previous))
                    .unwrap_or(Ok(())),
                SettingsEffectKind::ActiveAsrProvider => plan
                    .active_asr_provider
                    .as_ref()
                    .map(|change| self.effects.set_active_asr_provider(&change.previous))
                    .unwrap_or(Ok(())),
                SettingsEffectKind::WindowsKeyboard => Ok(()),
            };
            if let Err(error) = result {
                failures.push(error.message);
            }
        }
        if failures.is_empty() {
            Ok(())
        } else {
            Err(BackendError::new(
                BackendErrorCode::Platform,
                format!(
                    "failed to restore Linux settings effects: {}",
                    failures.join("; ")
                ),
            ))
        }
    }
}

struct Fcitx5SettingsEffects {
    credentials: Option<LinuxCredentialStore>,
    autostart: Result<crate::AutostartManager, String>,
}

fn production_autostart() -> Result<crate::AutostartManager, String> {
    crate::AutostartManager::detect_gui()
        .map_err(|error| format!("initialize XDG autostart manager: {error}"))
}

impl LinuxSettingsEffects for Fcitx5SettingsEffects {
    fn apply_hotkeys(&self, target: &HotkeyRuntimeTarget) -> Result<(), BackendError> {
        let diagnostics = crate::fcitx5::plugin_diagnostics();
        match apply_target_with_diagnostics(
            target,
            &diagnostics,
            crate::fcitx5::set_raw_hotkey,
            crate::fcitx5::set_style_pack_hotkeys,
        )? {
            Fcitx5HotkeyApplyStatus::Applied { .. } => Ok(()),
            Fcitx5HotkeyApplyStatus::NotReady {
                daemon_running,
                loaded,
                missing_members,
            } => {
                if daemon_running && loaded {
                    log::warn!(
                        "[fcitx] addon is missing required hotkey DBus members ({}); desired hotkeys saved without claiming Fcitx registration",
                        missing_members.join(", ")
                    );
                } else {
                    log::info!(
                        "[fcitx] addon unavailable; desired hotkeys saved without Fcitx registration"
                    );
                }
                Ok(())
            }
        }
    }

    fn set_active_asr_provider(&self, provider_id: &str) -> Result<(), BackendError> {
        let Some(credentials) = &self.credentials else {
            return Err(BackendError::new(
                BackendErrorCode::Unsupported,
                "the injected Linux credential store does not expose active-provider settings effects",
            ));
        };
        credentials.set_active_provider_immediate(ProviderSlot::Asr, provider_id)
    }

    fn set_launch_at_login(&self, enabled: bool) -> Result<(), BackendError> {
        let manager = self
            .autostart
            .as_ref()
            .map_err(|message| BackendError::new(BackendErrorCode::Platform, message.clone()))?;
        manager.set_enabled(enabled).map_err(|error| {
            BackendError::new(
                BackendErrorCode::Platform,
                format!("update XDG launch-at-login entry: {error}"),
            )
        })
    }
}

#[derive(Debug, Clone, PartialEq, Eq)]
struct PreparedFcitx5Hotkeys {
    dictation: (u32, u32),
    qa: (u32, u32),
    quick_note: (u32, u32),
    selection_polish: (u32, u32),
    translation: (u32, u32),
    switch_style: (u32, u32),
    skip_auto_style: (u32, u32),
    open_app: (u32, u32),
    style_packs: Vec<(String, u32, u32)>,
}

impl PreparedFcitx5Hotkeys {
    fn from_target(target: &HotkeyRuntimeTarget) -> Result<Self, BackendError> {
        let resolve = |binding: Option<&ShortcutBinding>| -> Result<(u32, u32), BackendError> {
            match binding {
                None => Ok((0, 0)),
                Some(binding) if binding.is_unassigned() => Ok((0, 0)),
                Some(binding) => {
                    let raw = shortcut_to_raw(binding)?;
                    if raw.0 == 0 {
                        return Err(unsupported_primary(&binding.primary));
                    }
                    Ok(raw)
                }
            }
        };
        let mut style_packs = Vec::with_capacity(target.style_packs.len());
        for hotkey in &target.style_packs {
            if hotkey.binding.is_unassigned() {
                continue;
            }
            let (symbol, states) = shortcut_to_raw(&hotkey.binding)?;
            if symbol == 0 {
                return Err(unsupported_primary(&hotkey.binding.primary));
            }
            style_packs.push((hotkey.pack_id.clone(), symbol, states));
        }
        Ok(Self {
            dictation: resolve(Some(&target.dictation))?,
            qa: resolve(target.qa.as_ref())?,
            quick_note: resolve(target.quick_note.as_ref())?,
            selection_polish: resolve(target.selection_polish.as_ref())?,
            translation: resolve(Some(&target.translation))?,
            switch_style: resolve(target.switch_style.as_ref())?,
            skip_auto_style: resolve(Some(&target.skip_auto_style))?,
            open_app: resolve(target.open_app.as_ref())?,
            style_packs,
        })
    }
}

fn apply_target_with_diagnostics(
    target: &HotkeyRuntimeTarget,
    diagnostics: &serde_json::Value,
    set_raw: impl FnMut(&str, u32, u32) -> Result<(), BackendError>,
    set_style_packs: impl FnMut(Vec<(String, u32, u32)>) -> Result<(), BackendError>,
) -> Result<Fcitx5HotkeyApplyStatus, BackendError> {
    let daemon_running = diagnostics["daemonRunning"].as_bool().unwrap_or(false);
    let loaded = diagnostics["loaded"].as_bool().unwrap_or(false);
    let hotkeys_ready = diagnostics["hotkeysReady"].as_bool().unwrap_or(false);
    if !daemon_running || !loaded || !hotkeys_ready {
        let missing_members = diagnostics["missingHotkeyMembers"]
            .as_array()
            .map(|items| {
                items
                    .iter()
                    .filter_map(|item| item.as_str().map(str::to_string))
                    .collect()
            })
            .unwrap_or_default();
        return Ok(Fcitx5HotkeyApplyStatus::NotReady {
            daemon_running,
            loaded,
            missing_members,
        });
    }
    let prepared = PreparedFcitx5Hotkeys::from_target(target)?;
    log::info!(
        "[fcitx] hotkey registration: {}",
        registration_summary(target)
    );
    let skipped_optional_methods = apply_prepared_hotkeys(&prepared, set_raw, set_style_packs)?;
    Ok(Fcitx5HotkeyApplyStatus::Applied {
        skipped_optional_methods,
    })
}

fn apply_prepared_hotkeys(
    prepared: &PreparedFcitx5Hotkeys,
    mut set_raw: impl FnMut(&str, u32, u32) -> Result<(), BackendError>,
    mut set_style_packs: impl FnMut(Vec<(String, u32, u32)>) -> Result<(), BackendError>,
) -> Result<Vec<&'static str>, BackendError> {
    let mut skipped_optional_methods = Vec::new();
    for (method, raw, optional) in [
        ("SetLessComputerHotkeyRaw", (0, 0), true),
        ("SetHotkeyRaw", prepared.dictation, false),
        ("SetQaHotkeyRaw", prepared.qa, false),
        ("SetQuickNoteHotkeyRaw", prepared.quick_note, true),
        (
            "SetSelectionPolishHotkeyRaw",
            prepared.selection_polish,
            false,
        ),
        ("SetTranslationHotkeyRaw", prepared.translation, false),
        ("SetSwitchStyleHotkeyRaw", prepared.switch_style, true),
        ("SetSkipAutoStyleHotkeyRaw", prepared.skip_auto_style, false),
        ("SetOpenAppHotkeyRaw", prepared.open_app, true),
    ] {
        let result = set_raw(method, raw.0, raw.1);
        log_registration_result(method, raw, &result);
        if optional {
            if !tolerate_optional_fcitx_method_applied(result)? {
                skipped_optional_methods.push(method);
            }
        } else {
            result?;
        }
    }

    let style_pack_count = prepared.style_packs.len();
    let style_pack_result = set_style_packs(prepared.style_packs.clone());
    match &style_pack_result {
        Ok(()) => {
            if style_pack_count == 0 {
                log::info!("[fcitx] registered SetStylePackHotkeys 0 entries");
            } else {
                for (pack_id, symbol, states) in &prepared.style_packs {
                    log::info!(
                        "[fcitx] registered SetStylePackHotkeys pack={} sym=0x{:x} states=0x{:x}",
                        pack_id,
                        symbol,
                        states
                    );
                }
            }
        }
        Err(error) => log::warn!(
            "[fcitx] registration FAILED SetStylePackHotkeys ({} entries): {}",
            style_pack_count,
            error.message
        ),
    }
    if !tolerate_optional_fcitx_method_applied(style_pack_result)? {
        skipped_optional_methods.push("SetStylePackHotkeys");
    }
    Ok(skipped_optional_methods)
}

fn tolerate_optional_fcitx_method_applied(
    result: Result<(), BackendError>,
) -> Result<bool, BackendError> {
    match result {
        Ok(()) => Ok(true),
        Err(error)
            if error.message.contains("Unknown method")
                || error.message.contains("UnknownMethod") =>
        {
            log::warn!(
                "[fcitx] running addon lacks an optional extended hotkey method; continuing with the legacy interface: {}",
                error.message
            );
            Ok(false)
        }
        Err(error) => Err(error),
    }
}

#[cfg(test)]
fn tolerate_optional_fcitx_method(result: Result<(), BackendError>) -> Result<(), BackendError> {
    tolerate_optional_fcitx_method_applied(result).map(|_| ())
}

fn log_registration_result(method: &str, raw: (u32, u32), result: &Result<(), BackendError>) {
    match result {
        Ok(()) => log::info!(
            "[fcitx] registered {} sym=0x{:x} states=0x{:x}",
            method,
            raw.0,
            raw.1
        ),
        Err(error) => log::warn!(
            "[fcitx] registration FAILED {} sym=0x{:x} states=0x{:x}: {}",
            method,
            raw.0,
            raw.1,
            error.message
        ),
    }
}

pub fn is_bare_modifier_binding(binding: &ShortcutBinding) -> bool {
    if !binding.modifiers.is_empty() {
        return false;
    }
    if bare_modifier_info(binding).is_some() || legacy_modifier_trigger(binding).is_some() {
        return true;
    }
    matches!(
        normalized_primary_key(&binding.primary).as_str(),
        "shift"
            | "control"
            | "ctrl"
            | "alt"
            | "option"
            | "opt"
            | "super"
            | "meta"
            | "win"
            | "cmd"
            | "command"
            | "fn"
            | "function"
            | "mediaplaypause"
            | "mediaplay"
            | "playpause"
    )
}

pub(crate) fn registration_summary(target: &HotkeyRuntimeTarget) -> String {
    fn describe(binding: Option<&ShortcutBinding>) -> String {
        match binding {
            None => "-".to_string(),
            Some(binding) if binding.is_unassigned() => "-".to_string(),
            Some(binding) if is_bare_modifier_binding(binding) => {
                format!("modifier({})", binding.primary)
            }
            Some(binding) => {
                let mut parts: Vec<String> = binding
                    .modifiers
                    .iter()
                    .map(|modifier| {
                        normalize_modifier_tag(modifier)
                            .map(str::to_string)
                            .unwrap_or_else(|| modifier.trim().to_string())
                    })
                    .filter(|tag| !tag.is_empty())
                    .collect();
                parts.push(binding.primary.clone());
                parts.join("+")
            }
        }
    }
    format!(
        "dictation={} qa={} selection_polish={} translation={} switch_style={} open_app={} style_packs={}",
        describe(Some(&target.dictation)),
        describe(target.qa.as_ref()),
        describe(target.selection_polish.as_ref()),
        describe(Some(&target.translation)),
        describe(target.switch_style.as_ref()),
        describe(target.open_app.as_ref()),
        target.style_packs.len(),
    )
}

fn normalize_modifier_tag(modifier: &str) -> Option<&'static str> {
    match modifier.trim().to_ascii_lowercase().as_str() {
        "ctrl" | "control" => Some("ctrl"),
        "alt" | "option" | "opt" => Some("alt"),
        "shift" => Some("shift"),
        "cmd" | "command" | "super" | "meta" | "win" => Some("super"),
        _ => None,
    }
}

fn modifier_state_bit(modifier: &str) -> Result<u32, BackendError> {
    if is_side_specific_modifier_tag(modifier) {
        return Err(BackendError::new(
            BackendErrorCode::Unsupported,
            format!("fcitx5 does not support side-specific hotkey modifier {modifier}"),
        ));
    }
    match normalize_modifier_tag(modifier) {
        Some("shift") => Ok(1),
        Some("ctrl") => Ok(4),
        Some("alt") => Ok(8),
        Some("super") => Ok(64),
        _ => Err(BackendError::new(
            BackendErrorCode::Unsupported,
            format!("fcitx5 does not support hotkey modifier {modifier}"),
        )),
    }
}

pub fn shortcut_to_raw(binding: &ShortcutBinding) -> Result<(u32, u32), BackendError> {
    if binding.is_unassigned() {
        return Ok((0, 0));
    }
    if let Some((keysym, _)) = bare_modifier_info(binding) {
        return Ok((keysym, 0));
    }
    if let Some(trigger) = legacy_modifier_trigger(binding) {
        return Ok((modifier_trigger_keysym(trigger)?, 0));
    }
    if binding.modifiers.is_empty() && binding.primary.trim().eq_ignore_ascii_case("shift") {
        return Ok((0xffe1, 0));
    }

    let mut states = 0_u32;
    for modifier in &binding.modifiers {
        states |= modifier_state_bit(modifier)?;
    }
    let (symbol, implied_shift) = primary_keysym(&binding.primary)?;
    if implied_shift {
        states |= 1;
    }
    Ok((symbol, states))
}

fn modifier_trigger_keysym(trigger: HotkeyTrigger) -> Result<u32, BackendError> {
    match trigger {
        HotkeyTrigger::RightControl | HotkeyTrigger::Fn => Ok(0xffe4),
        HotkeyTrigger::LeftControl => Ok(0xffe3),
        HotkeyTrigger::RightOption | HotkeyTrigger::RightAlt => Ok(0xffea),
        HotkeyTrigger::LeftOption => Ok(0xffe9),
        HotkeyTrigger::RightCommand => Ok(0xffec),
        HotkeyTrigger::LeftCommand => Ok(0xffeb),
        HotkeyTrigger::LeftShift => Ok(0xffe1),
        HotkeyTrigger::RightShift => Ok(0xffe2),
        HotkeyTrigger::MediaPlayPause | HotkeyTrigger::Custom => Err(BackendError::new(
            BackendErrorCode::Unsupported,
            "the selected modifier trigger is unavailable through fcitx5",
        )),
    }
}

fn primary_keysym(primary: &str) -> Result<(u32, bool), BackendError> {
    if let Some(base) = openless_core::shifted_shortcut_base(primary) {
        return Ok((base as u32, true));
    }
    let canonical = openless_core::canonical_shortcut_primary(primary);
    let trimmed = canonical.as_str();
    if let [character] = trimmed.as_bytes() {
        if character.is_ascii_graphic() {
            return Ok((u32::from(*character), false));
        }
        return Err(unsupported_primary(primary));
    }

    let upper = trimmed.to_ascii_uppercase();
    let symbol = match upper.as_str() {
        "ENTER" => 0xff0d,
        "TAB" => 0xff09,
        "ESCAPE" => 0xff1b,
        "SPACE" => 0x20,
        "BACKSPACE" => 0xff08,
        "DELETE" => 0xffff,
        "INSERT" => 0xff63,
        "HOME" => 0xff50,
        "END" => 0xff57,
        "PAGEUP" => 0xff55,
        "PAGEDOWN" => 0xff56,
        "ARROWUP" => 0xff52,
        "ARROWDOWN" => 0xff54,
        "ARROWLEFT" => 0xff51,
        "ARROWRIGHT" => 0xff53,
        "SCROLLLOCK" => 0xff14,
        "MENU" => 0xff67,
        value if value.starts_with('F') => value
            .strip_prefix('F')
            .filter(|number| {
                !number.is_empty()
                    && !number.starts_with('0')
                    && number.bytes().all(|byte| byte.is_ascii_digit())
            })
            .and_then(|number| number.parse::<u32>().ok())
            .filter(|number| (1..=20).contains(number))
            .map(|number| 0xffbd + number)
            .ok_or_else(|| unsupported_primary(trimmed))?,
        _ => return Err(unsupported_primary(trimmed)),
    };
    Ok((symbol, false))
}

fn unsupported_primary(primary: &str) -> BackendError {
    BackendError::new(
        BackendErrorCode::Unsupported,
        format!("fcitx5 does not support shortcut primary {primary}"),
    )
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn unassigned_shortcuts_map_to_native_unregister_without_weakening_other_keys() {
        let binding = ShortcutBinding::unassigned();
        assert_eq!(shortcut_to_raw(&binding).unwrap(), (0, 0));
        assert!(!is_bare_modifier_binding(&binding));
        assert!(shortcut_to_raw(&ShortcutBinding {
            primary: String::new(),
            modifiers: vec!["ctrl".into()],
        })
        .is_err());
        assert_eq!(
            shortcut_to_raw(&ShortcutBinding {
                primary: " ".into(),
                modifiers: Vec::new(),
            })
            .unwrap(),
            (0x20, 0)
        );
        assert_eq!(
            shortcut_to_raw(&ShortcutBinding {
                primary: "   ".into(),
                modifiers: Vec::new(),
            })
            .unwrap_err()
            .code,
            BackendErrorCode::Unsupported
        );
    }

    #[test]
    fn extended_function_scroll_lock_and_menu_keys_map_to_x11_keysyms() {
        for number in 1..=20_u32 {
            let binding = ShortcutBinding {
                primary: format!("F{number}"),
                modifiers: Vec::new(),
            };
            assert_eq!(shortcut_to_raw(&binding).unwrap(), (0xffbd + number, 0));
        }
        for invalid in ["F0", "F01", "F+1", "F21", "中", "\n"] {
            let binding = ShortcutBinding {
                primary: invalid.into(),
                modifiers: Vec::new(),
            };
            assert_eq!(
                shortcut_to_raw(&binding).unwrap_err().code,
                BackendErrorCode::Unsupported,
                "{invalid} must be rejected"
            );
        }
        for (primary, keysym) in [
            ("ScrollLock", 0xff14_u32),
            ("Scroll_Lock", 0xff14),
            ("Menu", 0xff67),
            ("KeyMenu", 0xff67),
            ("ContextMenu", 0xff67),
            ("Space", 0x20),
            ("Page_Up", 0xff55),
            ("Page_Down", 0xff56),
        ] {
            let binding = ShortcutBinding {
                primary: primary.into(),
                modifiers: vec!["ctrl".into(), "alt".into()],
            };
            assert_eq!(shortcut_to_raw(&binding).unwrap(), (keysym, 4 | 8));
        }
    }

    #[test]
    fn mouse_shortcuts_are_rejected_by_the_linux_host() {
        for primary in ["Mouse4", "Mouse5"] {
            let binding = ShortcutBinding {
                primary: primary.into(),
                modifiers: vec!["ctrl".into()],
            };
            assert_eq!(
                shortcut_to_raw(&binding).unwrap_err().code,
                BackendErrorCode::Unsupported
            );
        }
    }

    #[test]
    fn raw_shortcut_conversion_covers_default_linux_actions() {
        let qa = ShortcutBinding {
            primary: ";".into(),
            modifiers: vec!["ctrl".into(), "shift".into()],
        };
        assert_eq!(shortcut_to_raw(&qa).unwrap(), (b';' as u32, 5));
        assert_eq!(
            shortcut_to_raw(&ShortcutBinding {
                primary: "Shift".into(),
                modifiers: Vec::new(),
            })
            .unwrap(),
            (0xffe1, 0)
        );
    }

    #[test]
    fn modifier_only_bindings_register_the_modifier_keysym() {
        for (primary, keysym, label) in [
            ("LeftControl", 0xffe3_u32, "Left Ctrl"),
            ("ControlLeft", 0xffe3, "Left Ctrl"),
            ("LeftCtrl", 0xffe3, "Left Ctrl"),
            ("RightControl", 0xffe4, "Right Ctrl"),
            ("ControlRight", 0xffe4, "Right Ctrl"),
            ("RightCtrl", 0xffe4, "Right Ctrl"),
            ("LeftShift", 0xffe1, "Left Shift"),
            ("ShiftLeft", 0xffe1, "Left Shift"),
            ("RightShift", 0xffe2, "Right Shift"),
            ("ShiftRight", 0xffe2, "Right Shift"),
            ("LeftAlt", 0xffe9, "Left Alt"),
            ("AltLeft", 0xffe9, "Left Alt"),
            ("LeftOption", 0xffe9, "Left Alt"),
            ("RightAlt", 0xffea, "Right Alt"),
            ("AltRight", 0xffea, "Right Alt"),
            ("RightOption", 0xffea, "Right Alt"),
            ("LeftSuper", 0xffeb, "Left Super"),
            ("SuperLeft", 0xffeb, "Left Super"),
            ("LeftMeta", 0xffeb, "Left Super"),
            ("MetaLeft", 0xffeb, "Left Super"),
            ("OSLeft", 0xffeb, "Left Super"),
            ("LeftCommand", 0xffeb, "Left Super"),
            ("RightSuper", 0xffec, "Right Super"),
            ("SuperRight", 0xffec, "Right Super"),
            ("RightMeta", 0xffec, "Right Super"),
            ("MetaRight", 0xffec, "Right Super"),
            ("OSRight", 0xffec, "Right Super"),
            ("RightCommand", 0xffec, "Right Super"),
        ] {
            let binding = ShortcutBinding {
                primary: primary.into(),
                modifiers: Vec::new(),
            };
            assert!(
                is_bare_modifier_binding(&binding),
                "{primary} must be recognised as modifier-only"
            );
            assert_eq!(
                shortcut_to_raw(&binding).unwrap(),
                (keysym, 0),
                "{primary} must register its own keysym with no modifier bits"
            );
            assert_eq!(shortcut_display_label(&binding), label);
        }
        for ambiguous_or_unsupported in ["Control", "Ctrl", "Alt", "Super", "MediaPlayPause"] {
            let binding = ShortcutBinding {
                primary: ambiguous_or_unsupported.into(),
                modifiers: Vec::new(),
            };
            assert_eq!(
                shortcut_to_raw(&binding).unwrap_err().code,
                BackendErrorCode::Unsupported,
                "{ambiguous_or_unsupported} must not silently pick a side"
            );
        }
        assert_eq!(
            shortcut_to_raw(&ShortcutBinding {
                primary: "ControlLeft".into(),
                modifiers: vec!["alt".into()],
            })
            .unwrap_err()
            .code,
            BackendErrorCode::Unsupported
        );
        let shift = ShortcutBinding {
            primary: "Shift".into(),
            modifiers: Vec::new(),
        };
        assert_eq!(shortcut_to_raw(&shift).unwrap(), (0xffe1, 0));
        let qa = ShortcutBinding {
            primary: ":".into(),
            modifiers: vec!["ctrl".into(), "shift".into()],
        };
        assert!(!is_bare_modifier_binding(&qa));
        assert_eq!(shortcut_to_raw(&qa).unwrap(), (b';' as u32, 5));
        let dictation = ShortcutBinding {
            primary: "A".into(),
            modifiers: vec!["alt".into()],
        };
        assert!(!is_bare_modifier_binding(&dictation));
    }

    #[test]
    fn side_specific_and_unknown_modifiers_fail_instead_of_registering_bare_keys() {
        for binding in [
            ShortcutBinding {
                primary: "A".into(),
                modifiers: vec!["ctrl-left".into()],
            },
            ShortcutBinding {
                primary: "A".into(),
                modifiers: vec!["ctrl-right".into()],
            },
            ShortcutBinding {
                primary: "Space".into(),
                modifiers: vec!["alt-left".into()],
            },
            ShortcutBinding {
                primary: "Enter".into(),
                modifiers: vec!["shift-right".into()],
            },
            ShortcutBinding {
                primary: "S".into(),
                modifiers: vec!["cmd-left".into()],
            },
            ShortcutBinding {
                primary: "K".into(),
                modifiers: vec!["super-right".into()],
            },
            ShortcutBinding {
                primary: "ModifierChord".into(),
                modifiers: vec!["ctrl-left".into(), "super-left".into()],
            },
            ShortcutBinding {
                primary: "Enter".into(),
                modifiers: vec!["cmd".into(), "shift".into(), "banana".into()],
            },
        ] {
            assert_eq!(
                shortcut_to_raw(&binding).unwrap_err().code,
                BackendErrorCode::Unsupported,
                "{binding:?} must fail instead of dropping modifiers"
            );
        }
    }

    #[test]
    fn dictation_and_all_slots_register_exclusively_through_raw_methods() {
        let target = HotkeyRuntimeTarget {
            qa_companion_key: "Space".into(),
            dictation: ShortcutBinding {
                primary: "F13".into(),
                modifiers: vec!["alt".into()],
            },
            dictation_mode: openless_core::shared_types::HotkeyMode::Toggle,
            quick_note: Some(ShortcutBinding::unassigned()),
            qa: Some(ShortcutBinding {
                primary: ":".into(),
                modifiers: vec!["ctrl".into(), "shift".into()],
            }),
            translation: ShortcutBinding {
                primary: "Menu".into(),
                modifiers: vec!["ctrl".into()],
            },
            switch_style: None,
            skip_auto_style: ShortcutBinding {
                primary: "ScrollLock".into(),
                modifiers: Vec::new(),
            },
            open_app: None,
            selection_polish: Some(ShortcutBinding {
                primary: "X".into(),
                modifiers: vec!["alt".into()],
            }),
            coding_agent_enabled: false,
            coding_agent_voice: None,
            coding_agent_panel: None,
            coding_agent_quick: None,
            style_packs: vec![
                openless_core::shared_types::StylePackHotkey {
                    pack_id: "unbound".into(),
                    binding: ShortcutBinding::unassigned(),
                },
                openless_core::shared_types::StylePackHotkey {
                    pack_id: "code".into(),
                    binding: ShortcutBinding {
                        primary: "F20".into(),
                        modifiers: vec!["ctrl".into(), "alt".into()],
                    },
                },
            ],
        };
        let ready = serde_json::json!({
            "daemonRunning": true,
            "loaded": true,
            "hotkeysReady": true,
            "missingHotkeyMembers": [],
        });
        let mut calls = Vec::new();
        let mut packs = Vec::new();
        let status = apply_target_with_diagnostics(
            &target,
            &ready,
            |method, sym, states| {
                calls.push((method.to_string(), sym, states));
                if method == "SetSwitchStyleHotkeyRaw" {
                    return Err(BackendError::new(
                        BackendErrorCode::Platform,
                        "Unknown method SetSwitchStyleHotkeyRaw",
                    ));
                }
                Ok(())
            },
            |entries| {
                packs = entries;
                Ok(())
            },
        )
        .unwrap();
        assert_eq!(
            status,
            Fcitx5HotkeyApplyStatus::Applied {
                skipped_optional_methods: vec!["SetSwitchStyleHotkeyRaw"],
            }
        );
        assert_eq!(
            calls,
            vec![
                ("SetLessComputerHotkeyRaw".into(), 0, 0),
                ("SetHotkeyRaw".into(), 0xffca, 8),
                ("SetQaHotkeyRaw".into(), b';' as u32, 5),
                ("SetQuickNoteHotkeyRaw".into(), 0, 0),
                ("SetSelectionPolishHotkeyRaw".into(), b'x' as u32, 8),
                ("SetTranslationHotkeyRaw".into(), 0xff67, 4),
                ("SetSwitchStyleHotkeyRaw".into(), 0, 0),
                ("SetSkipAutoStyleHotkeyRaw".into(), 0xff14, 0),
                ("SetOpenAppHotkeyRaw".into(), 0, 0),
            ]
        );
        assert_eq!(packs, vec![("code".into(), 0xffd1, 4 | 8)]);

        let required_missing = apply_target_with_diagnostics(
            &target,
            &ready,
            |method, _, _| {
                if method == "SetSkipAutoStyleHotkeyRaw" {
                    return Err(BackendError::new(
                        BackendErrorCode::Platform,
                        "Unknown method SetSkipAutoStyleHotkeyRaw",
                    ));
                }
                Ok(())
            },
            |_| Ok(()),
        );
        assert!(required_missing.is_err());
    }

    #[test]
    fn unsupported_slot_fails_before_mutating_fcitx5() {
        let target = HotkeyRuntimeTarget {
            qa_companion_key: "Space".into(),
            dictation: ShortcutBinding {
                primary: "A".into(),
                modifiers: vec!["alt".into()],
            },
            dictation_mode: openless_core::shared_types::HotkeyMode::Toggle,
            quick_note: None,
            qa: Some(ShortcutBinding {
                primary: "D".into(),
                modifiers: vec!["ctrl-left".into()],
            }),
            translation: ShortcutBinding {
                primary: "Z".into(),
                modifiers: vec!["alt".into()],
            },
            switch_style: None,
            skip_auto_style: ShortcutBinding::unassigned(),
            open_app: None,
            selection_polish: None,
            coding_agent_enabled: false,
            coding_agent_voice: None,
            coding_agent_panel: None,
            coding_agent_quick: None,
            style_packs: Vec::new(),
        };
        let ready = serde_json::json!({
            "daemonRunning": true,
            "loaded": true,
            "hotkeysReady": true,
            "missingHotkeyMembers": [],
        });
        let called = std::cell::Cell::new(false);
        let error = apply_target_with_diagnostics(
            &target,
            &ready,
            |_, _, _| {
                called.set(true);
                Ok(())
            },
            |_| {
                called.set(true);
                Ok(())
            },
        )
        .unwrap_err();
        assert_eq!(error.code, BackendErrorCode::Unsupported);
        assert!(!called.get());
    }

    #[test]
    fn not_ready_plugin_never_reports_registration_complete_or_calls_dbus() {
        let target = HotkeyRuntimeTarget {
            qa_companion_key: "Space".into(),
            dictation: ShortcutBinding {
                primary: "AltRight".into(),
                modifiers: Vec::new(),
            },
            dictation_mode: openless_core::shared_types::HotkeyMode::Toggle,
            quick_note: None,
            qa: None,
            translation: ShortcutBinding::unassigned(),
            switch_style: None,
            skip_auto_style: ShortcutBinding::unassigned(),
            open_app: None,
            selection_polish: None,
            coding_agent_enabled: false,
            coding_agent_voice: None,
            coding_agent_panel: None,
            coding_agent_quick: None,
            style_packs: Vec::new(),
        };
        let incompatible = serde_json::json!({
            "daemonRunning": true,
            "loaded": true,
            "hotkeysReady": false,
            "missingHotkeyMembers": ["signal:DictationKeyEvent(uub)", "signal:DictationKeyCombined(uub)"],
        });
        let called = std::cell::Cell::new(false);
        let status = apply_target_with_diagnostics(
            &target,
            &incompatible,
            |_, _, _| {
                called.set(true);
                Ok(())
            },
            |_| {
                called.set(true);
                Ok(())
            },
        )
        .unwrap();
        assert!(!called.get());
        assert_eq!(
            status,
            Fcitx5HotkeyApplyStatus::NotReady {
                daemon_running: true,
                loaded: true,
                missing_members: vec![
                    "signal:DictationKeyEvent(uub)".into(),
                    "signal:DictationKeyCombined(uub)".into(),
                ],
            }
        );
    }

    #[test]
    fn registration_summary_shows_modifier_triggers() {
        let target = HotkeyRuntimeTarget {
            qa_companion_key: "Space".into(),
            dictation: ShortcutBinding {
                primary: "A".into(),
                modifiers: vec!["ctrl-left".into()],
            },
            dictation_mode: openless_core::shared_types::HotkeyMode::Toggle,
            quick_note: None,
            qa: Some(ShortcutBinding {
                primary: ":".into(),
                modifiers: vec!["ctrl".into(), "shift".into()],
            }),
            translation: ShortcutBinding {
                primary: "Z".into(),
                modifiers: vec!["alt".into()],
            },
            switch_style: None,
            skip_auto_style: ShortcutBinding { primary: "Space".into(), modifiers: vec!["alt".into()] },
            open_app: None,
            selection_polish: Some(ShortcutBinding {
                primary: "X".into(),
                modifiers: vec!["alt".into()],
            }),
            coding_agent_enabled: true,
            coding_agent_voice: Some(ShortcutBinding {
                primary: "LeftControl".into(),
                modifiers: Vec::new(),
            }),
            coding_agent_panel: None,
            coding_agent_quick: None,
            style_packs: Vec::new(),
        };
        let summary = registration_summary(&target);
        assert!(summary.contains("dictation=ctrl-left+A"), "{summary}");
        assert!(summary.contains("qa=ctrl+shift+:"), "{summary}");
    }

    #[test]
    fn shifted_printable_uses_base_keysym_and_shift_state() {
        let shortcut = ShortcutBinding {
            primary: "?".into(),
            modifiers: vec!["ctrl".into()],
        };
        assert_eq!(shortcut_to_raw(&shortcut).unwrap(), (b'/' as u32, 5));
    }

    #[test]
    fn qa_default_binding_registers_the_base_key_with_ctrl_shift() {
        let qa = ShortcutBinding {
            primary: ":".into(),
            modifiers: vec!["ctrl".into(), "shift".into()],
        };
        assert_eq!(shortcut_to_raw(&qa).unwrap(), (b';' as u32, 0x5));
    }

    #[test]
    fn legacy_addon_may_omit_optional_extended_hotkey_methods() {
        assert!(tolerate_optional_fcitx_method(Ok(())).is_ok());
        for message in [
            "Unknown method SetLessComputerHotkeyRaw",
            "Unknown method SetSwitchStyleHotkeyRaw",
            "org.freedesktop.DBus.Error.UnknownMethod",
        ] {
            assert!(tolerate_optional_fcitx_method(Err(BackendError::new(
                BackendErrorCode::Platform,
                message,
            )))
            .is_ok());
        }
    }

    #[test]
    fn optional_hotkey_compatibility_does_not_hide_other_failures() {
        let error = BackendError::new(BackendErrorCode::Platform, "session bus unavailable");
        assert_eq!(
            tolerate_optional_fcitx_method(Err(error.clone())).unwrap_err(),
            error
        );
    }
}
