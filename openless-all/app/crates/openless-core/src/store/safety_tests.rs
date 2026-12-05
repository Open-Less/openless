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
