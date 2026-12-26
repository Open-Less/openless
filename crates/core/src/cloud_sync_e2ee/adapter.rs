use std::{path::Path, sync::Arc};

use futures_util::future::BoxFuture;
use sha2::{Digest, Sha256};

use crate::cloud_sync_e2ee_documents::{
    CryptoJournalProtector, DocumentError, DocumentResult, ExportedDocuments, JournalProtector,
    RestoreContext, SecretJson, SyncScope, ValidatedSyncDocuments,
};
use openless_sync_client::types::{DocumentSet, Revision, SourceDevice};
use crate::cloud_sync_e2ee_store::{
    extensions::{DeviceExtensionKey, ProtectedExtensionStore},
    gate::SyncChange,
    CoreSyncStore,
};

use super::{document_error, local::LocalStorage, service::SyncServiceData, SyncResult};

#[allow(clippy::too_many_arguments)]
pub(crate) fn build(
    config: super::EncryptedSyncConfig,
    mobile_product_whitelist: bool,
    data_dir: &Path,
    repositories: crate::BackendRepositories,
    credentials: Arc<dyn crate::CredentialStore>,
    marketplace: Arc<crate::marketplace::MarketplaceService>,
    github_client_id: String,
    events: crate::events::BackendEventPublisher,
    tasks: Arc<dyn crate::TaskSpawner>,
) -> SyncResult<(super::EncryptedSyncService, Arc<CoreSyncStore>)> {
    let credential_store_for_service = credentials.clone();
    let (origin, local, store) = build_store(
        config,
        data_dir,
        repositories,
        credentials,
        tasks,
        "encrypted-sync",
    )?;
    let service = super::EncryptedSyncService::new(
        super::SyncServiceConfig {
            origin,
            github_client_id,
            mobile_product_whitelist,
        },
        crate::cloud_sync_e2ee::object_store::open_target,
        marketplace,
        local,
        store.clone(),
        credential_store_for_service,
        events,
    );
    Ok((service, store))
}

pub(super) fn build_store(
    config: super::EncryptedSyncConfig,
    data_dir: &Path,
    repositories: crate::BackendRepositories,
    credentials: Arc<dyn crate::CredentialStore>,
    tasks: Arc<dyn crate::TaskSpawner>,
    root_name: &str,
) -> SyncResult<(String, LocalStorage, Arc<CoreSyncStore>)> {
    let origin = url::Url::parse(&config.service_origin)
        .map_err(|_| super::error("unsupported_protocol"))?;
    if origin.scheme() != "https"
        || !origin.username().is_empty()
        || origin.password().is_some()
        || origin.path() != "/"
        || origin.query().is_some()
        || origin.fragment().is_some()
        || data_dir.as_os_str().is_empty()
    {
        return Err(super::error("unsupported_protocol"));
    }
    let origin = origin.origin().ascii_serialization();
    let root = data_dir.join(root_name);
    let (local, store) = open_store(
        data_dir,
        repositories,
        credentials,
        tasks,
        &root,
        "protected",
        &origin,
        SourceDevice {
            id: String::new(),
            os: std::env::consts::OS.into(),
            arch: std::env::consts::ARCH.into(),
            app_version: config.app_version,
        },
    )?;
    Ok((origin, local, store))
}

/// Build the native document store in an isolated namespace without a sync account.
#[allow(clippy::too_many_arguments)]
pub(crate) fn build_local_store(
    data_dir: &Path,
    repositories: crate::BackendRepositories,
    credentials: Arc<dyn crate::CredentialStore>,
    app_version: String,
    tasks: Arc<dyn crate::TaskSpawner>,
) -> SyncResult<Arc<CoreSyncStore>> {
    let root = data_dir.join("encrypted-sync");
    let (_, store) = open_store(
        data_dir,
        repositories,
        credentials,
        tasks,
        &root,
        "local-migration-protected",
        "https://local.openless.invalid",
        SourceDevice {
            id: String::new(),
            os: "android".into(),
            arch: "unknown".into(),
            app_version,
        },
    )?;
    Ok(store)
}

#[allow(clippy::too_many_arguments)]
fn open_store(
    data_dir: &Path,
    repositories: crate::BackendRepositories,
    credentials: Arc<dyn crate::CredentialStore>,
    tasks: Arc<dyn crate::TaskSpawner>,
    root: &Path,
    protected_dir: &str,
    origin: &str,
    mut device: SourceDevice,
) -> SyncResult<(LocalStorage, Arc<CoreSyncStore>)> {
    crate::fs_ops::create_dir_all(root).map_err(|_| super::error("local_storage_unavailable"))?;
    let gate = crate::cloud_sync_e2ee_store::gate::open_for_data_dir(data_dir)
        .map_err(document_error)?;
    device.id = match load_device_id(root) {
        Ok(id) => id,
        Err(error) if is_identity_recovery_error(&error) => {
            log::warn!("[e2ee-adapter] opening without a device identity until local recovery");
            String::new()
        }
        Err(error) => return Err(error),
    };
    // The service and the extension store share one write-once identity.
    // Neither can derive a key until the recovery transaction binds it.
    let local = LocalStorage::new(
        root.join(protected_dir), origin.to_owned(), device.id.clone(), credentials.clone(),
    );
    let store = CoreSyncStore::new(
        repositories, credentials, data_dir.into(), device, gate, Arc::new(local.clone()), tasks,
    ).map_err(document_error)?;
    Ok((local, Arc::new(store)))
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
                let owned = name.is_none_or(crate::cloud_sync_e2ee_store::gate::is_owned_sync_entry);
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
                        matches!(
                            entry_name,
                            "protected" | "local-migration-protected" | "cloud-v2"
                        ) || is_protected_file
                    })
                } else if metadata.is_dir() {
                    crate::cloud_sync_e2ee_store::gate::contains_owned_sync_entry(&path).map_err(
                        |error| {
                            log::error!(
                                "[e2ee-adapter] inspect protected dir failed path={} err={error}",
                                path.display()
                            );
                            super::error("local_storage_unavailable")
                        },
                    )?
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
    openless_sync_client::types::UuidV4::parse(&device_id).map_err(|error| {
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

impl SyncServiceData for CoreSyncStore {
    fn export(&self, scope: SyncScope) -> BoxFuture<'_, SyncResult<ExportedDocuments>> {
        Box::pin(async move { self.export_scope(scope).await.map_err(document_error) })
    }
    fn restore(
        &self,
        desired: ValidatedSyncDocuments,
        context: RestoreContext,
    ) -> BoxFuture<'_, SyncResult<ExportedDocuments>> {
        Box::pin(async move {
            self.restore_scope(desired, context)
                .await
                .map_err(document_error)
        })
    }
    fn recover(&self) -> BoxFuture<'_, SyncResult<()>> {
        Box::pin(async move { self.recover_registered().await.map_err(document_error) })
    }
    fn baseline(
        &self,
        scope: SyncScope,
        documents: DocumentSet,
        revision: Revision,
    ) -> BoxFuture<'_, SyncResult<()>> {
        Box::pin(async move {
            self.record_baseline(scope, documents, revision)
                .await
                .map_err(document_error)
        })
    }
    fn user_commit_ms(&self, generation: Revision) -> Option<i64> {
        CoreSyncStore::user_commit_ms(self, generation)
    }

    fn generation(&self) -> SyncResult<Revision> {
        CoreSyncStore::generation(self).map_err(document_error)
    }
    fn device(&self) -> SourceDevice {
        CoreSyncStore::device(self)
    }
    fn local_modified_at(&self) -> Option<String> {
        CoreSyncStore::local_modified_at(self)
    }
    fn custom_server_origin(&self) -> Option<String> {
        CoreSyncStore::custom_server_origin(self)
    }
    fn set_custom_server_origin(&self, origin: Option<String>) -> SyncResult<()> {
        CoreSyncStore::set_custom_server_origin(self, origin)
            .map_err(|_| super::error("local_storage_unavailable"))
    }
    fn changes(&self) -> tokio::sync::watch::Receiver<SyncChange> {
        CoreSyncStore::changes(self)
    }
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
    fn load_device_id_refuses_to_create_over_v2_cloud_cache_or_orphan_journal() {
        // 1. Missing device-id with ONLY protected/cloud-v2/*.enc fails closed.
        let v2_root = TempDir::new();
        let v2_dir = v2_root.0.join("protected/cloud-v2");
        crate::fs_ops::create_dir_all(&v2_dir).unwrap();
        crate::fs_ops::write(v2_dir.join("account-v2.enc"), b"v2-ciphertext").unwrap();
        assert_eq!(
            load_device_id(&v2_root.0).unwrap_err().message,
            "recovery_required"
        );
        assert!(!v2_root.0.join("device-id").exists());

        // 2. Missing device-id with ONLY local-migration-protected/cloud-v2/*.enc fails closed.
        let local_root = TempDir::new();
        let local_v2 = local_root.0.join("local-migration-protected/cloud-v2");
        crate::fs_ops::create_dir_all(&local_v2).unwrap();
        crate::fs_ops::write(local_v2.join("state.enc"), b"local-v2-ciphertext").unwrap();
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

        // 4. Empty protected/cloud-v2/ or foreign decoys do not block first-time creation.
        let clean_root = TempDir::new();
        let clean_v2 = clean_root.0.join("protected/cloud-v2");
        crate::fs_ops::create_dir_all(&clean_v2).unwrap();
        crate::fs_ops::write(clean_v2.join("desktop.ini"), b"decoy").unwrap();
        crate::fs_ops::write(clean_root.0.join("generation.json"), b"{}").unwrap();
        let created = load_device_id(&clean_root.0).unwrap();
        assert!(openless_sync_client::types::UuidV4::parse(&created).is_ok());
        assert_eq!(load_device_id(&clean_root.0).unwrap(), created);
    }
}
