use super::*;
type Key = (Scope, String);
type Values = Vec<Option<Vec<u8>>>;
type Rows = BTreeMap<Key, Values>;
fn candidates(v: &Values) -> Vec<Candidate> {
    v.iter()
        .map(|value| match value {
            Some(bytes) => Candidate::Value(ProtectedValue(bytes.clone().into())),
            None => Candidate::Deleted,
        })
        .collect()
}
fn values(v: Vec<Candidate>) -> Values {
    v.into_iter()
        .map(|v| match v {
            Candidate::Value(p) => Some(p.0.into()),
            Candidate::Deleted => None,
        })
        .collect()
}
fn record((scope, id): &Key, v: &Values) -> ReplicaRecord {
    ReplicaRecord {
        key: RecordKey {
            scope: *scope,
            id: id.clone(),
        },
        versions: candidates(v),
    }
}
#[derive(Default)]
pub struct Store(Mutex<Replica>);
#[derive(Default)]
struct Replica {
    settings: Option<SyncSettings>,
    revision: u64,
    binding: Option<Binding>,
    generation: u64,
    last_sync: Option<WallTimestamp>,
    anchor: Option<Anchor>,
    journal: Option<Publication>,
    working: Rows,
    base: Rows,
    frozen: Rows,
    stage: Rows,
    outbox: BTreeMap<Key, u64>,
    sequence: u64,
    fail_stage: bool,
}
impl Replica {
    fn enqueue(&mut self, key: Key, v: Values) {
        self.sequence += 1;
        self.working.insert(key.clone(), v);
        self.outbox.insert(key, self.sequence);
    }
    fn settle(&mut self, merge: MergeVersions, published: bool) -> Result<(), SyncError> {
        if published {
            let cut = self.journal.as_ref().unwrap().cut.0;
            for (key, v) in std::mem::take(&mut self.frozen) {
                if self.outbox.get(&key).is_some_and(|s| *s <= cut) {
                    self.outbox.remove(&key);
                }
                self.base.insert(key, v);
            }
        }
        for (key, remote) in std::mem::take(&mut self.stage) {
            let base = self.base.get(&key).map(candidates);
            let merged = if let Some(v) = self.working.get(&key) {
                values(merge(
                    base.as_deref(),
                    &candidates(v),
                    &candidates(&remote),
                )?)
            } else {
                remote.clone()
            };
            self.base.insert(key.clone(), remote.clone());
            if merged == remote {
                self.outbox.remove(&key);
                self.working.insert(key, merged);
            } else {
                self.enqueue(key, merged);
            }
        }
        self.frozen.clear();
        self.journal = None;
        Ok(())
    }
}
impl Store {
    pub fn edit(&self, scope: Scope, id: &str, value: Option<&[u8]>) {
        let mut r = self.0.lock().unwrap();
        r.enqueue((scope, id.into()), vec![value.map(Vec::from)]);
        r.generation += 1;
    }
    pub fn get(&self, scope: Scope, id: &str) -> Option<Values> {
        self.0
            .lock()
            .unwrap()
            .working
            .get(&(scope, id.into()))
            .cloned()
    }
    pub fn fail_stage(&self) {
        self.0.lock().unwrap().fail_stage = true
    }
    pub fn checkpointed(&self) -> bool {
        self.0.lock().unwrap().anchor.is_some()
    }
}
impl SyncPreferences for Store {
    fn load(&self) -> BoxFuture<'_, Result<(Revision, SyncSettings), SyncError>> {
        Box::pin(async move {
            let r = self.0.lock().unwrap();
            Ok((
                Revision(r.revision),
                match r.settings.as_ref() {
                    Some(SyncSettings::Accepted(c)) => SyncSettings::Accepted(c.clone()),
                    Some(SyncSettings::Pending(p)) => SyncSettings::Pending(p.clone()),
                    _ => SyncSettings::Disconnected,
                },
            ))
        })
    }
    fn save(
        &self,
        expected: Revision,
        v: SyncSettings,
    ) -> BoxFuture<'_, Result<Revision, SyncError>> {
        Box::pin(async move {
            let mut r = self.0.lock().unwrap();
            if expected.0 != r.revision {
                return Err(SyncError::Busy);
            }
            r.settings = Some(v);
            r.revision += 1;
            Ok(Revision(r.revision))
        })
    }
}
impl SyncData for Store {
    fn bind(&self, b: Binding) -> Result<(), SyncError> {
        let mut r = self.0.lock().unwrap();
        if let Some(old) = &r.binding {
            if old.vault != b.vault || old.device_identity != b.device_identity {
                return Err(SyncError::Conflict);
            }
        } else {
            r.binding = Some(b);
            r.generation += 1
        }
        Ok(())
    }
    fn mark_synced(&self, c: &Consent, at: WallTimestamp) -> Result<(), SyncError> {
        let mut rep = self.0.lock().unwrap();
        if !matches!(&rep.settings,Some(SyncSettings::Accepted(saved)) if saved==c) {
            return Err(SyncError::ConsentRequired);
        }
        rep.last_sync = Some(at);
        Ok(())
    }
    fn head(&self, scopes: &Scopes) -> Result<ReplicaHead, SyncError> {
        let r = self.0.lock().unwrap();
        let cut = r
            .outbox
            .iter()
            .filter(|((s, _), _)| scopes.contains(s))
            .map(|(_, n)| *n)
            .max()
            .unwrap_or_default();
        Ok(ReplicaHead {
            last_synced_at: r.last_sync,
            generation: Generation(r.generation),
            pending_through: SequenceNo(cut),
            anchor: r.anchor.as_ref().map(|a| Anchor {
                validator: a.validator.clone(),
                complete: a.complete.clone(),
                checkpoint: a.checkpoint.clone(),
            }),
        })
    }
    fn scan(
        &self,
        scopes: &Scopes,
        mode: Scan,
        emit: &mut dyn FnMut(ReplicaRecord) -> Result<(), SyncError>,
    ) -> Result<(), SyncError> {
        let r = self.0.lock().unwrap();
        for (k, v) in &r.working {
            if scopes.contains(&k.0)
                && (matches!(mode, Scan::Checkpoint) || r.outbox.contains_key(k))
            {
                emit(record(k, v))?
            }
        }
        Ok(())
    }
    fn conflicts(&self, scopes: &Scopes) -> Result<Vec<ReplicaRecord>, SyncError> {
        Ok(self
            .0
            .lock()
            .unwrap()
            .working
            .iter()
            .filter(|(k, v)| scopes.contains(&k.0) && v.len() > 1)
            .map(|(k, v)| record(k, v))
            .collect())
    }
    fn commit(&self, g: Generation, change: ReplicaChange) -> Result<Generation, SyncError> {
        let mut r = self.0.lock().unwrap();
        if r.generation != g.0 {
            return Err(SyncError::Busy);
        }
        match change {
            ReplicaChange::BeginPull => r.stage.clear(),
            ReplicaChange::Stage(rows) => {
                if std::mem::take(&mut r.fail_stage) {
                    return Err(SyncError::Storage);
                }
                for row in rows {
                    r.stage
                        .insert((row.key.scope, row.key.id), values(row.versions));
                }
            }
            ReplicaChange::Settle {
                anchor,
                settlement,
                merge,
            } => {
                r.settle(merge, matches!(settlement, Settlement::Published))?;
                r.anchor = Some(anchor);
            }
            ReplicaChange::Resolve { reviewed, choice } => {
                let key = (reviewed.key.scope, reviewed.key.id);
                if r.working.get(&key) != Some(&values(reviewed.versions)) {
                    return Err(SyncError::Busy);
                }
                r.enqueue(key, values(vec![choice]));
            }
            ReplicaChange::Disconnect | ReplicaChange::DisconnectReviewed(_) => {
                if let ReplicaChange::DisconnectReviewed(expected) = change
                    && expected.0 != r.revision
                {
                    return Err(SyncError::Conflict);
                }

                r.settings = None;
                r.revision += 1;
                r.binding = None;
                r.last_sync = None;
                r.anchor = None;
                r.stage.clear();
                r.frozen.clear();
                r.base.clear();
                r.journal = None;
            }
        }
        r.generation += 1;
        Ok(Generation(r.generation))
    }
}
impl SyncJournal for Store {
    fn load(&self) -> Result<Option<Publication>, SyncError> {
        Ok(self
            .0
            .lock()
            .unwrap()
            .journal
            .as_ref()
            .map(|p| Publication {
                expected: p.expected.clone(),
                cut: p.cut,
                head: p.head.clone(),
                objects: p.objects.clone(),
                scopes: p.scopes.clone(),
                uploaded: p.uploaded.clone(),
                intent: p.intent.clone(),
            }))
    }
    fn apply(&self, g: Generation, change: JournalChange) -> Result<(), SyncError> {
        let mut r = self.0.lock().unwrap();
        if r.generation != g.0 {
            return Err(SyncError::Busy);
        }
        match change {
            JournalChange::Freeze(p) => {
                if r.journal.is_some() {
                    return Err(SyncError::Busy);
                }
                r.frozen = r
                    .working
                    .iter()
                    .filter(|(k, _)| {
                        p.scopes.contains(&k.0) && r.outbox.get(*k).is_some_and(|n| *n <= p.cut.0)
                    })
                    .map(|(k, v)| (k.clone(), v.clone()))
                    .collect();
                r.journal = Some(p);
            }
            JournalChange::ConfirmUpload { head, object } => {
                let p = r.journal.as_mut().unwrap();
                assert_eq!(p.head, head);
                assert!(p.objects.contains(&object));
                p.uploaded.insert(object);
            }
            JournalChange::DiscardUnpublished => {
                r.journal = None;
                r.frozen.clear()
            }
        }
        Ok(())
    }
}
