use futures::executor::block_on;
use openless_adapter_credentials::Vault;
use openless_credentials_contract::*;
use openless_values::ChannelId;
use std::{
    collections::HashMap,
    sync::{Arc, Mutex},
};
type Keychain = HashMap<(String, String), Box<[u8]>>;
#[derive(Default)]
struct Items(Mutex<Keychain>);
impl SecureItems for Items {
    fn read(&self, key: ItemKey) -> VaultResult<'_, ProtectedValue> {
        Box::pin(async move {
            self.0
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
            self.0
                .lock()
                .unwrap()
                .insert((key.namespace, key.account), value.0);
            Ok(())
        })
    }
    fn remove(&self, key: ItemKey) -> VaultResult<'_, ()> {
        Box::pin(async move {
            self.0.lock().unwrap().remove(&(key.namespace, key.account));
            Ok(())
        })
    }
}

#[test]
fn adopts_once_and_isolates_accounts_and_namespaces() {
    block_on(async {
        let items = Arc::new(Items::default());
        let vault = Arc::new(Vault::new("alpha", items.clone()));
        let other = Vault::new("beta", items.clone());
        let key = ItemKey {
            namespace: "legacy".into(),
            account: "asr.api_key".into(),
        };
        items
            .write(key.clone(), ProtectedValue(vec![0, 255].into()))
            .await
            .unwrap();
        let purpose = SecretPurpose::Provider(ChannelId(88));
        let restored = vault.reference(purpose.clone());
        let outcome = vault.adopt(key.clone(), purpose.clone()).await.unwrap();
        assert!(matches!(outcome, AdoptionOutcome::Adopted(_)));
        let AdoptionOutcome::Adopted(reference) = outcome else {
            unreachable!()
        };
        assert_eq!(reference, restored);
        assert_eq!(
            vault.resolve(reference.clone()).await.unwrap().0.as_ref(),
            &[0, 255]
        );
        let newer = vault
            .store(purpose.clone(), ProtectedInput(vec![4].into()))
            .await
            .unwrap();
        assert_eq!(
            vault.adopt(key.clone(), purpose).await.unwrap(),
            AdoptionOutcome::PreservedExisting(newer.clone())
        );
        for (i, p) in [
            SecretPurpose::SyncAccount,
            SecretPurpose::SyncDevice,
            SecretPurpose::Marketplace,
            SecretPurpose::RemotePairing,
            SecretPurpose::Provider(ChannelId(99)),
        ]
        .into_iter()
        .enumerate()
        {
            let r = vault
                .store(p, ProtectedInput(vec![i as u8].into()))
                .await
                .unwrap();
            assert!(matches!(
                vault.clone().read_provider(ChannelId(88), r.clone()).await,
                Err(CredentialError::PermissionDenied)
            ));
            assert_eq!(vault.resolve(r).await.unwrap().0.as_ref(), &[i as u8]);
        }
        assert!(other.resolve(newer.clone()).await.is_err());
        assert!(
            vault
                .resolve(CredentialRef("legacy/asr.api_key".into()))
                .await
                .is_err()
        );
        assert_eq!(vault.resolve(newer.clone()).await.unwrap().0.as_ref(), &[4]);
        assert_eq!(
            vault
                .clone()
                .read_provider(ChannelId(88), newer.clone())
                .await
                .unwrap()
                .0
                .as_ref(),
            &[4]
        );
        vault.remove(newer.clone()).await.unwrap();
        assert!(matches!(
            vault.resolve(newer).await,
            Err(CredentialError::Missing)
        ));
        assert_eq!(items.read(key).await.unwrap().0.as_ref(), &[0, 255]);
    })
}

#[test]
fn immutable_candidate_cannot_replace_live_channel_or_dav_credentials() {
    block_on(async {
        let items = Arc::new(Items::default());
        let vault = Arc::new(Vault::new("synthetic.generation", items.clone()));
        for purpose in [
            SecretPurpose::Provider(ChannelId(17)),
            SecretPurpose::SyncAccount,
        ] {
            let live = vault
                .store(
                    purpose.clone(),
                    ProtectedInput(b"installed".to_vec().into()),
                )
                .await
                .unwrap();
            let a = vault
                .stage(
                    purpose.clone(),
                    ProtectedInput(b"abandoned".to_vec().into()),
                )
                .await
                .unwrap();
            let b = vault
                .stage(
                    purpose.clone(),
                    ProtectedInput(b"replacement".to_vec().into()),
                )
                .await
                .unwrap();
            assert_ne!(a, b);
            assert_ne!(live, b);
            vault.remove(a.clone()).await.unwrap();
            let reopened = Arc::new(Vault::new("synthetic.generation", items.clone()));
            assert!(matches!(
                reopened.resolve(a).await,
                Err(CredentialError::Missing)
            ));
            assert_eq!(
                reopened.resolve(live).await.unwrap().0.as_ref(),
                b"installed"
            );
            assert_eq!(
                reopened.resolve(b.clone()).await.unwrap().0.as_ref(),
                b"replacement"
            );
            if let SecretPurpose::Provider(id) = purpose {
                assert_eq!(
                    reopened
                        .clone()
                        .read_provider(id, b.clone())
                        .await
                        .unwrap()
                        .0
                        .as_ref(),
                    b"replacement"
                );
                assert!(matches!(
                    reopened.read_provider(ChannelId(16), b).await,
                    Err(CredentialError::PermissionDenied)
                ));
            }
        }
    });
}
