use super::*;

pub(crate) use openless_core::{
    reconcile_hotkey_collisions, reject_bare_shift_dictation_shortcut,
    reject_dictation_qa_hotkey_overlap, reject_dictation_translation_hotkey_overlap,
    reject_hotkey_collisions, reject_modifier_only_action_shortcut,
    reject_non_dictation_side_specific_shortcuts, reject_style_pack_hotkey_conflicts,
    sync_dictation_hotkey_legacy_fields,
};

#[tauri::command]
pub fn validate_shortcut_binding(binding: ShortcutBinding) -> Result<(), String> {
    crate::shortcut_binding::validate_binding(&binding).map_err(|e| e.to_string())
}

#[tauri::command]
pub async fn set_dictation_hotkey(
    coord: CoordinatorState<'_>,
    binding: Option<ShortcutBinding>,
) -> Result<(), String> {
    let coord = Arc::clone(coord.inner());
    tauri::async_runtime::spawn_blocking(move || {
        super::settings::replace_dictation_hotkey(
            &coord,
            binding.unwrap_or_else(ShortcutBinding::unassigned),
        )
    })
    .await
    .map_err(|error| error.to_string())?
}

#[tauri::command]
pub fn set_translation_hotkey(
    coord: CoordinatorState<'_>,
    binding: Option<ShortcutBinding>,
) -> Result<(), String> {
    if let Some(binding) = binding.as_ref() {
        crate::shortcut_binding::validate_binding(binding).map_err(|e| e.to_string())?;
        crate::shortcut_binding::reject_side_specific_non_dictation(binding)?;
    }
    let binding = binding.unwrap_or_else(ShortcutBinding::unassigned);
    let mut prefs = coord.backend().get_preferences();
    prefs.translation_hotkey = binding;
    openless_core::reject_hotkey_collisions_with_rules(&prefs, coord.backend().platform_profile().shortcut_rules.as_ref())?;
    super::settings::persist_strict_settings(&coord, prefs)
}

#[tauri::command]
pub fn set_skip_auto_style_hotkey(
    coord: CoordinatorState<'_>,
    binding: Option<ShortcutBinding>,
) -> Result<(), String> {
    let mut prefs = coord.backend().get_preferences();
    prefs.skip_auto_style_hotkey = binding.unwrap_or_else(ShortcutBinding::unassigned);
    openless_core::reject_hotkey_collisions_with_rules(&prefs, coord.backend().platform_profile().shortcut_rules.as_ref())?;
    super::settings::persist_strict_settings(&coord, prefs)
}

#[tauri::command]
pub fn set_switch_style_hotkey(
    coord: CoordinatorState<'_>,
    binding: Option<ShortcutBinding>,
) -> Result<(), String> {
    if let Some(binding) = binding.as_ref() {
        crate::shortcut_binding::validate_binding(binding).map_err(|e| e.to_string())?;
        crate::shortcut_binding::reject_side_specific_non_dictation(binding)?;
        reject_modifier_only_action_shortcut(binding)?;
    }
    let mut prefs = coord.backend().get_preferences();
    prefs.switch_style_hotkey = binding;
    openless_core::reject_hotkey_collisions_with_rules(&prefs, coord.backend().platform_profile().shortcut_rules.as_ref())?;
    super::settings::persist_strict_settings(&coord, prefs)
}

#[tauri::command]
pub fn set_open_app_hotkey(
    coord: CoordinatorState<'_>,
    binding: Option<ShortcutBinding>,
) -> Result<(), String> {
    if let Some(binding) = binding.as_ref() {
        crate::shortcut_binding::validate_binding(binding).map_err(|e| e.to_string())?;
        crate::shortcut_binding::reject_side_specific_non_dictation(binding)?;
        reject_modifier_only_action_shortcut(binding)?;
    }
    let mut prefs = coord.backend().get_preferences();
    prefs.open_app_hotkey = binding;
    openless_core::reject_hotkey_collisions_with_rules(&prefs, coord.backend().platform_profile().shortcut_rules.as_ref())?;
    super::settings::persist_strict_settings(&coord, prefs)
}

#[tauri::command]
pub fn set_quick_note_hotkey(
    coord: CoordinatorState<'_>,
    binding: Option<ShortcutBinding>,
) -> Result<(), String> {
    if let Some(binding) = binding.as_ref() {
        crate::shortcut_binding::validate_binding(binding).map_err(|e| e.to_string())?;
        crate::shortcut_binding::reject_side_specific_non_dictation(binding)?;
        reject_modifier_only_action_shortcut(binding)?;
    }
    let mut prefs = coord.backend().get_preferences();
    prefs.quick_note_hotkey = binding;
    openless_core::reject_hotkey_collisions_with_rules(&prefs, coord.backend().platform_profile().shortcut_rules.as_ref())?;
    super::settings::persist_strict_settings(&coord, prefs)
}

/// Registers and persists the Selection Polish global hotkey.
#[cfg(not(mobile))]
#[tauri::command]
pub fn set_selection_polish_hotkey(
    coord: CoordinatorState<'_>,
    binding: Option<ShortcutBinding>,
) -> Result<(), String> {
    if let Some(binding) = binding.as_ref() {
        crate::shortcut_binding::validate_binding(binding).map_err(|e| e.to_string())?;
        crate::shortcut_binding::reject_side_specific_non_dictation(binding)?;
        reject_bare_shift_dictation_shortcut(binding)?;
    }
    let mut next = coord.backend().get_preferences();
    next.selection_polish_hotkey = binding;
    openless_core::reject_hotkey_collisions_with_rules(&next, coord.backend().platform_profile().shortcut_rules.as_ref())?;
    super::settings::persist_strict_settings(&coord, next)
}

/// Validates, persists, and hot-reloads the style-pack direct-hotkey table.
#[tauri::command]
pub fn set_style_pack_hotkeys(
    coord: CoordinatorState<'_>,
    hotkeys: Vec<StylePackHotkey>,
) -> Result<(), String> {
    let mut preferences = coord.backend().get_preferences();
    openless_core::reject_style_pack_hotkey_conflicts_with_rules(
        &hotkeys, &preferences, coord.backend().platform_profile().shortcut_rules.as_ref(),
    )?;
    preferences.style_pack_hotkeys = hotkeys;
    super::settings::persist_strict_settings(&coord, preferences)
}

#[tauri::command]
pub fn validate_combo_hotkey(binding: ComboBinding) -> Result<(), String> {
    let shortcut = ShortcutBinding {
        primary: binding.primary,
        modifiers: binding.modifiers,
    };
    reject_bare_shift_dictation_shortcut(&shortcut)?;
    crate::combo_hotkey::validate_binding(&shortcut).map_err(|e| e.to_string())
}

#[tauri::command]
pub async fn set_combo_hotkey(
    coord: CoordinatorState<'_>,
    binding: ComboBinding,
) -> Result<(), String> {
    let shortcut = ShortcutBinding {
        primary: binding.primary,
        modifiers: binding.modifiers,
    };
    crate::combo_hotkey::validate_binding(&shortcut).map_err(|error| error.to_string())?;
    let coord = Arc::clone(coord.inner());
    tauri::async_runtime::spawn_blocking(move || {
        super::settings::replace_dictation_hotkey(&coord, shortcut)
    })
    .await
    .map_err(|error| error.to_string())?
}

#[cfg(test)]
mod tests {
    use super::*;

    fn key(primary: &str) -> ShortcutBinding {
        ShortcutBinding {
            primary: primary.into(),
            modifiers: vec![],
        }
    }

    #[test]
    fn retired_less_computer_only_reserves_keys_on_supported_hosts() {
        let lc = key("F8");
        let reserves = crate::build_identity::platform_profile().shortcut_rules.supports_less_computer_hotkeys();
        let mut prefs = UserPreferences {
            dictation_hotkey: key("A"),
            translation_hotkey: key("B"),
            qa_hotkey: Some(key("C")),
            switch_style_hotkey: Some(key("D")),
            open_app_hotkey: Some(key("E")),
            coding_agent_voice_hotkey: Some(lc.clone()),
            ..openless_core::UserPreferences::default_for_profile(
                &crate::build_identity::platform_profile(),
            )
        };
        assert!(
            reject_hotkey_collisions(&prefs, &crate::build_identity::platform_profile()).is_ok()
        );

        prefs.dictation_hotkey = lc.clone();
        assert!(
            reject_hotkey_collisions(&prefs, &crate::build_identity::platform_profile()).is_err() == reserves
        );
        prefs.dictation_hotkey = key("A");

        prefs.translation_hotkey = lc.clone();
        assert!(
            reject_hotkey_collisions(&prefs, &crate::build_identity::platform_profile()).is_err() == reserves
        );
        prefs.translation_hotkey = key("B");

        prefs.qa_hotkey = Some(lc.clone());
        assert!(
            reject_hotkey_collisions(&prefs, &crate::build_identity::platform_profile()).is_err() == reserves
        );
        prefs.qa_hotkey = Some(key("C"));

        prefs.switch_style_hotkey = Some(lc.clone());
        assert!(
            reject_hotkey_collisions(&prefs, &crate::build_identity::platform_profile()).is_err() == reserves
        );
        prefs.switch_style_hotkey = Some(key("D"));

        prefs.open_app_hotkey = Some(lc.clone());
        assert!(
            reject_hotkey_collisions(&prefs, &crate::build_identity::platform_profile()).is_err() == reserves
        );
        prefs.open_app_hotkey = Some(key("E"));

        assert!(
            reject_hotkey_collisions(&prefs, &crate::build_identity::platform_profile()).is_ok()
        );
    }

    fn style_hotkey(pack_id: &str, primary: &str) -> StylePackHotkey {
        StylePackHotkey {
            pack_id: pack_id.into(),
            binding: ShortcutBinding {
                primary: primary.into(),
                modifiers: vec!["alt".into()],
            },
        }
    }

    #[test]
    fn style_pack_hotkeys_reject_duplicates_and_overlaps() {
        let prefs = UserPreferences {
            dictation_hotkey: key("A"),
            ..openless_core::UserPreferences::default_for_profile(
                &crate::build_identity::platform_profile(),
            )
        };
        assert!(reject_style_pack_hotkey_conflicts(
            &[
                style_hotkey("builtin.raw", "1"),
                style_hotkey("imported.x", "2")
            ],
            &prefs,
            &crate::build_identity::platform_profile()
        )
        .is_ok());
        assert!(reject_style_pack_hotkey_conflicts(
            &[
                style_hotkey("builtin.raw", "1"),
                style_hotkey("builtin.raw", "2")
            ],
            &prefs,
            &crate::build_identity::platform_profile()
        )
        .is_err());
        assert!(reject_style_pack_hotkey_conflicts(
            &[
                style_hotkey("builtin.raw", "1"),
                style_hotkey("imported.x", "1")
            ],
            &prefs,
            &crate::build_identity::platform_profile()
        )
        .is_err());
        assert!(reject_style_pack_hotkey_conflicts(
            &[style_hotkey("", "1")],
            &prefs,
            &crate::build_identity::platform_profile()
        )
        .is_err());
        let clash = StylePackHotkey {
            pack_id: "builtin.raw".into(),
            binding: key("A"),
        };
        assert!(reject_style_pack_hotkey_conflicts(
            &[clash],
            &prefs,
            &crate::build_identity::platform_profile()
        )
        .is_err());
    }

    #[test]
    fn reject_hotkey_collisions_covers_style_pack_hotkeys_against_every_owner() {
        let style_binding = style_hotkey("builtin.raw", "1").binding;
        let mut prefs = UserPreferences {
            dictation_hotkey: key("A"),
            translation_hotkey: key("B"),
            qa_hotkey: Some(key("C")),
            switch_style_hotkey: Some(key("D")),
            open_app_hotkey: Some(key("E")),
            coding_agent_voice_hotkey: Some(key("F")),
            selection_polish_hotkey: Some(key("G")),
            style_pack_hotkeys: vec![StylePackHotkey {
                pack_id: "builtin.raw".into(),
                binding: style_binding.clone(),
            }],
            ..openless_core::UserPreferences::default_for_profile(
                &crate::build_identity::platform_profile(),
            )
        };
        assert!(
            reject_hotkey_collisions(&prefs, &crate::build_identity::platform_profile()).is_ok()
        );

        prefs.dictation_hotkey = style_binding.clone();
        assert!(
            reject_hotkey_collisions(&prefs, &crate::build_identity::platform_profile()).is_err()
        );
        prefs.dictation_hotkey = key("A");

        prefs.translation_hotkey = style_binding.clone();
        assert!(
            reject_hotkey_collisions(&prefs, &crate::build_identity::platform_profile()).is_err()
        );
        prefs.translation_hotkey = key("B");

        prefs.qa_hotkey = Some(style_binding.clone());
        assert!(
            reject_hotkey_collisions(&prefs, &crate::build_identity::platform_profile()).is_err()
        );
        prefs.qa_hotkey = Some(key("C"));

        prefs.switch_style_hotkey = Some(style_binding.clone());
        assert!(
            reject_hotkey_collisions(&prefs, &crate::build_identity::platform_profile()).is_err()
        );
        prefs.switch_style_hotkey = Some(key("D"));

        prefs.open_app_hotkey = Some(style_binding.clone());
        assert!(
            reject_hotkey_collisions(&prefs, &crate::build_identity::platform_profile()).is_err()
        );
        prefs.open_app_hotkey = Some(key("E"));

        prefs.coding_agent_voice_hotkey = Some(style_binding.clone());
        assert!(
            reject_hotkey_collisions(&prefs, &crate::build_identity::platform_profile()).is_err()
                == crate::build_identity::platform_profile().shortcut_rules.supports_less_computer_hotkeys()
        );
        prefs.coding_agent_voice_hotkey = Some(key("F"));

        prefs.selection_polish_hotkey = Some(style_binding);
        assert!(
            reject_hotkey_collisions(&prefs, &crate::build_identity::platform_profile()).is_err()
        );
    }

    #[test]
    fn selection_polish_hotkey_collides_with_existing_shortcuts() {
        let binding = key("RightControl");
        let prefs = UserPreferences {
            dictation_hotkey: binding.clone(),
            selection_polish_hotkey: Some(binding),
            ..openless_core::UserPreferences::default_for_profile(
                &crate::build_identity::platform_profile(),
            )
        };
        assert!(
            reject_hotkey_collisions(&prefs, &crate::build_identity::platform_profile()).is_err()
        );
    }

    #[test]
    fn side_specific_dictation_overlaps_generic_qa_hotkey() {
        let mut prefs = UserPreferences {
            dictation_hotkey: ShortcutBinding {
                primary: "D".into(),
                modifiers: vec!["cmd-left".into()],
            },
            qa_hotkey: Some(ShortcutBinding {
                primary: "D".into(),
                modifiers: vec!["cmd".into()],
            }),
            ..openless_core::UserPreferences::default_for_profile(
                &crate::build_identity::platform_profile(),
            )
        };
        #[cfg(target_os = "windows")]
        {
            assert!(
                reject_hotkey_collisions(&prefs, &crate::build_identity::platform_profile())
                    .is_ok()
            );
            prefs.qa_hotkey = Some(ShortcutBinding {
                primary: "D".into(),
                modifiers: vec!["super".into()],
            });
            assert!(
                reject_hotkey_collisions(&prefs, &crate::build_identity::platform_profile())
                    .is_err()
            );
        }
        #[cfg(not(target_os = "windows"))]
        {
            assert!(
                reject_hotkey_collisions(&prefs, &crate::build_identity::platform_profile())
                    .is_err()
            );
        }
        prefs.qa_hotkey = Some(ShortcutBinding {
            primary: "D".into(),
            modifiers: vec!["cmd".into(), "shift".into()],
        });
        assert!(
            reject_hotkey_collisions(&prefs, &crate::build_identity::platform_profile()).is_ok()
        );
    }

    #[test]
    fn rejects_side_specific_qa_hotkey_on_save() {
        let prefs = UserPreferences {
            qa_hotkey: Some(ShortcutBinding {
                primary: "D".into(),
                modifiers: vec!["cmd-left".into()],
            }),
            ..openless_core::UserPreferences::default_for_profile(
                &crate::build_identity::platform_profile(),
            )
        };
        assert!(reject_non_dictation_side_specific_shortcuts(
            &prefs,
            &crate::build_identity::platform_profile()
        )
        .is_err());
    }

    #[test]
    fn rejects_side_specific_selection_polish_hotkey_on_save() {
        let prefs = UserPreferences {
            selection_polish_hotkey: Some(ShortcutBinding {
                primary: "D".into(),
                modifiers: vec!["cmd-right".into()],
            }),
            ..openless_core::UserPreferences::default_for_profile(
                &crate::build_identity::platform_profile(),
            )
        };
        assert!(reject_non_dictation_side_specific_shortcuts(
            &prefs,
            &crate::build_identity::platform_profile()
        )
        .is_err());
    }

    #[test]
    fn accepts_side_specific_dictation_hotkey_on_save() {
        let prefs = UserPreferences {
            dictation_hotkey: ShortcutBinding {
                primary: "D".into(),
                modifiers: vec!["cmd-left".into()],
            },
            ..openless_core::UserPreferences::default_for_profile(
                &crate::build_identity::platform_profile(),
            )
        };
        assert!(reject_non_dictation_side_specific_shortcuts(
            &prefs,
            &crate::build_identity::platform_profile()
        )
        .is_ok());
    }
}
