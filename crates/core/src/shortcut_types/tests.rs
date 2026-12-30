use super::*;
use crate::host_profiles::HostProfiles;
use crate::shared_types::StylePackHotkey;

fn combo(primary: &str, modifiers: &[&str]) -> ShortcutBinding {
    ShortcutBinding {
        primary: primary.to_string(),
        modifiers: modifiers.iter().map(|value| (*value).to_string()).collect(),
    }
}

fn assert_prefs_eq(left: &UserPreferences, right: &UserPreferences) {
    assert_eq!(
        serde_json::to_value(left).unwrap(),
        serde_json::to_value(right).unwrap()
    );
}

// Exercise the compatibility contract for a host that implements both
// legacy surfaces. The shipped GPUI profiles have neither surface.
fn with_legacy_panels(mut profile: PlatformProfile) -> PlatformProfile {
    profile.hotkeys.supports_qa_hotkey = true;
    profile.hotkeys.supports_less_computer_hotkeys = true;
    profile
}

#[test]
fn unavailable_actions_never_capture_keys_or_erase_user_settings() {
    for profile in [
        HostProfiles::linux(),
        HostProfiles::windows(),
        HostProfiles::macos(false),
    ] {
        let mut prefs = UserPreferences::default_for_profile(&profile);
        prefs.dictation_hotkey = combo("F9", &[]);
        prefs.qa_hotkey = Some(prefs.dictation_hotkey.clone());
        prefs.coding_agent_panel_hotkey = Some(prefs.dictation_hotkey.clone());
        prefs.coding_agent_quick_hotkey = Some(prefs.dictation_hotkey.clone());
        prefs.coding_agent_voice_hotkey = Some(prefs.dictation_hotkey.clone());
        let initial = prefs.clone();
        reject_hotkey_collisions(&prefs, &profile).unwrap();
        assert_eq!(
            reconcile_hotkey_collisions(&mut prefs, &initial, &profile),
            0
        );
        assert_prefs_eq(&initial, &prefs);
        let target = crate::HotkeyRuntimeTarget::from_preferences(&prefs, &profile);
        assert!(target.qa.is_none() && target.coding_agent_panel.is_none());
        assert!(target.coding_agent_quick.is_none() && target.coding_agent_voice.is_none());
        let reopened = UserPreferences::decode_value_with_profile(
            serde_json::to_value(&prefs).unwrap(),
            &profile,
        )
        .unwrap();
        assert_eq!(reopened.qa_hotkey, initial.qa_hotkey);
        assert_eq!(
            reopened.coding_agent_voice_hotkey,
            initial.coding_agent_voice_hotkey
        );
    }
}

fn minimal_preferences(profile: &PlatformProfile) -> UserPreferences {
    UserPreferences {
        dictation_hotkey: combo("Fn", &[]),
        translation_hotkey: combo("Shift", &[]),
        skip_auto_style_hotkey: ShortcutBinding::unassigned(),
        qa_hotkey: None,
        switch_style_hotkey: None,
        open_app_hotkey: None,
        quick_note_hotkey: None,
        selection_polish_hotkey: None,
        coding_agent_voice_hotkey: None,
        coding_agent_panel_hotkey: None,
        coding_agent_quick_hotkey: None,
        style_pack_hotkeys: Vec::new(),
        ..UserPreferences::default_for_profile(profile)
    }
}

#[test]
fn legacy_bindings_conflicts_and_labels_use_the_selected_platform() {
    use crate::shared_types::{HotkeyBinding, QaHotkeyBinding};
    for (profile, windows, macos, label) in [
        (HostProfiles::macos(false), false, true, "Cmd+Option+S"),
        (HostProfiles::windows(), true, false, "Ctrl+Alt+S"),
        (HostProfiles::linux(), false, false, "Super+Alt+S"),
    ] {
        let profile = with_legacy_panels(profile);
        let rules = profile.shortcut_rules.as_ref();
        let cmd = combo("S", &["cmd", "shift"]);
        let ctrl = combo("S", &["ctrl", "shift"]);
        assert_eq!(bindings_overlap_with_rules(&cmd, &ctrl, rules), windows);
        let mut overlap_prefs = minimal_preferences(&profile);
        overlap_prefs.dictation_hotkey = cmd;
        overlap_prefs.qa_hotkey = Some(ctrl);
        assert_eq!(
            reject_hotkey_collisions(&overlap_prefs, &profile).is_err(),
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
            [if macos { "Fn" } else { "ControlRight" }]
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
        let combo_binding = ComboBinding {
            primary: shortcut.primary.clone(),
            modifiers: shortcut.modifiers.clone(),
        };
        assert_eq!(shortcut.display_label_with_rules(rules), label);
        assert_eq!(qa.display_label_with_rules(rules), label);
        assert_eq!(combo_binding.display_label_with_rules(rules), label);
        assert_eq!(
            ShortcutBinding::default_qa_with_rules(rules).modifiers,
            [if macos { "cmd" } else { "ctrl" }, "shift"]
        );
    }
}

#[test]
fn retired_less_computer_does_not_reserve_keys_or_discard_saved_bindings() {
    let profile = with_legacy_panels(HostProfiles::linux());
    let retired = HostProfiles::macos(false);
    let left_control = binding_from_legacy_trigger(HotkeyTrigger::LeftControl);
    let fresh = UserPreferences {
        dictation_hotkey: left_control.clone(),
        ..UserPreferences::default()
    };
    assert_eq!(fresh.coding_agent_voice_hotkey, Some(left_control.clone()));
    assert_eq!(reject_hotkey_collisions(&fresh, &retired), Ok(()));
    let mut prefs = UserPreferences {
        dictation_hotkey: left_control.clone(),
        coding_agent_enabled: true,
        testing_features_enabled: true,
        coding_agent_voice_hotkey: Some(left_control.clone()),
        ..UserPreferences::default()
    };
    assert_eq!(
        reject_hotkey_collisions(&prefs, &profile),
        Err("Less Computer 快捷键不能和听写快捷键相同".into())
    );
    assert_eq!(reject_hotkey_collisions(&prefs, &retired), Ok(()));
    let previous = prefs.clone();
    assert_eq!(
        reconcile_hotkey_collisions(&mut prefs, &previous, &retired),
        0
    );
    assert_eq!(prefs.coding_agent_voice_hotkey, Some(left_control));

    prefs.dictation_hotkey = combo("F8", &[]);
    prefs.open_app_hotkey = Some(prefs.dictation_hotkey.clone());
    assert!(reject_hotkey_collisions(&prefs, &retired).is_err());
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
    assert!(
        validate_shortcut_binding(&combo(" f20 ", &[]), &crate::PlatformProfile::portable())
            .is_ok()
    );
    assert!(
        validate_shortcut_binding(&combo("F21", &[]), &crate::PlatformProfile::portable()).is_err()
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
        assert!(validate_shortcut_binding(&binding, &crate::PlatformProfile::portable()).is_ok());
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
            quick_note_hotkey: Some(binding),
            ..UserPreferences::default()
        };
        assert!(
            reject_hotkey_collisions(&preferences, &crate::PlatformProfile::portable()).is_err()
        );
    }
}

#[test]
fn side_specific_rules_are_shared_by_all_hosts() {
    let side_specific = combo("D", &["cmd-left", "shift-right"]);
    assert!(validate_shortcut_binding(&side_specific, &crate::PlatformProfile::portable()).is_ok());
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
        quick_note_hotkey: Some(combo("E", &["ctrl", "shift"])),
        ..UserPreferences::default()
    };
    let mut next = previous.clone();
    next.quick_note_hotkey = Some(combo("Shift", &[]));
    next.translation_hotkey = combo("D", &["cmd-left"]);

    let adjusted =
        reconcile_hotkey_collisions(&mut next, &previous, &crate::PlatformProfile::portable());

    assert_eq!(adjusted, 2);
    assert_eq!(next.quick_note_hotkey, previous.quick_note_hotkey);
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

#[test]
fn fn_aliases_right_control_only_on_windows_and_linux_while_preserving_wire_identity() {
    let windows = HostProfiles::windows();
    let linux = HostProfiles::linux();
    let macos = HostProfiles::macos(false);
    let portable = PlatformProfile::portable();
    let android = HostProfiles::android(false);
    let ios = HostProfiles::ios();
    let harmony = HostProfiles::harmony();

    for fn_name in ["Fn", "Function", "fn"] {
        let fn_binding = combo(fn_name, &[]);
        assert_eq!(
            legacy_modifier_trigger(&fn_binding),
            Some(HotkeyTrigger::Fn)
        );
        assert_eq!(
            validate_skip_auto_style_hotkey_with_rules(&fn_binding, linux.shortcut_rules.as_ref()),
            Err("跳过自动风格快捷键不支持 Fn 或媒体键".into())
        );
        assert_eq!(
            validate_skip_auto_style_hotkey_with_rules(&fn_binding, macos.shortcut_rules.as_ref()),
            Err("跳过自动风格快捷键不支持 Fn 或媒体键".into())
        );
        assert_eq!(
            validate_skip_auto_style_hotkey_with_rules(
                &fn_binding,
                windows.shortcut_rules.as_ref()
            ),
            Err("Windows 跳过自动风格快捷键暂仅支持组合键".into())
        );

        for rc_name in [
            "RightControl",
            "ControlRight",
            "RightCtrl",
            "CtrlRight",
            "ctrl-right",
        ] {
            let rc_binding = combo(rc_name, &[]);
            assert_eq!(
                legacy_modifier_trigger(&rc_binding),
                Some(HotkeyTrigger::RightControl),
                "{rc_name}"
            );
            assert!(
                bindings_overlap(&fn_binding, &rc_binding, &windows),
                "{fn_name} vs {rc_name}"
            );
            assert!(
                bindings_overlap(&fn_binding, &rc_binding, &linux),
                "{fn_name} vs {rc_name}"
            );
            assert!(
                !bindings_overlap(&fn_binding, &rc_binding, &macos),
                "{fn_name} vs {rc_name}"
            );
            assert!(
                !bindings_overlap(&fn_binding, &rc_binding, &portable),
                "{fn_name} vs {rc_name}"
            );
            assert!(
                !bindings_overlap(&fn_binding, &rc_binding, &android),
                "{fn_name} vs {rc_name}"
            );
            assert!(
                !bindings_overlap(&fn_binding, &rc_binding, &ios),
                "{fn_name} vs {rc_name}"
            );
            assert!(
                !bindings_overlap(&fn_binding, &rc_binding, &harmony),
                "{fn_name} vs {rc_name}"
            );
            assert!(!bindings_overlap(
                &fn_binding,
                &combo("LeftControl", &[]),
                &windows
            ));
            assert!(!bindings_overlap(
                &fn_binding,
                &combo("LeftControl", &[]),
                &linux
            ));
        }
    }

    let mut prefs = UserPreferences {
        dictation_hotkey: combo("Fn", &[]),
        ..UserPreferences::default()
    };
    sync_dictation_hotkey_legacy_fields(&mut prefs);
    assert_eq!(prefs.hotkey.trigger, HotkeyTrigger::Fn);
    assert!(prefs.custom_combo_hotkey.is_none());

    let linux_skip = UserPreferences {
        dictation_hotkey: combo("Fn", &[]),
        skip_auto_style_hotkey: combo("ControlRight", &[]),
        ..UserPreferences::default_for_profile(&linux)
    };
    assert_eq!(
        reject_hotkey_collisions(&linux_skip, &linux),
        Err("跳过自动风格快捷键不能和其他快捷键相同".into())
    );
    let mac_skip = UserPreferences {
        dictation_hotkey: combo("Fn", &[]),
        skip_auto_style_hotkey: combo("ControlRight", &[]),
        ..UserPreferences::default_for_profile(&macos)
    };
    assert_eq!(reject_hotkey_collisions(&mac_skip, &macos), Ok(()));
}

#[test]
fn modifier_aliases_unify_without_merging_sides_or_unrelated_keys() {
    let windows = HostProfiles::windows();
    let linux = HostProfiles::linux();
    let macos = HostProfiles::macos(false);

    for (expected, aliases) in [
        (
            HotkeyTrigger::RightOption,
            &[
                "RightOption",
                "RightAlt",
                "AltRight",
                "OptionRight",
                "RightOpt",
                "OptRight",
            ][..],
        ),
        (
            HotkeyTrigger::LeftOption,
            &[
                "LeftOption",
                "LeftAlt",
                "AltLeft",
                "OptionLeft",
                "LeftOpt",
                "OptLeft",
            ][..],
        ),
        (
            HotkeyTrigger::RightControl,
            &["RightControl", "RightCtrl", "ControlRight", "CtrlRight"][..],
        ),
        (
            HotkeyTrigger::LeftControl,
            &["LeftControl", "LeftCtrl", "ControlLeft", "CtrlLeft"][..],
        ),
        (
            HotkeyTrigger::RightCommand,
            &[
                "RightCommand",
                "RightCmd",
                "RightSuper",
                "RightMeta",
                "RightOS",
                "RightWin",
                "CommandRight",
                "CmdRight",
                "SuperRight",
                "MetaRight",
                "OSRight",
                "WinRight",
            ][..],
        ),
        (
            HotkeyTrigger::LeftCommand,
            &[
                "LeftCommand",
                "LeftCmd",
                "LeftSuper",
                "LeftMeta",
                "LeftOS",
                "LeftWin",
                "CommandLeft",
                "CmdLeft",
                "SuperLeft",
                "MetaLeft",
                "OSLeft",
                "WinLeft",
            ][..],
        ),
    ] {
        let canonical = binding_from_legacy_trigger(expected);
        for alias in aliases {
            let candidate = combo(alias, &[]);
            assert_eq!(
                legacy_modifier_trigger(&candidate),
                Some(expected),
                "{alias}"
            );
            assert!(
                validate_shortcut_binding(&candidate, &linux).is_ok(),
                "{alias}"
            );
            assert!(
                bindings_overlap(&canonical, &candidate, &windows),
                "{alias}"
            );
            assert!(bindings_overlap(&canonical, &candidate, &linux), "{alias}");
            assert!(bindings_overlap(&canonical, &candidate, &macos), "{alias}");
            assert_eq!(
                reject_modifier_only_action_shortcut(&candidate),
                Err("该快捷键需要使用组合键或非修饰主键".into()),
                "{alias}"
            );
        }
    }

    for (profile, implicit_shift) in [(&windows, false), (&linux, true), (&macos, false)] {
        assert!(!bindings_overlap(
            &combo("ControlLeft", &[]),
            &combo("ControlRight", &[]),
            profile
        ));
        assert!(!bindings_overlap(
            &combo("AltLeft", &[]),
            &combo("AltRight", &[]),
            profile
        ));
        assert!(!bindings_overlap(
            &combo("MetaLeft", &[]),
            &combo("MetaRight", &[]),
            profile
        ));
        assert!(!bindings_overlap(
            &combo("LeftShift", &[]),
            &combo("RightShift", &[]),
            profile
        ));
        assert!(bindings_overlap(
            &combo(" shift ", &[]),
            &combo("ShiftLeft", &[]),
            profile
        ));
        assert!(bindings_overlap(
            &combo(" shift ", &[]),
            &combo("ShiftRight", &[]),
            profile
        ));
        assert_eq!(
            reject_bare_shift_dictation_shortcut(&combo(" shift ", &[])),
            Err("Shift 单键目前只能用于翻译快捷键".into())
        );
        assert!(validate_shortcut_binding(&combo(" shift ", &[]), profile).is_ok());

        assert!(bindings_overlap(
            &combo(" ", &["ctrl"]),
            &combo("Space", &["ctrl"]),
            profile
        ));
        assert!(!bindings_overlap(
            &combo("-", &["ctrl"]),
            &combo(" ", &["ctrl"]),
            profile
        ));
        // X11 and Fcitx canonicalize shifted symbols with their Shift bit.
        assert_eq!(
            bindings_overlap(&combo("-", &["ctrl"]), &combo("_", &["ctrl"]), profile),
            !implicit_shift
        );
        assert!(bindings_overlap(
            &combo("-", &["ctrl", "shift"]),
            &combo("_", &["ctrl", "shift"]),
            profile
        ));
        assert!(!bindings_overlap(
            &combo("-", &["ctrl"]),
            &combo("=", &["ctrl"]),
            profile
        ));
        // X11 and Fcitx canonicalize shifted symbols with their Shift bit.
        assert_eq!(
            bindings_overlap(&combo(";", &["ctrl"]), &combo(":", &["ctrl"]), profile),
            !implicit_shift
        );
        assert!(bindings_overlap(
            &combo(";", &["ctrl", "shift"]),
            &combo(":", &["ctrl", "shift"]),
            profile
        ));
        assert!(bindings_overlap(
            &combo("Enter", &["ctrl"]),
            &combo("Return", &["ctrl"]),
            profile
        ));
        assert!(bindings_overlap(
            &combo("Esc", &["ctrl"]),
            &combo("Escape", &["ctrl"]),
            profile
        ));
        assert!(bindings_overlap(
            &combo("Del", &["ctrl"]),
            &combo("Delete", &["ctrl"]),
            profile
        ));
        assert!(bindings_overlap(
            &combo("Up", &["ctrl"]),
            &combo("ArrowUp", &["ctrl"]),
            profile
        ));
        assert!(bindings_overlap(
            &combo("Down", &["ctrl"]),
            &combo("ArrowDown", &["ctrl"]),
            profile
        ));
        assert!(bindings_overlap(
            &combo("Left", &["ctrl"]),
            &combo("ArrowLeft", &["ctrl"]),
            profile
        ));
        assert!(bindings_overlap(
            &combo("Right", &["ctrl"]),
            &combo("ArrowRight", &["ctrl"]),
            profile
        ));
    }

    // Windows maps generic cmd/command to ctrl, while super/meta/win and side-specific cmd-* remain Super.
    assert!(bindings_overlap(
        &combo("D", &["cmd"]),
        &combo("D", &["ctrl"]),
        &windows
    ));
    assert!(!bindings_overlap(
        &combo("D", &["cmd"]),
        &combo("D", &["super"]),
        &windows
    ));
    assert!(!bindings_overlap(
        &combo("D", &["cmd-left"]),
        &combo("D", &["cmd"]),
        &windows
    ));
    assert!(bindings_overlap(
        &combo("D", &["cmd-left"]),
        &combo("D", &["super"]),
        &windows
    ));
    assert!(bindings_overlap(
        &combo("D", &["ctrl-left"]),
        &combo("D", &["cmd"]),
        &windows
    ));
    assert!(bindings_overlap(
        &combo("D", &["cmd-left"]),
        &combo("D", &["super-left"]),
        &windows
    ));
    assert!(!bindings_overlap(
        &combo("D", &["cmd-left"]),
        &combo("D", &["cmd-right"]),
        &windows
    ));

    for profile in [&linux, &macos] {
        assert!(!bindings_overlap(
            &combo("D", &["cmd"]),
            &combo("D", &["ctrl"]),
            profile
        ));
        assert!(bindings_overlap(
            &combo("D", &["cmd"]),
            &combo("D", &["super"]),
            profile
        ));
        assert!(bindings_overlap(
            &combo("D", &["cmd-left"]),
            &combo("D", &["cmd"]),
            profile
        ));
        assert!(!bindings_overlap(
            &combo("D", &["ctrl-left"]),
            &combo("D", &["cmd"]),
            profile
        ));
        assert!(bindings_overlap(
            &combo("D", &["cmd-left"]),
            &combo("D", &["super-left"]),
            profile
        ));
        assert!(!bindings_overlap(
            &combo("D", &["cmd-left"]),
            &combo("D", &["cmd-right"]),
            profile
        ));
    }
}

#[test]
fn slot_collisions_and_reconciliation_apply_platform_equivalence_with_legacy_messages() {
    let windows = with_legacy_panels(HostProfiles::windows());
    let linux = with_legacy_panels(HostProfiles::linux());
    let macos = HostProfiles::macos(false);

    type AssignShortcut = fn(&mut UserPreferences, ShortcutBinding);
    let cases: [(AssignShortcut, &str); 9] = [
        (
            |p, b| p.qa_hotkey = Some(b),
            "QA 快捷键不能和听写快捷键相同",
        ),
        (
            |p, b| p.translation_hotkey = b,
            "翻译快捷键不能和听写快捷键相同",
        ),
        (
            |p, b| p.quick_note_hotkey = Some(b),
            "速记快捷键不能和听写快捷键相同",
        ),
        (
            |p, b| p.switch_style_hotkey = Some(b),
            "切换风格快捷键不能和听写快捷键相同",
        ),
        (
            |p, b| p.open_app_hotkey = Some(b),
            "打开应用快捷键不能和听写快捷键相同",
        ),
        (
            |p, b| p.selection_polish_hotkey = Some(b),
            "选区润色快捷键不能和听写快捷键相同",
        ),
        (
            |p, b| p.coding_agent_voice_hotkey = Some(b),
            "Less Computer 快捷键不能和听写快捷键相同",
        ),
        (
            |p, b| p.coding_agent_panel_hotkey = Some(b),
            "Less Computer 快捷键不能和听写快捷键相同",
        ),
        (
            |p, b| p.coding_agent_quick_hotkey = Some(b),
            "Less Computer 快捷键不能和听写快捷键相同",
        ),
    ];
    for (set_slot, expected_msg) in cases {
        for profile in [&windows, &linux] {
            let mut prefs = minimal_preferences(profile);
            set_slot(&mut prefs, combo("ControlRight", &[]));
            assert_eq!(
                reject_hotkey_collisions(&prefs, profile),
                Err(expected_msg.into())
            );

            let previous = minimal_preferences(profile);
            let adjusted = reconcile_hotkey_collisions(&mut prefs, &previous, profile);
            assert_eq!(adjusted, 1);
            assert_eq!(reject_hotkey_collisions(&prefs, profile), Ok(()));
            assert_eq!(
                reconcile_hotkey_collisions(&mut prefs, &previous, profile),
                0
            );
        }
        let mut mac_prefs = minimal_preferences(&macos);
        set_slot(&mut mac_prefs, combo("ControlRight", &[]));
        assert_eq!(reject_hotkey_collisions(&mac_prefs, &macos), Ok(()));
    }

    let mut win_style = minimal_preferences(&windows);
    win_style.switch_style_hotkey = Some(combo("S", &["ctrl", "shift"]));
    win_style.style_pack_hotkeys.push(StylePackHotkey {
        pack_id: "market.demo".into(),
        binding: combo("S", &["cmd", "shift"]),
    });
    assert_eq!(
        reject_hotkey_collisions(&win_style, &windows),
        Err("风格快捷键不能和切换风格快捷键相同".into())
    );
    let mut linux_style = minimal_preferences(&linux);
    linux_style.switch_style_hotkey = Some(combo("S", &["ctrl", "shift"]));
    linux_style.style_pack_hotkeys.push(StylePackHotkey {
        pack_id: "market.demo".into(),
        binding: combo("S", &["cmd", "shift"]),
    });
    assert_eq!(reject_hotkey_collisions(&linux_style, &linux), Ok(()));
    let mut mac_style = minimal_preferences(&macos);
    mac_style.switch_style_hotkey = Some(combo("S", &["ctrl", "shift"]));
    mac_style.style_pack_hotkeys.push(StylePackHotkey {
        pack_id: "market.demo".into(),
        binding: combo("S", &["cmd", "shift"]),
    });
    assert_eq!(reject_hotkey_collisions(&mac_style, &macos), Ok(()));

    let mut style_rc = minimal_preferences(&linux);
    style_rc.style_pack_hotkeys.push(StylePackHotkey {
        pack_id: "market.demo".into(),
        binding: combo("ControlRight", &[]),
    });
    assert_eq!(
        reject_hotkey_collisions(&style_rc, &linux),
        Err("该快捷键需要使用组合键或非修饰主键".into())
    );
}

#[test]
fn coding_agent_panel_and_quick_hotkeys_enforce_collisions_admissions_and_retirement() {
    let windows = with_legacy_panels(HostProfiles::windows());
    let linux = with_legacy_panels(HostProfiles::linux());
    let macos = HostProfiles::macos(false);

    // Verify the stored Cmd+Shift+Enter alias on two simulated hosts with a panel.
    let mut win_panel_dictation = UserPreferences::default_for_profile(&windows);
    win_panel_dictation.dictation_hotkey = combo("Return", &["ctrl", "shift"]);
    assert_eq!(
        reject_hotkey_collisions(&win_panel_dictation, &windows),
        Err("Less Computer 快捷键不能和听写快捷键相同".into())
    );
    let previous = win_panel_dictation.clone();
    assert_eq!(
        reconcile_hotkey_collisions(&mut win_panel_dictation, &previous, &windows),
        1
    );
    assert!(win_panel_dictation.coding_agent_panel_hotkey.is_none());
    assert_eq!(
        reject_hotkey_collisions(&win_panel_dictation, &windows),
        Ok(())
    );

    let mut linux_ctrl_enter = UserPreferences::default_for_profile(&linux);
    linux_ctrl_enter.dictation_hotkey = combo("Return", &["ctrl", "shift"]);
    assert_eq!(reject_hotkey_collisions(&linux_ctrl_enter, &linux), Ok(()));
    linux_ctrl_enter.dictation_hotkey = combo("Return", &["super", "shift"]);
    assert_eq!(
        reject_hotkey_collisions(&linux_ctrl_enter, &linux),
        Err("Less Computer 快捷键不能和听写快捷键相同".into())
    );

    // Pairwise collisions among Less Computer keys, QuickNote, SelectionPolish, and StylePacks.
    let mut lc_pair = minimal_preferences(&linux);
    lc_pair.coding_agent_voice_hotkey = Some(combo("F8", &[]));
    lc_pair.coding_agent_panel_hotkey = Some(combo("F8", &[]));
    assert_eq!(
        reject_hotkey_collisions(&lc_pair, &linux),
        Err("两个 Less Computer 快捷键不能使用相同按键".into())
    );

    let mut panel_vs_quick = minimal_preferences(&linux);
    panel_vs_quick.coding_agent_panel_hotkey = Some(combo("F9", &[]));
    panel_vs_quick.coding_agent_quick_hotkey = Some(combo("F9", &[]));
    assert_eq!(
        reject_hotkey_collisions(&panel_vs_quick, &linux),
        Err("两个 Less Computer 快捷键不能使用相同按键".into())
    );

    let mut quick_note_vs_panel = minimal_preferences(&windows);
    quick_note_vs_panel.quick_note_hotkey = Some(combo("Enter", &["ctrl", "shift"]));
    quick_note_vs_panel.coding_agent_panel_hotkey = Some(combo("Enter", &["cmd", "shift"]));
    assert_eq!(
        reject_hotkey_collisions(&quick_note_vs_panel, &windows),
        Err("Less Computer 快捷键不能和速记快捷键相同".into())
    );
    let mut reconciled = quick_note_vs_panel.clone();
    assert_eq!(
        reconcile_hotkey_collisions(&mut reconciled, &quick_note_vs_panel, &windows),
        1
    );
    assert_eq!(
        reconciled.quick_note_hotkey,
        quick_note_vs_panel.quick_note_hotkey
    );
    assert!(reconciled.coding_agent_panel_hotkey.is_none());

    let mut selection_vs_quick = minimal_preferences(&linux);
    selection_vs_quick.selection_polish_hotkey = Some(combo("F10", &[]));
    selection_vs_quick.coding_agent_quick_hotkey = Some(combo("F10", &[]));
    assert_eq!(
        reject_hotkey_collisions(&selection_vs_quick, &linux),
        Err("Less Computer 快捷键不能和选区润色快捷键相同".into())
    );

    let mut style_vs_panel = minimal_preferences(&linux);
    style_vs_panel.coding_agent_panel_hotkey = Some(combo("K", &["ctrl", "shift"]));
    style_vs_panel.style_pack_hotkeys.push(StylePackHotkey {
        pack_id: "builtin.raw".into(),
        binding: combo("K", &["ctrl", "shift"]),
    });
    assert_eq!(
        reject_hotkey_collisions(&style_vs_panel, &linux),
        Err("风格快捷键不能和 Less Computer 快捷键相同".into())
    );
    let mut reconciled_style = style_vs_panel.clone();
    assert_eq!(
        reconcile_hotkey_collisions(&mut reconciled_style, &style_vs_panel, &linux),
        1
    );
    assert!(reconciled_style.coding_agent_panel_hotkey.is_some());
    assert!(reconciled_style.style_pack_hotkeys.is_empty());

    let mut style_vs_quick = minimal_preferences(&linux);
    style_vs_quick.coding_agent_quick_hotkey = Some(combo("L", &["ctrl", "shift"]));
    style_vs_quick.style_pack_hotkeys.push(StylePackHotkey {
        pack_id: "builtin.light".into(),
        binding: combo("L", &["ctrl", "shift"]),
    });
    assert_eq!(
        reject_hotkey_collisions(&style_vs_quick, &linux),
        Err("风格快捷键不能和 Less Computer 快捷键相同".into())
    );

    // Non-dictation admission restrictions apply to panel/quick on active hosts,
    // and are ignored without discarding saved values on retired macOS.
    for bad in [combo("D", &["cmd-left"]), combo("Mouse4", &["ctrl"])] {
        let mut active = minimal_preferences(&linux);
        active.coding_agent_panel_hotkey = Some(bad.clone());
        assert!(reject_hotkey_collisions(&active, &linux).is_err());

        let mut active_quick = minimal_preferences(&windows);
        active_quick.coding_agent_quick_hotkey = Some(bad.clone());
        assert!(reject_hotkey_collisions(&active_quick, &windows).is_err());

        let mut retired = minimal_preferences(&macos);
        retired.dictation_hotkey = combo("Enter", &["cmd", "shift"]);
        retired.coding_agent_panel_hotkey = Some(combo("Enter", &["cmd", "shift"]));
        retired.coding_agent_quick_hotkey = Some(bad);
        assert_eq!(reject_hotkey_collisions(&retired, &macos), Ok(()));
        let before = retired.clone();
        assert_eq!(
            reconcile_hotkey_collisions(&mut retired, &before, &macos),
            0
        );
        assert_prefs_eq(&retired, &before);
    }
}

#[test]
fn quick_note_and_style_pack_collisions_follow_priority_and_host_policy() {
    let linux = with_legacy_panels(HostProfiles::linux());
    let windows = with_legacy_panels(HostProfiles::windows());
    let macos = HostProfiles::macos(false);

    // Shifted punctuation implies Shift on Linux, not on Windows/macOS.
    let mut shifted_note = minimal_preferences(&linux);
    shifted_note.qa_hotkey = Some(combo(";", &["ctrl", "shift"]));
    shifted_note.quick_note_hotkey = Some(combo(":", &["ctrl"]));
    assert_eq!(
        reject_hotkey_collisions(&shifted_note, &linux),
        Err("速记快捷键不能和 QA 快捷键相同".into())
    );
    assert_eq!(reject_hotkey_collisions(&shifted_note, &windows), Ok(()));
    assert_eq!(reject_hotkey_collisions(&shifted_note, &macos), Ok(()));

    let mut reconciled = shifted_note.clone();
    assert_eq!(
        reconcile_hotkey_collisions(&mut reconciled, &shifted_note, &linux),
        1
    );
    assert_eq!(reconciled.qa_hotkey, shifted_note.qa_hotkey);
    assert!(reconciled.quick_note_hotkey.is_none());

    // QuickNote outranks SelectionPolish, SkipAutoStyle, and StylePack.
    let mut note_vs_style = minimal_preferences(&linux);
    note_vs_style.quick_note_hotkey = Some(combo("N", &["ctrl", "alt"]));
    note_vs_style.style_pack_hotkeys.push(StylePackHotkey {
        pack_id: "builtin.formal".into(),
        binding: combo("N", &["ctrl", "alt"]),
    });
    assert_eq!(
        reject_hotkey_collisions(&note_vs_style, &linux),
        Err("风格快捷键不能和速记快捷键相同".into())
    );
    let mut reconciled_style = note_vs_style.clone();
    assert_eq!(
        reconcile_hotkey_collisions(&mut reconciled_style, &note_vs_style, &linux),
        1
    );
    assert_eq!(
        reconciled_style.quick_note_hotkey,
        note_vs_style.quick_note_hotkey
    );
    assert!(reconciled_style.style_pack_hotkeys.is_empty());

    // Style-pack admission errors remain exact.
    let mut blank_pack = minimal_preferences(&linux);
    blank_pack.style_pack_hotkeys.push(StylePackHotkey {
        pack_id: "   ".into(),
        binding: combo("F8", &[]),
    });
    assert_eq!(
        reject_hotkey_collisions(&blank_pack, &linux),
        Err("风格快捷键必须选择一个风格包".into())
    );

    let mut duplicate_pack = minimal_preferences(&linux);
    duplicate_pack.style_pack_hotkeys = vec![
        StylePackHotkey {
            pack_id: "builtin.raw".into(),
            binding: combo("F8", &[]),
        },
        StylePackHotkey {
            pack_id: "builtin.raw".into(),
            binding: combo("F9", &[]),
        },
    ];
    assert_eq!(
        reject_hotkey_collisions(&duplicate_pack, &linux),
        Err("同一个风格包只能绑定一个快捷键".into())
    );

    let mut duplicate_key = minimal_preferences(&linux);
    duplicate_key.style_pack_hotkeys = vec![
        StylePackHotkey {
            pack_id: "builtin.raw".into(),
            binding: combo("F8", &[]),
        },
        StylePackHotkey {
            pack_id: "builtin.light".into(),
            binding: combo("F8", &[]),
        },
    ];
    assert_eq!(
        reject_hotkey_collisions(&duplicate_key, &linux),
        Err("两个风格快捷键不能使用相同按键".into())
    );
}

#[test]
fn reconciliation_translation_unassigns_when_default_shift_collides_and_is_idempotent() {
    let linux = HostProfiles::linux();

    // Dictation uses LeftShift; default translation (Shift) overlaps it too, so reconciliation
    // must settle on unassigned instead of looping on Shift.
    for dictation in [combo("LeftShift", &[]), combo("RightShift", &[])] {
        let previous = UserPreferences {
            dictation_hotkey: dictation,
            translation_hotkey: combo("Shift", &[]),
            ..minimal_preferences(&linux)
        };
        let mut next = previous.clone();
        assert_eq!(
            reject_hotkey_collisions(&next, &linux),
            Err("翻译快捷键不能和听写快捷键相同".into())
        );

        let first = reconcile_hotkey_collisions(&mut next, &previous, &linux);
        assert_eq!(first, 1);
        assert!(next.translation_hotkey.is_unassigned());
        assert_eq!(reject_hotkey_collisions(&next, &linux), Ok(()));

        let settled = next.clone();
        assert_eq!(reconcile_hotkey_collisions(&mut next, &previous, &linux), 0);
        assert_prefs_eq(&next, &settled);
    }

    // If previous explicitly disabled translation, restore unassigned rather than resurrecting Shift.
    let mut prev_disabled = minimal_preferences(&linux);
    prev_disabled.dictation_hotkey = combo("RightOption", &[]);
    prev_disabled.translation_hotkey = ShortcutBinding::unassigned();
    let mut colliding = prev_disabled.clone();
    colliding.translation_hotkey = combo("RightOption", &[]);
    assert_eq!(
        reconcile_hotkey_collisions(&mut colliding, &prev_disabled, &linux),
        1
    );
    assert!(colliding.translation_hotkey.is_unassigned());
    assert_eq!(
        reconcile_hotkey_collisions(&mut colliding, &prev_disabled, &linux),
        0
    );

    // When Shift is free, fallback default Shift is restored and cascades cleanly to lower slots.
    let mut prev_bad = minimal_preferences(&linux);
    prev_bad.dictation_hotkey = combo("RightOption", &[]);
    prev_bad.translation_hotkey = combo("RightOption", &[]);
    let mut cascade = prev_bad.clone();
    cascade.switch_style_hotkey = Some(combo("Shift", &[]));
    assert_eq!(
        reconcile_hotkey_collisions(&mut cascade, &prev_bad, &linux),
        2
    );
    assert_eq!(cascade.translation_hotkey, combo("Shift", &[]));
    assert!(cascade.switch_style_hotkey.is_none());
    assert_eq!(reject_hotkey_collisions(&cascade, &linux), Ok(()));
    assert_eq!(
        reconcile_hotkey_collisions(&mut cascade, &prev_bad, &linux),
        0
    );
}

#[test]
fn non_transitive_shift_and_side_modifier_collisions_are_caught_against_all_active_slots() {
    let linux = with_legacy_panels(HostProfiles::linux());

    // LeftShift and RightShift do not overlap each other, but bare Shift overlaps both.
    let mut prefs = minimal_preferences(&linux);
    prefs.dictation_hotkey = combo("LeftShift", &[]);
    prefs.translation_hotkey = ShortcutBinding::unassigned();
    prefs.qa_hotkey = Some(combo("RightShift", &[]));
    assert_eq!(reject_hotkey_collisions(&prefs, &linux), Ok(()));

    prefs.switch_style_hotkey = Some(combo("Shift", &[]));
    assert_eq!(
        reject_hotkey_collisions(&prefs, &linux),
        Err("切换风格快捷键不能和听写快捷键相同".into())
    );
    let previous = prefs.clone();
    assert_eq!(
        reconcile_hotkey_collisions(&mut prefs, &previous, &linux),
        1
    );
    assert_eq!(prefs.qa_hotkey, Some(combo("RightShift", &[])));
    assert!(prefs.switch_style_hotkey.is_none());
    assert_eq!(reject_hotkey_collisions(&prefs, &linux), Ok(()));
    assert_eq!(
        reconcile_hotkey_collisions(&mut prefs, &previous, &linux),
        0
    );

    // Side-specific dictation conflicts with generic combo in a non-dictation slot.
    let mut side_prefs = minimal_preferences(&linux);
    side_prefs.dictation_hotkey = combo("D", &["ctrl-left"]);
    side_prefs.quick_note_hotkey = Some(combo("D", &["ctrl"]));
    assert_eq!(
        reject_hotkey_collisions(&side_prefs, &linux),
        Err("速记快捷键不能和听写快捷键相同".into())
    );
}

#[test]
fn reconciliation_is_sound_and_idempotent_across_multi_slot_and_corrupt_previous_configs() {
    for profile in [
        with_legacy_panels(HostProfiles::windows()),
        with_legacy_panels(HostProfiles::linux()),
        {
            let mut mac = HostProfiles::macos(false);
            mac.hotkeys.supports_qa_hotkey = true;
            mac
        },
    ] {
        let mut corrupt_previous = UserPreferences::default_for_profile(&profile);
        corrupt_previous.dictation_hotkey = combo("F8", &[]);
        corrupt_previous.translation_hotkey = combo("F8", &[]);
        corrupt_previous.qa_hotkey = Some(combo("F8", &[]));
        corrupt_previous.quick_note_hotkey = Some(combo("Mouse4", &[]));
        corrupt_previous.selection_polish_hotkey = Some(ShortcutBinding::unassigned());
        corrupt_previous.coding_agent_panel_hotkey = Some(combo("D", &["cmd-left"]));
        corrupt_previous.skip_auto_style_hotkey = combo("LeftAlt", &[]);
        corrupt_previous.style_pack_hotkeys = vec![
            StylePackHotkey {
                pack_id: "".into(),
                binding: combo("F9", &[]),
            },
            StylePackHotkey {
                pack_id: "pack.a".into(),
                binding: combo("F8", &[]),
            },
        ];

        let mut next = corrupt_previous.clone();
        next.switch_style_hotkey = Some(combo("Shift", &[]));
        next.open_app_hotkey = Some(combo("F8", &[]));
        next.coding_agent_voice_hotkey = Some(combo("F8", &[]));
        next.coding_agent_quick_hotkey = Some(combo("F8", &[]));
        next.skip_auto_style_hotkey = combo("F8", &[]);
        next.style_pack_hotkeys = vec![
            StylePackHotkey {
                pack_id: "  ".into(),
                binding: combo("F10", &[]),
            },
            StylePackHotkey {
                pack_id: "pack.a".into(),
                binding: combo("F8", &[]),
            },
            StylePackHotkey {
                pack_id: "pack.b".into(),
                binding: combo("F11", &[]),
            },
            StylePackHotkey {
                pack_id: "pack.b".into(),
                binding: combo("F12", &[]),
            },
            StylePackHotkey {
                pack_id: "pack.c".into(),
                binding: combo("F11", &[]),
            },
        ];

        let adjusted = reconcile_hotkey_collisions(&mut next, &corrupt_previous, &profile);
        assert!(adjusted > 0);
        assert_eq!(reject_hotkey_collisions(&next, &profile), Ok(()));
        assert_eq!(next.translation_hotkey, combo("Shift", &[]));
        assert!(next.qa_hotkey.is_none());
        assert_eq!(
            next.switch_style_hotkey,
            corrupt_previous.switch_style_hotkey
        );
        assert_eq!(next.open_app_hotkey, corrupt_previous.open_app_hotkey);
        assert!(next.quick_note_hotkey.is_none());
        assert!(next.selection_polish_hotkey.is_none());
        assert_eq!(
            next.style_pack_hotkeys,
            vec![StylePackHotkey {
                pack_id: "pack.b".into(),
                binding: combo("F11", &[]),
            }]
        );
        if profile
            .shortcut_rules
            .rejects_single_modifier_skip_auto_style()
        {
            assert!(next.skip_auto_style_hotkey.is_unassigned());
        } else {
            assert_eq!(next.skip_auto_style_hotkey, combo("LeftAlt", &[]));
        }

        // Retired macOS coding keys stay untouched; active hosts restore valid previous or clear.
        if !profile.hotkeys.supports_less_computer_hotkeys {
            assert_eq!(
                next.coding_agent_panel_hotkey,
                corrupt_previous.coding_agent_panel_hotkey
            );
            assert_eq!(next.coding_agent_voice_hotkey, Some(combo("F8", &[])));
            assert_eq!(next.coding_agent_quick_hotkey, Some(combo("F8", &[])));
        } else {
            assert_eq!(
                next.coding_agent_voice_hotkey,
                corrupt_previous.coding_agent_voice_hotkey
            );
            assert!(next.coding_agent_panel_hotkey.is_none());
            assert!(next.coding_agent_quick_hotkey.is_none());
        }

        // Second reconciliation pass against both the corrupt previous and the settled state is a no-op.
        let settled = next.clone();
        assert_eq!(
            reconcile_hotkey_collisions(&mut next, &corrupt_previous, &profile),
            0
        );
        assert_prefs_eq(&next, &settled);
        assert_eq!(
            reconcile_hotkey_collisions(&mut next, &settled, &profile),
            0
        );
        assert_prefs_eq(&next, &settled);
    }
}

#[test]
fn shortcut_edits_preserve_unassigned_null_and_host_reset_semantics() {
    use ShortcutCommand::*;
    for profile in [
        HostProfiles::windows(),
        HostProfiles::macos(false),
        HostProfiles::linux(),
    ] {
        let prefs = UserPreferences::default_for_profile(&profile);
        assert_eq!(Record.reset_binding(&prefs, &profile), None);
        let previous = prefs.dictation_hotkey.clone();
        for (command, pointer, explicit_empty) in [
            (Record, "/dictationHotkey", true),
            (Translation, "/translationHotkey", true),
            (SkipAutoStyle, "/skipAutoStyleHotkey", true),
            (QuickNote, "/quickNoteHotkey", false),
            (Selection, "/selectionPolishHotkey", false),
            (SwitchStyle, "/switchStyleHotkey", false),
            (OpenApp, "/openAppHotkey", false),
        ] {
            let patch = command.edit(&prefs, &profile, None).unwrap();
            assert_eq!(patch.len(), 1);
            if explicit_empty {
                assert_eq!(
                    patch[pointer],
                    serde_json::json!({"primary":"","modifiers":[]})
                );
            } else {
                assert!(patch[pointer].is_null());
            }
            let disabled =
                crate::settings::patch::patch_preferences(&prefs, &patch, &profile).unwrap();
            assert!(command.binding(&disabled).is_none());
            if command == Record {
                assert_eq!(
                    Record.reset_binding(&disabled, &profile),
                    Some(previous.clone())
                );
            }
        }
    }
}

#[test]
fn shortcut_capture_maps_side_keys_only_for_supported_gestures() {
    use crate::DesktopPlatform::*;
    use ShortcutCommand::*;
    let shift = vec!["shift-right".to_owned()];
    assert_eq!(
        Record.modifier_binding(false, shift.clone()),
        Some(combo("RightShift", &[]))
    );
    assert_eq!(
        Translation.modifier_binding(false, shift),
        Some(combo("Shift", &[]))
    );
    let sides = vec!["ctrl-right".to_owned(), "alt-left".to_owned()];
    assert_eq!(
        Record.modifier_binding(false, sides.clone()),
        Some(combo("ModifierChord", &["ctrl-right", "alt-left"]))
    );
    assert_eq!(QuickNote.modifier_binding(false, sides.clone()), None);
    assert_eq!(Record.modifier_binding(true, sides), Some(combo("Fn", &[])));
    assert!(Record.capture_sides(MacOs, "A"));
    assert!(!Record.capture_sides(Linux, "A"));
    assert!(!Record.capture_sides(Windows, "Mouse4"));
    assert!(!QuickNote.capture_sides(Windows, "A"));
}

#[test]
fn shortcut_edits_reject_unavailable_combinations_and_conflicts_without_mutating_preferences() {
    use ShortcutCommand::*;
    let windows = HostProfiles::windows();
    let mut prefs = minimal_preferences(&windows);
    prefs.dictation_hotkey = combo("F9", &[]);
    let original = prefs.clone();
    assert_eq!(
        SkipAutoStyle.edit(&prefs, &windows, Some(combo("LeftOption", &[]))),
        Err(ShortcutEditError::SkipComboRequired)
    );
    for (command, candidate) in [
        (Record, combo("Shift", &[])),
        (QuickNote, combo("F9", &[])),
        (OpenApp, combo("RightCommand", &[])),
        (Translation, combo("D", &["ctrl-left"])),
        (StylePack("work".into()), combo("Mouse4", &[])),
    ] {
        assert!(matches!(
            command.edit(&prefs, &windows, Some(candidate)),
            Err(ShortcutEditError::Rejected(_))
        ));
    }
    assert!(SkipAutoStyle
        .edit(&prefs, &windows, Some(combo("D", &["ctrl"])))
        .is_ok());
    let mac = HostProfiles::macos(false);
    assert!(SkipAutoStyle
        .edit(&prefs, &mac, Some(combo("LeftOption", &[])))
        .is_ok());
    assert_prefs_eq(&prefs, &original);
}

#[test]
fn shortcut_edits_preserve_style_order_when_replacing_and_removing_a_pack() {
    use crate::DesktopPlatform::*;
    use ShortcutCommand::*;
    let profile = HostProfiles::macos(false);
    let mut prefs = minimal_preferences(&profile);
    let entry = |id: &str, key: &str| StylePackHotkey {
        pack_id: id.to_owned(),
        binding: combo(key, &[]),
    };
    prefs.style_pack_hotkeys = vec![entry("a", "F1"), entry("b", "F2"), entry("a", "F3")];
    let a = StylePack("a".into());
    let patch = a.edit(&prefs, &profile, Some(combo("F4", &[]))).unwrap();
    let updated = crate::settings::patch::patch_preferences(&prefs, &patch, &profile).unwrap();
    assert_eq!(
        updated.style_pack_hotkeys,
        [entry("a", "F4"), entry("b", "F2")]
    );
    let patch = a.edit(&updated, &profile, None).unwrap();
    let remaining = crate::settings::patch::patch_preferences(&updated, &patch, &profile).unwrap();
    assert_eq!(remaining.style_pack_hotkeys, [entry("b", "F2")]);
    assert!(!ShortcutCommand::available(&remaining, Linux).contains(&SkipAutoStyle));
    assert!(ShortcutCommand::available(&remaining, MacOs).contains(&SkipAutoStyle));
    assert_eq!(
        ShortcutCommand::available(&remaining, Windows).last(),
        Some(&StylePack("b".into()))
    );
}
