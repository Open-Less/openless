//! Regression tests for migration/revert failure boundaries.
use super::*;

struct Directory(PathBuf);
impl Directory {
    fn new() -> Self {
        let path =
            std::env::temp_dir().join(format!("openless-sqlite-safety-{}", uuid::Uuid::new_v4()));
        crate::fs_ops::create_dir_all(&path).unwrap();
        Self(path)
    }
    fn seed(&self) {
        crate::fs_ops::write(
            self.0.join("dictionary.json"),
            br#"[{"id":"one","phrase":"hello","enabled":true,"hits":0,"createdAt":""}]"#,
        )
        .unwrap();
    }
}
impl Drop for Directory {
    fn drop(&mut self) {
        let _ = crate::fs_ops::remove_dir_all(&self.0);
    }
}

#[test]
fn duplicate_id_import_rolls_back_rows_and_ledger_together() {
    let dir = Directory::new();
    let bytes = br#"[{"id":"same","phrase":"first"},{"id":"same","phrase":"second"}]"#;
    crate::fs_ops::write(dir.0.join("dictionary.json"), bytes).unwrap();
    let store = crate::DictionaryStore::at_data_dir(&dir.0);
    assert!(store.add("never overwrite".into(), None).is_err());
    let db = Db::shared(&Scope::data_dir(&dir.0)).unwrap();
    assert!(legacy::ledger_rows(&db, "dictionary.json").is_none());
    assert!(db.read(rows::dictionary::load_all).unwrap().is_empty());
    assert_eq!(
        crate::fs_ops::read(dir.0.join("dictionary.json")).unwrap(),
        bytes
    );
    assert!(!crate::fs_ops::exists(dir.0.join("dictionary.json.migrated.bak")).unwrap_or(false));
}

#[test]
fn revert_rejects_live_handles_even_when_forced() {
    let dir = Directory::new();
    dir.seed();
    let store = crate::DictionaryStore::at_data_dir(&dir.0);
    assert_eq!(store.list().unwrap().len(), 1);
    assert!(revert_data_dir(&dir.0, true).is_err());
    assert!(database_path(&dir.0).is_file());
    drop(store);
    revert_data_dir(&dir.0, false).unwrap();
    assert!(dir.0.join("dictionary.json.migrated.bak").is_file());
}

#[test]
fn revert_dirty_guard_does_not_depend_on_wall_clock_order() {
    let dir = Directory::new();
    dir.seed();
    {
        let store = crate::DictionaryStore::at_data_dir(&dir.0);
        store.add("new data".into(), None).unwrap();
        let db = Db::shared(&Scope::data_dir(&dir.0)).unwrap();
        db.read(|conn| {
            conn.execute(
                "UPDATE migration_source SET migrated_at_ms = 9223372036854775807",
                [],
            )
            .map_err(|_| persistence_error("fixture"))?;
            Ok(())
        })
        .unwrap();
    }
    assert_eq!(
        revert_data_dir(&dir.0, false).unwrap_err().message,
        "store_changed_since_migration"
    );
}

#[test]
fn interrupted_revert_blocks_startup_and_resumes_without_consuming_backup() {
    let dir = Directory::new();
    dir.seed();
    {
        let store = crate::DictionaryStore::at_data_dir(&dir.0);
        assert_eq!(store.list().unwrap().len(), 1);
        let db = Db::shared(&Scope::data_dir(&dir.0)).unwrap();
        db.read(|conn| {
            conn.execute(
                "VACUUM INTO ?1",
                [dir.0.join("snapshot.sqlite3").to_string_lossy().as_ref()],
            )
            .map_err(|_| persistence_error("fixture snapshot"))?;
            Ok(())
        })
        .unwrap();
    }
    crate::fs_ops::write(
        dir.0.join(".store-revert-pending.json"),
        br#"{"names":["dictionary.json"],"archive":"snapshot.sqlite3"}"#,
    )
    .unwrap();
    let store = crate::DictionaryStore::at_data_dir(&dir.0);
    assert!(store.list().is_err());
    drop(store);
    revert_data_dir(&dir.0, false).unwrap();
    assert!(dir.0.join("dictionary.json").is_file());
    assert!(dir.0.join("dictionary.json.migrated.bak").is_file());
    assert!(!crate::fs_ops::exists(dir.0.join(".store-revert-pending.json")).unwrap_or(false));
}

#[test]
fn row_backed_writes_contribute_to_sync_modified_at() {
    let dir = Directory::new();
    let store = crate::DictionaryStore::at_data_dir(&dir.0);
    assert!(documents_modified_at(&dir.0, &["dictionary.json"]).is_none());
    store.add("a timestamp".into(), None).unwrap();
    assert!(documents_modified_at(&dir.0, &["dictionary.json"]).is_some());
}

#[test]
fn damaged_header_is_quarantined_and_backup_is_reimported() {
    let dir = Directory::new();
    dir.seed();
    {
        let store = crate::DictionaryStore::at_data_dir(&dir.0);
        assert_eq!(store.list().unwrap().len(), 1);
    }
    let backup = crate::fs_ops::read(dir.0.join("dictionary.json.migrated.bak")).unwrap();
    let damaged = b"not a SQLite database: injected broken header";
    crate::fs_ops::write(database_path(&dir.0), damaged).unwrap();
    {
        let store = crate::DictionaryStore::at_data_dir(&dir.0);
        assert_eq!(store.list().unwrap()[0].phrase, "hello");
        store.record_hits("hello").unwrap();
    }
    let quarantine = crate::fs_ops::read_dir(&dir.0)
        .unwrap()
        .map(|entry| entry.unwrap().path())
        .find(|path| {
            path.file_name()
                .unwrap()
                .to_string_lossy()
                .contains(".corrupt-")
        })
        .unwrap();
    assert_eq!(
        crate::fs_ops::read(quarantine.join(DB_FILE_NAME)).unwrap(),
        damaged
    );
    assert_eq!(
        crate::fs_ops::read(dir.0.join("dictionary.json.migrated.bak")).unwrap(),
        backup
    );
    assert_eq!(
        crate::DictionaryStore::at_data_dir(&dir.0).list().unwrap()[0].hits,
        1
    );
}

#[test]
fn zero_length_database_with_migration_evidence_is_recovered_not_treated_as_fresh() {
    let dir = Directory::new();
    dir.seed();
    {
        let store = crate::DictionaryStore::at_data_dir(&dir.0);
        assert_eq!(store.list().unwrap().len(), 1);
    }
    crate::fs_ops::write(database_path(&dir.0), []).unwrap();
    let store = crate::DictionaryStore::at_data_dir(&dir.0);
    assert_eq!(store.list().unwrap()[0].phrase, "hello");
}

#[test]
fn corrupt_database_without_backups_rebuilds_but_newer_schema_is_not_quarantined() {
    let dir = Directory::new();
    crate::fs_ops::write(database_path(&dir.0), b"broken header").unwrap();
    {
        let store = crate::DictionaryStore::at_data_dir(&dir.0);
        assert!(store.list().unwrap().is_empty());
        store.add("rebuilt".into(), None).unwrap();
    }
    let conn = Connection::open(database_path(&dir.0)).unwrap();
    conn.pragma_update(None, "user_version", SCHEMA_VERSION + 1)
        .unwrap();
    drop(conn);
    let quarantines = || {
        crate::fs_ops::read_dir(&dir.0)
            .unwrap()
            .filter(|entry| {
                entry
                    .as_ref()
                    .unwrap()
                    .file_name()
                    .to_string_lossy()
                    .contains(".corrupt-")
            })
            .count()
    };
    let before = quarantines();
    assert!(crate::DictionaryStore::at_data_dir(&dir.0).list().is_err());
    assert_eq!(quarantines(), before);
    let conn = Connection::open(database_path(&dir.0)).unwrap();
    assert_eq!(
        conn.query_row("PRAGMA user_version", [], |row| row.get::<_, i32>(0))
            .unwrap(),
        SCHEMA_VERSION + 1
    );
}

#[test]
fn batch_restore_rolls_back_every_document_after_mid_batch_failure() {
    let dir = Directory::new();
    dir.seed();
    let store = crate::DictionaryStore::at_data_dir(&dir.0);
    assert_eq!(store.list().unwrap().len(), 1);
    let dictionary = dir.0.join("dictionary.json");
    let preferences = dir.0.join("preferences.json");
    let docs = [
        (
            dictionary.as_path(),
            "dictionary.json",
            br#"[{"id":"new","phrase":"replacement"}]"#.to_vec(),
        ),
        (
            preferences.as_path(),
            "preferences.json",
            br#"{"showCapsule":false}"#.to_vec(),
        ),
    ];
    fail_next_store_write(&preferences, true);
    assert!(restore_documents(&docs).is_err());
    assert_eq!(store.list().unwrap()[0].phrase, "hello");
    assert!(debug_document_bytes(&dir.0, "preferences.json").is_none());
    restore_documents(&docs).unwrap();
    assert_eq!(store.list().unwrap()[0].phrase, "replacement");
    assert!(debug_document_bytes(&dir.0, "preferences.json").is_some());
}

#[test]
fn preference_edit_keeps_unknown_number_precision_and_escape_tokens() {
    let dir = Directory::new();
    let raw = br#"{"streamingInsertDefaultMigrated":true,"showCapsule":true,"future":{"precise":12345678901234567890.12345678901234567890,"escaped":"\u0061"}}"#;
    crate::fs_ops::write(dir.0.join("preferences.json"), raw).unwrap();
    let preferences = crate::PreferencesStore::at_data_dir_with_profile(
        &dir.0,
        &crate::PlatformProfile::portable(),
    )
    .unwrap();
    assert_eq!(
        debug_document_bytes(&dir.0, "preferences.json").unwrap(),
        raw
    );
    preferences.update(|p| p.show_capsule = false).unwrap();
    let exported =
        String::from_utf8(debug_document_bytes(&dir.0, "preferences.json").unwrap()).unwrap();
    assert!(exported.contains("12345678901234567890.12345678901234567890"));
    assert!(exported.contains(r#""escaped":"\u0061""#));
    assert!(!preferences.get().show_capsule);
}

#[test]
fn row_import_and_update_keep_unknown_json_numbers_as_raw_tokens() {
    let dir = Directory::new();
    let raw = br#"[ {"id":"one","phrase":"hello","future":{"huge":1e400,"precise":12345678901234567890.12345678901234567890}} ]"#;
    crate::fs_ops::write(dir.0.join("dictionary.json"), raw).unwrap();
    let store = crate::DictionaryStore::at_data_dir(&dir.0);
    assert_eq!(store.list().unwrap().len(), 1);
    assert_eq!(
        debug_document_bytes(&dir.0, "dictionary.json").unwrap(),
        raw
    );
    store.record_hits("hello").unwrap();
    let exported =
        String::from_utf8(debug_document_bytes(&dir.0, "dictionary.json").unwrap()).unwrap();
    assert!(exported.contains("1e400"));
    assert!(exported.contains("12345678901234567890.12345678901234567890"));
}

#[test]
fn activity_preserves_compact_structure_and_unknown_payload_across_edits() {
    let dir = Directory::new();
    let raw =
        b"{ \"2026-01-01\": 3, \"2026-01-02\": {\"count\":1,\"future\":{\"values\":[1,2,3]}} }\n";
    crate::fs_ops::write(dir.0.join("activity.json"), raw).unwrap();
    let store =
        crate::activity::ActivityStore::at_data_dir(&dir.0, &crate::PlatformProfile::portable())
            .unwrap();
    assert_eq!(debug_document_bytes(&dir.0, "activity.json").unwrap(), raw);
    store.bump("2026-01-02", 5, 10).unwrap();
    let edited: serde_json::Value =
        serde_json::from_slice(&debug_document_bytes(&dir.0, "activity.json").unwrap()).unwrap();
    assert_eq!(edited["2026-01-01"], 3);
    assert_eq!(edited["2026-01-02"]["count"], 2);
    assert_eq!(
        edited["2026-01-02"]["future"],
        serde_json::json!({"values":[1,2,3]})
    );
}

#[test]
fn v1_upgrade_recovers_exact_source_without_overwriting_newer_rows() {
    let dir = Directory::new();
    let raw = b"[ {\"id\":\"one\",\"phrase\":\"hello\",\"hitCount\":0} ]\n";
    crate::fs_ops::write(dir.0.join("dictionary.json"), raw).unwrap();
    {
        let store = crate::DictionaryStore::at_data_dir(&dir.0);
        assert_eq!(store.list().unwrap().len(), 1);
        store.record_hits("hello").unwrap();
    }
    let conn = Connection::open(database_path(&dir.0)).unwrap();
    conn.execute_batch("DROP TABLE source_document; PRAGMA user_version=1;")
        .unwrap();
    drop(conn);
    let store = crate::DictionaryStore::at_data_dir(&dir.0);
    assert_eq!(store.list().unwrap()[0].hits, 1);
    let restored: serde_json::Value =
        serde_json::from_slice(&debug_document_bytes(&dir.0, "dictionary.json").unwrap()).unwrap();
    assert_eq!(restored[0]["hitCount"], 1);
    assert!(restored[0].get("enabled").is_none());
    assert_eq!(
        crate::fs_ops::read(dir.0.join("dictionary.json.migrated.bak")).unwrap(),
        raw
    );
}

#[test]
fn interrupted_import_rejects_modified_source_and_tampered_backup() {
    let dir = Directory::new();
    dir.seed();
    {
        let store = crate::DictionaryStore::at_data_dir(&dir.0);
        assert_eq!(store.list().unwrap().len(), 1);
    }
    let original = crate::fs_ops::read(dir.0.join("dictionary.json.migrated.bak")).unwrap();
    crate::fs_ops::write(dir.0.join("dictionary.json"), b"[]").unwrap();
    assert!(crate::DictionaryStore::at_data_dir(&dir.0).list().is_err());
    assert_eq!(
        crate::fs_ops::read(dir.0.join("dictionary.json")).unwrap(),
        b"[]"
    );
    crate::fs_ops::remove_file(dir.0.join("dictionary.json")).unwrap();
    crate::fs_ops::write(dir.0.join("dictionary.json.migrated.bak"), b"[]").unwrap();
    assert!(crate::DictionaryStore::at_data_dir(&dir.0).list().is_err());
    crate::fs_ops::write(dir.0.join("dictionary.json.migrated.bak"), original).unwrap();
    assert_eq!(
        crate::DictionaryStore::at_data_dir(&dir.0)
            .list()
            .unwrap()
            .len(),
        1
    );
}

#[test]
fn pending_quarantine_resumes_before_opening_replacement_database() {
    let dir = Directory::new();
    let name = format!("{DB_FILE_NAME}.corrupt-{}", uuid::Uuid::new_v4());
    let archive = dir.0.join(&name);
    crate::fs_ops::create_dir(&archive).unwrap();
    crate::fs_ops::write(database_path(&dir.0), b"damaged main").unwrap();
    crate::fs_ops::write(dir.0.join(format!("{DB_FILE_NAME}-wal")), b"damaged WAL").unwrap();
    // Simulate a kill after archiving WAL but before moving the main DB.
    crate::fs_ops::rename(
        dir.0.join(format!("{DB_FILE_NAME}-wal")),
        archive.join(format!("{DB_FILE_NAME}-wal")),
    )
    .unwrap();
    crate::fs_ops::write(dir.0.join(format!("{DB_FILE_NAME}.recovery-pending")), name).unwrap();
    let store = crate::DictionaryStore::at_data_dir(&dir.0);
    assert!(store.list().unwrap().is_empty());
    store.add("safe new database".into(), None).unwrap();
    assert_eq!(
        crate::fs_ops::read(archive.join(DB_FILE_NAME)).unwrap(),
        b"damaged main"
    );
    assert_eq!(
        crate::fs_ops::read(archive.join(format!("{DB_FILE_NAME}-wal"))).unwrap(),
        b"damaged WAL"
    );
    assert!(!dir
        .0
        .join(format!("{DB_FILE_NAME}.recovery-pending"))
        .exists());
}

#[test]
fn invalid_profile_does_not_commit_migration_ledger() {
    let dir = Directory::new();
    crate::fs_ops::write(
        dir.0.join("expression-profile.json"),
        br#"{"version":99,"evidence":[]}"#,
    )
    .unwrap();
    assert!(crate::expression_observation::ExpressionProfileStore::at_data_dir(&dir.0).is_err());
    let db = Db::shared(&Scope::data_dir(&dir.0)).unwrap();
    assert!(legacy::ledger_rows(&db, "expression-profile.json").is_none());
    assert!(crate::fs_ops::exists(dir.0.join("expression-profile.json")).unwrap_or(false));
}

#[test]
fn subprocess_readonly_escape() {
    let Some(directory) = std::env::var_os("OPENLESS_TEST_JSON_ESCAPE_DIR") else {
        return;
    };
    let directory = PathBuf::from(directory);
    assert!(
        require_sync_ready(&directory).is_err(),
        "read-only backups are not authoritative for sync"
    );
    let store = crate::DictionaryStore::at_data_dir(&directory);
    assert_eq!(store.list().unwrap()[0].phrase, "hello");
    assert!(store.add("must fail".into(), None).is_err());
    assert!(
        crate::expression_observation::ExpressionProfileStore::reset_at_data_dir(&directory)
            .is_err()
    );
    let preferences = crate::PreferencesStore::at_data_dir_with_profile(
        &directory,
        &crate::PlatformProfile::portable(),
    )
    .unwrap();
    assert!(preferences.update(|p| p.show_capsule = false).is_err());
    for name in ["service-usage.json", "backup-only-usage.json"] {
        assert!(crate::usage_ledger::UsageLedger::reset(directory.join(name)).is_err());
    }
    assert_eq!(
        crate::fs_ops::read(directory.join("service-usage.json")).unwrap(),
        b"original usage evidence"
    );
    assert!(!crate::fs_ops::exists(directory.join("backup-only-usage.json")).unwrap_or(false));
    assert_eq!(
        crate::fs_ops::read(directory.join("backup-only-usage.json.migrated.bak")).unwrap(),
        b"backup usage evidence"
    );
    assert!(!crate::fs_ops::exists(database_path(&directory)).unwrap_or(false));
}

#[test]
fn json_escape_reads_backups_without_writing_or_opening_sqlite() {
    let dir = Directory::new();
    dir.seed();
    crate::fs_ops::rename(
        dir.0.join("dictionary.json"),
        dir.0.join("dictionary.json.migrated.bak"),
    )
    .unwrap();
    // A malformed preference also must not produce salvage backups in escape mode.
    crate::fs_ops::write(dir.0.join("preferences.json"), b"{broken").unwrap();
    crate::fs_ops::write(dir.0.join("service-usage.json"), b"original usage evidence").unwrap();
    crate::fs_ops::write(
        dir.0.join("backup-only-usage.json.migrated.bak"),
        b"backup usage evidence",
    )
    .unwrap();
    let before = crate::fs_ops::read_dir(&dir.0).unwrap().count();
    let status = std::process::Command::new(std::env::current_exe().unwrap())
        .args([
            "--exact",
            "store::safety_tests::subprocess_readonly_escape",
            "--nocapture",
        ])
        .env("OPENLESS_STORE_BACKEND", "json")
        .env("OPENLESS_TEST_JSON_ESCAPE_DIR", &dir.0)
        .status()
        .unwrap();
    assert!(status.success());
    assert_eq!(crate::fs_ops::read_dir(&dir.0).unwrap().count(), before);
    assert_eq!(
        crate::fs_ops::read(dir.0.join("preferences.json")).unwrap(),
        b"{broken"
    );
}

#[test]
fn subprocess_dictionary_writer() {
    let Some(directory) = std::env::var_os("OPENLESS_TEST_SQLITE_WRITER_DIR") else {
        return;
    };
    let directory = PathBuf::from(directory);
    crate::fs_ops::write(directory.join("child-ready"), []).unwrap();
    let started = std::time::Instant::now();
    let store = crate::DictionaryStore::at_data_dir(&directory);
    if std::env::var_os("OPENLESS_TEST_SQLITE_TIMEOUT").is_some() {
        assert!(store.record_hits("hello").is_err());
        assert!(started.elapsed() >= std::time::Duration::from_secs(4));
        return;
    }
    for _ in 0..40 {
        store.record_hits("hello").unwrap();
    }
}

#[test]
fn busy_timeout_expires_without_quarantining_a_locked_healthy_database() {
    let dir = Directory::new();
    dir.seed();
    let store = crate::DictionaryStore::at_data_dir(&dir.0);
    assert_eq!(store.list().unwrap()[0].hits, 0);
    let db = Db::shared(&Scope::data_dir(&dir.0)).unwrap();
    db.write(|_| {
        let status = std::process::Command::new(std::env::current_exe().unwrap())
            .args([
                "--exact",
                "store::safety_tests::subprocess_dictionary_writer",
                "--nocapture",
            ])
            .env("OPENLESS_TEST_SQLITE_WRITER_DIR", &dir.0)
            .env("OPENLESS_TEST_SQLITE_TIMEOUT", "1")
            .status()
            .unwrap();
        assert!(status.success());
        Ok(())
    })
    .unwrap();
    assert_eq!(store.list().unwrap()[0].hits, 0);
    assert!(!crate::fs_ops::read_dir(&dir.0).unwrap().any(|entry| entry
        .unwrap()
        .file_name()
        .to_string_lossy()
        .contains(".corrupt-")));
}

#[test]
fn cross_process_read_modify_write_waits_for_immediate_transaction_and_loses_no_hits() {
    let dir = Directory::new();
    dir.seed();
    let store = crate::DictionaryStore::at_data_dir(&dir.0);
    assert_eq!(store.list().unwrap()[0].hits, 0);
    let db = Db::shared(&Scope::data_dir(&dir.0)).unwrap();
    let mut child = db
        .write(|tx| {
            let timeout: u32 = tx
                .query_row("PRAGMA busy_timeout", [], |row| row.get(0))
                .unwrap();
            assert_eq!(timeout, 5000);
            let mut child = std::process::Command::new(std::env::current_exe().unwrap())
                .args([
                    "--exact",
                    "store::safety_tests::subprocess_dictionary_writer",
                    "--nocapture",
                ])
                .env("OPENLESS_TEST_SQLITE_WRITER_DIR", &dir.0)
                .spawn()
                .unwrap();
            let deadline = std::time::Instant::now() + std::time::Duration::from_secs(5);
            while !crate::fs_ops::exists(dir.0.join("child-ready")).unwrap_or(false) {
                assert!(std::time::Instant::now() < deadline);
                assert!(child.try_wait().unwrap().is_none());
                std::thread::sleep(std::time::Duration::from_millis(5));
            }
            std::thread::sleep(std::time::Duration::from_millis(150));
            assert!(
                child.try_wait().unwrap().is_none(),
                "child must wait for the SQLite write lock"
            );
            Ok(child)
        })
        .unwrap();
    for _ in 0..40 {
        store.record_hits("hello").unwrap();
    }
    assert!(child.wait().unwrap().success());
    assert_eq!(store.list().unwrap()[0].hits, 80);
}
