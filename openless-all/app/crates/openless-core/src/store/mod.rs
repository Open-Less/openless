//! SQLite-backed persistence for every structured OpenLess store.
//!
//! One database (`<data_dir>/openless.sqlite3`, WAL) replaces the per-store
//! `*.json` files. Binary and cryptographic material stays on the filesystem:
//! `encrypted-sync/`, `models/`, `recordings/`, `style-pack-assets/`, `rime/`
//! and the temporary `history-materials/` are untouched.
//!
//! Original JSON bytes are retained independently of typed SQL projections.
//! Unchanged exports are byte-exact; edits patch known fields without rewriting
//! unknown JSON values. Per-document import validates its typed read-back
//! inside the transaction containing the migration ledger; only then is the
//! source retired as `*.migrated.bak`. Rollback archives the database and copies
//! backups back without consuming the evidence.
//!
//! The store keeps the *virtual path* of each legacy file (`<name>.json`) as its
//! sync-gate identity. `cloud_sync_e2ee_store::gate` therefore keeps working
//! unchanged: tracked files, `MutationPermit`, exclusive restore permits and the
//! `encrypted-sync/` journal all still address the same logical documents.

mod legacy;
mod recovery;
#[cfg(test)]
mod review_tests;
mod rows;
#[cfg(test)]
mod safety_tests;
mod schema;
mod source;
mod split_preferences;
#[cfg(test)]
mod tests;

pub(crate) use rows::activity as activity_rows;
pub(crate) use rows::corrections as correction_rows;
pub(crate) use rows::dictionary as dictionary_rows;
pub(crate) use rows::history as history_rows;
pub(crate) use rows::style_packs as style_pack_rows;
pub(crate) use rows::usage as usage_rows;

use std::path::{Path, PathBuf};
use std::sync::{Arc, Mutex, OnceLock, Weak};

use rusqlite::Connection;
use serde::de::DeserializeOwned;
use sha2::Digest;

use crate::errors::{BackendError, BackendErrorCode};
use crate::persistence::persistence_error;

pub use recovery::{
    accept_recovered_local_data_for_sync, recovery_status, require_sync_ready, RecoveryStatus,
};
pub use split_preferences::{resolve_split_preferences, SplitPreferencesChoice};

/// An inaccessible file is not an absent migration or recovery marker.
fn path_exists(path: impl AsRef<Path>) -> Result<bool, BackendError> {
    crate::fs_ops::exists(path).map_err(|_| persistence_error("inspect store path"))
}

/// Database file name inside a data directory.
pub const DB_FILE_NAME: &str = "openless.sqlite3";
/// Cross-process migration guard, mirroring the existing `.startup.lock` pattern.
pub(crate) const MIGRATION_LOCK_FILE: &str = ".store-migration.lock";
/// Current on-disk schema version, recorded in `PRAGMA user_version`.
pub const SCHEMA_VERSION: i32 = 2;

/// Which logical scope a document belongs to.
///
/// Production always uses [`Scope::DataDir`] so every document shares one
/// database. [`Scope::File`] keeps standalone (test) stores isolated: the
/// database lives next to the JSON file and holds exactly that one document.
#[derive(Clone, Debug, PartialEq, Eq)]
pub(crate) enum Scope {
    DataDir(PathBuf),
    File(PathBuf),
}

impl Scope {
    pub(crate) fn data_dir(data_dir: impl Into<PathBuf>) -> Self {
        Self::DataDir(data_dir.into())
    }

    pub(crate) fn file(path: impl Into<PathBuf>) -> Self {
        Self::File(path.into())
    }

    pub(crate) fn is_empty(&self) -> bool {
        match self {
            Self::DataDir(dir) => dir.as_os_str().is_empty(),
            Self::File(path) => path.as_os_str().is_empty(),
        }
    }

    pub(crate) fn directory(&self) -> PathBuf {
        match self {
            Self::DataDir(dir) => dir.clone(),
            Self::File(path) => path
                .parent()
                .filter(|parent| !parent.as_os_str().is_empty())
                .map(Path::to_path_buf)
                .unwrap_or_default(),
        }
    }

    /// The virtual (legacy) path of a document. This is the sync-gate key.
    pub(crate) fn document_path(&self, name: &str) -> PathBuf {
        match self {
            Self::DataDir(dir) => dir.join(name),
            Self::File(path) => path.clone(),
        }
    }

    pub(crate) fn db_path(&self) -> PathBuf {
        match self {
            Self::DataDir(dir) => dir.join(DB_FILE_NAME),
            Self::File(path) => {
                let mut name = path
                    .file_name()
                    .map(|name| name.to_string_lossy().into_owned())
                    .unwrap_or_else(|| DB_FILE_NAME.to_string());
                name.push_str(".sqlite3");
                path.with_file_name(name)
            }
        }
    }

    fn registry_key(&self) -> PathBuf {
        self.db_path()
    }
}

/// Open databases, keyed by file path and held weakly so an idle store closes.
type DbRegistry = Mutex<Vec<(PathBuf, Weak<Db>)>>;

fn registry() -> &'static DbRegistry {
    static REGISTRY: OnceLock<DbRegistry> = OnceLock::new();
    REGISTRY.get_or_init(|| Mutex::new(Vec::new()))
}

/// A shared SQLite connection pool handle for one database file.
///
/// `rusqlite::Connection` is `Send` but not `Sync`, so a single connection is
/// kept behind a mutex. Every write uses `BEGIN IMMEDIATE`, which is what makes
/// concurrent processes (IME process + application process) safe.
pub(crate) struct Db {
    path: PathBuf,
    conn: Mutex<Connection>,
    // A rollback must not unlink a database still used by another process.
    _lease: Option<crate::fs_ops::File>,
}

impl Db {
    /// Opens (or reuses) the database for a scope.
    pub(crate) fn shared(scope: &Scope) -> Result<Arc<Self>, BackendError> {
        if !scope.is_empty()
            && std::env::var_os("OPENLESS_STORE_BACKEND").as_deref()
                == Some(std::ffi::OsStr::new("json"))
        {
            return Err(persistence_error("JSON escape backend cannot open SQLite"));
        }
        if scope.is_empty() {
            // Memory-only fallback: never cached, never persisted.
            return Ok(Arc::new(Self::open_connection(PathBuf::new(), false)?));
        }
        if let Scope::DataDir(directory) = scope {
            split_preferences::consolidate(directory, None)?;
        }
        let key = scope.registry_key();
        let mut slots = registry()
            .lock()
            .unwrap_or_else(std::sync::PoisonError::into_inner);
        slots.retain(|(_, weak)| weak.strong_count() > 0);
        if let Some(existing) = slots
            .iter()
            .find(|(path, _)| path == &key)
            .and_then(|(_, weak)| weak.upgrade())
        {
            return Ok(existing);
        }
        let secure = matches!(scope, Scope::DataDir(_));
        let opened = Self::open_connection(key.clone(), secure);
        let db = Arc::new(match opened {
            Ok(db) => db,
            Err(error) => {
                if !recovery::quarantine(&key)? {
                    return Err(error);
                }
                Self::open_connection(key.clone(), secure)?
            }
        });
        slots.push((key, Arc::downgrade(&db)));
        Ok(db)
    }

    fn open_connection(path: PathBuf, secure_directory: bool) -> Result<Self, BackendError> {
        Self::open_connection_inner(path, secure_directory, true)
    }

    fn open_connection_inner(
        path: PathBuf,
        secure_directory: bool,
        acquire_lease: bool,
    ) -> Result<Self, BackendError> {
        let directory = path.parent().map(Path::to_path_buf).unwrap_or_default();
        if !directory.as_os_str().is_empty() {
            crate::fs_ops::create_dir_all(&directory)
                .map_err(|_| persistence_error("create store directory"))?;
            // Arbitrary-path stores may live in a shared parent (e.g. /tmp).
            // Only the explicitly owned data directory may be chmod'ed.
            if secure_directory {
                crate::fs_ops::set_private_directory_permissions(&directory)
                    .map_err(|_| persistence_error("secure store directory"))?;
            }
        }
        if !path.as_os_str().is_empty() {
            recovery::resume(&path)?;
        }
        let lease = if path.as_os_str().is_empty() || !acquire_lease {
            None
        } else {
            let file = crate::fs_ops::OpenOptions::new()
                .read(true)
                .write(true)
                .create(true)
                .truncate(false)
                .open(directory.join(".store-lifecycle.lock"))
                .map_err(|_| persistence_error("open store lifecycle lock"))?;
            file.try_lock_shared()
                .map_err(|_| persistence_error("store maintenance in progress"))?;
            if path_exists(directory.join(".store-revert-pending.json"))? {
                return Err(persistence_error(
                    "store revert pending; resume revert_data_dir",
                ));
            }
            Some(file)
        };
        if !path.as_os_str().is_empty() && recovery::truncated_with_evidence(&path) {
            return Err(persistence_error("store truncated after legacy migration"));
        }
        if !path.as_os_str().is_empty() {
            // Set permissions before SQLite creates a WAL (its mode derives
            // from the database file); never expose initial payloads as 0644.
            match crate::fs_ops::create_private_file(&path) {
                Ok(file) => drop(file),
                Err(error) if error.kind() == std::io::ErrorKind::AlreadyExists => {}
                Err(_) => return Err(persistence_error("create private store database")),
            }
            crate::fs_ops::set_private_file_permissions(&path)
                .map_err(|_| persistence_error("secure store database"))?;
        }
        let conn = if path.as_os_str().is_empty() {
            Connection::open_in_memory()
        } else {
            Connection::open(&path)
        }
        .map_err(|_| persistence_error("open store database"))?;
        let db = Self {
            path,
            conn: Mutex::new(conn),
            _lease: lease,
        };
        db.configure()?;
        db.harden_permissions();
        Ok(db)
    }

    fn configure(&self) -> Result<(), BackendError> {
        let conn = self
            .conn
            .lock()
            .unwrap_or_else(std::sync::PoisonError::into_inner);
        conn.busy_timeout(std::time::Duration::from_secs(5))
            .map_err(|_| persistence_error("configure store busy timeout"))?;
        if !recovery::check(&conn)? {
            return Err(persistence_error("store integrity check failed"));
        }
        let mode: String = conn
            .query_row("PRAGMA journal_mode = WAL", [], |row| row.get(0))
            .map_err(|_| persistence_error("configure store WAL"))?;
        if mode != "wal" && mode != "memory" {
            conn.pragma_update(None, "journal_mode", "DELETE")
                .map_err(|_| persistence_error("configure store rollback journal"))?;
        }
        conn.pragma_update(None, "synchronous", "FULL")
            .map_err(|_| persistence_error("configure store durability"))?;
        conn.execute_batch(
            "PRAGMA foreign_keys = ON;
             PRAGMA wal_autocheckpoint = 400;
             PRAGMA cache_size = -2000;
             PRAGMA temp_store = MEMORY;",
        )
        .map_err(|_| persistence_error("configure store database"))?;
        drop(conn);
        schema::apply(self)?;
        Ok(())
    }

    fn harden_permissions(&self) {
        if self.path.as_os_str().is_empty() {
            return;
        }
        let _ = crate::fs_ops::set_private_file_permissions(&self.path);
        for suffix in ["-wal", "-shm"] {
            let mut name = self
                .path
                .file_name()
                .map(|name| name.to_string_lossy().into_owned())
                .unwrap_or_default();
            name.push_str(suffix);
            let _ = crate::fs_ops::set_private_file_permissions(&self.path.with_file_name(name));
        }
    }

    pub(crate) fn path(&self) -> &Path {
        &self.path
    }

    /// Runs `operation` while holding the connection; no transaction is opened.
    pub(crate) fn read<T>(
        &self,
        operation: impl FnOnce(&Connection) -> Result<T, BackendError>,
    ) -> Result<T, BackendError> {
        let conn = self
            .conn
            .lock()
            .map_err(|_| persistence_error("store connection lock"))?;
        operation(&conn)
    }

    /// Runs `operation` inside `BEGIN IMMEDIATE`, committing on success.
    pub(crate) fn write<T>(
        &self,
        operation: impl FnOnce(&rusqlite::Transaction<'_>) -> Result<T, BackendError>,
    ) -> Result<T, BackendError> {
        let mut conn = self
            .conn
            .lock()
            .map_err(|_| persistence_error("store connection lock"))?;
        let tx = conn
            .transaction_with_behavior(rusqlite::TransactionBehavior::Immediate)
            .map_err(|_| persistence_error("begin store transaction"))?;
        let before = tx.total_changes();
        let result = operation(&tx)?;
        if !recording_automatic() && tx.total_changes() != before {
            store_meta_set(&tx, "last_write_ms", &now_ms().to_string())?;
            // Never infer safety from wall-clock ordering: writes may happen in
            // the same millisecond, and clocks can move backwards.
            store_meta_set(&tx, "user_write", "1")?;
        }
        tx.commit()
            .map_err(|_| persistence_error("commit store transaction"))?;
        Ok(result)
    }

    /// Latest document modification time, used by the sync adapter.
    pub(crate) fn documents_modified_at(&self, names: &[&str]) -> Option<i64> {
        self.read(|conn| {
            let placeholders = std::iter::repeat_n("?", names.len())
                .collect::<Vec<_>>()
                .join(",");
            let sql = format!(
                "SELECT MAX(updated_at_ms) FROM store_document WHERE name IN ({placeholders})"
            );
            let mut stmt = conn
                .prepare(&sql)
                .map_err(|_| persistence_error("read store document timestamps"))?;
            let params: Vec<&dyn rusqlite::ToSql> = names
                .iter()
                .map(|name| name as &dyn rusqlite::ToSql)
                .collect();
            let mut value: Option<i64> = stmt
                .query_row(params.as_slice(), |row| row.get(0))
                .map_err(|_| persistence_error("read store document timestamps"))?;
            // Row-backed repositories do not have a store_document payload.
            for name in names {
                let stamp = store_meta_get(conn, &format!("modified_at:{name}"))
                    .and_then(|text| text.parse::<i64>().ok());
                value = value.max(stamp);
            }
            Ok(value)
        })
        .ok()
        .flatten()
    }
}

impl Drop for Db {
    fn drop(&mut self) {
        if let Ok(conn) = self.conn.lock() {
            let _: Result<String, _> = conn.query_row("PRAGMA optimize", [], |row| row.get(0));
            let _: Result<String, _> =
                conn.query_row("PRAGMA wal_checkpoint(TRUNCATE)", [], |row| row.get(0));
        }
    }
}

thread_local! {
    /// Depth of store-opening normalisation writes.
    static AUTOMATIC_DEPTH: std::cell::Cell<u32> = const { std::cell::Cell::new(0) };
}

struct AutomaticGuard;

impl Drop for AutomaticGuard {
    fn drop(&mut self) {
        AUTOMATIC_DEPTH.with(|depth| depth.set(depth.get().saturating_sub(1)));
    }
}

/// Marks writes made while opening or normalising a store as reproducible, so
/// they do not block `revert_data_dir` (they are not user data).
pub(crate) fn automatic_mutation<T>(operation: impl FnOnce() -> T) -> T {
    AUTOMATIC_DEPTH.with(|depth| depth.set(depth.get() + 1));
    let _guard = AutomaticGuard;
    operation()
}

fn recording_automatic() -> bool {
    AUTOMATIC_DEPTH.with(|depth| depth.get() > 0)
}

pub(crate) fn now_ms() -> i64 {
    std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .map(|duration| duration.as_millis() as i64)
        .unwrap_or_default()
}

fn store_meta_set(
    tx: &rusqlite::Transaction<'_>,
    key: &str,
    value: &str,
) -> Result<(), BackendError> {
    tx.execute(
        "INSERT INTO store_meta(key, value) VALUES(?1, ?2)
         ON CONFLICT(key) DO UPDATE SET value = excluded.value",
        rusqlite::params![key, value],
    )
    .map_err(|_| persistence_error("record store metadata"))?;
    Ok(())
}

pub(crate) fn store_meta_get(conn: &Connection, key: &str) -> Option<String> {
    use rusqlite::OptionalExtension;
    conn.query_row(
        "SELECT value FROM store_meta WHERE key = ?1",
        [key],
        |row| row.get::<_, String>(0),
    )
    .optional()
    .ok()
    .flatten()
}

/// Why a document is not served from the database.
#[derive(Clone)]
enum Backing {
    Database,
    /// The legacy file exists but cannot be migrated losslessly. The store keeps
    /// reading it and refuses to write, exactly like the previous
    /// `Unsupported` behaviour.
    LegacyFile {
        code: BackendErrorCode,
        message: String,
    },
    /// The database itself is unusable; every operation fails with this error.
    Unavailable {
        code: BackendErrorCode,
        message: String,
    },
}

/// Handle to one logical document (a legacy JSON file name) inside the store.
pub(crate) struct DocHandle {
    db: Arc<Db>,
    name: String,
    path: PathBuf,
    data_dir: PathBuf,
    data_dir_scope: bool,
    readonly_source: Option<PathBuf>,
    backing: Backing,
}

impl DocHandle {
    /// Opens the document, migrating its legacy file when necessary.
    ///
    /// Construction never fails: an unusable store is remembered and reported on
    /// every operation, which keeps the historical infallible constructors
    /// (`HistoryStore::at_path` and friends) intact.
    pub(crate) fn open(scope: &Scope, name: &str) -> Self {
        let path = scope.document_path(name);
        Self::open_at(scope, name, path)
    }

    /// Opens a sibling document that shares the scope's database but not the
    /// primary file name (for example an `activity-apps*.json` companion).
    pub(crate) fn open_sibling(scope: &Scope, name: &str) -> Self {
        let path = match scope {
            Scope::DataDir(dir) => dir.join(name),
            Scope::File(path) => path.with_file_name(name),
        };
        Self::open_at(scope, name, path)
    }

    fn open_at(scope: &Scope, name: &str, path: PathBuf) -> Self {
        let data_dir = scope.directory();
        if std::env::var_os("OPENLESS_STORE_BACKEND").as_deref()
            == Some(std::ffi::OsStr::new("json"))
        {
            // Escape mode does not open SQLite, migrate, rename, or create any
            // filesystem state. Original JSON or its evidence is strictly read-only.
            let source = if crate::fs_ops::exists(&path).unwrap_or(false) {
                path.clone()
            } else {
                path.with_file_name(format!(
                    "{}.migrated.bak",
                    path.file_name().unwrap_or_default().to_string_lossy()
                ))
            };
            return Self {
                db: Db::shared(&Scope::file(PathBuf::new())).expect("in-memory SQLite"),
                name: name.to_string(),
                path,
                data_dir,
                data_dir_scope: matches!(scope, Scope::DataDir(_)),
                readonly_source: Some(source),
                backing: Backing::LegacyFile {
                    code: BackendErrorCode::Unsupported,
                    message: "JSON escape backend is read-only".into(),
                },
            };
        }
        let db = match Db::shared(scope) {
            Ok(db) => db,
            Err(error) => {
                log::error!("[store] cannot open the database: {}", error.message);
                let memory =
                    Db::shared(&Scope::File(PathBuf::new())).expect("in-memory store always opens");
                return Self {
                    db: memory,
                    name: name.to_string(),
                    path,
                    data_dir,
                    data_dir_scope: matches!(scope, Scope::DataDir(_)),
                    readonly_source: None,
                    backing: Backing::Unavailable {
                        code: error.code,
                        message: error.message,
                    },
                };
            }
        };
        let mut handle = Self {
            db,
            name: name.to_string(),
            path,
            data_dir,
            data_dir_scope: matches!(scope, Scope::DataDir(_)),
            readonly_source: None,
            backing: Backing::Database,
        };
        match legacy::migrate(&handle.db, &handle.name, &handle.path, &handle.data_dir) {
            Ok(
                legacy::Outcome::Migrated
                | legacy::Outcome::AlreadyMigrated
                | legacy::Outcome::Absent,
            ) => {}
            Ok(legacy::Outcome::Unsupported(error)) => {
                log::warn!(
                    "[store] keeping legacy {} on the filesystem: {}",
                    handle.path.display(),
                    error.message
                );
                handle.backing = Backing::LegacyFile {
                    code: error.code,
                    message: error.message,
                };
            }
            Err(error) => {
                log::error!("[store] migration failed: {}", error.message);
                handle.backing = Backing::Unavailable {
                    code: error.code,
                    message: error.message,
                };
            }
        }
        handle
    }

    /// Opens a document without touching any legacy file (in-memory stores).
    pub(crate) fn memory(name: &str) -> Self {
        Self::open(&Scope::File(PathBuf::new()), name)
    }

    /// The virtual path that identifies this document to the sync gate.
    pub(crate) fn path(&self) -> &Path {
        &self.path
    }

    pub(crate) fn directory(&self) -> &Path {
        &self.data_dir
    }

    pub(crate) fn belongs_to_data_dir(&self) -> bool {
        self.data_dir_scope
    }

    /// True when writes reach a database (false for the in-memory fallback).
    pub(crate) fn is_persistent(&self) -> bool {
        !self.path.as_os_str().is_empty()
    }

    fn failure(&self) -> Option<BackendError> {
        match &self.backing {
            Backing::Database => None,
            Backing::LegacyFile { code, message } | Backing::Unavailable { code, message } => {
                Some(BackendError::new(*code, message.clone()))
            }
        }
    }

    pub(crate) fn is_readonly_json(&self) -> bool {
        self.readonly_source.is_some()
    }

    fn source_path(&self) -> &Path {
        self.readonly_source.as_deref().unwrap_or(&self.path)
    }

    /// True when the legacy JSON file is still authoritative.
    pub(crate) fn is_legacy_fallback(&self) -> bool {
        matches!(self.backing, Backing::LegacyFile { .. })
    }

    /// Runs a read against the database, or against the legacy file when the
    /// document could not be migrated.
    pub(crate) fn load_rows<T: DeserializeOwned + serde::Serialize>(
        &self,
        aliases: &[&str],
        load: impl FnOnce(&Connection) -> Result<Vec<T>, BackendError>,
    ) -> Result<Vec<T>, BackendError> {
        match &self.backing {
            Backing::Database => self.db.read(load),
            Backing::LegacyFile { .. } => {
                crate::persistence::read_lossless_rows(self.source_path(), aliases)
            }
            Backing::Unavailable { code, message } => {
                Err(BackendError::new(*code, message.clone()))
            }
        }
    }

    /// Usage is a versioned object containing records, unlike array-backed
    /// history/dictionary files. Use its owner parser in legacy/escape mode too.
    pub(crate) fn load_usage_records(
        &self,
    ) -> Result<Vec<crate::usage_ledger::UsageRecord>, BackendError> {
        if self.is_legacy_fallback() {
            return match self.document_bytes()? {
                Some(bytes) if !bytes.is_empty() => rows::usage::parse_legacy(&bytes),
                _ => Ok(Vec::new()),
            };
        }
        self.read(rows::usage::load_all)
    }

    /// Runs a read against the database only.
    pub(crate) fn read<T>(
        &self,
        operation: impl FnOnce(&Connection) -> Result<T, BackendError>,
    ) -> Result<T, BackendError> {
        if let Some(error) = self.failure() {
            return Err(error);
        }
        self.db.read(operation)
    }

    /// Runs a write transaction. Legacy-file documents are read-only.
    pub(crate) fn store<T>(
        &self,
        operation: impl FnOnce(&rusqlite::Transaction<'_>) -> Result<T, BackendError>,
    ) -> Result<T, BackendError> {
        if let Some(error) = self.failure() {
            return Err(error);
        }
        if take_test_fault(&self.path, false) {
            return Err(persistence_error("fixture pre-write failure"));
        }
        let result = self.db.write(|tx| {
            let before = tx.total_changes();
            let result = operation(tx)?;
            let changed = tx.total_changes() != before;
            if changed {
                store_meta_set(
                    tx,
                    &format!("modified_at:{}", self.name),
                    &now_ms().to_string(),
                )?;
            }
            Ok((result, changed))
        });
        if matches!(&result, Ok((_, true))) && !recording_automatic() {
            crate::cloud_sync_e2ee_store::gate::note_successful_write(self.path());
        }
        let result = result.map(|(value, _)| value);
        if take_test_fault(&self.path, true) {
            return Err(BackendError::new(
                BackendErrorCode::OutcomeUnknown,
                "fixture post-write failure",
            ));
        }
        result
    }

    /// Reads and edits a document under the same cross-process write lock.
    pub(crate) fn update_document<T>(
        &self,
        update: impl FnOnce(Option<&str>) -> Result<(String, T), BackendError>,
    ) -> Result<T, BackendError> {
        if let Some(error) = self.failure() {
            return Err(error);
        }
        if take_test_fault(&self.path, false) {
            return Err(persistence_error("fixture pre-write failure"));
        }
        let (result, changed) = self.db.write(|tx| {
            use rusqlite::OptionalExtension;
            let previous: Option<String> = tx
                .query_row(
                    "SELECT payload FROM store_document WHERE name=?1",
                    [&self.name],
                    |row| row.get(0),
                )
                .optional()
                .map_err(|_| persistence_error("read document for update"))?;
            let (payload, result) = update(previous.as_deref())?;
            let payload = if self.name == "preferences.json" {
                match previous.as_deref().filter(|text| !text.is_empty()) {
                    Some(previous) => source::patch_text(previous, &payload)?,
                    None => payload,
                }
            } else {
                payload
            };
            let changed = previous.as_deref() != Some(&payload);
            if changed {
                rows::insert(tx, &self.name, &rows::Prepared::Document(payload))?;
                store_meta_set(
                    tx,
                    &format!("modified_at:{}", self.name),
                    &now_ms().to_string(),
                )?;
            }
            Ok((result, changed))
        })?;
        if changed {
            crate::cloud_sync_e2ee_store::gate::note_successful_write(self.path());
        }
        if take_test_fault(&self.path, true) {
            return Err(BackendError::new(
                BackendErrorCode::OutcomeUnknown,
                "fixture post-write failure",
            ));
        }
        Ok(result)
    }

    /// Raw document payload text, if the document exists.
    pub(crate) fn document(&self) -> Result<Option<String>, BackendError> {
        if self.is_legacy_fallback() {
            return match crate::fs_ops::read(self.source_path()) {
                Ok(bytes) => Ok(Some(
                    String::from_utf8(bytes)
                        .map_err(|_| persistence_error("decode store document"))?,
                )),
                Err(error) if error.kind() == std::io::ErrorKind::NotFound => Ok(None),
                Err(_) => Err(persistence_error("read store document")),
            };
        }
        self.read(|conn| {
            use rusqlite::OptionalExtension;
            conn.query_row(
                "SELECT payload FROM store_document WHERE name = ?1",
                [self.name.as_str()],
                |row| row.get::<_, String>(0),
            )
            .optional()
            .map_err(|_| persistence_error("read store document"))
        })
    }

    /// Raw document payload bytes, if the document exists.
    pub(crate) fn document_bytes(&self) -> Result<Option<Vec<u8>>, BackendError> {
        if !self.is_legacy_fallback() && rows::is_row_document(&self.name) {
            return self.read(|conn| rows::export_bytes(conn, &self.name).map(Some));
        }
        Ok(self.document()?.map(String::into_bytes))
    }

    /// Replaces the document payload. Returns whether the payload changed.
    pub(crate) fn store_document(&self, payload: &str) -> Result<bool, BackendError> {
        let name = self.name.clone();
        if let Some(error) = self.failure() {
            return Err(error);
        }
        if take_test_fault(&self.path, false) {
            return Err(persistence_error("fixture pre-write failure"));
        }
        let result = self.db.write(move |tx| {
            let previous: Option<String> = {
                use rusqlite::OptionalExtension;
                tx.query_row(
                    "SELECT payload FROM store_document WHERE name = ?1",
                    [name.as_str()],
                    |row| row.get(0),
                )
                .optional()
                .map_err(|_| persistence_error("read store document"))?
            };
            if previous.as_deref() == Some(payload) {
                return Ok(false);
            }
            tx.execute(
                "INSERT INTO store_document(name, payload, revision, updated_at_ms)
                 VALUES(?1, ?2, 1, ?3)
                 ON CONFLICT(name) DO UPDATE SET
                     payload = excluded.payload,
                     revision = store_document.revision + 1,
                     updated_at_ms = excluded.updated_at_ms",
                rusqlite::params![name, payload, now_ms()],
            )
            .map_err(|_| persistence_error("write store document"))?;
            Ok(true)
        });
        if take_test_fault(&self.path, true) {
            return Err(BackendError::new(
                BackendErrorCode::OutcomeUnknown,
                "fixture post-write failure",
            ));
        }
        result
    }

    /// Loads the activity day buckets (documents are not row-typed here).
    pub(crate) fn load_days(
        &self,
    ) -> Result<std::collections::BTreeMap<String, crate::activity::DayBucket>, BackendError> {
        if self.is_legacy_fallback() {
            let bytes = self.document_bytes()?.unwrap_or_default();
            return rows::parse_activity(&bytes);
        }
        if let Some(error) = self.failure() {
            return Err(error);
        }
        self.db.read(rows::activity::load_days)
    }

    /// Loads the per-application counters of this document.
    pub(crate) fn load_apps(
        &self,
    ) -> Result<
        std::collections::BTreeMap<String, std::collections::BTreeMap<String, u32>>,
        BackendError,
    > {
        if self.is_legacy_fallback() {
            let bytes = self.document_bytes()?.unwrap_or_default();
            return rows::parse_apps(&bytes);
        }
        if let Some(error) = self.failure() {
            return Err(error);
        }
        let name = self.name.clone();
        self.db
            .read(move |conn| rows::activity::load_apps(conn, &name))
    }

    /// Parses a single-object document, preserving unknown fields.
    pub(crate) fn load_object<T: DeserializeOwned + serde::Serialize + Default>(
        &self,
    ) -> Result<T, BackendError> {
        let Some(payload) = self.document()? else {
            return Ok(T::default());
        };
        if payload.is_empty() {
            return Ok(T::default());
        }
        let raw: serde_json::Value =
            serde_json::from_str(&payload).map_err(|_| persistence_error("decode JSON store"))?;
        let value: T = serde_json::from_value(raw.clone())
            .map_err(|_| persistence_error("decode JSON store"))?;
        let canonical =
            serde_json::to_value(&value).map_err(|_| persistence_error("encode JSON store"))?;
        crate::persistence::ensure_lossless_value(&raw, &canonical, &[])?;
        Ok(value)
    }

    /// Stores a single-object document with the legacy pretty formatting.
    pub(crate) fn write_object<T: serde::Serialize>(&self, value: &T) -> Result<(), BackendError> {
        let text = serde_json::to_string_pretty(value)
            .map_err(|_| persistence_error("encode JSON store"))?;
        self.write_document_text(&text)
    }

    /// Stores raw document text (already canonical JSON).
    pub(crate) fn write_document_text(&self, text: &str) -> Result<(), BackendError> {
        crate::persistence::guarded_write(self.path(), || {
            if self.name == "preferences.json" {
                self.update_document(|previous| {
                    let payload = match previous.filter(|text| !text.is_empty()) {
                        Some(previous) => source::patch_text(previous, text)?,
                        None => text.to_string(),
                    };
                    let changed = previous != Some(payload.as_str());
                    Ok((payload, changed))
                })
            } else {
                self.store_document(text)
            }
        })
    }
}

static TEST_FAULTS: std::sync::LazyLock<Mutex<std::collections::BTreeMap<PathBuf, bool>>> =
    std::sync::LazyLock::new(|| Mutex::new(std::collections::BTreeMap::new()));

/// Test seam: makes the next store write to `path` fail. `after_commit` keeps
/// the committed data and reports an unknown outcome, which is how hosts model
/// a crash between commit and acknowledgement.
#[doc(hidden)]
pub fn fail_next_store_write(path: &Path, after_commit: bool) {
    TEST_FAULTS
        .lock()
        .unwrap()
        .insert(path.to_path_buf(), after_commit);
}

#[cfg(test)]
pub(crate) fn fail_next_write(path: &Path, after_commit: bool) {
    fail_next_store_write(path, after_commit);
}

fn take_test_fault(path: &Path, after_commit: bool) -> bool {
    let mut faults = TEST_FAULTS.lock().unwrap();
    if faults.get(path) == Some(&after_commit) {
        faults.remove(path);
        true
    } else {
        false
    }
}

/// Atomically replaces structured documents belonging to one data directory.
/// All inputs and backing states are validated before the first SQL write.
pub(crate) fn restore_documents(documents: &[(&Path, &str, Vec<u8>)]) -> Result<(), BackendError> {
    let directory = documents
        .first()
        .and_then(|(path, _, _)| path.parent())
        .ok_or_else(|| persistence_error("restore data directory unavailable"))?;
    if documents.iter().any(|(path, name, _)| {
        path.parent() != Some(directory) || path.file_name().and_then(|s| s.to_str()) != Some(*name)
    }) {
        return Err(persistence_error(
            "restore documents must share one database",
        ));
    }
    let scope = Scope::data_dir(directory);
    let mut prepared = Vec::new();
    for (path, name, bytes) in documents {
        let handle = DocHandle::open(&scope, name);
        if let Some(error) = handle.failure() {
            return Err(error);
        }
        prepared.push((handle, rows::prepare(name, bytes)?));
        if take_test_fault(path, false) {
            return Err(persistence_error("fixture restore failure"));
        }
    }
    let db = Db::shared(&scope)?;
    db.write(|tx| {
        for ((handle, prepared), (_, name, bytes)) in prepared.iter().zip(documents) {
            rows::insert(tx, name, prepared)?;
            if rows::load_value(tx, name)? != prepared.expected() {
                return Err(persistence_error("restored document does not round trip"));
            }
            if rows::is_row_document(name) {
                source::record(tx, name, bytes, &prepared.expected())?;
            }
            store_meta_set(tx, &format!("modified_at:{name}"), &now_ms().to_string())?;
            if take_test_fault(handle.path(), true) {
                return Err(persistence_error("fixture mid-restore failure"));
            }
        }
        Ok(())
    })?;
    for (path, _, _) in documents {
        crate::cloud_sync_e2ee_store::gate::note_successful_write(path);
    }
    Ok(())
}

/// Reads a document payload that belongs to a standalone (file-scoped) store.
pub fn file_document_bytes(path: &Path, name: &str) -> Option<Vec<u8>> {
    let doc = DocHandle::open(&Scope::file(path.to_path_buf()), name);
    doc.document_bytes().ok().flatten()
}

#[cfg(test)]
pub(crate) fn debug_file_document_bytes(path: &Path, name: &str) -> Option<Vec<u8>> {
    file_document_bytes(path, name)
}

/// Raw JSON text of a standalone (file-scoped) document, covering row-backed
/// documents such as `service-usage.json` as well.
#[cfg(test)]
pub(crate) fn debug_file_document_text(path: &Path, name: &str) -> Option<String> {
    let db = Db::shared(&Scope::file(path.to_path_buf())).ok()?;
    let value = db.read(|conn| rows::load_value(conn, name)).ok()?;
    Some(match value {
        serde_json::Value::String(text) => text,
        other => other.to_string(),
    })
}

/// Payload writer for a standalone (file-scoped) store, used by hosts and tests
/// that model an update written by another process.
pub fn write_file_document(path: &Path, name: &str, contents: &[u8]) -> Result<(), BackendError> {
    let doc = DocHandle::open(&Scope::file(path.to_path_buf()), name);
    let text = String::from_utf8(contents.to_vec())
        .map_err(|_| persistence_error("decode store document"))?;
    doc.store_document(&text).map(|_| ())
}

/// Materialize a staged copy through the same migration and journal replay as a normal launch.
pub fn import_local_documents(directory: &Path, names: &[&str]) -> Result<(), BackendError> {
    let scope = Scope::data_dir(directory);
    let db = Db::shared(&scope)?;
    for name in names {
        if Path::new(name).file_name().and_then(|file| file.to_str()) != Some(*name) {
            return Err(persistence_error("invalid local document name"));
        }
        let doc = DocHandle::open(&scope, name);
        if let Some(error) = doc.failure() {
            return Err(error);
        }
        if doc.is_legacy_fallback() {
            return Err(persistence_error("legacy document cannot be imported losslessly"));
        }
    }
    drop(db);
    Ok(())
}

/// Writes a document payload owned by a data directory.
pub fn write_document_payload(
    data_dir: &Path,
    name: &str,
    contents: &[u8],
) -> Result<(), BackendError> {
    let doc = DocHandle::open(&Scope::data_dir(data_dir.to_path_buf()), name);
    let text = String::from_utf8(contents.to_vec())
        .map_err(|_| persistence_error("decode store document"))?;
    doc.store_document(&text).map(|_| ())
}

/// Canonical JSON of a migrated document, covering row-backed documents such as
/// `activity.json` or an `activity-apps*.json` companion.
pub fn document_json(data_dir: &Path, name: &str) -> Option<serde_json::Value> {
    let db = Db::shared(&Scope::data_dir(data_dir)).ok()?;
    db.read(|conn| rows::load_value(conn, name)).ok()
}

/// Stable fingerprint of a migrated document, covering rows and payloads alike.
///
/// Diagnostics helper: hosts and tests use it to compare "the stored document"
/// without depending on the on-disk representation.
pub fn document_fingerprint(data_dir: &Path, name: &str) -> Option<String> {
    let db = Db::shared(&Scope::data_dir(data_dir)).ok()?;
    let value = db.read(|conn| rows::load_value(conn, name)).ok()?;
    Some(hex::encode(sha2::Sha256::digest(
        serde_json::to_vec(&value).ok()?,
    )))
}

/// Reads a raw row payload, for tests that inspect the authoritative column.
#[cfg(test)]
pub(crate) fn debug_row_payload(data_dir: &Path, table: &str, id: &str) -> Option<String> {
    let db = Db::shared(&Scope::data_dir(data_dir)).ok()?;
    db.read(|conn| {
        use rusqlite::OptionalExtension;
        let payload: Option<String> = conn
            .query_row(
                &format!("SELECT payload FROM {table} WHERE id = ?1"),
                [id],
                |row| row.get(0),
            )
            .optional()
            .map_err(|_| persistence_error("read store row"))?;
        Ok(payload)
    })
    .ok()
    .flatten()
}

/// Overwrites a row payload directly, for tests that simulate data written by a
/// build which knows fields this one cannot represent.
#[cfg(test)]
pub(crate) fn debug_set_row_payload(data_dir: &Path, table: &str, id: &str, payload: &str) {
    let db = Db::shared(&Scope::data_dir(data_dir)).unwrap();
    db.write(|tx| {
        tx.execute(
            &format!("UPDATE {table} SET payload = ?1 WHERE id = ?2"),
            rusqlite::params![payload, id],
        )
        .map_err(|_| persistence_error("write store row"))?;
        Ok(())
    })
    .unwrap();
}

/// Writes a document payload directly, for tests that simulate an external edit.
#[cfg(test)]
pub(crate) fn debug_write_document(
    data_dir: &Path,
    name: &str,
    contents: &[u8],
) -> Result<(), BackendError> {
    let doc = DocHandle::open(&Scope::data_dir(data_dir), name);
    let text = String::from_utf8(contents.to_vec())
        .map_err(|_| persistence_error("decode store document"))?;
    doc.store_document(&text).map(|_| ())
}

/// Latest modification timestamp of the synced documents, as RFC 3339.
pub fn documents_modified_at(data_dir: &Path, names: &[&str]) -> Option<String> {
    let db = Db::shared(&Scope::data_dir(data_dir)).ok()?;
    let millis = db.documents_modified_at(names)?;
    chrono::DateTime::<chrono::Utc>::from_timestamp_millis(millis).map(|time| time.to_rfc3339())
}

/// Reads a document payload without opening the owning store, for diagnostics
/// and legacy assertions.
pub fn debug_document_bytes(data_dir: &Path, name: &str) -> Option<Vec<u8>> {
    let db = Db::shared(&Scope::data_dir(data_dir)).ok()?;
    db.read(|conn| {
        if rows::is_row_document(name) {
            return rows::export_bytes(conn, name).map(Some);
        }
        use rusqlite::OptionalExtension;
        let payload: Option<String> = conn
            .query_row(
                "SELECT payload FROM store_document WHERE name = ?1",
                [name],
                |row| row.get(0),
            )
            .optional()
            .map_err(|_| persistence_error("read store document"))?;
        Ok(payload
            .map(String::into_bytes)
            .or_else(|| crate::fs_ops::read(data_dir.join(name)).ok()))
    })
    .ok()
    .flatten()
}

/// Path of the database file for a data directory.
pub fn database_path(data_dir: &Path) -> PathBuf {
    data_dir.join(DB_FILE_NAME)
}

/// Reverts the data directory to its legacy JSON layout.
///
/// The database is archived with `VACUUM INTO`, then every `*.migrated.bak`
/// is renamed back. Backups are never deleted, and `force` is required when
/// data was written after the migration.
pub fn revert_data_dir(data_dir: &Path, force: bool) -> Result<Vec<PathBuf>, BackendError> {
    use std::io::Write;
    if std::env::var_os("OPENLESS_STORE_BACKEND").as_deref() == Some(std::ffi::OsStr::new("json")) {
        return Err(persistence_error("JSON escape backend is read-only"));
    }
    // Every live Db owns a shared lease, including those in other processes.
    let lease = crate::fs_ops::OpenOptions::new()
        .read(true)
        .write(true)
        .create(true)
        .truncate(false)
        .open(data_dir.join(".store-lifecycle.lock"))
        .map_err(|_| persistence_error("open store lifecycle lock"))?;
    lease
        .try_lock()
        .map_err(|_| persistence_error("close all stores before reverting"))?;
    let db_path = data_dir.join(DB_FILE_NAME);
    for marker in [
        format!("{DB_FILE_NAME}.recovery-pending"),
        ".preferences-consolidation-pending".into(),
    ] {
        if crate::fs_ops::exists(data_dir.join(marker))
            .map_err(|_| persistence_error("inspect pending maintenance"))?
        {
            return Err(persistence_error(
                "finish pending store maintenance before reverting",
            ));
        }
    }
    let marker = data_dir.join(".store-revert-pending.json");
    #[derive(serde::Serialize, serde::Deserialize)]
    struct RevertPlan {
        names: Vec<String>,
        archive: String,
    }
    let plan: RevertPlan = if path_exists(&marker)? {
        serde_json::from_slice(
            &crate::fs_ops::read(&marker).map_err(|_| persistence_error("read pending revert"))?,
        )
        .map_err(|_| persistence_error("decode pending revert"))?
    } else {
        if !path_exists(&db_path)? {
            return Err(persistence_error("no store database to revert"));
        }
        let conn = Connection::open(&db_path)
            .map_err(|_| persistence_error("open database for revert"))?;
        if !force && store_meta_get(&conn, "user_write").is_some() {
            return Err(BackendError::new(
                BackendErrorCode::InvalidArgument,
                "store_changed_since_migration",
            ));
        }
        let names = {
            let mut stmt = conn
                .prepare("SELECT legacy_name FROM migration_source ORDER BY legacy_name")
                .map_err(|_| persistence_error("read migration ledger"))?;
            let names = stmt
                .query_map([], |row| row.get::<_, String>(0))
                .map_err(|_| persistence_error("read migration ledger"))?
                .collect::<Result<Vec<_>, _>>()
                .map_err(|_| persistence_error("read migration ledger"))?;
            names
        };
        if names.is_empty() {
            return Err(persistence_error("no migrated documents to revert"));
        }
        for name in &names {
            if Path::new(name).components().count() != 1
                || !crate::fs_ops::is_file(data_dir.join(format!("{name}.migrated.bak")))
                || path_exists(data_dir.join(name))?
            {
                return Err(persistence_error(
                    "missing backup or conflicting legacy file",
                ));
            }
        }
        let archive = format!("{DB_FILE_NAME}.reverted-{}", uuid::Uuid::new_v4());
        conn.execute(
            "VACUUM INTO ?1",
            [data_dir.join(&archive).to_string_lossy().as_ref()],
        )
        .map_err(|_| persistence_error("archive store database"))?;
        crate::persistence::ensure_durable_file(&data_dir.join(&archive))?;
        let busy: i64 = conn
            .query_row("PRAGMA wal_checkpoint(TRUNCATE)", [], |r| r.get(0))
            .map_err(|_| persistence_error("checkpoint store for revert"))?;
        if busy != 0 {
            return Err(persistence_error("store checkpoint busy"));
        }
        drop(conn);
        let plan = RevertPlan { names, archive };
        let bytes =
            serde_json::to_vec(&plan).map_err(|_| persistence_error("encode revert plan"))?;
        crate::persistence::atomic_write(&marker, &bytes)?;
        plan
    };
    // Marker is durable before publishing any legacy files. Normal startup
    // refuses it; re-running this function completes the same plan.
    if Path::new(&plan.archive).components().count() != 1
        || !crate::fs_ops::is_file(data_dir.join(&plan.archive))
    {
        return Err(persistence_error("invalid revert archive"));
    }
    let mut restored = Vec::new();
    for name in &plan.names {
        if Path::new(name).components().count() != 1 {
            return Err(persistence_error("invalid revert document"));
        }
        let bytes = crate::fs_ops::read(data_dir.join(format!("{name}.migrated.bak")))
            .map_err(|_| persistence_error("read legacy backup"))?;
        let target = data_dir.join(name);
        if path_exists(&target)? {
            if crate::fs_ops::read(&target).ok().as_deref() != Some(bytes.as_slice()) {
                return Err(persistence_error("conflicting legacy file during revert"));
            }
        } else {
            let temporary = data_dir.join(format!(".revert-{}", uuid::Uuid::new_v4()));
            let mut file = crate::fs_ops::create_private_file(&temporary)
                .map_err(|_| persistence_error("stage legacy backup"))?;
            file.write_all(&bytes)
                .and_then(|_| file.sync_all())
                .map_err(|_| persistence_error("flush legacy backup"))?;
            drop(file);
            crate::fs_ops::rename(&temporary, &target)
                .map_err(|_| persistence_error("publish legacy backup"))?;
        }
        restored.push(target);
    }
    crate::fs_ops::sync_directory(data_dir)
        .map_err(|_| persistence_error("flush restored files"))?;
    // Retain the original database as well as the independent VACUUM snapshot.
    if path_exists(&db_path)? {
        crate::fs_ops::rename(
            &db_path,
            data_dir.join(format!("{}.original", plan.archive)),
        )
        .map_err(|_| persistence_error("retire reverted database"))?;
    }
    for suffix in ["-wal", "-shm"] {
        let path = data_dir.join(format!("{DB_FILE_NAME}{suffix}"));
        if path_exists(&path)? {
            crate::fs_ops::rename(&path, data_dir.join(format!("{}{suffix}", plan.archive)))
                .map_err(|_| persistence_error("archive reverted database sidecar"))?;
        }
    }
    crate::fs_ops::sync_directory(data_dir)
        .map_err(|_| persistence_error("flush reverted database archive"))?;
    crate::fs_ops::remove_file(&marker).map_err(|_| persistence_error("finish store revert"))?;
    crate::fs_ops::sync_directory(data_dir)
        .map_err(|_| persistence_error("flush completed revert"))?;
    Ok(restored)
}
