//! Provider failures cross host and storage boundaries as known codes only.
use super::{BackendError, BackendErrorCode, ProviderFailure};

const PROVIDER_REASON_KEY: &str = "provider_reason";
const HTTP_STATUS_KEY: &str = "http_status";
const MAX_HTTP_ERROR_INSPECT_BYTES: usize = 8 * 1024;

impl BackendError {
    /// Attach a static, privacy-safe provider failure reason code in `details`.
    pub fn with_provider_reason(mut self, reason: &'static str) -> Self {
        let mut object = match self.details.take() {
            Some(serde_json::Value::Object(map)) => map,
            _ => serde_json::Map::new(),
        };
        object.insert(
            PROVIDER_REASON_KEY.to_string(),
            serde_json::Value::String(reason.to_string()),
        );
        self.details = Some(serde_json::Value::Object(object));
        self
    }

    /// Attach an HTTP status code (100..600) in `details`.
    pub fn with_http_status(mut self, status: u16) -> Self {
        if !(100..600).contains(&status) {
            return self;
        }
        let mut object = match self.details.take() {
            Some(serde_json::Value::Object(map)) => map,
            _ => serde_json::Map::new(),
        };
        object.insert(HTTP_STATUS_KEY.to_string(), serde_json::Value::from(status));
        self.details = Some(serde_json::Value::Object(object));
        self
    }

    pub fn provider_failure(&self) -> Option<ProviderFailure> {
        let code = self
            .details
            .as_ref()
            .and_then(|details| details.get(PROVIDER_REASON_KEY))
            .and_then(serde_json::Value::as_str)
            .or_else(|| Self::provider_reason_for_llm_code(&self.message))
            .or_else(|| {
                self.http_status()
                    .map(|status| Self::classify_provider_http_bytes(status, &[]))
            })?;
        ProviderFailure::from_code(code)
    }

    pub fn provider_reason(&self) -> Option<&'static str> {
        self.provider_failure().map(ProviderFailure::as_str)
    }

    pub fn http_status(&self) -> Option<u16> {
        self.details
            .as_ref()
            .and_then(|details| details.get(HTTP_STATUS_KEY))
            .and_then(serde_json::Value::as_u64)
            .and_then(|status| u16::try_from(status).ok())
            .filter(|status| (100..600).contains(status))
            .or_else(|| {
                self.message
                    .strip_prefix("providerHttpStatus:")
                    .and_then(|tail| tail.parse::<u16>().ok())
                    .filter(|status| (100..600).contains(status))
            })
    }

    /// Build a provider HTTP error whose `message` keeps the canonical
    /// `providerHttpStatus:<status>` contract while `details` records only a
    /// static, classified reason code. Raw response bodies are never retained.
    pub fn provider_http(status: u16, body: Option<&[u8]>) -> Self {
        let reason = Self::classify_provider_http_bytes(status, body.unwrap_or_default());
        Self::new(
            BackendErrorCode::Provider,
            format!("providerHttpStatus:{status}"),
        )
        .with_provider_reason(reason)
        .with_http_status(status)
    }

    /// Map a known canonical LLM protocol error code to its safe reason code.
    pub fn provider_reason_for_llm_code(code: &str) -> Option<&'static str> {
        match code {
            "llmReasoningNoText" => Some("reasoning_no_text"),
            "llmThinkingRequired" => Some("thinking_required"),
            "llmResponseIncomplete" => Some("response_incomplete"),
            "llmContentFiltered" => Some("content_filtered"),
            "llmStreamError" => Some("stream_error"),
            "llmRequestFormatInvalid" => Some("request_format_invalid"),
            "llmThinkingModeInvalid" => Some("thinking_mode_invalid"),
            "llmTokenLimitInvalid" => Some("token_limit_invalid"),
            "llmThinkingBudgetInvalid" => Some("thinking_budget_invalid"),
            "llmProtocolHeaderConflict" => Some("protocol_header_conflict"),
            _ => None,
        }
    }

    /// Classify an HTTP error status and bounded body into a static,
    /// privacy-safe reason code without copying any untrusted text.
    pub fn classify_provider_http_bytes(status: u16, body: &[u8]) -> &'static str {
        let slice = &body[..body.len().min(MAX_HTTP_ERROR_INSPECT_BYTES)];
        let signal = extract_http_error_signal(slice).to_ascii_lowercase();
        if !signal.is_empty() {
            let mentions_thinking = signal.contains("thinking") || signal.contains("reasoning");
            if mentions_thinking
                && [
                    "must be enabled",
                    "cannot be disabled",
                    "enable thinking",
                    "thinking is required",
                    "reasoning is required",
                    "reasoning_effort",
                    "does not support none",
                    "does not support disabled",
                ]
                .iter()
                .any(|marker| signal.contains(marker))
            {
                return "thinking_required";
            }
            if [
                "insufficient_quota",
                "insufficient_balance",
                "insufficient balance",
                "quota exceeded",
                "exceeded your current quota",
                "billing_hard_limit_reached",
                "arrearage",
                "overdue-payment",
                "account balance",
            ]
            .iter()
            .any(|marker| signal.contains(marker))
            {
                return "quota_exhausted";
            }
            if [
                "invalid_api_key",
                "incorrect api key",
                "authentication_error",
                "authentication failed",
                "unauthorized",
                "invalid token",
                "invalid key",
                "api key not valid",
                "api_key_invalid",
                "permission_denied",
            ]
            .iter()
            .any(|marker| signal.contains(marker))
            {
                return "auth_failed";
            }
            let explicit_model_invalid = [
                "model_not_found",
                "invalid_model",
                "model_not_exist",
                "model_not_available",
                "unsupported_model",
                "supported api model names",
                "unknown model",
                "no such model",
                "not a valid model",
                "invalid model",
            ]
            .iter()
            .any(|marker| signal.contains(marker));
            let model_phrase_invalid = signal.contains("model")
                && [
                    "does not exist",
                    "doesn't exist",
                    "not found",
                    "not supported",
                    "not exist",
                    "unavailable",
                ]
                .iter()
                .any(|marker| signal.contains(marker));
            if explicit_model_invalid || model_phrase_invalid {
                return "model_invalid";
            }
            if [
                "context_length_exceeded",
                "maximum context length",
                "context window",
                "input too long",
                "input_too_long",
                "input token count exceeds",
                "request_too_large",
                "payload too large",
            ]
            .iter()
            .any(|marker| signal.contains(marker))
            {
                return "context_too_large";
            }
            if [
                "rate_limit_exceeded",
                "rate limit",
                "too many requests",
                "throttl",
            ]
            .iter()
            .any(|marker| signal.contains(marker))
            {
                return "rate_limited";
            }
        }
        match status {
            401 | 403 => "auth_failed",
            402 => "quota_exhausted",
            404 | 405 | 300..=399 => "endpoint_not_found",
            408 | 504 => "timeout",
            413 => "context_too_large",
            429 => "rate_limited",
            400 | 422 => "bad_request",
            500..=599 => "server_error",
            _ => "validation_failed",
        }
    }
}

fn extract_http_error_signal(slice: &[u8]) -> String {
    let mut parts = Vec::new();
    if let Ok(value) = serde_json::from_slice::<serde_json::Value>(slice) {
        if let Some(error) = value.get("error") {
            match error {
                serde_json::Value::String(text) => parts.push(text.as_str()),
                serde_json::Value::Object(map) => {
                    for key in ["code", "type", "message", "status"] {
                        if let Some(text) = map.get(key).and_then(serde_json::Value::as_str) {
                            parts.push(text);
                        }
                    }
                }
                _ => {}
            }
        }
        for key in ["code", "type", "message", "msg", "detail"] {
            if let Some(text) = value.get(key).and_then(serde_json::Value::as_str) {
                parts.push(text);
            }
        }
        if !parts.is_empty() {
            return parts.join(" ");
        }
    }
    String::from_utf8_lossy(&slice[..slice.len().min(4 * 1024)]).into_owned()
}
