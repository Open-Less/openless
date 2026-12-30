//! Desktop permission decisions. The host owns OS prompts and system-settings links.
pub mod linux;
pub mod microphone;

use crate::{
    shared_types::{HotkeyAdapterKind, HotkeyStatusState},
    BackendError, DesktopPlatform, HotkeyStatus, OpenLessBackend, PermissionSnapshot,
    PermissionState,
};
use std::time::{Duration, Instant};

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum PermissionTarget {
    Microphone,
    Accessibility,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum PermissionAction {
    Manage,
    Request,
    OpenSettings,
    Retry,
    None,
}

pub fn permission_action(state: Option<PermissionState>, checking: bool) -> PermissionAction {
    use PermissionAction as Action;
    match state {
        Some(PermissionState::Granted) => Action::Manage,
        Some(PermissionState::Unsupported | PermissionState::NoDevice) => Action::None,
        Some(PermissionState::Denied | PermissionState::Restricted) => Action::OpenSettings,
        Some(PermissionState::Unknown) => Action::Request,
        None if checking => Action::None,
        None => Action::Retry,
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Prompt {
    NoDevice,
    OpenSettings,
    Request,
}

impl PermissionTarget {
    pub fn prompt(
        self,
        platform: DesktopPlatform,
        prior: Option<PermissionState>,
        scoped_app_access: bool,
    ) -> Prompt {
        if prior == Some(PermissionState::NoDevice) {
            return Prompt::NoDevice;
        }
        if platform == DesktopPlatform::Windows
            || (self == Self::Accessibility
                && prior == Some(PermissionState::Granted)
                && scoped_app_access)
            || (platform == DesktopPlatform::MacOs
                && self == Self::Microphone
                && matches!(
                    prior,
                    Some(PermissionState::Denied | PermissionState::Restricted)
                ))
        {
            Prompt::OpenSettings
        } else {
            Prompt::Request
        }
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum AfterPrompt {
    Recheck,
    OpenSettings,
}

pub struct DesktopAccess {
    pub permissions: PermissionSnapshot,
    pub hotkey: Option<HotkeyStatus>,
}

impl OpenLessBackend {
    pub async fn desktop_access(&self) -> Result<DesktopAccess, BackendError> {
        let api = &self.services().platform;
        Ok(DesktopAccess {
            permissions: api.permission_snapshot().await?,
            hotkey: api.hotkey_status().await.ok(),
        })
    }

    pub async fn request_desktop_permission(
        &self,
        platform: DesktopPlatform,
        target: PermissionTarget,
    ) -> Result<AfterPrompt, BackendError> {
        let api = &self.services().platform;
        let decision = match target {
            PermissionTarget::Microphone => {
                api.request_microphone_permission().await?;
                api.permission_snapshot().await?.microphone
            }
            PermissionTarget::Accessibility => {
                api.request_accessibility_permission().await?;
                api.permission_snapshot().await?.accessibility
            }
        };
        Ok(
            if platform == DesktopPlatform::MacOs
                && matches!(
                    decision,
                    PermissionState::Denied | PermissionState::Restricted
                )
            {
                AfterPrompt::OpenSettings
            } else {
                AfterPrompt::Recheck
            },
        )
    }
}

pub async fn probe_network() -> anyhow::Result<u64> {
    let start = Instant::now();
    let response = crate::net::http()
        .get(format!("{}/packs?limit=1", crate::MARKETPLACE_BASE_URL))
        .timeout(Duration::from_secs(8))
        .send()
        .await?;
    anyhow::ensure!(response.status().is_success(), "marketplace unavailable");
    Ok(start.elapsed().as_millis() as u64)
}

pub fn needs_access_restart(
    access: Option<PermissionState>,
    status: Option<&HotkeyStatus>,
) -> bool {
    access == Some(PermissionState::Granted)
        && status.is_some_and(|s| {
            s.state == HotkeyStatusState::Failed
                && s.last_error
                    .as_ref()
                    .is_some_and(|err| err.code == "accessibility_denied")
        })
}

pub fn shortcut_retry_on_grant(
    previous: Option<PermissionState>,
    updated: &PermissionSnapshot,
    hotkey: Option<&HotkeyStatus>,
) -> bool {
    updated.accessibility == PermissionState::Granted
        && previous != Some(PermissionState::Granted)
        && hotkey.is_some_and(needs_permission_retry)
}

pub fn hotkey_healthy(status: &HotkeyStatus) -> bool {
    status.state == HotkeyStatusState::Installed && status.last_error.is_none()
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub enum HotkeyIssue {
    RegistrationFailed {
        partial: bool,
        body: Option<String>,
    },
    Unavailable {
        body: Option<String>,
        input_monitoring: bool,
    },
}

pub fn input_monitoring_action(
    status: Option<&HotkeyStatus>,
    issue: Option<&HotkeyIssue>,
) -> PermissionAction {
    match issue {
        Some(HotkeyIssue::Unavailable {
            input_monitoring: true,
            ..
        }) => PermissionAction::OpenSettings,
        None if status.is_some_and(|s| {
            s.adapter == HotkeyAdapterKind::MacEventTap && s.state == HotkeyStatusState::Installed
        }) =>
        {
            PermissionAction::Manage
        }
        _ => PermissionAction::None,
    }
}

fn non_empty_text(text: &str) -> Option<String> {
    let trimmed = text.trim();
    (!trimmed.is_empty()).then(|| trimmed.to_owned())
}

pub fn classify_hotkey_status(status: &HotkeyStatus) -> Option<HotkeyIssue> {
    let installed = status.state == HotkeyStatusState::Installed;
    let status_msg = status.message.as_deref().and_then(non_empty_text);
    match status.last_error.as_ref() {
        Some(err) if err.code == "registration_failed" => Some(HotkeyIssue::RegistrationFailed {
            partial: installed,
            body: status_msg.or_else(|| non_empty_text(&err.message)),
        }),
        Some(err) => Some(HotkeyIssue::Unavailable {
            body: status_msg.or_else(|| non_empty_text(&err.message)),
            input_monitoring: err.code == "input_monitoring_unconfirmed",
        }),
        None if status.state == HotkeyStatusState::Failed => Some(HotkeyIssue::Unavailable {
            body: status_msg,
            input_monitoring: false,
        }),
        None => None,
    }
}

fn needs_permission_retry(status: &HotkeyStatus) -> bool {
    status.state == HotkeyStatusState::Failed
        && status
            .last_error
            .as_ref()
            .is_none_or(|err| err.code != "registration_failed")
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::shared_types::HotkeyInstallError;

    #[test]
    fn prompting_respects_platform_scope_and_never_opens_a_missing_microphone() {
        use DesktopPlatform::*;
        use PermissionState::*;
        use PermissionTarget::*;
        for platform in [Linux, MacOs, Windows] {
            assert_eq!(
                Microphone.prompt(platform, Some(NoDevice), false),
                Prompt::NoDevice
            );
        }
        assert_eq!(
            Microphone.prompt(MacOs, Some(Unknown), false),
            Prompt::Request
        );
        assert_eq!(
            Microphone.prompt(MacOs, Some(Denied), false),
            Prompt::OpenSettings
        );
        assert_eq!(
            Microphone.prompt(Windows, Some(Unknown), false),
            Prompt::OpenSettings
        );
        assert_eq!(
            Accessibility.prompt(MacOs, Some(Granted), true),
            Prompt::OpenSettings
        );
        assert_eq!(
            Accessibility.prompt(MacOs, Some(Granted), false),
            Prompt::Request
        );
        assert_eq!(
            Accessibility.prompt(MacOs, Some(Denied), false),
            Prompt::Request
        );
    }

    #[test]
    fn only_a_new_grant_retries_a_failed_listener() {
        let permissions = PermissionSnapshot {
            microphone: PermissionState::Denied,
            accessibility: PermissionState::Granted,
        };
        let failed = status(HotkeyStatusState::Failed, None, None);
        let registration = status(
            HotkeyStatusState::Failed,
            None,
            Some(("registration_failed", "")),
        );
        assert!(shortcut_retry_on_grant(None, &permissions, Some(&failed)));
        assert!(!shortcut_retry_on_grant(
            Some(PermissionState::Granted),
            &permissions,
            Some(&failed)
        ));
        assert!(!shortcut_retry_on_grant(
            None,
            &permissions,
            Some(&registration)
        ));
    }

    #[test]
    fn input_monitoring_actions_require_the_right_adapter_or_diagnostic() {
        let mut hotkey = status(HotkeyStatusState::Installed, None, None);
        assert_eq!(
            input_monitoring_action(Some(&hotkey), None),
            PermissionAction::None
        );
        hotkey.adapter = HotkeyAdapterKind::MacEventTap;
        assert_eq!(
            input_monitoring_action(Some(&hotkey), None),
            PermissionAction::Manage
        );
        hotkey.state = HotkeyStatusState::Starting;
        assert_eq!(
            input_monitoring_action(Some(&hotkey), None),
            PermissionAction::None
        );
        for (code, expected) in [
            (
                "input_monitoring_unconfirmed",
                PermissionAction::OpenSettings,
            ),
            ("registration_failed", PermissionAction::None),
            ("event_tap_unavailable", PermissionAction::None),
        ] {
            let mut failed = status(HotkeyStatusState::Failed, None, Some((code, "")));
            failed.adapter = HotkeyAdapterKind::MacEventTap;
            let issue = classify_hotkey_status(&failed);
            assert_eq!(
                input_monitoring_action(Some(&failed), issue.as_ref()),
                expected
            );
        }
    }

    fn status(
        state: HotkeyStatusState,
        message: Option<&str>,
        last_error: Option<(&str, &str)>,
    ) -> HotkeyStatus {
        HotkeyStatus {
            adapter: HotkeyAdapterKind::WindowsLowLevel,
            state,
            message: message.map(str::to_owned),
            last_error: last_error.map(|(code, msg)| HotkeyInstallError {
                code: code.to_owned(),
                message: msg.to_owned(),
            }),
        }
    }

    #[test]
    fn installed_with_registration_failed_is_not_hidden_or_treated_as_permission_error() {
        let s = status(
            HotkeyStatusState::Installed,
            Some("Ctrl+Shift+D: already registered"),
            Some(("registration_failed", "Ctrl+Shift+D: already registered")),
        );
        assert_eq!(
            classify_hotkey_status(&s),
            Some(HotkeyIssue::RegistrationFailed {
                partial: true,
                body: Some("Ctrl+Shift+D: already registered".into()),
            })
        );
        assert!(!needs_permission_retry(&s));
    }

    #[test]
    fn installed_with_other_error_is_still_surfaced() {
        let s = status(
            HotkeyStatusState::Installed,
            Some("Input Monitoring unconfirmed"),
            Some((
                "input_monitoring_unconfirmed",
                "Input Monitoring unconfirmed",
            )),
        );
        assert_eq!(
            classify_hotkey_status(&s),
            Some(HotkeyIssue::Unavailable {
                body: Some("Input Monitoring unconfirmed".into()),
                input_monitoring: true,
            })
        );
        assert!(!needs_permission_retry(&s));
    }

    #[test]
    fn failed_with_registration_failed_preserves_multiline_status_message() {
        let s = status(
            HotkeyStatusState::Failed,
            Some("Ctrl+Shift+D: conflict\nAlt+Q: conflict"),
            Some(("registration_failed", "Ctrl+Shift+D: conflict")),
        );
        assert_eq!(
            classify_hotkey_status(&s),
            Some(HotkeyIssue::RegistrationFailed {
                partial: false,
                body: Some("Ctrl+Shift+D: conflict\nAlt+Q: conflict".into()),
            })
        );
        assert!(!needs_permission_retry(&s));
    }

    #[test]
    fn blank_status_message_falls_back_to_last_error_message() {
        let s = status(
            HotkeyStatusState::Installed,
            Some("   \n  "),
            Some(("registration_failed", "Alt+Space: occupied")),
        );
        assert_eq!(
            classify_hotkey_status(&s),
            Some(HotkeyIssue::RegistrationFailed {
                partial: true,
                body: Some("Alt+Space: occupied".into()),
            })
        );
    }

    #[test]
    fn failed_without_last_error_stays_unavailable_and_allows_permission_retry() {
        let s = status(
            HotkeyStatusState::Failed,
            Some("Accessibility permission required"),
            None,
        );
        assert_eq!(
            classify_hotkey_status(&s),
            Some(HotkeyIssue::Unavailable {
                body: Some("Accessibility permission required".into()),
                input_monitoring: false,
            })
        );
        assert!(needs_permission_retry(&s));
    }

    #[test]
    fn clean_installed_and_starting_have_no_issue() {
        let installed = status(HotkeyStatusState::Installed, None, None);
        let starting = status(HotkeyStatusState::Starting, Some("Installing"), None);
        assert_eq!(classify_hotkey_status(&installed), None);
        assert_eq!(classify_hotkey_status(&starting), None);
        assert!(!needs_permission_retry(&installed));
        assert!(!needs_permission_retry(&starting));
    }
}
