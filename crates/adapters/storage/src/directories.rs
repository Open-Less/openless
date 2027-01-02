//! Local directory handles must be available before the model catalog is opened.
//! A separate table keeps them independent of account migration and sync.
use super::{MigrationError, Storage};
use openless_lifecycle_contract::PlatformError;
use openless_values::LocationId;
use rusqlite::{Connection, OptionalExtension, params};
use std::{
    collections::BTreeMap,
    path::PathBuf,
    sync::{Arc, Mutex},
};

pub struct ApprovedDirectories {
    db: Arc<Mutex<Connection>>,
}

impl Storage {
    pub fn directories(
        &self,
        models: PathBuf,
        native: impl Fn(&str) -> Result<Option<Vec<u8>>, PlatformError>,
    ) -> Result<ApprovedDirectories, MigrationError> {
        let mut db = self.db.lock().map_err(|_| MigrationError::CommitFailed)?;
        let failed = |_| MigrationError::CommitFailed;
        let tx = db.transaction().map_err(failed)?;
        let initialized: bool = tx
            .query_row("SELECT EXISTS(SELECT 1 FROM directory_settings)", [], |r| {
                r.get(0)
            })
            .map_err(failed)?;
        let default = models.to_str().ok_or(MigrationError::SourceUnreadable)?;
        tx.execute(
            "INSERT INTO local_directory VALUES(1,?) ON CONFLICT(id) DO UPDATE
             SET path=excluded.path WHERE path!=excluded.path",
            [default],
        )
        .map_err(failed)?;
        if !initialized {
            let unreadable = MigrationError::SourceUnreadable;
            let imported = native("ApprovedLocations")
                .map_err(|_| unreadable)?
                .map(|bytes| serde_json::from_slice::<BTreeMap<u64, PathBuf>>(&bytes))
                .transpose()
                .map_err(|_| unreadable)?
                .unwrap_or_default();
            for (id, path) in imported {
                if id > 1 && path.is_absolute() {
                    tx.execute(
                        "INSERT INTO local_directory VALUES(?,?)",
                        params![id, path.to_str().ok_or(unreadable)?],
                    )
                    .map_err(failed)?;
                }
            }
            let note = native("NoteDirectory")
                .map_err(|_| unreadable)?
                .and_then(|bytes| bytes.try_into().ok())
                .map(u64::from_le_bytes)
                .and_then(|id| i64::try_from(id).ok());
            tx.execute(
                "INSERT INTO directory_settings VALUES(1,(SELECT id FROM local_directory WHERE id=?))",
                [note],
            ).map_err(failed)?;
        }
        tx.commit().map_err(failed)?;
        Ok(ApprovedDirectories {
            db: self.db.clone(),
        })
    }
}

impl ApprovedDirectories {
    pub fn roots(&self) -> Result<Vec<(LocationId, PathBuf)>, PlatformError> {
        let db = self.db.lock().map_err(|_| PlatformError::Unavailable)?;
        let mut paths = db
            .prepare("SELECT id,path FROM local_directory ORDER BY id")
            .map_err(|_| PlatformError::Unavailable)?;
        paths
            .query_map([], |r| {
                Ok((LocationId(r.get(0)?), PathBuf::from(r.get::<_, String>(1)?)))
            })
            .map_err(|_| PlatformError::Unavailable)?
            .collect::<rusqlite::Result<_>>()
            .map_err(|_| PlatformError::Unavailable)
    }
    pub fn location(&self, id: LocationId) -> Option<PathBuf> {
        self.db
            .lock()
            .ok()?
            .query_row("SELECT path FROM local_directory WHERE id=?", [id.0], |r| {
                r.get::<_, String>(0)
            })
            .ok()
            .map(PathBuf::from)
    }
    pub fn grant(&self, path: PathBuf) -> Result<LocationId, PlatformError> {
        if !path.is_absolute() || !path.is_dir() {
            return Err(PlatformError::Unavailable);
        }
        let path = path.to_str().ok_or(PlatformError::Unsupported)?;
        let db = self.db.lock().map_err(|_| PlatformError::Unavailable)?;
        if let Some(id) = db
            .query_row("SELECT id FROM local_directory WHERE path=?", [path], |r| {
                r.get(0)
            })
            .optional()
            .map_err(|_| PlatformError::Unavailable)?
        {
            return Ok(LocationId(id));
        }
        db.query_row(
            "INSERT INTO local_directory(path) VALUES(?) RETURNING id",
            [path],
            |r| r.get(0),
        )
        .map(LocationId)
        .map_err(|_| PlatformError::Unavailable)
    }
    pub fn note_directory(&self) -> Option<LocationId> {
        self.db
            .lock()
            .ok()?
            .query_row("SELECT note FROM directory_settings", [], |r| {
                r.get::<_, Option<u64>>(0)
            })
            .ok()?
            .map(LocationId)
    }
    pub fn set_note_directory(&self, id: Option<LocationId>) -> Result<(), PlatformError> {
        let db = self.db.lock().map_err(|_| PlatformError::Unavailable)?;
        db.execute("UPDATE directory_settings SET note=?", [id.map(|id| id.0)])
            .map_err(|_| PlatformError::Unavailable)?;
        Ok(())
    }
}
