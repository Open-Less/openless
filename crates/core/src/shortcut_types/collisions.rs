//! Single source of truth for shortcut collision validation and reconciliation.

use crate::platform_profile::{PlatformProfile, ShortcutPlatformRules};
use crate::shared_types::{
    default_translation_hotkey, ShortcutBinding, StylePackHotkey, UserPreferences,
};

use super::{
    bindings_overlap_with_rules, reject_bare_shift_dictation_shortcut,
    reject_modifier_only_action_shortcut, reject_side_specific_non_dictation,
    validate_shortcut_binding_with_rules, validate_skip_auto_style_hotkey_with_rules,
};

/// Fixed shortcut slots in descending priority order.
/// Style-pack shortcuts are evaluated after all fixed slots, in slice order.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(super) enum Slot {
    Dictation,
    Translation,
    Qa,
    SwitchStyle,
    OpenApp,
    QuickNote,
    SelectionPolish,
    LessComputerVoice,
    LessComputerPanel,
    LessComputerQuick,
    SkipAutoStyle,
}

impl Slot {
    const ALL: [Self; 11] = [
        Self::Dictation,
        Self::Translation,
        Self::Qa,
        Self::SwitchStyle,
        Self::OpenApp,
        Self::QuickNote,
        Self::SelectionPolish,
        Self::LessComputerVoice,
        Self::LessComputerPanel,
        Self::LessComputerQuick,
        Self::SkipAutoStyle,
    ];

    fn is_less_computer(self) -> bool {
        matches!(
            self,
            Self::LessComputerVoice | Self::LessComputerPanel | Self::LessComputerQuick
        )
    }

    fn is_enabled(self, profile: &PlatformProfile) -> bool {
        match self {
            Self::Qa => profile.hotkeys.supports_qa_hotkey,
            slot if slot.is_less_computer() => profile.hotkeys.supports_less_computer_hotkeys,
            _ => true,
        }
    }

    pub(super) fn binding(self, preferences: &UserPreferences) -> Option<&ShortcutBinding> {
        match self {
            Self::Dictation => Some(&preferences.dictation_hotkey),
            Self::Translation => Some(&preferences.translation_hotkey),
            Self::Qa => preferences.qa_hotkey.as_ref(),
            Self::SwitchStyle => preferences.switch_style_hotkey.as_ref(),
            Self::OpenApp => preferences.open_app_hotkey.as_ref(),
            Self::QuickNote => preferences.quick_note_hotkey.as_ref(),
            Self::SelectionPolish => preferences.selection_polish_hotkey.as_ref(),
            Self::LessComputerVoice => preferences.coding_agent_voice_hotkey.as_ref(),
            Self::LessComputerPanel => preferences.coding_agent_panel_hotkey.as_ref(),
            Self::LessComputerQuick => preferences.coding_agent_quick_hotkey.as_ref(),
            Self::SkipAutoStyle => Some(&preferences.skip_auto_style_hotkey),
        }
    }

    fn set(self, preferences: &mut UserPreferences, value: Option<ShortcutBinding>) {
        match self {
            Self::Dictation => unreachable!("dictation is the highest-priority anchor"),
            Self::Translation => {
                preferences.translation_hotkey = value.unwrap_or_else(ShortcutBinding::unassigned);
            }
            Self::SkipAutoStyle => {
                preferences.skip_auto_style_hotkey =
                    value.unwrap_or_else(ShortcutBinding::unassigned);
            }
            Self::Qa => preferences.qa_hotkey = value,
            Self::SwitchStyle => preferences.switch_style_hotkey = value,
            Self::OpenApp => preferences.open_app_hotkey = value,
            Self::QuickNote => preferences.quick_note_hotkey = value,
            Self::SelectionPolish => preferences.selection_polish_hotkey = value,
            Self::LessComputerVoice => preferences.coding_agent_voice_hotkey = value,
            Self::LessComputerPanel => preferences.coding_agent_panel_hotkey = value,
            Self::LessComputerQuick => preferences.coding_agent_quick_hotkey = value,
        }
    }

    fn fallback_default(self) -> Option<ShortcutBinding> {
        match self {
            Self::Translation => Some(default_translation_hotkey()),
            _ => None,
        }
    }

    fn validate_admission(
        self,
        binding: &ShortcutBinding,
        rules: &dyn ShortcutPlatformRules,
    ) -> Result<(), String> {
        match self {
            Self::Dictation => Ok(()),
            Self::SkipAutoStyle => validate_skip_auto_style_hotkey_with_rules(binding, rules),
            Self::SelectionPolish => {
                validate_shortcut_binding_with_rules(binding, rules)
                    .map_err(|error| error.to_string())?;
                reject_side_specific_non_dictation(binding)?;
                reject_bare_shift_dictation_shortcut(binding)
            }
            Self::Translation
            | Self::Qa
            | Self::SwitchStyle
            | Self::OpenApp
            | Self::QuickNote
            | Self::LessComputerVoice
            | Self::LessComputerPanel
            | Self::LessComputerQuick => reject_side_specific_non_dictation(binding),
        }
    }

    fn label(self) -> &'static str {
        match self {
            Self::Dictation => "听写快捷键",
            Self::Translation => "翻译快捷键",
            Self::Qa => "QA 快捷键",
            Self::SwitchStyle => "切换风格快捷键",
            Self::OpenApp => "打开应用快捷键",
            Self::QuickNote => "速记快捷键",
            Self::SelectionPolish => "选区润色快捷键",
            Self::LessComputerVoice | Self::LessComputerPanel | Self::LessComputerQuick => {
                "Less Computer 快捷键"
            }
            Self::SkipAutoStyle => "跳过自动风格快捷键",
        }
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Owner {
    Slot(Slot),
    StylePack,
}

impl Owner {
    fn label(self) -> &'static str {
        match self {
            Self::Slot(slot) => slot.label(),
            Self::StylePack => "风格快捷键",
        }
    }
}

fn collision_message(higher: Owner, lower: Owner) -> String {
    match (higher, lower) {
        (Owner::StylePack, Owner::StylePack) => "两个风格快捷键不能使用相同按键".into(),
        (_, Owner::Slot(Slot::SkipAutoStyle)) => "跳过自动风格快捷键不能和其他快捷键相同".into(),
        (Owner::Slot(h), Owner::Slot(l)) if h.is_less_computer() && l.is_less_computer() => {
            "两个 Less Computer 快捷键不能使用相同按键".into()
        }
        _ => {
            let other = higher.label();
            let space = if other.starts_with(|c: char| c.is_ascii()) {
                " "
            } else {
                ""
            };
            format!("{}不能和{space}{other}相同", lower.label())
        }
    }
}

fn validate_style_pack_entry_admission(
    entry: &StylePackHotkey,
    rules: &dyn ShortcutPlatformRules,
) -> Result<(), String> {
    if entry.pack_id.trim().is_empty() {
        return Err("风格快捷键必须选择一个风格包".into());
    }
    validate_shortcut_binding_with_rules(&entry.binding, rules)
        .map_err(|error| error.to_string())?;
    reject_side_specific_non_dictation(&entry.binding)?;
    reject_modifier_only_action_shortcut(&entry.binding)
}

/// Strictly validates all active shortcut admissions and pairwise overlaps
/// without modifying `preferences`.
pub fn reject_hotkey_collisions(
    preferences: &UserPreferences,
    profile: &PlatformProfile,
) -> Result<(), String> {
    let rules = profile.shortcut_rules.as_ref();
    let mut active: Vec<(Owner, &ShortcutBinding)> = Vec::new();

    for slot in Slot::ALL {
        if !slot.is_enabled(profile) {
            continue;
        }
        let Some(binding) = slot.binding(preferences) else {
            continue;
        };
        slot.validate_admission(binding, rules)?;
        if binding.is_unassigned() {
            continue;
        }
        if let Some((higher, _)) = active
            .iter()
            .find(|(_, held)| bindings_overlap_with_rules(held, binding, rules))
        {
            return Err(collision_message(*higher, Owner::Slot(slot)));
        }
        active.push((Owner::Slot(slot), binding));
    }

    let mut seen_packs: Vec<&str> = Vec::with_capacity(preferences.style_pack_hotkeys.len());
    for entry in &preferences.style_pack_hotkeys {
        validate_style_pack_entry_admission(entry, rules)?;
        if seen_packs.contains(&entry.pack_id.as_str()) {
            return Err("同一个风格包只能绑定一个快捷键".into());
        }
        if let Some((higher, _)) = active
            .iter()
            .find(|(_, held)| bindings_overlap_with_rules(held, &entry.binding, rules))
        {
            return Err(collision_message(*higher, Owner::StylePack));
        }
        seen_packs.push(entry.pack_id.as_str());
        active.push((Owner::StylePack, &entry.binding));
    }

    Ok(())
}

/// Resolves shortcut admissions and collisions in place by priority order
/// (dictation anchor first, style-pack shortcuts last).
pub fn reconcile_hotkey_collisions(
    preferences: &mut UserPreferences,
    previous: &UserPreferences,
    profile: &PlatformProfile,
) -> usize {
    let rules = profile.shortcut_rules.as_ref();
    let mut active: Vec<ShortcutBinding> = Vec::new();
    let mut adjusted = 0;

    for slot in Slot::ALL {
        if !slot.is_enabled(profile) {
            continue;
        }
        let Some(current) = slot.binding(preferences).cloned() else {
            continue;
        };
        if slot == Slot::Dictation {
            if !current.is_unassigned() {
                active.push(current);
            }
            continue;
        }
        let accepts = |candidate: &ShortcutBinding| {
            slot.validate_admission(candidate, rules).is_ok()
                && !active
                    .iter()
                    .any(|held| bindings_overlap_with_rules(held, candidate, rules))
        };
        if accepts(&current) {
            if !current.is_unassigned() {
                active.push(current);
            }
            continue;
        }

        let resolved = slot
            .binding(previous)
            .filter(|&candidate| accepts(candidate))
            .cloned()
            .or_else(|| slot.fallback_default().filter(accepts));
        slot.set(preferences, resolved.clone());
        adjusted += 1;
        if let Some(value) = resolved.filter(|binding| !binding.is_unassigned()) {
            active.push(value);
        }
    }

    let mut kept = Vec::<StylePackHotkey>::with_capacity(preferences.style_pack_hotkeys.len());
    for entry in &preferences.style_pack_hotkeys {
        let accepts = |candidate: &StylePackHotkey| {
            validate_style_pack_entry_admission(candidate, rules).is_ok()
                && !kept.iter().any(|held| {
                    held.pack_id == candidate.pack_id
                        || bindings_overlap_with_rules(&held.binding, &candidate.binding, rules)
                })
                && !active
                    .iter()
                    .any(|held| bindings_overlap_with_rules(held, &candidate.binding, rules))
        };
        if accepts(entry) {
            kept.push(entry.clone());
            continue;
        }
        adjusted += 1;
        if let Some(fallback) = previous
            .style_pack_hotkeys
            .iter()
            .find(|old| old.pack_id == entry.pack_id && accepts(old))
        {
            kept.push(fallback.clone());
        }
    }
    if kept != preferences.style_pack_hotkeys {
        preferences.style_pack_hotkeys = kept;
    }

    adjusted
}
