use super::{
    error, DocumentKey, DocumentSet, Image, LocalEdits, Stamps, SyncResult, ValidatedSyncDocuments,
};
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

pub(crate) fn merge(
    baseline: Option<&Image>,
    local: &ValidatedSyncDocuments,
    edits: &LocalEdits,
    remote: &Image,
    now_ms: i64,
    review: Option<ConflictSide>,
) -> SyncResult<(ValidatedSyncDocuments, Stamps, bool)> {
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
    for conflict in preview.conflicts() {
        let side = if let Some(side) = review {
            side
        } else {
            let base = baseline.ok_or_else(|| error("conflict"))?;
            let key = DocumentKey {
                kind: conflict.kind,
                id: conflict.document_id.clone(),
            };
            let local_ms = edit_time(&key);
            let previous = base.stamps.time(&key);
            let remote_ms = remote.stamps.time(&key);
            if conflict.reason != ConflictReason::BothModified
                || conflict.is_credential_unit
                || matches!(
                    key.kind,
                    DocumentKind::Channels | DocumentKind::ProviderCredentials
                )
                || local_ms <= previous
                || remote_ms <= previous
                || remote_ms > now_ms
                || local_ms / 1000 == remote_ms / 1000
            {
                return Err(error("conflict"));
            }
            if local_ms > remote_ms {
                ConflictSide::Local
            } else {
                ConflictSide::Remote
            }
        };
        choices.push(ConflictChoice {
            conflict_id: conflict.conflict_id.clone(),
            side,
        });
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
    Ok((merged, Stamps(stamps), !choices.is_empty()))
}
