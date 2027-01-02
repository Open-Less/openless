use super::*;

#[tokio::test]
async fn only_the_primary_migrates_and_failed_migration_never_exposes_the_profile() {
    let lab = Lab::new();
    lab.forwarded.store(true, SeqCst);
    assert!(lab.launch().await.unwrap().is_none());
    assert!(!lab.migrated.load(SeqCst));
    lab.forwarded.store(false, SeqCst);
    lab.broken.store(true, SeqCst);
    let app = lab.client().await;
    assert!(matches!(
        app.view(SnapshotRequest::Lifecycle).await,
        Projection::Lifecycle(LifecycleState::MigrationFailed(
            MigrationError::CommitFailed
        ))
    ));
    assert!(matches!(
        app.0.snapshot(SnapshotRequest::Knowledge).await,
        Err(QueryError::Unavailable)
    ));
    assert!(matches!(
        app.accept(start()).await,
        Err(CommandError::Unavailable)
    ));
    app.done(Lifecycle(LifecycleCommand::Dispatch(CliIntent::Quit)))
        .await;
    assert!(matches!(
        app.view(SnapshotRequest::Lifecycle).await,
        Projection::Lifecycle(LifecycleState::ShuttingDown)
    ));
    assert!(matches!(
        app.0.snapshot(SnapshotRequest::Knowledge).await,
        Err(QueryError::Unavailable)
    ));
}

#[tokio::test]
async fn provider_configuration_credentials_voice_and_settings_are_applied_only_after_confirmation()
{
    let lab = Lab::new();
    let app = lab.client().await;
    let OperationOutput::Credential(key) = app
        .run(StoreCredential {
            purpose: credentials::SecretPurpose::Provider(ChannelId(5)),
            input: input("private"),
        })
        .await
        .unwrap()
    else {
        panic!()
    };
    let Projection::Providers(s) = app.view(SnapshotRequest::Providers).await else {
        panic!()
    };
    let mut desired = s.configuration;
    let mut tts = cloud(5, ProviderRole::Tts);
    if let ChannelTarget::Cloud(c) = &mut tts.target {
        c.credential = Some(key.clone())
    }
    desired.channels.push(tts);
    app.done(Providers(ProviderCommand::SaveConfiguration(
        desired.clone(),
    )))
    .await;
    assert!(matches!(
        app.run(Providers(ProviderCommand::SaveConfiguration(desired)))
            .await,
        Err(OperationError::Conflict {
            current: Revision(5)
        })
    ));
    app.done(Providers(ProviderCommand::Probe(ChannelId(1))))
        .await;
    assert_eq!(&*lab.probes.lock().unwrap(), &["openai"]);
    assert!(
        matches!(app.run(Providers(ProviderCommand::ListModels(ChannelId(1)))).await,Ok(OperationOutput::ProviderModels(m)) if m[0].id.0=="recommended")
    );
    app.done(Providers(ProviderCommand::Speak {
        text: "Read this".into(),
        language: None,
        voice: None,
    }))
    .await;
    assert_eq!(lab.played.lock().unwrap()[0].0.len(), 1600);
    app.done(RemoveCredential(key)).await;
    assert!(lab.secrets.lock().unwrap().is_empty());
    let Projection::Lifecycle(LifecycleState::Running { preferences, .. }) =
        app.view(SnapshotRequest::Lifecycle).await
    else {
        panic!()
    };
    let mut settings = preferences.settings;
    settings.launch_at_login = true;
    settings.capture.microphone = Some("aux".into());
    app.done(Lifecycle(LifecycleCommand::ProposeSettings {
        settings,
        expected_revision: preferences.revision,
    }))
    .await;
    let Projection::Lifecycle(LifecycleState::Running {
        pending: Some(plan),
        ..
    }) = app.view(SnapshotRequest::Lifecycle).await
    else {
        panic!()
    };
    assert!(!lab.registered.load(SeqCst));
    assert!(lab.microphone.lock().unwrap().is_none());
    app.done(Lifecycle(LifecycleCommand::ConfirmSettings(plan.operation)))
        .await;
    assert!(lab.registered.load(SeqCst));
    assert_eq!(lab.microphone.lock().unwrap().as_deref(), Some("aux"));
    assert!(
        matches!(app.view(SnapshotRequest::Microphones).await,Projection::Microphones(devices) if devices[0].id=="aux")
    );
    app.done(Dictation(DictationCommand::SetShortcut(Shortcut {
        gesture: Gesture::Hold,
        chord: vec![Key::Alt(Side::Right)],
    })))
    .await;
    lab.keys
        .send(Ok(KeyEvent {
            key: Key::Alt(Side::Right),
            pressed: true,
            at: MonotonicTick(2),
        }))
        .await;
    lab.capture.send(Ok(frame(0))).await;
    lab.keys
        .send(Ok(KeyEvent {
            key: Key::Alt(Side::Right),
            pressed: false,
            at: MonotonicTick(300000000),
        }))
        .await;
    settle(|| !lab.delivered.lock().unwrap().is_empty()).await;
    lab.intents.send(Ok(CliIntent::ToggleDictation)).await;
    lab.capture.send(Ok(frame(0))).await;
    lab.tray.send(Ok(CliIntent::ToggleDictation)).await;
    settle(|| lab.delivered.lock().unwrap().len() == 2).await;
}

#[tokio::test]
async fn first_launch_guide_resumes_at_permission_then_validates_channels_before_advancing() {
    let lab = Lab::new();
    lab.granted.store(false, SeqCst);
    lab.settings.lock().unwrap().settings.onboarding = Onboarding::Welcome;
    let configured = lab.channels.lock().unwrap().clone();
    lab.channels.lock().unwrap().channels.clear();
    let app = lab.client().await;
    assert!(matches!(
        app.view(SnapshotRequest::Guide).await,
        Projection::Guide(GuideState {
            step: Some(GuideStep::Welcome),
            ..
        })
    ));
    app.done(Lifecycle(LifecycleCommand::SetGuideName(
        "  Taylor  ".into(),
    )))
    .await;
    app.done(Lifecycle(LifecycleCommand::AdvanceOnboarding))
        .await;
    drop(app);
    let app = lab.client().await;
    assert!(matches!(
        app.view(SnapshotRequest::Overview).await,
        Projection::Overview {
            total: 0,
            recognition_ready: false,
            polish_ready: false
        }
    ));
    let Projection::Preferences(saved) = app.view(SnapshotRequest::Preferences).await else {
        panic!()
    };
    assert_eq!(saved.settings.onboarding, Onboarding::Permissions);
    assert_eq!(saved.settings.language, LanguageTag("en".into()));
    let Projection::Guide(guide) = app.view(SnapshotRequest::Guide).await else {
        panic!()
    };
    assert_eq!(guide.step, Some(GuideStep::Microphone));
    assert!(guide.done.contains(&GuideStep::Welcome));
    assert_eq!(guide.name, "Taylor");
    assert_eq!(guide.action, GuideAction::Authorize(Permission::Microphone));
    app.done(Lifecycle(LifecycleCommand::RequestPermission(
        Permission::Microphone,
    )))
    .await;
    app.done(Providers(ProviderCommand::SaveConfiguration(configured)))
        .await;
    app.done(Lifecycle(LifecycleCommand::NavigateGuide(GuideMove::Jump(
        GuideStep::Recognition,
    ))))
    .await;
    app.done(Lifecycle(LifecycleCommand::AdvanceOnboarding))
        .await;
    assert_eq!(&*lab.probes.lock().unwrap(), &["openai"]);
    assert!(matches!(
        app.view(SnapshotRequest::Guide).await,
        Projection::Guide(GuideState {
            step: Some(GuideStep::Polish),
            ..
        })
    ));
    app.done(Lifecycle(LifecycleCommand::DismissGuide)).await;
    let id = app.start().await;
    app.done(Dictation(DictationCommand::Cancel(id))).await;
    assert!(lab.delivered.lock().unwrap().is_empty());
    app.done(Lifecycle(LifecycleCommand::ReopenGuide)).await;
    assert!(matches!(
        app.view(SnapshotRequest::Guide).await,
        Projection::Guide(GuideState {
            step: Some(GuideStep::Welcome),
            ..
        })
    ));
}

#[tokio::test]
async fn signed_update_binds_the_reviewed_artifact_and_rejects_unsigned_replacements() {
    let lab = Lab::new();
    let app = lab.client().await;
    app.done(Lifecycle(LifecycleCommand::CheckUpdates)).await;
    assert!(
        matches!(app.view(SnapshotRequest::Lifecycle).await,Projection::Lifecycle(LifecycleState::Running{update:UpdateState::Available{version},..}) if version=="2.0.0")
    );
    assert!(
        app.run(Lifecycle(LifecycleCommand::InstallUpdate {
            version: "3.0.0".into()
        }))
        .await
        .is_err()
    );
    assert!(lab.installed.lock().unwrap().is_empty());
    let install = || {
        Lifecycle(LifecycleCommand::InstallUpdate {
            version: "2.0.0".into(),
        })
    };
    lab.download_offline.store(true, SeqCst);
    assert!(matches!(
        app.run(install()).await,
        Err(OperationError::Update(UpdateError::Offline))
    ));
    assert!(matches!(
        app.view(SnapshotRequest::Lifecycle).await,
        Projection::Lifecycle(LifecycleState::Running { update: UpdateState::Available { version }, .. }) if version == "2.0.0"
    ));
    lab.download_offline.store(false, SeqCst);
    app.done(install()).await;
    *lab.available.lock().unwrap() = Some(SignedUpdate {
        version: "4.0.0".into(),
        artifact: LocationId(100),
        signature: vec![],
    });
    assert!(matches!(
        app.run(Lifecycle(LifecycleCommand::CheckUpdates)).await,
        Err(OperationError::Update(UpdateError::InvalidSignature))
    ));
    assert_eq!(&*lab.installed.lock().unwrap(), &["2.0.0"]);
}

#[tokio::test]
async fn capture_settings_roll_back_registration_and_never_switch_silently_to_unselected_devices() {
    let lab = Lab::new();
    lab.settings.lock().unwrap().settings.capture.microphone = Some("lost".into());
    let app = lab.client().await;
    assert!(matches!(
        app.run(start()).await,
        Err(OperationError::Audio(AudioError::DeviceLost))
    ));
    assert!(!lab.capture.active());
    let Projection::Lifecycle(LifecycleState::Running { preferences, .. }) =
        app.view(SnapshotRequest::Lifecycle).await
    else {
        panic!()
    };
    assert_eq!(
        preferences.settings.capture.microphone.as_deref(),
        Some("lost")
    );
    let mut settings = preferences.settings.clone();
    settings.launch_at_login = true;
    settings.capture.noise_reduction = true;
    let op = app
        .accept(Lifecycle(LifecycleCommand::ProposeSettings {
            settings,
            expected_revision: preferences.revision,
        }))
        .await
        .unwrap();
    op.result.await.unwrap();
    assert!(
        app.run(Lifecycle(LifecycleCommand::ConfirmSettings(op.id)))
            .await
            .is_err()
    );
    assert!(!lab.registered.load(SeqCst));
    assert_eq!(&*lab.settings.lock().unwrap(), &preferences);
    let mut settings = preferences.settings;
    let shortcut = Shortcut {
        gesture: Gesture::Hold,
        chord: vec![Key::Alt(Side::Right)],
    };
    settings.capture.shortcuts = vec![
        (HotkeyAction::Dictation, shortcut.clone()),
        (HotkeyAction::Qa, shortcut),
    ];
    assert!(matches!(
        app.run(Lifecycle(LifecycleCommand::ProposeSettings {
            settings,
            expected_revision: preferences.revision
        }))
        .await,
        Err(OperationError::Document(HostError::ShortcutConflict))
    ));
}

#[tokio::test]
async fn native_hooks_start_only_after_grant_and_escape_is_reserved_only_during_dictation() {
    let lab = Lab::new();
    lab.granted.store(false, SeqCst);
    {
        let mut p = lab.settings.lock().unwrap();
        p.settings.capture.quick_translate_taps = Some(1);
        p.settings.capture.shortcuts.push((
            HotkeyAction::Dictation,
            Shortcut {
                gesture: Gesture::Toggle,
                chord: vec![Key::Named("Ctrl".into())],
            },
        ));
    }
    let app = lab.client().await;
    tokio::task::yield_now().await;
    assert!(!lab.keys.active());
    app.done(Lifecycle(LifecycleCommand::RequestPermission(
        Permission::Microphone,
    )))
    .await;
    settle(|| lab.keys.active()).await;
    assert!(!lab.key_capture.load(SeqCst));
    assert!(
        lab.watched
            .lock()
            .unwrap()
            .iter()
            .any(|s| s.accepts(&Key::Shift(Side::Right)))
    );
    let key = |key, pressed, t| {
        Ok(KeyEvent {
            key,
            pressed,
            at: MonotonicTick(t),
        })
    };
    lab.keys.send(key(Key::Control(Side::Right), true, 1)).await;
    lab.keys
        .send(key(Key::Control(Side::Right), false, 2))
        .await;
    settle(|| lab.capture.active()).await;
    assert!(lab.key_capture.load(SeqCst));
    lab.keys.send(key(Key::Shift(Side::Right), true, 3)).await;
    lab.keys.send(key(Key::Shift(Side::Right), false, 4)).await;
    assert!(
        matches!(app.view(SnapshotRequest::Dictation).await,Projection::Dictation(DictationState::Listening{target,..}) if target.translate_to==Some(LanguageTag("fr".into())))
    );
    lab.keys.send(key(Key::Escape, true, 5)).await;
    settle(|| !lab.capture.active()).await;
    assert!(!lab.key_capture.load(SeqCst));
    assert!(lab.delivered.lock().unwrap().is_empty());
}

#[tokio::test]
async fn moving_a_channel_or_selecting_an_installed_model_preserves_other_roles_and_rejects_stale_edits()
 {
    let lab = Lab::new();
    let app = lab.client().await;
    let select = |revision| {
        Providers(ProviderCommand::ActivateLocal {
            model: LocalModelId("backup".into()),
            expected_revision: Revision(revision),
        })
    };
    app.done(select(4)).await;
    let Projection::Providers(state) = app.view(SnapshotRequest::Providers).await else {
        panic!()
    };
    let cfg = state.configuration;
    let backup = cfg.channels.iter().find(|c| c.id == ChannelId(3)).unwrap();
    assert_eq!(backup.priority, 0);
    assert!(backup.enabled);
    let retain = cfg.channels.iter().find(|c| c.id == ChannelId(2)).unwrap();
    assert!(matches!(
        app.run(select(4)).await,
        Err(OperationError::Conflict {
            current: Revision(5)
        })
    ));
    let reorder = |target| {
        Providers(ProviderCommand::MoveChannel {
            expected_revision: Revision(5),
            channel: ChannelId(1),
            target: ChannelId(target),
        })
    };
    assert!(matches!(
        app.run(reorder(2)).await,
        Err(OperationError::InvalidInput)
    ));
    app.done(reorder(3)).await;
    let Projection::Providers(next) = app.view(SnapshotRequest::Providers).await else {
        panic!()
    };
    assert!(next.configuration.channels.contains(retain));
    assert!(
        next.configuration
            .channels
            .iter()
            .any(|c| c.id == ChannelId(1) && c.priority == 0)
    );
}

#[tokio::test]
async fn beta_update_keeps_reviewed_channel_and_rejects_a_stable_signature() {
    let lab = Lab::new();
    let stable = lab.available.lock().unwrap().take().unwrap();
    let beta = lab.beta.lock().unwrap().take().unwrap();
    *lab.available.lock().unwrap() = Some(SignedUpdate {
        artifact: beta.artifact,
        version: beta.version.clone(),
        signature: beta.signature.clone(),
    });
    let app = lab.client().await;
    assert!(matches!(
        app.run(Lifecycle(LifecycleCommand::CheckUpdates)).await,
        Err(OperationError::Update(UpdateError::Incompatible))
    ));
    *lab.available.lock().unwrap() = Some(SignedUpdate {
        artifact: beta.artifact,
        version: beta.version.clone(),
        signature: beta.signature.clone(),
    });
    app.done(Lifecycle(LifecycleCommand::CheckChannel(
        UpdateChannel::Beta,
    )))
    .await;
    let Projection::Lifecycle(LifecycleState::Running {
        preferences,
        update: UpdateState::Available { version },
        ..
    }) = app.view(SnapshotRequest::Lifecycle).await
    else {
        panic!()
    };
    assert_eq!(version, "2.0.0-beta.1");
    let mut settings = preferences.settings;
    settings.desktop.update_channel = Some(UpdateChannel::Stable);
    let plan = app
        .accept(Lifecycle(LifecycleCommand::ProposeSettings {
            expected_revision: preferences.revision,
            settings,
        }))
        .await
        .unwrap();
    plan.result.await.unwrap();
    app.done(Lifecycle(LifecycleCommand::ConfirmSettings(plan.id)))
        .await;
    app.done(Lifecycle(LifecycleCommand::InstallUpdate { version }))
        .await;
    assert_eq!(lab.installed.lock().unwrap().as_slice(), &["2.0.0-beta.1"]);
    *lab.available.lock().unwrap() = Some(SignedUpdate {
        signature: stable.signature,
        ..beta
    });
    assert!(matches!(
        app.run(Lifecycle(LifecycleCommand::CheckChannel(
            UpdateChannel::Beta
        )))
        .await,
        Err(OperationError::Update(UpdateError::InvalidSignature))
    ));
    assert_eq!(lab.installed.lock().unwrap().len(), 1);
    assert_eq!(
        *lab.checked_channels.lock().unwrap(),
        vec![
            UpdateChannel::Stable,
            UpdateChannel::Beta,
            UpdateChannel::Beta
        ]
    );
}
