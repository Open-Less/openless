//! iOS Keychain-backed CredentialStore with in-memory test fallback.
//!
//! All provider secrets, channel directory metadata, Omni channel metadata,
//! shared GitHub OAuth credentials, and E2EE local sync keys are stored inside
//! iOS Keychain generic-password items (never written to plaintext files in the
//! app data directory).

use std::collections::{BTreeMap, BTreeSet};
use std::sync::{Arc, Mutex};

use futures_util::future::BoxFuture;
use openless_core::cloud_sync_e2ee_documents::registry::{
    credential_accounts, public_credential_account, public_credential_value_safe,
};
use openless_core::credentials::{
    ChangeOrigin, ChannelKind, ChannelMutation, ChannelMutationResult, ChannelSummary,
    CredentialDirectory, CredentialKey, CredentialMetadata, CredentialMetadataStore,
    CredentialNamespace, CredentialStore, ExclusivePermit, ProviderSlot, SecretValue, SyncChannel,
    SyncCredentialRecord, SyncCredentials, SyncNamespace, SyncSecretAccount, SyncWriteGate,
};
use openless_core::errors::{BackendError, BackendErrorCode};
use openless_core::provider_rules::{self, CredentialConfiguration};
use openless_core::shared_types::{CredentialsStatus, UserPreferences};
use serde::{Deserialize, Serialize};
use zeroize::{Zeroize, Zeroizing};

pub const IOS_SENSEVOICE_CHANNEL_ID: &str = "ios-sensevoice";
pub const IOS_SENSEVOICE_PROVIDER_TYPE: &str = "sherpa-onnx-local";
pub const APPLE_SPEECH_CHANNEL_ID: &str = "apple-speech";
pub const APPLE_SPEECH_PROVIDER_TYPE: &str = "apple-speech";

#[cfg(all(any(target_os = "ios", target_os = "macos"), not(test)))]
const CREDENTIALS_KEYCHAIN_SERVICE: &str = "app.openless.ios.corehost.credentials.v2";
#[cfg(all(any(target_os = "ios", target_os = "macos"), not(test)))]
const SHARED_ACCOUNT_KEYCHAIN_SERVICE: &str = "app.openless.ios.corehost.account.v2";
#[cfg(all(any(target_os = "ios", target_os = "macos"), not(test)))]
const SYNC_SECRET_KEYCHAIN_SERVICE: &str = "app.openless.ios.corehost.sync.v2";

/// Persistence abstraction for Keychain items so tests stay completely isolated
/// from the host macOS Keychain.
pub trait VaultStorage: Send + Sync {
    fn load(&self) -> Result<Option<Vec<u8>>, BackendError>;
    fn save(&self, bytes: &[u8]) -> Result<(), BackendError>;
    fn read_named(&self, account: &str) -> Result<Option<Vec<u8>>, BackendError>;
    fn write_named(&self, account: &str, bytes: &[u8]) -> Result<(), BackendError>;
    fn remove_named(&self, account: &str) -> Result<(), BackendError>;
}

#[cfg(all(any(target_os = "ios", target_os = "macos"), not(test)))]
struct KeychainStorage {
    service: &'static str,
    account: String,
    named_service: &'static str,
}

#[cfg(all(any(target_os = "ios", target_os = "macos"), not(test)))]
impl KeychainStorage {
    fn vault(_developer_mode: bool) -> Self {
        Self {
            service: CREDENTIALS_KEYCHAIN_SERVICE,
            account: "standard".into(),
            named_service: SYNC_SECRET_KEYCHAIN_SERVICE,
        }
    }

    fn legacy_developer_vault() -> Self {
        Self {
            service: CREDENTIALS_KEYCHAIN_SERVICE,
            account: "developer".into(),
            named_service: SYNC_SECRET_KEYCHAIN_SERVICE,
        }
    }

    fn shared_account() -> Self {
        Self {
            service: SHARED_ACCOUNT_KEYCHAIN_SERVICE,
            account: "shared".into(),
            named_service: SHARED_ACCOUNT_KEYCHAIN_SERVICE,
        }
    }

    fn load_item(service: &str, account: &str) -> Result<Option<Vec<u8>>, BackendError> {
        match security_framework::passwords::get_generic_password(service, account) {
            Ok(bytes) => Ok(Some(bytes)),
            Err(err) if err.code() == -25300 => Ok(None), // errSecItemNotFound
            Err(err) => Err(BackendError::new(
                BackendErrorCode::Platform,
                format!("credential Keychain read failed ({})", err.code()),
            )),
        }
    }

    fn save_item(service: &str, account: &str, bytes: &[u8]) -> Result<(), BackendError> {
        #[cfg(target_os = "ios")]
        let result = ios_keychain::save(service, account, bytes);
        #[cfg(target_os = "macos")]
        let result = security_framework::passwords::set_generic_password(service, account, bytes)
            .map_err(|error| error.code());
        result.map_err(|code| {
            BackendError::new(
                BackendErrorCode::Platform,
                format!("credential Keychain write failed ({code})"),
            )
        })
    }

    fn delete_item(service: &str, account: &str) -> Result<(), BackendError> {
        match security_framework::passwords::delete_generic_password(service, account) {
            Ok(()) => Ok(()),
            Err(err) if err.code() == -25300 => Ok(()),
            Err(err) => Err(BackendError::new(
                BackendErrorCode::Platform,
                format!("credential Keychain delete failed ({})", err.code()),
            )),
        }
    }
}

#[cfg(all(target_os = "ios", not(test)))]
mod ios_keychain {
    use core_foundation::base::{CFType, TCFType};
    use core_foundation::data::CFData;
    use core_foundation::dictionary::CFDictionary;
    use core_foundation::string::{CFString, CFStringRef};
    use security_framework_sys::access_control::kSecAttrAccessibleAfterFirstUnlockThisDeviceOnly;
    use security_framework_sys::base::{errSecDuplicateItem, errSecItemNotFound};
    use security_framework_sys::item::{
        kSecAttrAccount, kSecAttrService, kSecClass, kSecClassGenericPassword, kSecValueData,
    };
    use security_framework_sys::keychain_item::{SecItemAdd, SecItemUpdate};

    #[link(name = "Security", kind = "framework")]
    extern "C" {
        static kSecAttrAccessible: CFStringRef;
    }

    fn service_query(service: &str) -> Vec<(CFString, CFType)> {
        unsafe {
            vec![
                (
                    CFString::wrap_under_get_rule(kSecClass),
                    CFString::wrap_under_get_rule(kSecClassGenericPassword).into_CFType(),
                ),
                (
                    CFString::wrap_under_get_rule(kSecAttrService),
                    CFString::from(service).into_CFType(),
                ),
            ]
        }
    }

    fn accessibility() -> (CFString, CFType) {
        unsafe {
            (
                CFString::wrap_under_get_rule(kSecAttrAccessible),
                CFString::wrap_under_get_rule(kSecAttrAccessibleAfterFirstUnlockThisDeviceOnly)
                    .into_CFType(),
            )
        }
    }

    pub(super) fn upgrade_existing_items(service: &str) {
        let query = CFDictionary::from_CFType_pairs(&service_query(service));
        let attrs = CFDictionary::from_CFType_pairs(&[accessibility()]);
        let status =
            unsafe { SecItemUpdate(query.as_concrete_TypeRef(), attrs.as_concrete_TypeRef()) };
        if status != 0 && status != errSecItemNotFound {
            log::warn!("[CoreHost] Keychain accessibility migration for {service} will retry on the next startup ({status})");
        }
    }

    pub(super) fn save(service: &str, account: &str, bytes: &[u8]) -> Result<(), i32> {
        let mut fields = service_query(service);
        fields.push((
            unsafe { CFString::wrap_under_get_rule(kSecAttrAccount) },
            CFString::from(account).into_CFType(),
        ));
        let attrs = [
            accessibility(),
            (
                unsafe { CFString::wrap_under_get_rule(kSecValueData) },
                CFData::from_buffer(bytes).into_CFType(),
            ),
        ];
        let query = CFDictionary::from_CFType_pairs(&fields);
        let updates = CFDictionary::from_CFType_pairs(&attrs);
        let mut status =
            unsafe { SecItemUpdate(query.as_concrete_TypeRef(), updates.as_concrete_TypeRef()) };
        if status == errSecItemNotFound {
            fields.extend(attrs);
            let item = CFDictionary::from_CFType_pairs(&fields);
            status = unsafe { SecItemAdd(item.as_concrete_TypeRef(), std::ptr::null_mut()) };
            if status == errSecDuplicateItem {
                status = unsafe {
                    SecItemUpdate(query.as_concrete_TypeRef(), updates.as_concrete_TypeRef())
                };
            }
        }
        if status == 0 {
            Ok(())
        } else {
            Err(status)
        }
    }
}

#[cfg(all(any(target_os = "ios", target_os = "macos"), not(test)))]
impl VaultStorage for KeychainStorage {
    fn load(&self) -> Result<Option<Vec<u8>>, BackendError> {
        Self::load_item(self.service, &self.account)
    }

    fn save(&self, bytes: &[u8]) -> Result<(), BackendError> {
        Self::save_item(self.service, &self.account, bytes)
    }

    fn read_named(&self, account: &str) -> Result<Option<Vec<u8>>, BackendError> {
        Self::load_item(self.named_service, account)
    }

    fn write_named(&self, account: &str, bytes: &[u8]) -> Result<(), BackendError> {
        Self::save_item(self.named_service, account, bytes)
    }

    fn remove_named(&self, account: &str) -> Result<(), BackendError> {
        Self::delete_item(self.named_service, account)
    }
}

#[derive(Default)]
pub struct MemoryVaultStorage {
    primary: Mutex<Option<Vec<u8>>>,
    named: Mutex<BTreeMap<String, Vec<u8>>>,
}

impl VaultStorage for MemoryVaultStorage {
    fn load(&self) -> Result<Option<Vec<u8>>, BackendError> {
        Ok(self.primary.lock().unwrap_or_else(|e| e.into_inner()).clone())
    }

    fn save(&self, bytes: &[u8]) -> Result<(), BackendError> {
        *self.primary.lock().unwrap_or_else(|e| e.into_inner()) = Some(bytes.to_vec());
        Ok(())
    }

    fn read_named(&self, account: &str) -> Result<Option<Vec<u8>>, BackendError> {
        Ok(self
            .named
            .lock()
            .unwrap_or_else(|e| e.into_inner())
            .get(account)
            .cloned())
    }

    fn write_named(&self, account: &str, bytes: &[u8]) -> Result<(), BackendError> {
        self.named
            .lock()
            .unwrap_or_else(|e| e.into_inner())
            .insert(account.to_owned(), bytes.to_vec());
        Ok(())
    }

    fn remove_named(&self, account: &str) -> Result<(), BackendError> {
        self.named
            .lock()
            .unwrap_or_else(|e| e.into_inner())
            .remove(account);
        Ok(())
    }
}

fn default_true() -> bool {
    true
}

#[derive(Clone, Debug, Default, Serialize, Deserialize, PartialEq, Eq)]
#[serde(rename_all = "camelCase")]
pub struct OmniChannelRecord {
    pub id: String,
    #[serde(default)]
    pub provider_type: String,
    #[serde(default)]
    pub name: String,
    #[serde(default = "default_true")]
    pub enabled: bool,
    #[serde(default)]
    pub order: u32,
}

#[derive(Clone, Default, Serialize, Deserialize)]
struct VaultDocument {
    metadata: CredentialMetadata,
    #[serde(default)]
    omni_channels: Vec<OmniChannelRecord>,
    values: Vec<(CredentialKey, String)>,
}

impl VaultDocument {
    fn marketplace_entries(&self) -> Vec<&(CredentialKey, String)> {
        self.values
            .iter()
            .filter(|(key, _)| key.namespace == CredentialNamespace::Marketplace)
            .collect()
    }
}

impl Drop for VaultDocument {
    fn drop(&mut self) {
        for (_, value) in &mut self.values {
            value.zeroize();
        }
    }
}

struct VaultInner {
    storage: Arc<dyn VaultStorage>,
    shared_account: Option<Arc<dyn VaultStorage>>,
    document: Mutex<VaultDocument>,
}

impl VaultInner {
    fn open(
        storage: Arc<dyn VaultStorage>,
        shared_account: Option<Arc<dyn VaultStorage>>,
    ) -> Result<Self, BackendError> {
        let mut document = match storage.load()? {
            Some(bytes) => {
                let bytes = Zeroizing::new(bytes);
                serde_json::from_slice::<VaultDocument>(&bytes).map_err(|_| {
                    BackendError::new(
                        BackendErrorCode::Persistence,
                        "invalid credential vault payload",
                    )
                })?
            }
            None => VaultDocument::default(),
        };
        if let Some(shared) = &shared_account {
            if let Some(bytes) = shared.load()? {
                let bytes = Zeroizing::new(bytes);
                let entries = serde_json::from_slice::<Vec<(CredentialKey, String)>>(&bytes)
                    .map_err(|_| {
                        BackendError::new(
                            BackendErrorCode::Persistence,
                            "invalid shared account credential payload",
                        )
                    })?;
                document.values.retain_mut(|(key, value)| {
                    let keep = key.namespace != CredentialNamespace::Marketplace;
                    if !keep {
                        value.zeroize();
                    }
                    keep
                });
                document.values.extend(
                    entries
                        .into_iter()
                        .filter(|(key, _)| key.namespace == CredentialNamespace::Marketplace),
                );
            }
        }
        Ok(Self {
            storage,
            shared_account,
            document: Mutex::new(document),
        })
    }

    fn read_document<T>(&self, f: impl FnOnce(&VaultDocument) -> T) -> T {
        let guard = self.document.lock().unwrap_or_else(|e| e.into_inner());
        f(&guard)
    }

    fn update<T>(&self, f: impl FnOnce(&mut VaultDocument) -> Result<T, BackendError>) -> Result<T, BackendError> {
        let mut guard = self.document.lock().unwrap_or_else(|e| e.into_inner());
        let mut draft = guard.clone();
        let output = f(&mut draft)?;
        if let Some(shared) = &self.shared_account {
            let previous = guard.marketplace_entries();
            let next = draft.marketplace_entries();
            if previous != next {
                let encoded = Zeroizing::new(serde_json::to_vec(&next).map_err(|_| {
                    BackendError::new(
                        BackendErrorCode::Persistence,
                        "failed to encode shared account credentials",
                    )
                })?);
                // Marketplace operations only change account secrets. Commit them
                // to the authoritative shared item without a second write.
                shared.save(&encoded)?;
                *guard = draft;
                return Ok(output);
            }
        }
        let serialized = Zeroizing::new(serde_json::to_vec(&draft).map_err(|_| {
            BackendError::new(
                BackendErrorCode::Persistence,
                "failed to encode credential vault",
            )
        })?);
        self.storage.save(&serialized)?;
        *guard = draft;
        Ok(output)
    }
}

fn upsert_value(values: &mut Vec<(CredentialKey, String)>, key: CredentialKey, value: String) {
    if let Some((_, existing)) = values.iter_mut().find(|(k, _)| k == &key) {
        existing.zeroize();
        *existing = value;
    } else {
        values.push((key, value));
    }
}

fn build_credential_configuration(
    doc: &VaultDocument,
    namespace: CredentialNamespace,
    channel_id: &str,
) -> CredentialConfiguration {
    let has = |account: &str| {
        doc.values.iter().any(|(k, v)| {
            k.namespace == namespace
                && k.provider_id.as_deref() == Some(channel_id)
                && k.account == account
                && !v.trim().is_empty()
        })
    };
    let get = |account: &str| {
        doc.values
            .iter()
            .find(|(k, v)| {
                k.namespace == namespace
                    && k.provider_id.as_deref() == Some(channel_id)
                    && k.account == account
                    && !v.trim().is_empty()
            })
            .map(|(_, v)| v.clone())
    };
    CredentialConfiguration {
        asr_api_key: has("asr.api_key"),
        asr_endpoint: has("asr.endpoint"),
        asr_model: has("asr.model"),
        volcengine_service: get("volcengine.service"),
        volcengine_auth_mode: get("volcengine.auth_mode"),
        volcengine_app_key: has("volcengine.app_key"),
        volcengine_access_key: has("volcengine.access_key"),
        volcengine_api_key: has("volcengine.api_key"),
        volcengine_resource_id: has("volcengine.resource_id"),
        xfyun_app_id: has("xfyun.app_id"),
        xfyun_api_key: has("xfyun.api_key"),
        tencent_cloud_app_id: has("tencent_cloud.app_id"),
        tencent_cloud_secret_id: has("tencent_cloud.secret_id"),
        tencent_cloud_secret_key: has("tencent_cloud.secret_key"),
        llm_api_key: has("ark.api_key"),
        llm_endpoint: has("ark.endpoint"),
        llm_api_key_required: false,
        llm_model: has("ark.model_id"),
        codex_oauth: false,
        omni_api_key: has("omni.api_key"),
        omni_endpoint: has("omni.endpoint"),
        omni_model: has("omni.model"),
    }
}

fn gate_mutation_error(
    err: openless_core::cloud_sync_e2ee_documents::DocumentError,
) -> BackendError {
    if err == openless_core::cloud_sync_e2ee_documents::DocumentError::SourceChanged {
        BackendError::new(BackendErrorCode::Busy, "sync restore is active")
    } else {
        BackendError::new(BackendErrorCode::InvalidState, err.to_string())
    }
}

struct VaultMetadataStore(Arc<VaultInner>);

impl CredentialMetadataStore for VaultMetadataStore {
    fn load_metadata(&self) -> BoxFuture<'static, Result<CredentialMetadata, BackendError>> {
        let vault = Arc::clone(&self.0);
        Box::pin(async move { Ok(vault.read_document(|doc| doc.metadata.clone())) })
    }

    fn save_metadata(
        &self,
        metadata: CredentialMetadata,
    ) -> BoxFuture<'static, Result<(), BackendError>> {
        let vault = Arc::clone(&self.0);
        Box::pin(async move {
            vault.update(|doc| {
                doc.metadata = metadata;
                Ok(())
            })
        })
    }

    fn channel_has_secrets(
        &self,
        kind: ChannelKind,
        channel_id: String,
    ) -> BoxFuture<'static, Result<bool, BackendError>> {
        let vault = Arc::clone(&self.0);
        let namespace = match kind {
            ChannelKind::Asr => CredentialNamespace::Asr,
            ChannelKind::Llm => CredentialNamespace::Llm,
        };
        Box::pin(async move {
            Ok(vault.read_document(|doc| {
                doc.values.iter().any(|(key, val)| {
                    key.namespace == namespace
                        && key.provider_id.as_deref() == Some(channel_id.as_str())
                        && !val.trim().is_empty()
                })
            }))
        })
    }
}

pub struct IosCredentialStore {
    vault: Arc<VaultInner>,
    directory: CredentialDirectory,
    sync_gate: Mutex<Option<Arc<SyncWriteGate>>>,
}

#[cfg(all(any(target_os = "ios", target_os = "macos"), not(test)))]
struct ResilientKeychainStorage {
    keychain: KeychainStorage,
    legacy_fallback_keychain: Option<KeychainStorage>,
    fallback: MemoryVaultStorage,
    use_fallback: std::sync::atomic::AtomicBool,
}

#[cfg(all(any(target_os = "ios", target_os = "macos"), not(test)))]
impl ResilientKeychainStorage {
    fn new(keychain: KeychainStorage, legacy_fallback_keychain: Option<KeychainStorage>) -> Self {
        Self {
            keychain,
            legacy_fallback_keychain,
            fallback: MemoryVaultStorage::default(),
            use_fallback: std::sync::atomic::AtomicBool::new(false),
        }
    }

    fn is_missing_entitlement(err: &BackendError) -> bool {
        // Only unsigned macOS development hosts may use volatile storage.
        cfg!(target_os = "macos") && err.message.contains("-34018")
    }
}

#[cfg(all(any(target_os = "ios", target_os = "macos"), not(test)))]
impl VaultStorage for ResilientKeychainStorage {
    fn load(&self) -> Result<Option<Vec<u8>>, BackendError> {
        if self.use_fallback.load(std::sync::atomic::Ordering::Acquire) {
            return self.fallback.load();
        }
        match self.keychain.load() {
            Ok(None) => match &self.legacy_fallback_keychain {
                Some(legacy) => legacy.load(),
                None => Ok(None),
            },
            Err(ref err) if Self::is_missing_entitlement(err) => {
                self.use_fallback.store(true, std::sync::atomic::Ordering::Release);
                self.fallback.load()
            }
            other => other,
        }
    }

    fn save(&self, bytes: &[u8]) -> Result<(), BackendError> {
        if self.use_fallback.load(std::sync::atomic::Ordering::Acquire) {
            return self.fallback.save(bytes);
        }
        match self.keychain.save(bytes) {
            Err(ref err) if Self::is_missing_entitlement(err) => {
                self.use_fallback.store(true, std::sync::atomic::Ordering::Release);
                self.fallback.save(bytes)
            }
            other => other,
        }
    }

    fn read_named(&self, account: &str) -> Result<Option<Vec<u8>>, BackendError> {
        if self.use_fallback.load(std::sync::atomic::Ordering::Acquire) {
            return self.fallback.read_named(account);
        }
        match self.keychain.read_named(account) {
            Err(ref err) if Self::is_missing_entitlement(err) => {
                self.use_fallback.store(true, std::sync::atomic::Ordering::Release);
                self.fallback.read_named(account)
            }
            other => other,
        }
    }

    fn write_named(&self, account: &str, bytes: &[u8]) -> Result<(), BackendError> {
        if self.use_fallback.load(std::sync::atomic::Ordering::Acquire) {
            return self.fallback.write_named(account, bytes);
        }
        match self.keychain.write_named(account, bytes) {
            Err(ref err) if Self::is_missing_entitlement(err) => {
                self.use_fallback.store(true, std::sync::atomic::Ordering::Release);
                self.fallback.write_named(account, bytes)
            }
            other => other,
        }
    }

    fn remove_named(&self, account: &str) -> Result<(), BackendError> {
        if self.use_fallback.load(std::sync::atomic::Ordering::Acquire) {
            return self.fallback.remove_named(account);
        }
        match self.keychain.remove_named(account) {
            Err(ref err) if Self::is_missing_entitlement(err) => {
                self.use_fallback.store(true, std::sync::atomic::Ordering::Release);
                self.fallback.remove_named(account)
            }
            other => other,
        }
    }
}

impl IosCredentialStore {
    #[cfg(all(any(target_os = "ios", target_os = "macos"), not(test)))]
    pub fn open_keychain(developer_mode: bool) -> Result<Self, BackendError> {
        #[cfg(target_os = "ios")]
        for service in [
            CREDENTIALS_KEYCHAIN_SERVICE,
            SHARED_ACCOUNT_KEYCHAIN_SERVICE,
            SYNC_SECRET_KEYCHAIN_SERVICE,
        ] {
            ios_keychain::upgrade_existing_items(service);
        }
        Self::with_storage(
            Arc::new(ResilientKeychainStorage::new(
                KeychainStorage::vault(developer_mode),
                Some(KeychainStorage::legacy_developer_vault()),
            )),
            Some(Arc::new(ResilientKeychainStorage::new(
                KeychainStorage::shared_account(),
                None,
            ))),
        )
    }

    #[cfg(not(all(any(target_os = "ios", target_os = "macos"), not(test))))]
    pub fn open_keychain(_developer_mode: bool) -> Result<Self, BackendError> {
        Self::in_memory()
    }

    #[allow(dead_code)]
    pub fn in_memory() -> Result<Self, BackendError> {
        Self::with_storage(Arc::new(MemoryVaultStorage::default()), None)
    }

    pub fn with_storage(
        storage: Arc<dyn VaultStorage>,
        shared_account: Option<Arc<dyn VaultStorage>>,
    ) -> Result<Self, BackendError> {
        let vault = Arc::new(VaultInner::open(storage, shared_account)?);
        let directory = CredentialDirectory::new(Arc::new(VaultMetadataStore(Arc::clone(&vault))));
        Ok(Self {
            vault,
            directory,
            sync_gate: Mutex::new(None),
        })
    }

    fn bound_gate(&self) -> Option<Arc<SyncWriteGate>> {
        self.sync_gate
            .lock()
            .unwrap_or_else(|e| e.into_inner())
            .clone()
    }

    /// Returns true if an ASR channel is a foreign desktop/non-iOS local model
    /// (such as macOS `experimental-sensevoice`, `local-whisper`, `local-qwen3*`,
    /// or Windows `foundry-local-whisper`) that cannot execute on iOS.
    pub fn is_foreign_local_asr_channel(id: &str, provider_type: &str) -> bool {
        if id == IOS_SENSEVOICE_CHANNEL_ID || id == APPLE_SPEECH_CHANNEL_ID {
            return false;
        }
        matches!(
            provider_type,
            "sherpa-onnx" | "foundry-local" | "foundry-whisper"
        ) || openless_core::cloud_sync_e2ee_documents::registry::is_device_channel(
            SyncNamespace::Asr,
            provider_type,
        )
    }

    /// Ensures the built-in local iOS ASR channels exist in metadata with
    /// stable IDs (`"ios-sensevoice"` backed by `"sherpa-onnx-local"` and
    /// `"apple-speech"` backed by `"apple-speech"`), purges any leaked foreign
    /// desktop-local ASR channels from older sync snapshots, and preserves
    /// whichever valid ASR provider the user has already selected.
    pub fn ensure_local_asr_channels(&self) -> Result<(), BackendError> {
        let needs_update = self.vault.read_document(|doc| {
            let channels = doc.metadata.list_channels(ChannelKind::Asr);
            !channels.iter().any(|c| c.id == IOS_SENSEVOICE_CHANNEL_ID)
                || !channels.iter().any(|c| c.id == APPLE_SPEECH_CHANNEL_ID)
                || channels
                    .iter()
                    .any(|c| Self::is_foreign_local_asr_channel(&c.id, &c.provider_type))
        });
        if !needs_update {
            return Ok(());
        }
        self.vault.update(|doc| {
            Self::normalize_local_asr_channels(doc);
            Ok(())
        })
    }

    fn normalize_local_asr_channels(doc: &mut VaultDocument) {
        let mut asr_channels = doc.metadata.raw_channels(ChannelKind::Asr).to_vec();
        let removed_ids: BTreeSet<String> = asr_channels
            .iter()
            .filter(|c| Self::is_foreign_local_asr_channel(&c.id, &c.provider_type))
            .map(|c| c.id.clone())
            .collect();
        if !removed_ids.is_empty() {
            asr_channels.retain(|c| !removed_ids.contains(&c.id));
            doc.values.retain(|(key, _)| {
                !(key.namespace == CredentialNamespace::Asr
                    && key
                        .provider_id
                        .as_deref()
                        .is_some_and(|pid| removed_ids.contains(pid)))
            });
        }
        let llm_channels = doc.metadata.raw_channels(ChannelKind::Llm).to_vec();
        let mut active_asr = doc.metadata.active_provider(ProviderSlot::Asr);
        if removed_ids.contains(&active_asr) {
            active_asr = APPLE_SPEECH_CHANNEL_ID.into();
        }
        let active_llm = doc.metadata.active_provider(ProviderSlot::Llm);
        let active_omni = doc.metadata.active_provider(ProviderSlot::Omni);
        let revision = doc.metadata.revision();

        let next_order = |list: &[ChannelSummary]| {
            list.iter()
                .map(|c| c.order)
                .max()
                .map(|v| v.saturating_add(1))
                .unwrap_or(0)
        };

        if !asr_channels.iter().any(|c| c.id == APPLE_SPEECH_CHANNEL_ID) {
            let order = next_order(&asr_channels);
            asr_channels.push(ChannelSummary {
                id: APPLE_SPEECH_CHANNEL_ID.into(),
                name: "Apple 语音识别".into(),
                provider_type: APPLE_SPEECH_PROVIDER_TYPE.into(),
                enabled: true,
                order,
                last_test: None,
            });
        }
        if !asr_channels.iter().any(|c| c.id == IOS_SENSEVOICE_CHANNEL_ID) {
            let order = next_order(&asr_channels);
            asr_channels.push(ChannelSummary {
                id: IOS_SENSEVOICE_CHANNEL_ID.into(),
                name: "SenseVoice (本机)".into(),
                provider_type: IOS_SENSEVOICE_PROVIDER_TYPE.into(),
                enabled: true,
                order,
                last_test: None,
            });
        }

        doc.metadata = CredentialMetadata::from_parts(
            asr_channels,
            llm_channels,
            active_asr,
            active_llm,
            active_omni,
            revision,
        );
    }

    pub fn list_omni_channels(&self) -> Vec<OmniChannelRecord> {
        self.vault.read_document(|doc| {
            let mut list = doc.omni_channels.clone();
            // Also surface any Omni provider IDs that exist solely via credentials.
            let mut known: BTreeSet<String> = list.iter().map(|c| c.id.clone()).collect();
            for (key, value) in &doc.values {
                if key.namespace == CredentialNamespace::Omni && !value.trim().is_empty() {
                    if let Some(id) = &key.provider_id {
                        if known.insert(id.clone()) {
                            let order = list.len() as u32;
                            list.push(OmniChannelRecord {
                                id: id.clone(),
                                provider_type: id.clone(),
                                name: id.clone(),
                                enabled: true,
                                order,
                            });
                        }
                    }
                }
            }
            list.sort_by_key(|c| (c.order, c.id.clone()));
            list
        })
    }

    pub fn upsert_omni_channel(&self, record: OmniChannelRecord) -> Result<(), BackendError> {
        let permit = match self.bound_gate() {
            Some(gate) => Some(gate.begin_mutation().map_err(gate_mutation_error)?),
            None => None,
        };
        let result = self.vault.update(|doc| {
            if let Some(existing) = doc.omni_channels.iter_mut().find(|c| c.id == record.id) {
                *existing = record;
            } else {
                doc.omni_channels.push(record);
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
        result
    }

    pub fn delete_omni_channel(&self, id: &str) -> Result<(), BackendError> {
        let permit = match self.bound_gate() {
            Some(gate) => Some(gate.begin_mutation().map_err(gate_mutation_error)?),
            None => None,
        };
        let result = self.vault.update(|doc| {
            doc.omni_channels.retain(|c| c.id != id);
            doc.values.retain(|(key, _)| {
                !(key.namespace == CredentialNamespace::Omni
                    && key.provider_id.as_deref() == Some(id))
            });
            if doc.metadata.active_provider(ProviderSlot::Omni) == id {
                let fallback = doc
                    .omni_channels
                    .iter()
                    .find(|c| c.enabled)
                    .map(|c| c.id.clone())
                    .unwrap_or_default();
                let asr_channels = doc.metadata.raw_channels(ChannelKind::Asr).to_vec();
                let llm_channels = doc.metadata.raw_channels(ChannelKind::Llm).to_vec();
                let asr = doc.metadata.active_provider(ProviderSlot::Asr);
                let llm = doc.metadata.active_provider(ProviderSlot::Llm);
                doc.metadata = CredentialMetadata::from_parts(
                    asr_channels,
                    llm_channels,
                    asr,
                    llm,
                    fallback,
                    doc.metadata.revision().saturating_add(1),
                );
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
        result
    }

    /// Returns safe, redacted public configuration fields for a channel plus
    /// whether a secret API key/credential is configured. Never exposes secrets.
    pub fn channel_public_summary(
        &self,
        namespace: SyncNamespace,
        channel_id: &str,
    ) -> (BTreeMap<String, String>, bool) {
        let cred_ns = match namespace {
            SyncNamespace::Asr => CredentialNamespace::Asr,
            SyncNamespace::Llm => CredentialNamespace::Llm,
            SyncNamespace::Omni => CredentialNamespace::Omni,
        };
        self.vault.read_document(|doc| {
            let mut public = BTreeMap::new();
            let mut has_secret = false;
            for (key, value) in &doc.values {
                if key.namespace == cred_ns
                    && key.provider_id.as_deref() == Some(channel_id)
                    && !value.trim().is_empty()
                {
                    if public_credential_account(namespace, &key.account)
                        && public_credential_value_safe(&key.account, value)
                    {
                        public.insert(key.account.clone(), value.clone());
                    } else {
                        has_secret = true;
                    }
                }
            }
            (public, has_secret)
        })
    }

    pub fn credential_configuration(
        &self,
        namespace: CredentialNamespace,
        channel_id: &str,
    ) -> CredentialConfiguration {
        self.vault
            .read_document(|doc| build_credential_configuration(doc, namespace, channel_id))
    }

    pub fn cached_endpoint(
        &self,
        namespace: CredentialNamespace,
        channel_id: &str,
    ) -> Option<String> {
        const KEYS: [&str; 4] = ["ark.endpoint", "omni.endpoint", "llm.endpoint", "openai.endpoint"];
        self.vault.read_document(|doc| {
            for key in KEYS {
                if let Some((_, val)) = doc.values.iter().find(|(k, v)| {
                    k.namespace == namespace
                        && k.provider_id.as_deref() == Some(channel_id)
                        && k.account == key
                        && !v.trim().is_empty()
                }) {
                    let trimmed = val.trim();
                    if trimmed.starts_with("https://") || trimmed.starts_with("http://") {
                        return Some(trimmed.to_owned());
                    }
                }
            }
            None
        })
    }

    pub(crate) fn export_sync_credentials_inner(&self) -> SyncCredentials {
        self.vault.read_document(|doc| {
            let mut channels = Vec::new();
            let mut credentials = Vec::new();

            let active_asr = doc.metadata.active_provider(ProviderSlot::Asr);
            let active_llm = doc.metadata.active_provider(ProviderSlot::Llm);
            let active_omni = doc.metadata.active_provider(ProviderSlot::Omni);

            let collect_accounts = |ns: SyncNamespace, channel_id: &str| -> BTreeMap<String, String> {
                let cred_ns = match ns {
                    SyncNamespace::Asr => CredentialNamespace::Asr,
                    SyncNamespace::Llm => CredentialNamespace::Llm,
                    SyncNamespace::Omni => CredentialNamespace::Omni,
                };
                let allowed = credential_accounts(ns);
                let mut accounts = BTreeMap::new();
                for (key, value) in &doc.values {
                    if key.namespace == cred_ns
                        && key.provider_id.as_deref() == Some(channel_id)
                        && allowed.contains(&key.account.as_str())
                    {
                        accounts.insert(key.account.clone(), value.clone());
                    }
                }
                accounts
            };

            let public_config = |ns: SyncNamespace, accounts: &BTreeMap<String, String>| {
                accounts
                    .iter()
                    .filter(|(account, value)| {
                        public_credential_account(ns, account)
                            && public_credential_value_safe(account, value)
                    })
                    .map(|(k, v)| (k.clone(), v.clone()))
                    .collect::<BTreeMap<String, String>>()
            };

            for (kind, ns, active_id) in [
                (ChannelKind::Asr, SyncNamespace::Asr, active_asr.as_str()),
                (ChannelKind::Llm, SyncNamespace::Llm, active_llm.as_str()),
            ] {
                for ch in doc.metadata.raw_channels(kind) {
                    // Never export iOS device-local ASR engines (SenseVoice / Apple Speech) into
                    // cross-device E2EE cloud sync.
                    if kind == ChannelKind::Asr
                        && (matches!(
                            ch.id.as_str(),
                            IOS_SENSEVOICE_CHANNEL_ID | APPLE_SPEECH_CHANNEL_ID
                        ) || matches!(
                            ch.provider_type.as_str(),
                            IOS_SENSEVOICE_PROVIDER_TYPE | APPLE_SPEECH_PROVIDER_TYPE
                        ))
                    {
                        continue;
                    }
                    let accounts = collect_accounts(ns, &ch.id);
                    let configuration = public_config(ns, &accounts);
                    channels.push(SyncChannel {
                        id: ch.id.clone(),
                        namespace: ns,
                        provider_type: ch.provider_type.clone(),
                        name: ch.name.clone(),
                        enabled: ch.enabled,
                        order: ch.order,
                        active: ch.id == active_id && ch.enabled,
                        configuration,
                    });
                    credentials.push(SyncCredentialRecord {
                        channel_id: ch.id.clone(),
                        namespace: ns,
                        accounts,
                    });
                }
            }

            for omni in &doc.omni_channels {
                let accounts = collect_accounts(SyncNamespace::Omni, &omni.id);
                let configuration = public_config(SyncNamespace::Omni, &accounts);
                channels.push(SyncChannel {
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
                    active: omni.id == active_omni && omni.enabled,
                    configuration,
                });
                credentials.push(SyncCredentialRecord {
                    channel_id: omni.id.clone(),
                    namespace: SyncNamespace::Omni,
                    accounts,
                });
            }

            SyncCredentials {
                channels,
                credentials,
            }
        })
    }

    fn replace_sync_credentials_inner(
        &self,
        snapshot: SyncCredentials,
    ) -> Result<(), BackendError> {
        snapshot.validate()?;
        self.vault.update(|doc| {
            let mut asr_channels = Vec::new();
            let mut llm_channels = Vec::new();
            let mut omni_channels = Vec::new();
            let mut active_asr = APPLE_SPEECH_CHANNEL_ID.to_owned();
            let mut active_llm = String::new();
            let mut active_omni = String::new();

            for ch in &snapshot.channels {
                match ch.namespace {
                    SyncNamespace::Asr => {
                        // Never import desktop-only local ASR channels (e.g. macOS sherpa-onnx/foundry/whisper)
                        // into iOS's channel list; iOS owns its own local engines.
                        if Self::is_foreign_local_asr_channel(&ch.id, &ch.provider_type) {
                            continue;
                        }
                        if ch.active {
                            active_asr = ch.id.clone();
                        }
                        asr_channels.push(ChannelSummary {
                            id: ch.id.clone(),
                            name: ch.name.clone(),
                            provider_type: ch.provider_type.clone(),
                            enabled: ch.enabled,
                            order: ch.order,
                            last_test: None,
                        });
                    }
                    SyncNamespace::Llm => {
                        if ch.active {
                            active_llm = ch.id.clone();
                        }
                        llm_channels.push(ChannelSummary {
                            id: ch.id.clone(),
                            name: ch.name.clone(),
                            provider_type: ch.provider_type.clone(),
                            enabled: ch.enabled,
                            order: ch.order,
                            last_test: None,
                        });
                    }
                    SyncNamespace::Omni => {
                        if ch.active {
                            active_omni = ch.id.clone();
                        }
                        omni_channels.push(OmniChannelRecord {
                            id: ch.id.clone(),
                            provider_type: ch.provider_type.clone(),
                            name: ch.name.clone(),
                            enabled: ch.enabled,
                            order: ch.order,
                        });
                    }
                }
            }

            // Preserve non-provider namespaces (Marketplace, Application, etc.).
            doc.values.retain(|(key, _)| {
                !matches!(
                    key.namespace,
                    CredentialNamespace::Asr
                        | CredentialNamespace::Llm
                        | CredentialNamespace::Omni
                )
            });

            for record in &snapshot.credentials {
                let ns = match record.namespace {
                    SyncNamespace::Asr => {
                        if !asr_channels
                            .iter()
                            .any(|channel| channel.id == record.channel_id)
                        {
                            continue;
                        }
                        CredentialNamespace::Asr
                    }
                    SyncNamespace::Llm => CredentialNamespace::Llm,
                    SyncNamespace::Omni => CredentialNamespace::Omni,
                };
                for (account, value) in &record.accounts {
                    let key = CredentialKey::new(
                        ns,
                        Some(record.channel_id.clone()),
                        account.clone(),
                    )?;
                    upsert_value(&mut doc.values, key, value.clone());
                }
            }

            doc.metadata = CredentialMetadata::from_parts(
                asr_channels,
                llm_channels,
                active_asr,
                active_llm,
                active_omni,
                doc.metadata.revision().saturating_add(1),
            );
            doc.omni_channels = omni_channels;
            Self::normalize_local_asr_channels(doc);
            Ok(())
        })
    }
}

impl CredentialStore for IosCredentialStore {
    fn bind_sync_gate(&self, gate: Arc<SyncWriteGate>) -> Result<(), BackendError> {
        *self.sync_gate.lock().unwrap_or_else(|e| e.into_inner()) = Some(gate);
        Ok(())
    }

    fn export_sync_credentials_readonly(
        &self,
    ) -> BoxFuture<'static, Result<SyncCredentials, BackendError>> {
        let snapshot = self.export_sync_credentials_inner();
        Box::pin(async move { Ok(snapshot) })
    }

    fn export_sync_credentials(
        &self,
        _permit: &ExclusivePermit,
    ) -> BoxFuture<'static, Result<SyncCredentials, BackendError>> {
        let snapshot = self.export_sync_credentials_inner();
        Box::pin(async move { Ok(snapshot) })
    }

    fn replace_sync_credentials(
        &self,
        snapshot: SyncCredentials,
        _permit: &ExclusivePermit,
    ) -> BoxFuture<'static, Result<(), BackendError>> {
        let result = self.replace_sync_credentials_inner(snapshot);
        Box::pin(async move { result })
    }

    fn read_sync_secret(
        &self,
        account: SyncSecretAccount,
    ) -> BoxFuture<'static, Result<Option<SecretValue>, BackendError>> {
        let vault = Arc::clone(&self.vault);
        Box::pin(async move {
            let bytes = vault.storage.read_named(account.as_str())?;
            Ok(bytes.and_then(|raw| String::from_utf8(raw).ok()).map(SecretValue::new))
        })
    }

    fn write_sync_secret(
        &self,
        account: SyncSecretAccount,
        value: SecretValue,
    ) -> BoxFuture<'static, Result<(), BackendError>> {
        let vault = Arc::clone(&self.vault);
        Box::pin(async move {
            vault
                .storage
                .write_named(account.as_str(), value.expose_secret().as_bytes())
        })
    }

    fn remove_sync_secret(
        &self,
        account: SyncSecretAccount,
    ) -> BoxFuture<'static, Result<(), BackendError>> {
        let vault = Arc::clone(&self.vault);
        Box::pin(async move { vault.storage.remove_named(account.as_str()) })
    }

    fn status(
        &self,
        preferences: UserPreferences,
    ) -> BoxFuture<'static, Result<CredentialsStatus, BackendError>> {
        let vault = Arc::clone(&self.vault);
        Box::pin(async move {
            let status = vault.read_document(|doc| {
                let asr_channels = doc.metadata.list_channels(ChannelKind::Asr);
                let active_asr_id = {
                    let id = doc.metadata.active_provider(ProviderSlot::Asr);
                    if id.is_empty() {
                        preferences.active_asr_provider.clone()
                    } else {
                        id
                    }
                };
                let active_asr_type = asr_channels
                    .iter()
                    .find(|c| c.id == active_asr_id)
                    .map(|c| c.provider_type.as_str())
                    .unwrap_or(active_asr_id.as_str());

                let llm_channels = doc.metadata.list_channels(ChannelKind::Llm);
                let active_llm_id = {
                    let id = doc.metadata.active_provider(ProviderSlot::Llm);
                    if id.is_empty() {
                        preferences.active_llm_provider.clone()
                    } else {
                        id
                    }
                };
                let active_llm_type = llm_channels
                    .iter()
                    .find(|c| c.id == active_llm_id)
                    .map(|c| c.provider_type.as_str())
                    .unwrap_or(active_llm_id.as_str());

                let active_omni_id = {
                    let id = doc.metadata.active_provider(ProviderSlot::Omni);
                    if id.is_empty() {
                        preferences.active_omni_provider.clone()
                    } else {
                        id
                    }
                };
                let active_omni_type = doc
                    .omni_channels
                    .iter()
                    .find(|c| c.id == active_omni_id)
                    .map(|c| c.provider_type.as_str())
                    .filter(|t| !t.is_empty())
                    .unwrap_or(active_omni_id.as_str());

                let local_ready = matches!(
                    active_asr_type,
                    IOS_SENSEVOICE_PROVIDER_TYPE | APPLE_SPEECH_PROVIDER_TYPE
                )
                .then_some(true);
                let asr_cfg =
                    build_credential_configuration(doc, CredentialNamespace::Asr, &active_asr_id);
                let asr_configured =
                    provider_rules::asr_configured(active_asr_type, &asr_cfg, local_ready);

                let llm_cfg =
                    build_credential_configuration(doc, CredentialNamespace::Llm, &active_llm_id);
                let llm_configured = !active_llm_id.is_empty()
                    && provider_rules::llm_configured(active_llm_type, &llm_cfg);

                let omni_cfg =
                    build_credential_configuration(doc, CredentialNamespace::Omni, &active_omni_id);
                let omni_configured = !active_omni_id.is_empty()
                    && provider_rules::omni_configured(active_omni_type, &omni_cfg);

                CredentialsStatus {
                    asr_configured,
                    llm_configured,
                    omni_configured,
                    ..CredentialsStatus::default()
                }
            });
            Ok(status)
        })
    }

    fn read(
        &self,
        key: CredentialKey,
    ) -> BoxFuture<'static, Result<Option<SecretValue>, BackendError>> {
        let vault = Arc::clone(&self.vault);
        Box::pin(async move {
            Ok(vault.read_document(|doc| {
                doc.values
                    .iter()
                    .find(|(k, _)| k == &key)
                    .map(|(_, value)| SecretValue::new(value.clone()))
            }))
        })
    }

    fn write(
        &self,
        key: CredentialKey,
        value: SecretValue,
    ) -> BoxFuture<'static, Result<(), BackendError>> {
        let vault = Arc::clone(&self.vault);
        let gate = self.bound_gate();
        let track_sync = matches!(
            key.namespace,
            CredentialNamespace::Asr | CredentialNamespace::Llm | CredentialNamespace::Omni
        );
        Box::pin(async move {
            let permit = if track_sync {
                match gate {
                    Some(gate) => Some(gate.begin_mutation().map_err(gate_mutation_error)?),
                    None => None,
                }
            } else {
                None
            };
            let result = vault.update(|doc| {
                if key.namespace == CredentialNamespace::Omni {
                    if let Some(id) = &key.provider_id {
                        if !doc.omni_channels.iter().any(|c| c.id == *id) {
                            let order = doc.omni_channels.len() as u32;
                            doc.omni_channels.push(OmniChannelRecord {
                                id: id.clone(),
                                provider_type: id.clone(),
                                name: id.clone(),
                                enabled: true,
                                order,
                            });
                        }
                    }
                }
                upsert_value(&mut doc.values, key, value.into_exposed());
                Ok(())
            });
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

    fn remove(&self, key: CredentialKey) -> BoxFuture<'static, Result<(), BackendError>> {
        let vault = Arc::clone(&self.vault);
        let gate = self.bound_gate();
        let track_sync = matches!(
            key.namespace,
            CredentialNamespace::Asr | CredentialNamespace::Llm | CredentialNamespace::Omni
        );
        Box::pin(async move {
            let permit = if track_sync {
                match gate {
                    Some(gate) => Some(gate.begin_mutation().map_err(gate_mutation_error)?),
                    None => None,
                }
            } else {
                None
            };
            let result = vault.update(|doc| {
                doc.values.retain(|(k, _)| k != &key);
                Ok(())
            });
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
        let gate = self.bound_gate();
        Box::pin(async move {
            let permit = match gate {
                Some(gate) => Some(gate.begin_mutation().map_err(gate_mutation_error)?),
                None => None,
            };
            let result = directory.mutate_channel(mutation).await;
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
        provider_id: String,
    ) -> BoxFuture<'static, Result<(), BackendError>> {
        let directory = self.directory.clone();
        let vault = Arc::clone(&self.vault);
        let gate = self.bound_gate();
        Box::pin(async move {
            let permit = match gate {
                Some(gate) => Some(gate.begin_mutation().map_err(gate_mutation_error)?),
                None => None,
            };
            let result = directory.set_active_provider(slot, provider_id.clone()).await;
            if result.is_ok() && slot == ProviderSlot::Omni && !provider_id.is_empty() {
                let _ = vault.update(|doc| {
                    if let Some(entry) = doc.omni_channels.iter_mut().find(|c| c.id == provider_id)
                    {
                        entry.enabled = true;
                    }
                    Ok(())
                });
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
mod tests {
    use super::*;

    struct LockedStorage;

    impl VaultStorage for LockedStorage {
        fn load(&self) -> Result<Option<Vec<u8>>, BackendError> {
            Err(BackendError::new(
                BackendErrorCode::Platform,
                "credential Keychain read failed (-25308)",
            ))
        }

        fn save(&self, _: &[u8]) -> Result<(), BackendError> {
            panic!("a locked credential vault must never be written")
        }

        fn read_named(&self, _: &str) -> Result<Option<Vec<u8>>, BackendError> {
            unreachable!()
        }

        fn write_named(&self, _: &str, _: &[u8]) -> Result<(), BackendError> {
            unreachable!()
        }

        fn remove_named(&self, _: &str) -> Result<(), BackendError> {
            unreachable!()
        }
    }

    #[test]
    fn locked_keychain_error_is_propagated_for_primary_and_shared_vaults() {
        let primary = Arc::new(MemoryVaultStorage::default());
        for (store, shared) in [
            (Arc::new(LockedStorage) as Arc<dyn VaultStorage>, None),
            (
                primary.clone() as Arc<dyn VaultStorage>,
                Some(Arc::new(LockedStorage) as Arc<dyn VaultStorage>),
            ),
        ] {
            let error = IosCredentialStore::with_storage(store, shared)
                .err()
                .unwrap();
            assert_eq!(error.code, BackendErrorCode::Platform);
            assert!(error.message.contains("-25308"));
        }
        assert!(primary.load().unwrap().is_none());
    }

    #[test]
    fn unreadable_primary_or_shared_vault_is_never_replaced() {
        let broken = Arc::new(MemoryVaultStorage::default());
        broken.save(b"invalid").unwrap();
        let primary = Arc::new(MemoryVaultStorage::default());
        assert!(IosCredentialStore::with_storage(broken.clone(), None).is_err());
        assert!(IosCredentialStore::with_storage(primary.clone(), Some(broken.clone())).is_err());
        assert_eq!(broken.load().unwrap().unwrap(), b"invalid");
        assert!(primary.load().unwrap().is_none());
    }

    #[test]
    fn desktop_local_restore_keeps_apple_active_and_discards_foreign_secrets() {
        let store = IosCredentialStore::in_memory().unwrap();
        let namespace = SyncNamespace::Asr;
        let id = "local-whisper".to_owned();
        store
            .replace_sync_credentials_inner(SyncCredentials {
                channels: vec![SyncChannel {
                    namespace,
                    id: id.clone(),
                    provider_type: id.clone(),
                    name: id.clone(),
                    enabled: true,
                    order: 12,
                    active: true,
                    configuration: BTreeMap::new(),
                }],
                credentials: vec![SyncCredentialRecord {
                    namespace,
                    channel_id: id.clone(),
                    accounts: BTreeMap::from([(
                        credential_accounts(namespace)[0].to_owned(),
                        "test".into(),
                    )]),
                }],
            })
            .unwrap();
        store.vault.read_document(|doc| {
            assert_eq!(
                doc.metadata.active_provider(ProviderSlot::Asr),
                APPLE_SPEECH_CHANNEL_ID
            );
            assert_eq!(doc.metadata.raw_channels(ChannelKind::Asr).len(), 2);
            assert!(doc.values.is_empty());
        });
    }
}
