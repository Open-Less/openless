use std::sync::Arc;

use openless_core::shared_types::{HotkeyTrigger, ShortcutBinding};
use openless_core::{
    legacy_modifier_trigger, BackendError, BackendErrorCode, HotkeyRuntimeTarget, ProviderSlot,
    SettingsEffectFailure, SettingsEffectKind, SettingsEffectPlan, SettingsEffectReceipt,
    SettingsRuntime,
};

use crate::LinuxCredentialStore;

pub fn shortcut_display_label(binding: &ShortcutBinding) -> String {
    let primary = match legacy_modifier_trigger(binding) {
        Some(HotkeyTrigger::RightOption | HotkeyTrigger::RightAlt) => "Right Alt",
        Some(HotkeyTrigger::LeftOption) => "Left Alt",
        Some(HotkeyTrigger::RightControl) => "Right Ctrl",
        Some(HotkeyTrigger::LeftControl) => "Left Ctrl",
        Some(HotkeyTrigger::RightCommand) => "Right Super",
        Some(HotkeyTrigger::LeftCommand) => "Left Super",
        Some(HotkeyTrigger::LeftShift) => "Left Shift",
        Some(HotkeyTrigger::RightShift) => "Right Shift",
        _ => match binding.primary.trim() {
            "AltRight" => "Right Alt",
            "AltLeft" => "Left Alt",
            "ControlRight" => "Right Ctrl",
            "ControlLeft" => "Left Ctrl",
            "ShiftRight" => "Right Shift",
            "ShiftLeft" => "Left Shift",
            "MetaRight" | "OSRight" => "Right Super",
            "MetaLeft" | "OSLeft" => "Left Super",
            _ => return binding.display_label(&crate::default_linux_platform_profile()),
        },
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

    pub fn reapply_hotkeys(preferences:&openless_core::UserPreferences)->Result<(),BackendError>{
        let effects=Fcitx5SettingsEffects{credentials:None,autostart:Err("not needed for hotkeys".into())};
        effects.apply_hotkeys(&HotkeyRuntimeTarget::from_preferences(preferences,&crate::default_linux_platform_profile()))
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
        if plan.windows_keyboard.is_some() {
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
        if change.previous.coding_agent_voice != change.next.coding_agent_voice {
            let mut previous = change.previous.clone();
            previous.coding_agent_voice = change.next.coding_agent_voice.clone();
            if previous == change.next {
                return Ok(());
            }
        }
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
        if !crate::fcitx5::available() {
            log::info!("[fcitx] addon unavailable; desired hotkeys saved without Fcitx registration");
            return Ok(());
        }
        log::info!(
            "[fcitx] hotkey registration: {}",
            registration_summary(target)
        );
        tolerate_optional_fcitx_method(apply_action_hotkey("SetLessComputerHotkeyRaw", None))?;
        apply_dictation_hotkey(&target.dictation)?;
        apply_action_hotkey("SetQaHotkeyRaw", target.qa.as_ref())?;
        tolerate_optional_fcitx_method(apply_action_hotkey(
            "SetQuickNoteHotkeyRaw",
            target.quick_note.as_ref(),
        ))?;
        apply_action_hotkey(
            "SetSelectionPolishHotkeyRaw",
            target.selection_polish.as_ref(),
        )?;
        apply_action_hotkey("SetTranslationHotkeyRaw", Some(&target.translation))?;
        tolerate_optional_fcitx_method(apply_action_hotkey(
            "SetSwitchStyleHotkeyRaw",
            target.switch_style.as_ref(),
        ))?;
        tolerate_optional_fcitx_method(apply_action_hotkey(
            "SetSkipAutoStyleHotkeyRaw",
            Some(&target.skip_auto_style),
        ))?;
        tolerate_optional_fcitx_method(apply_action_hotkey(
            "SetOpenAppHotkeyRaw",
            target.open_app.as_ref(),
        ))?;
        let mut style_pack_hotkeys = Vec::with_capacity(target.style_packs.len());
        for hotkey in &target.style_packs {
            let (symbol, states) = registerable_raw(&hotkey.binding)?;
            if symbol == 0 {
                continue;
            }
            style_pack_hotkeys.push((hotkey.pack_id.clone(), symbol, states));
        }
        if style_pack_hotkeys.is_empty() {
            log::info!("[fcitx] registered SetStylePackHotkeys 0 entries");
        } else {
            for (pack_id, symbol, states) in &style_pack_hotkeys {
                log::info!(
                    "[fcitx] registered SetStylePackHotkeys pack={} sym=0x{:x} states=0x{:x}",
                    pack_id,
                    symbol,
                    states
                );
            }
        }
        tolerate_optional_fcitx_method(crate::fcitx5::set_style_pack_hotkeys(style_pack_hotkeys))?;
        Ok(())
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

fn tolerate_optional_fcitx_method(result: Result<(), BackendError>) -> Result<(), BackendError> {
    match result {
        Err(error)
            if error.message.contains("Unknown method")
                || error.message.contains("UnknownMethod") =>
        {
            log::warn!(
                "[fcitx] running addon lacks an optional extended hotkey method; continuing with the legacy interface: {}",
                error.message
            );
            Ok(())
        }
        result => result,
    }
}

fn apply_dictation_hotkey(binding: &ShortcutBinding) -> Result<(), BackendError> {
    if binding.is_unassigned() || legacy_modifier_trigger(binding).is_some() {
        let raw = registerable_raw(binding)?;
        let result = crate::fcitx5::set_raw_hotkey("SetHotkeyRaw", raw.0, raw.1);
        log_registration_result("SetHotkeyRaw", raw, &result);
        return result;
    }
    let key = binding_to_fcitx_key(binding);
    log::info!(
        "[fcitx] registered SetCustomDictationTrigger key={} sym=0x{:x} states=0x{:x}",
        key,
        shortcut_to_raw(binding).map(|raw| raw.0).unwrap_or(0),
        shortcut_to_raw(binding).map(|raw| raw.1).unwrap_or(0)
    );
    crate::fcitx5::set_custom_dictation_trigger(&key)
}

fn apply_action_hotkey(
    method: &str,
    binding: Option<&ShortcutBinding>,
) -> Result<(), BackendError> {
    let raw = binding.map(registerable_raw).transpose()?.unwrap_or((0, 0));
    let result = crate::fcitx5::set_raw_hotkey(method, raw.0, raw.1);
    log_registration_result(method, raw, &result);
    result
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

pub(crate) fn registerable_raw(binding: &ShortcutBinding) -> Result<(u32, u32), BackendError> {
    shortcut_to_raw(binding)
}

pub fn is_bare_modifier_binding(binding: &ShortcutBinding) -> bool {
    if !binding.modifiers.is_empty() {
        return false;
    }
    if legacy_modifier_trigger(binding).is_some() {
        return true;
    }
    matches!(
        binding.primary.trim().to_ascii_lowercase().as_str(),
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
            Some(binding) if is_bare_modifier_binding(binding) => {
                format!("modifier({})", binding.primary)
            }
            Some(binding) => {
                let mut parts: Vec<String> = binding
                    .modifiers
                    .iter()
                    .map(|modifier| normalize_modifier_tag(modifier))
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

pub(crate) fn normalize_modifier_tag(modifier: &str) -> String {
    match modifier.trim().to_ascii_lowercase().as_str() {
        "ctrl" | "control" => "ctrl".to_string(),
        "alt" | "option" | "opt" => "alt".to_string(),
        "shift" => "shift".to_string(),
        "cmd" | "command" | "super" | "meta" | "win" => "super".to_string(),
        other => {
            log::warn!("[fcitx] dropping unknown hotkey modifier '{other}'");
            String::new()
        }
    }
}

fn binding_to_fcitx_key(binding: &ShortcutBinding) -> String {
    let mut parts = Vec::new();
    for modifier in &binding.modifiers {
        let normalized = match normalize_modifier_tag(modifier).as_str() {
            "ctrl" => "Control".to_string(),
            "alt" => "Alt".to_string(),
            "shift" => "Shift".to_string(),
            "super" => "Super".to_string(),
            _ => continue,
        };
        if !parts.contains(&normalized) {
            parts.push(normalized);
        }
    }
    parts.push(normalize_fcitx_primary(&binding.primary));
    parts.join("+")
}

fn normalize_fcitx_primary(primary: &str) -> String {
    let trimmed = primary.trim();
    let stripped = trimmed.strip_prefix("Key").unwrap_or(trimmed);
    let lower = stripped.to_ascii_lowercase();
    // fcitx5 names are case-sensitive and it ignores a name it does not know.
    match lower.as_str() {
        "menu" => "Menu",
        "enter" | "return" => "Return",
        "tab" => "Tab",
        "esc" | "escape" => "Escape",
        "backspace" => "BackSpace",
        "delete" | "del" => "Delete",
        "home" => "Home",
        "end" => "End",
        "pageup" => "Page_Up",
        "pagedown" => "Page_Down",
        "arrowup" | "up" => "Up",
        "arrowdown" | "down" => "Down",
        "arrowleft" | "left" => "Left",
        "arrowright" | "right" => "Right",
        key if key
            .strip_prefix('f')
            .is_some_and(|n| n.parse::<u8>().is_ok()) =>
        {
            return key.to_ascii_uppercase();
        }
        _ => return lower,
    }
    .to_string()
}

pub fn shortcut_to_raw(binding: &ShortcutBinding) -> Result<(u32, u32), BackendError> {
    if binding.is_unassigned() {
        return Ok((0, 0));
    }
    if let Some(trigger) = legacy_modifier_trigger(binding) {
        return Ok((modifier_trigger_keysym(trigger)?, 0));
    }
    if binding.modifiers.is_empty() && binding.primary.eq_ignore_ascii_case("shift") {
        return Ok((0xffe1, 0));
    }

    let mut states = 0_u32;
    for modifier in &binding.modifiers {
        states |= match normalize_modifier_tag(modifier).as_str() {
            "shift" => 1,
            "ctrl" => 4,
            "alt" => 8,
            "super" => 64,
            _ => 0,
        };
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
    let trimmed = primary.trim();
    if trimmed.chars().count() == 1 {
        let character = trimmed.chars().next().expect("single character");
        let shifted = match character {
            ':' => Some(';'),
            '<' => Some(','),
            '>' => Some('.'),
            '?' => Some('/'),
            '|' => Some('\\'),
            '{' => Some('['),
            '}' => Some(']'),
            '"' => Some('\''),
            '~' => Some('`'),
            '_' => Some('-'),
            '+' => Some('='),
            '!' => Some('1'),
            '@' => Some('2'),
            '#' => Some('3'),
            '$' => Some('4'),
            '%' => Some('5'),
            '^' => Some('6'),
            '&' => Some('7'),
            '*' => Some('8'),
            '(' => Some('9'),
            ')' => Some('0'),
            _ => None,
        };
        let normalized = shifted.unwrap_or(character).to_ascii_lowercase();
        return Ok((normalized as u32, shifted.is_some()));
    }

    let upper = trimmed.to_ascii_uppercase();
    let symbol = match upper.as_str() {
        "ENTER" | "RETURN" => 0xff0d,
        "TAB" => 0xff09,
        "ESC" | "ESCAPE" => 0xff1b,
        "SPACE" => 0x20,
        "BACKSPACE" => 0xff08,
        "DELETE" | "DEL" => 0xffff,
        "HOME" => 0xff50,
        "END" => 0xff57,
        "PAGEUP" => 0xff55,
        "PAGEDOWN" => 0xff56,
        "ARROWUP" | "UP" => 0xff52,
        "ARROWDOWN" | "DOWN" => 0xff54,
        "ARROWLEFT" | "LEFT" => 0xff51,
        "ARROWRIGHT" | "RIGHT" => 0xff53,
        value if value.starts_with('F') => value
            .strip_prefix('F')
            .and_then(|number| number.parse::<u32>().ok())
            .filter(|number| (1..=12).contains(number))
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
        assert_eq!(registerable_raw(&binding).unwrap(), (0, 0));
        assert!(!is_bare_modifier_binding(&binding));
        assert!(registerable_raw(&ShortcutBinding {
            primary: String::new(),
            modifiers: vec!["ctrl".into()],
        })
        .is_err());
    }

    #[test]
    fn menu_primary_keeps_the_case_fcitx_expects() {
        let binding = ShortcutBinding {
            primary: "Menu".into(),
            modifiers: Vec::new(),
        };
        assert_eq!(binding_to_fcitx_key(&binding), "Menu");
        let key_cased = ShortcutBinding {
            primary: "KeyMenu".into(),
            modifiers: Vec::new(),
        };
        assert_eq!(binding_to_fcitx_key(&key_cased), "Menu");
        let space = ShortcutBinding {
            primary: "Space".into(),
            modifiers: vec!["ctrl".into(), "alt".into()],
        };
        assert_eq!(binding_to_fcitx_key(&space), "Control+Alt+space");
    }

    #[test]
    fn named_primaries_use_the_names_fcitx_knows() {
        for (primary, name) in [
            ("F9", "F9"),
            ("f12", "F12"),
            ("F", "f"),
            ("PageUp", "Page_Up"),
            ("ArrowLeft", "Left"),
            ("Backspace", "BackSpace"),
            ("Home", "Home"),
            ("Esc", "Escape"),
        ] {
            let binding = ShortcutBinding {
                primary: primary.into(),
                modifiers: Vec::new(),
            };
            assert_eq!(binding_to_fcitx_key(&binding), name);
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
        for (primary, keysym) in [
            ("LeftControl", 0xffe3_u32),
            ("RightControl", 0xffe4),
            ("LeftShift", 0xffe1),
            ("RightShift", 0xffe2),
            ("LeftAlt", 0xffe9),
            ("LeftSuper", 0xffeb),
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
                registerable_raw(&binding).unwrap(),
                (keysym, 0),
                "{primary} must register its own keysym with no modifier bits"
            );
        }
        let shift = ShortcutBinding {
            primary: "Shift".into(),
            modifiers: Vec::new(),
        };
        assert_eq!(registerable_raw(&shift).unwrap(), (0xffe1, 0));
        let qa = ShortcutBinding {
            primary: ":".into(),
            modifiers: vec!["ctrl".into(), "shift".into()],
        };
        assert!(!is_bare_modifier_binding(&qa));
        assert_eq!(registerable_raw(&qa).unwrap(), (b';' as u32, 5));
        let dictation = ShortcutBinding {
            primary: "A".into(),
            modifiers: vec!["alt".into()],
        };
        assert!(!is_bare_modifier_binding(&dictation));
    }

    #[test]
    fn unknown_modifiers_are_dropped_instead_of_aborting() {
        let binding = ShortcutBinding {
            primary: "Enter".into(),
            modifiers: vec!["cmd".into(), "shift".into(), "banana".into()],
        };
        assert_eq!(shortcut_to_raw(&binding).unwrap(), (0xff0d, 64 | 1));
        assert_eq!(binding_to_fcitx_key(&binding), "Super+Shift+Return");
    }

    #[test]
    fn registration_summary_shows_modifier_triggers() {
        let target = HotkeyRuntimeTarget {
            qa_companion_key: "Space".into(),
            dictation: ShortcutBinding {
                primary: "A".into(),
                modifiers: vec!["alt".into()],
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
        assert!(summary.contains("dictation=alt+A"), "{summary}");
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
