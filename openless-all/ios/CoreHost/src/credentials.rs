//! iOS generic-password vault. The entire document (including directory metadata)
//! lives in SecItem, never in the preferences/data directory.
use super::*;
use openless_core::cloud_sync_e2ee_documents::registry::{
    credential_accounts, public_credential_account, public_credential_value_safe,
};
use openless_core::credentials::*;
use openless_core::provider_rules::{self, CredentialConfiguration};
use serde::Serialize;
use std::collections::{BTreeMap, BTreeSet};

pub(crate) trait VaultStorage: Send + Sync {
    fn load(&self) -> Result<Option<Vec<u8>>, BackendError>;
    fn save(&self, bytes: &[u8]) -> Result<(), BackendError>;
}

#[cfg(not(test))]
const CREDENTIALS_KEYCHAIN_SERVICE: &str = "app.openless.ios.corehost.credentials.v1";
#[cfg(not(test))]
const SHARED_ACCOUNT_KEYCHAIN_SERVICE: &str = "app.openless.ios.corehost.account.v1";

#[cfg(not(test))]
struct KeychainStorage {
    service: &'static str,
    account: String,
}
#[cfg(not(test))]
impl KeychainStorage {
    fn vault(developer_mode: bool) -> Self {
        // App sandbox paths can change on reinstall. The OS already scopes
        // this item to the app; mode names are stable across app reloads.
        let account = if developer_mode { "developer" } else { "standard" }.into();
        Self {
            service: CREDENTIALS_KEYCHAIN_SERVICE,
            account,
        }
    }

    fn shared_account() -> Self {
        Self {
            service: SHARED_ACCOUNT_KEYCHAIN_SERVICE,
            account: "shared".into(),
        }
    }
}
#[cfg(not(test))]
impl VaultStorage for KeychainStorage {
    fn load(&self) -> Result<Option<Vec<u8>>, BackendError> {
        match security_framework::passwords::get_generic_password(self.service, &self.account) {
            Ok(bytes) => Ok(Some(bytes)),
            Err(err) if err.code() == -25300 => Ok(None), // errSecItemNotFound only
            Err(err) => Err(error(
                BackendErrorCode::Platform,
                &format!("credential Keychain read failed ({})", err.code()),
            )),
        }
    }
    fn save(&self, bytes: &[u8]) -> Result<(), BackendError> {
        match security_framework::passwords::set_generic_password(self.service, &self.account, bytes) {
            Ok(()) => Ok(()),
            // Only delete-and-reinsert on errSecDuplicateItem (-25299); never wipe the vault on
            // transient lock errors such as errSecInteractionNotAllowed (-25308).
            Err(err) if err.code() == -25299 => {
                let _ = security_framework::passwords::delete_generic_password(
                    self.service,
                    &self.account,
                );
                security_framework::passwords::set_generic_password(
                    self.service,
                    &self.account,
                    bytes,
                )
                .map_err(|retry_err| {
                    error(
                        BackendErrorCode::Platform,
                        &format!("credential Keychain write failed ({})", retry_err.code()),
                    )
                })
            }
            Err(err) => Err(error(
                BackendErrorCode::Platform,
                &format!("credential Keychain write failed ({})", err.code()),
            )),
        }
    }
}

fn default_true() -> bool {
    true
}

#[derive(Clone, Default, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
struct OmniChannelMetadata {
    id: String,
    #[serde(default)]
    provider_type: String,
    #[serde(default)]
    name: String,
    #[serde(default = "default_true")]
    enabled: bool,
    #[serde(default)]
    order: u32,
}

fn gate_mutation_error(err: openless_core::cloud_sync_e2ee_documents::DocumentError) -> BackendError {
    if err == openless_core::cloud_sync_e2ee_documents::DocumentError::SourceChanged {
        error(BackendErrorCode::Busy, "sync restore is active")
    } else {
        error(BackendErrorCode::InvalidState, &err.to_string())
    }
}

#[derive(Clone, Default, Serialize, Deserialize)]
struct VaultDocument {
    metadata: CredentialMetadata,
    #[serde(default)]
    omni_channels: Vec<OmniChannelMetadata>,
    #[serde(default)]
    synced_orders: BTreeMap<String, u32>,
    values: Vec<(CredentialKey, String)>,
}
impl Drop for VaultDocument {
    fn drop(&mut self) {
        use zeroize::Zeroize;
        for (_, value) in &mut self.values {
            value.zeroize();
        }
    }
}
struct Vault {
    storage: Arc<dyn VaultStorage>,
    shared_account: Option<Arc<dyn VaultStorage>>,
    document: Mutex<VaultDocument>,
}
impl Vault {
    fn marketplace_entries(doc: &VaultDocument) -> Vec<(CredentialKey, String)> {
        doc.values
            .iter()
            .filter(|(k, _)| k.namespace == CredentialNamespace::Marketplace)
            .cloned()
            .collect()
    }

    fn update<T>(
        &self,
        change: impl FnOnce(&mut VaultDocument) -> Result<T, BackendError>,
    ) -> Result<T, BackendError> {
        let mut document = self.document.lock().unwrap();
        let before_marketplace = if self.shared_account.is_some() {
            Some(Self::marketplace_entries(&document))
        } else {
            None
        };
        let mut next = document.clone();
        let result = change(&mut next)?;
        let bytes = zeroize::Zeroizing::new(
            serde_json::to_vec(&next)
                .map_err(|_| error(BackendErrorCode::Internal, "invalid vault document"))?,
        );
        self.storage.save(&bytes)?;
        if let (Some(shared), Some(before)) = (&self.shared_account, before_marketplace) {
            let after = Self::marketplace_entries(&next);
            if after != before {
                if let Ok(shared_bytes) = serde_json::to_vec(&after) {
                    let shared_bytes = zeroize::Zeroizing::new(shared_bytes);
                    let _ = shared.save(&shared_bytes);
                }
            }
        }
        *document = next;
        Ok(result)
    }
}
impl CredentialMetadataStore for Vault {
    fn load_metadata(&self) -> BoxFuture<'static, Result<CredentialMetadata, BackendError>> {
        let metadata = self.document.lock().unwrap().metadata.clone();
        Box::pin(async move { Ok(metadata) })
    }
    fn save_metadata(
        &self,
        metadata: CredentialMetadata,
    ) -> BoxFuture<'static, Result<(), BackendError>> {
        let result = self.update(|doc| {
            doc.metadata = metadata;
            Ok(())
        });
        Box::pin(async move { result })
    }
    fn channel_has_secrets(
        &self,
        kind: ChannelKind,
        id: String,
    ) -> BoxFuture<'static, Result<bool, BackendError>> {
        let ns = match kind {
            ChannelKind::Asr => CredentialNamespace::Asr,
            ChannelKind::Llm => CredentialNamespace::Llm,
        };
        let found = self
            .document
            .lock()
            .unwrap()
            .values
            .iter()
            .any(|(key, value)| {
                key.namespace == ns
                    && key.provider_id.as_deref() == Some(&id)
                    && !value.is_empty()
            });
        Box::pin(async move { Ok(found) })
    }
}

pub(crate) struct IosCredentialStore {
    vault: Arc<Vault>,
    directory: CredentialDirectory,
    gate: Arc<Mutex<Option<Arc<SyncWriteGate>>>>,
}
impl IosCredentialStore {
    #[cfg(not(test))]
    pub fn keychain(developer_mode: bool) -> Result<Self, BackendError> {
        Self::open_with_shared(
            Arc::new(KeychainStorage::vault(developer_mode)),
            Some(Arc::new(KeychainStorage::shared_account())),
        )
    }
    #[cfg(test)]
    pub(crate) fn open(storage: Arc<dyn VaultStorage>) -> Result<Self, BackendError> {
        Self::open_with_shared(storage, None)
    }
    fn open_with_shared(
        storage: Arc<dyn VaultStorage>,
        shared_account: Option<Arc<dyn VaultStorage>>,
    ) -> Result<Self, BackendError> {
        let bytes = zeroize::Zeroizing::new(storage.load()?.unwrap_or_default());
        let mut document = if bytes.is_empty() {
            VaultDocument::default()
        } else {
            serde_json::from_slice(&bytes)
                .map_err(|_| error(BackendErrorCode::Platform, "credential vault is corrupt"))?
        };
        if let Some(shared) = &shared_account {
            let has_token = document.values.iter().any(|(k, v)| {
                k.namespace == CredentialNamespace::Marketplace
                    && k.account == openless_core::MARKETPLACE_GITHUB_TOKEN_ACCOUNT
                    && !v.is_empty()
            });
            if !has_token {
                if let Ok(Some(shared_raw)) = shared.load() {
                    let shared_raw = zeroize::Zeroizing::new(shared_raw);
                    if let Ok(entries) =
                        serde_json::from_slice::<Vec<(CredentialKey, String)>>(&shared_raw)
                    {
                        let shared_entries: Vec<_> = entries
                            .into_iter()
                            .filter(|(k, _)| k.namespace == CredentialNamespace::Marketplace)
                            .collect();
                        if !shared_entries.is_empty() {
                            document
                                .values
                                .retain(|(k, _)| k.namespace != CredentialNamespace::Marketplace);
                            document.values.extend(shared_entries);
                            if let Ok(updated) = serde_json::to_vec(&document) {
                                let updated = zeroize::Zeroizing::new(updated);
                                let _ = storage.save(&updated);
                            }
                        }
                    }
                }
            } else {
                let current_marketplace = Vault::marketplace_entries(&document);
                if let Ok(shared_bytes) = serde_json::to_vec(&current_marketplace) {
                    let shared_bytes = zeroize::Zeroizing::new(shared_bytes);
                    let _ = shared.save(&shared_bytes);
                }
            }
        }
        let vault = Arc::new(Vault {
            storage,
            shared_account,
            document: Mutex::new(document),
        });
        Ok(Self {
            directory: CredentialDirectory::new(vault.clone()),
            vault,
            gate: Arc::new(Mutex::new(None)),
        })
    }

    fn bound_gate(&self) -> Option<Arc<SyncWriteGate>> {
        self.gate
            .lock()
            .unwrap_or_else(std::sync::PoisonError::into_inner)
            .clone()
    }

    fn verify_permit(&self, permit: &ExclusivePermit) -> Result<(), BackendError> {
        let Some(gate) = self.bound_gate() else {
            return Err(error(
                BackendErrorCode::InvalidState,
                "unbound sync credential gate",
            ));
        };
        if !permit.belongs_to(&gate) {
            return Err(error(
                BackendErrorCode::InvalidState,
                "invalid sync credential permit",
            ));
        }
        Ok(())
    }

    fn accounts_and_configuration(
        doc: &VaultDocument,
        sync_ns: SyncNamespace,
        cred_ns: CredentialNamespace,
        channel_id: &str,
    ) -> (BTreeMap<String, String>, BTreeMap<String, String>) {
        let allowed = credential_accounts(sync_ns);
        let mut accounts = BTreeMap::new();
        let mut configuration = BTreeMap::new();
        for (key, value) in &doc.values {
            if key.namespace != cred_ns
                || key.provider_id.as_deref() != Some(channel_id)
                || !allowed.contains(&key.account.as_str())
            {
                continue;
            }
            accounts.insert(key.account.clone(), value.clone());
            if public_credential_account(sync_ns, &key.account)
                && public_credential_value_safe(&key.account, value)
                && value.len() <= 4096
            {
                configuration.insert(key.account.clone(), value.clone());
            }
        }
        (accounts, configuration)
    }

    fn export_from_doc(doc: &VaultDocument) -> Result<SyncCredentials, BackendError> {
        let mut snapshot = SyncCredentials {
            channels: Vec::new(),
            credentials: Vec::new(),
        };

        for (sync_ns, cred_ns, kind, slot) in [
            (
                SyncNamespace::Asr,
                CredentialNamespace::Asr,
                ChannelKind::Asr,
                ProviderSlot::Asr,
            ),
            (
                SyncNamespace::Llm,
                CredentialNamespace::Llm,
                ChannelKind::Llm,
                ProviderSlot::Llm,
            ),
        ] {
            let active_id = doc.metadata.active_provider(slot);
            let mut active_assigned = false;
            for channel in doc.metadata.list_channels(kind) {
                let (accounts, configuration) =
                    Self::accounts_and_configuration(doc, sync_ns, cred_ns, &channel.id);
                let active = !active_assigned && channel.enabled && channel.id == active_id;
                if active {
                    active_assigned = true;
                }
                let order_key = format!("{}:{}", sync_ns.as_str(), channel.id);
                let order = doc
                    .synced_orders
                    .get(&order_key)
                    .copied()
                    .unwrap_or(channel.order);
                snapshot.channels.push(SyncChannel {
                    id: channel.id.clone(),
                    namespace: sync_ns,
                    provider_type: channel.provider_type,
                    name: channel.name,
                    enabled: channel.enabled,
                    order,
                    active,
                    configuration,
                });
                snapshot.credentials.push(SyncCredentialRecord {
                    channel_id: channel.id,
                    namespace: sync_ns,
                    accounts,
                });
            }
        }

        // Preserve full restored Omni metadata (display name, enabled flag, exact order)
        // and append any locally configured Omni providers not yet tracked.
        let active_omni = doc.metadata.active_provider(ProviderSlot::Omni);
        let mut seen_omni = BTreeSet::new();
        let mut active_omni_assigned = false;
        let mut next_omni_order = doc
            .omni_channels
            .iter()
            .map(|c| c.order)
            .max()
            .map_or(0, |m| m.saturating_add(1));

        for omni in &doc.omni_channels {
            if !seen_omni.insert(omni.id.clone()) {
                continue;
            }
            let (accounts, configuration) = Self::accounts_and_configuration(
                doc,
                SyncNamespace::Omni,
                CredentialNamespace::Omni,
                &omni.id,
            );
            let active = !active_omni_assigned && omni.enabled && omni.id == active_omni;
            if active {
                active_omni_assigned = true;
            }
            snapshot.channels.push(SyncChannel {
                id: omni.id.clone(),
                namespace: SyncNamespace::Omni,
                provider_type: if omni.provider_type.is_empty() {
                    omni.id.clone()
                } else {
                    omni.provider_type.clone()
                },
                name: omni.name.clone(),
                enabled: omni.enabled,
                order: omni.order,
                active,
                configuration,
            });
            snapshot.credentials.push(SyncCredentialRecord {
                channel_id: omni.id.clone(),
                namespace: SyncNamespace::Omni,
                accounts,
            });
        }

        let mut extra_omni_ids = BTreeSet::new();
        for (key, value) in &doc.values {
            if key.namespace == CredentialNamespace::Omni && !value.is_empty() {
                if let Some(id) = key.provider_id.as_ref().filter(|id| !id.trim().is_empty()) {
                    if !seen_omni.contains(id) {
                        extra_omni_ids.insert(id.clone());
                    }
                }
            }
        }
        if !active_omni.trim().is_empty() && !seen_omni.contains(&active_omni) {
            extra_omni_ids.insert(active_omni.clone());
        }
        for id in extra_omni_ids {
            let (accounts, configuration) = Self::accounts_and_configuration(
                doc,
                SyncNamespace::Omni,
                CredentialNamespace::Omni,
                &id,
            );
            let active = !active_omni_assigned && id == active_omni;
            if active {
                active_omni_assigned = true;
            }
            snapshot.channels.push(SyncChannel {
                id: id.clone(),
                namespace: SyncNamespace::Omni,
                provider_type: id.clone(),
                name: String::new(),
                enabled: true,
                order: next_omni_order,
                active,
                configuration,
            });
            snapshot.credentials.push(SyncCredentialRecord {
                channel_id: id,
                namespace: SyncNamespace::Omni,
                accounts,
            });
            next_omni_order = next_omni_order.saturating_add(1);
        }

        snapshot
            .channels
            .sort_by(|a, b| (a.namespace, a.order, &a.id).cmp(&(b.namespace, b.order, &b.id)));
        snapshot
            .credentials
            .sort_by(|a, b| (a.namespace, &a.channel_id).cmp(&(b.namespace, &b.channel_id)));
        snapshot.validate()?;
        Ok(snapshot)
    }

    fn replace_in_vault(&self, snapshot: SyncCredentials) -> Result<(), BackendError> {
        snapshot.validate()?;
        let mut asr_channels = Vec::new();
        let mut llm_channels = Vec::new();
        let mut omni_channels = Vec::new();
        let mut synced_orders = BTreeMap::new();
        let mut active_asr = String::new();
        let mut active_llm = String::new();
        let mut active_omni = String::new();

        for channel in &snapshot.channels {
            match channel.namespace {
                SyncNamespace::Asr => {
                    if channel.active {
                        active_asr = channel.id.clone();
                    }
                    synced_orders.insert(format!("asr:{}", channel.id), channel.order);
                    asr_channels.push(ChannelSummary {
                        id: channel.id.clone(),
                        name: channel.name.clone(),
                        provider_type: channel.provider_type.clone(),
                        enabled: channel.enabled,
                        order: channel.order,
                        last_test: None,
                    });
                }
                SyncNamespace::Llm => {
                    if channel.active {
                        active_llm = channel.id.clone();
                    }
                    synced_orders.insert(format!("llm:{}", channel.id), channel.order);
                    llm_channels.push(ChannelSummary {
                        id: channel.id.clone(),
                        name: channel.name.clone(),
                        provider_type: channel.provider_type.clone(),
                        enabled: channel.enabled,
                        order: channel.order,
                        last_test: None,
                    });
                }
                SyncNamespace::Omni => {
                    if channel.active {
                        active_omni = channel.id.clone();
                    }
                    omni_channels.push(OmniChannelMetadata {
                        id: channel.id.clone(),
                        provider_type: channel.provider_type.clone(),
                        name: channel.name.clone(),
                        enabled: channel.enabled,
                        order: channel.order,
                    });
                }
            }
        }

        // The Core resolver uses the first enabled channel. Imported portable
        // channels and retained device-local channels can both have order zero.
        // Honor the imported active selection while preserving its wire order.
        for (channels, active) in [(&mut asr_channels, &active_asr), (&mut llm_channels, &active_llm)] {
            channels.sort_by(|left, right| {
                (left.id != *active, left.order, &left.id).cmp(&(right.id != *active, right.order, &right.id))
            });
            for (index, channel) in channels.iter_mut().enumerate() {
                channel.order = index as u32;
            }
        }

        let mut new_provider_values = Vec::new();
        for record in &snapshot.credentials {
            let cred_ns = match record.namespace {
                SyncNamespace::Asr => CredentialNamespace::Asr,
                SyncNamespace::Llm => CredentialNamespace::Llm,
                SyncNamespace::Omni => CredentialNamespace::Omni,
            };
            for (account, value) in &record.accounts {
                let key = CredentialKey::new(cred_ns, Some(record.channel_id.clone()), account)?;
                new_provider_values.push((key, value.clone()));
            }
        }

        // Single atomic Vault.update transaction: retain unrelated namespaces
        // (Marketplace OAuth tokens, Application E2EE wrapping/remembered keys)
        // and swap all provider values + channel directory metadata together.
        self.vault.update(|doc| {
            doc.values.retain(|(k, _)| {
                !matches!(
                    k.namespace,
                    CredentialNamespace::Asr
                        | CredentialNamespace::Llm
                        | CredentialNamespace::Omni
                )
            });
            doc.values.extend(new_provider_values);
            let next_revision = doc.metadata.revision().saturating_add(1);
            doc.metadata = CredentialMetadata::from_parts(
                asr_channels,
                llm_channels,
                active_asr,
                active_llm,
                active_omni,
                next_revision,
            );
            doc.omni_channels = omni_channels;
            doc.synced_orders = synced_orders;
            Ok(())
        })
    }
}
impl IosCredentialStore {
    pub(super) fn omni_display_name(&self, id: &str) -> Option<String> {
        self.vault.document.lock().unwrap().omni_channels.iter()
            .find(|channel| channel.id == id && !channel.name.trim().is_empty())
            .map(|channel| channel.name.clone())
    }

    pub(super) fn clear_sync_secrets(&self) -> Result<(), BackendError> {
        self.vault.update(|doc| {
            doc.values.retain(|(k, _)| {
                !(k.namespace == CredentialNamespace::Application
                    && k.account.starts_with("cloud-sync.e2ee."))
            });
            Ok(())
        })
    }
}

impl CredentialStore for IosCredentialStore {
    fn bind_sync_gate(&self, gate: Arc<SyncWriteGate>) -> Result<(), BackendError> {
        *self
            .gate
            .lock()
            .unwrap_or_else(std::sync::PoisonError::into_inner) = Some(gate);
        Ok(())
    }

    fn export_sync_credentials_readonly(
        &self,
    ) -> BoxFuture<'static, Result<SyncCredentials, BackendError>> {
        let vault = self.vault.clone();
        Box::pin(async move {
            let doc = vault.document.lock().unwrap();
            Self::export_from_doc(&doc)
        })
    }

    fn export_sync_credentials(
        &self,
        permit: &ExclusivePermit,
    ) -> BoxFuture<'static, Result<SyncCredentials, BackendError>> {
        let check = self.verify_permit(permit);
        let vault = self.vault.clone();
        Box::pin(async move {
            check?;
            let doc = vault.document.lock().unwrap();
            Self::export_from_doc(&doc)
        })
    }

    fn replace_sync_credentials(
        &self,
        snapshot: SyncCredentials,
        permit: &ExclusivePermit,
    ) -> BoxFuture<'static, Result<(), BackendError>> {
        let check = self.verify_permit(permit);
        let result = check.and_then(|()| self.replace_in_vault(snapshot));
        Box::pin(async move { result })
    }

    fn read_sync_secret(
        &self,
        account: SyncSecretAccount,
    ) -> BoxFuture<'static, Result<Option<SecretValue>, BackendError>> {
        let key = CredentialKey::new(CredentialNamespace::Application, None, account.as_str());
        let vault = self.vault.clone();
        Box::pin(async move {
            let key = key?;
            let doc = vault.document.lock().unwrap();
            Ok(doc
                .values
                .iter()
                .find(|(k, _)| *k == key)
                .map(|(_, v)| SecretValue::new(v.clone())))
        })
    }

    fn write_sync_secret(
        &self,
        account: SyncSecretAccount,
        value: SecretValue,
    ) -> BoxFuture<'static, Result<(), BackendError>> {
        let key = CredentialKey::new(CredentialNamespace::Application, None, account.as_str());
        let vault = self.vault.clone();
        Box::pin(async move {
            let key = key?;
            vault.update(|doc| {
                doc.values.retain(|(k, _)| *k != key);
                doc.values.push((key, value.into_exposed()));
                Ok(())
            })
        })
    }

    fn remove_sync_secret(
        &self,
        account: SyncSecretAccount,
    ) -> BoxFuture<'static, Result<(), BackendError>> {
        let key = CredentialKey::new(CredentialNamespace::Application, None, account.as_str());
        let vault = self.vault.clone();
        Box::pin(async move {
            let key = key?;
            vault.update(|doc| {
                doc.values.retain(|(k, _)| *k != key);
                Ok(())
            })
        })
    }

    fn status(
        &self,
        preferences: UserPreferences,
    ) -> BoxFuture<'static, Result<CredentialsStatus, BackendError>> {
        let doc = self.vault.document.lock().unwrap();
        let asr = doc.metadata.selected_provider(ProviderSlot::Asr);
        let llm = doc.metadata.selected_provider(ProviderSlot::Llm);
        let omni = doc.metadata.active_provider(ProviderSlot::Omni);
        let provider_type = |kind, id: &str| {
            doc.metadata
                .list_channels(kind)
                .into_iter()
                .find(|c| c.id == id)
                .map(|c| c.provider_type)
                .unwrap_or_else(|| id.into())
        };
        let asr_type = provider_type(ChannelKind::Asr, &asr);
        let llm_type = provider_type(ChannelKind::Llm, &llm);
        let omni_type = doc
            .omni_channels
            .iter()
            .find(|c| c.id == omni)
            .map(|c| c.provider_type.clone())
            .filter(|t| !t.is_empty())
            .unwrap_or_else(|| omni.clone());
        let read = |ns, id: &str, account: &str| {
            doc.values
                .iter()
                .find(|(k, _)| {
                    k.namespace == ns
                        && k.provider_id.as_deref() == Some(id)
                        && k.account == account
                })
                .map(|(_, v)| v.trim().to_string())
                .filter(|v| !v.is_empty())
        };
        let has = |ns, id: &str, account: &str| read(ns, id, account).is_some();
        let a = CredentialNamespace::Asr;
        let l = CredentialNamespace::Llm;
        let o = CredentialNamespace::Omni;
        let configuration = CredentialConfiguration {
            asr_api_key: has(a, &asr, ASR_API_KEY_ACCOUNT),
            asr_endpoint: has(a, &asr, ASR_ENDPOINT_ACCOUNT),
            asr_model: has(a, &asr, ASR_MODEL_ACCOUNT),
            volcengine_service: read(a, &asr, VOLCENGINE_SERVICE_ACCOUNT),
            volcengine_auth_mode: read(a, &asr, VOLCENGINE_AUTH_MODE_ACCOUNT),
            volcengine_app_key: has(a, &asr, VOLCENGINE_APP_KEY_ACCOUNT),
            volcengine_access_key: has(a, &asr, VOLCENGINE_ACCESS_KEY_ACCOUNT),
            volcengine_api_key: has(a, &asr, VOLCENGINE_API_KEY_ACCOUNT),
            volcengine_resource_id: has(a, &asr, VOLCENGINE_RESOURCE_ID_ACCOUNT),
            xfyun_app_id: has(a, &asr, XFYUN_APP_ID_ACCOUNT),
            xfyun_api_key: has(a, &asr, XFYUN_API_KEY_ACCOUNT),
            tencent_cloud_app_id: has(a, &asr, TENCENT_CLOUD_APP_ID_ACCOUNT),
            tencent_cloud_secret_id: has(a, &asr, TENCENT_CLOUD_SECRET_ID_ACCOUNT),
            tencent_cloud_secret_key: has(a, &asr, TENCENT_CLOUD_SECRET_KEY_ACCOUNT),
            llm_api_key: has(l, &llm, LLM_API_KEY_ACCOUNT),
            llm_endpoint: has(l, &llm, LLM_ENDPOINT_ACCOUNT),
            llm_model: has(l, &llm, LLM_MODEL_ACCOUNT),
            llm_api_key_required: provider_rules::api_key_required(
                openless_core::domains::ProviderKind::Llm,
                &llm_type,
                read(l, &llm, LLM_ENDPOINT_ACCOUNT).as_deref(),
            ),
            omni_api_key: has(o, &omni, OMNI_API_KEY_ACCOUNT),
            omni_endpoint: has(o, &omni, OMNI_ENDPOINT_ACCOUNT),
            omni_model: has(o, &omni, OMNI_MODEL_ACCOUNT),
            ..Default::default()
        };
        let pipeline_mode = openless_core::shared_types::effective_pipeline_mode(
            preferences.multimodal_pipeline_enabled,
            preferences.pipeline_mode,
        );
        let status = CredentialsStatus {
            active_asr_provider: asr,
            active_llm_provider: llm,
            asr_configured: provider_rules::asr_configured(
                &asr_type,
                &configuration,
                (asr_type == "ios-sensevoice").then_some(true),
            ),
            llm_configured: provider_rules::llm_configured(&llm_type, &configuration),
            omni_configured: pipeline_mode == openless_core::shared_types::PipelineMode::Multimodal
                && provider_rules::omni_configured(&omni_type, &configuration),
            pipeline_mode,
            ..Default::default()
        };
        Box::pin(async move { Ok(status) })
    }
    fn read(
        &self,
        mut key: CredentialKey,
    ) -> BoxFuture<'static, Result<Option<SecretValue>, BackendError>> {
        let doc = self.vault.document.lock().unwrap();
        // Core's Omni context asks for an unscoped model; engines/services ask
        // for a provider-scoped key. Resolve both through the same active slot.
        if key.provider_id.is_none() {
            let slot = match key.namespace {
                CredentialNamespace::Asr => Some(ProviderSlot::Asr),
                CredentialNamespace::Llm => Some(ProviderSlot::Llm),
                CredentialNamespace::Omni => Some(ProviderSlot::Omni),
                _ => None,
            };
            if let Some(slot) = slot {
                key.provider_id = Some(doc.metadata.active_provider(slot));
            }
        }
        let value = doc
            .values
            .iter()
            .find(|(k, _)| *k == key)
            .map(|(_, v)| SecretValue::new(v.clone()));
        Box::pin(async move { Ok(value) })
    }
    fn write(
        &self,
        key: CredentialKey,
        value: SecretValue,
    ) -> BoxFuture<'static, Result<(), BackendError>> {
        let track = matches!(
            key.namespace,
            CredentialNamespace::Asr | CredentialNamespace::Llm | CredentialNamespace::Omni
        );
        let permit = if track {
            match self.bound_gate() {
                Some(gate) => match gate.begin_mutation() {
                    Ok(permit) => Some(permit),
                    Err(err) => {
                        let mapped = gate_mutation_error(err);
                        return Box::pin(async move { Err(mapped) });
                    }
                },
                None => None,
            }
        } else {
            None
        };
        let result = self.vault.update(|doc| {
            doc.values.retain(|(k, _)| *k != key);
            let exposed = value.into_exposed();
            if !(track && exposed.is_empty()) {
                doc.values.push((key, exposed));
            }
            Ok(())
        });
        if let Some(permit) = permit {
            if result.is_ok() {
                let _ = permit.commit(ChangeOrigin::User);
            } else {
                let _ = permit.abort_unmodified();
            }
        }
        Box::pin(async move { result })
    }
    fn remove(&self, key: CredentialKey) -> BoxFuture<'static, Result<(), BackendError>> {
        let track = matches!(
            key.namespace,
            CredentialNamespace::Asr | CredentialNamespace::Llm | CredentialNamespace::Omni
        );
        let permit = if track {
            match self.bound_gate() {
                Some(gate) => match gate.begin_mutation() {
                    Ok(permit) => Some(permit),
                    Err(err) => {
                        let mapped = gate_mutation_error(err);
                        return Box::pin(async move { Err(mapped) });
                    }
                },
                None => None,
            }
        } else {
            None
        };
        let result = self.vault.update(|doc| {
            doc.values.retain(|(k, _)| *k != key);
            Ok(())
        });
        if let Some(permit) = permit {
            if result.is_ok() {
                let _ = permit.commit(ChangeOrigin::User);
            } else {
                let _ = permit.abort_unmodified();
            }
        }
        Box::pin(async move { result })
    }
    fn list_channels(
        &self,
        kind: ChannelKind,
    ) -> BoxFuture<'static, Result<Vec<ChannelSummary>, BackendError>> {
        let directory = self.directory.clone();
        Box::pin(async move { directory.list_channels(kind).await })
    }
    fn mutate_channel(
        &self,
        mutation: ChannelMutation,
    ) -> BoxFuture<'static, Result<ChannelMutationResult, BackendError>> {
        let directory = self.directory.clone();
        let vault = self.vault.clone();
        let gate = self.bound_gate();
        let clear_orders_prefix = match &mutation {
            ChannelMutation::Create { kind, .. }
            | ChannelMutation::Delete { kind, .. }
            | ChannelMutation::DeleteIfBlank { kind, .. }
            | ChannelMutation::SetEnabled { kind, .. }
            | ChannelMutation::Reorder { kind, .. } => Some(match kind {
                ChannelKind::Asr => "asr:",
                ChannelKind::Llm => "llm:",
            }),
            _ => None,
        };
        Box::pin(async move {
            let permit = match gate {
                Some(gate) => Some(gate.begin_mutation().map_err(gate_mutation_error)?),
                None => None,
            };
            let result = directory.mutate_channel(mutation).await;
            if result.is_ok() {
                if let Some(prefix) = clear_orders_prefix {
                    let _ = vault.update(|doc| {
                        doc.synced_orders.retain(|k, _| !k.starts_with(prefix));
                        Ok(())
                    });
                }
            }
            if let Some(permit) = permit {
                if result.is_ok() {
                    let _ = permit.commit(ChangeOrigin::User);
                } else {
                    let _ = permit.abort_unmodified();
                }
            }
            result
        })
    }
    fn active_provider(
        &self,
        slot: ProviderSlot,
    ) -> BoxFuture<'static, Result<String, BackendError>> {
        let directory = self.directory.clone();
        Box::pin(async move { directory.active_provider(slot).await })
    }
    fn set_active_provider(
        &self,
        slot: ProviderSlot,
        id: String,
    ) -> BoxFuture<'static, Result<(), BackendError>> {
        let directory = self.directory.clone();
        let vault = self.vault.clone();
        let gate = self.bound_gate();
        Box::pin(async move {
            let permit = match gate {
                Some(gate) => Some(gate.begin_mutation().map_err(gate_mutation_error)?),
                None => None,
            };
            let result = directory.set_active_provider(slot, id.clone()).await;
            if result.is_ok() {
                match slot {
                    ProviderSlot::Asr | ProviderSlot::Llm => {
                        let prefix = match slot {
                            ProviderSlot::Asr => "asr:",
                            ProviderSlot::Llm => "llm:",
                            ProviderSlot::Omni => "",
                        };
                        let _ = vault.update(|doc| {
                            doc.synced_orders.retain(|k, _| !k.starts_with(prefix));
                            Ok(())
                        });
                    }
                    // Selecting an Omni provider preserves all restored Omni channel metadata
                    // (display name, order, and other channels' enabled flags), only marking
                    // the explicitly activated Omni channel enabled so snapshots remain valid.
                    ProviderSlot::Omni if !id.is_empty() => {
                        let needs_enable = vault
                            .document
                            .lock()
                            .unwrap()
                            .omni_channels
                            .iter()
                            .any(|c| c.id == id && !c.enabled);
                        if needs_enable {
                            let _ = vault.update(|doc| {
                                if let Some(entry) =
                                    doc.omni_channels.iter_mut().find(|c| c.id == id)
                                {
                                    entry.enabled = true;
                                }
                                Ok(())
                            });
                        }
                    }
                    ProviderSlot::Omni => {}
                }
            }
            if let Some(permit) = permit {
                if result.is_ok() {
                    let _ = permit.commit(ChangeOrigin::User);
                } else {
                    let _ = permit.abort_unmodified();
                }
            }
            result
        })
    }
}

#[cfg(test)]
#[derive(Default)]
pub(crate) struct MemoryVault(pub Mutex<Option<Vec<u8>>>);
#[cfg(test)]
impl VaultStorage for MemoryVault {
    fn load(&self) -> Result<Option<Vec<u8>>, BackendError> {
        Ok(self.0.lock().unwrap().clone())
    }
    fn save(&self, bytes: &[u8]) -> Result<(), BackendError> {
        *self.0.lock().unwrap() = Some(bytes.to_vec());
        Ok(())
    }
}
