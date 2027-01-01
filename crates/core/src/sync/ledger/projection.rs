//! Compare against what the host actually materialized, since mobile deliberately
//! omits some records and native stores can normalize values as they are applied.
use super::*;
use std::collections::BTreeMap;

impl Ledger {
    pub(super) fn hidden_selection(scopes: &Scopes, id: &str) -> bool {
        !scopes.contains(&SyncScope::Credentials) && crate::sync::bridge::is_channel_selection(id)
    }
    // The channel selector belongs to Core for conflict resolution, but an
    // opt-out must also suspend pending selectors already in the outbox.
    pub(super) fn suspended_keys(&self, scopes: &Scopes) -> Result<[String; 3]> {
        let mut keys: [String; 3] = Default::default();
        if !scopes.contains(&SyncScope::Credentials) {
            for (key, id) in keys.iter_mut().zip(crate::sync::bridge::CHANNEL_SELECTIONS) {
                *key = self.index(SyncScope::Core, id)?;
            }
        }
        Ok(keys)
    }

    fn local_snapshot(
        &self,
        scopes: &Scopes,
        rows: Vec<LocalRecord>,
    ) -> Result<BTreeMap<String, LocalRecord>> {
        let mut snapshot = BTreeMap::new();
        for row in rows {
            row.validate()?;
            if !scopes.contains(&row.scope) || row.versions.len() != 1 {
                return Err(Fault::State);
            }
            if snapshot
                .insert(self.index(row.scope, &row.id)?, row)
                .is_some()
            {
                return Err(Fault::State);
            }
        }
        Ok(snapshot)
    }

    pub(crate) fn ingest(&mut self, scopes: &Scopes, rows: Vec<LocalRecord>) -> Result<()> {
        self.ingest_snapshot(scopes, rows, false)
    }

    /// During explicit conflict review, a new native edit becomes an additional
    /// candidate. An ordinary background push cannot replace an unresolved set.
    pub(crate) fn ingest_for_review(
        &mut self,
        scopes: &Scopes,
        rows: Vec<LocalRecord>,
    ) -> Result<()> {
        self.ingest_snapshot(scopes, rows, true)
    }

    fn ingest_snapshot(
        &mut self,
        scopes: &Scopes,
        rows: Vec<LocalRecord>,
        reviewing: bool,
    ) -> Result<()> {
        let mut snapshot = self.local_snapshot(scopes, rows)?;
        self.write(|db| {
            // Only a previously visible value disappearing is a local deletion.
            self.visit(
                db,
                "SELECT id,applied FROM sync_records WHERE scope=?1 AND applied IS NOT NULL",
                scopes,
                &mut |old| {
                    if Self::hidden_selection(scopes, &old.id) {
                        return Ok(());
                    }
                    let key = self.index(old.scope, &old.id)?;
                    if snapshot.get(&key) == Some(&old) {
                        snapshot.remove(&key);
                    } else if !old.versions.contains(&None) {
                        snapshot
                            .entry(key)
                            .or_insert_with(|| LocalRecord::new(old.scope, &old.id, None));
                    }
                    Ok(())
                },
            )?;
            if snapshot.is_empty() {
                return Ok(());
            }
            for (key, local) in snapshot {
                let mut working = local.clone();
                if let Some(old) = self.record(db, local.scope, &key)? {
                    if old.working.versions.len() > 1 {
                        require(reviewing)?;
                        working
                            .versions
                            .extend(old.working.versions.iter().cloned());
                    } else {
                        // A pull may have committed just before a crash, without the
                        // matching host write. Respect edits on both sides of that gap.
                        working.versions = merge_versions(
                            old.projected.as_ref().map(|r| &r.versions),
                            &local.versions,
                            &old.working.versions,
                        );
                    }
                }
                self.set_working(db, &key, &working, true)?;
                db.execute(
                    "UPDATE sync_records SET applied=?3,projected=?3 WHERE scope=?1 AND id=?2",
                    params![scope_id(local.scope), key, self.seal(&key, &local)?],
                )
                .stored()?;
            }
            advance(db)
        })
    }

    pub(crate) fn materialize(&self, scopes: &Scopes) -> Result<Vec<LocalRecord>> {
        let mut rows = Vec::new();
        self.read(|db| {
            let g = generation(db)?;
            self.visit(
                db,
                "SELECT id,working FROM sync_records LEFT JOIN sync_conflicts AS c
                USING(scope,id) WHERE scope=?1 AND c.id IS NULL ORDER BY id",
                scopes,
                &mut |row| {
                    if !Self::hidden_selection(scopes, &row.id) {
                        rows.push(row);
                    }
                    Ok(())
                },
            )?;
            require(g == generation(db)?)?;
            *self.snapshot.lock() = Some((g, scopes.clone()));
            Ok(rows)
        })
    }

    pub(crate) fn mark_applied(
        &mut self,
        scopes: &Scopes,
        rows: Vec<LocalRecord>,
        head: &str,
        settings: &[u8],
    ) -> Result<()> {
        let mut snapshot = self.local_snapshot(scopes, rows)?;
        let (g, selected) = self.snapshot.lock().take().ok_or(Fault::State)?;
        require(&selected == scopes)?;
        self.write(|db| {
            require(g == generation(db)?)?;
            // The bridge also reports unchanged local values for conflict keys.
            // Keep those as observations only. Their working candidates stay frozen.
            let mut changes = Vec::new();
            for &scope in scopes {
                let mut stmt = db
                    .prepare(
                        "SELECT id, applied, projected IS working FROM sync_records WHERE scope=?1",
                    )
                    .stored()?;
                let mut records = stmt.query([scope_id(scope)]).stored()?;
                while let Some(record) = records.next().stored()? {
                    let key: String = record.get(0).stored()?;
                    let prior: Option<Vec<u8>> = record.get(1).stored()?;
                    let same_projection: bool = record.get(2).stored()?;
                    let actual = snapshot.remove(&key);
                    let applied = prior
                        .as_ref()
                        .map(|blob| self.unseal::<LocalRecord>(&key, blob))
                        .transpose()?;
                    if applied
                        .as_ref()
                        .is_some_and(|r| Self::hidden_selection(scopes, &r.id))
                    {
                        continue;
                    }
                    if same_projection && applied == actual {
                        continue;
                    }
                    let payload = if applied == actual {
                        prior
                    } else {
                        actual
                            .as_ref()
                            .map(|row| self.seal(&key, row))
                            .transpose()?
                    };
                    changes.push((scope_id(scope), key, payload));
                }
            }
            if !changes.is_empty() {
                let mut update = db
                    .prepare(
                        "UPDATE sync_records SET applied=?3, projected=working
                              WHERE scope=?1 AND id=?2",
                    )
                    .stored()?;
                for (scope, key, payload) in changes {
                    update.execute(params![scope, key, payload]).stored()?;
                }
            }
            // A crash must not leave the first native baseline visible without
            // its pin. A subsequent join would misinterpret defaults as deletions.
            db.execute(
                "INSERT OR REPLACE INTO store_meta(key,value)
                        VALUES('sync.applied_anchor_head',?1)",
                [head],
            )
            .stored()?;
            db.execute(
                "INSERT OR REPLACE INTO sync_settings VALUES(1,?1)",
                [settings],
            )
            .stored()?;
            advance(db)
        })
    }

    pub(crate) fn counts(&self, scopes: &Scopes) -> Result<(usize, usize)> {
        self.read(|db| {
            let mut pending = 0;
            let mut conflicts = 0;
            let [a, b, c] = self.suspended_keys(scopes)?;
            for &scope in scopes {
                let (p, c): (i64, i64) = db
                    .query_row(
                        "SELECT
                    (SELECT count(*) FROM sync_outbox WHERE scope=?1 AND id NOT IN (?2,?3,?4)),
                    (SELECT count(*) FROM sync_conflicts WHERE scope=?1 AND id NOT IN (?2,?3,?4))",
                        params![scope_id(scope), a, b, c],
                        |r| Ok((r.get(0)?, r.get(1)?)),
                    )
                    .stored()?;
                pending += usize::try_from(p).stored()?;
                conflicts += usize::try_from(c).stored()?;
            }
            Ok((pending, conflicts))
        })
    }
}
