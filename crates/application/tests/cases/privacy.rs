use super::*;

#[derive(Clone, Copy, PartialEq, Eq, Debug)]
enum Access {
    Granted,
    Denied,
    Restored,
}
async fn change(app: &App, lab: &Lab, access: Access) {
    if access == Access::Granted {
        return;
    }
    lab.document.store(false, SeqCst);
    if access == Access::Restored {
        app.done(Lifecycle(LifecycleCommand::RecheckPermissions))
            .await;
        lab.document.store(true, SeqCst);
        app.done(Lifecycle(LifecycleCommand::RecheckPermissions))
            .await;
    }
}
fn question(conversation: Option<SessionId>) -> Command {
    Assist(AssistCommand::Ask {
        conversation,
        prompt: Prompt::Text("Find supporting evidence".into()),
        attachments: vec![LocationId(23)],
        allow_web_fallback: true,
    })
}
fn outgoing(lab: &Lab) -> Vec<String> {
    lab.requests
        .lock()
        .unwrap()
        .iter()
        .map(|(_, content)| content.join(" "))
        .collect()
}
async fn release(app: &App, lab: &Lab, gate: &Stall, access: Access) {
    settle(|| gate.entered.load(SeqCst)).await;
    change(app, lab, access).await;
    gate.resume.notify_one();
}
const ACCESS: [Access; 3] = [Access::Granted, Access::Denied, Access::Restored];

#[tokio::test]
async fn selection_authority_expires_during_ask_attachments_and_channel_preparation() {
    for access in ACCESS {
        for step in ["files", "channels", "transport"] {
            let lab = Lab::new();
            let app = lab.client().await;
            let gate = match step {
                "files" => &lab.file_delay,
                "channels" => &lab.channel_delay,
                _ => &lab.prepare_delay,
            };
            gate.arm();
            let op = app.accept(question(None)).await.unwrap();
            release(&app, &lab, gate, access).await;
            assert!(lab.selections.load(SeqCst) > 0);
            let outcome = op.result.await;
            let sent = outgoing(&lab);
            if access == Access::Granted {
                outcome.unwrap();
                assert_eq!(sent.len(), 1);
                assert!(sent[0].contains("Original") && sent[0].contains("Private memo"));
            } else {
                assert!(sent.is_empty(), "{access:?} at {step} sent {sent:?}");
                assert!(matches!(
                    outcome,
                    Err(OperationError::Document(HostError::PermissionDenied))
                ));
                assert!(lab.records.lock().unwrap().is_empty());
                lab.document.store(true, SeqCst);
                lab.target.store(12, SeqCst);
                app.done(question(None)).await;
                assert!(outgoing(&lab)[0].contains("Other application"));
            }
        }
    }
}

#[tokio::test]
async fn search_and_followup_cannot_replay_protected_context_after_loss() {
    for access in ACCESS {
        let lab = Lab::new();
        lab.answers.lock().unwrap().extend([
            Ok("[search] Original provisional".into()),
            Ok("Original final".into()),
        ]);
        let app = lab.client().await;
        lab.search_delay.arm();
        let op = app.accept(question(None)).await.unwrap();
        release(&app, &lab, &lab.search_delay, access).await;
        let result = op.result.await;
        let sent = outgoing(&lab);
        assert!(sent[0].contains("Original"));
        if access == Access::Granted {
            result.unwrap();
            assert_eq!(
                *lab.searches.lock().unwrap(),
                vec!["Find supporting evidence"]
            );
            assert_eq!(sent.len(), 2);
            assert!(sent[1].contains("Original") && sent[1].contains("Verified"));
            change(&app, &lab, Access::Restored).await;
        } else {
            assert_eq!(sent.len(), 1);
            assert!(lab.searches.lock().unwrap().is_empty());
            assert!(matches!(
                result,
                Err(OperationError::Document(HostError::PermissionDenied))
            ));
            lab.document.store(true, SeqCst);
        }
        let Projection::Assist(AssistState::Conversation { session, .. }) =
            app.view(SnapshotRequest::Assist).await
        else {
            panic!()
        };
        app.done(question(Some(session))).await;
        assert!(!outgoing(&lab).last().unwrap().contains("Original"));
    }
}

#[tokio::test]
async fn dictation_never_replays_a_revoked_selection_to_a_backup() {
    for access in ACCESS {
        let lab = Lab::new();
        lab.channels
            .lock()
            .unwrap()
            .channels
            .push(cloud(44, ProviderRole::LanguageModel));
        let app = lab.client().await;
        lab.block_after.store(1, SeqCst);
        let session = app.start().await;
        lab.capture.send(Ok(frame(0))).await;
        let stop = app
            .accept(Dictation(DictationCommand::Stop(session)))
            .await
            .unwrap();
        settle(|| lab.blocked.active()).await;
        assert!(outgoing(&lab)[1].contains("Original"));
        change(&app, &lab, access).await;
        lab.block_after.store(u64::MAX, SeqCst);
        if lab.blocked.active() {
            lab.blocked.send(Err(ProviderError::Offline)).await;
        }
        stop.result.await.unwrap();
        let sent = outgoing(&lab);
        if access == Access::Granted {
            assert_eq!(sent.len(), 3);
            assert!(sent[2].contains("Original"));
        } else {
            assert!(sent[2..].iter().all(|s| !s.contains("Original")));
            assert!(lab.delivered.lock().unwrap().is_empty());
            assert_eq!(lab.clipboard.lock().unwrap().len(), 1);
        }
        assert_eq!(lab.records.lock().unwrap().len(), 1);
    }
}

#[tokio::test]
async fn dictation_bound_context_expires_before_history_lookup_or_after_suspension() {
    for access in ACCESS {
        for before in [true, false] {
            let lab = Lab::new();
            lab.settings
                .lock()
                .unwrap()
                .settings
                .capture
                .polish_context_minutes = 3;
            let app = lab.client().await;
            let id = app.start().await;
            if before {
                change(&app, &lab, access).await;
            } else {
                lab.history_delay.arm();
            }
            lab.capture.send(Ok(frame(0))).await;
            let stop = app
                .accept(Dictation(DictationCommand::Stop(id)))
                .await
                .unwrap();
            if !before {
                release(&app, &lab, &lab.history_delay, access).await;
            }
            stop.result.await.unwrap();
            let requests = outgoing(&lab);
            assert_eq!(
                requests.iter().any(|v| v.contains("Original")),
                access == Access::Granted
            );
            assert_eq!(lab.records.lock().unwrap().len(), 1);
        }
    }
}

#[tokio::test]
async fn selection_approval_does_not_survive_capture_or_storage_suspension() {
    for access in ACCESS {
        for gate_name in ["selection", "entry", "transport", "authorization"] {
            let lab = Lab::new();
            let app = lab.client().await;
            let gate = match gate_name {
                "selection" => &lab.selection_delay,
                "entry" => &lab.entry_delay,
                "transport" => &lab.prepare_delay,
                _ => &lab.authorization_delay,
            };
            gate.arm();
            let op = app
                .accept(Assist(AssistCommand::Preview(SelectionTask::Polish)))
                .await
                .unwrap();
            release(&app, &lab, gate, access).await;
            let result = op.result.await;
            if access == Access::Granted {
                result.unwrap();
                assert!(outgoing(&lab)[0].contains("Original"));
                assert!(matches!(
                    app.view(SnapshotRequest::Assist).await,
                    Projection::Assist(AssistState::Reviewing { .. })
                ));
            } else {
                assert!(outgoing(&lab).is_empty(), "{gate_name} {access:?}");
                assert!(matches!(
                    result,
                    Err(OperationError::Document(HostError::PermissionDenied))
                ));
                assert!(lab.records.lock().unwrap().is_empty());
            }
        }
    }
}

async fn notice(app: &App) -> StartupNotice {
    let Projection::Startup(v) = app.view(SnapshotRequest::Startup).await else {
        panic!()
    };
    v
}
#[tokio::test]
async fn startup_error_between_open_settings_and_ack_does_not_reopen_settings() {
    let lab = Lab::new();
    let app = lab.client().await;
    let settings = || Lifecycle(LifecycleCommand::Dispatch(CliIntent::OpenSettings));
    let ack = |id| Lifecycle(LifecycleCommand::AcknowledgeStartup(id));
    app.done(settings()).await;
    let first = notice(&app).await;
    lab.keys.send(Err(HostError::ShortcutConflict)).await;
    let pending = tokio::time::timeout(Duration::from_secs(2), async {
        loop {
            let n = notice(&app).await;
            if !n.errors.is_empty() {
                break n;
            }
        }
    })
    .await
    .unwrap();
    app.done(ack(first.generation)).await;
    app.done(Lifecycle(LifecycleCommand::RecheckPermissions))
        .await;
    let after = notice(&app).await;
    assert!(!after.open_settings);
    assert_eq!(
        after.errors,
        vec![OperationError::Document(HostError::ShortcutConflict)]
    );
    assert_eq!(pending.generation, first.generation);
    assert_ne!(pending.error_generation, first.generation);
    app.done(settings()).await;
    let latest = notice(&app).await;
    app.done(ack(first.generation)).await;
    app.done(ack(pending.error_generation)).await;
    let current = notice(&app).await;
    assert!(current.errors.is_empty() && current.open_settings);
    assert_eq!(current.generation, latest.generation);
    app.done(ack(latest.generation)).await;
    assert_eq!(notice(&app).await, StartupNotice::default());
}
#[tokio::test]
async fn a_second_pending_login_and_late_discard_cannot_invalidate_the_reviewed_generation() {
    let lab = Lab::new();
    let app = lab.client().await;
    let id = ChannelId(42);
    let begin = || Providers(ProviderCommand::BeginSignIn(id));
    let finish = || Providers(ProviderCommand::FinishSignIn(id));
    app.run(begin()).await.unwrap();
    let OperationOutput::ProviderAccount(AccountResult::SignedIn {
        credential: first, ..
    }) = app.run(finish()).await.unwrap()
    else {
        panic!()
    };
    app.run(begin()).await.unwrap();
    assert!(matches!(
        app.run(Providers(ProviderCommand::Account(id))).await,
        Ok(OperationOutput::ProviderAccount(
            AccountResult::SignedOut { .. }
        ))
    ));
    let OperationOutput::ProviderAccount(AccountResult::SignedIn {
        credential: late, ..
    }) = app.run(finish()).await.unwrap()
    else {
        panic!()
    };
    assert!(first != late);
    app.run(Providers(ProviderCommand::DiscardSignIn(late)))
        .await
        .unwrap();
    let mut channel = cloud(id.0, ProviderRole::LanguageModel);
    if let ChannelTarget::Cloud(c) = &mut channel.target {
        c.service = ServiceId("chatgpt_siwc".into());
        c.credential = Some(first.clone());
    }
    app.done(ChannelDraft {
        action: DraftAction::Save,
        expected_revision: Revision(4),
        channel,
        secret: None,
    })
    .await;
    app.run(begin()).await.unwrap();
    let OperationOutput::ProviderAccount(AccountResult::SignedIn {
        credential: replacement,
        ..
    }) = app.run(finish()).await.unwrap()
    else {
        panic!()
    };
    app.run(Providers(ProviderCommand::DiscardSignIn(replacement)))
        .await
        .unwrap();
    assert!(
        matches!(app.run(Providers(ProviderCommand::Account(id))).await,
        Ok(OperationOutput::ProviderAccount(AccountResult::SignedIn{credential,..})) if credential==first)
    );
}

#[tokio::test]
async fn cancelled_delayed_preflight_never_sends_or_reuses_the_old_document() {
    let lab = Lab::new();
    let app = lab.client().await;
    lab.prepare_delay.arm();
    let job = app.accept(question(None)).await.unwrap();
    settle(|| lab.prepare_delay.entered.load(SeqCst)).await;
    lab.document.store(false, SeqCst);
    app.done(Cancel(job.id)).await;
    app.done(Lifecycle(LifecycleCommand::RecheckPermissions))
        .await;
    lab.prepare_delay.resume.notify_one();
    assert!(matches!(job.result.await, Err(OperationError::Cancelled)));
    assert!(outgoing(&lab).is_empty());
    lab.document.store(true, SeqCst);
    app.done(Lifecycle(LifecycleCommand::RecheckPermissions))
        .await;
    lab.target.store(12, SeqCst);
    app.done(question(None)).await;
    assert!(outgoing(&lab)[0].contains("Other application"));
}

#[tokio::test]
async fn permission_snapshot_retires_suspended_voice_context_even_after_regrant() {
    let lab = Lab::new();
    let app = lab.client().await;
    app.done(Assist(AssistCommand::StartVoice(VoiceTask::Ask {
        conversation: None,
        attachments: vec![LocationId(40)],
        allow_web_fallback: false,
    })))
    .await;
    let Projection::Assist(AssistState::Listening { session, .. }) =
        app.view(SnapshotRequest::Assist).await
    else {
        panic!()
    };
    lab.capture.send(Ok(frame(0))).await;
    lab.file_delay.arm();
    let stop = app
        .accept(Assist(AssistCommand::StopVoice(session)))
        .await
        .unwrap();
    settle(|| lab.file_delay.entered.load(SeqCst)).await;
    lab.document.store(false, SeqCst);
    let Projection::Permissions(status) = app.view(SnapshotRequest::Permissions).await else {
        panic!()
    };
    assert!(status.contains(&(Permission::DocumentAccess, PermissionStatus::Denied)));
    lab.document.store(true, SeqCst);
    lab.file_delay.resume.notify_one();
    assert!(matches!(
        stop.result.await,
        Err(OperationError::Document(HostError::PermissionDenied))
    ));
    assert!(outgoing(&lab).iter().all(|s| !s.contains("Original")));
}

#[tokio::test]
async fn stale_and_duplicate_acknowledgments_are_harmless_after_lag_and_rapid_intents() {
    let lab = Lab::new();
    let app = lab.client().await;
    let old = app.cursor().await;
    let open = || Lifecycle(LifecycleCommand::Dispatch(CliIntent::OpenSettings));
    let ack = |id| Lifecycle(LifecycleCommand::AcknowledgeStartup(id));
    app.done(open()).await;
    let mut events = app.0.subscribe(old).await.unwrap();
    let first = loop {
        if let EventPayload::OpenSettings(id) = next(&mut events).await.unwrap().unwrap().payload {
            break id;
        }
    };
    for _ in 0..300 {
        app.done(open()).await;
    }
    assert!(matches!(
        app.0.subscribe(old).await,
        Err(SubscriptionError::ResnapshotRequired)
    ));
    let latest = notice(&app).await;
    assert!(latest.open_settings && latest.generation.0 > first.0);
    app.done(ack(first)).await;
    assert_eq!(notice(&app).await, latest);
    app.done(ack(latest.generation)).await;
    app.done(ack(latest.generation)).await;
    change(&app, &lab, Access::Restored).await;
    assert_eq!(notice(&app).await, StartupNotice::default());
}

#[tokio::test]
async fn permission_must_still_hold_when_a_lazy_provider_finishes_its_handshake() {
    for access in ACCESS {
        let lab = Lab::new();
        let app = lab.client().await;
        lab.stream_delay.arm();
        let request = app.accept(question(None)).await.unwrap();
        release(&app, &lab, &lab.stream_delay, access).await;
        let outcome = request.result.await;
        let sent = lab.sent_from_stream.lock().unwrap();
        if access == Access::Granted {
            outcome.unwrap();
            assert!(sent.join(" ").contains("Original"));
        } else {
            assert!(matches!(
                outcome,
                Err(OperationError::Document(HostError::PermissionDenied))
            ));
            assert!(sent.is_empty());
        }
    }
}

#[tokio::test]
async fn permission_reply_sampled_before_suspension_cannot_authorize_a_later_send() {
    let lab = Lab::new();
    let app = lab.client().await;
    lab.file_delay.arm();
    let request = app.accept(question(None)).await.unwrap();
    settle(|| lab.file_delay.entered.load(SeqCst)).await;
    lab.authorization_delay.arm();
    lab.file_delay.resume.notify_one();
    settle(|| lab.authorization_delay.entered.load(SeqCst)).await;
    // The host sampled Granted before suspending. No recheck event arrives.
    lab.document.store(false, SeqCst);
    lab.authorization_delay.resume.notify_one();
    assert!(matches!(
        request.result.await,
        Err(OperationError::Document(HostError::PermissionDenied))
    ));
    assert!(outgoing(&lab).is_empty());
}

#[tokio::test]
async fn scoped_denial_retires_only_captured_authority_during_ask_and_failover() {
    for restored in [false, true] {
        for dictation in [false, true] {
            let lab = Lab::new();
            lab.channels
                .lock()
                .unwrap()
                .channels
                .push(cloud(44, ProviderRole::LanguageModel));
            let app = lab.client().await;
            let original = lab.target.load(SeqCst);
            let op = if dictation {
                lab.block_after.store(1, SeqCst);
                let id = app.start().await;
                lab.capture.send(Ok(frame(0))).await;
                let stop = app
                    .accept(Dictation(DictationCommand::Stop(id)))
                    .await
                    .unwrap();
                settle(|| lab.blocked.active()).await;
                assert!(outgoing(&lab)[1].contains("Original"));
                stop
            } else {
                lab.file_delay.arm();
                let ask = app.accept(question(None)).await.unwrap();
                settle(|| lab.file_delay.entered.load(SeqCst)).await;
                ask
            };
            let sent = outgoing(&lab).len();
            // Aggregate consent and the newly frontmost app stay authorized.
            lab.target.store(12, SeqCst);
            lab.denied_app.store(original, SeqCst);
            if restored {
                app.done(Lifecycle(LifecycleCommand::RecheckPermissions))
                    .await;
                lab.denied_app.store(0, SeqCst);
                app.done(Lifecycle(LifecycleCommand::RecheckPermissions))
                    .await;
            }
            if dictation {
                lab.block_after.store(u64::MAX, SeqCst);
                if lab.blocked.active() {
                    lab.blocked.send(Err(ProviderError::Offline)).await;
                }
                op.result.await.unwrap();
                assert!(lab.delivered.lock().unwrap().is_empty());
            } else {
                lab.file_delay.resume.notify_one();
                assert!(matches!(
                    op.result.await,
                    Err(OperationError::Document(HostError::PermissionDenied))
                ));
            }
            assert!(
                outgoing(&lab)[sent..]
                    .iter()
                    .all(|s| !s.contains("Original"))
            );
            assert!(lab.document.load(SeqCst));
            app.done(question(None)).await;
            assert!(outgoing(&lab).last().unwrap().contains("Other application"));
        }
    }
}

#[tokio::test]
async fn authorization_is_retired_before_a_delayed_tray_acknowledgment() {
    for kind in ["allowed", "global", "failed", "target"] {
        let lab = Lab::new();
        let app = lab.client().await;
        lab.file_delay.arm();
        let turn = app.accept(question(None)).await.unwrap();
        settle(|| lab.file_delay.entered.load(SeqCst)).await;
        match kind {
            "global" => lab.document.store(false, SeqCst),
            "failed" => lab.status_failed.store(true, SeqCst),
            "target" => lab.denied_app.store(lab.target.load(SeqCst), SeqCst),
            _ => {}
        }
        lab.tray_delay.arm();
        let recheck = app
            .accept(Lifecycle(LifecycleCommand::RecheckPermissions))
            .await
            .unwrap();
        settle(|| lab.tray_delay.entered.load(SeqCst)).await;
        lab.document.store(true, SeqCst);
        lab.status_failed.store(false, SeqCst);
        lab.denied_app.store(0, SeqCst);
        lab.file_delay.resume.notify_one();
        let result = tokio::time::timeout(Duration::from_secs(1), turn.result)
            .await
            .unwrap();
        lab.tray_delay.resume.notify_one();
        recheck.result.await.unwrap();
        if kind == "allowed" {
            result.unwrap();
            assert!(outgoing(&lab)[0].contains("Original"))
        } else {
            assert!(result.is_err(), "{kind}");
            assert!(outgoing(&lab).is_empty());
            assert!(lab.records.lock().unwrap().is_empty());
        }
    }
}
#[tokio::test]
async fn session_close_cancels_accepted_and_preparing_followups_before_submission() {
    for phase in ["queued", "entry", "attachment", "provider"] {
        let lab = Lab::new();
        let app = lab.client().await;
        app.done(question(None)).await;
        let Projection::Assist(AssistState::Conversation { session, .. }) =
            app.view(SnapshotRequest::Assist).await
        else {
            panic!()
        };
        if phase == "entry" {
            lab.entry_delay.arm()
        }
        if phase == "attachment" {
            lab.file_delay.arm()
        }
        if phase == "provider" {
            lab.paused.store(true, SeqCst)
        }
        let follow = app.accept(question(Some(session))).await.unwrap();
        match phase {
            "entry" => settle(|| lab.entry_delay.entered.load(SeqCst)).await,
            "attachment" => settle(|| lab.file_delay.entered.load(SeqCst)).await,
            "provider" => settle(|| lab.blocked.active()).await,
            _ => {}
        }
        let close = app
            .accept(Assist(AssistCommand::Cancel(session)))
            .await
            .unwrap();
        let done = tokio::time::timeout(Duration::from_secs(1), close.result).await;
        lab.file_delay.resume.notify_one();
        lab.entry_delay.resume.notify_one();
        lab.blocked.close();
        done.expect(phase).unwrap();
        assert!(
            matches!(follow.result.await, Err(OperationError::Cancelled)),
            "{phase}"
        );
        assert!(matches!(
            app.view(SnapshotRequest::Assist).await,
            Projection::Assist(AssistState::Idle)
        ));
        assert_eq!(
            outgoing(&lab).len(),
            if phase == "provider" { 2 } else { 1 }
        );
        assert_eq!(lab.records.lock().unwrap().len(), 1);
    }
}

#[tokio::test]
async fn cancelling_only_a_delayed_followup_keeps_prior_turns_available() {
    let lab = Lab::new();
    let app = lab.client().await;
    app.done(question(None)).await;
    let Projection::Assist(AssistState::Conversation { session, .. }) =
        app.view(SnapshotRequest::Assist).await
    else {
        panic!()
    };
    lab.authorization_delay.arm();
    let turn = app.accept(question(Some(session))).await.unwrap();
    settle(|| lab.authorization_delay.entered.load(SeqCst)).await;
    app.done(Cancel(turn.id)).await;
    assert!(matches!(turn.result.await, Err(OperationError::Cancelled)));
    app.done(question(Some(session))).await;
    assert!(
        matches!(app.view(SnapshotRequest::Assist).await,Projection::Assist(AssistState::Conversation{turns,..}) if turns.len()==2)
    );
    app.done(Assist(AssistCommand::Cancel(session))).await;
    assert!(app.run(question(Some(session))).await.is_err());
    assert_eq!(outgoing(&lab).len(), 2);
    assert!(matches!(
        app.view(SnapshotRequest::Assist).await,
        Projection::Assist(AssistState::Idle)
    ));
}

async fn cursor_context(app: &App, lab: &Lab, on: bool) {
    let mut saved = lab.settings.lock().unwrap().clone();
    saved.settings.capture.insertion.cursor_context = on;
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
}
#[tokio::test]
async fn optional_context_expires_across_attachments_search_handshake_and_regrant() {
    for phase in ["files", "search", "first event", "preparation"] {
        for restore in [false, true] {
            let lab = Lab::new();
            let app = lab.client().await;
            let gate = match phase {
                "files" => &lab.file_delay,
                "search" => &lab.search_delay,
                "preparation" => &lab.prepare_delay,
                _ => &*lab.stream_delay,
            };
            lab.answers
                .lock()
                .unwrap()
                .push_back(Ok("[search] Original".into()));
            gate.arm();
            let request = app.accept(question(None)).await.unwrap();
            settle(|| gate.entered.load(SeqCst)).await;
            let before = outgoing(&lab).len();
            cursor_context(&app, &lab, false).await;
            if restore {
                cursor_context(&app, &lab, true).await;
            }
            gate.resume.notify_one();
            let _ = request.result.await;
            assert!(
                !outgoing(&lab)[before..]
                    .iter()
                    .any(|s| s.contains("Original")),
                "{phase}"
            );
            assert!(lab.sent_from_stream.lock().unwrap().is_empty());
            assert!(lab.searches.lock().unwrap().is_empty());
            assert!(lab.document.load(SeqCst));
        }
    }
}
#[tokio::test]
async fn cursor_context_retirement_protects_dictation_backup_without_revoking_delivery() {
    for with_copy in [false, true] {
        let lab = Lab::new();
        lab.content_opt_in.store(with_copy, SeqCst);
        lab.channels
            .lock()
            .unwrap()
            .channels
            .push(cloud(42, ProviderRole::LanguageModel));
        let app = lab.client().await;
        let id = app.start().await;
        if with_copy {
            lab.copies
                .send(Ok(openless_dictation_contract::UserCopy {
                    session: id,
                    revision: 1,
                    at: MonotonicTick(*lab.time.borrow()),
                    content: openless_dictation_contract::CopyContent::Text("reference".into()),
                }))
                .await;
        }
        lab.block_after.store(1, SeqCst);
        lab.capture.send(Ok(frame(0))).await;
        let op = app
            .accept(Dictation(DictationCommand::Stop(id)))
            .await
            .unwrap();
        settle(|| lab.blocked.active()).await;
        assert!(outgoing(&lab)[1].contains("Original"));
        cursor_context(&app, &lab, false).await;
        cursor_context(&app, &lab, true).await;
        lab.block_after.store(u64::MAX, SeqCst);
        if lab.blocked.active() {
            lab.blocked.send(Err(ProviderError::Offline)).await;
        }
        op.result.await.unwrap();
        assert!(outgoing(&lab)[2..].iter().all(|s| !s.contains("Original")));
        assert_eq!(lab.delivered.lock().unwrap().len(), 1);
        assert!(lab.clipboard.lock().unwrap().is_empty());
    }
}
#[tokio::test]
async fn a_reenabled_setting_never_resends_a_previous_selection_or_its_answer() {
    let lab = Lab::new();
    let app = lab.client().await;
    lab.answers
        .lock()
        .unwrap()
        .push_back(Ok("Quoted Original".into()));
    app.done(question(None)).await;
    let Projection::Assist(AssistState::Conversation { session, .. }) =
        app.view(SnapshotRequest::Assist).await
    else {
        panic!()
    };
    cursor_context(&app, &lab, false).await;
    cursor_context(&app, &lab, true).await;
    app.done(question(Some(session))).await;
    assert!(!outgoing(&lab)[1].contains("Original"));
    app.done(Assist(AssistCommand::Cancel(session))).await;
    cursor_context(&app, &lab, false).await;
    app.done(Assist(AssistCommand::Preview(SelectionTask::Polish)))
        .await;
    assert!(outgoing(&lab).last().unwrap().contains("Original"));
}

#[tokio::test]
async fn context_optout_cannot_cancel_a_turn_that_never_carried_any_selection() {
    let lab = Lab::new();
    let app = lab.client().await;
    lab.target.store(100, SeqCst);
    lab.file_delay.arm();
    let turn = app.accept(question(None)).await.unwrap();
    settle(|| lab.file_delay.entered.load(SeqCst)).await;
    cursor_context(&app, &lab, false).await;
    lab.file_delay.resume.notify_one();
    turn.result.await.unwrap();
    assert_eq!(outgoing(&lab).len(), 1);
    assert!(outgoing(&lab)[0].contains("Private memo"));
}
#[tokio::test]
async fn delayed_ambient_read_and_subsequent_voice_use_cannot_reuse_the_old_selection() {
    for phase in ["dictation", "voice"] {
        let lab = Lab::new();
        let app = lab.client().await;
        if phase == "voice" {
            app.done(Assist(AssistCommand::StartVoice(VoiceTask::Ask {
                conversation: None,
                attachments: vec![],
                allow_web_fallback: false,
            })))
            .await;
            let Projection::Assist(AssistState::Listening { session, .. }) =
                app.view(SnapshotRequest::Assist).await
            else {
                panic!()
            };
            cursor_context(&app, &lab, false).await;
            cursor_context(&app, &lab, true).await;
            lab.capture.send(Ok(frame(0))).await;
            app.done(Assist(AssistCommand::StopVoice(session))).await;
        } else {
            lab.selection_delay.arm();
            let start = app.accept(start()).await.unwrap();
            settle(|| lab.selection_delay.entered.load(SeqCst)).await;
            cursor_context(&app, &lab, false).await;
            cursor_context(&app, &lab, true).await;
            lab.selection_delay.resume.notify_one();
            start.result.await.unwrap();
            let Projection::Dictation(DictationState::Listening { session, .. }) =
                app.view(SnapshotRequest::Dictation).await
            else {
                panic!()
            };
            lab.capture.send(Ok(frame(0))).await;
            app.done(Dictation(DictationCommand::Stop(session))).await;
        }
        assert!(outgoing(&lab).iter().all(|s| !s.contains("Original")));
        assert_eq!(lab.records.lock().unwrap().len(), 1);
    }
}
