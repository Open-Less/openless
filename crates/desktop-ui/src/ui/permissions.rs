use crate::shell::{Page, Workspace};
use crate::ui::ToastTone;
use gpui::{Context, SharedString};
use openless_core::{
    DesktopPlatform, PermissionState,
    permissions::{AfterPrompt, PermissionAction, PermissionTarget, Prompt},
};

pub(crate) fn permission_pane(target: PermissionTarget) -> &'static str {
    match target {
        PermissionTarget::Microphone => "microphone",
        PermissionTarget::Accessibility => "accessibility",
    }
}

fn resolve_action(
    target: PermissionTarget,
    action: PermissionAction,
    observed: Option<PermissionState>,
    platform: DesktopPlatform,
    scoped: impl FnOnce() -> bool,
) -> PermissionAction {
    if action != PermissionAction::Request {
        return action;
    }
    match target.prompt(platform, observed, scoped()) {
        Prompt::NoDevice => PermissionAction::None,
        Prompt::OpenSettings => PermissionAction::OpenSettings,
        Prompt::Request => PermissionAction::Request,
    }
}

impl Workspace {
    pub(crate) fn activate_permission(
        &mut self,
        target: PermissionTarget,
        action: PermissionAction,
        observed: Option<PermissionState>,
        cx: &mut Context<Self>,
    ) {
        match resolve_action(target, action, observed, crate::DESKTOP, || {
            self.desktop.platform.scoped_app_access()
        }) {
            PermissionAction::Manage | PermissionAction::OpenSettings => {
                return self.open_permission_settings(permission_pane(target), cx);
            }
            PermissionAction::Retry => return self.check_permissions(cx),
            PermissionAction::None => return,
            PermissionAction::Request => {}
        }
        if !self.settings.privacy.begin_prompt(target) {
            return;
        }
        let core = self.desktop.core.clone();
        self.work(
            cx,
            async move {
                Ok(core
                    .request_desktop_permission(crate::DESKTOP, target)
                    .await?)
            },
            move |s, result, cx| {
                let error = result
                    .as_ref()
                    .err()
                    .map(|e| SharedString::from(e.to_string()));
                let privacy_visible = s.page == Page::Settings && s.settings.section == "privacy";
                let completed = s.settings.privacy.finish_prompt(error, privacy_visible);
                if let Some(message) = completed.toast {
                    s.toast_status(message, ToastTone::Error, cx);
                } else if matches!(result, Ok(AfterPrompt::OpenSettings)) {
                    s.open_permission_settings(permission_pane(target), cx);
                }
                // Native macOS requests publish PermissionChanged with the observed state.
                // A focus/device change while the panel was open still deserves its own read.
                if completed.refresh || (result.is_ok() && !cfg!(target_os = "macos")) {
                    s.check_permissions(cx);
                }
            },
        );
        cx.notify()
    }

    pub(crate) fn open_permission_settings(&mut self, pane: &str, cx: &mut Context<Self>) {
        #[cfg(target_os = "macos")]
        {
            let url = match pane {
                "microphone" => {
                    "x-apple.systempreferences:com.apple.preference.security?Privacy_Microphone"
                }
                "accessibility" => {
                    "x-apple.systempreferences:com.apple.preference.security?Privacy_Accessibility"
                }
                "input_monitoring" => {
                    "x-apple.systempreferences:com.apple.preference.security?Privacy_ListenEvent"
                }
                "speech" => {
                    "x-apple.systempreferences:com.apple.preference.security?Privacy_SpeechRecognition"
                }
                _ => "x-apple.systempreferences:com.apple.preference.security?Privacy",
            };
            cx.open_url(url);
            if pane == "accessibility"
                && self.settings.privacy.accessibility
                    != Some(openless_core::PermissionState::Granted)
            {
                self.desktop.platform.permission_guide()
            }
        }
        #[cfg(windows)]
        cx.open_url(if pane == "microphone" {
            "ms-settings:privacy-microphone"
        } else {
            "ms-settings:easeofaccess"
        });
        #[cfg(target_os = "linux")]
        if let Err(error) = self
            .desktop
            .core
            .request_host_action(openless_core::HostAction::OpenSystemSettings(pane.into()))
        {
            self.toast_status(error.to_string(), ToastTone::Error, cx);
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use openless_core::permissions::permission_action;

    #[test]
    fn permission_requests_follow_the_observation_and_platform() {
        use DesktopPlatform::{MacOs, Windows};
        use PermissionAction::{OpenSettings, Request};
        use PermissionState::{Denied, NoDevice, Unknown};
        let mic = PermissionTarget::Microphone;
        for (platform, observed, expected) in [
            (MacOs, Denied, OpenSettings),
            (MacOs, Unknown, Request),
            (MacOs, NoDevice, PermissionAction::None),
            (Windows, Unknown, OpenSettings),
        ] {
            let action = permission_action(Some(observed), false);
            assert_eq!(
                resolve_action(mic, action, Some(observed), platform, || {
                    assert_eq!(action, Request, "only requests need scoped access");
                    false
                }),
                expected
            );
        }
    }
}
