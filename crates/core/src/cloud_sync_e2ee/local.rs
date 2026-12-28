//! Encrypted local baselines and unresolved operations. The wrapping key lives
//! only in the host's system vault, never beside these files.

use crate::fs_ops as fs;
use std::{
    io::Write,
    path::{Path, PathBuf},
    sync::Arc,
};

use base64::{engine::general_purpose::URL_SAFE_NO_PAD, Engine};
use serde::{de::DeserializeOwned, Deserialize, Serialize};
use sha2::{Digest, Sha256};
use tokio::sync::OnceCell;
use zeroize::Zeroizing;

use crate::credentials::SyncSecretAccount;
use crate::{CredentialStore, SecretValue};
use openless_sync_client::crypto::{open_local, seal_local, DerivedKey};
use openless_sync_client::types::{AuthMode, PROTOCOL_VERSION};

use super::{error, SyncResult};

#[derive(Clone)]
pub(crate) struct LocalStorage {
    root: PathBuf,
    origin: String,
    device_id: Arc<std::sync::OnceLock<String>>,
    credentials: Arc<dyn CredentialStore>,
    cipher: Arc<OnceCell<Arc<DerivedKey>>>,
    remote_cipher: Arc<tokio::sync::Mutex<Option<Arc<DerivedKey>>>>,
    io: Arc<tokio::sync::Mutex<()>>,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
pub(crate) struct ClientSettings {
    pub version: u32,
    pub enabled: bool,
    pub consent_version: Option<String>,
    pub owner_id: Option<String>,
    pub auth_mode: Option<AuthMode>,
    #[serde(default)]
    pub service_origin: Option<String>,
    pub remember_key: bool,
    #[serde(default)]
    pub key_preference_epoch: u64,
    /// Changes only on explicit offline repair. Legacy baselines use epoch zero.
    #[serde(default)]
    pub local_image_epoch: u64,
    pub last_success: Option<String>,
    pub last_generation: Option<String>,
    pub vault_id: Option<String>,
    pub key_id: Option<String>,
    pub prompted: bool,
}

#[derive(Serialize, Deserialize)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
pub(crate) struct UiEnvelope {
    pub schema_version: u32,
    pub revision: String,
    pub value: crate::cloud_sync_e2ee_documents::SecretJson,
}

impl Default for ClientSettings {
    fn default() -> Self {
        Self {
            version: PROTOCOL_VERSION,
            enabled: false,
            consent_version: None,
            owner_id: None,
            auth_mode: None,
            service_origin: None,
            remember_key: false,
            key_preference_epoch: 0,
            local_image_epoch: 0,
            last_success: None,
            last_generation: None,
            vault_id: None,
            key_id: None,
            prompted: false,
        }
    }
}

impl LocalStorage {
    pub(crate) fn new(
        root: PathBuf,
        origin: String,
        device_id: String,
        credentials: Arc<dyn CredentialStore>,
    ) -> Self {
        Self {
            root,
            origin,
            device_id: Arc::new(if device_id.is_empty() {
                std::sync::OnceLock::new()
            } else {
                std::sync::OnceLock::from(device_id)
            }),
            credentials,
            cipher: Arc::new(OnceCell::new()),
            remote_cipher: Arc::default(),
            io: Arc::new(tokio::sync::Mutex::new(())),
        }
    }

    pub(super) fn bind_recovered_device(&self, id: &str) -> SyncResult<()> {
        let bound = self.device_id.get_or_init(|| id.to_owned());
        if bound != id {
            return Err(error("recovery_required"));
        }
        Ok(())
    }

    fn device_id(&self) -> SyncResult<&str> {
        self.device_id.get().map(String::as_str).ok_or_else(|| error("recovery_required"))
    }

    pub(crate) fn account_namespace(
        origin: &str,
        mode: AuthMode,
        owner: &str,
    ) -> SyncResult<String> {
        let binding = serde_json::to_vec(&(origin, mode, owner))
            .map_err(|_| error("local_storage_unavailable"))?;
        Ok(format!(
            "account-v2:{}",
            hex::encode(Sha256::digest(binding))
        ))
    }

    fn remote_cache(&self) -> PathBuf {
        self.root.join("cloud-v2")
    }

    pub(crate) fn initialized(&self) -> SyncResult<bool> {
        self.device_id()?;
        fs::exists(self.path("device", "client"))
            .map_err(|_| error("local_storage_unavailable"))
    }

    pub(super) async fn read_client(&self) -> SyncResult<ClientSettings> {
        let settings = self
            .read::<ClientSettings>("device", "client")
            .await?
            .ok_or_else(|| error("recovery_required"))?;
        // Account records are addressed by all three fields. A partial
        // binding cannot be used to locate or discard a previous account.
        let complete = match (
            settings.owner_id.as_deref(),
            settings.auth_mode,
            settings.service_origin.as_deref(),
        ) {
            (None, None, None) => true,
            (Some(owner), Some(_), Some(origin)) => !owner.is_empty() && !origin.is_empty(),
            _ => false,
        };
        if settings.version != PROTOCOL_VERSION || !complete {
            return Err(error("recovery_required"));
        }
        Ok(settings)
    }

    pub(crate) async fn read_ui(&self) -> SyncResult<Option<UiEnvelope>> {
        let value: Option<UiEnvelope> = self
            .read("device", "sync-ui-preferences")
            .await
            .inspect_err(|error| {
                log_local_failure("ui_mirror_read", error);
            })?;
        if let Some(value) = &value {
            if value.schema_version != 1
                || openless_sync_client::types::UuidV4::parse(&value.revision).is_err()
            {
                return Err(error("recovery_required"));
            }
        }
        Ok(value)
    }

    pub(crate) fn binding(
        &self,
        owner: &str,
        vault: &str,
        key: &str,
    ) -> SyncResult<SyncSecretAccount> {
        let binding = serde_json::to_vec(&[&self.origin, owner, vault, key, self.device_id()?])
            .map_err(|_| error("local_storage_unavailable"))?;
        SyncSecretAccount::new(format!(
            "cloud-sync.e2ee.key.{}",
            hex::encode(Sha256::digest(binding))
        ))
        .map_err(|_| error("local_storage_unavailable"))
    }

    pub(crate) async fn reset(&self, damaged: bool) -> SyncResult<()> {
        self.device_id()?;
        let io = self.io.clone().lock_owned().await;
        // Old cloud caches, device UI preferences, and recovery journals are not
        // part of the current protocol's resettable remote state.
        let root = self.remote_cache();
        self.remote_cipher.lock().await.take();
        tokio::task::spawn_blocking(move || {
            let _io = io;
            // Preserve unverified replay records for recovery. Only the caller's
            // explicit reset can move a damaged V2 cache out of the active slot.
            let result = if damaged {
                let isolated =
                    root.with_file_name(format!("isolated-cloud-{}", uuid::Uuid::new_v4()));
                fs::rename(&root, isolated)
            } else {
                fs::remove_dir_all(&root)
            };
            match result {
                Ok(()) => sync_directory(
                    root.parent()
                        .ok_or_else(|| error("local_storage_unavailable"))?,
                ),
                Err(e) if e.kind() == std::io::ErrorKind::NotFound => Ok(()),
                Err(_) => Err(error("local_storage_unavailable")),
            }
        })
        .await
        .map_err(|_| error("local_storage_unavailable"))?
    }

    pub(crate) async fn key(&self) -> SyncResult<Arc<DerivedKey>> {
        self.cipher
            .get_or_try_init(|| self.load_key("storage-key", self.root.clone()))
            .await
            .cloned()
    }

    async fn document_key(&self, owner: &str, name: &str) -> SyncResult<Arc<DerivedKey>> {
        if !Self::is_remote_cache(owner, name) {
            return self.key().await;
        }
        // Never use an older device journal or inactive cloud cache as evidence
        // for the existence of a V2 key. Each key owns exactly one directory.
        let mut slot = self.remote_cipher.lock().await;
        if let Some(key) = slot.as_ref() {
            return Ok(key.clone());
        }
        let key = self
            .load_key("cloud-v2-wrapping-key", self.remote_cache())
            .await?;
        *slot = Some(key.clone());
        Ok(key)
    }

    async fn load_key(&self, purpose: &str, root: PathBuf) -> SyncResult<Arc<DerivedKey>> {
        let aad = self.aad("device", purpose)?;
        let account = SyncSecretAccount::new(format!(
            "cloud-sync.e2ee.local.{}",
            hex::encode(Sha256::digest(aad))
        ))
        .map_err(|_| error("local_storage_unavailable"))?;
        let value = self
            .credentials
            .read_sync_secret(account.clone())
            .await
            .map_err(|_| {
                log::warn!("[e2ee-local] stage=wrapping_key_read code=secure_storage_denied");
                error("secure_storage_denied")
            })?;
        let bytes = match value {
            Some(value) => decode_key(value.expose_secret())?,
            None => {
                let has_state = tokio::task::spawn_blocking(move || {
                    let files = match fs::read_dir(root) {
                        Ok(files) => files,
                        Err(e) if e.kind() == std::io::ErrorKind::NotFound => return Ok(false),
                        Err(_) => return Err(error("local_storage_unavailable")),
                    };
                    for file in files {
                        let entry = file.map_err(|_| error("local_storage_unavailable"))?;
                        if entry.path().extension().is_some_and(|ext| ext == "enc") {
                            return Ok(true);
                        }
                    }
                    Ok(false)
                })
                .await
                .map_err(|_| error("local_storage_unavailable"))??;
                if has_state {
                    return Err(error("recovery_required"));
                }
                let mut bytes = Zeroizing::new([0_u8; 32]);
                getrandom::fill(&mut *bytes).map_err(|_| error("secure_random_unavailable"))?;
                self.credentials
                    .write_sync_secret(
                        account.clone(),
                        SecretValue::new(URL_SAFE_NO_PAD.encode(&bytes[..])),
                    )
                    .await
                    .map_err(|_| {
                        log::warn!("[e2ee-local] stage=wrapping_key_read code=secure_storage_denied");
                        error("secure_storage_denied")
                    })?;
                let verified = self
                    .credentials
                    .read_sync_secret(account)
                    .await
                    .map_err(|_| error("secure_storage_denied"))?
                    .ok_or_else(|| error("secure_storage_denied"))?;
                if decode_key(verified.expose_secret())?.as_ref() != bytes.as_ref() {
                    return Err(error("secure_storage_denied"));
                }
                bytes
            }
        };
        Ok(Arc::new(DerivedKey::from_secret_bytes(bytes)))
    }

    fn aad(&self, owner: &str, name: &str) -> SyncResult<Vec<u8>> {
        serde_json::to_vec(&[
            if Self::is_remote_cache(owner, name) {
                "openless.remote-cache.v2"
            } else {
                "openless.local-sync.v1"
            },
            &self.origin,
            self.device_id()?,
            owner,
            name,
        ])
        .map_err(|_| error("local_storage_unavailable"))
    }

    fn is_remote_cache(owner: &str, name: &str) -> bool {
        (owner == "device" && name == "client") || owner.starts_with("account-v2:")
    }

    fn path(&self, owner: &str, name: &str) -> PathBuf {
        let id = format!("{owner}\0{name}");
        let root = if Self::is_remote_cache(owner, name) {
            self.remote_cache()
        } else {
            self.root.clone()
        };
        root.join(format!(
            "{}.enc",
            hex::encode(Sha256::digest(id.as_bytes()))
        ))
    }

    pub(crate) async fn read<T: DeserializeOwned + Send + 'static>(
        &self,
        owner: &str,
        name: &str,
    ) -> SyncResult<Option<T>> {
        let io = self.io.clone().lock_owned().await;
        self.device_id()?;
        let path = self.path(owner, name);
        if !fs::exists(&path)
            .map_err(|_| error("local_storage_unavailable"))?
        {
            return Ok(None);
        }
        let key = self.document_key(owner, name).await?;
        let aad = self.aad(owner, name)?;
        tokio::task::spawn_blocking(move || {
            let _io = io;
            let file = fs::open_file(path).map_err(|_| error("local_storage_unavailable"))?;
            if file
                .metadata()
                .map_err(|_| error("local_storage_unavailable"))?
                .len()
                > 41 * 1024 * 1024
            {
                return Err(error("recovery_required"));
            }
            use std::io::Read;
            let mut bytes = Vec::new();
            file.take(41 * 1024 * 1024 + 1)
                .read_to_end(&mut bytes)
                .map_err(|_| error("local_storage_unavailable"))?;
            let plain = open_local(&key, &aad, &bytes).map_err(|_| error("recovery_required"))?;
            serde_json::from_slice(&plain)
                .map(Some)
                .map_err(|_| error("recovery_required"))
        })
        .await
        .map_err(|_| error("local_storage_unavailable"))?
    }

    pub(crate) async fn write<T: Serialize + Send + 'static>(
        &self,
        owner: &str,
        name: &str,
        value: T,
    ) -> SyncResult<()> {
        let io = self.io.clone().lock_owned().await;
        let key = self.document_key(owner, name).await?;
        let aad = self.aad(owner, name)?;
        let path = self.path(owner, name);
        tokio::task::spawn_blocking(move || {
            let _io = io;
            let plain = Zeroizing::new(
                serde_json::to_vec(&value).map_err(|_| error("local_storage_unavailable"))?,
            );
            let sealed =
                seal_local(&key, &aad, &plain).map_err(|_| error("local_storage_unavailable"))?;
            durable_replace(&path, &sealed)
        })
        .await
        .map_err(|_| error("local_storage_unavailable"))?
    }

    /// Keep the original ciphertext and filename together for offline recovery.
    /// Callers retire the binding last, so a crash can resume the move.
    pub(super) async fn isolate_external(
        &self,
        owner: &str,
        epoch: u64,
        binding: &str,
    ) -> SyncResult<()> {
        let io = self.io.clone().lock_owned().await;
        let root = self.root.clone();
        let isolated = root.join(format!("isolated-external-{epoch}"));
        let records =
            ["pending", "baseline-a", "baseline-b", "observed"].map(|name| self.path(owner, name));
        let binding = self.path("device", binding);
        tokio::task::spawn_blocking(move || {
            let _io = io;
            let unavailable = || error("local_storage_unavailable");
            fs::create_dir_all(&isolated).map_err(|_| unavailable())?;
            if !fs::symlink_metadata(&isolated)
                .map_err(|_| unavailable())?
                .is_dir()
            {
                return Err(unavailable());
            }
            let retire = |path: &std::path::Path| {
                let destination = isolated.join(path.file_name().ok_or_else(unavailable)?);
                if !fs::exists(path).map_err(|_| unavailable())? {
                    return Ok(());
                }
                if fs::exists(&destination).map_err(|_| unavailable())? {
                    // An explicit cache reset may have reused an epoch.
                    let archive =
                        destination.with_extension(format!("{}.enc", uuid::Uuid::new_v4()));
                    fs::rename(&destination, archive).map_err(|_| unavailable())?;
                }
                fs::rename(path, destination).map_err(|_| unavailable())
            };
            for record in records {
                retire(&record)?;
            }
            sync_directory(&isolated)?;
            sync_directory(&root)?;
            retire(&binding)?;
            sync_directory(&isolated)?;
            sync_directory(&root)
        })
        .await
        .map_err(|_| error("local_storage_unavailable"))?
    }

    pub(crate) async fn remove(&self, owner: &str, name: &str) -> SyncResult<()> {
        let io = self.io.clone().lock_owned().await;
        let path = self.path(owner, name);
        tokio::task::spawn_blocking(move || {
            let _io = io;
            match fs::remove_file(&path) {
                Ok(()) => sync_directory(
                    path.parent()
                        .ok_or_else(|| error("local_storage_unavailable"))?,
                ),
                Err(e) if e.kind() == std::io::ErrorKind::NotFound => Ok(()),
                Err(_) => Err(error("local_storage_unavailable")),
            }
        })
        .await
        .map_err(|_| error("local_storage_unavailable"))?
    }

    pub(crate) async fn remember(
        &self,
        owner: &str,
        vault: &str,
        key_id: &str,
        key: &DerivedKey,
        remember: bool,
    ) -> SyncResult<()> {
        let account = self.binding(owner, vault, key_id)?;
        if remember {
            let bytes = key.copy_secret_bytes();
            self.credentials
                .write_sync_secret(
                    account,
                    SecretValue::new(URL_SAFE_NO_PAD.encode(&bytes[..])),
                )
                .await
                .map_err(|_| error("secure_storage_denied"))
        } else {
            self.credentials
                .remove_sync_secret(account)
                .await
                .map_err(|_| error("secure_storage_denied"))
        }
    }

    pub(crate) async fn remembered(
        &self,
        owner: &str,
        vault: &str,
        key_id: &str,
    ) -> SyncResult<Option<DerivedKey>> {
        self.credentials
            .read_sync_secret(self.binding(owner, vault, key_id)?)
            .await
            .map_err(|_| error("secure_storage_denied"))?
            .map(|value| decode_key(value.expose_secret()).map(DerivedKey::from_secret_bytes))
            .transpose()
    }

    pub(crate) async fn forget(&self, owner: &str, vault: &str, key_id: &str) -> SyncResult<()> {
        self.credentials
            .remove_sync_secret(self.binding(owner, vault, key_id)?)
            .await
            .map_err(|_| error("secure_storage_denied"))
    }

    /// Persist a durable refusal to auto-unlock across vault/metadata outages.
    pub(crate) async fn set_lockout(&self, locked: bool) -> SyncResult<()> {
        self.set_marker("unlock-disabled", locked).await
    }

    pub(crate) async fn set_sign_out_pending(&self, pending: bool) -> SyncResult<()> {
        self.set_marker("sign-out-pending", pending).await
    }

    async fn set_marker(&self, name: &str, present: bool) -> SyncResult<()> {
        let io = self.io.clone().lock_owned().await;
        let path = self.root.join(name);
        tokio::task::spawn_blocking(move || {
            let _io = io;
            if present {
                durable_replace(&path, b"locked-v1\n")
            } else {
                match fs::remove_file(&path) {
                    Ok(()) => sync_directory(
                        path.parent()
                            .ok_or_else(|| error("local_storage_unavailable"))?,
                    ),
                    Err(e) if e.kind() == std::io::ErrorKind::NotFound => Ok(()),
                    Err(_) => Err(error("local_storage_unavailable")),
                }
            }
        })
        .await
        .map_err(|_| error("local_storage_unavailable"))?
    }

    pub(crate) async fn locked_out(&self) -> SyncResult<bool> {
        self.has_marker("unlock-disabled").await
    }

    pub(crate) async fn sign_out_pending(&self) -> SyncResult<bool> {
        self.has_marker("sign-out-pending").await
    }

    async fn has_marker(&self, name: &str) -> SyncResult<bool> {
        let io = self.io.clone().lock_owned().await;
        let path = self.root.join(name);
        tokio::task::spawn_blocking(move || {
            let _io = io;
            fs::exists(&path)
                .map_err(|_| error("local_storage_unavailable"))
        })
        .await
        .map_err(|_| error("local_storage_unavailable"))?
    }
}

fn decode_key(value: &str) -> SyncResult<Zeroizing<[u8; 32]>> {
    let bytes = Zeroizing::new(
        URL_SAFE_NO_PAD
            .decode(value)
            .map_err(|_| error("secure_storage_denied"))?,
    );
    if URL_SAFE_NO_PAD.encode(&*bytes) != value {
        return Err(error("secure_storage_denied"));
    }
    let bytes =
        <[u8; 32]>::try_from(bytes.as_slice()).map_err(|_| error("secure_storage_denied"))?;
    Ok(Zeroizing::new(bytes))
}

pub(crate) fn durable_replace(path: &Path, bytes: &[u8]) -> SyncResult<()> {
    let parent = path.parent().ok_or_else(|| {
        log::error!(
            "[e2ee-local] durable_replace missing parent path={}",
            path.display()
        );
        error("local_storage_unavailable")
    })?;
    fs::create_dir_all(parent).map_err(|err| {
        log::error!(
            "[e2ee-local] durable_replace create_dir_all path={} err={err}",
            parent.display()
        );
        error("local_storage_unavailable")
    })?;
    let temporary = parent.join(format!(".{}.tmp", uuid::Uuid::new_v4()));
    let result = (|| {
        let mut file = crate::fs_ops::create_private_file(&temporary).map_err(|err| {
            log::error!(
                "[e2ee-local] durable_replace open tmp={} err={err}",
                temporary.display()
            );
            error("local_storage_unavailable")
        })?;
        file.write_all(bytes).map_err(|err| {
            log::error!(
                "[e2ee-local] durable_replace write tmp={} err={err}",
                temporary.display()
            );
            error("local_storage_unavailable")
        })?;
        file.sync_all().map_err(|err| {
            log::error!(
                "[e2ee-local] durable_replace sync tmp={} err={err}",
                temporary.display()
            );
            error("local_storage_unavailable")
        })?;
        fs::rename(&temporary, path).map_err(|err| {
            log::error!(
                "[e2ee-local] durable_replace rename tmp={} dest={} err={err}",
                temporary.display(),
                path.display()
            );
            error("local_storage_unavailable")
        })?;
        sync_directory(parent)
    })();
    if result.is_err() {
        let _ = fs::remove_file(&temporary);
    }
    result
}

fn sync_directory(path: &Path) -> SyncResult<()> {
    crate::fs_ops::sync_directory(path).map_err(|err| {
        log::error!(
            "[e2ee-local] sync_directory path={} err={err}",
            path.display()
        );
        error("local_storage_unavailable")
    })
}

/// Publish a fully written identity without replacing an existing install's ID.
pub(crate) fn durable_create(path: &Path, bytes: &[u8]) -> SyncResult<bool> {
    let parent = path.parent().ok_or_else(|| {
        log::error!(
            "[e2ee-local] durable_create missing parent path={}",
            path.display()
        );
        error("local_storage_unavailable")
    })?;
    fs::create_dir_all(parent).map_err(|err| {
        log::error!(
            "[e2ee-local] durable_create create_dir_all path={} err={err}",
            parent.display()
        );
        error("local_storage_unavailable")
    })?;
    let temporary = parent.join(format!(".identity-{}.tmp", uuid::Uuid::new_v4()));
    let result = (|| {
        let mut file = crate::fs_ops::create_private_file(&temporary).map_err(|err| {
            log::error!(
                "[e2ee-local] durable_create open tmp={} err={err}",
                temporary.display()
            );
            error("local_storage_unavailable")
        })?;
        file.write_all(bytes)
            .and_then(|()| file.sync_all())
            .map_err(|err| {
                log::error!(
                    "[e2ee-local] durable_create write/sync tmp={} err={err}",
                    temporary.display()
                );
                error("local_storage_unavailable")
            })?;
        match fs::hard_link(&temporary, path) {
            Ok(()) => {
                sync_directory(parent)?;
                Ok(true)
            }
            Err(e) if e.kind() == std::io::ErrorKind::AlreadyExists => Ok(false),
            Err(err) if hard_link_unsupported(&err) => {
                log::warn!(
                    "[e2ee-local] durable_create hard_link unsupported tmp={} dest={} kind={:?} err={err}; falling back to exclusive create",
                    temporary.display(),
                    path.display(),
                    err.kind()
                );
                if exclusive_create(path, bytes)? {
                    sync_directory(parent)?;
                    Ok(true)
                } else {
                    Ok(false)
                }
            }
            Err(err) => {
                log::error!(
                    "[e2ee-local] durable_create hard_link tmp={} dest={} kind={:?} err={err}",
                    temporary.display(),
                    path.display(),
                    err.kind()
                );
                Err(error("local_storage_unavailable"))
            }
        }
    })();
    let _ = fs::remove_file(&temporary);
    result
}

fn hard_link_unsupported(err: &std::io::Error) -> bool {
    fs::hard_link_unsupported(err)
}

fn exclusive_create(path: &Path, bytes: &[u8]) -> SyncResult<bool> {
    match crate::fs_ops::create_private_file(path) {
        Ok(mut file) => file
            .write_all(bytes)
            .and_then(|()| file.sync_all())
            .map_err(|err| {
                log::error!(
                    "[e2ee-local] exclusive_create write path={} err={err}",
                    path.display()
                );
                let _ = fs::remove_file(path);
                error("local_storage_unavailable")
            })
            .map(|()| true),
        Err(err) if err.kind() == std::io::ErrorKind::AlreadyExists => Ok(false),
        Err(err) => {
            log::error!(
                "[e2ee-local] exclusive_create open path={} err={err}",
                path.display()
            );
            Err(error("local_storage_unavailable"))
        }
    }
}

fn log_local_failure(stage: &'static str, failure: &crate::BackendError) {
    let code = match failure
        .details
        .as_ref()
        .and_then(|details| details.get("reason"))
        .and_then(serde_json::Value::as_str)
    {
        Some("secure_storage_denied") => "secure_storage_denied",
        Some("recovery_required") => "recovery_required",
        Some("secure_random_unavailable") => "secure_random_unavailable",
        _ => "local_storage_unavailable",
    };
    log::warn!("[e2ee-local] stage={stage} code={code}");
}
