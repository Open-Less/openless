//! Typed row access for every SQLite table.
//!
//! The `payload` column of a row always holds the canonical JSON of that record,
//! so reading goes through exactly the same strictness as the former JSON files
//! (`serde` decoding plus [`crate::persistence::ensure_lossless_value`]).
//! Derived columns exist for ordering, retention and lookup only; they are
//! recomputed from the payload on every write.

use std::collections::BTreeMap;

use rusqlite::{Connection, Transaction};
use serde::de::DeserializeOwned;
use serde::Serialize;
use serde_json::Value;

use crate::activity::{DayBucket, DayStats};
use crate::errors::{BackendError, BackendErrorCode};
use crate::persistence::{ensure_lossless_value, persistence_error};
use crate::types::{CorrectionRule, DictationSession, DictionaryEntry, HistorySource};
use crate::usage_ledger::UsageRecord;

use super::now_ms;

/// A parsed legacy document, ready to be inserted in one transaction.
pub(crate) enum Prepared {
    Document(String),
    History(Vec<DictationSession>),
    Dictionary(Vec<DictionaryEntry>),
    Corrections(Vec<CorrectionRule>),
    StylePacks(Vec<crate::style_packs::StylePack>),
    Activity(BTreeMap<String, DayBucket>),
    ActivityApps(BTreeMap<String, BTreeMap<String, u32>>),
    Usage(Vec<UsageRecord>),
}

impl Prepared {
    /// Number of records the import produced, for the migration ledger.
    pub(crate) fn rows(&self) -> i64 {
        match self {
            Self::Document(_) => 1,
            Self::History(rows) => rows.len() as i64,
            Self::Dictionary(rows) => rows.len() as i64,
            Self::Corrections(rows) => rows.len() as i64,
            Self::StylePacks(rows) => rows.len() as i64,
            Self::Activity(days) => days.len() as i64,
            Self::ActivityApps(days) => days.len() as i64,
            Self::Usage(rows) => rows.len() as i64,
        }
    }

    /// Canonical value the database must reproduce after the import.
    pub(crate) fn expected(&self) -> Value {
        match self {
            Self::Document(text) => Value::String(text.clone()),
            Self::History(rows) => json(rows),
            Self::Dictionary(rows) => json(rows),
            Self::Corrections(rows) => json(rows),
            Self::StylePacks(rows) => json(rows),
            Self::Activity(days) => json(days),
            Self::ActivityApps(days) => json(days),
            Self::Usage(rows) => serde_json::json!({ "version": 1, "records": json(rows) }),
        }
    }
}

fn json<T: Serialize>(value: &T) -> Value {
    serde_json::to_value(value).unwrap_or(Value::Null)
}

fn encode<T: Serialize>(value: &T) -> Result<String, BackendError> {
    serde_json::to_string(value).map_err(|_| persistence_error("encode store row"))
}

fn decode<T: DeserializeOwned + Serialize>(
    payload: &str,
    aliases: &[&str],
) -> Result<T, BackendError> {
    let raw: Value =
        serde_json::from_str(payload).map_err(|_| persistence_error("decode store row"))?;
    let row: T =
        serde_json::from_value(raw.clone()).map_err(|_| persistence_error("decode store row"))?;
    let canonical =
        serde_json::to_value(&row).map_err(|_| persistence_error("encode store row"))?;
    ensure_lossless_value(&raw, &canonical, aliases)?;
    Ok(row)
}

fn text(value: &Value, key: &str) -> Option<String> {
    value.get(key).and_then(Value::as_str).map(str::to_string)
}

fn integer(value: &Value, key: &str) -> Option<i64> {
    value.get(key).and_then(Value::as_i64)
}

fn flag(value: &Value, key: &str) -> Option<bool> {
    value.get(key).and_then(Value::as_bool)
}

fn rfc3339_millis(value: &Value, key: &str) -> i64 {
    value
        .get(key)
        .and_then(Value::as_str)
        .and_then(|stamp| chrono::DateTime::parse_from_rfc3339(stamp).ok())
        .map(|time| time.timestamp_millis())
        .unwrap_or_default()
}

/// Monotonic insertion key: smaller sorts first (newest first for history).
fn next_front_seq(conn: &Connection, table: &str) -> Result<i64, BackendError> {
    let sql = format!("SELECT COALESCE(MIN(seq), 0) - 1 FROM {table}");
    conn.query_row(&sql, [], |row| row.get(0))
        .map_err(|_| persistence_error("read store row order"))
}

fn next_back_seq(conn: &Connection, table: &str) -> Result<i64, BackendError> {
    let sql = format!("SELECT COALESCE(MAX(seq), 0) + 1 FROM {table}");
    conn.query_row(&sql, [], |row| row.get(0))
        .map_err(|_| persistence_error("read store row order"))
}

// ---------------------------------------------------------------------------
// history
// ---------------------------------------------------------------------------

pub(crate) mod history {
    use super::*;

    /// Lightweight projection used by the retention policy.
    #[derive(Clone, Debug)]
    pub(crate) struct Meta {
        pub(crate) id: String,
        pub(crate) created_at: String,
        pub(crate) source: HistorySource,
        pub(crate) error_code: Option<String>,
    }

    impl Meta {
        pub(crate) fn from_session(session: &DictationSession) -> Self {
            Self {
                id: session.id.clone(),
                created_at: session.created_at.clone(),
                source: session.source,
                error_code: session.error_code.clone(),
            }
        }
    }

    pub(crate) fn contains(conn: &Connection, id: &str) -> Result<bool, BackendError> {
        conn.query_row(
            "SELECT EXISTS(SELECT 1 FROM history_session WHERE id=?1)",
            [id],
            |row| row.get(0),
        )
        .map_err(|_| persistence_error("lookup history entry"))
    }

    pub(crate) fn by_id(
        conn: &Connection,
        id: &str,
    ) -> Result<Option<DictationSession>, BackendError> {
        use rusqlite::OptionalExtension;
        let payload: Option<String> = conn
            .query_row(
                "SELECT payload FROM history_session WHERE id=?1",
                [id],
                |row| row.get(0),
            )
            .optional()
            .map_err(|_| persistence_error("read history entry"))?;
        payload.map(|value| decode(&value, &[])).transpose()
    }

    pub(crate) fn ordinary_over_cap(conn: &Connection, cap: usize) -> Result<bool, BackendError> {
        conn.query_row(
            "SELECT EXISTS(SELECT 1 FROM history_session
             WHERE source NOT IN ('quick_note','qa')
               AND COALESCE(error_code,'') NOT IN ('recording','selectionProcessing')
             LIMIT 1 OFFSET ?1)",
            [cap as i64],
            |row| row.get(0),
        )
        .map_err(|_| persistence_error("check history retention"))
    }

    pub(crate) fn page(
        conn: &Connection,
        cursor: Option<&str>,
        limit: usize,
    ) -> Result<crate::history::HistoryPage, BackendError> {
        // Keep the count and cursor slice on one snapshot across processes.
        let tx = conn
            .unchecked_transaction()
            .map_err(|_| persistence_error("open history snapshot"))?;
        let total: i64 = tx
            .query_row("SELECT COUNT(*) FROM history_session", [], |row| row.get(0))
            .map_err(|_| persistence_error("count history entries"))?;
        let sql = if cursor.is_some() {
            "SELECT payload FROM history_session WHERE seq > (SELECT seq FROM history_session WHERE id=?2) ORDER BY seq LIMIT ?1"
        } else {
            "SELECT payload FROM history_session ORDER BY seq LIMIT ?1"
        };
        let mut stmt = tx
            .prepare(sql)
            .map_err(|_| persistence_error("prepare history page"))?;
        let count = i64::try_from(limit.saturating_add(1)).unwrap_or(i64::MAX);
        let mut rows = match cursor {
            Some(id) => stmt.query(rusqlite::params![count, id]),
            None => stmt.query([count]),
        }
        .map_err(|_| persistence_error("query history page"))?;
        let mut items = Vec::new();
        while let Some(row) = rows
            .next()
            .map_err(|_| persistence_error("read history page"))?
        {
            let payload: String = row
                .get(0)
                .map_err(|_| persistence_error("read history payload"))?;
            items.push(decode(&payload, &[])?);
        }
        Ok(crate::history::HistoryPage::new(
            items,
            total as usize,
            limit,
        ))
    }

    pub(crate) fn load_all(conn: &Connection) -> Result<Vec<DictationSession>, BackendError> {
        let mut stmt = conn
            .prepare("SELECT payload FROM history_session ORDER BY seq ASC")
            .map_err(|_| persistence_error("read history store"))?;
        let payloads = stmt
            .query_map([], |row| row.get::<_, String>(0))
            .map_err(|_| persistence_error("read history store"))?
            .collect::<Result<Vec<_>, _>>()
            .map_err(|_| persistence_error("read history store"))?;
        payloads
            .iter()
            .map(|payload| decode(payload, &[]))
            .collect()
    }

    /// Fast bounded query for recent polish context turns without decoding all
    /// 200 historical sessions through full lossless JSON validation.
    pub(crate) fn load_recent_since(
        conn: &Connection,
        cutoff_ms: i64,
        limit: usize,
    ) -> Result<Vec<DictationSession>, BackendError> {
        let mut stmt = conn
            .prepare(
                "SELECT payload FROM history_session \
                 WHERE created_at_ms >= ?1 \
                 ORDER BY seq ASC \
                 LIMIT ?2",
            )
            .map_err(|_| persistence_error("read history store"))?;
        let payloads = stmt
            .query_map(rusqlite::params![cutoff_ms, limit as i64], |row| {
                row.get::<_, String>(0)
            })
            .map_err(|_| persistence_error("read history store"))?
            .collect::<Result<Vec<_>, _>>()
            .map_err(|_| persistence_error("read history store"))?;
        payloads
            .iter()
            .map(|payload| {
                serde_json::from_str::<DictationSession>(payload)
                    .map_err(|_| persistence_error("decode history row"))
            })
            .collect()
    }

    pub(crate) fn load_meta(conn: &Connection) -> Result<Vec<Meta>, BackendError> {
        let mut stmt = conn
            .prepare("SELECT id, created_at, source, error_code FROM history_session ORDER BY seq")
            .map_err(|_| persistence_error("read history store"))?;
        let rows = stmt
            .query_map([], |row| {
                Ok((
                    row.get::<_, String>(0)?,
                    row.get::<_, String>(1)?,
                    row.get::<_, String>(2)?,
                    row.get::<_, Option<String>>(3)?,
                ))
            })
            .map_err(|_| persistence_error("read history store"))?
            .collect::<Result<Vec<_>, _>>()
            .map_err(|_| persistence_error("read history store"))?;
        Ok(rows
            .into_iter()
            .map(|(id, created_at, source, error_code)| Meta {
                id,
                created_at,
                source: serde_json::from_value(Value::String(source))
                    .unwrap_or(HistorySource::Voice),
                error_code,
            })
            .collect())
    }

    fn insert_with_seq(
        conn: &Connection,
        seq: i64,
        session: &DictationSession,
    ) -> Result<(), BackendError> {
        let value =
            serde_json::to_value(session).map_err(|_| persistence_error("encode history entry"))?;
        conn.execute(
            "INSERT OR REPLACE INTO history_session
                 (id, seq, created_at, created_at_ms, source, error_code,
                  has_audio_recording, duration_ms, payload)
             VALUES(?1, ?2, ?3, ?4, ?5, ?6, ?7, ?8, ?9)",
            rusqlite::params![
                session.id,
                seq,
                text(&value, "createdAt").unwrap_or_default(),
                rfc3339_millis(&value, "createdAt"),
                text(&value, "source").unwrap_or_else(|| "voice".into()),
                text(&value, "errorCode"),
                flag(&value, "hasAudioRecording").map(i64::from),
                integer(&value, "durationMs"),
                encode(session)?,
            ],
        )
        .map_err(|_| persistence_error("write history entry"))?;
        Ok(())
    }

    pub(crate) fn insert_front(
        conn: &Connection,
        session: &DictationSession,
    ) -> Result<(), BackendError> {
        let seq = next_front_seq(conn, "history_session")?;
        insert_with_seq(conn, seq, session)
    }

    /// Rewrites one existing row, keeping its position.
    pub(crate) fn update(
        conn: &Connection,
        session: &DictationSession,
    ) -> Result<(), BackendError> {
        let value =
            serde_json::to_value(session).map_err(|_| persistence_error("encode history entry"))?;
        conn.execute(
            "UPDATE history_session SET
                 created_at = ?2, created_at_ms = ?3, source = ?4, error_code = ?5,
                 has_audio_recording = ?6, duration_ms = ?7, payload = ?8
             WHERE id = ?1",
            rusqlite::params![
                session.id,
                text(&value, "createdAt").unwrap_or_default(),
                rfc3339_millis(&value, "createdAt"),
                text(&value, "source").unwrap_or_else(|| "voice".into()),
                text(&value, "errorCode"),
                flag(&value, "hasAudioRecording").map(i64::from),
                integer(&value, "durationMs"),
                encode(session)?,
            ],
        )
        .map_err(|_| persistence_error("write history entry"))?;
        Ok(())
    }

    pub(crate) fn delete(conn: &Connection, id: &str) -> Result<usize, BackendError> {
        conn.execute("DELETE FROM history_session WHERE id = ?1", [id])
            .map_err(|_| persistence_error("delete history entry"))
    }

    pub(crate) fn delete_many(conn: &Connection, ids: &[String]) -> Result<(), BackendError> {
        for id in ids {
            delete(conn, id)?;
        }
        Ok(())
    }

    /// Keeps only rows whose source is `keep`, used by "clear history".
    pub(crate) fn delete_except_source(
        conn: &Connection,
        keep: &str,
    ) -> Result<Vec<String>, BackendError> {
        let mut stmt = conn
            .prepare("SELECT id FROM history_session WHERE source <> ?1")
            .map_err(|_| persistence_error("read history store"))?;
        let removed = stmt
            .query_map([keep], |row| row.get::<_, String>(0))
            .map_err(|_| persistence_error("read history store"))?
            .collect::<Result<Vec<String>, _>>()
            .map_err(|_| persistence_error("read history store"))?;
        drop(stmt);
        conn.execute("DELETE FROM history_session WHERE source <> ?1", [keep])
            .map_err(|_| persistence_error("clear history store"))?;
        Ok(removed)
    }

    /// Retention/upsert delta: leave untouched payloads and sequence keys alone.
    pub(crate) fn apply_retained(
        conn: &Connection,
        sessions: &[DictationSession],
    ) -> Result<(), BackendError> {
        let existing = load_all(conn)?;
        let removed = existing
            .iter()
            .filter(|row| !sessions.iter().any(|next| next.id == row.id))
            .map(|row| row.id.clone())
            .collect::<Vec<_>>();
        delete_many(conn, &removed)?;
        for session in sessions.iter().rev() {
            match existing.iter().find(|row| row.id == session.id) {
                Some(previous) if encode(previous)? != encode(session)? => update(conn, session)?,
                None => insert_front(conn, session)?,
                _ => {}
            }
        }
        Ok(())
    }

    pub(crate) fn replace_all(
        conn: &Connection,
        sessions: &[DictationSession],
    ) -> Result<(), BackendError> {
        conn.execute("DELETE FROM history_session", [])
            .map_err(|_| persistence_error("replace history store"))?;
        for (seq, session) in sessions.iter().enumerate() {
            insert_with_seq(conn, seq as i64, session)?;
        }
        Ok(())
    }
}

// ---------------------------------------------------------------------------
// dictionary
// ---------------------------------------------------------------------------

pub(crate) mod dictionary {
    use super::*;

    pub(crate) const ALIASES: &[&str] = &["notes", "hitCount"];

    pub(crate) fn load_all(conn: &Connection) -> Result<Vec<DictionaryEntry>, BackendError> {
        let mut stmt = conn
            .prepare("SELECT payload FROM dictionary_entry ORDER BY seq ASC")
            .map_err(|_| persistence_error("read dictionary store"))?;
        let payloads = stmt
            .query_map([], |row| row.get::<_, String>(0))
            .map_err(|_| persistence_error("read dictionary store"))?
            .collect::<Result<Vec<_>, _>>()
            .map_err(|_| persistence_error("read dictionary store"))?;
        payloads
            .iter()
            .map(|payload| decode(payload, ALIASES))
            .collect()
    }

    /// Fast direct-column projection for dictation hotword capture (zero JSON decode/re-encode).
    pub(crate) fn load_enabled_phrases(conn: &Connection) -> Result<Vec<String>, BackendError> {
        let mut stmt = conn
            .prepare("SELECT phrase FROM dictionary_entry WHERE enabled != 0 ORDER BY seq ASC")
            .map_err(|_| persistence_error("read dictionary store"))?;
        let phrases = stmt
            .query_map([], |row| row.get::<_, String>(0))
            .map_err(|_| persistence_error("read dictionary store"))?
            .collect::<Result<Vec<_>, _>>()
            .map_err(|_| persistence_error("read dictionary store"))?;
        Ok(phrases)
    }

    fn insert_with_seq(
        conn: &Connection,
        seq: i64,
        entry: &DictionaryEntry,
    ) -> Result<(), BackendError> {
        conn.execute(
            "INSERT OR REPLACE INTO dictionary_entry
                 (id, seq, phrase, phrase_key, enabled, hits, note, created_at, payload)
             VALUES(?1, ?2, ?3, ?4, ?5, ?6, ?7, ?8, ?9)",
            rusqlite::params![
                entry.id,
                seq,
                entry.phrase,
                entry.phrase.trim().to_lowercase(),
                i64::from(entry.enabled),
                entry.hits as i64,
                entry.note,
                entry.created_at,
                encode(entry)?,
            ],
        )
        .map_err(|_| persistence_error("write dictionary entry"))?;
        Ok(())
    }

    pub(crate) fn insert_front(
        conn: &Connection,
        entries: &[DictionaryEntry],
    ) -> Result<(), BackendError> {
        if entries.is_empty() {
            return Ok(());
        }
        // The block occupies the slots immediately before the current minimum so
        // the input order is preserved when read back in ascending order.
        let count = entries.len() as i64;
        let first = next_front_seq(conn, "dictionary_entry")? - count + 1;
        for (offset, entry) in entries.iter().enumerate() {
            insert_with_seq(conn, first + offset as i64, entry)?;
        }
        Ok(())
    }

    pub(crate) fn push_back(
        conn: &Connection,
        entry: &DictionaryEntry,
    ) -> Result<(), BackendError> {
        let seq = next_back_seq(conn, "dictionary_entry")?;
        insert_with_seq(conn, seq, entry)
    }

    pub(crate) fn update(conn: &Connection, entry: &DictionaryEntry) -> Result<(), BackendError> {
        conn.execute(
            "UPDATE dictionary_entry SET
                 phrase = ?2, phrase_key = ?3, enabled = ?4, hits = ?5,
                 note = ?6, created_at = ?7, payload = ?8
             WHERE id = ?1",
            rusqlite::params![
                entry.id,
                entry.phrase,
                entry.phrase.trim().to_lowercase(),
                i64::from(entry.enabled),
                entry.hits as i64,
                entry.note,
                entry.created_at,
                encode(entry)?,
            ],
        )
        .map_err(|_| persistence_error("write dictionary entry"))?;
        Ok(())
    }

    pub(crate) fn delete(conn: &Connection, id: &str) -> Result<usize, BackendError> {
        conn.execute("DELETE FROM dictionary_entry WHERE id = ?1", [id])
            .map_err(|_| persistence_error("delete dictionary entry"))
    }

    pub(crate) fn replace_all(
        conn: &Connection,
        entries: &[DictionaryEntry],
    ) -> Result<(), BackendError> {
        conn.execute("DELETE FROM dictionary_entry", [])
            .map_err(|_| persistence_error("replace dictionary store"))?;
        for (seq, entry) in entries.iter().enumerate() {
            insert_with_seq(conn, seq as i64, entry)?;
        }
        Ok(())
    }
}

// ---------------------------------------------------------------------------
// correction rules
// ---------------------------------------------------------------------------

pub(crate) mod corrections {
    use super::*;

    pub(crate) fn load_all(conn: &Connection) -> Result<Vec<CorrectionRule>, BackendError> {
        let mut stmt = conn
            .prepare("SELECT payload FROM correction_rule ORDER BY seq ASC")
            .map_err(|_| persistence_error("read correction store"))?;
        let payloads = stmt
            .query_map([], |row| row.get::<_, String>(0))
            .map_err(|_| persistence_error("read correction store"))?
            .collect::<Result<Vec<_>, _>>()
            .map_err(|_| persistence_error("read correction store"))?;
        payloads
            .iter()
            .map(|payload| decode(payload, &[]))
            .collect()
    }

    fn insert_with_seq(
        conn: &Connection,
        seq: i64,
        rule: &CorrectionRule,
    ) -> Result<(), BackendError> {
        let value =
            serde_json::to_value(rule).map_err(|_| persistence_error("encode correction rule"))?;
        conn.execute(
            "INSERT OR REPLACE INTO correction_rule
                 (id, seq, pattern, replacement, enabled, source, created_at, payload)
             VALUES(?1, ?2, ?3, ?4, ?5, ?6, ?7, ?8)",
            rusqlite::params![
                rule.id,
                seq,
                rule.pattern,
                rule.replacement,
                i64::from(rule.enabled),
                text(&value, "source").unwrap_or_else(|| "manual".into()),
                rule.created_at,
                encode(rule)?,
            ],
        )
        .map_err(|_| persistence_error("write correction rule"))?;
        Ok(())
    }

    pub(crate) fn insert_front(
        conn: &Connection,
        rule: &CorrectionRule,
    ) -> Result<(), BackendError> {
        let seq = next_front_seq(conn, "correction_rule")?;
        insert_with_seq(conn, seq, rule)
    }

    pub(crate) fn update(conn: &Connection, rule: &CorrectionRule) -> Result<(), BackendError> {
        let value =
            serde_json::to_value(rule).map_err(|_| persistence_error("encode correction rule"))?;
        conn.execute(
            "UPDATE correction_rule SET
                 pattern = ?2, replacement = ?3, enabled = ?4, source = ?5,
                 created_at = ?6, payload = ?7
             WHERE id = ?1",
            rusqlite::params![
                rule.id,
                rule.pattern,
                rule.replacement,
                i64::from(rule.enabled),
                text(&value, "source").unwrap_or_else(|| "manual".into()),
                rule.created_at,
                encode(rule)?,
            ],
        )
        .map_err(|_| persistence_error("write correction rule"))?;
        Ok(())
    }

    pub(crate) fn delete(conn: &Connection, id: &str) -> Result<usize, BackendError> {
        conn.execute("DELETE FROM correction_rule WHERE id = ?1", [id])
            .map_err(|_| persistence_error("delete correction rule"))
    }

    pub(crate) fn replace_all(
        conn: &Connection,
        rules: &[CorrectionRule],
    ) -> Result<(), BackendError> {
        conn.execute("DELETE FROM correction_rule", [])
            .map_err(|_| persistence_error("replace correction store"))?;
        for (seq, rule) in rules.iter().enumerate() {
            insert_with_seq(conn, seq as i64, rule)?;
        }
        Ok(())
    }
}

// ---------------------------------------------------------------------------
// style packs
// ---------------------------------------------------------------------------

pub(crate) mod style_packs {
    use super::*;
    use crate::style_packs::StylePack;

    pub(crate) fn load_all(conn: &Connection) -> Result<Vec<StylePack>, BackendError> {
        let mut stmt = conn
            .prepare("SELECT payload FROM style_pack ORDER BY seq ASC")
            .map_err(|_| persistence_error("read style packs"))?;
        let payloads = stmt
            .query_map([], |row| row.get::<_, String>(0))
            .map_err(|_| persistence_error("read style packs"))?
            .collect::<Result<Vec<_>, _>>()
            .map_err(|_| persistence_error("read style packs"))?;
        payloads
            .iter()
            .map(|payload| decode(payload, &[]))
            .collect()
    }

    fn insert_with_seq(conn: &Connection, seq: i64, pack: &StylePack) -> Result<(), BackendError> {
        let value =
            serde_json::to_value(pack).map_err(|_| persistence_error("encode style pack"))?;
        conn.execute(
            "INSERT OR REPLACE INTO style_pack
                 (id, seq, name, kind, base_mode, enabled, active, icon_path, updated_at, payload)
             VALUES(?1, ?2, ?3, ?4, ?5, ?6, ?7, ?8, ?9, ?10)",
            rusqlite::params![
                pack.id,
                seq,
                pack.name,
                text(&value, "kind").unwrap_or_default(),
                text(&value, "baseMode").unwrap_or_default(),
                i64::from(pack.enabled),
                i64::from(pack.active),
                pack.icon_path,
                pack.updated_at,
                encode(pack)?,
            ],
        )
        .map_err(|_| persistence_error("write style pack"))?;
        Ok(())
    }

    pub(crate) fn replace_all(conn: &Connection, packs: &[StylePack]) -> Result<(), BackendError> {
        conn.execute("DELETE FROM style_pack", [])
            .map_err(|_| persistence_error("replace style packs"))?;
        for (seq, pack) in packs.iter().enumerate() {
            insert_with_seq(conn, seq as i64, pack)?;
        }
        Ok(())
    }
}

// ---------------------------------------------------------------------------
// service usage
// ---------------------------------------------------------------------------

pub(crate) mod usage {
    use super::*;

    pub(crate) const MAX_RECORDS: usize = 10_000;
    pub(crate) const MAX_BYTES: usize = 8 * 1024 * 1024;

    #[derive(serde::Deserialize)]
    #[serde(rename_all = "camelCase")]
    struct UsageDocument {
        version: u32,
        records: Vec<Value>,
    }

    fn parse_source_record(value: &Value) -> Result<UsageRecord, BackendError> {
        let mut known = value.clone();
        if let Some(object) = known.as_object_mut() {
            object.retain(|key, _| {
                matches!(
                    key.as_str(),
                    "id" | "occurredAtMs"
                        | "kind"
                        | "purpose"
                        | "outcome"
                        | "provider"
                        | "service"
                        | "protocol"
                        | "inputAccounting"
                        | "channel"
                        | "model"
                        | "audioMs"
                        | "inputTokens"
                        | "outputTokens"
                        | "cachedInputTokens"
                        | "cacheWriteInputTokens"
                        | "reasoningTokens"
                        | "synthesizedCharacters"
                )
            });
        }
        serde_json::from_value(known).map_err(|_| persistence_error("decode service usage"))
    }

    /// Parses the legacy `service-usage.json` document with the same strictness
    /// the file backend applied.
    pub(crate) fn parse_legacy(bytes: &[u8]) -> Result<Vec<UsageRecord>, BackendError> {
        if bytes.len() > MAX_BYTES {
            return Err(persistence_error("service usage too large"));
        }
        let document: UsageDocument =
            serde_json::from_slice(bytes).map_err(|_| persistence_error("decode service usage"))?;
        if document.version != 1 || document.records.len() > MAX_RECORDS {
            return Err(persistence_error("invalid service usage"));
        }
        let mut records = document
            .records
            .iter()
            .map(parse_source_record)
            .collect::<Result<Vec<_>, _>>()?;
        let mut ids = std::collections::HashSet::new();
        if records
            .iter()
            .any(|record| !record.valid() || !ids.insert(record.id))
        {
            return Err(persistence_error("invalid service usage record"));
        }
        validate_lossless(bytes)?;
        records.sort_unstable_by_key(|record| (record.occurred_at_ms, record.id));
        Ok(records)
    }

    fn validate_lossless(bytes: &[u8]) -> Result<(), BackendError> {
        let raw: Value =
            serde_json::from_slice(bytes).map_err(|_| persistence_error("decode service usage"))?;
        let records = raw
            .get("records")
            .and_then(Value::as_array)
            .ok_or_else(|| persistence_error("decode service usage"))?;
        for record in records {
            let parsed = parse_source_record(record)?;
            let canonical = serde_json::to_value(&parsed)
                .map_err(|_| persistence_error("encode service usage"))?;
            super::super::source::validate_known(record, &canonical, &[])?;
        }
        Ok(())
    }

    pub(crate) fn load_all(conn: &Connection) -> Result<Vec<UsageRecord>, BackendError> {
        let mut stmt = conn
            .prepare("SELECT payload FROM usage_record ORDER BY occurred_at_ms ASC, id ASC")
            .map_err(|_| persistence_error("read service usage"))?;
        let payloads = stmt
            .query_map([], |row| row.get::<_, String>(0))
            .map_err(|_| persistence_error("read service usage"))?
            .collect::<Result<Vec<_>, _>>()
            .map_err(|_| persistence_error("read service usage"))?;
        payloads
            .iter()
            .map(|payload| decode(payload, &[]))
            .collect()
    }

    fn insert(conn: &Connection, record: &UsageRecord) -> Result<(), BackendError> {
        let value =
            serde_json::to_value(record).map_err(|_| persistence_error("encode service usage"))?;
        conn.execute(
            "INSERT OR IGNORE INTO usage_record
                 (id, occurred_at_ms, kind, purpose, outcome, provider, service, protocol,
                  channel, model, audio_ms, input_tokens, output_tokens, cached_input_tokens,
                  cache_write_input_tokens, reasoning_tokens, synthesized_characters, payload)
             VALUES(?1, ?2, ?3, ?4, ?5, ?6, ?7, ?8, ?9, ?10, ?11, ?12, ?13, ?14, ?15, ?16, ?17, ?18)",
            rusqlite::params![
                record.id.to_string(),
                record.occurred_at_ms,
                text(&value, "kind").unwrap_or_default(),
                text(&value, "purpose").unwrap_or_default(),
                text(&value, "outcome").unwrap_or_default(),
                record.provider,
                record.service,
                record.protocol,
                record.channel,
                record.model,
                record.audio_ms.map(|value| value as i64),
                record.input_tokens.map(|value| value as i64),
                record.output_tokens.map(|value| value as i64),
                record.cached_input_tokens.map(|value| value as i64),
                record.cache_write_input_tokens.map(|value| value as i64),
                record.reasoning_tokens.map(|value| value as i64),
                record.synthesized_characters.map(|value| value as i64),
                encode(record)?,
            ],
        )
        .map_err(|_| persistence_error("write service usage"))?;
        Ok(())
    }

    /// Merge and retain inside the caller's IMMEDIATE transaction. SQL computes
    /// the exact UTF-8 JSON budget without serializing the retained set.
    pub(crate) fn merge_retained(
        conn: &Connection,
        records: &[UsageRecord],
    ) -> Result<bool, BackendError> {
        use rusqlite::OptionalExtension;
        let mut added = Vec::new();
        for record in records {
            if !record.valid() {
                return Err(persistence_error("invalid service usage record"));
            }
            let previous: Option<String> = conn
                .query_row(
                    "SELECT payload FROM usage_record WHERE id=?1",
                    [record.id.to_string()],
                    |row| row.get(0),
                )
                .optional()
                .map_err(|_| persistence_error("read service usage record"))?;
            if let Some(previous) = previous {
                if decode::<UsageRecord>(&previous, &[])? != *record {
                    return Err(persistence_error("conflicting service usage record"));
                }
            } else {
                insert(conn, record)?;
                added.push(record.id.to_string());
            }
        }
        if added.is_empty() {
            return Ok(false);
        }
        conn.execute(
            "DELETE FROM usage_record WHERE id IN (
                SELECT id FROM (
                    SELECT id,
                        ROW_NUMBER() OVER (ORDER BY occurred_at_ms DESC, id DESC) AS n,
                        SUM(length(CAST(payload AS BLOB))) OVER (ORDER BY occurred_at_ms DESC, id DESC ROWS UNBOUNDED PRECEDING) AS bytes
                    FROM usage_record
                ) WHERE n > ?1 OR bytes + n - 1 + ?2 > ?3
            )", rusqlite::params![MAX_RECORDS as i64, br#"{"version":1,"records":[]}"#.len() as i64, MAX_BYTES as i64])
            .map_err(|_| persistence_error("retain service usage"))?;
        for id in added {
            let retained: bool = conn
                .query_row(
                    "SELECT EXISTS(SELECT 1 FROM usage_record WHERE id=?1)",
                    [id],
                    |row| row.get(0),
                )
                .map_err(|_| persistence_error("read retained service usage"))?;
            if retained {
                return Ok(true);
            }
        }
        Ok(false)
    }

    pub(crate) fn replace_all(
        conn: &Connection,
        records: &[UsageRecord],
    ) -> Result<(), BackendError> {
        conn.execute("DELETE FROM usage_record", [])
            .map_err(|_| persistence_error("replace service usage"))?;
        for record in records {
            insert(conn, record)?;
        }
        Ok(())
    }

    pub(crate) fn clear(conn: &Connection) -> Result<(), BackendError> {
        conn.execute("DELETE FROM usage_record", [])
            .map_err(|_| persistence_error("clear service usage"))?;
        Ok(())
    }
}

// ---------------------------------------------------------------------------
// activity
// ---------------------------------------------------------------------------

pub(crate) mod activity {
    use super::*;

    pub(crate) const RETENTION_DAYS: usize = 731;

    #[cfg(test)]
    thread_local! {
        pub(crate) static AFTER_TOTALS: std::cell::RefCell<Option<Box<dyn FnOnce()>>> = const { std::cell::RefCell::new(None) };
    }

    pub(crate) fn load_days(
        conn: &Connection,
    ) -> Result<BTreeMap<String, DayBucket>, BackendError> {
        if conn.is_autocommit() {
            let tx = conn
                .unchecked_transaction()
                .map_err(|_| persistence_error("begin activity read snapshot"))?;
            let result = load_days(&tx)?;
            tx.commit()
                .map_err(|_| persistence_error("finish activity read snapshot"))?;
            return Ok(result);
        }
        let mut days: BTreeMap<String, DayBucket> = BTreeMap::new();
        {
            let mut stmt = conn
                .prepare("SELECT date, count, chars, duration_ms FROM activity_day ORDER BY date")
                .map_err(|_| persistence_error("read activity aggregates"))?;
            let rows = stmt
                .query_map([], |row| {
                    Ok((
                        row.get::<_, String>(0)?,
                        DayStats {
                            count: row.get::<_, i64>(1)? as u32,
                            chars: row.get::<_, i64>(2)? as u64,
                            duration_ms: row.get::<_, i64>(3)? as u64,
                        },
                    ))
                })
                .map_err(|_| persistence_error("read activity aggregates"))?
                .collect::<Result<Vec<_>, _>>()
                .map_err(|_| persistence_error("read activity aggregates"))?;
            for (date, stats) in rows {
                days.insert(
                    date,
                    DayBucket {
                        stats,
                        source_contributions: BTreeMap::new(),
                    },
                );
            }
        }
        #[cfg(test)]
        AFTER_TOTALS.with(|hook| {
            if let Some(hook) = hook.borrow_mut().take() {
                hook();
            }
        });
        let mut stmt = conn
            .prepare(
                "SELECT date, source, count, chars, duration_ms FROM activity_source
                 ORDER BY date, source",
            )
            .map_err(|_| persistence_error("read activity aggregates"))?;
        let sources = stmt
            .query_map([], |row| {
                Ok((
                    row.get::<_, String>(0)?,
                    row.get::<_, String>(1)?,
                    DayStats {
                        count: row.get::<_, i64>(2)? as u32,
                        chars: row.get::<_, i64>(3)? as u64,
                        duration_ms: row.get::<_, i64>(4)? as u64,
                    },
                ))
            })
            .map_err(|_| persistence_error("read activity aggregates"))?
            .collect::<Result<Vec<_>, _>>()
            .map_err(|_| persistence_error("read activity aggregates"))?;
        for (date, source, stats) in sources {
            days.entry(date)
                .or_default()
                .source_contributions
                .insert(source, stats);
        }
        Ok(days)
    }

    fn write_day(conn: &Connection, date: &str, bucket: &DayBucket) -> Result<(), BackendError> {
        conn.execute("DELETE FROM activity_source WHERE date = ?1", [date])
            .map_err(|_| persistence_error("write activity aggregates"))?;
        conn.execute(
            "INSERT OR REPLACE INTO activity_day(date, count, chars, duration_ms)
             VALUES(?1, ?2, ?3, ?4)",
            rusqlite::params![
                date,
                bucket.stats.count as i64,
                bucket.stats.chars as i64,
                bucket.stats.duration_ms as i64,
            ],
        )
        .map_err(|_| persistence_error("write activity aggregates"))?;
        for (source, stats) in &bucket.source_contributions {
            conn.execute(
                "INSERT OR REPLACE INTO activity_source(date, source, count, chars, duration_ms)
                 VALUES(?1, ?2, ?3, ?4, ?5)",
                rusqlite::params![
                    date,
                    source,
                    stats.count as i64,
                    stats.chars as i64,
                    stats.duration_ms as i64,
                ],
            )
            .map_err(|_| persistence_error("write activity aggregates"))?;
        }
        Ok(())
    }

    /// Rewrites a single day bucket (bump path) and trims old days.
    pub(crate) fn store_day(
        conn: &Connection,
        date: &str,
        bucket: &DayBucket,
    ) -> Result<(), BackendError> {
        write_day(conn, date, bucket)?;
        conn.execute(
            "DELETE FROM activity_day WHERE date NOT IN
                 (SELECT date FROM activity_day ORDER BY date DESC LIMIT ?1)",
            [RETENTION_DAYS as i64],
        )
        .map_err(|_| persistence_error("trim activity aggregates"))?;
        conn.execute(
            "DELETE FROM activity_source WHERE date NOT IN (SELECT date FROM activity_day)",
            [],
        )
        .map_err(|_| persistence_error("trim activity aggregates"))?;
        Ok(())
    }

    pub(crate) fn replace_days(
        conn: &Connection,
        days: &BTreeMap<String, DayBucket>,
    ) -> Result<(), BackendError> {
        conn.execute("DELETE FROM activity_day", [])
            .map_err(|_| persistence_error("replace activity aggregates"))?;
        conn.execute("DELETE FROM activity_source", [])
            .map_err(|_| persistence_error("replace activity aggregates"))?;
        for (date, bucket) in days {
            write_day(conn, date, bucket)?;
        }
        Ok(())
    }

    pub(crate) fn load_apps(
        conn: &Connection,
        apps_file: &str,
    ) -> Result<BTreeMap<String, BTreeMap<String, u32>>, BackendError> {
        let mut out: BTreeMap<String, BTreeMap<String, u32>> = BTreeMap::new();
        let mut stmt = conn
            .prepare(
                "SELECT date, app, count FROM activity_app_count
                 WHERE apps_file = ?1 ORDER BY date, app",
            )
            .map_err(|_| persistence_error("read application activity"))?;
        let rows = stmt
            .query_map([apps_file], |row| {
                Ok((
                    row.get::<_, String>(0)?,
                    row.get::<_, String>(1)?,
                    row.get::<_, i64>(2)? as u32,
                ))
            })
            .map_err(|_| persistence_error("read application activity"))?
            .collect::<Result<Vec<_>, _>>()
            .map_err(|_| persistence_error("read application activity"))?;
        for (date, app, count) in rows {
            out.entry(date).or_default().insert(app, count);
        }
        Ok(out)
    }

    pub(crate) fn store_apps(
        conn: &Connection,
        apps_file: &str,
        days: &BTreeMap<String, BTreeMap<String, u32>>,
    ) -> Result<(), BackendError> {
        conn.execute(
            "DELETE FROM activity_app_count WHERE apps_file = ?1",
            [apps_file],
        )
        .map_err(|_| persistence_error("replace application activity"))?;
        for (date, apps) in days {
            for (app, count) in apps {
                conn.execute(
                    "INSERT OR REPLACE INTO activity_app_count(apps_file, date, app, count)
                     VALUES(?1, ?2, ?3, ?4)",
                    rusqlite::params![apps_file, date, app, *count as i64],
                )
                .map_err(|_| persistence_error("write application activity"))?;
            }
        }
        Ok(())
    }

    pub(crate) fn bump_app(
        conn: &Connection,
        apps_file: &str,
        date: &str,
        app: &str,
    ) -> Result<(), BackendError> {
        conn.execute(
            "INSERT INTO activity_app_count(apps_file, date, app, count) VALUES(?1, ?2, ?3, 1)
             ON CONFLICT(apps_file, date, app) DO UPDATE SET count = MIN(count + 1, 4294967295)",
            rusqlite::params![apps_file, date, app],
        )
        .map_err(|_| persistence_error("write application activity"))?;
        conn.execute(
            "DELETE FROM activity_app_count WHERE apps_file = ?1 AND date NOT IN
                 (SELECT DISTINCT date FROM activity_app_count WHERE apps_file = ?1
                  ORDER BY date DESC LIMIT ?2)",
            rusqlite::params![apps_file, RETENTION_DAYS as i64],
        )
        .map_err(|_| persistence_error("trim application activity"))?;
        Ok(())
    }
}

// ---------------------------------------------------------------------------
// import / verification
// ---------------------------------------------------------------------------

/// Parses a legacy file into a [`Prepared`] value without touching the database.
pub(crate) fn prepare(name: &str, bytes: &[u8]) -> Result<Prepared, BackendError> {
    match name {
        "history.json" => Ok(Prepared::History(parse_rows(bytes, &[])?)),
        "dictionary.json" => Ok(Prepared::Dictionary(parse_rows(
            bytes,
            dictionary::ALIASES,
        )?)),
        "correction-rules.json" => Ok(Prepared::Corrections(parse_rows(bytes, &[])?)),
        "style-packs.json" => Ok(Prepared::StylePacks(parse_rows(bytes, &[])?)),
        "service-usage.json" => Ok(Prepared::Usage(usage::parse_legacy(bytes)?)),
        "activity.json" => Ok(Prepared::Activity(parse_activity(bytes)?)),
        "expression-profile.json" => {
            crate::expression_observation::decode_profile(bytes)?;
            Ok(Prepared::Document(
                String::from_utf8(bytes.to_vec())
                    .map_err(|_| persistence_error("decode expression profile"))?,
            ))
        }
        _ if is_activity_apps_file(name) => Ok(Prepared::ActivityApps(parse_apps(bytes)?)),
        _ => Ok(Prepared::Document(
            String::from_utf8(bytes.to_vec())
                .map_err(|_| persistence_error("decode store document"))?,
        )),
    }
}

fn parse_rows<T: DeserializeOwned + Serialize>(
    bytes: &[u8],
    aliases: &[&str],
) -> Result<Vec<T>, BackendError> {
    if bytes.is_empty() {
        return Ok(Vec::new());
    }
    let raw: Vec<Box<serde_json::value::RawValue>> =
        serde_json::from_slice(bytes).map_err(|_| persistence_error("decode sync rows"))?;
    raw.into_iter()
        .map(|value| {
            let row: T = serde_json::from_str(value.get())
                .map_err(|_| persistence_error("decode sync row"))?;
            let canonical =
                serde_json::to_value(&row).map_err(|_| persistence_error("encode sync row"))?;
            super::source::validate_raw(&value, &canonical, aliases)?;
            Ok(row)
        })
        .collect()
}

pub(crate) fn parse_activity(bytes: &[u8]) -> Result<BTreeMap<String, DayBucket>, BackendError> {
    if bytes.is_empty() {
        return Ok(BTreeMap::new());
    }
    let raw: BTreeMap<String, Value> = serde_json::from_slice(bytes)
        .map_err(|_| persistence_error("decode activity aggregates"))?;
    let mut out = BTreeMap::new();
    for (date, value) in raw {
        let day: crate::activity::StoredDay = serde_json::from_value(value.clone())
            .map_err(|_| persistence_error("decode activity day"))?;
        if let crate::activity::StoredDay::Full(bucket) = &day {
            super::source::validate_known(
                &value,
                &serde_json::to_value(bucket)
                    .map_err(|_| persistence_error("encode activity day"))?,
                &[],
            )?;
        }
        out.insert(date, day.into_bucket());
    }
    Ok(out)
}

pub(crate) fn parse_apps(
    bytes: &[u8],
) -> Result<BTreeMap<String, BTreeMap<String, u32>>, BackendError> {
    if bytes.is_empty() {
        return Ok(BTreeMap::new());
    }
    serde_json::from_slice(bytes).map_err(|_| persistence_error("decode application activity"))
}

pub(crate) fn is_activity_apps_file(name: &str) -> bool {
    name.starts_with("activity-apps") && name.ends_with(".json")
}

/// Inserts a prepared legacy document inside the caller's transaction.
pub(crate) fn insert(
    tx: &Transaction<'_>,
    name: &str,
    prepared: &Prepared,
) -> Result<(), BackendError> {
    match prepared {
        Prepared::Document(text) => {
            tx.execute(
                "INSERT INTO store_document(name, payload, revision, updated_at_ms)
                 VALUES(?1, ?2, 1, ?3)
                 ON CONFLICT(name) DO UPDATE SET
                     payload = excluded.payload,
                     revision = store_document.revision + 1,
                     updated_at_ms = excluded.updated_at_ms",
                rusqlite::params![name, text, now_ms()],
            )
            .map_err(|_| persistence_error("write store document"))?;
        }
        Prepared::History(rows) => history::replace_all(tx, rows)?,
        Prepared::Dictionary(rows) => dictionary::replace_all(tx, rows)?,
        Prepared::Corrections(rows) => corrections::replace_all(tx, rows)?,
        Prepared::StylePacks(rows) => style_packs::replace_all(tx, rows)?,
        Prepared::Activity(days) => activity::replace_days(tx, days)?,
        Prepared::ActivityApps(days) => activity::store_apps(tx, name, days)?,
        Prepared::Usage(rows) => usage::replace_all(tx, rows)?,
    }
    Ok(())
}

/// Rebuilds the canonical value of a migrated document from the database.
pub(crate) fn load_value(conn: &Connection, name: &str) -> Result<Value, BackendError> {
    match name {
        "history.json" => Ok(json(&history::load_all(conn)?)),
        "dictionary.json" => Ok(json(&dictionary::load_all(conn)?)),
        "correction-rules.json" => Ok(json(&corrections::load_all(conn)?)),
        "style-packs.json" => Ok(json(&style_packs::load_all(conn)?)),
        "service-usage.json" => Ok(serde_json::json!({
            "version": 1,
            "records": json(&usage::load_all(conn)?),
        })),
        "activity.json" => Ok(json(&activity::load_days(conn)?)),
        _ if is_activity_apps_file(name) => Ok(json(&activity::load_apps(conn, name)?)),
        _ => {
            use rusqlite::OptionalExtension;
            let payload: Option<String> = conn
                .query_row(
                    "SELECT payload FROM store_document WHERE name = ?1",
                    [name],
                    |row| row.get(0),
                )
                .optional()
                .map_err(|_| persistence_error("read store document"))?;
            Ok(payload.map(Value::String).unwrap_or(Value::Null))
        }
    }
}

pub(super) fn is_row_document(name: &str) -> bool {
    matches!(
        name,
        "history.json"
            | "dictionary.json"
            | "correction-rules.json"
            | "style-packs.json"
            | "service-usage.json"
            | "activity.json"
    ) || is_activity_apps_file(name)
}

pub(super) fn export_bytes(conn: &Connection, name: &str) -> Result<Vec<u8>, BackendError> {
    let current = load_value(conn, name)?;
    if let Some(bytes) = super::source::bytes(conn, name, &current)? {
        return Ok(bytes);
    }
    serde_json::to_vec(&current).map_err(|_| persistence_error("encode store document"))
}

/// Error code helper used by the migration fallback decision.
pub(crate) fn is_unsupported(error: &BackendError) -> bool {
    matches!(
        error.code,
        BackendErrorCode::Unsupported | BackendErrorCode::InvalidArgument
    )
}
