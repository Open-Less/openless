use std::fs;
use openless_tauri_shared::ask_window::entry_settings::*;

fn full(settings: AskEntrySettings) -> AskEntrySettingsPatch {
    serde_json::from_value(serde_json::to_value(settings).unwrap()).unwrap()
}

#[test]
fn missing_file_and_missing_keys_use_the_canonical_defaults() {
    let directory = tempfile::tempdir().unwrap();
    let path = directory.path().join(AskEntrySettingsStore::FILE_NAME);
    assert_eq!(
        AskEntrySettingsStore::load(Some(path.clone()))
            .read()
            .unwrap(),
        AskEntrySettings {
            auto_voice_on_open: true,
            intent_mode: AskEntryIntentMode::SemanticHybrid,
        }
    );
    fs::write(&path, br#"{"autoVoiceOnOpen":false}"#).unwrap();
    assert_eq!(
        AskEntrySettingsStore::load(Some(path.clone()))
            .read()
            .unwrap(),
        AskEntrySettings {
            auto_voice_on_open: false,
            intent_mode: AskEntryIntentMode::SemanticHybrid,
        }
    );
    fs::write(&path, br#"{"intentMode":"mainModelTool"}"#).unwrap();
    assert_eq!(
        AskEntrySettingsStore::load(Some(path)).read().unwrap(),
        AskEntrySettings {
            auto_voice_on_open: true,
            intent_mode: AskEntryIntentMode::MainModelTool,
        }
    );
    assert!(serde_json::from_str::<AskEntrySettings>(r#"{"autoVoiceOnOpen":false}"#).is_err());
}

#[test]
fn writes_replace_the_full_value_and_reload_with_the_canonical_wire_names() {
    let directory = tempfile::tempdir().unwrap();
    let path = directory.path().join(AskEntrySettingsStore::FILE_NAME);
    let store = AskEntrySettingsStore::load(Some(path.clone()));
    for (settings, mode) in [
        (
            AskEntrySettings {
                intent_mode: AskEntryIntentMode::MainModelTool,
                ..AskEntrySettings::default()
            },
            "mainModelTool",
        ),
        (
            AskEntrySettings {
                auto_voice_on_open: false,
                intent_mode: AskEntryIntentMode::SeparateModel,
            },
            "separateModel",
        ),
        (
            AskEntrySettings {
                auto_voice_on_open: true,
                intent_mode: AskEntryIntentMode::SemanticHybrid,
            },
            "semanticHybrid",
        ),
    ] {
        assert_eq!(store.write(full(settings)).unwrap(), settings);
        assert_eq!(store.read().unwrap(), settings);
        assert_eq!(
            serde_json::from_slice::<serde_json::Value>(&fs::read(&path).unwrap()).unwrap(),
            serde_json::json!({"autoVoiceOnOpen": settings.auto_voice_on_open, "intentMode": mode})
        );
        assert_eq!(
            AskEntrySettingsStore::load(Some(path.clone()))
                .read()
                .unwrap(),
            settings
        );
    }
}

#[test]
fn each_preference_patches_the_latest_committed_value() {
    let directory = tempfile::tempdir().unwrap();
    let path = directory.path().join(AskEntrySettingsStore::FILE_NAME);
    fs::write(
        &path,
        br#"{"intentMode":"semanticHybrid","autoVoiceOnOpen":true}"#,
    )
    .unwrap();
    let store = AskEntrySettingsStore::load(Some(path.clone()));
    store
        .write(serde_json::from_value(serde_json::json!({"autoVoiceOnOpen": false})).unwrap())
        .unwrap();
    assert_eq!(
        store.read().unwrap().intent_mode,
        AskEntryIntentMode::SemanticHybrid
    );
    store
        .write(serde_json::from_value(serde_json::json!({"intentMode": "mainModelTool"})).unwrap())
        .unwrap();
    assert_eq!(
        AskEntrySettingsStore::load(Some(path)).read().unwrap(),
        AskEntrySettings {
            auto_voice_on_open: false,
            intent_mode: AskEntryIntentMode::MainModelTool,
        }
    );
}

#[test]
fn failures_do_not_publish_uncommitted_values() {
    let directory = tempfile::tempdir().unwrap();
    let path = directory.path().join(AskEntrySettingsStore::FILE_NAME);
    fs::write(&path, br#"{"intentMode":"unknown"}"#).unwrap();
    assert!(AskEntrySettingsStore::load(Some(path.clone()))
        .read()
        .is_err());
    fs::remove_file(&path).unwrap();
    let store = AskEntrySettingsStore::load(Some(path.clone()));
    fs::create_dir(&path).unwrap();
    assert!(store
        .write(full(AskEntrySettings {
            auto_voice_on_open: false,
            ..AskEntrySettings::default()
        }))
        .is_err());
    assert_eq!(store.read().unwrap(), AskEntrySettings::default());
}

#[test]
fn overlapping_writes_leave_disk_and_memory_at_the_same_commit() {
    let directory = tempfile::tempdir().unwrap();
    let path = directory.path().join(AskEntrySettingsStore::FILE_NAME);
    let store = AskEntrySettingsStore::load(Some(path.clone()));
    let barrier = std::sync::Barrier::new(2);
    let settings = [
        AskEntrySettings {
            auto_voice_on_open: false,
            intent_mode: AskEntryIntentMode::SeparateModel,
        },
        AskEntrySettings {
            auto_voice_on_open: true,
            intent_mode: AskEntryIntentMode::MainModelTool,
        },
    ];
    std::thread::scope(|scope| {
        for value in settings {
            let (store, barrier) = (&store, &barrier);
            scope.spawn(move || {
                barrier.wait();
                assert_eq!(store.write(full(value)).unwrap(), value);
            });
        }
    });
    let committed = store.read().unwrap();
    assert!(settings.contains(&committed));
    assert_eq!(
        AskEntrySettingsStore::load(Some(path)).read().unwrap(),
        committed
    );
}
