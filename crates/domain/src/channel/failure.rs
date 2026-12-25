//! Closed vocabulary for errors that may leave the provider adapter or enter history.

use serde::{Deserialize, Serialize};

macro_rules! failure_codes {
    ($($variant:ident => $code:literal),+ $(,)?) => {
        #[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
        pub enum ProviderFailure {
            $(#[serde(rename = $code)] $variant,)+
            #[serde(rename = "validation_failed", other)]
            ValidationFailed,
        }
        impl ProviderFailure {
            pub fn from_code(code: &str) -> Option<Self> {
                match code {
                    $($code => Some(Self::$variant),)+
                    "validation_failed" => Some(Self::ValidationFailed),
                    _ => None,
                }
            }

            pub const fn as_str(self) -> &'static str {
                match self {
                    $(Self::$variant => $code,)+
                    Self::ValidationFailed => "validation_failed",
                }
            }
        }
    };
}

failure_codes! {
    ApiKeyMissing => "api_key_missing",
    ModelMissing => "model_missing",
    ModelInvalid => "model_invalid",
    ChannelNotConfigured => "channel_not_configured",
    EndpointMissing => "endpoint_missing",
    EndpointInvalid => "endpoint_invalid",
    EndpointNotFound => "endpoint_not_found",
    AuthFailed => "auth_failed",
    QuotaExhausted => "quota_exhausted",
    RateLimited => "rate_limited",
    ContextTooLarge => "context_too_large",
    BadRequest => "bad_request",
    ServerError => "server_error",
    Timeout => "timeout",
    Network => "network",
    ResponseTooLarge => "response_too_large",
    InvalidResponse => "invalid_response",
    ReasoningNoText => "reasoning_no_text",
    ThinkingRequired => "thinking_required",
    ResponseIncomplete => "response_incomplete",
    StreamError => "stream_error",
    RequestFormatInvalid => "request_format_invalid",
    ThinkingModeInvalid => "thinking_mode_invalid",
    TokenLimitInvalid => "token_limit_invalid",
    ThinkingBudgetInvalid => "thinking_budget_invalid",
    ProtocolHeaderConflict => "protocol_header_conflict",
    Unsupported => "unsupported",
    ContentFiltered => "content_filtered",
    NoFinalResult => "no_final_result",
}
