use crate::{
    shell::{Page, Workspace},
    widgets::*,
};
use gpui::{prelude::*, *};
use openless_core::{
    HotkeyStatus, PermissionState as Permission,
    shared_types::{HotkeyAdapterKind, HotkeyStatusState},
};
use std::time::{Duration, Instant};

#[cfg(target_os = "linux")]
fn linux_capability_title(id: &str) -> Option<&'static str> {
    Some(match id {
        "fcitx5" => "desktop.linuxBackendFcitx5",
        "atspi" => "desktop.linuxBackendAtSpi",
        "ibusEngine" => "desktop.linuxBackendIbus",
        "remoteDesktopKeyboard" => "desktop.linuxBackendRemoteDesktop",
        "syntheticCtrlV" => "desktop.linuxBackendSyntheticCtrlV",
        "globalShortcuts" => "desktop.linuxGlobal",
        "fcitx5Hotkeys" => "desktop.linuxFcitxHotkeys",
        "cursorContext" => "desktop.linuxCursorContext",
        "editObservation" => "desktop.linuxEditObservation",
        "clipboardMaterials" => "desktop.linuxClipboardMaterials",
        "streamingRawPreview" => "desktop.linuxStreamingRawPreview",
        "extForeignToplevelList" => "desktop.linuxBackendForeignToplevel",
        "xdgActivation" => "desktop.linuxXdgActivation",
        "sandboxSecrets" => "desktop.linuxSandboxSecrets",
        "nativeClipboard" => "desktop.linuxNativeClipboard",
        _ => return None,
    })
}

#[cfg(target_os = "linux")]
fn linux_capability_state(
    id: &str,
    capability: &serde_json::Value,
    data: &serde_json::Value,
) -> (&'static str, &'static str) {
    // `available` alone never proves an authorization was granted: an
    // explicit `authorized == false` (no live session) must never be
    // displayed as authorized/ready, and an unknown/failed probe is
    // never reported available. A null `authorized` means the capability
    // carries no authorization notion (or no evidence), so a ready
    // capability shows plain ready only.
    if capability["available"] == true
        && capability["authorized"] != false
        && !matches!(
            capability["probeState"].as_str(),
            Some("failed" | "unknown")
        )
    {
        return ("desktop.linuxStatusAvailable", "desktop.linuxCapabilityReady");
    }
    // These facts describe readiness of the focused editable target.
    if matches!(id, "atspi" | "cursorContext" | "editObservation") {
        return if data["text"]["enabled"] == true {
            (
                "desktop.linuxStatusNoEditor",
                "desktop.linuxTargetNotReadyHint",
            )
        } else if data["text"]["enabled"] == false {
            ("desktop.linuxStatusNotConnected", "desktop.linuxChannelDisabledHint")
        } else {
            ("desktop.linuxStatusNotConnected", "desktop.linuxCapabilityProbeFailedHint")
        };
    }
    if capability["discoverable"] == false {
        (
            "desktop.linuxStatusUnsupported",
            "desktop.linuxCapabilityUnavailable",
        )
    } else if capability["authorized"] == false
        && matches!(
            id,
            "remoteDesktopKeyboard" | "syntheticCtrlV" | "globalShortcuts"
        )
    {
        // A missing discoverability fact means the probe did not succeed;
        // that is neither a denial nor a success. A proven interface with
        // no live session is likewise only not-connected: it may be
        // enabled on demand by an explicit user action, but diagnostics
        // never report it as pending authorization or as a denial, and
        // any legacy probeState marker is ignored here.
        if capability["discoverable"].is_null()
            || matches!(capability["probeState"].as_str(), Some("failed" | "unknown"))
        {
            ("desktop.linuxStatusNotConnected", "desktop.linuxCapabilityProbeFailedHint")
        } else {
            ("desktop.linuxStatusNotConnected", "desktop.linuxCapabilityNotReady")
        }
    } else if capability["available"].is_null() || capability["discoverable"].is_null() {
        ("desktop.linuxStatusNotConnected", "desktop.linuxCapabilityProbeFailedHint")
    } else {
        ("desktop.linuxStatusNotConnected", "desktop.linuxCapabilityNotReady")
    }
}

#[cfg(target_os = "linux")]
fn linux_backend_state(entry: &serde_json::Value) -> (&'static str, &'static str) {
    match entry["probeState"].as_str() {
        Some("detected") => ("desktop.linuxStatusDetected", "desktop.linuxStatusDetectedHint"),
        Some("unavailable") => ("desktop.linuxStatusUnsupported", "desktop.linuxCapabilityUnavailable"),
        Some("verified") if entry["available"] == true => ("desktop.linuxStatusAvailable", "desktop.linuxCapabilityReady"),
        // Unverified, failed or missing probes are not a denial either.
        _ => ("desktop.linuxStatusNotConnected", "desktop.linuxCapabilityProbeFailedHint"),
    }
}

#[cfg(target_os = "linux")]
fn linux_channel_status(id: &str, data: &serde_json::Value) -> &'static str {
    let section = &data[id];
    if section.is_null() {
        return "settings.permissions.checking";
    }
    // No live channel is only ever "not connected" (or unsupported when
    // the interface is proven absent): diagnostics never report pending
    // authorization for a missing session, even when the interface was
    // proven present, and never trigger a real authorization request.
    if id == "x11" {
        return match section["enabled"].as_bool() {
            Some(true) => "desktop.linuxStatusAvailable",
            Some(false) => "desktop.linuxStatusUnsupported",
            None => "desktop.linuxStatusNotConnected",
        };
    }
    let active = section[if id == "ibus" { "registered" } else { "enabled" }] == true;
    if active {
        if id == "ibus" && section["selected"] != true {
            return "desktop.linuxStatusNotConnected";
        }
        if id == "portal" && section["restoreTokenStored"] != true {
            return "desktop.portalTemporary";
        }
        return "desktop.linuxStatusAvailable";
    }
    if matches!(id, "portal" | "global") {
        let cap = &data["capabilities"][if id == "portal" {
            "remoteDesktopKeyboard"
        } else {
            "globalShortcuts"
        }];
        if cap["discoverable"] == false
            || cap["probeState"].as_str() == Some("unavailable")
        {
            "desktop.linuxStatusUnsupported"
        } else {
            // Probe failed/unknown, interface detected but no live
            // session, or a legacy authorization-required marker: only
            // "not connected", never pending authorization nor a denial.
            "desktop.linuxStatusNotConnected"
        }
    } else {
        "desktop.linuxStatusNotConnected"
    }
}

#[cfg(target_os = "linux")]
fn linux_connection_hint(connection: &str) -> &'static str {
    match connection {
        "automatic" => "desktop.linuxConnectionAutomatic",
        "user" => "desktop.linuxConnectionUser",
        "hotkey-manager" => "desktop.linuxConnectionHotkeyManager",
        "external" => "desktop.linuxConnectionExternal",
        _ => "desktop.linuxConnectionOnDemand",
    }
}

#[derive(Default)]
pub(crate) struct Privacy {
    pub(crate) microphone: Option<Permission>,
    pub(crate) accessibility: Option<Permission>,
    pub(crate) checking: bool,
    pub(crate) requesting_mic: bool,
    pub(crate) requesting_access: bool,
    hotkey: Option<HotkeyStatus>,
    network: Option<(Instant, Option<u64>)>,
    testing: bool,
    error: Option<SharedString>,
    #[cfg(windows)]
    ime: Option<openless_core::shared_types::WindowsImeStatus>,
    pub(super) system: serde_json::Value,
    #[cfg(target_os = "linux")]
    updating: bool,
}
impl Privacy {
    pub(crate) fn requesting(&self) -> bool {
        self.requesting_mic || self.requesting_access
    }
    pub(super) fn hotkey_failed(&self) -> bool {
        self.hotkey
            .as_ref()
            .is_some_and(|v| v.state == HotkeyStatusState::Failed)
    }
}
impl Workspace {
    pub(super) fn hotkey_status(&mut self, status: HotkeyStatus, cx: &mut Context<Self>) {
        let failed = status.state == HotkeyStatusState::Failed;
        let installed = status.state == HotkeyStatusState::Installed;
        let msg = status.message.clone();
        self.settings.privacy.hotkey = Some(status);
        if installed {
            self.resolve_notification("hotkey-failed", cx);
            self.resolve_notification("platform-start-failed", cx);
        } else if failed && !(self.page == Page::Settings && self.settings.section == "privacy") {
            let body = msg
                .map(SharedString::from)
                .unwrap_or_else(|| self.t("settings.permissions.hotkeyFailed"));
            let spec = crate::notifications::NotificationSpec::new(
                self.t("desktop.hotkeyFailedTitle"),
                body,
                crate::notifications::NotifKind::Error,
            )
            .key("hotkey-failed")
            .decision()
            .action(crate::notifications::NotifAction::primary(
                self.t("desktop.openPermissions"),
                std::rc::Rc::new(|s, _, cx| {
                    s.go(Page::Settings, cx);
                    s.route_settings("privacy", "", cx);
                }),
            ));
            self.notify(spec, cx);
        }
        if self.page == Page::Settings || self.guide_open() {
            cx.notify()
        }
    }
    pub fn activated(&mut self, cx: &mut Context<Self>) {
        if self.hidden {
            self.hidden = false;
            cx.notify()
        }
        if !self.ready {
            return;
        }
        self.check_date(cx);
        self.schedule_cloud_prompt(cx);
        if self.page == Page::Settings && self.settings.section == "privacy" {
            self.check_permissions(cx);
            if self
                .settings
                .privacy
                .network
                .is_none_or(|(at, _)| at.elapsed() > Duration::from_secs(30))
            {
                self.check_network(cx)
            }
        }
        if self.page == Page::Settings && self.settings.sub == "recording" {
            self.load_devices(cx)
        }
        if self.guide_open() {
            self.check_permissions(cx)
        }
    }
    pub(crate) fn check_permissions(&mut self, cx: &mut Context<Self>) {
        let state = &mut self.settings.privacy;
        if state.checking || state.requesting() {
            return;
        }
        state.checking = true;
        let core = self.desktop.core.clone();
        #[cfg(windows)]
        let platform = self.desktop.platform.clone();
        self.work(
            cx,
            async move {
                let api = &core.services().platform;
                let microphone = api.microphone_permission().await?.microphone;
                let accessibility = api.accessibility_permission().await?.accessibility;
                let hotkey = api.hotkey_status().await.ok();
                #[cfg(windows)]
                let ime = tokio::task::spawn_blocking(move || platform.windows_ime()).await?;
                Ok((
                    microphone,
                    accessibility,
                    hotkey,
                    #[cfg(windows)]
                    ime,
                ))
            },
            |s, result, cx| {
                let state = &mut s.settings.privacy;
                state.checking = false;
                match result {
                    Ok(values) => {
                        let retry = values.1 == Permission::Granted
                            && state.accessibility != Some(Permission::Granted)
                            && values
                                .2
                                .as_ref()
                                .is_some_and(|v| v.state == HotkeyStatusState::Failed);
                        state.microphone = Some(values.0);
                        state.accessibility = Some(values.1);
                        state.hotkey = values.2;
                        state.error = None;
                        #[cfg(windows)]
                        {
                            state.ime = Some(values.3);
                        }
                        if retry {
                            s.retry_shortcuts(cx)
                        }
                    }
                    Err(e) => state.error = Some(e.to_string().into()),
                }
            },
        );
        #[cfg(target_os = "linux")]
        self.update_linux_input(None, cx);
        cx.notify();
    }
    pub fn open_permission(&self, pane: &str, cx: &mut App) {
        #[cfg(target_os = "macos")]
        {
            let url = match pane {
                "microphone" => {
                    "x-apple.systempreferences:com.apple.preference.security?Privacy_Microphone"
                }
                "accessibility" => {
                    "x-apple.systempreferences:com.apple.preference.security?Privacy_Accessibility"
                }
                _ => "x-apple.systempreferences:com.apple.preference.security?Privacy",
            };
            cx.open_url(url);
            if pane == "accessibility" {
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
        {
            let _ = (pane, cx);
        }
    }
    pub(crate) fn request_permission(&mut self, mic: bool, cx: &mut Context<Self>) {
        let state = &mut self.settings.privacy;
        if if mic {
            state.requesting_mic
        } else {
            state.requesting_access
        } {
            return;
        }
        let prior = if mic {
            state.microphone
        } else {
            state.accessibility
        };
        if prior == Some(Permission::NoDevice) {
            self.check_permissions(cx);
            return;
        }
        if mic
            && !cfg!(target_os = "macos")
            && !cfg!(target_os = "linux")
            && matches!(prior, Some(Permission::Denied | Permission::Restricted))
        {
            self.open_permission("microphone", cx);
            return;
        }
        if !mic
            && !cfg!(target_os = "macos")
            && !cfg!(target_os = "linux")
            && matches!(prior, Some(Permission::Denied | Permission::Restricted))
        {
            self.open_permission("accessibility", cx);
            return;
        }
        if mic {
            state.requesting_mic = true;
        } else {
            state.requesting_access = true;
        }
        let core = self.desktop.core.clone();
        self.work(
            cx,
            async move {
                let platform = &core.services().platform;
                let granted = if mic {
                    platform.request_microphone_permission().await?;
                    platform.microphone_permission().await?.microphone == Permission::Granted
                } else {
                    platform.request_accessibility_permission().await?;
                    platform.accessibility_permission().await?.accessibility == Permission::Granted
                };
                Ok(granted)
            },
            move |s, result, cx| {
                if mic {
                    s.settings.privacy.requesting_mic = false;
                } else {
                    s.settings.privacy.requesting_access = false;
                }
                match result {
                    Ok(granted) => {
                        s.settings.privacy.error = None;
                        if cfg!(target_os = "macos") && !granted {
                            s.open_permission(if mic { "microphone" } else { "accessibility" }, cx);
                        }
                    }
                    Err(e) => {
                        let msg: SharedString = e.to_string().into();
                        s.settings.privacy.error = Some(msg.clone());
                        if !(s.page == Page::Settings && s.settings.section == "privacy") {
                            s.toast(msg, true, cx);
                        }
                    }
                }
                s.check_permissions(cx);
            },
        );
        cx.notify()
    }
    pub(super) fn retry_shortcuts(&mut self, cx: &mut Context<Self>) {
        match self.desktop.platform.start(&self.desktop.core) {
            Ok(()) => {
                self.settings.privacy.error = None;
                self.resolve_notification("hotkey-failed", cx);
                self.resolve_notification("platform-start-failed", cx);
            }
            Err(e) => {
                self.settings.privacy.error = Some(e.to_string().into());
                cx.notify();
            }
        }
    }
    pub(super) fn check_network(&mut self, cx: &mut Context<Self>) {
        if self.settings.privacy.testing {
            return;
        }
        self.settings.privacy.testing = true;
        self.work(
            cx,
            async move {
                #[cfg(target_os = "linux")]
                {
                    openless_core::net::linux_network_latency()
                        .await
                        .ok_or_else(|| anyhow::anyhow!("Network probe failed"))
                }
                #[cfg(not(target_os = "linux"))]
                {
                    let start = Instant::now();
                    let endpoint = format!("{}/packs?limit=1", openless_core::MARKETPLACE_BASE_URL);
                    openless_core::net::http()
                        .get(endpoint)
                        .timeout(Duration::from_secs(8))
                        .send()
                        .await?;
                    Ok(start.elapsed().as_millis() as u64)
                }
            },
            |s, result, _| {
                s.settings.privacy.testing = false;
                s.settings.privacy.network = Some((Instant::now(), result.ok()))
            },
        );
        cx.notify();
    }
    pub(crate) fn status_badge(
        &self,
        id: impl Into<ElementId>,
        title: impl Into<SharedString>,
        success: bool,
    ) -> MorphButton {
        let p = self.p;
        let id = id.into();
        let fg = if success { p.green } else { p.secondary };
        let shell = row()
            .id(ElementId::NamedChild(Box::new(id.clone()), "pill".into()))
            .flex_shrink_0()
            .rounded_full()
            .bg(if success {
                p.green.opacity(0.12)
            } else {
                p.surface
            });
        let morph = p
            .morph(id, shell, title, fg)
            .font_size(12.)
            .font_weight(FontWeight::NORMAL)
            .pad_x(12.)
            .height(26.)
            .min_w(78.);
        if success {
            morph.leading("check", 12., p.green)
        } else {
            morph
        }
    }
    pub(crate) fn permission_controls(&self, mic: bool, cx: &Context<Self>) -> Div {
        let state = &self.settings.privacy;
        let perm = if mic {
            state.microphone
        } else {
            state.accessibility
        };
        let (text, button) = match perm {
            Some(Permission::Granted) => ("granted", None),
            Some(Permission::Unsupported) => ("notApplicable", None),
            Some(Permission::NoDevice) => ("micNoDevice", Some("common.retry")),
            Some(Permission::Denied | Permission::Restricted) => (
                "denied",
                Some(if cfg!(target_os = "linux") {
                    "common.retry"
                } else {
                    "settings.permissions.openSystem"
                }),
            ),
            Some(Permission::Unknown) => ("indeterminate", Some("settings.permissions.grant")),
            None if state.checking => ("checking", None),
            None => ("indeterminate", Some("common.retry")),
        };
        let p = self.p;
        let show_reset = cfg!(target_os = "macos")
            && !mic
            && matches!(perm, Some(Permission::Denied | Permission::Restricted))
            && self.can_restart();
        let requesting = if mic {
            state.requesting_mic
        } else {
            state.requesting_access
        };
        row()
            .gap(dp(8.))
            .child(self.status_badge(
                if mic {
                    "perm-mic-status"
                } else {
                    "perm-access-status"
                },
                self.t(&format!("settings.permissions.{text}")),
                perm == Some(Permission::Granted),
            ))
            .when_some(button, |d, name| {
                let settled = self.t(name);
                let btn_name = self.t(if requesting {
                    "settings.permissions.checking"
                } else {
                    name
                });
                let btn_id = if mic { "allow-mic" } else { "allow-access" };
                let morph_id = if mic {
                    "allow-mic-morph"
                } else {
                    "allow-access-morph"
                };
                d.child(
                    p.morph(
                        morph_id,
                        p.control(btn_id)
                            .bg(p.surface)
                            .named(btn_name)
                            .when_else(
                                requesting,
                                |d| d.opacity(0.6).cursor_default(),
                                |d| {
                                    d.on_press(
                                        self.click(cx, move |s, _, cx| s.request_permission(mic, cx)),
                                    )
                                },
                            ),
                        settled,
                        p.text,
                    )
                    .busy(requesting),
                )
            })
            .when(show_reset, |d| {
                d.child(
                    p.button("reset-access", self.t("settings.permissions.restart"))
                        .on_press(self.click(cx, |s, _, cx| {
                            s.desktop.platform.reset_accessibility_permission();
                            s.request_restart(cx);
                        })),
                )
            })
    }
    pub(super) fn privacy_page(&self, cx: &Context<Self>) -> Div {
        let p = self.p;
        let v = &self.prefs;
        let profile = self.desktop.core.platform_profile();
        let state = &self.settings.privacy;
        let top = row()
            .justify_between()
            .gap(dp(12.))
            .child(
                label(self.t("settings.permissions.title"), 14., p.ink)
                    .font_weight(FontWeight::SEMIBOLD),
            )
            .child(
                row()
                    .gap(dp(8.))
                    .child(
                        p.button("guide", self.t("desktopGuide.reopen"))
                            .on_press(self.click(cx, |s, _, cx| s.show_guide(true, cx))),
                    )
                    .child(
                        p.tool("recheck", "refresh", self.t("common.refresh"))
                            .on_press(self.click(cx, |s, _, cx| {
                                s.check_permissions(cx);
                                s.check_network(cx)
                            })),
                    ),
            );
        let mut card = self
            .group_card("")
            .child(top)
            .child(self.setting(
                "settings.permissions.micLabel",
                "settings.permissions.micDesc",
                self.permission_controls(true, cx),
            ))
            .when(
                profile.hotkeys.capability.requires_accessibility_permission,
                |d| {
                    d.child(self.setting(
                        "settings.permissions.accLabel",
                        "settings.permissions.accDesc",
                        self.permission_controls(false, cx),
                    ))
                },
            );
        #[cfg(target_os = "linux")]
        {
            card = card.child(self.linux_permissions(cx));
        }
        if !cfg!(target_os = "linux") {
            let status = state.hotkey.as_ref();
            let installed = status.is_some_and(|s| s.state == HotkeyStatusState::Installed);
            let trigger = match status.map(|s| s.state) {
                Some(HotkeyStatusState::Installed) => "settings.permissions.hotkeyInstalled",
                Some(HotkeyStatusState::Failed) => "settings.permissions.hotkeyFailed",
                _ => "settings.permissions.hotkeyStarting",
            };
            let adapter = match status.map(|s| &s.adapter) {
                Some(HotkeyAdapterKind::MacEventTap) => "hotkey.adapter.macEventTap",
                Some(HotkeyAdapterKind::WindowsLowLevel) => "hotkey.adapter.windowsLowLevel",
                Some(HotkeyAdapterKind::Fcitx5) => "hotkey.adapter.fcitx5",
                _ => "hotkey.adapter.unavailable",
            };
            let hint = status
                .and_then(|s| s.message.clone())
                .unwrap_or_else(|| self.t(adapter).to_string());
            card = card.child(
                self.setting_label(
                    self.t("settings.permissions.hotkeyLabel"),
                    hint,
                    row()
                        .gap(dp(9.))
                        .child(self.status_badge("hotkey-status", self.t(trigger), installed))
                        .when(
                            !installed || status.is_some_and(|s| s.last_error.is_some()),
                            |d| {
                                d.child(
                                    p.button("retry-keys", self.t("common.retry"))
                                        .on_press(self.click(cx, |s, _, cx| s.retry_shortcuts(cx))),
                                )
                            },
                        ),
                ),
            )
        }
        #[cfg(windows)]
        {
            use openless_core::shared_types::WindowsImeInstallState as Install;
            let ime_row = state.ime.as_ref().map(|ime| {
                let key = match ime.state {
                    Install::Installed => "settings.permissions.windowsIme.installed",
                    Install::NotInstalled => "settings.permissions.windowsIme.notInstalled",
                    Install::RegistrationBroken => {
                        "settings.permissions.windowsIme.registrationBroken"
                    }
                    Install::NotWindows => "settings.permissions.windowsIme.notWindows",
                };
                self.setting_label(
                    self.t("settings.permissions.windowsImeLabel"),
                    ime.message.clone(),
                    self.status_badge("win-ime-status", self.t(key), ime.state == Install::Installed),
                )
            });
            card = card.child(crate::motion::Disclosure {
                id: "win-ime-row".into(),
                body: ime_row,
            });
        }
        let latency = state.network.and_then(|(_, ms)| ms);
        let net = self.t(if state.testing {
            "settings.permissions.checking"
        } else if latency.is_some() {
            "settings.permissions.networkOk"
        } else {
            "settings.permissions.networkOffline"
        });
        card = card.child(
            self.setting(
                "settings.permissions.networkLabel",
                "settings.permissions.networkDesc",
                row()
                    .gap(dp(8.))
                    .child(
                        p.numeric(
                            latency.map(|ms| format!("{ms}\u{00A0}ms")).unwrap_or_default(),
                            12.,
                            p.muted,
                        )
                        .min_w(dp(56.))
                        .justify_end()
                        .flex_shrink_0(),
                    )
                    .child(self.status_badge("network-status", net, !state.testing && latency.is_some()))
                    .child(
                        p.tool("network", "refresh", self.t("common.refresh"))
                            .on_press(self.click(cx, |s, _, cx| s.check_network(cx))),
                    ),
            ),
        );
        let max = v.history_max_entries;
        let limit = p
            .button("history-limit", max.unwrap_or(200).to_string())
            .on_press(self.click(cx, move |s, w, cx| {
                let title = s.t("settings.recording.historyMaxEntriesLabel");
                s.dialog(
                    title.clone(),
                    "5 – 200",
                    s.t("channelEditor.save"),
                    vec![crate::actions::Field::new(
                        title,
                        max.map(|v| v.to_string()).unwrap_or_default(),
                    )],
                    w,
                    cx,
                    |s, values, _, cx| {
                        let text = values[0].trim();
                        let next = if text.is_empty() {
                            serde_json::Value::Null
                        } else if let Ok(n) = text.parse::<u32>() {
                            n.clamp(5, 200).into()
                        } else {
                            return s.problem(
                                s.lang.fmt(
                                    "desktop.numberRangeError",
                                    &[("min", "5".into()), ("max", "200".into())],
                                ),
                                cx,
                            );
                        };
                        s.confirmed(cx);
                        s.edit("/historyMaxEntries", next, cx);
                    },
                );
            }));
        card = card.child(crate::motion::Disclosure {
            id: "privacy-inline-error".into(),
            body: state.error.clone().map(|err| {
                div()
                    .w_full()
                    .pt(dp(8.))
                    .child(paragraph(err, 12.5, p.red))
            }),
        });
        col().gap(dp(14.)).child(card).child(
            self.group_card("settings.dataStorage.title")
                .child(self.number_row(
                    "/historyRetentionDays",
                    "settings.recording.historyRetentionLabel",
                    "",
                    v.history_retention_days,
                    0,
                    365,
                    cx,
                ))
                .child(self.setting("settings.recording.historyMaxEntriesLabel", "", limit))
                .child(self.number_row(
                    "/polishContextWindowMinutes",
                    "settings.recording.polishContextWindowLabel",
                    "",
                    v.polish_context_window_minutes,
                    0,
                    60,
                    cx,
                )),
        )
    }
}

#[cfg(target_os = "linux")]
impl Workspace {
    pub(super) fn update_linux_input(
        &mut self,
        change: Option<(&'static str, bool)>,
        cx: &mut Context<Self>,
    ) {
        if self.settings.privacy.updating {
            return;
        }
        self.settings.privacy.updating = true;
        let platform = self.desktop.platform.clone();
        self.work(
            cx,
            async move { tokio::task::spawn_blocking(move || platform.linux_input(change)).await? },
            move |s, result, cx| {
                s.settings.privacy.updating = false;
                match result {
                    Ok(state) => {
                        s.settings.privacy.system = state;
                        s.settings.privacy.error = None;
                    }
                    Err(e) => {
                        s.settings.privacy.error = Some(e.to_string().into());
                        if change.is_some() {
                            s.update_linux_input(None, cx)
                        }
                    }
                }
            },
        );
        cx.notify();
    }
    pub(super) fn linux_permissions(&self, cx: &Context<Self>) -> Div {
        let p = self.p;
        let state = &self.settings.privacy;
        let data = &state.system;
        let plugin = &data["fcitx"];
        let recommended = &data["insertion"]["recommendedInsertion"];
        let ready = plugin["hotkeysReady"] == true && plugin["insertionReady"] == true;
        let status = if plugin.is_null() {
            "settings.permissions.checking"
        } else if ready {
            "settings.permissions.imeBackendReady"
        } else if plugin["installed"] != true {
            "settings.permissions.imeBackendPluginMissing"
        } else if plugin["daemonRunning"] != true {
            "settings.permissions.imeBackendDaemonDown"
        } else {
            "settings.channels.failedPlain"
        };
        let mut body = col().flex_shrink_0().child(
            self.setting(
                "desktop.fcitx",
                "",
                row()
                    .gap(dp(7.))
                    .when(recommended == "fcitx5", |d| {
                        d.child(p.badge(self.t("desktop.linuxRecommended")))
                    })
                    .child(self.status_badge("fcitx-status", self.t(status), ready))
                    .child(
                        p.tool("fcitx-recheck", "refresh", self.t("common.retry"))
                            .on_press(self.click(cx, |s, _, cx| s.update_linux_input(None, cx))),
                    ),
            ),
        );
        for (id, key, hint) in [
            ("global", "desktop.linuxGlobal", "desktop.linuxGlobalHint"),
            ("x11", "desktop.linuxX11", "desktop.linuxX11Hint"),
            ("text", "desktop.linuxText", "desktop.linuxTextHint"),
            ("ibus", "desktop.linuxIbus", "desktop.linuxIbusHint"),
            ("portal", "desktop.linuxPortal", "desktop.linuxPortalHint"),
        ] {
            let active = data[id][if id == "ibus" {
                "registered"
            } else {
                "enabled"
            }] == true;
            let channel_available = {
                let title = linux_channel_status(id, data);
                matches!(
                    title,
                    "desktop.linuxStatusAvailable" | "desktop.portalTemporary"
                )
            };
            let backend = match id {
                "text" => "atspi",
                "ibus" => "ibusEngine",
                "portal" => "remoteDesktopKeyboard",
                "global" => "globalShortcuts",
                _ => "x11",
            };
            let title = linux_channel_status(id, data);
            let row_controls = row()
                .gap(dp(7.))
                .when(recommended == backend, |d| {
                    d.child(p.badge(self.t("desktop.linuxRecommended")))
                })
                .child(self.status_badge(SharedString::from(format!("linux-status-{id}")), self.t(title), channel_available))
                // Granting/enabling happens at application startup; this
                // page only reports state and offers refresh/revoke.
                .when(matches!(id, "global" | "text" | "ibus") && active, |d| {
                    d.child(p.button(id, self.t("settings.shortcuts.disable")).when_else(
                        !state.updating,
                        |d| {
                            d.on_press(self.click(cx, move |s, _, cx| {
                                s.update_linux_input(Some((id, false)), cx)
                            }))
                        },
                        |d| d.opacity(0.5),
                    ))
                })
                .when(id == "portal" && (active || data[id]["restoreTokenStored"] == true), |d| {
                    d.child(
                        p.button("forget", self.t("desktop.forget"))
                            .on_press(self.click(cx, |s, w, cx| {
                                s.destructive(
                                    s.t("desktop.forget"),
                                    s.t("desktop.linuxPortalHint"),
                                    s.t("common.confirmAction"),
                                    w,
                                    cx,
                                    |s, _, cx| {
                                        s.confirmed(cx);
                                        s.update_linux_input(Some(("portal", false)), cx)
                                    },
                                );
                            })),
                    )
                });
            body = body.child(self.setting(key, hint, row_controls));
        }
        if let Some(capabilities) = data["capabilities"].as_object() {
            for (id, capability) in capabilities {
                // The channel rows above already report these services and
                // own their controls. Discovery alone can disagree with the
                // session (e.g. Fcitx not running vs. unsupported).
                if matches!(id.as_str(), "fcitx5" | "atspi" | "ibusEngine" | "remoteDesktopKeyboard" | "globalShortcuts") {
                    continue;
                }
                let Some(title) = linux_capability_title(id) else {
                    continue;
                };
                let (badge, explanation) = linux_capability_state(id, capability, data);
                body = body.child(self.setting_label(
                    self.t(title),
                    format!(
                        "{} {}",
                        self.t(explanation),
                        self.t(linux_connection_hint(
                            capability["connection"].as_str().unwrap_or_default(),
                        ))
                    ),
                    self.status_badge(
                        SharedString::from(format!("linux-capability-{id}")),
                        self.t(badge),
                        // Green (granted) only with explicit authorization
                        // evidence and a non-unknown probe; null means no
                        // authorization notion, so actual availability
                        // decides.
                        badge == "desktop.linuxStatusAvailable"
                            && capability["authorized"] != false
                            && !matches!(
                                capability["probeState"].as_str(),
                                Some("failed" | "unknown")
                            ),
                    ),
                ));
            }
        }
        for (group, title_key) in [
            ("overlay", "desktop.linuxOverlayBackendPriority"),
            ("activeApp", "desktop.linuxActiveAppBackendPriority"),
            ("selection", "desktop.linuxSelectionBackendPriority"),
        ] {
            if let Some(entries) = data["capabilities"]["backendGroups"][group].as_array() {
                for entry in entries {
                    let (badge, explanation) = linux_backend_state(entry);
                    let mut hint = self.t(explanation).to_string();
                    if entry["selected"] == true && entry["probeState"] == "detected" {
                        hint.push(' ');
                        hint.push_str(&self.t("desktop.linuxFallbackSelectedHint"));
                    }
                    body = body.child(self.setting_label(
                        format!(
                            "{} · {}",
                            self.t(title_key),
                            self.linux_backend_label(entry["id"].as_str().unwrap_or_default())
                        ),
                        hint,
                        self.status_badge(
                            SharedString::from(format!("linux-backend-{group}-{}", entry["id"].as_str().unwrap_or_default())),
                            self.t(badge),
                            // Detected/unknown is not verified availability.
                            entry["available"] == true,
                        ),
                    ));
                }
            }
        }
        body
    }
}

#[cfg(all(test, target_os = "linux"))]
mod linux_backend_status_tests {
    use super::{linux_backend_state, linux_capability_state, linux_capability_title, linux_channel_status, linux_connection_hint};
    use serde_json::json;

    #[test]
    fn capability_display_keys_have_english_and_chinese_translations() {
        let labels: serde_json::Value =
            serde_json::from_str(include_str!("../../assets/desktop.json")).unwrap();
        let mut keys = Vec::new();
        for id in [
            "fcitx5",
            "atspi",
            "ibusEngine",
            "remoteDesktopKeyboard",
            "syntheticCtrlV",
            "globalShortcuts",
            "fcitx5Hotkeys",
            "cursorContext",
            "editObservation",
            "clipboardMaterials",
            "streamingRawPreview",
            "extForeignToplevelList",
            "xdgActivation",
            "sandboxSecrets",
            "nativeClipboard",
        ] {
            keys.push(linux_capability_title(id).unwrap());
        }
        for connection in [
            "automatic",
            "user",
            "hotkey-manager",
            "external",
            "on-demand",
        ] {
            keys.push(linux_connection_hint(connection));
        }
        keys.extend([
            "desktop.linuxStatusAvailable",
            "desktop.linuxStatusUnsupported",
            "desktop.linuxStatusAuthorization",
            "desktop.linuxStatusNotConnected",
            "desktop.linuxStatusNoEditor",
            "desktop.linuxStatusDetected",
            "desktop.linuxStatusDetectedHint",
            "desktop.linuxInsertionSent",
            "desktop.linuxStreamingHint",
            "desktop.linuxCapabilityReady",
            "desktop.linuxCapabilityUnavailable",
            "desktop.linuxCapabilityNotReady",
            "desktop.linuxCapabilityProbeFailedHint",
            "desktop.linuxMoveUp",
            "desktop.linuxMoveDown",
        ]);
        for key in keys {
            let key = key.strip_prefix("desktop.").unwrap();
            for locale in 0..3 {
                assert!(
                    !labels[key][locale].as_str().unwrap().is_empty(),
                    "{key} locale {locale}"
                );
            }
        }
    }

    #[test]
    fn passive_states_never_imply_a_user_toggle_or_success() {
        for (state, badge) in [
            ("detected", "desktop.linuxStatusDetected"),
            ("unavailable", "desktop.linuxStatusUnsupported"),
            ("unknown", "desktop.linuxStatusNotConnected"),
            ("failed", "desktop.linuxStatusNotConnected"),
            ("authorization-required", "desktop.linuxStatusNotConnected"),
        ] {
            assert_eq!(
                linux_backend_state(&json!({"probeState":state,"selected":true})).0,
                badge
            );
        }
        for (cap, badge) in [
            (json!({"available":null}), "desktop.linuxStatusNotConnected"),
            (json!({"available":false,"discoverable":false}), "desktop.linuxStatusUnsupported"),
            (json!({"available":true,"probeState":"verified"}), "desktop.linuxStatusAvailable"),
            (json!({"available":false,"discoverable":true,"authorized":false,"probeState":"unavailable"}), "desktop.linuxStatusNotConnected"),
            (json!({"available":false,"discoverable":true,"authorized":false,"probeState":"detected"}), "desktop.linuxStatusNotConnected"),
            (json!({"available":true,"discoverable":null,"probeState":"unknown"}), "desktop.linuxStatusNotConnected"),
        ] {
            assert_eq!(linux_capability_state("nativeClipboard", &cap, &json!({})).0, badge);
        }
        // No live session is never pending authorization, even with a
        // proven interface: authorized=false with no discovery fact is a
        // failed probe, with either is only not-connected.
        assert_eq!(linux_capability_state("globalShortcuts", &json!({"authorized":false,"discoverable":true}), &json!({})).0, "desktop.linuxStatusNotConnected");
        assert_eq!(linux_capability_state("globalShortcuts", &json!({"authorized":false}), &json!({})).0, "desktop.linuxStatusNotConnected");
    }

    #[test]
    fn failed_probe_is_neither_denied_nor_granted() {
        let cap = json!({"available":null,"discoverable":null,"authorized":null,"probeState":"failed"});
        let (badge, hint) = linux_capability_state("globalShortcuts", &cap, &json!({}));
        assert_eq!(badge, "desktop.linuxStatusNotConnected");
        assert_eq!(hint, "desktop.linuxCapabilityProbeFailedHint");
    }

    #[test]
    fn available_without_authorization_evidence_is_not_granted() {
        // No authorization notion: plain ready, never an explicit grant.
        assert_eq!(
            linux_capability_state("nativeClipboard", &json!({"available":true}), &json!({})).0,
            "desktop.linuxStatusAvailable"
        );
        // No live session: never shown ready/authorized or pending,
        // whatever a legacy probeState marker claims.
        assert_eq!(
            linux_capability_state("globalShortcuts", &json!({"available":true,"authorized":false,"discoverable":true,"probeState":"authorization-required"}), &json!({})),
            ("desktop.linuxStatusNotConnected", "desktop.linuxCapabilityNotReady")
        );
        assert_eq!(
            linux_capability_state("remoteDesktopKeyboard", &json!({"available":true,"authorized":false,"discoverable":true,"probeState":"detected"}), &json!({})),
            ("desktop.linuxStatusNotConnected", "desktop.linuxCapabilityNotReady")
        );
        // Unknown probe: never available even if a stale fact says so.
        assert_eq!(
            linux_capability_state("nativeClipboard", &json!({"available":true,"discoverable":null,"probeState":"unknown"}), &json!({})).0,
            "desktop.linuxStatusNotConnected"
        );
        assert_eq!(
            linux_capability_state("globalShortcuts", &json!({"available":true,"authorized":false,"discoverable":null,"probeState":"failed"}), &json!({})),
            ("desktop.linuxStatusNotConnected", "desktop.linuxCapabilityProbeFailedHint")
        );
    }

    #[test]
    fn unknown_discovery_is_neither_pending_nor_denied() {
        for cap in [
            json!({"available":false,"discoverable":null,"probeState":"failed"}),
            json!({"available":false,"discoverable":null,"authorized":false}),
            json!({"available":false,"authorized":false,"probeState":"unknown"}),
            json!({"available":false,"authorized":false,"probeState":"authorization-required"}),
        ] {
            assert_eq!(
                linux_capability_state("globalShortcuts", &cap, &json!({})).0,
                "desktop.linuxStatusNotConnected"
            );
        }
        // A proven interface without a live session is detected only:
        // never pending authorization, whatever marker is present.
        assert_eq!(
            linux_capability_state("globalShortcuts", &json!({"available":false,"discoverable":true,"authorized":false,"probeState":"authorization-required"}), &json!({})).0,
            "desktop.linuxStatusNotConnected"
        );
        assert_eq!(
            linux_capability_state("globalShortcuts", &json!({"available":false,"discoverable":true,"authorized":false,"probeState":"detected"}), &json!({})).0,
            "desktop.linuxStatusNotConnected"
        );
        // An unconsumed pending marker without the proven interface is
        // likewise not pending authorization.
        assert_eq!(
            linux_capability_state("remoteDesktopKeyboard", &json!({"available":false,"discoverable":null,"authorized":true,"probeState":"authorization-required"}), &json!({})).0,
            "desktop.linuxStatusNotConnected"
        );
    }

    #[test]
    fn enabled_atspi_without_target_reports_no_editor() {
        let data = json!({"text": {"enabled": true, "targetAvailable": false}});
        let capability = json!({"available": false, "authorized": false, "discoverable": false});
        for id in ["atspi", "cursorContext", "editObservation"] {
            assert_eq!(
                linux_capability_state(id, &capability, &data),
                (
                    "desktop.linuxStatusNoEditor",
                    "desktop.linuxTargetNotReadyHint"
                )
            );
        }
        assert_eq!(
            linux_capability_state("atspi", &capability, &json!({"text":{"enabled":false}})).0,
            "desktop.linuxStatusNotConnected"
        );
        assert_eq!(
            linux_capability_state("atspi", &capability, &json!({})).0,
            "desktop.linuxStatusNotConnected"
        );
    }

    #[test]
    fn disabled_atspi_and_no_session_portal_have_distinct_instructions() {
        let capability = json!({"available": false, "authorized": false, "discoverable": true});
        assert_eq!(
            linux_capability_state("atspi", &capability, &json!({"text":{"enabled":false}})),
            ("desktop.linuxStatusNotConnected", "desktop.linuxChannelDisabledHint")
        );
        // No live session is not-connected (enablable on demand), not
        // a pending authorization or a denial.
        assert_eq!(
            linux_capability_state("remoteDesktopKeyboard", &capability, &json!({})),
            ("desktop.linuxStatusNotConnected", "desktop.linuxCapabilityNotReady")
        );
    }

    #[test]
    fn channel_status_distinguishes_five_states_without_probe_success() {
        assert_eq!(linux_channel_status("x11", &json!({"x11":{"enabled":true}})), "desktop.linuxStatusAvailable");
        assert_eq!(linux_channel_status("x11", &json!({"x11":{"enabled":false}})), "desktop.linuxStatusUnsupported");
        assert_eq!(linux_channel_status("x11", &json!({"x11":{}})), "desktop.linuxStatusNotConnected");
        assert_eq!(linux_channel_status("portal", &json!({"portal":{"enabled":false},"capabilities":{"remoteDesktopKeyboard":{"discoverable":false}}})), "desktop.linuxStatusUnsupported");
        assert_eq!(linux_channel_status("portal", &json!({"portal":{"enabled":false}})), "desktop.linuxStatusNotConnected");
        assert_eq!(linux_channel_status("portal", &json!({"portal":{"enabled":false},"capabilities":{"remoteDesktopKeyboard":{"discoverable":true,"authorized":false,"probeState":"authorization-required"}}})), "desktop.linuxStatusNotConnected");
        assert_eq!(linux_channel_status("global", &json!({"global":{"enabled":false},"capabilities":{"globalShortcuts":{"discoverable":true,"authorized":false,"probeState":"detected"}}})), "desktop.linuxStatusNotConnected");
        assert_eq!(linux_channel_status("portal", &json!({"portal":{"enabled":false},"capabilities":{"remoteDesktopKeyboard":{"discoverable":null,"probeState":"failed"}}})), "desktop.linuxStatusNotConnected");
        assert_eq!(linux_channel_status("portal", &json!({"portal":{"enabled":false},"capabilities":{"remoteDesktopKeyboard":{"discoverable":true,"probeState":"unavailable"}}})), "desktop.linuxStatusUnsupported");
        assert_eq!(linux_channel_status("portal", &json!({"portal":{"enabled":true,"restoreTokenStored":true}})), "desktop.linuxStatusAvailable");
        assert_eq!(linux_channel_status("text", &json!({"text":{"enabled":false}})), "desktop.linuxStatusNotConnected");
        assert_eq!(linux_channel_status("ibus", &json!({"ibus":{"registered":true,"selected":false}})), "desktop.linuxStatusNotConnected");
    }
}
