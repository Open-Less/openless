//! Store migration, round-trip and rollback coverage.

use crate::fs_ops as fs;
use std::path::{Path, PathBuf};

use super::rows;
use super::{revert_data_dir, Scope, DB_FILE_NAME};
use crate::errors::BackendErrorCode;

struct Temp(PathBuf);

impl Temp {
    fn new(label: &str) -> Self {
        let path = std::env::temp_dir().join(format!(
            "openless-store-{label}-{}",
            uuid::Uuid::new_v4().simple()
        ));
        fs::create_dir_all(&path).expect("create temp dir");
        Self(path)
    }

    fn path(&self) -> &Path {
        &self.0
    }

    fn write(&self, name: &str, contents: &str) {
        fs::write(self.0.join(name), contents).expect("write fixture");
    }

    fn document(&self, name: &str) -> Option<String> {
        super::debug_document_bytes(&self.0, name)
            .map(|bytes| String::from_utf8(bytes).expect("utf8 document"))
    }
}

impl Drop for Temp {
    fn drop(&mut self) {
        let _ = fs::remove_dir_all(&self.0);
    }
}

const HISTORY_JSON: &str = r#"[
  {"id":"newest","createdAt":"2026-05-02T10:00:00+00:00","source":"voice","rawTranscript":"第二段","finalText":"second","mode":"light","appBundleId":null,"appName":null,"insertStatus":"inserted","errorCode":null,"durationMs":1200,"dictionaryEntryCount":null,"hasAudioRecording":true},
  {"id":"oldest","createdAt":"2026-05-01T10:00:00+00:00","source":"quick_note","rawTranscript":"第一段","finalText":"first","mode":"raw","appBundleId":null,"appName":null,"insertStatus":"inserted","errorCode":null,"durationMs":null,"dictionaryEntryCount":null}
]"#;

const DICTIONARY_JSON: &str = r#"[
  {"id":"a","phrase":"OpenLess","notes":"别名","enabled":true,"hitCount":7,"createdAt":"2026-01-01T00:00:00+00:00"},
  {"id":"b","phrase":"张宇晨","note":null,"enabled":false,"hits":0,"createdAt":""}
]"#;

const PREFERENCES_JSON: &str = r#"{"theme":"dark","futureFlag":{"nested":[1,2,3]},"uiZoom":1.25}"#;

#[test]
fn schema_is_created_with_the_current_version() {
    let temp = Temp::new("schema");
    let db = super::Db::shared(&Scope::data_dir(temp.path())).unwrap();
    assert_eq!(super::schema::current_version(&db), super::SCHEMA_VERSION);
    let (journal, synchronous, busy_timeout, foreign_keys, wal_autocheckpoint, cache_size, temp_store): (
        String,
        i64,
        i64,
        i64,
        i64,
        i64,
        i64,
    ) = db
        .read(|conn| {
            let map_err = |_| crate::persistence::persistence_error("read sqlite pragma");
            Ok((
                conn.query_row("PRAGMA journal_mode", [], |row| row.get(0))
                    .map_err(map_err)?,
                conn.query_row("PRAGMA synchronous", [], |row| row.get(0))
                    .map_err(map_err)?,
                conn.query_row("PRAGMA busy_timeout", [], |row| row.get(0))
                    .map_err(map_err)?,
                conn.query_row("PRAGMA foreign_keys", [], |row| row.get(0))
                    .map_err(map_err)?,
                conn.query_row("PRAGMA wal_autocheckpoint", [], |row| row.get(0))
                    .map_err(map_err)?,
                conn.query_row("PRAGMA cache_size", [], |row| row.get(0))
                    .map_err(map_err)?,
                conn.query_row("PRAGMA temp_store", [], |row| row.get(0))
                    .map_err(map_err)?,
            ))
        })
        .unwrap();
    assert_eq!(journal.to_lowercase(), "wal");
    assert_eq!(synchronous, 2, "synchronous must be FULL (2)");
    assert_eq!(busy_timeout, 5_000, "busy_timeout must be 5000ms");
    assert_eq!(foreign_keys, 1, "foreign_keys must be ON (1)");
    assert_eq!(wal_autocheckpoint, 400, "wal_autocheckpoint must be 400");
    assert_eq!(cache_size, -2_000, "cache_size must be -2000 (~2 MiB)");
    assert_eq!(temp_store, 2, "temp_store must be MEMORY (2)");
    assert!(temp.path().join(DB_FILE_NAME).is_file());
}

#[test]
fn legacy_documents_are_imported_losslessly_and_backed_up_once() {
    let temp = Temp::new("import");
    temp.write("history.json", HISTORY_JSON);
    temp.write("dictionary.json", DICTIONARY_JSON);
    temp.write("preferences.json", PREFERENCES_JSON);

    let history = crate::HistoryStore::at_data_dir(temp.path());
    let dictionary = crate::vocabulary::DictionaryStore::at_data_dir(temp.path());
    let preferences = crate::PreferencesStore::at_data_dir_with_profile(
        temp.path(),
        &crate::PlatformProfile::portable(),
    )
    .unwrap();
    let _snapshot = preferences.get();

    let sessions = history.list().unwrap();
    assert_eq!(
        sessions
            .iter()
            .map(|row| row.id.as_str())
            .collect::<Vec<_>>(),
        vec!["newest", "oldest"]
    );
    assert_eq!(sessions[1].source, crate::types::HistorySource::QuickNote);
    assert_eq!(sessions[0].has_audio_recording, Some(true));

    let entries = dictionary.list().unwrap();
    assert_eq!(entries[0].note.as_deref(), Some("别名"));
    assert_eq!(entries[0].hits, 7);
    assert!(!entries[1].enabled);

    // Unknown keys survive verbatim in the stored payload.
    let payload = temp
        .document("preferences.json")
        .expect("preferences payload");
    let value: serde_json::Value = serde_json::from_str(&payload).unwrap();
    assert_eq!(value["futureFlag"]["nested"][2], 3);

    for name in ["history.json", "dictionary.json", "preferences.json"] {
        assert!(
            !temp.path().join(name).exists(),
            "{name} should have been retired"
        );
        assert!(
            temp.path().join(format!("{name}.migrated.bak")).is_file(),
            "{name}.migrated.bak should be kept"
        );
    }
    let db = super::Db::shared(&Scope::data_dir(temp.path())).unwrap();
    assert!(super::legacy::ledger_rows(&db, "dictionary.json").is_some());
}

#[test]
fn reopening_the_store_is_idempotent() {
    let temp = Temp::new("idempotent");
    temp.write("dictionary.json", DICTIONARY_JSON);
    {
        let store = crate::vocabulary::DictionaryStore::at_data_dir(temp.path());
        assert_eq!(store.list().unwrap().len(), 2);
    }
    // Restore the legacy file to prove the ledger (not the file) is the criterion.
    fs::rename(
        temp.path().join("dictionary.json.migrated.bak"),
        temp.path().join("dictionary.json"),
    )
    .unwrap();
    {
        let store = crate::vocabulary::DictionaryStore::at_data_dir(temp.path());
        assert_eq!(
            store.list().unwrap().len(),
            2,
            "the import must not run twice"
        );
    }
    assert!(
        temp.path().join("dictionary.json.migrated.bak").is_file(),
        "the evidence copy is kept"
    );
    assert!(!temp.path().join("dictionary.json").exists());
}

#[test]
fn interrupted_migration_only_completes_the_rename() {
    let temp = Temp::new("heal");
    temp.write("dictionary.json", DICTIONARY_JSON);
    // Simulate a crash after the transaction committed but before the rename.
    {
        let store = crate::vocabulary::DictionaryStore::at_data_dir(temp.path());
        assert_eq!(store.list().unwrap().len(), 2);
    }
    fs::rename(
        temp.path().join("dictionary.json.migrated.bak"),
        temp.path().join("dictionary.json"),
    )
    .unwrap();
    let db = super::Db::shared(&Scope::data_dir(temp.path())).unwrap();
    let before = super::legacy::ledger_rows(&db, "dictionary.json").unwrap();
    drop(db);
    {
        let store = crate::vocabulary::DictionaryStore::at_data_dir(temp.path());
        assert_eq!(store.list().unwrap().len(), 2);
    }
    let db = super::Db::shared(&Scope::data_dir(temp.path())).unwrap();
    assert_eq!(
        super::legacy::ledger_rows(&db, "dictionary.json").unwrap(),
        before,
        "the ledger must not change on a repeated start"
    );
    assert!(!temp.path().join("dictionary.json").exists());
}

#[test]
fn unknown_fields_and_original_source_survive_import_and_typed_edits() {
    let temp = Temp::new("raw-source");
    let raw = "[ {\"id\":\"a\", \"phrase\":\"x\", \"enabled\":true, \"hitCount\":0, \"createdAt\":\"\", \"future\":{\"nested\":[1,2]}} ]\n";
    temp.write("dictionary.json", raw);
    {
        let store = crate::vocabulary::DictionaryStore::at_data_dir(temp.path());
        assert_eq!(store.list().unwrap().len(), 1);
        assert_eq!(
            super::debug_document_bytes(temp.path(), "dictionary.json").unwrap(),
            raw.as_bytes()
        );
        store.record_hits("x x").unwrap();
        let edited: serde_json::Value = serde_json::from_slice(
            &super::debug_document_bytes(temp.path(), "dictionary.json").unwrap(),
        )
        .unwrap();
        assert_eq!(edited[0]["hitCount"], 2);
        assert_eq!(edited[0]["future"], serde_json::json!({"nested":[1,2]}));
        assert!(edited[0].get("hits").is_none());
        assert!(edited[0].get("note").is_none());
    }
    assert_eq!(
        fs::read(temp.path().join("dictionary.json.migrated.bak")).unwrap(),
        raw.as_bytes()
    );
    let store = crate::vocabulary::DictionaryStore::at_data_dir(temp.path());
    assert_eq!(store.list().unwrap()[0].hits, 2);
}

#[test]
fn conflicting_legacy_and_backup_is_rejected() {
    let temp = Temp::new("conflict");
    temp.write("dictionary.json", DICTIONARY_JSON);
    temp.write("dictionary.json.migrated.bak", DICTIONARY_JSON);
    let store = crate::vocabulary::DictionaryStore::at_data_dir(temp.path());
    let error = store.list().unwrap_err();
    assert_eq!(error.code, BackendErrorCode::Persistence);
}

#[test]
fn revert_restores_every_backup_and_archives_the_database() {
    let portable = crate::PlatformProfile::portable();
    let temp = Temp::new("revert");
    temp.write("dictionary.json", DICTIONARY_JSON);
    temp.write("preferences.json", PREFERENCES_JSON);
    {
        let store = crate::vocabulary::DictionaryStore::at_data_dir(temp.path());
        assert_eq!(store.list().unwrap().len(), 2);
    }
    {
        let preferences =
            crate::PreferencesStore::at_data_dir_with_profile(temp.path(), &portable).unwrap();
        assert!(preferences.get().show_capsule);
    }
    let restored = revert_data_dir(temp.path(), false).unwrap();
    assert_eq!(restored.len(), 2);
    for name in ["dictionary.json", "preferences.json"] {
        assert!(temp.path().join(name).is_file());
        assert!(temp.path().join(format!("{name}.migrated.bak")).is_file());
    }
    assert!(!temp.path().join(DB_FILE_NAME).exists());
    let archives: Vec<_> = fs::read_dir(temp.path())
        .unwrap()
        .filter_map(Result::ok)
        .map(|entry| entry.file_name().to_string_lossy().into_owned())
        .filter(|name| {
            name.starts_with("openless.sqlite3.reverted-")
                && !name.ends_with(".original")
                && !name.ends_with("-wal")
                && !name.ends_with("-shm")
        })
        .collect();
    assert_eq!(archives.len(), 1, "the database must be archived");
    // The restored files are the original bytes.
    assert_eq!(
        fs::read_to_string(temp.path().join("dictionary.json")).unwrap(),
        DICTIONARY_JSON
    );
}

#[test]
fn revert_refuses_to_drop_data_written_after_the_migration() {
    let temp = Temp::new("revert-dirty");
    temp.write("dictionary.json", DICTIONARY_JSON);
    {
        let store = crate::vocabulary::DictionaryStore::at_data_dir(temp.path());
        assert_eq!(store.list().unwrap().len(), 2);
        store.add("新词".into(), None).unwrap();
    }
    let error = revert_data_dir(temp.path(), false).unwrap_err();
    assert_eq!(error.message, "store_changed_since_migration");
    assert!(temp.path().join(DB_FILE_NAME).is_file());
    let restored = revert_data_dir(temp.path(), true).unwrap();
    assert_eq!(restored.len(), 1);
    assert!(temp.path().join("dictionary.json").is_file());
}

#[test]
fn history_rows_keep_payload_order_and_allow_row_level_updates() {
    let temp = Temp::new("history");
    let store = crate::HistoryStore::at_data_dir(temp.path());
    let session = |id: &str, created: &str| crate::types::DictationSession {
        id: id.into(),
        created_at: created.into(),
        source: crate::types::HistorySource::Voice,
        raw_transcript: format!("raw-{id}"),
        asr_transcript: None,
        final_text: format!("final-{id}"),
        mode: crate::types::PolishMode::Light,
        style_pack_id: None,
        translation_active: false,
        polish_source: None,
        app_bundle_id: None,
        app_name: None,
        provider_failure: None,
        insert_status: crate::types::HistoryInsertStatus::Inserted,
        error_code: None,
        duration_ms: Some(10),
        dictionary_entry_count: None,
        has_audio_recording: None,
        asr_provider: None,
        asr_model: None,
        llm_provider: None,
        llm_model: None,
        pipeline_mode: None,
        asr_ms: None,
        polish_ms: None,
        references: Vec::new(),
    };
    for index in 0..4 {
        store
            .append_with_retention(
                session(&format!("s{index}"), "2026-05-01T10:00:00+00:00"),
                0,
                None,
            )
            .unwrap();
    }
    let ids: Vec<String> = store
        .list()
        .unwrap()
        .into_iter()
        .map(|row| row.id)
        .collect();
    assert_eq!(ids, vec!["s3", "s2", "s1", "s0"]);

    let mut updated = store.read_entry("s1").unwrap().unwrap();
    updated.final_text = "changed".into();
    assert!(store.update_entry(updated).unwrap());
    store.delete("s2").unwrap();
    let rows = store.list().unwrap();
    assert_eq!(
        rows.iter().map(|row| row.id.as_str()).collect::<Vec<_>>(),
        vec!["s3", "s1", "s0"],
        "the surviving rows keep their order"
    );
    assert_eq!(rows[1].final_text, "changed");
}

#[test]
fn activity_days_and_app_counts_round_trip() {
    let temp = Temp::new("activity");
    temp.write(
        "activity.json",
        r#"{"2026-08-01":5,"2026-08-02":{"count":3,"chars":900,"durationMs":12000,
            "sourceContributions":{"dev-a":{"count":3,"chars":900,"durationMs":12000}}}}"#,
    );
    temp.write("activity-apps-v2.json", r#"{"2026-08-01":{"Editor":3}}"#);
    {
        let store =
            crate::ActivityStore::at_data_dir_with_apps_file(temp.path(), "activity-apps-v2.json")
                .unwrap();
        let days = store.snapshot().unwrap();
        assert_eq!(days.len(), 2);
        assert_eq!(days[0].count, 5);
        assert_eq!(days[1].chars, 900);
        assert_eq!(
            store.app_counts("2026-").unwrap(),
            vec![("Editor".into(), 3)]
        );
        store.bump_app("2026-08-02", Some("Browser")).unwrap();
        // 2026-08-02 belongs to a remote device, so only the local-only day grows.
        store.bump("2026-08-01", 100, 500).unwrap();
    }
    let reopened =
        crate::ActivityStore::at_data_dir_with_apps_file(temp.path(), "activity-apps-v2.json")
            .unwrap();
    assert_eq!(
        reopened.app_counts("2026-").unwrap(),
        vec![("Editor".into(), 3), ("Browser".into(), 1)]
    );
    assert_eq!(reopened.snapshot().unwrap()[0].count, 6);
    assert_eq!(reopened.snapshot().unwrap()[1].count, 3);
}

#[test]
fn service_usage_rows_are_deduplicated_and_trimmed() {
    let temp = Temp::new("usage");
    let ledger = crate::usage_ledger::UsageLedger::at_data_dir(temp.path()).unwrap();
    let record = crate::usage_ledger::UsageRecord {
        id: uuid::Uuid::new_v4(),
        occurred_at_ms: 1_700_000_000_000,
        kind: crate::usage_ledger::ServiceKind::Llm,
        purpose: crate::usage_ledger::ServicePurpose::Dictation,
        outcome: crate::usage_ledger::ServiceOutcome::Succeeded,
        provider: Some("openai".into()),
        service: None,
        protocol: None,
        input_accounting: None,
        channel: None,
        model: Some("gpt".into()),
        audio_ms: None,
        input_tokens: Some(10),
        output_tokens: Some(20),
        cached_input_tokens: None,
        cache_write_input_tokens: None,
        reasoning_tokens: None,
        synthesized_characters: None,
    };
    let generation = ledger.generation();
    assert!(ledger.append(generation, record.clone()).unwrap());
    // Re-appending the same record is a no-op, not a duplicate.
    assert!(!ledger.append(ledger.generation(), record.clone()).unwrap());
    drop(ledger);
    let reopened = crate::usage_ledger::UsageLedger::at_data_dir(temp.path()).unwrap();
    assert_eq!(reopened.list().unwrap(), vec![record]);
    reopened.clear().unwrap();
    assert!(reopened.list().unwrap().is_empty());
}

#[test]
fn a_database_from_the_future_is_refused() {
    let temp = Temp::new("future");
    let db = super::Db::shared(&Scope::data_dir(temp.path())).unwrap();
    db.read(|conn| {
        conn.pragma_update(None, "user_version", super::SCHEMA_VERSION + 1)
            .map_err(|_| crate::persistence::persistence_error("bump schema version"))
    })
    .unwrap();
    // Drop the cached handle so the next open re-runs the schema check.
    drop(db);
    super::registry()
        .lock()
        .unwrap_or_else(std::sync::PoisonError::into_inner)
        .retain(|(path, _)| path != &temp.path().join(DB_FILE_NAME));
    let error = match super::Db::shared(&Scope::data_dir(temp.path())) {
        Ok(_) => panic!("a database from the future must be refused"),
        Err(error) => error,
    };
    assert_eq!(error.message, "store schema newer than app");
}

#[test]
fn document_payloads_round_trip_through_the_store() {
    let temp = Temp::new("documents");
    let store = crate::vocabulary::DictionaryStore::at_data_dir(temp.path());
    assert!(store.list().unwrap().is_empty());
    crate::vocabulary::save_vocab_presets(
        temp.path(),
        &crate::types::VocabPresetStore {
            custom: vec![crate::types::VocabPreset {
                id: "user-1".into(),
                name: "自定义".into(),
                phrases: vec!["OpenLess".into()],
            }],
            overrides: Vec::new(),
            disabled_builtin_preset_ids: vec!["chef".into()],
        },
    )
    .unwrap();
    let loaded = crate::vocabulary::list_vocab_presets(temp.path()).unwrap();
    assert_eq!(loaded.custom[0].name, "自定义");
    let payload = temp.document("vocab-presets.json").expect("payload");
    assert!(payload.contains("自定义"));
}

#[test]
fn rows_module_rebuilds_the_legacy_document_value() {
    let temp = Temp::new("value");
    temp.write("dictionary.json", DICTIONARY_JSON);
    let _ = crate::vocabulary::DictionaryStore::at_data_dir(temp.path());
    let db = super::Db::shared(&Scope::data_dir(temp.path())).unwrap();
    let value = db
        .read(|conn| rows::load_value(conn, "dictionary.json"))
        .unwrap();
    let canonical = serde_json::to_value(
        crate::vocabulary::DictionaryStore::at_data_dir(temp.path())
            .list()
            .unwrap(),
    )
    .unwrap();
    assert_eq!(value, canonical);
}
