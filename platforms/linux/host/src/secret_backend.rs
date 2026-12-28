use crate::credentials::KEYRING_SERVICE;
use openless_core::{credentials::SyncSecretAccount, BackendError, BackendErrorCode, SecretValue};
use std::{
    path::{Path, PathBuf},
    sync::Arc,
};

#[derive(Clone)]
pub(crate) struct SecretBackend(Arc<Backend>);
struct Backend {
    machine: crate::systemd_credentials::MachineCredentials,
    directory: PathBuf,
}

pub(crate) enum ProtectedAccount<'a> {
    Sync(&'a SyncSecretAccount),
    GithubToken(&'a str),
}

fn storage_denied(cause: BackendError) -> BackendError {
    // Preserve the transaction fence if the service disappeared after dispatch.
    if cause.code == BackendErrorCode::OutcomeUnknown {
        return cause;
    }
    let mut error = BackendError::new(BackendErrorCode::PermissionDenied, "secure_storage_denied");
    error.details = Some(serde_json::json!({"reason": "secure_storage_denied"}));
    error
}

impl SecretBackend {
    // The journal and GitHub login keep their installed wallet identities.
    // A new sync secret can never select a machine wallet as a fallback.
    fn protected_address<'a>(
        &self,
        account: ProtectedAccount<'a>,
    ) -> Result<(&'a str, bool), BackendError> {
        let name = match account {
            ProtectedAccount::GithubToken(name) => name,
            ProtectedAccount::Sync(account) => match account.as_str() {
                name @ ("sync.device_seed" | "sync.dav_password" | "sync.session_token") => {
                    return Ok((name, false))
                }
                // Core's SyncSecretAccount constructor validates the 64 lowercase hex digits.
                name if name.starts_with("cloud-sync.e2ee.local.") => name,
                _ => {
                    return Err(BackendError::new(
                        BackendErrorCode::InvalidArgument,
                        "Unknown sync account",
                    ))
                }
            },
        };
        let machine = self
            .bind_checked(
                || {
                    if !crate::sandbox_secret::sandboxed()
                        && crate::passive_secret::secret_service_absent()?
                    {
                        return Err(BackendError::new(
                            BackendErrorCode::Persistence,
                            "Keyring unavailable",
                        ));
                    }
                    Ok(false)
                },
                || self.0.machine.ensure_available(),
            )
            .map_err(storage_denied)?;
        Ok((name, machine))
    }

    pub(crate) fn read_protected(
        &self,
        account: ProtectedAccount<'_>,
    ) -> Result<Option<SecretValue>, BackendError> {
        let (name, machine) = self.protected_address(account)?;
        if machine {
            self.0.machine.read(KEYRING_SERVICE, name)
        } else {
            crate::credentials::read_account(KEYRING_SERVICE, name)
        }
        .map_err(storage_denied)
    }

    pub(crate) fn write_protected(
        &self,
        account: ProtectedAccount<'_>,
        value: Option<&SecretValue>,
    ) -> Result<(), BackendError> {
        let (name, machine) = self.protected_address(account)?;
        if machine {
            self.0.machine.write(KEYRING_SERVICE, name, value)
        } else {
            crate::credentials::write_account(KEYRING_SERVICE, name, value)
        }
        .map_err(storage_denied)
    }

    pub(crate) fn open(directory: &Path) -> Self {
        Self(Arc::new(Backend {
            machine: crate::systemd_credentials::MachineCredentials::new(directory),
            directory: directory.to_owned(),
        }))
    }
    #[cfg(test)]
    pub(crate) fn open_with_tool(directory: &Path, executable: &Path) -> Self {
        Self(Arc::new(Backend {
            machine: crate::systemd_credentials::MachineCredentials::with_executable(
                directory, executable,
            ),
            directory: directory.to_owned(),
        }))
    }
    fn machine(&self) -> Result<bool, BackendError> {
        self.bind_checked(
            || {
                if crate::sandbox_secret::sandboxed() {
                    return Ok(false);
                }
                if !crate::passive_secret::secret_service_absent()? {
                    return Ok(false);
                }
                self.0.machine.ensure_available()?;
                crate::passive_secret::secret_service_absent()
            },
            || self.0.machine.ensure_available(),
        )
    }
    #[cfg(test)]
    fn bind(
        &self,
        probe: impl FnOnce() -> Result<bool, BackendError>,
    ) -> Result<bool, BackendError> {
        self.bind_checked(probe, || Ok(()))
    }
    fn bind_checked(
        &self,
        probe: impl FnOnce() -> Result<bool, BackendError>,
        verify_machine: impl FnOnce() -> Result<(), BackendError>,
    ) -> Result<bool, BackendError> {
        use fs2::FileExt;
        use std::io::Write;
        let failed = || {
            BackendError::new(openless_core::BackendErrorCode::Persistence,
            "Credential backend binding unavailable; no backend was changed. Restore the bound backend or explicitly migrate credentials")
        };
        let path = self.0.directory.join("credential-backend");
        // Only initial selection needs an exclusive lock. Read the marker
        // every time so malformed or unreadable bindings still fail closed.
        let read_binding = || match std::fs::read(&path) {
            Ok(value) => match value.as_slice() {
                b"keyring\n" => Ok(Some(false)),
                b"systemd-creds\n" => Ok(Some(true)),
                _ => Err(failed()),
            },
            Err(error) if error.kind() == std::io::ErrorKind::NotFound => Ok(None),
            Err(_) => Err(failed()),
        };
        if let Some(existing) = read_binding()? {
            return Ok(existing);
        }
        std::fs::create_dir_all(&self.0.directory).map_err(|_| failed())?;
        let lock = std::fs::OpenOptions::new()
            .create(true)
            .truncate(false)
            .read(true)
            .write(true)
            .open(self.0.directory.join("credential-backend.lock"))
            .map_err(|_| failed())?;
        let deadline = std::time::Instant::now() + std::time::Duration::from_millis(500);
        loop {
            match FileExt::try_lock_exclusive(&lock) {
                Ok(()) => break,
                Err(error)
                    if matches!(
                        error.kind(),
                        std::io::ErrorKind::WouldBlock | std::io::ErrorKind::Interrupted
                    ) =>
                {
                    if std::time::Instant::now() >= deadline {
                        return Err(BackendError::new(
                            openless_core::BackendErrorCode::Busy,
                            "The credential backend is being selected.",
                        )
                        .retryable(true));
                    }
                    std::thread::sleep(std::time::Duration::from_millis(10));
                }
                Err(_) => return Err(failed()),
            }
        }
        // A competing process may have durably selected the backend.
        if let Some(existing) = read_binding()? {
            return Ok(existing);
        }
        let machine_exists = match std::fs::read_dir(self.0.directory.join("credentials.encrypted"))
        {
            Ok(mut entries) => entries.next().transpose().map_err(|_| failed())?.is_some(),
            Err(error) if error.kind() == std::io::ErrorKind::NotFound => false,
            Err(_) => return Err(failed()),
        };
        let mut legacy_keyring = crate::credentials::requires_existing_wallet(&self.0.directory)
            || self.0.directory.join("siwc-transaction.lock").exists();
        // Include installed journal directories even when their schema changes.
        for entry in std::fs::read_dir(&self.0.directory).map_err(|_| failed())? {
            let entry = entry.map_err(|_| failed())?;
            let name = entry.file_name();
            if name != "encrypted-sync"
                && !name
                    .to_string_lossy()
                    .starts_with("encrypted-sync-limited-")
            {
                continue;
            }
            match std::fs::read_dir(entry.path()) {
                Ok(entries) => {
                    for entry in entries {
                        if entry
                            .map_err(|_| failed())?
                            .path()
                            .extension()
                            .is_some_and(|ext| ext == "enc")
                        {
                            legacy_keyring = true;
                        }
                    }
                }
                Err(error) if error.kind() == std::io::ErrorKind::NotFound => (),
                Err(_) => return Err(failed()),
            }
        }
        let machine = if machine_exists {
            verify_machine()?;
            true
        } else if legacy_keyring {
            false
        } else {
            probe()?
        };
        let mut file = tempfile::NamedTempFile::new_in(&self.0.directory).map_err(|_| failed())?;
        file.write_all(if machine {
            b"systemd-creds\n"
        } else {
            b"keyring\n"
        })
        .map_err(|_| failed())?;
        file.as_file().sync_all().map_err(|_| failed())?;
        file.persist(&path).map_err(|_| failed())?;
        std::fs::File::open(&self.0.directory)
            .and_then(|dir| dir.sync_all())
            .map_err(|_| failed())?;
        Ok(machine)
    }
    pub(crate) fn read(
        &self,
        service: &str,
        account: &str,
    ) -> Result<Option<SecretValue>, BackendError> {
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
        if self.machine()? {
            self.0.machine.write(service, account, value)
        } else {
            crate::credentials::write_account(service, account, value)
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn sync_accounts_stay_separate_from_bound_journal_and_marketplace() {
        let directory = tempfile::tempdir().unwrap();
        let backend = SecretBackend::open(directory.path());
        assert!(backend.bind(|| Ok(true)).unwrap());
        for name in [
            "sync.device_seed",
            "sync.dav_password",
            "sync.session_token",
        ] {
            let account = SyncSecretAccount::new(name).unwrap();
            assert_eq!(account.as_str(), name);
            assert_eq!(
                backend
                    .protected_address(ProtectedAccount::Sync(&account))
                    .unwrap(),
                (name, false)
            );
        }
        let local =
            |digest: &str| SyncSecretAccount::new(format!("cloud-sync.e2ee.local.{digest}"));
        assert!(
            backend
                .protected_address(ProtectedAccount::Sync(&local(&"f".repeat(64)).unwrap()))
                .unwrap()
                .1
        );
        assert!(local(&"f".repeat(63)).is_err());
        assert!(local(&"A".repeat(64)).is_err());
        assert!(SyncSecretAccount::new(openless_core::MARKETPLACE_GITHUB_TOKEN_ACCOUNT).is_err());
        assert!(SyncSecretAccount::new("sync.session_token.backup").is_err());
        for code in [BackendErrorCode::VaultLocked, BackendErrorCode::Persistence] {
            let error = storage_denied(BackendError::new(code, "private details"));
            assert_eq!(error.code, BackendErrorCode::PermissionDenied);
            assert_eq!(error.message, "secure_storage_denied");
            assert_eq!(error.details.unwrap()["reason"], "secure_storage_denied");
        }
        assert!(!directory.path().join("credentials.encrypted").exists());
    }

    #[test]
    fn bus_failure_does_not_create_a_binding_and_corruption_fails_closed() {
        let temp = tempfile::tempdir().unwrap();
        let backend = SecretBackend::open(temp.path());
        assert!(backend
            .bind(|| Err(BackendError::new(
                openless_core::BackendErrorCode::Persistence,
                "bus down"
            )))
            .is_err());
        assert!(!temp.path().join("credential-backend").exists());
        std::fs::write(temp.path().join("credential-backend"), "unknown backend").unwrap();
        assert!(backend
            .bind(|| panic!("corrupt identity cannot reselect"))
            .is_err());
    }
    #[test]
    fn selected_backend_can_be_read_during_another_processes_lock() {
        let temp = tempfile::tempdir().unwrap();
        let backend = SecretBackend::open(temp.path());
        assert!(!backend.bind(|| Ok(false)).unwrap());
        let file = std::fs::File::open(temp.path().join("credential-backend.lock")).unwrap();
        fs2::FileExt::try_lock_exclusive(&file).unwrap();
        assert!(!backend.bind(|| panic!("already selected")).unwrap());
        std::fs::write(temp.path().join("credential-backend"), "broken").unwrap();
        assert!(backend.bind(|| panic!("corrupt identity")).is_err());
    }

    #[test]
    fn machine_credentials_and_wrapping_key_survive_service_appearance_and_delete() {
        use std::os::unix::fs::PermissionsExt;
        let temp = tempfile::tempdir().unwrap();
        let helper = temp.path().join("fixture");
        std::fs::write(&helper, "#!/bin/sh\ncase \"$1\" in\n--version) exit 0;;\nencrypt) printf '%s\\n' \"$5\"; base64;;\ndecrypt) read -r name; test \"$name\" = \"$5\" || exit 1; base64 -d;;\n*) exit 1;;\nesac\n").unwrap();
        std::fs::set_permissions(&helper, std::fs::Permissions::from_mode(0o700)).unwrap();
        let open = || {
            let backend = SecretBackend::open(temp.path());
            SecretBackend(Arc::new(Backend {
                machine: crate::systemd_credentials::MachineCredentials::with_executable(
                    temp.path(),
                    &helper,
                ),
                directory: backend.0.directory.clone(),
            }))
        };
        let backend = open();
        assert!(backend.bind(|| Ok(true)).unwrap());
        let wrapping = openless_core::credentials::SyncSecretAccount::new(format!(
            "cloud-sync.e2ee.local.{}",
            "a".repeat(64)
        ))
        .unwrap();
        for account in ["provider", wrapping.as_str()] {
            backend
                .write("test", account, Some(&SecretValue::new("original-secret")))
                .unwrap();
        }
        drop(backend);
        let restarted = open();
        assert!(
            restarted.bind(|| Ok(false)).unwrap(),
            "Secret Service appeared; must not switch"
        );
        for account in ["provider", wrapping.as_str()] {
            assert_eq!(
                restarted
                    .read("test", account)
                    .unwrap()
                    .unwrap()
                    .expose_secret(),
                "original-secret"
            );
        }
        let unavailable = SecretBackend(Arc::new(Backend {
            machine: crate::systemd_credentials::MachineCredentials::with_executable(
                temp.path(),
                Path::new("/nonexistent/systemd-creds"),
            ),
            directory: temp.path().to_owned(),
        }));
        for account in ["provider", wrapping.as_str()] {
            assert!(unavailable.read("test", account).is_err());
            assert!(unavailable.write("test", account, None).is_err());
            assert_eq!(
                restarted
                    .read("test", account)
                    .unwrap()
                    .unwrap()
                    .expose_secret(),
                "original-secret"
            );
        }
        restarted.write("test", "provider", None).unwrap();
        assert!(open().read("test", "provider").unwrap().is_none());
        assert!(open().read("test", wrapping.as_str()).unwrap().is_some());
        open().write("test", wrapping.as_str(), None).unwrap();
        assert!(open().read("test", wrapping.as_str()).unwrap().is_none());
        assert!(
            open().bind(|| Ok(false)).unwrap(),
            "deleting the last secret must retain identity"
        );
    }
    #[test]
    fn legacy_store_identity_is_preserved_without_probing() {
        let fresh = tempfile::tempdir().unwrap();
        std::fs::write(
            fresh.path().join("credential-metadata.json"),
            r#"{"version":2,"keys":[]}"#,
        )
        .unwrap();
        assert!(SecretBackend::open(fresh.path()).bind(|| Ok(true)).unwrap());
        let temp = tempfile::tempdir().unwrap();
        std::fs::write(temp.path().join("credential-metadata.json"), "{}").unwrap();
        assert!(!SecretBackend::open(temp.path())
            .bind(|| panic!("legacy keyring must not switch"))
            .unwrap());
        let e2ee = tempfile::tempdir().unwrap();
        std::fs::create_dir(e2ee.path().join("encrypted-sync")).unwrap();
        std::fs::write(e2ee.path().join("encrypted-sync/local.enc"), "ciphertext").unwrap();
        assert!(!SecretBackend::open(e2ee.path())
            .bind(|| panic!("legacy wrapping key must stay on Keyring"))
            .unwrap());
        let machine = tempfile::tempdir().unwrap();
        std::fs::create_dir(machine.path().join("credentials.encrypted")).unwrap();
        std::fs::write(
            machine.path().join("credentials.encrypted/fixture"),
            "ciphertext",
        )
        .unwrap();
        assert!(SecretBackend::open(machine.path())
            .bind(|| panic!("legacy ciphertext must not switch"))
            .unwrap());
    }
    #[test]
    fn independent_instances_publish_only_one_durable_backend_identity() {
        let temp = tempfile::tempdir().unwrap();
        let probes = Arc::new(std::sync::atomic::AtomicUsize::new(0));
        let start = Arc::new(std::sync::Barrier::new(2));
        let threads: Vec<_> = [true, false]
            .into_iter()
            .map(|choice| {
                let backend = SecretBackend::open(temp.path());
                let probes = probes.clone();
                let start = start.clone();
                std::thread::spawn(move || {
                    start.wait();
                    backend
                        .bind(|| {
                            probes.fetch_add(1, std::sync::atomic::Ordering::Relaxed);
                            Ok(choice)
                        })
                        .unwrap()
                })
            })
            .collect();
        let results: Vec<_> = threads
            .into_iter()
            .map(|thread| thread.join().unwrap())
            .collect();
        assert_eq!(results[0], results[1]);
        assert_eq!(probes.load(std::sync::atomic::Ordering::Relaxed), 1);
        assert_eq!(
            SecretBackend::open(temp.path())
                .bind(|| panic!("must not reselect"))
                .unwrap(),
            results[0]
        );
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
