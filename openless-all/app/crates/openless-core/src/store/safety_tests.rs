//! Regression tests for migration/revert failure boundaries.
use super::*;

struct Directory(PathBuf);
impl Directory {
    fn new() -> Self {
        let path =
            std::env::temp_dir().join(format!("openless-sqlite-safety-{}", uuid::Uuid::new_v4()));
        std::fs::create_dir_all(&path).unwrap();
        Self(path)
    }
    fn seed(&self) {
        std::fs::write(
            self.0.join("dictionary.json"),
            br#"[{"id":"one","phrase":"hello","enabled":true,"hits":0,"createdAt":""}]"#,
        )
        .unwrap();
    }
}
impl Drop for Directory {
    fn drop(&mut self) {
        let _ = std::fs::remove_dir_all(&self.0);
    }
}

#[test]
fn duplicate_id_import_rolls_back_rows_and_ledger_together() {
    let dir = Directory::new();
    let bytes = br#"[{"id":"same","phrase":"first"},{"id":"same","phrase":"second"}]"#;
    std::fs::write(dir.0.join("dictionary.json"), bytes).unwrap();
    let store = crate::DictionaryStore::at_data_dir(&dir.0);
    assert!(store.add("never overwrite".into(), None).is_err());
    let db = Db::shared(&Scope::data_dir(&dir.0)).unwrap();
    assert!(legacy::ledger_rows(&db, "dictionary.json").is_none());
    assert!(db.read(rows::dictionary::load_all).unwrap().is_empty());
    assert_eq!(std::fs::read(dir.0.join("dictionary.json")).unwrap(), bytes);
    assert!(!dir.0.join("dictionary.json.migrated.bak").exists());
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
    std::fs::write(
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
    assert!(!dir.0.join(".store-revert-pending.json").exists());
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
    let backup = std::fs::read(dir.0.join("dictionary.json.migrated.bak")).unwrap();
    let damaged = b"not a SQLite database: injected broken header";
    std::fs::write(database_path(&dir.0), damaged).unwrap();
    {
        let store = crate::DictionaryStore::at_data_dir(&dir.0);
        assert_eq!(store.list().unwrap()[0].phrase, "hello");
        store.record_hits("hello").unwrap();
    }
    let quarantine = std::fs::read_dir(&dir.0).unwrap().map(|entry| entry.unwrap().path())
        .find(|path| path.file_name().unwrap().to_string_lossy().contains(".corrupt-")).unwrap();
    assert_eq!(std::fs::read(quarantine.join(DB_FILE_NAME)).unwrap(), damaged);
    assert_eq!(std::fs::read(dir.0.join("dictionary.json.migrated.bak")).unwrap(), backup);
    assert_eq!(crate::DictionaryStore::at_data_dir(&dir.0).list().unwrap()[0].hits, 1);
}

#[test]
fn corrupt_database_without_backups_rebuilds_but_newer_schema_is_not_quarantined() {
    let dir = Directory::new();
    std::fs::write(database_path(&dir.0), b"broken header").unwrap();
    {
        let store = crate::DictionaryStore::at_data_dir(&dir.0);
        assert!(store.list().unwrap().is_empty());
        store.add("rebuilt".into(), None).unwrap();
    }
    let conn = Connection::open(database_path(&dir.0)).unwrap();
    conn.pragma_update(None, "user_version", SCHEMA_VERSION + 1).unwrap();
    drop(conn);
    let quarantines = || std::fs::read_dir(&dir.0).unwrap().filter(|entry| entry.as_ref().unwrap().file_name().to_string_lossy().contains(".corrupt-")).count();
    let before = quarantines();
    assert!(crate::DictionaryStore::at_data_dir(&dir.0).list().is_err());
    assert_eq!(quarantines(), before);
    let conn = Connection::open(database_path(&dir.0)).unwrap();
    assert_eq!(conn.query_row("PRAGMA user_version", [], |row| row.get::<_, i32>(0)).unwrap(), SCHEMA_VERSION + 1);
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
        (dictionary.as_path(), "dictionary.json", br#"[{"id":"new","phrase":"replacement"}]"#.to_vec()),
        (preferences.as_path(), "preferences.json", br#"{"showCapsule":false}"#.to_vec()),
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
fn subprocess_dictionary_writer() {
    let Some(directory) = std::env::var_os("OPENLESS_TEST_SQLITE_WRITER_DIR") else { return };
    let directory = PathBuf::from(directory);
    std::fs::write(directory.join("child-ready"), []).unwrap();
    let store = crate::DictionaryStore::at_data_dir(&directory);
    for _ in 0..40 { store.record_hits("hello").unwrap(); }
}

#[test]
fn cross_process_read_modify_write_waits_for_immediate_transaction_and_loses_no_hits() {
    let dir = Directory::new();
    dir.seed();
    let store = crate::DictionaryStore::at_data_dir(&dir.0);
    assert_eq!(store.list().unwrap()[0].hits, 0);
    let db = Db::shared(&Scope::data_dir(&dir.0)).unwrap();
    let mut child = db.write(|tx| {
        let timeout: u32 = tx.query_row("PRAGMA busy_timeout", [], |row| row.get(0)).unwrap();
        assert_eq!(timeout, 5000);
        let mut child = std::process::Command::new(std::env::current_exe().unwrap())
            .args(["--exact", "store::safety_tests::subprocess_dictionary_writer", "--nocapture"])
            .env("OPENLESS_TEST_SQLITE_WRITER_DIR", &dir.0).spawn().unwrap();
        let deadline = std::time::Instant::now() + std::time::Duration::from_secs(5);
        while !dir.0.join("child-ready").exists() {
            assert!(std::time::Instant::now() < deadline);
            assert!(child.try_wait().unwrap().is_none());
            std::thread::sleep(std::time::Duration::from_millis(5));
        }
        std::thread::sleep(std::time::Duration::from_millis(150));
        assert!(child.try_wait().unwrap().is_none(), "child must wait for the SQLite write lock");
        Ok(child)
    }).unwrap();
    for _ in 0..40 { store.record_hits("hello").unwrap(); }
    assert!(child.wait().unwrap().success());
    assert_eq!(store.list().unwrap()[0].hits, 80);
}
