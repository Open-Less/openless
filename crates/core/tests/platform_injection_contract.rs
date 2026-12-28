use openless_host_profiles as host_profiles;
use host_profiles::HostProfileFactories as _;
use openless_core::shared_types::{HotkeyBinding, HotkeyStatus};
use openless_core::{
    ActivityStore, BackendConfig, PlatformProfile, PreferencesStore, UserPreferences,
};
use std::path::PathBuf;

struct Directory(PathBuf);
impl Directory {
    fn new() -> Self {
        openless_adapters_storage::filesystem::install();
        let path = std::env::temp_dir().join(format!(
            "openless-platform-injection-{}",
            uuid::Uuid::new_v4()
        ));
        std::fs::create_dir_all(&path).unwrap();
        Self(path)
    }
}
impl Drop for Directory {
    fn drop(&mut self) {
        let _ = std::fs::remove_dir_all(&self.0);
    }
}
fn profiles() -> [PlatformProfile; 7] {
    [
        PlatformProfile::macos(false),
        PlatformProfile::macos(true),
        PlatformProfile::windows(),
        PlatformProfile::linux(),
        PlatformProfile::android(true),
        PlatformProfile::ios(),
        PlatformProfile::harmony(),
    ]
}

#[test]
fn explicit_profile_controls_configuration_and_runtime_defaults_on_any_build_machine() {
    for profile in profiles() {
        let directory = Directory::new();
        // Even the file's name and location are supplied by the caller, not inferred by Core.
        let path = directory.0.join("host-selected-preferences.json");
        let defaults = UserPreferences::default_for_profile(&profile);
        let store = PreferencesStore::open(&path, &profile).unwrap();
        assert_eq!(store.get().hotkey, defaults.hotkey);
        assert_eq!(
            store.get().active_asr_provider,
            defaults.active_asr_provider
        );
        assert_eq!(
            store.get().skip_auto_style_hotkey,
            defaults.skip_auto_style_hotkey
        );
        assert_eq!(
            HotkeyBinding::default_for_profile(&profile),
            defaults.hotkey
        );
        assert_eq!(
            HotkeyStatus::for_profile(&profile).adapter,
            profile.hotkeys.capability.adapter
        );
        assert_eq!(
            PreferencesStore::in_memory(&profile).get().hotkey,
            defaults.hotkey
        );
        assert_eq!(
            PreferencesStore::fallback(&path, &profile).get().hotkey,
            defaults.hotkey
        );
        let mut saved = store.get();
        saved.active_asr_provider = "preserved-custom-provider".into();
        saved.microphone_device_name = "preserved microphone".into();
        saved.windows_sendinput_newline_mode =
            openless_core::shared_types::WindowsSendInputNewlineMode::ShiftEnter;
        store.set(saved.clone()).unwrap();
        let wire = openless_core::store::file_document_bytes(&path, "preferences.json").unwrap();
        let reopened = PreferencesStore::open(&path, &profile).unwrap();
        let restored = reopened.get();
        assert_eq!(restored.active_asr_provider, saved.active_asr_provider);
        assert_eq!(
            restored.microphone_device_name,
            saved.microphone_device_name
        );
        assert_eq!(
            restored.windows_sendinput_newline_mode,
            saved.windows_sendinput_newline_mode
        );
        assert_eq!(restored.hotkey, saved.hotkey);
        assert_eq!(
            UserPreferences::decode_with_profile(&wire, &profile)
                .unwrap()
                .hotkey,
            saved.hotkey
        );
        assert_eq!(
            reopened.platform_profile().local_asr_storage_namespace,
            profile.local_asr_storage_namespace
        );
        assert!(!directory.0.join("preferences.json").exists());
    }
}

#[test]
fn activity_file_policy_is_injected_including_windows_legacy_bucket_isolation() {
    let directory = Directory::new();
    for profile in [PlatformProfile::linux(), PlatformProfile::windows()] {
        let activity = ActivityStore::at_data_dir(&directory.0, &profile).unwrap();
        activity
            .bump_app("2026-01-01", Some("fixture app"))
            .unwrap();
        assert!(openless_core::store::document_json(
            &directory.0,
            &profile.activity_apps_file
        )
        .is_some());
        assert_eq!(
            activity.app_counts("2026").unwrap(),
            vec![("fixture app".into(), 1)]
        );
    }
    // A Windows profile never consumes the legacy generic bucket, regardless of compiler target.
    assert_ne!(
        PlatformProfile::linux().activity_apps_file,
        PlatformProfile::windows().activity_apps_file
    );
}

#[test]
fn context_free_backend_is_data_only_not_a_disguised_native_host() {
    let config = BackendConfig::default();
    assert_eq!(config.platform_capabilities().platform, "unknown");
    assert!(!config.platform_capabilities().supports_desktop_hotkey);
    assert!(!config.platform_capabilities().supports_local_asr);
    assert_eq!(
        HotkeyStatus::default().adapter,
        openless_core::shared_types::HotkeyAdapterKind::Unavailable
    );
}
