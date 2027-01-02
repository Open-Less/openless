//! One vault per application identity, shared by migration and normal commands.
use futures::lock::Mutex;
use openless_credentials_contract::*;
use std::sync::Arc;

pub struct Vault {
    namespace: String,
    items: Arc<dyn SecureItems>,
    writer: Mutex<()>,
}

impl Vault {
    pub fn new(identity: &str, items: Arc<dyn SecureItems>) -> Self {
        Self {
            namespace: format!("{identity}.vault.v1"),
            items,
            writer: Mutex::new(()),
        }
    }
    /// Stable reference for host wiring, including before the first sign-in.
    pub fn reference(&self, purpose: SecretPurpose) -> CredentialRef {
        reference(&self.key(purpose))
    }
    fn key(&self, purpose: SecretPurpose) -> ItemKey {
        let account = match purpose {
            SecretPurpose::Provider(id) => format!("provider.{}", id.0),
            SecretPurpose::SearchProvider => "web.search".into(),
            SecretPurpose::SyncAccount => "sync.account".into(),
            SecretPurpose::SyncDevice => "sync.device".into(),
            SecretPurpose::Marketplace => "marketplace".into(),
            SecretPurpose::RemotePairing => "remote.pairing".into(),
        };
        ItemKey {
            namespace: self.namespace.clone(),
            account,
        }
    }
    fn lookup(&self, reference: CredentialRef) -> Result<ItemKey, CredentialError> {
        let account = reference
            .slot()
            .strip_prefix(&self.namespace)
            .and_then(|s| s.strip_prefix('/'))
            .ok_or(CredentialError::Missing)?;
        if !matches!(
            account,
            "sync.account" | "sync.device" | "marketplace" | "remote.pairing" | "web.search"
        ) && !account
            .strip_prefix("provider.")
            .and_then(|s| s.parse::<u64>().ok())
            .is_some_and(|n| format!("provider.{n}") == account)
        {
            return Err(CredentialError::Missing);
        }
        Ok(ItemKey {
            namespace: self.namespace.clone(),
            account: reference.0[self.namespace.len() + 1..].to_owned(),
        })
    }
    pub fn read_provider(
        self: Arc<Self>,
        channel: openless_values::ChannelId,
        id: CredentialRef,
    ) -> VaultResult<'static, ProtectedValue> {
        Box::pin(async move {
            let key = self.key(SecretPurpose::Provider(channel));
            if reference(&key).0 != id.slot() {
                return Err(CredentialError::PermissionDenied);
            }
            self.items.read(self.lookup(id)?).await
        })
    }
    /// Import a field extracted in memory from a legacy multi-account keychain item.
    pub fn adopt_input(
        self: Arc<Self>,
        purpose: SecretPurpose,
        value: ProtectedInput,
    ) -> VaultResult<'static, AdoptionOutcome> {
        Box::pin(async move { self.insert_missing(purpose, ProtectedValue(value.0)).await })
    }
    async fn insert_missing(
        &self,
        purpose: SecretPurpose,
        value: ProtectedValue,
    ) -> Result<AdoptionOutcome, CredentialError> {
        let _guard = self.writer.lock().await;
        let key = self.key(purpose);
        let reference = reference(&key);
        match self.items.read(key.clone()).await {
            Ok(_) => Ok(AdoptionOutcome::PreservedExisting(reference)),
            Err(CredentialError::Missing) => {
                self.items.write(key, value).await?;
                Ok(AdoptionOutcome::Adopted(reference))
            }
            Err(e) => Err(e),
        }
    }
}

fn reference(key: &ItemKey) -> CredentialRef {
    CredentialRef(format!("{}/{}", key.namespace, key.account))
}

impl CredentialVault for Vault {
    fn belongs_to(&self, purpose: SecretPurpose, reference: &CredentialRef) -> bool {
        self.reference(purpose).0 == reference.slot()
    }
    fn stage(
        &self,
        purpose: SecretPurpose,
        input: ProtectedInput,
    ) -> VaultResult<'_, CredentialRef> {
        Box::pin(async move {
            if !matches!(
                purpose,
                SecretPurpose::Provider(_)
                    | SecretPurpose::SyncAccount
                    | SecretPurpose::SearchProvider
            ) || input.0.is_empty()
            {
                return Err(CredentialError::PermissionDenied);
            }
            // The configuration transaction is the only publisher. A failed
            // draft never overwrites the value currently used by a reader.
            let mut key = self.key(purpose);
            key.account.push('#');
            key.account
                .push_str(&uuid::Uuid::new_v4().simple().to_string());
            let id = reference(&key);
            self.items.write(key, ProtectedValue(input.0)).await?;
            Ok(id)
        })
    }
    fn store(
        &self,
        purpose: SecretPurpose,
        input: ProtectedInput,
    ) -> VaultResult<'_, CredentialRef> {
        Box::pin(async move {
            let _guard = self.writer.lock().await;
            let key = self.key(purpose);
            let id = reference(&key);
            self.items.write(key, ProtectedValue(input.0)).await?;
            Ok(id)
        })
    }
    fn resolve(&self, id: CredentialRef) -> VaultResult<'_, ProtectedValue> {
        Box::pin(async move { self.items.read(self.lookup(id)?).await })
    }
    fn remove(&self, id: CredentialRef) -> VaultResult<'_, ()> {
        Box::pin(async move {
            let _guard = self.writer.lock().await;
            self.items.remove(self.lookup(id)?).await
        })
    }
}
impl LegacyCredentialImport for Vault {
    fn adopt(
        &self,
        legacy: ItemKey,
        destination: SecretPurpose,
    ) -> VaultResult<'_, AdoptionOutcome> {
        Box::pin(async move {
            match self.items.read(legacy).await {
                Ok(value) => self.insert_missing(destination, value).await,
                Err(CredentialError::Missing) => Ok(AdoptionOutcome::MissingSource),
                Err(e) => Err(e),
            }
        })
    }
}
