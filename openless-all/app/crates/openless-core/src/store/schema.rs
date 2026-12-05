//! Forward-only schema migrations keyed by `PRAGMA user_version`.

use rusqlite::Connection;

use crate::errors::{BackendError, BackendErrorCode};
use crate::persistence::persistence_error;

use super::{now_ms, Db, SCHEMA_VERSION};

/// Ordered migration scripts. Index `n` upgrades the store from `n` to `n + 1`.
const MIGRATIONS: &[&str] = &[
    include_str!("migrations/0001_init.sql"),
    include_str!("migrations/0002_source.sql"),
];

pub(crate) fn apply(db: &Db) -> Result<(), BackendError> {
    let paths = db.path().to_path_buf();
    db.read(|conn| {
        let current: i32 = conn
            .query_row("PRAGMA user_version", [], |row| row.get(0))
            .map_err(|_| persistence_error("read store schema version"))?;
        if current > SCHEMA_VERSION {
            return Err(BackendError::new(
                BackendErrorCode::Persistence,
                "store schema newer than app",
            ));
        }
        for version in current..SCHEMA_VERSION {
            apply_one(conn, version, &paths)?;
        }
        Ok(())
    })
}

fn apply_one(
    conn: &Connection,
    version: i32,
    db_path: &std::path::Path,
) -> Result<(), BackendError> {
    let script = MIGRATIONS
        .get(version as usize)
        .ok_or_else(|| persistence_error("missing store migration script"))?;
    // `Connection::execute_batch` opens its own implicit transaction only when
    // asked; run the script and the version bump explicitly so a failure leaves
    // the store at the previous version.
    conn.execute_batch("BEGIN IMMEDIATE")
        .map_err(|_| persistence_error("begin store schema migration"))?;
    let outcome: Result<(), BackendError> = (|| {
        conn.execute_batch(script)
            .map_err(|_| persistence_error("apply store schema migration"))?;
        conn.execute(
            "INSERT OR REPLACE INTO schema_migration(version, applied_at_ms, app_version)
             VALUES(?1, ?2, ?3)",
            rusqlite::params![version + 1, now_ms(), app_version()],
        )
        .map_err(|_| persistence_error("record store schema migration"))?;
        conn.pragma_update(None, "user_version", version + 1)
            .map_err(|_| persistence_error("record store schema version"))?;
        Ok(())
    })();
    match outcome {
        Ok(()) => conn
            .execute_batch("COMMIT")
            .map_err(|_| persistence_error("commit store schema migration")),
        Err(error) => {
            let _ = conn.execute_batch("ROLLBACK");
            log::error!(
                "[store] schema migration {} failed for {}: {}",
                version + 1,
                db_path.display(),
                error.message
            );
            Err(error)
        }
    }
}

fn app_version() -> &'static str {
    option_env!("CARGO_PKG_VERSION").unwrap_or("unknown")
}

#[cfg(test)]
pub(crate) fn current_version(db: &Db) -> i32 {
    db.read(|conn| {
        conn.query_row("PRAGMA user_version", [], |row| row.get(0))
            .map_err(|_| persistence_error("read store schema version"))
    })
    .unwrap_or_default()
}
