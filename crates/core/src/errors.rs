use serde::{Deserialize, Serialize};
use thiserror::Error;

pub use openless_domain::channel::ProviderFailure;

mod provider;

const MAX_SANITIZED_DETAIL_CHARS: usize = 512;

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum BackendErrorCode {
    InvalidArgument,
    InvalidState,
    Busy,
    Cancelled,
    PermissionDenied,
    Unsupported,
    Provider,
    Persistence,
    VaultLocked,
    Platform,
    OutcomeUnknown,
    Internal,
}

#[derive(Debug, Clone, Error, Serialize, Deserialize, PartialEq, Eq)]
#[error("{message}")]
pub struct BackendError {
    pub code: BackendErrorCode,
    pub message: String,
    pub retryable: bool,
    pub details: Option<serde_json::Value>,
}

impl BackendError {
    pub fn empty_transcript() -> Self {
        Self::new(
            BackendErrorCode::Provider,
            "transcription provider returned an empty transcript",
        )
    }

    pub fn is_empty_transcript(&self) -> bool {
        self.code == BackendErrorCode::Provider
            && self.message == "transcription provider returned an empty transcript"
    }

    pub fn capture_start(error: openless_domain::recording::CaptureStartError) -> Self {
        use openless_domain::recording::CaptureStartError::*;
        match error {
            Cancelled => Self::new(BackendErrorCode::Cancelled, "Recording cancelled before startup"),
            Busy => Self::new(BackendErrorCode::Busy, "Previous recording is still closing").retryable(true),
            Cue(detail) => {
                log::warn!("[audio-cue] required playback failed: {detail}");
                Self::new(BackendErrorCode::Platform, "No start cue could be played; recording was not started").retryable(true)
            }
        }
    }

    pub fn new(code: BackendErrorCode, message: impl Into<String>) -> Self {
        Self {
            code,
            message: message.into(),
            retryable: false,
            details: None,
        }
    }

    pub fn retryable(mut self, retryable: bool) -> Self {
        self.retryable = retryable;
        self
    }

    pub fn target_unavailable(mut self) -> Self {
        self.details = Some(serde_json::json!({"target_unavailable": true}));
        self
    }

    pub fn is_target_unavailable(&self) -> bool {
        self.details
            .as_ref()
            .and_then(|details| details.get("target_unavailable"))
            .and_then(serde_json::Value::as_bool)
            .unwrap_or(false)
    }

    /// Redact credentials, bearer tokens, secret query parameters, and URL
    /// userinfo/queries from diagnostic strings before logging or showing them
    /// in collapsible error details.
    pub fn sanitize_detail(raw: &str) -> String {
        let mut out = String::with_capacity(raw.len().min(MAX_SANITIZED_DETAIL_CHARS));
        let mut first = true;
        for token in raw.split_whitespace() {
            if !first {
                out.push(' ');
            }
            first = false;
            out.push_str(&sanitize_token(token));
            if out.chars().count() >= MAX_SANITIZED_DETAIL_CHARS {
                break;
            }
        }
        let redacted = redact_header_values(&out);
        if redacted.chars().count() > MAX_SANITIZED_DETAIL_CHARS {
            let end = redacted
                .char_indices()
                .nth(MAX_SANITIZED_DETAIL_CHARS)
                .map_or(redacted.len(), |(idx, _)| idx);
            format!("{}…", &redacted[..end])
        } else {
            redacted
        }
    }
}

/// Classification only sees the same bounded, redacted text that can be displayed.
pub struct FailureDetail {
    pub detail: Option<String>,
    pub offline: bool,
    pub port_in_use: bool,
    pub permission: bool,
}

impl FailureDetail {
    pub fn classify(raw: &str) -> Self {
        let trimmed = raw.trim();
        let detail = (!trimmed.is_empty()).then(|| BackendError::sanitize_detail(trimmed));
        let text = detail.as_deref().unwrap_or_default();
        Self {
            offline: looks_offline(text),
            port_in_use: looks_port_in_use(text),
            permission: looks_permission(text),
            detail,
        }
    }
}

pub fn looks_offline(raw: &str) -> bool {
    let lower = raw.to_ascii_lowercase();
    [
        "network",
        "offline",
        "econnrefused",
        "econnreset",
        "enotfound",
        "etimedout",
        "timed out",
        "timeout",
        "failed to fetch",
        "load failed",
        "dns",
        "socket",
        "connection dropped",
        "connection reset",
        "connection refused",
        "connection closed",
        "err_internet",
        "unreachable",
        "broken pipe",
    ]
    .iter()
    .any(|needle| lower.contains(needle))
}

fn looks_port_in_use(raw: &str) -> bool {
    let lower = raw.to_ascii_lowercase();
    lower.contains("address already in use")
        || lower.contains("eaddrinuse")
        || (lower.contains("port") && lower.contains("in use"))
        || raw.contains("端口") && raw.contains("占用")
}

fn looks_permission(raw: &str) -> bool {
    let lower = raw.to_ascii_lowercase();
    [
        "permission",
        "denied",
        "unauthorized",
        "401",
        "403",
        "forbidden",
        "not permitted",
    ]
    .iter()
    .any(|needle| lower.contains(needle))
}

fn sanitize_token(token: &str) -> String {
    let (core, trailing) = split_trailing_punct(token);
    let lower = core.to_ascii_lowercase();
    if ["http://", "https://", "ws://", "wss://"]
        .iter()
        .any(|scheme| lower.starts_with(scheme))
    {
        return format!("{}{trailing}", sanitize_any_url(core));
    }
    for prefix in [
        "api_key=",
        "apikey=",
        "access_token=",
        "auth_token=",
        "token=",
        "secret=",
        "password=",
        "x-goog-api-key=",
        "key=",
    ] {
        if let Some(pos) = lower.find(prefix) {
            let split = pos + prefix.len();
            return format!("{}[redacted]{trailing}", &core[..split]);
        }
    }
    if lower.starts_with("sk-") && core.len() >= 11 {
        return format!("[redacted]{trailing}");
    }
    token.to_string()
}

fn split_trailing_punct(token: &str) -> (&str, &str) {
    let trimmed = token.trim_end_matches([',', ';', ')', ']', '}', '"', '\'']);
    (&token[..trimmed.len()], &token[trimmed.len()..])
}

fn sanitize_any_url(raw_url: &str) -> String {
    let Ok(mut url) = url::Url::parse(raw_url.trim()) else {
        return "<invalid-url>".to_string();
    };
    if !matches!(url.scheme(), "http" | "https" | "ws" | "wss")
        || url.set_username("").is_err()
        || url.set_password(None).is_err()
    {
        return "<invalid-url>".to_string();
    }
    url.set_query(None);
    url.set_fragment(None);
    url.to_string()
}

fn redact_header_values(input: &str) -> String {
    let mut current = input.to_string();
    for needle in [
        "bearer ",
        "authorization: ",
        "x-api-key: ",
        "api-key: ",
        "api_key: ",
    ] {
        let mut rebuilt = String::with_capacity(current.len());
        let mut cursor = 0;
        let lower = current.to_ascii_lowercase();
        while let Some(rel) = lower[cursor..].find(needle) {
            let start = cursor + rel;
            let value_start = start + needle.len();
            let value_end = current[value_start..]
                .find([' ', ',', ';', '\n', '\r'])
                .map_or(current.len(), |offset| value_start + offset);
            rebuilt.push_str(&current[cursor..value_start]);
            rebuilt.push_str("[redacted]");
            cursor = value_end;
        }
        rebuilt.push_str(&current[cursor..]);
        current = rebuilt;
    }
    current
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn error_codes_are_stable_and_errors_do_not_invent_secret_fields() {
        let value = serde_json::to_value(
            BackendError::new(BackendErrorCode::PermissionDenied, "permission required")
                .retryable(false),
        )
        .unwrap();
        assert_eq!(value["code"], "permission_denied");
        assert_eq!(value["retryable"], false);
        assert!(value.get("token").is_none());
        assert!(value.get("authorization").is_none());
        assert!(value.get("pin").is_none());
    }

    #[test]
    fn unrecognized_provider_details_do_not_leave_the_adapter_as_failure_codes() {
        let mut error = BackendError::new(BackendErrorCode::Provider, "unexpected format");
        error.details = Some(serde_json::json!({ "provider_reason": "private provider response" }));
        assert!(error.provider_failure().is_none());
        let legacy = BackendError::new(BackendErrorCode::Provider, "providerHttpStatus:429");
        assert_eq!(
            legacy.provider_failure(),
            Some(ProviderFailure::RateLimited)
        );
    }

    #[test]
    fn provider_http_classifies_safe_reasons_without_leaking_body() {
        let model = BackendError::provider_http(
            400,
            Some(
                br#"{"error":{"message":"The supported API model names are deepseek-flash, deepseek-v4-pro, but you passed Deepseek-chat."}}"#,
            ),
        );
        assert_eq!(model.message, "providerHttpStatus:400");
        assert_eq!(model.provider_reason(), Some("model_invalid"));
        assert_eq!(model.http_status(), Some(400));
        assert!(!format!("{model:?}").contains("Deepseek-chat"));

        let auth = BackendError::provider_http(401, Some(br#"{"error":"response-secret"}"#));
        assert_eq!(auth.provider_reason(), Some("auth_failed"));
        assert!(!format!("{auth:?}").contains("response-secret"));

        let quota = BackendError::provider_http(
            403,
            Some(br#"{"error":{"code":"insufficient_quota","message":"billing secret"}}"#),
        );
        assert_eq!(quota.provider_reason(), Some("quota_exhausted"));
        assert!(!format!("{quota:?}").contains("billing secret"));

        let thinking = BackendError::provider_http(
            400,
            Some(br#"{"error":{"message":"thinking must be enabled for this model"}}"#),
        );
        assert_eq!(thinking.provider_reason(), Some("thinking_required"));
    }

    #[test]
    fn sanitize_detail_redacts_tokens_headers_and_url_secrets() {
        let raw = "GET https://user:pw@example.com/v1/models?token=url-secret#frag Authorization: Bearer sk-1234567890abcdef api_key=raw-secret";
        let sanitized = BackendError::sanitize_detail(raw);
        for secret in [
            "user:pw",
            "url-secret",
            "frag",
            "sk-1234567890abcdef",
            "raw-secret",
        ] {
            assert!(
                !sanitized.contains(secret),
                "leaked {secret} in {sanitized}"
            );
        }
        assert!(sanitized.contains("https://example.com/v1/models"));
        assert!(sanitized.contains("[redacted]"));
    }
}
