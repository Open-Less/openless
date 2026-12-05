//! Original bytes plus a typed baseline: unchanged exports are byte-exact;
//! edited exports apply only typed changes, retaining unrecognised fields.
use rusqlite::{Connection, OptionalExtension};
use serde_json::Value;
use crate::{BackendError, persistence::persistence_error};

pub(super) fn record(conn: &Connection, name: &str, bytes: &[u8], projection: &Value) -> Result<(), BackendError> {
    let payload = std::str::from_utf8(bytes).map_err(|_| persistence_error("decode source document"))?;
    conn.execute("INSERT OR REPLACE INTO source_document(name,payload,projection) VALUES(?1,?2,?3)",
        rusqlite::params![name, payload, projection.to_string()])
        .map_err(|_| persistence_error("retain source document"))?;
    Ok(())
}

pub(super) fn bytes(conn: &Connection, name: &str, current: &Value) -> Result<Option<Vec<u8>>, BackendError> {
    let source: Option<(String, String)> = conn.query_row(
        "SELECT payload,projection FROM source_document WHERE name=?1", [name],
        |row| Ok((row.get(0)?, row.get(1)?))).optional()
        .map_err(|_| persistence_error("read source document"))?;
    let Some((payload, baseline)) = source else { return Ok(None) };
    let baseline: Value = serde_json::from_str(&baseline).map_err(|_| persistence_error("decode source baseline"))?;
    if &baseline == current { return Ok(Some(payload.into_bytes())); }
    let raw: Value = serde_json::from_str(&payload).map_err(|_| persistence_error("decode source document"))?;
    serde_json::to_vec(&merge(&raw, &baseline, current)).map(Some)
        .map_err(|_| persistence_error("encode source document"))
}

/// Validate the fields this build understands without rejecting future fields.
/// The unfiltered source is retained separately, never reconstructed from this.
pub(super) fn validate_known(raw: &Value, canonical: &Value, aliases: &[&str]) -> Result<(), BackendError> {
    fn known(raw: &Value, canonical: &Value, aliases: &[&str]) -> Value {
        match (raw, canonical) {
            (Value::Object(raw), Value::Object(canonical)) => Value::Object(raw.iter().filter_map(|(key, value)| {
                let target = match key.as_str() { "notes" if aliases.contains(&"notes") => "note", "hitCount" if aliases.contains(&"hitCount") => "hits", _ => key };
                canonical.get(target).map(|shape| (key.clone(), known(value, shape, aliases)))
            }).collect()),
            (Value::Array(raw), Value::Array(canonical)) if raw.len() == canonical.len() => Value::Array(raw.iter().zip(canonical).map(|(raw, shape)| known(raw, shape, aliases)).collect()),
            _ => raw.clone(),
        }
    }
    crate::persistence::ensure_lossless_value(&known(raw, canonical, aliases), canonical, aliases)
}

fn merge(raw: &Value, before: &Value, after: &Value) -> Value {
    if before == after { return raw.clone(); }
    match (raw, before, after) {
        (Value::Object(raw), Value::Object(before), Value::Object(after)) => {
            let mut result = raw.clone();
            for (key, value) in after {
                let alias = match key.as_str() { "note" => "notes", "hits" => "hitCount", _ => key };
                let source_key = if raw.contains_key(key) || !raw.contains_key(alias) { key.as_str() } else { alias };
                if before.get(key) != Some(value) {
                    result.insert(source_key.to_string(), match (raw.get(source_key), before.get(key)) {
                        (Some(raw), Some(old)) => merge(raw, old, value),
                        _ => value.clone(),
                    });
                }
            }
            for key in before.keys().filter(|key| !after.contains_key(*key)) { result.remove(key); }
            Value::Object(result)
        }
        (Value::Array(raw), Value::Array(before), Value::Array(after)) => Value::Array(after.iter().enumerate().map(|(index, value)| {
            let old_index = value.get("id").and_then(|id| before.iter().position(|old| old.get("id") == Some(id)))
                .or_else(|| if value.get("id").is_none() && before.len() == after.len() { Some(index) } else { None });
            let raw_row = value.get("id").and_then(|id| raw.iter().find(|row| row.get("id") == Some(id)))
                .or_else(|| old_index.and_then(|index| raw.get(index)));
            match old_index.and_then(|index| Some((raw_row?, before.get(index)?))) {
                Some((raw, old)) => merge(raw, old, value), _ => value.clone(),
            }
        }).collect()),
        _ => after.clone(),
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;
    #[test]
    fn typed_edits_preserve_aliases_omissions_and_unknown_nested_fields() {
        let raw = json!([{"id":"a", "hitCount":2, "future":{"n":[1,2]}}]);
        let before = json!([{"id":"a", "hits":2, "enabled":true}]);
        let after = json!([{"id":"a", "hits":3, "enabled":true}]);
        assert_eq!(merge(&raw, &before, &after), json!([{"id":"a", "hitCount":3, "future":{"n":[1,2]}}]));
    }
}
