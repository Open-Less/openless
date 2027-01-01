//! Provider settings use cases. Hosts supply their platform and bind inputs to a
//! draft. Only a validated edit can be persisted, including after a retry.

mod account;
mod channels;
mod draft;
mod fields;
pub mod local_models;
pub mod options;

pub use account::{pipeline_change, AccountAction, AccountChange, PipelineChange, PipelinePatch};
pub use channels::{
    backup_change, channel_matches, channel_test_error_code, split_channel_error_code, Channel,
    ChannelCheck, ChannelDirectory,
};
pub use draft::{CommittedFields, ProviderDraft, ProviderEdit, ProviderSwitch, ProviderTarget};
pub use fields::{volcengine_auth, FieldError, ProviderFields};
pub use openless_domain::channel::{VolcengineAuthMode, VolcengineService};

use crate::{
    credential_accounts::credential_key, credentials, deepseek_suite, llm_protocol, provider_rules,
    AuthRequirement, BackendError, BackendErrorCode, ChannelKind as Kind, ChannelSummary,
    DesktopPlatform, OpenLessBackend, ProviderDescriptor as Descriptor, ProviderKind as Provider,
    SecretValue,
};
use std::{collections::HashSet, sync::LazyLock};

static LLM: LazyLock<Vec<Descriptor>> =
    LazyLock::new(|| provider_rules::provider_descriptors(Provider::Llm));
static ASR: LazyLock<Vec<Descriptor>> =
    LazyLock::new(|| provider_rules::provider_descriptors(Provider::Asr));
static OMNI: LazyLock<Vec<Descriptor>> =
    LazyLock::new(|| provider_rules::provider_descriptors(Provider::Omni));

pub fn provider(kind: Kind) -> Provider {
    match kind {
        Kind::Asr => Provider::Asr,
        Kind::Llm => Provider::Llm,
    }
}

fn descriptors(kind: Provider) -> &'static [Descriptor] {
    match kind {
        Provider::Asr => &ASR,
        Provider::Llm => &LLM,
        Provider::Omni => &OMNI,
    }
}

pub fn descriptor(kind: Provider, id: &str) -> Option<&'static Descriptor> {
    descriptors(kind)
        .iter()
        .find(|item| item.provider_type.as_str() == id)
}

pub const RETIRED_ASR_PROVIDERS: &[&str] = &[
    "local-qwen3",
    "local-qwen3-mlx",
    "local-qwen3-c",
    "local-whisper",
    "apple-whisper",
];

impl DesktopPlatform {
    pub fn retired(self, id: &str) -> bool {
        self == Self::MacOs
            && crate::credentials::is_retired_asr_provider(id, RETIRED_ASR_PROVIDERS)
    }
    fn selectable(self, id: &str) -> bool {
        if id.starts_with("experimental-") || self.retired(id) {
            return false;
        }
        match id {
            "local-qwen3-mlx"
            | "local-qwen3-c"
            | "local-qwen3"
            | "local-whisper"
            | "bailian-qwen3-realtime"
            | "bailian-fun-asr-flash" => false,
            "apple-speech" => self == Self::MacOs,
            "foundry-local-whisper" => self == Self::Windows,
            "sherpa-onnx-local" => self != Self::MacOs,
            _ => true,
        }
    }
    pub fn verifiable(self, kind: Kind, id: &str) -> bool {
        !self.retired(id)
            && !id.starts_with("experimental-")
            && (local(id)
                || descriptor(provider(kind), id)
                    .is_some_and(|v| v.validation_probe != crate::ValidationProbe::Unsupported))
    }

    pub fn choices(self, scope: &ProviderScope) -> Vec<&'static Descriptor> {
        let kind = scope.provider_kind();
        descriptors(kind)
            .iter()
            .filter(|d| {
                d.provider_type.as_str() == scope.provider_id()
                    || kind != Provider::Asr
                    || self.selectable(d.provider_type.as_str())
            })
            .collect()
    }

    pub fn manages_models(self, id: &str) -> bool {
        local(id) && self != Self::MacOs
    }
}
pub fn local(id: &str) -> bool {
    crate::is_local_backup_asr(id) && descriptor(Provider::Asr, id).is_some()
}

#[derive(Clone, PartialEq)]
pub enum ProviderScope {
    Channel(Kind, ChannelSummary),
    Omni(String),
    Suite,
}
impl ProviderScope {
    pub fn id(&self) -> Option<&str> {
        match self {
            Self::Channel(_, v) => Some(&v.id),
            Self::Omni(id) => Some(id),
            Self::Suite => None,
        }
    }
    pub fn kind(&self) -> Option<Kind> {
        match self {
            Self::Channel(k, _) => Some(*k),
            _ => None,
        }
    }
    pub fn provider_kind(&self) -> Provider {
        match self {
            Self::Channel(k, _) => provider(*k),
            Self::Omni(_) => Provider::Omni,
            Self::Suite => Provider::Llm,
        }
    }
    pub fn provider_id(&self) -> &str {
        match self {
            Self::Channel(_, v) => &v.provider_type,
            Self::Omni(id) => id,
            Self::Suite => "deepseek",
        }
    }
    pub fn model_key(&self) -> &'static str {
        match self.provider_kind() {
            Provider::Asr => credentials::ASR_MODEL_ACCOUNT,
            Provider::Llm => credentials::LLM_MODEL_ACCOUNT,
            Provider::Omni => credentials::OMNI_MODEL_ACCOUNT,
        }
    }
    pub fn endpoint_key(&self) -> &'static str {
        match self.provider_kind() {
            Provider::Asr => credentials::ASR_ENDPOINT_ACCOUNT,
            Provider::Llm => credentials::LLM_ENDPOINT_ACCOUNT,
            Provider::Omni => credentials::OMNI_ENDPOINT_ACCOUNT,
        }
    }
    pub fn descriptor(&self) -> Option<&'static Descriptor> {
        descriptor(self.provider_kind(), self.provider_id())
    }
    pub fn primary_endpoint(&self, configured: &str) -> bool {
        if matches!(self, ProviderScope::Suite)
            || !self.keys().contains(&self.endpoint_key())
            || matches!(self.provider_id(), "codex_oauth" | crate::siwc::PROVIDER_ID)
        {
            return false;
        }
        if matches!(
            self.provider_id(),
            "custom"
                | "custom_messages"
                | "custom_responses"
                | "openai-compatible"
                | "lmstudio"
                | "ollama"
                | "proxy"
        ) {
            return true;
        }
        let Some(descriptor) = self.descriptor() else {
            return true;
        };
        let Some(default) = &descriptor.default_endpoint else {
            return true;
        };
        !configured.trim().is_empty()
            && !provider_rules::equivalent_endpoint(configured, default)
            && !descriptor
                .endpoint_presets
                .iter()
                .any(|p| provider_rules::matches_endpoint_preset(configured, &p.endpoint))
    }

    fn keys(&self) -> Vec<&'static str> {
        if *self == Self::Suite {
            return vec![deepseek_suite::CONFIG_ACCOUNT];
        }
        let id = self.provider_id();
        let mut keys = match self.provider_kind() {
            Provider::Llm if id == crate::siwc::PROVIDER_ID => {
                vec![
                    credentials::LLM_MODEL_ACCOUNT,
                    llm_protocol::CONTEXT_WINDOW_ACCOUNT,
                ]
            }
            Provider::Llm if id == "codex_oauth" => vec![
                credentials::LLM_MODEL_ACCOUNT,
                credentials::LLM_ENDPOINT_ACCOUNT,
                llm_protocol::CONTEXT_WINDOW_ACCOUNT,
            ],
            Provider::Llm => {
                let mut keys = vec![
                    credentials::LLM_API_KEY_ACCOUNT,
                    credentials::LLM_ENDPOINT_ACCOUNT,
                    credentials::LLM_MODEL_ACCOUNT,
                    credentials::LLM_EXTRA_HEADERS_ACCOUNT,
                    credentials::LLM_TEMPERATURE_ACCOUNT,
                    llm_protocol::CONTEXT_WINDOW_ACCOUNT,
                ];
                if llm_protocol::LlmRequestFormat::selectable(id) {
                    keys.extend(llm_protocol::CONFIG_ACCOUNTS);
                }
                keys
            }
            Provider::Omni => {
                let mut keys = vec![
                    credentials::OMNI_API_KEY_ACCOUNT,
                    credentials::OMNI_ENDPOINT_ACCOUNT,
                    credentials::OMNI_MODEL_ACCOUNT,
                    credentials::OMNI_EXTRA_HEADERS_ACCOUNT,
                ];
                if provider_rules::is_realtime_omni_provider(id) {
                    keys.push(credentials::OMNI_REALTIME_OPTIONS_ACCOUNT)
                } else {
                    keys.push(credentials::OMNI_TEMPERATURE_ACCOUNT)
                }
                keys
            }
            Provider::Asr => match id {
                "volcengine" => vec![
                    credentials::VOLCENGINE_SERVICE_ACCOUNT,
                    credentials::VOLCENGINE_AUTH_MODE_ACCOUNT,
                    credentials::VOLCENGINE_APP_KEY_ACCOUNT,
                    credentials::VOLCENGINE_ACCESS_KEY_ACCOUNT,
                    credentials::VOLCENGINE_API_KEY_ACCOUNT,
                    credentials::VOLCENGINE_RESOURCE_ID_ACCOUNT,
                    credentials::ASR_ADVANCED_CONFIG_ACCOUNT,
                ],
                "iflytek" => vec![
                    credentials::XFYUN_APP_ID_ACCOUNT,
                    credentials::XFYUN_API_KEY_ACCOUNT,
                ],
                "tencent-cloud" => vec![
                    credentials::TENCENT_CLOUD_APP_ID_ACCOUNT,
                    credentials::TENCENT_CLOUD_SECRET_ID_ACCOUNT,
                    credentials::TENCENT_CLOUD_SECRET_KEY_ACCOUNT,
                    credentials::ASR_MODEL_ACCOUNT,
                ],
                _ if self
                    .descriptor()
                    .is_some_and(|d| d.auth_requirement == AuthRequirement::None) =>
                {
                    vec![]
                }
                _ => vec![
                    credentials::ASR_API_KEY_ACCOUNT,
                    credentials::ASR_ENDPOINT_ACCOUNT,
                    credentials::ASR_MODEL_ACCOUNT,
                    credentials::ASR_VOCABULARY_ID_ACCOUNT,
                    credentials::ASR_ADVANCED_CONFIG_ACCOUNT,
                ],
            },
        };
        if self.kind().is_some() {
            keys.insert(0, "name")
        }
        keys
    }

    pub fn request_format(&self, raw: &str) -> llm_protocol::LlmRequestFormat {
        llm_protocol::LlmRequestFormat::parse(raw)
            .unwrap_or_else(|_| llm_protocol::LlmRequestFormat::default_for(self.provider_id()))
    }

    pub fn capabilities(&self) -> Vec<ProviderCapability> {
        self.descriptor()
            .map(provider_capabilities)
            .unwrap_or_default()
    }
    pub fn omni(active: &str) -> Self {
        let id = if descriptor(Provider::Omni, active).is_some() {
            active
        } else {
            "custom"
        };
        Self::Omni(id.into())
    }

    pub fn default_value(&self, key: &str) -> Option<&'static str> {
        if key == credentials::VOLCENGINE_RESOURCE_ID_ACCOUNT {
            Some(crate::asr::VolcengineCredentials::default_resource_id())
        } else if key == self.endpoint_key() {
            self.descriptor()?.default_endpoint.as_deref()
        } else if key == self.model_key() {
            self.descriptor()?.default_model.as_deref()
        } else {
            None
        }
    }

    pub fn restorable_default(&self, key: &str, current: &str) -> Option<&'static str> {
        self.default_value(key)
            .filter(|default| can_restore_default(current, default))
    }

    pub fn allows_model_fetch(&self) -> bool {
        let id = self.provider_id();
        !local(id) && !id.starts_with("experimental-")
    }

    pub fn model_choices(&self, fetched: &[String]) -> Vec<String> {
        let presets = self
            .descriptor()
            .map(|d| d.static_models.as_slice())
            .unwrap_or_default();
        merge_model_choices(fetched, presets)
    }

    pub fn api_key_optional(&self, endpoint: &str, options: &str) -> bool {
        if provider_rules::is_realtime_omni_provider(self.provider_id()) {
            return fields::option_values(options)["authMode"].as_str() == Some("headers");
        }
        !provider_rules::api_key_required(self.provider_kind(), self.provider_id(), Some(endpoint))
    }

    pub fn compatible_docs(
        &self,
        endpoint: &str,
        format: &str,
    ) -> Option<(&'static str, &'static str)> {
        let id = self.provider_id();
        matches!(
            id,
            "custom" | "custom_messages" | "custom_responses" | "openai-compatible"
        )
        .then(|| compatible_docs(id, endpoint, format))
    }
}
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum ProviderCapability {
    Local,
    Realtime,
    MultiProtocol,
    ApiKeyOptional,
    AccountSignIn,
}

fn can_restore_default(current: &str, default: &str) -> bool {
    !default.trim().is_empty() && current.trim() != default.trim()
}

fn provider_capabilities(descriptor: &Descriptor) -> Vec<ProviderCapability> {
    let id = descriptor.provider_type.as_str();
    let mut caps = Vec::new();
    if descriptor.auth_requirement == AuthRequirement::None {
        caps.push(ProviderCapability::Local);
    }
    if matches!(
        descriptor.auth_requirement,
        AuthRequirement::Siwc | AuthRequirement::OAuth
    ) {
        caps.push(ProviderCapability::AccountSignIn);
    }
    if provider_rules::is_realtime_omni_provider(id)
        || id.contains("realtime")
        || id == "volcengine"
    {
        caps.push(ProviderCapability::Realtime);
    }
    if descriptor.supported_request_formats.len() > 1 {
        caps.push(ProviderCapability::MultiProtocol);
    }
    if descriptor.auth_requirement == AuthRequirement::EndpointModelOptionalApiKey {
        caps.push(ProviderCapability::ApiKeyOptional);
    }
    caps
}

/// Only replace an untouched default. Preserve a custom endpoint or model.
fn should_reset_field_on_provider_switch(
    current: &str,
    prev_default: Option<&str>,
    is_endpoint: bool,
) -> bool {
    let trimmed = current.trim();
    if trimmed.is_empty() {
        return true;
    }
    let Some(prev) = prev_default.map(str::trim).filter(|s| !s.is_empty()) else {
        return false;
    };
    if is_endpoint {
        provider_rules::equivalent_endpoint(trimmed, prev)
    } else {
        trimmed.eq_ignore_ascii_case(prev)
    }
}

/// Fetched spellings take precedence over static presets.
fn merge_model_choices(fetched: &[String], static_models: &[String]) -> Vec<String> {
    let mut seen = HashSet::new();
    let mut out = Vec::with_capacity(fetched.len() + static_models.len());
    for model in fetched.iter().chain(static_models.iter()) {
        let trimmed = model.trim();
        if !trimmed.is_empty() && seen.insert(trimmed.to_ascii_lowercase()) {
            out.push(trimmed.to_owned());
        }
    }
    out
}

async fn read(
    core: &OpenLessBackend,
    id: Option<&str>,
    account: &str,
) -> Result<Option<SecretValue>, BackendError> {
    core.read_credential(credential_key(account, id.map(str::to_owned))?)
        .await
}
async fn write(
    core: &OpenLessBackend,
    id: Option<&str>,
    account: &str,
    value: String,
) -> Result<(), BackendError> {
    let key = credential_key(account, id.map(str::to_owned))?;
    if value.trim().is_empty() {
        core.remove_credential(key).await?;
    } else {
        core.set_credential(key, SecretValue::new(value)).await?;
    }
    Ok(())
}
// A compatible server can use another vendor's protocol. Match exact known
// hosts only, and always navigate to a fixed documentation URL from core.
fn compatible_docs(id: &str, endpoint: &str, format: &str) -> (&'static str, &'static str) {
    if let Ok(url) = url::Url::parse(endpoint.trim()) {
        let host = url.host_str().unwrap_or_default();
        match host {
            "localhost" | "127.0.0.1" | "[::1]" if url.port() == Some(11434) => {
                return ("ollama", "Ollama");
            }
            "localhost" | "127.0.0.1" | "[::1]" if url.port() == Some(1234) => {
                return ("lmstudio", "LM Studio");
            }
            "api.anthropic.com" => return ("anthropic", "Anthropic"),
            "api.moonshot.cn" | "api.moonshot.ai" | "api.kimi.com" => return ("moonshot", "Kimi"),
            "api.x.ai" => return ("xai", "xAI"),
            "api.groq.com" => return ("groq", "Groq"),
            "api.deepseek.com" => return ("deepseek", "DeepSeek"),
            "api.siliconflow.cn" | "api.siliconflow.com" => return ("siliconflow", "SiliconFlow"),
            "api.minimaxi.com" | "api.minimax.io" => return ("minimax", "MiniMax"),
            "open.bigmodel.cn" => return ("zhipu", "Zhipu"),
            "openrouter.ai" => return ("openrouter", "OpenRouter"),
            "generativelanguage.googleapis.com" => return ("gemini", "Google Gemini"),
            "dashscope.aliyuncs.com" | "dashscope-intl.aliyuncs.com" => {
                return ("dashscope", "DashScope");
            }
            _ if host.ends_with(".openai.azure.com")
                || host.ends_with(".services.ai.azure.com") =>
            {
                return ("azure", "Azure OpenAI");
            }
            _ => {}
        }
    }
    match (id, format) {
        (_, "messages") | ("custom_messages", "") => ("custom_messages", "Anthropic"),
        (_, "responses") | ("custom_responses", "") => ("custom_responses", "OpenAI"),
        ("openai-compatible", _) => ("openai-compatible", "OpenAI"),
        _ => ("custom", "OpenAI"),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn provider_switch_resets_empty_or_untouched_default_only() {
        assert!(should_reset_field_on_provider_switch(
            "",
            Some("https://api.deepseek.com"),
            true
        ));
        assert!(should_reset_field_on_provider_switch(
            "https://api.deepseek.com/",
            Some("https://api.deepseek.com"),
            true
        ));
        assert!(!should_reset_field_on_provider_switch(
            "https://my-proxy.example.com/v1",
            Some("https://api.deepseek.com"),
            true
        ));
        assert!(should_reset_field_on_provider_switch(
            "deepseek-chat",
            Some("deepseek-chat"),
            false
        ));
        assert!(!should_reset_field_on_provider_switch(
            "my-fine-tuned-model",
            Some("deepseek-chat"),
            false
        ));
    }

    #[test]
    fn merge_model_choices_dedupes_and_prefers_fetched() {
        let fetched = vec!["gpt-4o".into(), "GPT-4o-mini".into()];
        let presets = vec!["gpt-4o-mini".into(), "o3-mini".into(), "".into()];
        assert_eq!(
            merge_model_choices(&fetched, &presets),
            vec!["gpt-4o", "GPT-4o-mini", "o3-mini"]
        );
    }

    #[test]
    fn capabilities_reflect_real_descriptors() {
        let llm = provider_rules::provider_descriptors(crate::ProviderKind::Llm);
        assert!(llm.iter().any(|d| !provider_capabilities(d).is_empty()));
        if let Some(local) = llm
            .iter()
            .find(|d| d.auth_requirement == AuthRequirement::None)
        {
            assert!(provider_capabilities(local).contains(&ProviderCapability::Local));
        }
    }
    #[test]
    fn compatible_links_follow_known_servers_or_selected_protocol_only() {
        for (endpoint, expected) in [
            ("http://127.0.0.1:11434/v1", "ollama"),
            ("https://api.moonshot.cn/v1", "moonshot"),
            ("https://api.x.ai/v1", "xai"),
            ("https://test.openai.azure.com/openai", "azure"),
            ("https://api.groq.com/openai/v1", "groq"),
            ("https://api.x.ai.example.invalid/v1", "custom"),
            ("https://proxy.invalid/?url=api.moonshot.cn", "custom"),
        ] {
            assert_eq!(compatible_docs("custom", endpoint, "").0, expected);
        }
        assert_eq!(
            compatible_docs("custom", "", "messages").0,
            "custom_messages"
        );
        assert_eq!(
            compatible_docs("custom_messages", "", "responses").0,
            "custom_responses"
        );
        assert_eq!(
            compatible_docs("custom_responses", "", "chat_completions").0,
            "custom"
        );
    }

    #[test]
    fn editable_providers_filter_only_unavailable_new_choices() {
        let mac = DesktopPlatform::MacOs;
        assert!(mac.selectable("apple-speech"));
        assert!(!mac.selectable("sherpa-onnx-local"));
        assert!(!mac.verifiable(Kind::Asr, "local-whisper"));
        assert!(DesktopPlatform::Windows.selectable("foundry-local-whisper"));
        assert!(DesktopPlatform::Linux.selectable("sherpa-onnx-local"));
        let current = ProviderScope::Channel(
            Kind::Asr,
            ChannelSummary {
                provider_type: "local-whisper".into(),
                id: "saved".into(),
                name: String::new(),
                order: 0,
                enabled: false,
                last_test: None,
            },
        );
        assert!(mac
            .choices(&current)
            .iter()
            .any(|item| item.provider_type.as_str() == "local-whisper"));
    }
    #[test]
    fn restoring_requires_a_real_different_default() {
        assert!(!can_restore_default("model", "model"));
        assert!(!can_restore_default(" https://host/v1 ", "https://host/v1"));
        assert!(!can_restore_default("custom", " "));
        assert!(can_restore_default("custom", "model"));
        assert!(can_restore_default("", "model"));
    }

    fn llm_scope(provider_type: &str) -> ProviderScope {
        ProviderScope::Channel(
            Kind::Llm,
            ChannelSummary {
                id: "ch-1".into(),
                name: String::new(),
                provider_type: provider_type.into(),
                enabled: false,
                order: 0,
                last_test: None,
            },
        )
    }

    #[test]
    fn primary_form_always_exposes_required_or_overridden_endpoints() {
        for id in [
            "custom",
            "custom_messages",
            "custom_responses",
            "lmstudio",
            "ollama",
            "proxy",
        ] {
            assert!(llm_scope(id).primary_endpoint(""), "{id}");
        }
        let asr = |id: &str| {
            ProviderScope::Channel(
                Kind::Asr,
                ChannelSummary {
                    id: "asr".into(),
                    name: String::new(),
                    provider_type: id.into(),
                    enabled: true,
                    order: 0,
                    last_test: None,
                },
            )
        };
        assert!(asr("openai-compatible").primary_endpoint(""));
        assert!(ProviderScope::Omni("custom".into()).primary_endpoint(""));
        for scope in [
            llm_scope("openai"),
            llm_scope("deepseek"),
            asr("whisper"),
            ProviderScope::Omni("gemini".into()),
        ] {
            let descriptor = scope.descriptor().unwrap();
            assert!(!scope.primary_endpoint(""));
            assert!(!scope.primary_endpoint(descriptor.default_endpoint.as_deref().unwrap()));
            assert!(scope.primary_endpoint("http://localhost:4000/v1"));
        }
        for preset in &llm_scope("ark").descriptor().unwrap().endpoint_presets {
            assert!(!llm_scope("ark").primary_endpoint(&preset.endpoint));
        }
        for scope in [
            ProviderScope::Suite,
            asr("apple-speech"),
            asr("volcengine"),
            asr("iflytek"),
            llm_scope("codex_oauth"),
        ] {
            assert!(!scope.primary_endpoint(""));
        }
    }

    #[test]
    fn context_window_account_is_llm_only() {
        let key = llm_protocol::CONTEXT_WINDOW_ACCOUNT;
        assert!(!llm_protocol::CONFIG_ACCOUNTS.contains(&key));
        for provider_id in [
            "ark",
            "deepseek",
            "openai",
            "gemini",
            "lmstudio",
            "tencentTokenHub",
            "custom",
            "custom_responses",
            "custom_messages",
            "codex_oauth",
            crate::siwc::PROVIDER_ID,
        ] {
            assert!(
                llm_scope(provider_id).keys().contains(&key),
                "missing context window key for LLM provider {provider_id}"
            );
        }
        assert!(!ProviderScope::Omni("custom".into()).keys().contains(&key));
        assert!(!ProviderScope::Suite.keys().contains(&key));
        let asr = ProviderScope::Channel(
            Kind::Asr,
            ChannelSummary {
                id: "asr-1".into(),
                name: String::new(),
                provider_type: "openai-compatible".into(),
                enabled: false,
                order: 0,
                last_test: None,
            },
        );
        assert!(!asr.keys().contains(&key));
    }
}

#[cfg(test)]
mod tests_backend;
