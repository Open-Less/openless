//! Frozen from the original input_scene table at cd9ad02b, not generated from
//! the extracted Host policy. Retain identity, discovery and guidance semantics.
use openless_host_profiles::platform_policy as host_policy;
use openless_core::{app_style_routing::InputApp, platform_policy::PlatformPolicy};

#[test]
fn extracted_application_rules_preserve_the_complete_legacy_table_and_exact_matching() {
    let host = host_policy::HostPlatformPolicy;
    let rows: Vec<_> = host.application_rules().iter().map(|r| serde_json::json!({
        "id": r.id, "name": r.name, "category": r.category, "purpose": r.purpose,
        "outputPolicy": r.output_policy, "browser": r.browser,
        "macosBundleIds": r.macos_bundle_ids, "windowsExecutableStems": r.windows_executable_stems,
        "aliases": r.aliases, "matchingWords": r.matching_words,
    })).collect();
    let frozen: serde_json::Value =
        serde_json::from_str(include_str!("fixtures/application-rules-v1.json")).unwrap();
    assert_eq!(serde_json::json!(rows), frozen);
    for rule in host.application_rules() {
        for bundle in rule.macos_bundle_ids {
            let app = InputApp::macos(&bundle.to_ascii_uppercase(), Some("Renamed")).unwrap();
            assert_eq!(host.recognize(&app).unwrap().id, rule.id);
        }
        for stem in rule.windows_executable_stems {
            let app = InputApp {
                id: "windows:opaque-path".into(),
                name: stem.to_ascii_uppercase(),
            };
            assert_eq!(host.recognize(&app).unwrap().id, rule.id);
            assert!(host
                .recognize(&InputApp {
                    name: format!("{stem} helper"),
                    ..app
                })
                .is_none());
        }
        assert!(host
            .recognize(&InputApp {
                id: "unknown:id".into(),
                name: rule.name.into()
            })
            .is_none());
    }
}

#[test]
fn insertion_and_keyboard_policies_preserve_legacy_decisions() {
    use openless_core::shared_types::{
        MacosNewlineMode as M, UserPreferences, WindowsInsertionMode as W,
    };
    let host = host_policy::HostPlatformPolicy;
    for bundle in [
        "com.apple.terminal",
        "com.googlecode.iterm2",
        "dev.warp.warp",
        "com.github.wez.wezterm",
        "io.alacritty",
        "org.alacritty",
        "net.kovidgoyal.kitty",
        "co.zeit.hyper",
        "org.tabby",
        "com.tabby",
        "com.mitchellh.ghostty",
    ] {
        for label in [
            bundle.to_owned(),
            format!("Renamed ({}.Dev)", bundle.to_ascii_uppercase()),
        ] {
            assert_eq!(host.insertion_newline(M::Auto, Some(&label)), M::LineFeed);
            for configured in [M::LineFeed, M::ShiftReturn, M::Return] {
                assert_eq!(host.insertion_newline(configured, Some(&label)), configured);
            }
        }
    }
    assert_eq!(host.insertion_newline(M::Auto, None), M::ShiftReturn);
    assert_eq!(
        host.insertion_newline(M::Auto, Some("Chat")),
        M::ShiftReturn
    );
    for mode in [W::Tsf, W::SendInput, W::Paste] {
        for show in [false, true] {
            let prefs = UserPreferences {
                windows_insertion_mode: mode,
                windows_show_openless_in_keyboard_list: show,
                ..Default::default()
            };
            assert_eq!(
                host.keyboard_target(&prefs)
                    .openless_language_profile_enabled,
                mode == W::Tsf || show
            );
        }
    }
}

#[test]
fn explicit_host_bootstrap_claims_the_core_policy_once() {
    use openless_core::{input_scene, settings, shared_types::MacosNewlineMode};

    let safari = InputApp::macos("com.apple.Safari", None).unwrap();
    assert!(input_scene::recognize(&safari).is_none());

    std::thread::scope(|scope| {
        let first = scope.spawn(host_policy::install);
        let second = scope.spawn(host_policy::install);
        first.join().unwrap().unwrap();
        second.join().unwrap().unwrap();
    });
    host_policy::install().unwrap();

    assert_eq!(input_scene::recognize(&safari).unwrap().id, "safari");
    assert_eq!(
        settings::resolve_macos_newline_mode(MacosNewlineMode::Auto, Some("com.apple.Terminal")),
        MacosNewlineMode::LineFeed
    );
}
