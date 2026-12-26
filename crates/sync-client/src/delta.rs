//! A delta is an ordered manifest of unchanged rows and replacement rows.
//! Positions refer to one authenticated parent only. Omitting a row removes it.
use std::collections::HashMap;

use serde::{Deserialize, Serialize};
use zeroize::Zeroizing;

use crate::{types::*, Error, Result};

#[derive(Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
enum Row<T> {
    Keep(u32),
    Put(T),
}

#[derive(Serialize, Deserialize)]
#[serde(deny_unknown_fields, rename_all = "camelCase")]
struct Delta {
    schema_version: u32,
    exported_at: String,
    source_device: SourceDevice,
    documents: Vec<Row<LogicalDocument>>,
    tombstones: Vec<Row<Tombstone>>,
}

fn changes<T: Clone + PartialEq>(
    previous: &[T],
    current: &[T],
    identity: impl Fn(&T) -> (DocumentKind, &str),
) -> Vec<Row<T>> {
    let index: HashMap<_, _> = previous
        .iter()
        .enumerate()
        .map(|(i, row)| (identity(row), i))
        .collect();
    current
        .iter()
        .map(|row| match index.get(&identity(row)) {
            Some(&i) if &previous[i] == row => Row::Keep(i as u32),
            _ => Row::Put(row.clone()),
        })
        .collect()
}

fn materialize<T>(previous: Vec<T>, rows: Vec<Row<T>>) -> Result<Vec<T>> {
    // Moving each parent at most once also bounds expansion of malformed manifests.
    let mut previous: Vec<Option<T>> = previous.into_iter().map(Some).collect();
    rows.into_iter()
        .map(|row| match row {
            Row::Put(value) => Ok(value),
            Row::Keep(index) => previous
                .get_mut(index as usize)
                .and_then(Option::take)
                .ok_or(Error::InvalidWire("invalid parent index")),
        })
        .collect()
}

pub(super) fn encode(parent: &DocumentSet, target: &DocumentSet) -> Result<Zeroizing<Vec<u8>>> {
    parent.validate()?;
    target.validate()?;
    let delta = Delta {
        schema_version: target.schema_version,
        exported_at: target.exported_at.clone(),
        source_device: target.source_device.clone(),
        documents: changes(&parent.documents, &target.documents, |row| {
            (row.kind, &row.id)
        }),
        tombstones: changes(&parent.tombstones, &target.tombstones, |row| {
            (row.kind, &row.id)
        }),
    };
    // A "put" adds a JSON level. Rows already at the full document limit
    // must be transmitted as a checkpoint instead of an unreadable delta.
    for row in &delta.documents {
        if let Row::Put(document) = row {
            validate_value_depth(&document.value, 4).map_err(|_| Error::PayloadTooLarge)?;
        }
    }
    bounded_secret_json(&delta, MAX_DELTA_CIPHERTEXT_BYTES - 20)
}

pub(super) fn apply(mut parent: DocumentSet, bytes: &[u8]) -> Result<DocumentSet> {
    let delta: Delta = parse_documents(bytes, Payload::Delta)?;
    if delta.schema_version != 1 {
        return Err(Error::UnsupportedDocumentVersion);
    }
    let target = DocumentSet {
        schema_version: delta.schema_version,
        exported_at: delta.exported_at,
        source_device: delta.source_device,
        documents: materialize(std::mem::take(&mut parent.documents), delta.documents)?,
        tombstones: materialize(std::mem::take(&mut parent.tombstones), delta.tombstones)?,
    };
    target.to_secret_json()?;
    Ok(target)
}

#[cfg(test)]
mod tests {
    use super::*;

    fn fixture() -> DocumentSet {
        let v: serde_json::Value =
            serde_json::from_slice(include_bytes!("../../sync-protocol/interop/v2.json")).unwrap();
        DocumentSet::from_json_bytes(v["plaintext"].as_str().unwrap().as_bytes()).unwrap()
    }

    #[test]
    fn delta_depth_limit_falls_back_to_a_valid_full_checkpoint() {
        let original = fixture();
        let mut next = original.clone();
        let mut value = serde_json::json!(0);
        for _ in 3..MAX_JSON_DEPTH {
            value = serde_json::Value::Array(vec![value]);
        }
        next.documents.push(LogicalDocument {
            kind: DocumentKind::Preferences,
            id: "nested".into(),
            schema_version: 1,
            value,
        });
        let full = next.to_secret_json().unwrap();
        assert_eq!(DocumentSet::from_json_bytes(&full).unwrap(), next);
        assert!(matches!(
            encode(&original, &next),
            Err(Error::PayloadTooLarge)
        ));
    }

    #[test]
    fn future_versions_and_kinds_are_distinct_from_damaged_deltas() {
        for payload in [
            r#"{"schemaVersion":2,"extra":true}"#,
            r#"{"schemaVersion":1,"documents":[{"put":{"kind":"future"}}]}"#,
            r#"{"schemaVersion":1,"tombstones":[{"put":{"kind":"future"}}]}"#,
            r#"{"schemaVersion":1,"documents":[{"put":{"schemaVersion":2}}]}"#,
        ] {
            assert!(matches!(
                apply(fixture(), payload.as_bytes()),
                Err(Error::UnsupportedDocumentVersion)
            ));
        }
        assert!(matches!(
            apply(fixture(), br#"{"schemaVersion":1,"unknown":2}"#),
            Err(Error::InvalidWire(_))
        ));
    }

    #[test]
    fn repeated_and_out_of_range_rows_do_not_expand() {
        assert!(materialize(vec![1], vec![Row::Keep(0), Row::Keep(0)]).is_err());
        assert!(materialize(vec![1], vec![Row::Keep(1)]).is_err());
    }
}
