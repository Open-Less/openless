use super::{
    error, DocumentKey, DocumentSet, Image, LocalEdits, Stamps, SyncResult, ValidatedSyncDocuments,
};
use crate::cloud_sync_e2ee::{ExternalChoice, ExternalConflict};
use crate::cloud_sync_e2ee_documents::{
    diff_sync_documents, record_missing_tombstones, ConflictChoice, ConflictReason, ConflictSide,
    DocumentKind, LogicalDocument,
};
use std::collections::BTreeMap;

type Entries<'a> = BTreeMap<DocumentKey, Option<&'a LogicalDocument>>;

pub(super) fn entries(set: &DocumentSet) -> Entries<'_> {
    set.documents
        .iter()
        .map(|d| {
            (
                DocumentKey {
                    kind: d.kind,
                    id: d.id.clone(),
                },
                Some(d),
            )
        })
        .chain(set.tombstones.iter().map(|d| {
            (
                DocumentKey {
                    kind: d.kind,
                    id: d.id.clone(),
                },
                None,
            )
        }))
        .collect()
}

pub(super) fn ignored_fields(kind: DocumentKind) -> &'static [&'static str] {
    match kind {
        DocumentKind::Dictionary => &["sortIndex", "hits"],
        DocumentKind::History | DocumentKind::Corrections => &["sortIndex"],
        _ => &[],
    }
}

pub(super) fn same(
    left: Option<&Option<&LogicalDocument>>,
    right: Option<&Option<&LogicalDocument>>,
) -> bool {
    let (Some(Some(a)), Some(Some(b))) = (left, right) else {
        return left == right;
    };
    let ignored = ignored_fields(a.kind);
    if ignored.is_empty() {
        return a == b;
    }
    let (Some(x), Some(y)) = (a.value.as_object(), b.value.as_object()) else {
        return a == b;
    };
    x.keys()
        .chain(y.keys())
        .all(|k| ignored.contains(&k.as_str()) || x.get(k) == y.get(k))
}

impl Stamps {
    pub(crate) fn for_upload(self, set: &DocumentSet, remote: &Image) -> Self {
        let original = entries(&remote.documents);
        Self(
            entries(set)
                .into_iter()
                .map(|(key, value)| {
                    let time = match self.0.binary_search_by(|(k, _)| k.cmp(&key)) {
                        Ok(i) => self.0[i].1,
                        Err(_) if same(Some(&value), original.get(&key)) => {
                            remote.stamps.time(&key)
                        }
                        Err(_) => 0,
                    };
                    (key, time)
                })
                .collect(),
        )
    }

    fn time(&self, key: &DocumentKey) -> i64 {
        self.0
            .binary_search_by(|(k, _)| k.cmp(key))
            .map_or(0, |i| self.0[i].1)
    }
}

pub(crate) enum Decision {
    All(ExternalChoice),
    Items(BTreeMap<String, ExternalChoice>),
}

type Merged = (ValidatedSyncDocuments, Stamps, bool);
pub(crate) enum Plan {
    Review(Vec<ExternalConflict>),
    Ready(Box<Merged>),
}

pub(crate) fn plan(
    baseline: Option<&Image>,
    local: &ValidatedSyncDocuments,
    edits: &LocalEdits,
    remote: &Image,
    now_ms: i64,
    review: Option<&Decision>,
) -> SyncResult<Plan> {
    if let Some(base) = baseline {
        if base.vault_id != remote.vault_id
            || base.key_id != remote.key_id
            || base.kdf != remote.kdf
            || base.revision > remote.revision
            || (base.revision == remote.revision
                && (base.operation_id != remote.operation_id
                    || base.documents != remote.documents
                    || base.stamps.0 != remote.stamps.0))
        {
            return Err(error("revision_conflict"));
        }
    }
    let ancestor = baseline.map(Image::checked).transpose()?;
    let right = remote.checked()?;
    let retained = ancestor
        .as_ref()
        .map(|base| {
            record_missing_tombstones(
                local.documents().clone(),
                base,
                &local.documents().exported_at,
            )
        })
        .transpose()
        .map_err(|_| error("conflict"))?;
    let local = retained.as_ref().unwrap_or(local);
    let preview =
        diff_sync_documents(ancestor.as_ref(), local, &right).map_err(|_| error("conflict"))?;
    let left = entries(local.documents());
    let edit_time =
        |key: &DocumentKey| left.get(key).map_or(0, |doc| edits.time(key, *doc, now_ms));
    let mut choices = Vec::new();
    let mut conflicts = Vec::new();
    let mut selected_count = 0;
    for conflict in preview.conflicts() {
        let key = DocumentKey {
            kind: conflict.kind,
            id: conflict.document_id.clone(),
        };
        let local_ms = edit_time(&key);
        let remote_ms = remote.stamps.time(&key);
        let previous = baseline.map_or(0, |base| base.stamps.time(&key));
        let sensitive = conflict.is_credential_unit
            || matches!(
                key.kind,
                DocumentKind::Channels | DocumentKind::ProviderCredentials
            );
        let comparable = baseline.is_some()
            && conflict.reason == ConflictReason::BothModified
            && !sensitive
            && local_ms > previous
            && remote_ms > previous
            && remote_ms <= now_ms
            && local_ms / 1000 != remote_ms / 1000;
        let chosen = match review {
            Some(Decision::Items(items)) => items.get(&conflict.conflict_id).copied(),
            Some(Decision::All(side)) if !comparable => Some(*side),
            _ => None,
        };
        let side = if let Some(chosen) = chosen {
            selected_count += 1;
            match chosen {
                ExternalChoice::Local => ConflictSide::Local,
                ExternalChoice::Remote => ConflictSide::Remote,
            }
        } else if comparable {
            if local_ms > remote_ms {
                ConflictSide::Local
            } else {
                ConflictSide::Remote
            }
        } else {
            let valid_time = |t: i64| (t > 0 && t <= now_ms).then_some(t);
            conflicts.push(ExternalConflict {
                id: conflict.conflict_id.clone(),
                kind: serde_json::to_value(key.kind)
                    .ok()
                    .and_then(|v| v.as_str().map(str::to_owned))
                    .ok_or_else(|| error("invalid_response"))?,
                reason: match conflict.reason {
                    ConflictReason::BothModified => "both_modified",
                    ConflictReason::DeleteModify => "delete_modify",
                    ConflictReason::NoCommonBaseline => "no_common_baseline",
                }
                .into(),
                sensitive,
                local_ms: valid_time(local_ms),
                remote_ms: valid_time(remote_ms),
            });
            continue;
        };
        choices.push(ConflictChoice {
            conflict_id: conflict.conflict_id.clone(),
            side,
        });
    }
    if matches!(review, Some(Decision::Items(items)) if items.len() != selected_count)
        || (review.is_some() && !conflicts.is_empty())
    {
        return Err(error("stale_review"));
    }
    if review.is_none() && (!conflicts.is_empty() || baseline.is_none()) {
        return Ok(Plan::Review(conflicts));
    }
    let merged = preview.resolve(&choices).map_err(|_| error("conflict"))?;
    let old = baseline.map(|b| entries(&b.documents)).unwrap_or_default();
    let right = entries(&remote.documents);
    let mut stamps = Vec::new();
    for (key, result) in entries(merged.documents()) {
        let prior = baseline.map_or(0, |b| b.stamps.time(&key));
        let local_ms = edit_time(&key);
        let local_stamp = if same(left.get(&key), old.get(&key)) {
            prior
        } else if local_ms > prior {
            local_ms
        } else {
            0
        };
        let remote_stamp = remote.stamps.time(&key);
        let time = match (
            same(Some(&result), left.get(&key)),
            same(Some(&result), right.get(&key)),
        ) {
            (true, true) => local_stamp.max(remote_stamp),
            (true, false) => local_stamp,
            (false, true) => remote_stamp,
            (false, false) => 0,
        };
        stamps.push((key, time));
    }
    Ok(Plan::Ready(Box::new((
        merged,
        Stamps(stamps),
        !choices.is_empty(),
    ))))
}

#[cfg(test)]
pub(super) fn merge(
    baseline: Option<&Image>,
    local: &ValidatedSyncDocuments,
    edits: &LocalEdits,
    remote: &Image,
    now_ms: i64,
    review: Option<ConflictSide>,
) -> SyncResult<Merged> {
    let choice = review.map(|side| {
        Decision::All(match side {
            ConflictSide::Local => ExternalChoice::Local,
            ConflictSide::Remote => ExternalChoice::Remote,
        })
    });
    match plan(baseline, local, edits, remote, now_ms, choice.as_ref())? {
        Plan::Ready(outcome) => Ok(*outcome),
        Plan::Review(_) => Err(error("conflict")),
    }
}
