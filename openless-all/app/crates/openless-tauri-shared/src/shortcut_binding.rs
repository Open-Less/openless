//! Shared parsing/validation for user-configurable shortcut bindings.

use global_hotkey::hotkey::{Code, HotKey, Modifiers};
use openless_core::platform_profile::BuiltinShortcutPlatformRules;
use openless_core::shared_types::ShortcutBinding;

pub use openless_core::{
    binding_requires_mouse_hook, binding_requires_side_aware_hook, bindings_overlap,
    is_side_specific_modifier_tag, legacy_modifier_trigger, normalize_side_modifier_tag,
    reject_side_specific_non_dictation, ShortcutBindingError, SIDE_SPECIFIC_NON_DICTATION_MSG,
};

#[derive(Debug, Clone, Copy)]
pub struct ShortcutPlatformPolicy {
    pub allows_mouse_hook: bool,
    pub native_dictation_primary: Option<&'static str>,
    pub cmd_aliases_ctrl: bool,
}

impl ShortcutPlatformPolicy {
    pub const fn macos(native_dictation_primary: &'static str) -> Self {
        Self {
            allows_mouse_hook: false,
            native_dictation_primary: Some(native_dictation_primary),
            cmd_aliases_ctrl: false,
        }
    }

    pub const fn windows() -> Self {
        Self {
            allows_mouse_hook: true,
            native_dictation_primary: None,
            cmd_aliases_ctrl: true,
        }
    }
}

pub fn validate_binding_with(
    binding: &ShortcutBinding,
    policy: ShortcutPlatformPolicy,
) -> Result<(), ShortcutBindingError> {
    let rules = if policy.native_dictation_primary.is_some() {
        BuiltinShortcutPlatformRules::Macos
    } else {
        BuiltinShortcutPlatformRules::Windows
    };
    openless_core::validate_shortcut_binding_with_rules(binding, &rules)?;
    if binding_requires_mouse_hook(binding) {
        if policy.allows_mouse_hook {
            return Ok(());
        }
        return Err(ShortcutBindingError::UnsupportedKey(
            "Mouse4/Mouse5 global shortcuts require Windows".into(),
        ));
    }

    if policy
        .native_dictation_primary
        .is_some_and(|primary| binding.primary == primary)
    {
        return Ok(());
    }
    if legacy_modifier_trigger(binding).is_some()
        || (binding.modifiers.is_empty() && binding.primary.eq_ignore_ascii_case("shift"))
        || binding_requires_side_aware_hook(binding)
    {
        return Ok(());
    }
    parse_global_hotkey_with(binding, policy)?;
    Ok(())
}

pub fn parse_global_hotkey_with(
    binding: &ShortcutBinding,
    policy: ShortcutPlatformPolicy,
) -> Result<HotKey, ShortcutBindingError> {
    let mut mods = Modifiers::empty();
    for raw in &binding.modifiers {
        let tag = normalize_modifier_tag(raw, policy.cmd_aliases_ctrl);
        let bit = match tag.as_str() {
            "cmd" | "command" | "super" | "meta" | "win" => Modifiers::SUPER,
            "ctrl" | "control" => Modifiers::CONTROL,
            "alt" | "option" | "opt" => Modifiers::ALT,
            "shift" => Modifiers::SHIFT,
            other => return Err(ShortcutBindingError::UnsupportedModifier(other.to_string())),
        };
        mods |= bit;
    }
    let code = parse_primary(&binding.primary)?;
    let mods = if mods.is_empty() { None } else { Some(mods) };
    Ok(HotKey::new(mods, code))
}

fn normalize_modifier_tag(raw: &str, cmd_aliases_ctrl: bool) -> String {
    let tag = raw.trim().to_ascii_lowercase();
    if is_side_specific_modifier_tag(&tag) {
        return tag;
    }
    if cmd_aliases_ctrl && matches!(tag.as_str(), "cmd" | "command") {
        return "ctrl".to_string();
    }
    tag
}

pub fn parse_primary(raw: &str) -> Result<Code, ShortcutBindingError> {
    let raw = if raw == " " { "Space" } else { raw };
    let trimmed = raw.trim();
    if trimmed.is_empty() {
        return Err(ShortcutBindingError::UnsupportedKey("(空)".into()));
    }
    if trimmed.chars().count() == 1 {
        let ch = trimmed.chars().next().unwrap();
        if let Some(code) = char_to_code(ch) {
            return Ok(code);
        }
    }
    let upper = trimmed.to_ascii_uppercase();
    let named = match upper.as_str() {
        "ENTER" | "RETURN" => Code::Enter,
        "TAB" => Code::Tab,
        "ESC" | "ESCAPE" => Code::Escape,
        "SPACE" => Code::Space,
        "SCROLLLOCK" => Code::ScrollLock,
        "BACKSPACE" => Code::Backspace,
        "DELETE" | "DEL" => Code::Delete,
        "HOME" => Code::Home,
        "END" => Code::End,
        "PAGEUP" => Code::PageUp,
        "PAGEDOWN" => Code::PageDown,
        "ARROWUP" | "UP" => Code::ArrowUp,
        "ARROWDOWN" | "DOWN" => Code::ArrowDown,
        "ARROWLEFT" | "LEFT" => Code::ArrowLeft,
        "ARROWRIGHT" | "RIGHT" => Code::ArrowRight,
        "F1" => Code::F1,
        "F2" => Code::F2,
        "F3" => Code::F3,
        "F4" => Code::F4,
        "F5" => Code::F5,
        "F6" => Code::F6,
        "F7" => Code::F7,
        "F8" => Code::F8,
        "F9" => Code::F9,
        "F10" => Code::F10,
        "F11" => Code::F11,
        "F12" => Code::F12,
        "F13" => Code::F13,
        "F14" => Code::F14,
        "F15" => Code::F15,
        "F16" => Code::F16,
        "F17" => Code::F17,
        "F18" => Code::F18,
        "F19" => Code::F19,
        "F20" => Code::F20,
        _ => return Err(ShortcutBindingError::UnsupportedKey(trimmed.to_string())),
    };
    Ok(named)
}

fn char_to_code(ch: char) -> Option<Code> {
    let c = ch.to_ascii_uppercase();
    let code = match c {
        'A' => Code::KeyA,
        'B' => Code::KeyB,
        'C' => Code::KeyC,
        'D' => Code::KeyD,
        'E' => Code::KeyE,
        'F' => Code::KeyF,
        'G' => Code::KeyG,
        'H' => Code::KeyH,
        'I' => Code::KeyI,
        'J' => Code::KeyJ,
        'K' => Code::KeyK,
        'L' => Code::KeyL,
        'M' => Code::KeyM,
        'N' => Code::KeyN,
        'O' => Code::KeyO,
        'P' => Code::KeyP,
        'Q' => Code::KeyQ,
        'R' => Code::KeyR,
        'S' => Code::KeyS,
        'T' => Code::KeyT,
        'U' => Code::KeyU,
        'V' => Code::KeyV,
        'W' => Code::KeyW,
        'X' => Code::KeyX,
        'Y' => Code::KeyY,
        'Z' => Code::KeyZ,
        '0' | ')' => Code::Digit0,
        '1' | '!' => Code::Digit1,
        '2' | '@' => Code::Digit2,
        '3' | '#' => Code::Digit3,
        '4' | '$' => Code::Digit4,
        '5' | '%' => Code::Digit5,
        '6' | '^' => Code::Digit6,
        '7' | '&' => Code::Digit7,
        '8' | '*' => Code::Digit8,
        '9' | '(' => Code::Digit9,
        ';' | ':' => Code::Semicolon,
        ',' | '<' => Code::Comma,
        '.' | '>' => Code::Period,
        '/' | '?' => Code::Slash,
        '\\' | '|' => Code::Backslash,
        '[' | '{' => Code::BracketLeft,
        ']' | '}' => Code::BracketRight,
        '\'' | '"' => Code::Quote,
        '`' | '~' => Code::Backquote,
        '-' | '_' => Code::Minus,
        '=' | '+' => Code::Equal,
        ' ' => Code::Space,
        _ => return None,
    };
    Some(code)
}

#[cfg(test)]
mod tests {
    use super::*;
    use openless_core::shared_types::HotkeyTrigger;

    const MAC: ShortcutPlatformPolicy = ShortcutPlatformPolicy::macos("MacDictationKey");
    const WIN: ShortcutPlatformPolicy = ShortcutPlatformPolicy::windows();

    fn combo(primary: &str, modifiers: Vec<&str>) -> ShortcutBinding {
        ShortcutBinding {
            primary: primary.into(),
            modifiers: modifiers.into_iter().map(String::from).collect(),
        }
    }

    #[test]
    fn extended_function_keys_parse_without_modifiers() {
        for (name, code) in [
            ("F13", Code::F13),
            ("F14", Code::F14),
            ("F15", Code::F15),
            ("F16", Code::F16),
            ("F17", Code::F17),
            ("F18", Code::F18),
            ("F19", Code::F19),
            ("F20", Code::F20),
        ] {
            let binding = ShortcutBinding {
                primary: name.into(),
                modifiers: vec![],
            };
            assert!(validate_binding_with(&binding, MAC).is_ok());
            assert!(validate_binding_with(&binding, WIN).is_ok());
            let parsed = parse_global_hotkey_with(&binding, MAC).unwrap();
            assert_eq!(parsed.key, code);
            assert!(parsed.mods.is_empty());
            assert!(legacy_modifier_trigger(&binding).is_none());
        }
        assert_eq!(parse_primary(" f20 ").unwrap(), Code::F20);
        assert!(parse_primary("F21").is_err());
    }

    #[test]
    fn native_dictation_key_is_bare_and_dictation_only() {
        let native = ShortcutBinding {
            primary: "MacDictationKey".into(),
            modifiers: vec![],
        };
        assert!(validate_binding_with(&native, MAC).is_ok());
        assert!(validate_binding_with(&native, WIN).is_err());
        assert!(parse_global_hotkey_with(&native, MAC).is_err());
        assert!(reject_side_specific_non_dictation(&native).is_err());
        let modified = ShortcutBinding {
            modifiers: vec!["shift".into()],
            ..native
        };
        assert!(validate_binding_with(&modified, MAC).is_err());
    }

    #[test]
    fn parses_combo_and_single_key_per_platform_policy() {
        let combo_binding = ShortcutBinding {
            primary: "D".into(),
            modifiers: vec!["cmd".into(), "shift".into()],
        };
        let mac_parsed = parse_global_hotkey_with(&combo_binding, MAC).expect("mac combo parses");
        assert!(mac_parsed.mods.contains(Modifiers::SUPER));
        assert!(mac_parsed.mods.contains(Modifiers::SHIFT));
        assert_eq!(mac_parsed.key, Code::KeyD);

        let win_parsed = parse_global_hotkey_with(&combo_binding, WIN).expect("win combo parses");
        assert!(win_parsed.mods.contains(Modifiers::CONTROL));
        assert!(win_parsed.mods.contains(Modifiers::SHIFT));
        assert_eq!(win_parsed.key, Code::KeyD);

        let single = ShortcutBinding {
            primary: "F8".into(),
            modifiers: vec![],
        };
        let parsed = parse_global_hotkey_with(&single, MAC).expect("single key parses");
        assert!(parsed.mods.is_empty());
        assert_eq!(parsed.key, Code::F8);
    }

    #[test]
    fn mouse_hook_policy_matches_platform() {
        let binding = ShortcutBinding {
            primary: "Mouse4".into(),
            modifiers: vec![],
        };
        assert!(binding_requires_mouse_hook(&binding));
        assert!(validate_binding_with(&binding, MAC).is_err());
        assert!(validate_binding_with(&binding, WIN).is_ok());
        assert!(parse_global_hotkey_with(&binding, MAC).is_err());
        assert!(parse_global_hotkey_with(&binding, WIN).is_err());
    }

    #[test]
    fn recognizes_legacy_modifier_triggers() {
        let binding = combo("Fn", vec![]);
        assert_eq!(legacy_modifier_trigger(&binding), Some(HotkeyTrigger::Fn));
    }
}
