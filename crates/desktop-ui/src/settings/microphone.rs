use crate::{shell::Workspace, widgets::*};
use gpui::{prelude::*, *};
use openless_core::{MicrophoneDevice, PermissionState};

pub(crate) mod selftest;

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
    Devices,
    Checking,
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
        return MicRowMode::Devices;
    }
    if loading && permission.is_none() {
        return MicRowMode::Checking;
    }
    MicRowMode::Empty(classify_mic_empty_state(
        permission,
        loading,
        permission.is_some() || load_failed,
        load_failed,
    ))
}

#[derive(Clone, Debug, PartialEq, Eq)]
enum Input {
    Default,
    Named(String),
}

impl Input {
    // Desktop preferences identify a device by name. The same endpoint may
    // be enumerated twice, but it must never own two selected rows or meters.
    fn choices(devices: Vec<MicrophoneDevice>) -> Vec<MicrophoneDevice> {
        let mut choices = Vec::<MicrophoneDevice>::new();
        for device in devices {
            if device.name.trim().is_empty() {
                continue;
            }
            if let Some(previous) = choices.iter_mut().find(|d| d.name == device.name) {
                previous.is_default |= device.is_default;
            } else {
                choices.push(device);
            }
        }
        choices
    }

    fn selected(preferred: &str, devices: &[MicrophoneDevice]) -> Self {
        if !preferred.trim().is_empty() && devices.iter().any(|d| d.name == preferred) {
            Self::Named(preferred.to_owned())
        } else {
            Self::Default
        }
    }

    fn name(&self) -> Option<String> {
        match self {
            Self::Default => None,
            Self::Named(name) => Some(name.clone()),
        }
    }
}

const BAR_COUNT: usize = 19;

#[derive(Default)]
struct Waveform {
    bars: [u8; BAR_COUNT],
}

impl Waveform {
    fn push(&mut self, rms: Option<f32>, reduced: bool) -> bool {
        let before = self.bars;
        if let Some(rms) = rms.filter(|value| value.is_finite()) {
            // Soft speech occupies only a small part of the PCM range.
            let amplitude = ((rms - 0.001) * 5.).clamp(0., 1.).sqrt();
            let height = (amplitude * 18.).round() as u8;
            if reduced {
                self.bars.fill(height);
            } else {
                self.bars.rotate_left(1);
                self.bars[BAR_COUNT - 1] = height;
            }
        } else {
            self.bars.fill(0);
        }
        before != self.bars
    }
}

struct LevelBars {
    waveform: Waveform,
    color: Hsla,
}

impl Render for LevelBars {
    fn render(&mut self, _: &mut Window, _: &mut Context<Self>) -> impl IntoElement {
        let color = self.color;
        let bars = self.waveform.bars;
        canvas(
            |_, _, _| (),
            move |bounds, _, w, _| {
                let pitch = f32::from(bounds.size.width) / BAR_COUNT as f32;
                let width = px((pitch * 0.56).max(1.));
                for (index, bar) in bars.into_iter().enumerate() {
                    let height = bounds.size.height * ((2. + f32::from(bar)) / 22.);
                    let origin = point(
                        bounds.left() + px((index as f32 + 0.5) * pitch) - width * 0.5,
                        bounds.center().y - height * 0.5,
                    );
                    w.paint_quad(
                        fill(
                            Bounds::new(origin, size(width, height)),
                            color.opacity(if bar == 0 { 0.35 } else { 0.88 }),
                        )
                        .corner_radii(width * 0.5),
                    );
                }
            },
        )
        .w(dp(76.))
        .h(dp(22.))
        .flex_shrink_0()
    }
}

struct Preview {
    device: Input,
    reader: Option<openless_core::MicrophoneLevelReader>,
    bars: Option<Entity<LevelBars>>,
    _poll: Option<Task<()>>,
    _activation: Subscription,
}

#[derive(Default)]
pub(super) struct Microphone {
    generation: u64,
    pub(super) devices: Vec<MicrophoneDevice>,
    pub(super) permission: Option<PermissionState>,
    pub(super) loading: bool,
    pub(super) load_error: Option<SharedString>,
    preview: Option<Preview>,
    preview_error: Option<SharedString>,
    capturing: bool,
}

pub(super) fn permission_allows_device_list(permission: PermissionState) -> bool {
    matches!(
        permission,
        PermissionState::Granted | PermissionState::Unsupported
    ) || (cfg!(target_os = "linux") && permission == PermissionState::Unknown)
}

fn permission_allows_preview(permission: Option<PermissionState>, native_linux: bool) -> bool {
    permission == Some(PermissionState::Granted)
        || (native_linux && permission == Some(PermissionState::Unsupported))
}

impl Microphone {
    pub(super) fn leave(&mut self) {
        // A late permission/device scan must not reopen the input after navigation.
        *self = Self {
            generation: self.generation.wrapping_add(1),
            ..Default::default()
        };
    }

    fn stop(&mut self) {
        self.preview = None;
        self.preview_error = None;
    }

    fn desired_input(&self, preferred: &str, visible: bool) -> Option<Input> {
        (visible
            && !self.capturing
            && !self.loading
            && !self.devices.is_empty()
            && permission_allows_preview(self.permission, cfg!(target_os = "linux")))
        .then(|| Input::selected(preferred, &self.devices))
    }
}

impl Workspace {
    pub(super) fn mic_capture_changed(&mut self, cx: &mut Context<Self>) {
        let mic = &mut self.settings.mic;
        let capturing = self.overlay.audio.is_some();
        if mic.capturing != capturing {
            mic.capturing = capturing;
            if capturing {
                mic.stop();
            }
            cx.notify();
        }
    }

    pub(super) fn sync_mic_preview(
        &mut self,
        visible: bool,
        w: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let platform = self.desktop.core.services().platform.clone();
        self.reconcile_mic_preview(visible && w.is_window_active(), w, cx, |device| {
            platform.microphone_preview(device)
        });
    }

    fn reconcile_mic_preview(
        &mut self,
        visible: bool,
        w: &mut Window,
        cx: &mut Context<Self>,
        open: impl FnOnce(Option<String>) -> Option<openless_core::MicrophoneLevelReader>,
    ) {
        let mic = &mut self.settings.mic;
        mic.capturing = self.overlay.audio.is_some();
        let desired =
            mic.desired_input(&self.prefs.microphone_device_name, visible && !self.hidden);
        if mic.preview.as_ref().map(|preview| &preview.device) == desired.as_ref() {
            if let Some(bars) = mic.preview.as_ref().and_then(|v| v.bars.as_ref())
                && bars.read(cx).color != self.p.blue
            {
                bars.update(cx, |bars, cx| {
                    bars.color = self.p.blue;
                    cx.notify();
                });
            }
            return;
        }
        mic.stop();
        let Some(device) = desired else { return };
        let reader = open(device.name());
        let bars = reader.as_ref().map(|_| {
            cx.new(|_| LevelBars {
                waveform: Waveform::default(),
                color: self.p.blue,
            })
        });
        let poll = reader.as_ref().map(|_| {
            cx.spawn(async move |view, cx| {
                loop {
                    Timer::after(std::time::Duration::from_millis(33)).await;
                    if !view
                        .update(cx, |s, cx| s.poll_mic_preview(cx))
                        .unwrap_or(false)
                    {
                        break;
                    }
                }
            })
        });
        let activation = cx.observe_window_activation(w, |s, w, cx| {
            if !w.is_window_active() {
                s.settings.mic.stop();
                cx.notify();
            }
        });
        mic.preview = Some(Preview {
            device,
            reader,
            bars,
            _poll: poll,
            _activation: activation,
        });
    }

    fn poll_mic_preview(&mut self, cx: &mut Context<Self>) -> bool {
        if self.hidden
            || self.page != crate::shell::Page::Settings
            || self.guide_open()
            || self.settings.section != "general"
            || self.settings.sub != "recording"
            || self.overlay.audio.is_some()
        {
            self.settings.mic.stop();
            return false;
        }
        let mic = &mut self.settings.mic;
        let Some(preview) = mic.preview.as_mut() else {
            return false;
        };
        let Some(reader) = &mut preview.reader else {
            return false;
        };
        match reader() {
            Ok(level) => {
                if let Some(bars) = &preview.bars {
                    bars.update(cx, |bars, cx| {
                        let reduced = crate::capsule::reduced_motion()
                            || crate::capsule::transitions_disabled();
                        if bars.waveform.push(level, reduced) {
                            cx.notify();
                        }
                    });
                }
                true
            }
            Err(error) => {
                preview.reader = None;
                preview.bars = None;
                log::debug!("Microphone preview stopped: {:?}", error.code);
                mic.preview_error = Some(
                    self.lang.fmt(
                        "settings.recording.microphoneMonitorError",
                        &[(
                            "message",
                            self.lang
                                .t("settings.recording.microphoneUnavailable")
                                .to_string(),
                        )],
                    ),
                );
                cx.notify();
                false
            }
        }
    }

    pub fn load_devices(&mut self, cx: &mut Context<Self>) {
        self.settings.mic.stop();
        self.settings.mic.generation = self.settings.mic.generation.wrapping_add(1);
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

    pub(super) fn microphone_card(&self, cx: &Context<Self>) -> Div {
        let p = self.p;
        let mic = &self.settings.mic;
        let smart = self.prefs.smart_microphone_enabled;
        let segments = p.segments();
        let modes = segments.track().children(
            [
                (false, "desktop.smartMicBadgeSingle"),
                (true, "settings.advancedPages.smartMicrophoneTitle"),
            ]
            .into_iter()
            .map(|(enabled, key)| {
                segments
                    .item(key, self.t(key), smart == enabled)
                    .on_press(self.click(cx, move |s, _, cx| {
                        if s.prefs.smart_microphone_enabled != enabled {
                            s.edit("/smartMicrophoneEnabled", enabled, cx);
                        }
                    }))
            }),
        );
        let mut card = self
            .group_card("")
            .child(
                row()
                    .w_full()
                    .flex_wrap()
                    .gap(dp(8.))
                    .justify_between()
                    .child(
                        label(
                            self.t("settings.recording.microphoneDialogTitle"),
                            14.,
                            p.ink,
                        )
                        .font_weight(FontWeight::SEMIBOLD),
                    )
                    .child(modes),
            )
            .child(
                paragraph(
                    self.t(if smart {
                        "modal.advancedPages.smartMicrophone"
                    } else {
                        "settings.recording.microphoneDesc"
                    }),
                    12.5,
                    p.secondary,
                )
                .pt(dp(6.))
                .pb(dp(8.)),
            );

        let mode = classify_mic_row_mode(
            mic.permission,
            mic.devices.is_empty(),
            mic.loading,
            mic.load_error.is_some(),
        );
        match mode {
            MicRowMode::Devices => {
                let preferred = &self.prefs.microphone_device_name;
                let selected = Input::selected(preferred, &mic.devices);
                let status = self.desktop.core.latest_smart_mic_status();
                let live = status
                    .as_ref()
                    .filter(|(id, _)| smart && id.is_some() && *id == self.overlay.audio)
                    .and_then(|(_, status)| status.active_device.as_deref());
                let mut title = row().w_full().gap(dp(8.)).flex_wrap().child(
                    label(self.t("settings.recording.microphoneLabel"), 12., p.muted)
                        .flex_1()
                        .min_w_0()
                        .whitespace_normal(),
                );
                #[cfg(target_os = "macos")]
                {
                    title = title.child(
                        p.secondary_on_card("mic-modes", self.t("desktop.micModes"))
                            .h(dp(30.))
                            .px(dp(10.))
                            .text_size(dp(12.))
                            .on_press(self.click(cx, |s, _, cx| {
                                if s.desktop.platform.microphone_modes().is_err() {
                                    s.toast(s.t("common.operationFailed"), true, cx);
                                }
                            })),
                    );
                }
                title = title.child(
                    p.tool(
                        "refresh-microphones",
                        "refresh",
                        self.t("emptyStates.tryAgain"),
                    )
                    .on_press(self.click(cx, |s, _, cx| s.load_devices(cx))),
                );
                card = card
                    .child(title)
                    .child(self.device_row(0, None, &selected, live, cx));
                if !preferred.is_empty() && selected == Input::Default {
                    card = card.child(paragraph(
                        format!(
                            "{} · {}",
                            preferred,
                            self.t("settings.recording.microphoneUnavailable")
                        ),
                        12.,
                        p.muted,
                    ));
                }
                if smart {
                    card = card.child(
                        paragraph(self.t("settings.smartMic.devicesDesc"), 12., p.muted)
                            .pt(dp(8.))
                            .pb(dp(4.)),
                    );
                }
                for (index, device) in mic.devices.iter().enumerate() {
                    card =
                        card.child(self.device_row(index + 1, Some(device), &selected, live, cx));
                }
                if smart {
                    card = card.child(self.smart_mic_status());
                    if self.settings.section == "general" {
                        card = card.child(
                            row().pt(dp(4.)).justify_end().child(
                                p.control("open-smart-mic")
                                    .named(self.t("settings.smartMic.manageLink"))
                                    .h(dp(30.))
                                    .px(dp(6.))
                                    .child(self.t("settings.smartMic.manageLink"))
                                    .child(icon("chevRight", 13., p.muted))
                                    .on_press(self.click(cx, |s, _, cx| {
                                        s.route_settings("advanced", "smartMicrophone", cx)
                                    })),
                            ),
                        );
                    }
                }
            }
            MicRowMode::Checking | MicRowMode::Empty(MicEmptyState::Checking) => {
                card = card.child(
                    label(self.t("settings.permissions.checking"), 13., p.muted).py(dp(10.)),
                );
            }
            MicRowMode::Empty(empty) => {
                let retry = empty == MicEmptyState::MissingDevice || mic.permission.is_none();
                let hint = mic.load_error.clone().unwrap_or_else(|| {
                    self.t(if retry {
                        "settings.smartMic.devicesEmpty"
                    } else {
                        "settings.smartMic.permissionNeeded"
                    })
                });
                let action = self.t(if retry {
                    "common.retry"
                } else {
                    "emptyStates.noAccess.grantPermission"
                });
                card = card.child(
                    row()
                        .w_full()
                        .gap(dp(10.))
                        .flex_wrap()
                        .child(
                            paragraph(
                                hint,
                                13.,
                                if mic.load_error.is_some() {
                                    p.red
                                } else {
                                    p.secondary
                                },
                            )
                            .flex_1()
                            .min_w(dp(140.)),
                        )
                        .child(p.primary("devices", action).on_press(self.click(
                            cx,
                            move |s, _, cx| {
                                if retry {
                                    s.load_devices(cx)
                                } else {
                                    s.request_permission(true, cx)
                                }
                            },
                        ))),
                );
            }
        }
        card.when_some(mic.preview_error.clone(), |card, error| {
            card.child(paragraph(error, 12.5, p.red).pt(dp(6.)))
        })
    }

    fn device_row(
        &self,
        index: usize,
        device: Option<&MicrophoneDevice>,
        selected: &Input,
        live: Option<&str>,
        cx: &Context<Self>,
    ) -> Div {
        let p = self.p;
        let mic = &self.settings.mic;
        let smart = self.prefs.smart_microphone_enabled;
        let input = device.map_or(Input::Default, |d| Input::Named(d.name.clone()));
        let checked = *selected == input;
        let title = device.map_or_else(
            || self.t("settings.recording.microphoneDefault"),
            |d| SharedString::from(d.name.clone()),
        );
        let source = input.name().unwrap_or_default();
        let bars = mic
            .preview
            .as_ref()
            .filter(|preview| preview.device == input)
            .and_then(|preview| preview.bars.clone());
        let active = device.is_some_and(|d| live == Some(d.name.as_str()));
        let tag = if active {
            Some("settings.smartMic.deviceActiveTag")
        } else if device.is_some_and(|d| d.is_default) {
            Some("settings.smartMic.deviceDefaultTag")
        } else {
            None
        };
        let choose = row()
            .id(("microphone-device", index))
            .named(title.clone())
            .described(self.t(if checked {
                "desktop.micSelected"
            } else {
                "desktop.micSelect"
            }))
            .min_h(dp(40.))
            .min_w_0()
            .flex_1()
            .gap(dp(8.))
            .px(dp(6.))
            .cursor_pointer()
            .rounded(radius::sm())
            .hover(move |d| d.bg(p.ink.opacity(if p.dark { 0.045 } else { 0.03 })))
            .active(move |d| d.bg(p.pressed_bg()))
            .child(
                row()
                    .size(dp(16.))
                    .justify_center()
                    .flex_shrink_0()
                    .child(icon(
                        if checked { "check" } else { "mic" },
                        14.,
                        if checked { p.blue } else { p.muted },
                    )),
            )
            .child(
                crate::ui::SemanticText::model(title)
                    .label(p, 13.5, FontWeight::MEDIUM, p.ink)
                    .flex_1()
                    .min_w_0(),
            )
            .when_some(tag.filter(|_| self.size.width >= 890.), |d, key| {
                d.child(label(
                    self.t(key),
                    12.,
                    if active { p.blue } else { p.muted },
                ))
            })
            .children(bars)
            .on_press(self.click(cx, move |s, _, cx| {
                if s.prefs.microphone_device_name != source {
                    s.settings.mic.stop();
                    s.edit("/microphoneDeviceName", source.clone(), cx);
                }
            }));
        let mut entry = row()
            .w_full()
            .gap(dp(8.))
            .py(dp(4.))
            .flex_shrink_0()
            .child(choose);
        if smart && let Some(device) = device {
            let name = device.name.clone();
            let included = !self
                .prefs
                .smart_microphone_excluded_devices
                .iter()
                .any(|d| d.trim() == name.trim());
            entry = entry.child(self.switch_control(
                ("smart-mic-device", index),
                format!("{} · {name}", self.t("settings.smartMic.devicesTitle")).into(),
                included,
                cx,
                move |s, include, _, cx| {
                    let mut excluded = s.prefs.smart_microphone_excluded_devices.clone();
                    excluded.retain(|d| d.trim() != name.trim());
                    if !include {
                        excluded.push(name.clone());
                    }
                    s.edit(
                        "/smartMicrophoneExcludedDevices",
                        serde_json::json!(excluded),
                        cx,
                    );
                },
            ));
        }
        col()
            .w_full()
            .flex_shrink_0()
            .when(index != 0, |d| d.child(p.divider()))
            .child(entry)
    }
}

#[cfg(test)]
mod tests {
    use super::{
        BAR_COUNT, Input, MicEmptyState, MicRowMode, Microphone, Waveform,
        classify_mic_empty_state, classify_mic_row_mode, permission_allows_preview,
    };
    use openless_core::{MicrophoneDevice, PermissionState};

    #[test]
    fn duplicate_endpoint_names_have_one_selectable_meter_and_keep_default_identity() {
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
    }

    #[test]
    fn preview_requires_authorization_even_when_passive_enumeration_is_available() {
        use PermissionState::*;
        for linux in [false, true] {
            for rejected in [
                None,
                Some(Unknown),
                Some(Denied),
                Some(Restricted),
                Some(NoDevice),
            ] {
                assert!(!permission_allows_preview(rejected, linux));
            }
            assert!(permission_allows_preview(Some(Granted), linux));
            assert_eq!(permission_allows_preview(Some(Unsupported), linux), linux);
        }
    }

    #[test]
    fn preview_tracks_the_visible_device_and_invalidates_late_scans_on_exit() {
        let mut mic = Microphone {
            permission: Some(PermissionState::Granted),
            devices: vec![MicrophoneDevice {
                id: "usb".into(),
                name: "Desk".into(),
                is_default: true,
            }],
            ..Default::default()
        };
        assert_eq!(mic.desired_input("Desk", false), None);
        assert_eq!(
            mic.desired_input("Desk", true),
            Some(Input::Named("Desk".into()))
        );
        assert_eq!(mic.desired_input("", true), Some(Input::Default));
        assert_eq!(
            mic.desired_input("Disconnected", true),
            Some(Input::Default)
        );
        mic.capturing = true;
        assert_eq!(mic.desired_input("Desk", true), None);
        mic.capturing = false;
        mic.loading = true;
        assert_eq!(mic.desired_input("Desk", true), None);
        let scan = mic.generation;
        mic.leave();
        assert_ne!(scan, mic.generation);
        assert_eq!(mic.desired_input("Desk", true), None);
    }

    #[test]
    fn meter_never_invents_sound_and_reduced_motion_disables_history_travel() {
        let mut meter = Waveform::default();
        assert!(!meter.push(Some(0.), false));
        assert!(meter.push(Some(0.01), false));
        let speech = meter.bars[BAR_COUNT - 1];
        assert!(speech > 0);
        meter.push(Some(1.), false);
        assert_eq!(meter.bars[BAR_COUNT - 2], speech);
        assert_eq!(meter.bars[BAR_COUNT - 1], 18);
        assert!(meter.push(None, false));
        assert_eq!(meter.bars, [0; BAR_COUNT]);
        assert!(!meter.push(Some(f32::NAN), false));
        assert!(meter.push(Some(0.01), true));
        assert_eq!(meter.bars, [speech; BAR_COUNT]);
    }

    #[test]
    fn mic_preview_is_an_optional_port_for_hosts_without_a_meter() {
        use openless_core::{PlatformApi, UnsupportedDomainServices};
        assert!(UnsupportedDomainServices.microphone_preview(None).is_none());
    }

    #[test]
    fn mic_row_mode_aligns_empty_granted_and_failed_scans_with_tray() {
        assert_eq!(
            classify_mic_row_mode(Some(PermissionState::Granted), false, false, false),
            MicRowMode::Devices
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
            MicRowMode::Checking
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
