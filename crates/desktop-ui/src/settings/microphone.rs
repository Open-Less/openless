use crate::{shell::Workspace, widgets::*};
use gpui::{prelude::*, *};
use openless_core::{MicrophoneDevice, PermissionState};

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum MicEmptyState {
    Checking,
    Denied,
    MissingDevice,
    Unknown,
}

/// Unified empty-device / permission state used by both Settings -> Microphone
/// and the system tray menu so `Unknown` and scan failures are never reported
/// as "No microphone detected".
pub(crate) fn classify_mic_empty_state(
    permission: Option<PermissionState>,
    scanning: bool,
    scanned: bool,
    load_failed: bool,
) -> MicEmptyState {
    if scanning && (permission.is_none() || !scanned) {
        return MicEmptyState::Checking;
    }
    match permission {
        Some(PermissionState::Denied | PermissionState::Restricted) => MicEmptyState::Denied,
        Some(
            PermissionState::NoDevice | PermissionState::Granted | PermissionState::Unsupported,
        ) => MicEmptyState::MissingDevice,
        Some(PermissionState::Unknown) => MicEmptyState::Unknown,
        None if load_failed || scanned => MicEmptyState::Unknown,
        None => MicEmptyState::Checking,
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum MicRowMode {
    Picker,
    CheckingPicker,
    Empty(MicEmptyState),
}

fn classify_mic_row_mode(
    permission: Option<PermissionState>,
    devices_empty: bool,
    loading: bool,
    load_failed: bool,
) -> MicRowMode {
    let permitted = permission.is_some_and(permission_allows_device_list);
    if permitted && !devices_empty {
        return MicRowMode::Picker;
    }
    if loading && permission.is_none() {
        return MicRowMode::CheckingPicker;
    }
    MicRowMode::Empty(classify_mic_empty_state(
        permission,
        loading,
        permission.is_some() || load_failed,
        load_failed,
    ))
}

#[derive(Default)]
pub(super) struct Microphone {
    generation: u64,
    pub(super) devices: Vec<MicrophoneDevice>,
    pub(super) permission: Option<PermissionState>,
    pub(super) loading: bool,
    pub(super) load_error: Option<SharedString>,
}

pub(super) fn permission_allows_device_list(permission: PermissionState) -> bool {
    matches!(
        permission,
        PermissionState::Granted | PermissionState::Unsupported
    ) || (cfg!(target_os = "linux") && permission == PermissionState::Unknown)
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
                let devices = if permission_allows_device_list(permission) {
                    api.microphone_devices().await?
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
                        mic.devices.clear();
                        mic.permission = None;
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
        #[cfg(target_os = "macos")]
        let permitted = mic.permission.is_some_and(permission_allows_device_list);
        let mode = classify_mic_row_mode(
            mic.permission,
            mic.devices.is_empty(),
            mic.loading,
            mic.load_error.is_some(),
        );
        let control = match mode {
            MicRowMode::Picker => {
            let current = self.prefs.microphone_device_name.clone();
            let has_current = !current.is_empty() && mic.devices.iter().any(|d| d.name == current);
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
                    .map(|device| (SharedString::from(device.name.clone()), device.name == current)),
            );
            let names: Vec<String> = std::iter::once(String::new())
                .chain(mic.devices.iter().map(|device| device.name.clone()))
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
            }
            MicRowMode::CheckingPicker => {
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
            }
            MicRowMode::Empty(empty_state) => {
                let retry_load = matches!(empty_state, MicEmptyState::MissingDevice)
                    || (empty_state == MicEmptyState::Unknown && mic.permission.is_none());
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
            }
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
                id: "smart-mic-recording-banner".into(),
                body: self.prefs.smart_microphone_enabled.then(|| {
                    row()
                        .w_full()
                        .mt(dp(8.))
                        .p(dp(12.))
                        .gap(dp(10.))
                        .rounded(radius::inner(radius::CARD, 16.))
                        .bg(p.subtle)
                        .child(
                            paragraph(self.t("settings.smartMic.recordingBanner"), 12.5, p.text)
                                .flex_1(),
                        )
                        .child(
                            p.button("open-smart-mic", self.t("settings.smartMic.manageLink"))
                                .on_press(self.click(cx, |s, _, cx| {
                                    s.route_settings("advanced", "smartMicrophone", cx)
                                })),
                        )
                }),
            })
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

#[cfg(test)]
mod tests {
    use super::{MicEmptyState, MicRowMode, classify_mic_empty_state, classify_mic_row_mode};
    use openless_core::PermissionState;

    #[test]
    fn mic_row_mode_aligns_empty_granted_and_failed_scans_with_tray() {
        assert_eq!(
            classify_mic_row_mode(Some(PermissionState::Granted), false, false, false),
            MicRowMode::Picker
        );
        assert_eq!(
            classify_mic_row_mode(Some(PermissionState::Granted), true, false, false),
            MicRowMode::Empty(MicEmptyState::MissingDevice)
        );
        assert_eq!(
            classify_mic_row_mode(Some(PermissionState::Unsupported), true, false, false),
            MicRowMode::Empty(MicEmptyState::MissingDevice)
        );
        assert_eq!(
            classify_mic_row_mode(None, true, true, false),
            MicRowMode::CheckingPicker
        );
        assert_eq!(
            classify_mic_row_mode(None, true, false, true),
            MicRowMode::Empty(MicEmptyState::Unknown)
        );
        assert_eq!(
            classify_mic_row_mode(Some(PermissionState::Unknown), true, false, false),
            MicRowMode::Empty(MicEmptyState::Unknown)
        );
    }

    #[test]
    fn mic_empty_state_never_maps_unknown_or_error_to_missing_device() {
        assert_eq!(
            classify_mic_empty_state(None, true, false, false),
            MicEmptyState::Checking
        );
        assert_eq!(
            classify_mic_empty_state(None, false, false, false),
            MicEmptyState::Checking
        );
        assert_eq!(
            classify_mic_empty_state(Some(PermissionState::Unknown), false, true, false),
            MicEmptyState::Unknown
        );
        assert_eq!(
            classify_mic_empty_state(None, false, true, true),
            MicEmptyState::Unknown
        );
        assert_eq!(
            classify_mic_empty_state(Some(PermissionState::Denied), false, true, false),
            MicEmptyState::Denied
        );
        assert_eq!(
            classify_mic_empty_state(Some(PermissionState::Restricted), false, true, false),
            MicEmptyState::Denied
        );
        assert_eq!(
            classify_mic_empty_state(Some(PermissionState::NoDevice), false, true, false),
            MicEmptyState::MissingDevice
        );
        assert_eq!(
            classify_mic_empty_state(Some(PermissionState::Granted), false, true, false),
            MicEmptyState::MissingDevice
        );
        assert_eq!(
            classify_mic_empty_state(Some(PermissionState::Unsupported), false, true, false),
            MicEmptyState::MissingDevice
        );
    }
}
