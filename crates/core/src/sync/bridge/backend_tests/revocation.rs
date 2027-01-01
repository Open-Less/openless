use super::*;

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn revoked_device_never_replays_offline_edits_even_after_restart() {
    for passphrase in [None, Some("revoked-device-passphrase".to_owned())] {
        Box::pin(check_restart(passphrase)).await;
    }
}

async fn check_restart(passphrase: Option<String>) {
    let dav = Dav::start().await;
    let first = Device::new().await;
    let second = Device::new().await;
    let (a, b) = (&first.backend, &second.backend);
    configure(a, &dav).await;
    configure(b, &dav).await;
    let vault = a.sync_create_vault(None).await.unwrap();
    let request = b
        .sync_pairing_request(
            vault.status.vault_address.clone().unwrap(),
            vault.status.remote_pin.clone().unwrap(),
        )
        .await
        .unwrap();
    let fingerprint = request.device_fingerprint;
    let receipt = a
        .sync_approve_device(request.request_json, fingerprint.clone())
        .await
        .unwrap();
    b.sync_enroll_device(receipt, passphrase).await.unwrap();
    a.sync_revoke_device(fingerprint).await.unwrap();
    assert_eq!(b.sync_now().await.unwrap_err().message, "device_revoked");
    assert_eq!(b.sync_status().unwrap().state, SyncState::Revoked);
    let before = dav.uploads.lock().len();
    let edit = b.add_vocabulary("Local draft".into(), None).unwrap();
    assert_eq!(b.sync_now().await.unwrap_err().message, "device_revoked");
    let attempted = dav.uploads.lock().len() - before;
    b.shutdown().await.unwrap();
    let restarted = second.reopen().await;
    let state = restarted.sync_status().unwrap().state;
    assert_eq!((attempted, state), (0, SyncState::Revoked));
    assert_eq!(
        restarted.sync_now().await.unwrap_err().message,
        "device_revoked"
    );
    assert_eq!(dav.uploads.lock().len(), before);
    assert_eq!(
        restarted.sync_disconnect(true).await.unwrap().mode,
        SyncMode::Disabled
    );
    assert_eq!(restarted.list_vocabulary().unwrap(), [edit]);
    restarted.shutdown().await.unwrap();
    a.shutdown().await.unwrap();
}

#[tokio::test]
async fn unavailable_receipt_for_another_device_does_not_revoke_its_issuer() {
    let dav = Dav::start().await;
    let first = Device::new().await;
    let a = &first.backend;
    configure(a, &dav).await;
    a.sync_create_vault(None).await.unwrap();
    assert!(a
        .sync_device_receipt("no-longer-paired".into())
        .await
        .is_err());
    assert_ne!(a.sync_status().unwrap().state, SyncState::Revoked);
    assert_eq!(a.sync_now().await.unwrap().state, SyncState::Ready);
    a.shutdown().await.unwrap();
}
