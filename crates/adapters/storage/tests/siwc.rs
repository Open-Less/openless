//! Synthetic upgrades and replica exchange. OAuth grants belong to the device
//! that authorized them, even when provider-key synchronization is enabled.
use futures::executor::block_on;
use openless_adapter_storage::Storage;
use openless_credentials_contract::*;
use openless_lifecycle_contract::Migration;
use openless_providers_contract::*;
use openless_sync_contract::{
    Anchor, Candidate, ReplicaChange, Scan, Scope, Scopes, Settlement, SyncData,
};
use openless_values::{ChannelId, Revision};
use serde_json::json;
use std::collections::BTreeMap;
use std::sync::{
    Arc, Mutex,
    atomic::{AtomicUsize, Ordering::SeqCst},
};

type Keychain = BTreeMap<(String, String), Box<[u8]>>;

#[derive(Default)]
struct Device {
    values: Mutex<Keychain>,
    key_reads: AtomicUsize,
    key_writes: AtomicUsize,
}
impl SecureItems for Device {
    fn read(&self, key: ItemKey) -> VaultResult<'_, ProtectedValue> {
        Box::pin(async move {
            self.values
                .lock()
                .unwrap()
                .get(&(key.namespace, key.account))
                .cloned()
                .map(ProtectedValue)
                .ok_or(CredentialError::Missing)
        })
    }
    fn write(&self, key: ItemKey, value: ProtectedValue) -> VaultResult<'_, ()> {
        Box::pin(async move {
            self.values
                .lock()
                .unwrap()
                .insert((key.namespace, key.account), value.0);
            Ok(())
        })
    }
    fn remove(&self, _: ItemKey) -> VaultResult<'_, ()> {
        panic!("source storage is immutable")
    }
}
impl CredentialVault for Device {
    fn stage(
        &self,
        purpose: SecretPurpose,
        input: ProtectedInput,
    ) -> VaultResult<'_, CredentialRef> {
        assert_eq!(purpose, SecretPurpose::Provider(ChannelId(7)));
        assert_eq!(input.0.as_ref(), b"synthetic-api-key");
        self.store(purpose, input)
    }
    fn store(&self, _: SecretPurpose, _: ProtectedInput) -> VaultResult<'_, CredentialRef> {
        self.key_writes.fetch_add(1, SeqCst);
        Box::pin(async { Ok(CredentialRef("api-key-slot".into())) })
    }
    fn resolve(&self, _: CredentialRef) -> VaultResult<'_, ProtectedValue> {
        panic!("unexpected grant resolution")
    }
    fn remove(&self, _: CredentialRef) -> VaultResult<'_, ()> {
        panic!("unexpected removal")
    }
}
impl Device {
    fn open(self: &Arc<Self>, root: &tempfile::TempDir) -> Storage {
        let adopt = self.clone();
        let export = self.clone();
        Storage::open(
            &root.path().join("profile"),
            &root.path().join("upgrade"),
            "test.openless",
            self.clone(),
            self.clone(),
            Arc::new(move |_, _| {
                adopt.key_writes.fetch_add(1, SeqCst);
                Box::pin(async { Ok(AdoptionOutcome::Adopted(CredentialRef("synthetic".into()))) })
            }),
            Arc::new(move |_, _| {
                export.key_reads.fetch_add(1, SeqCst);
                Box::pin(async { Ok(ProtectedValue(b"synthetic-api-key".as_slice().into())) })
            }),
        )
        .unwrap()
    }
}

fn cloud(config: &ProviderConfiguration, id: ChannelId) -> &CloudChannel {
    match &config.channels.iter().find(|c| c.id == id).unwrap().target {
        ChannelTarget::Cloud(c) => c,
        _ => panic!("expected cloud profile"),
    }
}
fn sync(left: &Storage, right: &Storage) {
    let scopes = Scopes::from([Scope::Credentials]);
    let mut records = vec![];
    left.scan(&scopes, Scan::Checkpoint, &mut |record| {
        records.push(record);
        Ok(())
    })
    .unwrap();
    let start = right.head(&scopes).unwrap().generation;
    let g = right.commit(start, ReplicaChange::BeginPull).unwrap();
    let g = right.commit(g, ReplicaChange::Stage(records)).unwrap();
    right
        .commit(
            g,
            ReplicaChange::Settle {
                anchor: Anchor {
                    validator: "synthetic".into(),
                    checkpoint: vec![1].into(),
                    complete: scopes,
                },
                settlement: Settlement::Pulled,
                merge: |_, _, incoming| {
                    Ok(incoming
                        .iter()
                        .map(|c| match c {
                            Candidate::Value(v) => Candidate::Value(ProtectedValue(v.0.clone())),
                            Candidate::Deleted => Candidate::Deleted,
                        })
                        .collect())
                },
            },
        )
        .unwrap();
}

#[test]
fn upgrading_oauth_profiles_never_adopts_or_exports_their_fields_as_provider_keys() {
    block_on(async {
        let directory = tempfile::tempdir().unwrap();
        let device = Arc::new(Device::default());
        let original=json!({"version":2,"providers":{"llm":{
            "first":{"displayName":"Personal","providerType":"chatgpt_siwc","model":"chat"},
            "second":{"displayName":"Work","providerType":"codex_oauth","apiKey":"synthetic obsolete field"}
        }}}).to_string();
        let key = ("test.openless".to_owned(), "credentials.v2".to_owned());
        device
            .values
            .lock()
            .unwrap()
            .insert(key.clone(), original.as_bytes().into());
        let store = device.open(&directory);
        store.migrate().await.unwrap();
        assert_eq!(device.key_reads.load(SeqCst), 0);
        assert_eq!(device.key_writes.load(SeqCst), 0);
        let profiles = store.load().await.unwrap();
        assert_eq!(profiles.channels.len(), 2);
        for row in &profiles.channels {
            assert_eq!(
                cloud(&profiles, row.id).credential,
                Some(CredentialRef::provider_account(row.id))
            );
        }
        assert_eq!(
            device.values.lock().unwrap().get(&key).unwrap().as_ref(),
            original.as_bytes()
        );
        drop(store);
        let reopened = device.open(&directory);
        reopened.migrate().await.unwrap();
        assert_eq!(reopened.load().await.unwrap(), profiles);
    })
}

fn profile(id: u64, service: &str, credential: Option<CredentialRef>) -> Channel {
    Channel {
        id: ChannelId(id),
        name: service.into(),
        role: ProviderRole::LanguageModel,
        enabled: true,
        priority: id as u16,
        target: ChannelTarget::Cloud(CloudChannel {
            advanced: Default::default(),
            service: ServiceId(service.into()),
            credential,
            endpoint: None,
            model: None,
        }),
    }
}
#[test]
fn receiving_settings_keeps_the_matching_local_account_but_never_copies_a_peers_grant() {
    block_on(async {
        let a = tempfile::tempdir().unwrap();
        let b = tempfile::tempdir().unwrap();
        let from = Arc::new(Device::default());
        let to = Arc::new(Device::default());
        let left = from.open(&a);
        let right = to.open(&b);
        left.migrate().await.unwrap();
        right.migrate().await.unwrap();
        let config = |channels| ProviderConfiguration {
            revision: Revision(0),
            pipeline: Pipeline::Traditional,
            local_asr_backup: false,
            channels,
        };
        let own = CredentialRef::provider_account(ChannelId(5));
        right
            .save(config(vec![profile(5, "chatgpt_siwc", Some(own.clone()))]))
            .await
            .unwrap();
        left.save(config(vec![
            profile(5, "chatgpt_siwc", None),
            profile(
                6,
                "codex_oauth",
                Some(CredentialRef::provider_account(ChannelId(6))),
            ),
            profile(7, "openai", Some(CredentialRef("api-slot".into()))),
        ]))
        .await
        .unwrap();
        sync(&left, &right);
        let imported = right.load().await.unwrap();
        assert_eq!(cloud(&imported, ChannelId(5)).credential, Some(own));
        assert_eq!(cloud(&imported, ChannelId(6)).credential, None);
        assert_eq!(
            cloud(&imported, ChannelId(7)).credential,
            Some(CredentialRef("api-key-slot".into()))
        );
        assert_eq!(from.key_reads.load(SeqCst), 1);
        assert_eq!(to.key_reads.load(SeqCst), 0);
        assert_eq!(to.key_writes.load(SeqCst), 1);
    })
}
