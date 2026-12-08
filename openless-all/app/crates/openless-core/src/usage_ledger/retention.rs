//! Shared deterministic retention limits; SQL makes retention decisions inside
//! the same IMMEDIATE transaction that merges incoming records.
use super::UsageRecord;
use uuid::Uuid;

pub(super) const MAX_RECORDS: usize = 10_000;
#[cfg(test)]
pub(super) const MAX_BYTES: usize = 8 * 1024 * 1024;
pub(super) const EMPTY_DOCUMENT: &[u8] = br#"{"version":1,"records":[]}"#;

pub(super) fn retention_key(record: &UsageRecord) -> (i64, Uuid) {
    (record.occurred_at_ms, record.id)
}
