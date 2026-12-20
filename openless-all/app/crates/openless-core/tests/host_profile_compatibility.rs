//! Frozen from the pre-extraction factories at ab51cb17 (not from the new Hosts).
//! Order: macOS release/dev, Windows, Linux, Android without/with local ASR, iOS, Harmony.
#[path = "../../openless-platform-profile/src/lib.rs"]
mod host_profiles;
use host_profiles::HostProfiles as P;

#[test]
fn host_profiles_preserve_legacy_policies_and_enable_desktop_ask() {
    let rows = [
        P::macos(false),
        P::macos(true),
        P::windows(),
        P::linux(),
        P::android(false),
        P::android(true),
        P::ios(),
        P::harmony(),
    ];
    let values: Vec<_> = rows
        .into_iter()
        .map(|p| {
            let h = p.hotkeys;
            let r = p.shortcut_rules;
            serde_json::json!({
                "capabilities": p.capabilities,
                "fallback": p.supports_sherpa_fallback,
                "provider": p.default_asr_provider,
                "activityFile": p.activity_apps_file,
                "bundleLabel": p.front_app_label_has_bundle_id,
                "catalogEnricher": p.app_catalog_enricher.is_some(),
                "namespace": p.local_asr_storage_namespace,
                "deprecatedKeys": p.deprecated_preference_keys,
                "hotkeys": {
                    "capability": h.capability,
                    "legacyTrigger": h.default_legacy_trigger,
                    "selection": h.default_selection_polish_hotkey,
                    "skipStyle": h.default_skip_auto_style_hotkey,
                    "qa": h.supports_qa_hotkey,
                    "nativeRelease": h.fn_auto_toggle_uses_native_release_arbitration,
                    "tapGrace": h.fn_tap_needs_grace,
                    "migrateControl": h.migrate_legacy_default_right_control_on_empty_selection,
                },
                "rules": {
                    "cmdToCtrl": r.cmd_maps_to_ctrl(),
                    "dictationTrigger": r.supports_trigger("MacDictationKey"),
                    "rejectSingleModifier": r.rejects_single_modifier_skip_auto_style(),
                    "legacyFn": r.legacy_fn_key_code(),
                    "cmdLabel": r.cmd_display_label(),
                    "altLabel": r.alt_display_label(),
                    "appModifiers": r.app_shortcut_modifiers(),
                }
            })
        })
        .collect();
    let mut baseline: serde_json::Value =
        serde_json::from_str(include_str!("fixtures/host-profiles-v1.json")).unwrap();
    // The new desktop supports the Ask shortcut on both Mac profiles and Windows.
    for profile in &mut baseline.as_array_mut().unwrap()[..3] {
        profile["hotkeys"]["qa"] = true.into();
    }
    assert_eq!(serde_json::json!(values), baseline);
}

#[test]
fn native_trigger_validation_is_host_defined_not_a_core_platform_switch() {
    use openless_core::{PlatformProfile, ShortcutBinding, ShortcutPlatformRules};
    #[derive(Debug)]
    struct Rules;
    impl ShortcutPlatformRules for Rules {
        fn supports_trigger(&self, trigger: &str) -> bool {
            trigger == "HostVoiceKey"
        }
        fn cmd_maps_to_ctrl(&self) -> bool {
            false
        }
        fn rejects_single_modifier_skip_auto_style(&self) -> bool {
            false
        }
        fn legacy_fn_key_code(&self) -> &'static str {
            "Fn"
        }
        fn cmd_display_label(&self) -> &'static str {
            "Super"
        }
        fn alt_display_label(&self) -> &'static str {
            "Alt"
        }
        fn app_shortcut_modifiers(&self) -> Vec<String> {
            vec![]
        }
    }
    let binding = ShortcutBinding {
        primary: "HostVoiceKey".into(),
        modifiers: vec![],
    };
    let mut profile = PlatformProfile::portable();
    assert!(openless_core::validate_shortcut_binding(&binding, &profile).is_err());
    profile.shortcut_rules = std::sync::Arc::new(Rules);
    assert!(openless_core::validate_shortcut_binding(&binding, &profile).is_ok());
    let modified = ShortcutBinding {
        modifiers: vec!["ctrl".into()],
        ..binding
    };
    assert!(openless_core::validate_shortcut_binding(&modified, &profile).is_err());
}
