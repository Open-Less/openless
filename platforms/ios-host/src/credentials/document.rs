//! Lossless `VaultDocument` schema, secret zeroization, provider status
//! evaluation, and legacy iOS vault merge rules.

use std::collections::{BTreeMap, BTreeSet};

use openless_core::cloud_sync_e2ee_documents::registry::{
    is_device_channel, public_credential_account, public_credential_value_safe,
};
use openless_core::credentials::{
    ChannelKind, ChannelSummary, CredentialKey, CredentialMetadata, CredentialNamespace,
    ProviderSlot, SyncNamespace,
};
use openless_core::errors::{BackendError, BackendErrorCode};
use openless_core::omni::realtime_options::{RealtimeAuthMode, RealtimeOptions};
use openless_core::provider_rules::{self, CredentialConfiguration};
use openless_core::shared_types::{
    effective_pipeline_mode, CredentialsStatus, PipelineMode, UserPreferences,
};
use serde::{Deserialize, Deserializer, Serialize, Serializer};
use serde_json::{Map, Value};
use zeroize::{Zeroize, Zeroizing};

use super::{
    APPLE_SPEECH_CHANNEL_ID, APPLE_SPEECH_PROVIDER_TYPE, IOS_SENSEVOICE_CHANNEL_ID,
    IOS_SENSEVOICE_PROVIDER_TYPE,
};

pub(super) const MAX_VAULT_PAYLOAD_BYTES: usize = 16 * 1024 * 1024;
const KNOWN_METADATA_KEYS: [&str; 3] = ["channels", "activeProviders", "revision"];

fn default_true() -> bool {
    true
}

pub(super) fn zeroize_json_value(value: &mut Value) {
    match value {
        Value::String(text) => text.zeroize(),
        Value::Array(items) => {
            for item in items {
                zeroize_json_value(item);
            }
        }
        Value::Object(map) => {
            for (_, entry) in map.iter_mut() {
                zeroize_json_value(entry);
            }
        }
        _ => {}
    }
}

fn zeroize_extra_map(extra: &mut BTreeMap<String, Value>) {
    for value in extra.values_mut() {
        zeroize_json_value(value);
    }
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

/// Internal Omni channel entry preserving unknown future/legacy JSON fields
/// without changing the public `OmniChannelRecord` struct layout.
#[derive(Clone, Debug, Default, Serialize, Deserialize, PartialEq, Eq)]
#[serde(rename_all = "camelCase")]
pub(super) struct StoredOmniChannelRecord {
    pub(super) id: String,
    #[serde(default)]
    pub(super) provider_type: String,
    #[serde(default)]
    pub(super) name: String,
    #[serde(default = "default_true")]
    pub(super) enabled: bool,
    #[serde(default)]
    pub(super) order: u32,
    #[serde(flatten)]
    pub(super) extra: BTreeMap<String, Value>,
}

impl StoredOmniChannelRecord {
    pub(super) fn from_public(record: OmniChannelRecord) -> Self {
        Self {
            id: record.id,
            provider_type: record.provider_type,
            name: record.name,
            enabled: record.enabled,
            order: record.order,
            extra: BTreeMap::new(),
        }
    }

    pub(super) fn to_public(&self) -> OmniChannelRecord {
        OmniChannelRecord {
            id: self.id.clone(),
            provider_type: self.provider_type.clone(),
            name: self.name.clone(),
            enabled: self.enabled,
            order: self.order,
        }
    }

    pub(super) fn apply_public(&mut self, record: OmniChannelRecord) -> bool {
        let changed = self.id != record.id
            || self.provider_type != record.provider_type
            || self.name != record.name
            || self.enabled != record.enabled
            || self.order != record.order;
        self.id = record.id;
        self.provider_type = record.provider_type;
        self.name = record.name;
        self.enabled = record.enabled;
        self.order = record.order;
        changed
    }
}

impl Drop for StoredOmniChannelRecord {
    fn drop(&mut self) {
        zeroize_extra_map(&mut self.extra);
    }
}

/// `CredentialMetadata` wrapper preserving unknown top-level metadata keys
/// across read-modify-write cycles without modifying `openless-core`.
#[derive(Clone, Default)]
pub(super) struct StoredMetadata {
    inner: CredentialMetadata,
    pub(super) extra: BTreeMap<String, Value>,
}

impl StoredMetadata {
    pub(super) fn inner(&self) -> &CredentialMetadata {
        &self.inner
    }

    pub(super) fn inner_mut(&mut self) -> &mut CredentialMetadata {
        &mut self.inner
    }

    pub(super) fn replace_inner(&mut self, metadata: CredentialMetadata) {
        self.inner = metadata;
    }

    pub(super) fn revision(&self) -> u64 {
        self.inner.revision()
    }
}

impl Serialize for StoredMetadata {
    fn serialize<S: Serializer>(&self, serializer: S) -> Result<S::Ok, S::Error> {
        let mut value = serde_json::to_value(&self.inner).map_err(serde::ser::Error::custom)?;
        if let Some(obj) = value.as_object_mut() {
            for (k, v) in &self.extra {
                obj.entry(k.clone()).or_insert_with(|| v.clone());
            }
        }
        value.serialize(serializer)
    }
}

impl<'de> Deserialize<'de> for StoredMetadata {
    fn deserialize<D: Deserializer<'de>>(deserializer: D) -> Result<Self, D::Error> {
        let mut map = Map::<String, Value>::deserialize(deserializer)?;
        let mut extra = BTreeMap::new();
        let unknown_keys: Vec<String> = map
            .keys()
            .filter(|key| !KNOWN_METADATA_KEYS.contains(&key.as_str()))
            .cloned()
            .collect();
        for key in unknown_keys {
            if let Some(val) = map.remove(&key) {
                extra.insert(key, val);
            }
        }
        let inner = serde_json::from_value::<CredentialMetadata>(Value::Object(map))
            .map_err(serde::de::Error::custom)?;
        Ok(Self { inner, extra })
    }
}

impl Drop for StoredMetadata {
    fn drop(&mut self) {
        zeroize_extra_map(&mut self.extra);
    }
}

#[derive(Clone, Default, Serialize, Deserialize)]
pub(super) struct VaultDocument {
    pub(super) metadata: StoredMetadata,
    #[serde(default)]
    pub(super) omni_channels: Vec<StoredOmniChannelRecord>,
    pub(super) values: Vec<(CredentialKey, String)>,
    #[serde(default, skip_serializing_if = "std::ops::Not::not")]
    pub(super) legacy_migrated: bool,
    #[serde(flatten)]
    pub(super) extra: BTreeMap<String, Value>,
}

impl Drop for VaultDocument {
    fn drop(&mut self) {
        for (_, value) in &mut self.values {
            value.zeroize();
        }
        zeroize_extra_map(&mut self.extra);
    }
}

impl VaultDocument {
    pub(super) fn empty_migrated() -> Self {
        Self {
            metadata: StoredMetadata::default(),
            omni_channels: Vec::new(),
            values: Vec::new(),
            legacy_migrated: true,
            extra: BTreeMap::new(),
        }
    }

    pub(super) fn from_primary_bytes(bytes: &[u8]) -> Result<Self, BackendError> {
        if bytes.is_empty() || bytes.len() > MAX_VAULT_PAYLOAD_BYTES {
            return Err(BackendError::new(
                BackendErrorCode::Persistence,
                "invalid credential vault payload",
            ));
        }
        let mut doc = serde_json::from_slice::<VaultDocument>(bytes).map_err(|_| {
            BackendError::new(
                BackendErrorCode::Persistence,
                "invalid credential vault payload",
            )
        })?;
        doc.deduplicate_values();
        Ok(doc)
    }

    pub(super) fn parse_shared_marketplace_bytes(
        bytes: &[u8],
    ) -> Result<Vec<(CredentialKey, String)>, BackendError> {
        if bytes.is_empty() || bytes.len() > MAX_VAULT_PAYLOAD_BYTES {
            return Err(BackendError::new(
                BackendErrorCode::Persistence,
                "invalid shared account credential payload",
            ));
        }
        let raw = serde_json::from_slice::<Vec<(CredentialKey, String)>>(bytes).map_err(|_| {
            BackendError::new(
                BackendErrorCode::Persistence,
                "invalid shared account credential payload",
            )
        })?;
        let mut out = Vec::new();
        for (key, mut value) in raw {
            if key.namespace == CredentialNamespace::Marketplace {
                upsert_value(&mut out, key, value);
            } else {
                value.zeroize();
            }
        }
        Ok(out)
    }

    fn deduplicate_values(&mut self) {
        let raw = std::mem::take(&mut self.values);
        for (key, value) in raw {
            upsert_value(&mut self.values, key, value);
        }
    }

    pub(super) fn marketplace_entries(&self) -> Vec<(CredentialKey, String)> {
        self.values
            .iter()
            .filter(|(key, _)| key.namespace == CredentialNamespace::Marketplace)
            .cloned()
            .collect()
    }

    pub(super) fn has_marketplace_entries(&self) -> bool {
        self.values
            .iter()
            .any(|(key, _)| key.namespace == CredentialNamespace::Marketplace)
    }

    pub(super) fn replace_marketplace_entries(&mut self, entries: Vec<(CredentialKey, String)>) {
        self.retain_values(|key, _| key.namespace != CredentialNamespace::Marketplace);
        for (key, mut value) in entries {
            if key.namespace == CredentialNamespace::Marketplace {
                upsert_value(&mut self.values, key, value);
            } else {
                value.zeroize();
            }
        }
    }

    pub(super) fn without_marketplace_entries(&self) -> Self {
        let mut copy = self.clone();
        copy.retain_values(|key, _| key.namespace != CredentialNamespace::Marketplace);
        copy
    }

    pub(super) fn retain_values(
        &mut self,
        mut keep: impl FnMut(&CredentialKey, &str) -> bool,
    ) -> bool {
        let before = self.values.len();
        self.values.retain_mut(|(key, value)| {
            let retain = keep(key, value);
            if !retain {
                value.zeroize();
            }
            retain
        });
        self.values.len() != before
    }

    pub(super) fn channel_has_secrets(
        &self,
        namespace: CredentialNamespace,
        channel_id: &str,
    ) -> bool {
        self.values.iter().any(|(key, val)| {
            key.namespace == namespace
                && key.provider_id.as_deref() == Some(channel_id)
                && !val.trim().is_empty()
        })
    }

    pub(super) fn has_non_builtin_asr_channels(&self) -> bool {
        self.metadata
            .inner()
            .raw_channels(ChannelKind::Asr)
            .iter()
            .any(|ch| {
                !matches!(
                    ch.id.as_str(),
                    APPLE_SPEECH_CHANNEL_ID | IOS_SENSEVOICE_CHANNEL_ID
                )
            })
    }

    /// Losslessly merges a lower-priority legacy `VaultDocument` into `self`
    /// without overwriting any channel, secret, active selection, or unknown
    /// field already present in `self`.
    pub(super) fn merge_legacy(
        &mut self,
        mut legacy: VaultDocument,
        adopt_default_asr: bool,
    ) -> bool {
        let mut changed = false;

        for (key, mut value) in std::mem::take(&mut legacy.extra) {
            match self.extra.entry(key) {
                std::collections::btree_map::Entry::Vacant(slot) => {
                    slot.insert(value);
                    changed = true;
                }
                std::collections::btree_map::Entry::Occupied(_) => {
                    zeroize_json_value(&mut value);
                }
            }
        }
        for (key, mut value) in std::mem::take(&mut legacy.metadata.extra) {
            match self.metadata.extra.entry(key) {
                std::collections::btree_map::Entry::Vacant(slot) => {
                    slot.insert(value);
                    changed = true;
                }
                std::collections::btree_map::Entry::Occupied(_) => {
                    zeroize_json_value(&mut value);
                }
            }
        }

        let mut asr_channels = self
            .metadata
            .inner()
            .raw_channels(ChannelKind::Asr)
            .to_vec();
        let mut llm_channels = self
            .metadata
            .inner()
            .raw_channels(ChannelKind::Llm)
            .to_vec();
        let mut metadata_changed = false;

        for ch in legacy.metadata.inner().raw_channels(ChannelKind::Asr) {
            if is_foreign_local_asr_channel(&ch.id, &ch.provider_type) {
                continue;
            }
            if !asr_channels.iter().any(|existing| existing.id == ch.id) {
                asr_channels.push(ch.clone());
                metadata_changed = true;
            }
        }
        for ch in legacy.metadata.inner().raw_channels(ChannelKind::Llm) {
            if !llm_channels.iter().any(|existing| existing.id == ch.id) {
                llm_channels.push(ch.clone());
                metadata_changed = true;
            }
        }

        let mut active_asr = self.metadata.inner().active_provider(ProviderSlot::Asr);
        let legacy_active_asr = legacy.metadata.inner().active_provider(ProviderSlot::Asr);
        let legacy_asr_valid = !legacy_active_asr.is_empty()
            && !is_foreign_local_asr_channel(&legacy_active_asr, &legacy_active_asr)
            && asr_channels
                .iter()
                .find(|c| c.id == legacy_active_asr)
                .is_none_or(|c| {
                    c.enabled && !is_foreign_local_asr_channel(&c.id, &c.provider_type)
                });
        if legacy_asr_valid
            && (active_asr.is_empty()
                || (adopt_default_asr
                    && active_asr == APPLE_SPEECH_CHANNEL_ID
                    && legacy_active_asr != APPLE_SPEECH_CHANNEL_ID))
        {
            active_asr = legacy_active_asr;
            metadata_changed = true;
        }

        let mut active_llm = self.metadata.inner().active_provider(ProviderSlot::Llm);
        let legacy_active_llm = legacy.metadata.inner().active_provider(ProviderSlot::Llm);
        if active_llm.is_empty() && !legacy_active_llm.is_empty() {
            active_llm = legacy_active_llm;
            metadata_changed = true;
        }

        let mut active_omni = self.metadata.inner().active_provider(ProviderSlot::Omni);
        let legacy_active_omni = legacy.metadata.inner().active_provider(ProviderSlot::Omni);
        if active_omni.is_empty() && !legacy_active_omni.is_empty() {
            active_omni = legacy_active_omni;
            metadata_changed = true;
        }

        if metadata_changed {
            let revision = self
                .metadata
                .revision()
                .max(legacy.metadata.revision())
                .saturating_add(1);
            self.metadata.replace_inner(CredentialMetadata::from_parts(
                asr_channels,
                llm_channels,
                active_asr,
                active_llm,
                active_omni,
                revision,
            ));
            changed = true;
        }

        for omni in std::mem::take(&mut legacy.omni_channels) {
            if omni.id.trim().is_empty() {
                continue;
            }
            if !self
                .omni_channels
                .iter()
                .any(|existing| existing.id == omni.id)
            {
                self.omni_channels.push(omni);
                changed = true;
            }
        }

        let foreign_asr_ids: BTreeSet<String> = legacy
            .metadata
            .inner()
            .raw_channels(ChannelKind::Asr)
            .iter()
            .filter(|c| is_foreign_local_asr_channel(&c.id, &c.provider_type))
            .map(|c| c.id.clone())
            .collect();

        for (key, mut value) in std::mem::take(&mut legacy.values) {
            let is_foreign = key.namespace == CredentialNamespace::Asr
                && key.provider_id.as_deref().is_some_and(|pid| {
                    foreign_asr_ids.contains(pid) || is_foreign_local_asr_channel(pid, pid)
                });
            if is_foreign || self.values.iter().any(|(existing, _)| existing == &key) {
                value.zeroize();
                continue;
            }
            self.values.push((key, value));
            changed = true;
        }

        changed
    }

    pub(super) fn list_omni_channels(&self) -> Vec<OmniChannelRecord> {
        let mut list: Vec<OmniChannelRecord> = self
            .omni_channels
            .iter()
            .filter(|c| !c.id.trim().is_empty())
            .map(StoredOmniChannelRecord::to_public)
            .collect();
        let mut known: BTreeSet<String> = list.iter().map(|c| c.id.clone()).collect();
        for (key, value) in &self.values {
            if key.namespace == CredentialNamespace::Omni && !value.trim().is_empty() {
                if let Some(id) = &key.provider_id {
                    let trimmed = id.trim();
                    if !trimmed.is_empty() && known.insert(trimmed.to_owned()) {
                        let order = list.len() as u32;
                        list.push(OmniChannelRecord {
                            id: trimmed.to_owned(),
                            provider_type: trimmed.to_owned(),
                            name: trimmed.to_owned(),
                            enabled: true,
                            order,
                        });
                    }
                }
            }
        }
        list.sort_by_key(|c| (c.order, c.id.clone()));
        list
    }
}

/// Inserts or updates `(key, value)` while eliminating any stale duplicate keys
/// and zeroizing replaced/duplicate secret buffers. Returns `true` if modified.
pub(super) fn upsert_value(
    values: &mut Vec<(CredentialKey, String)>,
    key: CredentialKey,
    mut value: String,
) -> bool {
    let mut found = false;
    let mut changed = false;
    values.retain_mut(|(existing_key, existing_value)| {
        if existing_key != &key {
            return true;
        }
        if !found {
            found = true;
            if *existing_value != value {
                existing_value.zeroize();
                *existing_value = std::mem::take(&mut value);
                changed = true;
            } else {
                value.zeroize();
            }
            true
        } else {
            existing_value.zeroize();
            changed = true;
            false
        }
    });
    if !found {
        values.push((key, value));
        changed = true;
    }
    changed
}

pub(super) fn is_foreign_local_asr_channel(id: &str, provider_type: &str) -> bool {
    if id == IOS_SENSEVOICE_CHANNEL_ID || id == APPLE_SPEECH_CHANNEL_ID {
        return false;
    }
    matches!(
        provider_type,
        "sherpa-onnx" | "foundry-local" | "foundry-whisper"
    ) || is_device_channel(SyncNamespace::Asr, provider_type)
}

pub(super) fn needs_local_asr_normalization(doc: &VaultDocument) -> bool {
    let channels = doc.metadata.inner().raw_channels(ChannelKind::Asr);
    let active_asr = doc.metadata.inner().active_provider(ProviderSlot::Asr);
    let has_apple = channels
        .iter()
        .any(|c| c.id == APPLE_SPEECH_CHANNEL_ID && c.provider_type == APPLE_SPEECH_PROVIDER_TYPE);
    let has_sensevoice = channels.iter().any(|c| {
        c.id == IOS_SENSEVOICE_CHANNEL_ID && c.provider_type == IOS_SENSEVOICE_PROVIDER_TYPE
    });
    !has_apple
        || !has_sensevoice
        || channels
            .iter()
            .any(|c| is_foreign_local_asr_channel(&c.id, &c.provider_type))
        || (!active_asr.is_empty() && is_foreign_local_asr_channel(&active_asr, &active_asr))
}

/// Ensures built-in iOS local ASR channels exist with valid provider types,
/// purges foreign desktop-local ASR channels and zeroizes their secrets, and
/// repairs any foreign active ASR pointer. Returns `true` if modified.
pub(super) fn normalize_local_asr_channels(doc: &mut VaultDocument, bump_revision: bool) -> bool {
    if !needs_local_asr_normalization(doc) {
        return false;
    }

    let mut asr_channels = doc.metadata.inner().raw_channels(ChannelKind::Asr).to_vec();
    let removed_ids: BTreeSet<String> = asr_channels
        .iter()
        .filter(|c| is_foreign_local_asr_channel(&c.id, &c.provider_type))
        .map(|c| c.id.clone())
        .collect();
    if !removed_ids.is_empty() {
        asr_channels.retain(|c| !removed_ids.contains(&c.id));
        doc.retain_values(|key, _| {
            !(key.namespace == CredentialNamespace::Asr
                && key
                    .provider_id
                    .as_deref()
                    .is_some_and(|pid| removed_ids.contains(pid)))
        });
    }

    let llm_channels = doc.metadata.inner().raw_channels(ChannelKind::Llm).to_vec();
    let mut active_asr = doc.metadata.inner().active_provider(ProviderSlot::Asr);
    if removed_ids.contains(&active_asr)
        || (!active_asr.is_empty() && is_foreign_local_asr_channel(&active_asr, &active_asr))
    {
        active_asr = APPLE_SPEECH_CHANNEL_ID.into();
    }
    let active_llm = doc.metadata.inner().active_provider(ProviderSlot::Llm);
    let active_omni = doc.metadata.inner().active_provider(ProviderSlot::Omni);
    let revision = if bump_revision {
        doc.metadata.revision().saturating_add(1)
    } else {
        doc.metadata.revision()
    };

    let next_order = |list: &[ChannelSummary]| {
        list.iter()
            .map(|c| c.order)
            .max()
            .map(|v| v.saturating_add(1))
            .unwrap_or(0)
    };

    if let Some(apple) = asr_channels
        .iter_mut()
        .find(|c| c.id == APPLE_SPEECH_CHANNEL_ID)
    {
        apple.provider_type = APPLE_SPEECH_PROVIDER_TYPE.into();
    } else {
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

    if let Some(sensevoice) = asr_channels
        .iter_mut()
        .find(|c| c.id == IOS_SENSEVOICE_CHANNEL_ID)
    {
        sensevoice.provider_type = IOS_SENSEVOICE_PROVIDER_TYPE.into();
    } else {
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

    doc.metadata.replace_inner(CredentialMetadata::from_parts(
        asr_channels,
        llm_channels,
        active_asr,
        active_llm,
        active_omni,
        revision,
    ));
    true
}

pub(super) fn build_credential_configuration(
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

    let omni_headers_only_auth = namespace == CredentialNamespace::Omni
        && get("omni.realtime_options")
            .and_then(|raw| RealtimeOptions::parse(&raw).ok())
            .is_some_and(|opts| opts.auth_mode == RealtimeAuthMode::Headers)
        && get("omni.extra_headers")
            .map(Zeroizing::new)
            .and_then(|raw| {
                let mut headers = serde_json::from_str::<BTreeMap<String, String>>(&raw).ok()?;
                let non_empty = !headers.is_empty();
                for value in headers.values_mut() {
                    value.zeroize();
                }
                Some(non_empty)
            })
            .unwrap_or(false);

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
        llm_api_key_required: namespace == CredentialNamespace::Llm
            && provider_rules::api_key_required(
                openless_core::ProviderKind::Llm,
                doc.metadata
                    .inner()
                    .raw_channels(ChannelKind::Llm)
                    .iter()
                    .find(|channel| channel.id == channel_id)
                    .map_or(channel_id, |channel| channel.provider_type.as_str()),
                get("ark.endpoint").as_deref(),
            ),
        llm_model: has("ark.model_id"),
        codex_oauth: false,
        omni_api_key: has("omni.api_key") || omni_headers_only_auth,
        omni_endpoint: has("omni.endpoint"),
        omni_model: has("omni.model"),
    }
}

pub(super) fn compute_status(
    doc: &VaultDocument,
    preferences: &UserPreferences,
) -> CredentialsStatus {
    let pipeline_mode = effective_pipeline_mode(
        preferences.multimodal_pipeline_enabled,
        preferences.pipeline_mode,
    );

    let asr_channels = doc.metadata.inner().list_channels(ChannelKind::Asr);
    let active_asr_id = {
        let id = doc.metadata.inner().active_provider(ProviderSlot::Asr);
        if id.is_empty() {
            preferences.active_asr_provider.clone()
        } else {
            id
        }
    };
    let active_asr_record = asr_channels.iter().find(|c| c.id == active_asr_id);
    let active_asr_enabled = active_asr_record.is_none_or(|c| c.enabled);
    let active_asr_type = active_asr_record
        .map(|c| c.provider_type.as_str())
        .unwrap_or(active_asr_id.as_str());

    let llm_channels = doc.metadata.inner().list_channels(ChannelKind::Llm);
    let active_llm_id = {
        let id = doc.metadata.inner().active_provider(ProviderSlot::Llm);
        if id.is_empty() {
            preferences.active_llm_provider.clone()
        } else {
            id
        }
    };
    let active_llm_record = llm_channels.iter().find(|c| c.id == active_llm_id);
    let active_llm_enabled = active_llm_record.is_none_or(|c| c.enabled);
    let active_llm_type = active_llm_record
        .map(|c| c.provider_type.as_str())
        .unwrap_or(active_llm_id.as_str());

    let active_omni_id = {
        let id = doc.metadata.inner().active_provider(ProviderSlot::Omni);
        if id.is_empty() {
            preferences.active_omni_provider.clone()
        } else {
            id
        }
    };
    let active_omni_record = doc.omni_channels.iter().find(|c| c.id == active_omni_id);
    let active_omni_enabled = active_omni_record.is_none_or(|c| c.enabled);
    let active_omni_type = active_omni_record
        .map(|c| c.provider_type.as_str())
        .filter(|t| !t.is_empty())
        .unwrap_or(active_omni_id.as_str());

    let local_ready = matches!(
        active_asr_type,
        IOS_SENSEVOICE_PROVIDER_TYPE | APPLE_SPEECH_PROVIDER_TYPE
    )
    .then_some(true);
    let asr_cfg = build_credential_configuration(doc, CredentialNamespace::Asr, &active_asr_id);
    let asr_configured = active_asr_enabled
        && provider_rules::asr_configured(active_asr_type, &asr_cfg, local_ready);

    let llm_cfg = build_credential_configuration(doc, CredentialNamespace::Llm, &active_llm_id);
    let llm_configured = !active_llm_id.is_empty()
        && active_llm_enabled
        && provider_rules::llm_configured(active_llm_type, &llm_cfg);

    let omni_cfg = build_credential_configuration(doc, CredentialNamespace::Omni, &active_omni_id);
    let omni_configured = pipeline_mode == PipelineMode::Multimodal
        && !active_omni_id.is_empty()
        && active_omni_enabled
        && provider_rules::omni_configured(active_omni_type, &omni_cfg);

    CredentialsStatus {
        asr_configured,
        llm_configured,
        pipeline_mode,
        omni_configured,
        ..CredentialsStatus::default()
    }
}

pub(super) fn channel_public_summary(
    doc: &VaultDocument,
    namespace: SyncNamespace,
    channel_id: &str,
) -> (BTreeMap<String, String>, bool) {
    let cred_ns = match namespace {
        SyncNamespace::Asr => CredentialNamespace::Asr,
        SyncNamespace::Llm => CredentialNamespace::Llm,
        SyncNamespace::Omni => CredentialNamespace::Omni,
    };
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
}

pub(super) fn cached_endpoint(
    doc: &VaultDocument,
    namespace: CredentialNamespace,
    channel_id: &str,
) -> Option<String> {
    const KEYS: [&str; 4] = [
        "ark.endpoint",
        "omni.endpoint",
        "llm.endpoint",
        "openai.endpoint",
    ];
    if channel_id.trim().is_empty() {
        return None;
    }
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
}
