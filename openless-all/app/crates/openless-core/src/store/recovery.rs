//! Quarantine only confirmed SQLite corruption, never busy/permission/schema errors.
use std::path::Path;
use rusqlite::{Connection, Error, ErrorCode, OpenFlags};
use crate::{BackendError, persistence::persistence_error};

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

pub(super) fn quarantine(path: &Path) -> Result<bool, BackendError> {
    if !path.exists() { return Ok(false); }
    let directory = path.parent().ok_or_else(|| persistence_error("store recovery directory"))?;
    let lease = std::fs::OpenOptions::new().read(true).write(true).create(true).truncate(false)
        .open(directory.join(".store-lifecycle.lock")).map_err(|_| persistence_error("open recovery lease"))?;
    lease.try_lock().map_err(|_| persistence_error("cannot recover a live database"))?;
    let conn = Connection::open_with_flags(path, OpenFlags::SQLITE_OPEN_READ_ONLY)
        .map_err(|_| persistence_error("inspect damaged store"))?;
    conn.busy_timeout(std::time::Duration::from_secs(5)).map_err(|_| persistence_error("recovery timeout"))?;
    let healthy = check(&conn)?;
    drop(conn);
    if healthy { return Ok(false); }
    let quarantine = directory.join(format!("{}.corrupt-{}", path.file_name().unwrap().to_string_lossy(), uuid::Uuid::new_v4()));
    std::fs::create_dir(&quarantine).map_err(|_| persistence_error("create store quarantine"))?;
    crate::fs_ops::set_private_directory_permissions(&quarantine).map_err(|_| persistence_error("secure store quarantine"))?;
    // Publish recovery intent before moving any file. Legacy backups remain immutable.
    let marker = directory.join(".store-corruption-recovered");
    let marker_file = crate::fs_ops::create_private_file(&marker);
    match marker_file {
        Ok(file) => file.sync_all().map_err(|_| persistence_error("flush store recovery intent"))?,
        Err(error) if error.kind() == std::io::ErrorKind::AlreadyExists => {},
        Err(_) => return Err(persistence_error("record store recovery intent")),
    }
    for suffix in ["", "-wal", "-shm", "-journal"] {
        let file = path.with_file_name(format!("{}{suffix}", path.file_name().unwrap().to_string_lossy()));
        match std::fs::rename(&file, quarantine.join(file.file_name().unwrap())) {
            Ok(()) => {},
            Err(error) if error.kind() == std::io::ErrorKind::NotFound && !suffix.is_empty() => {},
            Err(_) => return Err(persistence_error("quarantine damaged store")),
        }
    }
    crate::fs_ops::sync_directory(&quarantine).map_err(|_| persistence_error("flush store quarantine"))?;
    crate::fs_ops::sync_directory(directory).map_err(|_| persistence_error("flush store recovery"))?;
    log::error!("[store] quarantined damaged database at {}; rebuilding from available migrated backups (newer SQL-only writes may be lost)", quarantine.display());
    Ok(true)
}
