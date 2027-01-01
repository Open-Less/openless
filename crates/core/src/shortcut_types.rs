//! Pure shortcut compatibility helpers shared by host adapters.

use std::collections::BTreeSet;

use crate::platform_profile::{PlatformProfile, ShortcutPlatformRules};
use crate::shared_types::{ComboBinding, HotkeyTrigger, ShortcutBinding, UserPreferences};

mod collisions;
mod edit;
#[cfg(test)]
mod tests;

pub use collisions::{reconcile_hotkey_collisions, reject_hotkey_collisions};
pub use edit::{ShortcutCommand, ShortcutEditError};

#[derive(Debug, thiserror::Error, PartialEq, Eq)]
pub enum ShortcutBindingError {
    #[error("不支持的修饰键: {0}")]
    UnsupportedModifier(String),
    #[error("不支持的主键: {0}")]
    UnsupportedKey(String),
}

/// Physical modifier keys shared by shortcut validation and native listeners.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum SideModifier {
    CmdLeft,
    CmdRight,
    CtrlLeft,
    CtrlRight,
    AltLeft,
    AltRight,
    ShiftLeft,
    ShiftRight,
}

impl SideModifier {
    pub fn from_tag(raw: &str) -> Option<Self> {
        Some(match normalize_side_modifier_tag(raw).as_str() {
            "cmd-left" => Self::CmdLeft,
            "cmd-right" => Self::CmdRight,
            "ctrl-left" => Self::CtrlLeft,
            "ctrl-right" => Self::CtrlRight,
            "alt-left" => Self::AltLeft,
            "alt-right" => Self::AltRight,
            "shift-left" => Self::ShiftLeft,
            "shift-right" => Self::ShiftRight,
            _ => return None,
        })
    }

    pub fn mask(self) -> u8 {
        1 << self as u8
    }
}

const MODIFIER_CHORD_PRIMARY: &str = "ModifierChord";

pub fn is_modifier_chord_binding(binding: &ShortcutBinding) -> bool {
    binding
        .primary
        .trim()
        .eq_ignore_ascii_case(MODIFIER_CHORD_PRIMARY)
}

pub fn normalize_side_modifier_tag(raw: &str) -> String {
    match raw.trim().to_ascii_lowercase().as_str() {
        "super-left" => "cmd-left".into(),
        "super-right" => "cmd-right".into(),
        tag => tag.to_string(),
    }
}

pub fn is_side_specific_modifier_tag(raw: &str) -> bool {
    SideModifier::from_tag(raw).is_some()
}

pub fn binding_requires_side_aware_hook(binding: &ShortcutBinding) -> bool {
    !binding.modifiers.is_empty()
        && binding
            .modifiers
            .iter()
            .any(|tag| is_side_specific_modifier_tag(tag))
}

pub fn is_mouse_button_primary(primary: &str) -> bool {
    matches!(
        primary.trim().to_ascii_uppercase().as_str(),
        "MOUSE4" | "MOUSE5"
    )
}

pub fn binding_requires_mouse_hook(binding: &ShortcutBinding) -> bool {
    is_mouse_button_primary(&binding.primary)
}

pub const SIDE_SPECIFIC_NON_DICTATION_MSG: &str =
    "Side-specific modifier shortcuts are only supported for dictation start/stop.";

pub const MOUSE_NON_DICTATION_MSG: &str =
    "Mouse button shortcuts are only supported for dictation start/stop.";

pub fn reject_side_specific_non_dictation(binding: &ShortcutBinding) -> Result<(), String> {
    if binding.primary == "MacDictationKey" {
        return Err("The Mac Dictation key is only supported for dictation start/stop.".into());
    }
    if binding_requires_mouse_hook(binding) {
        return Err(MOUSE_NON_DICTATION_MSG.to_string());
    }
    if binding_requires_side_aware_hook(binding) {
        return Err(SIDE_SPECIFIC_NON_DICTATION_MSG.to_string());
    }
    Ok(())
}

fn normalize_modifier_tag_with_rules(raw: &str, rules: &dyn ShortcutPlatformRules) -> String {
    let tag = raw.trim().to_ascii_lowercase();
    if is_side_specific_modifier_tag(&tag) {
        return tag;
    }
    if rules.cmd_maps_to_ctrl() && matches!(tag.as_str(), "cmd" | "command") {
        return "ctrl".to_string();
    }
    tag
}

fn physical_class_from_generic_tag(tag: &str) -> String {
    match tag {
        "ctrl" | "control" => "Control".to_string(),
        "alt" | "option" | "opt" => "Alt".to_string(),
        "shift" => "Shift".to_string(),
        "cmd" | "command" | "super" | "meta" | "win" => "Super".to_string(),
        other => other.to_string(),
    }
}

fn physical_modifier_class_with_rules(raw: &str, rules: &dyn ShortcutPlatformRules) -> String {
    use SideModifier::*;
    match SideModifier::from_tag(raw) {
        Some(CmdLeft | CmdRight) => "Super".into(),
        Some(CtrlLeft | CtrlRight) => "Control".into(),
        Some(AltLeft | AltRight) => "Alt".into(),
        Some(ShiftLeft | ShiftRight) => "Shift".into(),
        None => physical_class_from_generic_tag(&normalize_modifier_tag_with_rules(raw, rules)),
    }
}

fn physical_modifier_set_with_rules(
    binding: &ShortcutBinding,
    rules: &dyn ShortcutPlatformRules,
) -> BTreeSet<String> {
    let mut physical: BTreeSet<_> = binding
        .modifiers
        .iter()
        .map(|raw| physical_modifier_class_with_rules(raw, rules))
        .collect();
    if rules.symbol_implies_shift() && shifted_shortcut_base(&binding.primary).is_some() {
        physical.insert("Shift".into());
    }
    physical
}

fn is_bare_shift(binding: &ShortcutBinding) -> bool {
    binding.modifiers.is_empty() && binding.primary.trim().eq_ignore_ascii_case("shift")
}

fn normalize_primary(raw: &str) -> String {
    if raw == " " {
        return "space".to_string();
    }
    let trimmed = raw.trim();
    if trimmed.chars().count() == 1 {
        return trimmed.to_ascii_lowercase();
    }
    trimmed
        .chars()
        .filter(|character| !matches!(character, ' ' | '-' | '_'))
        .collect::<String>()
        .to_ascii_lowercase()
}

/// US punctuation as stored in legacy shortcuts. Each host still decides
/// whether the symbol itself supplies a Shift modifier.
pub fn shifted_shortcut_base(raw: &str) -> Option<char> {
    let [symbol] = raw.trim().as_bytes() else {
        return None;
    };
    const SHIFTED: &[u8; 21] = b")!@#$%^&*(:<>?|{}\"~_+";
    const BASE: &[u8; 21] = b"0123456789;,./\\[]'\x60-=";
    let index = SHIFTED.iter().position(|candidate| candidate == symbol)?;
    Some(char::from(BASE[index]))
}

pub fn canonical_shortcut_primary(raw: &str) -> String {
    if let Some(base) = shifted_shortcut_base(raw) {
        return base.to_string();
    }
    let normalized = normalize_primary(raw);
    match normalized.as_str() {
        "return" => "enter".into(),
        "contextmenu" | "keymenu" => "menu".into(),
        "esc" => "escape".into(),
        "del" => "delete".into(),
        "up" => "arrowup".into(),
        "down" => "arrowdown".into(),
        "left" => "arrowleft".into(),
        "right" => "arrowright".into(),
        _ => normalized,
    }
}

fn legacy_modifier_trigger_for_primary(raw: &str) -> Option<HotkeyTrigger> {
    match normalize_primary(raw).as_str() {
        "rightoption" | "rightalt" | "altright" | "optionright" | "rightopt" | "optright" => {
            Some(HotkeyTrigger::RightOption)
        }
        "leftoption" | "leftalt" | "altleft" | "optionleft" | "leftopt" | "optleft" => {
            Some(HotkeyTrigger::LeftOption)
        }
        "rightcontrol" | "rightctrl" | "controlright" | "ctrlright" => {
            Some(HotkeyTrigger::RightControl)
        }
        "leftcontrol" | "leftctrl" | "controlleft" | "ctrlleft" => Some(HotkeyTrigger::LeftControl),
        "rightcommand" | "rightcmd" | "rightsuper" | "rightmeta" | "rightos" | "rightwin"
        | "commandright" | "cmdright" | "superright" | "metaright" | "osright" | "winright" => {
            Some(HotkeyTrigger::RightCommand)
        }
        "leftcommand" | "leftcmd" | "leftsuper" | "leftmeta" | "leftos" | "leftwin"
        | "commandleft" | "cmdleft" | "superleft" | "metaleft" | "osleft" | "winleft" => {
            Some(HotkeyTrigger::LeftCommand)
        }
        "leftshift" | "shiftleft" => Some(HotkeyTrigger::LeftShift),
        "rightshift" | "shiftright" => Some(HotkeyTrigger::RightShift),
        "fn" | "function" => Some(HotkeyTrigger::Fn),
        "mediaplaypause" | "mediaplay" | "playpause" => Some(HotkeyTrigger::MediaPlayPause),
        _ => None,
    }
}

pub fn legacy_modifier_trigger(binding: &ShortcutBinding) -> Option<HotkeyTrigger> {
    if !binding.modifiers.is_empty() {
        return None;
    }
    legacy_modifier_trigger_for_primary(&binding.primary)
}

fn physical_legacy_trigger_with_rules(
    binding: &ShortcutBinding,
    rules: &dyn ShortcutPlatformRules,
) -> Option<HotkeyTrigger> {
    let trigger = legacy_modifier_trigger(binding)?;
    if trigger == HotkeyTrigger::Fn {
        if let Some(mapped) = legacy_modifier_trigger_for_primary(rules.legacy_fn_key_code()) {
            return Some(mapped);
        }
    }
    Some(trigger)
}

pub fn bindings_overlap(
    left: &ShortcutBinding,
    right: &ShortcutBinding,
    profile: &PlatformProfile,
) -> bool {
    bindings_overlap_with_rules(left, right, profile.shortcut_rules.as_ref())
}

pub fn bindings_overlap_with_rules(
    left: &ShortcutBinding,
    right: &ShortcutBinding,
    rules: &dyn ShortcutPlatformRules,
) -> bool {
    if left.is_unassigned() || right.is_unassigned() {
        return false;
    }
    let left_legacy = physical_legacy_trigger_with_rules(left, rules);
    let right_legacy = physical_legacy_trigger_with_rules(right, rules);
    if (is_bare_shift(left)
        && matches!(
            right_legacy,
            Some(HotkeyTrigger::LeftShift | HotkeyTrigger::RightShift)
        ))
        || (is_bare_shift(right)
            && matches!(
                left_legacy,
                Some(HotkeyTrigger::LeftShift | HotkeyTrigger::RightShift)
            ))
    {
        return true;
    }
    match (left_legacy, right_legacy) {
        (Some(left), Some(right)) => left == right,
        (Some(_), None) | (None, Some(_)) => false,
        (None, None) => {
            if canonical_shortcut_primary(&left.primary)
                != canonical_shortcut_primary(&right.primary)
            {
                return false;
            }
            let left_side = binding_requires_side_aware_hook(left);
            let right_side = binding_requires_side_aware_hook(right);
            if left_side && right_side {
                let left_modifiers: BTreeSet<String> = left
                    .modifiers
                    .iter()
                    .map(|raw| normalize_side_modifier_tag(raw))
                    .collect();
                let right_modifiers: BTreeSet<String> = right
                    .modifiers
                    .iter()
                    .map(|raw| normalize_side_modifier_tag(raw))
                    .collect();
                return left_modifiers == right_modifiers;
            }
            physical_modifier_set_with_rules(left, rules)
                == physical_modifier_set_with_rules(right, rules)
        }
    }
}

pub fn binding_from_legacy_trigger(trigger: HotkeyTrigger) -> ShortcutBinding {
    let primary = match trigger {
        HotkeyTrigger::RightOption | HotkeyTrigger::RightAlt => "RightOption",
        HotkeyTrigger::LeftOption => "LeftOption",
        HotkeyTrigger::RightControl => "RightControl",
        HotkeyTrigger::LeftControl => "LeftControl",
        HotkeyTrigger::RightCommand => "RightCommand",
        HotkeyTrigger::LeftCommand => "LeftCommand",
        HotkeyTrigger::LeftShift => "LeftShift",
        HotkeyTrigger::RightShift => "RightShift",
        HotkeyTrigger::Fn => "Fn",
        HotkeyTrigger::MediaPlayPause => "MediaPlayPause",
        HotkeyTrigger::Custom => "RightOption",
    };
    ShortcutBinding {
        primary: primary.into(),
        modifiers: Vec::new(),
    }
}

pub fn validate_shortcut_binding(
    binding: &ShortcutBinding,
    profile: &PlatformProfile,
) -> Result<(), ShortcutBindingError> {
    validate_shortcut_binding_with_rules(binding, profile.shortcut_rules.as_ref())
}

pub fn validate_shortcut_binding_with_rules(
    binding: &ShortcutBinding,
    rules: &dyn ShortcutPlatformRules,
) -> Result<(), ShortcutBindingError> {
    if rules.supports_trigger(&binding.primary) && binding.modifiers.is_empty() {
        return Ok(());
    }
    if legacy_modifier_trigger(binding).is_some() {
        return Ok(());
    }
    if is_bare_shift(binding) {
        return Ok(());
    }
    if is_modifier_chord_binding(binding) {
        if binding.modifiers.len() < 2 {
            return Err(ShortcutBindingError::UnsupportedKey(
                binding.primary.trim().to_string(),
            ));
        }
        let mut unique = BTreeSet::new();
        for raw in &binding.modifiers {
            if !is_side_specific_modifier_tag(raw) {
                return Err(ShortcutBindingError::UnsupportedModifier(raw.clone()));
            }
            let normalized = normalize_side_modifier_tag(raw);
            if !unique.insert(normalized) {
                return Err(ShortcutBindingError::UnsupportedModifier(raw.clone()));
            }
        }
        return Ok(());
    }

    if binding_requires_mouse_hook(binding) && binding_requires_side_aware_hook(binding) {
        return Err(ShortcutBindingError::UnsupportedModifier(
            "mouse button bindings do not support side-specific modifiers".into(),
        ));
    }

    validate_primary(&binding.primary)?;
    let side_aware = binding_requires_side_aware_hook(binding);
    for raw in &binding.modifiers {
        if side_aware {
            if !is_side_specific_modifier_tag(raw) {
                return Err(ShortcutBindingError::UnsupportedModifier(raw.clone()));
            }
            continue;
        }
        let normalized = normalize_modifier_tag_with_rules(raw, rules);
        if !matches!(
            normalized.as_str(),
            "cmd"
                | "command"
                | "super"
                | "meta"
                | "win"
                | "ctrl"
                | "control"
                | "alt"
                | "option"
                | "opt"
                | "shift"
        ) {
            return Err(ShortcutBindingError::UnsupportedModifier(normalized));
        }
    }
    Ok(())
}

fn validate_primary(raw: &str) -> Result<(), ShortcutBindingError> {
    let raw = if raw == " " { "Space" } else { raw };
    let trimmed = raw.trim();
    if trimmed.is_empty() {
        return Err(ShortcutBindingError::UnsupportedKey("(空)".into()));
    }
    if trimmed.chars().count() == 1
        && trimmed
            .chars()
            .next()
            .is_some_and(is_supported_shortcut_character)
    {
        return Ok(());
    }
    let upper = trimmed.to_ascii_uppercase();
    if matches!(
        upper.as_str(),
        "ENTER"
            | "RETURN"
            | "TAB"
            | "ESC"
            | "ESCAPE"
            | "SPACE"
            | "SCROLLLOCK"
            | "MENU"
            | "CONTEXTMENU"
            | "INSERT"
            | "BACKSPACE"
            | "DELETE"
            | "DEL"
            | "HOME"
            | "END"
            | "PAGEUP"
            | "PAGEDOWN"
            | "ARROWUP"
            | "UP"
            | "ARROWDOWN"
            | "DOWN"
            | "ARROWLEFT"
            | "LEFT"
            | "ARROWRIGHT"
            | "RIGHT"
            | "MOUSE4"
            | "MOUSE5"
            | "F1"
            | "F2"
            | "F3"
            | "F4"
            | "F5"
            | "F6"
            | "F7"
            | "F8"
            | "F9"
            | "F10"
            | "F11"
            | "F12"
            | "F13"
            | "F14"
            | "F15"
            | "F16"
            | "F17"
            | "F18"
            | "F19"
            | "F20"
    ) {
        return Ok(());
    }
    Err(ShortcutBindingError::UnsupportedKey(trimmed.to_string()))
}

fn is_supported_shortcut_character(character: char) -> bool {
    character.is_ascii_graphic() || character == ' '
}

pub fn reject_modifier_only_action_shortcut(binding: &ShortcutBinding) -> Result<(), String> {
    if is_bare_shift(binding) || legacy_modifier_trigger(binding).is_some() {
        return Err("该快捷键需要使用组合键或非修饰主键".into());
    }
    Ok(())
}

pub fn reject_bare_shift_dictation_shortcut(binding: &ShortcutBinding) -> Result<(), String> {
    if is_bare_shift(binding) {
        return Err("Shift 单键目前只能用于翻译快捷键".into());
    }
    Ok(())
}

pub fn sync_dictation_hotkey_legacy_fields(preferences: &mut UserPreferences) {
    if let Some(trigger) = legacy_modifier_trigger(&preferences.dictation_hotkey) {
        preferences.hotkey.trigger = trigger;
        preferences.custom_combo_hotkey = None;
        return;
    }
    preferences.hotkey.trigger = HotkeyTrigger::Custom;
    preferences.custom_combo_hotkey = if preferences.dictation_hotkey.primary.trim().is_empty() {
        None
    } else {
        Some(ComboBinding {
            primary: preferences.dictation_hotkey.primary.clone(),
            modifiers: preferences.dictation_hotkey.modifiers.clone(),
        })
    };
}

pub fn validate_skip_auto_style_hotkey(
    binding: &ShortcutBinding,
    profile: &PlatformProfile,
) -> Result<(), String> {
    validate_skip_auto_style_hotkey_with_rules(binding, profile.shortcut_rules.as_ref())
}

pub fn validate_skip_auto_style_hotkey_with_rules(
    binding: &ShortcutBinding,
    rules: &dyn ShortcutPlatformRules,
) -> Result<(), String> {
    if binding.is_unassigned() {
        return Ok(());
    }
    validate_shortcut_binding_with_rules(binding, rules).map_err(|error| error.to_string())?;
    reject_side_specific_non_dictation(binding)?;
    if rules.rejects_single_modifier_skip_auto_style() && legacy_modifier_trigger(binding).is_some()
    {
        return Err("Windows 跳过自动风格快捷键暂仅支持组合键".into());
    }
    if binding.modifiers.is_empty() && legacy_modifier_trigger(binding).is_none() {
        return Err("跳过自动风格快捷键需要单个修饰键或组合键".into());
    }
    if matches!(
        legacy_modifier_trigger(binding),
        Some(HotkeyTrigger::Fn | HotkeyTrigger::MediaPlayPause)
    ) {
        return Err("跳过自动风格快捷键不支持 Fn 或媒体键".into());
    }
    Ok(())
}
