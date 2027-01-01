//! A non-native Host proves that public compatibility facades delegate policy.
use openless_core::{
    app_catalog::{AppCatalog, CatalogClient},
    app_style_routing::InputApp,
    errors::BackendErrorCode,
    input_scene::{ApplicationCategory, ApplicationRule, OutputPolicy},
    platform_policy::{self, PlatformPolicy},
    settings::WindowsKeyboardRuntimeTarget,
    shared_types::{MacosNewlineMode, UserPreferences},
};
use std::sync::Arc;

struct SyntheticHost;
static RULE: ApplicationRule = ApplicationRule {
    id: "synthetic",
    name: "Synthetic",
    category: ApplicationCategory::Writing,
    purpose: "Host supplied scene",
    output_policy: OutputPolicy::SelectedStyle,
    browser: None,
    macos_bundle_ids: &[],
    windows_executable_stems: &[],
    aliases: &["Example"],
    matching_words: &[],
};
impl PlatformPolicy for SyntheticHost {
    fn application_rules(&self) -> &'static [ApplicationRule] {
        std::slice::from_ref(&RULE)
    }
    fn recognize(&self, app: &InputApp) -> Option<&'static ApplicationRule> {
        (app.id == "opaque-target").then_some(&RULE)
    }
    fn catalog_matches(&self, client: &CatalogClient, app: &InputApp) -> bool {
        app.id == "opaque-target" && client.id == "vscode"
    }
    fn insertion_newline(&self, _: MacosNewlineMode, _: Option<&str>) -> MacosNewlineMode {
        MacosNewlineMode::LineFeed
    }
    fn keyboard_target(&self, prefs: &UserPreferences) -> WindowsKeyboardRuntimeTarget {
        WindowsKeyboardRuntimeTarget {
            tsf_selected: false,
            openless_language_profile_enabled: prefs.show_capsule,
        }
    }
}
#[test]
fn native_names_do_not_override_injected_decisions() {
    assert!(platform_policy::install(Arc::new(SyntheticHost)).is_ok());
    assert!(platform_policy::install(Arc::new(SyntheticHost)).is_err());
    let first = openless_host_profiles::platform_policy::install().unwrap_err();
    let repeated = openless_host_profiles::platform_policy::install().unwrap_err();
    assert_eq!(first.code, BackendErrorCode::InvalidState);
    assert_eq!(first, repeated);
    let app = InputApp {
        id: "opaque-target".into(),
        name: "Renamed".into(),
    };
    assert_eq!(
        openless_core::input_scene::recognize(&app).unwrap().id,
        "synthetic"
    );
    assert!(openless_core::input_scene::recognize(
        &InputApp::macos("com.apple.Safari", None).unwrap()
    )
    .is_none());
    assert_eq!(
        openless_core::input_scene::named_rule(" Example ")
            .unwrap()
            .id,
        "synthetic"
    );
    let catalog: AppCatalog =
        serde_json::from_str(include_str!("fixtures/app-catalog.json")).unwrap();
    assert_eq!(catalog.client_for(&app).unwrap().id, "vscode");
    assert!(catalog
        .client_for(&InputApp::macos("com.microsoft.VSCode", None).unwrap())
        .is_none());
    assert_eq!(
        openless_core::settings::resolve_macos_newline_mode(MacosNewlineMode::Auto, Some("Chat")),
        MacosNewlineMode::LineFeed
    );
    let prefs = UserPreferences {
        show_capsule: false,
        ..Default::default()
    };
    assert!(!WindowsKeyboardRuntimeTarget::from(&prefs).openless_language_profile_enabled);
    let next = UserPreferences {
        show_capsule: true,
        ..prefs.clone()
    };
    let plan = openless_core::SettingsEffectPlan::between(
        &prefs,
        &next,
        &openless_core::PlatformProfile::portable(),
    );
    let effect = plan.windows_keyboard.unwrap();
    assert!(!effect.previous.openless_language_profile_enabled);
    assert!(effect.next.openless_language_profile_enabled);
}
