//! Regression coverage for the independent SQLite storage audit.
use super::*;
struct Directory(PathBuf);
impl Directory {
    fn new() -> Self {
        let path = std::env::temp_dir().join(format!("sqlite-review-{}", uuid::Uuid::new_v4()));
        crate::fs_ops::create_dir_all(&path).unwrap();
        Self(path)
    }
}
impl Drop for Directory {
    fn drop(&mut self) {
        let _ = crate::fs_ops::remove_dir_all(&self.0);
    }
}

#[test]
fn app_retention_counts_distinct_dates_not_application_rows() {
    let dir = Directory::new();
    let db = Db::shared(&Scope::data_dir(&dir.0)).unwrap();
    let day = |n| {
        (chrono::NaiveDate::from_ymd_opt(2023, 1, 1).unwrap() + chrono::Duration::days(n))
            .to_string()
    };
    db.write(|tx| {
        for date in 0..100 { for app in 0..10 {
            tx.execute("INSERT INTO activity_app_count(apps_file,date,app,count) VALUES('apps.json',?1,?2,1)", rusqlite::params![day(date),format!("app-{app}")]).unwrap();
        }}
        activity_rows::bump_app(tx, "apps.json", &day(99), "app-0")?;
        assert_eq!(activity_rows::load_apps(tx, "apps.json")?.len(), 100);
        for date in 100..800 { for app in 0..3 {
            tx.execute("INSERT INTO activity_app_count(apps_file,date,app,count) VALUES('apps.json',?1,?2,1)", rusqlite::params![day(date),format!("app-{app}")]).unwrap();
        }}
        activity_rows::bump_app(tx, "apps.json", &day(799), "app-0")?;
        let retained = activity_rows::load_apps(tx, "apps.json")?;
        assert_eq!(retained.len(), 731);
        assert_eq!(retained.keys().next().unwrap(), &day(69));
        assert_eq!(retained[&day(99)].len(), 10);
        assert_eq!(retained[&day(799)].len(), 3);
        Ok(())
    }).unwrap();
}

#[test]
fn subprocess_activity_snapshot_writer() {
    let Some(path) = std::env::var_os("OPENLESS_ACTIVITY_SNAPSHOT_DB") else {
        return;
    };
    let mut conn = Connection::open(path).unwrap();
    conn.busy_timeout(std::time::Duration::from_secs(5))
        .unwrap();
    let tx = conn
        .transaction_with_behavior(rusqlite::TransactionBehavior::Immediate)
        .unwrap();
    tx.execute(
        "UPDATE activity_day SET count=2,chars=20,duration_ms=200",
        [],
    )
    .unwrap();
    tx.execute(
        "UPDATE activity_source SET count=2,chars=20,duration_ms=200",
        [],
    )
    .unwrap();
    tx.commit().unwrap();
}

#[test]
fn activity_totals_and_sources_share_one_snapshot_across_process_commit() {
    let dir = Directory::new();
    let db = Db::shared(&Scope::data_dir(&dir.0)).unwrap();
    db.write(|tx| {
        tx.execute("INSERT INTO activity_day(date,count,chars,duration_ms) VALUES('2026-01-01',1,10,100)", []).unwrap();
        tx.execute("INSERT INTO activity_source(date,source,count,chars,duration_ms) VALUES('2026-01-01','device',1,10,100)", []).unwrap();
        Ok(())
    }).unwrap();
    let path = db.path().to_path_buf();
    activity_rows::AFTER_TOTALS.with(|hook| {
        *hook.borrow_mut() = Some(Box::new(move || {
            assert!(std::process::Command::new(std::env::current_exe().unwrap())
                .args([
                    "--exact",
                    "store::review_tests::subprocess_activity_snapshot_writer",
                    "--nocapture"
                ])
                .env("OPENLESS_ACTIVITY_SNAPSHOT_DB", path)
                .status()
                .unwrap()
                .success());
        }))
    });
    let old = db.read(activity_rows::load_days).unwrap();
    assert_eq!(old["2026-01-01"].stats.count, 1);
    assert_eq!(
        old["2026-01-01"].stats,
        old["2026-01-01"].source_contributions["device"]
    );
    let new = db.read(activity_rows::load_days).unwrap();
    assert_eq!(new["2026-01-01"].stats.count, 2);
    assert_eq!(
        new["2026-01-01"].stats,
        new["2026-01-01"].source_contributions["device"]
    );
}

#[test]
fn local_history_above_cloud_limit_migrates_exactly() {
    let dir = Directory::new();
    let raw = serde_json::to_vec(&serde_json::json!([{"id":"large", "createdAt":"2026-01-01T00:00:00Z", "rawTranscript":"x".repeat(16*1024*1024), "finalText":"done", "mode":"light", "insertStatus":"inserted"}])).unwrap();
    assert!(raw.len() > crate::cloud_sync_e2ee_documents::MAX_JSON_BYTES);
    crate::fs_ops::write(dir.0.join("history.json"), &raw).unwrap();
    let store = crate::HistoryStore::at_data_dir(&dir.0);
    assert_eq!(
        store.list().unwrap()[0].raw_transcript.len(),
        16 * 1024 * 1024
    );
    assert_eq!(debug_document_bytes(&dir.0, "history.json").unwrap(), raw);
    assert_eq!(
        crate::fs_ops::read(dir.0.join("history.json.migrated.bak")).unwrap(),
        raw
    );
}

fn assert_large_history_readonly(directory: &std::path::Path) {
    let store = crate::HistoryStore::at_data_dir(directory);
    let sessions = store
        .list()
        .expect("valid local history remains readable above the import/cloud limits");
    assert_eq!(sessions.len(), 1);
    assert_eq!(sessions[0].id, "oversized");
    assert_eq!(sessions[0].raw_transcript, "local compatibility record");
    assert_eq!(sessions[0].final_text, "preserve this history");
    assert!(store.delete("oversized").is_err());
    assert!(store.clear().is_err());
}

#[test]
fn subprocess_large_history_json_escape() {
    let Some(directory) = std::env::var_os("OPENLESS_TEST_LARGE_LEGACY_DIR") else {
        return;
    };
    assert_large_history_readonly(std::path::Path::new(&directory));
}

#[test]
fn above_local_budget_stays_legacy_readonly_without_ledger_or_retirement() {
    use std::io::Write;
    let dir = Directory::new();
    let path = dir.0.join("history.json");
    let mut file = crate::fs_ops::create_file(&path).unwrap();
    file.write_all(br#"[{"id":"oversized","createdAt":"2026-01-01T00:00:00Z","rawTranscript":"local compatibility record","finalText":"preserve this history","mode":"light","insertStatus":"inserted"}]"#).unwrap();
    // Legal JSON padding, not a sparse/invalid file: list() must actually parse
    // a record from a file larger than the real 256 MiB migration budget.
    let padding = vec![b' '; 1024 * 1024];
    for _ in 0..256 {
        file.write_all(&padding).unwrap();
    }
    drop(file);
    let before = path.metadata().unwrap().len();
    assert!(before > legacy::LOCAL_MIGRATION_MAX_BYTES);
    let doc = DocHandle::open(&Scope::data_dir(&dir.0), "history.json");
    assert!(doc.is_legacy_fallback());
    assert_large_history_readonly(&dir.0);
    assert!(std::process::Command::new(std::env::current_exe().unwrap())
        .args([
            "--exact",
            "store::review_tests::subprocess_large_history_json_escape",
            "--nocapture"
        ])
        .env("OPENLESS_STORE_BACKEND", "json")
        .env("OPENLESS_TEST_LARGE_LEGACY_DIR", &dir.0)
        .status()
        .unwrap()
        .success());
    assert!(doc.store(|_| Ok(())).is_err());
    assert!(legacy::ledger_rows(&doc.db, "history.json").is_none());
    assert_eq!(path.metadata().unwrap().len(), before);
    assert!(!crate::fs_ops::exists(dir.0.join("history.json.migrated.bak")).unwrap_or(false));
}

#[test]
fn lossy_recovery_requires_explicit_offline_approval_and_each_recovery_rearms_guard() {
    for backup in [false, true] {
        let dir = Directory::new();
        if backup {
            crate::fs_ops::write(
                dir.0.join("dictionary.json"),
                br#"[{"id":"old","phrase":"old"}]"#,
            )
            .unwrap();
        }
        {
            let store = crate::DictionaryStore::at_data_dir(&dir.0);
            store.add("newer SQL-only entry".into(), None).unwrap();
            if backup {
                store.remove("old").unwrap();
            }
        }
        crate::fs_ops::write(database_path(&dir.0), b"damaged").unwrap();
        {
            let store = crate::DictionaryStore::at_data_dir(&dir.0);
            let rows = store.list().unwrap();
            assert_eq!(rows.len(), usize::from(backup));
            assert!(recovery_status(&dir.0).unwrap().unwrap().sync_blocked);
            let error = require_sync_ready(&dir.0).unwrap_err();
            assert_eq!(error.details.unwrap()["recoveryRequired"], true);
            store.add("local inspection/edit".into(), None).unwrap();
            assert!(require_sync_ready(&dir.0).is_err());
            assert!(accept_recovered_local_data_for_sync(&dir.0).is_err());
        }
        assert!(require_sync_ready(&dir.0).is_err());
        accept_recovered_local_data_for_sync(&dir.0).unwrap();
        require_sync_ready(&dir.0).unwrap();
        crate::fs_ops::write(database_path(&dir.0), b"damaged again").unwrap();
        let store = crate::DictionaryStore::at_data_dir(&dir.0);
        store.list().unwrap();
        assert!(require_sync_ready(&dir.0).is_err());
    }
}

#[test]
fn interrupted_split_archival_resumes_before_reading_a_main_file_without_its_wal() {
    use sha2::Digest;
    let dir = Directory::new();
    write_document_payload(&dir.0, "preferences.json", br#"{"showCapsule":true}"#).unwrap();
    let payload = r#"{"showCapsule":false}"#;
    DocHandle::open(
        &Scope::file(dir.0.join("preferences.json")),
        "preferences.json",
    )
    .store_document(payload)
    .unwrap();
    let token = hex::encode(sha2::Sha256::digest(payload.as_bytes()));
    let conn = Connection::open(database_path(&dir.0)).unwrap();
    conn.execute(
        "INSERT INTO store_meta(key,value) VALUES('split_preferences_adopted',?1)",
        [&token],
    )
    .unwrap();
    drop(conn);
    crate::fs_ops::write(dir.0.join(".preferences-consolidation-pending"), token).unwrap();
    assert!(revert_data_dir(&dir.0, true)
        .unwrap_err()
        .message
        .contains("pending store maintenance"));
    // The WAL move already completed at the point of interruption. Do not
    // reopen the old main DB to infer authority from its now-incomplete state.
    crate::fs_ops::write(
        dir.0.join("preferences.json.sqlite3.consolidated.bak-wal"),
        b"archived WAL evidence",
    )
    .unwrap();
    let preferences = crate::PreferencesStore::at_data_dir_with_profile(
        &dir.0,
        &crate::PlatformProfile::portable(),
    )
    .unwrap();
    assert!(preferences.get().show_capsule);
    assert!(
        !crate::fs_ops::exists(dir.0.join(".preferences-consolidation-pending")).unwrap_or(false)
    );
    assert!(!crate::fs_ops::exists(dir.0.join("preferences.json.sqlite3")).unwrap_or(false));
    assert_eq!(
        crate::fs_ops::read(dir.0.join("preferences.json.sqlite3.consolidated.bak-wal")).unwrap(),
        b"archived WAL evidence"
    );
}

#[test]
fn split_preferences_conflicts_require_source_choice_and_preserve_unselected_data() {
    for choice in [
        SplitPreferencesChoice::Shared,
        SplitPreferencesChoice::Standalone,
    ] {
        let dir = Directory::new();
        write_document_payload(
            &dir.0,
            "preferences.json",
            br#"{"showCapsule":true,"origin":"shared"}"#,
        )
        .unwrap();
        let source = Scope::file(dir.0.join("preferences.json"));
        DocHandle::open(&source, "preferences.json")
            .store_document(r#"{"showCapsule":false,"origin":"standalone"}"#)
            .unwrap();
        assert!(crate::PreferencesStore::at_data_dir_with_profile(
            &dir.0,
            &crate::PlatformProfile::portable()
        )
        .is_err());
        resolve_split_preferences(&dir.0, choice).unwrap();
        let raw = debug_document_bytes(&dir.0, "preferences.json").unwrap();
        let chosen: serde_json::Value = serde_json::from_slice(&raw).unwrap();
        assert_eq!(
            chosen["origin"],
            match choice {
                SplitPreferencesChoice::Shared => "shared",
                SplitPreferencesChoice::Standalone => "standalone",
            }
        );
        assert!(dir
            .0
            .join("preferences.json.sqlite3.consolidated.bak")
            .exists());
        assert!(!crate::fs_ops::exists(dir.0.join("preferences.json.sqlite3")).unwrap_or(false));
        let conn = Connection::open_with_flags(
            dir.0.join("preferences.json.sqlite3.consolidated.bak"),
            rusqlite::OpenFlags::SQLITE_OPEN_READ_ONLY,
        )
        .unwrap();
        let original: String = conn
            .query_row(
                "SELECT payload FROM store_document WHERE name='preferences.json'",
                [],
                |row| row.get(0),
            )
            .unwrap();
        assert!(original.contains("standalone"));
    }
}
