use super::{
    reconcile::{entries, ignored_fields, same},
    DocumentKey, Image, Revision, ValidatedSyncDocuments,
};
use crate::cloud_sync_e2ee_documents::{identifier, LogicalDocument, MAX_DOCUMENTS};
use serde::{Deserialize, Serialize};
use sha2::{Digest, Sha256};
use zeroize::{Zeroize, Zeroizing};

#[derive(Clone, Default, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub(crate) struct LocalEdits {
    generation: Option<Revision>,
    latest_ms: i64,
    #[serde(deserialize_with = "read_pending")]
    pending: Vec<Edit>,
}

#[derive(Clone, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
struct Edit {
    key: DocumentKey,
    fingerprint: Option<[u8; 32]>,
    modified_ms: i64,
}

fn read_pending<'de, D: serde::Deserializer<'de>>(input: D) -> Result<Vec<Edit>, D::Error> {
    struct Pending;
    impl<'de> serde::de::Visitor<'de> for Pending {
        type Value = Vec<Edit>;

        fn expecting(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
            f.write_str("ordered local edits")
        }

        fn visit_seq<A: serde::de::SeqAccess<'de>>(
            self,
            mut seq: A,
        ) -> Result<Self::Value, A::Error> {
            let mut edits: Vec<Edit> = Vec::new();
            while let Some(edit) = seq.next_element::<Edit>()? {
                // The union can include every local entry and every removed baseline entry.
                if edits.len() >= 2 * MAX_DOCUMENTS
                    || identifier(&edit.key.id).is_err()
                    || edit.modified_ms < 0
                    || edits.last().is_some_and(|prev| prev.key >= edit.key)
                {
                    return Err(serde::de::Error::custom("invalid local edit"));
                }
                edits.push(edit);
            }
            Ok(edits)
        }
    }
    input.deserialize_seq(Pending)
}

impl Drop for Edit {
    fn drop(&mut self) {
        self.key.id.zeroize();
        self.fingerprint.zeroize();
        self.modified_ms.zeroize();
    }
}

fn fingerprint(doc: Option<&LogicalDocument>) -> Option<[u8; 32]> {
    let mut doc = doc?.clone();
    if let Some(object) = doc.value.as_object_mut() {
        for name in ignored_fields(doc.kind) {
            object.remove(*name);
        }
    }
    doc.value.sort_all_objects();
    let bytes = Zeroizing::new(serde_json::to_vec(&doc).ok()?);
    Some(Sha256::digest(bytes.as_slice()).into())
}

impl LocalEdits {
    fn find(&self, key: &DocumentKey) -> Option<&Edit> {
        self.pending
            .binary_search_by(|edit| edit.key.cmp(key))
            .ok()
            .map(|i| &self.pending[i])
    }

    /// After a gap the last commit could have touched a different record.
    /// A later timestamp is evidence only for a single contiguous generation.
    pub(crate) fn contiguous(&self, acknowledged: Option<Revision>, next: Revision) -> bool {
        self.generation
            .max(acknowledged)
            .and_then(|last| last.checked_next().ok())
            == Some(next)
    }

    pub fn observe(
        &mut self,
        baseline: Option<&Image>,
        local: &ValidatedSyncDocuments,
        generation: Revision,
        modified_ms: Option<i64>,
    ) {
        if self.generation.is_some_and(|last| generation < last) {
            return;
        }
        let time = modified_ms
            .filter(|&ms| ms > self.latest_ms && self.generation != Some(generation))
            .unwrap_or(0);
        let old = baseline.map(|b| entries(&b.documents)).unwrap_or_default();
        let mut current = entries(local.documents());
        // Match the implicit deletions that merge materializes as tombstones.
        for key in old.keys() {
            current.entry(key.clone()).or_insert(None);
        }
        // Rebuild from two bounded snapshots. Reverts and acknowledged edits disappear.
        self.pending = current
            .into_iter()
            .filter_map(|(key, doc)| {
                if same(Some(&doc), old.get(&key)) {
                    return None;
                }
                let digest = fingerprint(doc);
                if doc.is_some() && digest.is_none() {
                    return None;
                }
                let modified_ms = self
                    .find(&key)
                    .filter(|edit| edit.fingerprint == digest)
                    .map_or(time, |edit| edit.modified_ms);
                Some(Edit {
                    key,
                    fingerprint: digest,
                    modified_ms,
                })
            })
            .collect();
        self.latest_ms = self.latest_ms.max(time);
        self.generation = Some(generation);
    }

    pub(super) fn time(
        &self,
        key: &DocumentKey,
        doc: Option<&LogicalDocument>,
        now_ms: i64,
    ) -> i64 {
        self.find(key)
            .filter(|edit| {
                edit.modified_ms > 0
                    && edit.modified_ms <= now_ms
                    && edit.fingerprint.is_some() == doc.is_some()
                    && edit.fingerprint == fingerprint(doc)
            })
            .map_or(0, |edit| edit.modified_ms)
    }
}
