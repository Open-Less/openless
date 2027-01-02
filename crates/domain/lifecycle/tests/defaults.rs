use openless_dictation_contract::{Key, Side};
use openless_domain_lifecycle::{CaptureTarget, CollisionPolicy, Platform, SettingsEffectPlan};
use openless_lifecycle_contract::*;
use openless_providers_contract::{Pipeline, ProviderConfiguration};
use openless_values::{LanguageTag, OperationId, Revision};

#[test]
fn first_launch_uses_supported_physical_hotkeys_and_the_selected_language() {
    for (platform, primary) in [
        (Platform::MacOs, Key::Named("Fn".into())),
        (Platform::Windows, Key::Alt(Side::Right)),
        (Platform::Linux, Key::Alt(Side::Right)),
    ] {
        let defaults = platform.default_preferences(LanguageTag("ja".into()));
        assert_eq!(defaults.language.0, "ja");
        assert_eq!(defaults.onboarding, Onboarding::Welcome);
        let settings = &defaults.capture;
        assert_eq!(
            settings
                .shortcuts
                .iter()
                .find(|(action, _)| *action == HotkeyAction::Dictation)
                .unwrap()
                .1
                .chord,
            [primary]
        );
        let target = CaptureTarget {
            shortcuts: settings.shortcuts.clone(),
            providers: ProviderConfiguration {
                revision: Revision(1),
                pipeline: Pipeline::Traditional,
                local_asr_backup: false,
                channels: vec![],
            },
        };
        let saved = SavedPreferences {
            settings: defaults.clone(),
            revision: Revision(1),
        };
        SettingsEffectPlan::propose(
            platform,
            OperationId(7),
            &saved,
            Revision(1),
            defaults,
            CollisionPolicy::Reject,
        )
        .unwrap()
        .with_capture(target.clone(), target)
        .unwrap();
    }
}
