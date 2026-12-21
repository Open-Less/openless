use crate::locale::Language;
use gpui::SharedString;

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
/// logging the underlying detail and preserving it only for the collapsible
/// Details disclosure.
pub fn map_error(lang: &Language, scope: ErrorScope, raw: &str) -> UserFacingError {
    let trimmed = raw.trim();
    let details = (!trimmed.is_empty()).then(|| SharedString::from(trimmed.to_owned()));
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

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn maps_offline_and_never_leaks_raw_trace_to_title_or_desc() {
        let lang = Language::new("en");
        let mapped = map_error(
            &lang,
            ErrorScope::Marketplace,
            "error sending request: dns error: failed to lookup address (ECONNRESET)",
        );
        assert!(mapped.is_offline);
        assert!(!mapped.title.contains("ECONNRESET"));
        assert!(!mapped.description.contains("ECONNRESET"));
        assert!(mapped.details.as_deref().is_some_and(|d| d.contains("ECONNRESET")));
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
}
