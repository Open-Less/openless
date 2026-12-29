use super::*;
use openless_core::{SmartMicFallbackReason, SmartMicStatus, select_participating_devices};

impl Workspace {
    fn smart_mic_fallback_text(&self, status: &SmartMicStatus) -> Option<SharedString> {
        if status.healthy_count == 0 {
            return Some(self.t("desktop.smartMicBadgeLost"));
        }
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

    pub(in crate::settings) fn smart_mic_status(&self) -> Div {
        let p = self.p;
        let v = &self.prefs;
        let mic = &self.settings.mic;
        let enabled = v.smart_microphone_enabled;
        let permitted = mic
            .permission
            .is_some_and(crate::settings::microphone::permission_allows_device_list);
        let preferred = (!v.microphone_device_name.trim().is_empty())
            .then_some(v.microphone_device_name.as_str());
        let participating = select_participating_devices(
            &mic.devices,
            preferred,
            &v.smart_microphone_excluded_devices,
        );
        let latest = self.desktop.core.latest_smart_mic_status();
        let live_status = latest
            .as_ref()
            .filter(|(session, _)| session.is_some() && *session == self.overlay.audio)
            .map(|(_, status)| status);
        let amber = Hsla::from(rgb(if p.dark { 0xf59e0b } else { 0xb45309 }));

        if !enabled && live_status.is_none() {
            row()
                .w_full()
                .pt(dp(8.))
                .child(paragraph(self.t("settings.smartMic.statusOff"), 12.5, p.muted).flex_1())
        } else if let Some(status) = live_status {
            let device = status
                .active_device
                .clone()
                .unwrap_or_else(|| self.t("settings.recording.microphoneDefault").to_string());
            let fallback_note = self.smart_mic_fallback_text(status);
            col()
                .w_full()
                .pt(dp(8.))
                .gap(dp(6.))
                .child(
                    row()
                        .gap(dp(8.))
                        .child(icon(
                            "mic",
                            14.,
                            if status.is_fallback() { amber } else { p.blue },
                        ))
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
            let last_summary = latest.as_ref().and_then(|(_, status)| {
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
                .pt(dp(8.))
                .gap(dp(6.))
                .child(paragraph(summary, 12.5, if warn { amber } else { p.text }))
                .when_some(last_summary, |d, (line, fallback)| {
                    d.child(paragraph(line, 12., p.muted))
                        .when_some(fallback, |d, note| d.child(paragraph(note, 12., amber)))
                })
        }
    }

    pub(super) fn smart_mic_settings(&self, cx: &Context<Self>) -> Div {
        let p = self.p;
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

        col()
            .gap(dp(16.))
            .child(self.microphone_card(cx))
            .child(scope_card)
    }
}
