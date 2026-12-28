//! A single local vault shares the store's lifecycle lease, WAL and FULL durability.
//! Database transactions never cross network or credential-store calls.
mod intent;
mod projection;
mod records;
#[cfg(test)]
mod tests;

use crate::store::{self, Db, Scope};
use openless_sync_client::{
    merge_versions, protocol::vault, Anchor, Fault, Intent, LocalLedger, LocalRecord, Outcome,
    Result, Scopes, SyncScope, Versions,
};
use rusqlite::{params, Connection, OptionalExtension};
use serde::{de::DeserializeOwned, Serialize};
use std::{path::Path, sync::Arc};
use zeroize::Zeroizing;

pub(crate) struct Ledger {
    db: Arc<Db>,
    key: vault::Secret,
    instance: Option<String>,
    stage: Option<String>,
    pub(super) source_generation: Option<u64>,
    snapshot: parking_lot::Mutex<Option<(u64, Scopes)>>,
}

trait Stored<T> {
    fn stored(self) -> Result<T>;
}
impl<T, E> Stored<T> for std::result::Result<T, E> {
    fn stored(self) -> Result<T> {
        self.map_err(|_| Fault::Storage)
    }
}

fn require(ok: bool) -> Result<()> {
    if ok {
        Ok(())
    } else {
        Err(Fault::Busy)
    }
}

fn generation(db: &Connection) -> Result<u64> {
    let value: i64 = db
        .query_row("SELECT generation FROM sync_binding", [], |r| r.get(0))
        .stored()?;
    u64::try_from(value).stored()
}

fn advance(db: &Connection) -> Result<()> {
    require(
        db.execute(
            "UPDATE sync_binding SET generation=generation+1, stage=NULL",
            [],
        )
        .stored()?
            == 1,
    )
}

fn scope_id(scope: SyncScope) -> u8 {
    match scope {
        SyncScope::Core => 0,
        SyncScope::History => 1,
        SyncScope::Credentials => 2,
    }
}

impl Ledger {
    pub(crate) fn open(db_path: &Path, key: [u8; 32]) -> Result<Self> {
        let dir = db_path.parent().ok_or(Fault::Storage)?;
        if dir.as_os_str().is_empty() || store::database_path(dir) != db_path {
            return Err(Fault::Storage);
        }
        let db = Db::shared(&Scope::data_dir(dir)).stored()?;
        db.read(|conn| {
            let mode: String = conn
                .query_row("PRAGMA journal_mode", [], |r| r.get(0))
                .map_err(|_| crate::persistence::persistence_error("read journal mode"))?;
            Ok(mode)
        })
        .stored()
        .and_then(|mode| {
            if mode == "wal" {
                Ok(())
            } else {
                Err(Fault::Storage)
            }
        })?;
        Ok(Self {
            db,
            key: Zeroizing::new(key),
            instance: None,
            stage: None,
            source_generation: None,
            snapshot: parking_lot::Mutex::new(None),
        })
    }

    fn check_binding(&self, db: &Connection) -> Result<()> {
        if let Some(instance) = &self.instance {
            require(
                db.query_row(
                    "SELECT EXISTS(SELECT 1 FROM sync_binding WHERE instance=?1)",
                    [instance],
                    |r| r.get(0),
                )
                .stored()?,
            )?;
        }
        Ok(())
    }

    fn read<T>(&self, f: impl FnOnce(&Connection) -> Result<T>) -> Result<T> {
        self.db
            .read(|db| Ok(self.check_binding(db).and_then(|_| f(db))))
            .stored()?
    }

    fn write<T>(&self, f: impl FnOnce(&Connection) -> Result<T>) -> Result<T> {
        // Preserve protocol CAS errors while forcing Db::write to roll back.
        let mut fault = Fault::Storage;
        self.db
            .write(|tx| {
                self.check_binding(tx).and_then(|_| f(tx)).map_err(|e| {
                    fault = e;
                    crate::persistence::persistence_error("sync transaction")
                })
            })
            .map_err(|_| fault)
    }

    fn seal(&self, purpose: &str, value: &impl Serialize) -> Result<Vec<u8>> {
        let plaintext = Zeroizing::new(serde_json::to_vec(value).stored()?);
        vault::seal(&self.key, purpose.as_bytes(), &plaintext).stored()
    }

    fn unseal<T: DeserializeOwned>(&self, purpose: &str, blob: &[u8]) -> Result<T> {
        let plaintext = vault::open(&self.key, purpose.as_bytes(), blob).stored()?;
        serde_json::from_slice(&plaintext).stored()
    }

    fn anchor_at(&self, db: &Connection) -> Result<Option<Anchor>> {
        let value: Option<Vec<u8>> = db
            .query_row("SELECT payload FROM sync_anchor", [], |r| r.get(0))
            .optional()
            .stored()?;
        value.map(|v| self.unseal("sync.anchor", &v)).transpose()
    }

    fn check_stage(&self, db: &Connection) -> Result<()> {
        let ticket = self.stage.as_ref().ok_or(Fault::State)?;
        require(
            db.query_row(
                "SELECT EXISTS(SELECT 1 FROM sync_binding WHERE stage=?1)",
                [ticket],
                |r| r.get(0),
            )
            .stored()?,
        )
    }

    pub(crate) fn clear(&mut self, settings: &[u8]) -> Result<()> {
        self.write(|db| {
            db.execute_batch(
                "DELETE FROM sync_conflicts; DELETE FROM sync_outbox; DELETE FROM sync_records;
             DELETE FROM sync_stage; DELETE FROM sync_intent; DELETE FROM sync_anchor;
             DELETE FROM sync_binding;
             DELETE FROM store_meta WHERE key IN ('sync.applied_anchor_head','sync.source_generation');",
            )
            .stored()?;
            db.execute(
                "INSERT OR REPLACE INTO sync_settings VALUES(1,?1)",
                [settings],
            )
            .stored()?;
            Ok(())
        })?;
        self.instance = None;
        self.stage = None;
        *self.snapshot.lock() = None;
        Ok(())
    }
}

impl LocalLedger for Ledger {
    fn bind(&mut self, vault: &str, device: &str) -> Result<()> {
        store::require_sync_ready(self.db.path().parent().ok_or(Fault::Storage)?).stored()?;
        let instance = self.write(|db| {
            db.execute(
                "INSERT OR IGNORE INTO sync_binding(slot,vault,device,instance) VALUES(1,?1,?2,?3)",
                params![vault, device, vault::name()?],
            )
            .stored()?;
            db.query_row(
                "SELECT instance FROM sync_binding WHERE vault=?1 AND device=?2",
                [vault, device],
                |r| r.get(0),
            )
            .optional()
            .stored()?
            .ok_or(Fault::Integrity)
        })?;
        self.instance = Some(instance);
        Ok(())
    }

    fn anchor(&self) -> Result<Option<Anchor>> {
        self.read(|db| self.anchor_at(db))
    }

    fn generation(&self) -> Result<u64> {
        self.read(generation)
    }

    fn outbox_cut(&self, scopes: &Scopes) -> Result<u64> {
        self.read(|db| {
            let mut cut = 0u64;
            let [a, b, c] = self.suspended_keys(scopes)?;
            for &scope in scopes {
                let value: i64 = db
                    .query_row(
                        "SELECT COALESCE(MAX(seq),0) FROM sync_outbox WHERE scope=?1 AND id NOT IN (?2,?3,?4)",
                        params![scope_id(scope), a, b, c],
                        |r| r.get(0),
                    )
                    .stored()?;
                cut = cut.max(u64::try_from(value).stored()?);
            }
            Ok(cut)
        })
    }

    fn scan(
        &self,
        scopes: &Scopes,
        checkpoint: bool,
        emit: &mut dyn FnMut(LocalRecord) -> Result<()>,
    ) -> Result<()> {
        let sql = if checkpoint {
            "SELECT id,working FROM sync_records WHERE scope=?1 ORDER BY id"
        } else {
            "SELECT id,working FROM sync_outbox JOIN sync_records USING(scope,id) WHERE scope=?1 ORDER BY id"
        };
        self.read(|db| {
            self.visit(db, sql, scopes, &mut |row| {
                if Self::hidden_selection(scopes, &row.id) {
                    Ok(())
                } else {
                    emit(row)
                }
            })
        })
    }

    fn save_intent(&mut self, g: u64, intent: &Intent) -> Result<()> {
        self.write(|db| {
            require(generation(db)? == g)?;
            let anchor = self.anchor_at(db)?;
            require(if intent.recovery {
                anchor.is_none() && intent.cut == 0 && intent.expected.is_some()
            } else {
                intent.expected.as_ref() == anchor.as_ref().map(|a| &a.tag)
            })?;
            self.freeze(db, intent)?;
            let [a, b, c] = self.suspended_keys(&intent.scopes)?;
            for &scope in &intent.scopes {
                db.execute(
                    "UPDATE sync_records SET frozen=working WHERE scope=?1 AND id IN
                    (SELECT id FROM sync_outbox WHERE scope=?1 AND seq<=?2 AND id NOT IN (?3,?4,?5))",
                    params![scope_id(scope), i64::try_from(intent.cut).stored()?, a, b, c],
                )
                .stored()?;
            }
            advance(db)
        })
    }

    fn load_intent(&self) -> Result<Option<Intent>> {
        self.read(|db| self.intent_at(db))
    }

    fn record_upload(&mut self, g: u64, head: &[u8], path: &str) -> Result<()> {
        self.write(|db| {
            require(generation(db)? == g)?;
            self.note_upload(db, head, path)
        })
    }

    fn clear_intent(&mut self, g: u64) -> Result<()> {
        self.write(|db| {
            require(generation(db)? == g)?;
            require(self.progress(db)?.is_some())?;
            db.execute_batch("DELETE FROM sync_intent; UPDATE sync_records SET frozen=NULL WHERE frozen IS NOT NULL;").stored()?;
            advance(db)
        })
    }

    fn begin_pull_stage(&mut self, g: u64) -> Result<()> {
        let ticket = vault::name()?;
        self.write(|db| {
            require(
                db.execute(
                    "UPDATE sync_binding SET stage=?1 WHERE generation=?2",
                    params![ticket, i64::try_from(g).stored()?],
                )
                .stored()?
                    == 1,
            )?;
            db.execute("DELETE FROM sync_stage", []).stored()?;
            Ok(())
        })?;
        self.stage = Some(ticket);
        Ok(())
    }

    fn stage_block_records(&mut self, records: &[LocalRecord]) -> Result<()> {
        self.write(|db| {
            self.check_stage(db)?;
            let mut upsert = db
                .prepare("INSERT OR REPLACE INTO sync_stage VALUES(?1,?2,?3)")
                .stored()?;
            for row in records {
                row.validate()?;
                let id = self.index(row.scope, &row.id)?;
                upsert
                    .execute(params![scope_id(row.scope), id, self.seal(&id, row)?])
                    .stored()?;
            }
            Ok(())
        })
    }

    fn commit_staged_pull(&mut self, g: u64, anchor: &Anchor, outcome: Outcome) -> Result<()> {
        self.write(|db| {
            require(generation(db)? == g)?;
            self.check_stage(db)?;
            let intent = self.progress(db)?;
            require((outcome == Outcome::Pull) == intent.is_none())?;
            if outcome == Outcome::Published {
                let intent = intent.ok_or(Fault::State)?;
                db.execute(
                    "UPDATE sync_records SET base=frozen WHERE frozen IS NOT NULL",
                    [],
                )
                .stored()?;
                for scope in intent.scopes {
                    db.execute(
                        "DELETE FROM sync_outbox WHERE scope=?1 AND seq<=?2 AND id IN
                        (SELECT id FROM sync_records WHERE scope=?1 AND frozen IS NOT NULL)",
                        params![scope_id(scope), i64::try_from(intent.cut).stored()?],
                    )
                    .stored()?;
                }
            }
            self.visit(
                db,
                "SELECT id,payload FROM sync_stage WHERE scope=?1 ORDER BY id",
                &anchor.scopes,
                &mut |row| self.merge_remote(db, row),
            )?;
            db.execute(
                "INSERT OR REPLACE INTO sync_anchor VALUES(1,?1)",
                [self.seal("sync.anchor", anchor)?],
            )
            .stored()?;
            // The native restore runs after this commit. Even hydration at the
            // same tip needs a new completion marker for the expanded scopes.
            db.execute(
                "DELETE FROM store_meta WHERE key='sync.applied_anchor_head'",
                [],
            )
            .stored()?;
            db.execute(
                "INSERT OR REPLACE INTO store_meta(key,value) VALUES('sync.source_generation',?1)",
                [self
                    .source_generation
                    .map(|g| g.to_string())
                    .unwrap_or_default()],
            )
            .stored()?;
            db.execute_batch(
                "DELETE FROM sync_stage; DELETE FROM sync_intent;
                UPDATE sync_records SET frozen=NULL WHERE frozen IS NOT NULL;",
            )
            .stored()?;
            advance(db)
        })?;
        self.stage = None;
        Ok(())
    }

    fn conflicts(&self, scopes: &Scopes) -> Result<Vec<LocalRecord>> {
        let mut rows = Vec::new();
        self.read(|db| self.visit(db,
            "SELECT id,working FROM sync_conflicts JOIN sync_records USING(scope,id) WHERE scope=?1 ORDER BY id",
            scopes, &mut |row| {
                if !Self::hidden_selection(scopes, &row.id) { rows.push(row); }
                Ok(())
            }))?;
        Ok(rows)
    }

    fn resolve(
        &mut self,
        scope: SyncScope,
        id: &str,
        reviewed: &Versions,
        choice: Option<String>,
    ) -> Result<()> {
        self.write(|db| {
            let key = self.index(scope, id)?;
            let current = self.record(db, scope, &key)?.ok_or(Fault::Busy)?;
            require(
                reviewed.len() > 1
                    && &current.working.versions == reviewed
                    && reviewed.contains(&choice),
            )?;
            self.set_working(db, &key, &LocalRecord::new(scope, id, choice), true)?;
            advance(db)
        })
    }
}
