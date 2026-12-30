//! iOS Keychain-backed `CredentialStore` with isolated in-memory test storage.
//!
//! All provider secrets, channel directory metadata, Omni channel metadata,
//! GitHub OAuth credentials, WebDAV secrets and local journal keys are stored inside
//! iOS Keychain generic-password items (never written to plaintext files in the
//! app data directory).

mod document;
mod storage;
mod sync;
#[cfg(test)]
mod tests;
mod vault;

use std::collections::BTreeMap;
use std::sync::{Arc, Mutex};

use futures_util::future::BoxFuture;
use openless_core::credentials::{
    ChangeOrigin, ChannelKind, ChannelMutation, ChannelMutationResult, ChannelSummary,
    CredentialKey, CredentialNamespace, CredentialStore, ExclusivePermit, ProviderSlot,
    SecretValue, SyncCredentials, SyncNamespace, SyncSecretAccount, SyncWriteGate,
};
use openless_core::errors::{BackendError, BackendErrorCode};
use openless_core::provider_rules::CredentialConfiguration;
use openless_core::shared_types::{CredentialsStatus, UserPreferences};

pub use document::OmniChannelRecord;
#[cfg(any(test, not(any(target_os = "ios", target_os = "macos"))))]
pub use storage::MemoryVaultStorage;
pub use storage::VaultStorage;

use document::{
    build_credential_configuration, cached_endpoint, channel_public_summary, compute_status,
    needs_local_asr_normalization, normalize_local_asr_channels, upsert_value,
    StoredOmniChannelRecord,
};
use sync::{
    export_sync_credentials_from_doc, read_sync_secret_blocking, remove_sync_secret_blocking,
    replace_sync_credentials_in_doc, run_gated_update, verify_exclusive_permit,
    write_sync_secret_blocking,
};
use vault::{LegacySources, VaultInner};

pub const IOS_SENSEVOICE_CHANNEL_ID: &str = "ios-sensevoice";
pub const IOS_SENSEVOICE_PROVIDER_TYPE: &str = "sherpa-onnx-local";
pub const APPLE_SPEECH_CHANNEL_ID: &str = "apple-speech";
pub const APPLE_SPEECH_PROVIDER_TYPE: &str = "apple-speech";

fn namespace_for_kind(kind: ChannelKind) -> CredentialNamespace {
    match kind {
        ChannelKind::Asr => CredentialNamespace::Asr,
        ChannelKind::Llm => CredentialNamespace::Llm,
    }
}

/// Runs potentially blocking Keychain I/O off Tokio async worker threads when
/// executing inside a Tokio runtime, while remaining executor-agnostic for
/// synchronous or non-Tokio tests.
fn run_blocking<T: Send + 'static>(
    work: impl FnOnce() -> Result<T, BackendError> + Send + 'static,
) -> BoxFuture<'static, Result<T, BackendError>> {
    Box::pin(async move {
        match tokio::runtime::Handle::try_current() {
            Ok(handle) => handle.spawn_blocking(work).await.map_err(|_| {
                BackendError::new(BackendErrorCode::Internal, "credential worker failed")
            })?,
            Err(_) => work(),
        }
    })
}

/// Fast-path snapshot read when clean; offloads dirty Keychain reload via
/// `spawn_blocking` so async workers never block on Keychain IPC.
fn read_async<T: Send + 'static>(
    vault: Arc<VaultInner>,
    read: impl FnOnce(&document::VaultDocument) -> T + Send + 'static,
) -> BoxFuture<'static, Result<T, BackendError>> {
    if let Some(snapshot) = vault.clean_snapshot() {
        return Box::pin(async move { Ok(read(&snapshot)) });
    }
    run_blocking(move || vault.read_document_checked(read))
}

pub struct IosCredentialStore {
    vault: Arc<VaultInner>,
    sync_gate: Mutex<Option<Arc<SyncWriteGate>>>,
}

impl IosCredentialStore {
    #[cfg(all(any(target_os = "ios", target_os = "macos"), not(test)))]
    pub fn open_keychain(developer_mode: bool) -> Result<Self, BackendError> {
        use storage::{KeychainStorage, ResilientStorage};

        #[cfg(target_os = "ios")]
        KeychainStorage::ensure_accessibility_upgraded();

        // Only unsigned macOS development hosts may use initial-open volatile fallback.
        // iOS never falls back to volatile memory.
        let allow_fallback = cfg!(target_os = "macos");
        let wrap = |item: KeychainStorage| -> Arc<dyn VaultStorage> {
            if allow_fallback {
                Arc::new(ResilientStorage::new(item, true))
            } else {
                Arc::new(item)
            }
        };

        let mut primary_fallbacks = vec![wrap(KeychainStorage::legacy_v2_developer())];
        if developer_mode {
            primary_fallbacks.push(wrap(KeychainStorage::legacy_v1("developer")));
            primary_fallbacks.push(wrap(KeychainStorage::legacy_v1("standard")));
        } else {
            primary_fallbacks.push(wrap(KeychainStorage::legacy_v1("standard")));
            primary_fallbacks.push(wrap(KeychainStorage::legacy_v1("developer")));
        }

        let legacy = LegacySources {
            primary_fallbacks,
            shared_fallback: Some(wrap(KeychainStorage::legacy_shared_account_v1())),
        };

        Self::with_storage_and_legacy(
            wrap(KeychainStorage::primary_v2()),
            Some(wrap(KeychainStorage::shared_account_v2())),
            legacy,
        )
    }

    #[cfg(any(test, not(any(target_os = "ios", target_os = "macos"))))]
    pub fn open_keychain(_developer_mode: bool) -> Result<Self, BackendError> {
        Self::in_memory()
    }

    #[cfg(any(test, not(any(target_os = "ios", target_os = "macos"))))]
    pub fn in_memory() -> Result<Self, BackendError> {
        Self::with_storage(Arc::new(MemoryVaultStorage::default()), None)
    }

    #[cfg(any(test, not(any(target_os = "ios", target_os = "macos"))))]
    pub fn with_storage(
        storage: Arc<dyn VaultStorage>,
        shared_account: Option<Arc<dyn VaultStorage>>,
    ) -> Result<Self, BackendError> {
        Self::with_storage_and_legacy(storage, shared_account, LegacySources::default())
    }

    fn with_storage_and_legacy(
        storage: Arc<dyn VaultStorage>,
        shared_account: Option<Arc<dyn VaultStorage>>,
        legacy: LegacySources,
    ) -> Result<Self, BackendError> {
        let vault = Arc::new(VaultInner::open(storage, shared_account, legacy)?);
        Ok(Self {
            vault,
            sync_gate: Mutex::new(None),
        })
    }

    fn bound_gate(&self) -> Option<Arc<SyncWriteGate>> {
        self.sync_gate
            .lock()
            .unwrap_or_else(|e| e.into_inner())
            .clone()
    }

    /// Ensures the built-in local iOS ASR channels exist in metadata with
    /// stable IDs (`"ios-sensevoice"` backed by `"sherpa-onnx-local"` and
    /// `"apple-speech"` backed by `"apple-speech"`), purges any leaked foreign
    /// desktop-local ASR channels from older sync snapshots, and preserves
    /// whichever valid ASR provider the user has already selected.
    pub async fn ensure_local_asr_channels(&self) -> Result<(), BackendError> {
        if self
            .vault
            .clean_snapshot()
            .is_some_and(|doc| !needs_local_asr_normalization(&doc))
        {
            return Ok(());
        }
        self.update_channels(ChangeOrigin::LocalOnly, |doc| {
            Ok(((), normalize_local_asr_channels(doc, true)))
        })
        .await
    }

    async fn update_channels(
        &self,
        origin: ChangeOrigin,
        mutate: impl FnOnce(&mut document::VaultDocument) -> Result<((), bool), BackendError>
            + Send
            + 'static,
    ) -> Result<(), BackendError> {
        let vault = Arc::clone(&self.vault);
        let gate = self.bound_gate();
        run_blocking(move || run_gated_update(&vault, gate, origin, mutate)).await
    }

    pub fn list_omni_channels(&self) -> Vec<OmniChannelRecord> {
        self.vault
            .project(document::VaultDocument::list_omni_channels)
    }

    pub async fn upsert_omni_channel(
        &self,
        mut record: OmniChannelRecord,
    ) -> Result<(), BackendError> {
        let trimmed = record.id.trim();
        if trimmed.is_empty() || trimmed != record.provider_type {
            return Err(BackendError::new(
                BackendErrorCode::InvalidArgument,
                "omni channel id must match its provider type",
            ));
        }
        record.id = trimmed.to_owned();
        self.update_channels(ChangeOrigin::User, move |doc| {
            let changed =
                if let Some(existing) = doc.omni_channels.iter_mut().find(|c| c.id == record.id) {
                    existing.apply_public(record)
                } else {
                    doc.omni_channels
                        .push(StoredOmniChannelRecord::from_public(record));
                    true
                };
            Ok(((), changed))
        })
        .await
    }

    pub async fn delete_omni_channel(&self, id: &str) -> Result<(), BackendError> {
        let id = id.trim().to_owned();
        if id.is_empty() {
            return Ok(());
        }
        self.update_channels(ChangeOrigin::User, move |doc| {
            let before_channels = doc.omni_channels.len();
            doc.omni_channels.retain(|c| c.id != id);
            let removed_channel = doc.omni_channels.len() != before_channels;
            let removed_values = doc.retain_values(|key, _| {
                !(key.namespace == CredentialNamespace::Omni
                    && key.provider_id.as_deref() == Some(id.as_str()))
            });
            let mut active_changed = false;
            if doc.metadata.inner().active_provider(ProviderSlot::Omni) == id {
                let fallback = doc
                    .omni_channels
                    .iter()
                    .find(|c| c.enabled)
                    .map(|c| c.id.clone())
                    .unwrap_or_default();
                let asr_channels = doc.metadata.inner().raw_channels(ChannelKind::Asr).to_vec();
                let llm_channels = doc.metadata.inner().raw_channels(ChannelKind::Llm).to_vec();
                let asr = doc.metadata.inner().active_provider(ProviderSlot::Asr);
                let llm = doc.metadata.inner().active_provider(ProviderSlot::Llm);
                let next_rev = doc.metadata.revision().saturating_add(1);
                doc.metadata.replace_inner(
                    openless_core::credentials::CredentialMetadata::from_parts(
                        asr_channels,
                        llm_channels,
                        asr,
                        llm,
                        fallback,
                        next_rev,
                    ),
                );
                active_changed = true;
            }
            Ok(((), removed_channel || removed_values || active_changed))
        })
        .await
    }

    /// Returns safe, redacted public configuration fields for a channel plus
    /// whether a secret API key/credential is configured. Never exposes secrets.
    pub fn channel_public_summary(
        &self,
        namespace: SyncNamespace,
        channel_id: &str,
    ) -> (BTreeMap<String, String>, bool) {
        self.vault
            .project(|doc| channel_public_summary(doc, namespace, channel_id))
    }

    pub fn credential_configuration(
        &self,
        namespace: CredentialNamespace,
        channel_id: &str,
    ) -> CredentialConfiguration {
        self.vault
            .project(|doc| build_credential_configuration(doc, namespace, channel_id))
    }

    pub fn selected_endpoint(&self, slot: ProviderSlot, fallback: &str) -> Option<String> {
        let namespace = match slot {
            ProviderSlot::Llm => CredentialNamespace::Llm,
            ProviderSlot::Omni => CredentialNamespace::Omni,
            ProviderSlot::Asr => return None,
        };
        self.vault.project(|doc| {
            let selected = doc.selection(slot, fallback);
            cached_endpoint(doc, namespace, selected.channel_id())
        })
    }

    #[cfg(test)]
    pub(crate) fn export_sync_credentials_inner(&self) -> SyncCredentials {
        self.vault.project(export_sync_credentials_from_doc)
    }

    #[cfg(test)]
    fn replace_sync_credentials_inner(
        &self,
        snapshot: SyncCredentials,
    ) -> Result<(), BackendError> {
        snapshot.validate()?;
        self.vault
            .update(|doc| replace_sync_credentials_in_doc(doc, &snapshot))
            .map(|_| ())
    }
}

impl CredentialStore for IosCredentialStore {
    fn bind_sync_gate(&self, gate: Arc<SyncWriteGate>) -> Result<(), BackendError> {
        let mut slot = self.sync_gate.lock().unwrap_or_else(|e| e.into_inner());
        if let Some(existing) = slot.as_ref() {
            if !Arc::ptr_eq(existing, &gate) {
                return Err(BackendError::new(
                    BackendErrorCode::InvalidState,
                    "credential store already bound to a different sync gate",
                ));
            }
            return Ok(());
        }
        *slot = Some(gate);
        Ok(())
    }

    fn export_sync_credentials_readonly(
        &self,
    ) -> BoxFuture<'static, Result<SyncCredentials, BackendError>> {
        read_async(Arc::clone(&self.vault), export_sync_credentials_from_doc)
    }

    fn export_sync_credentials(
        &self,
        permit: &ExclusivePermit,
    ) -> BoxFuture<'static, Result<SyncCredentials, BackendError>> {
        if let Err(err) = verify_exclusive_permit(self.bound_gate().as_ref(), permit) {
            return Box::pin(async move { Err(err) });
        }
        read_async(Arc::clone(&self.vault), export_sync_credentials_from_doc)
    }

    fn replace_sync_credentials(
        &self,
        snapshot: SyncCredentials,
        permit: &ExclusivePermit,
    ) -> BoxFuture<'static, Result<(), BackendError>> {
        if let Err(err) = verify_exclusive_permit(self.bound_gate().as_ref(), permit) {
            return Box::pin(async move { Err(err) });
        }
        let vault = Arc::clone(&self.vault);
        run_blocking(move || {
            snapshot.validate()?;
            vault
                .update(|doc| replace_sync_credentials_in_doc(doc, &snapshot))
                .map(|_| ())
        })
    }

    fn read_sync_secret(
        &self,
        account: SyncSecretAccount,
    ) -> BoxFuture<'static, Result<Option<SecretValue>, BackendError>> {
        let vault = Arc::clone(&self.vault);
        run_blocking(move || read_sync_secret_blocking(&vault, &account))
    }

    fn write_sync_secret(
        &self,
        account: SyncSecretAccount,
        value: SecretValue,
    ) -> BoxFuture<'static, Result<(), BackendError>> {
        let vault = Arc::clone(&self.vault);
        run_blocking(move || write_sync_secret_blocking(&vault, &account, value))
    }

    fn remove_sync_secret(
        &self,
        account: SyncSecretAccount,
    ) -> BoxFuture<'static, Result<(), BackendError>> {
        let vault = Arc::clone(&self.vault);
        run_blocking(move || remove_sync_secret_blocking(&vault, &account))
    }

    fn status(
        &self,
        preferences: UserPreferences,
    ) -> BoxFuture<'static, Result<CredentialsStatus, BackendError>> {
        read_async(Arc::clone(&self.vault), move |doc| {
            compute_status(doc, &preferences)
        })
    }

    fn read(
        &self,
        key: CredentialKey,
    ) -> BoxFuture<'static, Result<Option<SecretValue>, BackendError>> {
        read_async(Arc::clone(&self.vault), move |doc| {
            doc.values
                .iter()
                .find(|(k, _)| k == &key)
                .map(|(_, value)| SecretValue::new(value.clone()))
        })
    }

    fn write(
        &self,
        key: CredentialKey,
        value: SecretValue,
    ) -> BoxFuture<'static, Result<(), BackendError>> {
        let vault = Arc::clone(&self.vault);
        let track_sync = matches!(
            key.namespace,
            CredentialNamespace::Asr | CredentialNamespace::Llm | CredentialNamespace::Omni
        );
        let gate = if track_sync { self.bound_gate() } else { None };
        run_blocking(move || {
            run_gated_update(&vault, gate, ChangeOrigin::User, |doc| {
                let mut added_omni = false;
                if key.namespace == CredentialNamespace::Omni {
                    if let Some(id) = &key.provider_id {
                        let trimmed = id.trim();
                        if !trimmed.is_empty() && !doc.omni_channels.iter().any(|c| c.id == trimmed)
                        {
                            let order = doc.omni_channels.len() as u32;
                            doc.omni_channels.push(StoredOmniChannelRecord::from_public(
                                OmniChannelRecord {
                                    id: trimmed.to_owned(),
                                    provider_type: trimmed.to_owned(),
                                    name: trimmed.to_owned(),
                                    enabled: true,
                                    order,
                                },
                            ));
                            added_omni = true;
                        }
                    }
                }
                let updated = upsert_value(&mut doc.values, key, value.into_exposed());
                Ok(((), added_omni || updated))
            })
        })
    }

    fn remove(&self, key: CredentialKey) -> BoxFuture<'static, Result<(), BackendError>> {
        let vault = Arc::clone(&self.vault);
        let track_sync = matches!(
            key.namespace,
            CredentialNamespace::Asr | CredentialNamespace::Llm | CredentialNamespace::Omni
        );
        let gate = if track_sync { self.bound_gate() } else { None };
        run_blocking(move || {
            run_gated_update(&vault, gate, ChangeOrigin::User, |doc| {
                let removed = doc.retain_values(|k, _| k != &key);
                Ok(((), removed))
            })
        })
    }

    fn list_channels(
        &self,
        kind: ChannelKind,
    ) -> BoxFuture<'static, Result<Vec<ChannelSummary>, BackendError>> {
        read_async(Arc::clone(&self.vault), move |doc| {
            doc.metadata.inner().list_channels(kind)
        })
    }

    fn mutate_channel(
        &self,
        mutation: ChannelMutation,
    ) -> BoxFuture<'static, Result<ChannelMutationResult, BackendError>> {
        let vault = Arc::clone(&self.vault);
        let gate = self.bound_gate();
        run_blocking(move || {
            run_gated_update(&vault, gate, ChangeOrigin::User, |doc| {
                let delete_target = mutation
                    .deletion_target()
                    .map(|(kind, id)| (kind, id.to_owned()));
                // Compute blank-channel secret presence before mutably borrowing `doc.metadata`
                // so blank check and channel mutation run atomically in one serialized update.
                let has_secrets = match &mutation {
                    ChannelMutation::DeleteIfBlank { kind, id } => {
                        doc.channel_has_secrets(namespace_for_kind(*kind), id)
                    }
                    _ => false,
                };
                let result = doc
                    .metadata
                    .inner_mut()
                    .apply_channel_mutation(mutation, |_| has_secrets)?;
                if matches!(result, ChannelMutationResult::DeletedIfBlank(false)) {
                    return Ok((result, false));
                }
                if let Some((kind, id)) = delete_target {
                    let ns = namespace_for_kind(kind);
                    doc.retain_values(|key, _| {
                        !(key.namespace == ns && key.provider_id.as_deref() == Some(id.as_str()))
                    });
                }
                Ok((result, true))
            })
        })
    }

    fn provider_selection<'a>(
        &'a self,
        slot: ProviderSlot,
        preference: &'a str,
    ) -> BoxFuture<'a, Result<openless_core::credentials::Selection, BackendError>> {
        let fallback = preference.to_owned();
        read_async(Arc::clone(&self.vault), move |doc| {
            doc.selection(slot, &fallback)
        })
    }

    fn active_provider(
        &self,
        slot: ProviderSlot,
    ) -> BoxFuture<'static, Result<String, BackendError>> {
        read_async(Arc::clone(&self.vault), move |doc| {
            doc.selection(slot, "").channel_id().into()
        })
    }

    fn set_active_provider(
        &self,
        slot: ProviderSlot,
        provider_id: String,
    ) -> BoxFuture<'static, Result<(), BackendError>> {
        let vault = Arc::clone(&self.vault);
        let gate = self.bound_gate();
        run_blocking(move || {
            run_gated_update(&vault, gate, ChangeOrigin::User, |doc| {
                let prev_rev = doc.metadata.revision();
                doc.metadata
                    .inner_mut()
                    .select_active_provider(slot, provider_id.clone())?;
                let mut changed = doc.metadata.revision() != prev_rev;
                let trimmed = provider_id.trim();
                if slot == ProviderSlot::Omni && !trimmed.is_empty() {
                    if let Some(entry) = doc.omni_channels.iter_mut().find(|c| c.id == trimmed) {
                        if !entry.enabled {
                            entry.enabled = true;
                            changed = true;
                        }
                    }
                }
                Ok(((), changed))
            })
        })
    }
}
