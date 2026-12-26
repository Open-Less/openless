use crate::{shell::Workspace, widgets::*};
use gpui::{prelude::*, *};
use openless_core::PermissionState;

#[derive(Default)]
pub(super) struct Microphone {
    generation: u64,
    devices: Vec<String>,
    permission: Option<PermissionState>,
    loading: bool,
    load_error: Option<SharedString>,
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
                let permission = api.permission_snapshot().await?.microphone;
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
                        mic.permission = Some(permission);
                        mic.load_error = None;
                    }
                    Err(e) => {
                        mic.load_error = Some(s.lang.fmt(
                            "settings.recording.microphoneLoadError",
                            &[("message", e.to_string())],
                        ));
                    }
                }
                let _ = cx;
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
            div()
                .w(dp(220.))
                .max_w_full()
                .flex_shrink_0()
                .child(self.picker_select(
                    "microphone-device".into(),
                    format!(
                        "{} · {selected_label}",
                        self.t("settings.recording.microphoneLabel")
                    )
                    .into(),
                    selected_label,
                    true,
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
                ))
                .into_any_element()
        } else if pending {
            let checking = self.t("settings.permissions.checking");
            div()
                .w(dp(220.))
                .max_w_full()
                .flex_shrink_0()
                .opacity(0.6)
                .child(self.picker_select(
                    "microphone-device".into(),
                    checking.clone(),
                    checking.clone(),
                    true,
                    Some(p.bg),
                    vec![(checking, true)],
                    cx,
                    |_, _, _, _| {},
                ))
                .into_any_element()
        } else {
            let title = self.t(if mic.loading {
                "settings.permissions.checking"
            } else if mic.permission == Some(PermissionState::NoDevice) {
                "emptyStates.noAccess.micMissingTitle"
            } else {
                "emptyStates.noAccess.grantPermission"
            });
            p.morph(
                "devices-morph",
                p.control("devices")
                    .bg(p.surface)
                    .named(title.clone())
                    .on_press(self.click(cx, move |s, _, cx| {
                        if s.settings.mic.permission == Some(PermissionState::NoDevice) {
                            s.load_devices(cx)
                        } else {
                            s.request_permission(true, cx)
                        }
                    })),
                title,
                p.text,
            )
            .leading("mic", 14., p.muted)
            .busy(mic.loading)
            .into_any_element()
        };

        let actions = row().gap(dp(6.)).child(control);
        #[cfg(target_os = "macos")]
        let actions = actions.child(p.button("mic-modes", self.t("desktop.micModes")).when_else(
            permitted,
            |d| {
                d.on_press(self.click(cx, |s, _, cx| {
                    if s.desktop.platform.microphone_modes().is_err() {
                        s.toast(s.t("common.operationFailed"), true, cx);
                    }
                }))
            },
            |d| d.opacity(0.45).cursor_default(),
        ));
        col()
            .w_full()
            .child(self.setting(
                "settings.recording.microphoneLabel",
                "settings.recording.microphoneDesc",
                actions,
            ))
            .child(crate::motion::Disclosure {
                id: "mic-load-error".into(),
                body: mic.load_error.clone().map(|err| {
                    row()
                        .w_full()
                        .pt(dp(6.))
                        .gap(dp(10.))
                        .child(paragraph(err, 12.5, p.red).flex_1())
                        .child(
                            p.button("retry-mic-load", self.t("emptyStates.tryAgain"))
                                .on_press(self.click(cx, |s, _, cx| s.load_devices(cx))),
                        )
                }),
            })
    }
}
