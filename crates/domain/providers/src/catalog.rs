use openless_providers_contract::{ProviderRole::*, *};
use url::{Host, Url};

pub use openless_providers_contract::{Auth, Descriptor};

const BAILIAN: &str =
    "https://dashscope.aliyuncs.com/api/v1/services/aigc/multimodal-generation/generation";
const DASHSCOPE_REALTIME: &str = "wss://dashscope.aliyuncs.com/api-ws/v1/realtime";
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
    service(
        "iflytek",
        Asr,
        Auth::Xfyun,
        Some("wss://rtasr.xfyun.cn/v1/ws"),
        Some("rtasr"),
    ),
    service(
        "tencent-cloud",
        Asr,
        Auth::TencentCloud,
        Some("wss://asr.cloud.tencent.com/asr/v2"),
        Some("Hy-ASR-3.0-preview"),
    ),
    key("bailian", Asr, BAILIAN, "qwen3-asr-flash"),
    key(
        "bailian-qwen3-realtime",
        Asr,
        DASHSCOPE_REALTIME,
        "qwen3-asr-flash-realtime",
    ),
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
    service(
        "codex_oauth",
        LanguageModel,
        Auth::OAuth,
        Some(OPENAI),
        None,
    ),
    service(
        "chatgpt_siwc",
        LanguageModel,
        Auth::OAuth,
        Some(OPENAI),
        None,
    ),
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
    key(
        "openai-realtime",
        Omni,
        "wss://api.openai.com/v1/realtime",
        "gpt-realtime-2.1",
    ),
    key(
        "dashscope-realtime",
        Omni,
        DASHSCOPE_REALTIME,
        "qwen3.5-omni-flash-realtime",
    ),
    key(
        "dashscope-realtime-legacy",
        Omni,
        DASHSCOPE_REALTIME,
        "qwen3-omni-flash-realtime-2025-09-15",
    ),
    service("custom", Omni, Auth::Optional, None, None),
    key("deepseek", DeepSeekUnified, DEEPSEEK, "deepseek-flash"),
    key("deepseek", Tts, DEEPSEEK, "deepseek-tts"),
];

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
    let service = match cloud.service.0.as_str() {
        "xfyun" => "iflytek",
        other => other,
    };
    let descriptor = CATALOG
        .iter()
        .find(|p| p.role == c.role && p.service == service && p.supports_cloud())
        .ok_or(Unsupported)?;
    let options = &cloud.advanced;
    let controls = cloud.controls(c.role);
    if !options.valid_headers()
        || !controls.headers && !options.headers.is_empty()
        || options.temperature.as_deref().is_some_and(|v| {
            !controls.temperature || !v.parse::<f64>().is_ok_and(|n| (0.0..=2.0).contains(&n))
        })
        || options.chunk_ms == Some(0)
        || options.max_tokens == Some(0)
        || match options.thinking {
            Thinking::Budget(n) => {
                !controls.messages || n < 1024 || n >= options.max_tokens.unwrap_or(4096)
            }
            Thinking::Low | Thinking::Medium | Thinking::High => controls.messages,
            _ => false,
        }
        || !controls.format && options.format != RequestFormat::Automatic
        || !controls.realtime && options.realtime != RealtimeOptions::default()
        || !controls.bailian && options.bailian_protocol != BailianProtocol::Auto
        || !controls.volcengine && options.volc_agent_plan
    {
        return Err(InvalidConfiguration);
    }
    let raw = cloud
        .endpoint
        .as_deref()
        .or(descriptor.endpoint)
        .ok_or(InvalidConfiguration)?;
    let raw = if options.volc_agent_plan && descriptor.endpoint == Some(raw) {
        "wss://openspeech.bytedance.com/api/v3/plan/sauc/bigmodel_async"
    } else {
        raw
    };
    let protocol = cloud.bailian_protocol();
    let raw = if raw == BAILIAN {
        match protocol {
            BailianProtocol::QwenRealtime => DASHSCOPE_REALTIME,
            BailianProtocol::DashscopeRealtime => {
                "wss://dashscope.aliyuncs.com/api-ws/v1/inference/"
            }
            BailianProtocol::AsyncTranscription => {
                "https://dashscope.aliyuncs.com/api/v1/services/audio/asr/transcription"
            }
            _ => raw,
        }
    } else {
        raw
    };
    let websocket = cloud.supports_live();
    let endpoint = if websocket && (raw.starts_with("https://") || raw.starts_with("http://")) {
        let base = validate_endpoint(raw)?;
        let ws = base.replacen("http", "ws", 1);
        match service {
            "openai-realtime" if ws.ends_with("/v1") => format!("{ws}/realtime"),
            "dashscope-realtime" | "dashscope-realtime-legacy" if !ws.ends_with("/realtime") => {
                format!("{ws}/api-ws/v1/realtime")
            }
            _ => ws,
        }
    } else if service == "codex_oauth"
        && raw.trim_end_matches('/') == "https://chatgpt.com/backend-api"
    {
        OPENAI.to_owned()
    } else {
        endpoint_for(raw, websocket)?
    };
    if descriptor.auth == Auth::OAuth && endpoint != OPENAI {
        return Err(UnsafeEndpoint);
    }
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
        .or(match protocol {
            BailianProtocol::QwenRealtime => Some("qwen3-asr-flash-realtime"),
            BailianProtocol::DashscopeRealtime => Some("paraformer-realtime-v2"),
            BailianProtocol::AsyncTranscription => Some("paraformer-v2"),
            _ => descriptor.model,
        });
    if model.is_some_and(|m| m.trim().is_empty() || m.chars().any(char::is_control)) {
        return Err(InvalidConfiguration);
    }
    if matches!(descriptor.service, "bailian" | "bailian-fun-asr-flash")
        && cloud.advanced.bailian_protocol == BailianProtocol::Auto
        && !websocket
        && protocol != BailianProtocol::AsyncTranscription
    {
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
