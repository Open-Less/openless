//! Original bytes plus a typed baseline: unchanged exports are byte-exact.
//! Edited exports patch only typed changes. Unknown values stay raw JSON, so
//! numbers, escape sequences and future nested structures are never normalised.
use crate::{persistence::persistence_error, BackendError};
use rusqlite::{Connection, OptionalExtension};
use serde_json::{value::RawValue, Value};
use std::collections::BTreeMap;

pub(super) fn record(
    conn: &Connection,
    name: &str,
    bytes: &[u8],
    projection: &Value,
) -> Result<(), BackendError> {
    let payload =
        std::str::from_utf8(bytes).map_err(|_| persistence_error("decode source document"))?;
    conn.execute(
        "INSERT OR REPLACE INTO source_document(name,payload,projection) VALUES(?1,?2,?3)",
        rusqlite::params![name, payload, projection.to_string()],
    )
    .map_err(|_| persistence_error("retain source document"))?;
    Ok(())
}

pub(super) fn bytes(
    conn: &Connection,
    name: &str,
    current: &Value,
) -> Result<Option<Vec<u8>>, BackendError> {
    let source: Option<(String, String)> = conn
        .query_row(
            "SELECT payload,projection FROM source_document WHERE name=?1",
            [name],
            |row| Ok((row.get(0)?, row.get(1)?)),
        )
        .optional()
        .map_err(|_| persistence_error("read source document"))?;
    let Some((payload, baseline)) = source else {
        return Ok(None);
    };
    let baseline: Value =
        serde_json::from_str(&baseline).map_err(|_| persistence_error("decode source baseline"))?;
    if &baseline == current {
        return Ok(Some(payload.into_bytes()));
    }
    let payload = if payload.is_empty() {
        baseline.to_string()
    } else {
        payload
    };
    let raw: &RawValue =
        serde_json::from_str(&payload).map_err(|_| persistence_error("decode source document"))?;
    patch(raw, &baseline, current).map(|text| Some(text.into_bytes()))
}

/// Validate known fields without rejecting future fields. The unfiltered source
/// is retained independently, never reconstructed from the typed projection.
pub(super) fn validate_known(
    raw: &Value,
    canonical: &Value,
    aliases: &[&str],
) -> Result<(), BackendError> {
    fn known(raw: &Value, canonical: &Value, aliases: &[&str]) -> Value {
        match (raw, canonical) {
            (Value::Object(raw), Value::Object(canonical)) => Value::Object(
                raw.iter()
                    .filter_map(|(key, value)| {
                        let target = match key.as_str() {
                            "notes" if aliases.contains(&"notes") => "note",
                            "hitCount" if aliases.contains(&"hitCount") => "hits",
                            _ => key,
                        };
                        canonical
                            .get(target)
                            .map(|shape| (key.clone(), known(value, shape, aliases)))
                    })
                    .collect(),
            ),
            (Value::Array(raw), Value::Array(canonical)) if raw.len() == canonical.len() => {
                Value::Array(
                    raw.iter()
                        .zip(canonical)
                        .map(|(raw, shape)| known(raw, shape, aliases))
                        .collect(),
                )
            }
            _ => raw.clone(),
        }
    }
    crate::persistence::ensure_lossless_value(&known(raw, canonical, aliases), canonical, aliases)
}

pub(super) fn validate_raw(
    raw: &RawValue,
    canonical: &Value,
    aliases: &[&str],
) -> Result<(), BackendError> {
    fn project(raw: &RawValue, canonical: &Value, aliases: &[&str]) -> Result<Value, BackendError> {
        if let Value::Object(shape) = canonical {
            if raw.get().trim_start().starts_with('{') {
                let fields: BTreeMap<String, Box<RawValue>> = serde_json::from_str(raw.get())
                    .map_err(|_| persistence_error("decode raw row"))?;
                let mut known = serde_json::Map::new();
                for (key, value) in fields {
                    let target = match key.as_str() {
                        "notes" if aliases.contains(&"notes") => "note",
                        "hitCount" if aliases.contains(&"hitCount") => "hits",
                        _ => key.as_str(),
                    };
                    if let Some(shape) = shape.get(target) {
                        known.insert(key, project(&value, shape, aliases)?);
                    }
                }
                return Ok(Value::Object(known));
            }
        }
        if let Value::Array(shape) = canonical {
            if raw.get().trim_start().starts_with('[') {
                let values: Vec<Box<RawValue>> = serde_json::from_str(raw.get())
                    .map_err(|_| persistence_error("decode raw array"))?;
                if values.len() == shape.len() {
                    return values
                        .iter()
                        .zip(shape)
                        .map(|(raw, shape)| project(raw, shape, aliases))
                        .collect::<Result<Vec<_>, _>>()
                        .map(Value::Array);
                }
            }
        }
        serde_json::from_str(raw.get()).map_err(|_| persistence_error("decode known source field"))
    }
    crate::persistence::ensure_lossless_value(
        &project(raw, canonical, aliases)?,
        canonical,
        aliases,
    )
}

fn encode<T: serde::Serialize>(value: &T) -> Result<String, BackendError> {
    serde_json::to_string(value).map_err(|_| persistence_error("encode source document"))
}

pub(super) fn patch_text(previous: &str, next: &str) -> Result<String, BackendError> {
    // A deliberately salvaged malformed preference has no valid JSON source
    // tree to patch; its original bytes are retained by the owner's backup.
    let raw: &RawValue = match serde_json::from_str(previous) {
        Ok(raw) => raw,
        Err(_) => return Ok(next.to_string()),
    };
    let before: Value =
        serde_json::from_str(previous).map_err(|_| persistence_error("decode previous source"))?;
    let after: Value =
        serde_json::from_str(next).map_err(|_| persistence_error("decode next source"))?;
    patch(raw, &before, &after)
}

fn patch(raw: &RawValue, before: &Value, after: &Value) -> Result<String, BackendError> {
    if before == after {
        return Ok(raw.get().to_string());
    }
    match (before, after) {
        (Value::Object(before), Value::Object(after))
            if raw.get().trim_start().starts_with('{') =>
        {
            let mut result: BTreeMap<String, Box<RawValue>> = serde_json::from_str(raw.get())
                .map_err(|_| persistence_error("decode source object"))?;
            for (key, value) in after {
                let alias = match key.as_str() {
                    "note" => "notes",
                    "hits" => "hitCount",
                    _ => key,
                };
                let source_key = if result.contains_key(key) || !result.contains_key(alias) {
                    key.as_str()
                } else {
                    alias
                };
                if before.get(key) != Some(value) {
                    let text = match (result.get(source_key), before.get(key)) {
                        (Some(raw), Some(old)) => patch(raw, old, value)?,
                        _ => encode(value)?,
                    };
                    result.insert(
                        source_key.to_string(),
                        RawValue::from_string(text)
                            .map_err(|_| persistence_error("encode source field"))?,
                    );
                }
            }
            for key in before.keys().filter(|key| !after.contains_key(*key)) {
                result.remove(key);
            }
            encode(&result)
        }
        (Value::Array(before), Value::Array(after)) if raw.get().trim_start().starts_with('[') => {
            let raw: Vec<Box<RawValue>> = serde_json::from_str(raw.get())
                .map_err(|_| persistence_error("decode source array"))?;
            let mut result = Vec::with_capacity(after.len());
            for (index, value) in after.iter().enumerate() {
                let identity = ["id", "sequence", "sessionId"]
                    .into_iter()
                    .find_map(|key| value.get(key).map(|id| (key, id)));
                let old_index = match identity {
                    Some((key, id)) => before.iter().position(|old| old.get(key) == Some(id)),
                    None => before
                        .iter()
                        .position(|old| old == value)
                        .or_else(|| (before.len() == after.len()).then_some(index)),
                };
                let raw_row = match identity {
                    Some((key, id)) => raw.iter().find(|row| {
                        serde_json::from_str::<BTreeMap<String, Box<RawValue>>>(row.get())
                            .ok()
                            .and_then(|fields| {
                                fields.get(key).and_then(|value| {
                                    serde_json::from_str::<Value>(value.get()).ok()
                                })
                            })
                            .as_ref()
                            == Some(id)
                    }),
                    None => old_index.and_then(|index| raw.get(index)),
                };
                let text = match (raw_row, old_index.and_then(|index| before.get(index))) {
                    (Some(raw), Some(old)) => patch(raw, old, value)?,
                    _ => encode(value)?,
                };
                result.push(
                    RawValue::from_string(text)
                        .map_err(|_| persistence_error("encode source row"))?,
                );
            }
            encode(&result)
        }
        _ => encode(after),
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;
    #[test]
    fn unknown_numbers_and_escape_sequences_are_not_normalised() {
        let raw = r#"{"known":1,"future":123456789012345678901234567890.1234567890123456789,"nested":{"escaped":"\u0061","large":1e400}}"#;
        let raw: &RawValue = serde_json::from_str(raw).unwrap();
        let merged = patch(raw, &json!({"known":1}), &json!({"known":2})).unwrap();
        assert!(merged.contains("123456789012345678901234567890.1234567890123456789"));
        assert!(merged.contains(r#""escaped":"\u0061""#));
        assert!(merged.contains("1e400"));
    }
    #[test]
    fn typed_edits_preserve_aliases_omissions_and_unknown_nested_fields() {
        let raw: &RawValue =
            serde_json::from_str(r#"[{"id":"a","hitCount":2,"future":{"n":[1,2]}}]"#).unwrap();
        let before = json!([{"id":"a", "hits":2, "enabled":true}]);
        let after = json!([{"id":"a", "hits":3, "enabled":true}]);
        assert_eq!(
            serde_json::from_str::<Value>(&patch(raw, &before, &after).unwrap()).unwrap(),
            json!([{"id":"a", "hitCount":3, "future":{"n":[1,2]}}])
        );
    }
}
