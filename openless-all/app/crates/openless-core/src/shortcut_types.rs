//! Pure shortcut compatibility helpers shared by host adapters.

use std::collections::BTreeSet;

use crate::platform_profile::{PlatformProfile, ShortcutPlatformRules};
use crate::shared_types::{
    ComboBinding, HotkeyTrigger, ShortcutBinding, StylePackHotkey, UserPreferences,
};

#[derive(Debug, thiserror::Error, PartialEq, Eq)]
pub enum ShortcutBindingError {
    #[error("不支持的修饰键: {0}")]
    UnsupportedModifier(String),
    #[error("不支持的主键: {0}")]
    UnsupportedKey(String),
}

const SIDE_MODIFIER_TAGS: &[&str] = &[
    "cmd-left",
    "cmd-right",
    "ctrl-left",
    "ctrl-right",
    "alt-left",
    "alt-right",
    "shift-left",
    "shift-right",
    "super-left",
    "super-right",
];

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
    SIDE_MODIFIER_TAGS.contains(&normalize_side_modifier_tag(raw).as_str())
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
    let tag = normalize_side_modifier_tag(raw);
    if is_side_specific_modifier_tag(&tag) {
        if tag.starts_with("cmd-") || tag.starts_with("super-") {
            return "Super".to_string();
        }
        if tag.starts_with("ctrl-") {
            return "Control".to_string();
        }
        if tag.starts_with("alt-") {
            return "Alt".to_string();
        }
        if tag.starts_with("shift-") {
            return "Shift".to_string();
        }
    }
    physical_class_from_generic_tag(&normalize_modifier_tag_with_rules(raw, rules))
}

fn physical_modifier_set_with_rules(
    binding: &ShortcutBinding,
    rules: &dyn ShortcutPlatformRules,
) -> BTreeSet<String> {
    binding
        .modifiers
        .iter()
        .map(|raw| physical_modifier_class_with_rules(raw, rules))
        .collect()
}

fn normalize_primary(raw: &str) -> String {
    raw.trim()
        .chars()
        .filter(|character| !matches!(character, ' ' | '-' | '_'))
        .collect::<String>()
        .to_ascii_lowercase()
}

pub fn legacy_modifier_trigger(binding: &ShortcutBinding) -> Option<HotkeyTrigger> {
    if !binding.modifiers.is_empty() {
        return None;
    }
    match normalize_primary(&binding.primary).as_str() {
        "rightoption" | "rightalt" => Some(HotkeyTrigger::RightOption),
        "leftoption" | "leftalt" => Some(HotkeyTrigger::LeftOption),
        "rightcontrol" | "rightctrl" => Some(HotkeyTrigger::RightControl),
        "leftcontrol" | "leftctrl" => Some(HotkeyTrigger::LeftControl),
        "rightcommand" | "rightcmd" | "rightsuper" | "rightmeta" => {
            Some(HotkeyTrigger::RightCommand)
        }
        "leftcommand" | "leftcmd" | "leftsuper" | "leftmeta" => Some(HotkeyTrigger::LeftCommand),
        "leftshift" | "shiftleft" => Some(HotkeyTrigger::LeftShift),
        "rightshift" | "shiftright" => Some(HotkeyTrigger::RightShift),
        "fn" | "function" => Some(HotkeyTrigger::Fn),
        "mediaplaypause" | "mediaplay" | "playpause" => Some(HotkeyTrigger::MediaPlayPause),
        _ => None,
    }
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
    let left_legacy = legacy_modifier_trigger(left);
    let right_legacy = legacy_modifier_trigger(right);
    let shift = |binding: &ShortcutBinding| binding.modifiers.is_empty() && binding.primary.eq_ignore_ascii_case("shift");
    if (shift(left) && matches!(right_legacy, Some(HotkeyTrigger::LeftShift | HotkeyTrigger::RightShift)))
        || (shift(right) && matches!(left_legacy, Some(HotkeyTrigger::LeftShift | HotkeyTrigger::RightShift))) {
        return true;
    }
    match (left_legacy, right_legacy) {
        (Some(left), Some(right)) => left == right,
        (Some(_), None) | (None, Some(_)) => false,
        (None, None) => {
            if normalize_primary(&left.primary) != normalize_primary(&right.primary) {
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
    if rules.supports_trigger(&binding.primary)
        && binding.modifiers.is_empty()
    {
        return Ok(());
    }
    if legacy_modifier_trigger(binding).is_some() {
        return Ok(());
    }
    if binding.modifiers.is_empty() && binding.primary.eq_ignore_ascii_case("shift") {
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
    for raw in &binding.modifiers {
        if binding_requires_side_aware_hook(binding) {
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
    character.is_ascii_alphanumeric()
        || matches!(
            character,
            ';' | ':'
                | ','
                | '<'
                | '.'
                | '>'
                | '/'
                | '?'
                | '\\'
                | '|'
                | '['
                | '{'
                | ']'
                | '}'
                | '\''
                | '"'
                | '`'
                | '~'
                | '-'
                | '_'
                | '='
                | '+'
                | ' '
                | '!'
                | '@'
                | '#'
                | '$'
                | '%'
                | '^'
                | '&'
                | '*'
                | '('
                | ')'
        )
}

pub fn reject_modifier_only_action_shortcut(binding: &ShortcutBinding) -> Result<(), String> {
    if binding.modifiers.is_empty()
        && (binding.primary.eq_ignore_ascii_case("shift")
            || legacy_modifier_trigger(binding).is_some())
    {
        return Err("该快捷键需要使用组合键或非修饰主键".into());
    }
    Ok(())
}

pub fn reject_bare_shift_dictation_shortcut(binding: &ShortcutBinding) -> Result<(), String> {
    if binding.modifiers.is_empty() && binding.primary.eq_ignore_ascii_case("shift") {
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

fn reject_overlap_with_rules(
    left: &ShortcutBinding,
    right: &ShortcutBinding,
    message: &'static str,
    rules: &dyn ShortcutPlatformRules,
) -> Result<(), String> {
    if bindings_overlap_with_rules(left, right, rules) {
        return Err(message.into());
    }
    Ok(())
}

pub fn reject_dictation_qa_hotkey_overlap(
    dictation: &ShortcutBinding,
    qa: &ShortcutBinding,
    profile: &PlatformProfile,
) -> Result<(), String> {
    reject_dictation_qa_hotkey_overlap_with_rules(dictation, qa, profile.shortcut_rules.as_ref())
}

pub fn reject_dictation_qa_hotkey_overlap_with_rules(
    dictation: &ShortcutBinding,
    qa: &ShortcutBinding,
    rules: &dyn ShortcutPlatformRules,
) -> Result<(), String> {
    reject_overlap_with_rules(dictation, qa, "QA 快捷键不能和听写快捷键相同", rules)
}

pub fn reject_dictation_translation_hotkey_overlap(
    dictation: &ShortcutBinding,
    translation: &ShortcutBinding,
    profile: &PlatformProfile,
) -> Result<(), String> {
    reject_dictation_translation_hotkey_overlap_with_rules(
        dictation,
        translation,
        profile.shortcut_rules.as_ref(),
    )
}

pub fn reject_dictation_translation_hotkey_overlap_with_rules(
    dictation: &ShortcutBinding,
    translation: &ShortcutBinding,
    rules: &dyn ShortcutPlatformRules,
) -> Result<(), String> {
    reject_overlap_with_rules(
        dictation,
        translation,
        "翻译快捷键不能和听写快捷键相同",
        rules,
    )
}

pub fn reject_qa_translation_hotkey_overlap(
    qa: &ShortcutBinding,
    translation: &ShortcutBinding,
    profile: &PlatformProfile,
) -> Result<(), String> {
    reject_qa_translation_hotkey_overlap_with_rules(
        qa,
        translation,
        profile.shortcut_rules.as_ref(),
    )
}

pub fn reject_qa_translation_hotkey_overlap_with_rules(
    qa: &ShortcutBinding,
    translation: &ShortcutBinding,
    rules: &dyn ShortcutPlatformRules,
) -> Result<(), String> {
    reject_overlap_with_rules(qa, translation, "翻译快捷键不能和 QA 快捷键相同", rules)
}

pub fn reject_qa_switch_style_hotkey_overlap(
    qa: &ShortcutBinding,
    switch_style: &ShortcutBinding,
    profile: &PlatformProfile,
) -> Result<(), String> {
    reject_qa_switch_style_hotkey_overlap_with_rules(
        qa,
        switch_style,
        profile.shortcut_rules.as_ref(),
    )
}

pub fn reject_qa_switch_style_hotkey_overlap_with_rules(
    qa: &ShortcutBinding,
    switch_style: &ShortcutBinding,
    rules: &dyn ShortcutPlatformRules,
) -> Result<(), String> {
    reject_overlap_with_rules(
        qa,
        switch_style,
        "切换风格快捷键不能和 QA 快捷键相同",
        rules,
    )
}

pub fn reject_qa_open_app_hotkey_overlap(
    qa: &ShortcutBinding,
    open_app: &ShortcutBinding,
    profile: &PlatformProfile,
) -> Result<(), String> {
    reject_qa_open_app_hotkey_overlap_with_rules(qa, open_app, profile.shortcut_rules.as_ref())
}

pub fn reject_qa_open_app_hotkey_overlap_with_rules(
    qa: &ShortcutBinding,
    open_app: &ShortcutBinding,
    rules: &dyn ShortcutPlatformRules,
) -> Result<(), String> {
    reject_overlap_with_rules(qa, open_app, "打开应用快捷键不能和 QA 快捷键相同", rules)
}

pub fn reject_qa_less_computer_hotkey_overlap(
    qa: &ShortcutBinding,
    less_computer: &ShortcutBinding,
    profile: &PlatformProfile,
) -> Result<(), String> {
    reject_qa_less_computer_hotkey_overlap_with_rules(
        qa,
        less_computer,
        profile.shortcut_rules.as_ref(),
    )
}

pub fn reject_qa_less_computer_hotkey_overlap_with_rules(
    qa: &ShortcutBinding,
    less_computer: &ShortcutBinding,
    rules: &dyn ShortcutPlatformRules,
) -> Result<(), String> {
    reject_overlap_with_rules(
        qa,
        less_computer,
        "Less Computer 快捷键不能和 QA 快捷键相同",
        rules,
    )
}

pub fn reject_non_dictation_side_specific_shortcuts(
    preferences: &UserPreferences,
    profile: &PlatformProfile,
) -> Result<(), String> {
    reject_non_dictation_side_specific_shortcuts_with_rules(
        preferences,
        profile.shortcut_rules.as_ref(),
    )
}

fn less_computer_binding_with_rules<'a>(
    binding: &'a Option<ShortcutBinding>,
    rules: &dyn ShortcutPlatformRules,
) -> Option<&'a ShortcutBinding> {
    if rules.supports_less_computer_hotkeys() {
        binding.as_ref()
    } else {
        None
    }
}

pub fn reject_non_dictation_side_specific_shortcuts_with_rules(
    preferences: &UserPreferences,
    rules: &dyn ShortcutPlatformRules,
) -> Result<(), String> {
    reject_side_specific_non_dictation(&preferences.translation_hotkey)?;
    for binding in [
        preferences.qa_hotkey.as_ref(),
        preferences.switch_style_hotkey.as_ref(),
        preferences.open_app_hotkey.as_ref(),
        less_computer_binding_with_rules(&preferences.coding_agent_voice_hotkey, rules),
        preferences.quick_note_hotkey.as_ref(),
    ]
    .into_iter()
    .flatten()
    {
        reject_side_specific_non_dictation(binding)?;
    }
    if let Some(binding) = preferences.selection_polish_hotkey.as_ref() {
        validate_shortcut_binding_with_rules(binding, rules).map_err(|error| error.to_string())?;
        reject_side_specific_non_dictation(binding)?;
        reject_bare_shift_dictation_shortcut(binding)?;
    }
    Ok(())
}

pub fn reject_selection_polish_hotkey_collisions(
    selection_polish: &ShortcutBinding,
    preferences: &UserPreferences,
    profile: &PlatformProfile,
) -> Result<(), String> {
    reject_selection_polish_hotkey_collisions_with_rules(
        selection_polish,
        preferences,
        profile.shortcut_rules.as_ref(),
    )
}

pub fn reject_selection_polish_hotkey_collisions_with_rules(
    selection_polish: &ShortcutBinding,
    preferences: &UserPreferences,
    rules: &dyn ShortcutPlatformRules,
) -> Result<(), String> {
    reject_overlap_with_rules(
        selection_polish,
        &preferences.dictation_hotkey,
        "选区润色快捷键不能和听写快捷键相同",
        rules,
    )?;
    reject_overlap_with_rules(
        selection_polish,
        &preferences.translation_hotkey,
        "选区润色快捷键不能和翻译快捷键相同",
        rules,
    )?;
    if let Some(binding) = preferences.qa_hotkey.as_ref() {
        reject_overlap_with_rules(
            selection_polish,
            binding,
            "选区润色快捷键不能和 QA 快捷键相同",
            rules,
        )?;
    }
    if let Some(binding) = preferences.switch_style_hotkey.as_ref() {
        reject_overlap_with_rules(
            selection_polish,
            binding,
            "选区润色快捷键不能和切换风格快捷键相同",
            rules,
        )?;
    }
    if let Some(binding) = preferences.open_app_hotkey.as_ref() {
        reject_overlap_with_rules(
            selection_polish,
            binding,
            "选区润色快捷键不能和打开应用快捷键相同",
            rules,
        )?;
    }
    if let Some(binding) = less_computer_binding_with_rules(&preferences.coding_agent_voice_hotkey, rules) {
        reject_overlap_with_rules(
            selection_polish,
            binding,
            "选区润色快捷键不能和 Less Computer 快捷键相同",
            rules,
        )?;
    }
    if let Some(binding) = preferences.quick_note_hotkey.as_ref() {
        reject_overlap_with_rules(
            selection_polish,
            binding,
            "选区润色快捷键不能和速记快捷键相同",
            rules,
        )?;
    }
    Ok(())
}

fn reject_style_pack_hotkey_overlap_with_others_with_rules(
    binding: &ShortcutBinding,
    preferences: &UserPreferences,
    rules: &dyn ShortcutPlatformRules,
) -> Result<(), String> {
    reject_overlap_with_rules(
        binding,
        &preferences.skip_auto_style_hotkey,
        "风格快捷键不能和跳过自动风格快捷键相同",
        rules,
    )?;
    reject_overlap_with_rules(
        binding,
        &preferences.dictation_hotkey,
        "风格快捷键不能和听写快捷键相同",
        rules,
    )?;
    reject_overlap_with_rules(
        binding,
        &preferences.translation_hotkey,
        "风格快捷键不能和翻译快捷键相同",
        rules,
    )?;
    let optional_bindings = [
        (
            preferences.qa_hotkey.as_ref(),
            "风格快捷键不能和 QA 快捷键相同",
        ),
        (
            preferences.switch_style_hotkey.as_ref(),
            "风格快捷键不能和切换风格快捷键相同",
        ),
        (
            preferences.open_app_hotkey.as_ref(),
            "风格快捷键不能和打开应用快捷键相同",
        ),
        (
            less_computer_binding_with_rules(&preferences.coding_agent_voice_hotkey, rules),
            "风格快捷键不能和 Less Computer 快捷键相同",
        ),
        (
            preferences.selection_polish_hotkey.as_ref(),
            "风格快捷键不能和选区润色快捷键相同",
        ),
        (
            preferences.quick_note_hotkey.as_ref(),
            "风格快捷键不能和速记快捷键相同",
        ),
    ];
    for (other, message) in optional_bindings {
        if let Some(other) = other {
            reject_overlap_with_rules(binding, other, message, rules)?;
        }
    }
    Ok(())
}

pub fn reject_style_pack_hotkey_conflicts(
    hotkeys: &[StylePackHotkey],
    preferences: &UserPreferences,
    profile: &PlatformProfile,
) -> Result<(), String> {
    reject_style_pack_hotkey_conflicts_with_rules(
        hotkeys,
        preferences,
        profile.shortcut_rules.as_ref(),
    )
}

pub fn reject_style_pack_hotkey_conflicts_with_rules(
    hotkeys: &[StylePackHotkey],
    preferences: &UserPreferences,
    rules: &dyn ShortcutPlatformRules,
) -> Result<(), String> {
    for (index, entry) in hotkeys.iter().enumerate() {
        if entry.pack_id.trim().is_empty() {
            return Err("风格快捷键必须选择一个风格包".into());
        }
        validate_shortcut_binding_with_rules(&entry.binding, rules)
            .map_err(|error| error.to_string())?;
        reject_side_specific_non_dictation(&entry.binding)?;
        reject_modifier_only_action_shortcut(&entry.binding)?;
        for other in &hotkeys[..index] {
            if other.pack_id == entry.pack_id {
                return Err("同一个风格包只能绑定一个快捷键".into());
            }
            reject_overlap_with_rules(
                &other.binding,
                &entry.binding,
                "两个风格快捷键不能使用相同按键",
                rules,
            )?;
        }
        reject_style_pack_hotkey_overlap_with_others_with_rules(
            &entry.binding,
            preferences,
            rules,
        )?;
    }
    Ok(())
}

/// Resolves shortcut conflicts in place by priority order (dictation first, style-pack shortcuts last).
pub fn reconcile_hotkey_collisions(
    preferences: &mut UserPreferences,
    previous: &UserPreferences,
    profile: &PlatformProfile,
) -> usize {
    reconcile_hotkey_collisions_with_rules(preferences, previous, profile.shortcut_rules.as_ref())
}

pub fn reconcile_hotkey_collisions_with_rules(
    preferences: &mut UserPreferences,
    previous: &UserPreferences,
    rules: &dyn ShortcutPlatformRules,
) -> usize {
    #[derive(Clone, Copy, PartialEq, Eq)]
    enum NonCoreHotkey {
        Translation,
        SkipAutoStyle,
        Qa,
        SwitchStyle,
        OpenApp,
        QuickNote,
        SelectionPolish,
        LessComputer,
    }

    impl NonCoreHotkey {
        fn get(self, preferences: &UserPreferences) -> Option<ShortcutBinding> {
            match self {
                Self::Translation => Some(preferences.translation_hotkey.clone()),
                Self::SkipAutoStyle => Some(preferences.skip_auto_style_hotkey.clone()),
                Self::Qa => preferences.qa_hotkey.clone(),
                Self::SwitchStyle => preferences.switch_style_hotkey.clone(),
                Self::OpenApp => preferences.open_app_hotkey.clone(),
                Self::QuickNote => preferences.quick_note_hotkey.clone(),
                Self::SelectionPolish => preferences.selection_polish_hotkey.clone(),
                Self::LessComputer => preferences.coding_agent_voice_hotkey.clone(),
            }
        }

        fn set(self, preferences: &mut UserPreferences, value: Option<ShortcutBinding>) {
            match self {
                Self::Translation => {
                    if let Some(value) = value {
                        preferences.translation_hotkey = value;
                    }
                }
                Self::SkipAutoStyle => preferences.skip_auto_style_hotkey =
                    value.unwrap_or_else(ShortcutBinding::unassigned),
                Self::Qa => preferences.qa_hotkey = value,
                Self::SwitchStyle => preferences.switch_style_hotkey = value,
                Self::OpenApp => preferences.open_app_hotkey = value,
                Self::QuickNote => preferences.quick_note_hotkey = value,
                Self::SelectionPolish => preferences.selection_polish_hotkey = value,
                Self::LessComputer => preferences.coding_agent_voice_hotkey = value,
            }
        }

        fn binding_is_valid_with_rules(
            self,
            binding: &ShortcutBinding,
            rules: &dyn ShortcutPlatformRules,
        ) -> bool {
            if reject_side_specific_non_dictation(binding).is_err() {
                return false;
            }
            match self {
                Self::SkipAutoStyle => {
                    validate_skip_auto_style_hotkey_with_rules(binding, rules).is_ok()
                }
                Self::SelectionPolish => {
                    validate_shortcut_binding_with_rules(binding, rules).is_ok()
                        && reject_bare_shift_dictation_shortcut(binding).is_ok()
                }
                _ => true,
            }
        }
    }

    const ORDER: [NonCoreHotkey; 8] = [
        NonCoreHotkey::Translation,
        NonCoreHotkey::Qa,
        NonCoreHotkey::SwitchStyle,
        NonCoreHotkey::OpenApp,
        NonCoreHotkey::QuickNote,
        NonCoreHotkey::SelectionPolish,
        NonCoreHotkey::LessComputer,
        NonCoreHotkey::SkipAutoStyle,
    ];
    let mut higher = vec![preferences.dictation_hotkey.clone()];
    let mut adjusted = 0;
    for key in ORDER {
        if key == NonCoreHotkey::LessComputer && !rules.supports_less_computer_hotkeys() {
            continue;
        }
        let Some(current) = key.get(preferences) else {
            continue;
        };
        let reserved = if key == NonCoreHotkey::SkipAutoStyle {
            vec![
                less_computer_binding_with_rules(&preferences.coding_agent_panel_hotkey, rules),
                less_computer_binding_with_rules(&preferences.coding_agent_quick_hotkey, rules),
            ]
        } else {
            Vec::new()
        };
        let conflicts = |candidate: &ShortcutBinding| {
            higher
                .iter()
                .chain(reserved.iter().filter_map(|binding| *binding))
                .any(|held| bindings_overlap_with_rules(held, candidate, rules))
        };
        let collides = conflicts(&current);
        if !collides && key.binding_is_valid_with_rules(&current, rules) {
            higher.push(current);
            continue;
        }
        let fallback = key.get(previous).filter(|candidate| {
            !conflicts(candidate) && key.binding_is_valid_with_rules(candidate, rules)
        });
        let resolved = if key == NonCoreHotkey::Translation && fallback.is_none() {
            Some(crate::shared_types::default_translation_hotkey())
        } else {
            fallback
        };
        key.set(preferences, resolved.clone());
        adjusted += 1;
        if let Some(value) = resolved {
            higher.push(value);
        }
    }

    let mut kept = Vec::<StylePackHotkey>::new();
    for entry in &preferences.style_pack_hotkeys {
        let candidate_is_valid = |candidate: &StylePackHotkey| {
            !candidate.pack_id.trim().is_empty()
                && validate_shortcut_binding_with_rules(&candidate.binding, rules).is_ok()
                && reject_side_specific_non_dictation(&candidate.binding).is_ok()
                && reject_modifier_only_action_shortcut(&candidate.binding).is_ok()
                && !kept.iter().any(|held| {
                    held.pack_id == candidate.pack_id
                        || bindings_overlap_with_rules(&held.binding, &candidate.binding, rules)
                })
                && !higher
                    .iter()
                    .any(|held| bindings_overlap_with_rules(held, &candidate.binding, rules))
        };
        if candidate_is_valid(entry) {
            kept.push(entry.clone());
            continue;
        }
        adjusted += 1;
        if let Some(fallback) = previous
            .style_pack_hotkeys
            .iter()
            .find(|old| old.pack_id == entry.pack_id)
            .filter(|old| candidate_is_valid(old))
        {
            kept.push(fallback.clone());
        }
    }
    if kept != preferences.style_pack_hotkeys {
        preferences.style_pack_hotkeys = kept;
    }
    adjusted
}

pub fn reject_hotkey_collisions(
    preferences: &UserPreferences,
    profile: &PlatformProfile,
) -> Result<(), String> {
    reject_hotkey_collisions_with_rules(preferences, profile.shortcut_rules.as_ref())
}

pub fn reject_hotkey_collisions_with_rules(
    preferences: &UserPreferences,
    rules: &dyn ShortcutPlatformRules,
) -> Result<(), String> {
    validate_skip_auto_style_hotkey_with_rules(&preferences.skip_auto_style_hotkey, rules)?;
    let skip = &preferences.skip_auto_style_hotkey;
    for other in [
        Some(&preferences.dictation_hotkey),
        Some(&preferences.translation_hotkey),
        preferences.qa_hotkey.as_ref(),
        preferences.switch_style_hotkey.as_ref(),
        preferences.open_app_hotkey.as_ref(),
        less_computer_binding_with_rules(&preferences.coding_agent_voice_hotkey, rules),
        less_computer_binding_with_rules(&preferences.coding_agent_panel_hotkey, rules),
        less_computer_binding_with_rules(&preferences.coding_agent_quick_hotkey, rules),
        preferences.quick_note_hotkey.as_ref(),
        preferences.selection_polish_hotkey.as_ref(),
    ].into_iter().flatten() {
        reject_overlap_with_rules(skip, other, "跳过自动风格快捷键不能和其他快捷键相同", rules)?;
    }
    reject_non_dictation_side_specific_shortcuts_with_rules(preferences, rules)?;
    let switch_style = preferences.switch_style_hotkey.as_ref();
    let open_app = preferences.open_app_hotkey.as_ref();
    let less_computer = less_computer_binding_with_rules(&preferences.coding_agent_voice_hotkey, rules);
    let quick_note = preferences.quick_note_hotkey.as_ref();
    if let Some(binding) = quick_note {
        reject_overlap_with_rules(
            &preferences.dictation_hotkey,
            binding,
            "速记快捷键不能和听写快捷键相同",
            rules,
        )?;
        reject_overlap_with_rules(
            &preferences.translation_hotkey,
            binding,
            "速记快捷键不能和翻译快捷键相同",
            rules,
        )?;
        if let Some(other) = preferences.qa_hotkey.as_ref() {
            reject_overlap_with_rules(other, binding, "速记快捷键不能和 QA 快捷键相同", rules)?;
        }
        if let Some(other) = switch_style {
            reject_overlap_with_rules(other, binding, "速记快捷键不能和切换风格快捷键相同", rules)?;
        }
        if let Some(other) = open_app {
            reject_overlap_with_rules(other, binding, "速记快捷键不能和打开应用快捷键相同", rules)?;
        }
        if let Some(other) = less_computer {
            reject_overlap_with_rules(
                other,
                binding,
                "速记快捷键不能和 Less Computer 快捷键相同",
                rules,
            )?;
        }
        if let Some(other) = preferences.selection_polish_hotkey.as_ref() {
            reject_overlap_with_rules(other, binding, "速记快捷键不能和选区润色快捷键相同", rules)?;
        }
    }
    if let Some(qa) = preferences.qa_hotkey.as_ref() {
        reject_dictation_qa_hotkey_overlap_with_rules(&preferences.dictation_hotkey, qa, rules)?;
        reject_qa_translation_hotkey_overlap_with_rules(
            qa,
            &preferences.translation_hotkey,
            rules,
        )?;
        if let Some(binding) = less_computer {
            reject_qa_less_computer_hotkey_overlap_with_rules(qa, binding, rules)?;
        }
        if let Some(binding) = switch_style {
            reject_qa_switch_style_hotkey_overlap_with_rules(qa, binding, rules)?;
        }
        if let Some(binding) = open_app {
            reject_qa_open_app_hotkey_overlap_with_rules(qa, binding, rules)?;
        }
    }
    reject_dictation_translation_hotkey_overlap_with_rules(
        &preferences.dictation_hotkey,
        &preferences.translation_hotkey,
        rules,
    )?;
    if let Some(binding) = less_computer {
        reject_overlap_with_rules(
            &preferences.dictation_hotkey,
            binding,
            "Less Computer 快捷键不能和听写快捷键相同",
            rules,
        )?;
        reject_overlap_with_rules(
            &preferences.translation_hotkey,
            binding,
            "Less Computer 快捷键不能和翻译快捷键相同",
            rules,
        )?;
    }
    if let Some(binding) = switch_style {
        reject_overlap_with_rules(
            &preferences.dictation_hotkey,
            binding,
            "切换风格快捷键不能和听写快捷键相同",
            rules,
        )?;
        reject_overlap_with_rules(
            &preferences.translation_hotkey,
            binding,
            "切换风格快捷键不能和翻译快捷键相同",
            rules,
        )?;
        if let Some(less_computer) = less_computer {
            reject_overlap_with_rules(
                less_computer,
                binding,
                "Less Computer 快捷键不能和切换风格快捷键相同",
                rules,
            )?;
        }
    }
    if let Some(binding) = open_app {
        reject_overlap_with_rules(
            &preferences.dictation_hotkey,
            binding,
            "打开应用快捷键不能和听写快捷键相同",
            rules,
        )?;
        reject_overlap_with_rules(
            &preferences.translation_hotkey,
            binding,
            "打开应用快捷键不能和翻译快捷键相同",
            rules,
        )?;
        if let Some(less_computer) = less_computer {
            reject_overlap_with_rules(
                less_computer,
                binding,
                "Less Computer 快捷键不能和打开应用快捷键相同",
                rules,
            )?;
        }
    }
    if let (Some(switch_style), Some(open_app)) = (switch_style, open_app) {
        reject_overlap_with_rules(
            switch_style,
            open_app,
            "打开应用快捷键不能和切换风格快捷键相同",
            rules,
        )?;
    }
    if let Some(binding) = preferences.selection_polish_hotkey.as_ref() {
        reject_selection_polish_hotkey_collisions_with_rules(binding, preferences, rules)?;
    }
    reject_style_pack_hotkey_conflicts_with_rules(
        &preferences.style_pack_hotkeys,
        preferences,
        rules,
    )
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
    if matches!(legacy_modifier_trigger(binding), Some(HotkeyTrigger::Fn | HotkeyTrigger::MediaPlayPause)) {
        return Err("跳过自动风格快捷键不支持 Fn 或媒体键".into());
    }
    Ok(())
}

#[cfg(test)]
mod tests {
    use crate::host_profiles::HostProfileFactories as _;
    use super::*;

    #[test]
    fn legacy_bindings_conflicts_and_labels_use_the_selected_platform() {
        use crate::shared_types::{HotkeyBinding, QaHotkeyBinding};
        for (profile, windows, macos, label) in [
            (PlatformProfile::macos(false), false, true, "Cmd+Option+S"),
            (PlatformProfile::windows(), true, false, "Ctrl+Alt+S"),
            (PlatformProfile::linux(), false, false, "Super+Alt+S"),
        ] {
            let rules = profile.shortcut_rules.as_ref();
            let cmd = combo("S", &["cmd", "shift"]);
            let ctrl = combo("S", &["ctrl", "shift"]);
            assert_eq!(bindings_overlap_with_rules(&cmd, &ctrl, rules), windows);
            assert_eq!(
                reject_dictation_qa_hotkey_overlap_with_rules(&cmd, &ctrl, rules).is_err(),
                windows
            );
            assert_eq!(
                validate_shortcut_binding_with_rules(&combo("MacDictationKey", &[]), rules).is_ok(),
                macos
            );
            let physical = binding_from_legacy_trigger(HotkeyTrigger::LeftOption);
            assert_eq!(
                legacy_modifier_trigger(&physical),
                Some(HotkeyTrigger::LeftOption)
            );
            assert_eq!(
                validate_skip_auto_style_hotkey_with_rules(&physical, rules).is_err(),
                windows
            );
            let legacy: HotkeyBinding =
                serde_json::from_str(r#"{"trigger":"fn","mode":"toggle"}"#).unwrap();
            assert_eq!(
                legacy.effective_codes_with_rules(rules),
                [if windows { "ControlRight" } else { "Fn" }]
            );
            assert_eq!(
                binding_from_legacy_trigger(legacy.trigger),
                combo("Fn", &[])
            );
            let shortcut = combo("s", &["alt", "cmd"]);
            let qa = QaHotkeyBinding {
                primary: shortcut.primary.clone(),
                modifiers: shortcut.modifiers.clone(),
            };
            let combo = ComboBinding {
                primary: shortcut.primary.clone(),
                modifiers: shortcut.modifiers.clone(),
            };
            assert_eq!(shortcut.display_label_with_rules(rules), label);
            assert_eq!(qa.display_label_with_rules(rules), label);
            assert_eq!(combo.display_label_with_rules(rules), label);
            assert_eq!(
                ShortcutBinding::default_qa_with_rules(rules).modifiers,
                [if macos { "cmd" } else { "ctrl" }, "shift"]
            );
        }
    }

    fn combo(primary: &str, modifiers: &[&str]) -> ShortcutBinding {
        ShortcutBinding {
            primary: primary.to_string(),
            modifiers: modifiers.iter().map(|value| (*value).to_string()).collect(),
        }
    }

    #[test]
    fn retired_less_computer_does_not_reserve_keys_or_discard_saved_bindings() {
        let left_control = binding_from_legacy_trigger(HotkeyTrigger::LeftControl);
        let fresh = UserPreferences {
            dictation_hotkey: left_control.clone(),
            ..UserPreferences::default()
        };
        assert_eq!(fresh.coding_agent_voice_hotkey, None);
        assert_eq!(fresh.coding_agent_panel_hotkey, None);
        for profile in [
            PlatformProfile::linux(),
            PlatformProfile::windows(),
            PlatformProfile::macos(false),
        ] {
            let rules = profile.shortcut_rules.as_ref();
            assert!(!rules.supports_less_computer_hotkeys());
            assert_eq!(
                reject_hotkey_collisions_with_rules(&fresh, rules).is_ok(),
                !rules.rejects_single_modifier_skip_auto_style()
            );
            let mut prefs = UserPreferences {
                dictation_hotkey: left_control.clone(),
                coding_agent_enabled: true,
                testing_features_enabled: true,
                coding_agent_voice_hotkey: Some(left_control.clone()),
                ..UserPreferences::default()
            };
            assert_eq!(
                reject_hotkey_collisions_with_rules(&prefs, rules).is_ok(),
                !rules.rejects_single_modifier_skip_auto_style()
            );
            let previous = prefs.clone();
            assert_eq!(
                reconcile_hotkey_collisions_with_rules(&mut prefs, &previous, rules),
                rules.rejects_single_modifier_skip_auto_style() as usize
            );
            assert_eq!(prefs.coding_agent_voice_hotkey, Some(left_control.clone()));

            prefs.dictation_hotkey = combo("F8", &[]);
            prefs.open_app_hotkey = Some(prefs.dictation_hotkey.clone());
            assert!(reject_hotkey_collisions_with_rules(&prefs, rules).is_err());
        }
    }

    #[test]
    fn validates_shared_shortcut_grammar_without_a_native_hotkey_crate() {
        assert!(validate_shortcut_binding(
            &combo("D", &["cmd", "shift"]),
            &crate::PlatformProfile::portable()
        )
        .is_ok());
        assert!(validate_shortcut_binding(
            &combo("?", &["shift"]),
            &crate::PlatformProfile::portable()
        )
        .is_ok());
        for number in 1..=20 {
            assert!(validate_shortcut_binding(
                &combo(&format!("F{number}"), &[]),
                &crate::PlatformProfile::portable()
            )
            .is_ok());
        }
        assert!(validate_shortcut_binding(
            &combo(" f20 ", &[]),
            &crate::PlatformProfile::portable()
        )
        .is_ok());
        assert!(
            validate_shortcut_binding(&combo("F21", &[]), &crate::PlatformProfile::portable())
                .is_err()
        );
        assert_eq!(
            validate_shortcut_binding(&combo("D", &["hyper"]), &crate::PlatformProfile::portable()),
            Err(ShortcutBindingError::UnsupportedModifier("hyper".into()))
        );
        assert_eq!(
            validate_shortcut_binding(&combo("VolumeUp", &[]), &crate::PlatformProfile::portable()),
            Err(ShortcutBindingError::UnsupportedKey("VolumeUp".into()))
        );
    }

    #[test]
    fn mouse_bindings_are_dictation_only_and_reject_side_modifiers() {
        for primary in ["Mouse4", "Mouse5"] {
            let binding = combo(primary, &["ctrl"]);
            assert!(
                validate_shortcut_binding(&binding, &crate::PlatformProfile::portable()).is_ok()
            );
            assert_eq!(
                reject_side_specific_non_dictation(&binding).unwrap_err(),
                MOUSE_NON_DICTATION_MSG
            );
            assert!(validate_shortcut_binding(
                &combo(primary, &["ctrl-left"]),
                &crate::PlatformProfile::portable()
            )
            .is_err());
            let preferences = UserPreferences {
                qa_hotkey: Some(binding),
                ..UserPreferences::default()
            };
            assert!(
                reject_hotkey_collisions(&preferences, &crate::PlatformProfile::portable())
                    .is_err()
            );
        }
    }

    #[test]
    fn side_specific_rules_are_shared_by_all_hosts() {
        let side_specific = combo("D", &["cmd-left", "shift-right"]);
        assert!(
            validate_shortcut_binding(&side_specific, &crate::PlatformProfile::portable()).is_ok()
        );
        assert!(binding_requires_side_aware_hook(&side_specific));
        assert_eq!(
            reject_side_specific_non_dictation(&side_specific).unwrap_err(),
            SIDE_SPECIFIC_NON_DICTATION_MSG
        );
        assert!(validate_shortcut_binding(
            &combo("D", &["cmd-left", "shift"]),
            &crate::PlatformProfile::portable()
        )
        .is_err());
    }

    #[test]
    fn modifier_chords_require_multiple_unique_side_specific_modifiers() {
        let chord = combo("ModifierChord", &["ctrl-left", "super-left"]);
        assert!(validate_shortcut_binding(&chord, &crate::PlatformProfile::portable()).is_ok());
        assert!(binding_requires_side_aware_hook(&chord));
        assert!(is_modifier_chord_binding(&chord));

        assert!(validate_shortcut_binding(
            &combo("ModifierChord", &["ctrl-left"]),
            &crate::PlatformProfile::portable()
        )
        .is_err());
        assert!(validate_shortcut_binding(
            &combo("ModifierChord", &["ctrl", "super-left"]),
            &crate::PlatformProfile::portable()
        )
        .is_err());
        assert!(validate_shortcut_binding(
            &combo("ModifierChord", &["cmd-left", "super-left"]),
            &crate::PlatformProfile::portable()
        )
        .is_err());
    }

    #[test]
    fn overlap_and_legacy_conversion_have_one_shared_implementation() {
        assert!(bindings_overlap(
            &combo("D", &["ctrl-left"]),
            &combo("D", &["ctrl"]),
            &crate::PlatformProfile::portable(),
        ));
        assert!(!bindings_overlap(
            &combo("D", &["ctrl-left"]),
            &combo("D", &["ctrl", "shift"]),
            &crate::PlatformProfile::portable(),
        ));
        let binding = binding_from_legacy_trigger(HotkeyTrigger::RightControl);
        assert_eq!(
            legacy_modifier_trigger(&binding),
            Some(HotkeyTrigger::RightControl)
        );
    }

    #[test]
    fn settings_reconciliation_disables_a_legacy_selection_collision() {
        let previous = UserPreferences {
            dictation_hotkey: ShortcutBinding {
                primary: "RightAlt".into(),
                modifiers: vec![],
            },
            selection_polish_hotkey: Some(ShortcutBinding {
                primary: "RightAlt".into(),
                modifiers: vec![],
            }),
            ..UserPreferences::default()
        };
        let mut next = previous.clone();

        let adjusted =
            reconcile_hotkey_collisions(&mut next, &previous, &crate::PlatformProfile::portable());

        assert_eq!(adjusted, 1);
        assert!(next.selection_polish_hotkey.is_none());
        assert!(reject_hotkey_collisions(&next, &crate::PlatformProfile::portable()).is_ok());
    }

    #[test]
    fn settings_reconciliation_restores_non_core_conflicts_and_invalid_bindings() {
        let previous = UserPreferences {
            qa_hotkey: Some(combo("E", &["ctrl", "shift"])),
            ..UserPreferences::default()
        };
        let mut next = previous.clone();
        next.qa_hotkey = Some(combo("Shift", &[]));
        next.translation_hotkey = combo("D", &["cmd-left"]);

        let adjusted =
            reconcile_hotkey_collisions(&mut next, &previous, &crate::PlatformProfile::portable());

        assert_eq!(adjusted, 2);
        assert_eq!(next.qa_hotkey, previous.qa_hotkey);
        assert_eq!(next.translation_hotkey, previous.translation_hotkey);
        assert!(reject_hotkey_collisions(&next, &crate::PlatformProfile::portable()).is_ok());
    }

    #[test]
    fn settings_reconciliation_includes_quick_note_conflicts() {
        let previous = UserPreferences {
            quick_note_hotkey: Some(combo("N", &["ctrl", "shift"])),
            ..UserPreferences::default()
        };
        let mut next = previous.clone();
        next.quick_note_hotkey = Some(next.dictation_hotkey.clone());

        let adjusted =
            reconcile_hotkey_collisions(&mut next, &previous, &crate::PlatformProfile::portable());

        assert_eq!(adjusted, 1);
        assert_eq!(next.quick_note_hotkey, previous.quick_note_hotkey);
        assert!(reject_hotkey_collisions(&next, &crate::PlatformProfile::portable()).is_ok());
    }

    #[test]
    fn settings_reconciliation_treats_style_pack_shortcuts_as_lowest_priority() {
        let previous = UserPreferences::default();
        let mut next = previous.clone();
        next.style_pack_hotkeys = vec![
            StylePackHotkey {
                pack_id: "custom.one".into(),
                binding: next.dictation_hotkey.clone(),
            },
            StylePackHotkey {
                pack_id: "custom.two".into(),
                binding: combo("K", &["ctrl", "shift"]),
            },
            StylePackHotkey {
                pack_id: "custom.three".into(),
                binding: combo("K", &["ctrl", "shift"]),
            },
        ];

        let adjusted =
            reconcile_hotkey_collisions(&mut next, &previous, &crate::PlatformProfile::portable());

        assert_eq!(adjusted, 2);
        assert_eq!(next.style_pack_hotkeys.len(), 1);
        assert_eq!(next.style_pack_hotkeys[0].pack_id, "custom.two");
        assert!(reject_hotkey_collisions(&next, &crate::PlatformProfile::portable()).is_ok());
    }
}
