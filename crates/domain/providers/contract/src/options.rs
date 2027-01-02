use serde::{Deserialize, Serialize};

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub enum RequestFormat {
    #[default]
    Automatic,
    ChatCompletions,
    Responses,
    Messages,
}

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub enum Thinking {
    #[default]
    Automatic,
    Off,
    Adaptive,
    Budget(u32),
    Low,
    Medium,
    High,
}

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub enum ServiceTier {
    #[default]
    Standard,
    Fast,
    Priority,
    Flex,
}

#[derive(Clone, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(default, rename_all = "camelCase")]
pub struct ProviderOptions {
    pub realtime: RealtimeOptions,
    pub temperature: Option<String>,
    pub volc_agent_plan: bool,
    pub volc_dual_auth: bool,
    pub volc_resource_id: Option<String>,
    pub format: RequestFormat,
    pub tier: ServiceTier,
    pub thinking: Thinking,
    pub max_tokens: Option<u32>,
    pub context_minutes: Option<u32>,
    pub headers: Vec<(String, String)>,
    pub vocabulary_id: Option<String>,
    pub enable_itn: Option<bool>,
    pub enable_ddc: bool,
    pub enable_nonstream: bool,
    pub verbose_json: bool,
    pub chunk_ms: Option<u32>,
    pub bailian_protocol: BailianProtocol,
}

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "kebab-case")]
pub enum RealtimeAuthMode {
    #[default]
    Bearer,
    ApiKey,
    Headers,
}
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum RealtimeEffort {
    #[default]
    Auto,
    Omit,
    None,
    Minimal,
    Low,
    Medium,
    High,
    Xhigh,
}
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(default, rename_all = "camelCase")]
pub struct RealtimeOptions {
    pub auth_mode: RealtimeAuthMode,
    pub reasoning_effort: RealtimeEffort,
    pub reasoning_fallback: bool,
}
impl Default for RealtimeOptions {
    fn default() -> Self {
        Self {
            auth_mode: RealtimeAuthMode::Bearer,
            reasoning_effort: RealtimeEffort::Auto,
            reasoning_fallback: true,
        }
    }
}

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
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

/// Capabilities of the selected service and protocol, shared by all editors.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct ProviderControls {
    pub realtime: bool,
    pub effort: bool,
    pub format: bool,
    pub tier: bool,
    pub thinking: bool,
    pub messages: bool,
    pub context: bool,
    pub temperature: bool,
    pub headers: bool,
    pub volcengine: bool,
    pub itn: bool,
    pub chunking: bool,
    pub bailian: bool,
}
impl crate::CloudChannel {
    pub fn controls(&self, role: crate::ProviderRole) -> ProviderControls {
        use crate::ProviderRole::*;
        let name = self.service.0.as_str();
        let realtime = role == Omni && self.supports_live();
        let llm = role == LanguageModel && !self.service.is_oauth();
        let messages = llm
            && (self.advanced.format == RequestFormat::Messages
                || (self.advanced.format == RequestFormat::Automatic && name == "custom_messages"));
        ProviderControls {
            realtime,
            effort: realtime && name == "openai-realtime",
            format: llm && !matches!(name, "gemini" | "tencentTokenHub" | "lmstudio"),
            tier: llm && (name == "ark" || (name == "openai" && !messages)),
            thinking: llm && !messages,
            messages,
            context: role == LanguageModel,
            temperature: llm || (role == Omni && !realtime),
            headers: llm || role == Omni || name == "volcengine",
            volcengine: name == "volcengine",
            itn: name == "zenmux",
            chunking: name == "openai-compatible",
            bailian: name == "bailian",
        }
    }
}

impl ProviderOptions {
    /// Public channel metadata must never carry authentication or transport control.
    pub fn public_header(name: &str, value: &str) -> bool {
        let name = name.to_ascii_lowercase();
        !name.is_empty()
            && name.len() <= 128
            && name.bytes().all(|b| b.is_ascii_alphanumeric() || b == b'-')
            && ![
                "auth",
                "cookie",
                "token",
                "secret",
                "key",
                "password",
                "credential",
                "signature",
            ]
            .iter()
            .any(|word| name.contains(word))
            && !matches!(
                name.as_str(),
                "host"
                    | "content-length"
                    | "content-type"
                    | "connection"
                    | "transfer-encoding"
                    | "upgrade"
                    | "origin"
                    | "referer"
                    | "accept-encoding"
                    | "expect"
                    | "te"
                    | "trailer"
            )
            && !["proxy-", "sec-", "x-forwarded-", "x-api-"]
                .iter()
                .any(|prefix| name.starts_with(prefix))
            && value.len() <= 8192
            && value.trim().len() == value.len()
            && value.bytes().all(|b| b.is_ascii_graphic() || b == b' ')
            && !value.to_ascii_lowercase().starts_with("bearer ")
            && !value.to_ascii_lowercase().starts_with("basic ")
    }
    pub fn valid_headers(&self) -> bool {
        let mut used = std::collections::HashSet::new();
        self.headers.len() <= 64
            && self.headers.iter().all(|(name, value)| {
                Self::public_header(name, value) && used.insert(name.to_ascii_lowercase())
            })
    }
}
