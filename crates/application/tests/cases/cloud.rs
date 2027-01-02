use super::*;
fn login(action: SyncSignIn) -> Command {
    Sync(SyncCommand::SignIn(action))
}
fn test_dav(endpoint: &str) -> Command {
    Sync(SyncCommand::TestWebDav {
        endpoint: endpoint.into(),
        username: Some("ada".into()),
        secret: input("private fixture"),
    })
}
fn connect(test: WebDavTestId) -> Command {
    Sync(SyncCommand::ConnectWebDav {
        test,
        scopes: [Scope::Core].into(),
    })
}
async fn tested(app: &App, endpoint: &str) -> WebDavTestId {
    let OperationOutput::WebDavTested(id) = app.run(test_dav(endpoint)).await.unwrap() else {
        panic!()
    };
    id
}
async fn details(app: &App) -> SyncDetails {
    let Projection::SyncDetails(details) = app.view(SnapshotRequest::SyncDetails).await else {
        panic!()
    };
    details
}
#[tokio::test]
async fn webdav_preflight_has_no_publication_and_is_bound_to_the_tested_destination() {
    let lab = Lab::new();
    let app = lab.client().await;
    let old = tested(&app, "https://old.invalid").await;
    let next = tested(&app, "https://selected.invalid").await;
    assert!(matches!(
        app.view(SnapshotRequest::Sync).await,
        Projection::Sync(SyncState::Disconnected)
    ));
    assert!(lab.secrets.lock().unwrap().is_empty());
    assert!(lab.syncing.lock().unwrap().is_empty());
    assert!(app.run(connect(old)).await.is_err());
    app.done(connect(next)).await;
    let Projection::Sync(SyncState::AwaitingDisclosure(proposal)) =
        app.view(SnapshotRequest::Sync).await
    else {
        panic!()
    };
    assert!(
        matches!(&proposal.config.destination,Destination::WebDav{endpoint,..} if endpoint=="https://selected.invalid")
    );
    assert_eq!(lab.secrets.lock().unwrap().len(), 1);
    assert!(app.run(connect(next)).await.is_err());
    assert!(lab.syncing.lock().unwrap().is_empty());
    app.done(Sync(SyncCommand::AcceptDisclosure {
        proposal: proposal.revision,
    }))
    .await;
    assert_eq!(details(&app).await.config, Some(proposal.config));
}
#[tokio::test]
async fn official_identity_is_separate_from_marketplace_and_codes_are_private() {
    let lab = Lab::new();
    let app = lab.client().await;
    let mut events = app.0.subscribe(app.cursor().await).await.unwrap();
    let OperationOutput::SyncSignIn(SyncSignInStatus::Verification(code)) =
        app.run(login(SyncSignIn::Begin)).await.unwrap()
    else {
        panic!()
    };
    assert_eq!(code.user_code, "PRIVATE-CODE");
    let authorized = app
        .accept(login(SyncSignIn::Poll(code.flow)))
        .await
        .unwrap();
    assert!(
        matches!(authorized.result.await,Ok(OperationOutput::SyncSignIn(SyncSignInStatus::Authorized(account))) if account.username=="sync-user")
    );
    loop {
        match next(&mut events).await.unwrap().unwrap().payload {
            EventPayload::OperationCompleted(op) if op == authorized.id => break,
            EventPayload::OperationCompleted(_) | EventPayload::Changed(Feature::Sync) => {}
            _ => panic!("Unexpected public sign-in payload"),
        }
    }
    assert_eq!(details(&app).await.account.unwrap().username, "sync-user");
    assert!(matches!(
        app.view(SnapshotRequest::Marketplace).await,
        Projection::Marketplace(MarketplaceState { account: None })
    ));
    assert!(matches!(
        app.run(login(SyncSignIn::SignOut)).await,
        Ok(OperationOutput::SyncSignIn(SyncSignInStatus::SignedOut))
    ));
    assert!(details(&app).await.account.is_none());
}

async fn official(app: &App) {
    app.done(Sync(SyncCommand::Configure {
        destination: DestinationInput::Official,
        scopes: [Scope::Core].into(),
    }))
    .await;
    let Projection::Sync(SyncState::AwaitingDisclosure(p)) = app.view(SnapshotRequest::Sync).await
    else {
        panic!()
    };
    app.done(Sync(SyncCommand::AcceptDisclosure {
        proposal: p.revision,
    }))
    .await;
}
#[tokio::test]
async fn stale_cancelled_and_discarded_preflights_leave_no_credentials() {
    let lab = Lab::new();
    let app = lab.client().await;
    let endpoint = "https://dav.invalid";
    let discard = tested(&app, endpoint).await;
    app.done(Sync(SyncCommand::DiscardWebDav(discard))).await;
    assert!(app.run(connect(discard)).await.is_err());
    let stale = tested(&app, endpoint).await;
    lab.sync.lock().unwrap().0.0 += 1;
    assert!(matches!(
        app.run(connect(stale)).await,
        Err(OperationError::Sync(SyncError::Conflict))
    ));
    assert!(matches!(
        app.run(test_dav("http://insecure.invalid")).await,
        Err(OperationError::Sync(SyncError::InvalidData))
    ));
    lab.dav_delay.arm();
    let probe = app.accept(test_dav(endpoint)).await.unwrap();
    settle(|| lab.dav_delay.entered.load(SeqCst)).await;
    app.done(Sync(SyncCommand::Disconnect)).await;
    lab.dav_delay.resume.notify_one();
    assert!(matches!(probe.result.await, Err(OperationError::Cancelled)));
    assert!(lab.secrets.lock().unwrap().is_empty());
    assert!(details(&app).await.config.is_none());
    assert!(lab.syncing.lock().unwrap().is_empty());
}

#[tokio::test]
async fn cancelled_poll_cannot_publish_an_identity_or_retire_an_unrelated_flow() {
    let lab = Lab::new();
    let app = lab.client().await;
    let OperationOutput::SyncSignIn(SyncSignInStatus::Verification(code)) =
        app.run(login(SyncSignIn::Begin)).await.unwrap()
    else {
        panic!()
    };
    lab.auth_delay.arm();
    let poll = app
        .accept(login(SyncSignIn::Poll(code.flow)))
        .await
        .unwrap();
    settle(|| lab.auth_delay.entered.load(SeqCst)).await;
    assert!(matches!(
        app.run(login(SyncSignIn::Cancel(code.flow))).await,
        Ok(OperationOutput::SyncSignIn(SyncSignInStatus::Cancelled))
    ));
    lab.auth_delay.resume.notify_one();
    assert!(matches!(poll.result.await, Err(OperationError::Cancelled)));
    let OperationOutput::SyncSignIn(SyncSignInStatus::Verification(fresh)) =
        app.run(login(SyncSignIn::Begin)).await.unwrap()
    else {
        panic!()
    };
    assert!(app.run(login(SyncSignIn::Cancel(code.flow))).await.is_err());
    assert!(details(&app).await.account.is_none());
    assert!(matches!(
        app.run(login(SyncSignIn::Poll(fresh.flow))).await,
        Ok(OperationOutput::SyncSignIn(SyncSignInStatus::Authorized(_)))
    ));
    official(&app).await;
    app.run(login(SyncSignIn::SignOut)).await.unwrap();
    let info = details(&app).await;
    assert!(info.account.is_none());
    assert!(matches!(
        info.config,
        Some(SyncConfig {
            destination: Destination::Official,
            ..
        })
    ));
}

#[tokio::test]
async fn invite_pair_and_recover_results_are_private_and_disconnect_fences_late_recovery() {
    let lab = Lab::new();
    let app = lab.client().await;
    official(&app).await;
    let perform = |op| Sync(SyncCommand::Perform(op));
    let mut events = app.0.subscribe(app.cursor().await).await.unwrap();
    let OperationOutput::Invitation { address, pin } =
        app.run(perform(SyncOperation::Invitation)).await.unwrap()
    else {
        panic!()
    };
    assert_eq!(&*address.0, b"vault");
    assert_eq!(&*pin.0, b"pin");
    let OperationOutput::PairingRequest {
        request,
        fingerprint,
    } = app
        .run(perform(SyncOperation::Pair {
            address: input("vault"),
            pin: input("pin"),
        }))
        .await
        .unwrap()
    else {
        panic!()
    };
    assert_eq!(&*request.0, b"request");
    assert_eq!(fingerprint, "fingerprint");
    let create = app
        .accept(perform(SyncOperation::CreateWithPassphrase(input(
            "fixture",
        ))))
        .await
        .unwrap();
    let OperationOutput::RecoveryPhrase(phrase, receipt) = create.result.await.unwrap() else {
        panic!()
    };
    assert_eq!(&*phrase.0, b"private");
    loop {
        match next(&mut events).await.unwrap().unwrap().payload {
            EventPayload::OperationCompleted(id) if id == create.id => break,
            EventPayload::Changed(_) | EventPayload::OperationCompleted(_) => {}
            _ => panic!("Unexpected public sync payload"),
        }
    }
    app.done(perform(SyncOperation::AcknowledgeRecovery(receipt)))
        .await;
    lab.replica_delay.arm();
    let late = app
        .accept(perform(SyncOperation::RecoverWithReceipt {
            phrase: input("fixture"),
            receipt: None,
            passphrase: None,
        }))
        .await
        .unwrap();
    settle(|| lab.replica_delay.entered.load(SeqCst)).await;
    app.done(Sync(SyncCommand::Disconnect)).await;
    lab.replica_delay.resume.notify_one();
    assert!(matches!(late.result.await, Err(OperationError::Cancelled)));
    assert!(matches!(
        app.view(SnapshotRequest::Sync).await,
        Projection::Sync(SyncState::Disconnected)
    ));
    assert!(matches!(
        app.run(perform(SyncOperation::AcknowledgeRecovery(receipt)))
            .await,
        Err(OperationError::Sync(SyncError::ConsentRequired))
    ));
}

#[tokio::test]
async fn marketplace_public_detail_avatar_and_raw_download_do_not_use_account_or_install() {
    let lab = Lab::new();
    let app = lab.client().await;
    let id = ListingId("post".into());
    let before = lab.marketplace_reads.load(SeqCst);
    let detail = || Marketplace(MarketplaceCommand::Detail(id.clone()));
    let OperationOutput::ListingDetail { listing, prompt } = app.run(detail()).await.unwrap()
    else {
        panic!()
    };
    assert_eq!(prompt, "Compose a report");
    assert!(!listing.installed);
    assert_eq!(listing.version.as_deref(), Some("2.0"));
    assert!(
        matches!(app.run(Marketplace(MarketplaceCommand::DownloadZip(id.clone()))).await,Ok(OperationOutput::ExportedStyle(v))if v==[8,7])
    );
    assert!(
        matches!(app.run(Marketplace(MarketplaceCommand::Avatar("Ada".into()))).await,Ok(OperationOutput::Avatar(v))if v==[1,2,3])
    );
    assert_eq!(lab.marketplace_reads.load(SeqCst), before);
    assert_eq!(lab.knowledge.lock().unwrap().styles.len(), 2);
    app.done(Marketplace(MarketplaceCommand::Download(id)))
        .await;
    let OperationOutput::ListingDetail { listing, .. } = app
        .run(Marketplace(MarketplaceCommand::Detail(ListingId(
            "post".into(),
        ))))
        .await
        .unwrap()
    else {
        panic!()
    };
    assert!(listing.installed);
}
#[tokio::test]
async fn inspecting_and_testing_the_local_model_uses_no_user_input_and_retains_nothing() {
    let lab = Lab::new();
    let app = lab.client().await;
    let Projection::LocalModels(catalog) = app.view(SnapshotRequest::LocalModels(page())).await
    else {
        panic!()
    };
    assert_eq!(catalog.default_location, LocationId(1));
    let model = catalog.models.items[0].installed.clone().unwrap();
    let OperationOutput::LocalModelDetails(summary) = app
        .run(Providers(ProviderCommand::InspectLocal(model.id.clone())))
        .await
        .unwrap()
    else {
        panic!()
    };
    assert_eq!(summary.files[0].size_bytes, 300);
    let OperationOutput::LocalModelTest(measurement) = app
        .run(Providers(ProviderCommand::TestLocal(model.clone())))
        .await
        .unwrap()
    else {
        panic!()
    };
    assert_eq!(measurement.transcribe_ms, 80);
    assert_eq!(
        measurement.expected_text,
        "Hello. This is a test of the Voxtrail speech-to-text system."
    );
    let mut wrong = model;
    wrong.generation.0 += 1;
    assert!(matches!(
        app.run(Providers(ProviderCommand::TestLocal(wrong))).await,
        Err(OperationError::LocalModel(LocalModelError::StaleGeneration))
    ));
    assert!(
        !lab.capture.active()
            && lab.requests.lock().unwrap().is_empty()
            && lab.records.lock().unwrap().is_empty()
            && lab.usage.lock().unwrap().is_empty()
    );
}

#[tokio::test]
async fn checked_recovery_is_caller_private_and_waits_for_fresh_disclosure() {
    let lab = Lab::new();
    let app = lab.client().await;
    official(&app).await;
    let check = |binding| {
        Sync(SyncCommand::Perform(SyncOperation::CheckRecovery {
            binding,
            phrase: input("fixture"),
            passphrase: None,
            receipt: None,
        }))
    };
    let confirm = |token| Sync(SyncCommand::Perform(SyncOperation::CompleteRecovery(token)));
    for discard in [true, false] {
        let binding = details(&app).await.binding.unwrap();
        let mut stale = binding;
        stale.generation.0 += 1;
        assert!(app.run(check(stale)).await.is_err());
        assert!(matches!(
            app.view(SnapshotRequest::Sync).await,
            Projection::Sync(SyncState::Ready { .. })
        ));
        let before = *lab.time.borrow();
        lab.replica_delay.entered.store(false, SeqCst);
        lab.replica_delay.arm();
        let verification = app.accept(check(binding)).await.unwrap();
        settle(|| lab.replica_delay.entered.load(SeqCst)).await;
        lab.time.send_modify(|v| *v += 30_000_000_000);
        lab.replica_delay.resume.notify_one();
        let OperationOutput::RecoveryChecked { token, expires_at } =
            verification.result.await.unwrap()
        else {
            panic!()
        };
        assert_eq!(expires_at, MonotonicTick(before + 630_000_000_000));
        assert!(matches!(
            app.view(SnapshotRequest::Sync).await,
            Projection::Sync(SyncState::Disconnected)
        ));
        assert!(app.run(confirm(token)).await.is_err());
        if discard {
            app.done(Sync(SyncCommand::DiscardRecovery(token))).await;
        }
        official(&app).await;
        if discard {
            assert!(app.run(confirm(token)).await.is_err())
        } else {
            app.done(confirm(token)).await;
            assert!(app.run(confirm(token)).await.is_err());
        }
    }
}
