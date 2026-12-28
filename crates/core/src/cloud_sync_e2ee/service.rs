//! Coordination state and shared document scope for encrypted sync.

mod access;
mod commit;
mod external;
mod replication;
mod review;
mod setup_prompt;
mod vault;

use std::{
    collections::BTreeMap,
    sync::{
        atomic::{AtomicBool, AtomicU64, Ordering},
        Arc, Mutex,
    },
    time::{Duration, Instant},
};

use futures_util::future::BoxFuture;
use openless_sync_client::{
    crypto::{self, DerivedKey, EncryptContext, NormalizedPassword},
    transport::{
        canonical_origin, Metadata, MetadataResult, OperationStatus, ProxyPolicy, SyncSession,
        Transport,
    },
    types::*,
};
use serde::{Deserialize, Serialize};

use crate::cloud_sync_e2ee_documents::{
    self as documents, ExportedDocuments, RestoreContext, SyncScope, ValidatedSyncDocuments,
};
use crate::credentials::{CredentialKey, CredentialNamespace, CLOUD_SYNC_CUSTOM_TOKEN_ACCOUNT};
use crate::events::{BackendEventKind, BackendEventPublisher};
use crate::{BackendError, CredentialStore, SecretValue};

use super::{
    document_error,
    dto::*,
    error,
    local::{ClientSettings, LocalStorage},
    protocol_error, SyncResult,
};

/// Authorize the same numeric GitHub identity as the host without exposing
/// marketplace commands or provider tokens to the UI.
pub(crate) trait GithubIdentity: Send + Sync {
    fn current_token(&self) -> BoxFuture<'_, SyncResult<SecretValue>>;
    fn verified_session(&self) -> BoxFuture<'_, SyncResult<(SecretValue, Account)>>;
    fn begin(&self) -> BoxFuture<'_, SyncResult<EncryptedSyncSignIn>>;
    fn poll(&self, session: String) -> BoxFuture<'_, SyncResult<EncryptedSyncSignInResult>>;
    fn cancel(&self, session: String) -> BoxFuture<'_, SyncResult<()>>;
    fn sign_out(&self) -> BoxFuture<'_, SyncResult<()>>;
}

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
    /// The caller must verify that its baseline immediately precedes this generation.
    fn user_commit_ms(&self, _generation: Revision) -> Option<i64> {
        None
    }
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

struct PreviewState {
    public: RestorePreview,
    remote: ValidatedSyncDocuments,
    remote_full: ValidatedSyncDocuments,
    local: ExportedDocuments,
    baseline: Option<ValidatedSyncDocuments>,
    vault_id: String,
    key_id: String,
}

#[derive(Default)]
struct Runtime {
    external: Option<external::Target>,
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
    objects: super::objects::OpenTarget,
    external_status: Mutex<ExternalSyncStatus>,
    config: SyncServiceConfig,
    github: Arc<dyn GithubIdentity>,
    data: Arc<dyn SyncServiceData>,
    local: LocalStorage,
    credential_store: Arc<dyn CredentialStore>,
    events: BackendEventPublisher,
    runtime: tokio::sync::Mutex<Runtime>,
    status: Mutex<EncryptedSyncStatus>,
    cancelled: Arc<AtomicBool>,
    worker: tokio::sync::Mutex<Option<tokio::sync::oneshot::Receiver<()>>>,
    shutdown_signal: tokio::sync::Notify,
    shutdown: AtomicBool,
    auto_suspended: AtomicBool,
    quarantined: AtomicBool,
    #[cfg(test)]
    external_idle: tokio::sync::Notify,
    #[cfg(test)]
    before_download: std::sync::OnceLock<(tokio::sync::Notify, tokio::sync::Notify)>,
    #[cfg(test)]
    external_timing: std::sync::OnceLock<(Duration, Duration)>,
    sequence: AtomicU64,
    wake: tokio::sync::Notify,
    external_foreground: tokio::sync::Notify,
    external_stops: AtomicU64,
    external_schedule: tokio::sync::Notify,
    #[cfg(test)]
    runtime_release_count: AtomicU64,
}

#[derive(Clone)]
pub(crate) struct EncryptedSyncService(Arc<Shared>);

impl EncryptedSyncService {
    pub(super) fn new(
        config: SyncServiceConfig,
        objects: super::objects::OpenTarget,
        github: Arc<dyn GithubIdentity>,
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
            objects,
            external_status: Mutex::default(),
            config,
            github,
            data,
            local,
            credential_store,
            events,
            runtime: tokio::sync::Mutex::default(),
            status: Mutex::new(status),
            cancelled: Arc::new(AtomicBool::new(false)),
            worker: tokio::sync::Mutex::default(),
            shutdown_signal: tokio::sync::Notify::new(),
            shutdown: AtomicBool::new(false),
            auto_suspended: AtomicBool::new(false),
            quarantined: AtomicBool::new(false),
            #[cfg(test)]
            external_idle: tokio::sync::Notify::new(),
            #[cfg(test)]
            before_download: std::sync::OnceLock::new(),
            #[cfg(test)]
            external_timing: std::sync::OnceLock::new(),
            sequence: AtomicU64::new(0),
            wake: tokio::sync::Notify::new(),
            external_foreground: tokio::sync::Notify::new(),
            external_stops: AtomicU64::new(0),
            external_schedule: tokio::sync::Notify::new(),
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
        let expired = failure.as_ref().is_some_and(|failure| {
            matches!(
                failure.code.as_str(),
                "sign_in_required" | "account_changed"
            )
        });
        if expired {
            runtime.connection = None;
            runtime.key = None;
            runtime.preview = None;
            runtime.baseline = None;
            runtime.snapshot = None;
            runtime.metadata = None;
        }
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
                        s.account = None;
                        s.has_cloud_snapshot = None;
                        s.vault_id = None;
                        s.key_id = None;
                        s.remote_revision = None;
                        s.pending_operation_id = None;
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
        self.initialize_client(runtime).await
    }

    async fn initialize_client(&self, runtime: &mut Runtime) -> SyncResult<()> {
        self.recover_configuration().await?;
        self.load_client_state(runtime).await
    }

    // Reading device settings never applies a restore or rolls back an auth change.
    // This remains available to sign-out even when document recovery is fenced.
    async fn load_client_state(&self, runtime: &mut Runtime) -> SyncResult<()> {
        if runtime.initialized {
            return Ok(());
        }
        if self.0.local.initialized()? {
            runtime.settings = self.0.local.read_client().await?;
        }
        if self.0.local.locked_out().await? {
            runtime.settings.remember_key = false;
            runtime.key = None;
            runtime.preview = None;
        }
        if self.0.local.sign_out_pending().await? {
            self.finish_device_sign_out(runtime).await?;
        }
        self.load_external(runtime).await?;
        runtime.initialized = true;
        Ok(())
    }

    async fn save_settings(&self, runtime: &Runtime) -> SyncResult<()> {
        self.0
            .local
            .write("device", "client", runtime.settings.clone())
            .await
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
            runtime
                .settings
                .auth_mode
                .ok_or_else(|| error("sign_in_required"))?,
            self.owner(runtime)?,
        )
    }

    /// A repaired local image needs a new merge base under every account.
    /// The stable account namespace still owns the key and monotonic revision.
    fn image_owner(&self, runtime: &Runtime) -> SyncResult<String> {
        let account = self.storage_owner(runtime)?;
        Ok(match runtime.settings.local_image_epoch {
            0 => account,
            epoch => format!("{account}:image-{epoch}"),
        })
    }

    fn unlocked(&self, runtime: &Runtime) -> SyncResult<Arc<DerivedKey>> {
        runtime.key.clone().ok_or_else(|| error("unlock_required"))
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

    async fn require_consent(&self, runtime: &mut Runtime) -> SyncResult<()> {
        self.initialize(runtime).await?;
        if runtime.settings.consent_version.as_deref() != Some(CONSENT_VERSION) {
            return Err(error("consent_required"));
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
            documents::validate_sync_documents(set, revision).map_err(document_error)
        }
    }

    fn prepare_local_restore(
        &self,
        desired_sync: &ValidatedSyncDocuments,
        local_raw: &DocumentSet,
        revision: Revision,
    ) -> SyncResult<ValidatedSyncDocuments> {
        if self.0.config.mobile_product_whitelist {
            documents::mobile_whitelist::overlay_local_settings_for_restore(desired_sync, local_raw)
                .map_err(document_error)
        } else {
            documents::validate_sync_documents(desired_sync.documents().clone(), revision)
                .map_err(document_error)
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

fn same_documents(left: &DocumentSet, right: &DocumentSet) -> bool {
    // Device/time metadata describes an export, not a user edit.
    left.documents == right.documents && left.tombstones == right.tombstones
}
