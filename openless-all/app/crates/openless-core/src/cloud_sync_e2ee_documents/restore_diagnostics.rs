//! Bounded schema-only diagnostics. No document IDs, values, hashes, accounts,
//! tokens, snippets, history text or user-defined JSON keys enter logs.
use super::{DocumentKind, DocumentSet, LogicalDocument};
use serde_json::Value;

fn schema_key(key: &str) -> &'static str {
    if let Some(field) = super::registry::preference_field(key) {
        return field.key;
    }
    match key {
        "pack" => "pack",
        "snippets" => "snippets",
        "content" => "content",
        "name" => "name",
        "id" => "id",
        "kind" => "kind",
        "enabled" => "enabled",
        "order" => "order",
        "sortIndex" => "sortIndex",
        "createdAt" => "createdAt",
        "updatedAt" => "updatedAt",
        "locale" => "locale",
        "fontScale" => "fontScale",
        "configuration" => "configuration",
        "accounts" => "accounts",
        "channels" => "channels",
        "preferences" => "preferences",
        "providerCredentials" => "providerCredentials",
        "active" => "active",
        "hasAudioRecording" => "hasAudioRecording",
        "references" => "references",
        "icon" => "icon",
        "phrases" => "phrases",
        "count" => "count",
        "text" => "text",
        "prompt" => "prompt",
        "origin" => "origin",
        _ => "extension",
    }
}
fn changed_path(expected: &Value, actual: &Value, depth: usize) -> String {
    if depth == 0 {
        return "nested".into();
    }
    match (expected, actual) {
        (Value::Object(a), Value::Object(b)) => {
            for key in a.keys().chain(b.keys()) {
                if a.get(key) != b.get(key) {
                    let name = schema_key(key);
                    return match (a.get(key), b.get(key)) {
                        (Some(x), Some(y)) => format!("{name}.{}", changed_path(x, y, depth - 1)),
                        _ => format!("{name}.presence"),
                    };
                }
            }
            "object".into()
        }
        (Value::Array(a), Value::Array(b)) => {
            if a.len() != b.len() {
                return "array.length".into();
            }
            a.iter()
                .zip(b)
                .find(|(x, y)| x != y)
                .map(|(x, y)| format!("array.{}", changed_path(x, y, depth - 1)))
                .unwrap_or_else(|| "array".into())
        }
        _ => "value".into(),
    }
}
fn field(document: &LogicalDocument) -> &'static str {
    if document.kind == DocumentKind::Preferences {
        schema_key(&document.id)
    } else {
        "record"
    }
}
pub(super) fn report(expected: &DocumentSet, actual: &DocumentSet) {
    let mut remaining = 16;
    let expected_by_id: std::collections::BTreeMap<_, _> = expected
        .documents
        .iter()
        .map(|v| ((v.kind, v.id.as_str()), v))
        .collect();
    let actual_by_id: std::collections::BTreeMap<_, _> = actual
        .documents
        .iter()
        .map(|v| ((v.kind, v.id.as_str()), v))
        .collect();
    for doc in &expected.documents {
        let other = actual_by_id.get(&(doc.kind, doc.id.as_str())).copied();
        let path = match other {
            Some(other) if other == doc => continue,
            Some(other) => changed_path(&doc.value, &other.value, 4),
            None => "missing".into(),
        };
        log::warn!(target: "openless_sync_restore", "stage=verify domain={:?} field={} path={}", doc.kind, field(doc), path);
        remaining -= 1;
        if remaining == 0 {
            return;
        }
    }
    for doc in &actual.documents {
        if !expected_by_id.contains_key(&(doc.kind, doc.id.as_str())) {
            log::warn!(target: "openless_sync_restore", "stage=verify domain={:?} field={} path=extra", doc.kind, field(doc));
            remaining -= 1;
            if remaining == 0 {
                return;
            }
        }
    }
    if expected.tombstones != actual.tombstones {
        log::warn!(target: "openless_sync_restore", "stage=verify domain=tombstones path=mismatch");
    }
}
#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn paths_never_include_user_keys_values_or_array_contents() {
        let a = serde_json::json!({"pack":{"snippets":[{"secret-canary":"password-canary"}]}});
        let b = serde_json::json!({"pack":{"snippets":[{"other-secret":"private-text"}]}});
        assert_eq!(
            changed_path(&a, &b, 6),
            "pack.snippets.array.extension.presence"
        );
        assert_eq!(schema_key("capsuleDisplayModeV2"), "capsuleDisplayModeV2");
        assert_eq!(schema_key("user-token-canary"), "extension");
    }
}
