//! Forward-only schema migrations keyed by `PRAGMA user_version`.
use super::{now_ms, Db, SCHEMA_VERSION};
use crate::errors::{BackendError, BackendErrorCode};
use crate::persistence::persistence_error;

const MIGRATIONS: &[&str] = &[
    include_str!("migrations/0001_init.sql"),
    include_str!("migrations/0002_source.sql"),
    include_str!("migrations/0003_webdav_sync.sql"),
];

pub(crate) fn apply(db: &Db) -> Result<(), BackendError> {
    // Read the version only AFTER acquiring SQLite's cross-process write lock.
    // Two simultaneous first opens must not both attempt the same migration.
    super::automatic_mutation(|| {
        db.write(|tx| {
        let current: i32 = tx.query_row("PRAGMA user_version", [], |row| row.get(0))
            .map_err(|_| persistence_error("read store schema version"))?;
        if current > SCHEMA_VERSION {
            return Err(BackendError::new(BackendErrorCode::Persistence, "store schema newer than app"));
        }
        for version in current..SCHEMA_VERSION {
            let script = MIGRATIONS.get(version as usize).ok_or_else(|| persistence_error("missing store migration script"))?;
            tx.execute_batch(script).map_err(|_| persistence_error("apply store schema migration"))?;
            tx.execute("INSERT OR REPLACE INTO schema_migration(version, applied_at_ms, app_version) VALUES(?1, ?2, ?3)",
                rusqlite::params![version + 1, now_ms(), option_env!("CARGO_PKG_VERSION").unwrap_or("unknown")])
                .map_err(|_| persistence_error("record store schema migration"))?;
            tx.pragma_update(None, "user_version", version + 1).map_err(|_| persistence_error("record store schema version"))?;
        }
        Ok(())
    })
    })
}

#[cfg(test)]
pub(crate) fn current_version(db: &Db) -> i32 {
    db.read(|conn| {
        conn.query_row("PRAGMA user_version", [], |row| row.get(0))
            .map_err(|_| persistence_error("read store schema version"))
    })
    .unwrap_or_default()
}
