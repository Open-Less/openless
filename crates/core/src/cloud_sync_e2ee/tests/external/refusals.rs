use super::*;

fn rotate_password(dav: &Dav) -> ExternalSyncConfig {
    let mut config = dav.config.clone();
    config.secret = uuid::Uuid::new_v4().to_string();
    let value = base64::engine::general_purpose::STANDARD
        .encode(format!("{}:{}", config.username, config.secret));
    dav.object.lock().unwrap().authorization = Some(format!("Basic {value}"));
    config
}

#[tokio::test]
async fn refused_first_export_can_disconnect_after_restart_without_creating_an_object() {
    let server = Server::start().await;
    let dav = Dav::start().await;
    let client = Fixture::new(&server).await;
    dav.object.lock().unwrap().reject_put = Some(403);
    let failed = client
        .service
        .external_configure(dav.config.clone(), PASSWORD.into(), false, true)
        .await
        .unwrap_err();
    assert_eq!(failed.message, "unauthorized");
    assert_eq!(dav.writes(), (1, 0));
    client.service.shutdown().await;
    let reopened = client.reopen(&server);
    assert!(reopened
        .external_disconnect()
        .await
        .unwrap()
        .provider
        .is_none());
    assert_eq!(dav.writes(), (1, 0));
    let reads = dav.object.lock().unwrap().reads;
    assert_eq!(
        reopened
            .external_update_credentials(dav.config.clone(), PASSWORD.into(), false, true)
            .await
            .unwrap_err()
            .message,
        "external_not_configured"
    );
    assert_eq!(dav.object.lock().unwrap().reads, reads);
    dav.object.lock().unwrap().reject_put = None;
    let status = reopened
        .external_configure(dav.config.clone(), PASSWORD.into(), false, true)
        .await
        .unwrap();
    assert!(status.enabled && status.last_success.is_some());
    assert_eq!(dav.writes(), (2, 1));
}

#[tokio::test]
async fn throttled_first_export_does_not_strand_a_binding_after_restart() {
    let server = Server::start().await;
    for code in [403, 429] {
        let dav = Dav::start().await;
        let client = Fixture::new(&server).await;
        {
            let mut object = dav.object.lock().unwrap();
            object.retry_after = true;
            object.reject_put = Some(code);
        }
        let failed = client
            .service
            .external_configure(dav.config.clone(), PASSWORD.into(), false, true)
            .await
            .unwrap_err();
        assert_eq!(failed.message, "transport_failed");
        client.service.shutdown().await;
        let reopened = client.reopen(&server);
        assert!(reopened
            .external_disconnect()
            .await
            .unwrap()
            .provider
            .is_none());
        assert_eq!(dav.writes(), (1, 0));
    }
}

#[tokio::test]
async fn a_redirect_after_commit_requires_readback_without_following_the_location() {
    let server = Server::start().await;
    let dav = Dav::start().await;
    let client = Fixture::new(&server).await;
    {
        let mut state = dav.object.lock().unwrap();
        state.redirect_after_commit = true;
        state.fail_receipt = true;
    }
    let service = &client.service;
    assert_eq!(
        service
            .external_configure(dav.config.clone(), PASSWORD.into(), false, true)
            .await
            .unwrap_err()
            .message,
        "outcome_unknown"
    );
    assert_eq!(dav.writes(), (1, 1));
    assert_eq!(
        service.external_disconnect().await.unwrap_err().message,
        "outcome_unknown"
    );
    service.shutdown().await;
    let reopened = client.reopen(&server);
    reopened.external_set_enabled(true).await.unwrap();
    let recovered = reopened
        .external_unlock(PASSWORD.into(), false)
        .await
        .unwrap();
    assert_eq!(recovered.revision.as_deref(), Some("1"));
    assert!(reopened
        .external_disconnect()
        .await
        .unwrap()
        .provider
        .is_none());
    assert_eq!(dav.writes(), (1, 1));
}

#[tokio::test]
async fn rejected_update_allows_disconnect_but_never_erases_a_prior_ambiguous_dispatch() {
    let server = Server::start().await;
    for ambiguous in [false, true] {
        let dav = Dav::start().await;
        let client = Fixture::new(&server).await;
        dav.join(&client).await;
        client.data.edit("local edit to keep");
        if ambiguous {
            dav.object.lock().unwrap().reject_put = Some(500);
            assert_eq!(
                client
                    .service
                    .external_sync_now()
                    .await
                    .unwrap_err()
                    .message,
                "outcome_unknown"
            );
        }
        dav.object.lock().unwrap().reject_put = Some(401);
        assert_eq!(
            client
                .service
                .external_sync_now()
                .await
                .unwrap_err()
                .message,
            "unauthorized"
        );
        assert_eq!(dav.writes().1, 1);
        client.service.shutdown().await;
        let reopened = client.reopen(&server);
        let result = reopened.external_disconnect().await;
        if ambiguous {
            assert_eq!(result.unwrap_err().message, "outcome_unknown");
            assert!(!reopened.external_status().enabled);
        } else {
            assert!(result.unwrap().provider.is_none());
        }
        assert_eq!(
            preference(&client, "futureLayout"),
            json!("local edit to keep")
        );
    }
}

#[tokio::test]
async fn paused_credentials_change_is_bound_to_the_original_target_and_preserves_a_lost_receipt() {
    let server = Server::start().await;
    let dav = Dav::start().await;
    let other = Dav::start().await;
    let client = Fixture::new(&server).await;
    dav.join(&client).await;
    client.data.edit("committed while credential expired");
    {
        let mut state = dav.object.lock().unwrap();
        state.lose_response = true;
        state.fail_receipt = true;
    }
    let service = &client.service;
    assert_eq!(
        service.external_sync_now().await.unwrap_err().message,
        "outcome_unknown"
    );
    let rotated = rotate_password(&dav);
    let reads = dav.object.lock().unwrap().reads;
    assert!(service
        .external_update_credentials(rotated.clone(), PASSWORD.into(), false, true)
        .await
        .is_err());
    service.external_set_enabled(false).await.unwrap();
    assert_eq!(
        service
            .external_configure(rotated.clone(), PASSWORD.into(), false, true)
            .await
            .unwrap_err()
            .message,
        "external_sync_active"
    );
    assert_eq!(
        service
            .external_update_credentials(rotated.clone(), PASSWORD.into(), false, false)
            .await
            .unwrap_err()
            .message,
        "consent_required"
    );
    let mut another_user = rotated.clone();
    another_user.username.push_str("-elsewhere");
    for config in [other.config.clone(), another_user] {
        assert_eq!(
            service
                .external_update_credentials(config, PASSWORD.into(), false, true)
                .await
                .unwrap_err()
                .message,
            "external_target_mismatch"
        );
    }
    assert_eq!(other.object.lock().unwrap().reads, 0);
    assert_eq!(dav.object.lock().unwrap().reads, reads);
    assert_eq!(
        service
            .external_unlock(PASSWORD.into(), false)
            .await
            .unwrap_err()
            .message,
        "unauthorized"
    );
    assert!(service
        .external_update_credentials(rotated.clone(), format!("{PASSWORD}wrong"), false, true)
        .await
        .is_err());
    assert!(service.external_status().locked);
    let updated = service
        .external_update_credentials(rotated, PASSWORD.into(), false, true)
        .await
        .unwrap();
    assert!(!updated.enabled && !updated.locked);
    assert_eq!(
        service.external_disconnect().await.unwrap_err().message,
        "outcome_unknown"
    );
    assert_eq!(dav.writes(), (2, 2));
    service.shutdown().await;
    let reopened = client.reopen(&server);
    reopened.external_set_enabled(true).await.unwrap();
    let recovered = reopened
        .external_unlock(PASSWORD.into(), false)
        .await
        .unwrap();
    assert_eq!(recovered.revision.as_deref(), Some("2"));
    assert_eq!(dav.writes(), (2, 2));
    assert!(reopened
        .external_disconnect()
        .await
        .unwrap()
        .provider
        .is_none());
}
