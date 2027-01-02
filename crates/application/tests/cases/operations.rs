use super::*;

#[tokio::test]
async fn subscriptions_private_results_detach_duplicate_suppression_lag_and_cancellation() {
    let lab = Lab::new();
    let app = lab.client().await;
    let first = app.cursor().await;
    let mut live = app.0.subscribe(first).await.unwrap();
    let mut lag = app.0.subscribe(first).await.unwrap();
    let envelope = || CommandEnvelope {
        version: ContractVersion::V1,
        request: RequestId(u64::MAX),
        command: StoreCredential {
            purpose: credentials::SecretPurpose::Provider(ChannelId(7)),
            input: input("synthetic"),
        },
    };
    let op = app.0.submit(envelope()).await.unwrap();
    let id = op.id;
    drop(op);
    assert!(matches!(
        app.0.submit(envelope()).await,
        Err(CommandError::InvalidRequest)
    ));
    let mut replay = app.0.subscribe(first).await.unwrap();
    loop {
        let event = next(&mut live).await.unwrap().unwrap();
        assert_eq!(
            event.cursor,
            next(&mut replay).await.unwrap().unwrap().cursor
        );
        match event.payload {
            EventPayload::Changed(_) => {}
            EventPayload::OperationCompleted(done) if done == id => break,
            _ => panic!("unexpected public credential event"),
        }
    }
    assert_eq!(lab.secrets.lock().unwrap().len(), 1);
    let meter = app
        .accept(Dictation(DictationCommand::MonitorMicrophone))
        .await
        .unwrap();
    for i in 0..600 {
        lab.monitor.send(Ok(i)).await;
    }
    app.done(Cancel(meter.id)).await;
    assert!(matches!(meter.result.await, Err(OperationError::Cancelled)));
    assert!(matches!(
        next(&mut lag).await,
        Some(Err(SubscriptionError::ResnapshotRequired))
    ));
    assert!(next(&mut lag).await.is_none());
    for bad in [
        first,
        EventCursor {
            epoch: first.epoch + 1,
            sequence: SequenceNo(0),
        },
        EventCursor {
            epoch: first.epoch,
            sequence: SequenceNo(u64::MAX),
        },
    ] {
        assert!(matches!(
            app.0.subscribe(bad).await,
            Err(SubscriptionError::ResnapshotRequired)
        ));
    }
    let cursor = app.cursor().await;
    let mut stream = app.0.subscribe(cursor).await.unwrap();
    let op = app
        .accept(Providers(ProviderCommand::ChangeLocalModel(
            LocalModelChange::Relocate {
                destination: LocationId(8),
            },
        )))
        .await
        .unwrap();
    op.result.await.unwrap();
    assert!(
        matches!(next(&mut stream).await.unwrap().unwrap().payload,EventPayload::ModelProgress{operation,update:LocalModelEvent::Verifying} if operation==op.id)
    );
    assert!(
        matches!(app.view(SnapshotRequest::LocalModels(page())).await,Projection::LocalModels(m) if m.location==LocationId(8))
    );
}

#[tokio::test]
async fn provider_login_before_saving_a_channel_is_private_cancellable_and_channel_scoped() {
    let lab = Lab::new();
    lab.granted.store(false, SeqCst);
    let app = lab.client().await;
    let id = ChannelId(41);
    let mut stream = app.0.subscribe(app.cursor().await).await.unwrap();
    let start = app
        .accept(Providers(ProviderCommand::BeginSignIn(id)))
        .await
        .unwrap();
    assert!(
        matches!(start.result.await,Ok(OperationOutput::ProviderAccount(AccountResult::Browser(url))) if url=="https://synthetic.invalid/41")
    );
    lab.paused.store(true, SeqCst);
    let pending = app
        .accept(Providers(ProviderCommand::FinishSignIn(id)))
        .await
        .unwrap();
    settle(|| lab.authorizing.load(SeqCst)).await;
    app.done(Cancel(pending.id)).await;
    assert!(matches!(
        pending.result.await,
        Err(OperationError::Cancelled)
    ));
    lab.paused.store(false, SeqCst);
    assert!(matches!(
        app.run(Providers(ProviderCommand::BeginSignIn(id))).await,
        Ok(OperationOutput::ProviderAccount(AccountResult::Browser(_)))
    ));
    let finish = app
        .accept(Providers(ProviderCommand::FinishSignIn(id)))
        .await
        .unwrap();
    let OperationOutput::ProviderAccount(AccountResult::SignedIn {
        credential,
        email,
        models,
    }) = finish.result.await.unwrap()
    else {
        panic!()
    };
    assert_eq!(credential.account_channel(), Some(id));
    assert_eq!(email, "user@synthetic.invalid");
    assert_eq!(models[0].id.0, "chat");
    loop {
        match next(&mut stream).await.unwrap().unwrap().payload {
            EventPayload::OperationCompleted(op) if op == finish.id => break,
            EventPayload::OperationCompleted(_)
            | EventPayload::Changed(Feature::Providers)
            | EventPayload::OperationFailed {
                error: OperationError::Cancelled,
                ..
            } => {}
            _ => panic!("provider account information reached an unrelated event"),
        }
    }
    assert!(
        matches!(app.view(SnapshotRequest::Providers).await,Projection::Providers(v) if v.configuration.channels.iter().all(|c|c.id!=id))
    );
    assert!(matches!(
        app.run(Providers(ProviderCommand::Account(id))).await,
        Ok(OperationOutput::ProviderAccount(
            AccountResult::SignedOut { .. }
        ))
    ));
    let mut channel = cloud(id.0, ProviderRole::LanguageModel);
    if let ChannelTarget::Cloud(c) = &mut channel.target {
        c.service = ServiceId("chatgpt_siwc".into());
        c.credential = Some(credential);
    }
    app.done(ChannelDraft {
        action: DraftAction::Save,
        expected_revision: Revision(4),
        channel,
        secret: None,
    })
    .await;
    assert!(matches!(
        app.run(Providers(ProviderCommand::Account(id))).await,
        Ok(OperationOutput::ProviderAccount(
            AccountResult::SignedIn { .. }
        ))
    ));
    assert!(matches!(
        app.run(Providers(ProviderCommand::Account(ChannelId(40))))
            .await,
        Ok(OperationOutput::ProviderAccount(AccountResult::SignedOut {
            revoked: false
        }))
    ));
    assert!(matches!(
        app.run(Providers(ProviderCommand::SignOut(id))).await,
        Ok(OperationOutput::ProviderAccount(AccountResult::SignedOut {
            revoked: true
        }))
    ));
}

#[tokio::test]
async fn desktop_callers_can_query_async_and_native_ports_without_entering_the_worker_runtime() {
    let lab = Lab::new();
    let app = lab.client().await;
    let (done, wait) = tokio::sync::oneshot::channel();
    let caller = std::thread::spawn(move || {
        let results = futures::executor::block_on(async move {
            let providers = app.0.snapshot(SnapshotRequest::Providers).await;
            let devices = app.0.snapshot(SnapshotRequest::Microphones).await;
            (providers, devices)
        });
        let _ = done.send(results);
    });
    let (providers, devices) = tokio::time::timeout(Duration::from_secs(2), wait)
        .await
        .unwrap()
        .unwrap();
    caller.join().unwrap();
    assert!(
        matches!(providers.unwrap().projection,Projection::Providers(v) if v.configuration.channels.len()==3)
    );
    assert!(
        matches!(devices.unwrap().projection,Projection::Microphones(d) if d[0].name=="Auxiliary")
    );
}
