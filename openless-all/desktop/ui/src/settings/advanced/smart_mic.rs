use super::*;
use openless_core::{
    select_participating_devices, PermissionState, SmartMicFallbackReason, SmartMicStatus,
};

impl Workspace {
    fn smart_mic_fallback_text(&self, status: &SmartMicStatus) -> Option<SharedString> {
        let reason = status.fallback_reason?;
        let device = status
            .active_device
            .clone()
            .unwrap_or_else(|| self.t("settings.recording.microphoneDefault").to_string());
        Some(match reason {
            SmartMicFallbackReason::SingleDevice => {
                self.t("settings.smartMic.fallbackReason.singleDevice")
            }
            SmartMicFallbackReason::PartialOpenFailed => self.lang.fmt(
                "settings.smartMic.fallbackReason.partialOpenFailed",
                &[
                    ("healthy", status.healthy_count.to_string()),
                    ("total", status.total_count.to_string()),
                ],
            ),
            SmartMicFallbackReason::DeviceDisconnected => self.lang.fmt(
                "settings.smartMic.fallbackReason.deviceDisconnected",
                &[("device", device)],
            ),
            SmartMicFallbackReason::FallbackToDefault => {
                self.t("settings.smartMic.fallbackReason.fallbackToDefault")
            }
        })
    }

    pub(super) fn smart_mic_settings(&self, cx: &Context<Self>) -> Div {
        let p = self.p;
        let v = &self.prefs;
        let mic = &self.settings.mic;
        let enabled = v.smart_microphone_enabled;
        let permitted = matches!(
            mic.permission,
            Some(PermissionState::Granted | PermissionState::Unsupported)
        );
        let preferred = (!v.microphone_device_name.trim().is_empty())
            .then_some(v.microphone_device_name.as_str());
        let participating = select_participating_devices(
            &mic.devices,
            preferred,
            &v.smart_microphone_excluded_devices,
        );
        let recording_active = self.overlay.audio.is_some();
        let live_status = recording_active
            .then(|| {
                self.smart_mic_status
                    .as_ref()
                    .filter(|(session, _)| *session == self.overlay.audio)
                    .map(|(_, status)| status)
            })
            .flatten();
        let active_device_now = live_status.and_then(|s| s.active_device.as_deref());
        let amber = Hsla::from(rgb(if p.dark { 0xf59e0b } else { 0xb45309 }));

        let status_banner = if !enabled {
            row()
                .w_full()
                .p(dp(12.))
                .rounded(radius::inner(radius::CARD, 16.))
                .bg(p.surface)
                .child(paragraph(self.t("settings.smartMic.statusOff"), 12.5, p.muted).flex_1())
        } else if let Some(status) = live_status {
            let device = status
                .active_device
                .clone()
                .unwrap_or_else(|| self.t("settings.recording.microphoneDefault").to_string());
            let fallback_note = self.smart_mic_fallback_text(status);
            let tint = if status.is_fallback() {
                amber.opacity(0.10)
            } else {
                p.subtle
            };
            col()
                .w_full()
                .p(dp(12.))
                .gap(dp(6.))
                .rounded(radius::inner(radius::CARD, 16.))
                .bg(tint)
                .child(
                    row()
                        .gap(dp(8.))
                        .child(icon("mic", 14., if status.is_fallback() { amber } else { p.blue }))
                        .child(
                            paragraph(
                                self.lang.fmt(
                                    "settings.smartMic.statusRecording",
                                    &[
                                        ("device", device),
                                        ("healthy", status.healthy_count.to_string()),
                                        ("total", status.total_count.to_string()),
                                    ],
                                ),
                                13.,
                                p.ink,
                            )
                            .flex_1(),
                        ),
                )
                .when_some(fallback_note, |d, note| {
                    d.child(paragraph(note, 12.5, amber))
                })
        } else {
            let (summary, warn) = if !permitted && mic.permission.is_some() {
                (self.t("settings.smartMic.permissionNeeded"), true)
            } else if participating.len() >= 2 {
                (
                    self.lang.fmt(
                        "settings.smartMic.statusReadyMulti",
                        &[("count", participating.len().to_string())],
                    ),
                    false,
                )
            } else if participating.len() == 1 {
                (self.t("settings.smartMic.statusReadySingle"), true)
            } else {
                (self.t("settings.smartMic.statusReadyNone"), true)
            };
            let last_summary = self.last_smart_mic_status.as_ref().and_then(|status| {
                let device = status.active_device.clone();
                let fallback = self.smart_mic_fallback_text(status);
                match (device, fallback) {
                    (Some(device), Some(fallback)) => Some((
                        self.lang
                            .fmt("settings.smartMic.statusLastSession", &[("device", device)]),
                        Some(fallback),
                    )),
                    (Some(device), None) => Some((
                        self.lang
                            .fmt("settings.smartMic.statusLastSession", &[("device", device)]),
                        None,
                    )),
                    (None, Some(fallback)) => Some((fallback, None)),
                    (None, None) => None,
                }
            });
            col()
                .w_full()
                .p(dp(12.))
                .gap(dp(6.))
                .rounded(radius::inner(radius::CARD, 16.))
                .bg(if warn { amber.opacity(0.09) } else { p.subtle })
                .child(paragraph(summary, 12.5, if warn { amber } else { p.text }))
                .when_some(last_summary, |d, (line, fallback)| {
                    d.child(paragraph(line, 12., p.muted))
                        .when_some(fallback, |d, note| d.child(paragraph(note, 12., amber)))
                })
        };

        let toggle_card = self
            .group_card("settings.advancedPages.smartMicrophoneTitle")
            .child(self.switch_row(
                "/smartMicrophoneEnabled",
                "settings.smartMic.enabledLabel",
                "settings.smartMic.enabledDesc",
                enabled,
                cx,
            ))
            .child(status_banner);

        let scope_card = self
            .group_card("settings.smartMic.scopeTitle")
            .child(paragraph(
                self.t("settings.smartMic.scopeBody"),
                12.5,
                p.secondary,
            ))
            .child(
                col()
                    .pt(dp(8.))
                    .gap(dp(4.))
                    .child(
                        label(self.t("settings.smartMic.fallbackTitle"), 13., p.ink)
                            .font_weight(FontWeight::SEMIBOLD),
                    )
                    .child(paragraph(
                        self.t("settings.smartMic.fallbackBody"),
                        12.5,
                        p.muted,
                    )),
            );

        let devices_body = enabled.then(|| {
            let mut card = self
                .group_card("settings.smartMic.devicesTitle")
                .child(
                    row()
                        .w_full()
                        .gap(dp(10.))
                        .child(
                            paragraph(self.t("settings.smartMic.devicesDesc"), 12.5, p.muted)
                                .flex_1(),
                        )
                        .child(
                            p.tool(
                                "refresh-smart-mic-devices",
                                "refresh",
                                self.t("emptyStates.tryAgain"),
                            )
                            .on_press(self.click(cx, |s, _, cx| s.load_devices(cx))),
                        ),
                );
            if !permitted {
                let button_title = self.t(if mic.loading {
                    "settings.permissions.checking"
                } else if mic.permission == Some(PermissionState::NoDevice) {
                    "emptyStates.noAccess.micMissingTitle"
                } else {
                    "emptyStates.noAccess.grantPermission"
                });
                card = card.child(
                    row()
                        .w_full()
                        .pt(dp(6.))
                        .gap(dp(10.))
                        .child(
                            paragraph(self.t("settings.smartMic.permissionNeeded"), 12.5, p.muted)
                                .flex_1(),
                        )
                        .child(
                            p.button("grant-smart-mic-perm", button_title).on_press(
                                self.click(cx, |s, _, cx| {
                                    if s.settings.mic.permission == Some(PermissionState::NoDevice)
                                    {
                                        s.load_devices(cx)
                                    } else {
                                        s.request_permission(true, cx)
                                    }
                                }),
                            ),
                        ),
                );
            } else if mic.devices.is_empty() {
                card = card.child(
                    div()
                        .pt(dp(6.))
                        .child(paragraph(
                            self.t("settings.smartMic.devicesEmpty"),
                            12.5,
                            p.muted,
                        )),
                );
            } else {
                for (i, device) in mic.devices.iter().enumerate() {
                    let name = device.name.clone();
                    let included = !v
                        .smart_microphone_excluded_devices
                        .iter()
                        .any(|item| item.trim() == name.trim());
                    let is_preferred = preferred.is_some_and(|pref| pref == name.as_str());
                    let is_active = active_device_now == Some(name.as_str());
                    let device_name_for_toggle = name.clone();
                    let switch = self.switch_control(
                        SharedString::from(format!("smart-mic-device-{i}")),
                        SharedString::from(name.clone()),
                        included,
                        cx,
                        move |s, include, _, cx| {
                            let mut excluded = s.prefs.smart_microphone_excluded_devices.clone();
                            let trimmed = device_name_for_toggle.trim();
                            excluded.retain(|item| item.trim() != trimmed);
                            if !include {
                                excluded.push(device_name_for_toggle.clone());
                            }
                            s.edit("/smartMicrophoneExcludedDevices", json!(excluded), cx);
                        },
                    );
                    card = card.child(
                        row()
                            .w_full()
                            .min_h(dp(44.))
                            .gap(dp(10.))
                            .child(
                                row()
                                    .flex_1()
                                    .min_w_0()
                                    .gap(dp(8.))
                                    .flex_wrap()
                                    .child(
                                        label(SharedString::from(name), 13.5, p.ink)
                                            .font_weight(FontWeight::MEDIUM),
                                    )
                                    .when(is_active, |d| {
                                        d.child(
                                            p.badge(self.t("settings.smartMic.deviceActiveTag"))
                                                .bg(p.subtle)
                                                .text_color(p.blue),
                                        )
                                    })
                                    .when(is_preferred, |d| {
                                        d.child(
                                            p.badge(self.t("settings.smartMic.devicePreferredTag")),
                                        )
                                    })
                                    .when(device.is_default, |d| {
                                        d.child(
                                            p.badge(self.t("settings.smartMic.deviceDefaultTag")),
                                        )
                                    }),
                            )
                            .child(switch),
                    );
                }
            }
            if let Some(err) = mic.load_error.clone() {
                card = card.child(paragraph(err, 12.5, p.red));
            }
            card
        });

        col()
            .gap(dp(14.))
            .child(toggle_card)
            .child(crate::motion::Disclosure {
                id: "smart-mic-devices-card".into(),
                body: devices_body,
            })
            .child(scope_card)
    }
}
