//! One-time, lossless, atomic and idempotent import of legacy JSON stores.
//!
//! Algorithm (per document):
//!
//! 1. Bail out when the `migration_source` ledger already records the document.
//! 2. Otherwise read the legacy file, hash it, and parse it with the store's own
//!    strictness. A file that cannot be represented losslessly is left untouched
//!    and the store keeps reading it directly.
//! 3. Insert every record **and** the ledger row inside a single
//!    `BEGIN IMMEDIATE` transaction.
//! 4. Read the data back and compare it with the parsed value.
//! 5. Only then rename `name.json` to `name.json.migrated.bak` and fsync the
//!    directory.
//!
//! A crash between step 3 and 5 leaves the database authoritative; the next start
//! completes the rename without importing again. The backup files are evidence
//! and are never deleted automatically.

use crate::fs_ops::{self as fs, File, OpenOptions};
use std::io::Read;
use std::path::{Path, PathBuf};

use sha2::{Digest, Sha256};

use crate::errors::{BackendError, BackendErrorCode};
use crate::persistence::persistence_error;

use super::rows;
use super::{now_ms, Db, MIGRATION_LOCK_FILE};

#[derive(Debug)]
pub(crate) enum Outcome {
    /// No legacy file, nothing to do (fresh installation).
    Absent,
    /// The ledger already recorded it (possibly completing a pending rename).
    AlreadyMigrated,
    /// The document was imported by this call.
    Migrated,
    /// The file exists but cannot be imported losslessly; it stays authoritative.
    Unsupported(BackendError),
}

/// Migration lock guard; the file lock is released when dropped.
struct MigrationLock {
    _file: Option<File>,
}

impl MigrationLock {
    fn acquire(data_dir: &Path) -> Result<Self, BackendError> {
        if data_dir.as_os_str().is_empty() {
            return Ok(Self { _file: None });
        }
        fs::create_dir_all(data_dir).map_err(|_| persistence_error("create store directory"))?;
        let path = data_dir.join(MIGRATION_LOCK_FILE);
        let file = OpenOptions::new()
            .read(true)
            .write(true)
            .create(true)
            .truncate(false)
            .open(&path)
            .map_err(|_| persistence_error("open store migration lock"))?;
        file.lock()
            .map_err(|_| persistence_error("lock store migration"))?;
        Ok(Self { _file: Some(file) })
    }
}

fn backup_path(path: &Path) -> PathBuf {
    let mut name = path
        .file_name()
        .map(|name| name.to_string_lossy().into_owned())
        .unwrap_or_default();
    name.push_str(".migrated.bak");
    path.with_file_name(name)
}

fn sha256(bytes: &[u8]) -> String {
    hex::encode(Sha256::digest(bytes))
}

fn ledger_lookup(db: &Db, name: &str) -> Result<Option<String>, BackendError> {
    db.read(|conn| {
        use rusqlite::OptionalExtension;
        conn.query_row(
            "SELECT sha256 FROM migration_source WHERE legacy_name = ?1",
            [name],
            |row| row.get::<_, String>(0),
        )
        .optional()
        .map_err(|_| persistence_error("read migration ledger"))
    })
}

/// Renames an already-imported legacy file to its `.migrated.bak` evidence.
fn finish_rename(path: &Path, data_dir: &Path) -> Result<(), BackendError> {
    if !super::path_exists(path)? {
        return Ok(());
    }
    let backup = backup_path(path);
    if super::path_exists(&backup)? {
        // A previous run was interrupted between the two renames; the database is
        // authoritative, so retire the duplicate copy under a unique name
        // instead of overwriting the existing evidence.
        let unique = backup.with_file_name(format!(
            "{}.{}",
            backup
                .file_name()
                .map(|name| name.to_string_lossy().into_owned())
                .unwrap_or_default(),
            uuid::Uuid::new_v4().simple()
        ));
        fs::rename(path, &unique).map_err(|_| persistence_error("retire legacy store file"))?;
    } else {
        fs::rename(path, &backup).map_err(|_| persistence_error("retire legacy store file"))?;
    }
    let _ = crate::fs_ops::sync_directory(data_dir);
    Ok(())
}

/// Imports one legacy document when needed.
pub(crate) fn migrate(
    db: &Db,
    name: &str,
    path: &Path,
    data_dir: &Path,
) -> Result<Outcome, BackendError> {
    if path.as_os_str().is_empty() {
        return Ok(Outcome::Absent);
    }
    if let Some(digest) = ledger_lookup(db, name)? {
        if super::path_exists(path)? && sha256(&read_limited(path)?) != digest {
            return Err(persistence_error(
                "legacy source changed after import; preserve both copies",
            ));
        }
        let backup = backup_path(path);
        if super::path_exists(&backup)? && sha256(&read_limited(&backup)?) != digest {
            return Err(persistence_error("migrated backup hash mismatch"));
        }
        if rows::is_row_document(name) {
            // v1 retained only typed rows. Rehydrate the original source from
            // hash-verified evidence without replacing any newer SQL values.
            let source = if super::path_exists(&backup)? {
                &backup
            } else {
                path
            };
            if super::path_exists(source)? {
                let bytes = read_limited(source)?;
                let prepared = rows::prepare(name, &bytes)?;
                super::automatic_mutation(|| {
                    db.write(|tx| {
                        let exists: bool = tx
                            .query_row(
                                "SELECT EXISTS(SELECT 1 FROM source_document WHERE name=?1)",
                                [name],
                                |row| row.get(0),
                            )
                            .map_err(|_| persistence_error("check original source"))?;
                        if !exists {
                            super::source::record(tx, name, &bytes, &prepared.expected())?;
                        }
                        Ok(())
                    })
                })?;
            }
        }
        // The database is authoritative from here on. While a restore journal is
        // pending, leave any stale copy in place and retire it on the next start.
        if !crate::cloud_sync_e2ee_store::gate::recovery_pending_for_path(path) {
            finish_rename(path, data_dir)?;
        }
        return Ok(Outcome::AlreadyMigrated);
    }
    let backup = backup_path(path);
    let recovered = super::recovery::recovered(db.path());
    let backup_source = !super::path_exists(path)? && recovered && super::path_exists(&backup)?;
    // A first recording checkpoint could be journalled before any JSON snapshot.
    let mut wal_name = path.as_os_str().to_owned();
    wal_name.push(".wal");
    let wal = Path::new(&wal_name);
    let has_wal = name == "history.json" && super::path_exists(wal)?;
    if !super::path_exists(path)? && !backup_source {
        // `*.migrated.bak` left behind while the ledger has no record means the
        // database was rebuilt or restored while the JSON file was already
        // retired. Refuse to guess which copy is authoritative.
        if super::path_exists(backup_path(path))? {
            return Err(BackendError::new(
                BackendErrorCode::Persistence,
                "legacy store backup present without migration record",
            ));
        }
        if !has_wal {
            return Ok(Outcome::Absent);
        }
    }
    // Import a verified copy even when an encrypted journal exists: recovery
    // needs a writable database. Preserve the original bytes until the journal
    // completes; a later open retires them against the original ledger hash.
    if super::path_exists(&backup)? && !backup_source {
        // Both the live file and the backup exist while the ledger is empty: a
        // stale writer recreated the file. Never import twice.
        return Err(BackendError::new(
            BackendErrorCode::Persistence,
            "legacy store present after migration",
        ));
    }
    let _lock = MigrationLock::acquire(data_dir)?;
    if ledger_lookup(db, name)?.is_some() {
        if !crate::cloud_sync_e2ee_store::gate::recovery_pending_for_path(path) {
            finish_rename(path, data_dir)?;
        }
        return Ok(Outcome::AlreadyMigrated);
    }
    let source = if backup_source { &backup } else { path };
    let snapshot = if super::path_exists(source)? {
        read_limited(source)
    } else if has_wal && !backup_source {
        Ok(Vec::new())
    } else {
        return Ok(Outcome::Absent);
    };
    let bytes = match snapshot {
        Ok(bytes) => bytes,
        Err(error) if !backup_source && rows::is_unsupported(&error) => {
            return Ok(Outcome::Unsupported(error))
        }
        Err(error) => return Err(error),
    };
    let digest = sha256(&bytes);
    let mut prepared = match rows::prepare(name, &bytes) {
        Ok(prepared) => prepared,
        Err(error) if backup_source => return Err(error),
        Err(error) => return Ok(Outcome::Unsupported(error)),
    };
    // Retain original bytes and their pre-replay projection. Exports patch
    // journal changes onto the source, preserving unknown snapshot fields.
    let baseline = if has_wal {
        let original = prepared.expected();
        if let rows::Prepared::History(sessions) = &mut prepared {
            crate::history::replay_legacy_wal(sessions, &bytes, &read_limited(wal)?)?;
        }
        Some(original)
    } else {
        None
    };
    let expected = prepared.expected();
    let record_count = prepared.rows();
    let import = super::automatic_mutation(|| {
        db.write(|tx| {
            if has_wal {
                let populated: bool = tx
                    .query_row("SELECT EXISTS(SELECT 1 FROM history_session)", [], |row| {
                        row.get(0)
                    })
                    .map_err(|_| persistence_error("check history before WAL import"))?;
                if populated {
                    return Err(persistence_error(
                        "legacy WAL conflicts with existing history",
                    ));
                }
            }
            rows::insert(tx, name, &prepared)?;
            // Validate under the same write transaction: a failed read-back must
            // roll back both the imported rows and the idempotency ledger.
            if rows::load_value(tx, name)? != expected {
                return Err(BackendError::new(
                    BackendErrorCode::Unsupported,
                    "migrated store does not round trip",
                ));
            }
            if rows::is_row_document(name) {
                super::source::record(tx, name, &bytes, baseline.as_ref().unwrap_or(&expected))?;
            }
            tx.execute(
                "INSERT OR REPLACE INTO migration_source
                 (legacy_name, sha256, bytes, rows, migrated_at_ms)
             VALUES(?1, ?2, ?3, ?4, ?5)",
                rusqlite::params![name, digest, bytes.len() as i64, record_count, now_ms()],
            )
            .map_err(|_| persistence_error("record migration ledger"))?;
            super::store_meta_set(tx, &format!("modified_at:{name}"), &now_ms().to_string())?;
            Ok(())
        })
    });
    if let Err(error) = import {
        // The transaction rolled back: nothing was written.
        if rows::is_unsupported(&error) && !backup_source {
            return Ok(Outcome::Unsupported(error));
        }
        return Err(error);
    }
    db.read(|conn| {
        let busy: i64 = conn
            .query_row("PRAGMA wal_checkpoint(TRUNCATE)", [], |row| row.get(0))
            .map_err(|_| persistence_error("checkpoint migrated store"))?;
        if busy != 0 {
            return Err(persistence_error(
                "migration checkpoint busy; retry startup",
            ));
        }
        Ok(())
    })?;
    if !backup_source && !crate::cloud_sync_e2ee_store::gate::recovery_pending_for_path(path) {
        finish_rename(path, data_dir)?;
    }
    log::info!("[store] migrated {} into the SQLite store", name);
    Ok(Outcome::Migrated)
}

// Local upgrade limits are independent of cloud transport budgets. Above this
// bounded import budget the original live document remains readable, read-only.
pub(super) const LOCAL_MIGRATION_MAX_BYTES: u64 = 256 * 1024 * 1024;

fn read_limited(path: &Path) -> Result<Vec<u8>, BackendError> {
    let limit = LOCAL_MIGRATION_MAX_BYTES;
    if crate::fs_ops::metadata(path)
        .map_err(|_| persistence_error("inspect legacy store"))?
        .len()
        > limit
    {
        return Err(BackendError::new(
            BackendErrorCode::Unsupported,
            "legacy store exceeds local migration budget; use read-only legacy data",
        ));
    }
    let mut bytes = Vec::new();
    fs::open_file(path)
        .and_then(|file| file.take(limit + 1).read_to_end(&mut bytes))
        .map_err(|_| persistence_error("read legacy store"))?;
    if bytes.len() as u64 > limit {
        return Err(BackendError::new(
            BackendErrorCode::Unsupported,
            "legacy store exceeds local migration budget; use read-only legacy data",
        ));
    }
    Ok(bytes)
}

/// Records written by the migration, for tests and diagnostics.
#[cfg(test)]
pub(crate) fn ledger_rows(db: &Db, name: &str) -> Option<(String, i64, i64)> {
    db.read(|conn| {
        use rusqlite::OptionalExtension;
        conn.query_row(
            "SELECT sha256, bytes, rows FROM migration_source WHERE legacy_name = ?1",
            [name],
            |row| {
                Ok((
                    row.get::<_, String>(0)?,
                    row.get::<_, i64>(1)?,
                    row.get::<_, i64>(2)?,
                ))
            },
        )
        .optional()
        .map_err(|_| persistence_error("read migration ledger"))
    })
    .ok()
    .flatten()
}
