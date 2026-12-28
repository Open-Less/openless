use super::*;
use std::time::Duration;

async fn start_idle(service: &EncryptedSyncService) {
    service.set_external_timing_for_test(Duration::from_millis(100), Duration::from_millis(600));
    service
        .start(Arc::new(crate::TokioTaskSpawner))
        .await
        .unwrap();
    service.wait_external_idle_for_test().await;
}

#[tokio::test]
async fn review_and_cold_unlock_resume_idle_pulls_without_local_edits() {
    let server = Server::start().await;
    let dav = Dav::start().await;
    let writer = Fixture::new(&server).await;
    let reader = Fixture::with_device(&server, false, Some(PEER)).await;
    dav.join(&writer).await;
    let ticket = dav.join(&reader).await.review.unwrap();
    let reads = dav.object.lock().unwrap().reads;
    start_idle(&reader.service).await;
    assert_eq!(dav.object.lock().unwrap().reads, reads);
    reader
        .service
        .external_resolve(ticket, ExternalChoice::Remote)
        .await
        .unwrap();
    writer.data.edit("after-review");
    writer.service.external_sync_now().await.unwrap();
    wait_for_auto_sync(|| reader.service.external_status().revision.as_deref() == Some("2")).await;
    assert_eq!(preference(&reader, "futureLayout"), json!("after-review"));
    assert_eq!(dav.writes(), (2, 2));
    reader.service.shutdown().await;

    let reopened = reader.reopen(&server);
    let reads = dav.object.lock().unwrap().reads;
    start_idle(&reopened).await;
    assert!(reopened.external_status().locked);
    assert_eq!(dav.object.lock().unwrap().reads, reads);
    reopened
        .external_unlock(PASSWORD.into(), false)
        .await
        .unwrap();
    writer.data.edit("after-unlock");
    writer.service.external_sync_now().await.unwrap();
    wait_for_auto_sync(|| reopened.external_status().revision.as_deref() == Some("3")).await;
    assert_eq!(preference(&reader, "futureLayout"), json!("after-unlock"));
    assert_eq!(dav.writes(), (3, 3));
    reopened.shutdown().await;
}

#[tokio::test]
async fn remembered_restart_retries_a_failed_read_and_then_uses_conditional_get() {
    let server = Server::start().await;
    let dav = Dav::start().await;
    let reader = Fixture::new(&server).await;
    reader
        .service
        .external_configure(dav.config.clone(), PASSWORD.into(), true, true)
        .await
        .unwrap();
    reader.service.shutdown().await;
    let writer = Fixture::with_device(&server, false, Some(PEER)).await;
    let ticket = dav.join(&writer).await.review.unwrap();
    writer
        .service
        .external_resolve(ticket, ExternalChoice::Remote)
        .await
        .unwrap();
    writer.data.edit("while-offline");
    writer.service.external_sync_now().await.unwrap();
    dav.object.lock().unwrap().fail_next_read = true;
    let reopened = reader.reopen(&server);
    reopened.set_external_timing_for_test(Duration::from_millis(100), Duration::from_millis(600));
    reopened
        .start(Arc::new(crate::TokioTaskSpawner))
        .await
        .unwrap();
    wait_for_auto_sync(|| reopened.external_status().error.is_some()).await;
    wait_for_auto_sync(|| reopened.external_status().revision.as_deref() == Some("2")).await;
    assert!(reopened.external_status().error.is_none());
    assert_eq!(preference(&reader, "futureLayout"), json!("while-offline"));
    assert!(dav.object.lock().unwrap().retry_delay.unwrap() >= Duration::from_millis(1200));
    let exports = reader.data.export_attempts.load(Ordering::Acquire);
    let unchanged = dav.object.lock().unwrap().unchanged;
    wait_for_auto_sync(|| dav.object.lock().unwrap().unchanged > unchanged).await;
    reopened.shutdown().await;
    assert_eq!(reader.data.export_attempts.load(Ordering::Acquire), exports);
    assert_eq!(dav.writes(), (2, 2));
}

#[tokio::test]
async fn paused_observation_is_once_per_generation_and_preserves_unknown_put() {
    let server = Server::start().await;
    let dav = Dav::start().await;
    let client = Fixture::new(&server).await;
    dav.join(&client).await;
    client.data.edit("unknown-put");
    {
        let mut object = dav.object.lock().unwrap();
        object.lose_response = true;
        object.fail_receipt = true;
    }
    assert_eq!(
        client
            .service
            .external_sync_now()
            .await
            .unwrap_err()
            .message,
        "outcome_unknown"
    );
    assert_eq!(dav.writes(), (2, 2));
    client.service.external_set_enabled(false).await.unwrap();
    let reads = dav.object.lock().unwrap().reads;
    let exports = client.data.export_attempts.load(Ordering::Acquire);
    for _ in 0..3 {
        client.service.run_auto_sync_for_test().await;
    }
    assert_eq!(
        client.data.export_attempts.load(Ordering::Acquire),
        exports + 1
    );
    assert_eq!(dav.object.lock().unwrap().reads, reads);
    client.service.external_set_enabled(true).await.unwrap();
    client.service.run_auto_sync_for_test().await;
    assert_eq!(
        client.data.export_attempts.load(Ordering::Acquire),
        exports + 1
    );
    assert_eq!(dav.object.lock().unwrap().reads, reads);
    let status = client
        .service
        .external_unlock(PASSWORD.into(), false)
        .await
        .unwrap();
    assert_eq!(status.revision.as_deref(), Some("2"));
    assert_eq!(dav.writes(), (2, 2));
    client.service.external_set_enabled(false).await.unwrap();
    let before = client.data.export_attempts.load(Ordering::Acquire);
    let reads = dav.object.lock().unwrap().reads;
    for (offset, value) in [(1, "paused-one"), (2, "paused-two")] {
        client.data.edit(value);
        client.service.run_auto_sync_for_test().await;
        client.service.run_auto_sync_for_test().await;
        assert_eq!(
            client.data.export_attempts.load(Ordering::Acquire),
            before + offset
        );
    }
    assert_eq!(dav.object.lock().unwrap().reads, reads);
    client.service.suspend_for_quarantine().await;
    let reads = dav.object.lock().unwrap().reads;
    client.service.run_auto_sync_for_test().await;
    assert!(client.service.external_sync_now().await.is_err());
    assert_eq!(dav.object.lock().unwrap().reads, reads);
    client.service.shutdown().await;
}

#[tokio::test]
async fn foreground_survives_contention_and_rechecks_freshness_and_backoff() {
    let server = Server::start().await;
    let dav = Dav::start().await;
    let client = Fixture::new(&server).await;
    dav.join(&client).await;
    let service = &client.service;
    let reads = dav.object.lock().unwrap().reads;
    let held = service.hold_external_for_test(false).await;
    for _ in 0..10 {
        service.external_foreground();
    }
    drop(held);
    tokio::time::timeout(
        Duration::from_secs(2),
        service.consume_foreground_for_test(),
    )
    .await
    .unwrap();
    assert_eq!(dav.object.lock().unwrap().reads, reads + 1);
    tokio::select! {
        biased;
        _ = service.consume_foreground_for_test() => panic!("duplicate wake"),
        _ = std::future::ready(()) => {}
    }
    service.external_foreground();
    service.consume_foreground_for_test().await;
    drop(service.hold_external_for_test(true).await);
    service.external_foreground();
    service.consume_foreground_for_test().await;
    assert_eq!(dav.object.lock().unwrap().reads, reads + 1);
}

#[tokio::test]
async fn queued_pause_and_disconnect_fence_writes_and_release_cancelled_waiters() {
    let server = Server::start().await;
    let dav = Dav::start().await;
    let client = Fixture::new(&server).await;
    dav.join(&client).await;
    let service = &client.service;
    let held = service.hold_external_for_test(false).await;
    tokio::select! {
        biased;
        result = service.external_disconnect() => panic!("unexpected result {result:?}"),
        _ = std::future::ready(()) => {}
    }
    assert!(service.external_running_for_test());
    let pause = service.external_set_enabled(false);
    let disconnect = service.external_disconnect();
    tokio::pin!(pause, disconnect);
    tokio::select! {
        biased;
        _ = &mut pause => panic!("pause did not queue"),
        _ = &mut disconnect => panic!("disconnect did not queue"),
        _ = std::future::ready(()) => {}
    }
    assert!(!service.external_running_for_test());
    assert!(service.external_status().enabled);
    client.data.edit("during-control-contention");
    drop(held);
    let paused = pause.await.unwrap();
    assert!(!paused.enabled && paused.locked);
    assert!(!service.external_running_for_test());
    assert!(disconnect.await.unwrap().provider.is_none());
    assert!(service.external_running_for_test());
    assert_eq!(dav.writes(), (1, 1));
}

#[tokio::test]
async fn disconnect_preserves_unconfirmed_receipt_until_exact_recovery() {
    let server = Server::start().await;
    let dav = Dav::start().await;
    let client = Fixture::new(&server).await;
    dav.join(&client).await;
    client.data.edit("pending-receipt");
    {
        let mut object = dav.object.lock().unwrap();
        object.lose_response = true;
        object.fail_receipt = true;
    }
    let service = &client.service;
    assert_eq!(
        service.external_sync_now().await.unwrap_err().message,
        "outcome_unknown"
    );
    assert_eq!(
        service.external_disconnect().await.unwrap_err().message,
        "outcome_unknown"
    );
    let status = service.external_status();
    assert!(status.provider.is_some() && !status.enabled && status.locked);
    service.external_set_enabled(true).await.unwrap();
    let recovered = service
        .external_unlock(PASSWORD.into(), false)
        .await
        .unwrap();
    assert_eq!(recovered.revision.as_deref(), Some("2"));
    assert!(service
        .external_disconnect()
        .await
        .unwrap()
        .provider
        .is_none());
    assert_eq!(dav.writes(), (2, 2));
}

#[tokio::test]
async fn pause_queued_during_background_capture_prevents_the_put() {
    let server = Server::start().await;
    let dav = Dav::start().await;
    let client = Fixture::new(&server).await;
    dav.join(&client).await;
    client.data.edit("not-yet-sent");
    let service = &client.service;
    let sync = service.run_auto_sync_for_test();
    let pause = service.external_set_enabled(false);
    tokio::pin!(sync, pause);
    // Poll in order on this task so the loopback server cannot answer between polls.
    tokio::select! {
        biased;
        _ = &mut sync => panic!("sync did not wait for I/O"),
        _ = &mut pause => panic!("pause did not wait for sync"),
        _ = std::future::ready(()) => {}
    }
    assert!(!service.external_running_for_test());
    sync.await;
    let status = pause.await.unwrap();
    assert!(!status.enabled && status.locked);
    assert_eq!(dav.writes(), (1, 1));
}

#[tokio::test]
async fn offline_repair_isolates_an_unknown_put_before_reconnect_or_official_sync() {
    for official in [false, true] {
        let server = Server::start().await;
        let dav = Dav::start().await;
        let client = Fixture::new(&server).await;
        dav.join(&client).await;
        client.data.edit("unconfirmed");
        {
            let mut object = dav.object.lock().unwrap();
            object.lose_response = true;
            object.fail_receipt = true;
        }
        assert_eq!(
            client
                .service
                .external_sync_now()
                .await
                .unwrap_err()
                .message,
            "outcome_unknown"
        );
        let object = crate::cloud_sync_e2ee::object_store::open_loopback(&dav.config).unwrap();
        let owner = format!("external-v1:{}", object.identity());
        let local = client.local(&server);
        assert!(local
            .read::<Value>(&owner, "pending")
            .await
            .unwrap()
            .is_some());
        client.service.suspend_for_quarantine().await;
        client.data.edit("repaired-local");
        client
            .service
            .repair_offline(async { Ok(()) })
            .await
            .unwrap();
        assert!(client.service.external_status().provider.is_none());
        let isolated = client.root.join("protected/isolated-external-0");
        let evidence = cache_snapshot(&isolated);
        assert!(evidence.len() >= 3, "binding, receipt and baseline");
        for name in ["pending", "baseline-a", "baseline-b", "observed"] {
            assert!(local.read::<Value>(&owner, name).await.unwrap().is_none());
        }
        client.service.shutdown().await;
        if official {
            // Simulate interruption after the epoch advanced but before the
            // old client moved its binding and pending receipt out of service.
            for name in evidence.keys() {
                crate::fs_ops::rename(
                    isolated.join(name),
                    client.root.join("protected").join(name),
                )
                .unwrap();
            }
        }
        let reopened = client.reopen(&server);
        if official {
            let next = reopened
                .prepare_enable(CONSENT_VERSION.into())
                .await
                .unwrap();
            assert_eq!(next.next_step, EnableStep::Create);
            let status = reopened
                .create(
                    PASSWORD.into(),
                    PASSWORD.into(),
                    false,
                    CONSENT_VERSION.into(),
                    "0".into(),
                )
                .await
                .unwrap();
            assert!(status.enabled);
            assert_eq!(server.state.lock().unwrap().put_attempts, 1);
        } else {
            let status = reopened
                .external_configure(dav.config.clone(), PASSWORD.into(), false, true)
                .await
                .unwrap();
            assert!(status.review.is_some());
            assert!(status.revision.is_none());
        }
        assert_eq!(preference(&client, "futureLayout"), json!("repaired-local"));
        assert_eq!(dav.writes(), (2, 2));
        assert_eq!(cache_snapshot(&isolated), evidence);
        reopened.shutdown().await;
    }
}

#[tokio::test]
async fn pause_at_download_commit_keeps_local_documents_and_baseline() {
    let server = Server::start().await;
    let dav = Dav::start().await;
    let writer = Fixture::new(&server).await;
    let reader = Fixture::with_device(&server, false, Some(PEER)).await;
    dav.join(&writer).await;
    let ticket = dav.join(&reader).await.review.unwrap();
    let service = &reader.service;
    service
        .external_resolve(ticket, ExternalChoice::Remote)
        .await
        .unwrap();
    writer.data.edit("after-review");
    writer.service.external_sync_now().await.unwrap();
    let before = preference(&reader, "futureLayout");
    let (arrived, release) = service.pause_download_for_test();
    let sync = service.external_sync_now();
    tokio::pin!(sync);
    tokio::select! {
        result = &mut sync => panic!("unexpected sync result {result:?}"),
        _ = arrived.notified() => {}
    }
    let pause = service.external_set_enabled(false);
    tokio::pin!(pause);
    tokio::select! {
        biased;
        _ = &mut pause => panic!("pause must queue"),
        _ = std::future::ready(()) => {}
    }
    release.notify_one();
    assert_eq!(sync.await.unwrap_err().message, "cancelled");
    let status = pause.await.unwrap();
    assert_eq!(status.revision.as_deref(), Some("1"));
    assert_eq!(preference(&reader, "futureLayout"), before);
    assert_eq!(dav.writes(), (2, 2));
}

#[tokio::test]
async fn parked_sync_worker_does_not_pin_service_after_bounded_shutdown() {
    #[derive(Default)]
    struct Parked(std::sync::Mutex<Vec<futures_util::future::BoxFuture<'static, ()>>>);
    impl crate::TaskSpawner for Parked {
        fn spawn(&self, task: futures_util::future::BoxFuture<'static, ()>) {
            self.0.lock().unwrap().push(task);
        }
    }
    let server = Server::start().await;
    let client = Fixture::new(&server).await;
    let data = Arc::downgrade(&client.data);
    let parked = Arc::new(Parked::default());
    client.service.start(parked.clone()).await.unwrap();
    tokio::time::timeout(Duration::from_secs(1), client.service.shutdown())
        .await.expect("a queued worker must not exceed the iOS shutdown budget");
    drop(client);
    assert!(data.upgrade().is_none(), "parked worker retained the service");
    let pending = std::mem::take(&mut *parked.0.lock().unwrap());
    assert_eq!(pending.len(), 1);
    for task in pending {
        task.await;
    }
}

#[tokio::test]
async fn stalled_put_does_not_delay_recording_cancel_and_same_backend_restarts() {
    let server = Server::start().await;
    let dav = Dav::start().await;
    let client = Fixture::new(&server).await;
    let service = &client.service;
    service.suspend_for_quarantine().await;
    service.repair_offline(async { Ok(()) }).await.unwrap();
    service
        .external_configure(dav.config.clone(), PASSWORD.into(), true, true)
        .await
        .unwrap();
    let (backend, cancelled) = crate::OpenLessBackend::with_sync_for_shutdown_test(
        &client.root.join("backend"),
        service.clone(),
    );
    let arrived = Arc::new(tokio::sync::Notify::new());
    dav.object.lock().unwrap().hold_put = Some(arrived.clone());
    client.data.edit("stalled");
    backend.start().await.unwrap();
    backend.start_dictation().await.unwrap();
    tokio::time::timeout(Duration::from_secs(10), arrived.notified())
        .await
        .unwrap();
    tokio::time::timeout(Duration::from_secs(1), backend.shutdown())
        .await
        .unwrap()
        .unwrap();
    assert!(cancelled());
    assert!(!backend.snapshot().running);
    assert_eq!(dav.writes(), (2, 2));
    let object = crate::cloud_sync_e2ee::object_store::open_loopback(&dav.config).unwrap();
    let owner = format!("external-v1:{}", object.identity());
    let local = client.local(&server);
    let pending = local
        .read::<Value>(&owner, "pending")
        .await
        .unwrap()
        .unwrap();
    assert_eq!(
        pending["wire"],
        json!(base64::engine::general_purpose::STANDARD.encode(&dav.object.lock().unwrap().bytes))
    );
    backend.start().await.unwrap();
    wait_for_auto_sync(|| service.external_status().revision.as_deref() == Some("2")).await;
    assert!(local
        .read::<Value>(&owner, "pending")
        .await
        .unwrap()
        .is_none());
    assert_eq!(dav.writes(), (2, 2));
    client.data.edit("resumed");
    wait_for_auto_sync(|| service.external_status().revision.as_deref() == Some("3")).await;
    assert_eq!(dav.writes(), (3, 3));
    backend.shutdown().await.unwrap();
}
