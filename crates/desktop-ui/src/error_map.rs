use crate::locale::Language;
use gpui::SharedString;
use openless_core::{BackendError, BackendErrorCode};

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
#[allow(dead_code)]
pub enum ErrorScope {
    Generic,
    History,
    Audio,
    Vocab,
    Corrections,
    Marketplace,
    Usage,
    Settings,
    Models,
    RemoteInput,
    Channels,
    Translation,
    AppRouting,
    Video,
    Startup,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct UserFacingError {
    pub title: SharedString,
    pub description: SharedString,
    pub details: Option<SharedString>,
    pub is_offline: bool,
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

/// Convert a raw backend / network error into calm, localized UI copy while
/// logging a redacted detail string and preserving only that redacted form for
/// the collapsible Details disclosure.
pub fn map_error(lang: &Language, scope: ErrorScope, raw: &str) -> UserFacingError {
    let trimmed = raw.trim();
    let details =
        (!trimmed.is_empty()).then(|| SharedString::from(BackendError::sanitize_detail(trimmed)));
    if let Some(detail) = &details {
        log::warn!("[openless:{scope:?}] {detail}");
    }
    let is_offline = details.as_ref().is_some_and(|d| looks_offline(d.as_ref()));

    if scope == ErrorScope::RemoteInput
        && details.as_ref().is_some_and(|d| looks_port_in_use(d.as_ref()))
    {
        return UserFacingError {
            title: lang.t("emptyStates.failed.remoteInputPortTitle"),
            description: lang.t("emptyStates.failed.remoteInputPortDesc"),
            details,
            is_offline: false,
        };
    }

    match scope {
        ErrorScope::Marketplace => UserFacingError {
            title: lang.t(if is_offline {
                "emptyStates.failed.marketplaceOfflineTitle"
            } else {
                "emptyStates.failed.marketplaceTitle"
            }),
            description: lang.t(if is_offline {
                "emptyStates.failed.marketplaceOfflineDesc"
            } else {
                "emptyStates.failed.marketplaceDesc"
            }),
            details,
            is_offline,
        },
        ErrorScope::Models => UserFacingError {
            title: lang.t("emptyStates.failed.modelsTitle"),
            description: lang.t(if is_offline {
                "emptyStates.failed.modelsOfflineDesc"
            } else {
                "emptyStates.failed.modelsDesc"
            }),
            details,
            is_offline,
        },
        ErrorScope::History => UserFacingError {
            title: lang.t("emptyStates.failed.historyTitle"),
            description: lang.t("emptyStates.failed.historyDesc"),
            details,
            is_offline,
        },
        ErrorScope::Audio => UserFacingError {
            title: lang.t("emptyStates.failed.audioTitle"),
            description: lang.t("emptyStates.failed.audioDesc"),
            details,
            is_offline: false,
        },
        ErrorScope::Vocab => UserFacingError {
            title: lang.t("emptyStates.failed.vocabTitle"),
            description: lang.t("emptyStates.failed.vocabDesc"),
            details,
            is_offline,
        },
        ErrorScope::Corrections => UserFacingError {
            title: lang.t("emptyStates.failed.correctionsTitle"),
            description: lang.t("emptyStates.failed.correctionsDesc"),
            details,
            is_offline,
        },
        ErrorScope::Usage => UserFacingError {
            title: lang.t("emptyStates.failed.usageTitle"),
            description: lang.t("emptyStates.failed.usageDesc"),
            details,
            is_offline: false,
        },
        ErrorScope::Channels => UserFacingError {
            title: lang.t("emptyStates.failed.channelsTitle"),
            description: lang.t("emptyStates.failed.channelsDesc"),
            details,
            is_offline,
        },
        ErrorScope::Translation => UserFacingError {
            title: lang.t("emptyStates.failed.translationTitle"),
            description: lang.t("emptyStates.failed.translationDesc"),
            details,
            is_offline,
        },
        ErrorScope::RemoteInput => UserFacingError {
            title: lang.t("emptyStates.failed.remoteInputTitle"),
            description: lang.t("emptyStates.failed.remoteInputDesc"),
            details,
            is_offline: false,
        },
        ErrorScope::Settings => UserFacingError {
            title: lang.t("emptyStates.failed.settingsTitle"),
            description: lang.t("emptyStates.failed.settingsDesc"),
            details,
            is_offline,
        },
        ErrorScope::AppRouting => UserFacingError {
            title: lang.t("emptyStates.failed.appStyleAppsTitle"),
            description: lang.t("emptyStates.failed.appStyleAppsDesc"),
            details,
            is_offline,
        },
        ErrorScope::Video => UserFacingError {
            title: lang
                .find("emptyStates.failed.videoTitle")
                .unwrap_or_else(|| lang.t("emptyStates.failed.genericTitle")),
            description: lang
                .find("emptyStates.failed.videoDesc")
                .unwrap_or_else(|| lang.t("emptyStates.failed.genericDesc")),
            details,
            is_offline: false,
        },
        ErrorScope::Startup => UserFacingError {
            title: lang
                .find("emptyStates.failed.startupTitle")
                .unwrap_or_else(|| lang.t("common.settingsLoadFailed")),
            description: lang
                .find("emptyStates.failed.startupDesc")
                .unwrap_or_else(|| lang.t("emptyStates.failed.genericDesc")),
            details,
            is_offline: false,
        },
        ErrorScope::Generic => {
            if details.as_ref().is_some_and(|d| looks_permission(d.as_ref())) {
                return UserFacingError {
                    title: lang.t("emptyStates.failed.permissionTitle"),
                    description: lang.t("emptyStates.failed.permissionDesc"),
                    details,
                    is_offline: false,
                };
            }
            UserFacingError {
                title: lang.t(if is_offline {
                    "emptyStates.failed.offlineTitle"
                } else {
                    "emptyStates.failed.genericTitle"
                }),
                description: lang.t(if is_offline {
                    "emptyStates.failed.offlineDesc"
                } else {
                    "emptyStates.failed.genericDesc"
                }),
                details,
                is_offline,
            }
        }
    }
}

/// Safe localized single-line toast copy that logs raw details without leaking them.
pub fn map_toast(lang: &Language, scope: ErrorScope, raw: &str) -> SharedString {
    map_error(lang, scope, raw).title
}

/// Persistable, privacy-safe code describing a provider check or runtime error.
pub fn channel_test_error_code(error: &BackendError) -> String {
    let status = error.http_status();
    if let Some(reason) = error.provider_reason() {
        if let Some(status) = status.filter(|_| http_status_relevant(reason)) {
            return format!("{reason}:{status}");
        }
        return reason.to_owned();
    }
    let message = error.message.as_str();
    let lower = message.to_ascii_lowercase();
    if message.ends_with("API key is not configured") || lower.contains("missing credentials") {
        "api_key_missing".to_owned()
    } else if message.ends_with("model is not configured") {
        "model_missing".to_owned()
    } else if message.ends_with("endpoint is not configured") {
        "endpoint_missing".to_owned()
    } else if lower.contains("endpoint is invalid") || lower.contains("invalid url") {
        "endpoint_invalid".to_owned()
    } else if message.ends_with("channel is not configured") {
        "channel_not_configured".to_owned()
    } else if error.code == BackendErrorCode::Unsupported {
        "unsupported".to_owned()
    } else if lower.contains("timeout") || lower.contains("timed out") {
        "timeout".to_owned()
    } else if lower.contains("network") || lower.contains("connect") || lower.contains("dns") {
        "network".to_owned()
    } else if lower.contains("too large") {
        "response_too_large".to_owned()
    } else if lower.contains("invalid json")
        || lower.contains("missing data")
        || lower.contains("missing models")
    {
        "invalid_response".to_owned()
    } else {
        "validation_failed".to_owned()
    }
}

fn http_status_relevant(reason: &str) -> bool {
    matches!(
        reason,
        "auth_failed"
            | "quota_exhausted"
            | "model_invalid"
            | "rate_limited"
            | "context_too_large"
            | "endpoint_not_found"
            | "bad_request"
            | "server_error"
            | "timeout"
            | "validation_failed"
    )
}

fn split_channel_error_code(code: &str) -> (&str, Option<u16>) {
    match code.split_once(':') {
        Some((reason, status)) => (
            reason,
            status
                .parse::<u16>()
                .ok()
                .filter(|value| (100..600).contains(value)),
        ),
        None => (code, None),
    }
}

/// Short localized label for a channel's persisted `last_test.error` code.
pub fn format_channel_test_error(lang: &Language, code: &str) -> SharedString {
    let (reason, status) = split_channel_error_code(code);
    let label = lang.t(match reason {
        "auth_failed" => "settings.channels.errAuth",
        "quota_exhausted" => "settings.channels.errQuota",
        "model_invalid" => "settings.channels.errModelInvalid",
        "rate_limited" => "settings.channels.errRateLimit",
        "context_too_large" => "settings.channels.errContextTooLarge",
        "endpoint_not_found" | "endpoint_invalid" | "errEndpoint" => {
            "settings.channels.errEndpoint"
        }
        "bad_request" => "settings.channels.errBadRequest",
        "server_error" => "settings.channels.errServer",
        "timeout" | "errTimeout" => "settings.channels.errTimeout",
        "network" | "errNetwork" => "settings.channels.errNetwork",
        "api_key_missing" => "settings.channels.errApiKeyMissing",
        "model_missing" | "errModel" => "settings.channels.errModel",
        "endpoint_missing" => "settings.channels.errEndpointMissing",
        "channel_not_configured" => "settings.channels.errChannelMissing",
        "reasoning_no_text" => "settings.channels.errReasoningNoText",
        "thinking_required" | "errThinking" => "settings.channels.errThinking",
        "response_incomplete" => "settings.channels.errResponseIncomplete",
        "stream_error" => "settings.channels.errStreamError",
        "request_format_invalid"
        | "thinking_mode_invalid"
        | "token_limit_invalid"
        | "thinking_budget_invalid"
        | "protocol_header_conflict" => "settings.channels.errProtocol",
        "response_too_large" => "settings.channels.errResponseTooLarge",
        "invalid_response" => "settings.channels.errInvalidResponse",
        "unsupported" => "settings.channels.errUnsupported",
        _ => "settings.channels.errGeneric",
    });
    match status {
        Some(status) => format!("{label} ({status})").into(),
        None => label,
    }
}

/// Actionable, localized explanation for a persisted channel test error code.
pub fn format_channel_test_hint(lang: &Language, code: &str) -> SharedString {
    let (reason, status) = split_channel_error_code(code);
    let key = match reason {
        "auth_failed" => "settings.providers.errors.authFailed",
        "quota_exhausted" => "settings.providers.errors.quotaExhausted",
        "model_invalid" => "settings.providers.errors.modelInvalid",
        "rate_limited" => "settings.providers.errors.rateLimited",
        "context_too_large" => "settings.providers.errors.contextTooLarge",
        "endpoint_not_found" => "settings.providers.errors.endpointNotFound",
        "endpoint_invalid" | "errEndpoint" => "settings.providers.endpointInvalid",
        "bad_request" => "settings.providers.errors.badRequest",
        "server_error" => "settings.providers.errors.serverError",
        "timeout" | "errTimeout" => "settings.providers.requestTimeout",
        "network" | "errNetwork" => "settings.providers.errors.network",
        "api_key_missing" => "settings.providers.apiKeyMissing",
        "model_missing" | "errModel" => "settings.providers.modelMissing",
        "endpoint_missing" => "settings.providers.endpointMissing",
        "channel_not_configured" => "settings.providers.errors.channelNotConfigured",
        "reasoning_no_text" => "settings.providers.errors.reasoningNoText",
        "thinking_required" | "errThinking" => "settings.providers.llmThinkingRequired",
        "response_incomplete" => "settings.providers.llmResponseIncomplete",
        "stream_error" => "settings.providers.llmStreamError",
        "request_format_invalid" => "settings.providers.llmRequestFormatInvalid",
        "thinking_mode_invalid" => "settings.providers.llmThinkingModeInvalid",
        "token_limit_invalid" => "settings.providers.llmTokenLimitInvalid",
        "thinking_budget_invalid" => "settings.providers.llmThinkingBudgetInvalid",
        "protocol_header_conflict" => "settings.providers.llmProtocolHeaderConflict",
        "response_too_large" => "settings.providers.responseTooLarge",
        "invalid_response" => "settings.providers.errors.invalidResponse",
        "unsupported" => "settings.channels.verificationUnavailable",
        _ => "settings.providers.validateFailed",
    };
    let message = lang.t(key);
    match status {
        Some(status) => lang.fmt(
            "settings.providers.errors.withStatus",
            &[
                ("message", message.to_string()),
                ("status", status.to_string()),
            ],
        ),
        None => message,
    }
}

/// Actionable, privacy-safe localized message for a provider `BackendError`.
pub fn format_provider_error(lang: &Language, error: &BackendError) -> SharedString {
    if error.code == BackendErrorCode::Cancelled {
        return lang.t("capsule.cancelled");
    }
    let code = channel_test_error_code(error);
    if code == "validation_failed"
        && let Some(status) = error.http_status()
    {
        return lang.fmt(
            "settings.providers.providerHttpStatus",
            &[("status", status.to_string())],
        );
    }
    format_channel_test_hint(lang, &code)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn maps_offline_and_never_leaks_raw_trace_to_title_or_desc() {
        let lang = Language::new("en");
        let mapped = map_error(
            &lang,
            ErrorScope::Marketplace,
            "error sending request: dns error: failed to lookup address (ECONNRESET) token=url-secret",
        );
        assert!(mapped.is_offline);
        assert!(!mapped.title.contains("ECONNRESET"));
        assert!(!mapped.description.contains("ECONNRESET"));
        assert!(
            mapped
                .details
                .as_deref()
                .is_some_and(|d| d.contains("ECONNRESET"))
        );
        assert!(
            mapped
                .details
                .as_deref()
                .is_some_and(|d| !d.contains("url-secret"))
        );
    }

    #[test]
    fn maps_remote_input_port_in_use_and_permissions() {
        let lang = Language::new("en");
        let port = map_error(&lang, ErrorScope::RemoteInput, "Address already in use (os error 48)");
        assert_eq!(port.title, lang.t("emptyStates.failed.remoteInputPortTitle"));
        assert!(!port.is_offline);

        let perm = map_error(&lang, ErrorScope::Generic, "HTTP 403 Forbidden");
        assert_eq!(perm.title, lang.t("emptyStates.failed.permissionTitle"));
    }

    #[test]
    fn formats_provider_errors_safely_with_actionable_reasons() {
        let lang = Language::new("en");
        let model = BackendError::provider_http(
            400,
            Some(br#"{"error":{"message":"The supported API model names are deepseek-flash, but you passed Deepseek-chat."}}"#),
        );
        let code = channel_test_error_code(&model);
        assert_eq!(code, "model_invalid:400");
        let hint = format_provider_error(&lang, &model);
        assert!(hint.contains("400"));
        assert!(!hint.contains("Deepseek-chat"));
        assert!(format_channel_test_error(&lang, &code).contains("400"));

        let reasoning = BackendError::new(BackendErrorCode::Provider, "llmReasoningNoText")
            .with_provider_reason("reasoning_no_text");
        assert_eq!(channel_test_error_code(&reasoning), "reasoning_no_text");
        assert_eq!(
            format_provider_error(&lang, &reasoning),
            lang.t("settings.providers.errors.reasoningNoText")
        );

        assert_eq!(
            format_channel_test_error(&lang, "errTimeout"),
            lang.t("settings.channels.errTimeout")
        );
    }
}
