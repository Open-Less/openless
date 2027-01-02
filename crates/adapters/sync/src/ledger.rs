//! Translate the engine's stable pull generation to the store's per-commit CAS.
use openless_credentials_contract::ProtectedValue;
use openless_sync_client::{
    self as wire, Fault, LocalLedger, LocalRecord, Result, SyncScope, Versions, protocol::vault,
};
use openless_sync_contract::*;
use openless_values::{Generation, SequenceNo};

pub(crate) struct Ledger<'a> {
    pub data: &'a dyn SyncData,
    pub journal: &'a dyn SyncJournal,
    pub selected: &'a Scopes,
    pub stage: Option<(Generation, Generation)>,
    pub reviewed: Option<Generation>,
}

pub(crate) fn fault(e: SyncError) -> Fault {
    match e {
        SyncError::Busy | SyncError::Conflict => Fault::Busy,
        SyncError::InvalidData => Fault::Format,
        SyncError::Limit => Fault::Limit,
        SyncError::Integrity => Fault::Integrity,
        SyncError::Rollback => Fault::Rollback,
        _ => Fault::Storage,
    }
}
pub(crate) fn scopes(s: &Scopes) -> wire::Scopes {
    s.iter()
        .map(|s| match s {
            Scope::Core => SyncScope::Core,
            Scope::Credentials => SyncScope::Credentials,
            Scope::History => SyncScope::History,
        })
        .collect()
}
pub(crate) fn domain(s: SyncScope) -> Scope {
    match s {
        SyncScope::Core => Scope::Core,
        SyncScope::History => Scope::History,
        SyncScope::Credentials => Scope::Credentials,
    }
}
fn selected(s: &wire::Scopes) -> Scopes {
    s.iter().copied().map(domain).collect()
}
fn versions(v: &[Candidate]) -> Versions {
    v.iter()
        .map(|c| match c {
            Candidate::Deleted => None,
            Candidate::Value(p) => Some(vault::encode(&p.0)),
        })
        .collect()
}
fn candidate(c: &Option<String>) -> Result<Candidate> {
    match c {
        None => Ok(Candidate::Deleted),
        Some(s) => Ok(Candidate::Value(ProtectedValue(vault::decode(s)?.into()))),
    }
}
fn merge(
    base: Option<&[Candidate]>,
    local: &[Candidate],
    remote: &[Candidate],
) -> std::result::Result<Vec<Candidate>, SyncError> {
    let merged = wire::merge_versions(
        base.map(versions).as_ref(),
        &versions(local),
        &versions(remote),
    );
    if merged.len() > 128 {
        return Err(SyncError::Limit);
    }
    merged
        .iter()
        .map(candidate)
        .collect::<Result<_>>()
        .map_err(super::error)
}
fn allowed(s: Scope, id: &str) -> bool {
    id != "channels" || s == Scope::Credentials
}
fn row(r: ReplicaRecord) -> Result<LocalRecord> {
    if !allowed(r.key.scope, &r.key.id) {
        return Err(Fault::Format);
    }
    let scope = match r.key.scope {
        Scope::Core => SyncScope::Core,
        Scope::Credentials => SyncScope::Credentials,
        Scope::History => SyncScope::History,
    };
    let row = LocalRecord {
        scope,
        id: r.key.id,
        versions: versions(&r.versions),
    };
    row.validate()?;
    Ok(row)
}
fn record(s: SyncScope, id: &str, v: &Versions) -> Result<ReplicaRecord> {
    let scope = domain(s);
    if !allowed(scope, id) {
        return Err(Fault::Format);
    }
    Ok(ReplicaRecord {
        key: RecordKey {
            scope,
            id: id.into(),
        },
        versions: v.iter().map(candidate).collect::<Result<_>>()?,
    })
}
impl Ledger<'_> {
    fn head(&self) -> Result<ReplicaHead> {
        self.data.head(self.selected).map_err(fault)
    }
}
impl LocalLedger for Ledger<'_> {
    fn bind(&mut self, vault: &str, device: &str) -> Result<()> {
        self.data
            .bind(Binding {
                vault: vault.into(),
                device_identity: device.into(),
            })
            .map_err(fault)
    }
    fn anchor(&self) -> Result<Option<wire::Anchor>> {
        self.head()?
            .anchor
            .map(|a| {
                let (head, grants) =
                    serde_json::from_slice(&a.checkpoint).map_err(|_| Fault::Integrity)?;
                Ok(wire::Anchor {
                    tag: a.validator,
                    head,
                    grants,
                    scopes: scopes(&a.complete),
                })
            })
            .transpose()
    }
    fn generation(&self) -> Result<u64> {
        Ok(self.head()?.generation.0)
    }
    fn outbox_cut(&self, s: &wire::Scopes) -> Result<u64> {
        Ok(self
            .data
            .head(&selected(s))
            .map_err(fault)?
            .pending_through
            .0)
    }
    fn scan(
        &self,
        s: &wire::Scopes,
        checkpoint: bool,
        emit: &mut dyn FnMut(LocalRecord) -> Result<()>,
    ) -> Result<()> {
        self.data
            .scan(
                &selected(s),
                if checkpoint {
                    Scan::Checkpoint
                } else {
                    Scan::Pending
                },
                &mut |r| {
                    let r = row(r).map_err(super::error)?;
                    if !s.contains(&r.scope) {
                        return Err(SyncError::Integrity);
                    }
                    emit(r).map_err(super::error)
                },
            )
            .map_err(fault)
    }
    fn save_intent(&mut self, g: u64, i: &wire::Intent) -> Result<()> {
        let intent = serde_json::to_vec(&(&i.grants, &i.files, i.control, i.recovery))
            .map_err(|_| Fault::Format)?;
        self.journal
            .apply(
                Generation(g),
                JournalChange::Freeze(Publication {
                    cut: SequenceNo(i.cut),
                    expected: i.expected.clone(),
                    head: i.head.clone().into(),
                    scopes: selected(&i.scopes),
                    objects: i.files.iter().map(|(k, _)| k.clone()).collect(),
                    uploaded: i.uploaded.clone(),
                    intent: intent.into(),
                }),
            )
            .map_err(fault)
    }
    fn load_intent(&self) -> Result<Option<wire::Intent>> {
        self.journal
            .load()
            .map_err(fault)?
            .map(|p| {
                let (grants, files, control, recovery): (
                    Vec<u8>,
                    wire::protocol::Files,
                    bool,
                    bool,
                ) = serde_json::from_slice(&p.intent).map_err(|_| Fault::Integrity)?;
                if files.len() != p.objects.len()
                    || files.iter().any(|(k, _)| !p.objects.contains(k))
                    || !p.uploaded.is_subset(&p.objects)
                {
                    return Err(Fault::Integrity);
                }
                Ok(wire::Intent {
                    expected: p.expected,
                    head: p.head.into(),
                    grants,
                    files,
                    control,
                    recovery,
                    scopes: scopes(&p.scopes),
                    cut: p.cut.0,
                    uploaded: p.uploaded,
                })
            })
            .transpose()
    }
    fn record_upload(&mut self, g: u64, head: &[u8], path: &str) -> Result<()> {
        self.journal
            .apply(
                Generation(g),
                JournalChange::ConfirmUpload {
                    head: head.into(),
                    object: path.into(),
                },
            )
            .map_err(fault)
    }
    fn clear_intent(&mut self, g: u64) -> Result<()> {
        self.journal
            .apply(Generation(g), JournalChange::DiscardUnpublished)
            .map_err(fault)
    }
    fn begin_pull_stage(&mut self, g: u64) -> Result<()> {
        let next = self
            .data
            .commit(Generation(g), ReplicaChange::BeginPull)
            .map_err(fault)?;
        self.stage = Some((Generation(g), next));
        Ok(())
    }
    fn stage_block_records(&mut self, rows: &[LocalRecord]) -> Result<()> {
        let (_, g) = self.stage.as_mut().ok_or(Fault::State)?;
        let batch = rows
            .iter()
            .map(|r| {
                if !self.selected.contains(&domain(r.scope)) {
                    return Err(Fault::Integrity);
                }
                record(r.scope, &r.id, &r.versions)
            })
            .collect::<Result<_>>()?;
        *g = self
            .data
            .commit(*g, ReplicaChange::Stage(batch))
            .map_err(fault)?;
        Ok(())
    }
    fn commit_staged_pull(&mut self, g: u64, a: &wire::Anchor, o: wire::Outcome) -> Result<()> {
        let (start, current) = self.stage.take().ok_or(Fault::State)?;
        if start.0 != g {
            return Err(Fault::Busy);
        }
        let checkpoint = serde_json::to_vec(&(&a.head, &a.grants)).map_err(|_| Fault::Format)?;
        let anchor = Anchor {
            validator: a.tag.clone(),
            complete: selected(&a.scopes),
            checkpoint: checkpoint.into(),
        };
        let settlement = match o {
            wire::Outcome::Pull => Settlement::Pulled,
            wire::Outcome::Published => Settlement::Published,
            wire::Outcome::LostRace => Settlement::LostRace,
        };
        self.data
            .commit(
                current,
                ReplicaChange::Settle {
                    anchor,
                    settlement,
                    merge,
                },
            )
            .map_err(fault)?;
        Ok(())
    }
    fn conflicts(&self, s: &wire::Scopes) -> Result<Vec<LocalRecord>> {
        self.data
            .conflicts(&selected(s))
            .map_err(fault)?
            .into_iter()
            .map(row)
            .collect()
    }
    fn resolve(
        &mut self,
        s: SyncScope,
        id: &str,
        reviewed: &Versions,
        choice: Option<String>,
    ) -> Result<()> {
        let g = self.reviewed.take().ok_or(Fault::State)?;
        self.data
            .commit(
                g,
                ReplicaChange::Resolve {
                    reviewed: record(s, id, reviewed)?,
                    choice: candidate(&choice)?,
                },
            )
            .map_err(fault)?;
        Ok(())
    }
}
