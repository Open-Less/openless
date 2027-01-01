use crate::{shell::Workspace, widgets::*};
use gpui::{prelude::*, *};
use openless_core::permissions::{
    PermissionTarget,
    microphone::{self, MicEmptyState, MicrophoneAvailability, MicrophoneInput as Input},
    permission_action,
};
use openless_core::{MicrophoneDevice, PermissionState};

pub(crate) mod selftest;

#[derive(Default)]
pub(super) struct Microphone {
    generation: u64,
    pub(super) devices: Vec<MicrophoneDevice>,
    pub(super) permission: Option<PermissionState>,
    pub(super) loading: bool,
    pub(super) load_error: Option<SharedString>,
}

impl Microphone {
    pub(super) fn leave(&mut self) {
        // A late permission/device scan must not repopulate a left page.
        *self = Self {
            generation: self.generation.wrapping_add(1),
            ..Default::default()
        };
    }
}

impl Workspace {
    pub fn load_devices(&mut self, observed: Option<PermissionState>, cx: &mut Context<Self>) {
        self.settings.mic.generation = self.settings.mic.generation.wrapping_add(1);
        self.settings.mic.loading = true;
        let generation = self.settings.mic.generation;
        let core = self.desktop.core.clone();
        self.work(
            cx,
            async move { Ok(core.scan_microphones(crate::DESKTOP, observed).await?) },
            move |s, result, _| {
                let mic = &mut s.settings.mic;
                if mic.generation != generation {
                    return;
                }
                mic.loading = false;
                match result {
                    Ok((permission, devices)) => {
                        mic.devices = Input::choices(devices);
                        mic.permission = Some(permission);
                        mic.load_error = None;
                    }
                    Err(e) => {
                        mic.devices.clear();
                        mic.permission = None;
                        mic.load_error = Some(s.lang.fmt(
                            "settings.recording.microphoneLoadError",
                            &[("message", e.to_string())],
                        ));
                    }
                }
            },
        );
    }

    pub(super) fn select_microphone_device(&mut self, name: &str, cx: &mut Context<Self>) {
        if self.prefs.microphone_device_name != name {
            self.edit("/microphoneDeviceName", name.to_owned(), cx);
        }
    }

    pub(super) fn microphone_row(&self, cx: &Context<Self>) -> Div {
        let p = self.p;
        let mic = &self.settings.mic;
        #[cfg(target_os = "macos")]
        let permitted = mic
            .permission
            .is_some_and(|permission| crate::DESKTOP.allows_device_list(permission));
        let mode = microphone::availability(
            crate::DESKTOP,
            mic.permission,
            mic.devices.is_empty(),
            mic.loading,
            mic.load_error.is_some(),
        );
        let control = match mode {
            MicrophoneAvailability::Devices => {
                let current =
                    Input::selected(&self.prefs.microphone_device_name, &mic.devices).name();
                let default_label = self.t("settings.recording.microphoneDefault");
                let selected_label = current.as_ref().map_or_else(
                    || default_label.clone(),
                    |name| SharedString::from(name.clone()),
                );
                let mut entries = vec![(default_label, current.is_none())];
                entries.extend(mic.devices.iter().map(|device| {
                    (
                        SharedString::from(device.name.clone()),
                        current.as_ref() == Some(&device.name),
                    )
                }));
                let names: Vec<String> = std::iter::once(String::new())
                    .chain(mic.devices.iter().map(|device| device.name.clone()))
                    .collect();
                div()
                    .w(dp(220.))
                    .max_w_full()
                    .flex_shrink_0()
                    .child(
                        self.dropdown(
                            crate::ui::Dropdown::new(
                                "microphone-device",
                                selected_label.clone(),
                                entries,
                            )
                            .named(format!(
                                "{} · {selected_label}",
                                self.t("settings.recording.microphoneLabel")
                            ))
                            .fill(p.bg),
                            cx.weak_entity(),
                            move |s, index, _, cx| {
                                if let Some(name) = names.get(index) {
                                    s.select_microphone_device(name, cx);
                                }
                            },
                        ),
                    )
                    .into_any_element()
            }
            MicrophoneAvailability::Checking
            | MicrophoneAvailability::Empty(MicEmptyState::Checking) => {
                let checking = self.t("settings.permissions.checking");
                div()
                    .w(dp(220.))
                    .max_w_full()
                    .flex_shrink_0()
                    .opacity(0.6)
                    .child(
                        self.dropdown(
                            crate::ui::Dropdown::new(
                                "microphone-device",
                                checking.clone(),
                                vec![(checking, true)],
                            )
                            .fill(p.bg),
                            cx.weak_entity(),
                            |_, _, _, _| {},
                        ),
                    )
                    .into_any_element()
            }
            MicrophoneAvailability::Empty(empty_state) => {
                let observed = mic.permission;
                let retry_load = empty_state.can_retry_scan(observed);
                let action = permission_action(observed, mic.loading);
                let title = self.t(if mic.loading {
                    "settings.permissions.checking"
                } else {
                    match empty_state {
                        MicEmptyState::Checking => "settings.permissions.checking",
                        MicEmptyState::MissingDevice => "emptyStates.noAccess.micMissingTitle",
                        MicEmptyState::Unknown if mic.permission.is_none() => "common.retry",
                        MicEmptyState::Denied | MicEmptyState::Unknown => {
                            "emptyStates.noAccess.grantPermission"
                        }
                    }
                });
                p.morph(
                    "devices-morph",
                    p.control("devices")
                        .bg(p.surface)
                        .named(title.clone())
                        .on_press(self.click(cx, move |s, _, cx| {
                            if retry_load {
                                s.load_devices(None, cx)
                            } else {
                                s.activate_permission(
                                    PermissionTarget::Microphone,
                                    action,
                                    observed,
                                    cx,
                                )
                            }
                        })),
                    title,
                    p.text,
                )
                .leading("mic", 14., p.muted)
                .busy(mic.loading)
                .into_any_element()
            }
        };

        let actions = row().w_full().gap(dp(6.)).flex_wrap().child(control);
        #[cfg(target_os = "macos")]
        let actions = actions.child(div().flex_1()).child(
            p.button("mic-modes", self.t("desktop.micModes")).when_else(
                permitted,
                |d| {
                    d.on_press(self.click(cx, |s, _, cx| {
                        if s.desktop.platform.microphone_modes().is_err() {
                            s.toast_status(
                                s.t("common.operationFailed"),
                                crate::ui::ToastTone::Error,
                                cx,
                            );
                        }
                    }))
                },
                |d| d.opacity(0.45).cursor_default(),
            ),
        );
        let actions = actions.child(
            p.tool("refresh-devices", "refresh", self.t("emptyStates.tryAgain"))
                .on_press(self.click(cx, |s, _, cx| s.load_devices(None, cx))),
        );
        col()
            .w_full()
            .child(self.setting_row(
                self.t("settings.recording.microphoneLabel"),
                self.t("settings.recording.microphoneDesc"),
                actions,
                true,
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
                                .on_press(self.click(cx, |s, _, cx| s.load_devices(None, cx))),
                        )
                }),
            })
    }
}

#[cfg(test)]
mod tests {
    use super::Input;
    use openless_core::MicrophoneDevice;

    #[test]
    fn duplicate_names_collapse_and_keep_default_identity() {
        let device = |name: &str, is_default| MicrophoneDevice {
            id: name.into(),
            name: name.into(),
            is_default,
        };
        let options = Input::choices(vec![
            device("Desk", false),
            device("", false),
            device("Desk", true),
            device("USB", false),
        ]);
        assert_eq!(options, [device("Desk", true), device("USB", false)]);
        assert_eq!(
            Input::selected("Desk", &options),
            Input::Named("Desk".into())
        );
        assert_eq!(Input::selected("", &options), Input::Default);
        assert_eq!(Input::selected("Disconnected", &options), Input::Default);
    }

    #[test]
    fn late_scan_is_invalidated_when_leaving_the_page() {
        let mut mic = super::Microphone {
            loading: true,
            ..Default::default()
        };
        let scan = mic.generation;
        mic.leave();
        assert_ne!(scan, mic.generation);
        assert!(!mic.loading);
        assert!(mic.devices.is_empty());
        assert!(mic.permission.is_none());
    }
}
