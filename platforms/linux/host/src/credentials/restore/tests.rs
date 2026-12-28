use super::*;
use openless_core::credentials::SyncCredentialRecord;
use std::{cell::RefCell, collections::HashMap};

#[derive(Default)]
struct Vault {
    entries: RefCell<HashMap<String, SecretValue>>,
    fault: RefCell<Option<Fault>>,
}

enum Fault {
    Reject,
    Late,
    Corrupt,
    Delete,
    ChangeSettings(LinuxCredentialStore),
    FailPublication(PathBuf),
}

impl Wallet for Vault {
    fn read_key(&self, address: WalletKey<'_>) -> Result<Option<SecretValue>, BackendError> {
        Ok(self.entries.borrow().get(&address.account()?).cloned())
    }

    fn write_key(
        &self,
        address: WalletKey<'_>,
        value: Option<&SecretValue>,
    ) -> Result<(), BackendError> {
        let account = address.account()?;
        let Some(value) = value else {
            if matches!(*self.fault.borrow(), Some(Fault::Delete)) {
                self.fault.take();
                return Err(transactions::unknown());
            }
            self.entries.borrow_mut().remove(&account);
            return Ok(());
        };
        // Intervene only on the second account, once a real partial batch exists.
        if address.key.account == OMNI_MODEL_ACCOUNT {
            match self.fault.take() {
                Some(Fault::Reject) => return Err(busy()),
                Some(Fault::Late) => {
                    self.entries.borrow_mut().insert(account, value.clone());
                    return Err(transactions::unknown());
                }
                Some(Fault::Corrupt) => return Ok(()),
                Some(Fault::ChangeSettings(store)) => {
                    store.set_active_provider_immediate(ProviderSlot::Omni, "concurrent")?;
                }
                Some(Fault::FailPublication(path)) => {
                    std::fs::rename(&path, path.with_extension("saved")).unwrap();
                    std::fs::create_dir(&path).unwrap();
                }
                other => *self.fault.borrow_mut() = other,
            }
        }
        self.entries.borrow_mut().insert(account, value.clone());
        Ok(())
    }
}

fn snapshot(id: &str, value: &str) -> SyncCredentials {
    SyncCredentials {
        channels: vec![SyncChannel {
            id: id.into(),
            namespace: SyncNamespace::Omni,
            provider_type: id.into(),
            name: id.into(),
            enabled: true,
            order: 0,
            active: true,
            configuration: Default::default(),
        }],
        credentials: vec![SyncCredentialRecord {
            channel_id: id.into(),
            namespace: SyncNamespace::Omni,
            accounts: [
                (OMNI_API_KEY_ACCOUNT.into(), value.into()),
                (OMNI_MODEL_ACCOUNT.into(), "fixture-model".into()),
            ]
            .into(),
        }],
    }
}

fn value(store: &LinuxCredentialStore, vault: &Vault, id: &str) -> Option<SecretValue> {
    let key = CredentialKey::new(
        CredentialNamespace::Omni,
        Some(id.into()),
        OMNI_API_KEY_ACCOUNT,
    )
    .unwrap();
    store
        .read_with(key, |address| vault.read_key(address))
        .unwrap()
}

#[test]
fn failed_candidate_cannot_change_a_live_key_or_prevent_recovery() {
    for fault in [Fault::Reject, Fault::Late, Fault::Corrupt] {
        let root = tempfile::tempdir().unwrap();
        let store = LinuxCredentialStore::open(root.path()).unwrap();
        let wallet = Vault::default();
        store
            .restore(snapshot("sample", "old-secret"), &wallet)
            .unwrap();
        *wallet.fault.borrow_mut() = Some(fault);
        assert!(store
            .restore(snapshot("sample", "new-secret"), &wallet)
            .is_err());
        let store = LinuxCredentialStore::open(root.path()).unwrap();
        let state = store.snapshot().unwrap();
        assert!(state.uncertain_keys.is_empty());
        assert!(state.inactive.is_some());
        assert_eq!(
            value(&store, &wallet, "sample").unwrap().expose_secret(),
            "old-secret"
        );
        assert!(!std::fs::read_to_string(&store.metadata_path)
            .unwrap()
            .contains("-secret"));
        store
            .restore(snapshot("sample", "new-secret"), &wallet)
            .unwrap();
        assert_eq!(
            value(&store, &wallet, "sample").unwrap().expose_secret(),
            "new-secret"
        );
        assert_eq!(wallet.entries.borrow().len(), 2);
    }
}

#[test]
fn interrupted_publication_preserves_the_original_channel_and_user_edits() {
    for concurrent in [true, false] {
        let root = tempfile::tempdir().unwrap();
        let store = LinuxCredentialStore::open(root.path()).unwrap();
        let wallet = Vault::default();
        store
            .restore(snapshot("old", "first-secret"), &wallet)
            .unwrap();
        let path = &store.metadata_path;
        *wallet.fault.borrow_mut() = Some(if concurrent {
            Fault::ChangeSettings(store.clone())
        } else {
            Fault::FailPublication(path.clone())
        });
        let err = store
            .restore(snapshot("new", "second-secret"), &wallet)
            .unwrap_err();
        if concurrent {
            assert_eq!(err.code, BackendErrorCode::Busy);
        } else {
            assert_eq!(err.code, BackendErrorCode::Persistence);
            std::fs::remove_dir(path).unwrap();
            std::fs::rename(path.with_extension("saved"), path).unwrap();
        }
        let store = LinuxCredentialStore::open(root.path()).unwrap();
        assert!(value(&store, &wallet, "new").is_none());
        assert_eq!(
            value(&store, &wallet, "old").unwrap().expose_secret(),
            "first-secret"
        );
        assert_eq!(
            store
                .snapshot()
                .unwrap()
                .metadata
                .active_provider(ProviderSlot::Omni),
            if concurrent { "concurrent" } else { "old" }
        );
        store
            .restore(snapshot("new", "second-secret"), &wallet)
            .unwrap();
        assert_eq!(wallet.entries.borrow().len(), 2);
    }
}

#[test]
fn retiring_a_v1_generation_never_resolves_an_unscoped_key_to_the_active_provider() {
    let root = tempfile::tempdir().unwrap();
    let wallet = Vault::default();
    let raw = CredentialKey::new(CredentialNamespace::Omni, None, OMNI_API_KEY_ACCOUNT).unwrap();
    let scoped = CredentialKey::new(
        CredentialNamespace::Omni,
        Some("sample".into()),
        OMNI_API_KEY_ACCOUNT,
    )
    .unwrap();
    let application = CredentialKey::new(
        CredentialNamespace::Application,
        Some("sample".into()),
        "token",
    )
    .unwrap();
    for key in [&raw, &scoped, &application] {
        wallet.entries.borrow_mut().insert(
            serde_json::to_string(key).unwrap(),
            SecretValue::new("v1-secret"),
        );
    }
    let file = root.path().join("credential-metadata.json");
    std::fs::write(
        &file,
        serde_json::to_vec(&serde_json::json!({"version":1,"keys":[raw,scoped,application]}))
            .unwrap(),
    )
    .unwrap();
    let store = LinuxCredentialStore::open(root.path()).unwrap();
    store
        .set_active_provider_immediate(ProviderSlot::Omni, "sample")
        .unwrap();
    *wallet.fault.borrow_mut() = Some(Fault::Delete);
    store
        .restore(snapshot("sample", "restored-secret"), &wallet)
        .unwrap();
    let store = LinuxCredentialStore::open(root.path()).unwrap();
    assert!(store.snapshot().unwrap().inactive.is_some());
    assert_eq!(
        value(&store, &wallet, "sample").unwrap().expose_secret(),
        "restored-secret"
    );
    store
        .restore(snapshot("sample", "next-secret"), &wallet)
        .unwrap();
    let state = store.snapshot().unwrap();
    assert!(state.inactive.is_none());
    assert_eq!(wallet.entries.borrow().len(), 4);
    for key in [&raw, &application] {
        assert!(state.keys.contains(key));
        assert_eq!(
            wallet
                .read_key(state.wallet_key(key))
                .unwrap()
                .unwrap()
                .expose_secret(),
            "v1-secret"
        );
    }
    assert!(!wallet
        .entries
        .borrow()
        .contains_key(&serde_json::to_string(&scoped).unwrap()));
    assert_eq!(
        value(&store, &wallet, "sample").unwrap().expose_secret(),
        "next-secret"
    );
}

#[test]
fn context_window_account_round_trips_through_restore_and_omits_when_absent() {
    let account = openless_core::llm_protocol::CONTEXT_WINDOW_ACCOUNT;
    let root = tempfile::tempdir().unwrap();
    let store = LinuxCredentialStore::open(root.path()).unwrap();
    let wallet = Vault::default();
    let make_snapshot = |with_limit: Option<&str>| {
        let mut accounts = std::collections::BTreeMap::new();
        accounts.insert(LLM_API_KEY_ACCOUNT.into(), "fixture-llm-secret".into());
        if let Some(limit) = with_limit {
            accounts.insert(account.into(), limit.into());
        }
        SyncCredentials {
            channels: vec![SyncChannel {
                id: "llm-one".into(),
                namespace: SyncNamespace::Llm,
                provider_type: "openai".into(),
                name: "Primary".into(),
                enabled: true,
                order: 0,
                active: true,
                configuration: Default::default(),
            }],
            credentials: vec![SyncCredentialRecord {
                channel_id: "llm-one".into(),
                namespace: SyncNamespace::Llm,
                accounts,
            }],
        }
    };

    let without = make_snapshot(None);
    store.restore(without.clone(), &wallet).unwrap();
    let exported = store.export_sync_credentials_with(&wallet).unwrap();
    assert_eq!(exported.credentials, without.credentials);
    assert!(!exported.credentials[0].accounts.contains_key(account));

    let with = make_snapshot(Some("0"));
    store.restore(with.clone(), &wallet).unwrap();
    let reopened = LinuxCredentialStore::open(root.path()).unwrap();
    let exported = reopened.export_sync_credentials_with(&wallet).unwrap();
    assert_eq!(exported.credentials, with.credentials);
    assert_eq!(
        exported.credentials[0]
            .accounts
            .get(account)
            .map(String::as_str),
        Some("0")
    );
}

#[test]
fn a_provider_restore_cannot_write_device_or_account_secrets() {
    let root = tempfile::tempdir().unwrap();
    let store = LinuxCredentialStore::open(root.path()).unwrap();
    let wallet = Vault::default();
    let journal = format!("cloud-sync.e2ee.local.{}", "a".repeat(64));
    for name in [
        "sync.device_seed",
        "sync.dav_password",
        "sync.session_token",
        openless_core::MARKETPLACE_GITHUB_TOKEN_ACCOUNT,
        &journal,
    ] {
        let mut incoming = snapshot("sample", "fixture");
        incoming.credentials[0]
            .accounts
            .insert(name.into(), "private".into());
        let error = store.restore(incoming, &wallet).unwrap_err();
        assert_eq!(error.code, BackendErrorCode::InvalidArgument);
        assert!(wallet.entries.borrow().is_empty());
        assert!(!store.metadata_path.exists());
    }
}
