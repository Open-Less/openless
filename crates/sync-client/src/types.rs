//! Bounded application documents carried inside opaque V2 payloads.
use serde::{
    de::{self, DeserializeSeed, MapAccess, SeqAccess, Visitor},
    Deserialize, Deserializer, Serialize,
};
use serde_json::{Map, Value};
use std::{collections::HashSet, fmt};
use zeroize::{Zeroize, Zeroizing};

use crate::{Error, Result};
pub use openless_sync_protocol::types::*;

pub const MAX_DOCUMENTS: usize = 100_000;

#[derive(Clone, Copy, Debug, Hash, Serialize, Deserialize, Eq, PartialEq, Ord, PartialOrd)]
#[serde(rename_all = "snake_case")]
pub enum DocumentKind {
    Preferences,
    UiPreferences,
    Channels,
    ProviderCredentials,
    Dictionary,
    VocabularyPresets,
    Corrections,
    StylePacks,
    History,
    Activity,
    DeviceProfile,
}
#[derive(Clone, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
pub struct SourceDevice {
    pub id: String,
    pub os: String,
    pub arch: String,
    pub app_version: String,
}
impl Drop for SourceDevice {
    fn drop(&mut self) {
        self.id.zeroize();
        self.os.zeroize();
        self.arch.zeroize();
        self.app_version.zeroize();
    }
}
impl fmt::Debug for SourceDevice {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str("SourceDevice([REDACTED])")
    }
}
#[derive(Clone, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
pub struct LogicalDocument {
    pub id: String,
    pub kind: DocumentKind,
    pub schema_version: u32,
    pub value: Value,
}
impl Drop for LogicalDocument {
    fn drop(&mut self) {
        self.id.zeroize();
        erase_value(&mut self.value);
    }
}
impl fmt::Debug for LogicalDocument {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str("LogicalDocument([REDACTED])")
    }
}
#[derive(Clone, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
pub struct Tombstone {
    pub id: String,
    pub kind: DocumentKind,
    pub deleted_at: String,
    pub base_revision: Revision,
}
impl Drop for Tombstone {
    fn drop(&mut self) {
        self.id.zeroize();
        self.deleted_at.zeroize();
    }
}
impl fmt::Debug for Tombstone {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str("Tombstone([REDACTED])")
    }
}
#[derive(Clone, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
pub struct DocumentSet {
    pub schema_version: u32,
    pub exported_at: String,
    pub source_device: SourceDevice,
    pub documents: Vec<LogicalDocument>,
    pub tombstones: Vec<Tombstone>,
}
impl fmt::Debug for DocumentSet {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str("DocumentSet([REDACTED])")
    }
}
impl Drop for DocumentSet {
    fn drop(&mut self) {
        self.exported_at.zeroize();
    }
}
impl DocumentSet {
    pub fn validate(&self) -> Result<()> {
        if self.schema_version != 1 || self.documents.iter().any(|d| d.schema_version != 1) {
            return Err(Error::UnsupportedDocumentVersion);
        }
        if self.documents.len().saturating_add(self.tombstones.len()) > MAX_DOCUMENTS {
            return Err(Error::PayloadTooLarge);
        }
        validate_timestamp(&self.exported_at)?;
        if [
            &self.source_device.id,
            &self.source_device.os,
            &self.source_device.arch,
            &self.source_device.app_version,
        ]
        .iter()
        .any(|v| v.is_empty())
        {
            return Err(Error::InvalidWire("source device"));
        }
        let mut ids = HashSet::new();
        for d in &self.documents {
            validate_value_depth(&d.value, 3)?;
            if d.id.is_empty() || !ids.insert((d.kind, d.id.as_str())) {
                return Err(Error::InvalidWire("duplicate document identity"));
            }
        }
        for d in &self.tombstones {
            validate_timestamp(&d.deleted_at)?;
            if d.id.is_empty() || !ids.insert((d.kind, d.id.as_str())) {
                return Err(Error::InvalidWire("duplicate document identity"));
            }
        }
        Ok(())
    }
    pub fn from_json_bytes(bytes: &[u8]) -> Result<Self> {
        let documents: Self = parse_documents(bytes, Payload::Checkpoint)?;
        documents.validate()?;
        Ok(documents)
    }
    pub fn to_secret_json(&self) -> Result<Zeroizing<Vec<u8>>> {
        self.validate()?;
        bounded_secret_json(self, MAX_PLAINTEXT_JSON_BYTES)
    }
}
impl Validate for DocumentSet {
    fn validate(&self) -> Result<()> {
        self.validate()
    }
}
pub(crate) fn validate_value_depth(value: &Value, depth: usize) -> Result<()> {
    match value {
        Value::Array(items) => {
            if depth >= MAX_JSON_DEPTH {
                return Err(Error::InvalidWire("json depth"));
            }
            for item in items {
                validate_value_depth(item, depth + 1)?;
            }
        }
        Value::Object(items) => {
            if depth >= MAX_JSON_DEPTH {
                return Err(Error::InvalidWire("json depth"));
            }
            for item in items.values() {
                validate_value_depth(item, depth + 1)?;
            }
        }
        _ => {}
    }
    Ok(())
}

pub(crate) fn bounded_secret_json<T: Serialize>(
    value: &T,
    limit: usize,
) -> Result<Zeroizing<Vec<u8>>> {
    struct Counter {
        size: usize,
        limit: usize,
    }
    impl std::io::Write for Counter {
        fn write(&mut self, bytes: &[u8]) -> std::io::Result<usize> {
            self.size = self
                .size
                .checked_add(bytes.len())
                .filter(|v| *v <= self.limit)
                .ok_or_else(|| std::io::Error::other("JSON limit"))?;
            Ok(bytes.len())
        }
        fn flush(&mut self) -> std::io::Result<()> {
            Ok(())
        }
    }
    let mut counter = Counter { size: 0, limit };
    serde_json::to_writer(&mut counter, value).map_err(|_| Error::PayloadTooLarge)?;
    struct Writer {
        bytes: Zeroizing<Vec<u8>>,
        limit: usize,
    }
    impl std::io::Write for Writer {
        fn write(&mut self, bytes: &[u8]) -> std::io::Result<usize> {
            if self.bytes.len().saturating_add(bytes.len()) > self.limit {
                return Err(std::io::Error::other("JSON limit"));
            }
            self.bytes.extend_from_slice(bytes);
            Ok(bytes.len())
        }
        fn flush(&mut self) -> std::io::Result<()> {
            Ok(())
        }
    }
    let mut writer = Writer {
        bytes: Zeroizing::new(Vec::with_capacity(counter.size)),
        limit: counter.size,
    };
    serde_json::to_writer(&mut writer, value)
        .map_err(|_| Error::InvalidWire("document serialization"))?;
    Ok(writer.bytes)
}

/// Best-effort cleanup of decrypted strings, including unknown extension keys.
fn erase_value(value: &mut Value) {
    match value {
        Value::String(s) => s.zeroize(),
        Value::Array(a) => {
            for v in a {
                erase_value(v)
            }
        }
        Value::Object(m) => {
            for (mut k, mut v) in std::mem::take(m) {
                k.zeroize();
                erase_value(&mut v)
            }
        }
        _ => {}
    }
    *value = Value::Null;
}

struct StrictValue(Value);
impl Drop for StrictValue {
    fn drop(&mut self) {
        erase_value(&mut self.0);
    }
}
struct ValueSeed(usize);
impl<'de> DeserializeSeed<'de> for ValueSeed {
    type Value = Value;
    fn deserialize<D: Deserializer<'de>>(self, d: D) -> std::result::Result<Value, D::Error> {
        d.deserialize_any(self)
    }
}
impl<'de> Visitor<'de> for ValueSeed {
    type Value = Value;
    fn expecting(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str("bounded JSON")
    }
    fn visit_bool<E: de::Error>(self, v: bool) -> std::result::Result<Value, E> {
        Ok(Value::Bool(v))
    }
    fn visit_unit<E: de::Error>(self) -> std::result::Result<Value, E> {
        Ok(Value::Null)
    }
    fn visit_i64<E: de::Error>(self, v: i64) -> std::result::Result<Value, E> {
        Ok(v.into())
    }
    fn visit_u64<E: de::Error>(self, v: u64) -> std::result::Result<Value, E> {
        Ok(v.into())
    }
    fn visit_f64<E: de::Error>(self, v: f64) -> std::result::Result<Value, E> {
        serde_json::Number::from_f64(v)
            .map(Value::Number)
            .ok_or_else(|| E::custom("nonfinite JSON"))
    }
    fn visit_str<E: de::Error>(self, v: &str) -> std::result::Result<Value, E> {
        Ok(Value::String(v.to_owned()))
    }
    fn visit_string<E: de::Error>(self, v: String) -> std::result::Result<Value, E> {
        Ok(Value::String(v))
    }
    fn visit_seq<A: SeqAccess<'de>>(self, mut a: A) -> std::result::Result<Value, A::Error> {
        if self.0 >= MAX_JSON_DEPTH {
            return Err(de::Error::custom("JSON depth"));
        }
        let mut out = StrictValue(Value::Array(Vec::new()));
        while let Some(mut v) = a.next_element_seed(ValueSeed(self.0 + 1))? {
            if let Value::Array(items) = &mut out.0 {
                if self.0 == 1 && items.len() >= MAX_DOCUMENTS {
                    erase_value(&mut v);
                    return Err(de::Error::custom("document count"));
                }
                items.push(v);
            }
        }
        Ok(std::mem::take(&mut out.0))
    }
    fn visit_map<A: MapAccess<'de>>(self, mut a: A) -> std::result::Result<Value, A::Error> {
        if self.0 >= MAX_JSON_DEPTH {
            return Err(de::Error::custom("JSON depth"));
        }
        let mut out = StrictValue(Value::Object(Map::new()));
        while let Some(mut key) = a.next_key::<String>()? {
            if let Value::Object(items) = &mut out.0 {
                if items.contains_key(&key) {
                    key.zeroize();
                    return Err(de::Error::custom("duplicate JSON key"));
                }
            }
            let value = match a.next_value_seed(ValueSeed(self.0 + 1)) {
                Ok(v) => v,
                Err(e) => {
                    key.zeroize();
                    return Err(e);
                }
            };
            if let Value::Object(items) = &mut out.0 {
                items.insert(key, value);
            }
        }
        Ok(std::mem::take(&mut out.0))
    }
}
#[derive(Clone, Copy)]
pub(crate) enum Payload {
    Checkpoint,
    Delta,
}

pub(crate) fn parse_documents<T: serde::de::DeserializeOwned>(
    bytes: &[u8],
    payload: Payload,
) -> Result<T> {
    let limit = match payload {
        Payload::Checkpoint => MAX_PLAINTEXT_JSON_BYTES,
        Payload::Delta => MAX_DELTA_CIPHERTEXT_BYTES - 20,
    };
    let mut value = parse_strict_json(bytes, limit)?;
    let future_version = |row: &Value| {
        row.get("schemaVersion")
            .and_then(Value::as_u64)
            .is_some_and(|v| v != 1)
    };
    if future_version(&value.0) {
        return Err(Error::UnsupportedDocumentVersion);
    }
    let mut remaining = MAX_DOCUMENTS;
    for collection in ["documents", "tombstones"] {
        if let Some(items) = value.0.get(collection).and_then(Value::as_array) {
            remaining = remaining
                .checked_sub(items.len())
                .ok_or(Error::PayloadTooLarge)?;
            for item in items {
                let row = match payload {
                    Payload::Checkpoint => item,
                    Payload::Delta => match item.get("put") {
                        Some(row) => row,
                        None => continue,
                    },
                };
                let unknown_kind = row.get("kind").and_then(Value::as_str).is_some_and(|kind| {
                    serde_json::from_value::<DocumentKind>(Value::String(kind.into())).is_err()
                });
                if unknown_kind || future_version(row) {
                    return Err(Error::UnsupportedDocumentVersion);
                }
            }
        }
    }
    serde_json::from_value(std::mem::take(&mut value.0))
        .map_err(|_| Error::InvalidWire("document schema"))
}

fn parse_strict_json(bytes: &[u8], limit: usize) -> Result<StrictValue> {
    if bytes.len() > limit {
        return Err(Error::PayloadTooLarge);
    }
    let mut d = serde_json::Deserializer::from_slice(bytes);
    let value = StrictValue(
        ValueSeed(0)
            .deserialize(&mut d)
            .map_err(|_| Error::InvalidWire("json encoding"))?,
    );
    d.end()
        .map_err(|_| Error::InvalidWire("json trailing data"))?;
    Ok(value)
}
pub fn validate_secret_json(bytes: &[u8], limit: usize) -> Result<()> {
    parse_strict_json(bytes, limit).map(|_| ())
}

#[cfg(test)]
mod tests;
