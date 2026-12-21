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
    if capability["available"] == true {
        return ("settings.channels.enabled", "desktop.linuxCapabilityReady");
    }
    // These facts describe readiness of the focused editable target.
    if matches!(id, "atspi" | "cursorContext" | "editObservation") {
        return if data["text"]["enabled"] == true {
            (
                "desktop.linuxTargetNotReady",
                "desktop.linuxTargetNotReadyHint",
            )
        } else {
            (
                "settings.channels.disabled",
                "desktop.linuxChannelDisabledHint",
            )
        };
    }
    if capability["discoverable"] == false {
        (
            "settings.channels.disabled",
            "desktop.linuxCapabilityUnavailable",
        )
    } else if capability["authorized"] == false
        && matches!(
            id,
            "remoteDesktopKeyboard" | "syntheticCtrlV" | "globalShortcuts"
        )
    {
        (
            "settings.channels.disabled",
            "desktop.linuxAuthorizationRequired",
        )
    } else {
        (
            "settings.channels.disabled",
            "desktop.linuxCapabilityNotReady",
        )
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
    pub(crate) requesting: bool,
    hotkey: Option<HotkeyStatus>,
    network: Option<(Instant, Option<u64>)>,
    testing: bool,
    #[cfg(windows)]
    ime: Option<openless_core::shared_types::WindowsImeStatus>,
    #[cfg(target_os = "linux")]
    pub(super) system: serde_json::Value,
    #[cfg(target_os = "linux")]
    updating: bool,
}
impl Privacy {
    pub(super) fn hotkey_failed(&self) -> bool {
        self.hotkey
            .as_ref()
            .is_some_and(|v| v.state == HotkeyStatusState::Failed)
    }
}
impl Workspace {
    pub(super) fn hotkey_status(&mut self, status: HotkeyStatus, cx: &mut Context<Self>) {
        self.settings.privacy.hotkey = Some(status);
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
        if state.checking || state.requesting {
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
                        #[cfg(windows)]
                        {
                            state.ime = Some(values.3);
                        }
                        if retry {
                            s.retry_shortcuts(cx)
                        }
                    }
                    Err(e) => s.toast(e.to_string(), true, cx),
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
        if state.requesting {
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
        state.requesting = true;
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
                s.settings.privacy.requesting = false;
                match result {
                    Ok(granted) => {
                        if cfg!(target_os = "macos") && !granted {
                            s.open_permission(if mic { "microphone" } else { "accessibility" }, cx);
                        }
                    }
                    Err(e) => s.toast(e.to_string(), true, cx),
                }
                s.check_permissions(cx);
            },
        );
        cx.notify()
    }
    pub(super) fn retry_shortcuts(&mut self, cx: &mut Context<Self>) {
        if let Err(e) = self.desktop.platform.start(&self.desktop.core) {
            self.toast(e.to_string(), true, cx)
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
    pub(crate) fn status_badge(&self, title: impl Into<SharedString>, success: bool) -> Div {
        let p = self.p;
        row()
            .min_w(dp(78.))
            .justify_center()
            .flex_shrink_0()
            .px(dp(12.))
            .py(dp(4.))
            .gap(dp(4.))
            .rounded_full()
            .bg(if success {
                p.green.opacity(0.12)
            } else {
                p.surface
            })
            .when(success, |d| d.child(icon("check", 12., p.green)))
            .child(label(
                title,
                12.,
                if success { p.green } else { p.secondary },
            ))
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
        row()
            .gap(dp(8.))
            .child(self.status_badge(
                self.t(&format!("settings.permissions.{text}")),
                perm == Some(Permission::Granted),
            ))
            .when_some(button, |d, name| {
                d.child(
                    p.button(
                        if mic { "allow-mic" } else { "allow-access" },
                        self.t(if state.requesting {
                            "settings.permissions.checking"
                        } else {
                            name
                        }),
                    )
                    .on_press(self.click(cx, move |s, _, cx| s.request_permission(mic, cx))),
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
                        .child(self.status_badge(self.t(trigger), installed))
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
        if let Some(ime) = &state.ime {
            use openless_core::shared_types::WindowsImeInstallState as Install;
            let key = match ime.state {
                Install::Installed => "settings.permissions.windowsIme.installed",
                Install::NotInstalled => "settings.permissions.windowsIme.notInstalled",
                Install::RegistrationBroken => "settings.permissions.windowsIme.registrationBroken",
                Install::NotWindows => "settings.permissions.windowsIme.notWindows",
            };
            card = card.child(self.setting_label(
                self.t("settings.permissions.windowsImeLabel"),
                ime.message.clone(),
                self.status_badge(self.t(key), ime.state == Install::Installed),
            ));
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
                            latency.map(|ms| format!("{ms} ms")).unwrap_or_default(),
                            12.,
                            p.muted,
                        )
                        .min_w(dp(56.))
                        .justify_end()
                        .flex_shrink_0(),
                    )
                    .child(self.status_badge(net, !state.testing && latency.is_some()))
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
                            return s.problem("5 – 200", cx);
                        };
                        s.confirmed(cx);
                        s.edit("/historyMaxEntries", next, cx);
                    },
                );
            }));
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
                    Ok(state) => s.settings.privacy.system = state,
                    Err(e) => {
                        s.toast(e.to_string(), true, cx);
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
                    .child(self.status_badge(self.t(status), ready))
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
            let title = if data[id].is_null() {
                "settings.permissions.checking"
            } else if !active {
                "settings.channels.disabled"
            } else if id == "ibus" && data[id]["selected"] != true {
                "desktop.ibusWait"
            } else if id == "portal" && data[id]["restoreTokenStored"] != true {
                "desktop.portalTemporary"
            } else {
                "settings.channels.enabled"
            };
            let button = if active {
                "settings.shortcuts.disable"
            } else if id == "portal" || id == "global" {
                "settings.permissions.grant"
            } else {
                "settings.shortcuts.enable"
            };
            let backend = match id {
                "text" => "atspi",
                "ibus" => "ibusEngine",
                "portal" => "remoteDesktopKeyboard",
                _ => "globalShortcuts",
            };
            let row_controls = row()
                .gap(dp(7.))
                .when(recommended == backend, |d| {
                    d.child(p.badge(self.t("desktop.linuxRecommended")))
                })
                .child(self.status_badge(self.t(title), active))
                .when(!(id == "portal" && active) && id != "x11", |d| {
                    d.child(p.button(id, self.t(button)).when_else(
                        !state.updating,
                        |d| {
                            d.on_press(self.click(cx, move |s, _, cx| {
                                s.update_linux_input(Some((id, !active)), cx)
                            }))
                        },
                        |d| d.opacity(0.5),
                    ))
                })
                .when(id == "portal", |d| {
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
                let Some(available) = capability["available"].as_bool() else {
                    continue;
                };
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
                    self.status_badge(self.t(badge), available),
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
                    let available = entry["available"] == true;
                    body = body.child(self.setting_label(
                        format!(
                            "{} · {}",
                            self.t(title_key),
                            self.linux_backend_label(entry["id"].as_str().unwrap_or_default())
                        ),
                        self.t(if available {
                            "desktop.linuxFallbackSelectedHint"
                        } else {
                            "desktop.linuxIndependentProbeUnavailableHint"
                        }),
                        self.status_badge(
                            self.t(if available {
                                "desktop.linuxFallbackSelected"
                            } else {
                                "desktop.linuxIndependentProbeUnavailable"
                            }),
                            available,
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
    use super::{linux_capability_state, linux_capability_title, linux_connection_hint};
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
            "desktop.linuxCapabilityReady",
            "desktop.linuxCapabilityUnavailable",
            "desktop.linuxCapabilityNotReady",
            "desktop.linuxCapabilityUnsupported",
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
    fn enabled_atspi_without_target_does_not_request_authorization() {
        let data = json!({"text": {"enabled": true, "targetAvailable": false}});
        let capability = json!({"available": false, "authorized": false, "discoverable": false});
        for id in ["atspi", "cursorContext", "editObservation"] {
            assert_eq!(
                linux_capability_state(id, &capability, &data),
                (
                    "desktop.linuxTargetNotReady",
                    "desktop.linuxTargetNotReadyHint"
                )
            );
        }
    }

    #[test]
    fn disabled_atspi_and_unauthorized_portal_have_distinct_instructions() {
        let capability = json!({"available": false, "authorized": false});
        assert_eq!(
            linux_capability_state("atspi", &capability, &json!({"text":{"enabled":false}})).1,
            "desktop.linuxChannelDisabledHint"
        );
        assert_eq!(
            linux_capability_state("remoteDesktopKeyboard", &capability, &json!({})).1,
            "desktop.linuxAuthorizationRequired"
        );
    }
}
