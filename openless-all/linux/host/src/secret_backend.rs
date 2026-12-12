//! Local credential routing. A locked or broken wallet is never a reason to
//! switch stores. Resolve lazily off startup and durably bind the configuration
//! directory before accessing secrets. Backend changes require explicit migration.
use openless_core::{credentials::CredentialKey, BackendError, SecretValue};
use std::{
    path::{Path, PathBuf},
    sync::Arc,
};

#[derive(Clone)]
pub(crate) struct SecretBackend(Arc<Backend>);
struct Backend {
    machine: crate::systemd_credentials::MachineCredentials,
    directory: PathBuf,
    legacy_keyring: bool,
}
impl SecretBackend {
    pub(crate) fn open(directory: &Path) -> Self {
        Self(Arc::new(Backend {
            machine: crate::systemd_credentials::MachineCredentials::new(directory),
            directory: directory.to_owned(),
            legacy_keyring: directory.join("credential-metadata.json").exists(),
        }))
    }
    #[cfg(test)]
    pub(crate) fn open_with_tool(directory: &Path, executable: &Path) -> Self {
        Self(Arc::new(Backend {
            machine: crate::systemd_credentials::MachineCredentials::with_executable(directory, executable),
            directory: directory.to_owned(),
            legacy_keyring: directory.join("credential-metadata.json").exists(),
        }))
    }
    fn machine(&self) -> Result<bool, BackendError> {
        self.bind_checked(|| {
            if crate::sandbox_secret::sandboxed() { return Ok(false); }
            if !crate::linux_access::secret_service_absent()? { return Ok(false); }
            self.0.machine.ensure_available()?;
            // Encryption preflight can take time. Recheck both ownership and
            // activation before making a new machine-store binding durable.
            crate::linux_access::secret_service_absent()
        }, || self.0.machine.ensure_available())
    }
    #[cfg(test)]
    fn bind(&self, probe: impl FnOnce() -> Result<bool, BackendError>) -> Result<bool, BackendError> {
        self.bind_checked(probe, || Ok(()))
    }
    fn bind_checked(&self, probe: impl FnOnce() -> Result<bool, BackendError>, verify_machine: impl FnOnce() -> Result<(), BackendError>) -> Result<bool, BackendError> {
        use fs2::FileExt;
        use std::io::Write;
        let failed = || BackendError::new(openless_core::BackendErrorCode::Persistence,
            "Credential backend binding unavailable; no backend was changed. Restore the bound backend or explicitly migrate credentials");
        std::fs::create_dir_all(&self.0.directory).map_err(|_| failed())?;
        let lock = std::fs::OpenOptions::new().create(true).truncate(false).read(true).write(true)
            .open(self.0.directory.join("credential-backend.lock")).map_err(|_| failed())?;
        lock.lock_exclusive().map_err(|_| failed())?;
        let path = self.0.directory.join("credential-backend");
        match std::fs::read(&path) {
            Ok(value) => return match value.as_slice() {
                b"keyring\n" => Ok(false), b"systemd-creds\n" => Ok(true), _ => Err(failed()),
            },
            Err(error) if error.kind() == std::io::ErrorKind::NotFound => (),
            Err(_) => return Err(failed()),
        }
        // Existing machine ciphertext proves its backend even if metadata exists.
        // Existing legacy metadata without ciphertext stays on Keyring.
        let machine_exists = match std::fs::read_dir(self.0.directory.join("credentials.encrypted")) {
            Ok(mut entries) => entries.next().transpose().map_err(|_| failed())?.is_some(),
            Err(error) if error.kind() == std::io::ErrorKind::NotFound => false,
            Err(_) => return Err(failed()),
        };
        let mut legacy_keyring = self.0.legacy_keyring || self.0.directory.join("siwc-transaction.lock").exists();
        // Wrapping keys may exist without any provider metadata. Encrypted
        // local E2EE documents are evidence of a legacy vault, not a new store.
        for root in ["encrypted-sync", "encrypted-sync-limited-v1"] {
            match std::fs::read_dir(self.0.directory.join(root)) {
                Ok(entries) => for entry in entries {
                    if entry.map_err(|_| failed())?.path().extension().is_some_and(|ext| ext == "enc") {
                        legacy_keyring = true;
                    }
                },
                Err(error) if error.kind() == std::io::ErrorKind::NotFound => (),
                Err(_) => return Err(failed()),
            }
        }
        let machine = if machine_exists {
            verify_machine()?;
            true
        } else if legacy_keyring { false } else { probe()? };
        let mut file = tempfile::NamedTempFile::new_in(&self.0.directory).map_err(|_| failed())?;
        file.write_all(if machine { b"systemd-creds\n" } else { b"keyring\n" }).map_err(|_| failed())?;
        file.as_file().sync_all().map_err(|_| failed())?;
        file.persist(&path).map_err(|_| failed())?;
        std::fs::File::open(&self.0.directory).and_then(|dir| dir.sync_all()).map_err(|_| failed())?;
        Ok(machine)
    }
    #[cfg(feature = "qa-harness")]
    fn qa_read(&self, namespace: &str, account: &str) -> Result<Option<SecretValue>, BackendError> {
        openless_core::qa_harness::QaFileVault::read(&self.0.directory, namespace, account)
            .map(|value| value.map(SecretValue::new))
            .map_err(|message| BackendError::new(openless_core::BackendErrorCode::Persistence, message))
    }

    #[cfg(feature = "qa-harness")]
    fn qa_write(
        &self,
        namespace: &str,
        account: &str,
        value: Option<&SecretValue>,
    ) -> Result<(), BackendError> {
        use openless_core::qa_harness::QaFileVault;
        let directory = &self.0.directory;
        match value {
            Some(secret) => QaFileVault::write(directory, namespace, account, secret.expose_secret()),
            None => QaFileVault::remove(directory, namespace, account),
        }
        .map_err(|message| BackendError::new(openless_core::BackendErrorCode::Persistence, message))
    }

    pub(crate) fn read(
        &self,
        service: &str,
        account: &str,
    ) -> Result<Option<SecretValue>, BackendError> {
        #[cfg(feature = "qa-harness")]
        if openless_core::qa_harness::is_enabled() {
            return self.qa_read("sync-secrets", account);
        }
        if self.machine()? {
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
        #[cfg(feature = "qa-harness")]
        if openless_core::qa_harness::is_enabled() {
            return self.qa_write("sync-secrets", account, value);
        }
        if self.machine()? {
            self.0.machine.write(service, account, value)
        } else {
            crate::credentials::write_account(service, account, value)
        }
    }
    pub(crate) fn read_key(
        &self,
        key: &CredentialKey,
    ) -> Result<Option<SecretValue>, BackendError> {
        #[cfg(feature = "qa-harness")]
        if openless_core::qa_harness::is_enabled() {
            return self.qa_read("credentials", &identity(key)?);
        }
        if self.machine()? {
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
        #[cfg(feature = "qa-harness")]
        if openless_core::qa_harness::is_enabled() {
            return self.qa_write("credentials", &identity(key)?, value);
        }
        if self.machine()? {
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
    fn bus_failure_does_not_create_a_binding_and_corruption_fails_closed() {
        let temp = tempfile::tempdir().unwrap();
        let backend = SecretBackend::open(temp.path());
        assert!(backend.bind(|| Err(BackendError::new(openless_core::BackendErrorCode::Persistence, "bus down"))).is_err());
        assert!(!temp.path().join("credential-backend").exists());
        std::fs::write(temp.path().join("credential-backend"), "unknown backend").unwrap();
        assert!(backend.bind(|| panic!("corrupt identity cannot reselect")).is_err());
    }
    #[test]
    fn machine_credentials_and_wrapping_key_survive_service_appearance_and_delete() {
        use std::os::unix::fs::PermissionsExt;
        let temp = tempfile::tempdir().unwrap();
        let helper = temp.path().join("fixture");
        // Protocol-only fixture; production uses systemd's authenticated cipher.
        std::fs::write(&helper, "#!/bin/sh\ncase \"$1\" in\n--version) exit 0;;\nencrypt) printf '%s\\n' \"$5\"; base64;;\ndecrypt) read -r name; test \"$name\" = \"$5\" || exit 1; base64 -d;;\n*) exit 1;;\nesac\n").unwrap();
        std::fs::set_permissions(&helper, std::fs::Permissions::from_mode(0o700)).unwrap();
        let open = || {
            let backend = SecretBackend::open(temp.path());
            SecretBackend(Arc::new(Backend {
                machine: crate::systemd_credentials::MachineCredentials::with_executable(temp.path(), &helper),
                directory: backend.0.directory.clone(), legacy_keyring: backend.0.legacy_keyring,
            }))
        };
        let backend = open();
        assert!(backend.bind(|| Ok(true)).unwrap());
        let wrapping = openless_core::credentials::SyncSecretAccount::new(format!("cloud-sync.e2ee.local.{}", "a".repeat(64))).unwrap();
        for account in ["provider", wrapping.as_str()] {
            backend.write("test", account, Some(&SecretValue::new("original-secret"))).unwrap();
        }
        drop(backend);
        let restarted = open();
        assert!(restarted.bind(|| Ok(false)).unwrap(), "Secret Service appeared; must not switch");
        for account in ["provider", wrapping.as_str()] {
            assert_eq!(restarted.read("test", account).unwrap().unwrap().expose_secret(), "original-secret");
        }
        let unavailable = SecretBackend(Arc::new(Backend {
            machine: crate::systemd_credentials::MachineCredentials::with_executable(temp.path(), Path::new("/nonexistent/systemd-creds")),
            directory: temp.path().to_owned(), legacy_keyring: false,
        }));
        for account in ["provider", wrapping.as_str()] {
            assert!(unavailable.read("test", account).is_err());
            assert!(unavailable.write("test", account, None).is_err());
            assert_eq!(restarted.read("test", account).unwrap().unwrap().expose_secret(), "original-secret");
        }
        // Local wrapping-key recovery still sees the original key after restart.
        restarted.write("test", "provider", None).unwrap();
        assert!(open().read("test", "provider").unwrap().is_none());
        assert!(open().read("test", wrapping.as_str()).unwrap().is_some());
        open().write("test", wrapping.as_str(), None).unwrap();
        assert!(open().read("test", wrapping.as_str()).unwrap().is_none());
        assert!(open().bind(|| Ok(false)).unwrap(), "deleting the last secret must retain identity");
    }
    #[test]
    fn legacy_store_identity_is_preserved_without_probing() {
        let temp = tempfile::tempdir().unwrap();
        std::fs::write(temp.path().join("credential-metadata.json"), "{}").unwrap();
        assert!(!SecretBackend::open(temp.path()).bind(|| panic!("legacy keyring must not switch")).unwrap());
        let e2ee = tempfile::tempdir().unwrap();
        std::fs::create_dir(e2ee.path().join("encrypted-sync-limited-v1")).unwrap();
        std::fs::write(e2ee.path().join("encrypted-sync-limited-v1/local.enc"), "ciphertext").unwrap();
        assert!(!SecretBackend::open(e2ee.path()).bind(|| panic!("legacy wrapping key must stay on Keyring")).unwrap());
        let machine = tempfile::tempdir().unwrap();
        std::fs::create_dir(machine.path().join("credentials.encrypted")).unwrap();
        std::fs::write(machine.path().join("credentials.encrypted/fixture"), "ciphertext").unwrap();
        assert!(SecretBackend::open(machine.path()).bind(|| panic!("legacy ciphertext must not switch")).unwrap());
    }
    #[test]
    fn independent_instances_publish_only_one_durable_backend_identity() {
        let temp = tempfile::tempdir().unwrap();
        let probes = Arc::new(std::sync::atomic::AtomicUsize::new(0));
        let start = Arc::new(std::sync::Barrier::new(2));
        let threads: Vec<_> = [true, false].into_iter().map(|choice| {
            let backend = SecretBackend::open(temp.path());
            let probes = probes.clone();
            let start = start.clone();
            std::thread::spawn(move || {
                start.wait();
                backend.bind(|| { probes.fetch_add(1, std::sync::atomic::Ordering::Relaxed); Ok(choice) }).unwrap()
            })
        }).collect();
        let results: Vec<_> = threads.into_iter().map(|thread| thread.join().unwrap()).collect();
        assert_eq!(results[0], results[1]);
        assert_eq!(probes.load(std::sync::atomic::Ordering::Relaxed), 1);
        assert_eq!(SecretBackend::open(temp.path()).bind(|| panic!("must not reselect")).unwrap(), results[0]);
    }
    #[test]
    fn selection_is_shared_and_pinned() {
        let temp = tempfile::tempdir().unwrap();
        let backend = SecretBackend::open(temp.path());
        assert!(!backend.bind(|| Ok(false)).unwrap());
        assert!(!backend.clone().bind(|| panic!("must stay bound")).unwrap());
        assert!(!SecretBackend::open(temp.path()).bind(|| Ok(true)).unwrap());
    }
}
