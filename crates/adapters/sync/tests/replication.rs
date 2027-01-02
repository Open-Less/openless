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
    let dav = WebDav::new(d.vault.clone(), account.clone()).unwrap();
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
    let SyncOutcome::RecoveryPhrase(root, _) = a.run(Create).await.unwrap() else {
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
    let SyncOutcome::RecoveryPhrase(phrase, _) = result else {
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

#[tokio::test]
async fn withdrawal_during_account_lookup_stops_an_already_open_directory() {
    let server = Server::default();
    let device = Device::new(&server);
    device.accept(&[Scope::Core]).await;
    device
        .store
        .edit(Scope::Core, "knowledge", Some(b"private local edits"));
    server.pause_during_identity(device.store.clone());
    assert_eq!(
        device.run(SyncOperation::Create).await.err(),
        Some(SyncError::ConsentRequired)
    );
    assert_eq!(server.writes(), 1);
    assert!(SyncJournal::load(&*device.store).unwrap().is_some());
}

type SyntheticKeychain = std::collections::BTreeMap<(String, String), Box<[u8]>>;
#[derive(Default)]
struct SecureMemory(std::sync::Mutex<SyntheticKeychain>);
impl SecureItems for SecureMemory {
    fn read(&self, k: ItemKey) -> VaultResult<'_, ProtectedValue> {
        Box::pin(async move {
            self.0
                .lock()
                .unwrap()
                .get(&(k.namespace, k.account))
                .cloned()
                .map(ProtectedValue)
                .ok_or(CredentialError::Missing)
        })
    }
    fn write(&self, k: ItemKey, v: ProtectedValue) -> VaultResult<'_, ()> {
        Box::pin(async move {
            self.0.lock().unwrap().insert((k.namespace, k.account), v.0);
            Ok(())
        })
    }
    fn remove(&self, k: ItemKey) -> VaultResult<'_, ()> {
        Box::pin(async move {
            self.0.lock().unwrap().remove(&(k.namespace, k.account));
            Ok(())
        })
    }
}
#[tokio::test]
async fn interrupted_private_recovery_survives_restart_until_the_exact_issuance_is_acknowledged() {
    use SyncOperation::*;
    use std::sync::Arc;
    let items = Arc::new(SecureMemory::default());
    let store = Arc::new(Store::default());
    let server = Server::default();
    let initialize = || {
        let vault = Arc::new(openless_adapter_credentials::Vault::new(
            "openless.synthetic",
            items.clone(),
        ));
        let key = vault.reference(SecretPurpose::SyncDevice);
        SyncAdapter::new(store.clone(), vault, key, Revision(1), server.clone())
    };
    let reviewed = consent(&[Scope::Core]);
    store
        .save(Revision(0), SyncSettings::Accepted(reviewed.clone()))
        .await
        .unwrap();
    let create = initialize();
    let SyncOutcome::RecoveryPhrase(phrase, initial) = create
        .execute(OperationId(1), reviewed.clone(), Create)
        .await
        .unwrap()
    else {
        panic!()
    };
    assert!(!phrase.0.is_empty());
    drop(create);
    let resumed = initialize();
    assert!(matches!(
        resumed.status().await.unwrap(),
        SyncState::Ready {
            recovery_pending: true,
            ..
        }
    ));
    let before = (server.opens(), server.writes());
    let SyncOutcome::RecoveryPhrase(resume, latest) = resumed
        .execute(OperationId(1), reviewed.clone(), ResumeRecovery)
        .await
        .unwrap()
    else {
        panic!()
    };
    assert!(resume.0 == phrase.0 && initial != latest);
    assert_eq!(
        resumed
            .execute(
                OperationId(2),
                reviewed.clone(),
                AcknowledgeRecovery(initial)
            )
            .await
            .err(),
        Some(SyncError::Conflict)
    );
    let mut renewed = reviewed.clone();
    renewed.0.revision = Revision(2);
    let (current, _) = SyncPreferences::load(&*store).await.unwrap();
    let current = store
        .save(current, SyncSettings::Accepted(renewed.clone()))
        .await
        .unwrap();
    assert_eq!(
        resumed
            .execute(OperationId(2), renewed, AcknowledgeRecovery(latest))
            .await
            .err(),
        Some(SyncError::Conflict)
    );
    store
        .save(current, SyncSettings::Accepted(reviewed.clone()))
        .await
        .unwrap();
    assert!(!server.contains_private(&phrase.0));
    assert!(items.0.lock().unwrap().values().any(|bytes| {
        bytes
            .windows(phrase.0.len())
            .any(|part| part == phrase.0.as_ref())
    }));
    resumed
        .execute(
            OperationId(3),
            reviewed.clone(),
            AcknowledgeRecovery(latest),
        )
        .await
        .unwrap();
    assert_eq!((server.opens(), server.writes()), before);
    assert!(items.0.lock().unwrap().values().all(|bytes| {
        !bytes
            .windows(phrase.0.len())
            .any(|part| part == phrase.0.as_ref())
    }));
    drop(resumed);
    let after = initialize();
    assert!(matches!(
        after.status().await.unwrap(),
        SyncState::Ready {
            recovery_pending: false,
            ..
        }
    ));
    assert_eq!(
        after
            .execute(OperationId(1), reviewed.clone(), ResumeRecovery)
            .await
            .err(),
        Some(SyncError::Missing)
    );
    after.disconnect().await.unwrap();
    let (rev, _) = SyncPreferences::load(&*store).await.unwrap();
    SyncPreferences::save(&*store, rev, SyncSettings::Accepted(reviewed.clone()))
        .await
        .unwrap();
    let replacement = initialize();
    let SyncOutcome::RecoveryPhrase(new, _) = replacement
        .execute(OperationId(1), reviewed.clone(), Create)
        .await
        .unwrap()
    else {
        panic!()
    };
    assert!(new.0 != phrase.0);
    assert_eq!(
        replacement
            .execute(OperationId(2), reviewed, AcknowledgeRecovery(latest))
            .await
            .err(),
        Some(SyncError::Conflict)
    );
    assert!(matches!(
        replacement.status().await.unwrap(),
        SyncState::Ready {
            recovery_pending: true,
            ..
        }
    ));
    replacement.disconnect().await.unwrap();
    assert!(items.0.lock().unwrap().is_empty());
}

#[tokio::test]
async fn passphrase_unlock_and_pairing_preserve_the_exact_private_backup_across_restart() {
    use SyncOperation::*;
    let server = Server::default();
    let owner = Device::new(&server);
    let other = Device::new(&server);
    let scopes = &[Scope::Core];
    owner.accept(scopes).await;
    other.accept(scopes).await;
    owner
        .store
        .edit(Scope::Core, "vocabulary", Some(b"local words"));
    let pass = || input(b"isolated owner passphrase");
    let SyncOutcome::RecoveryPhrase(phrase, stale) =
        owner.run(CreateWithPassphrase(pass())).await.unwrap()
    else {
        panic!("missing private backup")
    };
    let saved_at = owner
        .adapter
        .details()
        .await
        .unwrap()
        .last_synced_at
        .unwrap();
    let at_rest = owner.vault.resolve(device_ref()).await.unwrap();
    assert!(
        !at_rest
            .0
            .windows(phrase.0.len())
            .any(|w| w == phrase.0.as_ref())
    );
    assert!(!server.contains_private(&phrase.0));
    let adapter = SyncAdapter::new(
        owner.store.clone(),
        owner.vault.clone(),
        device_ref(),
        Revision(1),
        server.clone(),
    );
    let run = |op| adapter.execute(OperationId(9), consent(scopes), op);
    let before = server.opens();
    let details = adapter.details().await.unwrap();
    assert!(details.locked && details.passphrase_required);
    assert_eq!(
        run(Synchronize).await.err(),
        Some(SyncError::Authentication)
    );
    assert_eq!(
        run(Unlock(input(b"wrong passphrase"))).await.err(),
        Some(SyncError::Authentication)
    );
    assert_eq!(server.opens(), before);
    run(Unlock(pass())).await.unwrap();
    assert_eq!(
        adapter.details().await.unwrap().last_synced_at,
        Some(saved_at)
    );
    let SyncOutcome::RecoveryPhrase(again, receipt) = run(ResumeRecovery).await.unwrap() else {
        panic!("lost backup")
    };
    assert!(phrase.0 == again.0);
    assert_eq!(
        run(AcknowledgeRecovery(stale)).await.err(),
        Some(SyncError::Conflict)
    );
    run(AcknowledgeRecovery(receipt)).await.unwrap();
    let SyncOutcome::Invitation { address, pin } = run(Invitation).await.unwrap() else {
        panic!("missing invitation")
    };
    let SyncOutcome::PairingRequest {
        request,
        fingerprint,
    } = other
        .run(Pair {
            address: ProtectedInput(address.0),
            pin: ProtectedInput(pin.0),
        })
        .await
        .unwrap()
    else {
        panic!("no pairing request")
    };
    let approved = private(
        run(Approve {
            request: ProtectedInput(request.0),
            fingerprint: fingerprint.clone(),
        })
        .await,
    );
    let d = adapter.details().await.unwrap();
    assert_eq!(d.devices.len(), 2);
    assert!(d.current_device.is_some() && d.vault_fingerprint.is_some());
    let target = d
        .devices
        .iter()
        .find(|m| m.fingerprint == fingerprint)
        .unwrap()
        .id;
    let replay = private(run(DeviceReceipt(target)).await);
    let recovery = Device::new(&server);
    recovery.accept(scopes).await;
    other
        .run(EnrollWithPassphrase {
            receipt: approved,
            passphrase: input(b"isolated receiving pass"),
        })
        .await
        .unwrap();
    assert_eq!(
        other.store.get(Scope::Core, "vocabulary"),
        Some(vec![Some(b"local words".to_vec())])
    );
    run(Rotate).await.unwrap();
    run(ChangePassphrase {
        old: Some(pass()),
        new: Some(input(b"new protected phrase")),
    })
    .await
    .unwrap();
    run(Lock).await.unwrap();
    assert_eq!(
        run(Unlock(pass())).await.err(),
        Some(SyncError::Authentication)
    );
    run(Unlock(input(b"new protected phrase"))).await.unwrap();
    run(ChangePassphrase {
        old: Some(input(b"new protected phrase")),
        new: None,
    })
    .await
    .unwrap();
    assert!(!adapter.details().await.unwrap().passphrase_required);
    recovery
        .run(RecoverWithReceipt {
            phrase: ProtectedInput(phrase.0),
            receipt: Some(replay),
            passphrase: None,
        })
        .await
        .unwrap();
    assert_eq!(
        recovery.store.get(Scope::Core, "vocabulary"),
        Some(vec![Some(b"local words".to_vec())])
    );
    adapter.disconnect().await.unwrap();
    assert!(owner.vault.empty());
}

#[tokio::test]
async fn locked_reconnection_checks_the_original_anchor_then_demands_fresh_consent_and_account() {
    use SyncOperation::*;
    let server = Server::default();
    let owner = Device::new(&server);
    let scopes = &[Scope::Core];
    owner.accept(scopes).await;
    owner
        .store
        .edit(Scope::Core, "vocabulary", Some(b"retained local values"));
    let SyncOutcome::RecoveryPhrase(root, receipt) = owner
        .run(CreateWithPassphrase(input(b"old owner passphrase")))
        .await
        .unwrap()
    else {
        panic!()
    };
    owner.run(AcknowledgeRecovery(receipt)).await.unwrap();
    owner.run(Lock).await.unwrap();
    let binding = owner.adapter.details().await.unwrap().binding.unwrap();
    let check = |binding, phrase| CheckRecovery {
        binding,
        phrase,
        receipt: None,
        passphrase: Some(input(b"new owner passphrase")),
    };
    let unrelated = openless_sync_client::RecoveryRoot::generate()
        .unwrap()
        .phrase();
    let before = server.opens();
    assert!(
        owner
            .run(check(binding, input(unrelated.as_bytes())))
            .await
            .is_err()
    );
    assert!(owner.adapter.details().await.unwrap().locked);
    owner
        .store
        .edit(Scope::Core, "second", Some(b"local change"));
    assert!(owner.run(check(binding, input(&root.0))).await.is_err());
    let current = owner.adapter.details().await.unwrap().binding.unwrap();
    server.set_account("wrong account before reset");
    assert_eq!(
        owner.run(check(current, input(&root.0))).await.err(),
        Some(SyncError::Authentication)
    );
    assert!(owner.adapter.details().await.unwrap().locked);
    assert_eq!(server.opens(), before);
    server.set_account("original");
    let SyncOutcome::RecoveryChecked { token, valid_for } =
        owner.run(check(current, input(&root.0))).await.unwrap()
    else {
        panic!()
    };
    assert_eq!(valid_for, std::time::Duration::from_secs(600));
    assert_eq!(
        owner.adapter.status().await.unwrap(),
        SyncState::Disconnected
    );
    assert_eq!(
        owner.store.get(Scope::Core, "vocabulary"),
        Some(vec![Some(b"retained local values".to_vec())])
    );
    assert_eq!(
        owner.run(CompleteRecovery(token)).await.err(),
        Some(SyncError::ConsentRequired)
    );
    assert_eq!(before, server.opens());
    owner.accept(scopes).await;
    server.set_account("wrong user");
    assert!(owner.run(CompleteRecovery(token)).await.is_err());
    assert_eq!(before, server.opens());
    server.set_account("original");
    owner.run(CompleteRecovery(token)).await.unwrap();
    assert!(owner.run(CompleteRecovery(token)).await.is_err());
    owner.run(Lock).await.unwrap();
    owner
        .run(Unlock(input(b"new owner passphrase")))
        .await
        .unwrap();
    owner.run(Lock).await.unwrap();
    let updated = owner.adapter.details().await.unwrap().binding.unwrap();
    let SyncOutcome::RecoveryChecked { token: aborted, .. } =
        owner.run(check(updated, input(&root.0))).await.unwrap()
    else {
        panic!()
    };
    owner.adapter.discard_recovery(aborted).await.unwrap();
    owner.accept(scopes).await;
    assert!(owner.run(CompleteRecovery(aborted)).await.is_err());
}
