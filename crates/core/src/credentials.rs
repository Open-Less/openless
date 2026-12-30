use std::collections::HashMap;
use std::fmt;
use std::sync::RwLock;

use futures_util::future::BoxFuture;
use zeroize::Zeroize;

use crate::errors::{BackendError, BackendErrorCode};
use crate::shared_types::{CredentialsStatus, UserPreferences};

pub use crate::local_documents::{
    ChannelRecord as SyncChannel, ProviderCredentialRecord as SyncCredentialRecord, SyncNamespace,
};
pub use crate::local_store::gate::{ChangeOrigin, ExclusivePermit, MutationPermit, SyncWriteGate};

/// A single coherent native vault capture. It deliberately has no serde support:
/// only the explicit encrypted document exporter may serialize provider secrets.
#[derive(Clone, PartialEq, Eq)]
pub struct SyncCredentials {
    pub channels: Vec<SyncChannel>,
    pub credentials: Vec<SyncCredentialRecord>,
}

impl SyncCredentials {
    pub fn validate(&self) -> Result<(), BackendError> {
        crate::local_documents::validate_credential_set(&self.channels, &self.credentials).map_err(
            |_| {
                BackendError::new(
                    BackendErrorCode::InvalidArgument,
                    "invalid encrypted sync credential set",
                )
            },
        )
    }
}

impl fmt::Debug for SyncCredentials {
    fn fmt(&self, formatter: &mut fmt::Formatter<'_>) -> fmt::Result {
        formatter.write_str("SyncCredentials([REDACTED])")
    }
}

/// Only two app-owned E2EE key namespaces may reach the system-secret adapter.
/// The digest binds native service/account/vault/key/device context; callers can
/// never use this interface to enumerate or read arbitrary Keychain accounts.
#[derive(Clone, PartialEq, Eq, Hash)]
pub struct SyncSecretAccount(String);

impl SyncSecretAccount {
    pub fn new(value: impl Into<String>) -> Result<Self, BackendError> {
        let value = value.into();
        if matches!(
            value.as_str(),
            "sync.device_seed" | "sync.dav_password" | "sync.session_token"
        ) {
            return Ok(Self(value));
        }
        let suffix = value.strip_prefix("cloud-sync.e2ee.local.");
        if !suffix.is_some_and(|digest| {
            digest.len() == 64
                && digest
                    .bytes()
                    .all(|byte| byte.is_ascii_digit() || (b'a'..=b'f').contains(&byte))
        }) {
            return Err(BackendError::new(
                BackendErrorCode::InvalidArgument,
                "invalid local encrypted sync key account",
            ));
        }
        Ok(Self(value))
    }

    pub fn as_str(&self) -> &str {
        &self.0
    }
}

impl fmt::Debug for SyncSecretAccount {
    fn fmt(&self, formatter: &mut fmt::Formatter<'_>) -> fmt::Result {
        formatter.write_str("SyncSecretAccount([REDACTED])")
    }
}

macro_rules! provider_identifier {
    ($name:ident, $label:literal) => {
        #[derive(Debug, Clone, PartialEq, Eq, Hash, PartialOrd, Ord, serde::Serialize)]
        #[serde(transparent)]
        pub struct $name(String);

        impl $name {
            pub fn new(value: impl Into<String>) -> Result<Self, BackendError> {
                let value = value.into();
                let value = value.trim();
                if value.is_empty() {
                    return Err(BackendError::new(
                        BackendErrorCode::InvalidArgument,
                        concat!($label, " must not be blank"),
                    ));
                }
                Ok(Self(value.to_string()))
            }

            pub fn as_str(&self) -> &str {
                &self.0
            }

            pub fn into_inner(self) -> String {
                self.0
            }
        }

        impl std::fmt::Display for $name {
            fn fmt(&self, formatter: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
                formatter.write_str(&self.0)
            }
        }

        impl<'de> serde::Deserialize<'de> for $name {
            fn deserialize<D>(deserializer: D) -> Result<Self, D::Error>
            where
                D: serde::Deserializer<'de>,
            {
                let value = <String as serde::Deserialize>::deserialize(deserializer)?;
                Self::new(value).map_err(serde::de::Error::custom)
            }
        }
    };
}

provider_identifier!(ProviderChannelId, "provider channel id");
provider_identifier!(ProviderType, "provider type");

pub const ASR_API_KEY_ACCOUNT: &str = "asr.api_key";
pub const ASR_ENDPOINT_ACCOUNT: &str = "asr.endpoint";
pub const ASR_MODEL_ACCOUNT: &str = "asr.model";
pub const ASR_VOCABULARY_ID_ACCOUNT: &str = "asr.vocabulary_id";
pub const ASR_ADVANCED_CONFIG_ACCOUNT: &str = "asr.advanced_config";
pub const VOLCENGINE_APP_KEY_ACCOUNT: &str = "volcengine.app_key";
pub const VOLCENGINE_ACCESS_KEY_ACCOUNT: &str = "volcengine.access_key";
pub const VOLCENGINE_RESOURCE_ID_ACCOUNT: &str = "volcengine.resource_id";
pub const VOLCENGINE_SERVICE_ACCOUNT: &str = "volcengine.service";
pub const VOLCENGINE_AUTH_MODE_ACCOUNT: &str = "volcengine.auth_mode";
pub const VOLCENGINE_API_KEY_ACCOUNT: &str = "volcengine.api_key";
pub const XFYUN_APP_ID_ACCOUNT: &str = "xfyun.app_id";
pub const XFYUN_API_KEY_ACCOUNT: &str = "xfyun.api_key";
pub const TENCENT_CLOUD_APP_ID_ACCOUNT: &str = "tencent_cloud.app_id";
pub const TENCENT_CLOUD_SECRET_ID_ACCOUNT: &str = "tencent_cloud.secret_id";
pub const TENCENT_CLOUD_SECRET_KEY_ACCOUNT: &str = "tencent_cloud.secret_key";
pub const LLM_API_KEY_ACCOUNT: &str = "ark.api_key";
pub const LLM_MODEL_ACCOUNT: &str = "ark.model_id";
pub const LLM_ENDPOINT_ACCOUNT: &str = "ark.endpoint";
pub const LLM_EXTRA_HEADERS_ACCOUNT: &str = "ark.extra_headers";
pub const LLM_TEMPERATURE_ACCOUNT: &str = "ark.temperature";
pub const OMNI_API_KEY_ACCOUNT: &str = "omni.api_key";
pub const OMNI_ENDPOINT_ACCOUNT: &str = "omni.endpoint";
pub const OMNI_MODEL_ACCOUNT: &str = "omni.model";
pub const OMNI_EXTRA_HEADERS_ACCOUNT: &str = "omni.extra_headers";
pub const OMNI_TEMPERATURE_ACCOUNT: &str = "omni.temperature";
pub const OMNI_REALTIME_OPTIONS_ACCOUNT: &str = "omni.realtime_options";
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, serde::Serialize, serde::Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum ChannelKind {
    Asr,
    Llm,
}

impl ChannelKind {
    pub fn parse(value: &str) -> Result<Self, BackendError> {
        match value {
            "asr" => Ok(Self::Asr),
            "llm" => Ok(Self::Llm),
            other => Err(BackendError::new(
                BackendErrorCode::InvalidArgument,
                format!("unknown channel kind: {other}"),
            )),
        }
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, serde::Serialize, serde::Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum ProviderSlot {
    Asr,
    Llm,
    Omni,
}

pub fn is_retired_asr_provider(provider: &str, retired_types: &[&str]) -> bool {
    retired_types.contains(&provider)
}

use openless_domain::channel::normalize_channel_order;
pub use openless_domain::channel::{
    first_enabled_channel, promote_channel, ChannelSummary, ChannelTestSummary, ProviderBinding,
    Selection,
};

impl ProviderSlot {
    pub(crate) fn channel_kind(self) -> Option<ChannelKind> {
        match self {
            Self::Asr => Some(ChannelKind::Asr),
            Self::Llm => Some(ChannelKind::Llm),
            Self::Omni => None,
        }
    }
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum ChannelMutation {
    RegisterExperimentalAsr {
        model: crate::experimental_asr::ExperimentalAsrModel,
    },
    InvalidateTest {
        kind: ChannelKind,
        id: String,
    },
    InvalidateTests {
        kind: ChannelKind,
    },
    /// Enable/select a downloaded local model's channel in one metadata revision.
    /// This mutation never prepares or loads the runtime.
    ActivateLocalAsr {
        id: Option<String>,
        provider_type: String,
    },
    Create {
        kind: ChannelKind,
        provider_type: String,
        name: String,
    },
    /// Reserve an ID without making a new route available before provisioning finishes.
    CreateDisabled {
        kind: ChannelKind,
        provider_type: String,
        name: String,
    },
    SetProviderType {
        kind: ChannelKind,
        id: String,
        provider_type: String,
    },
    DeleteIfBlank {
        kind: ChannelKind,
        id: String,
    },
    Rename {
        kind: ChannelKind,
        id: String,
        name: String,
    },
    Delete {
        kind: ChannelKind,
        id: String,
    },
    DeleteMatching {
        kind: ChannelKind,
        target: ChannelSummary,
    },
    RecordMatchingTest {
        kind: ChannelKind,
        binding: ProviderBinding,
        test: ChannelTestSummary,
    },
    SetEnabled {
        kind: ChannelKind,
        id: String,
        enabled: bool,
    },
    Reorder {
        kind: ChannelKind,
        ids: Vec<String>,
    },
    RecordTest {
        kind: ChannelKind,
        id: String,
        ok: bool,
        latency_ms: Option<u32>,
        at: i64,
        error: Option<String>,
    },
}

impl ChannelMutation {
    /// Vault adapters must clean up the same scope that metadata removes.
    pub fn deletion_target(&self) -> Option<(ChannelKind, &str)> {
        match self {
            Self::Delete { kind, id } | Self::DeleteIfBlank { kind, id } => Some((*kind, id)),
            Self::DeleteMatching { kind, target } => Some((*kind, &target.id)),
            _ => None,
        }
    }

    pub fn kind(&self) -> ChannelKind {
        match self {
            ChannelMutation::ActivateLocalAsr { .. }
            | ChannelMutation::RegisterExperimentalAsr { .. } => ChannelKind::Asr,
            ChannelMutation::Create { kind, .. }
            | ChannelMutation::CreateDisabled { kind, .. }
            | ChannelMutation::SetProviderType { kind, .. }
            | ChannelMutation::InvalidateTest { kind, .. }
            | ChannelMutation::InvalidateTests { kind }
            | ChannelMutation::DeleteIfBlank { kind, .. }
            | ChannelMutation::Rename { kind, .. }
            | ChannelMutation::Delete { kind, .. }
            | ChannelMutation::DeleteMatching { kind, .. }
            | ChannelMutation::RecordMatchingTest { kind, .. }
            | ChannelMutation::SetEnabled { kind, .. }
            | ChannelMutation::Reorder { kind, .. }
            | ChannelMutation::RecordTest { kind, .. } => *kind,
        }
    }
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum ChannelMutationResult {
    Applied,
    Activated(String),
    Created(String),
    DeletedIfBlank(bool),
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, serde::Serialize, serde::Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum CredentialNamespace {
    Asr,
    Llm,
    Omni,
    Marketplace,
    Application,
}

#[derive(Debug, Clone, PartialEq, Eq, Hash, serde::Serialize, serde::Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct CredentialKey {
    pub namespace: CredentialNamespace,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub provider_id: Option<String>,
    pub account: String,
}

impl CredentialKey {
    /// Returns true when this key is scoped to the channel identified by `kind` and `id`.
    pub fn belongs_to_channel(&self, kind: ChannelKind, id: &str) -> bool {
        let namespace = match kind {
            ChannelKind::Asr => CredentialNamespace::Asr,
            ChannelKind::Llm => CredentialNamespace::Llm,
        };
        self.namespace == namespace && self.provider_id.as_deref() == Some(id)
    }

    /// Returns true when this key represents channel data that prevents blank-draft cleanup.
    pub fn keeps_draft(&self, kind: ChannelKind, id: &str) -> bool {
        self.belongs_to_channel(kind, id)
            && self.account != crate::llm_protocol::CONTEXT_WINDOW_ACCOUNT
    }

    pub fn new(
        namespace: CredentialNamespace,
        provider_id: Option<String>,
        account: impl Into<String>,
    ) -> Result<Self, BackendError> {
        let account = account.into();
        if account.trim().is_empty()
            || provider_id
                .as_deref()
                .is_some_and(|provider| provider.trim().is_empty())
        {
            return Err(BackendError::new(
                BackendErrorCode::InvalidArgument,
                "credential account and provider id must not be blank",
            ));
        }
        Ok(Self {
            namespace,
            provider_id,
            account,
        })
    }
}

/// Secret value with deliberately redacted diagnostics and no serde support.
///
/// Hosts may expose the value only from an explicitly authorised settings
/// surface. Core snapshots, events and errors can never serialize this type.
#[derive(Clone, PartialEq, Eq)]
pub struct SecretValue(String);

#[cfg(test)]
static_assertions::assert_not_impl_any!(SecretValue: serde::Serialize, serde::Deserialize<'static>);

impl SecretValue {
    pub fn new(value: impl Into<String>) -> Self {
        Self(value.into())
    }

    pub fn expose_secret(&self) -> &str {
        &self.0
    }

    pub fn into_exposed(mut self) -> String {
        std::mem::take(&mut self.0)
    }
}

impl Drop for SecretValue {
    fn drop(&mut self) {
        self.0.zeroize();
    }
}

impl fmt::Debug for SecretValue {
    fn fmt(&self, formatter: &mut fmt::Formatter<'_>) -> fmt::Result {
        formatter.write_str("SecretValue([REDACTED])")
    }
}

pub trait CredentialStore: Send + Sync {
    fn siwc(&self) -> Option<std::sync::Arc<crate::siwc::SiwcService>> {
        None
    }

    fn bind_sync_gate(&self, _gate: std::sync::Arc<SyncWriteGate>) -> Result<(), BackendError> {
        Ok(())
    }

    /// Capture one coherent vault image without holding the global restore gate.
    /// The caller must verify the shared capture epoch before and after reading
    /// all repositories; this method only guarantees consistency within the vault.
    fn export_sync_credentials_readonly(
        &self,
    ) -> BoxFuture<'static, Result<SyncCredentials, BackendError>> {
        unsupported_credentials()
    }

    fn export_sync_credentials(
        &self,
        _permit: &ExclusivePermit,
    ) -> BoxFuture<'static, Result<SyncCredentials, BackendError>> {
        unsupported_credentials()
    }

    fn replace_sync_credentials(
        &self,
        _snapshot: SyncCredentials,
        _permit: &ExclusivePermit,
    ) -> BoxFuture<'static, Result<(), BackendError>> {
        unsupported_credentials()
    }

    fn read_sync_secret(
        &self,
        _account: SyncSecretAccount,
    ) -> BoxFuture<'static, Result<Option<SecretValue>, BackendError>> {
        unsupported_credentials()
    }

    fn write_sync_secret(
        &self,
        _account: SyncSecretAccount,
        _value: SecretValue,
    ) -> BoxFuture<'static, Result<(), BackendError>> {
        unsupported_credentials()
    }

    fn remove_sync_secret(
        &self,
        _account: SyncSecretAccount,
    ) -> BoxFuture<'static, Result<(), BackendError>> {
        unsupported_credentials()
    }

    fn status(
        &self,
        preferences: UserPreferences,
    ) -> BoxFuture<'static, Result<CredentialsStatus, BackendError>>;

    fn read(
        &self,
        key: CredentialKey,
    ) -> BoxFuture<'static, Result<Option<SecretValue>, BackendError>>;

    fn write(
        &self,
        key: CredentialKey,
        value: SecretValue,
    ) -> BoxFuture<'static, Result<(), BackendError>>;

    fn remove(&self, key: CredentialKey) -> BoxFuture<'static, Result<(), BackendError>>;

    /// Hosts with a native metadata snapshot can resolve all fields in one read.
    fn provider_selection<'a>(
        &'a self,
        slot: ProviderSlot,
        preference: &'a str,
    ) -> BoxFuture<'a, Result<Selection, BackendError>> {
        Box::pin(crate::provider_resolution::directory_selection(
            self, slot, preference,
        ))
    }

    fn list_channels(
        &self,
        _kind: ChannelKind,
    ) -> BoxFuture<'static, Result<Vec<ChannelSummary>, BackendError>> {
        unsupported_credentials()
    }

    fn mutate_channel(
        &self,
        _mutation: ChannelMutation,
    ) -> BoxFuture<'static, Result<ChannelMutationResult, BackendError>> {
        unsupported_credentials()
    }

    fn active_provider(
        &self,
        _slot: ProviderSlot,
    ) -> BoxFuture<'static, Result<String, BackendError>> {
        unsupported_credentials()
    }

    fn set_active_provider(
        &self,
        _slot: ProviderSlot,
        _provider_id: String,
    ) -> BoxFuture<'static, Result<(), BackendError>> {
        unsupported_credentials()
    }
}

/// Persistence-only seam for non-secret channel metadata.
///
/// Implementations project their existing secure payload into
/// [`CredentialMetadata`]; mutation, ordering and active-channel policy stay in
/// [`CredentialDirectory`].
pub trait CredentialMetadataStore: Send + Sync {
    fn load_metadata(&self) -> BoxFuture<'static, Result<CredentialMetadata, BackendError>>;

    fn save_metadata(
        &self,
        metadata: CredentialMetadata,
    ) -> BoxFuture<'static, Result<(), BackendError>>;

    fn channel_has_secrets(
        &self,
        kind: ChannelKind,
        channel_id: String,
    ) -> BoxFuture<'static, Result<bool, BackendError>>;
}

/// Core-owned channel directory. Hosts provide storage; this type owns every
/// channel mutation and persists one metadata revision per successful change.
#[derive(Clone)]
pub struct CredentialDirectory {
    store: std::sync::Arc<dyn CredentialMetadataStore>,
    mutation_gate: std::sync::Arc<tokio::sync::Mutex<()>>,
}

impl CredentialDirectory {
    pub fn new(store: std::sync::Arc<dyn CredentialMetadataStore>) -> Self {
        Self {
            store,
            mutation_gate: std::sync::Arc::new(tokio::sync::Mutex::new(())),
        }
    }

    pub async fn list_channels(
        &self,
        kind: ChannelKind,
    ) -> Result<Vec<ChannelSummary>, BackendError> {
        Ok(self.store.load_metadata().await?.list_channels(kind))
    }

    pub async fn active_provider(&self, slot: ProviderSlot) -> Result<String, BackendError> {
        Ok(self.store.load_metadata().await?.selected_provider(slot))
    }

    pub async fn mutate_channel(
        &self,
        mutation: ChannelMutation,
    ) -> Result<ChannelMutationResult, BackendError> {
        // Vault load/save are separate asynchronous effects. Serialize the
        // complete read-modify-write, including across cloned directories, so
        // a delayed validation/reorder cannot overwrite a newly created channel.
        let _guard = self.mutation_gate.lock().await;
        let mut metadata = self.store.load_metadata().await?;
        let has_credentials = match &mutation {
            ChannelMutation::DeleteIfBlank { kind, id } => {
                self.store.channel_has_secrets(*kind, id.clone()).await?
            }
            _ => false,
        };
        let result = metadata.apply_channel_mutation(mutation, |_| has_credentials)?;
        if !matches!(result, ChannelMutationResult::DeletedIfBlank(false)) {
            self.store.save_metadata(metadata).await?;
        }
        Ok(result)
    }

    pub async fn set_active_provider(
        &self,
        slot: ProviderSlot,
        provider_id: String,
    ) -> Result<(), BackendError> {
        let _guard = self.mutation_gate.lock().await;
        let mut metadata = self.store.load_metadata().await?;
        let revision = metadata.revision();
        metadata.select_active_provider(slot, provider_id)?;
        if metadata.revision() == revision {
            Ok(())
        } else {
            self.store.save_metadata(metadata).await
        }
    }
}

/// Non-secret provider/channel metadata that can be persisted by any host.
/// Secret values remain in the platform credential vault and are represented
/// here only through the `has_credentials` callback used for blank cleanup.
#[derive(Debug, Clone, Default, serde::Serialize, serde::Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct CredentialMetadata {
    #[serde(default)]
    channels: HashMap<ChannelKind, Vec<ChannelSummary>>,
    #[serde(default)]
    active_providers: HashMap<ProviderSlot, String>,
    #[serde(default)]
    revision: u64,
}

impl CredentialMetadata {
    pub fn from_parts(
        asr_channels: Vec<ChannelSummary>,
        llm_channels: Vec<ChannelSummary>,
        active_asr: impl Into<String>,
        active_llm: impl Into<String>,
        active_omni: impl Into<String>,
        revision: u64,
    ) -> Self {
        let mut channels = HashMap::new();
        channels.insert(ChannelKind::Asr, asr_channels);
        channels.insert(ChannelKind::Llm, llm_channels);
        let mut active_providers = HashMap::new();
        active_providers.insert(ProviderSlot::Asr, active_asr.into());
        active_providers.insert(ProviderSlot::Llm, active_llm.into());
        active_providers.insert(ProviderSlot::Omni, active_omni.into());
        Self {
            channels,
            active_providers,
            revision,
        }
    }

    /// Host-selected migration preserving channel identities/names while disabling
    /// retired types and moving the active ASR selection to an enabled channel.
    pub fn retire_asr_providers(&mut self, retired_types: &[&str]) -> bool {
        let active = self.active_provider(ProviderSlot::Asr);
        let channels = self.channels.entry(ChannelKind::Asr).or_default();
        let retiring_active = is_retired_asr_provider(&active, retired_types)
            || channels.iter().any(|c| {
                c.id == active && is_retired_asr_provider(&c.provider_type, retired_types)
            });
        let mut changed = false;
        for channel in channels
            .iter_mut()
            .filter(|c| is_retired_asr_provider(&c.provider_type, retired_types))
        {
            changed |= channel.enabled || channel.last_test.is_some();
            channel.enabled = false;
            channel.last_test = None;
        }
        normalize_channel_order(channels);
        if retiring_active {
            let next = channels
                .iter()
                .find(|c| c.enabled)
                .map(|c| c.id.clone())
                .unwrap_or_default();
            self.active_providers.insert(ProviderSlot::Asr, next);
            changed = true;
        }
        if changed {
            self.revision = self.revision.saturating_add(1);
        }
        changed
    }

    /// Read-only host projection after sync/import, keeping the persisted revision
    /// so the next ordinary metadata transaction can still commit atomically.
    pub fn retired_asr_view(mut self, retired_types: &[&str]) -> Self {
        let revision = self.revision;
        self.retire_asr_providers(retired_types);
        self.revision = revision;
        self
    }

    pub fn revision(&self) -> u64 {
        self.revision
    }

    pub fn list_channels(&self, kind: ChannelKind) -> Vec<ChannelSummary> {
        let mut channels = self.channels.get(&kind).cloned().unwrap_or_default();
        normalize_channel_order(&mut channels);
        channels
    }

    /// Returns persisted channels verbatim without renumbering `order`, so
    /// sync export/restore verification stays lossless.
    pub fn raw_channels(&self, kind: ChannelKind) -> &[ChannelSummary] {
        self.channels.get(&kind).map(Vec::as_slice).unwrap_or(&[])
    }

    pub fn active_provider(&self, slot: ProviderSlot) -> String {
        self.active_providers
            .get(&slot)
            .cloned()
            .unwrap_or_default()
    }

    /// Resolve a request from this snapshot without changing the persisted legacy pointer.
    pub fn selection(&self, slot: ProviderSlot, preference: &str) -> Selection {
        let channels = slot
            .channel_kind()
            .map_or(&[][..], |kind| self.raw_channels(kind));
        let legacy = self.active_providers.get(&slot).map_or("", String::as_str);
        Selection::resolve(channels, legacy, preference)
    }

    pub fn selected_provider(&self, slot: ProviderSlot) -> String {
        self.selection(slot, "").channel_id().to_owned()
    }

    fn assign_active_provider(&mut self, slot: ProviderSlot, provider_id: String) {
        if self.active_providers.get(&slot) != Some(&provider_id) {
            self.active_providers.insert(slot, provider_id);
            self.revision = self.revision.saturating_add(1);
        }
    }

    pub fn select_active_provider(
        &mut self,
        slot: ProviderSlot,
        provider_id: String,
    ) -> Result<(), BackendError> {
        let provider_id = provider_id.trim();
        if provider_id.is_empty() {
            return Err(BackendError::new(
                BackendErrorCode::InvalidArgument,
                "provider channel id must not be blank",
            ));
        }
        let mut reordered = false;
        if let Some(kind) = slot.channel_kind() {
            let channels = self.channels.entry(kind).or_default();
            // A legacy provider name is a valid scope only before the first
            // channel exists. Never acknowledge an invisible pointer change.
            if !channels.is_empty() {
                let selected = channels
                    .iter()
                    .find(|channel| channel.id == provider_id)
                    .ok_or_else(|| unknown_channel(kind, provider_id))?;
                if !selected.enabled {
                    return Err(BackendError::new(
                        BackendErrorCode::InvalidState,
                        "the selected provider channel is disabled",
                    ));
                }
                reordered = promote_channel(channels, provider_id);
            }
        }
        let revision = self.revision;
        self.assign_active_provider(slot, provider_id.to_string());
        if reordered && self.revision == revision {
            self.revision = self.revision.saturating_add(1);
        }
        Ok(())
    }

    pub fn apply_channel_mutation(
        &mut self,
        mutation: ChannelMutation,
        has_credentials: impl Fn(&str) -> bool,
    ) -> Result<ChannelMutationResult, BackendError> {
        let mutation_kind = mutation.kind();
        let provisioned = !matches!(mutation, ChannelMutation::CreateDisabled { .. });
        let slot = slot_for_kind(mutation_kind);
        let active = self
            .active_providers
            .get(&slot)
            .cloned()
            .unwrap_or_default();
        let active_was_managed = matches!(&mutation, ChannelMutation::ActivateLocalAsr { .. })
            || active.is_empty()
            || self.channels.get(&mutation_kind).is_some_and(|channels| {
                channels.iter().any(|channel| channel.id == active)
                    || (matches!(
                        &mutation,
                        ChannelMutation::Create { .. } | ChannelMutation::CreateDisabled { .. }
                    ) && channels.is_empty())
                    || (!channels.is_empty()
                        && first_enabled_channel(channels).map(|channel| channel.id.as_str())
                            != Some(active.as_str()))
            });
        let (kind, result) = match mutation {
            ChannelMutation::RegisterExperimentalAsr { model } => {
                let channels = self.channels.entry(ChannelKind::Asr).or_default();
                if let Some(existing) = channels.iter().find(|c| c.id == model.channel_id()) {
                    if existing.provider_type != model.provider_type() {
                        return Err(BackendError::new(
                            BackendErrorCode::InvalidState,
                            "Experimental channel ID is already in use",
                        ));
                    }
                } else {
                    let enabled = channels.iter().any(|c| c.enabled && c.id == active);
                    let order = channels
                        .iter()
                        .map(|c| c.order)
                        .max()
                        .map(|v| v.saturating_add(1))
                        .unwrap_or(0);
                    channels.push(ChannelSummary {
                        id: model.channel_id().into(),
                        name: model.name().into(),
                        provider_type: model.provider_type().into(),
                        enabled,
                        order,
                        last_test: None,
                    });
                }
                (
                    ChannelKind::Asr,
                    ChannelMutationResult::Created(model.channel_id().into()),
                )
            }
            ChannelMutation::ActivateLocalAsr { id, provider_type } => {
                if provider_type.trim().is_empty() {
                    return Err(BackendError::new(
                        BackendErrorCode::InvalidArgument,
                        "local ASR provider type must not be blank",
                    ));
                }
                let channels = self.channels.entry(ChannelKind::Asr).or_default();
                normalize_channel_order(channels);
                let index = match id {
                    Some(id) => Some(
                        channels
                            .iter()
                            .position(|channel| channel.id == id)
                            .ok_or_else(|| unknown_channel(ChannelKind::Asr, &id))?,
                    ),
                    None => channels
                        .iter()
                        .position(|channel| channel.provider_type == provider_type),
                };
                let mut channel = match index {
                    Some(index) => {
                        if channels[index].provider_type != provider_type {
                            return Err(BackendError::new(
                                BackendErrorCode::InvalidState,
                                "local ASR channel changed during activation",
                            ));
                        }
                        channels.remove(index)
                    }
                    None => ChannelSummary {
                        id: allocate_channel_id(channels, &provider_type),
                        provider_type,
                        name: String::new(),
                        enabled: true,
                        order: 0,
                        last_test: None,
                    },
                };
                channel.enabled = true;
                let id = channel.id.clone();
                channels.insert(0, channel);
                for (order, channel) in channels.iter_mut().enumerate() {
                    channel.order = order as u32;
                }
                (ChannelKind::Asr, ChannelMutationResult::Activated(id))
            }
            ChannelMutation::Create {
                kind,
                provider_type,
                name,
            }
            | ChannelMutation::CreateDisabled {
                kind,
                provider_type,
                name,
            } => {
                let provider_type = provider_type.trim();
                if provider_type.is_empty() {
                    return Err(BackendError::new(
                        BackendErrorCode::InvalidArgument,
                        "provider type must not be blank",
                    ));
                }
                let channels = self.channels.entry(kind).or_default();
                let id = allocate_channel_id(channels, provider_type);
                let order = channels
                    .iter()
                    .filter(|channel| channel.enabled)
                    .map(|channel| channel.order)
                    .max()
                    .map(|order| order.saturating_add(1))
                    .unwrap_or(0);
                channels.push(ChannelSummary {
                    id: id.clone(),
                    name: name.trim().to_string(),
                    provider_type: provider_type.to_string(),
                    enabled: provisioned,
                    order,
                    last_test: None,
                });
                (kind, ChannelMutationResult::Created(id))
            }
            ChannelMutation::SetProviderType {
                kind,
                id,
                provider_type,
            } => {
                let provider_type = provider_type.trim();
                if provider_type.is_empty() {
                    return Err(BackendError::new(
                        BackendErrorCode::InvalidArgument,
                        "provider type must not be blank",
                    ));
                }
                let channel = find_channel_mut(&mut self.channels, kind, &id)?;
                channel.provider_type = provider_type.to_string();
                channel.last_test = None;
                (kind, ChannelMutationResult::Applied)
            }
            ChannelMutation::InvalidateTest { kind, id } => {
                find_channel_mut(&mut self.channels, kind, &id)?.last_test = None;
                (kind, ChannelMutationResult::Applied)
            }
            ChannelMutation::InvalidateTests { kind } => {
                for channel in self.channels.entry(kind).or_default() {
                    channel.last_test = None;
                }
                (kind, ChannelMutationResult::Applied)
            }
            ChannelMutation::DeleteIfBlank { kind, id } => {
                let channels = self.channels.entry(kind).or_default();
                let before = channels.len();
                channels.retain(|channel| {
                    channel.id != id
                        || !channel.name.trim().is_empty()
                        || has_credentials(&channel.id)
                });
                (
                    kind,
                    ChannelMutationResult::DeletedIfBlank(channels.len() != before),
                )
            }
            ChannelMutation::Rename { kind, id, name } => {
                find_channel_mut(&mut self.channels, kind, &id)?.name = name.trim().to_string();
                (kind, ChannelMutationResult::Applied)
            }
            ChannelMutation::DeleteMatching { kind, target } => {
                let channels = self.channels.get_mut(&kind).ok_or_else(channel_changed)?;
                let index = channels
                    .iter()
                    .position(|row| openless_domain::channel::channel_matches(row, &target))
                    .ok_or_else(channel_changed)?;
                channels.remove(index);
                (kind, ChannelMutationResult::Applied)
            }
            ChannelMutation::RecordMatchingTest {
                kind,
                binding,
                test,
            } => {
                let channel = self
                    .channels
                    .get_mut(&kind)
                    .and_then(|rows| rows.iter_mut().find(|row| binding.matches(row)))
                    .ok_or_else(channel_changed)?;
                channel.last_test = Some(test);
                (kind, ChannelMutationResult::Applied)
            }
            ChannelMutation::Delete { kind, id } => {
                let channels = self.channels.entry(kind).or_default();
                let before = channels.len();
                channels.retain(|channel| channel.id != id);
                if channels.len() == before {
                    return Err(unknown_channel(kind, &id));
                }
                (kind, ChannelMutationResult::Applied)
            }
            ChannelMutation::SetEnabled { kind, id, enabled } => {
                let channels = self.channels.entry(kind).or_default();
                let target_order = if enabled {
                    channels
                        .iter()
                        .filter(|channel| channel.id != id && channel.enabled)
                        .map(|channel| channel.order)
                        .max()
                } else {
                    channels
                        .iter()
                        .filter(|channel| channel.id != id)
                        .map(|channel| channel.order)
                        .max()
                }
                .map(|order| order.saturating_add(1))
                .unwrap_or(0);
                let channel = channels
                    .iter_mut()
                    .find(|channel| channel.id == id)
                    .ok_or_else(|| unknown_channel(kind, &id))?;
                channel.enabled = enabled;
                channel.order = target_order;
                (kind, ChannelMutationResult::Applied)
            }
            ChannelMutation::Reorder { kind, ids } => {
                let channels = self.channels.entry(kind).or_default();
                normalize_channel_order(channels);
                let mut ordered_ids = Vec::with_capacity(channels.len());
                for id in ids {
                    if channels.iter().any(|channel| channel.id == id) && !ordered_ids.contains(&id)
                    {
                        ordered_ids.push(id);
                    }
                }
                for channel in channels.iter() {
                    if !ordered_ids.contains(&channel.id) {
                        ordered_ids.push(channel.id.clone());
                    }
                }
                for (order, id) in ordered_ids.iter().enumerate() {
                    if let Some(channel) = channels.iter_mut().find(|channel| &channel.id == id) {
                        channel.order = order as u32;
                    }
                }
                (kind, ChannelMutationResult::Applied)
            }
            ChannelMutation::RecordTest {
                kind,
                id,
                ok,
                latency_ms,
                at,
                error,
            } => {
                find_channel_mut(&mut self.channels, kind, &id)?.last_test =
                    Some(ChannelTestSummary {
                        ok,
                        latency_ms,
                        at,
                        error,
                    });
                (kind, ChannelMutationResult::Applied)
            }
        };
        normalize_channel_order(self.channels.entry(kind).or_default());
        if !matches!(result, ChannelMutationResult::DeletedIfBlank(false)) {
            self.revision = self.revision.saturating_add(1);
            if active_was_managed {
                self.sync_active(kind);
            }
        }
        Ok(result)
    }

    fn sync_active(&mut self, kind: ChannelKind) {
        let slot = slot_for_kind(kind);
        let active = self
            .channels
            .get(&kind)
            .and_then(first_enabled_channel)
            .map(|channel| channel.id.clone())
            .unwrap_or_default();
        self.active_providers.insert(slot, active);
    }
}

fn slot_for_kind(kind: ChannelKind) -> ProviderSlot {
    match kind {
        ChannelKind::Asr => ProviderSlot::Asr,
        ChannelKind::Llm => ProviderSlot::Llm,
    }
}

#[derive(Default)]
pub struct InMemoryCredentialStore {
    values: RwLock<HashMap<CredentialKey, SecretValue>>,
    status: RwLock<CredentialsStatus>,
    metadata: RwLock<CredentialMetadata>,
}

#[cfg(test)]
impl InMemoryCredentialStore {
    /// Seed one secret synchronously for test fixtures (issue #1032 tests need a
    /// configured LLM channel without an async write).
    pub fn with_secret(self, key: CredentialKey, value: SecretValue) -> Self {
        self.values
            .write()
            .expect("credential values lock poisoned")
            .insert(key, value);
        self
    }
}

impl InMemoryCredentialStore {
    pub fn set_status(&self, status: CredentialsStatus) {
        *self
            .status
            .write()
            .expect("credential status lock poisoned") = status;
    }
}

impl CredentialStore for InMemoryCredentialStore {
    fn status(
        &self,
        preferences: UserPreferences,
    ) -> BoxFuture<'static, Result<CredentialsStatus, BackendError>> {
        let mut status = self
            .status
            .read()
            .expect("credential status lock poisoned")
            .clone();
        status.pipeline_mode = crate::shared_types::effective_pipeline_mode(
            preferences.multimodal_pipeline_enabled,
            preferences.pipeline_mode,
        );
        if status.pipeline_mode != crate::shared_types::PipelineMode::Multimodal {
            status.omni_configured = false;
        }
        Box::pin(async move { Ok(status) })
    }

    fn read(
        &self,
        key: CredentialKey,
    ) -> BoxFuture<'static, Result<Option<SecretValue>, BackendError>> {
        let value = self
            .values
            .read()
            .expect("credential values lock poisoned")
            .get(&key)
            .cloned();
        Box::pin(async move { Ok(value) })
    }

    fn write(
        &self,
        key: CredentialKey,
        value: SecretValue,
    ) -> BoxFuture<'static, Result<(), BackendError>> {
        self.values
            .write()
            .expect("credential values lock poisoned")
            .insert(key, value);
        Box::pin(async { Ok(()) })
    }

    fn remove(&self, key: CredentialKey) -> BoxFuture<'static, Result<(), BackendError>> {
        self.values
            .write()
            .expect("credential values lock poisoned")
            .remove(&key);
        Box::pin(async { Ok(()) })
    }

    fn list_channels(
        &self,
        kind: ChannelKind,
    ) -> BoxFuture<'static, Result<Vec<ChannelSummary>, BackendError>> {
        let channels = self
            .metadata
            .read()
            .expect("credential metadata lock poisoned")
            .list_channels(kind);
        Box::pin(async move { Ok(channels) })
    }

    fn mutate_channel(
        &self,
        mutation: ChannelMutation,
    ) -> BoxFuture<'static, Result<ChannelMutationResult, BackendError>> {
        let kind = mutation.kind();
        let deleted = mutation.deletion_target().map(|(_, id)| id.to_owned());
        let mut values = self
            .values
            .write()
            .expect("credential values lock poisoned");
        let result = self
            .metadata
            .write()
            .expect("credential metadata lock poisoned")
            .apply_channel_mutation(mutation, |id| {
                values.keys().any(|key| key.keeps_draft(kind, id))
            });
        if let (
            Some(id),
            Ok(ChannelMutationResult::DeletedIfBlank(true) | ChannelMutationResult::Applied),
        ) = (deleted, &result)
        {
            values.retain(|key, _| !key.belongs_to_channel(kind, &id));
        }
        Box::pin(async move { result })
    }

    fn active_provider(
        &self,
        slot: ProviderSlot,
    ) -> BoxFuture<'static, Result<String, BackendError>> {
        let provider = self
            .metadata
            .read()
            .expect("credential metadata lock poisoned")
            .selected_provider(slot);
        Box::pin(async move { Ok(provider) })
    }

    fn set_active_provider(
        &self,
        slot: ProviderSlot,
        provider_id: String,
    ) -> BoxFuture<'static, Result<(), BackendError>> {
        let result = self
            .metadata
            .write()
            .expect("credential metadata lock poisoned")
            .select_active_provider(slot, provider_id);
        Box::pin(async move { result })
    }
}

impl CredentialMetadataStore for InMemoryCredentialStore {
    fn load_metadata(&self) -> BoxFuture<'static, Result<CredentialMetadata, BackendError>> {
        let metadata = self
            .metadata
            .read()
            .expect("credential metadata lock poisoned")
            .clone();
        Box::pin(async move { Ok(metadata) })
    }

    fn save_metadata(
        &self,
        metadata: CredentialMetadata,
    ) -> BoxFuture<'static, Result<(), BackendError>> {
        *self
            .metadata
            .write()
            .expect("credential metadata lock poisoned") = metadata;
        Box::pin(async { Ok(()) })
    }

    fn channel_has_secrets(
        &self,
        kind: ChannelKind,
        channel_id: String,
    ) -> BoxFuture<'static, Result<bool, BackendError>> {
        let has_secrets = self
            .values
            .read()
            .expect("credential values lock poisoned")
            .keys()
            .any(|key| key.keeps_draft(kind, &channel_id));
        Box::pin(async move { Ok(has_secrets) })
    }
}

fn find_channel_mut<'a>(
    all_channels: &'a mut HashMap<ChannelKind, Vec<ChannelSummary>>,
    kind: ChannelKind,
    id: &str,
) -> Result<&'a mut ChannelSummary, BackendError> {
    all_channels
        .entry(kind)
        .or_default()
        .iter_mut()
        .find(|channel| channel.id == id)
        .ok_or_else(|| unknown_channel(kind, id))
}

pub(crate) fn channel_changed() -> BackendError {
    let mut error = BackendError::new(BackendErrorCode::Busy, "Channel changed");
    error.details = Some(serde_json::json!({ "reason": "channel_changed" }));
    error
}

pub(crate) fn is_channel_changed(error: &BackendError) -> bool {
    error.code == BackendErrorCode::Busy
        && error
            .details
            .as_ref()
            .is_some_and(|details| details["reason"] == "channel_changed")
}

fn unknown_channel(kind: ChannelKind, id: &str) -> BackendError {
    BackendError::new(
        BackendErrorCode::InvalidArgument,
        format!("unknown {kind:?} channel: {id}"),
    )
}

fn allocate_channel_id(channels: &[ChannelSummary], provider_type: &str) -> String {
    if !channels.iter().any(|channel| channel.id == provider_type) {
        return provider_type.to_string();
    }
    for suffix in 2..u32::MAX {
        let candidate = format!("{provider_type}-{suffix}");
        if !channels.iter().any(|channel| channel.id == candidate) {
            return candidate;
        }
    }
    unreachable!("channel id space exhausted")
}

pub struct UnsupportedCredentialStore;

impl CredentialStore for UnsupportedCredentialStore {
    fn status(
        &self,
        preferences: UserPreferences,
    ) -> BoxFuture<'static, Result<CredentialsStatus, BackendError>> {
        Box::pin(async move {
            Ok(CredentialsStatus {
                pipeline_mode: crate::shared_types::effective_pipeline_mode(
                    preferences.multimodal_pipeline_enabled,
                    preferences.pipeline_mode,
                ),
                ..CredentialsStatus::default()
            })
        })
    }

    fn read(
        &self,
        _key: CredentialKey,
    ) -> BoxFuture<'static, Result<Option<SecretValue>, BackendError>> {
        unsupported_credentials()
    }

    fn write(
        &self,
        _key: CredentialKey,
        _value: SecretValue,
    ) -> BoxFuture<'static, Result<(), BackendError>> {
        unsupported_credentials()
    }

    fn remove(&self, _key: CredentialKey) -> BoxFuture<'static, Result<(), BackendError>> {
        unsupported_credentials()
    }
}

fn unsupported_credentials<T>() -> BoxFuture<'static, Result<T, BackendError>> {
    Box::pin(async {
        Err(BackendError::new(
            BackendErrorCode::Unsupported,
            "credential store is not configured",
        ))
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn sync_secret_accounts_cannot_reach_provider_or_other_app_credentials() {
        {
            let prefix = "cloud-sync.e2ee.local.";
            let accepted = format!("{prefix}{}", "0123456789abcdef".repeat(4));
            let account = SyncSecretAccount::new(&accepted).unwrap();
            assert_eq!(account.as_str(), accepted);
            assert!(!format!("{account:?}").contains(&accepted));
        }
        for value in [
            "credentials.v2".into(),
            "cloud-sync.e2ee.local.".into(),
            format!("cloud-sync.e2ee.local.{}", "a".repeat(63)),
            format!("cloud-sync.e2ee.local.{}", "a".repeat(65)),
            format!("cloud-sync.e2ee.local.{}", "A".repeat(64)),
            format!("cloud-sync.e2ee.local.{}", "g".repeat(64)),
            format!("cloud-sync.e2ee.local.{}\n", "a".repeat(64)),
            format!("cloud-sync.e2ee.local.{}", "../".repeat(22)),
        ] {
            assert!(SyncSecretAccount::new(value).is_err());
        }
        let secret = SecretValue::new("private-canary-secret");
        assert_eq!(format!("{secret:?}"), "SecretValue([REDACTED])");
        assert_eq!(secret.into_exposed(), "private-canary-secret");
    }

    #[tokio::test]
    async fn sync_secret_defaults_fail_closed_on_hosts_without_an_adapter() {
        let store = UnsupportedCredentialStore;
        assert_eq!(
            store
                .export_sync_credentials_readonly()
                .await
                .unwrap_err()
                .code,
            BackendErrorCode::Unsupported
        );
        let account =
            SyncSecretAccount::new(format!("cloud-sync.e2ee.local.{}", "a".repeat(64))).unwrap();
        assert_eq!(
            store
                .read_sync_secret(account.clone())
                .await
                .unwrap_err()
                .code,
            BackendErrorCode::Unsupported
        );
        assert_eq!(
            store
                .write_sync_secret(account.clone(), SecretValue::new("private-canary-secret"))
                .await
                .unwrap_err()
                .code,
            BackendErrorCode::Unsupported
        );
        assert_eq!(
            store.remove_sync_secret(account).await.unwrap_err().code,
            BackendErrorCode::Unsupported
        );
    }

    fn summary(id: &str, order: u32, enabled: bool) -> ChannelSummary {
        ChannelSummary {
            id: id.to_string(),
            name: String::new(),
            provider_type: id.to_string(),
            enabled,
            order,
            last_test: None,
        }
    }

    #[test]
    fn channel_order_is_authoritative_after_reloading_stale_active_metadata() {
        for stale in ["local-qwen3-mlx", "local-channel", "missing", ""] {
            let metadata = CredentialMetadata::from_parts(
                vec![
                    summary("local-channel", 9, false),
                    summary("cloud-channel", 0, true),
                ],
                vec![
                    summary("llm-backup", 1, true),
                    summary("llm-primary", 0, true),
                ],
                stale,
                "llm-backup",
                "omni-selection",
                7,
            );
            let reloaded: CredentialMetadata =
                serde_json::from_str(&serde_json::to_string(&metadata).unwrap()).unwrap();
            assert_eq!(
                reloaded.selected_provider(ProviderSlot::Asr),
                "cloud-channel"
            );
            assert_eq!(reloaded.selected_provider(ProviderSlot::Llm), "llm-primary");
            assert_eq!(
                reloaded.active_provider(ProviderSlot::Omni),
                "omni-selection"
            );
        }
    }

    #[test]
    fn all_disabled_channels_do_not_reactivate_a_legacy_provider() {
        let metadata = CredentialMetadata::from_parts(
            vec![summary("local-channel", 0, false)],
            vec![],
            "local-qwen3-mlx",
            "legacy-llm",
            "omni",
            0,
        );
        assert_eq!(metadata.selected_provider(ProviderSlot::Asr), "");
        assert_eq!(metadata.active_provider(ProviderSlot::Llm), "legacy-llm");
    }

    #[test]
    fn channel_mutations_repair_an_unmanaged_active_selection() {
        let mut metadata = CredentialMetadata::from_parts(
            vec![
                summary("local-channel", 0, true),
                summary("cloud-channel", 1, true),
            ],
            vec![],
            "local-qwen3-mlx",
            "",
            "",
            0,
        );
        metadata
            .apply_channel_mutation(
                ChannelMutation::Reorder {
                    kind: ChannelKind::Asr,
                    ids: vec!["cloud-channel".into(), "local-channel".into()],
                },
                |_| false,
            )
            .unwrap();
        assert_eq!(
            metadata.active_providers[&ProviderSlot::Asr],
            "cloud-channel"
        );
        metadata
            .apply_channel_mutation(
                ChannelMutation::SetEnabled {
                    kind: ChannelKind::Asr,
                    id: "cloud-channel".into(),
                    enabled: false,
                },
                |_| false,
            )
            .unwrap();
        assert_eq!(
            metadata.active_providers[&ProviderSlot::Asr],
            "local-channel"
        );
    }

    #[test]
    fn managed_selection_rejects_provider_types_and_disabled_channel_ids() {
        let mut metadata = CredentialMetadata::from_parts(
            vec![
                summary("local-channel", 1, false),
                summary("cloud-channel", 0, true),
            ],
            vec![],
            "cloud-channel",
            "",
            "",
            0,
        );
        for id in ["local-qwen3-mlx", "local-channel", "volcengine"] {
            assert!(metadata
                .select_active_provider(ProviderSlot::Asr, id.into())
                .is_err());
        }
        assert_eq!(
            metadata.selected_provider(ProviderSlot::Asr),
            "cloud-channel"
        );
        assert_eq!(metadata.revision(), 0);
    }

    #[test]
    fn channel_ids_and_active_order_match_the_legacy_directory_contract() {
        let mut metadata = CredentialMetadata::default();

        let first = metadata
            .apply_channel_mutation(
                ChannelMutation::Create {
                    kind: ChannelKind::Llm,
                    provider_type: "deepseek".to_string(),
                    name: "primary".to_string(),
                },
                |_| false,
            )
            .unwrap();
        let second = metadata
            .apply_channel_mutation(
                ChannelMutation::Create {
                    kind: ChannelKind::Llm,
                    provider_type: "deepseek".to_string(),
                    name: "backup".to_string(),
                },
                |_| false,
            )
            .unwrap();

        assert_eq!(
            first,
            ChannelMutationResult::Created("deepseek".to_string())
        );
        assert_eq!(
            second,
            ChannelMutationResult::Created("deepseek-2".to_string())
        );
        assert_eq!(metadata.active_provider(ProviderSlot::Llm), "deepseek");
        assert_eq!(metadata.revision(), 2);

        metadata
            .apply_channel_mutation(
                ChannelMutation::Reorder {
                    kind: ChannelKind::Llm,
                    ids: vec!["deepseek-2".to_string(), "deepseek".to_string()],
                },
                |_| false,
            )
            .unwrap();
        assert_eq!(metadata.active_provider(ProviderSlot::Llm), "deepseek-2");

        metadata
            .apply_channel_mutation(
                ChannelMutation::SetEnabled {
                    kind: ChannelKind::Llm,
                    id: "deepseek-2".to_string(),
                    enabled: false,
                },
                |_| false,
            )
            .unwrap();
        assert_eq!(metadata.active_provider(ProviderSlot::Llm), "deepseek");
        assert_eq!(
            metadata
                .list_channels(ChannelKind::Llm)
                .into_iter()
                .map(|channel| (channel.id, channel.enabled))
                .collect::<Vec<_>>(),
            vec![
                ("deepseek".to_string(), true),
                ("deepseek-2".to_string(), false)
            ]
        );

        metadata
            .apply_channel_mutation(
                ChannelMutation::Delete {
                    kind: ChannelKind::Llm,
                    id: "deepseek".to_string(),
                },
                |_| false,
            )
            .unwrap();
        assert_eq!(metadata.active_provider(ProviderSlot::Llm), "");
        metadata
            .apply_channel_mutation(
                ChannelMutation::SetEnabled {
                    kind: ChannelKind::Llm,
                    id: "deepseek-2".to_string(),
                    enabled: true,
                },
                |_| false,
            )
            .unwrap();
        assert_eq!(metadata.active_provider(ProviderSlot::Llm), "deepseek-2");
    }

    #[test]
    fn partial_reorder_preserves_unlisted_channel_order_and_blank_delete_is_safe() {
        let mut metadata = CredentialMetadata::from_parts(
            vec![],
            vec![
                summary("a", 0, true),
                summary("b", 1, true),
                summary("c", 2, true),
            ],
            "",
            "a",
            "custom",
            7,
        );

        metadata
            .apply_channel_mutation(
                ChannelMutation::Reorder {
                    kind: ChannelKind::Llm,
                    ids: vec!["c".to_string(), "a".to_string()],
                },
                |_| false,
            )
            .unwrap();
        assert_eq!(
            metadata
                .list_channels(ChannelKind::Llm)
                .into_iter()
                .map(|channel| channel.id)
                .collect::<Vec<_>>(),
            vec!["c".to_string(), "a".to_string(), "b".to_string()]
        );

        assert_eq!(
            metadata
                .apply_channel_mutation(
                    ChannelMutation::DeleteIfBlank {
                        kind: ChannelKind::Llm,
                        id: "a".to_string(),
                    },
                    |id| id == "a",
                )
                .unwrap(),
            ChannelMutationResult::DeletedIfBlank(false)
        );
        assert_eq!(metadata.revision(), 8);
    }

    #[tokio::test]
    async fn in_memory_store_round_trips_secrets_without_exposing_debug_or_serde() {
        let store = InMemoryCredentialStore::default();
        let key = CredentialKey::new(
            CredentialNamespace::Asr,
            Some("fixture".to_string()),
            "api_key",
        )
        .unwrap();
        let secret = SecretValue::new("do-not-log-this");
        assert_eq!(format!("{secret:?}"), "SecretValue([REDACTED])");

        store.write(key.clone(), secret).await.unwrap();
        assert_eq!(
            store
                .read(key.clone())
                .await
                .unwrap()
                .unwrap()
                .expose_secret(),
            "do-not-log-this"
        );
        store.remove(key.clone()).await.unwrap();
        assert!(store.read(key).await.unwrap().is_none());
    }

    #[test]
    fn credential_keys_reject_blank_identifiers() {
        assert_eq!(
            CredentialKey::new(CredentialNamespace::Llm, None, " ")
                .unwrap_err()
                .code,
            BackendErrorCode::InvalidArgument
        );
        assert_eq!(
            CredentialKey::new(CredentialNamespace::Llm, Some(" ".to_string()), "api_key")
                .unwrap_err()
                .code,
            BackendErrorCode::InvalidArgument
        );
    }

    #[test]
    fn provider_identifiers_are_distinct_validated_wire_values() {
        let channel = ProviderChannelId::new(" channel-a ").unwrap();
        let provider = ProviderType::new(" openai ").unwrap();
        assert_eq!(channel.as_str(), "channel-a");
        assert_eq!(provider.as_str(), "openai");
        assert_eq!(serde_json::to_string(&channel).unwrap(), r#""channel-a""#);
        assert!(serde_json::from_str::<ProviderChannelId>(r#"" ""#).is_err());
        assert!(serde_json::from_str::<ProviderType>(r#""""#).is_err());
    }

    #[tokio::test]
    async fn credential_directory_owns_mutation_while_repository_only_persists() {
        let repository = std::sync::Arc::new(InMemoryCredentialStore::default());
        let metadata_store: std::sync::Arc<dyn CredentialMetadataStore> = repository.clone();
        let directory = CredentialDirectory::new(metadata_store);

        let created = directory
            .mutate_channel(ChannelMutation::Create {
                kind: ChannelKind::Asr,
                provider_type: "openai-compatible".into(),
                name: "Local".into(),
            })
            .await
            .unwrap();
        assert_eq!(
            created,
            ChannelMutationResult::Created("openai-compatible".into())
        );
        assert_eq!(
            directory.active_provider(ProviderSlot::Asr).await.unwrap(),
            "openai-compatible"
        );
        let second = directory
            .mutate_channel(ChannelMutation::Create {
                kind: ChannelKind::Asr,
                provider_type: "openai-compatible".into(),
                name: "Backup".into(),
            })
            .await
            .unwrap();
        let ChannelMutationResult::Created(second) = second else {
            panic!("second channel was not created");
        };
        directory
            .set_active_provider(ProviderSlot::Asr, second.clone())
            .await
            .unwrap();
        assert_eq!(
            directory.active_provider(ProviderSlot::Asr).await.unwrap(),
            second
        );
        assert_eq!(
            directory.list_channels(ChannelKind::Asr).await.unwrap()[0].name,
            "Backup"
        );
        assert_eq!(repository.load_metadata().await.unwrap().revision(), 3);
    }

    #[tokio::test]
    async fn credential_directory_serializes_concurrent_read_modify_write() {
        struct YieldingMetadataStore(std::sync::Arc<InMemoryCredentialStore>);

        impl CredentialMetadataStore for YieldingMetadataStore {
            fn load_metadata(
                &self,
            ) -> BoxFuture<'static, Result<CredentialMetadata, BackendError>> {
                let repository = self.0.clone();
                Box::pin(async move {
                    let snapshot = repository.load_metadata().await?;
                    // Match the real vault's async I/O boundary: two callers
                    // can read the same revision before either one saves it.
                    tokio::task::yield_now().await;
                    Ok(snapshot)
                })
            }

            fn save_metadata(
                &self,
                metadata: CredentialMetadata,
            ) -> BoxFuture<'static, Result<(), BackendError>> {
                self.0.save_metadata(metadata)
            }

            fn channel_has_secrets(
                &self,
                kind: ChannelKind,
                id: String,
            ) -> BoxFuture<'static, Result<bool, BackendError>> {
                self.0.channel_has_secrets(kind, id)
            }
        }

        let repository = std::sync::Arc::new(InMemoryCredentialStore::default());
        let directory =
            CredentialDirectory::new(std::sync::Arc::new(YieldingMetadataStore(repository)));
        let other = directory.clone();
        let create = |name: &str| ChannelMutation::Create {
            kind: ChannelKind::Llm,
            provider_type: "openai".into(),
            name: name.into(),
        };
        let (first, second) = tokio::join!(
            directory.mutate_channel(create("first")),
            other.mutate_channel(create("second")),
        );
        assert_ne!(
            first.unwrap(),
            second.unwrap(),
            "concurrent creates need distinct channel ids"
        );
        let channels = directory.list_channels(ChannelKind::Llm).await.unwrap();
        assert_eq!(
            channels.len(),
            2,
            "neither channel may be lost by a stale save"
        );
        let (renamed, activated) = tokio::join!(
            directory.mutate_channel(ChannelMutation::Rename {
                kind: ChannelKind::Llm,
                id: channels[0].id.clone(),
                name: "renamed".into(),
            }),
            other.set_active_provider(ProviderSlot::Llm, channels[1].id.clone()),
        );
        renamed.unwrap();
        activated.unwrap();
        assert_eq!(
            directory.active_provider(ProviderSlot::Llm).await.unwrap(),
            channels[1].id
        );
        assert!(directory
            .list_channels(ChannelKind::Llm)
            .await
            .unwrap()
            .iter()
            .any(|channel| channel.name == "renamed"));
    }
}
