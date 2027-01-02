use super::*;
use openless_dictation_contract::HostEffect;

#[tokio::test]
async fn effective_capture_settings_change_samples_host_effects_and_finish_on_enter() {
    let lab = Lab::new();
    {
        let mut prefs = lab.settings.lock().unwrap();
        let p = &mut prefs.settings;
        p.desktop.debug_audio = true;
        p.desktop.archive_raw = true;
        p.desktop.archive_processed = true;
        p.desktop.display_target = DisplayTarget::MainScreen;
        p.capture.dsp.gain_db = 6;
        p.capture.enter_to_finish = true;
        p.capture.shortcuts = vec![(
            HotkeyAction::Dictation,
            Shortcut {
                chord: vec![Key::Named("F6".into())],
                gesture: Gesture::Toggle,
            },
        )];
        p.capture.mute_during_recording = true;
        p.capture.insertion.auto_enter = true;
        p.capture.insertion.auto_enter_delay_ms = 77;
        p.capture.polish_skip_chars = 32;
    }
    let app = lab.client().await;
    lab.keys
        .send(Ok(KeyEvent {
            key: Key::Named("F6".into()),
            pressed: true,
            at: MonotonicTick(1),
        }))
        .await;
    settle(|| lab.enter.load(SeqCst)).await;
    let Projection::Dictation(DictationState::Listening { session: id, .. }) =
        app.view(SnapshotRequest::Dictation).await
    else {
        panic!()
    };
    lab.capture.send(Ok(frame(0))).await;
    lab.keys
        .send(Ok(KeyEvent {
            key: Key::Named("Enter".into()),
            pressed: true,
            at: MonotonicTick(122),
        }))
        .await;
    assert!(lab.enter.load(SeqCst));
    lab.keys
        .send(Ok(KeyEvent {
            key: Key::FinishRecording,
            pressed: true,
            at: MonotonicTick(123),
        }))
        .await;
    settle(|| !lab.records.lock().unwrap().is_empty()).await;
    assert_eq!(lab.requests.lock().unwrap().len(), 1);
    assert!(!lab.enter.load(SeqCst));
    let effects = lab.effects.lock().unwrap();
    assert!(effects.iter().any(|v|matches!(v,HostEffect::BeginCapture{session,mute:true,cue:true,display:DisplayTarget::MainScreen,..} if *session==id)));
    assert!(effects.contains(&HostEffect::EndCapture {
        session: id,
        cue: true
    }));
    assert!(effects.contains(&HostEffect::AutoEnter {
        edit: EditReceipt(15),
        delay_ms: 77
    }));
    let archive = lab.archives.lock().unwrap();
    assert_eq!(archive.len(), 2);
    let raw = archive
        .iter()
        .find(|(processed, _)| !*processed)
        .unwrap()
        .1
        .samples[12];
    let processed = archive
        .iter()
        .find(|(processed, _)| *processed)
        .unwrap()
        .1
        .samples[12];
    assert!((processed / raw - 1.995).abs() < 0.01);
}

#[tokio::test]
async fn voice_commands_remove_commands_and_refuse_unwoken_speech() {
    let lab = Lab::new();
    {
        let mut p = lab.settings.lock().unwrap();
        p.settings.voice_activation = true;
        p.settings.capture.wake_phrase = Some("Start".into());
        p.settings.capture.finish_phrase = Some("Send".into());
        p.settings.capture.polish_skip_chars = 64;
    }
    lab.wake_answers.lock().unwrap().extend([
        Ok(Some("private speech".into())),
        Ok(Some("Ｓｔａｒｔ".into())),
    ]);
    lab.answers
        .lock()
        .unwrap()
        .push_back(Ok("Hello send!".into()));
    let app = lab.client().await;
    lab.capture.send(Ok(frame(0))).await;
    settle(|| lab.wake_input.lock().unwrap().len() == 1).await;
    assert!(lab.requests.lock().unwrap().is_empty());
    lab.capture.send(Ok(frame(1))).await;
    settle(|| lab.key_capture.load(SeqCst)).await;
    let Projection::Dictation(DictationState::Listening { session, .. }) =
        app.view(SnapshotRequest::Dictation).await
    else {
        panic!()
    };
    lab.capture.send(Ok(frame(0))).await;
    app.done(Dictation(DictationCommand::Stop(session))).await;
    assert_eq!(&*lab.delivered.lock().unwrap(), &["Hello"]);
    assert_eq!(lab.records.lock().unwrap().len(), 1);
    assert!(lab.archives.lock().unwrap().is_empty());
}

#[tokio::test]
async fn staging_credentials_never_overwrites_live_keys_or_crosses_destinations() {
    let lab = Lab::new();
    let app = lab.client().await;
    let draft = |action, channel| ChannelDraft {
        action,
        expected_revision: Revision(4),
        channel,
        secret: Some(ProviderSecret::ApiKey(input("temporary"))),
    };
    let mut channel = cloud(1, ProviderRole::Asr);
    channel.name.clear();
    lab.probe_delay.arm();
    let probe = app
        .accept(draft(DraftAction::Probe, channel.clone()))
        .await
        .unwrap();
    settle(|| lab.probe_delay.entered.load(SeqCst)).await;
    app.done(Cancel(probe.id)).await;
    assert!(matches!(probe.result.await, Err(OperationError::Cancelled)));
    assert!(lab.secrets.lock().unwrap().is_empty());
    lab.reject_save.store(true, SeqCst);
    assert!(
        app.run(draft(DraftAction::Save, channel.clone()))
            .await
            .is_err()
    );
    assert!(lab.secrets.lock().unwrap().is_empty());
    app.done(draft(DraftAction::Save, channel)).await;
    assert_eq!(lab.secrets.lock().unwrap().len(), 1);
    let mut cfg = lab.channels.lock().unwrap().clone();
    assert!(!cfg.channels[0].name.is_empty());
    if let ChannelTarget::Cloud(c) = &mut cfg.channels[0].target {
        c.endpoint = Some("https://wrong.invalid".into());
    }
    assert!(matches!(
        app.run(Providers(ProviderCommand::SaveConfiguration(cfg)))
            .await,
        Err(OperationError::InvalidInput)
    ));
    assert_eq!(lab.secrets.lock().unwrap().len(), 1);
    app.done(Sync(SyncCommand::ConfigureWebDav {
        endpoint: "https://original.invalid".into(),
        username: None,
        secret: input("dav"),
        scopes: [Scope::Core].into(),
    }))
    .await;
    let Projection::Sync(SyncState::AwaitingDisclosure(p)) = app.view(SnapshotRequest::Sync).await
    else {
        panic!()
    };
    let Destination::WebDav { account, .. } = p.config.destination.clone() else {
        panic!()
    };
    assert!(
        app.run(Sync(SyncCommand::Configure {
            destination: DestinationInput::WebDav {
                address: input("https://wrong.invalid"),
                account
            },
            scopes: [Scope::Core].into()
        }))
        .await
        .is_err()
    );
    assert!(
        matches!(app.view(SnapshotRequest::Sync).await,Projection::Sync(SyncState::AwaitingDisclosure(now)) if now==p)
    );
}

#[tokio::test]
async fn record_bound_corrections_and_independent_retention_do_not_cross_contexts() {
    let lab = Lab::new();
    {
        let mut p = lab.settings.lock().unwrap();
        p.settings.desktop.history_limit = Some(5);
        p.settings.desktop.audio_limit = Some(1);
    }
    let app = lab.client().await;
    for _ in 0..6 {
        let id = app.start().await;
        lab.capture.send(Ok(frame(0))).await;
        app.done(Dictation(DictationCommand::Stop(id))).await;
    }
    let records = lab.records.lock().unwrap().clone();
    assert_eq!(records.len(), 5);
    assert_eq!(lab.audio.lock().unwrap().len(), 1);
    for record in &records {
        app.done(Knowledge(KnowledgeCommand::LearnEdit {
            record: record.id,
            expected_revision: record.revision,
            corrected: "Felix arrived".into(),
        }))
        .await;
    }
    let Projection::Knowledge(k) = app.view(SnapshotRequest::Knowledge).await else {
        panic!()
    };
    for record in records {
        assert!(k.suggestions.iter().any(|v| v.record == Some(record.id)))
    }
}

#[tokio::test]
async fn late_binding_notices_permission_reactivation_and_diagnostics_share_state() {
    let lab = Lab::new();
    lab.settings.lock().unwrap().settings.capture.microphone = Some("lost".into());
    lab.document.store(false, SeqCst);
    let app = App(lab
        .launch_with(CliIntent::OpenSettings)
        .await
        .unwrap()
        .unwrap());
    let Projection::Startup(status) = app.view(SnapshotRequest::Startup).await else {
        panic!()
    };
    assert!(status.open_settings);
    assert!(
        status
            .errors
            .contains(&OperationError::Audio(AudioError::DeviceLost))
    );
    app.done(Lifecycle(LifecycleCommand::AcknowledgeStartup(
        status.generation,
    )))
    .await;
    let Projection::Startup(still_pending) = app.view(SnapshotRequest::Startup).await else {
        panic!()
    };
    assert!(!still_pending.open_settings);
    assert_eq!(still_pending.errors, status.errors);
    assert_eq!(still_pending.error_generation, status.error_generation);
    app.done(Lifecycle(LifecycleCommand::AcknowledgeStartup(
        status.error_generation,
    )))
    .await;
    assert!(
        matches!(app.view(SnapshotRequest::Startup).await,Projection::Startup(s) if s.errors.is_empty()&&!s.open_settings)
    );
    assert!(matches!(
        app.view(SnapshotRequest::Guide).await,
        Projection::Guide(GuideState {
            action: GuideAction::Authorize(Permission::DocumentAccess),
            ..
        })
    ));
    assert!(matches!(
        app.run(Lifecycle(LifecycleCommand::Diagnose(Diagnostic::Cursor)))
            .await,
        Err(OperationError::Platform(PlatformError::PermissionDenied))
    ));
    lab.document.store(true, SeqCst);
    app.done(Lifecycle(LifecycleCommand::RecheckPermissions))
        .await;
    assert!(matches!(
        app.view(SnapshotRequest::Guide).await,
        Projection::Guide(GuideState { step: None, .. })
    ));
    assert!(matches!(
        app.run(Lifecycle(LifecycleCommand::Diagnose(Diagnostic::Cursor)))
            .await,
        Ok(OperationOutput::Diagnostic(DiagnosticResult::Cursor {
            writable: true,
            ..
        }))
    ));
    assert!(
        matches!(app.run(Lifecycle(LifecycleCommand::Diagnose(Diagnostic::Hotwords))).await,Ok(OperationOutput::Diagnostic(DiagnosticResult::Hotwords(v))) if v==["Ferris"])
    );
    lab.keys.close();
    assert!(matches!(
        app.run(Lifecycle(LifecycleCommand::Diagnose(
            Diagnostic::RetryHotkeys
        )))
        .await,
        Ok(OperationOutput::Diagnostic(DiagnosticResult::HotkeysReady))
    ));
    assert!(lab.keys.active());
    lab.granted.store(false, SeqCst);
    app.done(Lifecycle(LifecycleCommand::RecheckPermissions))
        .await;
    assert!(matches!(
        app.accept(start()).await,
        Err(CommandError::PermissionDenied)
    ));
    lab.granted.store(true, SeqCst);
    app.done(Lifecycle(LifecycleCommand::RecheckPermissions))
        .await;
    settle(|| lab.keys.active()).await;
}

#[tokio::test]
async fn overlapping_shortcuts_do_not_steal_input_and_voice_actions_require_approval() {
    let lab = Lab::new();
    let chord = |name: &str| Shortcut {
        gesture: Gesture::Hold,
        chord: vec![Key::Named(name.into())],
    };
    {
        let mut p = lab.settings.lock().unwrap();
        p.settings.capture.shortcuts = vec![
            (HotkeyAction::Qa, chord("F8")),
            (HotkeyAction::LessComputerVoice, chord("F9")),
            (HotkeyAction::SelectionVoice, chord("F10")),
        ];
        p.settings.capture.computer_server = "editor".into();
        p.settings.capture.computer_tool = "insert".into();
    }
    let app = lab.client().await;
    let user = app.start().await;
    let key = |name: &str, pressed, n| {
        Ok(KeyEvent {
            key: Key::Named(name.into()),
            pressed,
            at: MonotonicTick(n),
        })
    };
    lab.keys.send(key("F8", true, 1)).await;
    lab.keys.send(key("F8", false, 2)).await;
    assert!(
        matches!(app.view(SnapshotRequest::Dictation).await,Projection::Dictation(DictationState::Listening{session,..}) if session==user)
    );
    app.done(Dictation(DictationCommand::Cancel(user))).await;
    lab.keys.send(key("F9", true, 3)).await;
    lab.capture.send(Ok(frame(0))).await;
    lab.keys.send(key("F9", false, 4)).await;
    let Projection::Assist(AssistState::AwaitingApproval(request)) =
        app.view(SnapshotRequest::Assist).await
    else {
        panic!("missing voice approval")
    };
    assert!(lab.actions.lock().unwrap().is_empty());
    app.done(Assist(AssistCommand::Confirm(request.operation)))
        .await;
    assert!(
        matches!(lab.actions.lock().unwrap().as_slice(),[Action::Computer{arguments,..}] if arguments[0].1=="Ferris arrived")
    );
    lab.keys.send(key("F10", true, 5)).await;
    lab.capture.send(Ok(frame(0))).await;
    lab.keys.send(key("F10", false, 6)).await;
    assert!(matches!(
        app.view(SnapshotRequest::Assist).await,
        Projection::Assist(AssistState::Reviewing { .. })
    ));
    assert!(lab.delivered.lock().unwrap().is_empty());
}

#[tokio::test]
async fn provider_context_is_opt_in_bounded_and_independent_of_translation_target() {
    let lab = Lab::new();
    {
        let mut p = lab.settings.lock().unwrap();
        p.settings.capture.polish_context_minutes = 3;
        p.settings.capture.insertion.at_cursor = true;
        p.settings.capture.insertion.cursor_context = false;
        p.settings.capture.working_languages =
            vec![LanguageTag("de".into()), LanguageTag("zh".into())];
    }
    lab.answers.lock().unwrap().extend(
        [
            "Opening",
            "Earlier phrase",
            "Following",
            "Edited",
            "Next",
            "Fresh",
        ]
        .map(|s| Ok(s.into())),
    );
    let app = lab.client().await;
    for sequence in 0..3 {
        if sequence != 0 {
            let mut cfg = lab.channels.lock().unwrap().clone();
            if let ChannelTarget::Cloud(target) = &mut cfg.channels[1].target {
                target.advanced.context_minutes = Some(if sequence == 1 { 3 } else { 0 });
            }
            app.done(Providers(ProviderCommand::SaveConfiguration(cfg)))
                .await;
        }
        let id = app.start().await;
        lab.capture.send(Ok(frame(0))).await;
        app.done(Dictation(DictationCommand::Stop(id))).await;
    }
    {
        let requests = lab.requests.lock().unwrap();
        assert!(requests[3].1.join(" ").contains("Earlier phrase"));
        assert!(!requests[5].1.join(" ").contains("Earlier phrase"));
        assert!(requests[1].1.join(" ").contains("de, zh"));
    }
    let Projection::Report(stats) = app
        .view(SnapshotRequest::Report(TimeRange {
            start_inclusive: WallTimestamp(0),
            end_exclusive: WallTimestamp(7000),
        }))
        .await
    else {
        panic!()
    };
    assert_eq!(stats.providers["openai"].cached_input_tokens, Some(18));
    assert_eq!(stats.providers["openai"].cache_write_tokens, Some(6));
}

#[tokio::test]
async fn search_keeps_previous_key_on_invalid_rebinding_and_requires_a_key_for_paid_services() {
    let lab = Lab::new();
    let app = lab.client().await;
    let settings = SearchSettings {
        service: SearchService::Tavily,
        endpoint: Some("https://first.invalid".into()),
        credential: None,
    };
    let configure = |settings, secret, revision| ConfigureSearch {
        settings,
        secret,
        expected_revision: Revision(revision),
    };
    assert!(app.run(configure(settings.clone(), None, 3)).await.is_err());
    app.done(configure(settings, Some(input("temporary")), 3))
        .await;
    let saved = lab.settings.lock().unwrap().settings.desktop.search.clone();
    let mut hostile = saved.clone();
    hostile.endpoint = Some("https://other.invalid".into());
    assert!(app.run(configure(hostile, None, 4)).await.is_err());
    assert_eq!(lab.settings.lock().unwrap().settings.desktop.search, saved);
    assert_eq!(lab.secrets.lock().unwrap().len(), 1);
}

#[tokio::test]
async fn remote_pin_is_private_rotates_and_never_readmits_a_revoked_device() {
    let lab = Lab::new();
    let app = lab.client().await;
    assert!(app.run(GenerateRemotePin).await.is_err());
    let config = RemoteConfig {
        enabled: true,
        port: 9123,
        mode: RemoteMode::Hold,
        revoked: vec![],
    };
    app.done(Remote(RemoteCommand::Configure(config.clone())))
        .await;
    let Projection::RemoteService(service) = app.view(SnapshotRequest::RemoteService).await else {
        panic!()
    };
    assert!(service.running && service.fingerprint.is_some());
    assert_eq!(service.urls, ["https://fixture.invalid:9123"]);
    let mut stream = app.0.subscribe(app.cursor().await).await.unwrap();
    let first = app.accept(GenerateRemotePin).await.unwrap();
    assert!(matches!(first.result.await,Ok(OperationOutput::RemotePin(v,_)) if &*v.0==b"123456"));
    loop {
        match next(&mut stream).await.unwrap().unwrap().payload {
            EventPayload::OperationCompleted(id) if id == first.id => break,
            EventPayload::Changed(Feature::Remote) => {}
            _ => panic!("PIN rotation published an unrelated event"),
        }
    }
    assert!(matches!(
        app.view(SnapshotRequest::Remote).await,
        Projection::Remote(RemoteState::Pairing {
            expires_at: MonotonicTick(300000000010),
            ..
        })
    ));
    assert!(
        matches!(app.run(GenerateRemotePin).await,Ok(OperationOutput::RemotePin(v,_)) if &*v.0==b"123457")
    );
    let peer = DeviceId(66);
    let attempt = |op| {
        Ok(RemoteInput::Pair(PairingAttempt {
            origin: None,
            operation: OperationId(op),
            peer,
            pin: input("123457"),
        }))
    };
    lab.incoming.send(attempt(1)).await;
    settle(|| {
        matches!(
            lab.replies.lock().unwrap().last(),
            Some(RemoteReply::Pairing {
                decision: PairingDecision::Accepted,
                ..
            })
        )
    })
    .await;
    assert!(app.run(GenerateRemotePin).await.is_err());
    app.done(Remote(RemoteCommand::Revoke(peer))).await;
    assert!(
        lab.settings
            .lock()
            .unwrap()
            .settings
            .desktop
            .remote
            .revoked
            .contains(&peer)
    );
    drop(app);
    let app = lab.client().await;
    app.done(Remote(RemoteCommand::EnablePairing {
        generation: openless_values::Generation(1),
        pin: input("123457"),
        expires_at: MonotonicTick(1000),
    }))
    .await;
    lab.incoming.send(attempt(2)).await;
    settle(|| {
        matches!(
            lab.replies.lock().unwrap().last(),
            Some(RemoteReply::Pairing {
                operation: OperationId(2),
                decision: PairingDecision::Rejected
            })
        )
    })
    .await;
    app.done(Remote(RemoteCommand::Configure(RemoteConfig {
        enabled: false,
        ..config
    })))
    .await;
    assert!(!lab.incoming.active());
    assert!(lab.secrets.lock().unwrap().is_empty());
}

#[tokio::test]
async fn cursor_following_is_explicit_and_never_mixes_privileged_context() {
    for (follow, drift) in [(false, true), (true, true), (false, false)] {
        let lab = Lab::new();
        lab.settings
            .lock()
            .unwrap()
            .settings
            .capture
            .insertion
            .at_cursor = follow;
        let app = lab.client().await;
        let id = app.start().await;
        assert!(lab.selections.load(SeqCst) > 0);
        if drift {
            lab.target.store(88, SeqCst);
            *lab.scene.lock().unwrap() = "other".into();
        }
        lab.capture.send(Ok(frame(0))).await;
        app.done(Dictation(DictationCommand::Stop(id))).await;
        let paste = follow || !drift;
        assert_eq!(lab.delivered.lock().unwrap().len(), usize::from(paste));
        assert_eq!(lab.clipboard.lock().unwrap().len(), usize::from(!paste));
        let prompt = lab.requests.lock().unwrap().last().unwrap().1.join(" ");
        assert_eq!(prompt.contains("Original"), !follow && !drift);
        assert!(!prompt.contains("Other application"));
    }
}

#[tokio::test]
async fn an_expired_document_permission_forces_clipboard_without_rereading_the_cursor() {
    let lab = Lab::new();
    let app = lab.client().await;
    let id = app.start().await;
    let reads = lab.selections.load(SeqCst);
    lab.document.store(false, SeqCst);
    lab.capture.send(Ok(frame(0))).await;
    app.done(Dictation(DictationCommand::Stop(id))).await;
    assert_eq!(lab.selections.load(SeqCst), reads);
    assert_eq!(lab.clipboard.lock().unwrap().len(), 1);
    assert!(lab.delivered.lock().unwrap().is_empty());
}

#[tokio::test]
async fn a_rejected_oauth_save_discards_the_staged_generation() {
    let lab = Lab::new();
    let app = lab.client().await;
    let id = ChannelId(500);
    app.run(Providers(ProviderCommand::BeginSignIn(id)))
        .await
        .unwrap();
    let OperationOutput::ProviderAccount(AccountResult::SignedIn { credential, .. }) = app
        .run(Providers(ProviderCommand::FinishSignIn(id)))
        .await
        .unwrap()
    else {
        panic!()
    };
    let mut channel = cloud(id.0, ProviderRole::LanguageModel);
    if let ChannelTarget::Cloud(c) = &mut channel.target {
        c.service = ServiceId("chatgpt_siwc".into());
        c.credential = Some(credential);
    }
    lab.reject_save.store(true, SeqCst);
    assert!(
        app.run(ChannelDraft {
            action: DraftAction::Save,
            expected_revision: Revision(4),
            channel,
            secret: None
        })
        .await
        .is_err()
    );
    assert!(
        lab.staged_grants.lock().unwrap().is_empty() && lab.saved_grants.lock().unwrap().is_empty()
    );
}

#[tokio::test]
async fn revoked_document_context_is_not_resent_on_followup() {
    let lab = Lab::new();
    let app = lab.client().await;
    let ask = |conversation| {
        Assist(AssistCommand::Ask {
            conversation,
            prompt: Prompt::Text("Explain".into()),
            allow_web_fallback: false,
            attachments: vec![],
        })
    };
    app.done(ask(None)).await;
    let Projection::Assist(AssistState::Conversation { session, .. }) =
        app.view(SnapshotRequest::Assist).await
    else {
        panic!()
    };
    lab.document.store(false, SeqCst);
    app.done(ask(Some(session))).await;
    let requests = lab.requests.lock().unwrap();
    assert!(requests[0].1.join(" ").contains("Original"));
    assert!(!requests[1].1.join(" ").contains("Original"));
}

#[tokio::test]
async fn superseded_settings_report_actual_revision_and_do_not_drop_the_current_proposal() {
    let lab = Lab::new();
    let app = lab.client().await;
    let saved = lab.settings.lock().unwrap().clone();
    let propose = |lang: &str| {
        let mut settings = saved.settings.clone();
        settings.language = LanguageTag(lang.into());
        Lifecycle(LifecycleCommand::ProposeSettings {
            expected_revision: saved.revision,
            settings,
        })
    };
    let first = app.accept(propose("fr")).await.unwrap();
    first.result.await.unwrap();
    let second = app.accept(propose("de")).await.unwrap();
    second.result.await.unwrap();
    assert!(matches!(
        app.run(Lifecycle(LifecycleCommand::ConfirmSettings(first.id)))
            .await,
        Err(OperationError::Conflict {
            current: Revision(3)
        })
    ));
    app.done(Lifecycle(LifecycleCommand::ConfirmSettings(second.id)))
        .await;
    assert!(
        matches!(app.view(SnapshotRequest::Preferences).await,Projection::Preferences(p) if p.settings.language.0=="de" && p.revision==Revision(4))
    );
    assert!(matches!(
        app.run(propose("it")).await,
        Err(OperationError::Conflict {
            current: Revision(4)
        })
    ));
}

#[tokio::test]
async fn stale_and_empty_voice_turns_return_control_without_standing_authority() {
    let lab = Lab::new();
    let app = lab.client().await;
    lab.answers.lock().unwrap().extend([
        Ok("...".into()),
        Ok("Translate to English".into()),
        Ok("Edited".into()),
    ]);
    for _ in 0..2 {
        app.done(Assist(AssistCommand::StartVoice(VoiceTask::Selection)))
            .await;
        let Projection::Assist(AssistState::Listening { session, .. }) =
            app.view(SnapshotRequest::Assist).await
        else {
            panic!()
        };
        lab.capture.send(Ok(frame(0))).await;
        let result = app.run(Assist(AssistCommand::StopVoice(session))).await;
        if result.is_err() {
            assert!(matches!(
                app.view(SnapshotRequest::Assist).await,
                Projection::Assist(AssistState::Idle)
            ))
        }
    }
    assert!(matches!(
        app.view(SnapshotRequest::Assist).await,
        Projection::Assist(AssistState::Reviewing { .. })
    ));
    assert!(lab.delivered.lock().unwrap().is_empty());
}

#[tokio::test]
async fn a_foreign_credential_reference_cannot_be_probed_from_an_unsaved_draft() {
    let lab = Lab::new();
    let app = lab.client().await;
    let mut channel = cloud(1, ProviderRole::Asr);
    let ChannelTarget::Cloud(target) = &mut channel.target else {
        panic!()
    };
    target.credential = Some(credentials::CredentialRef(
        "test.vault.v1/sync.account".into(),
    ));
    for action in [
        DraftAction::Probe,
        DraftAction::ListModels,
        DraftAction::Save,
    ] {
        assert!(matches!(
            app.run(ChannelDraft {
                action,
                expected_revision: Revision(4),
                channel: channel.clone(),
                secret: None
            })
            .await,
            Err(OperationError::InvalidInput)
        ));
    }
    assert!(lab.probes.lock().unwrap().is_empty());
}
