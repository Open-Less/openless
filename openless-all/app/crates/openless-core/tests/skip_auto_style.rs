#[path = "../../../hosts/profiles/mod.rs"]
mod host_profiles;
use host_profiles::HostProfileFactories as _;
use openless_core::shared_types::ShortcutBinding;
use openless_core::{
    bindings_overlap, reconcile_hotkey_collisions, reject_hotkey_collisions, HotkeyRuntimeTarget,
    PlatformProfile, UserPreferences,
};

fn profiles() -> [PlatformProfile; 5] {
    [
        PlatformProfile::macos(false),
        PlatformProfile::windows(),
        PlatformProfile::linux(),
        PlatformProfile::android(false),
        PlatformProfile::harmony(),
    ]
}

#[test]
fn skip_auto_style_preferences_upgrade_clear_patch_and_roundtrip() {
    for profile in profiles() {
        let defaults = UserPreferences::default_for_profile(&profile);
        let mut old = serde_json::to_value(&defaults).unwrap();
        old.as_object_mut().unwrap().remove("skipAutoStyleHotkey");
        old.as_object_mut()
            .unwrap()
            .remove("skipAutoStylePickerEnabled");
        let upgraded = UserPreferences::decode_value_with_profile(old.clone(), &profile).unwrap();
        assert_eq!(
            upgraded.skip_auto_style_hotkey,
            defaults.skip_auto_style_hotkey
        );
        assert!(!upgraded.skip_auto_style_picker_enabled);
        let proposed = if defaults.skip_auto_style_hotkey.is_unassigned() {
            ShortcutBinding {
                primary: "LeftAlt".into(),
                modifiers: vec![],
            }
        } else {
            defaults.skip_auto_style_hotkey.clone()
        };
        old["dictationHotkey"] = serde_json::to_value(&proposed).unwrap();
        let occupied = UserPreferences::decode_value_with_profile(old, &profile).unwrap();
        assert!(
            occupied.skip_auto_style_hotkey.is_unassigned(),
            "upgrade must not steal a custom recording key"
        );
        let mut configured = defaults;
        configured.skip_auto_style_hotkey = ShortcutBinding {
            primary: "K".into(),
            modifiers: vec!["ctrl".into(), "shift".into()],
        };
        let edits = std::collections::BTreeMap::from([
            (
                "/skipAutoStyleHotkey".into(),
                serde_json::json!({"primary":"","modifiers":[]}),
            ),
            (
                "/skipAutoStylePickerEnabled".into(),
                serde_json::json!(true),
            ),
        ]);
        let patched =
            openless_core::preference_patch::patch_preferences(&configured, &edits, &profile)
                .unwrap();
        let restored = UserPreferences::decode_value_with_profile(
            serde_json::to_value(&patched).unwrap(),
            &profile,
        )
        .unwrap();
        assert!(restored.skip_auto_style_hotkey.is_unassigned());
        assert!(restored.skip_auto_style_picker_enabled);
        assert_ne!(
            HotkeyRuntimeTarget::from_preferences(&restored, &profile),
            HotkeyRuntimeTarget::from_preferences(&configured, &profile)
        );
        let change = openless_core::SettingsEffectPlan::between(&configured, &restored, &profile)
            .hotkeys
            .unwrap();
        assert_eq!(
            change.previous.skip_auto_style,
            configured.skip_auto_style_hotkey
        );
        assert!(change.next.skip_auto_style.is_unassigned());
    }
}

#[test]
fn skip_auto_style_defaults_and_conflicts_cover_every_owner() {
    for (profile, expected) in
        profiles()
            .into_iter()
            .zip(["LeftOption", "", "LeftAlt", "LeftAlt", "LeftAlt"])
    {
        let defaults = UserPreferences::default_for_profile(&profile);
        assert_eq!(defaults.skip_auto_style_hotkey.primary, expected);
        reject_hotkey_collisions(&defaults, &profile).unwrap();
        for owner in 0..10 {
            let mut prefs = defaults.clone();
            prefs.skip_auto_style_hotkey = ShortcutBinding {
                primary: "K".into(),
                modifiers: vec!["ctrl".into(), "shift".into()],
            };
            let key = prefs.skip_auto_style_hotkey.clone();
            match owner {
                0 => prefs.dictation_hotkey = key,
                1 => prefs.translation_hotkey = key,
                2 => prefs.qa_hotkey = Some(key),
                3 => prefs.switch_style_hotkey = Some(key),
                4 => prefs.open_app_hotkey = Some(key),
                5 => prefs.coding_agent_voice_hotkey = Some(key),
                6 => prefs.selection_polish_hotkey = Some(key),
                7 => prefs.quick_note_hotkey = Some(key),
                8 => prefs.coding_agent_panel_hotkey = Some(key),
                _ => prefs.coding_agent_quick_hotkey = Some(key),
            }
            let retired = expected == "LeftOption" && matches!(owner, 5 | 8 | 9);
            assert_eq!(
                reject_hotkey_collisions(&prefs, &profile).is_ok(),
                retired,
                "owner {owner}"
            );
        }
        let mut conflicting = defaults.clone();
        conflicting.skip_auto_style_hotkey = defaults.dictation_hotkey.clone();
        assert_eq!(
            reconcile_hotkey_collisions(&mut conflicting, &defaults, &profile),
            1
        );
        assert_eq!(
            conflicting.skip_auto_style_hotkey,
            defaults.skip_auto_style_hotkey
        );
        let mut disabled = defaults.clone();
        disabled.skip_auto_style_hotkey = ShortcutBinding::unassigned();
        assert_eq!(
            reconcile_hotkey_collisions(&mut disabled, &defaults, &profile),
            0
        );
        let left_alt = ShortcutBinding {
            primary: "LeftAlt".into(),
            modifiers: vec![],
        };
        let right_alt = ShortcutBinding {
            primary: "RightAlt".into(),
            modifiers: vec![],
        };
        assert!(
            !bindings_overlap(&left_alt, &right_alt, &profile),
            "physical sides stay distinct"
        );
        let mut shift = defaults.clone();
        shift.skip_auto_style_hotkey = ShortcutBinding {
            primary: "LeftShift".into(),
            modifiers: vec![],
        };
        assert!(reject_hotkey_collisions(&shift, &profile).is_err());
        let mut style_conflict = defaults;
        style_conflict.skip_auto_style_hotkey = ShortcutBinding {
            primary: "K".into(),
            modifiers: vec!["ctrl".into(), "shift".into()],
        };
        style_conflict
            .style_pack_hotkeys
            .push(openless_core::shared_types::StylePackHotkey {
                pack_id: "builtin.raw".into(),
                binding: style_conflict.skip_auto_style_hotkey.clone(),
            });
        assert!(reject_hotkey_collisions(&style_conflict, &profile).is_err());
    }
}

#[test]
fn skip_auto_style_windows_migrates_and_rejects_unverified_modifier_taps() {
    let profile = PlatformProfile::windows();
    for primary in [
        "LeftAlt",
        "RightAlt",
        "LeftOption",
        "LeftCommand",
        "LeftControl",
    ] {
        let prefs = UserPreferences {
            skip_auto_style_hotkey: ShortcutBinding {
                primary: primary.into(),
                modifiers: vec![],
            },
            ..UserPreferences::default_for_profile(&profile)
        };
        assert!(
            reject_hotkey_collisions(&prefs, &profile).is_err(),
            "{primary}"
        );
        let migrated = UserPreferences::decode_value_with_profile(
            serde_json::to_value(&prefs).unwrap(),
            &profile,
        )
        .unwrap();
        assert!(migrated.skip_auto_style_hotkey.is_unassigned(), "{primary}");
    }
    let prefs = UserPreferences {
        skip_auto_style_hotkey: ShortcutBinding {
            primary: "K".into(),
            modifiers: vec!["ctrl".into(), "shift".into()],
        },
        ..UserPreferences::default_for_profile(&profile)
    };
    reject_hotkey_collisions(&prefs, &profile).unwrap();
    let roundtrip =
        UserPreferences::decode_value_with_profile(serde_json::to_value(&prefs).unwrap(), &profile)
            .unwrap();
    assert_eq!(
        roundtrip.skip_auto_style_hotkey,
        prefs.skip_auto_style_hotkey
    );
}
