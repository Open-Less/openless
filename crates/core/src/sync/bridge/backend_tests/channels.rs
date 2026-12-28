use super::*;

fn select_new_channel(device: &Device, id: &str) {
    *device.credentials.providers.lock() = Some(SyncCredentials {
        channels: vec![serde_json::from_value(json!({
            "id": id, "namespace": "llm", "providerType": "requesty", "name": id,
            "enabled": true, "active": true, "order": 0
        })).unwrap()],
        credentials: vec![serde_json::from_value(json!({
            "channelId": id, "namespace": "llm", "accounts": {"ark.api_key": format!("private-{id}")}
        })).unwrap()],
    });
}

fn assert_channels(device: &Device, selected: &str) {
    let providers = device.credentials.providers.lock();
    let image = providers.as_ref().unwrap();
    assert_eq!(image.channels.len(), 2);
    assert_eq!(image.credentials.len(), 2);
    for id in ["first", "second"] {
        let channel = image.channels.iter().find(|c| c.id == id).unwrap();
        assert_eq!(channel.active, id == selected);
        let credential = image
            .credentials
            .iter()
            .find(|c| c.channel_id == id)
            .unwrap();
        assert!(credential.accounts["ark.api_key"] == format!("private-{id}"));
    }
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn concurrent_channel_defaults_share_one_review_key_and_preserve_both_channels() {
    let dav = Dav::start().await;
    let first = Device::new().await;
    let second = Device::new().await;
    let (a, b) = (&first.backend, &second.backend);
    for backend in [a, b] {
        backend
            .sync_configure_custom_webdav(
                dav.url.clone(),
                "u".into(),
                "p".into(),
                [SyncScope::Core, SyncScope::Credentials].into(),
            )
            .await
            .unwrap();
    }
    let created = a.sync_create_vault(None).await.unwrap();
    let status = &created.status;
    let request = b
        .sync_pairing_request(
            status.vault_address.clone().unwrap(),
            status.remote_pin.clone().unwrap(),
        )
        .await
        .unwrap();
    let receipt = a
        .sync_approve_device(request.request_json, request.device_fingerprint)
        .await
        .unwrap();
    b.sync_enroll_device(receipt, None).await.unwrap();

    // Both additions have the same order and affect a single provider category.
    select_new_channel(&first, "first");
    select_new_channel(&second, "second");
    let (left, right) = tokio::join!(Box::pin(a.sync_now()), Box::pin(b.sync_now()));
    left.unwrap();
    right.unwrap();
    for backend in [a, b] {
        assert_eq!(backend.sync_now().await.unwrap().conflict_count, 1);
    }
    assert_channels(&first, "first");
    assert_channels(&second, "second");
    let mut conflicts = b.sync_list_conflicts().await.unwrap();
    assert_eq!(conflicts.len(), 1);
    let conflict = conflicts.pop().unwrap();
    assert_eq!(conflict.scope, SyncScope::Core);
    assert_eq!(conflict.conflict_id, "activeChannel:llm");
    assert_eq!(conflict.reviewed_versions.len(), 2);
    assert!(conflict
        .reviewed_versions
        .iter()
        .all(|v| matches!(v.as_deref(), Some(r#""llm:first""# | r#""llm:second""#))));
    b.sync_resolve_conflict(
        conflict.conflict_id,
        conflict.reviewed_versions,
        Some(r#""llm:first""#.into()),
    )
    .await
    .unwrap();
    for device in [&first, &second] {
        let status = device.backend.sync_now().await.unwrap();
        assert_eq!(status.conflict_count, 0);
        assert_channels(device, "first");
        assert_eq!(
            device.backend.get_preferences().active_llm_provider,
            "first"
        );
        device.backend.shutdown().await.unwrap();
    }
}
