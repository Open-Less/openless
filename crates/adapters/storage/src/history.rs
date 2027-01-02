pub(super) mod markers;
pub(super) mod materials;
use super::*;
use openless_history_contract::*;
use openless_values::*;
use serde_json::json;
use sha2::{Digest, Sha256};
use std::time::Duration;

fn error(e: Failure) -> HistoryError {
    match e {
        Failure::Invalid => HistoryError::InvalidChange,
        Failure::Missing => HistoryError::NotFound,
        Failure::Conflict(v) => HistoryError::Conflict {
            current: Revision(v),
        },
        _ => HistoryError::Unavailable,
    }
}
fn record_key(id: RecordId) -> String {
    format!("record/{:020}", id.0)
}
pub(super) fn record_json(r: &DictationRecord) -> Value {
    json!({
        "id": r.id.0,
        "pipeline":r.pipeline,
        "delivery":r.delivery,
        "source":r.source,
        "application":r.application,
        "rev": r.revision.0,
        "time": r.captured_at.0,
        "duration": r.duration,
        "original": r.original_text,
        "final": r.final_text,
        "words": r.word_count,
        "style": r.style.map(|x|x.0),
        "asr": r.recognition_channel.map(|x|x.0),
        "llm": r.polish_channel.map(|x|x.0),
        "audio": r.recording.map(|x|x.0)
    })
}
pub(super) fn decode_record(v: &Value) -> Db<DictationRecord> {
    Ok(DictationRecord {
        pipeline: v
            .get("pipeline")
            .map(parse)
            .transpose()?
            .unwrap_or_default(),
        delivery: parse(&v["delivery"])?,
        source: v.get("source").map(parse).transpose()?.unwrap_or_default(),
        application: parse(&v["application"])?,

        id: RecordId(parse(&v["id"])?),
        revision: Revision(parse(&v["rev"])?),
        captured_at: WallTimestamp(parse(&v["time"])?),
        duration: parse(&v["duration"])?,
        original_text: parse(&v["original"])?,
        final_text: parse(&v["final"])?,
        word_count: parse(&v["words"])?,
        style: parse::<Option<_>>(&v["style"])?.map(StyleId),
        recognition_channel: parse::<Option<_>>(&v["asr"])?.map(ChannelId),
        polish_channel: parse::<Option<_>>(&v["llm"])?.map(ChannelId),
        recording: parse::<Option<_>>(&v["audio"])?.map(RecordingId),
    })
}
fn record(db: &Connection, id: RecordId) -> Db<Option<DictationRecord>> {
    fetch(db, &record_key(id))?
        .as_ref()
        .map(decode_record)
        .transpose()
}
fn put_record(store: &Storage, db: &Connection, r: &DictationRecord) -> Db<()> {
    let key = record_key(r.id);
    let legacy = fetch(db, &key)?.is_some_and(|old| old["legacy"] == true);
    let markers = markers::load(store, db, r.id)?;
    markers::publish(
        db,
        store.cipher.get().ok_or(Failure::Unavailable)?,
        r,
        legacy,
        &markers,
    )
}
fn usage_json(u: &UsageEntry) -> Value {
    let mut value = json!({
        "time": u.occurred_at.0,
        "channel": u.channel.0,
        "service": u.service,
        "model": u.model,
        "record": u.record.map(|x|x.0),
        "purpose":u.purpose,
        "role":u.role,
        "speechChars":u.speech_chars,
        "cacheHits":u.cached_input_tokens,
        "cacheWrites":u.cache_write_tokens,
        "input": u.input_tokens,
        "output": u.output_tokens,
        "in_audio": u.input_audio,
        "out_audio": u.output_audio
    });
    if u.provenance != UsageProvenance::default() {
        value["provenance"] = json!(u.provenance);
    }
    value
}
pub(super) fn decode_usage(v: &Value) -> Db<UsageEntry> {
    let mut provenance: UsageProvenance = v
        .get("provenance")
        .map(parse)
        .transpose()?
        .unwrap_or_default();
    provenance.channel = provenance
        .channel
        .as_deref()
        .and_then(UsageProvenance::identifier);
    provenance.protocol = provenance
        .protocol
        .as_deref()
        .and_then(UsageProvenance::identifier);
    Ok(UsageEntry {
        provenance,
        role: parse(&v["role"])?,
        speech_chars: parse(&v["speechChars"])?,
        purpose: v.get("purpose").map(parse).transpose()?.unwrap_or_default(),
        cached_input_tokens: parse(&v["cacheHits"])?,
        cache_write_tokens: parse(&v["cacheWrites"])?,
        occurred_at: WallTimestamp(parse(&v["time"])?),
        channel: ChannelId(parse(&v["channel"])?),
        service: parse(&v["service"])?,
        model: parse(&v["model"])?,
        record: parse::<Option<_>>(&v["record"])?.map(RecordId),
        input_tokens: parse(&v["input"])?,
        output_tokens: parse(&v["output"])?,
        input_audio: parse(&v["in_audio"])?,
        output_audio: parse(&v["out_audio"])?,
    })
}
pub(super) fn put_usage(db: &Connection, id: &str, u: &UsageEntry) -> Db<()> {
    save(db, &format!("usage/{id}"), Some(usage_json(u)))
}
pub(super) fn set_retention(
    db: &Connection,
    revision: u64,
    retention: RecordingRetention,
) -> Db<()> {
    save(
        db,
        "retention",
        Some(json!([revision, retention_json(retention)])),
    )
}
fn retention_json(retention: RecordingRetention) -> Value {
    match retention {
        RecordingRetention::Disabled => json!("off"),
        RecordingRetention::KeepIndefinitely => json!("forever"),
        RecordingRetention::KeepFor(d) => json!(d),
    }
}
pub(super) fn state(db: &Connection) -> Db<HistoryState> {
    let Some(v) = fetch(db, "retention")? else {
        return Ok(HistoryState {
            retention: RecordingRetention::Disabled,
            retention_revision: Revision(0),
        });
    };
    let retention = match v[1].as_str() {
        Some("off") => RecordingRetention::Disabled,
        Some("forever") => RecordingRetention::KeepIndefinitely,
        _ => RecordingRetention::KeepFor(parse(&v[1])?),
    };
    Ok(HistoryState {
        retention,
        retention_revision: Revision(parse(&v[0])?),
    })
}
fn checked(db: &Connection, id: RecordId, rev: Revision) -> Db<DictationRecord> {
    let r = record(db, id)?.ok_or(Failure::Missing)?;
    check_revision(rev.0, r.revision.0)?;
    Ok(r)
}
fn queue(db: &Connection, id: RecordingId) -> Db<()> {
    db.execute(
        "INSERT OR IGNORE INTO removal VALUES(?)",
        [format!("{:020}", id.0)],
    )?;
    Ok(())
}
fn commit_history(
    store: &Storage,
    db: &Connection,
    c: HistoryCommit,
    items: &[RetainedMaterial],
) -> Db<()> {
    use HistoryChange::*;
    let operation = c.operation.0.to_string();
    // Retain a digest only, so deleting a dictation also removes its text.
    let usage_rows = |usage: &[UsageEntry]| usage.iter().map(usage_json).collect::<Vec<_>>();
    let fingerprint = match &c.change {
        Capture { record, usage } => json!(["capture", record_json(record), usage_rows(usage)]),
        Reprocess {
            record,
            usage,
            expected_revision,
        } => json!([
            "reprocess",
            expected_revision.0,
            record_json(record),
            usage_rows(usage)
        ]),
        ClearUsage => json!(["clear_usage"]),
        RecordUsage(usage) => json!(["usage", usage_rows(usage)]),
        Delete {
            record,
            expected_revision,
        } => json!(["delete", record.0, expected_revision.0]),
        DetachRecording {
            record,
            expected_revision,
            recording,
        } => json!(["detach", record.0, expected_revision.0, recording.0]),
        SetRetention {
            expected_revision,
            retention,
        } => json!(["retention", expected_revision.0, retention_json(*retention)]),
        AcknowledgeRecordingRemoval(id) => json!(["remove", id.0]),
    };
    let mut hash = Sha256::new();
    hash.update(serde_json::to_vec(&fingerprint)?);
    if !items.is_empty() {
        if !matches!(c.change, Capture { .. }) {
            return Err(Failure::Invalid);
        }
        materials::fingerprint(&mut hash, items)?;
    }
    let digest = hash.finalize().to_vec();
    if db.execute(
        "INSERT OR IGNORE INTO operation VALUES(?,?)",
        params![operation, digest],
    )? == 0
    {
        let saved: Vec<u8> = db.query_row(
            "SELECT digest FROM operation WHERE id=?",
            [operation],
            |r| r.get(0),
        )?;
        if saved != digest {
            return Err(Failure::Invalid);
        }
        return Ok(());
    }
    let usage = match c.change {
        Capture { record: r, usage } => {
            if let Some(old) = record(db, r.id)? {
                return Err(Failure::Conflict(old.revision.0));
            }
            put_record(store, db, &r)?;
            materials::insert(
                db,
                store.cipher.get().ok_or(Failure::Unavailable)?,
                r.id,
                items,
            )?;
            usage
        }
        Reprocess {
            record: r,
            expected_revision,
            usage,
        } => {
            let old = checked(db, r.id, expected_revision)?;
            if r.revision.0 != expected_revision.0 + 1 {
                return Err(Failure::Invalid);
            }
            if let Some(id) = old.recording.filter(|id| Some(*id) != r.recording) {
                queue(db, id)?;
            }
            put_record(store, db, &r)?;
            usage
        }
        ClearUsage => {
            // Every removal travels through the replica journal, like an individual edit.
            let mut rows = db.prepare("SELECT id FROM document WHERE id GLOB 'usage/*'")?;
            let keys = rows
                .query_map([], |r| r.get::<_, String>(0))?
                .collect::<Result<Vec<_>, _>>()?;
            for key in keys {
                save(db, &key, None)?;
            }
            vec![]
        }
        RecordUsage(usage) => usage,
        Delete {
            record: id,
            expected_revision,
        } => {
            let r = checked(db, id, expected_revision)?;
            if let Some(audio) = r.recording {
                queue(db, audio)?
            }
            save(db, &record_key(id), None)?;
            vec![]
        }
        DetachRecording {
            record: id,
            expected_revision,
            recording,
        } => {
            let mut r = checked(db, id, expected_revision)?;
            if r.recording.take() != Some(recording) {
                return Err(Failure::Invalid);
            }
            r.revision.0 += 1;
            queue(db, recording)?;
            put_record(store, db, &r)?;
            vec![]
        }
        SetRetention {
            expected_revision,
            retention,
        } => {
            let next = check_revision(expected_revision.0, state(db)?.retention_revision.0)?;
            set_retention(db, next, retention)?;
            vec![]
        }
        AcknowledgeRecordingRemoval(id) => {
            db.execute("DELETE FROM removal WHERE id=?", [format!("{:020}", id.0)])?;
            vec![]
        }
    };
    for (i, u) in usage.iter().enumerate() {
        put_usage(db, &format!("{operation}/{i}"), u)?
    }
    Ok(())
}
fn bounds(time: Option<&TimeRange>) -> Db<(i64, Option<i64>)> {
    match time {
        Some(t) if t.end_exclusive <= t.start_inclusive => Err(Failure::Invalid),
        Some(t) => Ok((t.start_inclusive.0, Some(t.end_exclusive.0))),
        None => Ok((i64::MIN, None)),
    }
}
fn query<T>(
    db: &Connection,
    pattern: &str,
    time: Option<&TimeRange>,
    page: PageRequest,
    decode: impl Fn(&Value) -> Db<Option<T>>,
) -> Db<Page<T>> {
    let (start, end) = bounds(time)?;
    let mut stmt = db.prepare(
        "SELECT stamp,id,payload FROM document
        WHERE id GLOB ?1 AND stamp>=?2 AND (?3 IS NULL OR stamp<?3)
        AND (?4 IS NULL OR (stamp,id)<(?4,?5)) ORDER BY stamp DESC,id DESC",
    )?;
    let cursor = page
        .after
        .map(|p| serde_json::from_str::<(i64, String)>(&p.0))
        .transpose()?;
    let mut rows = stmt.query(params![
        pattern,
        start,
        end,
        cursor.as_ref().map(|c| c.0),
        cursor.as_ref().map(|c| &c.1)
    ])?;
    let mut items = vec![];
    let mut last = None;
    while let Some(row) = rows.next()? {
        let bytes: Vec<u8> = row.get(2)?;
        if let Some(item) = decode(&serde_json::from_slice(&bytes)?)? {
            if items.len() == page.limit.get() as usize {
                return Ok(Page { items, next: last });
            }
            items.push(item);
            last = Some(PageCursor(serde_json::to_string(&(
                row.get::<_, i64>(0)?,
                row.get::<_, String>(1)?,
            ))?));
        }
    }
    Ok(Page { items, next: None })
}
const DAY_MS: i64 = 86_400_000;

#[derive(serde::Deserialize, serde::Serialize)]
struct Sample {
    #[serde(default)]
    legacy: bool,
    #[serde(rename = "time")]
    stamp: i64,
    #[serde(rename = "words")]
    word_count: u64,
    duration: Duration,
    application: Option<String>,
}
pub(super) fn remember_activity(db: &Connection, key: &str, bytes: &[u8]) -> Db<()> {
    let sample: Sample = serde_json::from_slice(bytes)?;
    db.execute(
        "INSERT OR IGNORE INTO activity_sample(record,stamp,payload) VALUES (?,?,?)",
        params![key, sample.stamp, serde_json::to_vec(&sample)?],
    )?;
    Ok(())
}

pub(super) fn backfill_activity(db: &Connection) -> Db<()> {
    let mut statement=db.prepare("SELECT id,payload FROM document d WHERE id GLOB 'record/*' AND NOT EXISTS(SELECT 1 FROM activity_sample WHERE record=d.id)")?;
    let mut rows = statement.query([])?;
    while let Some(row) = rows.next()? {
        remember_activity(db, &row.get::<_, String>(0)?, &row.get::<_, Vec<u8>>(1)?)?;
    }
    Ok(())
}

fn applications(
    db: &Connection,
    time: TimeRange,
) -> Db<std::collections::BTreeMap<String, ActivityBucket>> {
    use std::collections::{BTreeMap, HashSet};
    let (start, end) = bounds(Some(&time))?;
    let mut totals = BTreeMap::new();
    let mut covered = HashSet::new();
    let new_bucket = || ActivityBucket {
        time: time.clone(),
        dictation_count: 0,
        word_count: 0,
        duration: Duration::ZERO,
    };
    let mut stmt =
        db.prepare("SELECT stamp,app,tally FROM imported_app_activity WHERE stamp>=? AND stamp<?")?;
    let mut rows = stmt.query(params![start, end])?;
    while let Some(row) = rows.next()? {
        let app: String = row.get(1)?;
        covered.insert((row.get::<_, i64>(0)?.div_euclid(DAY_MS), app.clone()));
        let bucket = totals.entry(app).or_insert_with(new_bucket);
        bucket.dictation_count = bucket.dictation_count.saturating_add(row.get(2)?);
    }
    let mut stmt =
        db.prepare("SELECT stamp,payload FROM activity_sample WHERE stamp>=? AND stamp<?")?;
    let mut rows = stmt.query(params![start, end])?;
    while let Some(row) = rows.next()? {
        let record: Sample = serde_json::from_slice(&row.get::<_, Vec<u8>>(1)?)?;
        let Some(app) = record.application.filter(|s| !s.trim().is_empty()) else {
            continue;
        };
        // Imported rankings already include their matching legacy calls.
        let counted =
            record.legacy && covered.contains(&(record.stamp.div_euclid(DAY_MS), app.clone()));
        let bucket = totals.entry(app).or_insert_with(new_bucket);
        if !counted {
            bucket.dictation_count = bucket.dictation_count.saturating_add(1);
        }
        bucket.word_count = bucket.word_count.saturating_add(record.word_count);
        bucket.duration = bucket.duration.saturating_add(record.duration);
    }
    Ok(totals)
}
fn bucket(db: &Connection, time: TimeRange) -> Db<ActivityBucket> {
    let (start, end) = bounds(Some(&time))?;
    let mut b = ActivityBucket {
        time,
        dictation_count: 0,
        word_count: 0,
        duration: Duration::ZERO,
    };
    // Official daily aggregates include sessions whose retained content was already removed.
    let mut stmt = db.prepare(
        "SELECT payload FROM document WHERE id GLOB 'activity/*' AND stamp>=? AND stamp<?",
    )?;
    let mut rows = stmt.query(params![start, end])?;
    let mut covered = std::collections::HashSet::new();
    while let Some(row) = rows.next()? {
        let v: Value = serde_json::from_slice(&row.get::<_, Vec<u8>>(0)?)?;
        b.dictation_count = b
            .dictation_count
            .checked_add(parse(&v["count"])?)
            .ok_or(Failure::Invalid)?;
        b.word_count = b
            .word_count
            .checked_add(parse(&v["words"])?)
            .ok_or(Failure::Invalid)?;
        b.duration = b
            .duration
            .checked_add(Duration::from_millis(parse(&v["duration"])?))
            .ok_or(Failure::Invalid)?;
        covered.insert(parse::<i64>(&v["time"])?.div_euclid(DAY_MS));
    }
    let mut stmt = db.prepare("SELECT payload FROM activity_sample WHERE stamp>=? AND stamp<?")?;
    let mut rows = stmt.query(params![start, end])?;
    while let Some(row) = rows.next()? {
        let r: Sample = serde_json::from_slice(&row.get::<_, Vec<u8>>(0)?)?;
        if r.legacy && covered.contains(&r.stamp.div_euclid(DAY_MS)) {
            continue;
        }
        b.dictation_count = b.dictation_count.checked_add(1).ok_or(Failure::Invalid)?;
        b.word_count = b
            .word_count
            .checked_add(r.word_count)
            .ok_or(Failure::Invalid)?;
        b.duration = b.duration.checked_add(r.duration).ok_or(Failure::Invalid)?;
    }
    Ok(b)
}
impl HistoryStore for Storage {
    fn retained_count(&self) -> BoxFuture<'_, Result<u64, HistoryError>> {
        Box::pin(async move {
            self.read_db(|db| {
                Ok(db.query_row(
                    "SELECT COUNT(*) FROM document WHERE id GLOB 'record/*'",
                    [],
                    |r| r.get(0),
                )?)
            })
            .map_err(error)
        })
    }
    fn for_inference(
        &self,
        record: DictationRecord,
    ) -> BoxFuture<'_, Result<DictationRecord, HistoryError>> {
        Box::pin(async move {
            self.read_db(|db| {
                let mut current = checked(db, record.id, record.revision)?;
                markers::filter(&mut current, &markers::load(self, db, record.id)?);
                Ok(current)
            })
            .map_err(error)
        })
    }
    fn application_activity(
        &self,
        time: TimeRange,
    ) -> BoxFuture<
        '_,
        Result<Option<std::collections::BTreeMap<String, ActivityBucket>>, HistoryError>,
    > {
        Box::pin(async move {
            self.read_db(|db| applications(db, time))
                .map(Some)
                .map_err(error)
        })
    }
    fn state(&self) -> BoxFuture<'_, Result<HistoryState, HistoryError>> {
        Box::pin(async { self.read_db(state).map_err(error) })
    }
    fn read(&self, id: RecordId) -> BoxFuture<'_, Result<Option<DictationRecord>, HistoryError>> {
        Box::pin(async move { self.read_db(|db| record(db, id)).map_err(error) })
    }
    fn search(
        &self,
        q: HistoryQuery,
    ) -> BoxFuture<'_, Result<Page<DictationRecord>, HistoryError>> {
        Box::pin(async move {
            let text = q.text.map(|t| t.to_lowercase());
            self.read_db(|db| {
                query(db, "record/*", q.time.as_ref(), q.page, |v| {
                    let r = decode_record(v)?;
                    let matches = q.source.is_none_or(|source| r.source == source)
                        && q.channel.is_none_or(|id| {
                            r.recognition_channel == Some(id) || r.polish_channel == Some(id)
                        })
                        && text.as_ref().is_none_or(|t| {
                            r.original_text.to_lowercase().contains(t)
                                || r.final_text.to_lowercase().contains(t)
                        });
                    Ok(matches.then_some(r))
                })
            })
            .map_err(error)
        })
    }
    fn usage(&self, q: UsageQuery) -> BoxFuture<'_, Result<Page<UsageEntry>, HistoryError>> {
        Box::pin(async move {
            self.read_db(|db| {
                query(db, "usage/*", q.time.as_ref(), q.page, |v| {
                    let u = decode_usage(v)?;
                    Ok(q.channel.is_none_or(|id| u.channel == id).then_some(u))
                })
            })
            .map_err(error)
        })
    }
    fn activity(
        &self,
        days: Vec<TimeRange>,
    ) -> BoxFuture<'_, Result<Vec<ActivityBucket>, HistoryError>> {
        Box::pin(async move {
            self.read_db(|db| days.into_iter().map(|d| bucket(db, d)).collect())
                .map_err(error)
        })
    }
    fn commit(&self, c: HistoryCommit) -> BoxFuture<'_, Result<(), HistoryError>> {
        self.capture_with_materials(c, vec![])
    }
    fn capture_with_materials(
        &self,
        c: HistoryCommit,
        items: Vec<RetainedMaterial>,
    ) -> BoxFuture<'_, Result<(), HistoryError>> {
        Box::pin(async move {
            self.write_db(|db| commit_history(self, db, c, &items))
                .map_err(error)
        })
    }
    fn materials(
        &self,
        id: RecordId,
        rev: Revision,
    ) -> BoxFuture<'_, Result<Vec<HistoryMaterial>, HistoryError>> {
        Box::pin(async move {
            self.read_db(|db| materials::list(db, id, rev))
                .map_err(error)
        })
    }
    fn preview_material(
        &self,
        id: RecordId,
        rev: Revision,
        seq: u32,
    ) -> BoxFuture<'_, Result<Vec<u8>, HistoryError>> {
        Box::pin(async move {
            self.read_db(|db| materials::preview(self, db, id, rev, seq))
                .map_err(error)
        })
    }
    fn remove_material(
        &self,
        id: RecordId,
        rev: Revision,
        seq: u32,
    ) -> BoxFuture<'_, Result<(), HistoryError>> {
        Box::pin(async move {
            self.write_db(|db| materials::remove(db, id, rev, seq))
                .map_err(error)
        })
    }
    fn recordings_due_for_removal(
        &self,
        page: PageRequest,
    ) -> BoxFuture<'_, Result<Page<RecordingId>, HistoryError>> {
        Box::pin(async move {
            self.read_db(|db| {
                let mut stmt =
                    db.prepare("SELECT id FROM removal WHERE id>? ORDER BY id LIMIT ?")?;
                let limit = usize::from(page.limit.get());
                let mut rows = stmt.query(params![
                    page.after.map(|c| c.0).unwrap_or_default(),
                    limit + 1
                ])?;
                let mut items = vec![];
                let mut last = None;
                while let Some(row) = rows.next()? {
                    if items.len() == limit {
                        return Ok(Page { items, next: last });
                    }
                    let id: String = row.get(0)?;
                    items.push(RecordingId(id.parse().map_err(|_| Failure::Invalid)?));
                    last = Some(PageCursor(id));
                }
                Ok(Page { items, next: None })
            })
            .map_err(error)
        })
    }
}
