use std::collections::{BTreeMap, HashMap};

use anyhow::{Context, Result};
use openless_core::{ChannelKind, ChannelSummary, ChannelTestSummary};
use serde::Deserialize;

use super::schema::{
    channel_provider_type, ChannelTest, CloudSyncCustomToken, CredentialAccount,
    CredentialConfigurationSnapshot, CredentialsSnapshot, CredsRoot, HasChannelMeta,
    MarketplaceGithubToken,
};

const RESERVED_EXTRA_HEADER_NAMES: &[&str] = &[
    "authorization",
    "content-type",
    "accept",
    "host",
    "content-length",
];

pub(super) fn llm_extra_headers(root: &CredsRoot, provider_id: &str) -> HashMap<String, String> {
    root.providers
        .llm
        .get(provider_id)
        .and_then(|entry| entry.extraHeaders.clone())
        .unwrap_or_default()
}

pub(super) fn llm_extra_headers_json(root: &CredsRoot, provider_id: &str) -> Result<Option<String>> {
    let headers = llm_extra_headers(root, provider_id);
    if headers.is_empty() {
        return Ok(None);
    }
    let ordered = headers.into_iter().collect::<BTreeMap<_, _>>();
    serde_json::to_string(&ordered)
        .map(Some)
        .context("encode LLM extra headers")
}

pub(super) fn active_llm_extra_headers_json(root: &CredsRoot) -> Result<Option<String>> {
    llm_extra_headers_json(root, &root.active.llm)
}

pub(super) fn omni_extra_headers(root: &CredsRoot, provider_id: &str) -> HashMap<String, String> {
    root.omni
        .providers
        .get(provider_id)
        .and_then(|entry| entry.extraHeaders.clone())
        .unwrap_or_default()
}

pub(super) fn omni_extra_headers_json(
    root: &CredsRoot,
    provider_id: &str,
) -> Result<Option<String>> {
    let headers = omni_extra_headers(root, provider_id);
    if headers.is_empty() {
        return Ok(None);
    }
    let ordered = headers.into_iter().collect::<BTreeMap<_, _>>();
    serde_json::to_string(&ordered)
        .map(Some)
        .context("encode omni extra headers")
}

pub(super) fn active_omni_extra_headers_json(root: &CredsRoot) -> Result<Option<String>> {
    omni_extra_headers_json(root, &root.omni.active)
}

pub(super) fn is_valid_llm_temperature(temperature: f64) -> bool {
    temperature.is_finite() && (0.0..=2.0).contains(&temperature)
}

pub(super) fn llm_temperature_value(root: &CredsRoot, provider_id: &str) -> Option<f64> {
    root.providers
        .llm
        .get(provider_id)
        .and_then(|entry| entry.temperature)
        .filter(|temperature| is_valid_llm_temperature(*temperature))
}

pub(super) fn llm_temperature_string(root: &CredsRoot, provider_id: &str) -> Option<String> {
    llm_temperature_value(root, provider_id).map(|temperature| temperature.to_string())
}

pub(super) fn active_llm_temperature_string(root: &CredsRoot) -> Option<String> {
    llm_temperature_string(root, &root.active.llm)
}

pub(super) fn set_llm_temperature_for_provider_in_root(
    root: &mut CredsRoot,
    provider_id: &str,
    temperature: Option<f64>,
) {
    root.providers
        .llm
        .entry(provider_id.to_string())
        .or_default()
        .temperature = temperature;
}

pub(super) fn normalize_llm_context_window(value: Option<&str>) -> Option<String> {
    value
        .map(str::trim)
        .filter(|value| !value.is_empty())
        .map(str::to_string)
}

pub(super) fn llm_context_window(root: &CredsRoot, provider_id: &str) -> Option<String> {
    root.providers
        .llm
        .get(provider_id)
        .and_then(|entry| normalize_llm_context_window(entry.polishContextWindowMinutes.as_deref()))
}

pub(super) fn set_llm_context_window_for_provider_in_root(
    root: &mut CredsRoot,
    provider_id: &str,
    minutes: Option<u32>,
) -> bool {
    let Some(value) = minutes.map(|value| value.to_string()) else {
        let Some(entry) = root.providers.llm.get_mut(provider_id) else {
            return false;
        };
        return entry.polishContextWindowMinutes.take().is_some();
    };
    let entry = root
        .providers
        .llm
        .entry(provider_id.to_string())
        .or_default();
    let next = Some(value);
    if entry.polishContextWindowMinutes == next {
        return false;
    }
    entry.polishContextWindowMinutes = next;
    true
}

pub(super) fn set_llm_extra_headers_for_provider_in_root(
    root: &mut CredsRoot,
    provider_id: &str,
    headers: HashMap<String, String>,
) {
    root.providers
        .llm
        .entry(provider_id.to_string())
        .or_default()
        .extraHeaders = (!headers.is_empty()).then_some(headers);
}

pub(super) fn omni_realtime_options_json(
    root: &CredsRoot,
    provider_id: &str,
) -> Result<Option<String>> {
    root.omni
        .providers
        .get(provider_id)
        .and_then(|entry| entry.realtimeOptions.as_ref())
        .map(serde_json::to_string)
        .transpose()
        .context("encode Omni Realtime options")
}

pub(super) fn parse_omni_realtime_options(
    value: &str,
) -> Result<Option<openless_core::omni::realtime_options::RealtimeOptions>> {
    if value.trim().is_empty() {
        return Ok(None);
    }
    openless_core::omni::realtime_options::RealtimeOptions::parse(value)
        .map(Some)
        .map_err(|_| {
            openless_core::BackendError::new(
                openless_core::BackendErrorCode::InvalidArgument,
                "invalid Omni Realtime options",
            )
            .into()
        })
}

pub(super) fn deserialize_omni_realtime_options<'de, D>(
    deserializer: D,
) -> std::result::Result<Option<openless_core::omni::realtime_options::RealtimeOptions>, D::Error>
where
    D: serde::Deserializer<'de>,
{
    let value = Option::<serde_json::Value>::deserialize(deserializer)?;
    value
        .map(|value| {
            let encoded = serde_json::to_string(&value)
                .map_err(|_| serde::de::Error::custom("invalid Omni Realtime options"))?;
            openless_core::omni::realtime_options::RealtimeOptions::parse(&encoded)
                .map_err(|_| serde::de::Error::custom("invalid Omni Realtime options"))
        })
        .transpose()
}

pub(super) fn set_omni_realtime_options_in_root(
    root: &mut CredsRoot,
    provider_id: &str,
    options: Option<openless_core::omni::realtime_options::RealtimeOptions>,
) {
    root.omni
        .providers
        .entry(provider_id.to_string())
        .or_default()
        .realtimeOptions = options;
}

pub(super) fn parse_omni_extra_headers_for_type(
    provider_type: &str,
    value: &str,
) -> Result<HashMap<String, String>> {
    if openless_core::provider_rules::is_realtime_omni_provider(provider_type) {
        return openless_core::omni::realtime_options::parse_headers(value).map_err(|_| {
            openless_core::BackendError::new(
                openless_core::BackendErrorCode::InvalidArgument,
                "invalid Omni Realtime extra headers",
            )
            .into()
        });
    }
    parse_extra_headers_json(value)
}

pub(super) fn parse_omni_extra_headers_for_provider(
    root: &CredsRoot,
    provider_id: &str,
    value: &str,
) -> Result<HashMap<String, String>> {
    let provider_type = root
        .omni
        .providers
        .get(provider_id)
        .and_then(|entry| entry.channel.providerType.as_deref())
        .unwrap_or(provider_id);
    parse_omni_extra_headers_for_type(provider_type, value)
}

pub(super) fn omni_temperature_value(root: &CredsRoot, provider_id: &str) -> Option<f64> {
    root.omni
        .providers
        .get(provider_id)
        .and_then(|entry| entry.temperature)
        .filter(|temperature| is_valid_llm_temperature(*temperature))
}

pub(super) fn active_omni_temperature_string(root: &CredsRoot) -> Option<String> {
    omni_temperature_string(root, &root.omni.active)
}

pub(super) fn omni_temperature_string(root: &CredsRoot, provider_id: &str) -> Option<String> {
    omni_temperature_value(root, provider_id).map(|temperature| temperature.to_string())
}

fn invalid_argument(message: &'static str) -> anyhow::Error {
    openless_core::BackendError::new(openless_core::BackendErrorCode::InvalidArgument, message)
        .into()
}

pub(super) fn parse_extra_headers_json(value: &str) -> Result<HashMap<String, String>> {
    let trimmed = value.trim();
    if trimmed.is_empty() {
        return Ok(HashMap::new());
    }

    let raw: HashMap<String, serde_json::Value> = serde_json::from_str(trimmed)
        .map_err(|_| invalid_argument("extra headers must be a JSON object"))?;
    let mut headers = HashMap::new();
    for (key, value) in raw {
        let key = key.trim();
        if key.is_empty() {
            return Err(invalid_argument("extra header name cannot be empty"));
        }
        if !is_valid_header_name(key) {
            return Err(invalid_argument("invalid extra header name"));
        }
        if is_reserved_extra_header_name(key) {
            return Err(invalid_argument(
                "reserved extra header name cannot be overridden",
            ));
        }
        let Some(value) = value.as_str() else {
            return Err(invalid_argument("extra header value must be a string"));
        };
        if value.contains('\r') || value.contains('\n') {
            return Err(invalid_argument(
                "extra header value cannot contain line breaks",
            ));
        }
        headers.insert(key.to_string(), value.to_string());
    }
    Ok(headers)
}

pub(super) fn parse_llm_temperature(value: &str) -> Result<Option<f64>> {
    let trimmed = value.trim();
    if trimmed.is_empty() {
        return Ok(None);
    }
    let temperature: f64 = trimmed
        .parse()
        .map_err(|_| invalid_argument("temperature must be a number"))?;
    if !is_valid_llm_temperature(temperature) {
        if !temperature.is_finite() {
            return Err(invalid_argument("temperature must be finite"));
        }
        return Err(invalid_argument("temperature must be between 0 and 2"));
    }
    Ok(Some(temperature))
}

fn is_valid_header_name(name: &str) -> bool {
    !name.is_empty()
        && name.bytes().all(|b| {
            matches!(
                b,
                b'!' | b'#'
                    | b'$'
                    | b'%'
                    | b'&'
                    | b'\''
                    | b'*'
                    | b'+'
                    | b'-'
                    | b'.'
                    | b'^'
                    | b'_'
                    | b'`'
                    | b'|'
                    | b'~'
                    | b'0'..=b'9'
                    | b'a'..=b'z'
                    | b'A'..=b'Z'
            )
        })
}

fn is_reserved_extra_header_name(name: &str) -> bool {
    RESERVED_EXTRA_HEADER_NAMES
        .iter()
        .any(|reserved| name.eq_ignore_ascii_case(reserved))
}

pub(super) fn lookup_marketplace_github_token(root: &CredsRoot) -> Option<String> {
    root.marketplace
        .githubAccessToken
        .as_ref()
        .map(|token| token.0.as_str())
        .filter(|token| !token.trim().is_empty())
        .map(str::to_string)
}

pub(super) fn write_marketplace_github_token(root: &mut CredsRoot, value: Option<String>) {
    root.marketplace.githubAccessToken = value.and_then(|token| {
        if token.trim().is_empty() {
            None
        } else {
            Some(MarketplaceGithubToken(token))
        }
    });
}

pub(super) fn lookup_cloud_sync_custom_token(root: &CredsRoot) -> Option<String> {
    root.cloud_sync
        .customToken
        .as_ref()
        .map(|token| token.0.as_str())
        .filter(|token| !token.trim().is_empty())
        .map(str::to_string)
}

pub(super) fn write_cloud_sync_custom_token(root: &mut CredsRoot, value: Option<String>) {
    root.cloud_sync.customToken = value.and_then(|token| {
        if token.trim().is_empty() {
            None
        } else {
            Some(CloudSyncCustomToken(token))
        }
    });
}

pub(super) fn lookup_account(root: &CredsRoot, account: CredentialAccount) -> Option<String> {
    lookup_account_for(
        root,
        &root.active.asr,
        &root.active.llm,
        &root.omni.active,
        account,
    )
}

pub(super) fn lookup_account_for(
    root: &CredsRoot,
    asr_id: &str,
    llm_id: &str,
    omni_id: &str,
    account: CredentialAccount,
) -> Option<String> {
    let asr = root.providers.asr.get(asr_id);
    let llm = root.providers.llm.get(llm_id);
    let omni = root.omni.providers.get(omni_id);
    let pick = |s: &Option<String>| s.as_ref().filter(|v| !v.is_empty()).cloned();
    match account {
        CredentialAccount::VolcengineAppKey => {
            asr.and_then(|e| pick(&e.appKey).or_else(|| pick(&e.apiKey)))
        }
        CredentialAccount::VolcengineAccessKey => asr.and_then(|e| pick(&e.accessKey)),
        CredentialAccount::VolcengineResourceId => asr.and_then(|e| pick(&e.resourceId)),
        CredentialAccount::VolcengineService => asr.and_then(|e| pick(&e.volcengineService)),
        CredentialAccount::VolcengineAuthMode => asr.and_then(|e| pick(&e.authMode)),
        CredentialAccount::VolcengineApiKey => asr.and_then(|e| pick(&e.volcengineApiKey)),
        CredentialAccount::ArkApiKey => llm.and_then(|e| pick(&e.apiKey)),
        CredentialAccount::ArkModelId => llm.and_then(|e| pick(&e.model)),
        CredentialAccount::ArkEndpoint => llm.and_then(|e| pick(&e.baseURL)),
        CredentialAccount::AsrApiKey => asr.and_then(|e| pick(&e.apiKey)),
        CredentialAccount::AsrEndpoint => asr.and_then(|e| pick(&e.baseURL)),
        CredentialAccount::AsrModel => asr.and_then(|e| pick(&e.model)),
        CredentialAccount::AsrVocabularyId => asr.and_then(|e| pick(&e.vocabularyId)),
        CredentialAccount::AsrAdvancedConfig => asr.and_then(|e| pick(&e.advancedConfig)),
        CredentialAccount::XfyunAppId => asr.and_then(|e| pick(&e.xfyunAppId)),
        CredentialAccount::XfyunApiKey => asr.and_then(|e| pick(&e.xfyunApiKey)),
        CredentialAccount::TencentCloudAppId => asr.and_then(|e| pick(&e.tencentCloudAppId)),
        CredentialAccount::TencentCloudSecretId => asr.and_then(|e| pick(&e.tencentCloudSecretId)),
        CredentialAccount::TencentCloudSecretKey => {
            asr.and_then(|e| pick(&e.tencentCloudSecretKey))
        }
        CredentialAccount::OmniApiKey => omni.and_then(|e| pick(&e.apiKey)),
        CredentialAccount::OmniEndpoint => omni.and_then(|e| pick(&e.baseURL)),
        CredentialAccount::OmniModel => omni.and_then(|e| pick(&e.model)),
    }
}

pub(super) fn lookup_omni_account(
    root: &CredsRoot,
    provider_id: &str,
    account: CredentialAccount,
) -> Result<Option<String>> {
    let entry = root.omni.providers.get(provider_id);
    let pick = |value: &Option<String>| value.as_ref().filter(|v| !v.is_empty()).cloned();
    let value = match account {
        CredentialAccount::OmniApiKey => entry.and_then(|entry| pick(&entry.apiKey)),
        CredentialAccount::OmniEndpoint => entry.and_then(|entry| pick(&entry.baseURL)),
        CredentialAccount::OmniModel => entry.and_then(|entry| pick(&entry.model)),
        _ => anyhow::bail!("credential account is not Omni-scoped"),
    };
    Ok(value)
}

pub(super) fn write_omni_account(
    root: &mut CredsRoot,
    provider_id: &str,
    account: CredentialAccount,
    value: Option<String>,
) -> Result<()> {
    let entry = root
        .omni
        .providers
        .entry(provider_id.to_string())
        .or_default();
    let normalized = value.and_then(|value| (!value.is_empty()).then_some(value));
    match account {
        CredentialAccount::OmniApiKey => entry.apiKey = normalized,
        CredentialAccount::OmniEndpoint => entry.baseURL = normalized,
        CredentialAccount::OmniModel => entry.model = normalized,
        _ => anyhow::bail!("credential account is not Omni-scoped"),
    }
    Ok(())
}

pub(super) fn write_account(
    root: &mut CredsRoot,
    account: CredentialAccount,
    value: Option<String>,
) {
    let asr_id = root.active.asr.clone();
    let llm_id = root.active.llm.clone();
    let omni_id = root.omni.active.clone();
    let normalized = value.filter(|v| !v.is_empty());
    match account {
        CredentialAccount::VolcengineAppKey => {
            let entry = root.providers.asr.entry(asr_id).or_default();
            entry.appKey = normalized;
        }
        CredentialAccount::VolcengineAccessKey => {
            let entry = root.providers.asr.entry(asr_id).or_default();
            entry.accessKey = normalized;
        }
        CredentialAccount::VolcengineResourceId => {
            let entry = root.providers.asr.entry(asr_id).or_default();
            entry.resourceId = normalized;
        }
        CredentialAccount::VolcengineService => {
            let entry = root.providers.asr.entry(asr_id).or_default();
            entry.volcengineService = normalized;
        }
        CredentialAccount::VolcengineAuthMode => {
            let entry = root.providers.asr.entry(asr_id).or_default();
            entry.authMode = normalized;
        }
        CredentialAccount::VolcengineApiKey => {
            let entry = root.providers.asr.entry(asr_id).or_default();
            entry.volcengineApiKey = normalized;
        }
        CredentialAccount::ArkApiKey => {
            let entry = root.providers.llm.entry(llm_id).or_default();
            entry.apiKey = normalized;
        }
        CredentialAccount::ArkModelId => {
            let entry = root.providers.llm.entry(llm_id).or_default();
            entry.model = normalized;
        }
        CredentialAccount::ArkEndpoint => {
            let entry = root.providers.llm.entry(llm_id).or_default();
            entry.baseURL = normalized;
        }
        CredentialAccount::AsrApiKey => {
            let entry = root.providers.asr.entry(asr_id).or_default();
            entry.apiKey = normalized;
        }
        CredentialAccount::AsrEndpoint => {
            let entry = root.providers.asr.entry(asr_id).or_default();
            entry.baseURL = normalized;
        }
        CredentialAccount::AsrModel => {
            let entry = root.providers.asr.entry(asr_id).or_default();
            entry.model = normalized;
        }
        CredentialAccount::AsrVocabularyId => {
            let entry = root.providers.asr.entry(asr_id).or_default();
            entry.vocabularyId = normalized;
        }
        CredentialAccount::AsrAdvancedConfig => {
            let entry = root.providers.asr.entry(asr_id).or_default();
            entry.advancedConfig = normalized;
        }
        CredentialAccount::XfyunAppId => {
            let entry = root.providers.asr.entry(asr_id).or_default();
            entry.xfyunAppId = normalized;
        }
        CredentialAccount::XfyunApiKey => {
            let entry = root.providers.asr.entry(asr_id).or_default();
            entry.xfyunApiKey = normalized;
        }
        CredentialAccount::TencentCloudAppId => {
            let entry = root.providers.asr.entry(asr_id).or_default();
            entry.tencentCloudAppId = normalized;
        }
        CredentialAccount::TencentCloudSecretId => {
            let entry = root.providers.asr.entry(asr_id).or_default();
            entry.tencentCloudSecretId = normalized;
        }
        CredentialAccount::TencentCloudSecretKey => {
            let entry = root.providers.asr.entry(asr_id).or_default();
            entry.tencentCloudSecretKey = normalized;
        }
        CredentialAccount::OmniApiKey => {
            let entry = root.omni.providers.entry(omni_id).or_default();
            entry.apiKey = normalized;
        }
        CredentialAccount::OmniEndpoint => {
            let entry = root.omni.providers.entry(omni_id).or_default();
            entry.baseURL = normalized;
        }
        CredentialAccount::OmniModel => {
            let entry = root.omni.providers.entry(omni_id).or_default();
            entry.model = normalized;
        }
    }
}

pub(super) fn resolved_active_asr_provider(root: &CredsRoot) -> String {
    let id = &root.active.asr;
    root.providers
        .asr
        .get(id)
        .map(|entry| channel_provider_type(id, entry))
        .unwrap_or(id)
        .to_owned()
}

pub(super) fn configuration_snapshot_from_root(
    root: &CredsRoot,
    include_omni: bool,
    preferences: &openless_core::UserPreferences,
) -> CredentialConfigurationSnapshot {
    use openless_core::ProviderSlot;
    let metadata = credential_metadata(root);
    let asr = metadata.selection(ProviderSlot::Asr, &preferences.active_asr_provider);
    let llm = metadata.selection(ProviderSlot::Llm, &preferences.active_llm_provider);
    let omni = metadata.selection(ProviderSlot::Omni, &preferences.active_omni_provider);
    let lookup = |account| {
        lookup_account_for(
            root,
            asr.channel_id(),
            llm.channel_id(),
            omni.channel_id(),
            account,
        )
    };
    CredentialConfigurationSnapshot {
        active_asr_provider: asr.provider_type().into(),
        active_llm_provider: llm.provider_type().into(),
        credentials: credentials_snapshot(root, include_omni, omni.channel_id(), lookup),
    }
}

#[cfg(test)]
pub(super) fn configuration_snapshot_with(
    include_omni: bool,
    load: impl FnOnce() -> Result<CredsRoot>,
) -> Result<CredentialConfigurationSnapshot> {
    let root = load()?;
    Ok(configuration_snapshot_from_root(
        &root,
        include_omni,
        &openless_core::UserPreferences::default_for_profile(
            &crate::build_identity::platform_profile(),
        ),
    ))
}

fn credentials_snapshot(
    root: &CredsRoot,
    include_omni: bool,
    omni_id: &str,
    lookup: impl Fn(CredentialAccount) -> Option<String>,
) -> CredentialsSnapshot {
    CredentialsSnapshot {
        volcengine_app_key: lookup(CredentialAccount::VolcengineAppKey),
        volcengine_access_key: lookup(CredentialAccount::VolcengineAccessKey),
        volcengine_resource_id: lookup(CredentialAccount::VolcengineResourceId),
        volcengine_service: lookup(CredentialAccount::VolcengineService),
        volcengine_auth_mode: lookup(CredentialAccount::VolcengineAuthMode),
        volcengine_api_key: lookup(CredentialAccount::VolcengineApiKey),
        asr_api_key: lookup(CredentialAccount::AsrApiKey),
        asr_endpoint: lookup(CredentialAccount::AsrEndpoint),
        asr_model: lookup(CredentialAccount::AsrModel),
        xfyun_app_id: lookup(CredentialAccount::XfyunAppId),
        xfyun_api_key: lookup(CredentialAccount::XfyunApiKey),
        tencent_cloud_app_id: lookup(CredentialAccount::TencentCloudAppId),
        tencent_cloud_secret_id: lookup(CredentialAccount::TencentCloudSecretId),
        tencent_cloud_secret_key: lookup(CredentialAccount::TencentCloudSecretKey),
        ark_api_key: lookup(CredentialAccount::ArkApiKey),
        ark_model_id: lookup(CredentialAccount::ArkModelId),
        ark_endpoint: lookup(CredentialAccount::ArkEndpoint),
        active_omni_provider: omni_id.to_owned(),
        omni_api_key: include_omni
            .then(|| lookup(CredentialAccount::OmniApiKey))
            .flatten(),
        omni_endpoint: include_omni
            .then(|| lookup(CredentialAccount::OmniEndpoint))
            .flatten(),
        omni_model: include_omni
            .then(|| lookup(CredentialAccount::OmniModel))
            .flatten(),
        omni_realtime_auth_mode: include_omni
            .then(|| {
                root.omni
                    .providers
                    .get(omni_id)
                    .and_then(|entry| entry.realtimeOptions.as_ref())
                    .map(|options| options.auth_mode)
            })
            .flatten(),
    }
}

impl From<&ChannelTest> for ChannelTestSummary {
    fn from(value: &ChannelTest) -> Self {
        Self {
            ok: value.ok,
            latency_ms: value.latencyMs,
            at: value.at,
            error: value.error.clone(),
        }
    }
}

impl From<&ChannelTestSummary> for ChannelTest {
    fn from(value: &ChannelTestSummary) -> Self {
        Self {
            ok: value.ok,
            latencyMs: value.latency_ms,
            at: value.at,
            error: value.error.clone(),
            extra: BTreeMap::new(),
        }
    }
}

fn channel_summaries<V: HasChannelMeta>(
    map: &HashMap<String, V>,
    name_of: impl Fn(&V) -> String,
) -> Vec<ChannelSummary> {
    let mut list: Vec<ChannelSummary> = map
        .iter()
        .map(|(id, entry)| {
            let meta = entry.meta();
            ChannelSummary {
                id: id.clone(),
                name: name_of(entry),
                provider_type: channel_provider_type(id, entry).to_string(),
                enabled: meta.enabled,
                order: meta.order.unwrap_or(u32::MAX),
                last_test: meta.lastTest.as_ref().map(ChannelTestSummary::from),
            }
        })
        .collect();
    list.sort_by(|left, right| {
        left.order
            .cmp(&right.order)
            .then_with(|| left.id.cmp(&right.id))
    });
    list
}

pub(super) fn credential_metadata(root: &CredsRoot) -> openless_core::CredentialMetadata {
    openless_core::CredentialMetadata::from_parts(
        channel_summaries(&root.providers.asr, |entry| {
            entry.displayName.clone().unwrap_or_default()
        }),
        channel_summaries(&root.providers.llm, |entry| {
            entry.displayName.clone().unwrap_or_default()
        }),
        root.active.asr.clone(),
        root.active.llm.clone(),
        root.omni.active.clone(),
        root.metadata_revision,
    )
}

fn replace_channel_metadata<V: Default + HasChannelMeta>(
    map: &mut HashMap<String, V>,
    channels: Vec<ChannelSummary>,
    mut set_name: impl FnMut(&mut V, Option<String>),
) {
    let mut previous = std::mem::take(map);
    for channel in channels {
        let mut entry = previous.remove(&channel.id).unwrap_or_default();
        let meta = entry.meta_mut();
        meta.providerType = Some(channel.provider_type);
        meta.order = Some(channel.order);
        meta.enabled = channel.enabled;
        meta.lastTest = channel.last_test.as_ref().map(ChannelTest::from);
        let name = (!channel.name.trim().is_empty()).then(|| channel.name.trim().to_string());
        set_name(&mut entry, name);
        map.insert(channel.id, entry);
    }
}

pub(super) fn apply_credential_metadata(
    root: &mut CredsRoot,
    metadata: openless_core::CredentialMetadata,
) -> Result<()> {
    let expected = root.metadata_revision.saturating_add(1);
    if metadata.revision() != expected {
        anyhow::bail!(
            "credential metadata revision conflict: expected {expected}, got {}",
            metadata.revision()
        );
    }
    replace_channel_metadata(
        &mut root.providers.asr,
        metadata.list_channels(ChannelKind::Asr),
        |entry, name| entry.displayName = name,
    );
    replace_channel_metadata(
        &mut root.providers.llm,
        metadata.list_channels(ChannelKind::Llm),
        |entry, name| entry.displayName = name,
    );
    root.active.asr = metadata.selected_provider(openless_core::ProviderSlot::Asr);
    root.active.llm = metadata.selected_provider(openless_core::ProviderSlot::Llm);
    root.omni.active = metadata.active_provider(openless_core::ProviderSlot::Omni);
    root.metadata_revision = metadata.revision();
    Ok(())
}

pub(super) fn channel_has_secrets(root: &CredsRoot, kind: ChannelKind, id: &str) -> bool {
    match kind {
        ChannelKind::Asr => root
            .providers
            .asr
            .get(id)
            .is_some_and(|entry| !entry.has_no_content()),
        ChannelKind::Llm => root
            .providers
            .llm
            .get(id)
            .is_some_and(|entry| !entry.has_no_content()),
    }
}
