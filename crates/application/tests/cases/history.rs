use super::*;

#[tokio::test]
async fn quick_note_playback_export_preview_and_filtered_deletion_preserve_other_records() {
    let lab = Lab::new();
    lab.settings.lock().unwrap().settings.capture.script = Script::Traditional;
    let app = lab.client().await;
    app.done(Dictation(DictationCommand::StartNote)).await;
    let Projection::Dictation(DictationState::Listening { session, .. }) =
        app.view(SnapshotRequest::Dictation).await
    else {
        panic!()
    };
    lab.capture.send(Ok(frame(0))).await;
    app.done(Dictation(DictationCommand::Stop(session))).await;
    assert!(lab.delivered.lock().unwrap().is_empty());
    let row = lab.records.lock().unwrap()[0].clone();
    assert_eq!(row.source, RecordSource::QuickNote);
    let recording = row.recording.unwrap();
    app.done(History(HistoryCommand::PlayFrom {
        recording,
        position_ms: 50,
    }))
    .await;
    assert_eq!(lab.played.lock().unwrap()[0].0.len(), 800);
    let OperationOutput::Recording(wav) = app
        .run(History(HistoryCommand::Export(recording)))
        .await
        .unwrap()
    else {
        panic!()
    };
    assert_eq!(&wav[..4], b"RIFF");
    assert_eq!(wav.len(), 44 + 3200);
    lab.answers
        .lock()
        .unwrap()
        .push_back(Ok("<think>draft</think>ferris 开会".into()));
    let draft = app
        .accept(History(HistoryCommand::Preview {
            record: row.id,
            expected_revision: row.revision,
            mode: ReprocessMode::Repolish {
                channel: ChannelId(2),
            },
            style: Some(StyleId(1)),
        }))
        .await
        .unwrap();
    assert!(
        matches!(draft.result.await,Ok(OperationOutput::Reprocessed(r)) if r.final_text=="Ferris 開會" && r.word_count==3)
    );
    assert_eq!(lab.records.lock().unwrap()[0], row);
    app.done(History(HistoryCommand::ApplyPreview(draft.id)))
        .await;
    assert!(
        app.run(History(HistoryCommand::ApplyPreview(draft.id)))
            .await
            .is_err()
    );
    assert_eq!(lab.records.lock().unwrap()[0].final_text, "Ferris 開會");
    let id = app.start().await;
    lab.capture.send(Ok(frame(0))).await;
    app.done(Dictation(DictationCommand::Stop(id))).await;
    let Projection::Report(stats) = app
        .view(SnapshotRequest::Report(TimeRange {
            start_inclusive: WallTimestamp(0),
            end_exclusive: WallTimestamp(10000),
        }))
        .await
    else {
        panic!()
    };
    assert_eq!(stats.applications["editor"].dictation_count, 1);
    assert!(!stats.providers.is_empty());
    app.done(History(HistoryCommand::DeleteAll {
        source: Some(RecordSource::QuickNote),
    }))
    .await;
    let remaining = lab.records.lock().unwrap().clone();
    assert_eq!(remaining.len(), 1);
    assert_eq!(remaining[0].source, RecordSource::Dictation);
    app.done(History(HistoryCommand::DeleteBatch(vec![(
        remaining[0].id,
        remaining[0].revision,
    )])))
    .await;
    assert!(lab.audio.lock().unwrap().is_empty());
    app.done(History(HistoryCommand::ClearUsage)).await;
    assert!(lab.usage.lock().unwrap().is_empty());
}

async fn capture_note(lab: &Lab, app: &App) -> DictationRecord {
    app.done(Dictation(DictationCommand::StartNote)).await;
    let Projection::Dictation(DictationState::Listening { session, .. }) =
        app.view(SnapshotRequest::Dictation).await
    else {
        panic!()
    };
    lab.capture.send(Ok(frame(0))).await;
    app.done(Dictation(DictationCommand::Stop(session))).await;
    lab.records.lock().unwrap().last().unwrap().clone()
}
#[tokio::test]
async fn quick_notes_own_audio_and_survive_mixed_history_clear_and_count_limits() {
    let lab = Lab::new();
    {
        let mut prefs = lab.settings.lock().unwrap();
        prefs.settings.desktop.history_limit = Some(5);
        prefs.settings.desktop.audio_limit = Some(1);
    }
    lab.retention.lock().unwrap().retention = RecordingRetention::Disabled;
    let app = lab.client().await;
    let note = capture_note(&lab, &app).await;
    assert_eq!(note.delivery, None);
    assert_eq!(note.application, None);
    let audio = note.recording.unwrap();
    app.done(History(HistoryCommand::SetRetention {
        expected_revision: Revision(1),
        retention: RecordingRetention::KeepIndefinitely,
    }))
    .await;
    for _ in 0..6 {
        let id = app.start().await;
        lab.capture.send(Ok(frame(0))).await;
        app.done(Dictation(DictationCommand::Stop(id))).await;
    }
    let query = |source| {
        SnapshotRequest::Records(HistoryQuery {
            source,
            text: None,
            time: None,
            channel: None,
            page: page(),
        })
    };
    let Projection::Records(all) = app.view(query(None)).await else {
        panic!()
    };
    assert_eq!(all.items.len(), 6);
    assert!(all.items.contains(&note));
    assert_eq!(lab.audio.lock().unwrap().len(), 2);
    let ordinary = &all.items[0];
    app.done(History(HistoryCommand::DeleteBatch(vec![
        (note.id, note.revision),
        (ordinary.id, ordinary.revision),
    ])))
    .await;
    assert_eq!(lab.records.lock().unwrap().len(), 5);
    app.done(History(HistoryCommand::DeleteAll { source: None }))
        .await;
    let Projection::Records(notes) = app.view(query(Some(RecordSource::QuickNote))).await else {
        panic!()
    };
    assert_eq!(notes.items.as_slice(), std::slice::from_ref(&note));
    assert_eq!(lab.records.lock().unwrap().len(), 1);
    app.done(History(HistoryCommand::SetRetention {
        expected_revision: Revision(2),
        retention: RecordingRetention::Disabled,
    }))
    .await;
    app.done(History(HistoryCommand::Play(audio))).await;
    assert!(!lab.played.lock().unwrap().is_empty());
    app.done(History(HistoryCommand::Delete {
        record: note.id,
        expected_revision: note.revision,
    }))
    .await;
    assert!(lab.audio.lock().unwrap().is_empty());
}
#[tokio::test]
async fn history_clear_preserves_a_note_and_ordinary_writes_preserve_ask_budget() {
    let lab = Lab::new();
    lab.settings.lock().unwrap().settings.desktop.history_limit = Some(5);
    let app = lab.client().await;
    let note = capture_note(&lab, &app).await;
    {
        let mut rows = lab.records.lock().unwrap();
        for n in 0..5 {
            let mut ask = note.clone();
            ask.id = RecordId(100 + n);
            ask.recording = None;
            ask.source = RecordSource::Qa;
            rows.push(ask);
        }
    }
    let id = app.start().await;
    lab.capture.send(Ok(frame(0))).await;
    app.done(Dictation(DictationCommand::Stop(id))).await;
    assert_eq!(
        lab.records
            .lock()
            .unwrap()
            .iter()
            .filter(|r| r.source == RecordSource::Qa)
            .count(),
        5
    );
    app.done(History(HistoryCommand::DeleteAll { source: None }))
        .await;
    assert_eq!(&*lab.records.lock().unwrap(), &[note]);
}

#[tokio::test]
async fn batch_actions_cannot_infer_permission_to_delete_note_or_unknown_source() {
    let lab = Lab::new();
    let app = lab.client().await;
    let note = capture_note(&lab, &app).await;
    let mut future = note.clone();
    future.id = RecordId(9000);
    future.recording = None;
    future.source = RecordSource::Dictation;
    future.pipeline.original_source = Some("future".into());
    lab.records.lock().unwrap().push(future.clone());
    app.done(History(HistoryCommand::DeleteBatch(vec![
        (note.id, note.revision),
        (future.id, future.revision),
    ])))
    .await;
    app.done(History(HistoryCommand::DeleteAll { source: None }))
        .await;
    assert_eq!(&*lab.records.lock().unwrap(), &[note, future]);
}

#[tokio::test]
async fn local_archive_count_excludes_expired_activity_and_tracks_clear() {
    let lab = Lab::new();
    lab.expired_activity.store(499, SeqCst);
    let app = lab.client().await;
    let id = app.start().await;
    lab.capture.send(Ok(frame(0))).await;
    app.done(Dictation(DictationCommand::Stop(id))).await;
    let Projection::Activity(days) = app
        .view(SnapshotRequest::Activity(vec![TimeRange {
            start_inclusive: WallTimestamp(0),
            end_exclusive: WallTimestamp(6000),
        }]))
        .await
    else {
        panic!()
    };
    assert_eq!(days[0].dictation_count, 500);
    assert!(matches!(
        app.view(SnapshotRequest::Overview).await,
        Projection::Overview { total: 1, .. }
    ));
    app.done(History(HistoryCommand::DeleteAll { source: None }))
        .await;
    assert!(matches!(
        app.view(SnapshotRequest::Overview).await,
        Projection::Overview { total: 0, .. }
    ));
}
