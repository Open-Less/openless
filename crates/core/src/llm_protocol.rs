//! Channel-level text protocol: request format, auth, and body events are
//! interpreted uniformly by the Core.

use serde::{Deserialize, Serialize};
use serde_json::{json, Value};

use crate::credentials::{CredentialKey, CredentialNamespace, CredentialStore};
use crate::polish::{LLMError, OpenAICompatibleConfig};
use crate::{BackendError, BackendErrorCode};

pub const REQUEST_FORMAT_ACCOUNT: &str = "ark.request_format";
pub const MESSAGES_THINKING_ACCOUNT: &str = "ark.messages_thinking";
pub const MAX_TOKENS_ACCOUNT: &str = "ark.max_tokens";
pub const THINKING_BUDGET_ACCOUNT: &str = "ark.thinking_budget";
pub const SERVICE_TIER_ACCOUNT: &str = "ark.service_tier";
/// Channel privacy preference. Unlike request format options it applies to all LLM protocols.
pub const CONTEXT_WINDOW_ACCOUNT: &str = "ark.polish_context_window_minutes";

pub fn parse_context_limit(value: &str) -> Result<Option<u32>, BackendError> {
    let value = value.trim();
    if value.is_empty() {
        return Ok(None);
    }
    value
        .parse::<u32>()
        .ok()
        .filter(|minutes| *minutes <= 60 && value.bytes().all(|c| c.is_ascii_digit()))
        .map(Some)
        .ok_or_else(|| config_error("llmContextWindowInvalid"))
}

/// Applied at creation only. A missing field on an existing channel still inherits the global choice.
pub fn default_channel_context_limit(provider_type: &str) -> Option<u32> {
    matches!(
        provider_type.trim(),
        "custom" | "custom_responses" | "custom_messages" | "lmstudio"
    )
    .then_some(0)
}

pub const CONFIG_ACCOUNTS: [&str; 5] = [
    REQUEST_FORMAT_ACCOUNT,
    MESSAGES_THINKING_ACCOUNT,
    MAX_TOKENS_ACCOUNT,
    THINKING_BUDGET_ACCOUNT,
    SERVICE_TIER_ACCOUNT,
];

#[derive(Debug, Clone, Copy, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum LlmRequestFormat {
    #[default]
    ChatCompletions,
    Responses,
    Messages,
}

impl LlmRequestFormat {
    pub const ALL: [Self; 3] = [Self::ChatCompletions, Self::Responses, Self::Messages];

    pub fn default_for(provider: &str) -> Self {
        match provider {
            "custom_responses" | crate::siwc::PROVIDER_ID => Self::Responses,
            "custom_messages" => Self::Messages,
            _ => Self::ChatCompletions,
        }
    }

    pub fn selectable(provider: &str) -> bool {
        !matches!(
            provider,
            "gemini" | "codex_oauth" | crate::siwc::PROVIDER_ID | "tencentTokenHub" | "lmstudio"
        )
    }

    pub fn supports_fast_tier(self, provider: &str) -> bool {
        provider == "ark" || (provider == "openai" && self != Self::Messages)
    }

    pub fn as_str(self) -> &'static str {
        match self {
            Self::ChatCompletions => "chat_completions",
            Self::Responses => "responses",
            Self::Messages => "messages",
        }
    }

    pub fn parse(value: &str) -> Result<Self, BackendError> {
        let value = value.trim();
        Self::ALL
            .into_iter()
            .find(|format| format.as_str() == value)
            .ok_or_else(|| config_error("llmRequestFormatInvalid"))
    }

    pub fn url(self, endpoint: &str) -> Result<String, LLMError> {
        let suffix = match self {
            Self::ChatCompletions => "/chat/completions",
            Self::Responses => "/responses",
            Self::Messages => "/messages",
        };
        let endpoint = endpoint_url(endpoint, suffix)?;
        let mut url = url::Url::parse(&endpoint)
            .map_err(|_| LLMError::ParseError("invalid LLM endpoint".into()))?;
        if url.scheme() == "https" && url.host_str() == Some("ark.cn-beijing.volces.com") {
            let prefix = url.path().strip_suffix(suffix).unwrap_or_default();
            let plan = prefix.strip_suffix("/v3").unwrap_or(prefix);
            if matches!(plan, "/api/plan" | "/api/coding") {
                let version = if self == Self::Messages { "" } else { "/v3" };
                let path = format!("{plan}{version}{suffix}");
                url.set_path(&path);
            }
        }
        Ok(url.to_string())
    }

    pub fn headers(self, api_key: &str) -> Vec<(String, String)> {
        let mut headers = Vec::new();
        if self == Self::Messages {
            headers.push(("anthropic-version".into(), "2023-06-01".into()));
        }
        if !api_key.trim().is_empty() {
            headers.push(if self == Self::Messages {
                ("x-api-key".into(), api_key.to_string())
            } else {
                ("Authorization".into(), format!("Bearer {api_key}"))
            });
        }
        headers
    }
}

/// Switching format only replaces the known trailing path; gateway prefixes and query parameters survive.
pub fn endpoint_url(endpoint: &str, suffix: &str) -> Result<String, LLMError> {
    let mut url = url::Url::parse(endpoint.trim())
        .map_err(|_| LLMError::ParseError("invalid LLM endpoint".into()))?;
    let path = url.path().trim_end_matches('/');
    let prefix = ["/chat/completions", "/responses", "/messages", "/models"]
        .iter()
        .find_map(|suffix| path.strip_suffix(suffix))
        .unwrap_or(path);
    url.set_path(&format!("{prefix}{suffix}"));
    Ok(url.to_string())
}

#[derive(Debug, Clone, Copy, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum MessagesThinking {
    #[default]
    Adaptive,
    Budget,
}

#[derive(Debug, Clone, Copy, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum LlmServiceTier {
    #[default]
    Off,
    Fast,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct LlmProtocolConfig {
    pub format: LlmRequestFormat,
    pub messages_thinking: MessagesThinking,
    pub max_tokens: u32,
    pub thinking_budget: u32,
    pub service_tier: LlmServiceTier,
}

impl Default for LlmProtocolConfig {
    fn default() -> Self {
        Self {
            format: LlmRequestFormat::ChatCompletions,
            messages_thinking: MessagesThinking::Adaptive,
            max_tokens: 8192,
            thinking_budget: 1024,
            service_tier: LlmServiceTier::Off,
        }
    }
}

impl LlmProtocolConfig {
    pub fn validate_headers(
        &self,
        headers: &std::collections::HashMap<String, String>,
    ) -> Result<(), BackendError> {
        if self.format == LlmRequestFormat::Messages
            && headers.keys().any(|name| {
                name.eq_ignore_ascii_case("x-api-key")
                    || name.eq_ignore_ascii_case("anthropic-version")
            })
        {
            return Err(config_error("llmProtocolHeaderConflict"));
        }
        Ok(())
    }

    pub async fn load(
        store: &dyn CredentialStore,
        channel: &str,
        provider: &str,
    ) -> Result<Self, BackendError> {
        let mut config = Self {
            format: LlmRequestFormat::default_for(provider),
            ..Self::default()
        };
        if !LlmRequestFormat::selectable(provider) {
            return Ok(config);
        }
        for account in CONFIG_ACCOUNTS {
            let key =
                CredentialKey::new(CredentialNamespace::Llm, Some(channel.to_string()), account)?;
            if let Some(value) = store.read(key).await? {
                config.apply(account, value.expose_secret())?;
            }
        }
        config.validate()?;
        Ok(config)
    }

    pub fn apply(&mut self, account: &str, value: &str) -> Result<(), BackendError> {
        let value = value.trim();
        if value.is_empty() {
            return Ok(());
        }
        match account {
            REQUEST_FORMAT_ACCOUNT => self.format = LlmRequestFormat::parse(value)?,
            MESSAGES_THINKING_ACCOUNT => {
                self.messages_thinking = match value {
                    "adaptive" => MessagesThinking::Adaptive,
                    "budget" => MessagesThinking::Budget,
                    _ => return Err(config_error("llmThinkingModeInvalid")),
                }
            }
            MAX_TOKENS_ACCOUNT => self.max_tokens = positive_tokens(value)?,
            THINKING_BUDGET_ACCOUNT => {
                self.thinking_budget = positive_tokens(value)?;
                if self.thinking_budget < 1024 {
                    return Err(config_error("llmThinkingBudgetInvalid"));
                }
            }
            SERVICE_TIER_ACCOUNT => {
                self.service_tier = match value {
                    "fast" => LlmServiceTier::Fast,
                    _ => return Err(config_error("llmServiceTierInvalid")),
                }
            }
            _ => return Err(config_error("llmRequestFormatInvalid")),
        }
        Ok(())
    }

    pub fn validate(&self) -> Result<(), BackendError> {
        if self.format == LlmRequestFormat::Messages
            && (self.max_tokens == 0
                || self.messages_thinking == MessagesThinking::Budget
                    && (self.thinking_budget < 1024 || self.thinking_budget >= self.max_tokens))
        {
            return Err(config_error("llmThinkingBudgetInvalid"));
        }
        Ok(())
    }

    /// Ark accepts Fast on every format. Official OpenAI accepts it only on
    /// Chat Completions and Responses; Messages and every other provider omit it.
    pub(crate) fn apply_service_tier(&self, provider_id: &str, body: &mut Value) {
        if self.service_tier != LlmServiceTier::Fast {
            return;
        }
        if self.format.supports_fast_tier(provider_id.trim()) {
            body["service_tier"] = json!("fast");
        }
    }
}

/// Last non-empty tier from an SSE object: top-level `service_tier`, else `response.service_tier`.
pub(crate) fn observed_response_service_tier(value: &Value) -> Option<&str> {
    non_empty_tier(value.get("service_tier")).or_else(|| {
        non_empty_tier(
            value
                .get("response")
                .and_then(|response| response.get("service_tier")),
        )
    })
}

fn non_empty_tier(value: Option<&Value>) -> Option<&str> {
    value
        .and_then(Value::as_str)
        .filter(|tier| !tier.is_empty())
}

fn positive_tokens(value: &str) -> Result<u32, BackendError> {
    value
        .parse::<u32>()
        .ok()
        .filter(|value| *value > 0)
        .ok_or_else(|| config_error("llmTokenLimitInvalid"))
}

fn config_error(message: &str) -> BackendError {
    BackendError::new(BackendErrorCode::InvalidArgument, message)
}

pub(crate) fn request_body(
    config: &OpenAICompatibleConfig,
    stream: bool,
    messages: Vec<Value>,
) -> Value {
    if config.provider_id == crate::siwc::PROVIDER_ID {
        return crate::siwc::inference::request_body(&config.model, messages);
    }
    let messages_thinking_enabled = config.protocol.format == LlmRequestFormat::Messages
        && config
            .reasoning_effort
            .as_deref()
            .map_or(config.thinking_enabled, |effort| effort != "none");
    let mut body = match config.protocol.format {
        LlmRequestFormat::ChatCompletions => {
            unreachable!("Chat Completions retains its provider rules")
        }
        LlmRequestFormat::Responses => {
            let mut body =
                json!({"model": config.model, "stream": stream, "store": false, "input": messages});
            if let Some(max_tokens) = config.max_tokens_override {
                body["max_output_tokens"] = json!(max_tokens);
            }
            let model = config
                .model
                .trim()
                .strip_prefix("openai/")
                .unwrap_or(config.model.trim())
                .to_ascii_lowercase();
            if !(model.starts_with("gpt-4")
                || model.starts_with("gpt-3.5")
                || model.starts_with("chatgpt-4"))
            {
                let effort = if crate::polish::openai_model_is_gpt5_pro(&model) {
                    Some("high")
                } else {
                    config.reasoning_effort.as_deref().or({
                        if config.thinking_enabled {
                            Some("medium")
                        } else {
                            Some("low")
                        }
                    })
                };
                if !matches!(effort, Some("none")) {
                    if let Some(effort) = effort {
                        body["reasoning"] = json!({"effort": effort});
                    }
                }
            }
            body
        }
        LlmRequestFormat::Messages => {
            let mut system = Vec::new();
            let mut turns = Vec::new();
            for message in messages {
                if matches!(message["role"].as_str(), Some("system" | "developer")) {
                    if let Some(text) = message["content"].as_str() {
                        system.push(text.to_string());
                    }
                } else {
                    turns.push(message);
                }
            }
            let max_tokens = config.max_tokens_override.filter(|max_tokens| {
                let conflicts_with_thinking_budget = messages_thinking_enabled
                    && config.protocol.messages_thinking == MessagesThinking::Budget
                    && config.protocol.thinking_budget >= *max_tokens;
                if conflicts_with_thinking_budget {
                    log::debug!(
                        "[llm] omitting strategy maxTokens={} because it is not greater than the configured Messages thinking budget",
                        max_tokens
                    );
                }
                !conflicts_with_thinking_budget
            });
            let mut body = json!({"model": config.model, "stream": stream, "messages": turns, "max_tokens": max_tokens.unwrap_or(config.protocol.max_tokens)});
            if !system.is_empty() {
                body["system"] = json!(system.join("\n\n"));
            }
            if messages_thinking_enabled {
                body["thinking"] =
                    if config.protocol.messages_thinking == MessagesThinking::Adaptive {
                        json!({"type": "adaptive"})
                    } else {
                        json!({"type": "enabled", "budget_tokens": config.protocol.thinking_budget})
                    };
            }
            body
        }
    };
    let official_openai_reasoning_model_without_reasoning = config.protocol.format
        == LlmRequestFormat::Responses
        && config.provider_id.trim() == "openai"
        && crate::polish::openai_model_uses_max_completion_tokens(&config.model)
        && body.get("reasoning").is_none();
    if body.get("reasoning").is_none()
        && !messages_thinking_enabled
        && !official_openai_reasoning_model_without_reasoning
    {
        if let Some(temperature) = config.temperature {
            body["temperature"] = crate::polish::temperature_json(temperature);
        }
    }
    config
        .protocol
        .apply_service_tier(&config.provider_id, &mut body);
    body
}

pub(crate) const LLM_REASONING_NO_TEXT_ERROR: &str = "llmReasoningNoText";

pub(crate) fn reasoning_no_text_error() -> LLMError {
    response_error(LLM_REASONING_NO_TEXT_ERROR)
}

pub(crate) fn json_has_reasoning_tokens(value: &Value) -> bool {
    crate::usage_ledger::ReportedTokens::from_response(value)
        .and_then(|tokens| tokens.reasoning)
        .is_some_and(|count| count > 0)
}

pub(crate) fn json_value_has_reasoning_content(value: &Value) -> bool {
    ["reasoning_content", "reasoning"].iter().any(|key| {
        value
            .get(*key)
            .and_then(Value::as_str)
            .is_some_and(|text| !text.trim().is_empty())
    }) || value
        .get("reasoning_details")
        .and_then(Value::as_array)
        .is_some_and(|items| !items.is_empty())
}

pub(crate) fn inline_thinking_only(raw: &str) -> bool {
    if raw.trim().is_empty() {
        return false;
    }
    let has_think_tag = raw
        .as_bytes()
        .windows("<think".len())
        .any(|window| window.eq_ignore_ascii_case(b"<think"));
    has_think_tag
        && crate::output_cleaning::clean_polish_output(raw)
            .trim()
            .is_empty()
}

pub(crate) fn ensure_non_reasoning_empty(raw: &str, has_reasoning: bool) -> Result<(), LLMError> {
    if crate::output_cleaning::clean_polish_output(raw)
        .trim()
        .is_empty()
        && (has_reasoning || inline_thinking_only(raw))
    {
        return Err(reasoning_no_text_error());
    }
    Ok(())
}

pub(crate) fn output_items_have_reasoning(items: &Value) -> bool {
    items.as_array().is_some_and(|items| {
        items
            .iter()
            .any(|item| item["type"].as_str() == Some("reasoning"))
    })
}

pub(crate) fn responses_event_is_reasoning(kind: &str, value: &Value) -> bool {
    matches!(
        kind,
        "response.reasoning_summary_text.delta"
            | "response.reasoning_summary_text.done"
            | "response.reasoning_text.delta"
            | "response.reasoning_text.done"
            | "response.reasoning_summary_part.added"
            | "response.reasoning_summary_part.done"
    ) || (matches!(
        kind,
        "response.output_item.added" | "response.output_item.done"
    ) && value["item"]["type"].as_str() == Some("reasoning"))
}

fn output_items_have_text(items: &Value) -> bool {
    let mut output = String::new();
    if let Some(items) = items.as_array() {
        for item in items {
            if item["type"] == "message"
                && item["role"].as_str().is_none_or(|role| role == "assistant")
            {
                append_blocks(&mut output, &item["content"], "output_text");
            }
        }
    }
    !crate::output_cleaning::clean_polish_output(&output)
        .trim()
        .is_empty()
}

fn looks_like_json(data: &str) -> bool {
    data.trim_start().starts_with(['{', '['])
}

fn is_comment_only_sse(event: &str) -> bool {
    event
        .lines()
        .all(|line| line.trim().is_empty() || line.starts_with(':'))
}

fn content_blocks_have_reasoning(blocks: &Value) -> bool {
    blocks.as_array().is_some_and(|blocks| {
        blocks.iter().any(|block| {
            matches!(
                block["type"].as_str(),
                Some("thinking" | "redacted_thinking")
            )
        })
    })
}

fn response_error(message: &str) -> LLMError {
    LLMError::ParseError(message.to_string())
}

fn check_stop_reason(value: &Value) -> Result<bool, LLMError> {
    if let Some(reason) = value.as_str() {
        if !matches!(reason, "end_turn" | "stop_sequence") {
            return Err(response_error("llmResponseIncomplete"));
        }
        return Ok(true);
    }
    Ok(false)
}

#[cfg(test)]
pub(crate) fn extract_text(format: LlmRequestFormat, text: &str) -> Result<String, LLMError> {
    let extracted = extract_text_raw(format, text)?;
    Ok(crate::polish::clean_polish_output(&extracted))
}

pub(crate) fn extract_text_raw(format: LlmRequestFormat, text: &str) -> Result<String, LLMError> {
    if format == LlmRequestFormat::ChatCompletions {
        return crate::polish::extract_assistant_content_raw(text, false);
    }
    let value: Value =
        serde_json::from_str(text).map_err(|_| response_error("invalid LLM JSON"))?;
    if !value["error"].is_null() {
        return Err(response_error("llmStreamError"));
    }
    let mut output = String::new();
    match format {
        LlmRequestFormat::Responses => {
            let has_reasoning =
                json_has_reasoning_tokens(&value) || output_items_have_reasoning(&value["output"]);
            if let Some(items) = value["output"].as_array() {
                for item in items {
                    if item["type"] == "message" && item["role"] == "assistant" {
                        append_blocks(&mut output, &item["content"], "output_text");
                    }
                }
            }
            if value["status"] != "completed" {
                if value["status"] == "incomplete"
                    && has_reasoning
                    && crate::output_cleaning::clean_polish_output(&output)
                        .trim()
                        .is_empty()
                {
                    return Err(reasoning_no_text_error());
                }
                return Err(response_error("llmResponseIncomplete"));
            }
            ensure_non_reasoning_empty(&output, has_reasoning)?;
        }
        LlmRequestFormat::Messages => {
            let has_reasoning = json_has_reasoning_tokens(&value)
                || content_blocks_have_reasoning(&value["content"]);
            append_blocks(&mut output, &value["content"], "text");
            if value["stop_reason"].as_str() == Some("max_tokens")
                && has_reasoning
                && crate::output_cleaning::clean_polish_output(&output)
                    .trim()
                    .is_empty()
            {
                return Err(reasoning_no_text_error());
            }
            if !check_stop_reason(&value["stop_reason"])? {
                return Err(response_error("llmResponseIncomplete"));
            }
            ensure_non_reasoning_empty(&output, has_reasoning)?;
        }
        LlmRequestFormat::ChatCompletions => unreachable!(),
    }
    if output.is_empty() {
        return Err(response_error("empty LLM response"));
    }
    Ok(output)
}

fn append_blocks(output: &mut String, blocks: &Value, kind: &str) {
    if let Some(blocks) = blocks.as_array() {
        for block in blocks {
            if block["type"] == kind {
                if let Some(text) = block["text"].as_str() {
                    output.push_str(text);
                }
            }
        }
    }
}

pub(crate) enum StreamEvent {
    Text(String),
    Thinking,
    Done,
    Ignore,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum ChatFinishReason {
    Stop,
    Length,
    Other,
}

/// Shared SSE framing; incomplete UTF-8 bytes are preserved — decoding per HTTP chunk would be lossy.
pub(crate) struct TextEventStream {
    format: LlmRequestFormat,
    buffer: String,
    pending: Vec<u8>,
    messages_complete: bool,
    require_complete: bool,
    ask: bool,
    ask_gemini: bool,
    ask_stop: bool,
    pub done: bool,
    eof: bool,
    chat_finish_reason: Option<ChatFinishReason>,
    siwc: bool,
    request_id: Option<String>,
    /// Last non-empty `service_tier` seen on a parsed SSE object.
    pub(crate) response_service_tier: Option<String>,
    reported_tokens: crate::usage_ledger::ReportedTokens,
    saw_reasoning: bool,
    saw_text: bool,
}

impl TextEventStream {
    pub fn new(format: LlmRequestFormat) -> Self {
        Self {
            format,
            buffer: String::new(),
            pending: Vec::new(),
            messages_complete: false,
            require_complete: false,
            ask: false,
            ask_gemini: false,
            ask_stop: false,
            done: false,
            eof: false,
            chat_finish_reason: None,
            siwc: false,
            request_id: None,
            response_service_tier: None,
            reported_tokens: crate::usage_ledger::ReportedTokens::default(),
            saw_reasoning: false,
            saw_text: false,
        }
    }

    pub(crate) fn saw_reasoning(&self) -> bool {
        self.saw_reasoning
            || self
                .reported_tokens
                .reasoning
                .is_some_and(|count| count > 0)
    }

    pub(crate) fn has_abnormal_finish(&self) -> bool {
        matches!(
            self.chat_finish_reason,
            Some(ChatFinishReason::Length | ChatFinishReason::Other)
        )
    }

    pub(crate) fn chat_finish_reason_label(&self) -> Option<&'static str> {
        match self.chat_finish_reason {
            Some(ChatFinishReason::Stop) => Some("stop"),
            Some(ChatFinishReason::Length) => Some("length"),
            Some(ChatFinishReason::Other) => Some("other"),
            None => None,
        }
    }

    pub(crate) fn require_complete(mut self, required: bool) -> Self {
        self.require_complete = required;
        self
    }

    pub(crate) fn for_siwc(mut self, request_id: Option<String>) -> Self {
        self.siwc = true;
        self.request_id = request_id;
        self
    }

    pub(crate) fn for_ask(mut self, gemini: bool) -> Self {
        self.ask = true;
        self.ask_gemini = gemini;
        self
    }

    pub fn push(&mut self, chunk: &[u8]) -> Result<(), LLMError> {
        self.eof = false;
        crate::polish::append_utf8_sse_chunk(&mut self.buffer, &mut self.pending, chunk)
    }

    pub(crate) fn finish_input(&mut self) -> Result<(), LLMError> {
        crate::polish::finish_utf8_sse_chunks(&mut self.buffer, &mut self.pending)?;
        self.eof = true;
        Ok(())
    }

    pub fn reported_tokens(&self) -> crate::usage_ledger::ReportedTokens {
        self.reported_tokens
    }

    pub fn next(&mut self) -> Result<Option<StreamEvent>, LLMError> {
        self.next_with_observer(|_, _| Ok(false))
    }

    pub(crate) fn next_with_observer(
        &mut self,
        mut observe: impl FnMut(&Value, &str) -> Result<bool, LLMError>,
    ) -> Result<Option<StreamEvent>, LLMError> {
        if self.done {
            return Ok(None);
        }
        let (event, from_eof) = if let Some(end) = self.buffer.find("\n\n") {
            let event = self.buffer[..end].to_string();
            self.buffer.drain(..end + 2);
            (event, false)
        } else if self.eof && (!self.ask || self.ask_gemini) && !self.buffer.trim().is_empty() {
            (std::mem::take(&mut self.buffer), true)
        } else {
            return Ok(None);
        };
        let data = event
            .lines()
            .filter_map(|line| line.strip_prefix("data:").map(str::trim_start))
            .collect::<Vec<_>>()
            .join("\n");
        if data.is_empty() {
            if from_eof && !is_comment_only_sse(&event) {
                return Err(response_error("llmResponseIncomplete"));
            }
            return Ok(Some(StreamEvent::Ignore));
        }
        if (!self.ask_gemini || self.ask_stop)
            && self.format == LlmRequestFormat::ChatCompletions
            && data.trim() == "[DONE]"
        {
            if self.ask && !self.ask_stop {
                return Err(response_error("llmResponseIncomplete"));
            }
            self.done = true;
            return Ok(Some(StreamEvent::Done));
        }
        let value: Value = match serde_json::from_str(&data) {
            Ok(value) => value,
            Err(_) if from_eof => return Err(response_error("llmResponseIncomplete")),
            Err(_)
                if !self.ask
                    && self.format == LlmRequestFormat::ChatCompletions
                    && !self.require_complete
                    && !looks_like_json(&data) =>
            {
                return Ok(Some(StreamEvent::Ignore));
            }
            Err(_)
                if !self.ask
                    && self.format == LlmRequestFormat::ChatCompletions
                    && !self.require_complete =>
            {
                return Err(response_error("llmResponseIncomplete"));
            }
            Err(_) => return Err(response_error("invalid LLM SSE JSON")),
        };
        if let Some(tier) = observed_response_service_tier(&value) {
            self.response_service_tier = Some(tier.to_string());
        }
        if let Some(reported) = crate::usage_ledger::ReportedTokens::from_response(&value) {
            self.reported_tokens.merge_report(reported);
        }
        let kind = value["type"]
            .as_str()
            .or_else(|| {
                event
                    .lines()
                    .find_map(|line| line.strip_prefix("event:").map(str::trim))
            })
            .unwrap_or("");
        if self.siwc && (kind == "error" || kind == "response.failed" || !value["error"].is_null())
        {
            let body = if kind == "response.failed" {
                &value["response"]
            } else {
                &value
            };
            return Err(LLMError::Siwc(crate::siwc::response_error(
                200,
                body,
                self.request_id.as_deref(),
            )));
        }
        if kind == "error" || !value["error"].is_null() {
            return Err(response_error("llmStreamError"));
        }
        if self.ask_gemini && self.ask_stop && !value["candidates"][0].is_null() {
            return Err(response_error("llmResponseIncomplete"));
        }
        if observe(&value, kind)? {
            self.ask_stop = true;
            if self.format == LlmRequestFormat::Messages {
                self.messages_complete = true;
            }
            return Ok(Some(StreamEvent::Ignore));
        }
        if self.ask_gemini {
            return self.next_ask_gemini(&value).map(Some);
        }
        let mut thinking = false;
        let mut annotated_text = None;
        if self.format == LlmRequestFormat::ChatCompletions {
            let choice = &value["choices"][0];
            if json_value_has_reasoning_content(&choice["delta"]) {
                self.saw_reasoning = true;
                thinking = true;
            }
            let finish_reason = choice["finish_reason"].as_str();
            if finish_reason == Some("content_filter") {
                return Err(response_error("llmContentFiltered"));
            }
            if self.ask {
                if let Some(reason) = finish_reason {
                    if reason != "stop" {
                        return Err(response_error("llmResponseIncomplete"));
                    }
                    self.ask_stop = true;
                }
            } else {
                if let Some(reason) = finish_reason.filter(|reason| !reason.is_empty()) {
                    let mapped = match reason {
                        "stop" => ChatFinishReason::Stop,
                        "length" => ChatFinishReason::Length,
                        _ => ChatFinishReason::Other,
                    };
                    if !self.has_abnormal_finish() {
                        self.chat_finish_reason = Some(mapped);
                    }
                }
                if let Some(annotations) = choice["delta"]["annotations"].as_array() {
                    let mut urls = std::collections::BTreeSet::new();
                    for annotation in annotations {
                        if let Some(raw) = annotation["url_citation"]["url"].as_str() {
                            if let Ok(url) = url::Url::parse(raw) {
                                if matches!(url.scheme(), "https" | "http") {
                                    urls.insert(
                                        url.to_string()
                                            .replace(')', "%29")
                                            .replace('(', "%28")
                                            .replace('>', "%3E")
                                            .replace('<', "%3C"),
                                    );
                                }
                            }
                        }
                    }
                    if !urls.is_empty() {
                        let mut text = choice["delta"]["content"]
                            .as_str()
                            .unwrap_or("")
                            .to_string();
                        text.push_str("\n\n");
                        for (i, url) in urls.iter().enumerate() {
                            text.push_str(&format!("[{}](<{}>) ", i + 1, url));
                        }
                        annotated_text = Some(text);
                    }
                }
            }
        }
        let text = if let Some(text) = annotated_text {
            Some(text)
        } else {
            match self.format {
                LlmRequestFormat::ChatCompletions => value["choices"][0]["delta"]["content"]
                    .as_str()
                    .map(str::to_string),
                LlmRequestFormat::Responses => match kind {
                    "response.output_text.delta" => value["delta"].as_str(),
                    "response.completed" => {
                        if output_items_have_reasoning(&value["response"]["output"]) {
                            self.saw_reasoning = true;
                        }
                        if value["response"]["status"]
                            .as_str()
                            .is_some_and(|s| s != "completed")
                        {
                            if !self.ask
                                && !self.saw_text
                                && !output_items_have_text(&value["response"]["output"])
                                && self.saw_reasoning()
                            {
                                return Err(reasoning_no_text_error());
                            }
                            return Err(response_error("llmResponseIncomplete"));
                        }
                        self.done = true;
                        None
                    }
                    "response.failed" | "response.incomplete" => {
                        if output_items_have_reasoning(&value["response"]["output"]) {
                            self.saw_reasoning = true;
                        }
                        if self.siwc {
                            return Err(LLMError::Siwc(crate::siwc::error("response_incomplete")));
                        }
                        if kind == "response.incomplete"
                            && !self.ask
                            && !self.saw_text
                            && !output_items_have_text(&value["response"]["output"])
                            && self.saw_reasoning()
                        {
                            return Err(reasoning_no_text_error());
                        }
                        return Err(response_error("llmResponseIncomplete"));
                    }
                    kind if responses_event_is_reasoning(kind, &value) => {
                        self.saw_reasoning = true;
                        thinking = true;
                        None
                    }
                    _ => None,
                }
                .map(str::to_string),
                LlmRequestFormat::Messages => match kind {
                    "content_block_start" if value["content_block"]["type"] == "text" => {
                        value["content_block"]["text"].as_str()
                    }
                    "content_block_start"
                        if matches!(
                            value["content_block"]["type"].as_str(),
                            Some("thinking" | "redacted_thinking")
                        ) =>
                    {
                        self.saw_reasoning = true;
                        thinking = true;
                        None
                    }
                    "content_block_delta" if value["delta"]["type"] == "text_delta" => {
                        value["delta"]["text"].as_str()
                    }
                    "content_block_delta"
                        if matches!(
                            value["delta"]["type"].as_str(),
                            Some("thinking_delta" | "signature_delta")
                        ) =>
                    {
                        self.saw_reasoning = true;
                        thinking = true;
                        None
                    }
                    "message_delta" => {
                        if value["delta"]["stop_reason"].as_str() == Some("max_tokens")
                            && !self.ask
                            && !self.saw_text
                            && self.saw_reasoning()
                        {
                            return Err(reasoning_no_text_error());
                        }
                        if check_stop_reason(&value["delta"]["stop_reason"])? {
                            self.messages_complete = true;
                        }
                        None
                    }
                    "message_stop" => {
                        if !self.messages_complete {
                            return Err(response_error("llmResponseIncomplete"));
                        }
                        self.done = true;
                        None
                    }
                    _ => None,
                }
                .map(str::to_string),
            }
        };
        if from_eof {
            let eof_allowed = match self.format {
                LlmRequestFormat::ChatCompletions => self.done || self.chat_finish_reason.is_some(),
                LlmRequestFormat::Responses | LlmRequestFormat::Messages => self.done,
            };
            if !eof_allowed {
                return Err(response_error("llmResponseIncomplete"));
            }
        }
        Ok(Some(
            if let Some(text) = text.filter(|text| !text.is_empty()) {
                self.saw_text |= !text.trim().is_empty();
                StreamEvent::Text(text)
            } else if self.done {
                StreamEvent::Done
            } else if thinking && self.ask {
                StreamEvent::Thinking
            } else {
                StreamEvent::Ignore
            },
        ))
    }

    pub fn finish(&mut self) -> Result<(), LLMError> {
        self.finish_inner(None)
    }

    pub(crate) fn finish_with_text(&mut self, full_text: &str) -> Result<(), LLMError> {
        self.finish_inner(Some(full_text))
    }

    fn finish_inner(&mut self, full_text: Option<&str>) -> Result<(), LLMError> {
        if self.ask {
            if self.done {
                return Ok(());
            }
            crate::polish::finish_utf8_sse_chunks(&mut self.buffer, &mut self.pending)?;
            let completed = if self.ask_gemini {
                self.ask_stop
            } else {
                self.done
            };
            if !completed || !self.buffer.trim().is_empty() {
                return Err(response_error("llmResponseIncomplete"));
            }
            return Ok(());
        }
        if !self.done {
            self.finish_input()?;
            while !self.done {
                let Some(event) = self.next()? else {
                    break;
                };
                if matches!(event, StreamEvent::Text(_)) {
                    if self.format == LlmRequestFormat::ChatCompletions
                        && self.has_abnormal_finish()
                    {
                        continue;
                    }
                    return Err(response_error("llmResponseIncomplete"));
                }
            }
        }
        match self.format {
            LlmRequestFormat::ChatCompletions => {
                let has_visible_text = full_text.map_or(self.saw_text, |text| {
                    !crate::output_cleaning::clean_polish_output(text)
                        .trim()
                        .is_empty()
                });
                let has_reasoning =
                    self.saw_reasoning() || full_text.is_some_and(inline_thinking_only);
                match self.chat_finish_reason {
                    Some(ChatFinishReason::Length) => {
                        if !has_visible_text && has_reasoning {
                            return Err(reasoning_no_text_error());
                        }
                        return Err(response_error("llmResponseIncomplete"));
                    }
                    Some(ChatFinishReason::Other) => {
                        return Err(response_error("llmResponseIncomplete"));
                    }
                    Some(ChatFinishReason::Stop) => {}
                    None if self.done && !self.require_complete => {}
                    None => return Err(response_error("llmResponseIncomplete")),
                }
                if let Some(text) = full_text {
                    ensure_non_reasoning_empty(text, self.saw_reasoning())?;
                } else if !has_visible_text && has_reasoning {
                    return Err(reasoning_no_text_error());
                }
            }
            LlmRequestFormat::Responses | LlmRequestFormat::Messages => {
                if !self.done {
                    return Err(response_error("llmResponseIncomplete"));
                }
                if let Some(text) = full_text {
                    ensure_non_reasoning_empty(text, self.saw_reasoning())?;
                } else if !self.saw_text && self.saw_reasoning() {
                    return Err(reasoning_no_text_error());
                }
            }
        }
        Ok(())
    }

    fn next_ask_gemini(&mut self, value: &Value) -> Result<StreamEvent, LLMError> {
        let candidate = &value["candidates"][0];
        if let Some(reason) = candidate["finishReason"].as_str() {
            if reason != "STOP" {
                return Err(response_error("llmResponseIncomplete"));
            }
            self.ask_stop = true;
        }
        if value["promptFeedback"]["blockReason"].as_str().is_some() {
            return Err(response_error("llmContentFiltered"));
        }
        // STOP ends candidate content. A provider can still send a separate
        // usageMetadata event, even if the prompt count was reported earlier.
        // Drain through the HTTP body boundary or an explicit [DONE].
        self.done = self.ask_stop && self.eof;
        let mut text = String::new();
        let mut thinking = false;
        if let Some(parts) = candidate["content"]["parts"].as_array() {
            for part in parts {
                if part["thought"] == true {
                    self.saw_reasoning = true;
                    thinking = true;
                } else if let Some(delta) = part["text"].as_str() {
                    text.push_str(delta);
                }
            }
        }
        if !text.is_empty() {
            Ok(StreamEvent::Text(text))
        } else if thinking {
            Ok(StreamEvent::Thinking)
        } else if self.done {
            Ok(StreamEvent::Done)
        } else {
            Ok(StreamEvent::Ignore)
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::credentials::{InMemoryCredentialStore, SecretValue};

    #[test]
    fn deepseek_final_chunk_citations_and_refusals() {
        let mut stream = TextEventStream::new(LlmRequestFormat::ChatCompletions);
        stream.push(b"data: {\"choices\":[{\"delta\":{\"annotations\":[{\"type\":\"url_citation\",\"url_citation\":{\"url\":\"https://example.com/weather\"}}]},\"finish_reason\":\"stop\"}]}\n\n").unwrap();
        assert!(
            matches!(stream.next().unwrap(), Some(StreamEvent::Text(text)) if text.contains("https://example.com/weather"))
        );
        let mut stream = TextEventStream::new(LlmRequestFormat::ChatCompletions);
        stream
            .push(b"data: {\"choices\":[{\"delta\":{},\"finish_reason\":\"content_filter\"}]}\n\n")
            .unwrap();
        assert!(stream.next().is_err());
    }

    #[test]
    fn streaming_usage_is_collected_without_discarding_text_or_guessing_counts() {
        let mut stream = TextEventStream::new(LlmRequestFormat::ChatCompletions);
        stream.push(b"data: {\"choices\":[{\"delta\":{\"content\":\"hello\"}}]}\n\ndata: {\"choices\":[],\"usage\":{\"prompt_tokens\":42,\"completion_tokens\":5}}\n\ndata: [DONE]\n\n").unwrap();
        let mut text = String::new();
        while let Some(event) = stream.next().unwrap() {
            if let StreamEvent::Text(delta) = event {
                text.push_str(&delta);
            }
        }
        assert_eq!(text, "hello");
        assert_eq!(stream.reported_tokens.input, Some(42));
        assert_eq!(stream.reported_tokens.output, Some(5));
        assert_eq!(stream.reported_tokens.cached_input, None);

        let mut no_usage = TextEventStream::new(LlmRequestFormat::ChatCompletions);
        no_usage.push(b"data: [DONE]\n\n").unwrap();
        assert!(matches!(no_usage.next().unwrap(), Some(StreamEvent::Done)));
        assert_eq!(
            no_usage.reported_tokens,
            crate::usage_ledger::ReportedTokens::default()
        );
    }

    #[tokio::test]
    async fn protocol_defaults_overrides_and_channels_are_independent() {
        let store = InMemoryCredentialStore::default();
        for (provider, expected) in [
            ("custom", LlmRequestFormat::ChatCompletions),
            ("custom_responses", LlmRequestFormat::Responses),
            ("custom_messages", LlmRequestFormat::Messages),
            ("deepseek", LlmRequestFormat::ChatCompletions),
        ] {
            assert_eq!(
                LlmProtocolConfig::load(&store, "a", provider)
                    .await
                    .unwrap()
                    .format,
                expected
            );
        }
        let key = CredentialKey::new(
            CredentialNamespace::Llm,
            Some("a".into()),
            REQUEST_FORMAT_ACCOUNT,
        )
        .unwrap();
        store
            .write(key.clone(), SecretValue::new("messages"))
            .await
            .unwrap();
        assert_eq!(
            LlmProtocolConfig::load(&store, "a", "openai")
                .await
                .unwrap()
                .format,
            LlmRequestFormat::Messages
        );
        assert_eq!(
            LlmProtocolConfig::load(&store, "b", "openai")
                .await
                .unwrap()
                .format,
            LlmRequestFormat::ChatCompletions
        );
        store.write(key, SecretValue::new("invalid")).await.unwrap();
        assert!(LlmProtocolConfig::load(&store, "a", "openai")
            .await
            .is_err());
    }

    #[tokio::test]
    async fn tokenhub_and_lmstudio_are_fixed_to_chat_completions() {
        let store = InMemoryCredentialStore::default();
        store
            .write(
                CredentialKey::new(
                    CredentialNamespace::Llm,
                    Some("tokenhub".into()),
                    REQUEST_FORMAT_ACCOUNT,
                )
                .unwrap(),
                SecretValue::new("messages"),
            )
            .await
            .unwrap();

        for provider in ["tencentTokenHub", "lmstudio"] {
            assert!(!LlmRequestFormat::selectable(provider));
            assert_eq!(
                LlmProtocolConfig::load(&store, "tokenhub", provider)
                    .await
                    .unwrap()
                    .format,
                LlmRequestFormat::ChatCompletions
            );
        }
    }

    #[test]
    fn urls_and_auth_follow_format_without_losing_gateway_paths() {
        for descriptor in crate::provider_rules::provider_descriptors(crate::ProviderKind::Llm) {
            if LlmRequestFormat::selectable(descriptor.provider_type.as_str()) {
                assert_eq!(descriptor.supported_request_formats, LlmRequestFormat::ALL);
                assert_eq!(
                    descriptor.default_request_format,
                    Some(LlmRequestFormat::default_for(
                        descriptor.provider_type.as_str()
                    ))
                );
            } else {
                assert!(descriptor.supported_request_formats.is_empty());
                assert!(descriptor.default_request_format.is_none());
            }
        }
        for format in LlmRequestFormat::ALL {
            let suffix = match format {
                LlmRequestFormat::ChatCompletions => "chat/completions",
                LlmRequestFormat::Responses => "responses",
                LlmRequestFormat::Messages => "messages",
            };
            for old in [
                "",
                "/chat/completions/",
                "/responses",
                "/messages/",
                "/models",
            ] {
                let base = format!("https://example.com/gateway/v1{old}?tenant=1#local");
                assert_eq!(
                    format.url(&base).unwrap(),
                    format!("https://example.com/gateway/v1/{suffix}?tenant=1#local")
                );
                assert_eq!(
                    endpoint_url(&base, "/models").unwrap(),
                    "https://example.com/gateway/v1/models?tenant=1#local"
                );
            }
            for plan in ["plan", "coding"] {
                for base in [format!("/api/{plan}"), format!("/api/{plan}/v3")] {
                    let prefix = if format == LlmRequestFormat::Messages {
                        format!("/api/{plan}")
                    } else {
                        format!("/api/{plan}/v3")
                    };
                    assert_eq!(
                        format
                            .url(&format!("https://ark.cn-beijing.volces.com{base}"))
                            .unwrap(),
                        format!("https://ark.cn-beijing.volces.com{prefix}/{suffix}")
                    );
                }
            }
            let headers = format.headers("test-key");
            if format == LlmRequestFormat::Messages {
                assert!(headers.contains(&("x-api-key".into(), "test-key".into())));
                assert!(!headers.iter().any(|(name, _)| name == "Authorization"));
            } else {
                assert_eq!(
                    headers,
                    vec![("Authorization".into(), "Bearer test-key".into())]
                );
            }
        }
        let headers =
            crate::provider_rules::parse_extra_headers(r#"{"X-API-Key":"override"}"#).unwrap();
        assert!(LlmProtocolConfig::default()
            .validate_headers(&headers)
            .is_ok());
        assert!(LlmProtocolConfig {
            format: LlmRequestFormat::Messages,
            ..Default::default()
        }
        .validate_headers(&headers)
        .is_err());
    }

    #[test]
    fn request_shapes_and_thinking_do_not_leak_between_protocols() {
        let messages = vec![
            json!({"role":"system","content":"rules"}),
            json!({"role":"user","content":"old"}),
            json!({"role":"assistant","content":"answer"}),
            json!({"role":"user","content":"new"}),
        ];
        let mut config = OpenAICompatibleConfig::new(
            "deepseek",
            "test",
            "https://example.com/v1",
            "key",
            "gateway-model",
        )
        .with_temperature(Some(0.5));
        config.protocol.format = LlmRequestFormat::Responses;
        for enabled in [false, true] {
            config.thinking_enabled = enabled;
            let body = request_body(&config, true, messages.clone());
            assert_eq!(body["input"], json!(messages));
            assert_eq!(body["store"], false);
            assert_eq!(
                body["reasoning"]["effort"],
                if enabled { "medium" } else { "low" }
            );
            for absent in [
                "messages",
                "thinking",
                "enable_thinking",
                "reasoning_effort",
                "temperature",
            ] {
                assert!(body.get(absent).is_none());
            }
        }
        config.model = "gpt-4o".into();
        let body = request_body(&config, false, messages.clone());
        assert!(body.get("reasoning").is_none());
        assert_eq!(body["temperature"], 0.5);
        config.model = "gpt-5-pro".into();
        assert_eq!(
            request_body(&config, false, messages.clone())["reasoning"]["effort"],
            "high"
        );
        config.protocol.format = LlmRequestFormat::Messages;
        for enabled in [false, true] {
            config.thinking_enabled = enabled;
            for mode in [MessagesThinking::Adaptive, MessagesThinking::Budget] {
                config.protocol.messages_thinking = mode;
                let body = request_body(&config, false, messages.clone());
                assert_eq!(body["system"], "rules");
                assert_eq!(body["messages"], json!(&messages[1..]));
                assert_eq!(body["max_tokens"], 8192);
                if enabled {
                    assert_eq!(
                        body["thinking"]["type"],
                        if mode == MessagesThinking::Adaptive {
                            "adaptive"
                        } else {
                            "enabled"
                        }
                    );
                } else {
                    assert!(body.get("thinking").is_none());
                }
                assert_eq!(body.get("temperature").is_none(), enabled);
                if enabled && mode == MessagesThinking::Budget {
                    assert_eq!(body["thinking"]["budget_tokens"], 1024);
                }
                for absent in ["input", "reasoning", "reasoning_effort", "enable_thinking"] {
                    assert!(body.get(absent).is_none());
                }
            }
        }
    }

    #[test]
    fn strategy_request_overrides_map_to_each_protocol() {
        let messages = vec![json!({"role":"user","content":"hello"})];
        let mut config = OpenAICompatibleConfig::new(
            "custom",
            "test",
            "https://example.com/v1",
            "key",
            "custom-model",
        )
        .with_max_tokens_override(Some(321))
        .with_temperature(Some(0.4));

        config.protocol.format = LlmRequestFormat::Responses;
        let responses = request_body(&config, true, messages.clone());
        assert_eq!(responses["max_output_tokens"], 321);
        assert_eq!(responses["reasoning"]["effort"], "low");
        assert!(responses.get("temperature").is_none());

        config.provider_id = "openai".into();
        config.model = "gpt-5-mini".into();
        config.reasoning_effort = Some("low".into());
        let responses = request_body(&config, true, messages.clone());
        assert_eq!(responses["max_output_tokens"], 321);
        assert_eq!(responses["reasoning"]["effort"], "low");

        config.reasoning_effort = Some("high".into());
        let responses = request_body(&config, true, messages.clone());
        assert_eq!(responses["reasoning"]["effort"], "high");

        config.model = "gpt-5-pro".into();
        config.reasoning_effort = Some("low".into());
        let responses = request_body(&config, true, messages.clone());
        assert_eq!(responses["reasoning"]["effort"], "high");

        config.model = "gpt-5-mini".into();
        config.reasoning_effort = Some("none".into());
        let responses = request_body(&config, true, messages.clone());
        assert!(responses.get("reasoning").is_none());
        assert!(responses.get("temperature").is_none());

        config.model = "gpt-5-pro".into();
        config.reasoning_effort = Some("none".into());
        let responses = request_body(&config, true, messages.clone());
        assert_eq!(responses["reasoning"]["effort"], "high");

        config.model = "gpt-5-mini".into();
        config.protocol.format = LlmRequestFormat::Messages;
        let messages_body = request_body(&config, false, messages);
        assert_eq!(messages_body["max_tokens"], 321);
        assert!(messages_body.get("reasoning_effort").is_none());

        config.reasoning_effort = None;
        config.thinking_enabled = true;
        config.protocol.messages_thinking = MessagesThinking::Budget;
        config.protocol.thinking_budget = 1024;
        let messages_body = request_body(
            &config,
            false,
            vec![json!({"role":"user","content":"hello"})],
        );
        assert_eq!(messages_body["max_tokens"], config.protocol.max_tokens);
        assert_eq!(messages_body["thinking"]["budget_tokens"], 1024);
    }

    #[test]
    fn strategy_reasoning_effort_controls_messages_thinking_and_token_budget() {
        for (configured_thinking, effort, thinking_enabled) in [
            (false, None, false),
            (true, None, true),
            (false, Some("none"), false),
            (true, Some("none"), false),
            (false, Some("low"), true),
            (true, Some("low"), true),
            (false, Some("medium"), true),
            (true, Some("medium"), true),
            (false, Some("high"), true),
            (true, Some("high"), true),
        ] {
            for mode in [MessagesThinking::Adaptive, MessagesThinking::Budget] {
                let mut config = OpenAICompatibleConfig::new(
                    "custom_messages",
                    "test",
                    "https://example.com/v1",
                    "key",
                    "claude-sonnet-4-5",
                )
                .with_thinking_enabled(configured_thinking)
                .with_reasoning_effort(effort.map(str::to_owned))
                .with_max_tokens_override(Some(400))
                .with_temperature(Some(0.4));
                config.protocol.format = LlmRequestFormat::Messages;
                config.protocol.messages_thinking = mode;
                let body = request_body(
                    &config,
                    false,
                    vec![json!({"role":"user","content":"hello"})],
                );

                assert_eq!(body.get("thinking").is_some(), thinking_enabled);
                assert_eq!(body.get("temperature").is_none(), thinking_enabled);
                if thinking_enabled && mode == MessagesThinking::Budget {
                    assert_eq!(body["thinking"]["budget_tokens"], 1024);
                    assert_eq!(body["max_tokens"], config.protocol.max_tokens);
                } else {
                    assert_eq!(body["max_tokens"], 400);
                }
                if thinking_enabled && mode == MessagesThinking::Adaptive {
                    assert_eq!(body["thinking"]["type"], "adaptive");
                }
                if !thinking_enabled {
                    assert_eq!(body["temperature"], 0.4);
                }
                assert_eq!(config.thinking_enabled, configured_thinking);
            }
        }
    }

    #[test]
    fn service_tier_is_validated_and_applied_only_to_ark_requests() {
        let mut protocol = LlmProtocolConfig::default();
        assert!(protocol.apply(SERVICE_TIER_ACCOUNT, "").is_ok());
        assert_eq!(protocol.service_tier, LlmServiceTier::Off);
        assert_eq!(
            protocol
                .apply(SERVICE_TIER_ACCOUNT, "invalid")
                .unwrap_err()
                .message,
            "llmServiceTierInvalid"
        );
        protocol.apply(SERVICE_TIER_ACCOUNT, "fast").unwrap();
        assert_eq!(protocol.service_tier, LlmServiceTier::Fast);

        let messages = vec![json!({"role":"user","content":"hi"})];
        for format in [LlmRequestFormat::Responses, LlmRequestFormat::Messages] {
            let mut config = OpenAICompatibleConfig::new(
                "ark",
                "test",
                "https://ark.cn-beijing.volces.com/api/v3",
                "key",
                "test-model",
            )
            .with_protocol(LlmProtocolConfig {
                format,
                service_tier: LlmServiceTier::Fast,
                ..Default::default()
            });
            let body = request_body(&config, false, messages.clone());
            assert_eq!(body["service_tier"], "fast");

            config.provider_id = "openai".into();
            let body = request_body(&config, false, messages.clone());
            if format == LlmRequestFormat::Responses {
                assert_eq!(body["service_tier"], "fast");
            } else {
                assert!(body.get("service_tier").is_none());
            }

            for provider in ["custom", "opencode", "openai-compatible"] {
                config.provider_id = provider.into();
                let body = request_body(&config, false, messages.clone());
                assert!(
                    body.get("service_tier").is_none(),
                    "{provider} {format:?} must not send service_tier"
                );
            }
        }

        let config = OpenAICompatibleConfig::new(
            "openai",
            "test",
            "https://api.openai.com/v1",
            "key",
            "gpt-5.4",
        )
        .with_protocol(LlmProtocolConfig {
            format: LlmRequestFormat::Responses,
            service_tier: LlmServiceTier::Off,
            ..Default::default()
        });
        assert!(request_body(&config, false, messages)
            .get("service_tier")
            .is_none());
    }

    #[tokio::test]
    async fn fast_service_tier_loads_and_unknown_tier_is_rejected() {
        let store = InMemoryCredentialStore::default();
        let key = CredentialKey::new(
            CredentialNamespace::Llm,
            Some("openai-channel".into()),
            SERVICE_TIER_ACCOUNT,
        )
        .unwrap();
        store
            .write(key.clone(), SecretValue::new("fast"))
            .await
            .unwrap();
        assert_eq!(
            LlmProtocolConfig::load(&store, "openai-channel", "openai")
                .await
                .unwrap()
                .service_tier,
            LlmServiceTier::Fast
        );
        store
            .write(key.clone(), SecretValue::new("turbo"))
            .await
            .unwrap();
        assert_eq!(
            LlmProtocolConfig::load(&store, "openai-channel", "openai")
                .await
                .unwrap_err()
                .message,
            "llmServiceTierInvalid"
        );
        store.write(key, SecretValue::new("")).await.unwrap();
        assert_eq!(
            LlmProtocolConfig::load(&store, "openai-channel", "openai")
                .await
                .unwrap()
                .service_tier,
            LlmServiceTier::Off
        );
    }

    #[test]
    fn budgets_are_validated_and_non_streaming_extracts_only_complete_text() {
        let mut config = LlmProtocolConfig {
            format: LlmRequestFormat::Messages,
            messages_thinking: MessagesThinking::Budget,
            ..Default::default()
        };
        for value in ["0", "-1", "1.5", "4294967296"] {
            assert!(config.apply(MAX_TOKENS_ACCOUNT, value).is_err());
        }
        assert!(config.apply(THINKING_BUDGET_ACCOUNT, "1023").is_err());
        config.apply(THINKING_BUDGET_ACCOUNT, "8192").unwrap();
        assert!(config.validate().is_err());
        config.apply(MAX_TOKENS_ACCOUNT, "10000").unwrap();
        config.validate().unwrap();
        for (format, body) in [
            (
                LlmRequestFormat::Responses,
                json!({"status":"completed", "output":[{"type":"reasoning","summary":"secret"},{"type":"message","role":"assistant","content":[{"type":"output_text","text":"你"},{"type":"output_text","text":"好"}]}]}),
            ),
            (
                LlmRequestFormat::Messages,
                json!({"stop_reason":"end_turn", "content":[{"type":"thinking","thinking":"secret"},{"type":"text","text":"你"},{"type":"text","text":"好"}]}),
            ),
        ] {
            assert_eq!(extract_text(format, &body.to_string()).unwrap(), "你好");
        }
        let chat_body = json!({
            "choices": [{
                "message": {"content": "<think>secret</think>\n正文"}
            }]
        });
        assert!(
            extract_text_raw(LlmRequestFormat::ChatCompletions, &chat_body.to_string())
                .unwrap()
                .contains("<think>")
        );
        assert_eq!(
            extract_text(LlmRequestFormat::ChatCompletions, &chat_body.to_string()).unwrap(),
            "正文"
        );
        assert!(extract_text(
            LlmRequestFormat::Responses,
            r#"{"status":"incomplete","output":[]}"#
        )
        .is_err());
        assert!(extract_text(
            LlmRequestFormat::Messages,
            r#"{"stop_reason":"max_tokens","content":[{"type":"text","text":"partial"}]}"#
        )
        .is_err());
    }

    #[test]
    fn chat_sse_preserves_utf8_and_done_with_lf_crlf_or_mixed_frames() {
        for (text_eol, done_eol) in [
            ("\n", "\n"),
            ("\r\n", "\r\n"),
            ("\n", "\r\n"),
            ("\r\n", "\n"),
        ] {
            let mut stream = TextEventStream::new(LlmRequestFormat::ChatCompletions);
            let text_event = format!("data: {{\"choices\":[{{\"delta\":{{\"content\":\"你\\r\\n🙂好\"}}}}]}}{text_eol}{text_eol}");
            let mut text = String::new();
            for byte in text_event.as_bytes() {
                stream.push(&[*byte]).unwrap();
                while let Some(event) = stream.next().unwrap() {
                    if let StreamEvent::Text(delta) = event {
                        text.push_str(&delta);
                    }
                }
            }
            assert_eq!(text, "你\r\n🙂好", "JSON escapes must remain user text");
            assert!(!stream.done);
            let done_event = format!("data: [DONE]{done_eol}{done_eol}");
            for byte in done_event.as_bytes() {
                stream.push(&[*byte]).unwrap();
                while let Some(event) = stream.next().unwrap() {
                    assert!(matches!(event, StreamEvent::Done));
                }
            }
            assert!(stream.done, "recognize the terminal marker before EOF");
            stream.finish().unwrap();
        }
    }

    #[test]
    fn chat_sse_appends_incremental_deltas_without_guessing_repetition() {
        let mut stream = TextEventStream::new(LlmRequestFormat::ChatCompletions);
        stream
            .push(
                "data: {\"choices\":[{\"delta\":{\"content\":\"非常\"}}]}\n\ndata: {\"choices\":[{\"delta\":{\"content\":\"非常重要\"}}]}\n\ndata: [DONE]\n\n"
                    .as_bytes(),
            )
            .unwrap();
        let mut text = String::new();
        while let Some(event) = stream.next().unwrap() {
            if let StreamEvent::Text(delta) = event {
                text.push_str(&delta);
            }
        }
        stream.finish().unwrap();
        assert_eq!(text, "非常非常重要");
    }

    #[test]
    fn sse_handles_every_byte_boundary_and_requires_successful_termination() {
        for (format, fixture) in [
            (LlmRequestFormat::Responses, "event: response.output_text.delta\r\ndata: {\"type\":\"response.output_text.delta\",\"delta\":\"你好🙂\"}\r\n\r\ndata: {\"type\":\"response.reasoning_summary_text.delta\",\"delta\":\"secret\"}\n\ndata: {\"type\":\"response.completed\",\"response\":{\"status\":\"completed\"}}\n\n"),
            (LlmRequestFormat::Messages, "data: {\"type\":\"content_block_delta\",\"delta\":{\"type\":\"text_delta\",\"text\":\"你好🙂\"}}\r\n\r\ndata: {\"type\":\"content_block_delta\",\"delta\":{\"type\":\"thinking_delta\",\"thinking\":\"secret\"}}\n\ndata: {\"type\":\"message_delta\",\"delta\":{\"stop_reason\":\"end_turn\"}}\n\ndata: {\"type\":\"message_stop\"}\n\n"),
        ] {
            for size in 1..=fixture.len() {
                let mut stream = TextEventStream::new(format);
                let mut text = String::new();
                for chunk in fixture.as_bytes().chunks(size) {
                    stream.push(chunk).unwrap();
                    while let Some(event) = stream.next().unwrap() {
                        if let StreamEvent::Text(delta) = event { text.push_str(&delta); }
                    }
                }
                stream.finish().unwrap();
                assert_eq!(text, "你好🙂");
            }
            assert!(TextEventStream::new(format).finish().is_err());
        }
        for (format, event) in [
            (LlmRequestFormat::Responses, r#"{"type":"response.failed"}"#),
            (
                LlmRequestFormat::Responses,
                r#"{"type":"response.incomplete"}"#,
            ),
            (
                LlmRequestFormat::Messages,
                r#"{"type":"message_delta","delta":{"stop_reason":"max_tokens"}}"#,
            ),
            (
                LlmRequestFormat::Messages,
                r#"{"type":"error","error":{"message":"secret"}}"#,
            ),
        ] {
            let mut stream = TextEventStream::new(format);
            stream
                .push(format!("data: {event}\n\n").as_bytes())
                .unwrap();
            let error = stream
                .next()
                .err()
                .expect("must reject unsuccessful streams");
            assert!(!error.to_string().contains("secret"));
        }

        let mut stream = TextEventStream::new(LlmRequestFormat::Messages);
        stream
            .push(
                b"data: {\"type\":\"content_block_delta\",\"delta\":{\"type\":\"text_delta\",\"text\":\"partial\"}}\n\ndata: {\"type\":\"message_stop\"}\n\n",
            )
            .unwrap();
        assert!(matches!(stream.next().unwrap(), Some(StreamEvent::Text(_))));
        let error = match stream.next() {
            Err(error) => error,
            Ok(_) => panic!("message_stop without stop_reason must fail"),
        };
        assert!(error.to_string().contains("llmResponseIncomplete"));
    }

    #[test]
    fn reasoning_exhausted_or_only_returns_actionable_error_without_leaking_reasoning() {
        let chat_exhausted = json!({
            "choices": [{"finish_reason": "length", "message": {"content": "", "reasoning_content": "secret"}}],
            "usage": {"completion_tokens": 20, "completion_tokens_details": {"reasoning_tokens": 20}}
        });
        assert_eq!(
            extract_text_raw(
                LlmRequestFormat::ChatCompletions,
                &chat_exhausted.to_string()
            )
            .unwrap_err()
            .to_string(),
            format!("parse error: {LLM_REASONING_NO_TEXT_ERROR}")
        );

        let responses_exhausted = json!({
            "status": "incomplete",
            "incomplete_details": {"reason": "max_output_tokens"},
            "output": [{"type": "reasoning", "summary": "secret"}],
            "usage": {"output_tokens": 32, "output_tokens_details": {"reasoning_tokens": 32}}
        });
        assert_eq!(
            extract_text_raw(
                LlmRequestFormat::Responses,
                &responses_exhausted.to_string()
            )
            .unwrap_err()
            .to_string(),
            format!("parse error: {LLM_REASONING_NO_TEXT_ERROR}")
        );

        let responses_only_reasoning = json!({
            "status": "completed",
            "output": [{"type": "reasoning", "summary": "secret"}]
        });
        assert_eq!(
            extract_text_raw(
                LlmRequestFormat::Responses,
                &responses_only_reasoning.to_string()
            )
            .unwrap_err()
            .to_string(),
            format!("parse error: {LLM_REASONING_NO_TEXT_ERROR}")
        );

        let messages_exhausted = json!({
            "stop_reason": "max_tokens",
            "content": [{"type": "thinking", "thinking": "secret"}]
        });
        assert_eq!(
            extract_text_raw(LlmRequestFormat::Messages, &messages_exhausted.to_string())
                .unwrap_err()
                .to_string(),
            format!("parse error: {LLM_REASONING_NO_TEXT_ERROR}")
        );

        let messages_only_reasoning = json!({
            "stop_reason": "end_turn",
            "content": [{"type": "redacted_thinking", "data": "secret"}]
        });
        assert_eq!(
            extract_text_raw(
                LlmRequestFormat::Messages,
                &messages_only_reasoning.to_string()
            )
            .unwrap_err()
            .to_string(),
            format!("parse error: {LLM_REASONING_NO_TEXT_ERROR}")
        );

        let mut stream = TextEventStream::new(LlmRequestFormat::ChatCompletions);
        stream
            .push(b"data: {\"choices\":[{\"delta\":{\"reasoning_content\":\"secret\"}}]}\n\ndata: {\"choices\":[{\"delta\":{},\"finish_reason\":\"length\"}],\"usage\":{\"completion_tokens_details\":{\"reasoning_tokens\":20}}}\n\ndata: [DONE]\n\n")
            .unwrap();
        assert!(matches!(stream.next().unwrap(), Some(StreamEvent::Ignore)));
        assert!(matches!(stream.next().unwrap(), Some(StreamEvent::Ignore)));
        assert!(matches!(stream.next().unwrap(), Some(StreamEvent::Done)));
        assert_eq!(
            stream.finish().unwrap_err().to_string(),
            format!("parse error: {LLM_REASONING_NO_TEXT_ERROR}")
        );

        let mut ask_stream = TextEventStream::new(LlmRequestFormat::ChatCompletions).for_ask(false);
        ask_stream
            .push(b"data: {\"choices\":[{\"delta\":{\"reasoning_content\":\"secret\"}}]}\n\ndata: {\"choices\":[{\"delta\":{},\"finish_reason\":\"length\"}]}\n\n")
            .unwrap();
        assert!(matches!(
            ask_stream.next().unwrap(),
            Some(StreamEvent::Thinking)
        ));
        assert!(ask_stream
            .next()
            .err()
            .unwrap()
            .to_string()
            .contains("llmResponseIncomplete"));

        let mut responses_stream = TextEventStream::new(LlmRequestFormat::Responses);
        responses_stream
            .push(b"data: {\"type\":\"response.reasoning_summary_text.delta\",\"delta\":\"secret\"}\n\ndata: {\"type\":\"response.incomplete\",\"response\":{\"status\":\"incomplete\"}}\n\n")
            .unwrap();
        assert!(matches!(
            responses_stream.next().unwrap(),
            Some(StreamEvent::Ignore)
        ));
        assert_eq!(
            responses_stream.next().err().unwrap().to_string(),
            format!("parse error: {LLM_REASONING_NO_TEXT_ERROR}")
        );

        let mut messages_stream = TextEventStream::new(LlmRequestFormat::Messages);
        messages_stream
            .push(b"data: {\"type\":\"content_block_start\",\"content_block\":{\"type\":\"thinking\"}}\n\ndata: {\"type\":\"message_delta\",\"delta\":{\"stop_reason\":\"max_tokens\"}}\n\n")
            .unwrap();
        assert!(matches!(
            messages_stream.next().unwrap(),
            Some(StreamEvent::Ignore)
        ));
        assert_eq!(
            messages_stream.next().err().unwrap().to_string(),
            format!("parse error: {LLM_REASONING_NO_TEXT_ERROR}")
        );
    }

    #[test]
    fn chat_length_merges_trailing_usage_and_preserves_same_frame_delta_classification() {
        let mut trailing_usage = TextEventStream::new(LlmRequestFormat::ChatCompletions);
        trailing_usage
            .push(b"data: {\"choices\":[{\"delta\":{},\"finish_reason\":\"length\"}]}\n\ndata: {\"choices\":[],\"usage\":{\"prompt_tokens\":10,\"completion_tokens\":20,\"completion_tokens_details\":{\"reasoning_tokens\":20}}}\n\ndata: [DONE]\n\n")
            .unwrap();
        assert!(matches!(
            trailing_usage.next().unwrap(),
            Some(StreamEvent::Ignore)
        ));
        assert!(trailing_usage.has_abnormal_finish());
        assert!(matches!(
            trailing_usage.next().unwrap(),
            Some(StreamEvent::Ignore)
        ));
        assert!(matches!(
            trailing_usage.next().unwrap(),
            Some(StreamEvent::Done)
        ));
        assert_eq!(trailing_usage.reported_tokens().reasoning, Some(20));
        assert_eq!(
            trailing_usage.finish_with_text("").unwrap_err().to_string(),
            format!("parse error: {LLM_REASONING_NO_TEXT_ERROR}")
        );

        let mut same_frame_text = TextEventStream::new(LlmRequestFormat::ChatCompletions);
        same_frame_text
            .push(b"data: {\"choices\":[{\"delta\":{\"reasoning_content\":\"secret\"}}]}\n\ndata: {\"choices\":[{\"delta\":{\"content\":\"partial\"},\"finish_reason\":\"length\"}]}\n\ndata: {\"choices\":[],\"usage\":{\"completion_tokens_details\":{\"reasoning_tokens\":20}}}\n\ndata: [DONE]\n\n")
            .unwrap();
        let mut collected = String::new();
        while let Some(event) = same_frame_text.next().unwrap() {
            if let StreamEvent::Text(delta) = event {
                assert!(same_frame_text.has_abnormal_finish());
                collected.push_str(&delta);
            }
        }
        assert_eq!(collected, "partial");
        assert_eq!(
            same_frame_text
                .finish_with_text(&collected)
                .unwrap_err()
                .to_string(),
            "parse error: llmResponseIncomplete"
        );

        let mut same_frame_inline_think = TextEventStream::new(LlmRequestFormat::ChatCompletions);
        same_frame_inline_think
            .push(b"data: {\"choices\":[{\"delta\":{\"content\":\"<think>secret</think>\"},\"finish_reason\":\"length\"}]}\n\ndata: [DONE]\n\n")
            .unwrap();
        let mut collected = String::new();
        while let Some(event) = same_frame_inline_think.next().unwrap() {
            if let StreamEvent::Text(delta) = event {
                collected.push_str(&delta);
            }
        }
        assert_eq!(
            same_frame_inline_think
                .finish_with_text(&collected)
                .unwrap_err()
                .to_string(),
            format!("parse error: {LLM_REASONING_NO_TEXT_ERROR}")
        );
    }

    #[test]
    fn sse_accepts_complete_eof_without_trailing_blank_line_and_rejects_truncation() {
        for (format, payload, expected_text) in [
            (
                LlmRequestFormat::ChatCompletions,
                "data: {\"choices\":[{\"delta\":{\"content\":\"hel\"}}]}\n\ndata: {\"choices\":[{\"delta\":{\"content\":\"lo\"},\"finish_reason\":\"stop\"}]}",
                "hello",
            ),
            (
                LlmRequestFormat::ChatCompletions,
                "data: {\"choices\":[{\"delta\":{\"content\":\"hello\"}}]}\n\ndata: [DONE]",
                "hello",
            ),
            (
                LlmRequestFormat::ChatCompletions,
                "data: {\"choices\":[{\"delta\":{\"content\":\"hello\"},\"finish_reason\":\"stop\"}]}\n\ndata: {\"choices\":[],\"usage\":{\"prompt_tokens\":10,\"completion_tokens\":2}}",
                "hello",
            ),
            (
                LlmRequestFormat::ChatCompletions,
                "data: {\"choices\":[{\"delta\":{\"content\":\"hello\"},\"finish_reason\":\"stop\"}]}\n\n: keep-alive",
                "hello",
            ),
            (
                LlmRequestFormat::Responses,
                "data: {\"type\":\"response.output_text.delta\",\"delta\":\"hello\"}\n\ndata: {\"type\":\"response.completed\",\"response\":{\"status\":\"completed\"}}",
                "hello",
            ),
            (
                LlmRequestFormat::Messages,
                "data: {\"type\":\"content_block_delta\",\"delta\":{\"type\":\"text_delta\",\"text\":\"hello\"}}\n\ndata: {\"type\":\"message_delta\",\"delta\":{\"stop_reason\":\"end_turn\"}}\n\ndata: {\"type\":\"message_stop\"}",
                "hello",
            ),
        ] {
            let mut stream = TextEventStream::new(format);
            stream.push(payload.as_bytes()).unwrap();
            let mut text = String::new();
            while let Some(event) = stream.next().unwrap() {
                if let StreamEvent::Text(delta) = event {
                    text.push_str(&delta);
                }
            }
            if !stream.done {
                stream.finish_input().unwrap();
                while let Some(event) = stream.next().unwrap() {
                    if let StreamEvent::Text(delta) = event {
                        text.push_str(&delta);
                    }
                }
            }
            stream.finish_with_text(&text).expect(payload);
            assert_eq!(text, expected_text, "{payload}");
        }

        for (format, payload) in [
            (
                LlmRequestFormat::ChatCompletions,
                "data: {\"choices\":[{\"delta\":{\"content\":\"truncated\"}}]}\n\n",
            ),
            (
                LlmRequestFormat::ChatCompletions,
                "data: {\"choices\":[{\"delta\":{\"content\":\"truncated\"}}]}",
            ),
            (
                LlmRequestFormat::ChatCompletions,
                "data: {\"choices\":[{\"delta\":{\"content\":\"ok\"},\"finish_reason\":\"stop\"}]}\n\ndata: {\"choices\":[],\"usage\":{\"prompt_tokens\":1",
            ),
            (
                LlmRequestFormat::ChatCompletions,
                "data: {\"choices\":[{\"delta\":{\"content\":\"ok\"},\"finish_reason\":\"stop\"}]}\n\ndata: [DO",
            ),
            (
                LlmRequestFormat::ChatCompletions,
                "data: {\"choices\":[{\"delta\":{\"content\":\"ok\"},\"finish_reason\":\"stop\"}]}\n\ndat",
            ),
            (
                LlmRequestFormat::ChatCompletions,
                "data: {\"choices\":[{\"delta\":{\"content\":\"ok\"},\"finish_reason\":\"stop\"}]}\n\ndata:",
            ),
            (
                LlmRequestFormat::ChatCompletions,
                "data: {\"choices\":[{\"delta\":{\"content\":\"ok\"}}]}\n\ndata: {\"choices\":[{\"delta\":\n\ndata: [DONE]\n\n",
            ),
            (
                LlmRequestFormat::ChatCompletions,
                "data: {\"choices\":[{\"delta\":{\"content\":\"ok\"}}]}\n\n: keep-alive",
            ),
            (
                LlmRequestFormat::ChatCompletions,
                "data: {\"choices\":[{\"delta\":{\"content\":\"partial\"},\"finish_reason\":\"length\"}]}",
            ),
            (
                LlmRequestFormat::ChatCompletions,
                "data: {\"choices\":[{\"delta\":{},\"finish_reason\":\"tool_calls\"}]}\n\ndata: [DONE]\n\n",
            ),
            (
                LlmRequestFormat::Responses,
                "data: {\"type\":\"response.output_text.delta\",\"delta\":\"partial\"}",
            ),
            (
                LlmRequestFormat::Messages,
                "data: {\"type\":\"content_block_delta\",\"delta\":{\"type\":\"text_delta\",\"text\":\"partial\"}}",
            ),
        ] {
            let mut stream = TextEventStream::new(format);
            let result = (|| -> Result<(), LLMError> {
                stream.push(payload.as_bytes())?;
                let mut text = String::new();
                while let Some(event) = stream.next()? {
                    if let StreamEvent::Text(delta) = event {
                        text.push_str(&delta);
                    }
                }
                if !stream.done {
                    stream.finish_input()?;
                    while let Some(event) = stream.next()? {
                        if let StreamEvent::Text(delta) = event {
                            text.push_str(&delta);
                        }
                    }
                }
                stream.finish_with_text(&text)
            })();
            let err = result.expect_err(&format!("must reject truncated/incomplete: {payload}"));
            assert_eq!(
                err.to_string(),
                "parse error: llmResponseIncomplete",
                "{payload}"
            );
        }

        let mut ask_no_blank =
            TextEventStream::new(LlmRequestFormat::ChatCompletions).for_ask(false);
        ask_no_blank
            .push(b"data: {\"choices\":[{\"delta\":{\"content\":\"ok\"},\"finish_reason\":\"stop\"}]}\n\ndata: [DONE]")
            .unwrap();
        while ask_no_blank.next().unwrap().is_some() {}
        assert!(ask_no_blank
            .finish()
            .unwrap_err()
            .to_string()
            .contains("llmResponseIncomplete"));
    }
}
