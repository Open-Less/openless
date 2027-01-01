mod restore;
mod sync;
mod transactions;
use std::path::{Path, PathBuf};
use std::sync::{Arc, Mutex};
use std::time::Duration;
#[cfg(target_os = "linux")]
use std::time::Instant;
use transactions::{Wallet, WalletKey};
use crate::secret_backend::ProtectedAccount;
#[cfg(target_os = "linux")]
pub(crate) mod worker;
#[cfg(target_os = "linux")]
static SANDBOX: worker::Worker<()> = worker::Worker::new("openless-sandbox-wallet");

use futures_util::future::BoxFuture;
use openless_core::credentials::{
    ASR_API_KEY_ACCOUNT, ASR_ENDPOINT_ACCOUNT, ASR_MODEL_ACCOUNT, LLM_API_KEY_ACCOUNT,
    LLM_ENDPOINT_ACCOUNT, LLM_MODEL_ACCOUNT, OMNI_API_KEY_ACCOUNT, OMNI_ENDPOINT_ACCOUNT,
    OMNI_MODEL_ACCOUNT, TENCENT_CLOUD_APP_ID_ACCOUNT, TENCENT_CLOUD_SECRET_ID_ACCOUNT,
    TENCENT_CLOUD_SECRET_KEY_ACCOUNT, VOLCENGINE_ACCESS_KEY_ACCOUNT, VOLCENGINE_API_KEY_ACCOUNT,
    VOLCENGINE_APP_KEY_ACCOUNT, VOLCENGINE_AUTH_MODE_ACCOUNT, VOLCENGINE_RESOURCE_ID_ACCOUNT,
    XFYUN_API_KEY_ACCOUNT, XFYUN_APP_ID_ACCOUNT,
};
#[cfg(any(target_os = "linux", test))]
use openless_core::credentials_legacy::LegacyCredentials;
use openless_core::{
    BackendError, BackendErrorCode, ChannelKind, ChannelMutation, ChannelMutationResult,
    ChannelSummary, CredentialKey, CredentialMetadata, CredentialNamespace, CredentialStore,
    CredentialsStatus, ProviderSlot, SecretValue, UserPreferences,
};
use serde::{Deserialize, Serialize};

const METADATA_VERSION: u32 = 2;
#[cfg(target_os = "linux")]
pub(crate) const KEYRING_SERVICE: &str = env!("OPENLESS_BUILD_BUNDLE_ID");

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
struct StoredOmniChannel {
    id: String,
    provider_type: String,
    name: String,
    enabled: bool,
    order: u32,
}

#[derive(Debug, Clone, Default, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
struct PersistedCredentialMetadata {
    version: u32,
    #[serde(default)]
    channel_configuration:
        std::collections::BTreeMap<String, std::collections::BTreeMap<String, String>>,
    #[serde(default)]
    omni_channels: Vec<StoredOmniChannel>,
    #[serde(default)]
    metadata: CredentialMetadata,
    #[serde(default)]
    keys: Vec<CredentialKey>,
    // Absent on v1. Only provider-scoped accounts participate in a restore.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    provider_generation: Option<uuid::Uuid>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    inactive: Option<restore::Inactive>,
    // A durable intent contains only the credential identity. The secret
    // never leaves the wallet, even during recovery from an interrupted write.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    uncertain_keys: Vec<transactions::Pending>,
    #[serde(default)]
    legacy_migrated: bool,
    #[serde(default, skip_serializing_if = "std::ops::Not::not")]
    legacy_wallet: bool,
}

#[derive(Clone)]
pub struct LinuxCredentialStore {
    siwc: Arc<openless_core::siwc::SiwcService>,
    metadata_path: PathBuf,
    secrets: crate::secret_backend::SecretBackend,
    // Readers only lock a published snapshot. Never hold this while contacting
    // the system wallet or fsyncing a file.
    state: Arc<Mutex<Arc<PersistedCredentialMetadata>>>,
    access: Arc<parking_lot::RwLock<()>>,
    wallet_writer: Arc<parking_lot::Mutex<()>>,
    sync_gate: Arc<sync::SyncGateSlot>,
}

// Metadata is locked only for the local file commit. Secret Service round
// trips run outside this lock, including batch imports and exports.
const ACCESS_WAIT: Duration = Duration::from_millis(500);

fn busy() -> BackendError {
    BackendError::new(
        BackendErrorCode::Busy,
        "Credentials are being updated. Try again shortly.",
    )
    .retryable(true)
}

impl LinuxCredentialStore {
    pub fn open(data_dir: &Path) -> Result<Self, BackendError> {
        Self::open_with_task_spawner(data_dir, Arc::new(openless_core::TokioTaskSpawner))
    }

    pub(crate) fn open_with_task_spawner(
        data_dir: &Path,
        task_spawner: Arc<dyn openless_core::TaskSpawner>,
    ) -> Result<Self, BackendError> {
        if data_dir.as_os_str().is_empty() {
            return Err(BackendError::new(
                BackendErrorCode::InvalidArgument,
                "Linux credential metadata directory must not be empty",
            ));
        }
        let metadata_path = data_dir.join("credential-metadata.json");
        let state = read_metadata(&metadata_path)?;
        Ok(Self {
            siwc: crate::siwc::service(data_dir.to_path_buf(), task_spawner),
            metadata_path,
            secrets: crate::secret_backend::SecretBackend::open(data_dir),
            state: Arc::new(Mutex::new(Arc::new(state))),
            access: Arc::default(),
            wallet_writer: Arc::default(),
            sync_gate: Arc::new(sync::SyncGateSlot::new()),
        })
    }

    pub(crate) fn set_active_provider_immediate(
        &self,
        slot: ProviderSlot,
        provider_id: &str,
    ) -> Result<(), BackendError> {
        let provider_id = provider_id.trim().to_string();
        if provider_id.is_empty() {
            return Err(BackendError::new(
                BackendErrorCode::InvalidArgument,
                "active provider id must not be blank",
            ));
        }
        let mutation = sync::SyncMutation::begin(&self.sync_gate)?;
        let outcome = self.update_metadata_if_changed(|state| {
            mutation.ensure_binding_stable()?;
            let revision = state.metadata.revision();
            state
                .metadata
                .select_active_provider(slot, provider_id)?;
            let changed = state.metadata.revision() != revision;
            Ok(((), changed))
        });
        mutation.finish_changed_result(outcome, openless_core::credentials::ChangeOrigin::User)
    }

    fn mutate_channel_with(
        &self,
        mutation: ChannelMutation,
        mut remove: impl FnMut(WalletKey<'_>) -> Result<(), BackendError>,
    ) -> Result<ChannelMutationResult, BackendError> {
        use openless_core::credentials::ChangeOrigin;
        match &mutation {
            ChannelMutation::Delete { kind, id }
            | ChannelMutation::DeleteMatching {
                kind,
                target: ChannelSummary { id, .. },
            } => {
                let transaction = self.wallet_transaction()?;
                let sync_mutation = sync::SyncMutation::begin(&self.sync_gate)?;
                let state = match self.snapshot() {
                    Ok(state) => state,
                    Err(error) => return sync_mutation.finish_partial_error(error, false),
                };
                // Validate the channel before the first destructive operation.
                if let Err(error) = state
                    .metadata
                    .clone()
                    .apply_channel_mutation(mutation.clone(), |_| false)
                {
                    return sync_mutation.finish_partial_error(error, false);
                }
                let keys = state.channel_keys(namespace_for_kind(*kind), id);
                let mut any_confirmed = false;
                for key in keys {
                    if let Err(error) = transaction.apply_checked(
                        key,
                        false,
                        &sync_mutation,
                        any_confirmed,
                        |_| (),
                        &mut remove,
                    ) {
                        return sync_mutation.finish_partial_error(error, any_confirmed);
                    }
                    any_confirmed = true;
                }
                let outcome = self.update_metadata(|state| {
                    sync_mutation.binding_lost_error(any_confirmed)?;
                    state.metadata.apply_channel_mutation(mutation, |_| false)
                });
                match outcome {
                    Ok(result) => {
                        sync_mutation.commit(ChangeOrigin::User)?;
                        Ok(result)
                    }
                    Err(error) => sync_mutation.finish_partial_error(error, any_confirmed),
                }
            }
            ChannelMutation::DeleteIfBlank { kind, id } => {
                let namespace = namespace_for_kind(*kind);
                let transaction = self.wallet_transaction()?;
                let sync_mutation = sync::SyncMutation::begin(&self.sync_gate)?;
                let context_window_keys = match self.snapshot() {
                    Ok(state) => {
                        let is_unnamed = state
                            .metadata
                            .raw_channels(*kind)
                            .iter()
                            .any(|channel| channel.id == *id && channel.name.trim().is_empty());
                        let has_uncertain = state.uncertain_keys.iter().any(|entry| {
                            entry.key.namespace == namespace
                                && entry.key.provider_id.as_deref() == Some(id.as_str())
                        });
                        let has_other_keys = state.keys.iter().any(|key| {
                            key.namespace == namespace
                                && key.provider_id.as_deref() == Some(id.as_str())
                                && !is_context_window_key(key)
                        });
                        if is_unnamed && !has_uncertain && !has_other_keys {
                            state
                                .keys
                                .iter()
                                .filter(|key| {
                                    key.namespace == namespace
                                        && key.provider_id.as_deref() == Some(id.as_str())
                                        && is_context_window_key(key)
                                })
                                .cloned()
                                .collect::<Vec<_>>()
                        } else {
                            Vec::new()
                        }
                    }
                    Err(error) => return sync_mutation.finish_partial_error(error, false),
                };
                let mut any_confirmed = false;
                for key in context_window_keys {
                    if let Err(error) = transaction.apply_checked(
                        key,
                        false,
                        &sync_mutation,
                        any_confirmed,
                        |_| (),
                        &mut remove,
                    ) {
                        return sync_mutation.finish_partial_error(error, any_confirmed);
                    }
                    any_confirmed = true;
                }
                let outcome = self.update_metadata_if_changed(|state| {
                    sync_mutation.binding_lost_error(any_confirmed)?;
                    let entries = state
                        .keys
                        .iter()
                        .chain(state.uncertain_keys.iter().map(|entry| &entry.key));
                    let result = state.metadata.apply_channel_mutation(mutation, |id| {
                        entries.clone().any(|key| {
                            key.namespace == namespace && key.provider_id.as_deref() == Some(id)
                        })
                    })?;
                    let changed = !matches!(result, ChannelMutationResult::DeletedIfBlank(false));
                    Ok((result, changed))
                });
                match outcome {
                    Ok((result, changed)) => {
                        if changed || any_confirmed {
                            sync_mutation.commit(ChangeOrigin::User)?;
                        } else {
                            sync_mutation.abort_unmodified()?;
                        }
                        Ok(result)
                    }
                    Err(error) => sync_mutation.finish_partial_error(error, any_confirmed),
                }
            }
            _ => {
                // A confirmed deletion holds wallet_writer from validation through
                // secret removal and publication. Do not rebind its target in between.
                let _identity = match &mutation {
                    ChannelMutation::Rename { .. } | ChannelMutation::SetProviderType { .. } => {
                        Some(
                            self.wallet_writer
                                .try_lock_for(ACCESS_WAIT)
                                .ok_or_else(busy)?,
                        )
                    }
                    _ => None,
                };
                let kind = mutation.kind();
                let slot = sync::slot_for_kind(kind);
                let sync_mutation = sync::SyncMutation::begin(&self.sync_gate)?;
                let mut sync_changed = false;
                let outcome = self.update_metadata_if_changed(|state| {
                    sync_mutation.ensure_binding_stable()?;
                    let before_sync = sync::channel_sync_state(&state.metadata, kind);
                    let before_raw = state.metadata.raw_channels(kind).to_vec();
                    let before_active = state.metadata.active_provider(slot);
                    let result = state
                        .metadata
                        .apply_channel_mutation(mutation, |_| false)?;
                    let after_sync = sync::channel_sync_state(&state.metadata, kind);
                    let after_raw = state.metadata.raw_channels(kind);
                    let after_active = state.metadata.active_provider(slot);
                    sync_changed = before_sync != after_sync;
                    let changed = sync_changed
                        || before_raw.as_slice() != after_raw
                        || before_active != after_active;
                    Ok((result, changed))
                });
                let origin = if sync_changed {
                    ChangeOrigin::User
                } else {
                    ChangeOrigin::LocalOnly
                };
                sync_mutation.finish_changed_result(outcome, origin)
            }
        }
    }

    pub(crate) fn migrate_legacy(&self, home_dir: &Path) -> Result<(), BackendError> {
        if env!("OPENLESS_BUILD_LEGACY_DIR") != ".openless" {
            return Ok(());
        }
        #[cfg(target_os = "linux")]
        self.migrate_legacy_with(
            Some(home_dir),
            read_legacy_secret,
            read_legacy_file,
            |key| self.secrets.read_key(key),
            |key, value| self.secrets.write_key(key, Some(value)),
        )?;
        #[cfg(not(target_os = "linux"))]
        let _ = home_dir;
        Ok(())
    }

    #[cfg(any(target_os = "linux", test))]
    fn migrate_legacy_with(
        &self,
        home_dir: Option<&Path>,
        mut legacy_read: impl FnMut(&str) -> Result<Option<SecretValue>, BackendError>,
        legacy_file: impl FnOnce(&Path) -> Result<Option<SecretValue>, BackendError>,
        read: impl FnMut(WalletKey<'_>) -> Result<Option<SecretValue>, BackendError>,
        write: impl FnMut(WalletKey<'_>, &SecretValue) -> Result<(), BackendError>,
    ) -> Result<(), BackendError> {
        use openless_core::credentials_legacy::{
            decode_legacy_credentials, read_legacy_accounts, read_legacy_vault_payload,
        };
        let Some(home_dir) = home_dir else {
            return Ok(());
        };
        if self
            .state
            .lock()
            .expect("credential metadata lock poisoned")
            .legacy_migrated
        {
            return Ok(());
        }
        let source = if let Some(payload) = read_legacy_vault_payload(&mut legacy_read)? {
            Some(decode_legacy_credentials(payload.expose_secret())?)
        } else if let Some(payload) = legacy_file(home_dir)? {
            Some(decode_legacy_credentials(payload.expose_secret())?)
        } else {
            read_legacy_accounts(legacy_read)?
        };
        if let Some(source) = source {
            self.import_legacy_with(source, read, write)?;
        }
        Ok(())
    }

    #[cfg(any(target_os = "linux", test))]
    fn import_legacy_with(
        &self,
        source: LegacyCredentials,
        mut read: impl FnMut(WalletKey<'_>) -> Result<Option<SecretValue>, BackendError>,
        mut write: impl FnMut(WalletKey<'_>, &SecretValue) -> Result<(), BackendError>,
    ) -> Result<(), BackendError> {
        // Import is idempotent: a key already written before a crash is read
        // back, never overwritten. Publish only after every key is available.
        let _transaction = self.wallet_transaction()?;
        let initial = self.snapshot()?;
        if initial.legacy_migrated {
            return Ok(());
        }
        let sync_mutation = sync::SyncMutation::begin(&self.sync_gate)?;
        let mut imported_keys = Vec::new();
        for (key, value) in source.secrets {
            if initial.occupied(&key) {
                continue;
            }
            let destination = initial.wallet_key(&key);
            match read(destination) {
                Ok(None) => {
                    if let Err(error) = write(destination, &value) {
                        return sync_mutation.finish_result(
                            Err(error),
                            openless_core::credentials::ChangeOrigin::LocalOnly,
                        );
                    }
                }
                Ok(Some(_)) => {}
                Err(error) => {
                    return sync_mutation.finish_result(
                        Err(error),
                        openless_core::credentials::ChangeOrigin::LocalOnly,
                    );
                }
            }
            imported_keys.push(key);
        }
        let mut sync_changed = false;
        let outcome = self.update_metadata(|state| {
            sync_mutation.ensure_binding_stable()?;
            let before_sync = sync::full_sync_state(&state.metadata, &state.keys);
            let mut asr = state.metadata.list_channels(ChannelKind::Asr);
            let mut llm = state.metadata.list_channels(ChannelKind::Llm);
            // A channel may have been configured while we waited for the wallet.
            imported_keys.retain(|key| !state.occupied(key));
            state.keys.extend(imported_keys);
            for (kind, channels) in [(ChannelKind::Asr, &mut asr), (ChannelKind::Llm, &mut llm)] {
                for mut channel in source.metadata.list_channels(kind) {
                    if !channels.iter().any(|existing| existing.id == channel.id) {
                        channel.order = channels.len() as u32;
                        channels.push(channel);
                    }
                }
            }
            let active = |slot| {
                non_empty(state.metadata.active_provider(slot))
                    .unwrap_or_else(|| source.metadata.active_provider(slot))
            };
            state.metadata = CredentialMetadata::from_parts(
                asr,
                llm,
                active(ProviderSlot::Asr),
                active(ProviderSlot::Llm),
                active(ProviderSlot::Omni),
                state.metadata.revision().saturating_add(1),
            );
            state.legacy_migrated = true;
            sync_changed = before_sync != sync::full_sync_state(&state.metadata, &state.keys);
            Ok(())
        });
        let origin = if sync_changed {
            openless_core::credentials::ChangeOrigin::User
        } else {
            openless_core::credentials::ChangeOrigin::LocalOnly
        };
        sync_mutation.finish_result(outcome, origin)
    }

    fn export_sync_credentials_with(
        &self,
        secrets: &impl Wallet,
    ) -> Result<openless_core::credentials::SyncCredentials, BackendError> {
        let state = self.snapshot()?;
        use openless_core::credentials::{
            SyncChannel, SyncCredentialRecord, SyncCredentials, SyncNamespace,
        };
        // A missing or ambiguous local value must never be exported as
        // an empty account and propagated to the other devices.
        if state
            .uncertain_keys
            .iter()
            .any(|entry| sync_key(&entry.key))
        {
            return Err(transactions::unknown());
        }
        if self.wallet_writer.is_locked() {
            return Err(busy());
        }
        let export_account = |key: &CredentialKey| {
            let value = secrets.read_key(state.wallet_key(key));
            self.ensure_current(&state)?;
            committed_secret(value?).map(SecretValue::into_exposed)
        };
        let mut snapshot = SyncCredentials {
            channels: Vec::new(),
            credentials: Vec::new(),
        };
        for (kind, namespace, slot) in [
            (ChannelKind::Asr, SyncNamespace::Asr, ProviderSlot::Asr),
            (ChannelKind::Llm, SyncNamespace::Llm, ProviderSlot::Llm),
        ] {
            let active = state.metadata.active_provider(slot);
            for channel in state.metadata.list_channels(kind) {
                snapshot.channels.push(SyncChannel {
                    id: channel.id.clone(),
                    namespace,
                    provider_type: channel.provider_type.clone(),
                    name: channel.name.clone(),
                    enabled: channel.enabled,
                    order: channel.order,
                    active: channel.id == active,
                    configuration: state
                        .channel_configuration
                        .get(&format!("{}:{}", namespace.as_str(), channel.id))
                        .cloned()
                        .unwrap_or_default(),
                });
                let mut accounts = std::collections::BTreeMap::new();
                for key in state.keys.iter().filter(|key| {
                    key.namespace == credential_namespace(namespace)
                        && key.provider_id.as_deref() == Some(channel.id.as_str())
                }) {
                    accounts.insert(key.account.clone(), export_account(key)?);
                }
                snapshot.credentials.push(SyncCredentialRecord {
                    channel_id: channel.id.clone(),
                    namespace,
                    accounts,
                });
            }
        }
        let active_omni = state.metadata.active_provider(ProviderSlot::Omni);
        let mut omni_channels = state.omni_channels.clone();
        if omni_channels.is_empty() {
            let mut ids: Vec<String> = state
                .keys
                .iter()
                .filter(|key| key.namespace == CredentialNamespace::Omni)
                .filter_map(|key| key.provider_id.clone())
                .collect();
            if !active_omni.is_empty() {
                ids.push(active_omni.clone());
            }
            ids.sort();
            ids.dedup();
            for (order, id) in ids.into_iter().enumerate() {
                omni_channels.push(StoredOmniChannel {
                    provider_type: id.clone(),
                    name: id.clone(),
                    enabled: true,
                    order: order as u32,
                    id,
                });
            }
        }
        for channel in &omni_channels {
            snapshot.channels.push(SyncChannel {
                id: channel.id.clone(),
                namespace: SyncNamespace::Omni,
                provider_type: channel.provider_type.clone(),
                name: channel.name.clone(),
                enabled: channel.enabled,
                order: channel.order,
                active: channel.id == active_omni,
                configuration: state
                    .channel_configuration
                    .get(&format!("omni:{}", channel.id))
                    .cloned()
                    .unwrap_or_default(),
            });
            let mut accounts = std::collections::BTreeMap::new();
            for key in state.keys.iter().filter(|key| {
                key.namespace == CredentialNamespace::Omni
                    && key.provider_id.as_deref() == Some(channel.id.as_str())
            }) {
                accounts.insert(key.account.clone(), export_account(key)?);
            }
            snapshot.credentials.push(SyncCredentialRecord {
                channel_id: channel.id.clone(),
                namespace: SyncNamespace::Omni,
                accounts,
            });
        }
        self.ensure_current(&state)?;
        snapshot.validate()?;
        Ok(snapshot)
    }
}

impl CredentialStore for LinuxCredentialStore {
    fn siwc(&self) -> Option<Arc<openless_core::siwc::SiwcService>> {
        Some(self.siwc.clone())
    }

    fn bind_sync_gate(
        &self,
        gate: Arc<openless_core::credentials::SyncWriteGate>,
    ) -> Result<(), BackendError> {
        self.sync_gate.bind(gate)
    }

    fn read_sync_secret(
        &self,
        account: openless_core::credentials::SyncSecretAccount,
    ) -> BoxFuture<'static, Result<Option<SecretValue>, BackendError>> {
        let secrets = self.secrets.clone();
        blocking(move || secrets.read_protected(ProtectedAccount::Sync(&account)))
    }

    fn write_sync_secret(
        &self,
        account: openless_core::credentials::SyncSecretAccount,
        value: SecretValue,
    ) -> BoxFuture<'static, Result<(), BackendError>> {
        let secrets = self.secrets.clone();
        blocking(move || secrets.write_protected(ProtectedAccount::Sync(&account), Some(&value)))
    }

    fn remove_sync_secret(
        &self,
        account: openless_core::credentials::SyncSecretAccount,
    ) -> BoxFuture<'static, Result<(), BackendError>> {
        let secrets = self.secrets.clone();
        blocking(move || secrets.write_protected(ProtectedAccount::Sync(&account), None))
    }

    fn export_sync_credentials_readonly(
        &self,
    ) -> BoxFuture<'static, Result<openless_core::credentials::SyncCredentials, BackendError>> {
        let store = self.clone();
        blocking(move || {
            sync::with_export_guard(&store.sync_gate, || {
                store.export_sync_credentials_with(&store.secrets)
            })
        })
    }

    fn export_sync_credentials(
        &self,
        permit: &openless_core::credentials::ExclusivePermit,
    ) -> BoxFuture<'static, Result<openless_core::credentials::SyncCredentials, BackendError>> {
        if let Err(error) = self.sync_gate.require_exclusive(permit) {
            return Box::pin(async move { Err(error) });
        }
        let store = self.clone();
        let permit = permit.clone();
        blocking(move || {
            store.sync_gate.require_exclusive(&permit)?;
            store.export_sync_credentials_with(&store.secrets)
        })
    }

    fn replace_sync_credentials(
        &self,
        snapshot: openless_core::credentials::SyncCredentials,
        permit: &openless_core::credentials::ExclusivePermit,
    ) -> BoxFuture<'static, Result<(), BackendError>> {
        if let Err(error) = self.sync_gate.require_exclusive(permit) {
            return Box::pin(async move { Err(error) });
        }
        let store = self.clone();
        let permit = permit.clone();
        blocking(move || store.restore_with_permit(snapshot, &store.secrets, Some(&permit)))
    }

    fn status(
        &self,
        preferences: UserPreferences,
    ) -> BoxFuture<'static, Result<CredentialsStatus, BackendError>> {
        let store = self.clone();
        blocking(move || {
            let state = store.snapshot()?;
            let secrets = &store.secrets;
            let asr = state.metadata.selection(ProviderSlot::Asr, &preferences.active_asr_provider);
            let llm = state.metadata.selection(ProviderSlot::Llm, &preferences.active_llm_provider);
            let omni = state.metadata.selection(ProviderSlot::Omni, &preferences.active_omni_provider);
            let active_asr_provider = asr.channel_id();
            let active_llm_provider = llm.channel_id();
            let active_omni_provider = omni.channel_id();
            let has = |namespace, provider: &str, account: &str| {
                state.keys.iter().any(|key| {
                    key.namespace == namespace
                        && key.provider_id.as_deref().is_none_or(|id| id == provider)
                        && key.account == account
                })
            };
            let setting = |namespace, provider: &str, account: &str| {
                if provider.trim().is_empty() || !has(namespace, provider, account) {
                    return Ok(None);
                }
                let key = CredentialKey::new(namespace, Some(provider.to_owned()), account)?;
                secrets.read_key(state.wallet_key(&key))
            };
            let llm_endpoint = setting(
                CredentialNamespace::Llm,
                active_llm_provider,
                LLM_ENDPOINT_ACCOUNT,
            )?
            .map(SecretValue::into_exposed);
            let volcengine_auth_mode = setting(
                CredentialNamespace::Asr,
                active_asr_provider,
                VOLCENGINE_AUTH_MODE_ACCOUNT,
            )?
            .map(SecretValue::into_exposed);
            let volcengine_service = setting(
                CredentialNamespace::Asr,
                active_asr_provider,
                openless_core::credentials::VOLCENGINE_SERVICE_ACCOUNT,
            )?
            .map(SecretValue::into_exposed);
            let omni_realtime_auth_mode = setting(
                CredentialNamespace::Omni,
                active_omni_provider,
                openless_core::credentials::OMNI_REALTIME_OPTIONS_ACCOUNT,
            )?
            .map(|value| {
                openless_core::omni::realtime_options::RealtimeOptions::stored_auth_mode(
                    value.expose_secret(),
                )
            })
            .unwrap_or_default();
            let configuration = openless_core::provider_rules::CredentialConfiguration {
                asr_api_key: has(
                    CredentialNamespace::Asr,
                    active_asr_provider,
                    ASR_API_KEY_ACCOUNT,
                ),
                asr_endpoint: has(
                    CredentialNamespace::Asr,
                    active_asr_provider,
                    ASR_ENDPOINT_ACCOUNT,
                ),
                asr_model: has(
                    CredentialNamespace::Asr,
                    active_asr_provider,
                    ASR_MODEL_ACCOUNT,
                ),
                volcengine_service,
                volcengine_auth_mode,
                volcengine_app_key: has(
                    CredentialNamespace::Asr,
                    active_asr_provider,
                    VOLCENGINE_APP_KEY_ACCOUNT,
                ),
                volcengine_access_key: has(
                    CredentialNamespace::Asr,
                    active_asr_provider,
                    VOLCENGINE_ACCESS_KEY_ACCOUNT,
                ),
                volcengine_api_key: has(
                    CredentialNamespace::Asr,
                    active_asr_provider,
                    VOLCENGINE_API_KEY_ACCOUNT,
                ),
                volcengine_resource_id: has(
                    CredentialNamespace::Asr,
                    active_asr_provider,
                    VOLCENGINE_RESOURCE_ID_ACCOUNT,
                ),
                xfyun_app_id: has(
                    CredentialNamespace::Asr,
                    active_asr_provider,
                    XFYUN_APP_ID_ACCOUNT,
                ),
                xfyun_api_key: has(
                    CredentialNamespace::Asr,
                    active_asr_provider,
                    XFYUN_API_KEY_ACCOUNT,
                ),
                tencent_cloud_app_id: has(
                    CredentialNamespace::Asr,
                    active_asr_provider,
                    TENCENT_CLOUD_APP_ID_ACCOUNT,
                ),
                tencent_cloud_secret_id: has(
                    CredentialNamespace::Asr,
                    active_asr_provider,
                    TENCENT_CLOUD_SECRET_ID_ACCOUNT,
                ),
                tencent_cloud_secret_key: has(
                    CredentialNamespace::Asr,
                    active_asr_provider,
                    TENCENT_CLOUD_SECRET_KEY_ACCOUNT,
                ),
                llm_api_key: has(
                    CredentialNamespace::Llm,
                    active_llm_provider,
                    LLM_API_KEY_ACCOUNT,
                ),
                llm_endpoint: llm_endpoint
                    .as_deref()
                    .is_some_and(|value| !value.trim().is_empty()),
                llm_api_key_required: openless_core::provider_rules::api_key_required(
                    openless_core::ProviderKind::Llm,
                    llm.provider_type(),
                    llm_endpoint.as_deref(),
                ),
                llm_model: has(
                    CredentialNamespace::Llm,
                    active_llm_provider,
                    LLM_MODEL_ACCOUNT,
                ),
                codex_oauth: false,
                omni_realtime_auth_mode,
                omni_api_key: has(
                    CredentialNamespace::Omni,
                    active_omni_provider,
                    OMNI_API_KEY_ACCOUNT,
                ),
                omni_endpoint: has(
                    CredentialNamespace::Omni,
                    active_omni_provider,
                    OMNI_ENDPOINT_ACCOUNT,
                ),
                omni_model: has(
                    CredentialNamespace::Omni,
                    active_omni_provider,
                    OMNI_MODEL_ACCOUNT,
                ),
            };
            store.ensure_current(&state)?;
            Ok(openless_core::provider_rules::credentials_status(
                openless_core::shared_types::effective_pipeline_mode(
                    preferences.multimodal_pipeline_enabled,
                    preferences.pipeline_mode,
                ),
                (asr.provider_type(), &configuration),
                (llm.provider_type(), &configuration),
                (omni.provider_type(), &configuration),
                Some(false),
            ))
        })
    }

    fn read(
        &self,
        key: CredentialKey,
    ) -> BoxFuture<'static, Result<Option<SecretValue>, BackendError>> {
        let store = self.clone();
        blocking(move || store.read_with(key, |key| store.secrets.read_key(key)))
    }

    fn write(
        &self,
        key: CredentialKey,
        value: SecretValue,
    ) -> BoxFuture<'static, Result<(), BackendError>> {
        let value = (!value.expose_secret().trim().is_empty()).then_some(value);
        self.store_key(key, value)
    }

    fn remove(&self, key: CredentialKey) -> BoxFuture<'static, Result<(), BackendError>> {
        self.store_key(key, None)
    }

    fn list_channels(
        &self,
        kind: ChannelKind,
    ) -> BoxFuture<'static, Result<Vec<ChannelSummary>, BackendError>> {
        let channels = self
            .state
            .lock()
            .expect("credential metadata lock poisoned")
            .metadata
            .list_channels(kind);
        Box::pin(async move { Ok(channels) })
    }

    fn mutate_channel(
        &self,
        mutation: ChannelMutation,
    ) -> BoxFuture<'static, Result<ChannelMutationResult, BackendError>> {
        let store = self.clone();
        Box::pin(async move {
            tokio::task::spawn_blocking(move || {
                store.mutate_channel_with(mutation, |key| store.secrets.write_key(key, None))
            })
            .await
            .map_err(join_error)?
        })
    }

    fn active_provider(
        &self,
        slot: ProviderSlot,
    ) -> BoxFuture<'static, Result<String, BackendError>> {
        let provider = self
            .state
            .lock()
            .expect("credential metadata lock poisoned")
            .metadata
            .selected_provider(slot);
        Box::pin(async move { Ok(provider) })
    }

    fn set_active_provider(
        &self,
        slot: ProviderSlot,
        provider_id: String,
    ) -> BoxFuture<'static, Result<(), BackendError>> {
        let store = self.clone();
        blocking(move || store.set_active_provider_immediate(slot, &provider_id))
    }
}

fn non_empty(value: String) -> Option<String> {
    (!value.trim().is_empty()).then_some(value)
}

fn namespace_for_kind(kind: ChannelKind) -> CredentialNamespace {
    match kind {
        ChannelKind::Asr => CredentialNamespace::Asr,
        ChannelKind::Llm => CredentialNamespace::Llm,
    }
}

fn is_context_window_key(key: &CredentialKey) -> bool {
    key.namespace == CredentialNamespace::Llm
        && key.account == openless_core::llm_protocol::CONTEXT_WINDOW_ACCOUNT
}

/// An empty v2 channel list or a pending first write does not indicate
/// that a native wallet was ever selected. Preserve v1 provenance on rewrite.
pub(crate) fn requires_existing_wallet(directory: &Path) -> bool {
    read_metadata(&directory.join("credential-metadata.json")).map_or(true, |state| {
        state.legacy_wallet
            || state.legacy_migrated
            || !state.keys.is_empty()
            || state.provider_generation.is_some()
    })
}

fn read_metadata(path: &Path) -> Result<PersistedCredentialMetadata, BackendError> {
    match std::fs::read(path) {
        Ok(bytes) => {
            let mut state: PersistedCredentialMetadata =
                serde_json::from_slice(&bytes).map_err(|error| {
                    BackendError::new(
                        BackendErrorCode::Persistence,
                        format!("invalid Linux credential metadata: {error}"),
                    )
                })?;
            if state.version > METADATA_VERSION {
                return Err(BackendError::new(
                    BackendErrorCode::Persistence,
                    "Linux credential metadata is newer than this application",
                ));
            }
            state.legacy_wallet |= state.version < 2;
            state.version = METADATA_VERSION;
            Ok(state)
        }
        Err(error) if error.kind() == std::io::ErrorKind::NotFound => {
            Ok(PersistedCredentialMetadata {
                version: METADATA_VERSION,
                ..PersistedCredentialMetadata::default()
            })
        }
        Err(error) => Err(BackendError::new(
            BackendErrorCode::Persistence,
            format!("failed to read Linux credential metadata: {error}"),
        )),
    }
}

fn blocking<T: Send + 'static>(
    operation: impl FnOnce() -> Result<T, BackendError> + Send + 'static,
) -> BoxFuture<'static, Result<T, BackendError>> {
    Box::pin(async move {
        tokio::task::spawn_blocking(operation)
            .await
            .map_err(join_error)?
    })
}

fn sync_key(key: &CredentialKey) -> bool {
    key.provider_id.is_some()
        && matches!(
            key.namespace,
            CredentialNamespace::Asr | CredentialNamespace::Llm | CredentialNamespace::Omni
        )
}

fn committed_secret(value: Option<SecretValue>) -> Result<SecretValue, BackendError> {
    value.ok_or_else(|| BackendError::new(
        BackendErrorCode::Persistence,
        "A saved credential is missing from the active Secret Service vault. Restore the original wallet before editing this channel; its metadata has been retained.",
    ))
}

const VAULT_OPERATION_TIMEOUT: Duration = Duration::from_secs(8);

#[cfg(target_os = "linux")]
fn read_legacy_secret(account: &str) -> Result<Option<SecretValue>, BackendError> {
    if crate::sandbox_secret::sandboxed() {
        return Ok(None);
    }
    crate::passive_secret::read(
        openless_core::credentials_legacy::LEGACY_CREDENTIAL_SERVICE,
        account,
    )
}

#[cfg(any(target_os = "linux", test))]
fn read_legacy_file(home_dir: &Path) -> Result<Option<SecretValue>, BackendError> {
    let path = home_dir
        .join(env!("OPENLESS_BUILD_LEGACY_DIR"))
        .join("credentials.json");
    match std::fs::symlink_metadata(&path) {
        Err(error) if error.kind() == std::io::ErrorKind::NotFound => return Ok(None),
        Ok(meta) if meta.is_file() && home_dir.is_absolute()
            && path.parent().is_some_and(|dir| std::fs::symlink_metadata(dir).is_ok_and(|m| m.is_dir())) => {}
        _ => return Err(BackendError::new(BackendErrorCode::Persistence, "unsafe legacy credential source")),
    }
    match std::fs::read_to_string(path) {
        Ok(payload) => Ok(Some(SecretValue::new(payload))),
        Err(error) if error.kind() == std::io::ErrorKind::NotFound => Ok(None),
        Err(_) => Err(BackendError::new(
            BackendErrorCode::Persistence,
            "failed to read legacy credential file",
        )),
    }
}

const REMOTE_GRANT_ACCOUNT: &str = "linux.remote-desktop.restore-token.v1";

pub(crate) fn read_remote_grant() -> Result<Option<SecretValue>, BackendError> {
    read_account(KEYRING_SERVICE, REMOTE_GRANT_ACCOUNT)
}

pub(crate) fn remove_remote_grant() -> Result<(), BackendError> {
    write_account(KEYRING_SERVICE, REMOTE_GRANT_ACCOUNT, None)
}

pub(crate) fn write_remote_grant(value: SecretValue) -> Result<(), BackendError> {
    write_account(KEYRING_SERVICE, REMOTE_GRANT_ACCOUNT, Some(&value))
}

#[cfg(any(target_os = "linux", test))]
fn credential_namespace(
    namespace: openless_core::credentials::SyncNamespace,
) -> openless_core::credentials::CredentialNamespace {
    use openless_core::credentials::{CredentialNamespace, SyncNamespace};
    match namespace {
        SyncNamespace::Asr => CredentialNamespace::Asr,
        SyncNamespace::Llm => CredentialNamespace::Llm,
        SyncNamespace::Omni => CredentialNamespace::Omni,
    }
}

#[cfg(target_os = "linux")]
pub(crate) fn read_account(
    service: &str,
    account: &str,
) -> Result<Option<SecretValue>, BackendError> {
    if !crate::sandbox_secret::sandboxed() {
        return crate::passive_secret::read(service, account);
    }
    let (service, account) = (service.to_owned(), account.to_owned());
    SANDBOX.run(Instant::now() + VAULT_OPERATION_TIMEOUT, move |_, _| {
        crate::sandbox_secret::read(&service, &account)
    })
}

#[cfg(target_os = "linux")]
pub(crate) fn write_account(
    service: &str,
    account: &str,
    value: Option<&SecretValue>,
) -> Result<(), BackendError> {
    let deadline = Instant::now() + VAULT_OPERATION_TIMEOUT;
    if !crate::sandbox_secret::sandboxed() {
        return crate::passive_secret::write(service, account, value, deadline);
    }
    let (service, account) = (service.to_owned(), account.to_owned());
    let value = value.map(|value| SecretValue::new(value.expose_secret()));
    SANDBOX.run(deadline, move |_, request| {
        request.write(|| match value {
            Some(value) => crate::sandbox_secret::write(&service, &account, &value),
            None => crate::sandbox_secret::remove(&service, &account),
        })
    })
}

fn join_error(_: tokio::task::JoinError) -> BackendError {
    BackendError::new(BackendErrorCode::Internal, "Linux credential task failed.")
}

#[cfg(test)]
mod tests;

#[cfg(test)]
mod sync_credentials_roundtrip;
