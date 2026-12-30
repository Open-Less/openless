//! Step 3 contracts exercised through the same public boundary on every host.
//! Keep profile selection explicit and constructors compatible with the iOS patch.
#[path = "../../../hosts/profiles/mod.rs"]
mod host_profiles;
use host_profiles::HostProfileFactories as _;
use std::{collections::BTreeMap, path::PathBuf, sync::Arc};

use openless_core::preference_patch::{patch_preferences_with_profile, update_fields_with_profile};
use openless_core::{
    BackendConfig, BackendDependencies, BackendError, BackendErrorCode, BackendEventKind,
    BackendRepositories, InMemoryCredentialStore, NoopSettingsRuntime, OpenLessBackend,
    PlatformProfile, PreferenceExtensionSpec, PreferencesStore, SettingsUpdateOptions,
    SettingsUpdateOutcome, UserPreferences,
};
use serde::Deserialize;
use serde_json::{json, Value};

struct Directory(PathBuf);

impl Directory {
    fn new() -> Self {
        let path = std::env::temp_dir().join(format!("openless-profile-{}", uuid::Uuid::new_v4()));
        std::fs::create_dir_all(&path).unwrap();
        Self(path)
    }

    fn preferences(&self) -> PathBuf {
        self.0.join("preferences.json")
    }

    fn write(&self, value: &Value) {
        self.write_bytes(&serde_json::to_vec(value).unwrap());
    }

    fn write_bytes(&self, bytes: &[u8]) {
        if self.preferences().exists() {
            std::fs::write(self.preferences(), bytes).unwrap();
            return;
        }
        openless_core::store::write_document_payload(&self.0, "preferences.json", bytes).unwrap()
    }

    fn read_bytes(&self) -> Vec<u8> {
        openless_core::store::debug_document_bytes(&self.0, "preferences.json")
            .unwrap_or_else(|| std::fs::read(self.preferences()).unwrap_or_default())
    }

    fn read(&self) -> Value {
        serde_json::from_slice(&self.read_bytes()).unwrap()
    }

    fn corrupt_backups(&self) -> Vec<PathBuf> {
        std::fs::read_dir(&self.0)
            .unwrap()
            .map(Result::unwrap)
            .filter(|entry| {
                entry
                    .file_name()
                    .to_string_lossy()
                    .starts_with("preferences.corrupt-")
            })
            .map(|entry| entry.path())
            .collect()
    }
}

impl Drop for Directory {
    fn drop(&mut self) {
        let _ = std::fs::remove_dir_all(&self.0);
    }
}

// Eight variants of the six platform families, including both capability/dev choices.
fn profiles() -> [PlatformProfile; 8] {
    [
        PlatformProfile::macos(false),
        PlatformProfile::macos(true),
        PlatformProfile::windows(),
        PlatformProfile::linux(),
        PlatformProfile::android(true),
        PlatformProfile::android(false),
        PlatformProfile::ios(),
        PlatformProfile::harmony(),
    ]
}

fn decode(value: Value, profile: &PlatformProfile) -> UserPreferences {
    UserPreferences::decode_with_profile(&serde_json::to_vec(&value).unwrap(), profile).unwrap()
}

fn edit(pointer: &str, value: Value) -> BTreeMap<String, Value> {
    BTreeMap::from([(pointer.into(), value)])
}

fn extension_profile(profile: PlatformProfile) -> PlatformProfile {
    profile.with_preference_extensions(
        [
            ("visible", false, false),
            ("localRules", true, false),
            ("hostRules", true, true),
            ("privateKey", true, true),
        ]
        .map(|(key, editable, syncable)| PreferenceExtensionSpec {
            key: key.into(),
            editable,
            syncable,
        })
        .into(),
    )
}

fn backend(directory: &Directory, profile: &PlatformProfile) -> OpenLessBackend {
    OpenLessBackend::new(
        BackendConfig {
            data_dir: directory.0.clone(),
            platform_profile: profile.clone(),
            ..BackendConfig::default()
        },
        BackendDependencies {
            host_actions: Arc::new(openless_core::testing::RecordingHostActions::default()),
            credential_store: Arc::new(InMemoryCredentialStore::default()),
            ..BackendDependencies::unsupported()
        },
    )
    .unwrap()
}

fn save_fields(
    core: &OpenLessBackend,
    profile: &PlatformProfile,
    edits: &BTreeMap<String, Value>,
) -> Result<SettingsUpdateOutcome, BackendError> {
    update_fields_with_profile(
        edits,
        || (core.snapshot().preferences_revision, core.get_preferences()),
        |preferences, revision| {
            core.update_settings(
                preferences,
                SettingsUpdateOptions::SETTINGS_DOCUMENT.at_revision(revision),
                &NoopSettingsRuntime,
            )
        },
        profile,
    )
}

// Independent frozen v1 reader projection: intentionally no new Core decoder/types.
// The actual released-process E2EE exchange remains in tests/v1_compat.rs.
#[derive(Debug, Deserialize, PartialEq)]
#[serde(rename_all = "camelCase")]
struct V1PreferenceProjection {
    active_asr_provider: String,
    show_capsule: bool,
    windows_insertion_mode: String,
    windows_send_input_newline_mode: String,
    windows_send_input_insertion_only: bool,
    streaming_insert: bool,
    streaming_insert_default_migrated: bool,
    local_asr_active_model: String,
    local_whisper_active_model: String,
    capsule_display_mode: String,
}

#[test]
fn v1_camel_case_documents_read_and_write_in_both_directions_for_every_profile() {
    let old_write = json!({
        "activeAsrProvider":"v1-provider", "showCapsule":false,
        "windowsInsertionMode":"paste", "windowsSendInputNewlineMode":"shiftEnter",
        "windowsSendInputInsertionOnly":false, "streamingInsert":false,
        "streamingInsertDefaultMigrated":true, "localAsrActiveModel":"qwen3-asr-1.7b",
        "localWhisperActiveModel":"whisper-small", "capsuleDisplayMode":"allScreens"
    });
    let old_read: V1PreferenceProjection = serde_json::from_value(old_write.clone()).unwrap();
    for profile in profiles() {
        let current = decode(old_write.clone(), &profile);
        assert!(current.host_extensions.is_empty());
        let new_write = serde_json::to_value(&current).unwrap();
        assert_eq!(
            serde_json::from_value::<V1PreferenceProjection>(new_write.clone()).unwrap(),
            old_read
        );
        assert!(new_write.get("hostExtensions").is_none());
        assert!(new_write
            .as_object()
            .unwrap()
            .keys()
            .all(|key| !key.contains('_')));
        assert_eq!(
            serde_json::to_value(decode(new_write.clone(), &profile)).unwrap(),
            new_write
        );
        let default_wire =
            serde_json::to_value(UserPreferences::default_for_profile(&profile)).unwrap();
        assert!(default_wire.get("hostExtensions").is_none());
        assert_eq!(
            serde_json::to_value(UserPreferences::default_for_profile(&extension_profile(
                profile.clone()
            )))
            .unwrap(),
            default_wire,
            "empty declared extensions must add zero wire keys"
        );
        assert!(default_wire.get("translationShiftTapCount").is_none());
        assert!(default_wire.get("windowsSendinputNewlineMode").is_none());
        assert!(default_wire.get("windowsSendinputInsertionOnly").is_none());
    }
}

#[test]
fn windows_explicit_mode_and_legacy_boolean_have_frozen_priority_on_every_profile() {
    for profile in profiles() {
        for (mode, legacy, expected_mode, expected_legacy) in [
            ("tsf", true, "sendInput", true),
            ("tsf", false, "tsf", false),
            ("paste", true, "paste", false),
            ("sendInput", false, "sendInput", true),
        ] {
            let preferences = decode(
                json!({
                    "windowsInsertionMode":mode, "windowsSendInputInsertionOnly":legacy
                }),
                &profile,
            );
            let wire = serde_json::to_value(preferences).unwrap();
            assert_eq!(wire["windowsInsertionMode"], expected_mode);
            assert_eq!(wire["windowsSendInputInsertionOnly"], expected_legacy);
        }
    }
}

#[test]
fn legacy_windows_aliases_are_canonicalized_on_save_on_every_host() {
    for profile in profiles() {
        let directory = Directory::new();
        let input = json!({"windowsSendinputNewlineMode":"shiftEnter",
            "windowsSendinputInsertionOnly":true,"streamingInsertDefaultMigrated":true});
        let strict = decode(input.clone(), &profile);
        directory.write(&input);
        let store = PreferencesStore::at_data_dir_with_profile(&directory.0, &profile).unwrap();
        store.set(strict).unwrap();
        let saved = directory.read();
        assert_eq!(saved["windowsSendInputNewlineMode"], "shiftEnter");
        assert_eq!(saved["windowsSendInputInsertionOnly"], true);
        assert!(saved.get("windowsSendinputNewlineMode").is_none());
        assert!(saved.get("windowsSendinputInsertionOnly").is_none());
        decode(saved, &profile);
    }
}

#[test]
fn duplicate_aliases_fail_strict_decode_and_salvage_prefers_valid_canonical_values() {
    for profile in profiles() {
        for (canonical_newline, canonical_bool, expected_newline, expected_bool) in [
            (json!("enter"), json!(false), "enter", false),
            (json!("removed"), json!("corrupt"), "shiftEnter", true),
        ] {
            let input = json!({"windowsSendInputNewlineMode":canonical_newline,
                "windowsSendinputNewlineMode":"shiftEnter",
                "windowsSendInputInsertionOnly":canonical_bool,
                "windowsSendinputInsertionOnly":true});
            let bytes = serde_json::to_vec(&input).unwrap();
            assert!(UserPreferences::decode_with_profile(&bytes, &profile).is_err());
            let salvaged = UserPreferences::salvage_from_json_bytes_with_profile(&bytes, &profile);
            let wire = serde_json::to_value(&salvaged).unwrap();
            assert_eq!(wire["windowsSendInputNewlineMode"], expected_newline);
            assert_eq!(wire["windowsSendInputInsertionOnly"], expected_bool);
            let directory = Directory::new();
            directory.write(&input);
            let store = PreferencesStore::at_data_dir_with_profile(&directory.0, &profile).unwrap();
            store.set(salvaged).unwrap();
            let saved = directory.read();
            assert!(saved.get("windowsSendinputNewlineMode").is_none());
            assert!(saved.get("windowsSendinputInsertionOnly").is_none());
            decode(saved, &profile);
        }
    }
}

#[test]
fn android_four_way_gestures_synthesize_from_legacy_fields_but_explicit_actions_win() {
    for profile in profiles() {
        for direction in ["up", "down"] {
            for left in ["translation", "style_pack"] {
                let mut input = json!({"androidOverlayCancelSwipeDirection":direction,
                    "androidOverlayLeftSwipeAction":left});
                let wire = serde_json::to_value(decode(input.clone(), &profile)).unwrap();
                assert_eq!(
                    wire["androidOverlayGestureActions"],
                    json!({
                        "up":if direction == "up" {"cancel"} else {"none"},
                        "down":if direction == "down" {"cancel"} else {"none"},
                        "left":left,"right":"none"
                    })
                );
                let explicit = json!({"up":"voice_edit","down":"quick_note",
                    "left":"none","right":"style_pack"});
                input["androidOverlayGestureActions"] = explicit.clone();
                assert_eq!(
                    serde_json::to_value(decode(input, &profile)).unwrap()
                        ["androidOverlayGestureActions"],
                    explicit
                );
            }
        }
    }
}

#[test]
fn injected_profiles_control_partial_hotkeys_selection_defaults_and_qa_migrations() {
    for profile in profiles() {
        let defaults = UserPreferences::default_for_profile(&profile);
        let partial = decode(
            json!({"hotkey":{"mode":"hold"},
            "dictationHotkey":{"primary":"F8","modifiers":["ctrl"]}}),
            &profile,
        );
        assert_eq!(partial.hotkey.trigger, defaults.hotkey.trigger);
        assert_eq!(serde_json::to_value(partial.hotkey.mode).unwrap(), "hold");
        assert_eq!(
            partial.selection_polish_hotkey,
            profile.hotkeys.default_selection_polish_hotkey
        );
        let explicit_null = decode(json!({"selectionPolishHotkey":null}), &profile);
        assert!(explicit_null.selection_polish_hotkey.is_none());
        for primary in ["RightControl", "RightAlt"] {
            let migrated = decode(
                json!({"dictationHotkey":{"primary":primary,"modifiers":[]}}),
                &profile,
            );
            if profile
                .hotkeys
                .migrate_legacy_default_right_control_on_empty_selection
            {
                assert!(migrated.selection_polish_hotkey.is_none());
            }
        }
        let qa = json!({"primary":"F9","modifiers":["ctrl"]});
        let mut input = json!({});
        input[concat!("qa", "Hotkey")] = qa;
        let decoded = decode(input, &profile);
        assert_eq!(
            decoded.qa_hotkey.is_some(),
            profile.hotkeys.supports_qa_hotkey
        );
    }
    // Exercise overlap independently of Windows' legacy-user special case.
    let mut profile = PlatformProfile::macos(false);
    profile.hotkeys.default_selection_polish_hotkey = Some(openless_core::ShortcutBinding {
        primary: "F8".into(),
        modifiers: vec!["ctrl".into()],
    });
    assert!(decode(
        json!({"dictationHotkey":{"primary":"F8","modifiers":["ctrl"]}}),
        &profile
    )
    .selection_polish_hotkey
    .is_none());
}

#[test]
fn modifier_tap_streaming_model_and_capsule_migrations_are_profile_independent() {
    for profile in profiles() {
        let preferences = decode(
            json!({"skipAutoStyleHotkey":{"primary":"LeftAlt","modifiers":[]}}),
            &profile,
        );
        assert_eq!(
            preferences.skip_auto_style_hotkey.primary,
            if profile
                .shortcut_rules
                .rejects_single_modifier_skip_auto_style()
            {
                ""
            } else {
                "LeftAlt"
            }
        );
        for migrated in [false, true] {
            let prefs = decode(
                json!({"streamingInsert":false,"streamingInsertDefaultMigrated":migrated}),
                &profile,
            );
            assert_eq!(prefs.streaming_insert, !migrated);
            assert!(prefs.streaming_insert_default_migrated);
        }
        for (legacy, explicit, qwen, whisper) in [
            (
                "qwen3-asr-1.7b",
                None,
                "qwen3-asr-1.7b",
                "whisper-large-v3-turbo",
            ),
            ("whisper-small", None, "qwen3-asr-0.6b", "whisper-small"),
            (
                "whisper-small",
                Some("whisper-large-v3-turbo"),
                "qwen3-asr-0.6b",
                "whisper-large-v3-turbo",
            ),
            (
                "qwen3-asr-1.7b",
                Some("qwen3-asr-0.6b"),
                "qwen3-asr-1.7b",
                "whisper-large-v3-turbo",
            ),
        ] {
            let mut input = json!({"localAsrActiveModel":legacy});
            if let Some(explicit) = explicit {
                input["localWhisperActiveModel"] = json!(explicit);
            }
            let prefs = decode(input, &profile);
            assert_eq!(prefs.local_asr_active_model, qwen);
            assert_eq!(prefs.local_whisper_active_model, whisper);
        }
        for mode in [
            "cursorScreen",
            "primaryScreen",
            "foregroundWindowScreen",
            "allScreens",
        ] {
            let prefs = decode(
                json!({"capsuleDisplayMode":"allScreens","capsuleDisplayModeV2":mode}),
                &profile,
            );
            let wire = serde_json::to_value(&prefs).unwrap();
            assert_eq!(wire["capsuleDisplayMode"], mode);
            assert_eq!(wire["capsuleDisplayModeV2"], mode);
            assert!(wire.get("translationShiftTapCount").is_none());
        }
        let old_extended = decode(json!({"capsuleDisplayMode":"primaryScreen"}), &profile);
        assert_eq!(
            serde_json::to_value(old_extended).unwrap()["capsuleDisplayModeV2"],
            "primaryScreen"
        );
    }
}

#[test]
fn missing_empty_valid_memory_and_fallback_stores_use_injected_profile_defaults() {
    for mut profile in profiles() {
        profile.default_asr_provider = "injected-profile-provider".into();
        let directory = Directory::new();
        let missing = PreferencesStore::at_data_dir_with_profile(&directory.0, &profile).unwrap();
        directory.write_bytes(b"");
        let empty = PreferencesStore::at_data_dir_with_profile(&directory.0, &profile).unwrap();
        let memory = PreferencesStore::in_memory_with_profile(&profile);
        assert_eq!(
            memory.set(memory.get()).unwrap_err().code,
            BackendErrorCode::Persistence
        );
        let fallback = PreferencesStore::fallback_with_profile(directory.preferences(), &profile);
        let expected =
            serde_json::to_value(UserPreferences::default_for_profile(&profile)).unwrap();
        for store in [missing, empty, memory, fallback] {
            assert_eq!(serde_json::to_value(store.get()).unwrap(), expected);
            assert_eq!(
                store.platform_profile().default_asr_provider,
                "injected-profile-provider"
            );
        }
        directory.write(&json!({"hotkey":{"mode":"hold"},"streamingInsertDefaultMigrated":true}));
        let valid = PreferencesStore::at_data_dir_with_profile(&directory.0, &profile).unwrap();
        assert_eq!(valid.get().active_asr_provider, "injected-profile-provider");
        assert_eq!(
            valid.get().hotkey.trigger,
            profile.hotkeys.default_legacy_trigger
        );
    }
}

#[test]
fn corrupt_store_backs_up_original_bytes_and_preserves_tier_one_arrays_when_salvaging() {
    for mut profile in profiles() {
        profile.default_asr_provider = "injected-salvage-provider".into();
        let directory = Directory::new();
        let input = json!({"defaultMode":"removed", "hotkey":{"mode":"hold"},
            "diskOnly":[{"nested":1},{"nested":2}]});
        directory.write(&input);
        let original = directory.read_bytes();
        let store = PreferencesStore::at_data_dir_with_profile(&directory.0, &profile).unwrap();
        assert_eq!(store.get().active_asr_provider, "injected-salvage-provider");
        assert_eq!(
            store.get().hotkey.trigger,
            profile.hotkeys.default_legacy_trigger
        );
        let backups = directory.corrupt_backups();
        assert_eq!(backups.len(), 1);
        assert_eq!(std::fs::read(&backups[0]).unwrap(), original);
        assert_eq!(directory.read()["diskOnly"], input["diskOnly"]);
        decode(directory.read(), &profile);
    }
}

#[test]
fn salvage_and_explicit_clearing_remove_omitted_optional_fields_from_disk() {
    let directory = Directory::new();
    let profile = PlatformProfile::linux();
    let disk_only = json!([{"a": 1}]);
    directory.write(&json!({"translationShiftTapCount": 0, "diskOnly": disk_only}));
    let store = PreferencesStore::at_data_dir_with_profile(&directory.0, &profile).unwrap();
    assert!(store.get().translation_shift_tap_count.is_none());
    assert!(directory.read().get("translationShiftTapCount").is_none());
    assert_eq!(directory.read()["diskOnly"], disk_only);
    let backups = directory.corrupt_backups();
    assert_eq!(backups.len(), 1);
    drop(store);

    let bytes = directory.read_bytes();
    UserPreferences::decode_with_profile(&bytes, &profile).unwrap();
    let reopened = PreferencesStore::at_data_dir_with_profile(&directory.0, &profile).unwrap();
    let mut next = reopened.get();
    next.translation_shift_tap_count = std::num::NonZeroU8::new(2);
    reopened.set(next).unwrap();
    assert_eq!(directory.read()["translationShiftTapCount"], 2);
    let mut next = reopened.get();
    next.translation_shift_tap_count = None;
    reopened.set(next).unwrap();
    assert!(directory.read().get("translationShiftTapCount").is_none());
    assert_eq!(directory.read()["diskOnly"], disk_only);
    assert_eq!(directory.corrupt_backups(), backups);
}

#[test]
fn duplicate_extension_keys_require_salvage_before_a_strict_reopen() {
    let profile = extension_profile(PlatformProfile::linux());
    for key in ["localRules", "diskOnly"] {
        let bytes = format!(r#"{{"{key}": 1, "{key}": 2}}"#).into_bytes();
        let error = UserPreferences::decode_with_profile(&bytes, &profile).unwrap_err();
        assert!(error
            .to_string()
            .contains(&format!("duplicate preference key: {key}")));
        let directory = Directory::new();
        directory.write_bytes(&bytes);
        let store = PreferencesStore::at_data_dir_with_profile(&directory.0, &profile).unwrap();
        let backups = directory.corrupt_backups();
        assert_eq!(backups.len(), 1);
        assert_eq!(std::fs::read(&backups[0]).unwrap(), bytes);
        let saved = directory.read();
        assert_eq!(saved[key], 2);
        let expected = (key == "localRules").then(|| json!(2));
        assert_eq!(store.get().host_extensions.get(key), expected.as_ref());
        let from_value = UserPreferences::decode_value_with_profile(saved, &profile).unwrap();
        let strict =
            UserPreferences::decode_with_profile(&directory.read_bytes(), &profile).unwrap();
        assert_eq!(strict.host_extensions, from_value.host_extensions);
        store.set(from_value).unwrap();
        assert_eq!(directory.corrupt_backups(), backups);
    }
}

#[test]
fn whole_document_json_saves_use_the_repositorys_extension_policy() {
    let directory = Directory::new();
    directory.write(&json!({"visible": "receiver", "localRules": [1]}));
    let store_profile = extension_profile(PlatformProfile::linux());
    let repositories =
        BackendRepositories::open_with_profile(&directory.0, &store_profile).unwrap();
    let mut config_profile =
        PlatformProfile::linux().with_preference_extensions(vec![PreferenceExtensionSpec {
            key: "visible".into(),
            editable: true,
            syncable: true,
        }]);
    config_profile
        .deprecated_preference_keys
        .push("localRules".into());
    let core = OpenLessBackend::new_with_repositories(
        BackendConfig {
            data_dir: directory.0.clone(),
            platform_profile: config_profile,
            ..BackendConfig::default()
        },
        BackendDependencies {
            credential_store: Arc::new(InMemoryCredentialStore::default()),
            ..BackendDependencies::unsupported()
        },
        repositories,
    )
    .unwrap();
    assert_eq!(
        core.platform_profile().preference_extensions,
        store_profile.preference_extensions
    );
    let submit = |document| {
        let prefs =
            UserPreferences::decode_value_with_profile(document, core.platform_profile()).unwrap();
        core.update_settings(
            prefs,
            SettingsUpdateOptions::SETTINGS_DOCUMENT,
            &NoopSettingsRuntime,
        )
    };
    let mut document = serde_json::to_value(core.get_preferences()).unwrap();
    document["localRules"] = json!([{"edited": true}]);
    submit(document.clone()).unwrap(); // Unchanged read-only echo accompanies the edit.
    assert_eq!(
        core.get_preferences().host_extensions["localRules"],
        document["localRules"]
    );
    assert_eq!(directory.read()["localRules"], document["localRules"]);
    let original = directory.read_bytes();
    document["visible"] = json!("changed");
    assert_eq!(
        submit(document.clone()).unwrap_err().code,
        BackendErrorCode::InvalidArgument
    );
    assert_eq!(directory.read_bytes(), original);
    assert_eq!(
        core.get_preferences().host_extensions["visible"],
        "receiver"
    );

    let expected = core.get_preferences().host_extensions;
    for key in expected.keys() {
        document.as_object_mut().unwrap().remove(key);
    }
    document["showCapsule"] = json!(false);
    submit(document).unwrap();
    assert!(!core.get_preferences().show_capsule);
    assert_eq!(core.get_preferences().host_extensions, expected);
    for (key, value) in expected {
        assert_eq!(directory.read()[&key], value);
    }
}

#[test]
fn legacy_settings_save_returns_the_extensions_committed_during_runtime_preparation() {
    use openless_core::{
        SettingsEffectFailure, SettingsEffectPlan, SettingsEffectReceipt, SettingsRuntime,
    };

    struct UpdateDuringPrepare<'a>(&'a Directory);
    impl SettingsRuntime for UpdateDuringPrepare<'_> {
        fn prepare(
            &self,
            _: &SettingsEffectPlan,
        ) -> Result<SettingsEffectReceipt, SettingsEffectFailure> {
            // Model a native host updating its read-only projection as well as its editable value.
            let mut current = self.0.read();
            current["localRules"] = json!("B");
            current["visible"] = json!(2);
            self.0.write(&current);
            Ok(SettingsEffectReceipt::default())
        }
    }

    let directory = Directory::new();
    directory.write(&json!({"localRules": "A", "visible": 1, "showCapsule": true}));
    let profile = extension_profile(PlatformProfile::linux());
    let core = backend(&directory, &profile);
    let mut legacy = serde_json::to_value(core.get_preferences()).unwrap();
    let fields = legacy.as_object_mut().unwrap();
    assert_eq!(fields.remove("localRules"), Some(json!("A")));
    assert_eq!(fields.remove("visible"), Some(json!(1)));
    legacy["showCapsule"] = json!(false);
    let outcome = core
        .update_settings(
            decode(legacy, &profile),
            SettingsUpdateOptions::SETTINGS_DOCUMENT,
            &UpdateDuringPrepare(&directory),
        )
        .unwrap();
    for saved in [outcome.preferences, core.get_preferences()] {
        assert!(!saved.show_capsule);
        assert_eq!(saved.host_extensions["localRules"], "B");
        assert_eq!(saved.host_extensions["visible"], 2);
    }
    let disk = directory.read();
    assert_eq!(disk["showCapsule"], false);
    assert_eq!(disk["localRules"], "B");
    assert_eq!(disk["visible"], 2);
}

#[test]
fn public_whole_document_setters_enforce_read_only_and_preserve_omitted_extensions() {
    for set in [
        PreferencesStore::set,
        PreferencesStore::set_preserving_current_style_preferences,
    ] {
        let directory = Directory::new();
        let profile = extension_profile(PlatformProfile::linux());
        directory.write(&json!({"visible": "receiver", "localRules": 1}));
        let store = PreferencesStore::at_data_dir_with_profile(&directory.0, &profile).unwrap();
        let mut edit = store.get();
        edit.host_extensions.insert("localRules".into(), json!(2));
        set(&store, edit).unwrap();
        let bytes = directory.read_bytes();
        let expected = store.get().host_extensions;
        for key in ["visible", "undeclared"] {
            let mut invalid = store.get();
            invalid
                .host_extensions
                .insert(key.into(), json!("replacement"));
            assert_eq!(
                set(&store, invalid).unwrap_err().code,
                BackendErrorCode::InvalidArgument
            );
            assert_eq!(directory.read_bytes(), bytes);
            assert_eq!(store.get().host_extensions, expected);
        }
        let mut legacy = store.get();
        legacy.host_extensions.clear();
        set(&store, legacy).unwrap();
        assert_eq!(store.get().host_extensions, expected);
        assert_eq!(directory.read()["visible"], "receiver");
        assert_eq!(directory.read()["localRules"], 2);
    }
}

#[test]
fn disk_only_and_read_only_extensions_obey_ipc_event_and_whole_document_contracts() {
    let directory = Directory::new();
    let profile = extension_profile(PlatformProfile::windows());
    let disk_only = json!([{"nested":1},{"nested":2}]);
    let visible = json!({"nested":1});
    directory.write(&json!({"diskOnly":disk_only,"visible":visible}));
    let core = backend(&directory, &profile);
    let mut events = core.subscribe();
    for pointer in ["/diskOnly", "/visible", "/visible/nested"] {
        assert_eq!(
            patch_preferences_with_profile(
                &core.get_preferences(),
                &edit(pointer, json!(2)),
                &profile
            )
            .unwrap_err()
            .code,
            BackendErrorCode::InvalidArgument
        );
    }
    for (key, value) in [("diskOnly", json!(3)), ("visible", json!({"nested":2}))] {
        let mut submitted = core.get_preferences();
        submitted.host_extensions.insert(key.into(), value);
        assert_eq!(
            core.update_settings(
                submitted,
                SettingsUpdateOptions::SETTINGS_DOCUMENT,
                &NoopSettingsRuntime
            )
            .unwrap_err()
            .code,
            BackendErrorCode::InvalidArgument
        );
    }
    // Public store::set invokes the strict read/update/disk encoder path.
    let store = PreferencesStore::at_data_dir_with_profile(&directory.0, &profile).unwrap();
    store.set(store.get()).unwrap();
    assert_eq!(directory.read()["diskOnly"], disk_only);
    save_fields(&core, &profile, &edit("/showCapsule", json!(false))).unwrap();
    let mut echo = core.get_preferences();
    core.update_settings(
        echo.clone(),
        SettingsUpdateOptions::SETTINGS_DOCUMENT,
        &NoopSettingsRuntime,
    )
    .unwrap();
    echo.host_extensions.clear(); // A v1 whole-document client knows no host fields.
    core.update_settings(
        echo,
        SettingsUpdateOptions::SETTINGS_DOCUMENT,
        &NoopSettingsRuntime,
    )
    .unwrap();
    assert_eq!(directory.read()["diskOnly"], disk_only);
    assert_eq!(directory.read()["visible"], visible);
    let mut changed = 0;
    while let Ok(event) = events.try_recv() {
        if let BackendEventKind::PreferencesChanged(change) = event.kind {
            changed += 1;
            assert!(change.revision <= core.snapshot().preferences_revision);
            let live = core.get_preferences();
            assert!(!live.host_extensions.contains_key("diskOnly"));
            assert_eq!(live.host_extensions["visible"], visible);
            let ipc = serde_json::to_value(live).unwrap();
            assert!(ipc.get("diskOnly").is_none());
            assert!(ipc.get("hostExtensions").is_none());
            assert_eq!(ipc["visible"], visible);
        }
    }
    assert_eq!(changed, 3);
}

#[test]
fn editable_extension_pointers_support_objects_escaping_and_anonymous_arrays() {
    let directory = Directory::new();
    let profile = extension_profile(PlatformProfile::linux());
    directory.write(&json!({"diskOnly":[{"nested":1},{"nested":2}],
        "stylePackHotkeys":[{"packId":"builtin.light","binding":{"primary":"F8","modifiers":[]},"future":{"keep":1}}]}));
    let core = backend(&directory, &profile);
    for (pointer, value) in [
        (
            "/localRules",
            json!({"nested":{"existing":1},"rows":[{"a":1},{"a":2}]}),
        ),
        ("/localRules/nested/existing", json!(2)),
        ("/localRules/nested/a~1b~0c", json!({"created":true})),
        ("/localRules/nested/a~1b~0c/created", json!(false)),
        ("/localRules/rows/0/a", json!(3)),
        ("/localRules/rows", json!([{"other":4},{"other":5}])),
    ] {
        save_fields(&core, &profile, &edit(pointer, value)).unwrap();
        assert!(directory.read().get("translationShiftTapCount").is_none());
    }
    let disk = directory.read();
    assert_eq!(disk["localRules"]["nested"]["existing"], 2);
    assert_eq!(disk["localRules"]["nested"]["a/b~c"]["created"], false);
    assert_eq!(disk["localRules"]["rows"], json!([{"other":4},{"other":5}]));
    assert_eq!(disk["diskOnly"], json!([{"nested":1},{"nested":2}]));
    assert_eq!(disk["stylePackHotkeys"][0]["future"], json!({"keep":1}));
    save_fields(
        &core,
        &profile,
        &edit("/capsuleDisplayMode", json!("primaryScreen")),
    )
    .unwrap();
    assert_eq!(directory.read()["capsuleDisplayModeV2"], "primaryScreen");
}

#[test]
fn anonymous_extension_arrays_preserve_builtin_row_identity_reordering_and_deletion_rules() {
    let directory = Directory::new();
    let profile = extension_profile(PlatformProfile::macos(false));
    directory.write(&json!({
        "stylePackHotkeys":[
            {"packId":"builtin.light","binding":{"primary":"F8","modifiers":[]},"future":"light"},
            {"packId":"builtin.formal","binding":{"primary":"F9","modifiers":[]},"future":"formal"}
        ],
        "localRules":[{"anonymous":1},{"anonymous":2}]
    }));
    let store = PreferencesStore::at_data_dir_with_profile(&directory.0, &profile).unwrap();
    let mut next = store.get();
    next.style_pack_hotkeys.reverse();
    next.host_extensions
        .insert("localRules".into(), json!([{"replacement":true}]));
    store.set(next).unwrap();
    let saved = directory.read();
    assert_eq!(saved["stylePackHotkeys"][0]["packId"], "builtin.formal");
    assert_eq!(saved["stylePackHotkeys"][0]["future"], "formal");
    assert_eq!(saved["stylePackHotkeys"][1]["future"], "light");
    assert_eq!(saved["localRules"], json!([{"replacement":true}]));
    let mut next = store.get();
    next.style_pack_hotkeys.pop();
    store.set(next).unwrap();
    assert_eq!(
        directory.read()["stylePackHotkeys"]
            .as_array()
            .unwrap()
            .len(),
        1
    );
    assert_eq!(directory.read()["stylePackHotkeys"][0]["future"], "formal");
    let mut ambiguous = directory.read();
    let duplicate = ambiguous["stylePackHotkeys"][0].clone();
    ambiguous["stylePackHotkeys"]
        .as_array_mut()
        .unwrap()
        .push(duplicate);
    directory.write(&ambiguous);
    let before = directory.read_bytes();
    assert_eq!(
        store.set(store.get()).unwrap_err().code,
        BackendErrorCode::Unsupported
    );
    assert_eq!(directory.read_bytes(), before);
}

#[test]
fn field_updates_retry_three_real_revision_conflicts_and_stop_after_the_third() {
    for conflicts in [2, 3] {
        let directory = Directory::new();
        let profile = extension_profile(PlatformProfile::windows());
        let core = backend(&directory, &profile);
        let mut attempts = 0;
        let result = update_fields_with_profile(
            &edit("/hostRules", json!([{"desired":true}])),
            || (core.snapshot().preferences_revision, core.get_preferences()),
            |preferences, revision| {
                attempts += 1;
                if attempts <= conflicts {
                    save_fields(
                        &core,
                        &profile,
                        &edit("/microphoneDeviceName", json!(format!("writer-{attempts}"))),
                    )
                    .unwrap();
                }
                core.update_settings(
                    preferences,
                    SettingsUpdateOptions::SETTINGS_DOCUMENT.at_revision(revision),
                    &NoopSettingsRuntime,
                )
            },
            &profile,
        );
        assert_eq!(attempts, 3);
        assert_eq!(
            core.get_preferences().microphone_device_name,
            format!("writer-{conflicts}")
        );
        assert_eq!(
            core.get_preferences()
                .host_extensions
                .contains_key("hostRules"),
            conflicts == 2
        );
        if conflicts == 2 {
            result.unwrap();
        } else {
            assert_eq!(result.unwrap_err().code, BackendErrorCode::Busy);
        }
    }
}

#[test]
fn invalid_extension_edits_leave_live_state_revision_disk_and_events_untouched() {
    let directory = Directory::new();
    let profile = extension_profile(PlatformProfile::windows());
    let core = backend(&directory, &profile);
    save_fields(&core, &profile, &edit("/localRules", json!({"nested":1}))).unwrap();
    let mut events = core.subscribe();
    let state = serde_json::to_value(core.get_preferences()).unwrap();
    let revision = core.snapshot().preferences_revision;
    let bytes = directory.read_bytes();
    for (pointer, value) in [
        ("/diskOnly", json!([])),
        ("/visible/nested", json!(2)),
        ("/localRules/nested/missing", json!(2)),
        ("/remoteInputPort", json!(100000)),
    ] {
        let mut edits = edit(pointer, value);
        edits.insert("/showCapsule".into(), json!(false));
        assert_eq!(
            save_fields(&core, &profile, &edits).unwrap_err().code,
            BackendErrorCode::InvalidArgument
        );
        assert_eq!(serde_json::to_value(core.get_preferences()).unwrap(), state);
        assert_eq!(core.snapshot().preferences_revision, revision);
        assert_eq!(directory.read_bytes(), bytes);
        assert!(events.try_recv().is_err());
    }
}
