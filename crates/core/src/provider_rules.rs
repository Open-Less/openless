//! Cross-host provider routing and request-shape rules.

mod documentation;
pub use documentation::provider_docs_url;

use std::collections::HashMap;
use std::time::Duration;

use crate::credentials::ProviderType;
use crate::domains::ProviderKind;
use crate::errors::{BackendError, BackendErrorCode};

pub use openless_domain::channel::{
    APPLE_SPEECH_PROVIDER_ID, DASHSCOPE_REALTIME_LEGACY_OMNI_PROVIDER_ID,
    DASHSCOPE_REALTIME_OMNI_PROVIDER_ID, OPENAI_COMPATIBLE_ASR_PROVIDER_ID,
    OPENAI_REALTIME_OMNI_PROVIDER_ID, VOLCENGINE_ASR_PROVIDER_ID, ZENMUX_ASR_PROVIDER_ID,
};
use openless_domain::channel::{
    is_local_asr_runtime_provider, ASR_PROVIDER_TYPES, LLM_PROVIDER_TYPES, OMNI_PROVIDER_TYPES,
};

/// Explicit Realtime transport; the existing `openai` Omni provider keeps Chat Completions.
pub const OPENAI_REALTIME_OMNI_MODELS: &[&str] = &["gpt-realtime-2.1", "gpt-realtime-2.1-mini"];
pub const DASHSCOPE_REALTIME_OMNI_MODELS: &[&str] = &[
    "qwen3.5-omni-flash-realtime",
    "qwen3.5-omni-plus-realtime",
    "qwen3.8-omni-flash-realtime",
];
pub const DASHSCOPE_REALTIME_LEGACY_OMNI_MODELS: &[&str] =
    &["qwen3-omni-flash-realtime-2025-09-15"];

/// Explicit wire protocols, rather than assuming every WebSocket is compatible.
pub fn is_realtime_omni_provider(provider_type: &str) -> bool {
    matches!(
        provider_type.trim(),
        OPENAI_REALTIME_OMNI_PROVIDER_ID
            | DASHSCOPE_REALTIME_OMNI_PROVIDER_ID
            | DASHSCOPE_REALTIME_LEGACY_OMNI_PROVIDER_ID
    )
}

/// The Qwen Realtime text-message contract is not the OpenAI conversation-item
/// contract. Route auxiliary text work through the configured text provider.
pub fn omni_uses_text_provider_for_auxiliary(provider_type: &str) -> bool {
    matches!(
        provider_type.trim(),
        DASHSCOPE_REALTIME_OMNI_PROVIDER_ID | DASHSCOPE_REALTIME_LEGACY_OMNI_PROVIDER_ID
    )
}

const BAILIAN_PROVIDER_ID: &str = "bailian";
const QWEN3_REALTIME_PROVIDER_ID: &str = "bailian-qwen3-realtime";
const STEPFUN_REALTIME_PROVIDER_ID: &str = "stepfun-realtime";
const MIMO_PROVIDER_ID: &str = "xiaomi-mimo-asr";
const DASHSCOPE_MULTIMODAL_PROVIDER_ID: &str = "bailian-fun-asr-flash";
const ELEVENLABS_PROVIDER_ID: &str = "elevenlabs";
const XFYUN_PROVIDER_ID: &str = "iflytek";
const TENCENT_CLOUD_PROVIDER_ID: &str = "tencent-cloud";
const GEMINI_PROVIDER_ID: &str = "gemini";

const BAILIAN_MODELS: &[&str] = &[
    crate::asr::bailian::DEFAULT_MODEL,
    "fun-asr-flash-8k-realtime",
    crate::asr::qwen_realtime::DEFAULT_MODEL,
    "qwen3-asr-flash-realtime-2026-02-10",
    "qwen3-asr-flash-realtime-2025-10-27",
    crate::asr::dashscope_multimodal::QWEN_AUDIO_MODEL,
    crate::asr::dashscope_multimodal::DEFAULT_MODEL,
    "qwen3-asr-flash",
    "fun-asr",
    "fun-asr-2025-11-07",
    "fun-asr-2025-08-25",
    "fun-asr-mtl",
    "fun-asr-mtl-2025-08-25",
    "paraformer-v2",
];
const QWEN_REALTIME_MODELS: &[&str] = &[
    crate::asr::qwen_realtime::DEFAULT_MODEL,
    "qwen3-asr-flash-realtime-2026-02-10",
    "qwen3-asr-flash-realtime-2025-10-27",
];
const DASHSCOPE_MODELS: &[&str] = &[
    crate::asr::dashscope_multimodal::QWEN_AUDIO_MODEL,
    crate::asr::dashscope_multimodal::DEFAULT_MODEL,
];
const GEMINI_MODELS: &[&str] = &[
    crate::asr::gemini::DEFAULT_MODEL,
    crate::asr::gemini_live::MODEL,
    crate::asr::gemini::TRANSCRIBE_1_MODEL,
    crate::asr::gemini_live::TRANSCRIBE_LIVE_1_MODEL,
];

#[derive(Debug, Clone, Copy, PartialEq, Eq, serde::Serialize, serde::Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum AuthRequirement {
    Siwc,
    None,
    ApiKey,
    EndpointModelOptionalApiKey,
    ApiKeyUnlessCustomEndpoint,
    Volcengine,
    Xfyun,
    TencentCloud,
    OAuth,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, serde::Serialize, serde::Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum ValidationProbe {
    Unsupported,
    AsrSilence,
    AsrSilenceAllowsNoFinal,
    AsrNativeSilence,
    AsrNonSilent,
    StepfunNoSpeech,
    LlmText,
    OmniText,
}

pub const OPENLESS_SETUP_GUIDE_URL_ZH: &str = "https://openless.top/zh/docs/setup/";
pub const OPENLESS_SETUP_GUIDE_URL_EN: &str = "https://openless.top/en/docs/setup/";

pub const VOLCENGINE_SPEECH_API_KEYS_URL: &str =
    "https://console.volcengine.com/speech/new/setting/apikeys";
pub const VOLCENGINE_SPEECH_ACTIVATE_URL: &str =
    "https://console.volcengine.com/speech/new/setting/activate";
pub const VOLCENGINE_SPEECH_LEGACY_CONSOLE_URL: &str = "https://console.volcengine.com/speech/app";
pub const VOLCENGINE_SPEECH_DOCS_URL: &str =
    "https://docs.volcengine.com/docs/doubao-voice/console-guidance?lang=zh";

pub const VOLCENGINE_ARK_API_KEYS_URL: &str =
    "https://console.volcengine.com/ark/region:ark+cn-beijing/apiKey";
pub const VOLCENGINE_ARK_AGENT_PLAN_URL: &str =
    "https://console.volcengine.com/ark/subscription/agent-plan";
pub const VOLCENGINE_ARK_CODING_PLAN_URL: &str =
    "https://console.volcengine.com/ark/subscription/coding-plan";
pub const VOLCENGINE_ARK_DOCS_URL: &str = "https://docs.volcengine.com/docs/ark?lang=zh";

pub const DEEPSEEK_API_KEYS_URL: &str = "https://platform.deepseek.com/api_keys";
pub const DEEPSEEK_DOCS_URL_ZH: &str = "https://api-docs.deepseek.com/zh-cn/";
pub const DEEPSEEK_DOCS_URL_EN: &str = "https://api-docs.deepseek.com/";
pub const DEEPSEEK_ASR_DOCS_URL_ZH: &str = "https://api-docs.deepseek.com/zh-cn/guides/asr/";
pub const DEEPSEEK_ASR_DOCS_URL_EN: &str = "https://api-docs.deepseek.com/guides/asr/";

/// Official console and documentation links for a provider.
#[derive(Debug, Clone, PartialEq, Eq, serde::Serialize, serde::Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct ProviderConsoleLinks {
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub api_key_url: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub legacy_console_url: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub activation_url: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub docs_url: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub docs_url_en: Option<String>,
}

fn console_links_for(kind: ProviderKind, provider_type: &str) -> Option<ProviderConsoleLinks> {
    match (kind, provider_type) {
        (ProviderKind::Asr, "volcengine") => Some(ProviderConsoleLinks {
            api_key_url: Some(VOLCENGINE_SPEECH_API_KEYS_URL.to_string()),
            legacy_console_url: Some(VOLCENGINE_SPEECH_LEGACY_CONSOLE_URL.to_string()),
            activation_url: Some(VOLCENGINE_SPEECH_ACTIVATE_URL.to_string()),
            docs_url: Some(VOLCENGINE_SPEECH_DOCS_URL.to_string()),
            docs_url_en: None,
        }),
        (ProviderKind::Llm, "ark") => Some(ProviderConsoleLinks {
            api_key_url: Some(VOLCENGINE_ARK_API_KEYS_URL.to_string()),
            legacy_console_url: None,
            activation_url: None,
            docs_url: Some(VOLCENGINE_ARK_DOCS_URL.to_string()),
            docs_url_en: None,
        }),
        (ProviderKind::Llm, "deepseek") => Some(ProviderConsoleLinks {
            api_key_url: Some(DEEPSEEK_API_KEYS_URL.to_string()),
            legacy_console_url: None,
            activation_url: None,
            docs_url: Some(DEEPSEEK_DOCS_URL_ZH.to_string()),
            docs_url_en: Some(DEEPSEEK_DOCS_URL_EN.to_string()),
        }),
        (ProviderKind::Asr, "deepseek") => Some(ProviderConsoleLinks {
            api_key_url: Some(DEEPSEEK_API_KEYS_URL.to_string()),
            legacy_console_url: None,
            activation_url: None,
            docs_url: Some(DEEPSEEK_ASR_DOCS_URL_ZH.to_string()),
            docs_url_en: Some(DEEPSEEK_ASR_DOCS_URL_EN.to_string()),
        }),
        _ => None,
    }
}

#[derive(Debug, Clone, PartialEq, Eq, serde::Serialize, serde::Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct ProviderEndpointPreset {
    pub name: String,
    pub endpoint: String,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub models_url: Option<String>,
}

#[derive(Debug, Clone, PartialEq, Eq, serde::Serialize, serde::Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct ProviderDescriptor {
    pub kind: ProviderKind,
    pub provider_type: ProviderType,
    pub label_key: String,
    pub default_endpoint: Option<String>,
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub endpoint_presets: Vec<ProviderEndpointPreset>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub console_links: Option<ProviderConsoleLinks>,
    pub default_model: Option<String>,
    pub auth_requirement: AuthRequirement,
    pub validation_probe: ValidationProbe,
    pub static_models: Vec<String>,
    pub default_request_format: Option<crate::llm_protocol::LlmRequestFormat>,
    pub supported_request_formats: Vec<crate::llm_protocol::LlmRequestFormat>,
}

/// Match a service preset without treating custom URL credentials or parameters as presets.
pub fn matches_endpoint_preset(endpoint: &str, preset: &str) -> bool {
    let (Ok(current), Ok(preset)) = (url::Url::parse(endpoint.trim()), url::Url::parse(preset))
    else {
        return false;
    };
    let base_path = |path: &str| {
        let path = path.trim_end_matches('/');
        let path = ["/chat/completions", "/responses", "/messages", "/models"]
            .iter()
            .find_map(|suffix| path.strip_suffix(suffix))
            .unwrap_or(path);
        path.strip_suffix("/v3").unwrap_or(path).to_string()
    };
    current.origin() == preset.origin()
        && current.query().is_none()
        && current.fragment().is_none()
        && current.username().is_empty()
        && current.password().is_none()
        && base_path(current.path()) == base_path(preset.path())
}

pub fn provider_descriptors(kind: ProviderKind) -> Vec<ProviderDescriptor> {
    let providers = match kind {
        ProviderKind::Asr => ASR_PROVIDER_TYPES,
        ProviderKind::Llm => LLM_PROVIDER_TYPES,
        ProviderKind::Omni => OMNI_PROVIDER_TYPES,
    };
    providers
        .iter()
        .filter_map(|(provider_type, label_key)| {
            provider_descriptor_with_label(kind, provider_type, label_key)
        })
        .collect()
}

pub fn provider_descriptor(kind: ProviderKind, provider_type: &str) -> Option<ProviderDescriptor> {
    let label_key = match kind {
        ProviderKind::Asr => ASR_PROVIDER_TYPES,
        ProviderKind::Llm => LLM_PROVIDER_TYPES,
        ProviderKind::Omni => OMNI_PROVIDER_TYPES,
    }
    .iter()
    .find(|(candidate, _)| *candidate == provider_type)
    .map(|(_, label)| *label)
    .or((kind == ProviderKind::Llm).then_some("custom"))?;
    provider_descriptor_with_label(kind, provider_type, label_key)
}

fn provider_descriptor_with_label(
    kind: ProviderKind,
    provider_type: &str,
    label_key: &str,
) -> Option<ProviderDescriptor> {
    let provider_type = ProviderType::new(provider_type).ok()?;
    let id = provider_type.as_str().to_string();
    let (default_endpoint, default_model, auth_requirement, validation_probe) = match kind {
        ProviderKind::Asr if id == APPLE_SPEECH_PROVIDER_ID => (
            None,
            None,
            AuthRequirement::None,
            ValidationProbe::AsrNativeSilence,
        ),
        ProviderKind::Asr if is_local_asr_runtime_provider(&id) => (
            None,
            crate::experimental_asr::ExperimentalAsrModel::from_provider(&id).map(|m| m.model_id()),
            AuthRequirement::None,
            ValidationProbe::Unsupported,
        ),
        ProviderKind::Asr => (
            default_asr_endpoint(&id),
            default_asr_model(&id),
            match id.as_str() {
                "volcengine" => AuthRequirement::Volcengine,
                XFYUN_PROVIDER_ID => AuthRequirement::Xfyun,
                TENCENT_CLOUD_PROVIDER_ID => AuthRequirement::TencentCloud,
                OPENAI_COMPATIBLE_ASR_PROVIDER_ID => AuthRequirement::EndpointModelOptionalApiKey,
                _ => AuthRequirement::ApiKey,
            },
            match id.as_str() {
                "volcengine" | XFYUN_PROVIDER_ID | TENCENT_CLOUD_PROVIDER_ID => {
                    ValidationProbe::AsrSilenceAllowsNoFinal
                }
                "stepfun" => ValidationProbe::StepfunNoSpeech,
                DASHSCOPE_MULTIMODAL_PROVIDER_ID => ValidationProbe::AsrNonSilent,
                _ => ValidationProbe::AsrSilence,
            },
        ),
        ProviderKind::Llm => (
            default_llm_endpoint(&id),
            default_llm_model(&id),
            match id.as_str() {
                crate::polish::CODEX_OAUTH_PROVIDER_ID => AuthRequirement::OAuth,
                crate::siwc::PROVIDER_ID => AuthRequirement::Siwc,
                "gemini" => AuthRequirement::ApiKey,
                "lmstudio" => AuthRequirement::EndpointModelOptionalApiKey,
                _ => AuthRequirement::ApiKeyUnlessCustomEndpoint,
            },
            ValidationProbe::LlmText,
        ),
        ProviderKind::Omni => (
            default_omni_endpoint(&id),
            default_omni_model(&id),
            if is_realtime_omni_provider(&id) {
                AuthRequirement::EndpointModelOptionalApiKey
            } else {
                AuthRequirement::ApiKey
            },
            ValidationProbe::OmniText,
        ),
    };
    Some(ProviderDescriptor {
        default_request_format: (kind == ProviderKind::Llm
            && crate::llm_protocol::LlmRequestFormat::selectable(&id))
        .then(|| crate::llm_protocol::LlmRequestFormat::default_for(&id)),
        supported_request_formats: if kind == ProviderKind::Llm
            && crate::llm_protocol::LlmRequestFormat::selectable(&id)
        {
            crate::llm_protocol::LlmRequestFormat::ALL.to_vec()
        } else {
            Vec::new()
        },
        kind,
        provider_type,
        label_key: label_key.to_string(),
        default_endpoint: default_endpoint.map(str::to_string),
        endpoint_presets: if kind == ProviderKind::Llm && id == "ark" {
            [
                (
                    "Agent Plan",
                    "https://ark.cn-beijing.volces.com/api/plan/v3",
                    VOLCENGINE_ARK_AGENT_PLAN_URL,
                ),
                (
                    "Coding Plan",
                    "https://ark.cn-beijing.volces.com/api/coding/v3",
                    VOLCENGINE_ARK_CODING_PLAN_URL,
                ),
            ]
            .into_iter()
            .map(|(name, endpoint, models_url)| ProviderEndpointPreset {
                name: name.to_string(),
                endpoint: endpoint.to_string(),
                models_url: Some(models_url.to_string()),
            })
            .collect()
        } else {
            Vec::new()
        },
        console_links: console_links_for(kind, &id),
        default_model: default_model.map(str::to_string),
        auth_requirement,
        validation_probe,
        static_models: static_models(kind, &id)
            .iter()
            .map(|model| (*model).to_string())
            .collect(),
    })
}

pub fn validation_probe_for(
    kind: ProviderKind,
    provider_type: &str,
    model: Option<&str>,
) -> ValidationProbe {
    if kind == ProviderKind::Asr
        && provider_type == BAILIAN_PROVIDER_ID
        && model.and_then(dashscope_batch_protocol_for_model).is_some()
    {
        return ValidationProbe::AsrNonSilent;
    }
    provider_descriptor(kind, provider_type)
        .map(|descriptor| descriptor.validation_probe)
        .unwrap_or(ValidationProbe::Unsupported)
}

fn static_models(kind: ProviderKind, provider_type: &str) -> &'static [&'static str] {
    match (kind, provider_type) {
        (ProviderKind::Asr, "bailian") => BAILIAN_MODELS,
        (ProviderKind::Asr, "bailian-qwen3-realtime") => QWEN_REALTIME_MODELS,
        (ProviderKind::Asr, "xiaomi-mimo-asr") => &[crate::asr::mimo::DEFAULT_MODEL],
        (ProviderKind::Asr, "bailian-fun-asr-flash") => DASHSCOPE_MODELS,
        (ProviderKind::Asr, "gemini") => GEMINI_MODELS,
        (ProviderKind::Asr, "elevenlabs") => &[crate::asr::elevenlabs::DEFAULT_MODEL],
        (ProviderKind::Asr, "minimax") => &["asr-1.0"],
        (ProviderKind::Omni, OPENAI_REALTIME_OMNI_PROVIDER_ID) => OPENAI_REALTIME_OMNI_MODELS,
        (ProviderKind::Omni, DASHSCOPE_REALTIME_OMNI_PROVIDER_ID) => DASHSCOPE_REALTIME_OMNI_MODELS,
        (ProviderKind::Omni, DASHSCOPE_REALTIME_LEGACY_OMNI_PROVIDER_ID) => {
            DASHSCOPE_REALTIME_LEGACY_OMNI_MODELS
        }
        (ProviderKind::Asr, "deepseek") => &["deepseek-asr"],
        (ProviderKind::Llm, crate::polish::CODEX_OAUTH_PROVIDER_ID) => &[
            crate::polish::CODEX_DEFAULT_MODEL,
            "gpt-5.3-codex",
            "gpt-5.4",
            "gpt-5.5",
        ],
        _ => &[],
    }
}

const BAILIAN_DEFAULT_ENDPOINT: &str = "wss://dashscope.aliyuncs.com/api-ws/v1/inference/";
const QWEN3_REALTIME_DEFAULT_ENDPOINT: &str = "wss://dashscope.aliyuncs.com/api-ws/v1/realtime";
const DASHSCOPE_MULTIMODAL_DEFAULT_ENDPOINT: &str =
    "https://dashscope.aliyuncs.com/api/v1/services/aigc/multimodal-generation/generation";
const DASHSCOPE_ASYNC_DEFAULT_ENDPOINT: &str =
    "https://dashscope.aliyuncs.com/api/v1/services/audio/asr/transcription";

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum ActiveAsrProviderKind {
    Bailian,
    Qwen3Realtime,
    StepfunRealtime,
    Mimo,
    DashScopeMultimodal,
    ElevenLabs,
    WhisperCompatible,
    Volcengine,
    Xfyun,
    TencentCloud,
    Gemini,
}

#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct CredentialConfiguration {
    pub asr_api_key: bool,
    pub asr_endpoint: bool,
    pub asr_model: bool,
    pub volcengine_service: Option<String>,
    pub volcengine_auth_mode: Option<String>,
    pub volcengine_app_key: bool,
    pub volcengine_access_key: bool,
    pub volcengine_api_key: bool,
    pub volcengine_resource_id: bool,
    pub xfyun_app_id: bool,
    pub xfyun_api_key: bool,
    pub tencent_cloud_app_id: bool,
    pub tencent_cloud_secret_id: bool,
    pub tencent_cloud_secret_key: bool,
    pub llm_api_key: bool,
    pub llm_endpoint: bool,
    pub llm_api_key_required: bool,
    pub llm_model: bool,
    pub codex_oauth: bool,
    pub omni_api_key: bool,
    pub omni_realtime_auth_mode: openless_domain::channel::StoredRealtimeAuthMode,
    pub omni_endpoint: bool,
    pub omni_model: bool,
}

/// Host adapters provide facts for the selected scope, never a secret or a channel ID.
/// The same protocol and pipeline rules feed settings, onboarding and runtime readiness.
pub fn credentials_status(
    pipeline_mode: crate::shared_types::PipelineMode,
    asr: (&str, &CredentialConfiguration),
    llm: (&str, &CredentialConfiguration),
    omni: (&str, &CredentialConfiguration),
    local_asr_ready: Option<bool>,
) -> crate::CredentialsStatus {
    let (asr_type, asr_credentials) = asr;
    let (llm_type, llm_credentials) = llm;
    let (omni_type, omni_credentials) = omni;
    let llm_ready = !llm_type.is_empty() && llm_configured(llm_type, llm_credentials);
    crate::CredentialsStatus {
        active_asr_provider: asr_type.into(),
        active_llm_provider: llm_type.into(),
        pipeline_mode,
        asr_configured: !asr_type.is_empty()
            && asr_configured(asr_type, asr_credentials, local_asr_ready),
        llm_configured: llm_ready,
        omni_configured: pipeline_mode == crate::shared_types::PipelineMode::Multimodal
            && !omni_type.is_empty()
            && omni_configured(omni_type, omni_credentials),
        volcengine_configured: asr_type == "volcengine" && volcengine_configured(asr_credentials),
        ark_configured: llm_ready,
    }
}

pub fn volcengine_configured(configuration: &CredentialConfiguration) -> bool {
    use openless_domain::channel::{VolcengineAuthMode, VolcengineService};

    let Ok(service) = VolcengineService::parse(
        configuration
            .volcengine_service
            .as_deref()
            .unwrap_or_default(),
    ) else {
        return false;
    };
    match service.auth_mode(
        configuration
            .volcengine_auth_mode
            .as_deref()
            .map(VolcengineAuthMode::parse)
            .unwrap_or(VolcengineAuthMode::AppIdToken),
    ) {
        VolcengineAuthMode::AppIdToken => {
            configuration.volcengine_app_key && configuration.volcengine_access_key
        }
        VolcengineAuthMode::ApiKey => configuration.volcengine_api_key,
    }
}

pub fn asr_configured(
    provider_id: &str,
    configuration: &CredentialConfiguration,
    local_runtime_configured: Option<bool>,
) -> bool {
    if let Some(ready) =
        local_runtime_configured.filter(|_| openless_domain::channel::is_on_device_asr(provider_id))
    {
        return ready;
    }
    provider_descriptor(ProviderKind::Asr, provider_id)
        .is_some_and(|descriptor| auth_requirement_satisfied(&descriptor, configuration))
}

pub fn llm_configured(provider_id: &str, configuration: &CredentialConfiguration) -> bool {
    provider_descriptor(ProviderKind::Llm, provider_id)
        .is_some_and(|descriptor| auth_requirement_satisfied(&descriptor, configuration))
}

pub fn omni_configured(provider_id: &str, configuration: &CredentialConfiguration) -> bool {
    provider_descriptor(ProviderKind::Omni, provider_id)
        .is_some_and(|descriptor| auth_requirement_satisfied(&descriptor, configuration))
}

pub fn auth_requirement_satisfied(
    descriptor: &ProviderDescriptor,
    configuration: &CredentialConfiguration,
) -> bool {
    if descriptor.kind == ProviderKind::Omni
        && is_realtime_omni_provider(descriptor.provider_type.as_str())
        && !configuration
            .omni_realtime_auth_mode
            .is_ready(configuration.omni_api_key)
    {
        return false;
    }
    let (api_key, endpoint, model) = match descriptor.kind {
        ProviderKind::Asr => (
            configuration.asr_api_key,
            configuration.asr_endpoint || descriptor.default_endpoint.is_some(),
            configuration.asr_model || descriptor.default_model.is_some(),
        ),
        ProviderKind::Llm => (
            configuration.llm_api_key,
            configuration.llm_endpoint || descriptor.default_endpoint.is_some(),
            configuration.llm_model || descriptor.default_model.is_some(),
        ),
        ProviderKind::Omni => (
            configuration.omni_api_key,
            configuration.omni_endpoint || descriptor.default_endpoint.is_some(),
            configuration.omni_model || descriptor.default_model.is_some(),
        ),
    };
    match descriptor.auth_requirement {
        AuthRequirement::None => true,
        AuthRequirement::ApiKey => api_key && endpoint && model,
        AuthRequirement::EndpointModelOptionalApiKey => endpoint && model,
        AuthRequirement::ApiKeyUnlessCustomEndpoint => {
            endpoint
                && model
                && (api_key || (configuration.llm_endpoint && !configuration.llm_api_key_required))
        }
        AuthRequirement::Volcengine => volcengine_configured(configuration),
        AuthRequirement::Xfyun => configuration.xfyun_app_id && configuration.xfyun_api_key,
        AuthRequirement::TencentCloud => {
            configuration.tencent_cloud_app_id
                && configuration.tencent_cloud_secret_id
                && configuration.tencent_cloud_secret_key
        }
        AuthRequirement::OAuth => configuration.codex_oauth && model,
        AuthRequirement::Siwc => false,
    }
}

pub fn api_key_required(
    kind: ProviderKind,
    provider_type: &str,
    configured_endpoint: Option<&str>,
) -> bool {
    let Some(descriptor) = provider_descriptor(kind, provider_type) else {
        return true;
    };
    match descriptor.auth_requirement {
        AuthRequirement::None
        | AuthRequirement::EndpointModelOptionalApiKey
        | AuthRequirement::OAuth
        | AuthRequirement::Siwc
        | AuthRequirement::Volcengine
        | AuthRequirement::Xfyun
        | AuthRequirement::TencentCloud => false,
        AuthRequirement::ApiKeyUnlessCustomEndpoint => {
            let Some(endpoint) = configured_endpoint.filter(|value| !value.trim().is_empty())
            else {
                return true;
            };
            descriptor
                .default_endpoint
                .as_deref()
                .is_some_and(|default| equivalent_endpoint(endpoint, default))
                || descriptor
                    .endpoint_presets
                    .iter()
                    .any(|preset| matches_endpoint_preset(endpoint, &preset.endpoint))
        }
        _ => true,
    }
}

pub fn equivalent_endpoint(left: &str, right: &str) -> bool {
    fn normalize(value: &str) -> &str {
        value
            .trim()
            .trim_end_matches('/')
            .trim_end_matches("/chat/completions")
            .trim_end_matches("/responses")
            .trim_end_matches("/messages")
            .trim_end_matches('/')
    }
    normalize(left).eq_ignore_ascii_case(normalize(right))
}

pub fn default_asr_endpoint(provider_type: &str) -> Option<&'static str> {
    match provider_type {
        "elevenlabs" => Some("https://api.elevenlabs.io/v1"),
        "bailian" => Some(BAILIAN_DEFAULT_ENDPOINT),
        "bailian-qwen3-realtime" => Some(QWEN3_REALTIME_DEFAULT_ENDPOINT),
        "bailian-fun-asr-flash" => Some(DASHSCOPE_MULTIMODAL_DEFAULT_ENDPOINT),
        "siliconflow" => Some("https://api.siliconflow.cn/v1"),
        "stepfun" => Some("https://api.stepfun.com/v1"),
        "zhipu" => Some("https://open.bigmodel.cn/api/paas/v4"),
        "minimax" => Some("https://api.minimaxi.com/v1"),
        "groq" => Some("https://api.groq.com/openai/v1"),
        "whisper" => Some("https://api.openai.com/v1"),
        "deepseek" => Some("https://api.deepseek.com/v1"),
        "openrouter" => Some("https://openrouter.ai/api/v1"),
        "orcarouter" => Some(crate::asr::mimo::ORCAROUTER_DEFAULT_ENDPOINT),
        "zenmux" => Some("https://zenmux.ai/api/v1"),
        "xiaomi-mimo-asr" => Some("https://api.xiaomimimo.com/v1"),
        GEMINI_PROVIDER_ID => Some(crate::asr::gemini::DEFAULT_ENDPOINT),
        _ => None,
    }
}

pub fn default_asr_model(provider_type: &str) -> Option<&'static str> {
    if let Some(model) = crate::experimental_asr::ExperimentalAsrModel::from_provider(provider_type)
    {
        return Some(model.model_id());
    }
    match provider_type {
        "elevenlabs" => Some(crate::asr::elevenlabs::DEFAULT_MODEL),
        "bailian" => Some(crate::asr::bailian::DEFAULT_MODEL),
        "bailian-qwen3-realtime" => Some(crate::asr::qwen_realtime::DEFAULT_MODEL),
        "bailian-fun-asr-flash" => Some(crate::asr::dashscope_multimodal::DEFAULT_MODEL),
        "siliconflow" => Some("FunAudioLLM/SenseVoiceSmall"),
        "stepfun" => Some("stepaudio-2.5-asr"),
        "zhipu" => Some("glm-asr-2512"),
        "minimax" => Some("asr-1.0"),
        "groq" => Some("whisper-large-v3-turbo"),
        "whisper" => Some("whisper-1"),
        "deepseek" => Some("deepseek-asr"),
        "openrouter" => Some("openai/whisper-large-v3-turbo"),
        "orcarouter" => Some(crate::asr::mimo::ORCAROUTER_DEFAULT_MODEL),
        "zenmux" => Some(crate::asr::whisper::ZENMUX_DEFAULT_MODEL),
        "xiaomi-mimo-asr" => Some(crate::asr::mimo::DEFAULT_MODEL),
        GEMINI_PROVIDER_ID => Some(crate::asr::gemini::DEFAULT_MODEL),
        TENCENT_CLOUD_PROVIDER_ID => Some(crate::asr::tencent_cloud::DEFAULT_MODEL),
        _ => None,
    }
}

pub fn default_llm_endpoint(provider_type: &str) -> Option<&'static str> {
    match provider_type {
        crate::siwc::PROVIDER_ID => Some(crate::siwc::API_BASE),
        "opencode" => Some("https://opencode.ai/zen/v1"),
        "ark" => Some("https://ark.cn-beijing.volces.com/api/v3"),
        "deepseek" => Some("https://api.deepseek.com/v1"),
        "siliconflow" => Some("https://api.siliconflow.cn/v1"),
        "atlascloud" => Some("https://api.atlascloud.ai/v1"),
        "openai" => Some("https://api.openai.com/v1"),
        "gemini" => Some("https://generativelanguage.googleapis.com/v1beta"),
        "mimo" => Some("https://api.xiaomimimo.com/v1"),
        "cometapi" => Some("https://api.cometapi.com/v1"),
        "openrouterFree" => Some("https://openrouter.ai/api/v1"),
        "requesty" => Some("https://router.requesty.ai/v1"),
        "api-route" => Some("https://global.api-route.com/v1"),
        "orcarouter" => Some(crate::asr::mimo::ORCAROUTER_DEFAULT_ENDPOINT),
        "alibabaCoding" => Some("https://coding-intl.dashscope.aliyuncs.com/v1"),
        "codingPlanX" => Some("https://api.codingplanx.ai/v1"),
        "minimax" => Some("https://api.minimaxi.com/v1"),
        "stepfun" => Some("https://api.stepfun.com/v1"),
        "tencentTokenHub" => Some("https://tokenhub.tencentmaas.com/v1"),
        "lmstudio" => Some("http://localhost:1234/v1"),
        _ => None,
    }
}

pub fn default_llm_model(provider_type: &str) -> Option<&'static str> {
    match provider_type {
        "ark" => Some("deepseek-v3-2"),
        "deepseek" => Some("deepseek-flash"),
        "opencode" => Some("deepseek-v4-flash"),
        "siliconflow" => Some("Qwen/Qwen2.5-7B-Instruct"),
        "atlascloud" => Some("qwen/qwen3.5-flash"),
        "openai" | "cometapi" => Some("gpt-4o"),
        "gemini" => Some("gemini-3.5-flash-lite"),
        crate::polish::CODEX_OAUTH_PROVIDER_ID => Some(crate::polish::CODEX_DEFAULT_MODEL),
        "mimo" => Some("xiaomi/mimo-v2-flash"),
        "openrouterFree" => Some("qwen/qwen3-coder:free"),
        "requesty" => Some("openai/gpt-4o-mini"),
        "api-route" => Some("deepseek-v4-flash"),
        "orcarouter" => Some("orcarouter/fusion-flash"),
        "alibabaCoding" => Some("qwen3-coder-plus"),
        "codingPlanX" => Some("gpt-5-mini"),
        "minimax" => Some("MiniMax-M3"),
        "stepfun" => Some("step-1o-turbo-vision"),
        "tencentTokenHub" => Some("hy3"),
        _ => None,
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) enum TokenHubChatModelPolicy {
    Hy3,
    ToggleThinking,
    QwenThinking,
    AdaptiveThinking,
    AlwaysThinking,
    KimiK3,
    Plain,
}

pub(crate) fn tokenhub_chat_model_policy(model: &str) -> Option<TokenHubChatModelPolicy> {
    use TokenHubChatModelPolicy::*;

    let model = model.trim().to_ascii_lowercase();
    let policy = if matches!(model.as_str(), "hy3" | "hy3-preview") {
        Hy3
    } else if model.starts_with("qwen3.5-") {
        QwenThinking
    } else if model == "minimax-m3" {
        AdaptiveThinking
    } else if model == "kimi-k3" {
        KimiK3
    } else if matches!(
        model.as_str(),
        "glm-5.3" | "glm-5.3-flash" | "minimax-m2.7" | "minimax-m2.5"
    ) || model.starts_with("kimi-k2.7-code")
    {
        AlwaysThinking
    } else if model.starts_with("hy4-")
        || model.starts_with("deepseek-")
        || model.starts_with("deepseek/")
        || matches!(
            model.as_str(),
            "glm-5.2"
                | "glm-5.1"
                | "glm-5"
                | "glm-5-turbo"
                | "glm-5v-turbo"
                | "kimi-k2.6"
                | "kimi-k2.5"
        )
    {
        ToggleThinking
    } else {
        let minimax_language = model
            .strip_prefix("minimax-m")
            .and_then(|suffix| suffix.chars().next())
            .is_some_and(|character| character.is_ascii_digit());
        if model.starts_with("hy-mt2-")
            || model.starts_with("hy-role")
            || model.starts_with("hunyuan-role")
            || model.starts_with("glm-")
            || model.starts_with("kimi-")
            || minimax_language
            || model.starts_with("mimo-v")
        {
            Plain
        } else {
            return None;
        }
    };
    Some(policy)
}

pub fn default_omni_endpoint(provider_type: &str) -> Option<&'static str> {
    match provider_type {
        "openai" => Some("https://api.openai.com/v1"),
        OPENAI_REALTIME_OMNI_PROVIDER_ID => Some("https://api.openai.com/v1"),
        DASHSCOPE_REALTIME_OMNI_PROVIDER_ID | DASHSCOPE_REALTIME_LEGACY_OMNI_PROVIDER_ID => {
            Some("wss://dashscope.aliyuncs.com/api-ws/v1/realtime")
        }
        "gemini" => Some("https://generativelanguage.googleapis.com/v1beta"),
        "dashscope-omni" => Some("https://dashscope.aliyuncs.com/compatible-mode/v1"),
        _ => None,
    }
}

pub fn default_omni_model(provider_type: &str) -> Option<&'static str> {
    match provider_type {
        "openai" => Some("gpt-4o-audio-preview"),
        OPENAI_REALTIME_OMNI_PROVIDER_ID => Some(OPENAI_REALTIME_OMNI_MODELS[0]),
        DASHSCOPE_REALTIME_OMNI_PROVIDER_ID => Some(DASHSCOPE_REALTIME_OMNI_MODELS[0]),
        DASHSCOPE_REALTIME_LEGACY_OMNI_PROVIDER_ID => {
            Some(DASHSCOPE_REALTIME_LEGACY_OMNI_MODELS[0])
        }
        "gemini" => Some("gemini-3.5-flash-lite"),
        "dashscope-omni" => Some("qwen3-omni-flash"),
        _ => None,
    }
}

pub fn parse_extra_headers(value: &str) -> Result<HashMap<String, String>, BackendError> {
    if value.trim().is_empty() {
        return Ok(HashMap::new());
    }
    let headers: HashMap<String, String> = serde_json::from_str(value).map_err(|_| {
        BackendError::new(
            BackendErrorCode::InvalidArgument,
            "provider extra headers must be a JSON object with string values",
        )
    })?;
    for name in headers.keys() {
        if matches!(
            name.to_ascii_lowercase().as_str(),
            "authorization" | "content-type" | "accept" | "host" | "content-length"
        ) {
            return Err(BackendError::new(
                BackendErrorCode::InvalidArgument,
                "provider extra headers contain a reserved header name",
            ));
        }
    }
    Ok(headers)
}

pub fn active_asr_provider_kind(id: &str) -> ActiveAsrProviderKind {
    match id {
        BAILIAN_PROVIDER_ID => ActiveAsrProviderKind::Bailian,
        QWEN3_REALTIME_PROVIDER_ID => ActiveAsrProviderKind::Qwen3Realtime,
        STEPFUN_REALTIME_PROVIDER_ID => ActiveAsrProviderKind::StepfunRealtime,
        MIMO_PROVIDER_ID | crate::asr::mimo::ORCAROUTER_PROVIDER_ID => ActiveAsrProviderKind::Mimo,
        DASHSCOPE_MULTIMODAL_PROVIDER_ID => ActiveAsrProviderKind::DashScopeMultimodal,
        ELEVENLABS_PROVIDER_ID => ActiveAsrProviderKind::ElevenLabs,
        XFYUN_PROVIDER_ID => ActiveAsrProviderKind::Xfyun,
        TENCENT_CLOUD_PROVIDER_ID => ActiveAsrProviderKind::TencentCloud,
        GEMINI_PROVIDER_ID => ActiveAsrProviderKind::Gemini,
        value if is_whisper_compatible_provider(value) => ActiveAsrProviderKind::WhisperCompatible,
        _ => ActiveAsrProviderKind::Volcengine,
    }
}

/// Dedicated Gemini transcription models (batch and Live), as opposed to general Gemini LLMs.
pub fn is_gemini_transcribe_model(model: &str) -> bool {
    GEMINI_MODELS.contains(&model.trim())
}

pub fn validate_gemini_asr_model(model: &str) -> Result<(), String> {
    if model.trim().is_empty() || GEMINI_MODELS.contains(&model.trim()) {
        Ok(())
    } else {
        Err(format!(
            "不支持的 Gemini ASR 模型：{}。当前仅支持 {}",
            model.trim(),
            GEMINI_MODELS.join("、")
        ))
    }
}

pub fn is_bailian_provider(id: &str) -> bool {
    id == BAILIAN_PROVIDER_ID
}

pub fn is_qwen3_realtime_provider(id: &str) -> bool {
    id == QWEN3_REALTIME_PROVIDER_ID
}

pub fn is_stepfun_realtime_provider(id: &str) -> bool {
    id == STEPFUN_REALTIME_PROVIDER_ID
}

pub fn is_mimo_provider(id: &str) -> bool {
    matches!(
        id,
        MIMO_PROVIDER_ID | crate::asr::mimo::ORCAROUTER_PROVIDER_ID
    )
}

pub fn is_dashscope_multimodal_provider(id: &str) -> bool {
    id == DASHSCOPE_MULTIMODAL_PROVIDER_ID
}

pub fn is_elevenlabs_provider(id: &str) -> bool {
    id == ELEVENLABS_PROVIDER_ID
}

pub fn is_xfyun_provider(id: &str) -> bool {
    id == XFYUN_PROVIDER_ID
}

pub fn is_tencent_cloud_provider(id: &str) -> bool {
    id == TENCENT_CLOUD_PROVIDER_ID
}

pub fn is_whisper_compatible_provider(id: &str) -> bool {
    matches!(
        id,
        "deepseek"
            | "whisper"
            | "siliconflow"
            | "zhipu"
            | "groq"
            | "openrouter"
            | "stepfun"
            | "zenmux"
            | "minimax"
    ) || id == OPENAI_COMPATIBLE_ASR_PROVIDER_ID
}

#[derive(Debug, Default, Clone, Copy, PartialEq, Eq, serde::Deserialize)]
#[serde(rename_all = "kebab-case")]
pub enum BailianProtocol {
    #[default]
    Auto,
    DashscopeRealtime,
    QwenRealtime,
    Multimodal,
    QwenMultimodal,
    AsyncTranscription,
}

impl BailianProtocol {
    pub fn from_config(provider: &str, raw: Option<&str>) -> Result<Self, String> {
        if !is_bailian_provider(provider) {
            return Ok(Self::Auto);
        }
        let Some(raw) = raw.filter(|s| !s.trim().is_empty()) else {
            return Ok(Self::Auto);
        };
        let value: serde_json::Value =
            serde_json::from_str(raw).map_err(|_| "百炼接口配置不是有效 JSON".to_string())?;
        match value.get("bailianProtocol") {
            None => Ok(Self::Auto),
            Some(value) => serde_json::from_value(value.clone())
                .map_err(|_| "不支持的百炼接口类型，请重新选择接口".to_string()),
        }
    }

    pub fn resolve_provider(self, provider: &str, model: &str) -> Result<String, String> {
        if !is_bailian_provider(provider) || self == Self::Auto {
            return resolve_effective_asr_provider(provider, model);
        }
        if model.trim().is_empty() {
            return Err("手动选择百炼接口时必须填写模型 ID".to_string());
        }
        Ok(match self {
            Self::DashscopeRealtime => BAILIAN_PROVIDER_ID,
            Self::QwenRealtime => QWEN3_REALTIME_PROVIDER_ID,
            _ => DASHSCOPE_MULTIMODAL_PROVIDER_ID,
        }
        .to_string())
    }

    pub fn batch_protocol(self, model: &str) -> Option<DashScopeBatchProtocol> {
        match self {
            Self::Auto => dashscope_batch_protocol_for_model(model),
            Self::Multimodal | Self::QwenMultimodal => Some(DashScopeBatchProtocol::Multimodal),
            Self::AsyncTranscription => Some(DashScopeBatchProtocol::AsyncTranscription),
            _ => None,
        }
    }

    pub fn uses_qwen_envelope(self, model: &str) -> bool {
        self == Self::QwenMultimodal
            || (self == Self::Auto && dashscope_uses_qwen_sync_envelope(model))
    }
}

pub fn resolve_effective_asr_provider(active_asr: &str, model: &str) -> Result<String, String> {
    if active_asr == GEMINI_PROVIDER_ID {
        validate_gemini_asr_model(model)?;
        return Ok(GEMINI_PROVIDER_ID.to_string());
    }
    if !is_bailian_provider(active_asr) {
        if is_dashscope_multimodal_provider(active_asr) {
            validate_dashscope_multimodal_model(model)?;
        }
        if active_asr == "stepfun" && stepfun_model_is_stream(model) {
            return Ok(STEPFUN_REALTIME_PROVIDER_ID.to_string());
        }
        return Ok(active_asr.to_string());
    }

    let model = model.trim();
    if model.is_empty() || is_classic_bailian_realtime_model(model) {
        Ok(BAILIAN_PROVIDER_ID.to_string())
    } else if model.starts_with("qwen3-asr-flash-realtime") {
        Ok(QWEN3_REALTIME_PROVIDER_ID.to_string())
    } else if dashscope_batch_protocol_for_model(model).is_some() {
        Ok(DASHSCOPE_MULTIMODAL_PROVIDER_ID.to_string())
    } else {
        Err(format!(
            "不支持的百炼 ASR 模型：{model}。支持 Fun-ASR、Paraformer、SenseVoice、qwen-audio-3.0-asr-flash 和 Qwen3-ASR 的实时、同步及录音文件模型"
        ))
    }
}

fn is_classic_bailian_realtime_model(model: &str) -> bool {
    model == "qwen-audio-3.0-asr-flash-streaming"
        || model.starts_with("fun-asr-realtime")
        || model.starts_with("fun-asr-flash-8k-realtime")
        || model.starts_with("paraformer-realtime")
        || model.starts_with("paraformer-8k-realtime")
        || model.starts_with("sensevoice-realtime")
        || model.starts_with("sensevoice-8k-realtime")
}

pub fn stepfun_model_is_stream(model: &str) -> bool {
    model.trim().ends_with("-stream")
}

pub fn validate_dashscope_multimodal_model(model: &str) -> Result<(), String> {
    let model = model.trim();
    if model.is_empty() || dashscope_batch_protocol_for_model(model).is_some() {
        return Ok(());
    }
    Err(format!("不支持的 DashScope 录音文件 ASR 模型：{model}"))
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum DashScopeBatchProtocol {
    Multimodal,
    AsyncTranscription,
}

pub fn dashscope_batch_protocol_for_model(model: &str) -> Option<DashScopeBatchProtocol> {
    let model = model.trim();
    if model.is_empty() || model.contains("realtime") {
        return None;
    }
    if model.starts_with("qwen3-asr-flash-filetrans") {
        return None;
    }
    let qwen_sync = dashscope_uses_qwen_sync_envelope(model);
    let qwen_audio = model.starts_with("qwen-audio") && !model.contains("streaming");
    if model.starts_with("fun-asr-flash") || qwen_sync || qwen_audio {
        return Some(DashScopeBatchProtocol::Multimodal);
    }
    if model == "fun-asr" || model.starts_with("fun-asr-") || model.starts_with("paraformer") {
        return Some(DashScopeBatchProtocol::AsyncTranscription);
    }
    None
}

pub fn dashscope_uses_qwen_sync_envelope(model: &str) -> bool {
    let model = model.trim();
    model.starts_with("qwen3-asr-flash")
        && !model.starts_with("qwen3-asr-flash-filetrans")
        && !model.contains("realtime")
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum BailianEndpointProtocol {
    ClassicRealtime,
    QwenRealtime,
    Multimodal,
    AsyncTranscription,
}

pub fn derive_bailian_endpoint(
    endpoint: &str,
    protocol: BailianEndpointProtocol,
) -> Result<String, String> {
    let default_endpoint = match protocol {
        BailianEndpointProtocol::ClassicRealtime => BAILIAN_DEFAULT_ENDPOINT,
        BailianEndpointProtocol::QwenRealtime => QWEN3_REALTIME_DEFAULT_ENDPOINT,
        BailianEndpointProtocol::Multimodal => DASHSCOPE_MULTIMODAL_DEFAULT_ENDPOINT,
        BailianEndpointProtocol::AsyncTranscription => DASHSCOPE_ASYNC_DEFAULT_ENDPOINT,
    };
    let source = if endpoint.trim().is_empty() {
        default_endpoint
    } else {
        endpoint.trim()
    };
    let mut url = url::Url::parse(source).map_err(|_| "endpointInvalid".to_string())?;
    if url.host_str().is_none() {
        return Err("endpointInvalid".to_string());
    }
    let (scheme, path) = match protocol {
        BailianEndpointProtocol::ClassicRealtime => ("wss", "/api-ws/v1/inference/"),
        BailianEndpointProtocol::QwenRealtime => ("wss", "/api-ws/v1/realtime"),
        BailianEndpointProtocol::Multimodal => (
            "https",
            "/api/v1/services/aigc/multimodal-generation/generation",
        ),
        BailianEndpointProtocol::AsyncTranscription => {
            ("https", "/api/v1/services/audio/asr/transcription")
        }
    };
    url.set_scheme(scheme)
        .map_err(|_| "endpointInvalid".to_string())?;
    url.set_path(path);
    url.set_query(None);
    url.set_fragment(None);
    Ok(url.to_string())
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct AdvancedAsrConfig {
    pub verbose_json: bool,
    pub chunk_duration_ms: Option<u64>,
    pub enable_itn: bool,
    pub enable_ddc: bool,
    pub enable_nonstream: bool,
}

impl Default for AdvancedAsrConfig {
    fn default() -> Self {
        Self {
            verbose_json: false,
            chunk_duration_ms: None,
            enable_itn: true,
            enable_ddc: false,
            enable_nonstream: false,
        }
    }
}

pub fn parse_advanced_asr_config(raw: Option<&str>) -> AdvancedAsrConfig {
    let Some(raw) = raw else {
        return AdvancedAsrConfig::default();
    };
    let Ok(value) = serde_json::from_str::<serde_json::Value>(raw) else {
        return AdvancedAsrConfig::default();
    };
    AdvancedAsrConfig {
        verbose_json: value
            .get("verboseJson")
            .and_then(serde_json::Value::as_bool)
            .unwrap_or(false),
        chunk_duration_ms: value.get("chunkDurationMs").and_then(|value| {
            value.as_u64().filter(|millis| *millis > 0).or_else(|| {
                value
                    .as_f64()
                    .filter(|millis| {
                        millis.is_finite() && *millis > 0.0 && *millis <= u64::MAX as f64
                    })
                    .map(|millis| millis.floor() as u64)
            })
        }),
        enable_itn: value
            .get("enableItn")
            .and_then(serde_json::Value::as_bool)
            .unwrap_or(true),
        enable_ddc: value
            .get("enableDdc")
            .and_then(serde_json::Value::as_bool)
            .unwrap_or(false),
        enable_nonstream: value
            .get("enableNonstream")
            .and_then(serde_json::Value::as_bool)
            .unwrap_or(false),
    }
}

pub fn advanced_asr_config_for(provider_id: &str, raw: Option<&str>) -> AdvancedAsrConfig {
    if provider_id != OPENAI_COMPATIBLE_ASR_PROVIDER_ID
        && provider_id != ZENMUX_ASR_PROVIDER_ID
        && provider_id != VOLCENGINE_ASR_PROVIDER_ID
    {
        return AdvancedAsrConfig::default();
    }
    parse_advanced_asr_config(raw)
}

const DEFAULT_BATCH_ASR_CHUNK_MS: u64 = 600_000;

pub fn batch_asr_chunk_limit_ms(provider_id: &str, advanced: AdvancedAsrConfig) -> Option<u64> {
    match provider_id {
        "deepseek" => Some(120_000),
        "zhipu" | "openrouter" | "zenmux" => Some(30_000),
        OPENAI_COMPATIBLE_ASR_PROVIDER_ID => advanced.chunk_duration_ms,
        _ => advanced
            .chunk_duration_ms
            .or(Some(DEFAULT_BATCH_ASR_CHUNK_MS)),
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum AsrRequestFormat {
    DeepSeek,
    Multipart,
    OpenRouterJson,
    ZenMuxJson,
}

pub fn whisper_request_format(provider_id: &str) -> AsrRequestFormat {
    match provider_id {
        "deepseek" => AsrRequestFormat::DeepSeek,
        "openrouter" => AsrRequestFormat::OpenRouterJson,
        "zenmux" => AsrRequestFormat::ZenMuxJson,
        _ => AsrRequestFormat::Multipart,
    }
}

pub fn whisper_uses_hotwords(provider_id: &str) -> bool {
    provider_id == "stepfun"
}

/// OpenAI's current transcription model (`gpt-transcribe`) takes the dictionary as
/// first-class `keywords[]` instead of a free-form prompt.
pub fn openai_transcribe_uses_keywords(provider_id: &str, model: &str) -> bool {
    provider_id == "whisper" && model.trim().starts_with("gpt-transcribe")
}

/// ISO 639-1 codes the OpenAI transcription endpoint is known to accept. OpenAI publishes
/// no complete `gpt-transcribe` language list and rejects the whole request for an
/// unsupported code, so only the Whisper language set is sent; anything else is left to
/// automatic detection (and a rejected hint is retried without `languages`).
const OPENAI_TRANSCRIBE_LANGUAGE_CODES: &[&str] = &[
    "af", "ar", "hy", "az", "be", "bs", "bg", "ca", "zh", "hr", "cs", "da", "nl", "en", "et", "fi",
    "fr", "gl", "de", "el", "he", "hi", "hu", "is", "id", "it", "ja", "kn", "kk", "ko", "lv", "lt",
    "mk", "ms", "mi", "mr", "ne", "no", "fa", "pl", "pt", "ro", "ru", "sr", "sk", "sl", "es", "sw",
    "sv", "tl", "ta", "th", "tr", "uk", "ur", "vi", "cy",
];

/// Expected input languages for `gpt-transcribe`: the explicit ASR language when set,
/// otherwise every working language, mapped to ISO 639-1, de-duplicated and limited to
/// codes the endpoint is known to accept.
pub fn openai_transcribe_languages(
    asr_language: Option<&str>,
    working_languages: &[String],
) -> Vec<String> {
    let explicit = asr_language
        .map(str::trim)
        .filter(|value| !value.is_empty());
    let candidates: Vec<&str> = match explicit {
        Some(language) => vec![language],
        None => working_languages.iter().map(String::as_str).collect(),
    };
    let mut codes: Vec<String> = Vec::new();
    for candidate in candidates {
        let Some(code) = crate::language_catalog::asr_language_code(candidate) else {
            continue;
        };
        let code = code.to_ascii_lowercase();
        if OPENAI_TRANSCRIBE_LANGUAGE_CODES.contains(&code.as_str()) && !codes.contains(&code) {
            codes.push(code);
        }
    }
    codes
}

pub fn whisper_supports_verbose_json(
    provider_id: &str,
    model: &str,
    advanced: AdvancedAsrConfig,
) -> bool {
    match provider_id {
        // On OpenAI only `whisper-1` returns `verbose_json`; the gpt-*-transcribe models
        // answer plain `json`, so asking for segment metadata would be rejected.
        "whisper" => model.trim().starts_with("whisper"),
        "groq" => true,
        "zenmux" => false,
        _ => advanced.verbose_json,
    }
}

pub fn zenmux_language_code(native_name: &str) -> Option<String> {
    crate::language_catalog::asr_language_code(native_name)
}

pub fn volc_resource_history_label(resource_id: &str) -> Option<String> {
    let id = resource_id.trim();
    let allowed = id.starts_with("volc.")
        && id.len() <= 64
        && id
            .bytes()
            .all(|byte| byte.is_ascii_alphanumeric() || matches!(byte, b'.' | b'_' | b'-'));
    allowed.then(|| id.to_string())
}

pub fn native_transcribe_timeout(provider_type: &str, duration_ms: u64) -> Duration {
    let (numerator, denominator, extra, minimum) = match provider_type {
        "local-whisper" | "apple-whisper" => (1_u64, 2_000_u64, 10, 15),
        "local-qwen3" | "local-qwen3-mlx" | "local-qwen3-c" | APPLE_SPEECH_PROVIDER_ID => {
            (3, 5_000, 10, 30)
        }
        _ => (1, 1_000, 20, 30),
    };
    let seconds = duration_ms
        .saturating_mul(numerator)
        .div_ceil(denominator)
        .saturating_add(extra)
        .max(minimum);
    Duration::from_secs(seconds)
}

pub fn whisper_transcribe_timeout(audio_secs: f64) -> Duration {
    let secs = ((audio_secs * 0.5).ceil() as u64)
        .saturating_add(20)
        .max(30);
    Duration::from_secs(secs)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn service_presets_match_equivalent_urls_but_preserve_custom_urls() {
        let preset = "https://ark.cn-beijing.volces.com/api/plan/v3";
        for endpoint in [
            preset,
            "https://ARK.CN-BEIJING.VOLCES.COM:443/api/plan/v3",
            "https://ark.cn-beijing.volces.com/api/plan/messages",
        ] {
            assert!(matches_endpoint_preset(endpoint, preset));
        }
        for endpoint in [
            "https://ark.cn-beijing.volces.com/api/plan/v3?tenant=1",
            "https://ark.cn-beijing.volces.com/api/plan/v3#custom",
            "https://user@ark.cn-beijing.volces.com/api/plan/v3",
            "http://ark.cn-beijing.volces.com/api/plan/v3",
            "https://ark.cn-beijing.volces.com/api/coding/v3",
            "invalid",
        ] {
            assert!(!matches_endpoint_preset(endpoint, preset));
        }
    }

    #[test]
    fn manual_bailian_protocol_overrides_names_and_preserves_auto() {
        for (name, expected) in [
            ("dashscope-realtime", BAILIAN_PROVIDER_ID),
            ("qwen-realtime", QWEN3_REALTIME_PROVIDER_ID),
            ("multimodal", DASHSCOPE_MULTIMODAL_PROVIDER_ID),
            ("qwen-multimodal", DASHSCOPE_MULTIMODAL_PROVIDER_ID),
            ("async-transcription", DASHSCOPE_MULTIMODAL_PROVIDER_ID),
        ] {
            let raw = format!(r#"{{"bailianProtocol":"{name}"}}"#);
            let protocol = BailianProtocol::from_config("bailian", Some(&raw)).unwrap();
            for model in ["unknown-model", "fun-asr", "qwen3-asr-flash-realtime"] {
                assert_eq!(
                    protocol.resolve_provider("bailian", model).unwrap(),
                    expected
                );
            }
            assert!(protocol.resolve_provider("bailian", " ").is_err());
            assert_eq!(
                BailianProtocol::from_config("whisper", Some(&raw)).unwrap(),
                BailianProtocol::Auto
            );
        }
        assert_eq!(
            BailianProtocol::from_config("bailian", None).unwrap(),
            BailianProtocol::Auto
        );
        assert_eq!(
            BailianProtocol::from_config("bailian", Some("{}")).unwrap(),
            BailianProtocol::Auto
        );
        assert!(
            BailianProtocol::from_config("bailian", Some(r#"{"bailianProtocol":"typo"}"#)).is_err()
        );
        assert!(BailianProtocol::Auto
            .resolve_provider("bailian", "unknown-model")
            .is_err());
        assert_eq!(
            BailianProtocol::Auto
                .resolve_provider("bailian", "fun-asr")
                .unwrap(),
            DASHSCOPE_MULTIMODAL_PROVIDER_ID
        );
    }

    #[test]
    fn routes_bailian_and_stepfun_models() {
        let streaming = "qwen-audio-3.0-asr-flash-streaming";
        assert_eq!(
            resolve_effective_asr_provider(BAILIAN_PROVIDER_ID, streaming).unwrap(),
            BAILIAN_PROVIDER_ID
        );
        assert_eq!(dashscope_batch_protocol_for_model(streaming), None);
        assert_eq!(
            resolve_effective_asr_provider(BAILIAN_PROVIDER_ID, "qwen-audio-3.0-asr-flash")
                .unwrap(),
            DASHSCOPE_MULTIMODAL_PROVIDER_ID
        );
        assert_eq!(
            resolve_effective_asr_provider(BAILIAN_PROVIDER_ID, "fun-asr-realtime").unwrap(),
            BAILIAN_PROVIDER_ID
        );
        assert_eq!(
            resolve_effective_asr_provider(BAILIAN_PROVIDER_ID, "qwen3-asr-flash-realtime")
                .unwrap(),
            QWEN3_REALTIME_PROVIDER_ID
        );
        assert_eq!(
            resolve_effective_asr_provider(BAILIAN_PROVIDER_ID, "fun-asr-flash-2026-06-15")
                .unwrap(),
            DASHSCOPE_MULTIMODAL_PROVIDER_ID
        );
        assert_eq!(
            resolve_effective_asr_provider("stepfun", "stepaudio-2.5-asr-stream").unwrap(),
            STEPFUN_REALTIME_PROVIDER_ID
        );
        assert!(resolve_effective_asr_provider(BAILIAN_PROVIDER_ID, "unknown-asr").is_err());
    }

    #[test]
    fn derives_bailian_protocol_endpoints_without_leaking_source_paths() {
        let source = "https://workspace.ap-southeast-1.maas.aliyuncs.com/custom?x=1";
        assert_eq!(
            derive_bailian_endpoint(source, BailianEndpointProtocol::ClassicRealtime).unwrap(),
            "wss://workspace.ap-southeast-1.maas.aliyuncs.com/api-ws/v1/inference/"
        );
        assert_eq!(
            derive_bailian_endpoint(source, BailianEndpointProtocol::AsyncTranscription).unwrap(),
            "https://workspace.ap-southeast-1.maas.aliyuncs.com/api/v1/services/audio/asr/transcription"
        );
    }

    #[test]
    fn advanced_config_is_scoped_and_conservative() {
        let parsed = advanced_asr_config_for(
            OPENAI_COMPATIBLE_ASR_PROVIDER_ID,
            Some(r#"{"verboseJson":true,"chunkDurationMs":30000.9,"enableItn":false}"#),
        );
        assert!(parsed.verbose_json);
        assert_eq!(parsed.chunk_duration_ms, Some(30_000));
        assert!(!parsed.enable_itn);
        assert!(!parsed.enable_ddc);
        assert!(!parsed.enable_nonstream);
        let volc = advanced_asr_config_for(
            VOLCENGINE_ASR_PROVIDER_ID,
            Some(r#"{"enableDdc":true,"enableNonstream":true}"#),
        );
        assert!(volc.enable_ddc);
        assert!(volc.enable_nonstream);
        assert_eq!(
            advanced_asr_config_for("whisper", Some(r#"{"verboseJson":true}"#)),
            AdvancedAsrConfig::default()
        );
    }

    #[test]
    fn openai_verbose_json_and_keywords_follow_the_transcription_model() {
        let advanced = AdvancedAsrConfig::default();
        assert!(whisper_supports_verbose_json(
            "whisper",
            "whisper-1",
            advanced
        ));
        for model in [
            "gpt-transcribe",
            "gpt-4o-transcribe",
            "gpt-4o-mini-transcribe",
        ] {
            assert!(!whisper_supports_verbose_json("whisper", model, advanced));
        }
        assert!(whisper_supports_verbose_json(
            "groq",
            "whisper-large-v3-turbo",
            advanced
        ));

        assert!(openai_transcribe_uses_keywords("whisper", "gpt-transcribe"));
        assert!(!openai_transcribe_uses_keywords("whisper", "whisper-1"));
        assert!(!openai_transcribe_uses_keywords(
            "whisper",
            "gpt-4o-transcribe"
        ));
        assert!(!openai_transcribe_uses_keywords(
            "openai-compatible",
            "gpt-transcribe"
        ));
    }

    #[test]
    fn openai_transcribe_languages_map_working_languages_to_known_codes() {
        let working = vec![
            "简体中文".to_string(),
            "繁体中文".to_string(),
            "English".to_string(),
            "తెలుగు".to_string(),
            "unknown".to_string(),
        ];
        // Telugu is not in the known-accepted set; both Chinese scripts collapse to `zh`.
        assert_eq!(
            openai_transcribe_languages(None, &working),
            vec!["zh", "en"]
        );
        assert_eq!(
            openai_transcribe_languages(Some("ja"), &working),
            vec!["ja"]
        );
        assert_eq!(
            openai_transcribe_languages(Some("  "), &working),
            vec!["zh", "en"]
        );
        assert!(openai_transcribe_languages(None, &[]).is_empty());
    }

    #[test]
    fn custom_asr_disabled_chunking_keeps_long_recordings_whole() {
        let pcm = vec![0u8; 32_000 * 660];
        for raw in [
            None,
            Some(""),
            Some("{}"),
            Some(r#"{"chunkDurationMs":0}"#),
            Some(r#"{"chunkDurationMs":null}"#),
        ] {
            let advanced = advanced_asr_config_for(OPENAI_COMPATIBLE_ASR_PROVIDER_ID, raw);
            let limit = batch_asr_chunk_limit_ms(OPENAI_COMPATIBLE_ASR_PROVIDER_ID, advanced);
            let chunks = crate::asr::whisper::split_pcm_by_duration(&pcm, limit);

            assert_eq!(chunks.len(), 1, "disabled chunking was overridden: {raw:?}");
            assert_eq!(limit, None);
            assert_eq!(chunks[0].len(), pcm.len());
        }
    }

    #[test]
    fn request_shape_and_timeout_rules_are_stable() {
        assert_eq!(
            whisper_request_format("openrouter"),
            AsrRequestFormat::OpenRouterJson
        );
        assert_eq!(
            whisper_request_format("zenmux"),
            AsrRequestFormat::ZenMuxJson
        );
        assert_eq!(
            batch_asr_chunk_limit_ms("openrouter", AdvancedAsrConfig::default()),
            Some(30_000)
        );
        assert_eq!(
            batch_asr_chunk_limit_ms("groq", AdvancedAsrConfig::default()),
            Some(600_000)
        );
        assert_eq!(
            batch_asr_chunk_limit_ms(
                "openai-compatible",
                AdvancedAsrConfig {
                    chunk_duration_ms: Some(45_000),
                    ..AdvancedAsrConfig::default()
                }
            ),
            Some(45_000)
        );
        assert_eq!(whisper_transcribe_timeout(10.0), Duration::from_secs(30));
        assert_eq!(whisper_transcribe_timeout(60.0), Duration::from_secs(50));
    }

    #[test]
    fn configured_state_uses_one_cross_host_provider_policy() {
        let mut configuration = CredentialConfiguration {
            asr_api_key: true,
            llm_endpoint: true,
            llm_api_key_required: true,
            llm_model: true,
            omni_api_key: true,
            omni_model: true,
            ..CredentialConfiguration::default()
        };
        assert!(asr_configured(BAILIAN_PROVIDER_ID, &configuration, None));
        assert!(!llm_configured("openrouterFree", &configuration));
        configuration.llm_api_key = true;
        assert!(llm_configured("openrouterFree", &configuration));
        configuration.llm_api_key = false;
        configuration.llm_api_key_required = false;
        assert!(llm_configured("openrouterFree", &configuration));
        assert!(omni_configured("gemini", &configuration));

        configuration.volcengine_auth_mode = Some("api_key".into());
        configuration.volcengine_api_key = true;
        configuration.volcengine_resource_id = true;
        assert!(volcengine_configured(&configuration));
        configuration.volcengine_resource_id = false;
        assert!(volcengine_configured(&configuration));
        assert!(!asr_configured(
            "foundry-local-whisper",
            &configuration,
            Some(false)
        ));
        assert!(equivalent_endpoint(
            "https://api.openai.com/v1/chat/completions/",
            default_llm_endpoint("openai").unwrap()
        ));
        assert_eq!(default_llm_model("gemini"), Some("gemini-3.5-flash-lite"));
        assert_eq!(
            default_omni_endpoint("dashscope-omni"),
            Some("https://dashscope.aliyuncs.com/compatible-mode/v1")
        );
        assert!(parse_extra_headers(r#"{"x-trace":"enabled"}"#).is_ok());
        assert!(parse_extra_headers(r#"{"authorization":"secret"}"#).is_err());
    }

    #[test]
    fn a_host_local_runtime_flag_cannot_override_cloud_credentials() {
        let mut config = CredentialConfiguration::default();
        assert!(!asr_configured("volcengine", &config, Some(true)));
        config.volcengine_app_key = true;
        config.volcengine_access_key = true;
        assert!(asr_configured("volcengine", &config, Some(false)));
        assert!(!asr_configured(
            APPLE_SPEECH_PROVIDER_ID,
            &config,
            Some(false)
        ));
        assert!(asr_configured("sherpa-onnx-local", &config, Some(true)));
    }

    #[test]
    fn openai_realtime_is_an_explicit_omni_provider_without_changing_openai_defaults() {
        let realtime =
            provider_descriptor(ProviderKind::Omni, OPENAI_REALTIME_OMNI_PROVIDER_ID).unwrap();
        assert_eq!(realtime.label_key, "omniOpenaiRealtime");
        assert_eq!(
            realtime.default_endpoint.as_deref(),
            Some("https://api.openai.com/v1")
        );
        assert_eq!(realtime.default_model.as_deref(), Some("gpt-realtime-2.1"));
        assert_eq!(realtime.static_models, OPENAI_REALTIME_OMNI_MODELS);
        assert_eq!(
            realtime.auth_requirement,
            AuthRequirement::EndpointModelOptionalApiKey
        );
        // Hosts use the Omni validation entry point, but Realtime checks only a session handshake.
        assert_eq!(realtime.validation_probe, ValidationProbe::OmniText);
        assert!(realtime.supported_request_formats.is_empty());
        assert!(!omni_configured(
            OPENAI_REALTIME_OMNI_PROVIDER_ID,
            &CredentialConfiguration::default()
        ));
        assert!(omni_configured(
            OPENAI_REALTIME_OMNI_PROVIDER_ID,
            &CredentialConfiguration {
                omni_api_key: true,
                ..CredentialConfiguration::default()
            }
        ));
        let headers = CredentialConfiguration {
            omni_realtime_auth_mode: openless_domain::channel::StoredRealtimeAuthMode::Valid(
                openless_domain::channel::RealtimeAuthMode::Headers,
            ),
            ..CredentialConfiguration::default()
        };
        assert!(omni_configured(OPENAI_REALTIME_OMNI_PROVIDER_ID, &headers));
        assert!(!omni_configured("openai", &headers));
        assert!(provider_descriptor(ProviderKind::Asr, OPENAI_REALTIME_OMNI_PROVIDER_ID).is_none());
        assert!(!provider_descriptors(ProviderKind::Llm)
            .iter()
            .any(
                |descriptor| descriptor.provider_type.as_str() == OPENAI_REALTIME_OMNI_PROVIDER_ID
            ));

        let openai = provider_descriptor(ProviderKind::Omni, "openai").unwrap();
        assert_eq!(
            openai.default_model.as_deref(),
            Some("gpt-4o-audio-preview")
        );
        assert!(openai.static_models.is_empty());
    }

    #[test]
    fn opencode_descriptor_supplies_defaults_formats_and_credentials() {
        use crate::llm_protocol::LlmRequestFormat;
        assert!(crate::cloud_providers::SHARED_CLOUD_LLM_PROVIDER_TYPES.contains(&"opencode"));
        let descriptor = provider_descriptor(ProviderKind::Llm, "opencode").unwrap();
        assert_eq!(descriptor.label_key, "opencode");
        assert_eq!(
            descriptor.default_endpoint.as_deref(),
            Some("https://opencode.ai/zen/v1")
        );
        assert_eq!(
            descriptor.default_model.as_deref(),
            Some("deepseek-v4-flash")
        );
        assert_eq!(
            descriptor.default_request_format,
            Some(LlmRequestFormat::ChatCompletions)
        );
        assert_eq!(descriptor.supported_request_formats, LlmRequestFormat::ALL);
        assert_eq!(descriptor.validation_probe, ValidationProbe::LlmText);
        assert!(api_key_required(
            ProviderKind::Llm,
            "opencode",
            Some("https://opencode.ai/zen/v1/chat/completions/")
        ));
        let mut configuration = CredentialConfiguration {
            llm_endpoint: true,
            llm_api_key_required: true,
            llm_model: true,
            ..CredentialConfiguration::default()
        };
        assert!(!llm_configured("opencode", &configuration));
        configuration.llm_api_key = true;
        assert!(llm_configured("opencode", &configuration));
    }

    #[test]
    fn requesty_descriptor_supplies_defaults_formats_and_credentials() {
        use crate::llm_protocol::LlmRequestFormat;
        assert!(crate::cloud_providers::SHARED_CLOUD_LLM_PROVIDER_TYPES.contains(&"requesty"));
        let descriptor = provider_descriptor(ProviderKind::Llm, "requesty").unwrap();
        assert_eq!(descriptor.label_key, "requesty");
        assert_eq!(
            descriptor.default_endpoint.as_deref(),
            Some("https://router.requesty.ai/v1")
        );
        assert_eq!(
            descriptor.default_model.as_deref(),
            Some("openai/gpt-4o-mini")
        );
        assert_eq!(
            descriptor.default_request_format,
            Some(LlmRequestFormat::ChatCompletions)
        );
        assert_eq!(descriptor.supported_request_formats, LlmRequestFormat::ALL);
        assert_eq!(descriptor.validation_probe, ValidationProbe::LlmText);
        assert!(api_key_required(
            ProviderKind::Llm,
            "requesty",
            Some("https://router.requesty.ai/v1/chat/completions")
        ));
        let mut configuration = CredentialConfiguration {
            llm_endpoint: true,
            llm_api_key_required: true,
            llm_model: true,
            ..CredentialConfiguration::default()
        };
        assert!(!llm_configured("requesty", &configuration));
        configuration.llm_api_key = true;
        assert!(llm_configured("requesty", &configuration));
    }

    #[test]
    fn api_route_descriptor_supplies_defaults_formats_and_credentials() {
        use crate::llm_protocol::LlmRequestFormat;
        assert!(crate::cloud_providers::SHARED_CLOUD_LLM_PROVIDER_TYPES.contains(&"api-route"));
        let descriptor = provider_descriptor(ProviderKind::Llm, "api-route").unwrap();
        assert_eq!(descriptor.label_key, "apiRoute");
        assert_eq!(
            descriptor.default_endpoint.as_deref(),
            Some("https://global.api-route.com/v1")
        );
        assert_eq!(
            descriptor.default_model.as_deref(),
            Some("deepseek-v4-flash")
        );
        assert_eq!(
            descriptor.default_request_format,
            Some(LlmRequestFormat::ChatCompletions)
        );
        assert_eq!(descriptor.supported_request_formats, LlmRequestFormat::ALL);
        assert_eq!(descriptor.validation_probe, ValidationProbe::LlmText);
        assert!(api_key_required(
            ProviderKind::Llm,
            "api-route",
            Some("https://global.api-route.com/v1/chat/completions")
        ));
        let mut configuration = CredentialConfiguration {
            llm_endpoint: true,
            llm_api_key_required: true,
            llm_model: true,
            ..CredentialConfiguration::default()
        };
        assert!(!llm_configured("api-route", &configuration));
        configuration.llm_api_key = true;
        assert!(llm_configured("api-route", &configuration));
    }

    #[test]
    fn gemini_transcribe_asr_is_explicitly_routed_and_model_scoped() {
        assert!(crate::cloud_providers::SHARED_CLOUD_ASR_PROVIDER_TYPES.contains(&"gemini"));
        let descriptor = provider_descriptor(ProviderKind::Asr, "gemini").unwrap();
        assert_eq!(descriptor.label_key, "asrGemini");
        assert_eq!(
            descriptor.default_endpoint.as_deref(),
            Some(crate::asr::gemini::DEFAULT_ENDPOINT)
        );
        assert_eq!(
            descriptor.default_model.as_deref(),
            Some(crate::asr::gemini::DEFAULT_MODEL)
        );
        assert_eq!(
            descriptor.static_models,
            vec![
                crate::asr::gemini::DEFAULT_MODEL.to_string(),
                crate::asr::gemini_live::MODEL.to_string(),
                crate::asr::gemini::TRANSCRIBE_1_MODEL.to_string(),
                crate::asr::gemini_live::TRANSCRIBE_LIVE_1_MODEL.to_string(),
            ]
        );
        assert_eq!(descriptor.auth_requirement, AuthRequirement::ApiKey);
        assert_eq!(
            active_asr_provider_kind("gemini"),
            ActiveAsrProviderKind::Gemini
        );
        assert_eq!(
            resolve_effective_asr_provider("gemini", ""),
            Ok("gemini".to_string())
        );
        for model in GEMINI_MODELS {
            assert_eq!(
                resolve_effective_asr_provider("gemini", &format!(" {model} ")),
                Ok("gemini".to_string())
            );
        }
        assert!(resolve_effective_asr_provider("gemini", "unknown").is_err());
        for model in ["gemini-transcribe-1", " gemini-transcribe-live-1 "] {
            assert!(validate_gemini_asr_model(model).is_ok());
            assert!(is_gemini_transcribe_model(model));
        }
        assert!(!is_gemini_transcribe_model("gemini-3.5-flash"));
    }

    #[test]
    fn tencent_cloud_asr_and_tokenhub_supply_defaults_and_credentials() {
        assert!(crate::cloud_providers::SHARED_CLOUD_ASR_PROVIDER_TYPES.contains(&"tencent-cloud"));
        assert!(
            crate::cloud_providers::SHARED_CLOUD_LLM_PROVIDER_TYPES.contains(&"tencentTokenHub")
        );
        let asr = provider_descriptor(ProviderKind::Asr, "tencent-cloud").unwrap();
        assert_eq!(asr.label_key, "asrTencentCloud");
        assert_eq!(
            asr.default_model.as_deref(),
            Some(crate::asr::tencent_cloud::DEFAULT_MODEL)
        );
        assert_eq!(asr.auth_requirement, AuthRequirement::TencentCloud);
        assert_eq!(
            asr.validation_probe,
            ValidationProbe::AsrSilenceAllowsNoFinal
        );
        let mut configuration = CredentialConfiguration::default();
        assert!(!auth_requirement_satisfied(&asr, &configuration));
        configuration.tencent_cloud_app_id = true;
        configuration.tencent_cloud_secret_id = true;
        configuration.tencent_cloud_secret_key = true;
        assert!(auth_requirement_satisfied(&asr, &configuration));
        assert_eq!(
            active_asr_provider_kind("tencent-cloud"),
            ActiveAsrProviderKind::TencentCloud
        );

        let llm = provider_descriptor(ProviderKind::Llm, "tencentTokenHub").unwrap();
        assert_eq!(llm.label_key, "tencentTokenHub");
        assert_eq!(
            llm.default_endpoint.as_deref(),
            Some("https://tokenhub.tencentmaas.com/v1")
        );
        assert_eq!(llm.default_model.as_deref(), Some("hy3"));
        assert_eq!(
            llm.auth_requirement,
            AuthRequirement::ApiKeyUnlessCustomEndpoint
        );
        assert_eq!(llm.default_request_format, None);
        assert!(llm.supported_request_formats.is_empty());
    }

    #[test]
    fn minimax_asr_supplies_defaults_and_whisper_compatibility() {
        assert!(crate::cloud_providers::SHARED_CLOUD_ASR_PROVIDER_TYPES.contains(&"minimax"));
        let asr = provider_descriptor(ProviderKind::Asr, "minimax").unwrap();
        assert_eq!(asr.label_key, "asrMinimax");
        assert_eq!(
            asr.default_endpoint.as_deref(),
            Some("https://api.minimaxi.com/v1")
        );
        assert_eq!(asr.default_model.as_deref(), Some("asr-1.0"));
        assert_eq!(asr.static_models, vec!["asr-1.0"]);
        assert_eq!(asr.auth_requirement, AuthRequirement::ApiKey);
        assert_eq!(asr.validation_probe, ValidationProbe::AsrSilence);
        assert!(is_whisper_compatible_provider("minimax"));
        assert_eq!(
            active_asr_provider_kind("minimax"),
            ActiveAsrProviderKind::WhisperCompatible
        );
    }

    #[test]
    fn descriptors_are_the_single_source_for_defaults_auth_and_probes() {
        let compatible = provider_descriptor(ProviderKind::Asr, "openai-compatible").unwrap();
        assert_eq!(
            compatible.auth_requirement,
            AuthRequirement::EndpointModelOptionalApiKey
        );
        assert_eq!(compatible.default_endpoint, None);
        assert_eq!(compatible.default_model, None);

        let mut configuration = CredentialConfiguration {
            asr_endpoint: true,
            asr_model: true,
            ..CredentialConfiguration::default()
        };
        assert!(auth_requirement_satisfied(&compatible, &configuration));
        configuration.asr_endpoint = false;
        assert!(!auth_requirement_satisfied(&compatible, &configuration));

        let stepfun = provider_descriptor(ProviderKind::Asr, "stepfun").unwrap();
        assert_eq!(stepfun.validation_probe, ValidationProbe::StepfunNoSpeech);
        assert!(api_key_required(
            ProviderKind::Asr,
            "stepfun",
            Some("https://api.stepfun.com/v1")
        ));

        let dashscope =
            provider_descriptor(ProviderKind::Asr, DASHSCOPE_MULTIMODAL_PROVIDER_ID).unwrap();
        assert_eq!(dashscope.validation_probe, ValidationProbe::AsrNonSilent);
        assert!(!dashscope.static_models.is_empty());
    }

    #[test]
    fn retired_and_experimental_models_never_probe_inference_through_credentials() {
        let apple = provider_descriptor(ProviderKind::Asr, "apple-speech").unwrap();
        assert_eq!(apple.validation_probe, ValidationProbe::AsrNativeSilence);
        assert!(apple.default_model.is_none());
        assert_eq!(apple.auth_requirement, AuthRequirement::None);
        for provider in [
            "local-whisper",
            "local-qwen3",
            "sherpa-onnx-local",
            "experimental-textstream",
            "experimental-sensevoice",
            "experimental-embedding-gemma",
        ] {
            assert_eq!(
                provider_descriptor(ProviderKind::Asr, provider)
                    .unwrap()
                    .validation_probe,
                ValidationProbe::Unsupported
            );
        }
    }

    #[test]
    fn ark_official_endpoints_require_keys_but_custom_endpoints_do_not() {
        for endpoint in [
            "https://ark.cn-beijing.volces.com/api/plan/messages",
            "https://ark.cn-beijing.volces.com/api/coding/messages",
        ] {
            assert!(
                api_key_required(ProviderKind::Llm, "ark", Some(endpoint)),
                "{endpoint}"
            );
        }
        for endpoint in [
            "https://ark.cn-beijing.volces.com/api/v3",
            "https://ark.cn-beijing.volces.com/api/plan/v3",
            "https://ark.cn-beijing.volces.com/api/coding/v3",
            "http://127.0.0.1:8080/v1",
        ] {
            let required = !endpoint.starts_with("http://127.0.0.1");
            for suffix in ["", "/", "/chat/completions/", "/responses", "/messages/"] {
                let endpoint = format!("{endpoint}{suffix}");
                assert_eq!(
                    api_key_required(ProviderKind::Llm, "ark", Some(&endpoint)),
                    required,
                    "{endpoint}"
                );
                for key in [None, Some(""), Some(" \t\n"), Some("fixture-key")] {
                    let has_key = key.is_some_and(|value: &str| !value.trim().is_empty());
                    let configuration = CredentialConfiguration {
                        llm_api_key: has_key,
                        llm_endpoint: true,
                        llm_api_key_required: api_key_required(
                            ProviderKind::Llm,
                            "ark",
                            Some(&endpoint),
                        ),
                        llm_model: true,
                        ..CredentialConfiguration::default()
                    };
                    assert_eq!(
                        llm_configured("ark", &configuration),
                        has_key || !required,
                        "{endpoint}"
                    );
                }
            }
        }
    }

    #[test]
    fn custom_llm_auth_depends_on_the_effective_endpoint() {
        assert!(!api_key_required(
            ProviderKind::Llm,
            "custom",
            Some("http://127.0.0.1:8080/v1")
        ));
        assert!(api_key_required(
            ProviderKind::Llm,
            "openai",
            Some("https://api.openai.com/v1/chat/completions")
        ));
        assert!(!api_key_required(
            ProviderKind::Llm,
            "openai",
            Some("http://127.0.0.1:8080/v1")
        ));
    }

    #[test]
    fn provider_descriptor_catalogs_have_unique_protocol_ids() {
        for kind in [ProviderKind::Asr, ProviderKind::Llm, ProviderKind::Omni] {
            let descriptors = provider_descriptors(kind);
            let unique = descriptors
                .iter()
                .map(|descriptor| descriptor.provider_type.as_str())
                .collect::<std::collections::HashSet<_>>();
            assert_eq!(unique.len(), descriptors.len());
        }
    }

    #[test]
    fn shared_cloud_protocols_exclude_apple_speech_and_register_transport_ids() {
        use crate::cloud_providers::{
            SHARED_CLOUD_ASR_PROVIDER_TYPES as shared_asr,
            SHARED_CLOUD_LLM_PROVIDER_TYPES as shared_llm,
        };
        for id in [
            crate::asr::bailian::PROVIDER_ID,
            crate::asr::qwen_realtime::PROVIDER_ID,
            crate::asr::dashscope_multimodal::PROVIDER_ID,
            crate::asr::elevenlabs::PROVIDER_ID,
            crate::asr::mimo::PROVIDER_ID,
            crate::asr::mimo::ORCAROUTER_PROVIDER_ID,
            crate::asr::xfyun::PROVIDER_ID,
            crate::asr::tencent_cloud::PROVIDER_ID,
            crate::asr::gemini::PROVIDER_ID,
        ] {
            assert!(shared_asr.contains(&id), "{id}");
        }
        assert!(shared_llm.contains(&crate::polish::CODEX_OAUTH_PROVIDER_ID));
        assert!(shared_llm.contains(&crate::siwc::PROVIDER_ID));
        assert!(shared_llm.contains(&crate::asr::mimo::ORCAROUTER_PROVIDER_ID));
        let apple = provider_descriptor(ProviderKind::Asr, APPLE_SPEECH_PROVIDER_ID).unwrap();
        assert_eq!(apple.provider_type.as_str(), "apple-speech");
        assert_eq!(apple.label_key, "asrAppleSpeech");
        assert_eq!(apple.auth_requirement, AuthRequirement::None);
        assert_eq!(apple.validation_probe, ValidationProbe::AsrNativeSilence);
        assert!(apple.default_endpoint.is_none());
        assert!(apple.default_model.is_none());
        assert!(apple.static_models.is_empty());
        assert!(!shared_asr.contains(&APPLE_SPEECH_PROVIDER_ID));
        assert!(asr_configured(
            APPLE_SPEECH_PROVIDER_ID,
            &CredentialConfiguration::default(),
            None
        ));
        assert!(!asr_configured(
            APPLE_SPEECH_PROVIDER_ID,
            &CredentialConfiguration::default(),
            Some(false)
        ));
    }

    #[test]
    fn volcengine_manual_api_key_and_agent_plan_follow_auth_mode_rules() {
        for service in [None, Some(""), Some("standard")] {
            let api_key_only = CredentialConfiguration {
                volcengine_service: service.map(str::to_owned),
                volcengine_auth_mode: Some("api_key".into()),
                volcengine_api_key: true,
                ..CredentialConfiguration::default()
            };
            assert!(volcengine_configured(&api_key_only), "{service:?}");
            assert!(asr_configured("volcengine", &api_key_only, None));

            let generic_key_only = CredentialConfiguration {
                volcengine_service: service.map(str::to_owned),
                volcengine_auth_mode: Some("api_key".into()),
                asr_api_key: true,
                ..CredentialConfiguration::default()
            };
            assert!(!volcengine_configured(&generic_key_only), "{service:?}");
            assert!(!asr_configured("volcengine", &generic_key_only, None));

            for mode in [None, Some("app_id_token")] {
                let wrong_key = CredentialConfiguration {
                    volcengine_service: service.map(str::to_owned),
                    volcengine_auth_mode: mode.map(str::to_owned),
                    volcengine_api_key: true,
                    ..CredentialConfiguration::default()
                };
                assert!(!volcengine_configured(&wrong_key), "{service:?}/{mode:?}");

                let pair = CredentialConfiguration {
                    volcengine_service: service.map(str::to_owned),
                    volcengine_auth_mode: mode.map(str::to_owned),
                    volcengine_app_key: true,
                    volcengine_access_key: true,
                    ..CredentialConfiguration::default()
                };
                assert!(volcengine_configured(&pair), "{service:?}/{mode:?}");
            }
        }

        for mode in [None, Some("app_id_token"), Some("api_key")] {
            let pair_ignored = CredentialConfiguration {
                volcengine_service: Some("agent_plan".into()),
                volcengine_auth_mode: mode.map(str::to_owned),
                volcengine_app_key: true,
                volcengine_access_key: true,
                ..CredentialConfiguration::default()
            };
            assert!(!volcengine_configured(&pair_ignored), "{mode:?}");

            let plan_key = CredentialConfiguration {
                volcengine_service: Some("agent_plan".into()),
                volcengine_auth_mode: mode.map(str::to_owned),
                volcengine_api_key: true,
                ..CredentialConfiguration::default()
            };
            assert!(volcengine_configured(&plan_key), "{mode:?}");
        }

        let invalid_service = CredentialConfiguration {
            volcengine_service: Some("unknown".into()),
            volcengine_auth_mode: Some("api_key".into()),
            volcengine_app_key: true,
            volcengine_access_key: true,
            volcengine_api_key: true,
            ..CredentialConfiguration::default()
        };
        assert!(!volcengine_configured(&invalid_service));
    }

    #[test]
    fn serialized_provider_catalog_matches_the_native_contract() {
        let fixture: Vec<ProviderDescriptor> =
            serde_json::from_str(include_str!("../tests/fixtures/provider-descriptors.json"))
                .unwrap();
        let actual = [ProviderKind::Llm, ProviderKind::Asr, ProviderKind::Omni]
            .into_iter()
            .flat_map(provider_descriptors)
            .collect::<Vec<_>>();
        assert_eq!(fixture, actual);
    }

    #[test]
    fn lmstudio_requires_a_model_but_not_an_api_key() {
        let descriptor = provider_descriptor(ProviderKind::Llm, "lmstudio").unwrap();
        assert_eq!(
            descriptor.default_endpoint.as_deref(),
            Some("http://localhost:1234/v1")
        );
        assert!(descriptor.default_model.is_none());
        assert_eq!(
            descriptor.auth_requirement,
            AuthRequirement::EndpointModelOptionalApiKey
        );
        assert_eq!(descriptor.validation_probe, ValidationProbe::LlmText);
        assert!(crate::cloud_providers::SHARED_CLOUD_LLM_PROVIDER_TYPES.contains(&"lmstudio"));
        assert!(provider_descriptor(ProviderKind::Omni, "lmstudio").is_none());
        for endpoint in [
            None,
            Some("http://localhost:1234/v1"),
            Some("https://gateway.example/v1"),
        ] {
            assert!(!api_key_required(ProviderKind::Llm, "lmstudio", endpoint));
        }
        let mut configuration = CredentialConfiguration::default();
        assert!(!llm_configured("lmstudio", &configuration));
        configuration.llm_model = true;
        assert!(llm_configured("lmstudio", &configuration));
    }

    #[test]
    fn secret_like_volc_resource_ids_are_not_attributed() {
        assert_eq!(
            volc_resource_history_label("volc.seedasr.sauc.duration").as_deref(),
            Some("volc.seedasr.sauc.duration")
        );
        assert_eq!(volc_resource_history_label("my-secret-tenant"), None);
        assert_eq!(volc_resource_history_label("volc.a b"), None);
    }
    #[test]
    fn native_asr_deadlines_preserve_short_floor_and_long_audio_budget() {
        for provider in [
            "local-qwen3",
            "local-qwen3-mlx",
            "local-qwen3-c",
            "apple-speech",
        ] {
            assert_eq!(
                native_transcribe_timeout(provider, 1_000),
                Duration::from_secs(30)
            );
            assert_eq!(
                native_transcribe_timeout(provider, 60_001),
                Duration::from_secs(47)
            );
        }
        for provider in ["local-whisper", "apple-whisper"] {
            assert_eq!(
                native_transcribe_timeout(provider, 1_000),
                Duration::from_secs(15)
            );
            assert_eq!(
                native_transcribe_timeout(provider, 60_001),
                Duration::from_secs(41)
            );
        }
        for provider in ["foundry-local-whisper", "sherpa-onnx-local"] {
            assert_eq!(
                native_transcribe_timeout(provider, 1_000),
                Duration::from_secs(30)
            );
            assert_eq!(
                native_transcribe_timeout(provider, 60_001),
                Duration::from_secs(81)
            );
        }
    }
}
