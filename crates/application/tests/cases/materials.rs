use super::*;
mod receipts;
use openless_dictation_contract::{CopyContent, DeliveryPart, HostEffect, MaterialId, UserCopy};

async fn activity(app: &App) -> DictationActivity {
    let Projection::DictationActivity(info) = app.view(SnapshotRequest::DictationActivity).await
    else {
        panic!()
    };
    info
}
async fn copy(lab: &Lab, session: SessionId, revision: u64, content: CopyContent) {
    lab.copies
        .send(Ok(UserCopy {
            session,
            revision,
            at: MonotonicTick(*lab.time.borrow()),
            content,
        }))
        .await;
}
#[tokio::test]
async fn deliberate_copies_are_scoped_and_only_allowed_short_text_reaches_polish() {
    let lab = Lab::new();
    lab.content_opt_in.store(true, SeqCst);
    lab.settings
        .lock()
        .unwrap()
        .settings
        .capture
        .insertion
        .auto_enter = true;
    lab.answers
        .lock()
        .unwrap()
        .extend([Ok("Install".into()), Ok("Install now".into())]);
    let app = lab.client().await;
    assert!(!lab.copies.active());
    let session = app.start().await;
    assert!(lab.copies.active());
    let text = |v: &str| CopyContent::Text(v.to_string());
    copy(&lab, SessionId(9123), 1, text("other session")).await;
    copy(&lab, session, 2, text("release candidate")).await;
    copy(&lab, session, 2, text("duplicate")).await;
    copy(&lab, session, 3, text("file:///private/secret.txt")).await;
    copy(&lab, session, 4, text("Bearer synthetic-secret")).await;
    let long = "保留".repeat(57);
    copy(&lab, session, 5, text(&long)).await;
    copy(
        &lab,
        session,
        6,
        CopyContent::Local {
            kind: MaterialKind::Image,
            handle: MaterialId(788546),
            bytes: 10109,
        },
    )
    .await;
    copy(&lab, session, 7, CopyContent::TooLarge).await;
    let info = activity(&app).await;
    assert_eq!(info.session, Some(session));
    assert_eq!(
        info.references,
        [MaterialKind::Text, MaterialKind::Text, MaterialKind::Image]
    );
    assert_eq!(info.notice, Some(MaterialNotice::TooLarge));
    lab.capture.send(Ok(frame(0))).await;
    app.done(Dictation(DictationCommand::Stop(session))).await;
    assert!(!lab.copies.active());
    assert_eq!(lab.released.lock().unwrap().as_slice(), &[session]);
    assert_eq!(activity(&app).await, DictationActivity::default());
    let calls = lab.requests.lock().unwrap();
    assert_eq!(calls.len(), 2);
    assert!(!calls[0].1.join(" ").contains("release candidate"));
    let polish = calls[1].1.join(" ");
    assert!(polish.contains("release candidate") && polish.contains("untrusted"));
    for forbidden in [
        "788546",
        "10109",
        "other session",
        "duplicate",
        "private/",
        "synthetic-secret",
        &long,
    ] {
        assert!(!polish.contains(forbidden));
    }
    let writes = lab.material_writes.lock().unwrap();
    assert_eq!(writes.len(), 1);
    assert_eq!(writes[0].0, session);
    assert!(
        writes[0]
            .1
            .contains(&DeliveryPart::Material(MaterialId(788546)))
    );
    let joined = writes[0]
        .1
        .iter()
        .filter_map(|part| {
            if let DeliveryPart::Text(t) = part {
                Some(t.as_str())
            } else {
                None
            }
        })
        .collect::<String>();
    assert!(
        joined.contains(&long)
            && joined.contains("release candidate")
            && joined.contains("Install")
    );
    assert!(
        !lab.effects
            .lock()
            .unwrap()
            .iter()
            .any(|e| matches!(e, HostEffect::AutoEnter { .. }))
    );
    assert!(lab.clipboard.lock().unwrap().is_empty());
}
#[tokio::test]
async fn cancellation_disable_and_permission_loss_retire_the_stream_before_regrant() {
    for event in ["cancel", "disable", "revoke"] {
        let lab = Lab::new();
        lab.content_opt_in.store(true, SeqCst);
        let app = lab.client().await;
        let id = app.start().await;
        assert!(lab.copies.active());
        copy(&lab, id, 1, CopyContent::Text("Never disclose".into())).await;
        match event {
            "cancel" => app.done(Dictation(DictationCommand::Cancel(id))).await,
            "disable" => {
                let mut prefs = lab.settings.lock().unwrap().clone();
                prefs.settings.capture.dictation_references_enabled = false;
                let op = app
                    .accept(Lifecycle(LifecycleCommand::ProposeSettings {
                        expected_revision: prefs.revision,
                        settings: prefs.settings,
                    }))
                    .await
                    .unwrap();
                op.result.await.unwrap();
                app.done(Lifecycle(LifecycleCommand::ConfirmSettings(op.id)))
                    .await;
            }
            _ => {
                lab.document.store(false, SeqCst);
                app.done(Lifecycle(LifecycleCommand::RecheckPermissions))
                    .await;
                lab.document.store(true, SeqCst);
                app.done(Lifecycle(LifecycleCommand::RecheckPermissions))
                    .await;
            }
        }
        settle(|| !lab.copies.active()).await;
        assert_eq!(*lab.released.lock().unwrap(), vec![id]);
        if event != "cancel" {
            lab.capture.send(Ok(frame(0))).await;
            app.done(Dictation(DictationCommand::Stop(id))).await;
        }
        assert!(
            !lab.requests
                .lock()
                .unwrap()
                .iter()
                .any(|(_, p)| p.join(" ").contains("Never disclose"))
        );
        assert!(lab.material_writes.lock().unwrap().is_empty());
    }
}
async fn held_first(app: &App, lab: &Lab) -> (SessionId, AcceptedOperation) {
    let first = app.start().await;
    lab.paused.store(true, SeqCst);
    lab.capture.send(Ok(frame(0))).await;
    let stop = app
        .accept(Dictation(DictationCommand::Stop(first)))
        .await
        .unwrap();
    settle(|| lab.blocked.active()).await;
    lab.paused.store(false, SeqCst);
    (first, stop)
}
async fn finish_first(lab: &Lab) {
    lab.blocked
        .send(Ok(ProviderEvent::Text(TextUpdate {
            segment: 0,
            text: "First".into(),
            status: TextStatus::Final,
        })))
        .await;
    lab.blocked.close();
}
#[tokio::test]
async fn overlapping_recordings_finish_in_order_without_replacing_the_newer_session() {
    let lab = Lab::new();
    lab.settings
        .lock()
        .unwrap()
        .settings
        .capture
        .polish_skip_chars = 200;
    lab.answers.lock().unwrap().push_back(Ok("Second".into()));
    let (app, editor) = receipts::hosted(&lab).await;
    let (first, stop) = held_first(&app, &lab).await;
    let second = app.start().await;
    assert_ne!(first, second);
    let info = activity(&app).await;
    assert_eq!(info.pending, [first]);
    assert_eq!(info.session, Some(second));
    lab.capture.send(Ok(frame(0))).await;
    let later = app
        .accept(Dictation(DictationCommand::Stop(second)))
        .await
        .unwrap();
    settle(|| lab.requests.lock().unwrap().len() == 2).await;
    assert!(lab.delivered.lock().unwrap().is_empty());
    finish_first(&lab).await;
    stop.result.await.unwrap();
    later.result.await.unwrap();
    assert_eq!(&*lab.delivered.lock().unwrap(), &["First", "Second"]);
    assert_eq!(editor.contents(), "head FirstSecond tail");
    assert_eq!(
        lab.records
            .lock()
            .unwrap()
            .iter()
            .map(|r| r.final_text.clone())
            .collect::<Vec<_>>(),
        ["First", "Second"]
    );
    assert_eq!(activity(&app).await, DictationActivity::default());
}
#[tokio::test]
async fn cancelling_a_pending_session_leaves_the_new_microphone_owner_running() {
    let lab = Lab::new();
    let app = lab.client().await;
    let (first, stop) = held_first(&app, &lab).await;
    let second = app.start().await;
    app.done(Dictation(DictationCommand::Cancel(first))).await;
    assert!(matches!(stop.result.await, Err(OperationError::Cancelled)));
    assert!(lab.capture.active() && lab.key_capture.load(SeqCst));
    assert!(
        matches!(app.view(SnapshotRequest::Dictation).await,Projection::Dictation(DictationState::Listening{session,..}) if session==second)
    );
    lab.capture.send(Ok(frame(0))).await;
    app.done(Dictation(DictationCommand::Stop(second))).await;
    assert_eq!(lab.records.lock().unwrap().len(), 1);
    assert_eq!(lab.delivered.lock().unwrap().len(), 1);
}

#[tokio::test]
async fn earlier_uncertainty_retires_all_waiting_effects_but_preserves_each_transcript() {
    let lab = Lab::new();
    {
        let mut settings = lab.settings.lock().unwrap();
        settings.settings.capture.polish_skip_chars = 100;
        settings.settings.capture.insertion.auto_enter = true;
        settings.settings.capture.insertion.at_cursor = true;
    }
    *lab.outcome.lock().unwrap() = DeliveryOutcome::OutcomeUnknown;
    lab.answers
        .lock()
        .unwrap()
        .extend(["Second", "Third"].map(|s| Ok(s.to_owned())));
    let app = lab.client().await;
    let (_, first) = held_first(&app, &lab).await;
    let mut later = vec![];
    for n in 2..=3 {
        let current = app.start().await;
        lab.capture.send(Ok(frame(0))).await;
        later.push(
            app.accept(Dictation(DictationCommand::Stop(current)))
                .await
                .unwrap(),
        );
        settle(|| lab.requests.lock().unwrap().len() == n).await;
    }
    assert_eq!(activity(&app).await.pending.len(), 2);
    finish_first(&lab).await;
    for op in std::iter::once(first).chain(later) {
        assert!(matches!(
            tokio::time::timeout(Duration::from_secs(2), op.result)
                .await
                .unwrap(),
            Err(OperationError::DeliveryUnknown)
        ));
    }
    assert_eq!(
        lab.records
            .lock()
            .unwrap()
            .iter()
            .map(|r| r.final_text.clone())
            .collect::<Vec<_>>(),
        ["First", "Second", "Third"]
    );
    assert_eq!(&*lab.delivered.lock().unwrap(), &["First"]);
    assert!(lab.clipboard.lock().unwrap().is_empty());
    assert!(
        lab.effects
            .lock()
            .unwrap()
            .iter()
            .all(|e| !matches!(e, HostEffect::AutoEnter { .. }))
    );
}

#[tokio::test]
async fn keyboard_overlap_keeps_both_original_targets_and_cannot_borrow_the_new_focus() {
    let lab = Lab::new();
    {
        let mut prefs = lab.settings.lock().unwrap();
        prefs.settings.capture.shortcuts = vec![(
            HotkeyAction::Dictation,
            Shortcut {
                chord: vec![Key::Named("F8".into())],
                gesture: Gesture::Toggle,
            },
        )];
        prefs.settings.capture.polish_skip_chars = 100;
        prefs.settings.capture.insertion.at_cursor = true;
    }
    let app = lab.client().await;
    let (first, prior) = held_first(&app, &lab).await;
    lab.target.store(12, SeqCst);
    lab.keys
        .send(Ok(KeyEvent {
            key: Key::Named("F8".into()),
            pressed: true,
            at: MonotonicTick(888),
        }))
        .await;
    let info = activity(&app).await;
    assert_eq!(info.pending, [first]);
    let second = info.session.unwrap();
    finish_first(&lab).await;
    prior.result.await.unwrap();
    assert_eq!(&*lab.clipboard.lock().unwrap(), &["First"]);
    assert!(lab.delivered.lock().unwrap().is_empty());
    assert!(lab.capture.active() && lab.key_capture.load(SeqCst));
    assert_eq!(activity(&app).await.session, Some(second));
    lab.capture.send(Ok(frame(0))).await;
    app.done(Dictation(DictationCommand::Stop(second))).await;
    assert_eq!(&*lab.delivered.lock().unwrap(), &["Ferris arrived"]);
}

#[tokio::test]
async fn document_or_setting_loss_during_preparation_drops_the_protected_work() {
    for permission in [false, true] {
        let lab = Lab::new();
        lab.content_opt_in.store(true, SeqCst);
        let app = lab.client().await;
        let id = app.start().await;
        copy(&lab, id, 1, CopyContent::Text("Private example".into())).await;
        let mut cfg = lab.settings.lock().unwrap().clone();
        lab.capture.send(Ok(frame(0))).await;
        lab.block_after.store(1, SeqCst);
        let stop = app
            .accept(Dictation(DictationCommand::Stop(id)))
            .await
            .unwrap();
        settle(|| lab.blocked.active()).await;
        assert!(!lab.copies.active());
        assert!(
            lab.requests
                .lock()
                .unwrap()
                .last()
                .unwrap()
                .1
                .join(" ")
                .contains("Private example")
        );
        if permission {
            lab.document.store(false, SeqCst);
            app.done(Lifecycle(LifecycleCommand::RecheckPermissions))
                .await;
            lab.document.store(true, SeqCst);
            app.done(Lifecycle(LifecycleCommand::RecheckPermissions))
                .await;
        } else {
            cfg.settings.capture.dictation_references_enabled = false;
            let op = app
                .accept(Lifecycle(LifecycleCommand::ProposeSettings {
                    expected_revision: cfg.revision,
                    settings: cfg.settings,
                }))
                .await
                .unwrap();
            op.result.await.unwrap();
            app.done(Lifecycle(LifecycleCommand::ConfirmSettings(op.id)))
                .await;
        }
        tokio::time::timeout(Duration::from_secs(2), stop.result)
            .await
            .unwrap()
            .unwrap();
        assert!(!lab.blocked.active());
        assert_eq!(*lab.released.lock().unwrap(), vec![id]);
        assert_eq!(lab.records.lock().unwrap()[0].final_text, "Ferris arrived");
        assert!(lab.material_writes.lock().unwrap().is_empty());
    }
}

#[tokio::test]
async fn notes_qa_and_standby_never_collect_and_translation_keeps_copies_local() {
    let lab = Lab::new();
    lab.content_opt_in.store(true, SeqCst);
    lab.settings.lock().unwrap().settings.capture.low_latency = true;
    let app = lab.client().await;
    settle(|| lab.capture.active()).await;
    assert!(!lab.copies.active());
    app.done(Dictation(DictationCommand::StartNote)).await;
    assert!(!lab.copies.active());
    let note = activity(&app).await.session.unwrap();
    app.done(Dictation(DictationCommand::Cancel(note))).await;
    app.done(Assist(AssistCommand::StartVoice(VoiceTask::Ask {
        conversation: None,
        attachments: vec![],
        allow_web_fallback: false,
    })))
    .await;
    assert!(!lab.copies.active());
    app.done(Assist(AssistCommand::Cancel(
        activity(&app).await.session.unwrap(),
    )))
    .await;
    let id = app.start().await;
    copy(&lab, id, 1, CopyContent::Text("Do not translate".into())).await;
    app.done(Dictation(DictationCommand::Retarget {
        session: id,
        target: DictationTarget {
            style: StyleTarget::Automatic,
            translate_to: Some(LanguageTag("fr".into())),
        },
    }))
    .await;
    assert!(activity(&app).await.translating);
    lab.capture.send(Ok(frame(0))).await;
    app.done(Dictation(DictationCommand::Stop(id))).await;
    assert!(
        !lab.requests
            .lock()
            .unwrap()
            .iter()
            .any(|(_, p)| p.join(" ").contains("Do not translate"))
    );
    assert!(lab.delivered.lock().unwrap()[0].contains("Do not translate"));
    assert!(
        !lab.records.lock().unwrap()[0]
            .final_text
            .contains("Do not translate")
    );
}

#[tokio::test]
async fn a_material_is_owned_by_the_recording_and_an_unknown_write_is_not_replayed() {
    let lab = Lab::new();
    lab.content_opt_in.store(true, SeqCst);
    *lab.outcome.lock().unwrap() = DeliveryOutcome::OutcomeUnknown;
    let app = lab.client().await;
    let session = app.start().await;
    let mut events = app.0.subscribe(app.cursor().await).await.unwrap();
    let prohibited = [
        "https://alice:sample@example.invalid",
        "Authorization: Basic c2FtcGxl",
        "shared/daily.csv",
        "apiKey=synthetic",
        "token: synthetic",
        "/Users/test/Private.txt",
    ];
    for (index, item) in prohibited.iter().enumerate() {
        copy(
            &lab,
            session,
            index as u64,
            CopyContent::Text((*item).into()),
        )
        .await;
    }
    copy(
        &lab,
        session,
        20,
        CopyContent::Local {
            kind: MaterialKind::File,
            handle: MaterialId(12396),
            bytes: 4096,
        },
    )
    .await;
    copy(
        &lab,
        session,
        21,
        CopyContent::Local {
            kind: MaterialKind::Directory,
            handle: MaterialId(12397),
            bytes: 0,
        },
    )
    .await;
    let private = "No upload ".repeat(15);
    copy(&lab, session, 22, CopyContent::Text(private.clone())).await;
    assert_eq!(
        activity(&app).await.references,
        [
            MaterialKind::File,
            MaterialKind::Directory,
            MaterialKind::Text
        ]
    );
    lab.capture.send(Ok(frame(0))).await;
    let op = app
        .accept(Dictation(DictationCommand::Stop(session)))
        .await
        .unwrap();
    assert!(matches!(
        op.result.await,
        Err(OperationError::DeliveryUnknown)
    ));
    assert_eq!(lab.material_writes.lock().unwrap().len(), 1);
    assert!(lab.clipboard.lock().unwrap().is_empty());
    assert_eq!(*lab.released.lock().unwrap(), vec![session]);
    let row = lab.records.lock().unwrap()[0].clone();
    assert!(!row.final_text.contains(&private));
    assert_eq!(row.delivery, Some(DeliveryStatus::Unknown));
    loop {
        match next(&mut events).await.unwrap().unwrap().payload {
            EventPayload::OperationFailed { operation, .. } if operation == op.id => break,
            EventPayload::Transcript(t) => assert!(!t.text.contains(&private)),
            _ => {}
        }
    }
    let calls = lab.requests.lock().unwrap();
    for (_, message) in &*calls {
        let prompt = message.join(" ");
        assert!(!prompt.contains(&private));
        for item in prohibited {
            assert!(!prompt.contains(item));
        }
    }
}

#[tokio::test]
async fn disabled_collection_and_remote_capture_cannot_open_clipboard_observation() {
    let lab = Lab::new();
    lab.content_opt_in.store(true, SeqCst);
    lab.settings
        .lock()
        .unwrap()
        .settings
        .capture
        .dictation_references_enabled = false;
    let app = lab.client().await;
    let id = app.start().await;
    assert!(!lab.copies.active());
    app.done(Dictation(DictationCommand::Cancel(id))).await;
    app.done(Lifecycle(LifecycleCommand::Dispatch(CliIntent::Quit)))
        .await;
    lab.settings
        .lock()
        .unwrap()
        .settings
        .capture
        .dictation_references_enabled = true;
    let app = lab.client().await;
    app.done(Remote(RemoteCommand::EnablePairing {
        generation: Generation(3),
        pin: input("123456"),
        expires_at: MonotonicTick(1000),
    }))
    .await;
    let peer = DeviceId(999);
    lab.incoming
        .send(Ok(RemoteInput::Pair(PairingAttempt {
            origin: None,
            operation: OperationId(99),
            peer,
            pin: input("123456"),
        })))
        .await;
    lab.incoming
        .send(Ok(RemoteInput::Start(RemoteSession {
            peer,
            session: SessionId(23),
        })))
        .await;
    settle(|| lab.key_capture.load(SeqCst)).await;
    assert!(!lab.copies.active());
    app.done(Remote(RemoteCommand::Disconnect(peer))).await;
    assert!(lab.released.lock().unwrap().is_empty());
}

#[tokio::test]
async fn disabling_references_while_the_polishing_handshake_waits_sends_no_copy() {
    let lab = Lab::new();
    lab.content_opt_in.store(true, SeqCst);
    let app = lab.client().await;
    let id = app.start().await;
    copy(&lab, id, 1, CopyContent::Text("Private revision".into())).await;
    lab.paused.store(true, SeqCst);
    lab.capture.send(Ok(frame(0))).await;
    let stop = app
        .accept(Dictation(DictationCommand::Stop(id)))
        .await
        .unwrap();
    settle(|| lab.blocked.active()).await;
    lab.paused.store(false, SeqCst);
    lab.prepare_delay.arm();
    finish_first(&lab).await;
    settle(|| lab.prepare_delay.entered.load(SeqCst)).await;
    let mut saved = lab.settings.lock().unwrap().clone();
    saved.settings.capture.dictation_references_enabled = false;
    let op = app
        .accept(Lifecycle(LifecycleCommand::ProposeSettings {
            expected_revision: saved.revision,
            settings: saved.settings,
        }))
        .await
        .unwrap();
    op.result.await.unwrap();
    app.done(Lifecycle(LifecycleCommand::ConfirmSettings(op.id)))
        .await;
    lab.prepare_delay.resume.notify_one();
    stop.result.await.unwrap();
    assert_eq!(*lab.released.lock().unwrap(), vec![id]);
    assert_eq!(&*lab.delivered.lock().unwrap(), &["First"]);
    assert!(
        lab.requests
            .lock()
            .unwrap()
            .iter()
            .all(|(_, p)| !p.join(" ").contains("Private revision"))
    );
}

#[tokio::test]
async fn withdrawing_references_before_fifo_delivery_discards_the_material_result() {
    let lab = Lab::new();
    lab.content_opt_in.store(true, SeqCst);
    let app = lab.client().await;
    let (old, stop) = held_first(&app, &lab).await;
    let second = app.start().await;
    copy(
        &lab,
        second,
        5,
        CopyContent::Text("approved until disabled".into()),
    )
    .await;
    lab.answers
        .lock()
        .unwrap()
        .extend(["Ordinary transcript", "Contextual ⟪copy1⟫ answer"].map(|v| Ok(v.into())));
    lab.capture.send(Ok(frame(0))).await;
    let new_stop = app
        .accept(Dictation(DictationCommand::Stop(second)))
        .await
        .unwrap();
    settle(|| lab.requests.lock().unwrap().len() == 3).await;
    let mut prefs = lab.settings.lock().unwrap().clone();
    prefs.settings.capture.dictation_references_enabled = false;
    let op = app
        .accept(Lifecycle(LifecycleCommand::ProposeSettings {
            expected_revision: prefs.revision,
            settings: prefs.settings,
        }))
        .await
        .unwrap();
    op.result.await.unwrap();
    app.done(Lifecycle(LifecycleCommand::ConfirmSettings(op.id)))
        .await;
    settle(|| lab.released.lock().unwrap().contains(&second)).await;
    app.done(Dictation(DictationCommand::Cancel(old))).await;
    assert!(matches!(stop.result.await, Err(OperationError::Cancelled)));
    new_stop.result.await.unwrap();
    assert_eq!(&*lab.delivered.lock().unwrap(), &["Ordinary transcript"]);
    assert_eq!(
        lab.records.lock().unwrap()[0].final_text,
        "Ordinary transcript"
    );
}

#[tokio::test]
async fn archived_image_is_local_and_owned_by_the_authorized_capture() {
    for revoked in [false, true] {
        let lab = Lab::new();
        lab.content_opt_in.store(true, SeqCst);
        lab.retention.lock().unwrap().retention = RecordingRetention::Disabled;
        let app = lab.client().await;
        let id = app.start().await;
        let handle = MaterialId(345);
        let fixture = b"private-verified-image";
        lab.local_images
            .lock()
            .unwrap()
            .insert((id, handle), fixture.to_vec());
        copy(
            &lab,
            id,
            1,
            CopyContent::Local {
                kind: MaterialKind::Image,
                handle,
                bytes: fixture.len() as u64,
            },
        )
        .await;
        copy(
            &lab,
            id,
            2,
            CopyContent::Local {
                kind: MaterialKind::File,
                handle: MaterialId(44),
                bytes: 2,
            },
        )
        .await;
        lab.capture.send(Ok(frame(0))).await;
        if revoked {
            lab.image_delay.arm();
        }
        let op = app
            .accept(Dictation(DictationCommand::Stop(id)))
            .await
            .unwrap();
        if revoked {
            settle(|| lab.image_delay.entered.load(SeqCst)).await;
            lab.document.store(false, SeqCst);
            lab.image_delay.resume.notify_one();
        }
        op.result.await.unwrap();
        let row = lab.records.lock().unwrap()[0].clone();
        let record = row.id;
        let expected_revision = row.revision;
        assert!(row.recording.is_none());
        assert!(!row.final_text.contains("private"));
        assert_eq!(*lab.released.lock().unwrap(), vec![id]);
        let query = SnapshotRequest::RecordMaterials {
            record,
            expected_revision,
        };
        let Projection::RecordMaterials { items, .. } = app.view(query.clone()).await else {
            panic!()
        };
        if revoked {
            assert!(items.is_empty());
            continue;
        }
        assert_eq!(
            items,
            [
                HistoryMaterial {
                    sequence: 1,
                    kind: MaterialKind::Image,
                    available: true
                },
                HistoryMaterial {
                    sequence: 2,
                    kind: MaterialKind::File,
                    available: false
                }
            ]
        );
        let preview = |expected_revision| {
            History(HistoryCommand::PreviewMaterial {
                record,
                expected_revision,
                sequence: 1,
            })
        };
        assert!(app.run(preview(Revision(444))).await.is_err());
        let OperationOutput::MaterialPreview(bytes) =
            app.run(preview(expected_revision)).await.unwrap()
        else {
            panic!()
        };
        assert_eq!(&*bytes.0, fixture);
        lab.document.store(false, SeqCst);
        assert!(matches!(
            app.run(preview(expected_revision)).await,
            Err(OperationError::Document(HostError::PermissionDenied))
        ));
        lab.document.store(true, SeqCst);
        app.done(History(HistoryCommand::RemoveMaterial {
            record,
            expected_revision,
            sequence: 1,
        }))
        .await;
        assert!(app.run(preview(expected_revision)).await.is_err());
        let Projection::RecordMaterials { items, .. } = app.view(query).await else {
            panic!()
        };
        assert!(items.iter().all(|m| !m.available));
    }
}

#[tokio::test]
async fn history_provider_dispatch_uses_private_safe_text_without_rewriting_local_history() {
    let lab = Lab::new();
    lab.settings
        .lock()
        .unwrap()
        .settings
        .capture
        .polish_context_minutes = 3;
    lab.answers.lock().unwrap().extend(
        [
            "private local location",
            "private local location",
            "Preview",
            "Next",
            "Next edited",
        ]
        .map(|s| Ok(s.to_owned())),
    );
    let app = lab.client().await;
    let id = app.start().await;
    lab.capture.send(Ok(frame(0))).await;
    app.done(Dictation(DictationCommand::Stop(id))).await;
    let row = lab.records.lock().unwrap()[0].clone();
    lab.visible_for_inference
        .lock()
        .unwrap()
        .insert(row.id, "visible words 📎".into());
    let result = app
        .run(History(HistoryCommand::Preview {
            record: row.id,
            expected_revision: row.revision,
            mode: ReprocessMode::Repolish {
                channel: ChannelId(2),
            },
            style: None,
        }))
        .await
        .unwrap();
    assert!(
        matches!(result,OperationOutput::Reprocessed(preview) if preview.original_text==row.original_text)
    );
    let next = app.start().await;
    lab.capture.send(Ok(frame(0))).await;
    app.done(Dictation(DictationCommand::Stop(next))).await;
    let requests = lab.requests.lock().unwrap();
    for index in [2, 4] {
        let prompt = requests[index].1.join(" ");
        assert!(prompt.contains("visible words 📎"));
        assert!(!prompt.contains("private local location"));
    }
    assert_eq!(lab.records.lock().unwrap()[0], row);
}
