use std::collections::{BTreeMap, HashMap};
use std::fmt;
use std::sync::atomic::{AtomicBool, Ordering};

use serde::{Deserialize, Serialize};
use serde_json::Value;

use super::accounts::{credential_metadata, deserialize_omni_realtime_options};

pub(super) const CHANNELS_SCHEMA_VERSION: u32 = 2;

#[derive(Serialize, Deserialize, Default, Clone)]
#[allow(non_snake_case)]
pub(super) struct CredsRoot {
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub(super) web_search: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub(super) deepseek_suite: Option<String>,
    #[serde(default = "credsroot_default_version")]
    pub(super) version: u32,
    #[serde(default)]
    pub(super) active: CredsActive,
    #[serde(default)]
    pub(super) providers: CredsProviders,
    #[serde(default)]
    pub(super) omni: CredsOmni,
    #[serde(default, skip_serializing_if = "is_zero")]
    pub(super) metadata_revision: u64,
    #[serde(default, skip_serializing_if = "CredsMarketplace::is_empty")]
    pub(super) marketplace: CredsMarketplace,
    #[serde(default, skip_serializing_if = "CredsCloudSync::is_empty")]
    pub(super) cloud_sync: CredsCloudSync,
    #[serde(flatten, default, skip_serializing_if = "BTreeMap::is_empty")]
    pub(super) extra: BTreeMap<String, Value>,
}

impl fmt::Debug for CredsRoot {
    fn fmt(&self, formatter: &mut fmt::Formatter<'_>) -> fmt::Result {
        formatter
            .debug_struct("CredsRoot")
            .field("version", &self.version)
            .field("metadata_revision", &self.metadata_revision)
            .field("active", &self.active)
            .field("providers", &self.providers)
            .field("omni", &self.omni)
            .field("web_search_present", &self.web_search.is_some())
            .field("deepseek_suite_present", &self.deepseek_suite.is_some())
            .field("marketplace", &self.marketplace)
            .field("cloud_sync", &self.cloud_sync)
            .field("extra_keys", &self.extra.len())
            .finish()
    }
}

fn credsroot_default_version() -> u32 {
    1
}

#[derive(Serialize, Deserialize, Clone)]
pub(super) struct CredsActive {
    #[serde(default = "creds_default_asr")]
    pub(super) asr: String,
    #[serde(default = "creds_default_llm")]
    pub(super) llm: String,
    #[serde(flatten, default, skip_serializing_if = "BTreeMap::is_empty")]
    pub(super) extra: BTreeMap<String, Value>,
}

impl fmt::Debug for CredsActive {
    fn fmt(&self, formatter: &mut fmt::Formatter<'_>) -> fmt::Result {
        formatter
            .debug_struct("CredsActive")
            .field("asr", &self.asr)
            .field("llm", &self.llm)
            .field("extra_keys", &self.extra.len())
            .finish()
    }
}

impl Default for CredsActive {
    fn default() -> Self {
        Self {
            asr: creds_default_asr(),
            llm: creds_default_llm(),
            extra: BTreeMap::new(),
        }
    }
}

fn creds_default_asr() -> String {
    #[cfg(windows)]
    {
        crate::asr::local::foundry::PROVIDER_ID.into()
    }
    #[cfg(target_os = "macos")]
    {
        "volcengine".into()
    }
}

fn creds_default_llm() -> String {
    "ark".into()
}

#[derive(Serialize, Deserialize, Default, Clone)]
pub(super) struct CredsProviders {
    #[serde(default)]
    pub(super) asr: HashMap<String, CredsAsrEntry>,
    #[serde(default)]
    pub(super) llm: HashMap<String, CredsLlmEntry>,
    #[serde(flatten, default, skip_serializing_if = "BTreeMap::is_empty")]
    pub(super) extra: BTreeMap<String, Value>,
}

impl fmt::Debug for CredsProviders {
    fn fmt(&self, formatter: &mut fmt::Formatter<'_>) -> fmt::Result {
        formatter
            .debug_struct("CredsProviders")
            .field("asr_count", &self.asr.len())
            .field("llm_count", &self.llm.len())
            .field("extra_keys", &self.extra.len())
            .finish()
    }
}

#[derive(Serialize, Deserialize, Clone)]
pub(super) struct CredsOmni {
    #[serde(default = "creds_default_omni")]
    pub(super) active: String,
    #[serde(default)]
    pub(super) providers: HashMap<String, CredsOmniEntry>,
    #[serde(flatten, default, skip_serializing_if = "BTreeMap::is_empty")]
    pub(super) extra: BTreeMap<String, Value>,
}

impl fmt::Debug for CredsOmni {
    fn fmt(&self, formatter: &mut fmt::Formatter<'_>) -> fmt::Result {
        formatter
            .debug_struct("CredsOmni")
            .field("active", &self.active)
            .field("provider_count", &self.providers.len())
            .field("extra_keys", &self.extra.len())
            .finish()
    }
}

impl Default for CredsOmni {
    fn default() -> Self {
        Self {
            active: creds_default_omni(),
            providers: HashMap::new(),
            extra: BTreeMap::new(),
        }
    }
}

pub(super) fn creds_default_omni() -> String {
    "custom".into()
}

#[derive(Serialize, Deserialize, Default, Clone, PartialEq)]
#[allow(non_snake_case)]
pub(super) struct CredsOmniEntry {
    #[serde(flatten)]
    pub(super) channel: ChannelMeta,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub(super) displayName: Option<String>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub(super) apiKey: Option<String>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub(super) baseURL: Option<String>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub(super) model: Option<String>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub(super) temperature: Option<f64>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub(super) extraHeaders: Option<HashMap<String, String>>,
    #[serde(
        default,
        skip_serializing_if = "Option::is_none",
        deserialize_with = "deserialize_omni_realtime_options"
    )]
    pub(super) realtimeOptions: Option<openless_core::omni::realtime_options::RealtimeOptions>,
    #[serde(flatten, default, skip_serializing_if = "BTreeMap::is_empty")]
    pub(super) extra: BTreeMap<String, Value>,
}

impl fmt::Debug for CredsOmniEntry {
    fn fmt(&self, formatter: &mut fmt::Formatter<'_>) -> fmt::Result {
        formatter
            .debug_struct("CredsOmniEntry")
            .field("channel", &self.channel)
            .field("displayName", &self.displayName)
            .field("apiKey", &redacted_presence(&self.apiKey))
            .field("baseURL_present", &self.baseURL.is_some())
            .field("model", &self.model)
            .field("temperature", &self.temperature)
            .field(
                "extraHeaders_count",
                &self.extraHeaders.as_ref().map_or(0, HashMap::len),
            )
            .field("realtimeOptions_present", &self.realtimeOptions.is_some())
            .field("extra_keys", &self.extra.len())
            .finish()
    }
}

impl CredsOmniEntry {
    pub(super) fn is_empty(&self) -> bool {
        if self.channel.providerType.is_some() || !self.extra.is_empty() {
            return false;
        }
        self.apiKey.as_deref().unwrap_or("").is_empty()
            && self.baseURL.as_deref().unwrap_or("").is_empty()
            && self.model.as_deref().unwrap_or("").is_empty()
            && self.temperature.is_none()
            && self.realtimeOptions.is_none()
            && self
                .extraHeaders
                .as_ref()
                .map(|h| h.is_empty())
                .unwrap_or(true)
    }
}

#[derive(Serialize, Deserialize, Default, Clone)]
#[allow(non_snake_case)]
pub(super) struct CredsMarketplace {
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub(super) githubAccessToken: Option<MarketplaceGithubToken>,
    #[serde(flatten, default, skip_serializing_if = "BTreeMap::is_empty")]
    pub(super) extra: BTreeMap<String, Value>,
}

impl fmt::Debug for CredsMarketplace {
    fn fmt(&self, formatter: &mut fmt::Formatter<'_>) -> fmt::Result {
        formatter
            .debug_struct("CredsMarketplace")
            .field("githubAccessToken", &self.githubAccessToken)
            .field("extra_keys", &self.extra.len())
            .finish()
    }
}

impl CredsMarketplace {
    pub(super) fn is_empty(&self) -> bool {
        self.githubAccessToken.is_none() && self.extra.is_empty()
    }
}

#[derive(Serialize, Deserialize, Clone)]
#[serde(transparent)]
pub(super) struct MarketplaceGithubToken(pub(super) String);

impl fmt::Debug for MarketplaceGithubToken {
    fn fmt(&self, formatter: &mut fmt::Formatter<'_>) -> fmt::Result {
        formatter.write_str("[REDACTED]")
    }
}

#[derive(Serialize, Deserialize, Default, Clone)]
#[allow(non_snake_case)]
pub(super) struct CredsCloudSync {
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub(super) customToken: Option<CloudSyncCustomToken>,
    #[serde(flatten, default, skip_serializing_if = "BTreeMap::is_empty")]
    pub(super) extra: BTreeMap<String, Value>,
}

impl fmt::Debug for CredsCloudSync {
    fn fmt(&self, formatter: &mut fmt::Formatter<'_>) -> fmt::Result {
        formatter
            .debug_struct("CredsCloudSync")
            .field("customToken", &self.customToken)
            .field("extra_keys", &self.extra.len())
            .finish()
    }
}

impl CredsCloudSync {
    pub(super) fn is_empty(&self) -> bool {
        self.customToken.is_none() && self.extra.is_empty()
    }
}

#[derive(Serialize, Deserialize, Clone)]
#[serde(transparent)]
pub(super) struct CloudSyncCustomToken(pub(super) String);

impl fmt::Debug for CloudSyncCustomToken {
    fn fmt(&self, formatter: &mut fmt::Formatter<'_>) -> fmt::Result {
        formatter.write_str("[REDACTED]")
    }
}

#[derive(Debug, Serialize, Deserialize, Clone, PartialEq)]
#[allow(non_snake_case)]
pub(super) struct ChannelMeta {
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub(super) providerType: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub(super) order: Option<u32>,
    #[serde(default = "channel_default_enabled", skip_serializing_if = "is_true")]
    pub(super) enabled: bool,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub(super) lastTest: Option<ChannelTest>,
}

impl Default for ChannelMeta {
    fn default() -> Self {
        Self {
            providerType: None,
            order: None,
            enabled: channel_default_enabled(),
            lastTest: None,
        }
    }
}

fn channel_default_enabled() -> bool {
    true
}

fn is_true(value: &bool) -> bool {
    *value
}

fn is_zero(value: &u64) -> bool {
    *value == 0
}

#[derive(Serialize, Deserialize, Clone, PartialEq)]
#[allow(non_snake_case)]
pub(super) struct ChannelTest {
    pub(super) ok: bool,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub(super) latencyMs: Option<u32>,
    pub(super) at: i64,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub(super) error: Option<String>,
    #[serde(flatten, default, skip_serializing_if = "BTreeMap::is_empty")]
    pub(super) extra: BTreeMap<String, Value>,
}

impl fmt::Debug for ChannelTest {
    fn fmt(&self, formatter: &mut fmt::Formatter<'_>) -> fmt::Result {
        formatter
            .debug_struct("ChannelTest")
            .field("ok", &self.ok)
            .field("latencyMs", &self.latencyMs)
            .field("at", &self.at)
            .field("error_present", &self.error.is_some())
            .field("extra_keys", &self.extra.len())
            .finish()
    }
}

#[derive(Serialize, Deserialize, Default, Clone)]
#[allow(non_snake_case)]
pub(super) struct CredsAsrEntry {
    #[serde(flatten)]
    pub(super) channel: ChannelMeta,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub(super) displayName: Option<String>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub(super) apiKey: Option<String>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub(super) baseURL: Option<String>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub(super) model: Option<String>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub(super) appKey: Option<String>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub(super) accessKey: Option<String>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub(super) resourceId: Option<String>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub(super) authMode: Option<String>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub(super) volcengineService: Option<String>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub(super) volcengineApiKey: Option<String>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub(super) vocabularyId: Option<String>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub(super) advancedConfig: Option<String>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub(super) xfyunAppId: Option<String>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub(super) xfyunApiKey: Option<String>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub(super) tencentCloudAppId: Option<String>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub(super) tencentCloudSecretId: Option<String>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub(super) tencentCloudSecretKey: Option<String>,
    #[serde(flatten, default, skip_serializing_if = "BTreeMap::is_empty")]
    pub(super) extra: BTreeMap<String, Value>,
}

impl fmt::Debug for CredsAsrEntry {
    fn fmt(&self, formatter: &mut fmt::Formatter<'_>) -> fmt::Result {
        formatter
            .debug_struct("CredsAsrEntry")
            .field("channel", &self.channel)
            .field("displayName", &self.displayName)
            .field("apiKey", &redacted_presence(&self.apiKey))
            .field("baseURL_present", &self.baseURL.is_some())
            .field("model", &self.model)
            .field("appKey", &redacted_presence(&self.appKey))
            .field("accessKey", &redacted_presence(&self.accessKey))
            .field("volcengineApiKey", &redacted_presence(&self.volcengineApiKey))
            .field("xfyunApiKey", &redacted_presence(&self.xfyunApiKey))
            .field(
                "tencentCloudSecretKey",
                &redacted_presence(&self.tencentCloudSecretKey),
            )
            .field("extra_keys", &self.extra.len())
            .finish()
    }
}

impl CredsAsrEntry {
    pub(super) fn is_empty(&self) -> bool {
        if self.channel.providerType.is_some() || !self.extra.is_empty() {
            return false;
        }
        self.has_no_content()
    }

    pub(super) fn has_no_content(&self) -> bool {
        self.displayName.as_deref().unwrap_or("").is_empty()
            && self.apiKey.as_deref().unwrap_or("").is_empty()
            && self.baseURL.as_deref().unwrap_or("").is_empty()
            && self.model.as_deref().unwrap_or("").is_empty()
            && self.appKey.as_deref().unwrap_or("").is_empty()
            && self.accessKey.as_deref().unwrap_or("").is_empty()
            && self.resourceId.as_deref().unwrap_or("").is_empty()
            && self.volcengineService.as_deref().unwrap_or("").is_empty()
            && self.authMode.as_deref().unwrap_or("").is_empty()
            && self.volcengineApiKey.as_deref().unwrap_or("").is_empty()
            && self.vocabularyId.as_deref().unwrap_or("").is_empty()
            && self.advancedConfig.as_deref().unwrap_or("").is_empty()
            && self.xfyunAppId.as_deref().unwrap_or("").is_empty()
            && self.xfyunApiKey.as_deref().unwrap_or("").is_empty()
            && self.tencentCloudAppId.as_deref().unwrap_or("").is_empty()
            && self
                .tencentCloudSecretId
                .as_deref()
                .unwrap_or("")
                .is_empty()
            && self
                .tencentCloudSecretKey
                .as_deref()
                .unwrap_or("")
                .is_empty()
            && self.extra.is_empty()
    }
}

#[derive(Serialize, Deserialize, Default, Clone)]
#[allow(non_snake_case)]
pub(super) struct CredsLlmEntry {
    #[serde(flatten)]
    pub(super) channel: ChannelMeta,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub(super) displayName: Option<String>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub(super) apiKey: Option<String>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub(super) baseURL: Option<String>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub(super) model: Option<String>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub(super) temperature: Option<f64>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub(super) extraHeaders: Option<HashMap<String, String>>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub(super) requestFormat: Option<String>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub(super) messagesThinking: Option<String>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub(super) maxTokens: Option<String>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub(super) thinkingBudget: Option<String>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub(super) serviceTier: Option<String>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub(super) polishContextWindowMinutes: Option<String>,
    #[serde(flatten, default, skip_serializing_if = "BTreeMap::is_empty")]
    pub(super) extra: BTreeMap<String, Value>,
}

impl fmt::Debug for CredsLlmEntry {
    fn fmt(&self, formatter: &mut fmt::Formatter<'_>) -> fmt::Result {
        formatter
            .debug_struct("CredsLlmEntry")
            .field("channel", &self.channel)
            .field("displayName", &self.displayName)
            .field("apiKey", &redacted_presence(&self.apiKey))
            .field("baseURL_present", &self.baseURL.is_some())
            .field("model", &self.model)
            .field("temperature", &self.temperature)
            .field(
                "extraHeaders_count",
                &self.extraHeaders.as_ref().map_or(0, HashMap::len),
            )
            .field("requestFormat", &self.requestFormat)
            .field("messagesThinking", &self.messagesThinking)
            .field("maxTokens", &self.maxTokens)
            .field("thinkingBudget", &self.thinkingBudget)
            .field("serviceTier", &self.serviceTier)
            .field(
                "polishContextWindowMinutes",
                &self.polishContextWindowMinutes,
            )
            .field("extra_keys", &self.extra.len())
            .finish()
    }
}

impl CredsLlmEntry {
    pub(super) fn protocol_option(&mut self, account: &str) -> anyhow::Result<&mut Option<String>> {
        use openless_core::llm_protocol::*;
        match account {
            REQUEST_FORMAT_ACCOUNT => Ok(&mut self.requestFormat),
            MESSAGES_THINKING_ACCOUNT => Ok(&mut self.messagesThinking),
            MAX_TOKENS_ACCOUNT => Ok(&mut self.maxTokens),
            THINKING_BUDGET_ACCOUNT => Ok(&mut self.thinkingBudget),
            SERVICE_TIER_ACCOUNT => Ok(&mut self.serviceTier),
            _ => anyhow::bail!("unsupported LLM protocol option"),
        }
    }

    pub(super) fn protocol_option_ref(&self, account: &str) -> anyhow::Result<&Option<String>> {
        use openless_core::llm_protocol::*;
        match account {
            REQUEST_FORMAT_ACCOUNT => Ok(&self.requestFormat),
            MESSAGES_THINKING_ACCOUNT => Ok(&self.messagesThinking),
            MAX_TOKENS_ACCOUNT => Ok(&self.maxTokens),
            THINKING_BUDGET_ACCOUNT => Ok(&self.thinkingBudget),
            SERVICE_TIER_ACCOUNT => Ok(&self.serviceTier),
            _ => anyhow::bail!("unsupported LLM protocol option"),
        }
    }

    pub(super) fn is_empty(&self) -> bool {
        if self.channel.providerType.is_some()
            || !self.extra.is_empty()
            || !self
                .polishContextWindowMinutes
                .as_deref()
                .unwrap_or("")
                .trim()
                .is_empty()
        {
            return false;
        }
        self.has_no_content()
    }

    pub(super) fn has_no_content(&self) -> bool {
        self.displayName.as_deref().unwrap_or("").is_empty()
            && self.apiKey.as_deref().unwrap_or("").is_empty()
            && self.baseURL.as_deref().unwrap_or("").is_empty()
            && self.model.as_deref().unwrap_or("").is_empty()
            && self.temperature.is_none()
            && self.requestFormat.is_none()
            && self.messagesThinking.is_none()
            && self.maxTokens.is_none()
            && self.thinkingBudget.is_none()
            && self.serviceTier.is_none()
            && self
                .extraHeaders
                .as_ref()
                .map(|h| h.is_empty())
                .unwrap_or(true)
            && self.extra.is_empty()
    }
}

pub(super) trait HasChannelMeta {
    fn meta(&self) -> &ChannelMeta;
    fn meta_mut(&mut self) -> &mut ChannelMeta;
    fn is_blank(&self) -> bool;
}

impl HasChannelMeta for CredsAsrEntry {
    fn meta(&self) -> &ChannelMeta {
        &self.channel
    }
    fn meta_mut(&mut self) -> &mut ChannelMeta {
        &mut self.channel
    }
    fn is_blank(&self) -> bool {
        self.has_no_content()
    }
}

impl HasChannelMeta for CredsLlmEntry {
    fn meta(&self) -> &ChannelMeta {
        &self.channel
    }
    fn meta_mut(&mut self) -> &mut ChannelMeta {
        &mut self.channel
    }
    fn is_blank(&self) -> bool {
        self.has_no_content()
    }
}

pub(super) fn channel_provider_type<'a, V: HasChannelMeta>(key: &'a str, entry: &'a V) -> &'a str {
    entry.meta().providerType.as_deref().unwrap_or(key)
}

fn migrate_channel_map<V: HasChannelMeta>(map: &mut HashMap<String, V>, active: &str) -> bool {
    if map.is_empty()
        || map
            .values()
            .all(|entry| entry.meta().providerType.is_some())
    {
        return false;
    }

    let mut keys: Vec<String> = map.keys().cloned().collect();
    let is_blank: HashMap<&String, bool> = map
        .iter()
        .map(|(key, entry)| (key, entry.is_blank()))
        .collect();
    keys.sort_by(|left, right| {
        let key_of = |key: &String| {
            (
                key != active,
                is_blank.get(key).copied().unwrap_or(true),
                key.clone(),
            )
        };
        key_of(left).cmp(&key_of(right))
    });

    let mut changed = false;
    for (index, key) in keys.iter().enumerate() {
        let provider_type = key.clone();
        let Some(entry) = map.get_mut(key) else {
            continue;
        };
        let meta = entry.meta_mut();
        if meta.providerType.is_none() {
            meta.providerType = Some(provider_type);
            changed = true;
        }
        if meta.order.is_none() {
            meta.order = Some(index as u32);
            changed = true;
        }
    }
    changed
}

fn migrate_legacy_omni_slot(omni: &mut CredsOmni) -> bool {
    let Some(legacy) = omni.providers.get("") else {
        return false;
    };
    if !matches!(
        legacy.channel.providerType.as_deref(),
        None | Some("" | "custom")
    ) {
        return false;
    }
    let mut recovered = legacy.clone();
    recovered.channel.providerType = Some(creds_default_omni());
    if let Some(current) = omni.providers.get("custom") {
        if !matches!(
            current.channel.providerType.as_deref(),
            None | Some("" | "custom")
        ) {
            return false;
        }
        let mut normalized = current.clone();
        normalized.channel.providerType = Some(creds_default_omni());
        if normalized != recovered {
            return false;
        }
    }
    omni.providers.remove("");
    omni.providers.insert(creds_default_omni(), recovered);
    if omni.active.is_empty() {
        omni.active = creds_default_omni();
    }
    static RECOVERY_LOGGED: AtomicBool = AtomicBool::new(false);
    if !RECOVERY_LOGGED.swap(true, Ordering::Relaxed) {
        log::info!("[e2ee-capture] stage=legacy_omni_identity code=recovered");
    }
    true
}

pub(super) fn migrate_channels(root: &mut CredsRoot) -> bool {
    let active_asr = root.active.asr.clone();
    let active_llm = root.active.llm.clone();
    let asr_changed = migrate_channel_map(&mut root.providers.asr, &active_asr);
    let llm_changed = migrate_channel_map(&mut root.providers.llm, &active_llm);

    let seeded = if root.version < CHANNELS_SCHEMA_VERSION {
        let seeded = seed_default_channels(root);
        root.version = CHANNELS_SCHEMA_VERSION;
        seeded
    } else {
        false
    };

    let metadata = credential_metadata(root);
    root.active.asr = metadata.selected_provider(openless_core::ProviderSlot::Asr);
    root.active.llm = metadata.selected_provider(openless_core::ProviderSlot::Llm);
    let selection_changed = root.active.asr != active_asr || root.active.llm != active_llm;
    if selection_changed {
        root.metadata_revision = root.metadata_revision.saturating_add(1);
    }
    let changed = asr_changed || llm_changed || seeded || selection_changed;
    migrate_legacy_omni_slot(&mut root.omni) || changed
}

#[cfg(windows)]
fn seed_default_channels(root: &mut CredsRoot) -> bool {
    if root.providers.asr.is_empty() {
        let id = crate::asr::local::foundry::PROVIDER_ID.to_string();
        root.providers.asr.insert(
            id.clone(),
            CredsAsrEntry {
                channel: ChannelMeta {
                    providerType: Some(id.clone()),
                    order: Some(0),
                    enabled: true,
                    lastTest: None,
                },
                ..Default::default()
            },
        );
        root.active.asr = id;
        return true;
    }

    false
}

#[cfg(target_os = "macos")]
fn seed_default_channels(_: &mut CredsRoot) -> bool {
    false
}

pub(super) fn clean_credentials(root: &CredsRoot) -> CredsRoot {
    let mut cleaned = root.clone();
    cleaned.providers.asr.retain(|_, v| !v.is_empty());
    cleaned.providers.llm.retain(|_, v| !v.is_empty());
    cleaned.omni.providers.retain(|_, v| !v.is_empty());
    cleaned
}

pub(super) fn legacy_vault_has_credentials(root: &CredsRoot) -> bool {
    !root.providers.asr.is_empty()
        || !root.providers.llm.is_empty()
        || !root.omni.providers.is_empty()
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub enum CredentialAccount {
    VolcengineAppKey,
    VolcengineAccessKey,
    VolcengineResourceId,
    VolcengineService,
    VolcengineAuthMode,
    VolcengineApiKey,
    ArkApiKey,
    ArkModelId,
    ArkEndpoint,
    AsrApiKey,
    AsrEndpoint,
    AsrModel,
    AsrVocabularyId,
    AsrAdvancedConfig,
    XfyunAppId,
    XfyunApiKey,
    TencentCloudAppId,
    TencentCloudSecretId,
    TencentCloudSecretKey,
    OmniApiKey,
    OmniEndpoint,
    OmniModel,
}

impl CredentialAccount {
    pub fn keyring_account(&self) -> &'static str {
        match self {
            CredentialAccount::VolcengineAppKey => "volcengine.app_key",
            CredentialAccount::VolcengineAccessKey => "volcengine.access_key",
            CredentialAccount::VolcengineResourceId => "volcengine.resource_id",
            CredentialAccount::VolcengineService => "volcengine.service",
            CredentialAccount::VolcengineAuthMode => "volcengine.auth_mode",
            CredentialAccount::VolcengineApiKey => "volcengine.api_key",
            CredentialAccount::ArkApiKey => "ark.api_key",
            CredentialAccount::ArkModelId => "ark.model_id",
            CredentialAccount::ArkEndpoint => "ark.endpoint",
            CredentialAccount::AsrApiKey => "asr.api_key",
            CredentialAccount::AsrEndpoint => "asr.endpoint",
            CredentialAccount::AsrModel => "asr.model",
            CredentialAccount::AsrVocabularyId => "asr.vocabulary_id",
            CredentialAccount::AsrAdvancedConfig => "asr.advanced_config",
            CredentialAccount::XfyunAppId => "xfyun.app_id",
            CredentialAccount::XfyunApiKey => "xfyun.api_key",
            CredentialAccount::TencentCloudAppId => "tencent_cloud.app_id",
            CredentialAccount::TencentCloudSecretId => "tencent_cloud.secret_id",
            CredentialAccount::TencentCloudSecretKey => "tencent_cloud.secret_key",
            CredentialAccount::OmniApiKey => "omni.api_key",
            CredentialAccount::OmniEndpoint => "omni.endpoint",
            CredentialAccount::OmniModel => "omni.model",
        }
    }

    pub fn all() -> &'static [CredentialAccount] {
        &[
            CredentialAccount::VolcengineAppKey,
            CredentialAccount::VolcengineAccessKey,
            CredentialAccount::VolcengineResourceId,
            CredentialAccount::VolcengineService,
            CredentialAccount::VolcengineAuthMode,
            CredentialAccount::VolcengineApiKey,
            CredentialAccount::ArkApiKey,
            CredentialAccount::ArkModelId,
            CredentialAccount::ArkEndpoint,
            CredentialAccount::AsrApiKey,
            CredentialAccount::AsrEndpoint,
            CredentialAccount::AsrModel,
            CredentialAccount::AsrVocabularyId,
            CredentialAccount::AsrAdvancedConfig,
            CredentialAccount::XfyunAppId,
            CredentialAccount::XfyunApiKey,
            CredentialAccount::TencentCloudAppId,
            CredentialAccount::TencentCloudSecretId,
            CredentialAccount::TencentCloudSecretKey,
            CredentialAccount::OmniApiKey,
            CredentialAccount::OmniEndpoint,
            CredentialAccount::OmniModel,
        ]
    }
}

#[derive(Clone, Default, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct CredentialsSnapshot {
    pub volcengine_app_key: Option<String>,
    pub volcengine_access_key: Option<String>,
    pub volcengine_resource_id: Option<String>,
    pub volcengine_service: Option<String>,
    pub volcengine_auth_mode: Option<String>,
    pub volcengine_api_key: Option<String>,
    pub asr_api_key: Option<String>,
    pub asr_endpoint: Option<String>,
    pub asr_model: Option<String>,
    pub xfyun_app_id: Option<String>,
    pub xfyun_api_key: Option<String>,
    pub tencent_cloud_app_id: Option<String>,
    pub tencent_cloud_secret_id: Option<String>,
    pub tencent_cloud_secret_key: Option<String>,
    pub ark_api_key: Option<String>,
    pub ark_model_id: Option<String>,
    pub ark_endpoint: Option<String>,
    pub active_omni_provider: String,
    pub omni_api_key: Option<String>,
    pub omni_endpoint: Option<String>,
    pub omni_model: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub omni_realtime_auth_mode: Option<openless_core::omni::realtime_options::RealtimeAuthMode>,
}

impl fmt::Debug for CredentialsSnapshot {
    fn fmt(&self, formatter: &mut fmt::Formatter<'_>) -> fmt::Result {
        formatter
            .debug_struct("CredentialsSnapshot")
            .field(
                "volcengine_app_key",
                &redacted_presence(&self.volcengine_app_key),
            )
            .field(
                "volcengine_access_key",
                &redacted_presence(&self.volcengine_access_key),
            )
            .field("volcengine_service", &self.volcengine_service)
            .field("volcengine_auth_mode", &self.volcengine_auth_mode)
            .field(
                "volcengine_api_key",
                &redacted_presence(&self.volcengine_api_key),
            )
            .field("asr_api_key", &redacted_presence(&self.asr_api_key))
            .field("asr_endpoint_present", &self.asr_endpoint.is_some())
            .field("asr_model", &self.asr_model)
            .field("xfyun_api_key", &redacted_presence(&self.xfyun_api_key))
            .field(
                "tencent_cloud_secret_key",
                &redacted_presence(&self.tencent_cloud_secret_key),
            )
            .field("ark_api_key", &redacted_presence(&self.ark_api_key))
            .field("ark_model_id", &self.ark_model_id)
            .field("ark_endpoint_present", &self.ark_endpoint.is_some())
            .field("active_omni_provider", &self.active_omni_provider)
            .field("omni_api_key", &redacted_presence(&self.omni_api_key))
            .field("omni_endpoint_present", &self.omni_endpoint.is_some())
            .field("omni_model", &self.omni_model)
            .field("omni_realtime_auth_mode", &self.omni_realtime_auth_mode)
            .finish()
    }
}

pub(crate) struct CredentialConfigurationSnapshot {
    pub active_asr_provider: String,
    pub active_llm_provider: String,
    pub credentials: CredentialsSnapshot,
}

fn redacted_presence(value: &Option<String>) -> &'static str {
    if value.as_deref().is_some_and(|v| !v.is_empty()) {
        "[REDACTED]"
    } else {
        "None"
    }
}
