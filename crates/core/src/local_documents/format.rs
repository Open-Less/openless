//! Stable, bounded local migration and journal format. All secrets have redacted debug output.
use super::{
    DocumentError as Error, DocumentResult as Result, MAX_DEPTH, MAX_DOCUMENTS, MAX_JSON_BYTES,
};
use serde::{
    de::{self, DeserializeSeed, MapAccess, SeqAccess, Visitor},
    Deserialize, Deserializer, Serialize, Serializer,
};
use serde_json::{Map, Value};
use std::{collections::HashSet, fmt};
use zeroize::{Zeroize, Zeroizing};

#[derive(Clone, Copy, Eq, PartialEq, Hash, Ord, PartialOrd)]
pub struct Revision {
    value: u64,
    wire: [u8; 20],
    length: u8,
}
impl Revision {
    pub fn new(value: u64) -> Self {
        let text = value.to_string();
        let mut wire = [b'0'; 20];
        wire[..text.len()].copy_from_slice(text.as_bytes());
        Self {
            value,
            wire,
            length: text.len() as u8,
        }
    }
    pub fn parse(wire: &str) -> Result<Self> {
        if wire.is_empty()
            || wire.len() > 20
            || !wire.bytes().all(|c| c.is_ascii_digit())
            || (wire.len() > 1 && wire.starts_with('0'))
        {
            return Err(Error::InvalidDocument);
        }
        let value = wire.parse().map_err(|_| Error::InvalidDocument)?;
        Ok(Self::new(value))
    }
    pub fn get(&self) -> u64 {
        self.value
    }
    pub fn as_str(&self) -> &str {
        std::str::from_utf8(&self.wire[..usize::from(self.length)])
            .expect("revision constructor emits ASCII digits")
    }
    pub fn checked_next(&self) -> Result<Self> {
        self.value
            .checked_add(1)
            .map(Self::new)
            .ok_or(Error::InvalidDocument)
    }
}
impl fmt::Debug for Revision {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str(self.as_str())
    }
}
impl fmt::Display for Revision {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str(self.as_str())
    }
}
impl Serialize for Revision {
    fn serialize<S: Serializer>(&self, s: S) -> std::result::Result<S::Ok, S::Error> {
        s.serialize_str(self.as_str())
    }
}
impl<'de> Deserialize<'de> for Revision {
    fn deserialize<D: Deserializer<'de>>(d: D) -> std::result::Result<Self, D::Error> {
        Self::parse(&String::deserialize(d)?).map_err(|_| de::Error::custom("invalid revision"))
    }
}

fn validate_timestamp(value: &str) -> Result<()> {
    if value.len() <= 64
        && (value.ends_with('Z') || value.ends_with("+00:00"))
        && crate::timestamps::parse_timestamp(value).is_some()
    {
        Ok(())
    } else {
        Err(Error::InvalidDocument)
    }
}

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
            return Err(Error::Unsupported);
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
            return Err(Error::InvalidDocument);
        }
        let mut ids = HashSet::new();
        for d in &self.documents {
            validate_value_depth(&d.value, 3)?;
            if d.id.is_empty() || !ids.insert((d.kind, d.id.as_str())) {
                return Err(Error::InvalidDocument);
            }
        }
        for d in &self.tombstones {
            validate_timestamp(&d.deleted_at)?;
            if d.id.is_empty() || !ids.insert((d.kind, d.id.as_str())) {
                return Err(Error::InvalidDocument);
            }
        }
        Ok(())
    }
    pub fn from_json_bytes(bytes: &[u8]) -> Result<Self> {
        let documents: Self = parse_documents(bytes)?;
        documents.validate()?;
        Ok(documents)
    }
    pub fn to_secret_json(&self) -> Result<Zeroizing<Vec<u8>>> {
        self.validate()?;
        bounded_secret_json(self, MAX_JSON_BYTES)
    }
}
pub(crate) fn validate_value_depth(value: &Value, depth: usize) -> Result<()> {
    match value {
        Value::Array(items) => {
            if depth >= MAX_DEPTH {
                return Err(Error::InvalidDocument);
            }
            for item in items {
                validate_value_depth(item, depth + 1)?;
            }
        }
        Value::Object(items) => {
            if depth >= MAX_DEPTH {
                return Err(Error::InvalidDocument);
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
    serde_json::to_writer(&mut writer, value).map_err(|_| Error::InvalidDocument)?;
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
        if self.0 >= MAX_DEPTH {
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
        if self.0 >= MAX_DEPTH {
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

fn parse_documents(bytes: &[u8]) -> Result<DocumentSet> {
    let mut value = parse_strict_json(bytes, MAX_JSON_BYTES)?;
    serde_json::from_value(std::mem::take(&mut value.0)).map_err(|_| Error::InvalidDocument)
}

fn parse_strict_json(bytes: &[u8], limit: usize) -> Result<StrictValue> {
    if bytes.len() > limit {
        return Err(Error::PayloadTooLarge);
    }
    let mut d = serde_json::Deserializer::from_slice(bytes);
    let value = StrictValue(
        ValueSeed(0)
            .deserialize(&mut d)
            .map_err(|_| Error::InvalidDocument)?,
    );
    d.end().map_err(|_| Error::InvalidDocument)?;
    Ok(value)
}
pub fn validate_secret_json(bytes: &[u8], limit: usize) -> Result<()> {
    parse_strict_json(bytes, limit).map(|_| ())
}

#[cfg(test)]
mod tests {
    use super::*;

    fn document_json(value: &str) -> String {
        format!(
            r#"{{"schemaVersion":1,"exportedAt":"2026-09-23T00:00:00Z","sourceDevice":{{"id":"fixture","os":"test","arch":"test","appVersion":"0.1"}},"documents":[{{"id":"main","kind":"preferences","schemaVersion":1,"value":{value}}}],"tombstones":[]}}"#
        )
    }

    #[test]
    fn canonical_revision_preserves_uint64_without_float_conversion() {
        let v = Revision::parse("9007199254740993").unwrap();
        assert_eq!(v.get(), 9_007_199_254_740_993);
        assert_eq!(serde_json::to_string(&v).unwrap(), "\"9007199254740993\"");
        for invalid in ["", "01", "00", "+1", "-1", "1.0", "18446744073709551616"] {
            assert!(Revision::parse(invalid).is_err());
        }
        for invalid in ["1", "1.0", "null", "true"] {
            assert!(serde_json::from_str::<Revision>(invalid).is_err());
        }
        assert!(Revision::new(u64::MAX).checked_next().is_err());
    }

    #[test]
    fn private_json_rejects_duplicates_depth_and_bad_unicode() {
        assert!(
            DocumentSet::from_json_bytes(document_json(r#"{"a":1,"a":2}"#).as_bytes()).is_err()
        );
        let root_duplicate = document_json("{}").replacen(
            "\"schemaVersion\":1",
            "\"schemaVersion\":1,\"schemaVersion\":1",
            1,
        );
        assert!(DocumentSet::from_json_bytes(root_duplicate.as_bytes()).is_err());
        let deep = format!("{}0{}", "[".repeat(65), "]".repeat(65));
        assert!(DocumentSet::from_json_bytes(document_json(&deep).as_bytes()).is_err());
        assert!(
            DocumentSet::from_json_bytes(document_json(r#"{"bad":1e400}"#).as_bytes()).is_err()
        );
        assert!(DocumentSet::from_json_bytes(&[0xff, 0xfe]).is_err());
        assert!(
            DocumentSet::from_json_bytes(format!("{} null", document_json("{}")).as_bytes())
                .is_err()
        );
    }

    #[test]
    fn document_identity_and_schema_are_validated_without_dropping_extensions() {
        let input = document_json(r#"{"futureSetting":{"secret":"fixture"},"value":3}"#);
        let mut docs = DocumentSet::from_json_bytes(input.as_bytes()).unwrap();
        let bytes = docs.to_secret_json().unwrap();
        let restored = DocumentSet::from_json_bytes(&bytes).unwrap();
        assert_eq!(
            restored.documents[0].value["futureSetting"]["secret"],
            "fixture"
        );
        assert!(!format!("{docs:?}").contains("fixture"));
        docs.documents.push(docs.documents[0].clone());
        assert!(docs.validate().is_err());
        docs.documents.pop();
        docs.tombstones.push(Tombstone {
            id: "main".into(),
            kind: DocumentKind::Preferences,
            deleted_at: "2026-09-23T00:00:00Z".into(),
            base_revision: Revision::new(0),
        });
        assert!(docs.validate().is_err());
        assert!(matches!(
            DocumentSet::from_json_bytes(
                input
                    .replace("\"preferences\"", "\"future_kind\"")
                    .as_bytes()
            ),
            Err(Error::InvalidDocument)
        ));
        docs.tombstones.clear();
        docs.documents[0].schema_version = 2;
        assert!(matches!(docs.validate(), Err(Error::Unsupported)));
    }

    #[test]
    fn schema_and_errors_never_echo_attacker_content() {
        let marker = "PASSWORD_AND_TOKEN_MUST_NEVER_APPEAR";
        let input = document_json("{}").replace(
            "\"schemaVersion\":1",
            &format!("\"schemaVersion\":\"{marker}\""),
        );
        let err = DocumentSet::from_json_bytes(input.as_bytes()).unwrap_err();
        assert!(!format!("{err:?} {err}").contains(marker));
    }

    #[test]
    fn export_checks_depth_and_limit_before_allocating_json_output() {
        let mut docs = DocumentSet::from_json_bytes(document_json("null").as_bytes()).unwrap();
        docs.documents[0].value = Value::String("x".repeat(MAX_JSON_BYTES));
        assert!(matches!(docs.to_secret_json(), Err(Error::PayloadTooLarge)));
        let mut value = Value::Null;
        for _ in 0..65 {
            value = Value::Array(vec![value]);
        }
        docs.documents[0].value = value;
        assert!(docs.to_secret_json().is_err());
    }

    #[test]
    fn utc_timestamps_keep_fractional_seconds_and_reject_ambiguous_offsets() {
        for suffix in ["Z", "+00:00", ".120Z", ".123456789+00:00"] {
            validate_timestamp(&format!("2026-01-01T00:00:00{suffix}")).unwrap();
        }
        for suffix in ["", "-00:00", "+08:00", "Z trailing"] {
            assert!(validate_timestamp(&format!("2026-01-01T00:00:00{suffix}")).is_err());
        }
        assert!(validate_timestamp("2026-02-29T00:00:00Z").is_err());
    }
}
