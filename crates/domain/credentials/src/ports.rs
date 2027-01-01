use crate::model::*;
use openless_values::BoxFuture;

pub type VaultResult<'a, T> = BoxFuture<'a, Result<T, CredentialError>>;

pub trait CredentialVault: Send + Sync {
    fn store(
        &self,
        purpose: SecretPurpose,
        input: ProtectedInput,
    ) -> VaultResult<'_, CredentialRef>;
    fn resolve(&self, reference: CredentialRef) -> VaultResult<'_, ProtectedValue>;
    fn remove(&self, reference: CredentialRef) -> VaultResult<'_, ()>;
}

/// Native protected storage. Implementations keep platform handles private.
pub trait SecureItems: Send + Sync {
    fn read(&self, key: ItemKey) -> VaultResult<'_, ProtectedValue>;
    fn write(&self, key: ItemKey, value: ProtectedValue) -> VaultResult<'_, ()>;
    fn remove(&self, key: ItemKey) -> VaultResult<'_, ()>;
}

/// Adoption preserves source items and any newer destination secret across retries.
pub trait LegacyCredentialImport: Send + Sync {
    fn adopt(
        &self,
        legacy: ItemKey,
        destination: SecretPurpose,
    ) -> VaultResult<'_, AdoptionOutcome>;
}
