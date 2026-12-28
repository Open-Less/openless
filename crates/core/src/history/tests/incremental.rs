//! SQLite write tracing and lossless compatibility on disposable databases.

use super::*;

fn install_write_audit(data_dir: &Path) -> rusqlite::Connection {
    let conn = rusqlite::Connection::open(crate::store::database_path(data_dir)).unwrap();
    conn.busy_timeout(std::time::Duration::from_secs(5))
        .unwrap();
    conn.execute_batch(
        "CREATE TABLE test_history_writes (
             seq INTEGER PRIMARY KEY AUTOINCREMENT,
             op  TEXT NOT NULL,
             id  TEXT NOT NULL
         );
         CREATE TRIGGER test_history_insert AFTER INSERT ON history_session
         BEGIN
             INSERT INTO test_history_writes(op, id) VALUES ('insert', NEW.id);
         END;
         CREATE TRIGGER test_history_update AFTER UPDATE ON history_session
         BEGIN
             INSERT INTO test_history_writes(op, id) VALUES ('update', NEW.id);
         END;
         CREATE TRIGGER test_history_delete AFTER DELETE ON history_session
         BEGIN
             INSERT INTO test_history_writes(op, id) VALUES ('delete', OLD.id);
         END;",
    )
    .unwrap();
    conn
}

fn take_write_log(conn: &rusqlite::Connection) -> Vec<(String, String)> {
    let rows = {
        let mut stmt = conn
            .prepare("SELECT op, id FROM test_history_writes ORDER BY seq ASC")
            .unwrap();
        stmt.query_map([], |row| {
            Ok((row.get::<_, String>(0)?, row.get::<_, String>(1)?))
        })
        .unwrap()
        .collect::<Result<Vec<_>, _>>()
        .unwrap()
    };
    conn.execute("DELETE FROM test_history_writes", []).unwrap();
    rows
}

fn read_row_order(conn: &rusqlite::Connection) -> Vec<(String, i64)> {
    let mut stmt = conn
        .prepare("SELECT id, seq FROM history_session ORDER BY seq ASC")
        .unwrap();
    stmt.query_map([], |row| {
        Ok((row.get::<_, String>(0)?, row.get::<_, i64>(1)?))
    })
    .unwrap()
    .collect::<Result<Vec<_>, _>>()
    .unwrap()
}

fn seed_material(data_dir: &Path, session_id: &str) -> PathBuf {
    let path = history_material_file_path(data_dir, session_id, "image-1.png").unwrap();
    crate::fs_ops::create_dir_all(path.parent().unwrap()).unwrap();
    crate::fs_ops::write(&path, b"png").unwrap();
    path
}

#[test]
fn read_entry_and_contains_touch_only_the_target_row() {
    let temp = Temp::new("single-read");
    let store = temp.store();
    let now = crate::timestamps::now_utc_text();
    let mut target = session("target", now.clone());
    target.has_audio_recording = Some(true);
    store
        .append_with_retention(target.clone(), 0, None)
        .unwrap();
    store
        .append_with_retention(session("other", now), 0, None)
        .unwrap();

    // Poison an unrelated row payload so any full-table decode would fail.
    crate::store::debug_set_row_payload(
        &temp.0,
        "history_session",
        "other",
        r#"{"id":"other","unknown":1}"#,
    );
    assert!(store.list().is_err());
    assert_eq!(store.list_visible().unwrap(), std::slice::from_ref(&target));
    assert_eq!(
        store.recent_within_minutes(5).unwrap(),
        std::slice::from_ref(&target)
    );

    assert!(store.contains("target").unwrap());
    assert!(store.contains("other").unwrap());
    assert!(!store.contains("missing").unwrap());
    assert_eq!(store.read_entry("target").unwrap(), Some(target));
    assert!(store.read_entry("missing").unwrap().is_none());
    assert!(store.read_entry("other").is_err());
}

#[test]
fn upsert_writes_only_deltas_preserves_order_and_prunes_evicted_materials() {
    let temp = Temp::new("upsert-delta");
    let store = temp.store();
    let fixed = crate::timestamps::parse_timestamp("2026-08-28T12:00:00+00:00").unwrap();
    store.attach_clock(Arc::new(crate::testing::FixedClock::new(
        fixed,
        jiff::tz::Offset::UTC.to_datetime(fixed).date(),
    )));

    let reference = HistoryReference {
        sequence: 1,
        kind: HistoryReferenceKind::Image,
        image_index: Some(1),
        name: Some("shot".into()),
        text: None,
        url: None,
        stored_file: Some("image-1.png".into()),
        rendered_token: None,
        size_bytes: Some(3),
    };
    for index in 0..7 {
        let mut row = session(&format!("s{index}"), crate::timestamps::utc_text(fixed));
        if index == 3 {
            row.has_audio_recording = Some(true);
            row.references = vec![reference.clone()];
        }
        store.append_with_retention(row, 0, None).unwrap();
    }
    let mut stale_recording = session(
        "stale-rec",
        crate::timestamps::utc_text(fixed - jiff::SignedDuration::from_hours(10 * 24)),
    );
    stale_recording.error_code = Some("recording".into());
    store
        .append_with_retention(stale_recording, 0, None)
        .unwrap();

    let mut poison = session("poison", crate::timestamps::utc_text(fixed));
    poison.source = HistorySource::QuickNote;
    store.append_with_retention(poison, 0, None).unwrap();
    crate::store::debug_set_row_payload(
        &temp.0,
        "history_session",
        "poison",
        r#"{"id":"poison","unknown":1}"#,
    );

    let mat_s0 = seed_material(&temp.0, "s0");
    let mat_s3 = seed_material(&temp.0, "s3");
    let mat_rec = seed_material(&temp.0, "stale-rec");
    let mat_stale_new = seed_material(&temp.0, "stale-new");

    let audit = install_write_audit(&temp.0);
    let order_before = read_row_order(&audit);

    // Updating s3 writes only s3, preserves seq/audio/references.
    let mut replacement = session("s3", crate::timestamps::utc_text(fixed));
    replacement.final_text = "updated-s3".into();
    replacement.has_audio_recording = None;
    replacement.references = Vec::new();
    store.upsert_with_retention(replacement, 0, None).unwrap();
    assert_eq!(take_write_log(&audit), vec![("update".into(), "s3".into())]);
    assert_eq!(read_row_order(&audit), order_before);
    let updated_s3 = store.read_entry("s3").unwrap().unwrap();
    assert_eq!(updated_s3.final_text, "updated-s3");
    assert_eq!(updated_s3.has_audio_recording, Some(true));
    assert_eq!(updated_s3.references, vec![reference]);

    // Re-upserting the exact same payload produces zero SQL writes.
    store.upsert_with_retention(updated_s3, 0, None).unwrap();
    assert!(take_write_log(&audit).is_empty());

    // Inserting a brand-new stale entry drops it without inserting or deleting its dir.
    store
        .upsert_with_retention(
            session(
                "stale-new",
                crate::timestamps::utc_text(fixed - jiff::SignedDuration::from_hours(31 * 24)),
            ),
            30,
            None,
        )
        .unwrap();
    assert!(take_write_log(&audit).is_empty());
    assert!(mat_stale_new.exists());

    // Settling an aged recording row removes it and its material without updating it.
    let settled_rec = session(
        "stale-rec",
        crate::timestamps::utc_text(fixed - jiff::SignedDuration::from_hours(10 * 24)),
    );
    store.upsert_with_retention(settled_rec, 7, None).unwrap();
    assert_eq!(
        take_write_log(&audit),
        vec![("delete".into(), "stale-rec".into())]
    );
    assert!(!mat_rec.exists());

    // Inserting s7 with cap 5 deletes only s2/s1/s0 and inserts s7 at the front.
    store
        .upsert_with_retention(
            session("s7", crate::timestamps::utc_text(fixed)),
            7,
            Some(5),
        )
        .unwrap();
    let mut writes = take_write_log(&audit);
    writes.sort();
    assert_eq!(
        writes,
        vec![
            ("delete".into(), "s0".into()),
            ("delete".into(), "s1".into()),
            ("delete".into(), "s2".into()),
            ("insert".into(), "s7".into()),
        ]
    );
    assert!(!mat_s0.exists());
    assert!(mat_s3.exists());
    let order_after: Vec<String> = read_row_order(&audit)
        .into_iter()
        .map(|(id, _)| id)
        .collect();
    assert_eq!(order_after, vec!["s7", "poison", "s6", "s5", "s4", "s3"]);
}

#[test]
fn save_recording_checkpoint_updates_only_recording_and_prunes_on_insert() {
    let temp = Temp::new("checkpoint-delta");
    let store = temp.store();
    let fixed = crate::timestamps::parse_timestamp("2026-08-28T12:00:00+00:00").unwrap();
    store.attach_clock(Arc::new(crate::testing::FixedClock::new(
        fixed,
        jiff::tz::Offset::UTC.to_datetime(fixed).date(),
    )));

    for index in 0..5 {
        store
            .append_with_retention(
                session(&format!("o{index}"), crate::timestamps::utc_text(fixed)),
                0,
                None,
            )
            .unwrap();
    }
    let mut rec = session("rec", crate::timestamps::utc_text(fixed));
    rec.error_code = Some("recording".into());
    rec.final_text = "keep-final".into();
    rec.has_audio_recording = Some(true);
    store.append_with_retention(rec, 0, None).unwrap();

    let mut poison = session("poison", crate::timestamps::utc_text(fixed));
    poison.source = HistorySource::QuickNote;
    store.append_with_retention(poison, 0, None).unwrap();
    crate::store::debug_set_row_payload(
        &temp.0,
        "history_session",
        "poison",
        r#"{"id":"poison","unknown":1}"#,
    );

    let mat_o0 = seed_material(&temp.0, "o0");
    let audit = install_write_audit(&temp.0);

    // Updating an active recording row touches only that row and preserves other fields.
    let mut cp = session("rec", crate::timestamps::utc_text(fixed));
    cp.raw_transcript = "partial-1".into();
    cp.duration_ms = Some(2500);
    cp.final_text = "ignored-final".into();
    cp.has_audio_recording = None;
    assert!(store
        .save_recording_checkpoint(cp.clone(), 7, Some(5))
        .unwrap());
    assert_eq!(
        take_write_log(&audit),
        vec![("update".into(), "rec".into())]
    );
    let stored_rec = store.read_entry("rec").unwrap().unwrap();
    assert_eq!(stored_rec.raw_transcript, "partial-1");
    assert_eq!(stored_rec.duration_ms, Some(2500));
    assert_eq!(stored_rec.final_text, "keep-final");
    assert_eq!(stored_rec.has_audio_recording, Some(true));

    // Identical checkpoint produces zero SQL writes.
    assert!(store.save_recording_checkpoint(cp, 7, Some(5)).unwrap());
    assert!(take_write_log(&audit).is_empty());

    // Terminal rows are never overwritten.
    let mut terminal = session("o4", crate::timestamps::utc_text(fixed));
    terminal.raw_transcript = "should-not-stick".into();
    assert!(!store
        .save_recording_checkpoint(terminal, 7, Some(5))
        .unwrap());
    assert!(take_write_log(&audit).is_empty());
    assert_eq!(
        store.read_entry("o4").unwrap().unwrap().raw_transcript,
        "raw"
    );

    // Inserting a new recording row is exempt from the ordinary cap.
    let mut rec2 = session("rec2", crate::timestamps::utc_text(fixed));
    rec2.error_code = Some("recording".into());
    assert!(store.save_recording_checkpoint(rec2, 7, Some(5)).unwrap());
    assert_eq!(
        take_write_log(&audit),
        vec![("insert".into(), "rec2".into())]
    );

    // Inserting an ordinary row at cap prunes only the oldest ordinary row.
    assert!(store
        .save_recording_checkpoint(
            session("o5", crate::timestamps::utc_text(fixed)),
            7,
            Some(5)
        )
        .unwrap());
    let mut writes = take_write_log(&audit);
    writes.sort();
    assert_eq!(
        writes,
        vec![
            ("delete".into(), "o0".into()),
            ("insert".into(), "o5".into()),
        ]
    );
    assert!(!mat_o0.exists());
    let order_after: Vec<String> = read_row_order(&audit)
        .into_iter()
        .map(|(id, _)| id)
        .collect();
    assert_eq!(
        order_after,
        vec!["o5", "rec2", "poison", "rec", "o4", "o3", "o2", "o1"]
    );
}

#[test]
fn qa_quick_note_and_source_document_survive_incremental_updates() {
    let temp = Temp::new("source-and-retention");
    let fixed = crate::timestamps::parse_timestamp("2026-08-28T12:00:00+00:00").unwrap();
    let mut qn = session(
        "qn",
        crate::timestamps::utc_text(fixed - jiff::SignedDuration::from_hours(30 * 24)),
    );
    qn.source = HistorySource::QuickNote;
    let mut qn_json = serde_json::to_string(&qn).unwrap();
    assert!(qn_json.ends_with('}'));
    qn_json.pop();
    qn_json.push_str(
        r#","future":{"precise":12345678901234567890.12345678901234567890,"escaped":"\u0061"}}"#,
    );
    let v0 = session("v0", crate::timestamps::utc_text(fixed));
    let v0_json = serde_json::to_string(&v0).unwrap();
    temp.write("history.json", format!("[{qn_json},{v0_json}]").as_bytes());

    let store = temp.store();
    store.attach_clock(Arc::new(crate::testing::FixedClock::new(
        fixed,
        jiff::tz::Offset::UTC.to_datetime(fixed).date(),
    )));

    let mut v0_updated = v0;
    v0_updated.final_text = "v0-updated".into();
    store.upsert_with_retention(v0_updated, 7, Some(5)).unwrap();

    for index in 0..6 {
        let mut qa = session(&format!("qa-{index}"), crate::timestamps::utc_text(fixed));
        qa.source = HistorySource::Qa;
        store.append_with_retention(qa, 7, Some(5)).unwrap();
    }
    for index in 1..7 {
        store
            .append_with_retention(
                session(&format!("v{index}"), crate::timestamps::utc_text(fixed)),
                7,
                Some(5),
            )
            .unwrap();
    }

    let entries = store.list().unwrap();
    assert!(entries.iter().any(|entry| entry.id == "qn"));
    let qa_ids: Vec<&str> = entries
        .iter()
        .filter(|entry| entry.source == HistorySource::Qa)
        .map(|entry| entry.id.as_str())
        .collect();
    assert_eq!(qa_ids, vec!["qa-5", "qa-4", "qa-3", "qa-2", "qa-1"]);
    let voice_ids: Vec<&str> = entries
        .iter()
        .filter(|entry| entry.source == HistorySource::Voice)
        .map(|entry| entry.id.as_str())
        .collect();
    assert_eq!(voice_ids, vec!["v6", "v5", "v4", "v3", "v2"]);

    let exported =
        String::from_utf8(crate::store::debug_document_bytes(&temp.0, "history.json").unwrap())
            .unwrap();
    assert!(exported.contains("12345678901234567890.12345678901234567890"));
    assert!(exported.contains(r#""escaped":"\u0061""#));
}

#[test]
fn extreme_legacy_days_do_not_overflow_or_expire_history() {
    let temp = Temp::new("large-days");
    let store = temp.store();
    store
        .append_with_retention(
            session("historic", "2000-01-01T00:00:00Z".into()),
            u32::MAX,
            None,
        )
        .unwrap();
    assert!(store.contains("historic").unwrap());
}

#[test]
fn retention_never_prunes_unknown_or_inconsistent_rows_or_their_materials() {
    let temp = Temp::new("retention-conflict");
    let store = temp.store();
    let old = session("old", "2000-01-01T00:00:00Z".into());
    let mut future = serde_json::to_value(&old).unwrap();
    future["newerClientField"] = serde_json::json!("only-copy");
    for id in [
        "old",
        "unknown",
        "processing",
        "unreadable",
        "mismatched",
        "eligible",
    ] {
        let mut item = old.clone();
        item.id = id.into();
        if id == "processing" {
            item.error_code = Some("recording".into());
        }
        store.append_with_retention(item, 0, None).unwrap();
    }
    let conn = install_write_audit(&temp.0);
    let material = seed_material(&temp.0, "old");
    crate::store::debug_set_row_payload(&temp.0, "history_session", "old", &future.to_string());
    crate::store::debug_set_row_payload(&temp.0, "history_session", "unreadable", "{");
    crate::store::debug_set_row_payload(
        &temp.0,
        "history_session",
        "mismatched",
        &serde_json::to_string(&old).unwrap(),
    );
    let mut unknown = serde_json::to_value(&old).unwrap();
    unknown["id"] = serde_json::json!("unknown");
    unknown["source"] = serde_json::json!("future");
    conn.execute(
        "UPDATE history_session SET source='future', payload=?1 WHERE id='unknown'",
        [unknown.to_string()],
    )
    .unwrap();
    conn.execute(
        "UPDATE history_session SET error_code=NULL WHERE id='processing'",
        [],
    )
    .unwrap();
    take_write_log(&conn);

    let fresh = session("new", crate::timestamps::now_utc_text());
    store.upsert_with_retention(fresh.clone(), 7, None).unwrap();
    assert_eq!(
        take_write_log(&conn),
        [
            ("delete".into(), "eligible".into()),
            ("insert".into(), "new".into())
        ]
    );
    assert!(material.exists());
    assert_eq!(store.read_entry("new").unwrap(), Some(fresh));
    assert!(store.read_entry("mismatched").is_err());
    assert!(store.read_entry("old").is_err());
    assert!(store.list().is_err());
    assert_eq!(
        store
            .list_visible()
            .unwrap()
            .iter()
            .map(|row| row.id.as_str())
            .collect::<Vec<_>>(),
        ["new", "processing"]
    );
    assert_eq!(store.clear_with_removed_ids(false).unwrap(), ["new"]);
    assert!(material.exists());
    assert!(store.contains("unknown").unwrap());
    assert!(store.contains("unreadable").unwrap());
}
