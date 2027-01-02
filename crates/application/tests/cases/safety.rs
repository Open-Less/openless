use super::*;

fn ask() -> Command {
    Assist(AssistCommand::Ask {
        conversation: None,
        prompt: Prompt::Text("Explain".into()),
        attachments: vec![],
        allow_web_fallback: false,
    })
}
fn preview() -> Command {
    Assist(AssistCommand::Preview(SelectionTask::Polish))
}
async fn review(app: &App) -> (SessionId, SelectionPreview) {
    let Projection::Assist(AssistState::Reviewing { session, preview }) =
        app.view(SnapshotRequest::Assist).await
    else {
        panic!("expected active review")
    };
    (session, preview)
}

#[tokio::test]
async fn ask_binds_only_authorized_context_before_capture() {
    let lab = Lab::new();
    let app = lab.client().await;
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
    lab.target.store(12, SeqCst);
    lab.capture.send(Ok(frame(0))).await;
    app.done(Assist(AssistCommand::StopVoice(session))).await;
    let request = lab.requests.lock().unwrap().last().unwrap().1.join(" ");
    assert!(request.contains("Original") && !request.contains("Other application"));
    lab.document.store(false, SeqCst);
    let before = lab.selections.load(SeqCst);
    app.done(ask()).await;
    assert_eq!(lab.selections.load(SeqCst), before);
    assert!(
        !lab.requests
            .lock()
            .unwrap()
            .last()
            .unwrap()
            .1
            .join(" ")
            .contains("Other application")
    );
}

#[tokio::test]
async fn failed_revision_retains_authorized_review_but_ask_retires_it() {
    let lab = Lab::new();
    let app = lab.client().await;
    app.done(preview()).await;
    let (session, first) = review(&app).await;
    lab.answers
        .lock()
        .unwrap()
        .push_back(Err(ProviderError::Offline));
    assert!(app.run(preview()).await.is_err());
    assert_eq!(review(&app).await, (session, first.clone()));
    app.done(ask()).await;
    assert!(
        app.run(Assist(AssistCommand::Apply {
            session,
            revision: first.revision
        }))
        .await
        .is_err()
    );
    assert!(lab.delivered.lock().unwrap().is_empty());
    app.done(preview()).await;
    let (fresh, second) = review(&app).await;
    app.done(Assist(AssistCommand::Apply {
        session: fresh,
        revision: second.revision,
    }))
    .await;
    assert_eq!(lab.delivered.lock().unwrap().len(), 1);
}

#[tokio::test]
async fn quit_drains_accepted_history_and_preferences_without_resurrection() {
    let lab = Lab::new();
    let app = lab.client().await;
    let session = app.start().await;
    lab.capture.send(Ok(frame(0))).await;
    lab.commit_delay.arm();
    let stop = app
        .accept(Dictation(DictationCommand::Stop(session)))
        .await
        .unwrap();
    settle(|| lab.commit_delay.entered.load(SeqCst)).await;
    lab.save_delay.arm();
    let setting = app
        .accept(Dictation(DictationCommand::SetVoiceActivation(true)))
        .await
        .unwrap();
    settle(|| lab.save_delay.entered.load(SeqCst)).await;
    let quit = app
        .accept(Lifecycle(LifecycleCommand::Dispatch(CliIntent::Quit)))
        .await
        .unwrap();
    tokio::task::yield_now().await;
    assert!(matches!(
        app.accept(start()).await,
        Err(CommandError::Unavailable)
    ));
    lab.commit_delay.resume.notify_one();
    lab.save_delay.resume.notify_one();
    stop.result.await.unwrap();
    setting.result.await.unwrap();
    quit.result.await.unwrap();
    assert_eq!(lab.records.lock().unwrap().len(), 1);
    assert_eq!(lab.delivered.lock().unwrap().len(), 1);
    assert!(lab.settings.lock().unwrap().settings.voice_activation);
    assert!(matches!(
        app.view(SnapshotRequest::Lifecycle).await,
        Projection::Lifecycle(LifecycleState::ShuttingDown)
    ));
}

#[tokio::test]
async fn unknown_first_chunk_still_recovers_every_segment_without_more_effects() {
    let lab = Lab::new();
    lab.settings
        .lock()
        .unwrap()
        .settings
        .capture
        .segment_seconds = Some(1);
    *lab.attest.lock().unwrap() = Some(true);
    *lab.outcome.lock().unwrap() = DeliveryOutcome::OutcomeUnknown;
    lab.paused.store(true, SeqCst);
    lab.answers
        .lock()
        .unwrap()
        .extend(["First", "two", "Second", "three", "Third"].map(|v| Ok(v.into())));
    let app = lab.client().await;
    let id = app.start().await;
    let mut audio = frame(0);
    audio.samples = audio.samples.repeat(30);
    lab.capture.send(Ok(audio)).await;
    let stop = app
        .accept(Dictation(DictationCommand::Stop(id)))
        .await
        .unwrap();
    settle(|| lab.blocked.active()).await;
    while !matches!(
        app.view(SnapshotRequest::Dictation).await,
        Projection::Dictation(DictationState::Processing { .. })
    ) {
        tokio::task::yield_now().await
    }
    lab.paused.store(false, SeqCst);
    lab.blocked
        .send(Ok(ProviderEvent::Text(TextUpdate {
            segment: 0,
            status: TextStatus::Final,
            text: "one".into(),
        })))
        .await;
    lab.blocked.close();
    assert!(matches!(
        stop.result.await,
        Err(OperationError::DeliveryUnknown)
    ));
    assert!(matches!(
        app.view(SnapshotRequest::Dictation).await,
        Projection::Dictation(DictationState::DeliveryFinished {
            result: DeliveryOutcome::OutcomeUnknown,
            ..
        })
    ));
    assert_eq!(
        lab.records.lock().unwrap()[0].delivery,
        Some(DeliveryStatus::Unknown)
    );
    assert_eq!(
        lab.records.lock().unwrap()[0].final_text,
        "First Second Third"
    );
    assert_eq!(&*lab.delivered.lock().unwrap(), &["First"]);
    assert!(lab.clipboard.lock().unwrap().is_empty());
}

#[tokio::test]
async fn terminal_deferral_is_cancellable_before_any_edit() {
    let lab = Lab::new();
    lab.settings
        .lock()
        .unwrap()
        .settings
        .capture
        .segment_seconds = Some(1);
    *lab.attest.lock().unwrap() = Some(true);
    *lab.scene.lock().unwrap() = "terminal".into();
    lab.block_after.store(2, SeqCst);
    let app = lab.client().await;
    let id = app.start().await;
    let mut audio = frame(0);
    audio.samples = audio.samples.repeat(12);
    lab.capture.send(Ok(audio)).await;
    let stop = app
        .accept(Dictation(DictationCommand::Stop(id)))
        .await
        .unwrap();
    settle(|| lab.blocked.active()).await;
    app.done(Cancel(stop.id)).await;
    assert!(matches!(stop.result.await, Err(OperationError::Cancelled)));
    assert!(lab.delivered.lock().unwrap().is_empty() && lab.clipboard.lock().unwrap().is_empty());
}

#[tokio::test]
async fn paused_playback_never_starts_after_a_slow_read() {
    let lab = Lab::new();
    let app = lab.client().await;
    lab.audio
        .lock()
        .unwrap()
        .insert(RecordingId(9), vec![frame(0)]);
    lab.read_delay.arm();
    let play = app
        .accept(History(HistoryCommand::Play(RecordingId(9))))
        .await
        .unwrap();
    settle(|| lab.read_delay.entered.load(SeqCst)).await;
    app.done(History(HistoryCommand::StopPlayback(play.id)))
        .await;
    lab.read_delay.resume.notify_one();
    assert!(matches!(play.result.await, Err(OperationError::Cancelled)));
    assert!(lab.played.lock().unwrap().is_empty());
}

#[tokio::test]
async fn live_transport_receives_samples_and_emits_text_before_stop() {
    let lab = Lab::new();
    let mut c = cloud(8, ProviderRole::Asr);
    if let ChannelTarget::Cloud(target) = &mut c.target {
        target.service = ServiceId("volcengine".into())
    }
    lab.channels.lock().unwrap().channels[0] = c;
    let app = lab.client().await;
    let id = app.start().await;
    let mut events = app.0.subscribe(app.cursor().await).await.unwrap();
    lab.capture.send(Ok(frame(0))).await;
    loop {
        if let EventPayload::Transcript(t) = next(&mut events).await.unwrap().unwrap().payload {
            assert!(!t.is_final);
            assert_eq!(t.text, "Heard 1600");
            break;
        }
    }
    assert!(lab.delivered.lock().unwrap().is_empty());
    for n in 1..30 {
        lab.capture.send(Ok(frame(n))).await
    }
    app.done(Dictation(DictationCommand::Stop(id))).await;
    let records = lab.records.lock().unwrap();
    assert_eq!(records[0].original_text, "Heard 48000");
    assert_eq!(records[0].duration, Duration::from_secs(3));
    assert_eq!(lab.delivered.lock().unwrap().len(), 1);
}

#[tokio::test]
async fn category_inheritance_and_dual_prompt_exports_preserve_builtin_integrity() {
    let lab = Lab::new();
    lab.knowledge.lock().unwrap().styles[0].builtin = true;
    let app = lab.client().await;
    let update = |revision, changes| {
        Knowledge(KnowledgeCommand::Update(KnowledgeCommit {
            expected_revision: Revision(revision),
            changes,
        }))
    };
    assert!(
        app.run(update(2, vec![KnowledgeChange::DeleteStyle(StyleId(1))]))
            .await
            .is_err()
    );
    let mut document = style("Friendly");
    document.selection_prompt = Some("Review politely".into());
    app.done(Knowledge(KnowledgeCommand::ImportStyle {
        expected_revision: Revision(2),
        document: document.clone(),
    }))
    .await;
    let OperationOutput::ExportedStyle(bytes) = app
        .run(Knowledge(KnowledgeCommand::ExportStyle(StyleId(3))))
        .await
        .unwrap()
    else {
        panic!()
    };
    app.done(Knowledge(KnowledgeCommand::ImportArchive {
        expected_revision: Revision(3),
        bytes,
    }))
    .await;
    assert_eq!(
        lab.knowledge
            .lock()
            .unwrap()
            .styles
            .last()
            .unwrap()
            .document,
        document
    );
    app.done(update(
        4,
        vec![
            KnowledgeChange::SaveCategory(RoutingCategory {
                id: "writing".into(),
                name: "Writing".into(),
                style: Some(StyleId(3)),
            }),
            KnowledgeChange::SetMembership {
                application: ApplicationId("macos:editor".into()),
                category: Some("writing".into()),
            },
        ],
    ))
    .await;
    for (rev, style_id) in [(5, 2), (6, 3), (7, 1)] {
        let id = app.start().await;
        lab.capture.send(Ok(frame(0))).await;
        app.done(Dictation(DictationCommand::Stop(id))).await;
        assert_eq!(
            lab.records.lock().unwrap().last().unwrap().style,
            Some(StyleId(style_id))
        );
        if rev == 5 {
            app.done(update(
                rev,
                vec![KnowledgeChange::DeleteRoutingRule(StyleRuleId(1))],
            ))
            .await
        }
        if rev == 6 {
            app.done(update(
                rev,
                vec![KnowledgeChange::DeleteCategory("writing".into())],
            ))
            .await
        }
    }
}

#[tokio::test]
async fn committed_prefix_survives_shutdown_escape_and_session_cancel_once() {
    for unknown in [true, false] {
        for trigger in ["quit", "escape", "cancel", "overlap"] {
            let lab = Lab::new();
            lab.settings
                .lock()
                .unwrap()
                .settings
                .capture
                .segment_seconds = Some(1);
            *lab.attest.lock().unwrap() = Some(true);
            if unknown {
                *lab.outcome.lock().unwrap() = DeliveryOutcome::OutcomeUnknown
            }
            lab.block_after.store(2, SeqCst);
            lab.answers
                .lock()
                .unwrap()
                .extend(["one", "First"].map(|s| Ok(s.into())));
            let app = lab.client().await;
            let id = app.start().await;
            let mut data = frame(0);
            data.samples = data.samples.repeat(12);
            lab.capture.send(Ok(data)).await;
            let stop = app
                .accept(Dictation(DictationCommand::Stop(id)))
                .await
                .unwrap();
            settle(|| lab.blocked.active() && lab.delivered.lock().unwrap().len() == 1).await;
            let mut quit = None;
            match trigger {
                "quit" | "overlap" => {
                    if trigger == "overlap" {
                        assert_ne!(app.start().await, id);
                    }
                    quit = Some(
                        app.accept(Lifecycle(LifecycleCommand::Dispatch(CliIntent::Quit)))
                            .await
                            .unwrap(),
                    )
                }
                "escape" => {
                    lab.keys
                        .send(Ok(KeyEvent {
                            key: Key::Escape,
                            pressed: true,
                            at: MonotonicTick(501),
                        }))
                        .await
                }
                _ => {
                    let _ = app.run(Dictation(DictationCommand::Cancel(id))).await;
                }
            }
            tokio::task::yield_now().await;
            lab.block_after.store(u64::MAX, SeqCst);
            lab.answers.lock().unwrap().push_back(Ok("Second".into()));
            if lab.blocked.active() {
                lab.blocked
                    .send(Ok(ProviderEvent::Text(TextUpdate {
                        segment: 0,
                        status: TextStatus::Final,
                        text: "two".into(),
                    })))
                    .await;
                lab.blocked.close();
            }
            let result = tokio::time::timeout(Duration::from_secs(2), stop.result)
                .await
                .unwrap();
            assert!(
                !matches!(result, Err(OperationError::Unavailable)),
                "committed Stop lost after {trigger}"
            );
            if let Some(quit) = quit {
                quit.result.await.unwrap();
                assert!(matches!(
                    app.view(SnapshotRequest::Lifecycle).await,
                    Projection::Lifecycle(LifecycleState::ShuttingDown)
                ))
            }
            assert_eq!(lab.records.lock().unwrap().len(), 1);
            assert_eq!(
                &*lab.delivered.lock().unwrap(),
                &["First"],
                "an edit followed {trigger}"
            );
            if unknown {
                assert!(matches!(result, Err(OperationError::DeliveryUnknown)));
            } else {
                assert!(matches!(result, Err(OperationError::Cancelled)));
            }
            assert!(lab.clipboard.lock().unwrap().is_empty());
            drop(app);
            let reopened = lab.client().await;
            let Projection::Records(rows) = reopened
                .view(SnapshotRequest::Records(HistoryQuery {
                    source: None,
                    text: None,
                    time: None,
                    channel: None,
                    page: page(),
                }))
                .await
            else {
                panic!()
            };
            assert_eq!(rows.items.len(), 1);
            assert_eq!(rows.items[0].final_text, "First Second");
        }
    }
}

#[tokio::test]
async fn revocation_ends_meter_selection_and_remote_receiver() {
    let lab = Lab::new();
    lab.settings.lock().unwrap().settings.desktop.remote.enabled = true;
    lab.granted.store(false, SeqCst);
    let app = lab.client().await;
    assert!(!lab.remote_config.lock().unwrap().enabled);
    lab.granted.store(true, SeqCst);
    app.done(Lifecycle(LifecycleCommand::RecheckPermissions))
        .await;
    settle(|| lab.remote_config.lock().unwrap().enabled).await;
    app.run(GenerateRemotePin).await.unwrap();
    let meter = app
        .accept(Dictation(DictationCommand::MonitorMicrophone))
        .await
        .unwrap();
    settle(|| lab.monitor.active()).await;
    lab.granted.store(false, SeqCst);
    app.done(Lifecycle(LifecycleCommand::RecheckPermissions))
        .await;
    settle(|| {
        !lab.monitor.active()
            && !lab.incoming.active()
            && !lab.remote_config.lock().unwrap().enabled
    })
    .await;
    assert!(meter.result.await.is_err());
    assert!(lab.settings.lock().unwrap().settings.desktop.remote.enabled);
    assert!(
        app.accept(Remote(RemoteCommand::Disconnect(DeviceId(7))))
            .await
            .is_ok()
    );
    lab.granted.store(true, SeqCst);
    app.done(Lifecycle(LifecycleCommand::RecheckPermissions))
        .await;
    settle(|| lab.remote_config.lock().unwrap().enabled).await;
    assert!(!lab.monitor.active());
}

#[tokio::test]
async fn document_revocation_invalidates_both_prior_reviews_and_pending_voice_edits() {
    let lab = Lab::new();
    let app = lab.client().await;
    app.done(preview()).await;
    let (session, p) = review(&app).await;
    let count = lab.requests.lock().unwrap().len();
    lab.document.store(false, SeqCst);
    app.done(Lifecycle(LifecycleCommand::RecheckPermissions))
        .await;
    assert!(app.run(preview()).await.is_err());
    assert_eq!(lab.requests.lock().unwrap().len(), count);
    lab.document.store(true, SeqCst);
    assert!(
        app.run(Assist(AssistCommand::Apply {
            session,
            revision: p.revision
        }))
        .await
        .is_err()
    );
    app.done(Assist(AssistCommand::StartVoice(VoiceTask::Selection)))
        .await;
    let Projection::Assist(AssistState::Listening { session, .. }) =
        app.view(SnapshotRequest::Assist).await
    else {
        panic!()
    };
    lab.capture.send(Ok(frame(0))).await;
    lab.document.store(false, SeqCst);
    assert!(
        app.run(Assist(AssistCommand::StopVoice(session)))
            .await
            .is_err()
    );
    assert_eq!(lab.requests.lock().unwrap().len(), count);
    assert!(lab.delivered.lock().unwrap().is_empty());
    lab.document.store(true, SeqCst);
    app.done(preview()).await;
    assert_ne!(review(&app).await.0, session);
}

#[tokio::test]
async fn startup_acks_are_generation_bound_and_do_not_replay_after_consumption() {
    let lab = Lab::new();
    let app = lab.client().await;
    let settings = || Lifecycle(LifecycleCommand::Dispatch(CliIntent::OpenSettings));
    app.done(settings()).await;
    let Projection::Startup(first) = app.view(SnapshotRequest::Startup).await else {
        panic!()
    };
    app.done(settings()).await;
    app.done(Lifecycle(LifecycleCommand::AcknowledgeStartup(
        first.generation,
    )))
    .await;
    let Projection::Startup(second) = app.view(SnapshotRequest::Startup).await else {
        panic!()
    };
    assert!(second.open_settings && first.generation != second.generation);
    app.done(Lifecycle(LifecycleCommand::AcknowledgeStartup(
        second.generation,
    )))
    .await;
    app.done(Lifecycle(LifecycleCommand::RecheckPermissions))
        .await;
    assert!(
        matches!(app.view(SnapshotRequest::Startup).await,Projection::Startup(s) if !s.open_settings)
    );
}
#[tokio::test]
async fn changed_auth_requires_a_new_key_and_context_never_exceeds_global_or_channel_limits() {
    let lab = Lab::new();
    let app = lab.client().await;
    let mut channel = lab.channels.lock().unwrap().channels[0].clone();
    if let ChannelTarget::Cloud(t) = &mut channel.target {
        t.endpoint = Some("https://moved.invalid".into());
        t.credential = None;
    }
    let save = |channel, secret| ChannelDraft {
        action: DraftAction::Save,
        expected_revision: Revision(4),
        channel,
        secret,
    };
    assert!(app.run(save(channel.clone(), None)).await.is_err());
    assert_eq!(lab.channels.lock().unwrap().revision, Revision(4));
    app.done(save(
        channel,
        Some(ProviderSecret::ApiKey(input("replacement"))),
    ))
    .await;
    let id = app.start().await;
    lab.capture.send(Ok(frame(0))).await;
    app.done(Dictation(DictationCommand::Stop(id))).await;
    let mut first = lab.records.lock().unwrap()[0].clone();
    first.final_text = "One previous sentence".into();
    first.captured_at = WallTimestamp(-85_000);
    let mut unrelated = first.clone();
    unrelated.application = Some("elsewhere".into());
    unrelated.id = RecordId(19);
    unrelated.final_text = "Unrelated material".into();
    for (global, per, allow) in [
        (0, Some(3), false),
        (3, Some(0), false),
        (1, Some(3), false),
        (3, Some(1), false),
        (3, None, true),
    ] {
        *lab.records.lock().unwrap() = vec![first.clone(), unrelated.clone()];
        let mut saved = lab.settings.lock().unwrap().clone();
        saved.settings.capture.polish_context_minutes = global;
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
        let mut cfg = lab.channels.lock().unwrap().clone();
        if let ChannelTarget::Cloud(c) = &mut cfg.channels[1].target {
            c.advanced.context_minutes = per
        }
        app.done(Providers(ProviderCommand::SaveConfiguration(cfg)))
            .await;
        let id = app.start().await;
        lab.capture.send(Ok(frame(0))).await;
        app.done(Dictation(DictationCommand::Stop(id))).await;
        let prompt = lab.requests.lock().unwrap().last().unwrap().1.join(" ");
        assert_eq!(prompt.contains("One previous sentence"), allow);
        assert!(!prompt.contains("Unrelated material"));
    }
}

#[tokio::test]
async fn invalid_retention_cannot_purge_history_and_effect_ranges_are_checked() {
    let lab = Lab::new();
    let app = lab.client().await;
    let id = app.start().await;
    lab.capture.send(Ok(frame(0))).await;
    app.done(Dictation(DictationCommand::Stop(id))).await;
    drop(app);
    lab.settings.lock().unwrap().settings.desktop.history_limit = Some(0);
    let app = lab.client().await;
    assert_eq!(lab.records.lock().unwrap().len(), 1);
    let saved = lab.settings.lock().unwrap().clone();
    let stage = |limit, delay, gain| {
        let mut settings = saved.settings.clone();
        settings.desktop.history_limit = limit;
        settings.capture.insertion.auto_enter_delay_ms = delay;
        settings.capture.dsp.gain_db = gain;
        Lifecycle(LifecycleCommand::ProposeSettings {
            expected_revision: saved.revision,
            settings,
        })
    };
    for (limit, delay, gain) in [
        (0, 0, 0),
        (4, 0, 0),
        (201, 0, 0),
        (5, 1001, 0),
        (5, 1000, 51),
        (5, 0, -51),
    ] {
        assert!(matches!(
            app.run(stage(Some(limit), delay, gain)).await,
            Err(OperationError::InvalidInput)
        ));
    }
    for limit in [Some(5), Some(200), None] {
        app.done(stage(limit, 1000, 50)).await;
    }
    assert_eq!(lab.records.lock().unwrap().len(), 1);
}

#[tokio::test]
async fn migrated_history_only_prunes_on_valid_policy_or_capture() {
    let lab = Lab::new();
    let app = lab.client().await;
    let id = app.start().await;
    lab.capture.send(Ok(frame(0))).await;
    app.done(Dictation(DictationCommand::Stop(id))).await;
    app.done(Lifecycle(LifecycleCommand::Dispatch(CliIntent::Quit)))
        .await;
    let sample = lab.records.lock().unwrap().pop().unwrap();
    lab.audio.lock().unwrap().clear();
    for n in 10001..=10205 {
        let mut row = sample.clone();
        row.id = RecordId(n);
        row.recording = Some(RecordingId(n));
        row.captured_at = WallTimestamp(-1000);
        lab.records.lock().unwrap().push(row);
        lab.audio
            .lock()
            .unwrap()
            .insert(RecordingId(n), vec![frame(0)]);
    }
    let app = lab.client().await;
    assert_eq!(lab.records.lock().unwrap().len(), 205);
    app.done(Lifecycle(LifecycleCommand::Dispatch(CliIntent::Quit)))
        .await;
    {
        let mut s = lab.settings.lock().unwrap();
        s.settings.desktop.history_limit = Some(0);
        s.settings.desktop.audio_limit = Some(0);
    }
    let app = lab.client().await;
    let id = app.start().await;
    lab.capture.send(Ok(frame(0))).await;
    app.done(Dictation(DictationCommand::Stop(id))).await;
    let mut updated = lab.settings.lock().unwrap().clone();
    updated.settings.desktop.show_capsule = !updated.settings.desktop.show_capsule;
    let op = app
        .accept(Lifecycle(LifecycleCommand::ProposeSettings {
            expected_revision: updated.revision,
            settings: updated.settings,
        }))
        .await
        .unwrap();
    op.result.await.unwrap();
    app.done(Lifecycle(LifecycleCommand::ConfirmSettings(op.id)))
        .await;
    app.done(Lifecycle(LifecycleCommand::Dispatch(CliIntent::Quit)))
        .await;
    let app = lab.client().await;
    assert_eq!(lab.records.lock().unwrap().len(), 206);
    assert_eq!(lab.audio.lock().unwrap().len(), 206);
    let mut updated = lab.settings.lock().unwrap().clone();
    updated.settings.desktop.history_limit = None;
    updated.settings.desktop.audio_limit = None;
    let op = app
        .accept(Lifecycle(LifecycleCommand::ProposeSettings {
            expected_revision: updated.revision,
            settings: updated.settings,
        }))
        .await
        .unwrap();
    op.result.await.unwrap();
    app.done(Lifecycle(LifecycleCommand::ConfirmSettings(op.id)))
        .await;
    assert_eq!(lab.records.lock().unwrap().len(), 200);
    assert_eq!(lab.audio.lock().unwrap().len(), 200);
}
#[tokio::test]
async fn permission_loss_aborts_delayed_preview_and_voice_edit_before_any_more_requests() {
    let lab = Lab::new();
    let app = lab.client().await;
    app.done(preview()).await;
    let (session, first) = review(&app).await;
    lab.paused.store(true, SeqCst);
    let pending = app.accept(preview()).await.unwrap();
    settle(|| lab.blocked.active()).await;
    lab.document.store(false, SeqCst);
    app.done(Lifecycle(LifecycleCommand::RecheckPermissions))
        .await;
    assert!(matches!(
        pending.result.await,
        Err(OperationError::Document(HostError::PermissionDenied))
    ));
    lab.document.store(true, SeqCst);
    lab.paused.store(false, SeqCst);
    app.done(Lifecycle(LifecycleCommand::RecheckPermissions))
        .await;
    assert!(
        app.run(Assist(AssistCommand::Apply {
            session,
            revision: first.revision
        }))
        .await
        .is_err()
    );
    app.done(Assist(AssistCommand::StartVoice(VoiceTask::Selection)))
        .await;
    lab.capture.send(Ok(frame(0))).await;
    let before = lab.requests.lock().unwrap().len();
    lab.document.store(false, SeqCst);
    app.done(Lifecycle(LifecycleCommand::RecheckPermissions))
        .await;
    settle(|| !lab.capture.active() && !lab.key_capture.load(SeqCst)).await;
    assert_eq!(lab.requests.lock().unwrap().len(), before);
    assert!(lab.delivered.lock().unwrap().is_empty());
    lab.document.store(true, SeqCst);
    app.done(Lifecycle(LifecycleCommand::RecheckPermissions))
        .await;
    app.done(preview()).await;
    assert_ne!(review(&app).await.0, session);
}

#[tokio::test]
async fn renewed_consent_rejects_an_old_ack_and_can_resume_in_place() {
    let lab = Lab::new();
    let app = lab.client().await;
    let mut old = None;
    for scopes in [
        Scopes::from([Scope::Core]),
        Scopes::from([Scope::Core, Scope::History]),
    ] {
        app.done(Sync(SyncCommand::Configure {
            destination: DestinationInput::Official,
            scopes,
        }))
        .await;
        let Projection::Sync(SyncState::AwaitingDisclosure(p)) =
            app.view(SnapshotRequest::Sync).await
        else {
            panic!()
        };
        app.done(Sync(SyncCommand::AcceptDisclosure {
            proposal: p.revision,
        }))
        .await;
        let acknowledge = |receipt| {
            Sync(SyncCommand::Perform(SyncOperation::AcknowledgeRecovery(
                receipt,
            )))
        };
        if let Some(receipt) = old {
            assert!(app.run(acknowledge(receipt)).await.is_err());
            assert!(matches!(
                app.view(SnapshotRequest::Sync).await,
                Projection::Sync(SyncState::Ready {
                    recovery_pending: true,
                    ..
                })
            ));
        }
        let op = if old.is_some() {
            SyncOperation::ResumeRecovery
        } else {
            SyncOperation::Create
        };
        let OperationOutput::RecoveryPhrase(value, receipt) =
            app.run(Sync(SyncCommand::Perform(op))).await.unwrap()
        else {
            panic!()
        };
        assert_eq!(&*value.0, b"private");
        if let Some(previous) = old {
            assert!(receipt != previous);
            app.done(acknowledge(receipt)).await;
            assert!(matches!(
                app.view(SnapshotRequest::Sync).await,
                Projection::Sync(SyncState::Ready {
                    recovery_pending: false,
                    ..
                })
            ));
        }
        old = Some(receipt);
    }
}
#[tokio::test]
async fn policy_is_recomputed_for_failover_and_service_edits_cannot_drop_required_auth() {
    let lab = Lab::new();
    lab.settings
        .lock()
        .unwrap()
        .settings
        .capture
        .polish_context_minutes = 3;
    let mut backup = cloud(7, ProviderRole::LanguageModel);
    if let ChannelTarget::Cloud(c) = &mut backup.target {
        c.advanced.context_minutes = Some(0);
    }
    lab.channels.lock().unwrap().channels.push(backup);
    let app = lab.client().await;
    let mut service = lab.channels.lock().unwrap().channels[0].clone();
    let save = |channel| ChannelDraft {
        action: DraftAction::Save,
        expected_revision: Revision(4),
        channel,
        secret: None,
    };
    if let ChannelTarget::Cloud(t) = &mut service.target {
        t.credential = None;
        t.advanced
            .headers
            .push(("X-Team".into(), "synthetic".into()));
    }
    assert!(app.run(save(service.clone())).await.is_err());
    if let ChannelTarget::Cloud(t) = &mut service.target {
        t.service = ServiceId("volcengine".into());
        t.advanced.headers.clear();
    }
    assert!(app.run(save(service.clone())).await.is_err());
    if let ChannelTarget::Cloud(t) = &mut service.target {
        t.service = ServiceId("openai-compatible".into());
        t.endpoint = Some("https://local.invalid/v1".into());
    }
    app.done(save(service)).await;
    lab.answers.lock().unwrap().extend([
        Ok("initial".into()),
        Ok("Private sentence".into()),
        Ok("next".into()),
        Err(ProviderError::Offline),
        Ok("Last".into()),
    ]);
    for _ in 0..2 {
        let id = app.start().await;
        lab.capture.send(Ok(frame(0))).await;
        app.done(Dictation(DictationCommand::Stop(id))).await;
    }
    let calls = lab.requests.lock().unwrap();
    assert!(calls[3].1.join(" ").contains("Private sentence"));
    assert!(!calls[4].1.join(" ").contains("Private sentence"));
    assert_eq!(
        lab.records.lock().unwrap().last().unwrap().final_text,
        "Last"
    );
}

#[tokio::test]
async fn malformed_host_effects_are_inert_and_audio_gain_is_neutral_on_restore() {
    let lab = Lab::new();
    {
        let mut saved = lab.settings.lock().unwrap();
        saved.settings.capture.dsp.gain_db = 51;
        saved.settings.capture.insertion.auto_enter = true;
        saved.settings.capture.insertion.auto_enter_delay_ms = 1001;
    }
    let app = lab.client().await;
    let id = app.start().await;
    let mut signal = frame(0);
    signal.samples.fill(0.125);
    lab.capture.send(Ok(signal)).await;
    app.done(Dictation(DictationCommand::Stop(id))).await;
    assert_eq!(*lab.provider_audio.lock().unwrap(), vec![vec![4096; 1600]]);
    assert!(
        lab.effects
            .lock()
            .unwrap()
            .iter()
            .all(|e| !matches!(e, openless_dictation_contract::HostEffect::AutoEnter { .. }))
    );
}
#[tokio::test]
async fn quit_during_permanently_stalled_committed_work_preserves_the_known_prefix() {
    for parked in [false, true] {
        let lab = Lab::new();
        lab.settings
            .lock()
            .unwrap()
            .settings
            .capture
            .segment_seconds = Some(1);
        *lab.attest.lock().unwrap() = Some(true);
        *lab.outcome.lock().unwrap() = DeliveryOutcome::OutcomeUnknown;
        lab.block_after.store(2, SeqCst);
        lab.answers
            .lock()
            .unwrap()
            .extend(["one", "First"].map(|s| Ok(s.into())));
        let app = lab.client().await;
        let id = app.start().await;
        let mut data = frame(0);
        data.samples = data.samples.repeat(12);
        lab.capture.send(Ok(data)).await;
        let stop = app
            .accept(Dictation(DictationCommand::Stop(id)))
            .await
            .unwrap();
        settle(|| lab.blocked.active() && lab.delivered.lock().unwrap().len() == 1).await;
        if parked {
            app.start().await;
        }
        let quit = app
            .accept(Lifecycle(LifecycleCommand::Dispatch(CliIntent::Quit)))
            .await
            .unwrap();
        let advance = async {
            loop {
                lab.time.send_modify(|t| *t += 1_000_000_000);
                tokio::task::yield_now().await;
            }
        };
        tokio::time::timeout(Duration::from_secs(2), async {
            tokio::select! {results=async{(stop.result.await,quit.result.await)}=>{
                assert!(matches!(results.0,Err(OperationError::DeliveryUnknown)));
                results.1.unwrap();
            },_=advance=>unreachable!()}
        })
        .await
        .unwrap();
        assert!(lab.clipboard.lock().unwrap().is_empty());
        assert_eq!(&*lab.delivered.lock().unwrap(), &["First"]);
        let rows = lab.records.lock().unwrap();
        assert_eq!(rows.len(), 1);
        assert_eq!(rows[0].delivery, Some(DeliveryStatus::Unknown));
        assert_eq!(rows[0].final_text, "First");
        assert!(rows[0].recording.is_some());
    }
}

#[tokio::test]
async fn provider_cancellation_after_an_ambiguous_write_preserves_recovery() {
    let lab = Lab::new();
    lab.settings
        .lock()
        .unwrap()
        .settings
        .capture
        .segment_seconds = Some(1);
    *lab.attest.lock().unwrap() = Some(true);
    *lab.outcome.lock().unwrap() = DeliveryOutcome::OutcomeUnknown;
    lab.answers.lock().unwrap().extend([
        Ok("one".into()),
        Ok("First".into()),
        Err(ProviderError::Cancelled),
    ]);
    let app = lab.client().await;
    let id = app.start().await;
    let mut data = frame(0);
    data.samples = data.samples.repeat(12);
    lab.capture.send(Ok(data)).await;
    assert!(matches!(
        app.run(Dictation(DictationCommand::Stop(id))).await,
        Err(OperationError::DeliveryUnknown)
    ));
    assert_eq!(&*lab.delivered.lock().unwrap(), &["First"]);
    assert!(lab.clipboard.lock().unwrap().is_empty());
    let rows = lab.records.lock().unwrap();
    assert_eq!(rows.len(), 1);
    assert_eq!(rows[0].delivery, Some(DeliveryStatus::Unknown));
    assert_eq!(rows[0].final_text, "First");
}
