use crate::{shell::Workspace, widgets::*};
use gpui::{prelude::*, *};
use openless_core::PermissionState;

#[derive(Default)]
pub(super) struct Microphone {
    generation: u64,
    devices: Vec<String>,
    permission: Option<PermissionState>,
    loading: bool,
}

impl Workspace {
    pub fn load_devices(&mut self, cx: &mut Context<Self>) {
        self.settings.mic.generation += 1;
        self.settings.mic.loading = true;
        let generation = self.settings.mic.generation;
        let core = self.desktop.core.clone();
        self.work(
            cx,
            async move {
                let api = &core.services().platform;
                let permission = api.microphone_permission().await?.microphone;
                let devices = if matches!(
                    permission,
                    PermissionState::Granted | PermissionState::Unsupported
                ) {
                    api.microphone_devices()
                        .await?
                        .into_iter()
                        .map(|device| device.name)
                        .collect()
                } else {
                    Vec::new()
                };
                Ok((permission, devices))
            },
            move |s, result, cx| {
                let mic = &mut s.settings.mic;
                if mic.generation != generation {
                    return;
                }
                mic.loading = false;
                match result {
                    Ok((permission, devices)) => {
                        mic.devices = devices;
                        mic.permission = Some(permission)
                    }
                    Err(e) => s.toast(
                        s.lang.fmt(
                            "settings.recording.microphoneLoadError",
                            &[("message", e.to_string())],
                        ),
                        true,
                        cx,
                    ),
                }
            },
        );
    }

    pub(super) fn microphone_row(&self, cx: &Context<Self>) -> Div {
        let p = self.p;
        let mic = &self.settings.mic;
        let permitted = matches!(
            mic.permission,
            Some(PermissionState::Granted | PermissionState::Unsupported)
        );
        let pending = mic.loading && mic.permission.is_none();
        let control = if permitted {
            let current = self.prefs.microphone_device_name.clone();
            let has_current = !current.is_empty() && mic.devices.contains(&current);
            let default_label = self.t("settings.recording.microphoneDefault");
            let selected_label = if has_current {
                SharedString::from(current.clone())
            } else {
                default_label.clone()
            };
            let mut entries = vec![(default_label, !has_current)];
            entries.extend(
                mic.devices
                    .iter()
                    .map(|name| (SharedString::from(name.clone()), name == &current)),
            );
            let names: Vec<String> = std::iter::once(String::new())
                .chain(mic.devices.iter().cloned())
                .collect();
            self.picker_select(
                "microphone-device".into(),
                format!(
                    "{} · {selected_label}",
                    self.t("settings.recording.microphoneLabel")
                )
                .into(),
                selected_label,
                false,
                Some(p.bg),
                entries,
                cx,
                move |s, index, _, cx| {
                    if let Some(name) = names.get(index)
                        && s.prefs.microphone_device_name != *name
                    {
                        s.edit("/microphoneDeviceName", name.clone(), cx);
                    }
                },
            )
        } else if pending {
            row()
                .id("microphone-device-loading")
                .h(dp(32.))
                .w(dp(140.))
                .px(dp(12.))
                .gap(dp(8.))
                .justify_between()
                .rounded(radius::md())
                .bg(p.bg)
                .border_1()
                .border_color(p.line)
                .opacity(0.6)
                .child(
                    div()
                        .flex_1()
                        .min_w_0()
                        .truncate()
                        .text_size(dp(13.))
                        .font_weight(FontWeight::MEDIUM)
                        .text_color(p.muted)
                        .child(self.t("settings.permissions.checking")),
                )
                .child(icon("chevDown", 12., p.muted))
                .into_any_element()
        } else {
            let title = self.t(if mic.loading {
                "settings.permissions.checking"
            } else if mic.permission == Some(PermissionState::NoDevice) {
                "emptyStates.noAccess.micMissingTitle"
            } else {
                "emptyStates.noAccess.grantPermission"
            });
            p.button("devices", title)
                .child(icon("mic", 14., p.muted))
                .on_press(self.click(cx, move |s, _, cx| {
                    if s.settings.mic.permission == Some(PermissionState::NoDevice) {
                        s.load_devices(cx)
                    } else {
                        s.request_permission(true, cx)
                    }
                }))
                .into_any_element()
        };

        let mut actions = row().gap(dp(6.)).child(control);
        #[cfg(target_os = "macos")]
        if permitted || pending {
            actions = actions.child(
                p.button("mic-modes", self.t("desktop.micModes"))
                    .when_else(
                        permitted,
                        |d| {
                            d.on_press(self.click(cx, |s, _, cx| {
                                if s.desktop.platform.microphone_modes().is_err() {
                                    s.toast(s.t("common.operationFailed"), true, cx);
                                }
                            }))
                        },
                        |d| d.opacity(0.45).cursor_default(),
                    ),
            );
        }
        actions = actions.child(
            p.tool("refresh-devices", "refresh", self.t("emptyStates.tryAgain"))
                .on_press(self.click(cx, |s, _, cx| s.load_devices(cx))),
        );
        self.setting(
            "settings.recording.microphoneLabel",
            "settings.recording.microphoneDesc",
            actions,
        )
    }
}
