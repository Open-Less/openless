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
