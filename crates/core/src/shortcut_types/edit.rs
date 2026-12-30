//! Editing a desktop shortcut is a single preference patch. Preview it against
//! the active host profile before the settings transaction installs the edit.
use super::{
    binding_from_legacy_trigger, collisions::Slot, is_mouse_button_primary,
    reject_bare_shift_dictation_shortcut, reject_hotkey_collisions,
    reject_modifier_only_action_shortcut, reject_side_specific_non_dictation,
    sync_dictation_hotkey_legacy_fields, validate_shortcut_binding, SideModifier,
    MODIFIER_CHORD_PRIMARY,
};
use crate::{
    settings::patch::patch_preferences,
    shared_types::{HotkeyTrigger, ShortcutBinding, StylePackHotkey, UserPreferences},
    DesktopPlatform, PlatformProfile, StylePack,
};
use serde_json::{json, Value};
use std::collections::BTreeMap;

#[derive(Clone, Debug, PartialEq, Eq)]
pub enum ShortcutCommand {
    Record,
    Translation,
    SkipAutoStyle,
    QuickNote,
    Selection,
    SwitchStyle,
    OpenApp,
    StylePack(String),
}

#[derive(Debug, PartialEq, Eq)]
pub enum ShortcutEditError {
    SkipComboRequired,
    Rejected(String),
}

enum Field<'a> {
    Fixed(Slot, &'static str),
    Pack(&'a str),
}

impl ShortcutCommand {
    fn field(&self) -> Field<'_> {
        match self {
            Self::Record => Field::Fixed(Slot::Dictation, "/dictationHotkey"),
            Self::Translation => Field::Fixed(Slot::Translation, "/translationHotkey"),
            Self::SkipAutoStyle => Field::Fixed(Slot::SkipAutoStyle, "/skipAutoStyleHotkey"),
            Self::QuickNote => Field::Fixed(Slot::QuickNote, "/quickNoteHotkey"),
            Self::Selection => Field::Fixed(Slot::SelectionPolish, "/selectionPolishHotkey"),
            Self::SwitchStyle => Field::Fixed(Slot::SwitchStyle, "/switchStyleHotkey"),
            Self::OpenApp => Field::Fixed(Slot::OpenApp, "/openAppHotkey"),
            Self::StylePack(id) => Field::Pack(id),
        }
    }

    pub fn available(prefs: &UserPreferences, platform: DesktopPlatform) -> Vec<Self> {
        let mut commands = vec![Self::Record, Self::Translation];
        if platform != DesktopPlatform::Linux {
            commands.push(Self::SkipAutoStyle);
        }
        commands.extend([
            Self::QuickNote,
            Self::Selection,
            Self::SwitchStyle,
            Self::OpenApp,
        ]);
        commands.extend(
            prefs
                .style_pack_hotkeys
                .iter()
                .map(|v| Self::StylePack(v.pack_id.clone())),
        );
        commands
    }

    pub fn unbound_styles<'a>(
        prefs: &UserPreferences,
        packs: &'a [StylePack],
    ) -> Vec<&'a StylePack> {
        packs
            .iter()
            .filter(|pack| {
                !prefs
                    .style_pack_hotkeys
                    .iter()
                    .any(|entry| entry.pack_id == pack.id)
            })
            .collect()
    }

    pub fn binding<'a>(&self, prefs: &'a UserPreferences) -> Option<&'a ShortcutBinding> {
        match self.field() {
            Field::Fixed(slot, _) => slot.binding(prefs),
            Field::Pack(id) => prefs
                .style_pack_hotkeys
                .iter()
                .find(|entry| entry.pack_id == id)
                .map(|entry| &entry.binding),
        }
        .filter(|binding| !binding.is_unassigned())
    }

    pub fn reset_binding(
        &self,
        prefs: &UserPreferences,
        profile: &PlatformProfile,
    ) -> Option<ShortcutBinding> {
        let defaults = UserPreferences::default_for_profile(profile);
        let default = self.binding(&defaults)?;
        (self.binding(prefs) != Some(default)).then(|| default.clone())
    }

    pub fn capture_sides(&self, platform: DesktopPlatform, primary: &str) -> bool {
        platform != DesktopPlatform::Linux
            && !is_mouse_button_primary(primary)
            && *self == Self::Record
    }

    pub fn modifier_binding(
        &self,
        function_pressed: bool,
        tags: Vec<String>,
    ) -> Option<ShortcutBinding> {
        if function_pressed {
            return Some(binding_from_legacy_trigger(HotkeyTrigger::Fn));
        }
        if tags.len() >= 2 && *self == Self::Record {
            return Some(ShortcutBinding {
                primary: MODIFIER_CHORD_PRIMARY.into(),
                modifiers: tags,
            });
        }
        let [tag] = tags.as_slice() else { return None };
        let trigger = match SideModifier::from_tag(tag)? {
            SideModifier::CtrlLeft => HotkeyTrigger::LeftControl,
            SideModifier::CtrlRight => HotkeyTrigger::RightControl,
            SideModifier::CmdLeft => HotkeyTrigger::LeftCommand,
            SideModifier::CmdRight => HotkeyTrigger::RightCommand,
            SideModifier::AltLeft => HotkeyTrigger::LeftOption,
            SideModifier::AltRight => HotkeyTrigger::RightOption,
            SideModifier::ShiftLeft | SideModifier::ShiftRight if *self == Self::Translation => {
                return Some(ShortcutBinding {
                    primary: "Shift".into(),
                    modifiers: Vec::new(),
                });
            }
            SideModifier::ShiftLeft => HotkeyTrigger::LeftShift,
            SideModifier::ShiftRight => HotkeyTrigger::RightShift,
        };
        Some(binding_from_legacy_trigger(trigger))
    }

    pub fn edit(
        &self,
        prefs: &UserPreferences,
        profile: &PlatformProfile,
        binding: Option<ShortcutBinding>,
    ) -> Result<BTreeMap<String, Value>, ShortcutEditError> {
        use ShortcutEditError::{Rejected, SkipComboRequired};
        if let Some(binding) = &binding {
            validate_shortcut_binding(binding, profile).map_err(|e| Rejected(e.to_string()))?;
            if *self != Self::Record {
                reject_side_specific_non_dictation(binding).map_err(Rejected)?;
            }
            match self {
                Self::SwitchStyle | Self::QuickNote | Self::OpenApp | Self::StylePack(_) => {
                    reject_modifier_only_action_shortcut(binding).map_err(Rejected)?
                }
                Self::Record => reject_bare_shift_dictation_shortcut(binding).map_err(Rejected)?,
                Self::SkipAutoStyle
                    if binding.modifiers.is_empty()
                        && profile
                            .shortcut_rules
                            .rejects_single_modifier_skip_auto_style() =>
                {
                    return Err(SkipComboRequired)
                }
                _ => {}
            }
        }
        let (key, value) = match self.field() {
            Field::Fixed(Slot::Dictation | Slot::Translation | Slot::SkipAutoStyle, key) => (
                key,
                json!(binding.unwrap_or_else(ShortcutBinding::unassigned)),
            ),
            Field::Fixed(_, key) => (key, json!(binding)),
            Field::Pack(id) => {
                let mut items = prefs.style_pack_hotkeys.clone();
                let index = items
                    .iter()
                    .position(|item| item.pack_id == id)
                    .unwrap_or(items.len());
                items.retain(|item| item.pack_id != id);
                if let Some(binding) = binding {
                    items.insert(
                        index.min(items.len()),
                        StylePackHotkey {
                            pack_id: id.to_owned(),
                            binding,
                        },
                    );
                }
                ("/stylePackHotkeys", json!(items))
            }
        };
        let patch = BTreeMap::from([(key.to_owned(), value)]);
        let mut draft =
            patch_preferences(prefs, &patch, profile).map_err(|e| Rejected(e.to_string()))?;
        sync_dictation_hotkey_legacy_fields(&mut draft);
        reject_hotkey_collisions(&draft, profile).map_err(Rejected)?;
        Ok(patch)
    }
}
