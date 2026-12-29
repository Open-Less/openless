use super::*;
use crate::sync::INTERRUPT_PROJECTION;

async fn invite(a: &OpenLessBackend, b: &OpenLessBackend) -> String {
    let status = a.sync_status().unwrap();
    let request = b
        .sync_pairing_request(status.vault_address.unwrap(), status.remote_pin.unwrap())
        .await
        .unwrap();
    a.sync_approve_device(request.request_json, request.device_fingerprint)
        .await
        .unwrap()
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn startup_applies_committed_enrollment_and_recovery_without_a_server() {
    let dav = Dav::start().await;
    let first = Device::new().await;
    let enrolled = Device::new().await;
    let recovered = Device::new().await;
    for device in [&first, &enrolled, &recovered] {
        configure(&device.backend, &dav).await;
    }
    let word = first
        .backend
        .add_vocabulary("committed-before-crash".into(), None)
        .unwrap();
    let created = first.backend.sync_create_vault(None).await.unwrap();
    let receipt = invite(&first.backend, &enrolled.backend).await;
    let failed = INTERRUPT_PROJECTION
        .scope(
            (),
            Box::pin(enrolled.backend.sync_enroll_device(receipt, None)),
        )
        .await
        .unwrap_err();
    assert_eq!(failed.message, "projection_interrupted");
    let failed = INTERRUPT_PROJECTION
        .scope(
            (),
            Box::pin(recovered.backend.sync_recover_with_phrase(
                created.recovery_phrase.clone(),
                None,
                None,
            )),
        )
        .await
        .unwrap_err();
    assert_eq!(failed.message, "projection_interrupted");
    drop(dav);
    for device in [&enrolled, &recovered] {
        assert!(device.backend.list_vocabulary().unwrap().is_empty());
        device.backend.shutdown().await.unwrap();
        let reopened = device.reopen().await;
        let status = reopened.sync_status().unwrap();
        assert_eq!(status.state, SyncState::Ready);
        assert!(status.remote_pin.is_some());
        assert_eq!(
            reopened.list_vocabulary().unwrap(),
            std::slice::from_ref(&word)
        );
        if std::ptr::eq(device, &recovered) {
            assert_eq!(
                status.warning_code.as_deref(),
                Some("recovery_without_anchor")
            );
        }
        reopened.shutdown().await.unwrap();
    }
    first.backend.shutdown().await.unwrap();
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn sync_resumes_an_interrupted_pull_before_pushing_offline_edits() {
    let dav = Dav::start().await;
    let first = Device::new().await;
    let second = Device::new().await;
    let (a, b) = (&first.backend, &second.backend);
    for backend in [a, b] {
        configure(backend, &dav).await;
    }
    let _vault = a.sync_create_vault(None).await.unwrap();
    let receipt = invite(a, b).await;
    b.sync_enroll_device(receipt, None).await.unwrap();
    a.add_vocabulary("remote-edit".into(), None).unwrap();
    a.sync_now().await.unwrap();
    let failure = INTERRUPT_PROJECTION
        .scope((), Box::pin(b.sync_now()))
        .await
        .unwrap_err();
    assert_eq!(failure.message, "projection_interrupted");
    b.add_vocabulary("local-edit".into(), None).unwrap();
    b.sync_now().await.unwrap();
    a.sync_now().await.unwrap();
    for backend in [a, b] {
        let mut phrases: Vec<_> = backend
            .list_vocabulary()
            .unwrap()
            .into_iter()
            .map(|item| item.phrase)
            .collect();
        phrases.sort();
        assert_eq!(phrases, ["local-edit", "remote-edit"]);
        backend.shutdown().await.unwrap();
    }
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn core_only_push_and_pull_leave_oversized_history_and_credentials_untouched() {
    let dav = Dav::start().await;
    let first = Device::new().await;
    let second = Device::new().await;
    let (a, b) = (&first.backend, &second.backend);
    let size = 16 * 1024 * 1024;
    b.append_history(
        serde_json::from_value(json!({
            "id":"oversized","createdAt":crate::timestamps::now_utc_text(),"mode":"raw",
            "insertStatus":"inserted","rawTranscript":"x".repeat(size),"finalText":"local-only",
            "hasAudioRecording":true
        }))
        .unwrap(),
        0,
        None,
    )
    .unwrap();
    let original = b.list_history().unwrap();
    assert!(original[0].raw_transcript.len() > crate::local_documents::MAX_JSON_BYTES);
    for backend in [a, b] {
        configure(backend, &dav).await;
    }
    let _vault = a.sync_create_vault(None).await.unwrap();
    let item = a.add_vocabulary("from-a".into(), None).unwrap();
    a.sync_now().await.unwrap();
    let receipt = invite(a, b).await;
    b.sync_enroll_device(receipt, None).await.unwrap();
    assert_eq!(b.list_vocabulary().unwrap(), [item]);
    b.add_vocabulary("from-b".into(), None).unwrap();
    b.sync_now().await.unwrap();
    a.sync_now().await.unwrap();
    assert_eq!(a.list_vocabulary().unwrap().len(), 2);
    assert!(a.list_history().unwrap().is_empty());
    assert_eq!(b.list_history().unwrap(), original);
    assert!(second.credentials.providers.lock().is_none());
    a.shutdown().await.unwrap();
    b.shutdown().await.unwrap();
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn checking_status_finishes_an_unapplied_anchor_offline() {
    let dav = Dav::start().await;
    let first = Device::new().await;
    let second = Device::new().await;
    let (a, b) = (&first.backend, &second.backend);
    for backend in [a, b] {
        configure(backend, &dav).await;
    }
    let item = a
        .add_vocabulary("visible-after-resume".into(), None)
        .unwrap();
    let _vault = a.sync_create_vault(None).await.unwrap();
    let receipt = invite(a, b).await;
    let failure = INTERRUPT_PROJECTION
        .scope((), Box::pin(b.sync_enroll_device(receipt, None)))
        .await
        .unwrap_err();
    assert_eq!(failure.message, "projection_interrupted");
    drop(dav);
    assert_ne!(b.sync_status().unwrap().state, SyncState::Ready);
    tokio::time::timeout(std::time::Duration::from_secs(15), async {
        loop {
            let status = b.sync_status().unwrap();
            if status.state == SyncState::Ready {
                assert!(status.remote_pin.is_some());
                break;
            }
            tokio::time::sleep(std::time::Duration::from_millis(20)).await;
        }
    })
    .await
    .unwrap();
    assert_eq!(b.list_vocabulary().unwrap(), [item]);
    a.shutdown().await.unwrap();
    b.shutdown().await.unwrap();
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn first_native_baseline_and_remote_pin_commit_together() {
    let dav = Dav::start().await;
    let first = Device::new().await;
    let second = Device::new().await;
    let (a, b) = (&first.backend, &second.backend);
    for backend in [a, b] {
        configure(backend, &dav).await;
    }
    let item = a.add_vocabulary("saved-before-pin".into(), None).unwrap();
    let _vault = a.sync_create_vault(None).await.unwrap();
    let receipt = invite(a, b).await;
    let db = rusqlite::Connection::open(crate::store::database_path(second.dir.path())).unwrap();
    db.execute_batch(
        "CREATE TRIGGER fail_pin BEFORE INSERT ON sync_settings
                      BEGIN SELECT RAISE(ABORT,'fixture pin'); END;",
    )
    .unwrap();
    assert!(b.sync_enroll_device(receipt, None).await.is_err());
    assert_eq!(b.list_vocabulary().unwrap(), std::slice::from_ref(&item));
    let visible: i64 = db
        .query_row(
            "SELECT count(*) FROM sync_records WHERE applied IS NOT NULL",
            [],
            |r| r.get(0),
        )
        .unwrap();
    assert_eq!(visible, 0);
    db.execute_batch("DROP TRIGGER fail_pin").unwrap();
    drop(db);
    b.shutdown().await.unwrap();
    let reopened = second.reopen().await;
    let status = reopened.sync_status().unwrap();
    assert_eq!(status.state, SyncState::Ready);
    assert!(status.remote_pin.is_some());
    assert_eq!(reopened.list_vocabulary().unwrap(), [item]);
    reopened.sync_now().await.unwrap();
    assert!(reopened.get_style_pack("builtin.light").is_ok());
    reopened.shutdown().await.unwrap();
    a.shutdown().await.unwrap();
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn lost_password_preflight_preserves_binding_and_reset_keeps_native_data() {
    let dav = Dav::start().await;
    let device = Device::new().await;
    let backend = &device.backend;
    let word = backend.add_vocabulary("my word".into(), None).unwrap();
    let mut style = backend.get_style_pack("builtin.light").unwrap();
    style.id = "my-style".into();
    style.name = "My style".into();
    let style = backend.create_style_pack(style).unwrap();
    backend.activate_style_pack(&style.id).unwrap();
    seed_sensitive_data(&device);
    configure(backend, &dav).await;
    let vault = backend
        .sync_create_vault(Some("forgotten-passphrase".into()))
        .await
        .unwrap();
    let locked = backend.sync_lock().await.unwrap();
    let other = openless_sync_client::RecoveryRoot::generate().unwrap();
    for phrase in ["incomplete", &other.phrase()] {
        assert_eq!(
            locked.check_recovery_key(phrase, None).unwrap_err().message,
            "invalid_recovery_phrase"
        );
    }
    assert_eq!(
        locked
            .check_recovery_key(&vault.recovery_phrase, Some("{}"))
            .unwrap_err()
            .message,
        "invalid_receipt"
    );
    locked
        .check_recovery_key(&vault.recovery_phrase, None)
        .unwrap();
    assert_eq!(backend.sync_status().unwrap(), locked);
    assert!(device
        .credentials
        .secrets
        .lock()
        .contains_key("sync.device_seed"));

    let before = dav.uploads.lock().len();
    let reset = backend.sync_disconnect(true).await.unwrap();
    assert_eq!(reset, crate::sync::SyncStatus::default());
    assert_eq!(dav.uploads.lock().len(), before);
    assert!(device.credentials.secrets.lock().is_empty());
    assert_eq!(backend.list_vocabulary().unwrap(), [word]);
    assert_eq!(backend.get_preferences().active_style_pack_id, style.id);
    assert_eq!(backend.get_style_pack(&style.id).unwrap().name, style.name);
    assert_eq!(backend.list_history().unwrap()[0].final_text, HISTORY);
    assert!(provider_received(&device));
    assert_eq!(
        fs_ops::read(device.dir.path().join("recordings/session.wav")).unwrap(),
        b"local-audio-fixture"
    );

    configure(backend, &dav).await;
    let fresh = backend.sync_create_vault(None).await.unwrap();
    assert_ne!(fresh.status.vault_address, locked.vault_address);
    assert_ne!(fresh.status.device_id, locked.device_id);
    assert_eq!(fresh.status.state, SyncState::Ready);

    let restored = Device::new().await;
    configure(&restored.backend, &dav).await;
    let original = restored
        .backend
        .sync_recover_with_phrase(vault.recovery_phrase.clone(), None, None)
        .await
        .unwrap();
    assert_eq!(original.vault_address, locked.vault_address);
    assert_private(&device, &vault.recovery_phrase);
    backend.shutdown().await.unwrap();
    restored.backend.shutdown().await.unwrap();
}
