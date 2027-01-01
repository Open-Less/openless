use super::*;
use hmac::{Hmac, KeyInit, Mac};
use sha2::Sha256;

pub(super) struct Record {
    pub working: LocalRecord,
    pub base: Option<LocalRecord>,
    pub projected: Option<LocalRecord>,
}

impl Ledger {
    // Keep even business identifiers (provider names, dictionary keys) out of SQLite.
    pub(super) fn index(&self, scope: SyncScope, id: &str) -> Result<String> {
        let mut mac = Hmac::<Sha256>::new_from_slice(self.key.as_ref()).stored()?;
        mac.update(b"openless.sync.record\0");
        mac.update(&[scope_id(scope)]);
        mac.update(id.as_bytes());
        Ok(vault::encode(mac.finalize().into_bytes()))
    }

    fn decode(&self, scope: SyncScope, key: &str, blob: &[u8]) -> Result<LocalRecord> {
        let row: LocalRecord = self.unseal(key, blob)?;
        if row.scope != scope || self.index(scope, &row.id)? != key {
            return Err(Fault::Integrity);
        }
        Ok(row)
    }

    pub(super) fn record(
        &self,
        db: &Connection,
        scope: SyncScope,
        key: &str,
    ) -> Result<Option<Record>> {
        let mut stmt = db
            .prepare("SELECT working,base,projected FROM sync_records WHERE scope=?1 AND id=?2")
            .stored()?;
        let mut rows = stmt.query(params![scope_id(scope), key]).stored()?;
        let Some(row) = rows.next().stored()? else {
            return Ok(None);
        };
        let decode = |n| -> Result<Option<LocalRecord>> {
            row.get::<_, Option<Vec<u8>>>(n)
                .stored()?
                .map(|blob| self.decode(scope, key, &blob))
                .transpose()
        };
        Ok(Some(Record {
            working: decode(0)?.ok_or(Fault::Storage)?,
            base: decode(1)?,
            projected: decode(2)?,
        }))
    }

    pub(super) fn visit(
        &self,
        db: &Connection,
        sql: &str,
        scopes: &Scopes,
        emit: &mut dyn FnMut(LocalRecord) -> Result<()>,
    ) -> Result<()> {
        let mut stmt = db.prepare(sql).stored()?;
        for &scope in scopes {
            let mut rows = stmt.query([scope_id(scope)]).stored()?;
            while let Some(row) = rows.next().stored()? {
                let key: String = row.get(0).stored()?;
                let payload: Vec<u8> = row.get(1).stored()?;
                emit(self.decode(scope, &key, &payload)?)?;
            }
        }
        Ok(())
    }

    pub(super) fn set_working(
        &self,
        db: &Connection,
        key: &str,
        row: &LocalRecord,
        dirty: bool,
    ) -> Result<()> {
        row.validate()?;
        let scope = scope_id(row.scope);
        db.execute(
            "INSERT INTO sync_records(scope,id,working) VALUES(?1,?2,?3)
            ON CONFLICT(scope,id) DO UPDATE SET working=excluded.working",
            params![scope, key, self.seal(key, row)?],
        )
        .stored()?;
        let conflict = if row.versions.len() > 1 {
            "INSERT OR IGNORE INTO sync_conflicts VALUES(?1,?2)"
        } else {
            "DELETE FROM sync_conflicts WHERE scope=?1 AND id=?2"
        };
        db.execute(conflict, params![scope, key]).stored()?;
        let outbox = if dirty {
            "INSERT OR REPLACE INTO sync_outbox(scope,id) VALUES(?1,?2)"
        } else {
            "DELETE FROM sync_outbox WHERE scope=?1 AND id=?2"
        };
        db.execute(outbox, params![scope, key]).stored()?;
        Ok(())
    }

    pub(super) fn merge_remote(&self, db: &Connection, remote: LocalRecord) -> Result<()> {
        let key = self.index(remote.scope, &remote.id)?;
        let mut merged = remote.clone();
        if let Some(old) = self.record(db, remote.scope, &key)? {
            merged.versions = merge_versions(
                old.base.as_ref().map(|r| &r.versions),
                &old.working.versions,
                &remote.versions,
            );
        }
        self.set_working(db, &key, &merged, merged.versions != remote.versions)?;
        db.execute(
            "UPDATE sync_records SET base=?3 WHERE scope=?1 AND id=?2",
            params![scope_id(remote.scope), key, self.seal(&key, &remote)?],
        )
        .stored()?;
        Ok(())
    }
}
