use super::*;

#[tokio::test]
async fn paired_remote_audio_obeys_sequence_and_reaches_one_delivery_without_the_microphone() {
    let lab = Lab::new();
    let app = lab.client().await;
    app.done(Remote(RemoteCommand::EnablePairing {
        generation: openless_values::Generation(1),
        pin: input("123456"),
        expires_at: MonotonicTick(500),
    }))
    .await;
    let source = RemoteSession {
        peer: DeviceId(6),
        session: SessionId(900),
    };
    let pair = |pin: &str| {
        RemoteInput::Pair(PairingAttempt {
            origin: None,
            operation: OperationId(8),
            peer: source.peer,
            pin: input(pin),
        })
    };
    lab.incoming.send(Ok(pair("000000"))).await;
    settle(|| {
        matches!(
            lab.replies.lock().unwrap().last(),
            Some(RemoteReply::Pairing {
                decision: PairingDecision::Rejected,
                ..
            })
        )
    })
    .await;
    lab.incoming.send(Ok(pair("123456"))).await;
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
    assert!(lab.secrets.lock().unwrap().is_empty());
    lab.incoming.send(Ok(RemoteInput::Start(source))).await;
    for seq in [0, 0, 1] {
        lab.incoming
            .send(Ok(RemoteInput::Audio {
                source,
                frame: frame(seq),
            }))
            .await;
    }
    lab.incoming
        .send(Ok(RemoteInput::End {
            source,
            next_sequence: SequenceNo(2),
        }))
        .await;
    settle(|| !lab.records.lock().unwrap().is_empty()).await;
    assert_eq!(
        lab.records.lock().unwrap()[0].duration,
        Duration::from_millis(200)
    );
    assert_eq!(lab.delivered.lock().unwrap().len(), 1);
    assert!(matches!(
        app.view(SnapshotRequest::Remote).await,
        Projection::Remote(RemoteState::Paired(DeviceId(6)))
    ));
    app.done(Remote(RemoteCommand::Disconnect(source.peer)))
        .await;
    assert!(matches!(
        lab.replies.lock().unwrap().last(),
        Some(RemoteReply::Disconnect(DeviceId(6)))
    ));
}

#[tokio::test]
async fn consent_is_exact_private_outputs_stay_private_and_disconnect_preserves_local_records() {
    let lab = Lab::new();
    let app = lab.client().await;
    let configure = |scopes| {
        Sync(SyncCommand::Configure {
            destination: DestinationInput::Official,
            scopes,
        })
    };
    assert!(matches!(
        app.run(configure([Scope::History, Scope::Credentials].into()))
            .await,
        Err(OperationError::InvalidInput)
    ));
    assert!(matches!(
        app.view(SnapshotRequest::Sync).await,
        Projection::Sync(SyncState::Disconnected)
    ));
    app.done(configure([Scope::Core].into())).await;
    let Projection::Sync(SyncState::AwaitingDisclosure(p)) = app.view(SnapshotRequest::Sync).await
    else {
        panic!()
    };
    assert!(matches!(
        app.run(Sync(SyncCommand::Perform(SyncOperation::Synchronize)))
            .await,
        Err(OperationError::Sync(SyncError::ConsentRequired))
    ));
    app.done(configure([Scope::Core, Scope::History].into()))
        .await;
    assert!(
        app.run(Sync(SyncCommand::AcceptDisclosure {
            proposal: p.revision
        }))
        .await
        .is_err()
    );
    assert!(lab.syncing.lock().unwrap().is_empty());
    let Projection::Sync(SyncState::AwaitingDisclosure(p)) = app.view(SnapshotRequest::Sync).await
    else {
        panic!()
    };
    app.done(Sync(SyncCommand::AcceptDisclosure {
        proposal: p.revision,
    }))
    .await;
    assert!(
        matches!(app.run(Sync(SyncCommand::Perform(SyncOperation::Create))).await,Ok(OperationOutput::RecoveryPhrase(v,_)) if &*v.0==b"private")
    );
    assert!(
        matches!(app.run(Sync(SyncCommand::Perform(SyncOperation::RequestPairing))).await,Ok(OperationOutput::Pairing(v)) if &*v.0==b"invitation")
    );
    app.done(Sync(SyncCommand::Perform(SyncOperation::Synchronize)))
        .await;
    assert_eq!(lab.syncing.lock().unwrap().last().unwrap().0, p);
    assert!(
        matches!(app.view(SnapshotRequest::Sync).await,Projection::Sync(SyncState::Ready{devices,..}) if devices==[DeviceId(5)])
    );
    app.done(Sync(SyncCommand::Disconnect)).await;
    assert!(matches!(
        app.view(SnapshotRequest::Sync).await,
        Projection::Sync(SyncState::Disconnected)
    ));
    assert!(
        matches!(app.view(SnapshotRequest::Knowledge).await,Projection::Knowledge(k) if k.vocabulary[0].term=="Ferris")
    );
}
#[tokio::test]
async fn marketplace_device_login_download_archive_and_publication_share_one_style_library() {
    let lab = Lab::new();
    let app = lab.client().await;
    let OperationOutput::Listings(p) = app
        .run(Marketplace(MarketplaceCommand::Browse(MarketplaceQuery {
            search: Some("Shared".into()),
            scope: ListingScope::All,
            sort: ListingSort::Recent,
            page: page(),
        })))
        .await
        .unwrap()
    else {
        panic!()
    };
    let item = &p.items[0];
    let like = || {
        Marketplace(MarketplaceCommand::SetLiked {
            listing: item.id.clone(),
            liked: true,
        })
    };
    assert!(matches!(
        app.run(like()).await,
        Err(OperationError::Marketplace(
            MarketplaceError::AuthenticationRequired
        ))
    ));
    let OperationOutput::SignIn(auth) = app
        .run(Marketplace(MarketplaceCommand::BeginSignIn))
        .await
        .unwrap()
    else {
        panic!()
    };
    assert!(matches!(
        app.run(Marketplace(MarketplaceCommand::PollSignIn(auth.flow)))
            .await,
        Ok(OperationOutput::SignInStatus(SignInStatus::Authorized))
    ));
    assert!(
        matches!(app.view(SnapshotRequest::Marketplace).await,Projection::Marketplace(MarketplaceState{account:Some(a)}) if a.username=="Ada")
    );
    assert!(matches!(app.run(like()).await,Ok(OperationOutput::Listing(l)) if l.liked_by_viewer));
    app.done(Marketplace(MarketplaceCommand::Download(item.id.clone())))
        .await;
    let Projection::Knowledge(k) = app.view(SnapshotRequest::Knowledge).await else {
        panic!()
    };
    let shared = k
        .styles
        .iter()
        .find(|p| p.document.name == "Shared")
        .unwrap();
    let OperationOutput::ExportedStyle(bytes) = app
        .run(Knowledge(KnowledgeCommand::ExportStyle(shared.id)))
        .await
        .unwrap()
    else {
        panic!()
    };
    app.done(Knowledge(KnowledgeCommand::ImportArchive {
        expected_revision: k.revision,
        bytes,
    }))
    .await;
    assert!(matches!(
        app.run(Marketplace(MarketplaceCommand::Publish {
            listing: None,
            style: shared.id,
            metadata: item.metadata.clone()
        }))
        .await,
        Ok(OperationOutput::Listing(_))
    ));
    assert_eq!(
        lab.listing.lock().unwrap().as_ref().unwrap().document,
        style("Shared")
    );
    app.done(Marketplace(MarketplaceCommand::DeleteListing(
        item.id.clone(),
    )))
    .await;
    assert!(lab.listing.lock().unwrap().is_none());
    app.done(Marketplace(MarketplaceCommand::SignOut)).await;
    assert!(!lab.signed_in.load(SeqCst));
}

#[tokio::test]
async fn remote_listener_lifetime_matches_pairing_and_authenticated_session() {
    let lab = Lab::new();
    let app = lab.client().await;
    tokio::task::yield_now().await;
    assert!(!lab.incoming.active());
    let enable = |until| {
        Remote(RemoteCommand::EnablePairing {
            generation: openless_values::Generation(1),
            pin: input("123456"),
            expires_at: MonotonicTick(until),
        })
    };
    app.done(Remote(RemoteCommand::BeginPairing(input("246810"))))
        .await;
    let Projection::Remote(RemoteState::Pairing { expires_at, .. }) =
        app.view(SnapshotRequest::Remote).await
    else {
        panic!()
    };
    assert_eq!(
        expires_at.0,
        lab.time.borrow().saturating_add(120_000_000_000)
    );
    app.done(enable(50)).await;
    assert!(lab.incoming.active());
    lab.time.send_replace(50);
    settle(|| !lab.incoming.active()).await;
    assert!(lab.secrets.lock().unwrap().is_empty());
    assert!(matches!(
        app.view(SnapshotRequest::Remote).await,
        Projection::Remote(RemoteState::Offline)
    ));
    app.done(enable(80)).await;
    app.done(Remote(RemoteCommand::DisablePairing)).await;
    assert!(!lab.incoming.active());
    app.done(enable(100)).await;
    lab.incoming
        .send(Ok(RemoteInput::Pair(PairingAttempt {
            origin: None,
            operation: OperationId(17),
            peer: DeviceId(3),
            pin: input("123456"),
        })))
        .await;
    settle(|| !lab.replies.lock().unwrap().is_empty()).await;
    lab.time.send_replace(101);
    tokio::task::yield_now().await;
    assert!(lab.incoming.active());
    app.done(Remote(RemoteCommand::Disconnect(DeviceId(3))))
        .await;
    assert!(!lab.incoming.active());
}

#[tokio::test]
async fn renewal_of_disclosure_invalidates_prior_consent_before_any_network_work() {
    let lab = Lab::new();
    let saved = DisclosureProposal {
        revision: Revision(11),
        disclosure: Revision(6),
        config: SyncConfig {
            destination: Destination::Official,
            scopes: [Scope::Core].into(),
        },
    };
    *lab.sync.lock().unwrap() = (
        Revision(12),
        openless_sync_contract::SyncSettings::Accepted(Consent(saved.clone())),
    );
    let app = lab.client().await;
    let Projection::Sync(SyncState::AwaitingDisclosure(fresh)) =
        app.view(SnapshotRequest::Sync).await
    else {
        panic!()
    };
    assert_eq!(fresh.config, saved.config);
    assert_eq!(fresh.disclosure, Revision(7));
    assert_ne!(fresh.revision, saved.revision);
    assert!(matches!(
        app.run(Sync(SyncCommand::Perform(SyncOperation::Synchronize)))
            .await,
        Err(OperationError::Sync(SyncError::ConsentRequired))
    ));
    assert!(lab.syncing.lock().unwrap().is_empty());
    assert!(matches!(
        app.run(Sync(SyncCommand::Configure {
            destination: DestinationInput::WebDav {
                address: input("invalid target"),
                account: credentials::CredentialRef("private".into())
            },
            scopes: [Scope::Core].into()
        }))
        .await,
        Err(OperationError::Sync(SyncError::InvalidData))
    ));
    assert!(
        matches!(app.view(SnapshotRequest::Sync).await,Projection::Sync(SyncState::AwaitingDisclosure(p)) if p==fresh)
    );
}

#[tokio::test]
async fn preset_import_deduplicates_terms_and_commits_members_together() {
    let lab = Lab::new();
    let app = lab.client().await;
    let id = VocabularyPresetId(71);
    let Projection::Knowledge(before) = app.view(SnapshotRequest::Knowledge).await else {
        panic!()
    };
    let preset = VocabularyPreset {
        id,
        name: "Glossary".into(),
        entries: vec![],
        enabled: true,
    };
    app.done(Knowledge(KnowledgeCommand::SavePresetTerms {
        expected_revision: before.revision,
        preset,
        terms: vec![" term ".into(), "term".into(), "第二".into()],
    }))
    .await;
    let Projection::Knowledge(saved) = app.view(SnapshotRequest::Knowledge).await else {
        panic!()
    };
    assert_eq!(
        saved
            .vocabulary_presets
            .iter()
            .find(|p| p.id == id)
            .unwrap()
            .entries
            .len(),
        2
    );
    app.done(Knowledge(KnowledgeCommand::ImportVocabulary {
        expected_revision: saved.revision,
        preset: Some(id),
        terms: vec!["term".into(), "第三".into()],
    }))
    .await;
    let Projection::Knowledge(after) = app.view(SnapshotRequest::Knowledge).await else {
        panic!()
    };
    assert_eq!(
        after
            .vocabulary_presets
            .iter()
            .find(|p| p.id == id)
            .unwrap()
            .entries
            .len(),
        3
    );
    assert_eq!(
        after.vocabulary.iter().filter(|v| v.term == "term").count(),
        1
    );
}

#[tokio::test]
async fn pin_generation_receiver_lifetime_and_forget_all_survive_restarts() {
    let lab = Lab::new();
    {
        let mut saved = lab.settings.lock().unwrap();
        saved.settings.desktop.remote.enabled = true;
        saved.settings.capture.enter_to_finish = true;
    }
    lab.granted.store(false, SeqCst);
    let app = lab.client().await;
    assert!(lab.receiver_calls.lock().unwrap().is_empty());
    lab.granted.store(true, SeqCst);
    for _ in 0..2 {
        app.done(Lifecycle(LifecycleCommand::RecheckPermissions))
            .await;
    }
    settle(|| lab.remote_config.lock().unwrap().enabled).await;
    assert_eq!(*lab.receiver_calls.lock().unwrap(), vec![true]);
    async fn code(app: &App) -> (String, Generation, MonotonicTick) {
        let OperationOutput::RemotePin(pin, generation) = app.run(GenerateRemotePin).await.unwrap()
        else {
            panic!()
        };
        let Projection::Remote(RemoteState::Pairing {
            generation: active,
            expires_at,
        }) = app.view(SnapshotRequest::Remote).await
        else {
            panic!()
        };
        assert_eq!(generation, active);
        (
            String::from_utf8(pin.0.to_vec()).unwrap(),
            active,
            expires_at,
        )
    }
    let (_, first, expiry) = code(&app).await;
    lab.time.send_replace(expiry.0);
    settle(|| !lab.incoming.active()).await;
    assert!(matches!(
        app.view(SnapshotRequest::Remote).await,
        Projection::Remote(RemoteState::Offline)
    ));
    let (_, second, _) = code(&app).await;
    assert_ne!(first, second);
    app.done(Remote(RemoteCommand::Restart)).await;
    assert!(lab.secrets.lock().unwrap().is_empty() && !lab.incoming.active());
    let (pin, third, _) = code(&app).await;
    assert_ne!(second, third);
    async fn pair(lab: &Lab, pin: &str, id: u64, op: u64, expected: PairingDecision) {
        lab.incoming
            .send(Ok(RemoteInput::Pair(PairingAttempt {
                origin: None,
                operation: OperationId(op),
                pin: input(pin),
                peer: DeviceId(id),
            })))
            .await;
        settle(||matches!(lab.replies.lock().unwrap().last(),Some(RemoteReply::Pairing{operation,decision}) if *operation==OperationId(op)&&*decision==expected)).await;
    }
    pair(&lab, &pin, 5, 10, PairingDecision::Accepted).await;
    let source = RemoteSession {
        peer: DeviceId(5),
        session: SessionId(67),
    };
    lab.incoming.send(Ok(RemoteInput::Start(source))).await;
    lab.incoming
        .send(Ok(RemoteInput::Audio {
            source,
            frame: frame(0),
        }))
        .await;
    settle(|| lab.key_capture.load(SeqCst)).await;
    assert!(!lab.enter.load(SeqCst));
    lab.keys
        .send(Ok(KeyEvent {
            key: Key::FinishRecording,
            pressed: true,
            at: expiry,
        }))
        .await;
    assert!(lab.key_capture.load(SeqCst));
    lab.granted.store(false, SeqCst);
    app.done(Lifecycle(LifecycleCommand::RecheckPermissions))
        .await;
    settle(|| {
        !lab.incoming.active()
            && !lab.key_capture.load(SeqCst)
            && !lab.remote_config.lock().unwrap().enabled
    })
    .await;
    assert!(!lab.capture.active());
    assert!(lab.records.lock().unwrap().is_empty() && lab.delivered.lock().unwrap().is_empty());
    lab.granted.store(true, SeqCst);
    app.done(Lifecycle(LifecycleCommand::RecheckPermissions))
        .await;
    settle(|| lab.remote_config.lock().unwrap().enabled).await;
    assert_eq!(
        *lab.receiver_calls.lock().unwrap(),
        vec![true, true, false, true]
    );
    let (pin, fourth, _) = code(&app).await;
    assert_ne!(third, fourth);
    lab.incoming
        .send(Ok(RemoteInput::Audio {
            source,
            frame: frame(1),
        }))
        .await;
    lab.incoming
        .send(Ok(RemoteInput::End {
            source,
            next_sequence: SequenceNo(2),
        }))
        .await;
    assert!(lab.requests.lock().unwrap().is_empty());
    lab.remembered
        .lock()
        .unwrap()
        .extend([5, 6].into_iter().map(|id| RemoteDevice {
            id: DeviceId(id),
            name: format!("Peer {id}"),
        }));
    pair(&lab, &pin, 5, 11, PairingDecision::Accepted).await;
    app.done(Remote(RemoteCommand::Disconnect(DeviceId(5))))
        .await;
    assert!(
        lab.settings
            .lock()
            .unwrap()
            .settings
            .desktop
            .remote
            .revoked
            .is_empty()
    );
    let (pin, _, _) = code(&app).await;
    pair(&lab, &pin, 5, 12, PairingDecision::Accepted).await;
    app.done(Remote(RemoteCommand::ForgetAll)).await;
    assert!(lab.remembered.lock().unwrap().is_empty());
    assert_eq!(
        lab.settings.lock().unwrap().settings.desktop.remote.revoked,
        vec![DeviceId(5), DeviceId(6)]
    );
    assert!(matches!(
        app.view(SnapshotRequest::Remote).await,
        Projection::Remote(RemoteState::Offline)
    ));
    app.done(Lifecycle(LifecycleCommand::Dispatch(CliIntent::Quit)))
        .await;
    let app = lab.client().await;
    settle(|| lab.remote_config.lock().unwrap().enabled).await;
    let (pin, _, _) = code(&app).await;
    pair(&lab, &pin, 5, 13, PairingDecision::Rejected).await;
    pair(&lab, &pin, 6, 14, PairingDecision::Rejected).await;
    pair(&lab, &pin, 7, 15, PairingDecision::Accepted).await;
}

#[tokio::test]
async fn remote_retries_share_an_address_budget_and_a_saved_phone_can_cancel_and_return() {
    let lab = Lab::new();
    lab.settings.lock().unwrap().settings.desktop.remote.enabled = true;
    let app = lab.client().await;
    app.done(Remote(RemoteCommand::BeginPairing(input("061234"))))
        .await;
    for id in 1..=6 {
        let operation = OperationId(id);
        lab.incoming
            .send(Ok(RemoteInput::Pair(PairingAttempt {
                operation,
                peer: DeviceId(id),
                origin: Some(std::net::Ipv4Addr::LOCALHOST.into()),
                pin: input("000000"),
            })))
            .await;
        let expected = if id == 6 {
            PairingDecision::Locked
        } else {
            PairingDecision::Rejected
        };
        settle(|| matches!(lab.replies.lock().unwrap().last(), Some(RemoteReply::Pairing {operation:op,decision}) if *op==operation && *decision==expected)).await;
    }
    let peer = DeviceId(7);
    lab.remembered.lock().unwrap().push(RemoteDevice {
        id: peer,
        name: "Phone".into(),
    });
    app.done(Remote(RemoteCommand::DisablePairing)).await;
    for id in 7..=8 {
        let operation = OperationId(id);
        lab.incoming
            .send(Ok(RemoteInput::Resume { operation, peer }))
            .await;
        settle(|| matches!(lab.replies.lock().unwrap().last(), Some(RemoteReply::Pairing {operation:op,decision:PairingDecision::Accepted}) if *op==operation)).await;
        let source = RemoteSession {
            peer,
            session: SessionId(id),
        };
        lab.incoming.send(Ok(RemoteInput::Start(source))).await;
        settle(|| matches!(lab.replies.lock().unwrap().last(), Some(RemoteReply::Acknowledge {source:current,..}) if *current==source)).await;
        lab.incoming.send(Ok(RemoteInput::Cancel(source))).await;
        settle(|| !lab.key_capture.load(SeqCst)).await;
        if id == 7 {
            lab.incoming.send(Ok(RemoteInput::Disconnected(peer))).await;
        }
    }
    app.done(Remote(RemoteCommand::Revoke(peer))).await;
    assert!(lab.delivered.lock().unwrap().is_empty() && lab.records.lock().unwrap().is_empty());
    assert!(lab.remembered.lock().unwrap().is_empty());
}
