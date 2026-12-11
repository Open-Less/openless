//! Installation namespaces are fixed in the binary, independent of launch environment.
#[path = "../../../app/hosts/profiles/mod.rs"]
mod host_profiles;
use host_profiles::HostProfileFactories as _;
pub(crate) const DIRECTORY: &str = env!("OPENLESS_BUILD_DIRECTORY");
pub(crate) const BUNDLE_ID: &str = env!("OPENLESS_BUILD_BUNDLE_ID");
pub(crate) const SIWC_SERVICE: &str = concat!(env!("OPENLESS_BUILD_BUNDLE_ID"), ".siwc");

/// Legacy engines remain in the user's channels file, disabled by macOS host policy.
pub(crate) const RETIRED_ASR_PROVIDERS: &[&str] = &[
    "local-qwen3",
    "local-qwen3-mlx",
    "local-qwen3-c",
    "local-whisper",
    "apple-whisper",
];

pub(crate) fn is_retired_asr_provider(provider: &str) -> bool {
    openless_core::credentials::is_retired_asr_provider(provider, RETIRED_ASR_PROVIDERS)
}

// Keep native window, shortcut and request gates aligned with the build marker.
pub(crate) fn ask_anything_available() -> bool {
    ask_anything_available_for_version(
        env!("CARGO_PKG_VERSION_PRE"),
        env!("CARGO_PKG_VERSION")
            .split_once('+')
            .map_or("", |(_, build)| build),
    )
}

pub(crate) fn ask_anything_available_for_version(prerelease: &str, build: &str) -> bool {
    !prerelease.to_ascii_lowercase().contains("noask")
        && !build.to_ascii_lowercase().contains("noask")
}

pub(crate) fn platform_capabilities() -> openless_core::PlatformCapabilities {
    platform_profile().capabilities
}

pub(crate) fn platform_profile() -> openless_core::PlatformProfile {
    let mut profile = openless_core::PlatformProfile::macos(false);
    profile.local_asr_storage_namespace = DIRECTORY.into();
    profile
}

#[cfg(test)]
mod tests {
    #[test]
    fn compiled_installation_and_login_namespaces_follow_the_build() {
        let bundle = option_env!("OPENLESS_BUNDLE_ID").unwrap_or("com.openless.app");
        let directory = option_env!("OPENLESS_APP_DIR_NAME").unwrap_or("OpenLess");
        assert_eq!(super::BUNDLE_ID, bundle);
        assert_eq!(super::DIRECTORY, directory);
        assert_eq!(super::SIWC_SERVICE, format!("{bundle}.siwc"));
        assert_eq!(super::platform_profile().local_asr_storage_namespace, directory);
        assert_eq!(env!("OPENLESS_BUILD_LEGACY_DIR") == ".openless", bundle == "com.openless.app");
    }

    #[test]
    fn shipped_profile_can_use_left_control_without_clearing_retired_bindings() {
        let profile = super::platform_profile();
        let mut prefs = openless_core::UserPreferences::default_for_profile(&profile);
        let left = openless_core::binding_from_legacy_trigger(openless_core::shared_types::HotkeyTrigger::LeftControl);
        prefs.dictation_hotkey = left.clone();
        assert_eq!(prefs.coding_agent_voice_hotkey.as_ref(), Some(&left));
        assert_eq!(openless_core::reject_hotkey_collisions(&prefs, &profile), Ok(()));
        let previous = prefs.clone();
        assert_eq!(openless_core::reconcile_hotkey_collisions(&mut prefs, &previous, &profile), 0);
        assert_eq!(prefs.coding_agent_voice_hotkey.as_ref(), Some(&left));
    }

    #[test]
    fn ask_anything_follows_noask_build_marker() {
        for (prerelease, build) in [
            ("dev.noask.1", ""),
            ("dev.NoAsk.1", ""),
            ("Beta.2", "build.noask.20261123"),
            ("", "NOASK"),
        ] {
            assert!(
                !super::ask_anything_available_for_version(prerelease, build),
                "expected noask marker to disable Ask for ({prerelease:?}, {build:?})"
            );
        }
        for (prerelease, build) in [
            ("", ""),
            ("Dev.1", ""),
            ("dev.1", ""),
            ("Beta.2", "build.20261123"),
        ] {
            assert!(
                super::ask_anything_available_for_version(prerelease, build),
                "expected Ask to be enabled for ({prerelease:?}, {build:?})"
            );
        }
    }
}
