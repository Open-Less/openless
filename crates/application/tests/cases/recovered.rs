use super::*;
async fn reject_archive(lab: &Lab, app: &App, original: &str, polished: &str) -> SessionId {
    lab.reject_capture.store(true, SeqCst);
    *lab.outcome.lock().unwrap() = DeliveryOutcome::OutcomeUnknown;
    lab.answers
        .lock()
        .unwrap()
        .extend([Ok(original.to_owned()), Ok(polished.to_owned())]);
    let id = app.start().await;
    lab.capture.send(Ok(frame(0))).await;
    let stop = app.run(Dictation(DictationCommand::Stop(id))).await;
    assert!(matches!(stop, Err(OperationError::DeliveryUnknown)));
    assert!(lab.records.lock().unwrap().is_empty());
    assert!(lab.audio.lock().unwrap().is_empty());
    id
}

#[tokio::test]
async fn archive_failure_never_masks_an_uncertain_insertion() {
    let lab = Lab::new();
    let app = lab.client().await;
    let id = reject_archive(&lab, &app, "spoken", "Polished").await;
    assert!(
        matches!(app.view(SnapshotRequest::Dictation).await,Projection::Dictation(DictationState::DeliveryFinished{session,result:DeliveryOutcome::OutcomeUnknown}) if session==id)
    );
    assert_eq!(&*lab.delivered.lock().unwrap(), &["Polished"]);
    assert!(lab.clipboard.lock().unwrap().is_empty());
}

async fn notices(app: &App) -> Vec<UnsavedDictation> {
    let Projection::UnsavedDictations(rows) = app.view(SnapshotRequest::UnsavedDictations).await
    else {
        panic!()
    };
    rows
}
#[tokio::test]
async fn unsaved_recovery_is_private_expiring_and_never_replays_an_edit() {
    let lab = Lab::new();
    let app = lab.client().await;
    let first = reject_archive(&lab, &app, "first", "First").await;
    for _ in 0..3 {
        reject_archive(&lab, &app, "more", "More").await;
    }
    let id = reject_archive(&lab, &app, "last", "Last").await;
    let rows = notices(&app).await;
    assert_eq!(rows.len(), 4);
    assert!(rows.iter().all(|r| r.has_original
        && r.can_copy
        && r.remaining == Duration::from_secs(600)
        && r.reason == OperationError::History(HistoryError::Unavailable)));
    assert!(
        app.run(CopyUnsaved {
            session: first,
            original: false
        })
        .await
        .is_err()
    );
    assert!(lab.clipboard.lock().unwrap().is_empty());
    for original in [true, false] {
        app.done(CopyUnsaved {
            session: id,
            original,
        })
        .await;
    }
    lab.time.send_modify(|time| *time += 600_000_000_000);
    assert!(notices(&app).await.is_empty());
    assert!(
        app.run(CopyUnsaved {
            session: id,
            original: false
        })
        .await
        .is_err()
    );
    assert_eq!(&*lab.clipboard.lock().unwrap(), &["last", "Last"]);
    assert_eq!(lab.delivered.lock().unwrap().len(), 5);
}
#[tokio::test]
async fn confirmed_insert_warns_on_failed_archive_without_retaining_a_duplicate() {
    let lab = Lab::new();
    let app = lab.client().await;
    lab.reject_capture.store(true, SeqCst);
    let id = app.start().await;
    lab.capture.send(Ok(frame(0))).await;
    assert!(matches!(
        app.run(Dictation(DictationCommand::Stop(id))).await,
        Err(OperationError::History(HistoryError::Unavailable))
    ));
    let rows = notices(&app).await;
    assert_eq!(rows.len(), 1);
    assert!(!rows[0].can_copy);
    assert!(
        app.run(CopyUnsaved {
            session: id,
            original: false
        })
        .await
        .is_err()
    );
    assert!(lab.clipboard.lock().unwrap().is_empty());
    assert_eq!(lab.delivered.lock().unwrap().len(), 1);
}

#[tokio::test]
async fn clearing_history_discards_only_recoveries_present_at_successful_clear_request() {
    let lab = Lab::new();
    let app = lab.client().await;
    let old = reject_archive(&lab, &app, "prior", "Prior").await;
    let clear = |source| History(HistoryCommand::DeleteAll { source });
    app.done(clear(Some(RecordSource::QuickNote))).await;
    assert_eq!(notices(&app).await[0].session, old);
    lab.reject_history_search.store(true, SeqCst);
    assert!(app.run(clear(None)).await.is_err());
    lab.reject_history_search.store(false, SeqCst);
    assert_eq!(notices(&app).await[0].session, old);
    lab.history_delay.arm();
    let op = app.accept(clear(None)).await.unwrap();
    settle(|| lab.history_delay.entered.load(SeqCst)).await;
    let current = reject_archive(&lab, &app, "new", "New").await;
    lab.history_delay.resume.notify_one();
    op.result.await.unwrap();
    assert_eq!(
        notices(&app)
            .await
            .iter()
            .map(|n| n.session)
            .collect::<Vec<_>>(),
        vec![current]
    );
    assert!(
        app.run(CopyUnsaved {
            session: old,
            original: true
        })
        .await
        .is_err()
    );
    app.done(CopyUnsaved {
        session: current,
        original: true,
    })
    .await;
}
