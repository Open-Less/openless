use super::*;

#[test]
fn history_matches_include_references_and_keep_selected_originals_in_record_order() {
    use crate::history::record::{search, selected_originals, HistoryScope};
    let mut note = history_session("note");
    note.source = HistorySource::QuickNote;
    note.raw_transcript = String::new();
    note.asr_transcript = Some(" Note ASR ".into());
    let mut voice = history_session("voice");
    voice.raw_transcript = " Speaker \n".into();
    voice.references.push(
        serde_json::from_value(serde_json::json!({
            "kind": "link", "url": "https://EXAMPLE.org", "sequence": 1
        }))
        .unwrap(),
    );
    let records = vec![voice, note];
    let matches = search(&records, " example.ORG ", HistoryScope::All);
    assert_eq!(matches.indexes, [0]);
    assert!(matches.can_clear);
    let notes = search(&records, "NOTE asr", HistoryScope::QuickNotes);
    assert_eq!(notes.indexes, [1]);
    assert!(!search(&records[1..], "", HistoryScope::QuickNotes).can_clear);
    let ids = ["note".into(), "voice".into()].into_iter().collect();
    assert_eq!(
        selected_originals(&records, &[0, 1], &ids).collect::<Vec<_>>(),
        [" Speaker \n", " Note ASR "]
    );
}

#[test]
fn unconfirmed_writes_never_claim_a_success_even_for_legacy_records() {
    use crate::history::record::HistoryIssue;
    let mut row = history_session("entry");
    assert_eq!(
        row.confirmed_delivery(),
        Some(crate::HistoryInsertStatus::Inserted)
    );
    row.error_code = Some("selectionPolishWriteUnconfirmed".into());
    assert_eq!(row.confirmed_delivery(), None);
    assert_eq!(
        row.issues().collect::<Vec<_>>(),
        [HistoryIssue::PasteUnconfirmed]
    );
    row.insert_status = crate::HistoryInsertStatus::PasteSent;
    row.error_code = Some("polishFailed".into());
    assert_eq!(
        row.issues().collect::<Vec<_>>(),
        [
            HistoryIssue::PasteUnconfirmed,
            HistoryIssue::PolishFailed { has_fallback: true }
        ]
    );
}

#[test]
fn repolish_requires_a_readable_source_and_an_enabled_style() {
    use crate::history::record::preferred_style;
    let mut row = history_session("entry");
    let mut a = crate::builtin_intent_pack();
    a.id = "a".into();
    a.enabled = false;
    let mut b = a.clone();
    b.id = "b".into();
    b.enabled = true;
    let mut c = b.clone();
    c.id = "c".into();
    let styles = [a, b, c];
    assert_eq!(preferred_style(Some("c"), "b", &styles).unwrap().id, "c");
    assert_eq!(preferred_style(Some("a"), "c", &styles).unwrap().id, "c");
    assert_eq!(preferred_style(None, "missing", &styles).unwrap().id, "b");
    assert!(row.prepare_repolish("a", &styles).is_none());
    row.raw_transcript.clear();
    assert!(row.prepare_repolish("b", &styles).is_none());
    row.asr_transcript = Some("from ASR ".into());
    let (request, style) = row.prepare_repolish("c", &styles).unwrap();
    assert_eq!(request.raw_text, "from ASR ");
    assert_eq!(request.style_pack_id.as_deref(), Some("c"));
    assert_eq!(style.unwrap().id, "c");
}

#[test]
fn stale_history_attachment_cannot_open_or_remove_its_replacement() {
    let (core, _) = backend();
    let id = SessionId::new().to_string();
    let mut row = history_session(&id);
    let folder = crate::history::history_materials_session_dir(core.data_dir(), &id).unwrap();
    crate::fs_ops::create_dir_all(&folder).unwrap();
    let old = folder.join("image-1.png");
    let new = folder.join("image-2.png");
    crate::fs_ops::write(&old, b"old").unwrap();
    crate::fs_ops::write(&new, b"new").unwrap();
    let first: crate::HistoryReference = serde_json::from_value(serde_json::json!({
        "sequence": 1, "kind": "image", "imageIndex": 1, "storedFile": "image-1.png"
    }))
    .unwrap();
    row.references.push(first.clone());
    assert!(row.has_stored_materials());
    core.append_history(row.clone(), 0, None).unwrap();
    assert!(core
        .available_history_materials(&id, &row.references)
        .contains(&(id.clone(), 1)));
    assert_eq!(
        core.history_material_for_preview(&id, &first).unwrap(),
        Some(old.clone())
    );

    let second = crate::HistoryReference {
        stored_file: Some("image-2.png".into()),
        ..first.clone()
    };
    row.references[0] = second.clone();
    assert!(core.update_history_entry(row).unwrap());
    assert!(crate::fs_ops::read(&old).is_ok());
    assert!(core
        .history_material_for_preview(&id, &first)
        .unwrap()
        .is_none());
    assert_eq!(
        core.delete_matching_history_image(&id, &first)
            .unwrap_err()
            .code,
        BackendErrorCode::Busy
    );
    assert_eq!(
        core.history_material_for_preview(&id, &second).unwrap(),
        Some(new.clone())
    );
    core.delete_matching_history_image(&id, &second).unwrap();
    assert!(!core
        .read_history_entry(&id)
        .unwrap()
        .unwrap()
        .has_stored_materials());
    assert!(crate::fs_ops::read(&new).is_err());
    assert!(crate::fs_ops::read(&old).is_ok());
    assert!(core
        .history_material_for_preview(&id, &second)
        .unwrap()
        .is_none());
}

#[test]
fn recording_export_and_playback_use_the_same_session_archive() {
    let (core, _) = backend();
    let id = SessionId::new().to_string();
    let folder = core.data_dir().join("quick-notes/recordings");
    crate::fs_ops::create_dir_all(&folder).unwrap();
    let source = folder.join(format!("{id}.wav"));
    crate::fs_ops::write(&source, [9; 128]).unwrap();
    let destination = core.data_dir().join("export.wav");
    assert_eq!(core.recording_for_playback(&id).unwrap(), source);
    core.export_history_audio(&id, &destination).unwrap();
    assert_eq!(crate::fs_ops::read(destination).unwrap(), [9; 128]);
    assert!(core.export_history_audio(&id, &source).is_err());
    assert!(core.recording_for_playback("../escape").is_err());
}
