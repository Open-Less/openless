use std::{path::Path, sync::Arc};

use futures_util::future::BoxFuture;
use sha2::{Digest, Sha256};

use super::{
    document_error, local::LocalStorage, CoreSyncStore, DeviceExtensionKey,
    ProtectedExtensionStore, SyncResult,
};
use crate::local_documents::{
    CryptoJournalProtector, DocumentError, DocumentResult, JournalProtector, SecretJson,
    SourceDevice, SyncScope,
};

pub(crate) fn build_local_store(
    data_dir: &Path,
    repositories: crate::BackendRepositories,
    credentials: Arc<dyn crate::CredentialStore>,
    app_version: String,
    tasks: Arc<dyn crate::TaskSpawner>,
) -> SyncResult<Arc<CoreSyncStore>> {
    if data_dir.as_os_str().is_empty() {
        return Err(super::error("local_storage_unavailable"));
    }
    let root = data_dir.join("encrypted-sync");
    crate::fs_ops::create_dir_all(&root).map_err(|_| super::error("local_storage_unavailable"))?;
    let gate = super::gate::open_for_data_dir(data_dir).map_err(document_error)?;
    let id = match load_device_id(&root) {
        Ok(id) => id,
        Err(error) if is_identity_recovery_error(&error) => String::new(),
        Err(error) => return Err(error),
    };
    // These strings form authenticated data for the installed journal key.
    // They are never used for network access.
    let pending = gate.pending_restore_info().map_err(document_error)?;
    let desktop_journal = pending.is_some_and(|info| {
        info.scope.device_id == id && info.scope.service_origin != "https://local.openless.invalid"
    });
    let (protected_dir, namespace) = if desktop_journal
        || crate::fs_ops::exists(root.join("protected"))
            .map_err(|_| super::error("local_storage_unavailable"))?
    {
        ("protected", "https://apic.openless.top:9444")
    } else {
        (
            "local-migration-protected",
            "https://local.openless.invalid",
        )
    };
    let local = LocalStorage::new(
        root.join(protected_dir),
        namespace.to_owned(),
        id.clone(),
        credentials.clone(),
    );
    let device = SourceDevice {
        id,
        os: std::env::consts::OS.into(),
        arch: std::env::consts::ARCH.into(),
        app_version,
    };
    let store = CoreSyncStore::new(
        repositories,
        credentials,
        data_dir.into(),
        device,
        gate,
        Arc::new(local),
        tasks,
    )
    .map_err(document_error)?;
    Ok(Arc::new(store))
}

fn is_identity_recovery_error(error: &crate::BackendError) -> bool {
    error.message == "recovery_required"
        || error
            .details
            .as_ref()
            .and_then(|v| v.get("reason"))
            .and_then(|v| v.as_str())
            == Some("recovery_required")
}

fn map_local_storage_error(error: &crate::BackendError, default: DocumentError) -> DocumentError {
    match error
        .details
        .as_ref()
        .and_then(|v| v.get("reason"))
        .and_then(|v| v.as_str())
        .unwrap_or(error.message.as_str())
    {
        "recovery_required" => DocumentError::RecoveryRequired,
        "secure_storage_denied" => DocumentError::Locked,
        _ => default,
    }
}

pub(crate) fn load_device_id(root: &Path) -> SyncResult<String> {
    let device_path = root.join("device-id");
    if crate::fs_ops::symlink_metadata(&device_path)
        .is_ok_and(|metadata| metadata.file_type().is_symlink())
    {
        log::error!(
            "[e2ee-adapter] device-id is a symlink path={}; recovery required",
            device_path.display()
        );
        return Err(super::error("recovery_required"));
    }
    let device_id = match crate::fs_ops::read_to_string(&device_path) {
        Ok(value) => value,
        Err(e) if e.kind() == std::io::ErrorKind::NotFound => {
            for entry in crate::fs_ops::read_dir(root).map_err(|error| {
                log::error!(
                    "[e2ee-adapter] read encrypted-sync root failed path={} err={error}",
                    root.display()
                );
                super::error("local_storage_unavailable")
            })? {
                let entry = entry.map_err(|error| {
                    log::error!(
                        "[e2ee-adapter] read encrypted-sync entry failed path={} err={error}",
                        root.display()
                    );
                    super::error("local_storage_unavailable")
                })?;
                let path = entry.path();
                let file_name = entry.file_name();
                let name = file_name.to_str();
                let owned = name.is_none_or(crate::local_store::gate::is_owned_sync_entry);
                if !owned || name == Some("quarantine") {
                    continue;
                }
                let metadata = crate::fs_ops::symlink_metadata(&path).map_err(|error| {
                    log::error!(
                        "[e2ee-adapter] inspect sync entry failed path={} err={error}",
                        path.display()
                    );
                    super::error("local_storage_unavailable")
                })?;
                let is_protected_file = name.is_none_or(|entry_name| {
                    entry_name.ends_with(".enc")
                        || (entry_name.starts_with("restore-") && entry_name.ends_with(".bin"))
                });
                let has_device_bound_state = if metadata.file_type().is_symlink() {
                    name.is_none_or(|entry_name| {
                        matches!(entry_name, "protected" | "local-migration-protected")
                            || is_protected_file
                    })
                } else if metadata.is_dir() {
                    crate::local_store::gate::contains_owned_sync_entry(&path).map_err(|error| {
                        log::error!(
                            "[e2ee-adapter] inspect protected dir failed path={} err={error}",
                            path.display()
                        );
                        super::error("local_storage_unavailable")
                    })?
                } else {
                    is_protected_file
                };
                if has_device_bound_state {
                    log::error!(
                        "[e2ee-adapter] device-id missing but ciphertext present under {}; recovery required",
                        path.display()
                    );
                    return Err(super::error("recovery_required"));
                }
            }
            let id = uuid::Uuid::new_v4().to_string();
            log::debug!("[e2ee-adapter] initializing device ID");
            if super::local::durable_create(&device_path, id.as_bytes()).map_err(|error| {
                log::error!(
                    "[e2ee-adapter] durable_create device-id failed path={} err={error:#}",
                    device_path.display()
                );
                error
            })? {
                id
            } else {
                crate::fs_ops::read_to_string(&device_path).map_err(|error| {
                    log::error!(
                        "[e2ee-adapter] reread raced device-id failed path={} err={error}",
                        device_path.display()
                    );
                    super::error("local_storage_unavailable")
                })?
            }
        }
        Err(error) => {
            log::error!(
                "[e2ee-adapter] read device-id failed path={} err={error}",
                device_path.display()
            );
            return Err(super::error("local_storage_unavailable"));
        }
    };
    crate::local_documents::uuid_v4(&device_id).map_err(|error| {
        log::error!(
            "[e2ee-adapter] device-id is not a UuidV4 path={} err={error}",
            device_path.display()
        );
        super::error("recovery_required")
    })?;
    Ok(device_id)
}

impl ProtectedExtensionStore for LocalStorage {
    fn bind_recovered_device(&self, id: &str) -> DocumentResult<()> {
        LocalStorage::bind_recovered_device(self, id).map_err(|_| DocumentError::RecoveryRequired)
    }

    fn read_scope(&self, scope: SyncScope) -> BoxFuture<'_, DocumentResult<Option<SecretJson>>> {
        Box::pin(async move {
            self.read(&scope_bucket(&scope)?, "extensions")
                .await
                .map_err(|err| map_local_storage_error(&err, DocumentError::JournalUnavailable))
        })
    }

    fn write_scope(
        &self,
        scope: SyncScope,
        value: SecretJson,
    ) -> BoxFuture<'_, DocumentResult<()>> {
        Box::pin(async move {
            self.write(&scope_bucket(&scope)?, "extensions", value)
                .await
                .map_err(|err| map_local_storage_error(&err, DocumentError::JournalUnavailable))
        })
    }

    fn read_device(
        &self,
        key: DeviceExtensionKey,
    ) -> BoxFuture<'_, DocumentResult<Option<SecretJson>>> {
        Box::pin(async move {
            if key == DeviceExtensionKey::UiPreferences {
                self.read_ui()
                    .await
                    .map(|value| value.map(|envelope| envelope.value))
                    .map_err(|err| map_local_storage_error(&err, DocumentError::JournalUnavailable))
            } else {
                self.read("device", key.storage_name())
                    .await
                    .map_err(|err| map_local_storage_error(&err, DocumentError::JournalUnavailable))
            }
        })
    }

    fn prepare_device_write(&self) -> BoxFuture<'_, DocumentResult<()>> {
        Box::pin(async move {
            self.key()
                .await
                .map(|_| ())
                .map_err(|err| map_local_storage_error(&err, DocumentError::Locked))
        })
    }

    fn write_device(
        &self,
        key: DeviceExtensionKey,
        value: SecretJson,
    ) -> BoxFuture<'_, DocumentResult<()>> {
        Box::pin(async move {
            if key == DeviceExtensionKey::UiPreferences {
                let envelope = super::local::UiEnvelope {
                    schema_version: 1,
                    revision: uuid::Uuid::new_v4().to_string(),
                    value,
                };
                self.write("device", key.storage_name(), envelope)
                    .await
                    .map_err(|err| map_local_storage_error(&err, DocumentError::JournalUnavailable))
            } else {
                self.write("device", key.storage_name(), value)
                    .await
                    .map_err(|err| map_local_storage_error(&err, DocumentError::JournalUnavailable))
            }
        })
    }

    fn read_ui_revision(&self) -> BoxFuture<'_, DocumentResult<Option<String>>> {
        Box::pin(async move {
            self.read_ui()
                .await
                .map(|value| value.map(|envelope| envelope.revision))
                .map_err(|err| map_local_storage_error(&err, DocumentError::JournalUnavailable))
        })
    }

    fn journal_protector(&self) -> BoxFuture<'_, DocumentResult<Arc<dyn JournalProtector>>> {
        Box::pin(async move {
            let key = self
                .key()
                .await
                .map_err(|err| map_local_storage_error(&err, DocumentError::Locked))?;
            Ok(Arc::new(CryptoJournalProtector::new(key)) as Arc<dyn JournalProtector>)
        })
    }
}

fn scope_bucket(scope: &SyncScope) -> DocumentResult<String> {
    let bytes = serde_json::to_vec(&[
        &scope.service_origin,
        &scope.owner_github_id,
        &scope.vault_id,
        &scope.device_id,
    ])
    .map_err(|_| DocumentError::InvalidDocument)?;
    Ok(format!("scope:{}", hex::encode(Sha256::digest(bytes))))
}

#[cfg(test)]
mod tests {
    use super::load_device_id;

    struct TempDir(std::path::PathBuf);
    impl TempDir {
        fn new() -> Self {
            let path = std::env::temp_dir().join(format!(
                "openless-e2ee-adapter-test-{}",
                uuid::Uuid::new_v4()
            ));
            crate::fs_ops::create_dir_all(&path).unwrap();
            Self(path)
        }
    }
    impl Drop for TempDir {
        fn drop(&mut self) {
            let _ = crate::fs_ops::remove_dir_all(&self.0);
        }
    }

    #[test]
    fn load_device_id_refuses_to_create_over_nested_ciphertext_or_orphan_journal() {
        // 1. Missing device-id with ONLY protected/nested/*.enc fails closed.
        let nested_root = TempDir::new();
        let nested_dir = nested_root.0.join("protected/nested");
        crate::fs_ops::create_dir_all(&nested_dir).unwrap();
        crate::fs_ops::write(nested_dir.join("local.enc"), b"protected-ciphertext").unwrap();
        assert_eq!(
            load_device_id(&nested_root.0).unwrap_err().message,
            "recovery_required"
        );
        assert!(!nested_root.0.join("device-id").exists());

        // 2. Missing device-id with ONLY local-migration-protected/nested/*.enc fails closed.
        let local_root = TempDir::new();
        let local_nested = local_root.0.join("local-migration-protected/nested");
        crate::fs_ops::create_dir_all(&local_nested).unwrap();
        crate::fs_ops::write(
            local_nested.join("state.enc"),
            b"local-protected-ciphertext",
        )
        .unwrap();
        assert_eq!(
            load_device_id(&local_root.0).unwrap_err().message,
            "recovery_required"
        );
        assert!(!local_root.0.join("device-id").exists());

        // 3. Missing device-id with an orphaned restore-*.bin journal fails closed.
        let journal_root = TempDir::new();
        crate::fs_ops::write(journal_root.0.join("restore-scope1.bin"), b"sealed-journal").unwrap();
        assert_eq!(
            load_device_id(&journal_root.0).unwrap_err().message,
            "recovery_required"
        );
        assert!(!journal_root.0.join("device-id").exists());

        // 4. Empty protected/nested/ or foreign decoys do not block first-time creation.
        let clean_root = TempDir::new();
        let clean_nested = clean_root.0.join("protected/nested");
        crate::fs_ops::create_dir_all(&clean_nested).unwrap();
        crate::fs_ops::write(clean_nested.join("desktop.ini"), b"decoy").unwrap();
        crate::fs_ops::write(clean_root.0.join("generation.json"), b"{}").unwrap();
        let created = load_device_id(&clean_root.0).unwrap();
        assert!(crate::local_documents::uuid_v4(&created).is_ok());
        assert_eq!(load_device_id(&clean_root.0).unwrap(), created);
    }
}
