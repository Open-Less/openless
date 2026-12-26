//! Offline adoption of the file-scoped preferences DB produced by early builds.
//! Both divergent payloads are kept; ambiguous dual writers require an explicit
//! source choice rather than timestamp-based guesses or silent overwrites.
use super::{Db, DB_FILE_NAME, SCHEMA_VERSION};
use crate::{persistence::persistence_error, BackendError};
use rusqlite::{Connection, OpenFlags, OptionalExtension};
use sha2::{Digest, Sha256};
use std::path::Path;

#[derive(Clone, Copy, Debug)]
pub enum SplitPreferencesChoice {
    Shared,
    Standalone,
}

/// Close every repository first. Divergent databases require an explicit choice;
/// the unselected shared payload and original standalone database are retained.
pub fn resolve_split_preferences(
    directory: &Path,
    choice: SplitPreferencesChoice,
) -> Result<(), BackendError> {
    consolidate(directory, Some(choice))
}

pub(super) fn consolidate(
    directory: &Path,
    choice: Option<SplitPreferencesChoice>,
) -> Result<(), BackendError> {
    let source_path = directory.join("preferences.json.sqlite3");
    let pending = directory.join(".preferences-consolidation-pending");
    if !super::path_exists(&source_path)? && !super::path_exists(&pending)? {
        return Ok(());
    }
    if std::env::var_os("OPENLESS_STORE_BACKEND").as_deref() == Some(std::ffi::OsStr::new("json")) {
        return Err(persistence_error("JSON escape backend is read-only"));
    }
    if crate::cloud_sync_e2ee_store::gate::recovery_pending_for_path(
        &directory.join("preferences.json"),
    ) {
        return Err(persistence_error(
            "finish encrypted restore recovery before consolidating preferences",
        ));
    }
    let lease = crate::fs_ops::OpenOptions::new()
        .read(true)
        .write(true)
        .create(true)
        .truncate(false)
        .open(directory.join(".store-lifecycle.lock"))
        .map_err(|_| persistence_error("open consolidation lease"))?;
    lease.try_lock().map_err(|_| {
        persistence_error("close all repositories before consolidating preferences")
    })?;
    if super::path_exists(directory.join(".store-revert-pending.json"))?
        || super::path_exists(directory.join(format!("{DB_FILE_NAME}.recovery-pending")))?
    {
        return Err(persistence_error(
            "finish pending store maintenance before consolidating preferences",
        ));
    }
    if super::path_exists(&pending)? {
        let token = crate::fs_ops::read_to_string(&pending)
            .map_err(|_| persistence_error("read consolidation intent"))?;
        let shared = Connection::open_with_flags(
            directory.join(DB_FILE_NAME),
            OpenFlags::SQLITE_OPEN_READ_ONLY,
        )
        .map_err(|_| persistence_error("read committed consolidation"))?;
        if token.len() != 64
            || super::store_meta_get(&shared, "split_preferences_adopted").as_deref()
                != Some(&token)
        {
            return Err(persistence_error(
                "invalid consolidation intent; preserve both databases",
            ));
        }
        drop(shared);
        return finish_archival(directory);
    }
    let source = Connection::open_with_flags(&source_path, OpenFlags::SQLITE_OPEN_READ_ONLY)
        .map_err(|_| persistence_error("open standalone preferences evidence"))?;
    source
        .busy_timeout(std::time::Duration::from_secs(5))
        .map_err(|_| persistence_error("configure consolidation timeout"))?;
    if !super::recovery::check(&source)? {
        return Err(persistence_error(
            "standalone preferences database is damaged; preserve evidence",
        ));
    }
    let version: i32 = source
        .query_row("PRAGMA user_version", [], |row| row.get(0))
        .map_err(|_| persistence_error("read standalone schema"))?;
    if !(1..=SCHEMA_VERSION).contains(&version) {
        return Err(persistence_error(
            "unsupported standalone preferences schema",
        ));
    }
    let payload: Option<(String, i64)> = source
        .query_row(
            "SELECT payload,updated_at_ms FROM store_document WHERE name='preferences.json'",
            [],
            |row| Ok((row.get(0)?, row.get(1)?)),
        )
        .optional()
        .map_err(|_| persistence_error("read standalone preferences"))?;
    let fingerprint = hex::encode(Sha256::digest(
        payload
            .as_ref()
            .map(|(text, _)| text.as_bytes())
            .unwrap_or_default(),
    ));
    let target = Db::open_connection_inner(directory.join(DB_FILE_NAME), true, false)?;
    super::automatic_mutation(|| {
        target.write(|tx| {
        let adopted = super::store_meta_get(tx, "split_preferences_adopted");
        if let Some(adopted) = adopted {
            if adopted != fingerprint { return Err(persistence_error("standalone preferences changed after consolidation; preserve both databases")); }
            return Ok(());
        }
        let shared: Option<String> = tx.query_row("SELECT payload FROM store_document WHERE name='preferences.json'", [], |row| row.get(0))
            .optional().map_err(|_| persistence_error("read shared preferences before adoption"))?;
        let different = shared.as_ref().zip(payload.as_ref()).is_some_and(|(shared, (source, _))| shared != source);
        if different && choice.is_none() { return Err(persistence_error("split preferences conflict: close repositories and call resolve_split_preferences with an explicit source choice")); }
        if let Some((text, stamp)) = &payload {
            if shared.is_none() || matches!(choice, Some(SplitPreferencesChoice::Standalone)) {
                if let Some(previous) = &shared { super::store_meta_set(tx, "split_preferences_previous_shared", previous)?; }
                tx.execute("INSERT INTO store_document(name,payload,revision,updated_at_ms) VALUES('preferences.json',?1,1,?2) ON CONFLICT(name) DO UPDATE SET payload=excluded.payload,revision=store_document.revision+1,updated_at_ms=excluded.updated_at_ms", rusqlite::params![text, stamp])
                    .map_err(|_| persistence_error("adopt standalone preferences"))?;
            }
        }
        let ledger: Option<(String, i64, i64, i64)> = source.query_row("SELECT sha256,bytes,rows,migrated_at_ms FROM migration_source WHERE legacy_name='preferences.json'", [], |row| Ok((row.get(0)?,row.get(1)?,row.get(2)?,row.get(3)?)))
            .optional().map_err(|_| persistence_error("read standalone migration evidence"))?;
        if let Some((sha, bytes, rows, stamp)) = ledger {
            tx.execute("INSERT OR IGNORE INTO migration_source(legacy_name,sha256,bytes,rows,migrated_at_ms) VALUES('preferences.json',?1,?2,?3,?4)", rusqlite::params![sha,bytes,rows,stamp])
                .map_err(|_| persistence_error("adopt standalone migration evidence"))?;
        }
        if super::store_meta_get(&source, "user_write").is_some() || different {
            super::store_meta_set(tx, "user_write", "1")?;
        }
        super::store_meta_set(tx, "split_preferences_adopted", &fingerprint)?;
        Ok(())
    })
    })?;
    drop(target);
    drop(source);
    crate::persistence::atomic_write(&pending, fingerprint.as_bytes())?;
    finish_archival(directory)
}

fn finish_archival(directory: &Path) -> Result<(), BackendError> {
    // The intent is durable after SQL commit and before the first move. Resume
    // it before reading a main file whose WAL may already have been archived.
    for suffix in ["-wal", "-shm", "-journal", ""] {
        let source = directory.join(format!("preferences.json.sqlite3{suffix}"));
        let archive = directory.join(format!("preferences.json.sqlite3.consolidated.bak{suffix}"));
        if super::path_exists(&archive)? {
            if super::path_exists(&source)? {
                return Err(persistence_error(
                    "conflicting standalone preferences archive",
                ));
            }
            continue;
        }
        if !super::path_exists(&source)? {
            if suffix.is_empty() {
                return Err(persistence_error("missing standalone preferences evidence"));
            }
            continue;
        }
        crate::fs_ops::rename(source, archive)
            .map_err(|_| persistence_error("archive standalone preferences"))?;
    }
    crate::fs_ops::sync_directory(directory)
        .map_err(|_| persistence_error("flush consolidated preferences"))?;
    crate::fs_ops::remove_file(directory.join(".preferences-consolidation-pending"))
        .map_err(|_| persistence_error("complete preferences consolidation"))?;
    crate::fs_ops::sync_directory(directory)
        .map_err(|_| persistence_error("flush consolidation completion"))?;
    Ok(())
}
