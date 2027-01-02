use openless_providers_contract::{ProviderRole::*, *};
use url::{Host, Url};

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Auth {
    Local,
    ApiKey,
    Optional,
    OAuth,
    Volcengine,
    Xfyun,
    TencentCloud,
}
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Descriptor {
    pub service: &'static str,
    pub role: ProviderRole,
    pub auth: Auth,
    pub endpoint: Option<&'static str>,
    pub model: Option<&'static str>,
}

const BAILIAN: &str =
    "https://dashscope.aliyuncs.com/api/v1/services/aigc/multimodal-generation/generation";
const OPENAI: &str = "https://api.openai.com/v1";
const DEEPSEEK: &str = "https://api.deepseek.com/v1";
const GEMINI: &str = "https://generativelanguage.googleapis.com/v1beta/openai";
const SILICONFLOW: &str = "https://api.siliconflow.cn/v1";
const STEPFUN: &str = "https://api.stepfun.com/v1";
const MINIMAX: &str = "https://api.minimaxi.com/v1";

const fn service(
    service: &'static str,
    role: ProviderRole,
    auth: Auth,
    endpoint: Option<&'static str>,
    model: Option<&'static str>,
) -> Descriptor {
    Descriptor {
        service,
        role,
        auth,
        endpoint,
        model,
    }
}
const fn key(
    id: &'static str,
    role: ProviderRole,
    base: &'static str,
    model: &'static str,
) -> Descriptor {
    service(id, role, Auth::ApiKey, Some(base), Some(model))
}
const fn local(id: &'static str) -> Descriptor {
    service(id, Asr, Auth::Local, None, None)
}

/// Saved service identifiers are stable across upgrades. A descriptor records
/// configuration requirements independently of platform runtime availability.
pub const CATALOG: &[Descriptor] = &[
    key("whisper", Asr, OPENAI, "whisper-1"),
    key("openai", Asr, OPENAI, "whisper-1"),
    key(
        "groq",
        Asr,
        "https://api.groq.com/openai/v1",
        "whisper-large-v3-turbo",
    ),
    key(
        "siliconflow",
        Asr,
        SILICONFLOW,
        "FunAudioLLM/SenseVoiceSmall",
    ),
    key("stepfun", Asr, STEPFUN, "stepaudio-2.5-asr"),
    key(
        "zhipu",
        Asr,
        "https://open.bigmodel.cn/api/paas/v4",
        "glm-asr-2512",
    ),
    key("minimax", Asr, MINIMAX, "asr-1.0"),
    key(
        "elevenlabs",
        Asr,
        "https://api.elevenlabs.io/v1",
        "scribe_v2",
    ),
    key("deepseek", Asr, DEEPSEEK, "deepseek-asr"),
    key(
        "openrouter",
        Asr,
        "https://openrouter.ai/api/v1",
        "openai/whisper-large-v3-turbo",
    ),
    key("gemini", Asr, GEMINI, "gemini-3.5-flash-lite"),
    service("openai-compatible", Asr, Auth::Optional, None, None),
    service(
        "volcengine",
        Asr,
        Auth::Volcengine,
        Some("wss://openspeech.bytedance.com/api/v3/sauc/bigmodel_async"),
        Some("bigmodel"),
    ),
    service("iflytek", Asr, Auth::Xfyun, None, None),
    service("tencent-cloud", Asr, Auth::TencentCloud, None, None),
    key("bailian", Asr, BAILIAN, "qwen3-asr-flash"),
    service("bailian-qwen3-realtime", Asr, Auth::ApiKey, None, None),
    key(
        "bailian-fun-asr-flash",
        Asr,
        BAILIAN,
        "fun-asr-flash-2026-06-15",
    ),
    key(
        "xiaomi-mimo-asr",
        Asr,
        "https://api.xiaomimimo.com/v1",
        "mimo-v2.5-asr",
    ),
    key(
        "orcarouter",
        Asr,
        "https://api.orcarouter.ai/v1",
        "google/gemini-2.5-flash",
    ),
    key(
        "zenmux",
        Asr,
        "https://zenmux.ai/api/v1",
        "qwen/qwen3-asr-flash",
    ),
    local("sherpa-onnx-local"),
    local("local-whisper"),
    local("foundry-local-whisper"),
    local("apple-speech"),
    local("local-qwen3-mlx"),
    local("local-qwen3-c"),
    local("local-qwen3"),
    local("experimental-textstream"),
    local("experimental-sensevoice"),
    local("experimental-embedding-gemma"),
    key("openai", LanguageModel, OPENAI, "gpt-4o"),
    key("deepseek", LanguageModel, DEEPSEEK, "deepseek-flash"),
    key(
        "ark",
        LanguageModel,
        "https://ark.cn-beijing.volces.com/api/v3",
        "deepseek-v3-2",
    ),
    key(
        "siliconflow",
        LanguageModel,
        SILICONFLOW,
        "Qwen/Qwen2.5-7B-Instruct",
    ),
    key(
        "atlascloud",
        LanguageModel,
        "https://api.atlascloud.ai/v1",
        "qwen/qwen3.5-flash",
    ),
    key("gemini", LanguageModel, GEMINI, "gemini-3.5-flash-lite"),
    key(
        "mimo",
        LanguageModel,
        "https://api.xiaomimimo.com/v1",
        "xiaomi/mimo-v2-flash",
    ),
    key(
        "cometapi",
        LanguageModel,
        "https://api.cometapi.com/v1",
        "gpt-4o",
    ),
    key(
        "openrouterFree",
        LanguageModel,
        "https://openrouter.ai/api/v1",
        "qwen/qwen3-coder:free",
    ),
    key(
        "requesty",
        LanguageModel,
        "https://router.requesty.ai/v1",
        "openai/gpt-4o-mini",
    ),
    key(
        "api-route",
        LanguageModel,
        "https://global.api-route.com/v1",
        "deepseek-v4-flash",
    ),
    key(
        "alibabaCoding",
        LanguageModel,
        "https://coding-intl.dashscope.aliyuncs.com/v1",
        "qwen3-coder-plus",
    ),
    key(
        "codingPlanX",
        LanguageModel,
        "https://api.codingplanx.ai/v1",
        "gpt-5-mini",
    ),
    key("minimax", LanguageModel, MINIMAX, "MiniMax-M3"),
    key("stepfun", LanguageModel, STEPFUN, "step-1o-turbo-vision"),
    key(
        "opencode",
        LanguageModel,
        "https://opencode.ai/zen/v1",
        "deepseek-v4-flash",
    ),
    key(
        "tencentTokenHub",
        LanguageModel,
        "https://tokenhub.tencentmaas.com/v1",
        "hy3",
    ),
    service(
        "orcarouter",
        LanguageModel,
        Auth::ApiKey,
        Some("https://api.orcarouter.ai/v1"),
        Some("orcarouter/fusion-flash"),
    ),
    service("codex_oauth", LanguageModel, Auth::OAuth, None, None),
    service("chatgpt_siwc", LanguageModel, Auth::OAuth, None, None),
    service(
        "lmstudio",
        LanguageModel,
        Auth::Optional,
        Some("http://localhost:1234/v1"),
        None,
    ),
    service("custom", LanguageModel, Auth::Optional, None, None),
    service(
        "custom_responses",
        LanguageModel,
        Auth::Optional,
        None,
        None,
    ),
    service("custom_messages", LanguageModel, Auth::Optional, None, None),
    key("openai", Omni, OPENAI, "gpt-4o-audio-preview"),
    key("gemini", Omni, GEMINI, "gemini-3.5-flash-lite"),
    key(
        "dashscope-omni",
        Omni,
        "https://dashscope.aliyuncs.com/compatible-mode/v1",
        "qwen3-omni-flash",
    ),
    key("openai-realtime", Omni, OPENAI, "gpt-realtime-2.1"),
    service("dashscope-realtime", Omni, Auth::ApiKey, None, None),
    service("dashscope-realtime-legacy", Omni, Auth::ApiKey, None, None),
    service("custom", Omni, Auth::Optional, None, None),
    key("deepseek", DeepSeekUnified, DEEPSEEK, "deepseek-flash"),
    key("deepseek", Tts, DEEPSEEK, "deepseek-tts"),
];

impl Descriptor {
    /// Catalog entries for migrated channels can require protocols that are
    /// unavailable in this build. Do not present those as ready to invoke.
    pub fn supports_cloud(&self) -> bool {
        self.auth != Auth::Local
            && !matches!(
                self.service,
                "iflytek"
                    | "tencent-cloud"
                    | "bailian-qwen3-realtime"
                    | "custom_responses"
                    | "custom_messages"
                    | "chatgpt_siwc"
                    | "codex_oauth"
                    | "openai-realtime"
                    | "dashscope-realtime"
                    | "dashscope-realtime-legacy"
            )
    }
}

pub fn validate_work(role: ProviderRole, work: &ProviderWork) -> Result<(), ProviderError> {
    match (work, role) {
        (ProviderWork::Recognize(_), Asr | Omni | DeepSeekUnified)
        | (ProviderWork::Generate { .. }, LanguageModel | Omni | DeepSeekUnified) => Ok(()),
        (ProviderWork::Synthesize { text, voice, .. }, Tts | DeepSeekUnified) => {
            // DeepSeek bills CJK ideographs as two characters.
            let units: usize = text
                .chars()
                .map(|c| {
                    if ('\u{3400}'..='\u{9fff}').contains(&c) {
                        2
                    } else {
                        1
                    }
                })
                .sum();
            if text.trim().is_empty()
                || units > 10_000
                || !matches!(voice.as_deref(), None | Some("stella" | "tide"))
            {
                return Err(ProviderError::InvalidConfiguration);
            }
            Ok(())
        }
        _ => Err(ProviderError::Unsupported),
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum ValidationError {
    UnsafeEndpoint,
    MissingCredential,
    Unsupported,
    InvalidConfiguration,
}
impl From<ValidationError> for ProviderError {
    fn from(e: ValidationError) -> Self {
        match e {
            ValidationError::MissingCredential => Self::Authentication,
            ValidationError::Unsupported => Self::Unsupported,
            _ => Self::InvalidConfiguration,
        }
    }
}

#[derive(Debug)]
pub struct Resolved {
    pub endpoint: String,
    pub model: Option<String>,
}

pub fn validate_endpoint(raw: &str) -> Result<String, ValidationError> {
    endpoint_for(raw, false)
}

fn endpoint_for(raw: &str, websocket: bool) -> Result<String, ValidationError> {
    use ValidationError::UnsafeEndpoint;
    let (_, authority) = raw.split_once("://").ok_or(UnsafeEndpoint)?;
    if raw
        .chars()
        .any(|c| c.is_whitespace() || c.is_control() || matches!(c, '\\' | '%' | '?' | '#'))
        || authority.starts_with('/')
        || authority.split('/').next().is_none_or(|v| v.contains('@'))
        || authority.split('/').any(|v| matches!(v, "." | ".."))
    {
        return Err(UnsafeEndpoint);
    }
    let url = Url::parse(raw).map_err(|_| UnsafeEndpoint)?;
    let loopback = match url.host().ok_or(UnsafeEndpoint)? {
        Host::Domain(name) => name == "localhost",
        Host::Ipv4(ip) => ip.is_loopback(),
        Host::Ipv6(ip) => ip.is_loopback(),
    };
    let (secure, plain) = if websocket {
        ("wss", "ws")
    } else {
        ("https", "http")
    };
    if !(url.scheme() == secure || url.scheme() == plain && loopback) || url.port() == Some(0) {
        return Err(UnsafeEndpoint);
    }
    Ok(url.as_str().trim_end_matches('/').into())
}

pub fn resolve(c: &ProviderConnection) -> Result<Resolved, ValidationError> {
    use ValidationError::*;
    let cloud = &c.channel;
    let descriptor = CATALOG
        .iter()
        .find(|p| p.role == c.role && p.service == cloud.service.0 && p.supports_cloud())
        .ok_or(Unsupported)?;
    let raw = cloud
        .endpoint
        .as_deref()
        .or(descriptor.endpoint)
        .ok_or(InvalidConfiguration)?;
    let endpoint = endpoint_for(raw, descriptor.auth == Auth::Volcengine)?;
    if (c.role == DeepSeekUnified || c.role == Tts) && endpoint != DEEPSEEK {
        return Err(UnsafeEndpoint);
    }
    if cloud
        .credential
        .as_ref()
        .is_some_and(|k| k.0.trim().is_empty())
        || (descriptor.auth != Auth::Optional && cloud.credential.is_none())
    {
        return Err(MissingCredential);
    }
    let model = cloud
        .model
        .as_ref()
        .map(|m| m.0.as_str())
        .or(descriptor.model);
    if model.is_some_and(|m| m.trim().is_empty() || m.chars().any(char::is_control)) {
        return Err(InvalidConfiguration);
    }
    if matches!(descriptor.service, "bailian" | "bailian-fun-asr-flash") {
        let name = model.ok_or(InvalidConfiguration)?;
        if !(name.starts_with("qwen3-asr-flash")
            || name.starts_with("fun-asr-flash")
            || name.starts_with("qwen-audio"))
            || name.contains("realtime")
            || name.contains("streaming")
            || name.contains("filetrans")
        {
            return Err(Unsupported);
        }
    }
    Ok(Resolved {
        endpoint,
        model: model.map(String::from),
    })
}
