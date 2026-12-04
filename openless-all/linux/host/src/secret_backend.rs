//! Local credential routing. A locked or broken wallet is never a reason to
//! switch stores. Resolve lazily, off the startup path, and pin for this instance.
use openless_core::{credentials::CredentialKey, BackendError, SecretValue};
use std::{
    path::Path,
    sync::{Arc, OnceLock},
};

#[derive(Clone)]
pub(crate) struct SecretBackend(Arc<Backend>);
struct Backend {
    machine: crate::systemd_credentials::MachineCredentials,
    selected: OnceLock<bool>,
}
impl SecretBackend {
    pub(crate) fn open(directory: &Path) -> Self {
        Self(Arc::new(Backend {
            machine: crate::systemd_credentials::MachineCredentials::new(directory),
            selected: OnceLock::new(),
        }))
    }
    fn machine(&self) -> bool {
        *self.0.selected.get_or_init(|| {
            !crate::sandbox_secret::sandboxed() && crate::linux_access::secret_service_absent()
        })
    }
    pub(crate) fn read(
        &self,
        service: &str,
        account: &str,
    ) -> Result<Option<SecretValue>, BackendError> {
        if self.machine() {
            self.0.machine.read(service, account)
        } else {
            crate::credentials::read_account(service, account)
        }
    }
    pub(crate) fn write(
        &self,
        service: &str,
        account: &str,
        value: Option<&SecretValue>,
    ) -> Result<(), BackendError> {
        if self.machine() {
            self.0.machine.write(service, account, value)
        } else {
            crate::credentials::write_account(service, account, value)
        }
    }
    pub(crate) fn read_key(
        &self,
        key: &CredentialKey,
    ) -> Result<Option<SecretValue>, BackendError> {
        if self.machine() {
            self.0
                .machine
                .read(crate::credentials::KEYRING_SERVICE, &identity(key)?)
        } else {
            crate::credentials::read_secret(key)
        }
    }
    pub(crate) fn write_key(
        &self,
        key: &CredentialKey,
        value: Option<&SecretValue>,
    ) -> Result<(), BackendError> {
        if self.machine() {
            self.0
                .machine
                .write(crate::credentials::KEYRING_SERVICE, &identity(key)?, value)
        } else if let Some(value) = value {
            crate::credentials::write_secret(key, value)
        } else {
            crate::credentials::remove_secret(key)
        }
    }
}
fn identity(key: &CredentialKey) -> Result<String, BackendError> {
    serde_json::to_string(key).map_err(|_| {
        openless_core::BackendError::new(
            openless_core::BackendErrorCode::Internal,
            "Invalid credential identity",
        )
    })
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn selection_is_shared_and_pinned() {
        let temp = tempfile::tempdir().unwrap();
        let backend = SecretBackend::open(temp.path());
        backend.0.selected.set(false).unwrap();
        assert!(!backend.clone().machine());
        assert!(backend.0.selected.set(true).is_err());
    }
}
