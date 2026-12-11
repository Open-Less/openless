#[path = "setup_prompt.rs"]
mod setup_prompt;

use std::{
    collections::BTreeMap,
    sync::{
        atomic::{AtomicBool, AtomicU64, Ordering},
        Arc, Mutex,
    },
    time::{Duration, Instant},
};

use futures_util::future::BoxFuture;
use serde::{Deserialize, Serialize};

use crate::cloud_sync_e2ee_documents::{
    self as documents, ExportedDocuments, RestoreContext, SyncScope, ValidatedSyncDocuments,
};
use crate::cloud_sync_e2ee_protocol::{
    crypto::{self, DerivedKey, EncryptContext, NormalizedPassword},
    transport::{
        canonical_origin, Metadata, MetadataResult, OperationStatus, PreparedOperation,
        ProxyPolicy, SyncSession, Transport,
    },
    types::*,
};
use crate::credentials::{CredentialKey, CredentialNamespace, CLOUD_SYNC_CUSTOM_TOKEN_ACCOUNT};
use crate::events::{BackendEventKind, BackendEventPublisher};
use crate::marketplace::MarketplaceService;
use crate::{BackendError, CredentialStore, SecretValue};

use super::{
    document_error,
    dto::*,
    error,
    local::{ClientSettings, LocalStorage},
    protocol_error, SyncResult,
};

/// The repository adapter performs the protected, exclusive restore transaction
/// and verifies actual read-back before returning. It never runs UI callbacks.
pub(crate) trait SyncServiceData: Send + Sync {
    fn export(&self, scope: SyncScope) -> BoxFuture<'_, SyncResult<ExportedDocuments>>;
    fn restore(
        &self,
        desired: ValidatedSyncDocuments,
        context: RestoreContext,
    ) -> BoxFuture<'_, SyncResult<ExportedDocuments>>;
    fn recover(&self) -> BoxFuture<'_, SyncResult<()>>;
    fn baseline(
        &self,
        scope: SyncScope,
        documents: DocumentSet,
        revision: Revision,
    ) -> BoxFuture<'_, SyncResult<()>>;
    fn generation(&self) -> SyncResult<Revision>;
    fn device(&self) -> SourceDevice;
    fn local_modified_at(&self) -> Option<String> {
        None
    }
    /// Live read of the user's self-hosted server preference. A Settings-page
    /// save must take effect on the next connection attempt, never only after
    /// a full process restart — this is the one thing `SyncServiceConfig.origin`
    /// (a fixed snapshot from backend construction) cannot provide by itself.
    fn custom_server_origin(&self) -> Option<String>;
    fn set_custom_server_origin(&self, origin: Option<String>) -> SyncResult<()>;
    fn legacy_baseline_matches(
        &self,
        scope: SyncScope,
        documents: DocumentSet,
        revision: Revision,
    ) -> BoxFuture<'_, SyncResult<bool>>;
    fn changes(
        &self,
    ) -> tokio::sync::watch::Receiver<crate::cloud_sync_e2ee_store::gate::SyncChange>;
}

pub(crate) struct SyncServiceConfig {
    pub origin: String,
    pub github_client_id: String,
    pub mobile_product_whitelist: bool,
}

/// How the current `Connection` authenticated. Re-validated on every use so a
/// credential change (GitHub sign-out, or the custom token being edited) is
/// detected the same way `current_account` already detects a GitHub account
/// switch — never trust a cached `Connection` past a credential mismatch.
enum ConnectionCredential {
    Github(SecretValue),
    CustomToken(SecretValue),
}

struct Connection {
    transport: Transport,
    session: SyncSession,
    credential: ConnectionCredential,
    expires_at: Instant,
}

#[derive(Clone, Serialize, Deserialize)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
struct Baseline {
    revision: Revision,
    vault_id: UuidV4,
    documents: DocumentSet,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    mobile_whitelist_version: Option<u8>,
}

#[derive(Clone, Serialize, Deserialize)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
struct Pending {
    record: String,
    operation_id: String,
    vault_id: String,
    key_id: Option<String>,
    local_generation: Revision,
    deleted: bool,
    remember_key: bool,
    key_preference_epoch: u64,
    base_revision: Revision,
    old_key_id: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    mobile_whitelist_version: Option<u8>,
}

#[derive(Clone, Copy)]
enum ReconcilePolicy<'a> {
    Sync,
    ConfirmedDelete { vault: &'a UuidV4, base: Revision },
}

struct PreviewState {
    public: RestorePreview,
    remote: ValidatedSyncDocuments,
    remote_full: ValidatedSyncDocuments,
    local: ExportedDocuments,
    baseline: Option<ValidatedSyncDocuments>,
    vault_id: String,
    key_id: String,
}

#[derive(Serialize, Deserialize)]
struct ServerConfiguration {
    origin: Option<String>,
    token: Option<String>,
}

#[derive(Default)]
struct Runtime {
    initialized: bool,
    settings: ClientSettings,
    connection: Option<Connection>,
    metadata: Option<Metadata>,
    snapshot: Option<SnapshotUpload>,
    key: Option<Arc<DerivedKey>>,
    baseline: Option<Baseline>,
    preview: Option<PreviewState>,
    retry_at: Option<Instant>,
}

struct Shared {
    config: SyncServiceConfig,
    marketplace: Arc<MarketplaceService>,
    data: Arc<dyn SyncServiceData>,
    local: LocalStorage,
    credential_store: Arc<dyn CredentialStore>,
    events: BackendEventPublisher,
    runtime: tokio::sync::Mutex<Runtime>,
    status: Mutex<EncryptedSyncStatus>,
    cancelled: Arc<AtomicBool>,
    auto_started: AtomicBool,
    shutdown: AtomicBool,
    auto_suspended: AtomicBool,
    sequence: AtomicU64,
    wake: tokio::sync::Notify,
    #[cfg(test)]
    runtime_release_count: AtomicU64,
}

#[derive(Clone)]
pub(crate) struct EncryptedSyncService(Arc<Shared>);

impl EncryptedSyncService {
    pub(crate) fn new(
        config: SyncServiceConfig,
        marketplace: Arc<MarketplaceService>,
        local: LocalStorage,
        data: Arc<dyn SyncServiceData>,
        credential_store: Arc<dyn CredentialStore>,
        events: BackendEventPublisher,
    ) -> Self {
        let initial_origin = data
            .custom_server_origin()
            .filter(|origin| !origin.trim().is_empty())
            .unwrap_or_else(|| config.origin.clone());
        let status = EncryptedSyncStatus::initial(initial_origin);
        Self(Arc::new(Shared {
            config,
            marketplace,
            data,
            local,
            credential_store,
            events,
            runtime: tokio::sync::Mutex::default(),
            status: Mutex::new(status),
            cancelled: Arc::new(AtomicBool::new(false)),
            auto_started: AtomicBool::new(false),
            shutdown: AtomicBool::new(false),
            auto_suspended: AtomicBool::new(false),
            sequence: AtomicU64::new(0),
            wake: tokio::sync::Notify::new(),
            #[cfg(test)]
            runtime_release_count: AtomicU64::new(0),
        }))
    }

    /// Live remote origin for every connection attempt. The local encrypted
    /// store intentionally keeps the stable built-in origin as its AAD/key
    /// identity; remote collection buckets include this origin separately.
    fn remote_origin(&self) -> String {
        self.0
            .data
            .custom_server_origin()
            .filter(|origin| !origin.trim().is_empty())
            .unwrap_or_else(|| self.0.config.origin.clone())
    }

    #[cfg(test)]
    pub(crate) fn runtime_release_count_for_test(&self) -> u64 {
        self.0.runtime_release_count.load(Ordering::Acquire)
    }

    pub(crate) fn status(&self) -> EncryptedSyncStatus {
        let mut value = self
            .0
            .status
            .lock()
            .unwrap_or_else(|e| e.into_inner())
            .clone();
        value.sequence = self.0.sequence.load(Ordering::Acquire).to_string();
        value.service_origin = self.remote_origin();
        match self.0.data.generation() {
            Ok(generation) => value.local_generation = generation.as_str().into(),
            Err(_) => {
                value.recovery_required = true;
                value.sync_state = SyncState::RecoveryRequired;
            }
        }
        value
    }

    fn update(&self, update: impl FnOnce(&mut EncryptedSyncStatus)) {
        let service_origin = self.remote_origin();
        let status = {
            let mut status = self.0.status.lock().unwrap_or_else(|e| e.into_inner());
            update(&mut status);
            status.service_origin = service_origin;
            status.sequence = self
                .0
                .sequence
                .fetch_add(1, Ordering::AcqRel)
                .saturating_add(1)
                .to_string();
            status.clone()
        };
        self.0.events.publish(
            None,
            BackendEventKind::CloudSyncStateChanged(EncryptedSyncEvent {
                sequence: status.sequence.clone(),
                service_origin: status.service_origin.clone(),
                account_id: status.account.as_ref().map(|v| v.github_id.clone()),
                vault_id: status.vault_id.clone(),
                task_id: status.task_id.clone(),
                status,
            }),
        );
    }

    fn begin(&self) {
        self.update(|s| {
            self.0.cancelled.store(false, Ordering::Release);
            s.task_id = Some(uuid::Uuid::new_v4().to_string());
            s.sync_state = SyncState::Syncing;
            s.last_error = None;
        });
    }

    fn check_cancelled(&self) -> SyncResult<()> {
        if self.0.cancelled.load(Ordering::Acquire) || self.0.shutdown.load(Ordering::Acquire) {
            Err(error("cancelled"))
        } else {
            Ok(())
        }
    }

    fn custom_token_key() -> SyncResult<CredentialKey> {
        CredentialKey::new(
            CredentialNamespace::Application,
            None,
            CLOUD_SYNC_CUSTOM_TOKEN_ACCOUNT,
        )
        .map_err(|_| error("service_unavailable"))
    }

    async fn read_custom_token(&self) -> SyncResult<Option<SecretValue>> {
        self.0
            .credential_store
            .read(Self::custom_token_key()?)
            .await
            .map_err(|_| error("secure_storage_denied"))
    }

    async fn credential_is_current(&self, credential: &ConnectionCredential) -> SyncResult<bool> {
        let custom = self.read_custom_token().await?;
        Ok(match credential {
            ConnectionCredential::Github(token) => {
                custom.is_none()
                    && self.0.data.custom_server_origin().is_none()
                    && self
                        .0
                        .marketplace
                        .read_access_token()
                        .await
                        .map_err(|_| error("sign_in_required"))?
                        == *token
            }
            ConnectionCredential::CustomToken(token) => custom.as_ref() == Some(token),
        })
    }

    async fn current_account(&self, runtime: &Runtime) -> SyncResult<()> {
        self.check_cancelled()?;
        self.verify_account(runtime).await?;
        self.check_cancelled()
    }

    async fn verify_account(&self, runtime: &Runtime) -> SyncResult<()> {
        let connection = runtime
            .connection
            .as_ref()
            .ok_or_else(|| error("sign_in_required"))?;
        if canonical_origin(&self.remote_origin()).map_err(protocol_error)?
            != connection.transport.service_origin().trim_end_matches('/')
            || !self.credential_is_current(&connection.credential).await?
        {
            return Err(error("account_changed"));
        }
        Ok(())
    }

    fn finish<T>(&self, runtime: &mut Runtime, result: &SyncResult<T>) {
        let failure = result.as_ref().err().map(|e| {
            let code = e
                .details
                .as_ref()
                .and_then(|v| v.get("reason"))
                .and_then(|v| v.as_str())
                .unwrap_or("sync_failed")
                .to_owned();
            let retry_after_seconds = e
                .details
                .as_ref()
                .and_then(|v| v.get("retryAfterSeconds"))
                .and_then(|v| v.as_u64())
                .and_then(|v| u32::try_from(v).ok());
            SyncFailure {
                code,
                retry_after_seconds,
            }
        });
        if let Some(seconds) = failure.as_ref().and_then(|v| v.retry_after_seconds) {
            runtime.retry_at = Some(Instant::now() + Duration::from_secs(u64::from(seconds)));
        }
        self.update(|s| {
            if let Ok(generation) = self.0.data.generation() {
                s.local_generation = generation.as_str().into();
            }
            s.task_id = None;
            s.enabled = runtime.settings.enabled;
            s.key_state = if runtime.key.is_some() {
                KeyState::Unlocked
            } else {
                KeyState::Locked
            };
            s.consent_version = runtime.settings.consent_version.clone();
            s.key_remembered = runtime.settings.remember_key;
            s.last_successful_sync_at = runtime.settings.last_success.clone();
            s.last_synced_local_generation = runtime.settings.last_generation.clone();
            if let Some(failure) = failure {
                s.sync_state = match failure.code.as_str() {
                    "sign_in_required" | "account_changed" => {
                        s.auth_state = AuthState::Expired;
                        SyncState::SignInRequired
                    }
                    "unlock_required" | "invalid_password_or_ciphertext" => {
                        SyncState::UnlockRequired
                    }
                    "outcome_unknown" => SyncState::OutcomeUnknown,
                    "recovery_required" => {
                        s.recovery_required = true;
                        SyncState::RecoveryRequired
                    }
                    "conflict" | "restore_review_required" => SyncState::Conflict,
                    "cancelled" => {
                        if s.enabled {
                            SyncState::Pending
                        } else {
                            SyncState::Disabled
                        }
                    }
                    _ => SyncState::Failed,
                };
                s.last_error = Some(failure);
            } else {
                s.recovery_required = false;
                s.last_error = None;
                s.sync_state = if runtime.preview.is_some() {
                    SyncState::Conflict
                } else if !s.enabled {
                    SyncState::Disabled
                } else if s.auth_state != AuthState::SignedIn {
                    SyncState::SignInRequired
                } else if runtime.key.is_none() {
                    SyncState::UnlockRequired
                } else if s.pending_operation_id.is_some() {
                    SyncState::OutcomeUnknown
                } else if s.last_synced_local_generation.as_deref()
                    != Some(s.local_generation.as_str())
                {
                    SyncState::Pending
                } else {
                    SyncState::Ready
                };
            }
        });
    }

    async fn initialize(&self, runtime: &mut Runtime) -> SyncResult<()> {
        // Recovery precedes all ordinary mutations and backend-ready reporting.
        // It also handles a dropped IPC future without requiring a process restart.
        self.0.data.recover().await?;
        self.recover_configuration().await?;
        if runtime.initialized {
            return Ok(());
        }
        if self.0.local.initialized()? {
            runtime.settings = self
                .0
                .local
                .read("device", "client")
                .await?
                .ok_or_else(|| error("recovery_required"))?;
            match runtime.settings.version {
                1 => self.migrate_legacy(runtime).await?,
                2 => {}
                _ => return Err(error("recovery_required")),
            }
        }
        if self.0.local.locked_out().await? {
            runtime.settings.remember_key = false;
            runtime.key = None;
            runtime.preview = None;
        }
        runtime.initialized = true;
        Ok(())
    }

    async fn migrate_legacy(&self, runtime: &mut Runtime) -> SyncResult<()> {
        let old = runtime.settings.clone();
        if self
            .0
            .local
            .read::<ClientSettings>("device", "legacy-client-v1")
            .await?
            .is_none()
        {
            self.0
                .local
                .write("device", "legacy-client-v1", old.clone())
                .await?;
        }
        let mut trusted = None;
        if let Some(owner) = old.owner_id.as_deref() {
            let baseline: Option<Baseline> = self.0.local.read(owner, "baseline").await?;
            let pending: Option<Pending> = self.0.local.read(owner, "pending").await?;
            let pending_origin = pending
                .as_ref()
                .map(|pending| {
                    PreparedOperation::from_pending_record(pending.record.as_bytes())
                        .and_then(|operation| {
                            operation.migration_origin(
                                owner,
                                &pending.operation_id,
                                &pending.vault_id,
                            )
                        })
                        .map_err(|_| error("recovery_required"))
                })
                .transpose()?;
            if let (Some(origin), Some(pending)) = (pending_origin.as_ref(), pending.as_ref()) {
                let namespace = LocalStorage::account_namespace(origin, owner)?;
                self.0
                    .local
                    .write(&namespace, "pending", pending.clone())
                    .await?;
                if !pending.deleted {
                    let name = format!("proposal:{}", pending.operation_id);
                    let proposal: DocumentSet = self
                        .0
                        .local
                        .read(owner, &name)
                        .await?
                        .ok_or_else(|| error("recovery_required"))?;
                    self.0.local.write(&namespace, &name, proposal).await?;
                }
            }
            let seen: Option<Revision> = self.0.local.read(owner, "last-seen-revision").await?;
            if let Some(baseline) = baseline.as_ref() {
                if old.vault_id.as_deref() == Some(baseline.vault_id.as_str()) {
                    if let Some(key) = old.key_id.as_deref() {
                        let mut candidates =
                            vec![self.0.config.origin.clone(), self.remote_origin()];
                        candidates.extend(pending_origin.clone());
                        let mut candidates: Vec<_> = candidates
                            .iter()
                            .filter_map(|origin| canonical_origin(origin).ok())
                            .collect();
                        candidates.sort();
                        candidates.dedup();
                        let mut matches = Vec::new();
                        for origin in candidates {
                            if pending_origin
                                .as_ref()
                                .is_some_and(|pending| pending != &origin)
                            {
                                continue;
                            }
                            let scope = SyncScope {
                                service_origin: origin.clone(),
                                owner_github_id: owner.into(),
                                vault_id: baseline.vault_id.as_str().into(),
                                key_id: key.into(),
                                device_id: self.0.data.device().id.clone(),
                            };
                            if self
                                .0
                                .data
                                .legacy_baseline_matches(
                                    scope,
                                    baseline.documents.clone(),
                                    baseline.revision,
                                )
                                .await?
                            {
                                matches.push(origin);
                            }
                        }
                        // A higher unscoped observation could belong to another server.
                        if matches.len() == 1 && seen.is_none_or(|seen| seen <= baseline.revision) {
                            trusted = matches.pop();
                        }
                    }
                }
            }
            if let Some(origin) = trusted.as_ref() {
                let namespace = LocalStorage::account_namespace(origin, owner)?;
                for name in ["baseline", "last-seen-revision"] {
                    if let Some(value) = self.0.local.read::<serde_json::Value>(owner, name).await?
                    {
                        self.0.local.write(&namespace, name, value).await?;
                    }
                }
                let mut bindings = Vec::new();
                if let (Some(vault), Some(key)) = (old.vault_id.as_ref(), old.key_id.as_ref()) {
                    bindings.push((vault.clone(), key.clone()));
                }
                if let Some(pending) = pending.as_ref() {
                    for key in [pending.key_id.as_ref(), pending.old_key_id.as_ref()]
                        .into_iter()
                        .flatten()
                    {
                        bindings.push((pending.vault_id.clone(), key.clone()));
                    }
                }
                bindings.sort();
                bindings.dedup();
                let locked_out = self.0.local.locked_out().await?;
                for (vault, key_id) in bindings {
                    if !locked_out {
                        if let Some(key) = self.0.local.remembered(owner, &vault, &key_id).await? {
                            self.0
                                .local
                                .remember(&namespace, &vault, &key_id, &key, true)
                                .await?;
                        }
                    }
                    self.0.local.forget(owner, &vault, &key_id).await?;
                }
            }
        }
        if let Some(origin) = trusted {
            runtime.settings.service_origin = Some(origin);
            runtime.settings.version = 2;
        } else {
            // Preferences are not provenance: keep legacy evidence but require a reviewed unlock.
            runtime.settings = ClientSettings {
                prompted: old.prompted,
                key_preference_epoch: old
                    .key_preference_epoch
                    .checked_add(1)
                    .ok_or_else(|| error("recovery_required"))?,
                ..Default::default()
            };
        }
        self.save_settings(runtime).await
    }

    async fn write_custom_token(&self, token: Option<&str>) -> SyncResult<()> {
        let key = Self::custom_token_key()?;
        match token {
            Some(token) => {
                self.0
                    .credential_store
                    .write(key, SecretValue::new(token))
                    .await
            }
            None => self.0.credential_store.remove(key).await,
        }
        .map_err(|_| error("secure_storage_denied"))
    }

    async fn recover_configuration(&self) -> SyncResult<()> {
        let Some(before) = self
            .0
            .local
            .read::<ServerConfiguration>("device", "server-configuration-pending")
            .await?
        else {
            return Ok(());
        };
        // Attempt both restorations even when one store is temporarily unavailable.
        let token = self.write_custom_token(before.token.as_deref()).await;
        let origin = self.0.data.set_custom_server_origin(before.origin);
        token.and(origin)?;
        self.0
            .local
            .remove("device", "server-configuration-pending")
            .await
    }

    pub(crate) async fn configure_server(
        &self,
        origin: Option<String>,
        token: String,
    ) -> SyncResult<EncryptedSyncStatus> {
        let origin = origin
            .map(|origin| canonical_origin(&origin).map_err(protocol_error))
            .transpose()?;
        let token = token.trim();
        if origin.is_some() == token.is_empty() {
            return Err(error("unsupported_protocol"));
        }
        self.0.auto_suspended.store(true, Ordering::Release);
        self.0.cancelled.store(true, Ordering::Release);
        let mut runtime = self.0.runtime.lock().await;
        let result = async {
            self.initialize(&mut runtime).await?;
            runtime.connection = None;
            runtime.metadata = None;
            runtime.snapshot = None;
            runtime.baseline = None;
            runtime.retry_at = None;
            self.update(|status| {
                status.auth_state = AuthState::SignedOut;
                status.account = None;
                status.has_cloud_snapshot = None;
                status.remote_revision = None;
                status.vault_id = None;
                status.key_id = None;
                status.pending_operation_id = None;
            });
            runtime.settings.enabled = false;
            runtime.settings.remember_key = false;
            runtime.settings.key_preference_epoch = runtime
                .settings
                .key_preference_epoch
                .checked_add(1)
                .ok_or_else(|| error("recovery_required"))?;
            runtime.key = None;
            runtime.preview = None;
            self.0.local.set_lockout(true).await?;
            self.save_settings(&runtime).await?;
            self.forget_unlock_material(&runtime).await?;
            let before = ServerConfiguration {
                origin: self.0.data.custom_server_origin(),
                token: self
                    .read_custom_token()
                    .await?
                    .map(|token| token.expose_secret().to_owned()),
            };
            // This device-only encrypted journal recovers a dropped IPC future before reconnect.
            self.0
                .local
                .write("device", "server-configuration-pending", before)
                .await?;
            let saved = async {
                self.write_custom_token((!token.is_empty()).then_some(token))
                    .await?;
                self.0.data.set_custom_server_origin(origin)?;
                self.0
                    .local
                    .remove("device", "server-configuration-pending")
                    .await
            }
            .await;
            if let Err(failure) = saved {
                self.recover_configuration()
                    .await
                    .map_err(|_| error("recovery_required"))?;
                return Err(failure);
            }
            Ok(())
        }
        .await;
        self.finish(&mut runtime, &result);
        result.map(|()| self.status())
    }

    async fn save_settings(&self, runtime: &Runtime) -> SyncResult<()> {
        self.0
            .local
            .write("device", "client", runtime.settings.clone())
            .await
    }

    async fn connect(&self, runtime: &mut Runtime) -> SyncResult<()> {
        self.initialize(runtime).await?;
        self.connect_initialized(runtime, crate::net::use_system_proxy(), false)
            .await
    }

    async fn connect_initialized(
        &self,
        runtime: &mut Runtime,
        use_system_proxy: bool,
        require_custom: bool,
    ) -> SyncResult<()> {
        self.check_cancelled()?;
        if runtime.retry_at.is_some_and(|at| at > Instant::now()) {
            return Err(error("rate_limited"));
        }
        let origin = canonical_origin(&self.remote_origin()).map_err(protocol_error)?;
        let custom_token = self.read_custom_token().await?;
        if custom_token.is_none()
            && (require_custom || self.0.data.custom_server_origin().is_some())
        {
            return Err(error("sign_in_required"));
        }
        let policy = ProxyPolicy::for_origin(&origin, use_system_proxy);
        self.connect_with_proxy_policy(runtime, policy, origin, custom_token, None)
            .await
    }

    async fn connect_with_proxy_policy(
        &self,
        runtime: &mut Runtime,
        proxy_policy: ProxyPolicy,
        origin: String,
        custom_token: Option<SecretValue>,
        expected_owner: Option<&str>,
    ) -> SyncResult<()> {
        let valid = if let Some(connection) = &runtime.connection {
            let credential_unchanged = match (&connection.credential, &custom_token) {
                (ConnectionCredential::CustomToken(existing), Some(current)) => existing == current,
                (ConnectionCredential::Github(existing), None) => {
                    self.0.marketplace.read_access_token().await.ok().as_ref() == Some(existing)
                }
                // Switching between GitHub and custom-token mode (token just
                // added, or just cleared) always forces a fresh connect.
                _ => false,
            };
            let expires = connection.expires_at > Instant::now() + Duration::from_secs(30);
            let origin_matches = connection.transport.service_origin().trim_end_matches('/')
                == origin.trim_end_matches('/');
            let proxy_matches = connection.transport.proxy_policy() == proxy_policy;
            expires && origin_matches && proxy_matches && credential_unchanged
        } else {
            false
        };
        if valid {
            if expected_owner.is_some_and(|owner| {
                runtime.settings.owner_id.as_deref() != Some(owner)
                    || self.status().account.as_ref().map(|a| a.github_id.as_str()) != Some(owner)
            }) {
                return Err(error("account_changed"));
            }
            return Ok(());
        }
        #[cfg(not(test))]
        let transport =
            match Transport::new(&origin, &self.0.config.github_client_id, proxy_policy).await {
                Ok(transport) => transport,
                Err(e) => {
                    log::warn!("[e2ee-token] Transport::new failed: {e:?}");
                    return Err(protocol_error(e));
                }
            };
        #[cfg(test)]
        let transport = if origin.starts_with("http://127.0.0.1:") {
            Transport::for_test_with_proxy_policy(
                &origin,
                &self.0.config.github_client_id,
                proxy_policy,
            )
            .await
            .map_err(protocol_error)?
        } else {
            Transport::new(&origin, &self.0.config.github_client_id, proxy_policy)
                .await
                .map_err(protocol_error)?
        };
        let (session, credential, account) = if let Some(token) = custom_token {
            self.check_cancelled()?;
            log::warn!(
                "[e2ee-token] calling exchange_with_token against {}",
                origin
            );
            let session = match transport.exchange_with_token(token.expose_secret()).await {
                Ok(session) => {
                    log::warn!("[e2ee-token] exchange_with_token succeeded");
                    session
                }
                Err(e) => {
                    log::warn!("[e2ee-token] exchange_with_token failed: {e:?}");
                    return Err(protocol_error(e));
                }
            };
            if transport.service_origin().trim_end_matches('/') != origin.trim_end_matches('/') {
                return Err(error("account_changed"));
            }
            let account = session.account().clone();
            (session, ConnectionCredential::CustomToken(token), account)
        } else {
            let (token, account) = self
                .0
                .marketplace
                .sync_identity()
                .await
                .map_err(|_| error("sign_in_required"))?;
            self.check_cancelled()?;
            let session = transport
                .exchange(token.expose_secret(), &account.github_id)
                .await
                .map_err(protocol_error)?;
            if session.account().github_id != account.github_id
                || transport.service_origin().trim_end_matches('/') != origin.trim_end_matches('/')
            {
                return Err(error("account_changed"));
            }
            if self
                .0
                .marketplace
                .read_access_token()
                .await
                .map_err(|_| error("sign_in_required"))?
                != token
            {
                return Err(error("account_changed"));
            }
            (session, ConnectionCredential::Github(token), account)
        };
        self.check_cancelled()?;
        if canonical_origin(&self.remote_origin()).map_err(protocol_error)? != origin
            || !self.credential_is_current(&credential).await?
        {
            return Err(error("account_changed"));
        }
        if expected_owner.is_some_and(|owner| account.github_id.as_str() != owner) {
            return Err(error("account_changed"));
        }
        let backup_retention_days = transport.capabilities().max_backup_retention_days;
        let owner = account.github_id.as_str().to_string();
        if runtime.settings.owner_id.as_deref() != Some(&owner)
            || runtime.settings.service_origin.as_deref() != Some(origin.as_str())
        {
            if runtime.settings.owner_id.is_some() {
                runtime.settings.enabled = false;
                runtime.settings.remember_key = false;
                self.save_settings(runtime).await?;
            }
            self.forget_unlock_material(runtime).await?;
            runtime.settings.enabled = false;
            runtime.settings.consent_version = None;
            runtime.settings.remember_key = false;
            runtime.settings.last_success = None;
            runtime.settings.last_generation = None;
            runtime.settings.vault_id = None;
            runtime.settings.key_id = None;
            runtime.settings.key_preference_epoch = runtime
                .settings
                .key_preference_epoch
                .checked_add(1)
                .ok_or_else(|| error("recovery_required"))?;
            runtime.retry_at = None;
            runtime.key = None;
            runtime.baseline = None;
            runtime.preview = None;
            runtime.metadata = None;
            runtime.snapshot = None;
        }
        runtime.settings.owner_id = Some(owner.clone());
        runtime.settings.service_origin = Some(origin);
        self.save_settings(runtime).await?;
        let expires_at = Instant::now() + Duration::from_secs(u64::from(session.expires_in()));
        runtime.connection = Some(Connection {
            transport,
            session,
            credential,
            expires_at,
        });
        let storage_owner = self.storage_owner(runtime)?;
        runtime.baseline = self
            .0
            .local
            .read::<Baseline>(&storage_owner, "baseline")
            .await?
            .filter(|baseline| self.accepts_baseline(baseline));
        let pending: Option<Pending> = self.0.local.read(&storage_owner, "pending").await?;
        self.update(|s| {
            s.account = Some(SyncAccount {
                github_id: owner,
                login: account.login,
            });
            s.auth_state = AuthState::SignedIn;
            s.backup_retention_days = Some(backup_retention_days);
            s.pending_operation_id = pending.map(|p| p.operation_id);
            s.has_cloud_snapshot = None;
        });
        Ok(())
    }

    #[cfg(test)]
    pub(super) async fn connect_with_proxy_setting_for_test(
        &self,
        use_system_proxy: bool,
    ) -> SyncResult<()> {
        let mut runtime = self.0.runtime.lock().await;
        self.initialize(&mut runtime).await?;
        self.connect_initialized(&mut runtime, use_system_proxy, false)
            .await
    }

    async fn refresh_metadata(&self, runtime: &mut Runtime) -> SyncResult<()> {
        self.current_account(runtime).await?;
        let connection = runtime
            .connection
            .as_ref()
            .ok_or_else(|| error("sign_in_required"))?;
        let metadata = match connection
            .transport
            .metadata(&connection.session, None)
            .await
            .map_err(protocol_error)?
        {
            MetadataResult::Modified(value) => *value,
            MetadataResult::NotModified => return Err(error("invalid_response")),
        };
        self.current_account(runtime).await?;
        let value = metadata.value();
        let owner = self.storage_owner(runtime)?;
        let seen: Option<Revision> = self.0.local.read(&owner, "last-seen-revision").await?;
        if seen.is_some_and(|seen| value.revision < seen)
            || runtime
                .baseline
                .as_ref()
                .is_some_and(|base| value.revision < base.revision)
        {
            return Err(error("revision_rollback"));
        }
        self.0
            .local
            .write(&owner, "last-seen-revision", value.revision)
            .await?;
        let key_binding_changed = runtime.key.is_some()
            && (runtime.settings.vault_id.as_deref()
                != value.vault_id.as_ref().map(UuidV4::as_str)
                || runtime.settings.key_id.as_deref() != value.key_id.as_ref().map(UuidV4::as_str));
        if value.state != VaultState::Active
            || key_binding_changed
            || runtime.snapshot.as_ref().is_some_and(|s| {
                Some(&s.key_id) != value.key_id.as_ref()
                    || Some(&s.vault_id) != value.vault_id.as_ref()
            })
        {
            runtime.key = None;
            runtime.snapshot = None;
            runtime.preview = None;
        }
        if value.state == VaultState::Deleted {
            runtime.settings.enabled = false;
        }
        self.update(|s| {
            s.remote_revision = Some(value.revision.as_str().into());
            s.vault_id = value.vault_id.as_ref().map(|v| v.as_str().into());
            s.key_id = value.key_id.as_ref().map(|v| v.as_str().into());
            s.has_cloud_snapshot = Some(value.state == VaultState::Active);
        });
        runtime.metadata = Some(metadata);
        Ok(())
    }

    fn metadata<'a>(&self, runtime: &'a Runtime) -> SyncResult<&'a Metadata> {
        runtime
            .metadata
            .as_ref()
            .ok_or_else(|| error("metadata_required"))
    }
    fn owner<'a>(&self, runtime: &'a Runtime) -> SyncResult<&'a str> {
        runtime
            .settings
            .owner_id
            .as_deref()
            .ok_or_else(|| error("sign_in_required"))
    }
    fn storage_owner(&self, runtime: &Runtime) -> SyncResult<String> {
        LocalStorage::account_namespace(
            runtime
                .settings
                .service_origin
                .as_deref()
                .ok_or_else(|| error("sign_in_required"))?,
            self.owner(runtime)?,
        )
    }

    fn unlocked(&self, runtime: &Runtime) -> SyncResult<Arc<DerivedKey>> {
        runtime.key.clone().ok_or_else(|| error("unlock_required"))
    }

    async fn download(&self, runtime: &mut Runtime) -> SyncResult<SnapshotUpload> {
        self.current_account(runtime).await?;
        let connection = runtime
            .connection
            .as_ref()
            .ok_or_else(|| error("sign_in_required"))?;
        let snapshot = connection
            .transport
            .snapshot(&connection.session, self.metadata(runtime)?)
            .await
            .map_err(protocol_error)?;
        self.current_account(runtime).await?;
        Ok(snapshot)
    }

    async fn decrypt(
        &self,
        runtime: &Runtime,
        snapshot: SnapshotUpload,
        key: Arc<DerivedKey>,
    ) -> SyncResult<ValidatedSyncDocuments> {
        let metadata = self.metadata(runtime)?.value().clone();
        let owner = GithubId::parse(self.owner(runtime)?).map_err(protocol_error)?;
        tokio::task::spawn_blocking(move || {
            let set = crypto::decrypt_snapshot(&snapshot, &metadata, &owner, &key)
                .map_err(protocol_error)?;
            documents::validate_sync_documents(set, metadata.revision).map_err(document_error)
        })
        .await
        .map_err(|_| error("crypto_worker_failed"))?
    }

    async fn remember(
        &self,
        runtime: &mut Runtime,
        snapshot: &SnapshotUpload,
        key: Arc<DerivedKey>,
        remember: bool,
    ) -> SyncResult<()> {
        self.0
            .local
            .remember(
                &self.storage_owner(runtime)?,
                snapshot.vault_id.as_str(),
                snapshot.key_id.as_str(),
                &key,
                remember,
            )
            .await?;
        runtime.key = Some(key);
        runtime.settings.remember_key = remember;
        runtime.settings.key_preference_epoch = runtime
            .settings
            .key_preference_epoch
            .checked_add(1)
            .ok_or_else(|| error("recovery_required"))?;
        runtime.settings.vault_id = Some(snapshot.vault_id.as_str().into());
        runtime.settings.key_id = Some(snapshot.key_id.as_str().into());
        self.save_settings(runtime).await?;
        self.0.local.set_lockout(false).await
    }

    async fn try_remembered(
        &self,
        runtime: &mut Runtime,
    ) -> SyncResult<Option<(SnapshotUpload, ValidatedSyncDocuments)>> {
        if runtime.key.is_some()
            || !runtime.settings.remember_key
            || self.0.local.locked_out().await?
        {
            return Ok(None);
        }
        let metadata = self.metadata(runtime)?.value();
        if metadata.state != VaultState::Active {
            return Ok(None);
        }
        let vault = metadata
            .vault_id
            .as_ref()
            .ok_or_else(|| error("invalid_response"))?
            .as_str();
        let key_id = metadata
            .key_id
            .as_ref()
            .ok_or_else(|| error("invalid_response"))?
            .as_str();
        if runtime.settings.vault_id.as_deref() != Some(vault)
            || runtime.settings.key_id.as_deref() != Some(key_id)
        {
            return Ok(None);
        }
        if let Some(key) = self
            .0
            .local
            .remembered(&self.storage_owner(runtime)?, vault, key_id)
            .await?
        {
            let snapshot = self.download(runtime).await?;
            let key = Arc::new(key);
            // Merely retrieving/deriving a key cannot set keyState=unlocked.
            let decrypted = self.decrypt(runtime, snapshot.clone(), key.clone()).await?;
            self.current_account(runtime).await?;
            runtime.snapshot = Some(snapshot.clone());
            runtime.key = Some(key);
            return Ok(Some((snapshot, decrypted)));
        }
        Ok(None)
    }

    pub(crate) async fn refresh_backup_metadata(&self) -> SyncResult<EncryptedSyncStatus> {
        let mut runtime = self.0.runtime.try_lock().map_err(|_| error("busy"))?;
        self.begin();
        let result = async {
            self.initialize(&mut runtime).await?;
            if runtime.settings.consent_version.is_none()
                || runtime.settings.consent_version.as_deref() == Some(CONSENT_VERSION)
            {
                return Err(error("consent_required"));
            }
            let owner = runtime
                .settings
                .owner_id
                .clone()
                .ok_or_else(|| error("sign_in_required"))?;
            let origin = canonical_origin(&self.remote_origin()).map_err(protocol_error)?;
            if runtime.settings.service_origin.as_deref() != Some(origin.as_str()) {
                return Err(error("account_changed"));
            }
            if runtime.retry_at.is_some_and(|at| at > Instant::now()) {
                return Err(error("rate_limited"));
            }
            let custom_token = self.read_custom_token().await?;
            if custom_token.is_none() && self.0.data.custom_server_origin().is_some() {
                return Err(error("sign_in_required"));
            }
            let policy = ProxyPolicy::for_origin(&origin, crate::net::use_system_proxy());
            self.connect_with_proxy_policy(&mut runtime, policy, origin, custom_token, Some(&owner))
                .await?;
            self.refresh_metadata(&mut runtime).await
        }
        .await;
        self.finish(&mut runtime, &result);
        result.map(|()| self.status())
    }

    #[cfg(test)]
    pub(crate) async fn prepare_enable(
        &self,
        consent_version: String,
    ) -> SyncResult<EnablePreparation> {
        self.prepare_enable_scoped(consent_version, None).await
    }

    pub(crate) async fn prepare_enable_scoped(
        &self,
        consent_version: String,
        expected_scope: Option<ConsentScope>,
    ) -> SyncResult<EnablePreparation> {
        if consent_version != CONSENT_VERSION {
            return Err(error("consent_required"));
        }
        let mut runtime = self.0.runtime.try_lock().map_err(|_| error("busy"))?;
        self.begin();
        let result: SyncResult<EnableStep> = async {
            self.initialize(&mut runtime).await?;
            let expected_owner = expected_scope
                .as_ref()
                .and_then(|scope| scope.account_id.clone())
                .or_else(|| runtime.settings.owner_id.clone());
            if let Some(scope) = &expected_scope {
                let status = self.status();
                if scope.service_origin != self.remote_origin()
                    || scope.account_id != status.account.map(|account| account.github_id)
                    || scope.vault_id != status.vault_id
                {
                    return Err(error("account_changed"));
                }
            }
            self.connect(&mut runtime).await?;
            if expected_scope.is_some()
                && expected_owner
                    .as_deref()
                    .is_some_and(|owner| runtime.settings.owner_id.as_deref() != Some(owner))
            {
                return Err(error("account_changed"));
            }
            self.refresh_metadata(&mut runtime).await?;
            if let Some(expected_vault) = expected_scope
                .as_ref()
                .and_then(|scope| scope.vault_id.as_deref())
            {
                if self.status().vault_id.as_deref() != Some(expected_vault) {
                    return Err(error("account_changed"));
                }
            }
            self.try_remembered(&mut runtime).await?;
            let step = if self.metadata(&runtime)?.value().state != VaultState::Active {
                EnableStep::Create
            } else if runtime.key.is_none() {
                EnableStep::Unlock
            } else if runtime.baseline.as_ref().is_some_and(|b| {
                Some(&b.vault_id)
                    == self
                        .metadata(&runtime)
                        .ok()
                        .and_then(|m| m.value().vault_id.as_ref())
            }) {
                EnableStep::Ready
            } else {
                EnableStep::RestoreReview
            };
            self.current_account(&runtime).await?;
            let resume = runtime.settings.enabled
                && runtime.settings.consent_version.as_deref() != Some(CONSENT_VERSION)
                && step == EnableStep::Ready;
            let mut settings = runtime.settings.clone();
            settings.consent_version = Some(consent_version);
            settings.prompted = true;
            self.0
                .local
                .write("device", "client", settings.clone())
                .await?;
            runtime.settings = settings;
            if resume {
                self.0.wake.notify_one();
            }
            Ok(step)
        }
        .await;
        match &result {
            Ok(step) => log::warn!("[e2ee-token] prepare_enable: succeeded, next_step={step:?}"),
            Err(e) => log::warn!(
                "[e2ee-token] prepare_enable: failed code={:?} message={}",
                e.code,
                e.message
            ),
        }
        self.finish(&mut runtime, &result);
        result.map(|next_step| EnablePreparation {
            next_step,
            status: self.status(),
        })
    }

    pub(crate) async fn unlock(
        &self,
        password: String,
        remember_key: bool,
    ) -> SyncResult<EncryptedSyncStatus> {
        let password = SecretInput::new(password);
        let mut runtime = self.0.runtime.try_lock().map_err(|_| error("busy"))?;
        self.0.auto_suspended.store(false, Ordering::Release);
        self.begin();
        let result = async {
            self.require_consent(&mut runtime).await?;
            self.connect(&mut runtime).await?;
            self.require_consent(&mut runtime).await?;
            self.refresh_metadata(&mut runtime).await?;
            let snapshot = self.download(&mut runtime).await?;
            let encoded = snapshot.clone();
            let metadata = self.metadata(&runtime)?.value().clone();
            let owner = GithubId::parse(self.owner(&runtime)?).map_err(protocol_error)?;
            let (key, documents) = tokio::task::spawn_blocking(move || {
                let (key, set) =
                    crypto::decrypt_snapshot_with_password(&encoded, &metadata, &owner, password)
                        .map_err(protocol_error)?;
                let documents = documents::validate_sync_documents(set, metadata.revision)
                    .map_err(document_error)?;
                Ok::<_, BackendError>((Arc::new(key), documents))
            })
            .await
            .map_err(|_| error("crypto_worker_failed"))??;
            self.current_account(&runtime).await?;
            if let (Some(vault), Some(key_id)) =
                (&runtime.settings.vault_id, &runtime.settings.key_id)
            {
                if vault != snapshot.vault_id.as_str() || key_id != snapshot.key_id.as_str() {
                    self.0
                        .local
                        .forget(&self.storage_owner(&runtime)?, vault, key_id)
                        .await?;
                }
            }
            self.remember(&mut runtime, &snapshot, key, remember_key)
                .await?;
            runtime.snapshot = Some(snapshot);
            if !runtime.baseline.as_ref().is_some_and(|b| {
                Some(&b.vault_id)
                    == self
                        .metadata(&runtime)
                        .ok()
                        .and_then(|m| m.value().vault_id.as_ref())
            }) {
                self.make_preview(&mut runtime, documents).await?;
            } else if runtime.settings.enabled {
                self.0.wake.notify_one();
            }
            Ok(())
        }
        .await;
        self.finish(&mut runtime, &result);
        result.map(|()| self.status())
    }

    pub(crate) async fn create(
        &self,
        password: String,
        confirmation: String,
        remember_key: bool,
        consent_version: String,
        observed_revision: String,
    ) -> SyncResult<EncryptedSyncStatus> {
        let password = SecretInput::new(password);
        let confirmation = SecretInput::new(confirmation);
        if consent_version != CONSENT_VERSION {
            return Err(error("consent_required"));
        }
        log::warn!("[e2ee-token] create: entered, observed_revision={observed_revision}");
        let observed = Revision::parse(&observed_revision).map_err(protocol_error)?;
        let password =
            NormalizedPassword::confirmed_new(password, confirmation).map_err(protocol_error)?;
        let mut runtime = self.0.runtime.try_lock().map_err(|_| error("busy"))?;
        self.0.auto_suspended.store(false, Ordering::Release);
        self.begin();
        let result = async {
            self.require_consent(&mut runtime).await?;
            self.connect(&mut runtime).await?;
            self.reconcile_for_review(&mut runtime).await?;
            self.refresh_metadata(&mut runtime).await?;
            let metadata = self.metadata(&runtime)?.value();
            log::warn!(
                "[e2ee-token] create: server state={:?} server_revision={} observed={}",
                metadata.state,
                metadata.revision.as_str(),
                observed.as_str()
            );
            if metadata.state == VaultState::Active || metadata.revision != observed {
                log::warn!("[e2ee-token] create: revision_conflict (state or revision mismatch)");
                return Err(error("revision_conflict"));
            }
            self.retire_reviewed_pending(&mut runtime, None).await?;
            let context = EncryptContext {
                owner_github_id: GithubId::parse(self.owner(&runtime)?).map_err(protocol_error)?,
                vault_id: UuidV4::random().map_err(protocol_error)?,
                key_id: UuidV4::random().map_err(protocol_error)?,
                base_revision: observed,
                operation_id: UuidV4::random().map_err(protocol_error)?,
                kind: UploadKind::Create,
                kdf: Kdf::fixed(Salt::random().map_err(protocol_error)?),
            };
            let mut captured = self
                .export_local(self.scope(
                    &runtime,
                    context.vault_id.as_str(),
                    context.key_id.as_str(),
                )?)
                .await?;
            captured.documents = self.sync_documents_at(
                captured.documents.documents().clone(),
                captured.documents.observed_revision(),
            )?;
            let documents = captured.documents.documents().clone();
            let (snapshot, key) = tokio::task::spawn_blocking(move || {
                let key =
                    Arc::new(crypto::derive_key(&password, &context.kdf).map_err(protocol_error)?);
                let snapshot =
                    crypto::encrypt_snapshot(&documents, &context, &key).map_err(protocol_error)?;
                Ok::<_, BackendError>((snapshot, key))
            })
            .await
            .map_err(|_| error("crypto_worker_failed"))??;
            self.current_account(&runtime).await?;
            self.remember(&mut runtime, &snapshot, key, remember_key)
                .await?;
            self.upload(&mut runtime, snapshot, captured, None).await?;
            self.check_cancelled()?;
            let mut settings = runtime.settings.clone();
            settings.enabled = true;
            self.0
                .local
                .write("device", "client", settings.clone())
                .await?;
            runtime.settings = settings;
            Ok(())
        }
        .await;
        self.finish(&mut runtime, &result);
        result.map(|()| self.status())
    }

    async fn upload(
        &self,
        runtime: &mut Runtime,
        snapshot: SnapshotUpload,
        captured: ExportedDocuments,
        old_key_id: Option<String>,
    ) -> SyncResult<()> {
        self.current_account(runtime).await?;
        let connection = runtime
            .connection
            .as_ref()
            .ok_or_else(|| error("sign_in_required"))?;
        let operation = connection
            .transport
            .prepare_upload(
                &connection.session,
                self.metadata(runtime)?,
                &snapshot,
                runtime.snapshot.as_ref(),
            )
            .map_err(protocol_error)?;
        let pending = Pending {
            record: String::from_utf8(operation.to_pending_record().map_err(protocol_error)?)
                .map_err(|_| error("invalid_response"))?,
            operation_id: snapshot.operation_id.as_str().into(),
            vault_id: snapshot.vault_id.as_str().into(),
            key_id: Some(snapshot.key_id.as_str().into()),
            local_generation: captured.generation,
            deleted: false,
            remember_key: runtime.settings.remember_key,
            key_preference_epoch: runtime.settings.key_preference_epoch,
            base_revision: snapshot.base_revision,
            old_key_id,
            mobile_whitelist_version: self.mobile_whitelist_version(),
        };
        let owner = self.storage_owner(runtime)?;
        self.check_cancelled()?;
        // Once we start persisting a replayable proposal, finish its submit/receipt path.
        // Cancellation here could otherwise leave an unsent operation for the next sync to replay.
        self.0
            .local
            .write(
                &owner,
                &format!("proposal:{}", pending.operation_id),
                captured.documents.documents().clone(),
            )
            .await?;
        self.0
            .local
            .write(&owner, "pending", pending.clone())
            .await?;
        self.update(|s| s.pending_operation_id = Some(pending.operation_id.clone()));
        self.verify_account(runtime).await?;
        // Once submitted, preserve the exact operation until a validated receipt.
        let receipt = connection
            .transport
            .submit(&connection.session, &operation)
            .await;
        match receipt {
            Ok(receipt) => {
                self.accept_receipt(runtime, &pending, &receipt.receipt)
                    .await?;
                runtime.snapshot = Some(snapshot);
                if receipt.replayed {
                    // A replay proves that operation committed, not that its
                    // revision is still the server's current head.
                    self.update(|s| s.has_cloud_snapshot = None);
                }
                Ok(())
            }
            Err(e) => {
                if definite_rejection(&e) {
                    self.discard_rejected(runtime, &pending).await?;
                    if snapshot.kind != UploadKind::Snapshot {
                        self.0
                            .local
                            .forget(&owner, snapshot.vault_id.as_str(), snapshot.key_id.as_str())
                            .await?;
                    }
                    if snapshot.kind == UploadKind::Create {
                        runtime.key = None;
                        runtime.settings.remember_key = false;
                        runtime.settings.key_id = None;
                        runtime.settings.vault_id = None;
                        self.save_settings(runtime).await?;
                    }
                    return Err(protocol_error(e));
                }
                Err(error("outcome_unknown"))
            }
        }
    }

    async fn reconcile(&self, runtime: &mut Runtime) -> SyncResult<()> {
        self.require_consent(runtime).await?;
        self.reconcile_pending(runtime, ReconcilePolicy::Sync).await?;
        Ok(())
    }

    async fn reconcile_pending(
        &self,
        runtime: &mut Runtime,
        policy: ReconcilePolicy<'_>,
    ) -> SyncResult<bool> {
        let owner = self.storage_owner(runtime)?;
        let Some(pending): Option<Pending> = self.0.local.read(&owner, "pending").await? else {
            return Ok(false);
        };
        let connection = runtime
            .connection
            .as_ref()
            .ok_or_else(|| error("sign_in_required"))?;
        let operation = connection
            .transport
            .restore_pending(&connection.session, pending.record.as_bytes())
            .map_err(protocol_error)?;
        if operation.operation_id().as_str() != pending.operation_id {
            return Err(error("recovery_required"));
        }
        let confirmed_delete = match policy {
            ReconcilePolicy::Sync => false,
            ReconcilePolicy::ConfirmedDelete { vault, base } => {
                pending.deleted && operation.matches_confirmed_delete(vault, base)
            }
        };
        self.current_account(runtime).await?;
        let receipt = match connection
            .transport
            .operation(&connection.session, &operation)
            .await
            .map_err(protocol_error)?
        {
            OperationStatus::Committed(receipt) => receipt,
            OperationStatus::Pending(pending) => {
                let mut result = error("outcome_unknown");
                result.details = Some(
                    serde_json::json!({"reason":"outcome_unknown","retryAfterSeconds":pending.retry_after_seconds}),
                );
                return Err(result);
            }
            OperationStatus::NotFound => {
                // Deletion can look up old receipts, but may retry only the exact deletion
                // the user confirmed. In particular, it cannot trigger an upload replay.
                if !matches!(policy, ReconcilePolicy::Sync) && !confirmed_delete {
                    return Err(error("outcome_unknown"));
                }
                if self.0.config.mobile_product_whitelist
                    && !pending.deleted
                    && pending.mobile_whitelist_version != self.mobile_whitelist_version()
                {
                    return Err(error("outcome_unknown"));
                }
                self.current_account(runtime).await?;
                match connection
                    .transport
                    .submit(&connection.session, &operation)
                    .await
                {
                    Ok(receipt) => receipt.receipt,
                    Err(e) if definite_rejection(&e) => {
                        // This is an older unknown operation: rejection of a
                        // retry cannot prove that the original never committed.
                        let _ = self.refresh_metadata(runtime).await;
                        return Err(error("outcome_unknown"));
                    }
                    Err(_) => return Err(error("outcome_unknown")),
                }
            }
        };
        self.accept_receipt(runtime, &pending, &receipt).await?;
        Ok(confirmed_delete)
    }

    async fn accept_receipt(
        &self,
        runtime: &mut Runtime,
        pending: &Pending,
        receipt: &OperationReceipt,
    ) -> SyncResult<()> {
        // A cancellation cannot invalidate a receipt for an operation already sent.
        self.verify_account(runtime).await?;
        let owner = self.storage_owner(runtime)?;
        if receipt.operation_id.as_str() != pending.operation_id
            || receipt.vault_id.as_str() != pending.vault_id
        {
            return Err(error("invalid_response"));
        }
        if pending.deleted {
            runtime.settings.enabled = false;
            runtime.key = None;
            runtime.preview = None;
            runtime.baseline = None;
            self.0.local.remove(&owner, "baseline").await?;
            if let Some(key_id) = &runtime.settings.key_id {
                self.0
                    .local
                    .forget(&owner, &pending.vault_id, key_id)
                    .await?;
            }
            runtime.settings.remember_key = false;
            runtime.settings.vault_id = None;
            runtime.settings.key_id = None;
        } else {
            if runtime.settings.vault_id.as_deref() != Some(pending.vault_id.as_str())
                || runtime.settings.key_id.as_ref() != pending.key_id.as_ref()
            {
                // Receipt reconciliation can complete a password rotation while
                // memory still holds the old key from the failed upload turn.
                runtime.key = None;
                runtime.snapshot = None;
                runtime.preview = None;
            }
            let documents: DocumentSet = self
                .0
                .local
                .read(&owner, &format!("proposal:{}", pending.operation_id))
                .await?
                .ok_or_else(|| error("recovery_required"))?;
            documents::validate_sync_documents(documents.clone(), receipt.committed_revision)
                .map_err(document_error)?;
            let baseline = Baseline {
                revision: receipt.committed_revision,
                vault_id: receipt.vault_id.clone(),
                documents,
                mobile_whitelist_version: pending.mobile_whitelist_version,
            };
            self.0
                .local
                .write(&owner, "baseline", baseline.clone())
                .await?;
            runtime.baseline = if self.accepts_baseline(&baseline) {
                let data_baseline = self.sync_documents_at(
                    baseline.documents.clone(),
                    baseline.revision,
                )?;
                self.0
                    .data
                    .baseline(
                        self.scope(
                            runtime,
                            &pending.vault_id,
                            pending
                                .key_id
                                .as_deref()
                                .ok_or_else(|| error("recovery_required"))?,
                        )?,
                        data_baseline.documents().clone(),
                        baseline.revision,
                    )
                    .await?;
                Some(baseline)
            } else {
                None
            };
            runtime.settings.vault_id = Some(pending.vault_id.clone());
            runtime.settings.key_id = pending.key_id.clone();
            if runtime.settings.key_preference_epoch == pending.key_preference_epoch
                && !self.0.local.locked_out().await?
            {
                runtime.settings.remember_key = pending.remember_key;
            }
            if let Some(old) = &pending.old_key_id {
                if Some(old) != pending.key_id.as_ref() {
                    self.0.local.forget(&owner, &pending.vault_id, old).await?;
                }
            }
        }
        runtime.settings.last_generation = Some(pending.local_generation.as_str().into());
        runtime.settings.last_success = Some(receipt.committed_at.clone());
        let seen: Option<Revision> = self.0.local.read(&owner, "last-seen-revision").await?;
        self.0
            .local
            .write(
                &owner,
                "last-seen-revision",
                seen.map_or(receipt.committed_revision, |seen| {
                    seen.max(receipt.committed_revision)
                }),
            )
            .await?;
        self.save_settings(runtime).await?;
        // Deleting the pending record is last; a crash at any earlier step replays safely.
        self.0.local.remove(&owner, "pending").await?;
        // This is an unreferenced encrypted scratch copy after pending removal.
        // Its cleanup failure cannot undo a confirmed commit or restore old keys.
        let _ = self
            .0
            .local
            .remove(&owner, &format!("proposal:{}", pending.operation_id))
            .await;
        self.update(|s| {
            s.pending_operation_id = None;
            s.remote_revision = Some(receipt.committed_revision.as_str().into());
            s.has_cloud_snapshot = Some(!pending.deleted);
            s.vault_id = (!pending.deleted).then(|| pending.vault_id.clone());
            s.key_id = if pending.deleted {
                None
            } else {
                pending.key_id.clone()
            };
        });
        Ok(())
    }

    pub(crate) fn cancel(&self, task_id: &str) -> SyncResult<EncryptedSyncStatus> {
        {
            // The identity check and flag update share begin/finish's status
            // lock. A delayed cancel can never poison the next task's flag.
            let status = self.0.status.lock().unwrap_or_else(|e| e.into_inner());
            if status.task_id.as_deref() != Some(task_id) {
                return Err(error("stale_task"));
            }
            self.0.cancelled.store(true, Ordering::Release);
        }
        Ok(self.status())
    }

    pub(crate) async fn reset_local_state(&self) -> SyncResult<EncryptedSyncStatus> {
        self.0.auto_suspended.store(true, Ordering::Release);
        self.0.cancelled.store(true, Ordering::Release);
        let mut runtime = self.0.runtime.lock().await;
        runtime.key = None;
        runtime.preview = None;
        let result = async {
            self.0.local.set_lockout(true).await?;
            self.initialize(&mut runtime).await?;
            runtime.settings.enabled = false;
            runtime.settings.remember_key = false;
            // An orphaned cache can have ciphertext but no client settings or
            // wrapping key. Don't try to create a new encrypted client file
            // just to delete it again.
            if self.0.local.initialized()? {
                self.save_settings(&runtime).await?;
            }
            self.forget_unlock_material(&runtime).await?;
            self.0.local.reset().await?;
            *runtime = Runtime {
                initialized: true,
                ..Runtime::default()
            };
            self.update(|s| *s = EncryptedSyncStatus::initial(self.remote_origin()));
            Ok(())
        }
        .await;
        self.finish(&mut runtime, &result);
        result.map(|()| self.status())
    }

    pub(crate) async fn lock(&self) -> SyncResult<EncryptedSyncStatus> {
        self.0.auto_suspended.store(true, Ordering::Release);
        self.0.cancelled.store(true, Ordering::Release);
        let mut runtime = self.0.runtime.lock().await;
        runtime.key = None;
        runtime.preview = None;
        runtime.settings.remember_key = false;
        let result = async {
            self.0.local.set_lockout(true).await?;
            self.initialize(&mut runtime).await?;
            runtime.settings.remember_key = false;
            runtime.settings.key_preference_epoch = runtime
                .settings
                .key_preference_epoch
                .checked_add(1)
                .ok_or_else(|| error("recovery_required"))?;
            // Persist the refusal to auto-unlock before asking the OS to delete
            // a key; a denied deletion must not unlock again on restart.
            self.save_settings(&runtime).await?;
            self.forget_unlock_material(&runtime).await
        }
        .await;
        self.finish(&mut runtime, &result);
        result.map(|()| self.status())
    }

    pub(crate) async fn set_enabled(&self, enabled: bool) -> SyncResult<EncryptedSyncStatus> {
        if !enabled {
            self.0.auto_suspended.store(true, Ordering::Release);
            self.0.cancelled.store(true, Ordering::Release);
        } else {
            self.0.auto_suspended.store(false, Ordering::Release);
        }
        let mut runtime = self.0.runtime.lock().await;
        self.initialize(&mut runtime).await?;
        let result = async {
            if enabled {
                if runtime.settings.consent_version.as_deref() != Some(CONSENT_VERSION) {
                    return Err(error("consent_required"));
                }
                if runtime.preview.is_some() || runtime.baseline.is_none() {
                    return Err(error("restore_review_required"));
                }
                self.unlocked(&runtime)?;
                self.0.cancelled.store(false, Ordering::Release);
                self.current_account(&runtime).await?;
            }
            runtime.settings.enabled = enabled;
            self.save_settings(&runtime).await?;
            if enabled {
                self.0.wake.notify_one();
            }
            Ok(())
        }
        .await;
        self.finish(&mut runtime, &result);
        result.map(|()| self.status())
    }

    fn scope(&self, runtime: &Runtime, vault: &str, key: &str) -> SyncResult<SyncScope> {
        Ok(SyncScope {
            service_origin: runtime
                .settings
                .service_origin
                .clone()
                .ok_or_else(|| error("sign_in_required"))?,
            owner_github_id: self.owner(runtime)?.into(),
            vault_id: vault.into(),
            key_id: key.into(),
            device_id: self.0.data.device().id.clone(),
        })
    }

    fn active_scope(&self, runtime: &Runtime) -> SyncResult<SyncScope> {
        let meta = self.metadata(runtime)?.value();
        self.scope(
            runtime,
            meta.vault_id
                .as_ref()
                .ok_or_else(|| error("cloud_deleted"))?
                .as_str(),
            meta.key_id
                .as_ref()
                .ok_or_else(|| error("cloud_deleted"))?
                .as_str(),
        )
    }

    fn baseline_documents(&self, runtime: &Runtime) -> SyncResult<Option<ValidatedSyncDocuments>> {
        runtime
            .baseline
            .as_ref()
            .filter(|b| {
                self.accepts_baseline(b)
                    && Some(&b.vault_id)
                        == runtime
                            .metadata
                            .as_ref()
                            .and_then(|m| m.value().vault_id.as_ref())
            })
            .map(|b| self.sync_documents_at(b.documents.clone(), b.revision))
            .transpose()
    }

    async fn make_preview(
        &self,
        runtime: &mut Runtime,
        remote_full: ValidatedSyncDocuments,
    ) -> SyncResult<RestorePreview> {
        let scope = self.active_scope(runtime)?;
        let local = self.export_local(scope.clone()).await?;
        let remote = self.sync_documents_at(
            remote_full.documents().clone(),
            remote_full.observed_revision(),
        )?;
        let local_sync = self.sync_documents_at(
            local.documents.documents().clone(),
            local.documents.observed_revision(),
        )?;
        let baseline = self.baseline_for_remote(runtime, &remote)?;
        let merged = self
            .diff_documents(baseline.as_ref(), &local_sync, &remote)
            .map_err(document_error)?;
        // Only style names are displayable metadata. Do not forward document
        // values (credentials, prompts, history or icon contents) to the review UI.
        let style_label = |docs: &ValidatedSyncDocuments, id: &str| -> Option<String> {
            let doc = docs.documents().documents.iter().find(|doc|
                doc.kind == DocumentKind::StylePacks && doc.id == id)?;
            style_review_label(doc.kind, &doc.value)
        };
        let conflicts = merged
            .conflicts()
            .iter()
            .map(|conflict| SyncConflictItem {
                id: conflict.conflict_id.clone(),
                kind: wire_name(&conflict.kind),
                reason: wire_name(&conflict.reason),
                local_label: style_label(&local.documents, &conflict.document_id),
                cloud_label: style_label(&remote, &conflict.document_id),
            })
            .collect();
        let mut counts = BTreeMap::new();
        for doc in &remote.documents().documents {
            *counts.entry(wire_name(&doc.kind)).or_insert(0) += 1;
        }
        let local_updated_at = self.0.data.local_modified_at();
        let remote_updated_at = Some(remote.documents().exported_at.clone());
        let recommended_mode = Some(recommended_restore_mode(
            local_updated_at.as_deref(),
            remote_updated_at.as_deref(),
        ));
        let device_settings_to_review = if self.0.config.mobile_product_whitelist {
            Vec::new()
        } else {
            remote
                .documents()
                .documents
                .iter()
                .filter(|d| d.kind == DocumentKind::DeviceProfile)
                .map(|_| "device_profile".to_string())
                .take(1)
                .collect()
        };
        let public = RestorePreview {
            preview_id: uuid::Uuid::new_v4().to_string(),
            unconfirmed_operation_id: self
                .reviewable_pending(runtime)
                .await?
                .map(|p| p.operation_id),
            observed_revision: remote.observed_revision().as_str().into(),
            local_generation: local.generation.as_str().into(),
            counts,
            device_settings_to_review,
            conflicts,
            local_updated_at,
            remote_updated_at,
            local_device_os: Some(self.0.data.device().os.clone()),
            remote_device_os: Some(remote.documents().source_device.os.clone()),
            recommended_mode,
        };
        runtime.preview = Some(PreviewState {
            public: public.clone(),
            remote,
            remote_full,
            local,
            baseline,
            vault_id: scope.vault_id.clone(),
            key_id: scope.key_id.clone(),
        });
        self.0.events.publish(
            None,
            BackendEventKind::CloudSyncConflictDetected(EncryptedSyncConflictEvent {
                sequence: self
                    .0
                    .sequence
                    .fetch_add(1, Ordering::AcqRel)
                    .saturating_add(1)
                    .to_string(),
                service_origin: scope.service_origin.clone(),
                account_id: scope.owner_github_id,
                vault_id: scope.vault_id,
                task_id: self.status().task_id,
                preview: public.clone(),
            }),
        );
        Ok(public)
    }

    pub(crate) async fn preview_restore(
        &self,
        observed_revision: String,
    ) -> SyncResult<RestorePreview> {
        let observed = Revision::parse(&observed_revision).map_err(protocol_error)?;
        let mut runtime = self.0.runtime.try_lock().map_err(|_| error("busy"))?;
        self.begin();
        let result = async {
            self.require_consent(&mut runtime).await?;
            self.connect(&mut runtime).await?;
            self.reconcile_for_review(&mut runtime).await?;
            self.refresh_metadata(&mut runtime).await?;
            if self.metadata(&runtime)?.value().revision != observed {
                return Err(error("stale_preview"));
            }
            let key = self.unlocked(&runtime)?;
            let snapshot = self.download(&mut runtime).await?;
            let remote = self.decrypt(&runtime, snapshot.clone(), key).await?;
            runtime.snapshot = Some(snapshot);
            self.current_account(&runtime).await?;
            self.make_preview(&mut runtime, remote).await
        }
        .await;
        self.finish(&mut runtime, &result);
        result
    }

    pub(crate) async fn apply_restore(
        &self,
        preview_id: String,
        mode: RestoreMode,
        choices: Vec<SyncConflictChoice>,
    ) -> SyncResult<EncryptedSyncStatus> {
        let mut runtime = self.0.runtime.try_lock().map_err(|_| error("busy"))?;
        self.begin();
        let result = async {
            self.require_consent(&mut runtime).await?;
            self.current_account(&runtime).await?;
            let key = self.unlocked(&runtime)?;
            self.refresh_metadata(&mut runtime).await?;
            let preview = runtime
                .preview
                .as_ref()
                .ok_or_else(|| error("stale_preview"))?;
            let scope = self.active_scope(&runtime)?;
            if preview.public.preview_id != preview_id
                || self.metadata(&runtime)?.value().revision.as_str()
                    != preview.public.observed_revision
                || self.0.data.generation()?.as_str() != preview.public.local_generation
                || scope.vault_id != preview.vault_id
                || scope.key_id != preview.key_id
            {
                return Err(error("stale_preview"));
            }
            let local_sync = self.sync_documents_at(
                preview.local.documents.documents().clone(),
                preview.local.documents.observed_revision(),
            )?;
            let remote = self.sync_documents_at(
                preview.remote.documents().clone(),
                preview.remote.observed_revision(),
            )?;
            let remote_full = preview.remote_full.clone();
            let reviewed_operation = preview.public.unconfirmed_operation_id.clone();
            let local_generation = preview.local.generation;
            let local_raw_docs = preview.local.documents.documents().clone();
            if mode == RestoreMode::KeepLocal {
                let target_device = self.0.data.device();
                let upload_scoped =
                    build_keep_local_upload(&local_sync, &remote, &target_device.id)?;
                let upload_docs = self.prepare_upload(&upload_scoped, remote_full.documents())?;
                let reconciled =
                    self.reconcile_upload_style_references(&upload_scoped, &remote_full)?;
                let mut generation = local_generation;
                let snapshot_meta = runtime
                    .snapshot
                    .as_ref()
                    .ok_or_else(|| error("stale_preview"))?
                    .clone();
                self.current_account(&runtime).await?;
                self.retire_reviewed_pending(&mut runtime, reviewed_operation.as_deref())
                    .await?;
                runtime.preview = None;
                if !self.0.cancelled.load(Ordering::Acquire) {
                    runtime.settings.enabled = true;
                }
                if !same_documents(upload_scoped.documents(), reconciled.documents()) {
                    let desired = self.prepare_local_restore(
                        &reconciled,
                        &local_raw_docs,
                        remote.observed_revision(),
                    )?;
                    let applied = self
                        .0
                        .data
                        .restore(
                            desired,
                            RestoreContext {
                                scope: scope.clone(),
                                operation_id: uuid::Uuid::new_v4().to_string(),
                                observed_revision: remote.observed_revision(),
                                local_generation,
                                target_device: self.0.data.device(),
                            },
                        )
                        .await?;
                    generation = applied.generation;
                    self.emit_restored(&scope, &applied);
                }
                if same_documents(
                    upload_docs.documents(),
                    if self.0.config.mobile_product_whitelist {
                        remote_full.documents()
                    } else {
                        remote.documents()
                    },
                ) {
                    let baseline = Baseline {
                        revision: remote.observed_revision(),
                        vault_id: UuidV4::parse(&scope.vault_id).map_err(protocol_error)?,
                        documents: remote_full.documents().clone(),
                        mobile_whitelist_version: self.mobile_whitelist_version(),
                    };
                    self.0
                        .local
                        .write(&self.storage_owner(&runtime)?, "baseline", baseline.clone())
                        .await?;
                    self.0
                        .data
                        .baseline(scope, remote.documents().clone(), baseline.revision)
                        .await?;
                    runtime.baseline = Some(baseline);
                    runtime.settings.last_generation = Some(generation.as_str().into());
                    runtime.settings.last_success = Some(chrono::Utc::now().to_rfc3339());
                    self.save_settings(&runtime).await?;
                    return Ok(());
                }
                self.save_settings(&runtime).await?;
                self.check_cancelled()?;
                let documents = upload_docs.documents().clone();
                let context = EncryptContext {
                    owner_github_id: snapshot_meta.owner_github_id,
                    vault_id: snapshot_meta.vault_id,
                    key_id: snapshot_meta.key_id,
                    base_revision: self.metadata(&runtime)?.value().revision,
                    operation_id: UuidV4::random().map_err(protocol_error)?,
                    kind: UploadKind::Snapshot,
                    kdf: snapshot_meta.kdf,
                };
                let encrypted = tokio::task::spawn_blocking(move || {
                    crypto::encrypt_snapshot(&documents, &context, &key).map_err(protocol_error)
                })
                .await
                .map_err(|_| error("crypto_worker_failed"))??;
                let captured_upload = ExportedDocuments {
                    documents: upload_docs,
                    generation,
                    materialized_preferences: false,
                };
                return self
                    .upload(&mut runtime, encrypted, captured_upload, None)
                    .await;
            }
            let desired_sync = match mode {
                RestoreMode::Replace
                    if !self.0.config.mobile_product_whitelist
                        && documents::mobile_whitelist::is_mobile_only_snapshot(&remote_full) =>
                {
                    documents::mobile_whitelist::overlay_local_settings_for_restore(
                        &remote,
                        &local_raw_docs,
                    )
                    .map_err(document_error)?
                }
                RestoreMode::Replace => remote.clone(),
                RestoreMode::Merge => {
                    let choices: Vec<documents::ConflictChoice> = choices
                        .into_iter()
                        .map(|c| documents::ConflictChoice {
                            conflict_id: c.id,
                            side: match c.side {
                                ConflictSide::Local => documents::ConflictSide::Local,
                                ConflictSide::Cloud => documents::ConflictSide::Remote,
                            },
                        })
                        .collect();
                    self.diff_documents(preview.baseline.as_ref(), &local_sync, &remote)
                        .map_err(document_error)?
                        .resolve(&choices)
                        .map_err(document_error)?
                }
                RestoreMode::KeepLocal => unreachable!("handled above"),
            };
            let desired_sync =
                self.reconcile_upload_style_references(&desired_sync, &remote_full)?;
            let desired = self.prepare_local_restore(
                &desired_sync,
                &local_raw_docs,
                remote.observed_revision(),
            )?;
            let context = RestoreContext {
                scope: scope.clone(),
                operation_id: uuid::Uuid::new_v4().to_string(),
                observed_revision: remote.observed_revision(),
                local_generation,
                target_device: self.0.data.device(),
            };
            self.current_account(&runtime).await?;
            self.retire_reviewed_pending(&mut runtime, reviewed_operation.as_deref())
                .await?;
            // After journal prepare, cancellation must finish commit/rollback.
            let applied = self.0.data.restore(desired, context).await?;
            let applied_sync = self.sync_documents_at(
                applied.documents.documents().clone(),
                applied.documents.observed_revision(),
            )?;
            let baseline = Baseline {
                revision: remote.observed_revision(),
                vault_id: UuidV4::parse(&scope.vault_id).map_err(protocol_error)?,
                documents: remote_full.documents().clone(),
                mobile_whitelist_version: self.mobile_whitelist_version(),
            };
            self.0
                .local
                .write(&self.storage_owner(&runtime)?, "baseline", baseline.clone())
                .await?;
            self.0
                .data
                .baseline(scope.clone(), remote.documents().clone(), baseline.revision)
                .await?;
            runtime.baseline = Some(baseline);
            runtime.preview = None;
            runtime.settings.last_generation =
                if same_documents(applied_sync.documents(), remote.documents()) {
                    Some(applied.generation.as_str().into())
                } else {
                    None
                };
            if !self.0.cancelled.load(Ordering::Acquire) {
                runtime.settings.enabled = true;
            }
            self.save_settings(&runtime).await?;
            let ui_preferences = if self.0.config.mobile_product_whitelist {
                BTreeMap::new()
            } else {
                applied
                    .documents
                    .documents()
                    .documents
                    .iter()
                    .filter(|d| d.kind == DocumentKind::UiPreferences)
                    .filter_map(|d| d.value.as_str().map(|v| (d.id.clone(), v.to_owned())))
                    .collect()
            };
            self.0.events.publish(
                None,
                BackendEventKind::CloudSyncRestoreCompleted(EncryptedSyncRestoreEvent {
                    sequence: self
                        .0
                        .sequence
                        .fetch_add(1, Ordering::AcqRel)
                        .saturating_add(1)
                        .to_string(),
                    service_origin: scope.service_origin.clone(),
                    account_id: scope.owner_github_id,
                    vault_id: scope.vault_id,
                    task_id: self.status().task_id,
                    local_generation: applied.generation.as_str().into(),
                    ui_preferences,
                }),
            );
            self.check_cancelled()?;
            // A local conflict choice can differ from the current cloud head.
            // Use the same CAS/merge path to upload it, never claim it synced early.
            self.run_once(&mut runtime).await
        }
        .await;
        self.finish(&mut runtime, &result);
        result.map(|()| self.status())
    }

    pub(crate) async fn sync_now(&self) -> SyncResult<EncryptedSyncStatus> {
        let mut runtime = self.0.runtime.try_lock().map_err(|_| error("busy"))?;
        self.begin();
        let result = self.run_once(&mut runtime).await;
        self.finish(&mut runtime, &result);
        result.map(|()| self.status())
    }

    async fn require_consent(&self, runtime: &mut Runtime) -> SyncResult<()> {
        self.initialize(runtime).await?;
        if runtime.settings.consent_version.as_deref() != Some(CONSENT_VERSION) {
            return Err(error("consent_required"));
        }
        Ok(())
    }

    async fn run_once(&self, runtime: &mut Runtime) -> SyncResult<()> {
        self.require_consent(runtime).await?;
        self.connect(runtime).await?;
        self.reconcile(runtime).await?;
        self.check_cancelled()?;
        if !runtime.settings.enabled {
            return Ok(());
        }
        if runtime.settings.consent_version.as_deref() != Some(CONSENT_VERSION) {
            return Err(error("consent_required"));
        }
        self.refresh_metadata(runtime).await?;
        if self.metadata(runtime)?.value().state != VaultState::Active {
            self.save_settings(runtime).await?;
            return Err(error("cloud_deleted"));
        }
        let prefetched = self.try_remembered(runtime).await?;
        let key = self.unlocked(runtime)?;
        let (snapshot, remote_full) = match prefetched {
            Some(pair) => pair,
            None => {
                let snapshot = self.download(runtime).await?;
                let remote = self.decrypt(runtime, snapshot.clone(), key.clone()).await?;
                (snapshot, remote)
            }
        };
        let remote = self.sync_documents_at(
            remote_full.documents().clone(),
            remote_full.observed_revision(),
        )?;
        self.check_cancelled()?;
        runtime.snapshot = Some(snapshot.clone());
        let baseline = self.baseline_for_remote(runtime, &remote)?;
        if baseline.is_none() {
            self.make_preview(runtime, remote_full).await?;
            return Err(error("restore_review_required"));
        }
        let scope = self.active_scope(runtime)?;
        let mut captured = self.export_local(scope.clone()).await?;
        let mut captured_sync = self.sync_documents_at(
            captured.documents.documents().clone(),
            captured.documents.observed_revision(),
        )?;
        self.check_cancelled()?;
        let merge = self
            .diff_documents(baseline.as_ref(), &captured_sync, &remote)
            .map_err(document_error)?;
        if !merge.conflicts().is_empty() {
            self.make_preview(runtime, remote_full).await?;
            return Err(error("conflict"));
        }
        let desired_sync = merge.resolve(&[]).map_err(document_error)?;
        let desired_sync = self.reconcile_upload_style_references(&desired_sync, &remote_full)?;
        self.current_account(runtime).await?;
        if !same_documents(captured_sync.documents(), desired_sync.documents()) {
            let desired = self.prepare_local_restore(
                &desired_sync,
                captured.documents.documents(),
                remote.observed_revision(),
            )?;
            let context = RestoreContext {
                scope: scope.clone(),
                operation_id: uuid::Uuid::new_v4().to_string(),
                observed_revision: remote.observed_revision(),
                local_generation: captured.generation,
                target_device: self.0.data.device(),
            };
            captured = self.0.data.restore(desired, context).await?;
            captured_sync = self.sync_documents_at(
                captured.documents.documents().clone(),
                captured.documents.observed_revision(),
            )?;
            self.emit_restored(&scope, &captured);
        }
        let upload_docs = self.prepare_upload(&captured_sync, remote_full.documents())?;
        if same_documents(
            upload_docs.documents(),
            if self.0.config.mobile_product_whitelist {
                remote_full.documents()
            } else {
                remote.documents()
            },
        ) {
            let baseline = Baseline {
                revision: remote.observed_revision(),
                vault_id: snapshot.vault_id.clone(),
                documents: remote_full.documents().clone(),
                mobile_whitelist_version: self.mobile_whitelist_version(),
            };
            self.0
                .local
                .write(&self.storage_owner(runtime)?, "baseline", baseline.clone())
                .await?;
            self.0
                .data
                .baseline(scope, remote.documents().clone(), baseline.revision)
                .await?;
            runtime.baseline = Some(baseline);
            runtime.settings.last_generation = Some(captured.generation.as_str().into());
            runtime.settings.last_success = Some(chrono::Utc::now().to_rfc3339());
            self.save_settings(runtime).await?;
            return Ok(());
        }
        self.current_account(runtime).await?;
        let documents = upload_docs.documents().clone();
        captured.documents = upload_docs;
        let context = EncryptContext {
            owner_github_id: snapshot.owner_github_id.clone(),
            vault_id: snapshot.vault_id.clone(),
            key_id: snapshot.key_id.clone(),
            base_revision: self.metadata(runtime)?.value().revision,
            operation_id: UuidV4::random().map_err(protocol_error)?,
            kind: UploadKind::Snapshot,
            kdf: snapshot.kdf.clone(),
        };
        let encrypted = tokio::task::spawn_blocking(move || {
            crypto::encrypt_snapshot(&documents, &context, &key).map_err(protocol_error)
        })
        .await
        .map_err(|_| error("crypto_worker_failed"))??;
        self.upload(runtime, encrypted, captured, None).await
    }

    pub(crate) async fn change_password(
        &self,
        current_password: String,
        new_password: String,
        confirmation: String,
        remember_key: bool,
    ) -> SyncResult<EncryptedSyncStatus> {
        let current_password = SecretInput::new(current_password);
        let new_password = SecretInput::new(new_password);
        let confirmation = SecretInput::new(confirmation);
        let mut runtime = self.0.runtime.try_lock().map_err(|_| error("busy"))?;
        self.begin();
        let result = async {
            self.run_once(&mut runtime).await?;
            self.refresh_metadata(&mut runtime).await?;
            let previous = self.download(&mut runtime).await?;
            let metadata = self.metadata(&runtime)?.value().clone();
            if !runtime.baseline.as_ref().is_some_and(|baseline| {
                baseline.revision == metadata.revision && baseline.vault_id == previous.vault_id
            }) {
                // Another device advanced the head after run_once merged it.
                // Never encrypt the older local image against the newer CAS token.
                return Err(error("revision_conflict"));
            }
            let scope = self.active_scope(&runtime)?;
            let mut captured = self.export_local(scope).await?;
            let scoped = self.sync_documents_at(
                captured.documents.documents().clone(),
                captured.documents.observed_revision(),
            )?;
            captured.documents = if self.0.config.mobile_product_whitelist {
                let remote_full = &runtime
                    .baseline
                    .as_ref()
                    .ok_or_else(|| error("revision_conflict"))?
                    .documents;
                self.prepare_upload(&scoped, remote_full)?
            } else {
                scoped
            };
            let prior = previous.clone();
            let content = captured.documents.documents().clone();
            let (snapshot, key) = tokio::task::spawn_blocking(move || {
                let (_, _) = crypto::decrypt_snapshot_with_password(
                    &prior,
                    &metadata,
                    &prior.owner_github_id,
                    current_password,
                )
                .map_err(protocol_error)?;
                let password = NormalizedPassword::confirmed_new(new_password, confirmation)
                    .map_err(protocol_error)?;
                let context = EncryptContext {
                    owner_github_id: prior.owner_github_id.clone(),
                    vault_id: prior.vault_id.clone(),
                    key_id: UuidV4::random().map_err(protocol_error)?,
                    base_revision: metadata.revision,
                    operation_id: UuidV4::random().map_err(protocol_error)?,
                    kind: UploadKind::PasswordChange,
                    kdf: Kdf::fixed(Salt::random().map_err(protocol_error)?),
                };
                let key =
                    Arc::new(crypto::derive_key(&password, &context.kdf).map_err(protocol_error)?);
                let snapshot =
                    crypto::encrypt_snapshot(&content, &context, &key).map_err(protocol_error)?;
                Ok::<_, BackendError>((snapshot, key))
            })
            .await
            .map_err(|_| error("crypto_worker_failed"))??;
            self.current_account(&runtime).await?;
            let old_key = runtime.key.clone();
            let old_settings = runtime.settings.clone();
            // Both scoped key entries survive an unknown result; delete the old
            // remembered key only after the password-change receipt is verified.
            self.remember(&mut runtime, &snapshot, key, remember_key)
                .await?;
            runtime.snapshot = Some(previous.clone());
            let result = self
                .upload(
                    &mut runtime,
                    snapshot,
                    captured,
                    Some(previous.key_id.as_str().into()),
                )
                .await;
            if result.is_err() {
                let epoch = runtime.settings.key_preference_epoch;
                let remember = runtime.settings.remember_key;
                runtime.key = old_key;
                runtime.settings = old_settings;
                runtime.settings.key_preference_epoch = epoch;
                runtime.settings.remember_key = remember;
                self.save_settings(&runtime).await?;
            }
            result
        }
        .await;
        self.finish(&mut runtime, &result);
        result.map(|()| self.status())
    }

    pub(crate) async fn delete_remote(
        &self,
        expected_vault_id: String,
        observed_revision: String,
        confirmed: bool,
    ) -> SyncResult<EncryptedSyncStatus> {
        if !confirmed {
            return Err(error("delete_confirmation_required"));
        }
        let observed = Revision::parse(&observed_revision).map_err(protocol_error)?;
        let expected = UuidV4::parse(&expected_vault_id).map_err(protocol_error)?;
        let mut runtime = self.0.runtime.try_lock().map_err(|_| error("busy"))?;
        self.begin();
        let result = async {
            self.connect(&mut runtime).await?;
            match self
                .reconcile_pending(
                    &mut runtime,
                    ReconcilePolicy::ConfirmedDelete {
                        vault: &expected,
                        base: observed,
                    },
                )
                .await
            {
                Ok(true) => return Ok(()),
                Ok(false) => {}
                Err(error) if error.message == "outcome_unknown" => {}
                Err(error) => return Err(error),
            }
            self.refresh_metadata(&mut runtime).await?;
            let metadata = self.metadata(&runtime)?;
            if metadata.value().revision != observed
                || metadata.value().vault_id.as_ref() != Some(&expected)
                || metadata.value().state != VaultState::Active
            {
                return Err(error("revision_conflict"));
            }
            self.retire_reviewed_pending(&mut runtime, None)
                .await
                .map_err(|failure| {
                    if failure.message == "outcome_unknown" {
                        error("delete_pending_operation")
                    } else {
                        failure
                    }
                })?;
            let metadata = self.metadata(&runtime)?;
            let connection = runtime
                .connection
                .as_ref()
                .ok_or_else(|| error("sign_in_required"))?;
            let operation = connection
                .transport
                .prepare_delete(
                    &connection.session,
                    metadata,
                    UuidV4::random().map_err(protocol_error)?,
                )
                .map_err(protocol_error)?;
            let pending = Pending {
                record: String::from_utf8(operation.to_pending_record().map_err(protocol_error)?)
                    .map_err(|_| error("invalid_response"))?,
                operation_id: operation.operation_id().as_str().into(),
                vault_id: expected_vault_id,
                key_id: None,
                local_generation: self.0.data.generation()?,
                deleted: true,
                remember_key: false,
                key_preference_epoch: runtime.settings.key_preference_epoch,
                base_revision: observed,
                old_key_id: None,
                mobile_whitelist_version: None,
            };
            self.0
                .local
                .write(&self.storage_owner(&runtime)?, "pending", pending.clone())
                .await?;
            self.update(|s| s.pending_operation_id = Some(pending.operation_id.clone()));
            self.current_account(&runtime).await?;
            let receipt = match connection
                .transport
                .submit(&connection.session, &operation)
                .await
            {
                Ok(receipt) => receipt,
                Err(e) if definite_rejection(&e) => {
                    self.discard_rejected(&runtime, &pending).await?;
                    return Err(protocol_error(e));
                }
                Err(_) => return Err(error("outcome_unknown")),
            };
            self.accept_receipt(&mut runtime, &pending, &receipt.receipt)
                .await
        }
        .await;
        self.finish(&mut runtime, &result);
        result.map(|()| self.status())
    }

    pub(crate) async fn sign_out(&self) -> SyncResult<EncryptedSyncStatus> {
        use crate::domains::MarketplaceApi;
        self.0.auto_suspended.store(true, Ordering::Release);
        self.0.cancelled.store(true, Ordering::Release);
        let mut runtime = self.0.runtime.lock().await;
        runtime.key = None;
        runtime.preview = None;
        runtime.settings.enabled = false;
        runtime.settings.remember_key = false;
        let connection = runtime.connection.take();
        // A custom-token session must never delete the marketplace's GitHub
        // credential: that identity is unrelated to this sync server and may
        // still be in active use by the unrelated plugin-marketplace feature.
        let was_custom_token = matches!(
            connection.as_ref().map(|c| &c.credential),
            Some(ConnectionCredential::CustomToken(_))
        ) || self.0.data.custom_server_origin().is_some();
        let configured_token = self.read_custom_token().await;
        let logout_result: SyncResult<()> =
            if was_custom_token || matches!(&configured_token, Ok(Some(_))) {
                async {
                    let key = Self::custom_token_key()?;
                    self.0
                        .credential_store
                        .remove(key)
                        .await
                        .map_err(|_| error("secure_storage_denied"))
                }
                .await
            } else if let Err(failure) = configured_token {
                Err(failure)
            } else {
                // OAuth logout is independent of encrypted journal/key cleanup. Always
                // attempt it; denied sync-key deletion cannot keep GitHub authorized.
                // Tombstone the Marketplace session only for an OAuth-backed sync
                // session. A custom-token sign-out must leave the unrelated GitHub
                // Marketplace session usable.
                self.0.marketplace.invalidate_authentication();
                self.0
                    .marketplace
                    .logout()
                    .await
                    .map_err(|_| error("secure_storage_denied"))
            };
        let cleanup_result = async {
            self.0.local.set_lockout(true).await?;
            self.initialize(&mut runtime).await?;
            runtime.settings.enabled = false;
            runtime.settings.remember_key = false;
            runtime.settings.key_preference_epoch = runtime
                .settings
                .key_preference_epoch
                .checked_add(1)
                .ok_or_else(|| error("recovery_required"))?;
            self.save_settings(&runtime).await?;
            self.forget_unlock_material(&runtime).await
        }
        .await;
        if let Some(Connection {
            transport,
            session,
            credential,
            ..
        }) = connection
        {
            drop(credential);
            // Local sign-out remains possible offline; the discarded session
            // also has a short server-enforced expiry.
            let _ = tokio::time::timeout(Duration::from_secs(5), transport.revoke_session(session))
                .await;
        }
        runtime.settings.enabled = false;
        runtime.settings.remember_key = false;
        runtime.metadata = None;
        runtime.snapshot = None;
        runtime.baseline = None;
        self.update(|s| {
            s.account = None;
            s.auth_state = AuthState::SignedOut;
            s.has_cloud_snapshot = None;
            s.vault_id = None;
            s.key_id = None;
            s.remote_revision = None;
            s.pending_operation_id = None;
        });
        let result = cleanup_result.and(logout_result);
        self.finish(&mut runtime, &result);
        result.map(|()| self.status())
    }

    /// Single-shot equivalent of the GitHub device-flow sign-in for a
    /// self-hosted server: there is no polling loop because the token
    /// exchange is one HTTP round trip, not an out-of-band user approval.
    /// Requires a custom token to already be saved (see `CloudSyncSection`'s
    /// save action) — this never falls back to a GitHub identity, so clicking
    /// it without a saved token fails clearly instead of silently doing the
    /// wrong thing.
    pub(crate) async fn sign_in_with_custom_token(&self) -> SyncResult<EncryptedSyncStatus> {
        let mut runtime = self.0.runtime.try_lock().map_err(|_| error("busy"))?;
        self.begin();
        let result = async {
            self.initialize(&mut runtime).await?;
            self.connect_initialized(&mut runtime, crate::net::use_system_proxy(), true)
                .await
        }
        .await;
        self.finish(&mut runtime, &result);
        result.map(|()| self.status())
    }

    pub(crate) async fn begin_sign_in(&self) -> SyncResult<EncryptedSyncSignIn> {
        use crate::domains::MarketplaceApi;
        let flow = self
            .0
            .marketplace
            .start_device_flow()
            .await
            .map_err(|_| error("sign_in_required"))?;
        if flow.verification_uri != "https://github.com/login/device" {
            return Err(error("invalid_response"));
        }
        let expires = chrono::Utc::now()
            .checked_add_signed(chrono::Duration::seconds(
                i64::try_from(flow.expires_in_secs).map_err(|_| error("invalid_response"))?,
            ))
            .ok_or_else(|| error("invalid_response"))?;
        Ok(EncryptedSyncSignIn {
            authorization_session_id: flow.flow_id,
            user_code: flow.user_code,
            verification_uri: flow.verification_uri,
            expires_at: expires.to_rfc3339(),
            interval_seconds: flow.interval_secs,
        })
    }

    async fn forget_unlock_material(&self, runtime: &Runtime) -> SyncResult<()> {
        if runtime.settings.owner_id.is_none() {
            return Ok(());
        }
        let owner = self.storage_owner(runtime)?;
        if let (Some(vault), Some(key)) = (&runtime.settings.vault_id, &runtime.settings.key_id) {
            self.0.local.forget(&owner, vault, key).await?;
        }
        // An interrupted password rotation can have two remembered keys. Lock
        // and sign-out clear both while retaining the encrypted replay record.
        if let Some(pending) = self.0.local.read::<Pending>(&owner, "pending").await? {
            for key in [pending.key_id.as_ref(), pending.old_key_id.as_ref()]
                .into_iter()
                .flatten()
            {
                self.0.local.forget(&owner, &pending.vault_id, key).await?;
            }
        }
        Ok(())
    }

    pub(crate) async fn poll_sign_in(
        &self,
        session: String,
    ) -> SyncResult<EncryptedSyncSignInResult> {
        use crate::domains::MarketplaceApi;
        use crate::domains::OAuthPollResult;
        match self
            .0
            .marketplace
            .poll_device_flow(session)
            .await
            .map_err(|_| error("sign_in_required"))?
        {
            OAuthPollResult::Authorized { .. } => {
                let (_, account) = self
                    .0
                    .marketplace
                    .sync_identity()
                    .await
                    .map_err(|_| error("sign_in_required"))?;
                Ok(EncryptedSyncSignInResult::SignedIn {
                    account: SyncAccount {
                        github_id: account.github_id.as_str().into(),
                        login: account.login,
                    },
                })
            }
            OAuthPollResult::Pending => Ok(EncryptedSyncSignInResult::Pending { slow_down: false }),
            OAuthPollResult::SlowDown => Ok(EncryptedSyncSignInResult::Pending { slow_down: true }),
            OAuthPollResult::Error { message }
                if message == "OAuth 设备码已过期，请重新发起登录" =>
            {
                Ok(EncryptedSyncSignInResult::Expired)
            }
            OAuthPollResult::Error { message }
                if message.contains("拒绝")
                    || message.contains("取消")
                    || message.to_ascii_lowercase().contains("denied")
                    || message.to_ascii_lowercase().contains("cancel") =>
            {
                Ok(EncryptedSyncSignInResult::Denied)
            }
            OAuthPollResult::Error { .. } => Err(error("sign_in_required")),
        }
    }

    pub(crate) async fn cancel_sign_in(&self, session: String) -> SyncResult<()> {
        use crate::domains::MarketplaceApi;
        self.0.marketplace.cancel_device_flow(Some(session)).await
    }

    pub(crate) async fn start(&self, spawner: Arc<dyn crate::TaskSpawner>) -> SyncResult<()> {
        if self.0.auto_started.swap(true, Ordering::AcqRel) {
            return Ok(());
        }
        {
            let mut runtime = self.0.runtime.lock().await;
            let result = self.initialize(&mut runtime).await;
            self.finish(&mut runtime, &result);
            if result.is_err() {
                self.0.auto_started.store(false, Ordering::Release);
            }
            result?;
        }
        let service = self.clone();
        spawner.spawn(Box::pin(async move {
            let mut changes = service.0.data.changes();
            // One startup trigger. Only a bounded local-busy retry may schedule
            // another attempt without a user change; no network polling timer.
            service.auto_sync(true).await;
            loop {
                let mut forced = tokio::select! {
                    changed = changes.changed() => { if changed.is_err() { break; } false },
                    _ = service.0.wake.notified() => true,
                };
                if service.0.shutdown.load(Ordering::Acquire) { break; }
                let first = Instant::now();
                let mut deadline = tokio::time::Instant::now() + Duration::from_millis(750);
                loop {
                    tokio::select! {
                        _ = tokio::time::sleep_until(deadline) => break,
                        changed = changes.changed() => {
                            if changed.is_err() { return; }
                            let elapsed = first.elapsed();
                            if elapsed >= Duration::from_secs(5) { break; }
                            deadline = tokio::time::Instant::now() + Duration::from_millis(750).min(Duration::from_secs(5) - elapsed);
                        },
                        _ = service.0.wake.notified() => { if service.0.shutdown.load(Ordering::Acquire) { return; } forced = true; },
                    }
                }
                let change = *changes.borrow_and_update();
                if forced || matches!(change.origin, crate::cloud_sync_e2ee_store::gate::ChangeOrigin::User) { service.auto_sync(false).await; }
            }
        }));
        Ok(())
    }

    async fn auto_sync(&self, startup: bool) {
        // A LocalOnly writer can overlap the debounce/capture boundary without
        // emitting another dirty generation when it finishes. Retain this
        // trigger briefly instead of losing it after SourceChanged. This budget
        // applies only to local contention, never transport/CAS/unknown results.
        let mut delays = [250, 750, 1_500, 3_000].into_iter();
        let mut retry_sequence = None;
        loop {
            let mut runtime = self.0.runtime.lock().await;
            if self.0.shutdown.load(Ordering::Acquire)
                || self.0.auto_suspended.load(Ordering::Acquire)
                || !runtime.settings.enabled
                || runtime.preview.is_some()
            {
                return;
            }
            if retry_sequence.is_some_and(|sequence| {
                self.0.cancelled.load(Ordering::Acquire)
                    || self.0.sequence.load(Ordering::Acquire) != sequence
            }) {
                return;
            }
            if runtime.key.is_none() && !(startup && runtime.settings.remember_key) {
                return;
            }
            if runtime.retry_at.is_some_and(|at| at > Instant::now()) {
                return;
            }
            self.begin();
            let result = self.run_once(&mut runtime).await;
            let local_busy = result.as_ref().err().is_some_and(|failure| {
                failure.code == crate::BackendErrorCode::Busy
                    && matches!(
                        failure.message.as_str(),
                        "sync_documents_source_changed" | "runtime_busy"
                    )
            });
            self.finish(&mut runtime, &result);
            let completed_sequence = self.0.sequence.load(Ordering::Acquire);
            // Pause/lock/manual work must be able to acquire the runtime during
            // the delay. Every retry revalidates the current service state.
            drop(runtime);
            #[cfg(test)]
            self.0.runtime_release_count.fetch_add(1, Ordering::Release);
            if !local_busy || self.0.cancelled.load(Ordering::Acquire) {
                return;
            }
            let Some(delay) = delays.next() else {
                return;
            };
            // A later manual operation owns its own outcome. In particular an
            // old local retry must never reconcile that operation's unknown PUT.
            retry_sequence = Some(completed_sequence);
            tokio::time::sleep(Duration::from_millis(delay)).await;
        }
    }

    pub(crate) async fn shutdown(&self) {
        self.0.shutdown.store(true, Ordering::Release);
        self.0.cancelled.store(true, Ordering::Release);
        self.0.wake.notify_waiters();
        let mut runtime = self.0.runtime.lock().await;
        runtime.key = None;
        runtime.preview = None;
        runtime.connection = None;
    }

    async fn discard_rejected(&self, runtime: &Runtime, pending: &Pending) -> SyncResult<()> {
        let owner = self.storage_owner(runtime)?;
        self.0.local.remove(&owner, "pending").await?;
        let _ = self
            .0
            .local
            .remove(&owner, &format!("proposal:{}", pending.operation_id))
            .await;
        self.update(|status| status.pending_operation_id = None);
        Ok(())
    }

    async fn reconcile_for_review(&self, runtime: &mut Runtime) -> SyncResult<()> {
        match self.reconcile(runtime).await {
            Err(e) if e.message == "outcome_unknown" => Ok(()),
            result => result,
        }
    }

    async fn reviewable_pending(&self, runtime: &Runtime) -> SyncResult<Option<Pending>> {
        let pending: Option<Pending> = self
            .0
            .local
            .read(&self.storage_owner(runtime)?, "pending")
            .await?;
        if let Some(pending) = &pending {
            // Once a newer head is observed, the original If-Match can no
            // longer commit. Until then, only exact replay is safe.
            if self.metadata(runtime)?.value().revision <= pending.base_revision {
                return Err(error("outcome_unknown"));
            }
        }
        Ok(pending)
    }

    async fn retire_reviewed_pending(
        &self,
        runtime: &mut Runtime,
        expected_id: Option<&str>,
    ) -> SyncResult<()> {
        let pending = self.reviewable_pending(runtime).await?;
        if expected_id.is_some() && pending.as_ref().map(|p| p.operation_id.as_str()) != expected_id
        {
            return Err(error("stale_preview"));
        }
        if let Some(pending) = pending {
            self.current_account(runtime).await?;
            let head = self.metadata(runtime)?.value();
            for key_id in [pending.key_id.as_ref(), pending.old_key_id.as_ref()]
                .into_iter()
                .flatten()
            {
                let active = head.vault_id.as_ref().map(UuidV4::as_str)
                    == Some(pending.vault_id.as_str())
                    && head.key_id.as_ref().map(UuidV4::as_str) == Some(key_id.as_str());
                if !active {
                    self.0
                        .local
                        .forget(&self.storage_owner(runtime)?, &pending.vault_id, key_id)
                        .await?;
                }
            }
            // Explicit restore/create/delete supersedes the old CAS only after
            // review. Preserve the uncertain operation as protected evidence;
            // never mislabel it failed or committed without its receipt.
            self.0
                .local
                .write(
                    &self.storage_owner(runtime)?,
                    &format!("reviewed-uncertain:{}", pending.operation_id),
                    pending.clone(),
                )
                .await?;
            self.0
                .local
                .remove(&self.storage_owner(runtime)?, "pending")
                .await?;
            self.update(|status| status.pending_operation_id = None);
        }
        Ok(())
    }

    pub(crate) async fn ui_preferences(&self) -> SyncResult<Option<crate::CloudSyncUiPreferences>> {
        Ok(self.ui_preferences_snapshot().await?.preferences)
    }

    pub(crate) async fn ui_preferences_snapshot(
        &self,
    ) -> SyncResult<EncryptedUiPreferencesSnapshot> {
        let Some(envelope) = self.0.local.read_ui().await? else {
            return Ok(EncryptedUiPreferencesSnapshot {
                preferences: None,
                revision: None,
            });
        };
        let preferences = serde_json::from_value(serde_json::json!({ "locale": envelope.value.expose().get("locale"), "fontScale": envelope.value.expose().get("fontScale") }))
            .map_err(|_| error("recovery_required"))?;
        Ok(EncryptedUiPreferencesSnapshot {
            preferences: Some(preferences),
            revision: Some(envelope.revision),
        })
    }

    fn emit_restored(&self, scope: &SyncScope, applied: &ExportedDocuments) {
        let ui_preferences = if self.0.config.mobile_product_whitelist {
            BTreeMap::new()
        } else {
            applied
                .documents
                .documents()
                .documents
                .iter()
                .filter(|d| d.kind == DocumentKind::UiPreferences)
                .filter_map(|d| d.value.as_str().map(|v| (d.id.clone(), v.to_owned())))
                .collect()
        };
        self.0.events.publish(
            None,
            BackendEventKind::CloudSyncRestoreCompleted(EncryptedSyncRestoreEvent {
                sequence: self
                    .0
                    .sequence
                    .fetch_add(1, Ordering::AcqRel)
                    .saturating_add(1)
                    .to_string(),
                service_origin: scope.service_origin.clone(),
                account_id: scope.owner_github_id.clone(),
                vault_id: scope.vault_id.clone(),
                task_id: self.status().task_id,
                local_generation: applied.generation.as_str().into(),
                ui_preferences,
            }),
        );
    }

    fn mobile_whitelist_version(&self) -> Option<u8> {
        self.0
            .config
            .mobile_product_whitelist
            .then_some(documents::mobile_whitelist::MOBILE_WHITELIST_VERSION)
    }

    fn accepts_baseline(&self, baseline: &Baseline) -> bool {
        !self.0.config.mobile_product_whitelist
            || baseline.mobile_whitelist_version == self.mobile_whitelist_version()
    }

    fn sync_documents_at(
        &self,
        set: DocumentSet,
        revision: Revision,
    ) -> SyncResult<ValidatedSyncDocuments> {
        if self.0.config.mobile_product_whitelist {
            documents::mobile_whitelist::project_mobile_whitelist(set, revision)
                .map_err(document_error)
        } else {
            strip_history_documents(set, revision)
        }
    }

    fn diff_documents(
        &self,
        baseline: Option<&ValidatedSyncDocuments>,
        local: &ValidatedSyncDocuments,
        remote: &ValidatedSyncDocuments,
    ) -> documents::DocumentResult<documents::MergePreview> {
        if self.0.config.mobile_product_whitelist {
            documents::mobile_whitelist::diff_mobile_documents(baseline, local, remote)
        } else {
            documents::diff_sync_documents(baseline, local, remote)
        }
    }

    fn baseline_for_remote(
        &self,
        runtime: &Runtime,
        remote_sync: &ValidatedSyncDocuments,
    ) -> SyncResult<Option<ValidatedSyncDocuments>> {
        let baseline = self.baseline_documents(runtime)?;
        if self.0.config.mobile_product_whitelist {
            documents::mobile_whitelist::normalize_baseline_for_remote(baseline, remote_sync)
                .map_err(document_error)
        } else {
            Ok(baseline)
        }
    }

    fn prepare_local_restore(
        &self,
        desired_sync: &ValidatedSyncDocuments,
        local_raw: &DocumentSet,
        revision: Revision,
    ) -> SyncResult<ValidatedSyncDocuments> {
        if self.0.config.mobile_product_whitelist {
            documents::mobile_whitelist::overlay_local_settings_for_restore(
                desired_sync,
                local_raw,
            )
            .map_err(document_error)
        } else {
            attach_local_history(desired_sync.documents().clone(), local_raw, revision)
        }
    }

    fn reconcile_upload_style_references(
        &self,
        scoped: &ValidatedSyncDocuments,
        remote_full: &ValidatedSyncDocuments,
    ) -> SyncResult<ValidatedSyncDocuments> {
        if !self.0.config.mobile_product_whitelist {
            return Ok(scoped.clone());
        }
        let upload = self.prepare_upload(scoped, remote_full.documents())?;
        self.sync_documents_at(upload.documents().clone(), upload.observed_revision())
    }

    fn prepare_upload(
        &self,
        scoped: &ValidatedSyncDocuments,
        remote_full: &DocumentSet,
    ) -> SyncResult<ValidatedSyncDocuments> {
        if self.0.config.mobile_product_whitelist {
            documents::mobile_whitelist::overlay_desktop_passthrough_for_upload(scoped, remote_full)
                .map_err(document_error)
        } else {
            Ok(scoped.clone())
        }
    }

    async fn export_local(&self, scope: SyncScope) -> SyncResult<ExportedDocuments> {
        let captured = self.0.data.export(scope.clone()).await?;
        if captured.materialized_preferences {
            self.emit_restored(&scope, &captured);
        }
        Ok(captured)
    }
}

fn wire_name(value: &impl Serialize) -> String {
    serde_json::to_value(value)
        .ok()
        .and_then(|v| v.as_str().map(str::to_owned))
        .unwrap_or_else(|| "unknown".into())
}

fn strip_history_set(mut set: DocumentSet) -> DocumentSet {
    set.documents.retain(|doc| doc.kind != DocumentKind::History);
    set.tombstones
        .retain(|mark| mark.kind != DocumentKind::History);
    set
}

fn strip_history_documents(
    set: DocumentSet,
    revision: Revision,
) -> SyncResult<ValidatedSyncDocuments> {
    documents::validate_sync_documents(strip_history_set(set), revision).map_err(document_error)
}

fn attach_local_history(
    mut desired: DocumentSet,
    local: &DocumentSet,
    revision: Revision,
) -> SyncResult<ValidatedSyncDocuments> {
    desired
        .documents
        .retain(|doc| doc.kind != DocumentKind::History);
    desired
        .tombstones
        .retain(|mark| mark.kind != DocumentKind::History);
    desired.documents.extend(
        local
            .documents
            .iter()
            .filter(|doc| doc.kind == DocumentKind::History)
            .cloned(),
    );
    desired.tombstones.extend(
        local
            .tombstones
            .iter()
            .filter(|mark| mark.kind == DocumentKind::History)
            .cloned(),
    );
    documents::validate_sync_documents(desired, revision).map_err(document_error)
}

fn build_keep_local_upload(
    local_sync: &ValidatedSyncDocuments,
    remote_sync: &ValidatedSyncDocuments,
    local_device_id: &str,
) -> SyncResult<ValidatedSyncDocuments> {
    let mut set = local_sync.documents().clone();
    // Preserve other platforms'/devices' own hotkeys and device profiles when this device
    // wins a conflict so macOS/Windows/Linux/mobile keybindings never overwrite one another.
    for doc in &remote_sync.documents().documents {
        if doc.kind == DocumentKind::DeviceProfile
            && doc.id != local_device_id
            && !set
                .documents
                .iter()
                .any(|existing| existing.kind == DocumentKind::DeviceProfile && existing.id == doc.id)
        {
            set.documents.push(doc.clone());
        }
    }
    let deleted_at = chrono::Utc::now().to_rfc3339();
    documents::record_missing_tombstones(set, remote_sync, &deleted_at).map_err(document_error)
}

fn recommended_restore_mode(
    local_updated_at: Option<&str>,
    remote_updated_at: Option<&str>,
) -> RestoreMode {
    let parse = |raw: Option<&str>| {
        raw.and_then(|value| chrono::DateTime::parse_from_rfc3339(value).ok())
            .map(|dt| dt.with_timezone(&chrono::Utc))
    };
    match (parse(local_updated_at), parse(remote_updated_at)) {
        (Some(local), Some(remote)) if local > remote => RestoreMode::KeepLocal,
        _ => RestoreMode::Replace,
    }
}

fn same_documents(left: &DocumentSet, right: &DocumentSet) -> bool {
    // Device/time metadata describes an export, not a user edit.
    left.documents == right.documents && left.tombstones == right.tombstones
}

fn style_review_label(kind: DocumentKind, value: &serde_json::Value) -> Option<String> {
    if kind != DocumentKind::StylePacks { return None; }
    let name = value.pointer("/pack/name")?.as_str()?;
    let name: String = name.chars().filter(|c| !c.is_control()).take(100).collect();
    let name = name.trim();
    (!name.is_empty()).then(|| name.to_string())
}

#[cfg(test)]
mod conflict_labels_tests {
    use super::*;
    #[test]
    fn review_only_exposes_bounded_style_names_not_document_contents() {
        let value = serde_json::json!({ "pack": { "name": "My Style", "prompt": "PRIVATE PROMPT" }, "apiKey": "PRIVATE KEY", "icon": "PRIVATE ICON" });
        assert_eq!(style_review_label(DocumentKind::StylePacks, &value).as_deref(), Some("My Style"));
        assert!(style_review_label(DocumentKind::Channels, &value).is_none());
        assert!(style_review_label(DocumentKind::History, &value).is_none());
        let long = serde_json::json!({"pack": {"name": format!("\\n{}", "中".repeat(200))}});
        assert_eq!(style_review_label(DocumentKind::StylePacks, &long).unwrap().chars().count(), 100);
    }
}

fn definite_rejection(error: &crate::cloud_sync_e2ee_protocol::Error) -> bool {
    // Only for the first submit of a freshly generated operation ID. A retry of
    // an older unknown request cannot use a CAS rejection as proof of failure.
    matches!(
        error,
        crate::cloud_sync_e2ee_protocol::Error::Api {
            status: 400..=499,
            ..
        }
    )
}

#[cfg(test)]
mod sync_policy_tests {
    use super::*;
    use crate::cloud_sync_e2ee_protocol::types::LogicalDocument;
    use serde_json::json;

    fn sample_device(id: &str, os: &str) -> SourceDevice {
        SourceDevice {
            id: id.into(),
            os: os.into(),
            arch: "aarch64".into(),
            app_version: "2.0.3-Beta.4".into(),
        }
    }

    fn device_profile_doc(device: &SourceDevice, hotkey_key: &str) -> LogicalDocument {
        LogicalDocument {
            id: device.id.clone(),
            kind: DocumentKind::DeviceProfile,
            schema_version: 1,
            value: json!({
                "device": device,
                "preferences": { "hotkey": { "key": hotkey_key } },
                "channels": [],
                "providerCredentials": [],
                "windowPositions": []
            }),
        }
    }

    #[test]
    fn recommended_mode_prefers_latest_modified_side() {
        assert_eq!(
            recommended_restore_mode(
                Some("2026-11-30T16:45:00Z"),
                Some("2026-11-30T16:30:00Z"),
            ),
            RestoreMode::KeepLocal
        );
        assert_eq!(
            recommended_restore_mode(
                Some("2026-11-30T16:20:00Z"),
                Some("2026-11-30T16:30:00Z"),
            ),
            RestoreMode::Replace
        );
        assert_eq!(
            recommended_restore_mode(None, Some("2026-11-30T16:30:00Z")),
            RestoreMode::Replace
        );
    }

    #[test]
    fn keep_local_upload_strips_history_and_preserves_other_platform_device_profile() {
        let mac = sample_device("11111111-1111-4111-8111-111111111111", "macos");
        let win = sample_device("22222222-2222-4222-8222-222222222222", "windows");
        let rev = Revision::parse("5").unwrap();

        let local_raw = DocumentSet {
            schema_version: 1,
            exported_at: "2026-11-30T16:45:00Z".into(),
            source_device: mac.clone(),
            documents: vec![
                LogicalDocument {
                    id: "defaultMode".into(),
                    kind: DocumentKind::Preferences,
                    schema_version: 1,
                    value: json!("formal"),
                },
                LogicalDocument {
                    id: "33333333-3333-4333-8333-333333333333".into(),
                    kind: DocumentKind::History,
                    schema_version: 1,
                    value: json!({
                        "id": "33333333-3333-4333-8333-333333333333",
                        "createdAt": "2026-11-30T16:40:00Z",
                        "rawTranscript": "local only",
                        "finalText": "local only",
                        "mode": "raw",
                        "insertStatus": "inserted",
                        "hasAudioRecording": false,
                        "sortIndex": 0
                    }),
                },
                device_profile_doc(&mac, "Fn"),
            ],
            tombstones: vec![],
        };
        let remote_raw = DocumentSet {
            schema_version: 1,
            exported_at: "2026-11-30T16:30:00Z".into(),
            source_device: win.clone(),
            documents: vec![
                LogicalDocument {
                    id: "defaultMode".into(),
                    kind: DocumentKind::Preferences,
                    schema_version: 1,
                    value: json!("light"),
                },
                device_profile_doc(&win, "RightAlt"),
            ],
            tombstones: vec![],
        };

        let local_sync = strip_history_documents(local_raw.clone(), rev).unwrap();
        let remote_sync = strip_history_documents(remote_raw, rev).unwrap();
        assert!(!local_sync
            .documents()
            .documents
            .iter()
            .any(|d| d.kind == DocumentKind::History));

        let upload = build_keep_local_upload(&local_sync, &remote_sync, &mac.id).unwrap();
        let docs = &upload.documents().documents;
        assert!(docs
            .iter()
            .any(|d| d.kind == DocumentKind::Preferences && d.id == "defaultMode" && d.value == json!("formal")));
        assert!(docs
            .iter()
            .any(|d| d.kind == DocumentKind::DeviceProfile && d.id == mac.id));
        assert!(docs
            .iter()
            .any(|d| d.kind == DocumentKind::DeviceProfile && d.id == win.id));
        assert!(!docs.iter().any(|d| d.kind == DocumentKind::History));

        let restored = attach_local_history(remote_sync.documents().clone(), &local_raw, rev).unwrap();
        assert_eq!(
            restored
                .documents()
                .documents
                .iter()
                .filter(|d| d.kind == DocumentKind::History)
                .count(),
            1
        );
    }
}
