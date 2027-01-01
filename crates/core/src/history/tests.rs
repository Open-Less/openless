mod incremental;
mod report;

use super::*;
use crate::types::{HistoryInsertStatus, HistorySource, PolishMode};

struct Temp(std::path::PathBuf);

impl Temp {
    fn new(label: &str) -> Self {
        let path = std::env::temp_dir().join(format!(
            "openless-history-{label}-{}",
            uuid::Uuid::new_v4().simple()
        ));
        crate::fs_ops::create_dir_all(&path).unwrap();
        Self(path)
    }

    fn store(&self) -> HistoryStore {
        HistoryStore::at_data_dir(&self.0)
    }

    fn write(&self, name: &str, contents: &[u8]) {
        crate::fs_ops::write(self.0.join(name), contents).unwrap();
    }
}

impl Drop for Temp {
    fn drop(&mut self) {
        let _ = crate::fs_ops::remove_dir_all(&self.0);
    }
}

fn session(id: &str, created_at: String) -> DictationSession {
    DictationSession {
        id: id.into(),
        created_at,
        source: HistorySource::Voice,
        raw_transcript: "raw".into(),
        asr_transcript: None,
        final_text: "final".into(),
        mode: PolishMode::Light,
        style_pack_id: None,
        translation_active: false,
        polish_source: None,
        app_bundle_id: None,
        app_name: None,
        provider_failure: None,
        insert_status: HistoryInsertStatus::Inserted,
        error_code: None,
        duration_ms: Some(1000),
        dictionary_entry_count: None,
        has_audio_recording: None,
        asr_provider: None,
        asr_model: None,
        llm_provider: None,
        llm_model: None,
        pipeline_mode: None,
        asr_ms: None,
        polish_ms: None,
        references: Vec::new(),
    }
}

#[test]
fn legacy_selection_history_keeps_the_full_original_separate_from_the_result() {
    let temp = Temp::new("legacy-selection");
    let original = format!(
        " \t{} LEGACY_MIDDLE {}\n ",
        "字".repeat(9000),
        "尾".repeat(9000)
    );
    let mut row = session("legacy-selection", crate::timestamps::now_utc_text());
    row.source = HistorySource::SelectionPolish;
    row.raw_transcript = original.clone();
    row.final_text = "existing result".into();
    let mut legacy = serde_json::to_value(&row).unwrap();
    for field in [
        "asrTranscript",
        "polishSource",
        "pipelineMode",
        "hasAudioRecording",
    ] {
        legacy.as_object_mut().unwrap().remove(field);
    }
    temp.write("history.json", &serde_json::to_vec(&vec![legacy]).unwrap());
    let store = temp.store();
    let mut read = store.list().unwrap().remove(0);
    assert_eq!(read.raw_transcript, original);
    assert_eq!(read.final_text, "existing result");
    read.final_text = "new result".into();
    store.update_entry(read).unwrap();
    let read = store.list().unwrap();
    assert_eq!(read[0].raw_transcript, original);
    assert_eq!(read[0].final_text, "new result");
}

#[test]
fn legacy_quick_note_history_survives_read_and_append() {
    let temp = Temp::new("legacy-history");
    let mut legacy =
        serde_json::to_value(session("legacy", crate::timestamps::now_utc_text())).unwrap();
    legacy["source"] = "quick_note".into();
    temp.write("history.json", &serde_json::to_vec(&vec![legacy]).unwrap());
    let store = temp.store();
    assert_eq!(store.list().unwrap()[0].source, HistorySource::QuickNote);
    assert!(
        temp.0.join("history.json.migrated.bak").is_file(),
        "reading must not delete the legacy evidence"
    );
    store
        .append_with_retention(session("new", crate::timestamps::now_utc_text()), 0, None)
        .unwrap();
    let entries = store.list().unwrap();
    assert_eq!(entries.len(), 2);
    assert_eq!(entries[1].source, HistorySource::QuickNote);
    assert_eq!(entries[1].raw_transcript, "raw");
    let persisted = crate::store::document_json(&temp.0, "history.json").unwrap();
    assert_eq!(persisted[1]["source"], "quick_note");
}

#[test]
fn append_orders_caps_and_filters_retention() {
    let temp = Temp::new("cap");
    let store = temp.store();
    let old = crate::timestamps::utc_text(
        jiff::Timestamp::now() - jiff::SignedDuration::from_hours(30 * 24),
    );
    store
        .append_with_retention(session("old", old), 0, None)
        .unwrap();
    for index in 0..7 {
        store
            .append_with_retention(
                session(&format!("new-{index}"), crate::timestamps::now_utc_text()),
                7,
                Some(5),
            )
            .unwrap();
    }
    let sessions = store.list().unwrap();
    assert_eq!(sessions.len(), 5);
    assert_eq!(sessions[0].id, "new-6");
    assert!(sessions.iter().all(|session| session.id != "old"));
}

#[test]
fn retention_follows_the_injected_clock_instead_of_the_wall_clock() {
    let temp = Temp::new("clock");
    let store = temp.store();
    let fixed = crate::timestamps::parse_timestamp("2026-08-28T12:34:56+00:00").unwrap();
    store.attach_clock(Arc::new(crate::testing::FixedClock::new(
        fixed,
        jiff::tz::Offset::UTC.to_datetime(fixed).date(),
    )));

    store
        .append_with_retention(
            session("kept", crate::timestamps::utc_text(fixed)),
            30,
            Some(20),
        )
        .unwrap();
    assert_eq!(
        store.list().unwrap().len(),
        1,
        "a fresh entry is never stale"
    );
    assert_eq!(
        store.recent_within_minutes(5).unwrap().len(),
        1,
        "the polish context window reads the same clock"
    );

    let stale = crate::timestamps::utc_text(fixed - jiff::SignedDuration::from_hours(31 * 24));
    store
        .append_with_retention(session("stale", stale), 30, None)
        .unwrap();
    let ids: Vec<String> = store
        .list()
        .unwrap()
        .into_iter()
        .map(|entry| entry.id)
        .collect();
    assert_eq!(ids, vec!["kept".to_string()]);
}

#[test]
fn update_delete_clear_and_recent_queries_are_stable() {
    let temp = Temp::new("update");
    let store = temp.store();
    let mut entry = session("one", crate::timestamps::now_utc_text());
    store.append_with_retention(entry.clone(), 0, None).unwrap();
    assert_eq!(store.recent_within_minutes(5).unwrap(), vec![entry.clone()]);
    entry.final_text = "updated".into();
    assert!(store.update_entry(entry.clone()).unwrap());
    assert_eq!(store.list().unwrap(), vec![entry]);
    store.delete("one").unwrap();
    store.delete("missing").unwrap();
    assert!(store.list().unwrap().is_empty());
    store.clear().unwrap();
    assert!(store.recent_within_minutes(0).unwrap().is_empty());
}

#[test]
fn quick_notes_survive_ordinary_history_cap() {
    let temp = Temp::new("quick-note-cap");
    let store = temp.store();
    let mut note = session("quick", crate::timestamps::now_utc_text());
    note.source = HistorySource::QuickNote;
    store.append_with_retention(note, 1, Some(5)).unwrap();
    for index in 0..8 {
        store
            .append_with_retention(
                session(
                    &format!("ordinary-{index}"),
                    crate::timestamps::now_utc_text(),
                ),
                1,
                Some(5),
            )
            .unwrap();
    }
    let sessions = store.list().unwrap();
    assert!(sessions.iter().any(|entry| entry.id == "quick"));
    assert_eq!(
        sessions
            .iter()
            .filter(|entry| entry.source == HistorySource::Voice)
            .count(),
        5
    );
}

#[test]
fn clearing_ordinary_history_preserves_quick_notes() {
    let temp = Temp::new("quick-note-clear");
    let store = temp.store();
    store
        .append_with_retention(
            session("ordinary", crate::timestamps::now_utc_text()),
            0,
            None,
        )
        .unwrap();
    let mut note = session("quick", crate::timestamps::now_utc_text());
    note.source = HistorySource::QuickNote;
    store.append_with_retention(note, 0, None).unwrap();
    store.clear().unwrap();
    let entries = store.list().unwrap();
    assert_eq!(entries.len(), 1);
    assert_eq!(entries[0].id, "quick");
}

#[test]
fn upsert_preserves_an_existing_archived_audio_flag_when_update_omits_it() {
    let temp = Temp::new("audio-flag");
    let store = temp.store();
    let mut original = session("audio", crate::timestamps::now_utc_text());
    original.has_audio_recording = Some(true);
    store.append_with_retention(original, 0, None).unwrap();
    let mut replacement = session("audio", crate::timestamps::now_utc_text());
    replacement.has_audio_recording = None;
    store.upsert_with_retention(replacement, 0, None).unwrap();
    assert_eq!(store.list().unwrap()[0].has_audio_recording, Some(true));
}

#[test]
fn archive_history_references_stores_live_images_keeps_deleted_placeholders_and_cleans_up() {
    let root = std::env::temp_dir().join(format!(
        "openless-history-materials-test-{}",
        uuid::Uuid::new_v4().simple()
    ));
    let staging = root.join("staging");
    crate::fs_ops::create_dir_all(&staging).unwrap();
    let live_image = staging.join("copy1.png");
    crate::fs_ops::write(&live_image, b"\x89PNG\r\n\x1a\nfake-image").unwrap();
    let deleted_image = staging.join("copy2.png");
    let text_file = staging.join("copy3.txt");
    crate::fs_ops::write(&text_file, b"copied snippet").unwrap();

    let reference =
        |kind: ReferenceKind, sequence: u32, path: std::path::PathBuf, name: &str| Reference {
            kind,
            elapsed_ms: sequence as u64 * 100,
            sequence,
            path,
            source: "clipboard".into(),
            size: 18,
            name: name.into(),
            original_url: None,
            inline: None,
            transcript_chars: Some(4),
            original_only: false,
        };
    let mut refs = vec![
        reference(
            ReferenceKind::ClipboardImage,
            1,
            live_image.clone(),
            "Copied image 1",
        ),
        reference(ReferenceKind::ClipboardText, 2, text_file, "Copied text 2"),
        reference(
            ReferenceKind::ClipboardImage,
            3,
            deleted_image,
            "Copied image 3",
        ),
    ];
    refs[1].inline = Some("copied snippet".into());

    let data_dir = root.join("data");
    let session_id = uuid::Uuid::new_v4().to_string();
    let archived = archive_history_references(&data_dir, &session_id, &refs);
    assert_eq!(archived.len(), 3);
    assert_eq!(archived[0].kind, HistoryReferenceKind::Image);
    assert_eq!(archived[0].image_index, Some(1));
    assert_eq!(archived[0].stored_file.as_deref(), Some("image-1.png"));
    let stored_path = history_material_file_path(&data_dir, &session_id, "image-1.png").unwrap();
    assert!(stored_path.is_file());
    assert_eq!(archived[1].kind, HistoryReferenceKind::Text);
    assert_eq!(archived[1].text.as_deref(), Some("copied snippet"));
    assert_eq!(archived[2].kind, HistoryReferenceKind::Image);
    assert_eq!(archived[2].image_index, Some(2));
    assert_eq!(archived[2].stored_file, None);

    crate::fs_ops::remove_file(&live_image).unwrap();
    assert!(stored_path.is_file());

    let store = HistoryStore::at_data_dir(&data_dir);
    let mut entry = session(&session_id, crate::timestamps::now_utc_text());
    entry.references = archived;
    store.append_with_retention(entry, 0, None).unwrap();

    let updated = store
        .delete_reference_image(&session_id, 1)
        .unwrap()
        .expect("entry exists");
    assert_eq!(updated.references[0].image_index, Some(1));
    assert_eq!(updated.references[0].stored_file, None);
    assert!(!stored_path.exists());

    let _ = crate::fs_ops::remove_dir_all(&root);
}
