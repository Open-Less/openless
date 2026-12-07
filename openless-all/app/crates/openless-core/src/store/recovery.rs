//! Quarantine only confirmed corruption, never busy/permission/schema errors.
//! A durable move plan is resumed before SQLite can create/open a replacement.
use crate::{persistence::persistence_error, BackendError};
use rusqlite::{Connection, Error, ErrorCode, OpenFlags};
use std::path::{Path, PathBuf};

fn sibling(path: &Path, suffix: &str) -> PathBuf {
    path.with_file_name(format!(
        "{}{suffix}",
        path.file_name().unwrap().to_string_lossy()
    ))
}

pub(super) fn recovered(path: &Path) -> bool {
    crate::fs_ops::is_file(sibling(path, ".recovered"))
}

pub(super) fn truncated_with_evidence(path: &Path) -> bool {
    if !crate::fs_ops::metadata(path).is_ok_and(|meta| meta.is_empty()) {
        return false;
    }
    let Some(directory) = path.parent() else {
        return false;
    };
    if path
        .file_name()
        .is_some_and(|name| name == super::DB_FILE_NAME)
    {
        return crate::fs_ops::read_dir(directory).is_ok_and(|entries| {
            entries.flatten().any(|entry| {
                entry
                    .file_name()
                    .to_string_lossy()
                    .ends_with(".json.migrated.bak")
            })
        });
    }
    path.file_name()
        .and_then(|name| name.to_str())
        .and_then(|name| name.strip_suffix(".sqlite3"))
        .is_some_and(|name| crate::fs_ops::is_file(directory.join(format!("{name}.migrated.bak"))))
}

fn corrupt(error: &Error) -> bool {
    matches!(error, Error::SqliteFailure(code, _) if matches!(code.code, ErrorCode::DatabaseCorrupt | ErrorCode::NotADatabase))
}

pub(super) fn check(conn: &Connection) -> Result<bool, BackendError> {
    match conn.query_row("PRAGMA integrity_check", [], |row| row.get::<_, String>(0)) {
        Ok(result) => Ok(result == "ok"),
        Err(error) if corrupt(&error) => Ok(false),
        Err(_) => Err(persistence_error("check store integrity")),
    }
}

fn exclusive(path: &Path) -> Result<crate::fs_ops::File, BackendError> {
    let directory = path
        .parent()
        .ok_or_else(|| persistence_error("store recovery directory"))?;
    let lease = crate::fs_ops::OpenOptions::new()
        .read(true)
        .write(true)
        .create(true)
        .truncate(false)
        .open(directory.join(".store-lifecycle.lock"))
        .map_err(|_| persistence_error("open recovery lease"))?;
    lease
        .try_lock()
        .map_err(|_| persistence_error("cannot recover a live database"))?;
    Ok(lease)
}

pub(super) fn resume(path: &Path) -> Result<(), BackendError> {
    if !super::path_exists(sibling(path, ".recovery-pending"))? {
        return Ok(());
    }
    let _lease = exclusive(path)?;
    finish(path)
}

fn finish(path: &Path) -> Result<(), BackendError> {
    let pending = sibling(path, ".recovery-pending");
    let directory = path
        .parent()
        .ok_or_else(|| persistence_error("store recovery directory"))?;
    let name = crate::fs_ops::read_to_string(&pending)
        .map_err(|_| persistence_error("read store recovery plan"))?;
    let prefix = format!("{}.corrupt-", path.file_name().unwrap().to_string_lossy());
    if name.contains(['/', '\\'])
        || !name.starts_with(&prefix)
        || uuid::Uuid::parse_str(&name[prefix.len()..]).is_err()
    {
        return Err(persistence_error("invalid store recovery plan"));
    }
    let quarantine = directory.join(&name);
    let meta = crate::fs_ops::symlink_metadata(&quarantine)
        .map_err(|_| persistence_error("inspect store quarantine"))?;
    if !meta.is_dir() || meta.file_type().is_symlink() {
        return Err(persistence_error("unsafe store quarantine"));
    }
    // Main file moves last. The pending plan fences startup until every sidecar
    // is safely archived; a kill between renames cannot attach stale WAL to a new DB.
    for suffix in ["-wal", "-shm", "-journal", ""] {
        let file = sibling(path, suffix);
        let target = quarantine.join(file.file_name().unwrap());
        if super::path_exists(&target)? {
            if super::path_exists(&file)? {
                return Err(persistence_error("ambiguous store recovery files"));
            }
            continue;
        }
        match crate::fs_ops::rename(&file, &target) {
            Ok(()) => {}
            Err(error) if error.kind() == std::io::ErrorKind::NotFound && !suffix.is_empty() => {}
            Err(_) => return Err(persistence_error("quarantine damaged store")),
        }
    }
    crate::fs_ops::sync_directory(&quarantine)
        .map_err(|_| persistence_error("flush store quarantine"))?;
    crate::fs_ops::sync_directory(directory)
        .map_err(|_| persistence_error("flush store recovery"))?;
    let marker = sibling(path, ".recovered");
    // Bind approval to this specific recovery, including repeated corruption.
    crate::persistence::atomic_write(&marker, name.as_bytes())?;
    crate::fs_ops::sync_directory(directory)
        .map_err(|_| persistence_error("flush recovery marker"))?;
    crate::fs_ops::remove_file(pending)
        .map_err(|_| persistence_error("complete store quarantine"))?;
    crate::fs_ops::sync_directory(directory)
        .map_err(|_| persistence_error("flush completed quarantine"))?;
    log::error!("[store] quarantined damaged database at {}; rebuilding from available migrated backups (newer SQL-only writes may be lost)", quarantine.display());
    Ok(())
}

#[derive(Clone, Debug, serde::Serialize)]
pub struct RecoveryStatus {
    pub quarantine: String,
    pub sync_blocked: bool,
}

/// Rebuilt data is available for local inspection, but is not authoritative for
/// cloud publication until explicitly accepted with all repositories closed.
pub fn recovery_status(directory: &Path) -> Result<Option<RecoveryStatus>, BackendError> {
    let path = directory.join(super::DB_FILE_NAME);
    let token = match crate::fs_ops::read_to_string(sibling(&path, ".recovered")) {
        Ok(token) => token,
        Err(error) if error.kind() == std::io::ErrorKind::NotFound => return Ok(None),
        Err(_) => return Err(persistence_error("read store recovery status")),
    };
    let approved = crate::fs_ops::read(sibling(&path, ".recovery-approved")).ok();
    Ok(Some(RecoveryStatus {
        sync_blocked: approved.as_deref() != Some(token.as_bytes()),
        quarantine: token,
    }))
}

pub fn require_sync_ready(directory: &Path) -> Result<(), BackendError> {
    if std::env::var_os("OPENLESS_STORE_BACKEND").as_deref() == Some(std::ffi::OsStr::new("json")) {
        return Err(persistence_error(
            "read-only JSON escape backend cannot publish sync data",
        ));
    }
    if super::path_exists(directory.join(format!("{}.recovery-pending", super::DB_FILE_NAME)))? {
        let mut error =
            persistence_error("store quarantine is incomplete; sync publication is blocked");
        error.details = Some(serde_json::json!({"recoveryRequired":true}));
        return Err(error);
    }
    if super::path_exists(directory.join("preferences.json.sqlite3"))?
        || super::path_exists(directory.join(".preferences-consolidation-pending"))?
    {
        return Err(persistence_error(
            "split preferences require offline consolidation before sync publication",
        ));
    }
    if let Some(status) = recovery_status(directory)?.filter(|status| status.sync_blocked) {
        let mut error = persistence_error(
            "store recovery requires explicit data-loss confirmation before sync publication",
        );
        error.details =
            Some(serde_json::json!({"recoveryRequired":true,"quarantine":status.quarantine}));
        return Err(error);
    }
    Ok(())
}

/// Explicitly accepts the currently rebuilt local snapshot for future syncing.
/// This never runs automatically. Inspect/select recovered data first; otherwise
/// keep the guard and restore from an independently verified offline backup.
pub fn accept_recovered_local_data_for_sync(directory: &Path) -> Result<(), BackendError> {
    let path = directory.join(super::DB_FILE_NAME);
    if std::env::var_os("OPENLESS_STORE_BACKEND").as_deref() == Some(std::ffi::OsStr::new("json")) {
        return Err(persistence_error("JSON escape backend is read-only"));
    }
    let _lease = exclusive(&path)?;
    if super::path_exists(sibling(&path, ".recovery-pending"))? {
        return Err(persistence_error(
            "finish quarantine before accepting recovered data",
        ));
    }
    let token = crate::fs_ops::read(sibling(&path, ".recovered"))
        .map_err(|_| persistence_error("no recovered snapshot to accept"))?;
    crate::persistence::atomic_write(&sibling(&path, ".recovery-approved"), &token)
}

pub(super) fn quarantine(path: &Path) -> Result<bool, BackendError> {
    use std::io::Write;
    let _lease = exclusive(path)?;
    if super::path_exists(sibling(path, ".recovery-pending"))? {
        finish(path)?;
        return Ok(true);
    }
    if !super::path_exists(path)? {
        return Ok(false);
    }
    let conn = Connection::open_with_flags(path, OpenFlags::SQLITE_OPEN_READ_ONLY)
        .map_err(|_| persistence_error("inspect damaged store"))?;
    conn.busy_timeout(std::time::Duration::from_secs(5))
        .map_err(|_| persistence_error("recovery timeout"))?;
    let healthy = check(&conn)? && !truncated_with_evidence(path);
    drop(conn);
    if healthy {
        return Ok(false);
    }
    let name = format!(
        "{}.corrupt-{}",
        path.file_name().unwrap().to_string_lossy(),
        uuid::Uuid::new_v4()
    );
    let directory = path.parent().unwrap();
    let quarantine = directory.join(&name);
    crate::fs_ops::create_dir(&quarantine)
        .map_err(|_| persistence_error("create store quarantine"))?;
    crate::fs_ops::set_private_directory_permissions(&quarantine)
        .map_err(|_| persistence_error("secure store quarantine"))?;
    let mut plan = crate::fs_ops::create_private_file(&sibling(path, ".recovery-pending"))
        .map_err(|_| persistence_error("create recovery plan"))?;
    plan.write_all(name.as_bytes())
        .and_then(|_| plan.sync_all())
        .map_err(|_| persistence_error("flush recovery plan"))?;
    crate::fs_ops::sync_directory(directory)
        .map_err(|_| persistence_error("flush recovery intent"))?;
    finish(path)?;
    Ok(true)
}
