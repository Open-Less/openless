mod support;
use openless_adapter_sync::{Directories, SyncAdapter, WebDav};
use openless_credentials_contract::*;
use openless_sync_contract::*;
use openless_values::*;
use support::*;

#[tokio::test]
async fn disclosure_precedes_any_access_and_custom_endpoints_are_validated_locally() {
    let server = Server::default();
    let d = Device::new(&server);
    let dav = |addr: &str| DestinationInput::WebDav {
        address: input(addr.as_bytes()),
        account: CredentialRef("dav".into()),
    };
    for addr in [
        "http://host/dav",
        "https://a@host",
        "https://host/%2e%2e",
        "https://host/?key=a",
        "https://host/#abc",
        "https://host/\\bad",
    ] {
        assert_eq!(d.adapter.validate(dav(addr)), Err(SyncError::InvalidData));
    }
    assert!(matches!(
        d.adapter.validate(dav("https://host/folder")),
        Ok(Destination::WebDav { .. })
    ));
    let requested = consent(&[Scope::Core]);
    let result = d
        .adapter
        .execute(OperationId(1), requested.clone(), SyncOperation::Create)
        .await;
    assert_eq!(result.err(), Some(SyncError::ConsentRequired));
    d.store
        .save(Revision(0), SyncSettings::Pending(requested.0.clone()))
        .await
        .unwrap();
    assert_eq!(
        d.adapter.status().await.unwrap(),
        SyncState::AwaitingDisclosure(requested.0.clone())
    );
    assert_eq!(
        d.run(SyncOperation::Create).await.err(),
        Some(SyncError::ConsentRequired)
    );
    d.accept(&[Scope::Core]).await;
    assert_eq!(
        d.adapter
            .execute(
                OperationId(1),
                consent(&[Scope::Core, Scope::Credentials]),
                SyncOperation::Create
            )
            .await
            .err(),
        Some(SyncError::ConsentRequired)
    );
    let upgraded = SyncAdapter::new(
        d.store.clone(),
        d.vault.clone(),
        device_ref(),
        Revision(2),
        server.clone(),
    );
    assert_eq!(
        upgraded
            .execute(OperationId(1), requested, SyncOperation::Create)
            .await
            .err(),
        Some(SyncError::ConsentRequired)
    );
    assert_eq!(server.opens(), 0);
    assert!(d.vault.empty());
    let endpoint = "https://host/folder";
    assert_eq!(
        WebDav::credentials(endpoint, None, input(b"gho_github")).err(),
        Some(SyncError::InvalidData)
    );
    let account = WebDav::credentials(endpoint, Some("user"), input(b"dav-private")).unwrap();
    let account = d
        .vault
        .store(SecretPurpose::SyncAccount, account)
        .await
        .unwrap();
    let dav = WebDav::new(
        d.vault.clone(),
        account.clone(),
        CredentialRef("market".into()),
    );
    let other = Destination::WebDav {
        endpoint: "https://other.invalid".into(),
        account,
    };
    assert_eq!(
        dav.open(&other, "test").await.err(),
        Some(SyncError::Authentication)
    );
    assert_eq!(
        dav.open(&Destination::Official, "test").await.err(),
        Some(SyncError::Authentication)
    );
}
fn private(result: Result<SyncOutcome, SyncError>) -> ProtectedInput {
    match result.unwrap() {
        SyncOutcome::Pairing(v) => ProtectedInput(v.0),
        _ => panic!("expected private pairing result"),
    }
}
async fn sync(d: &Device) {
    d.run(SyncOperation::Synchronize).await.unwrap();
}
async fn devices(d: &Device) -> Vec<DeviceId> {
    match d.adapter.status().await.unwrap() {
        SyncState::Ready { devices, .. } => devices,
        state => panic!("unexpected state {state:?}"),
    }
}
#[tokio::test]
async fn signed_pairing_frozen_replay_conflict_revocation_recovery_and_disconnect() {
    use Scope::*;
    use SyncOperation::*;
    let server = Server::default();
    let a = Device::new(&server);
    let b = Device::new(&server);
    let all = [Core, History, Credentials];
    a.accept(&all).await;
    b.accept(&[Core]).await;
    a.store.edit(Core, "knowledge", Some(b"first"));
    a.store.edit(History, "record/42", Some(b"history"));
    a.store.edit(Credentials, "channels", Some(&[255, 0, 1]));
    let SyncOutcome::RecoveryPhrase(root) = a.run(Create).await.unwrap() else {
        panic!("expected recovery phrase")
    };
    let owner = devices(&a).await[0];
    let invite = private(a.run(RequestPairing).await);
    let request = private(b.run(Enroll(invite)).await);
    let json: serde_json::Value = serde_json::from_slice(&request.0).unwrap();
    let fingerprint = json["fingerprint"].as_str().unwrap().to_owned();
    assert_eq!(
        a.run(Approve {
            request: input(&request.0),
            fingerprint: "wrong".into()
        })
        .await
        .err(),
        Some(SyncError::Integrity)
    );
    let receipt = private(
        a.run(Approve {
            request,
            fingerprint,
        })
        .await,
    );
    b.run(Enroll(receipt)).await.unwrap();
    assert_eq!(
        b.store.get(Core, "knowledge"),
        Some(vec![Some(b"first".to_vec())])
    );
    assert_eq!(b.store.get(History, "record/42"), None);
    assert_eq!(b.store.get(Credentials, "channels"), None);
    b.accept(&all).await;
    b.store.fail_stage();
    assert_eq!(b.run(Synchronize).await.err(), Some(SyncError::Storage));
    assert_eq!(b.store.get(Credentials, "channels"), None);
    sync(&b).await;
    assert_eq!(
        b.store.get(Credentials, "channels"),
        Some(vec![Some(vec![255, 0, 1])])
    );
    assert_eq!(
        b.store.get(History, "record/42"),
        Some(vec![Some(b"history".to_vec())])
    );
    b.store.edit(Core, "knowledge", Some(b"new"));
    server.interrupt();
    assert_eq!(b.run(Synchronize).await.err(), Some(SyncError::Offline));
    assert!(SyncJournal::load(&*b.store).unwrap().is_some());
    b.store.edit(Core, "knowledge", Some(b"newer"));
    let restarted = SyncAdapter::new(
        b.store.clone(),
        b.vault.clone(),
        device_ref(),
        Revision(1),
        server.clone(),
    );
    restarted
        .execute(OperationId(2), consent(&all), Synchronize)
        .await
        .unwrap();
    assert!(SyncJournal::load(&*b.store).unwrap().is_none());
    sync(&a).await;
    assert_eq!(
        a.store.get(Core, "knowledge"),
        Some(vec![Some(b"newer".to_vec())])
    );
    a.store.edit(Core, "knowledge", None);
    b.store.edit(Core, "knowledge", Some(b"other"));
    sync(&a).await;
    sync(&b).await;
    let SyncState::Conflict(conflicts) = b.adapter.status().await.unwrap() else {
        panic!("expected conflict")
    };
    let item = &conflicts[0];
    assert_eq!(item.candidates.len(), 2);
    let resolve = |reviewed| Resolve {
        conflict: item.id.clone(),
        reviewed,
        choice: item.candidates[0].clone(),
    };
    assert_eq!(
        b.run(resolve(Generation(0))).await.err(),
        Some(SyncError::Busy)
    );
    b.run(resolve(item.reviewed)).await.unwrap();
    sync(&b).await;
    sync(&a).await;
    assert_eq!(
        a.store.get(Core, "knowledge"),
        b.store.get(Core, "knowledge")
    );
    assert_eq!(a.store.get(Core, "knowledge").unwrap().len(), 1);
    let peer = devices(&a)
        .await
        .into_iter()
        .find(|id| *id != owner)
        .unwrap();
    a.run(Revoke(peer)).await.unwrap();
    assert_eq!(b.run(Synchronize).await.err(), Some(SyncError::Revoked));
    let c = Device::new(&server);
    c.accept(&[Core]).await;
    c.run(Recover(ProtectedInput(root.0))).await.unwrap();
    assert_eq!(
        c.store.get(Core, "knowledge"),
        a.store.get(Core, "knowledge")
    );
    assert!(c.store.checkpointed());
    c.adapter.disconnect().await.unwrap();
    assert!(!c.store.checkpointed() && c.vault.empty());
    assert_eq!(c.adapter.status().await.unwrap(), SyncState::Disconnected);
    assert_eq!(
        c.store.get(Core, "knowledge"),
        a.store.get(Core, "knowledge")
    );
}
#[tokio::test]
async fn withdrawing_consent_between_uploads_preserves_genesis_and_delivers_the_phrase_once() {
    use SyncOperation::*;
    let server = Server::default();
    let d = Device::new(&server);
    d.accept(&[Scope::Core]).await;
    server.pause_after_upload(d.store.clone());
    assert_eq!(d.run(Create).await.err(), Some(SyncError::ConsentRequired));
    assert_eq!(server.writes(), 1);
    assert!(SyncJournal::load(&*d.store).unwrap().is_some());
    let restarted = SyncAdapter::new(
        d.store.clone(),
        d.vault.clone(),
        device_ref(),
        Revision(1),
        server.clone(),
    );
    d.accept(&[Scope::Core]).await;
    let result = restarted
        .execute(OperationId(2), consent(&[Scope::Core]), Create)
        .await
        .unwrap();
    let SyncOutcome::RecoveryPhrase(phrase) = result else {
        panic!("no recovery phrase")
    };
    assert_eq!(d.run(Create).await.err(), Some(SyncError::Conflict));
    assert!(matches!(
        d.run(Synchronize).await.unwrap(),
        SyncOutcome::Updated(_)
    ));
    let other = Device::new(&server);
    other.accept(&[Scope::Core]).await;
    other.run(Recover(ProtectedInput(phrase.0))).await.unwrap();
    assert_eq!(devices(&other).await.len(), 2);
}
