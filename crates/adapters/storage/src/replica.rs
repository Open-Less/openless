//! App documents use Core/{preferences,knowledge}, Credentials/channels and
//! History/{record/*,usage/*,activity/*}. Other keys stay opaque.
//! A pending sequence belongs to the current working set. Frozen values survive
//! subsequent edits, so publishing a cut never acknowledges those edits.
use super::*;
use crate::sync_settings::{error, scope, scopes, tags};
use chacha20poly1305::{
    XNonce,
    aead::{Aead, Payload},
};
use openless_sync_contract::*;
use openless_values::*;

type Versions = Vec<Option<Vec<u8>>>;
fn versions(items: &[Candidate]) -> Versions {
    items
        .iter()
        .map(|x| match x {
            Candidate::Deleted => None,
            Candidate::Value(v) => Some(v.0.to_vec()),
        })
        .collect()
}
fn candidates(items: Versions) -> Vec<Candidate> {
    items
        .into_iter()
        .map(|x| match x {
            None => Candidate::Deleted,
            Some(v) => Candidate::Value(ProtectedValue(v.into())),
        })
        .collect()
}

fn bump(db: &Connection) -> Db<Generation> {
    Ok(Generation(db.query_row(
        "UPDATE profile SET generation=generation+1 RETURNING generation",
        [],
        |r| r.get(0),
    )?))
}
fn sequence(db: &Connection) -> Db<u64> {
    Ok(db.query_row(
        "UPDATE profile SET sequence=sequence+1 RETURNING sequence",
        [],
        |r| r.get(0),
    )?)
}
fn app_scope(id: &str) -> Option<u8> {
    if id == "channels" {
        Some(2)
    } else if matches!(id, "preferences" | "knowledge") {
        Some(0)
    } else if id.starts_with("record/") || id.starts_with("usage/") || id.starts_with("activity/") {
        Some(1)
    } else {
        None
    }
}
pub(super) fn local(db: &Connection, id: &str, bytes: Option<&[u8]>) -> Db<()> {
    enqueue(db, id, serde_json::to_vec(&[bytes])?)
}
pub(super) fn enqueue(db: &Connection, id: &str, raw: Vec<u8>) -> Db<()> {
    let seq = sequence(db)?;
    db.execute(
        "INSERT INTO replica(scope,id,working,pending) VALUES(?,?,?,?)
        ON CONFLICT(scope,id) DO UPDATE SET
        working=excluded.working,pending=excluded.pending",
        params![app_scope(id).ok_or(Failure::Invalid)?, id, raw, seq],
    )?;
    bump(db)?;
    Ok(())
}
fn check(db: &Connection, expected: Generation) -> Db<()> {
    let current: u64 = db.query_row("SELECT generation FROM profile", [], |r| r.get(0))?;
    if expected.0 != current {
        return Err(Failure::Conflict(current));
    }
    Ok(())
}
fn pending(db: &Connection, s: &Scopes) -> Db<SequenceNo> {
    let mut cut = 0;
    for tag in tags(s) {
        let n: u64 = db.query_row(
            "SELECT coalesce(max(pending),0) FROM replica WHERE scope=?",
            [tag],
            |r| r.get(0),
        )?;
        cut = cut.max(n)
    }
    Ok(SequenceNo(cut))
}
fn anchor(store: &Storage, db: &Connection) -> Db<Option<Anchor>> {
    let a: Option<Vec<u8>> = db.query_row("SELECT anchor FROM profile", [], |r| r.get(0))?;
    a.map(|a| {
        let (validator, checkpoint, s): (String, Box<[u8]>, Value) =
            serde_json::from_slice(&store.open_blob(b"anchor", &a)?)?;
        Ok(Anchor {
            validator,
            checkpoint,
            complete: scopes(&s)?,
        })
    })
    .transpose()
}
fn publication(store: &Storage, db: &Connection) -> Db<Option<Publication>> {
    let raw: Option<Vec<u8>> = db.query_row("SELECT publication FROM profile", [], |r| r.get(0))?;
    raw.map(|r| {
        let (expected, cut, t, head, objects, uploaded, intent): (_, _, Value, _, _, _, _) =
            serde_json::from_slice(&store.open_blob(b"publication", &r)?)?;
        Ok(Publication {
            expected,
            cut: SequenceNo(cut),
            scopes: scopes(&t)?,
            head,
            objects,
            uploaded,
            intent,
        })
    })
    .transpose()
}
fn store_publication(store: &Storage, db: &Connection, p: Publication) -> Db<()> {
    let data = serde_json::to_vec(&(
        p.expected,
        p.cut.0,
        tags(&p.scopes),
        p.head,
        p.objects,
        p.uploaded,
        p.intent,
    ))?;
    db.execute(
        "UPDATE profile SET publication=?",
        [store.seal(b"publication", &data)?],
    )?;
    Ok(())
}
fn discard(db: &Connection) -> Db<()> {
    db.execute_batch("UPDATE replica SET frozen=NULL WHERE frozen IS NOT NULL; UPDATE profile SET publication=NULL;")?;
    Ok(())
}
fn clear_stage(db: &Connection) -> Db<()> {
    db.execute_batch(
        "UPDATE replica SET stage=NULL WHERE stage IS NOT NULL;
        DELETE FROM replica WHERE working IS NULL;
        UPDATE profile SET pulling=0;",
    )?;
    Ok(())
}
fn project_versions(
    db: &Connection,
    tag: u8,
    id: &str,
    values: &Versions,
    encrypted: &[u8],
) -> Db<()> {
    if app_scope(id) == Some(tag) && values.len() == 1 {
        if id == "channels" {
            return portable::stage_channels(db, values[0].as_deref(), encrypted);
        }
        let payload = values[0]
            .as_deref()
            .map(|bytes| portable::incoming(db, id, bytes))
            .transpose()?;
        project(db, id, payload.as_deref())?;
        if let Some(bytes) = payload {
            let v: Value = serde_json::from_slice(&bytes)?;
            if id.starts_with("record/") {
                let record = history::decode_record(&v)?;
                if id != format!("record/{:020}", record.id.0) {
                    return Err(Failure::Invalid);
                }
            }
            if id == "retention" {
                history::state(db)?;
            }
            if id.starts_with("activity/") {
                for key in ["count", "duration", "words"] {
                    parse::<u64>(&v[key])?;
                }
            }
            if id.starts_with("usage/") {
                history::decode_usage(&v)?;
            }
            documents::validate(db, id)?;
        }
    }
    Ok(())
}
impl Storage {
    fn pack(&self, tag: u8, id: &str, values: &Versions) -> Db<Vec<u8>> {
        if values.is_empty() {
            return Err(Failure::Invalid);
        }
        let data = serde_json::to_vec(values)?;
        if tag != 2 {
            return Ok(data);
        }
        self.seal(format!("credential/{id}").as_bytes(), &data)
    }
    pub(super) fn seal(&self, aad: &[u8], data: &[u8]) -> Db<Vec<u8>> {
        encrypt(self.cipher.get().ok_or(Failure::Unavailable)?, aad, data)
    }
    pub(super) fn unpack(&self, tag: u8, id: &str, raw: &[u8]) -> Db<Versions> {
        if tag != 2 {
            return Ok(serde_json::from_slice(raw)?);
        }
        Ok(serde_json::from_slice(
            &self.open_blob(format!("credential/{id}").as_bytes(), raw)?,
        )?)
    }
    pub(super) fn open_blob(&self, aad: &[u8], raw: &[u8]) -> Db<Vec<u8>> {
        let (nonce, msg) = raw.split_at_checked(24).ok_or(Failure::Invalid)?;
        let cipher = self.cipher.get().ok_or(Failure::Unavailable)?;
        let plain = cipher
            .decrypt(
                &XNonce::try_from(nonce).map_err(|_| Failure::Invalid)?,
                Payload { msg, aad },
            )
            .map_err(|_| Failure::Sync(SyncError::Integrity))?;
        Ok(plain)
    }
    fn merge(&self, db: &Connection, merge: MergeVersions, complete: &Scopes) -> Db<()> {
        let mut stmt = db.prepare(
            "SELECT scope,id,base,working,stage,pending FROM replica
            WHERE stage IS NOT NULL ORDER BY scope,id",
        )?;
        let mut rows = stmt.query([])?;
        while let Some(row) = rows.next()? {
            let tag: u8 = row.get(0)?;
            let id: String = row.get(1)?;
            if !tags(complete).contains(&tag) {
                return Err(Failure::Invalid);
            }
            let read = |i: usize| -> Db<Option<Vec<Candidate>>> {
                row.get::<_, Option<Vec<u8>>>(i)?
                    .map(|raw| self.unpack(tag, &id, &raw).map(candidates))
                    .transpose()
            };
            let base = read(2)?;
            let working = read(3)?.unwrap_or_default();
            let incoming = read(4)?.ok_or(Failure::Invalid)?;
            let merged =
                versions(&merge(base.as_deref(), &working, &incoming).map_err(Failure::Sync)?);
            let raw = self.pack(tag, &id, &merged)?;
            project_versions(db, tag, &id, &merged, &raw)?;
            // A pull alone cannot acknowledge a local outbox entry.
            let pending = if merged == versions(&incoming) {
                row.get(5)?
            } else {
                Some(sequence(db)?)
            };
            db.execute(
                "UPDATE replica SET base=stage,working=?,pending=? WHERE scope=? AND id=?",
                params![raw, pending, tag, id],
            )?;
        }
        Ok(())
    }
    fn settle(
        &self,
        db: &Connection,
        a: Anchor,
        settlement: Settlement,
        merge: MergeVersions,
    ) -> Db<()> {
        if a.validator.is_empty() {
            return Err(Failure::Invalid);
        }
        let p = publication(self, db)?;
        match settlement {
            Settlement::Published => {
                let p = p.ok_or(Failure::Missing)?;
                if !p.scopes.is_subset(&a.complete) {
                    return Err(Failure::Invalid);
                }
                if p.uploaded != p.objects {
                    return Err(Failure::Sync(SyncError::Busy));
                }
                db.execute(
                    "UPDATE replica SET base=frozen,
                    pending=CASE WHEN pending<=? THEN NULL ELSE pending END
                    WHERE frozen IS NOT NULL",
                    [p.cut.0],
                )?;
            }
            Settlement::Pulled | Settlement::LostRace => {
                if matches!(settlement, Settlement::LostRace) != p.is_some() {
                    return Err(Failure::Sync(SyncError::Conflict));
                }
                if !db.query_row("SELECT pulling FROM profile", [], |r| r.get::<_, bool>(0))? {
                    return Err(Failure::Invalid);
                }
                self.merge(db, merge, &a.complete)?;
            }
        }
        clear_stage(db)?;
        discard(db)?;
        db.execute(
            "UPDATE profile SET anchor=?",
            [self.seal(
                b"anchor",
                &serde_json::to_vec(&(a.validator, a.checkpoint, tags(&a.complete)))?,
            )?],
        )?;
        Ok(())
    }
}
impl SyncData for Storage {
    fn bind(&self, b: Binding) -> Result<(), SyncError> {
        self.write_db(|db| {
            if b.vault.is_empty() || b.device_identity.is_empty() {
                return Err(Failure::Invalid);
            }
            let bound: Option<String> =
                db.query_row("SELECT binding FROM profile", [], |r| r.get(0))?;
            let target = serde_json::to_string(&(b.vault, b.device_identity))?;
            if let Some(existing) = bound {
                if existing != target {
                    return Err(Failure::Sync(SyncError::Conflict));
                }
            } else {
                db.execute("UPDATE profile SET binding=?", [target])?;
                bump(db)?;
            }
            Ok(())
        })
        .map_err(error)
    }
    fn mark_synced(&self, consent: &Consent, at: WallTimestamp) -> Result<(), SyncError> {
        self.write_db(|db|{
            if !matches!(sync_settings::load(db)?.1,SyncSettings::Accepted(current) if current==*consent) {
                return Err(Failure::Sync(SyncError::ConsentRequired));
            }
            db.execute("INSERT INTO sync_activity(singleton,last_success) VALUES(1,?) ON CONFLICT(singleton) DO UPDATE SET last_success=excluded.last_success",[at.0])?;
            Ok(())
        }).map_err(error)
    }
    fn head(&self, s: &Scopes) -> Result<ReplicaHead, SyncError> {
        self.read_db(|db| {
            Ok(ReplicaHead {
                generation: Generation(db.query_row(
                    "SELECT generation FROM profile",
                    [],
                    |r| r.get(0),
                )?),
                last_synced_at: db
                    .query_row("SELECT last_success FROM sync_activity", [], |row| {
                        row.get(0)
                    })
                    .optional()?
                    .map(WallTimestamp),
                anchor: anchor(self, db)?,
                pending_through: pending(db, s)?,
            })
        })
        .map_err(error)
    }
    fn pending_count(&self, s: &Scopes) -> Result<u64, SyncError> {
        self.read_db(|db|{
            let mut count=0;
            for tag in tags(s) {
                count+=db.query_row("SELECT count(*) FROM replica WHERE scope=? AND working IS NOT NULL AND pending IS NOT NULL",[tag],|row|row.get::<_,u64>(0))?;
            }
            Ok(count)
        }).map_err(error)
    }
    fn scan(
        &self,
        s: &Scopes,
        mode: Scan,
        emit: &mut dyn FnMut(ReplicaRecord) -> Result<(), SyncError>,
    ) -> Result<(), SyncError> {
        self.read_db(|db| {
            let mut stmt = db.prepare(
                "SELECT id,working FROM replica
                WHERE scope=? AND working IS NOT NULL
                AND (? OR pending IS NOT NULL) ORDER BY id",
            )?;
            for &scope_id in s {
                let tag = scope(&scope_id);
                let mut rows = stmt.query(params![tag, matches!(mode, Scan::Checkpoint)])?;
                while let Some(row) = rows.next()? {
                    let id: String = row.get(0)?;
                    let versions = candidates(self.unpack(tag, &id, &row.get::<_, Vec<u8>>(1)?)?);
                    emit(ReplicaRecord {
                        key: RecordKey {
                            scope: scope_id,
                            id,
                        },
                        versions,
                    })
                    .map_err(Failure::Sync)?;
                }
            }
            Ok(())
        })
        .map_err(error)
    }
    fn conflicts(&self, s: &Scopes) -> Result<Vec<ReplicaRecord>, SyncError> {
        let mut conflicts = vec![];
        self.scan(s, Scan::Checkpoint, &mut |r| {
            if r.versions.len() > 1 {
                conflicts.push(r)
            }
            Ok(())
        })?;
        Ok(conflicts)
    }
    fn commit(&self, g: Generation, change: ReplicaChange) -> Result<Generation, SyncError> {
        self.write_db(|db| {
            check(db, g)?;
            match change {
                ReplicaChange::BeginPull => {
                    clear_stage(db)?;
                    db.execute("UPDATE profile SET pulling=1", [])?;
                }
                ReplicaChange::Stage(rows) => {
                    let pulling: bool =
                        db.query_row("SELECT pulling FROM profile", [], |r| r.get(0))?;
                    if !pulling {
                        return Err(Failure::Invalid);
                    }
                    for row in rows {
                        if row.key.id.is_empty() {
                            return Err(Failure::Invalid);
                        }
                        let tag = scope(&row.key.scope);
                        let raw = self.pack(tag, &row.key.id, &versions(&row.versions))?;
                        db.execute(
                            "INSERT INTO replica(scope,id,stage) VALUES(?,?,?)
                        ON CONFLICT(scope,id) DO UPDATE SET stage=excluded.stage",
                            params![tag, row.key.id, raw],
                        )?;
                    }
                }
                ReplicaChange::Settle {
                    anchor,
                    settlement,
                    merge,
                } => self.settle(db, anchor, settlement, merge)?,
                ReplicaChange::Resolve { reviewed, choice } => {
                    let tag = scope(&reviewed.key.scope);
                    let id = reviewed.key.id;
                    let sql = "SELECT working FROM replica WHERE scope=? AND id=?";
                    let raw: Vec<u8> = db
                        .query_row(sql, params![tag, id], |r| r.get(0))
                        .optional()?
                        .ok_or(Failure::Missing)?;
                    let current = self.unpack(tag, &id, &raw)?;
                    let values = versions(&[choice]);
                    if current.len() < 2
                        || current != versions(&reviewed.versions)
                        || !current.contains(&values[0])
                    {
                        return Err(Failure::Conflict(g.0));
                    }
                    project_versions(db, tag, &id, &values, &self.pack(tag, &id, &values)?)?;
                    db.execute(
                        "UPDATE replica SET working=?,pending=?
                    WHERE scope=? AND id=?",
                        params![self.pack(tag, &id, &values)?, sequence(db)?, tag, id],
                    )?;
                }
                ReplicaChange::Disconnect | ReplicaChange::DisconnectReviewed(_) => {
                    if let ReplicaChange::DisconnectReviewed(expected) = change
                        && sync_settings::load(db)?.0 != expected
                    {
                        return Err(Failure::Sync(SyncError::Conflict));
                    }
                    clear_stage(db)?;
                    discard(db)?;
                    sync_settings::disconnect(db)?;
                    db.execute("DELETE FROM sync_activity", [])?;
                    db.execute_batch(
                        "UPDATE profile SET binding=NULL,anchor=NULL;UPDATE replica SET base=NULL;",
                    )?;
                    let seq = sequence(db)?;
                    db.execute("UPDATE replica SET pending=?", [seq])?;
                }
            }
            bump(db)
        })
        .map_err(error)
    }
}
impl SyncJournal for Storage {
    fn load(&self) -> Result<Option<Publication>, SyncError> {
        self.read_db(|db| publication(self, db)).map_err(error)
    }
    fn apply(&self, g: Generation, change: JournalChange) -> Result<(), SyncError> {
        self.write_db(|db| {
            check(db, g)?;
            match change {
                JournalChange::Freeze(p) => {
                    if publication(self, db)?.is_some() {
                        return Err(Failure::Sync(SyncError::Busy));
                    }
                    if !db.query_row("SELECT binding IS NOT NULL FROM profile", [], |r| {
                        r.get::<_, bool>(0)
                    })? {
                        return Err(Failure::Missing);
                    }
                    if p.scopes.is_empty()
                        || p.head.is_empty()
                        || !p.uploaded.is_subset(&p.objects)
                        || pending(db, &p.scopes)? != p.cut
                    {
                        return Err(Failure::Invalid);
                    }
                    if anchor(self, db)?.map(|a| a.validator) != p.expected {
                        return Err(Failure::Conflict(g.0));
                    }
                    for tag in tags(&p.scopes) {
                        db.execute(
                            "UPDATE replica SET frozen=working WHERE scope=? AND pending<=?",
                            params![tag, p.cut.0],
                        )?;
                    }
                    store_publication(self, db, p)
                }
                JournalChange::ConfirmUpload { head, object } => {
                    let mut p = publication(self, db)?.ok_or(Failure::Missing)?;
                    if p.head != head || !p.objects.contains(&object) {
                        return Err(Failure::Conflict(g.0));
                    }
                    p.uploaded.insert(object);
                    store_publication(self, db, p)
                }
                JournalChange::DiscardUnpublished => discard(db),
            }
        })
        .map_err(error)
    }
}

pub(super) fn encrypt(cipher: &XChaCha20Poly1305, aad: &[u8], data: &[u8]) -> Db<Vec<u8>> {
    let mut nonce = XNonce::default();
    getrandom::fill(&mut nonce).map_err(|_| Failure::Unavailable)?;
    let mut out = nonce.to_vec();
    out.extend(
        cipher
            .encrypt(&nonce, Payload { msg: data, aad })
            .map_err(|_| Failure::Unavailable)?,
    );
    Ok(out)
}
