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

#[derive(Default)]
pub(crate) struct Privacy {
    pub(crate) microphone: Option<Permission>,
    pub(crate) accessibility: Option<Permission>,
    checking: bool,
    invalidated: bool,
    pub(crate) requesting_mic: bool,
    pub(crate) requesting_access: bool,
    hotkey: Option<HotkeyStatus>,
    network: Option<(Instant, Option<u64>)>,
    testing: bool,
    error: Option<SharedString>,
    #[cfg(windows)]
    ime: Option<openless_core::shared_types::WindowsImeStatus>,
    #[cfg(target_os = "linux")]
    system: serde_json::Value,
    #[cfg(target_os = "linux")]
    updating: bool,
}
impl Privacy {
    pub(crate) fn requesting(&self) -> bool {
        self.requesting_mic || self.requesting_access
    }
    fn start_query(&mut self) -> bool {
        if self.requesting() || self.checking {
            self.invalidated = true;
            return false;
        }
        self.invalidated = false;
        self.checking = true;
        true
    }

    // A lifecycle or Core event that arrived during a read supersedes that
    // snapshot. Coalesce the burst into one follow-up, including after a prompt.
    pub(super) fn permission_event(&mut self) {
        self.invalidated |= self.checking;
    }

    fn finish_query(&mut self) -> bool {
        self.checking = false;
        !self.invalidated && !self.requesting()
    }

    #[cfg(not(target_os = "macos"))]
    pub(super) fn hotkey_failed(&self) -> bool {
        self.hotkey.as_ref().is_some_and(needs_permission_retry)
    }
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub(super) enum HotkeyIssue {
    RegistrationFailed {
        partial: bool,
        body: Option<SharedString>,
    },
    Unavailable {
        body: Option<SharedString>,
        input_monitoring: bool,
    },
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum HotkeyBadgeTone {
    Success,
    Neutral,
    Warning,
    Error,
}

fn non_empty_text(text: &str) -> Option<SharedString> {
    let trimmed = text.trim();
    (!trimmed.is_empty()).then(|| SharedString::from(trimmed.to_owned()))
}

pub(super) fn classify_hotkey_status(status: &HotkeyStatus) -> Option<HotkeyIssue> {
    let installed = status.state == HotkeyStatusState::Installed;
    let status_msg = status.message.as_deref().and_then(non_empty_text);
    match status.last_error.as_ref() {
        Some(err) if err.code == "registration_failed" => Some(HotkeyIssue::RegistrationFailed {
            partial: installed,
            body: status_msg.or_else(|| non_empty_text(&err.message)),
        }),
        Some(err) => Some(HotkeyIssue::Unavailable {
            body: status_msg.or_else(|| non_empty_text(&err.message)),
            input_monitoring: err.code == "input_monitoring_unconfirmed",
        }),
        None if status.state == HotkeyStatusState::Failed => Some(HotkeyIssue::Unavailable {
            body: status_msg,
            input_monitoring: false,
        }),
        None => None,
    }
}

#[cfg(any(not(target_os = "macos"), test))]
fn needs_permission_retry(status: &HotkeyStatus) -> bool {
    status.state == HotkeyStatusState::Failed
        && status
            .last_error
            .as_ref()
            .is_none_or(|err| err.code != "registration_failed")
}

impl Workspace {
    fn hotkey_issue_copy(&self, issue: &HotkeyIssue) -> (SharedString, Vec<SharedString>, bool) {
        let (title_key, raw_body, fallback_key, partial) = match issue {
            HotkeyIssue::RegistrationFailed { partial, body } => (
                if *partial {
                    "desktop.hotkeyPartialFailedTitle"
                } else {
                    "desktop.hotkeyRegistrationFailedTitle"
                },
                body.as_ref(),
                "desktop.hotkeyRegistrationFailedDesc",
                *partial,
            ),
            HotkeyIssue::Unavailable { body, .. } => (
                "desktop.hotkeyFailedTitle",
                body.as_ref(),
                "settings.permissions.hotkeyFailed",
                false,
            ),
        };
        let lines = raw_body
            .map(|text| {
                text.lines()
                    .map(str::trim)
                    .filter(|line| !line.is_empty())
                    .map(|line| SharedString::from(line.to_owned()))
                    .collect::<Vec<_>>()
            })
            .filter(|lines| !lines.is_empty())
            .unwrap_or_else(|| vec![self.t(fallback_key)]);
        (self.t(title_key), lines, partial)
    }

    pub(super) fn hotkey_issue_banner(
        &self,
        in_privacy: bool,
        cx: &Context<Self>,
    ) -> Option<Div> {
        let issue = self
            .settings
            .privacy
            .hotkey
            .as_ref()
            .and_then(classify_hotkey_status)?;
        let (title, lines, partial) = self.hotkey_issue_copy(&issue);
        let p = self.p;
        let stacked = self.prefs.stacked_row_layout || self.size.width < 830.;
        let (bg, border, accent) = if partial {
            let amber_bg = Hsla::from(rgb(if p.dark { 0xfbbf24 } else { 0xd97706 }));
            let amber_fg = Hsla::from(rgb(if p.dark { 0xfbbf24 } else { 0xb45309 }));
            (
                amber_bg.opacity(if p.dark { 0.16 } else { 0.10 }),
                amber_bg.opacity(0.28),
                amber_fg,
            )
        } else {
            (
                p.red.opacity(if p.dark { 0.14 } else { 0.08 }),
                p.red.opacity(0.24),
                p.red,
            )
        };
        let action = match (&issue, in_privacy) {
            (HotkeyIssue::RegistrationFailed { .. }, true) => Some((
                "privacy-open-shortcuts",
                "desktop.openShortcuts",
                "shortcuts",
            )),
            (HotkeyIssue::Unavailable { .. }, false) => Some((
                "shortcuts-host-open-perms",
                "desktop.openPermissions",
                "privacy",
            )),
            _ => None,
        };
        let live_id = if in_privacy {
            "privacy-hotkey-live-region"
        } else {
            "shortcuts-hotkey-live-region"
        };
        let live_text = format!(
            "{title} —\u{00A0}{}",
            lines
                .iter()
                .map(|line| line.as_ref())
                .collect::<Vec<&str>>()
                .join(" ")
        )
        .into();
        let body = col()
            .gap(dp(4.))
            .min_w_0()
            .when_else(stacked, |d| d.w_full(), |d| d.flex_1())
            .child(paragraph(title, 13., accent).font_weight(FontWeight::SEMIBOLD))
            .child(
                col()
                    .gap(dp(2.))
                    .w_full()
                    .min_w_0()
                    .children(lines.into_iter().map(|line| paragraph(line, 12.5, p.text))),
            );
        Some(
            div()
                .flex()
                .relative()
                .w_full()
                .min_w_0()
                .p(dp(12.))
                .gap(dp(10.))
                .rounded(radius::inner(radius::CARD, 16.))
                .bg(bg)
                .border_1()
                .border_color(border)
                .when_else(
                    stacked,
                    |d| d.flex_col().items_start(),
                    |d| d.flex_row().items_start().justify_between(),
                )
                .child(crate::access::live_region(live_id, live_text, !partial))
                .child(
                    row()
                        .items_start()
                        .gap(dp(8.))
                        .min_w_0()
                        .when_else(stacked, |d| d.w_full(), |d| d.flex_1())
                        .child(div().pt(dp(2.)).flex_shrink_0().child(icon("alert", 15., accent)))
                        .child(body),
                )
                .when_some(action, |d, (id, label_key, section)| {
                    d.child(
                        p.button(id, self.t(label_key))
                            .flex_shrink_0()
                            .on_press(self.click(cx, move |s, _, cx| {
                                s.route_settings(section, "", cx)
                            })),
                    )
                }),
        )
    }

    pub(super) fn hotkey_status(&mut self, status: HotkeyStatus, cx: &mut Context<Self>) {
        let installed = status.state == HotkeyStatusState::Installed;
        let issue = classify_hotkey_status(&status);
        self.settings.privacy.hotkey = Some(status);
        #[cfg(target_os = "macos")]
        self.settings.privacy.permission_event();
        if installed {
            self.resolve_notification("platform-start-failed", cx);
        }
        match issue {
            None => {
                if installed {
                    self.resolve_notification("hotkey-failed", cx);
                }
            }
            Some(issue) => {
                let on_hotkey_page = self.page == Page::Settings
                    && matches!(self.settings.section, "shortcuts" | "privacy");
                if !on_hotkey_page && !self.guide_open() && !self.defer_platform_start {
                    let (title, lines, partial) = self.hotkey_issue_copy(&issue);
                    let body = lines
                        .iter()
                        .map(|line| line.as_ref())
                        .collect::<Vec<&str>>()
                        .join("\n");
                    let (kind, action_key, section) = match issue {
                        HotkeyIssue::RegistrationFailed { .. } => (
                            if partial {
                                crate::notifications::NotifKind::Warning
                            } else {
                                crate::notifications::NotifKind::Error
                            },
                            "desktop.openShortcuts",
                            "shortcuts",
                        ),
                        HotkeyIssue::Unavailable { .. } => (
                            crate::notifications::NotifKind::Error,
                            "desktop.openPermissions",
                            "privacy",
                        ),
                    };
                    let spec = crate::notifications::NotificationSpec::new(title, body, kind)
                        .key("hotkey-failed")
                        .decision()
                        .action(crate::notifications::NotifAction::primary(
                            self.t(action_key),
                            std::rc::Rc::new(move |s, _, cx| {
                                s.go(Page::Settings, cx);
                                s.route_settings(section, "", cx);
                            }),
                        ));
                    self.notify(spec, cx);
                }
            }
        }
        if self.page == Page::Settings || self.guide_open() {
            cx.notify()
        }
    }
    pub(super) fn privacy_on_focus(&mut self, cx: &mut Context<Self>) {
        self.check_permissions(cx);
        if self.settings.privacy.network.is_none_or(|(at, _)| at.elapsed() > Duration::from_secs(30)) {
            self.check_network(cx);
        }
    }

    #[cfg(target_os = "macos")]
    pub(super) fn shortcut_access_granted(&mut self, cx: &mut Context<Self>) {
        if self.defer_platform_start {
            self.start_after_setup(cx);
        } else if !self.guide_waits_for_access() {
            self.desktop.platform.shortcut_permissions_changed();
        }
    }

    pub(crate) fn check_permissions(&mut self, cx: &mut Context<Self>) {
        let state = &mut self.settings.privacy;
        if !state.start_query() {
            return;
        }
        let core = self.desktop.core.clone();
        #[cfg(windows)]
        let platform = self.desktop.platform.clone();
        self.work(
            cx,
            async move {
                let api = &core.services().platform;
                let openless_core::PermissionSnapshot {
                    microphone,
                    accessibility,
                } = api.permission_snapshot().await?;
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
                if !state.finish_query() {
                    s.check_permissions(cx);
                    return;
                }
                match result {
                    Ok(values) => {
                        #[cfg(not(target_os = "macos"))]
                        let retry = !s.defer_platform_start
                            && values.1 == Permission::Granted
                            && state.accessibility != Some(Permission::Granted)
                            && values.2.as_ref().is_some_and(needs_permission_retry);
                        let resolved = values.2.as_ref().is_some_and(|v| {
                            v.state == HotkeyStatusState::Installed && v.last_error.is_none()
                        });
                        state.microphone = Some(values.0);
                        state.accessibility = Some(values.1);
                        state.hotkey = values.2;
                        state.error = None;
                        #[cfg(windows)]
                        {
                            state.ime = Some(values.3);
                        }
                        if resolved {
                            s.resolve_notification("hotkey-failed", cx);
                            s.resolve_notification("platform-start-failed", cx);
                        }
                        s.reconcile_guide_permission_recovery(cx);
                        #[cfg(target_os = "macos")]
                        if values.1 == Permission::Granted {
                            s.shortcut_access_granted(cx);
                        }
                        #[cfg(not(target_os = "macos"))]
                        if retry && !s.guide_waits_for_access() {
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
    pub fn open_permission(&mut self, pane: &str, cx: &mut Context<Self>) {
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
        if let Err(error) = self.desktop.core.request_host_action(
            openless_core::HostAction::OpenSystemSettings(pane.into()),
        ) {
            self.toast(error.to_string(), true, cx);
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
            return;
        }
        if cfg!(windows)
            || (!mic && prior == Some(Permission::Granted) && self.desktop.platform.scoped_app_access())
            || (cfg!(target_os = "macos")
                && mic
                && matches!(prior, Some(Permission::Denied | Permission::Restricted)))
        {
            self.open_permission(if mic { "microphone" } else { "accessibility" }, cx);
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
                let decision = if mic {
                    platform.request_microphone_permission().await?;
                    platform.permission_snapshot().await?.microphone
                } else {
                    platform.request_accessibility_permission().await?;
                    platform.permission_snapshot().await?.accessibility
                };
                Ok(decision)
            },
            move |s, result, cx| {
                if mic {
                    s.settings.privacy.requesting_mic = false;
                } else {
                    s.settings.privacy.requesting_access = false;
                }
                match result {
                    Ok(decision) => {
                        s.settings.privacy.error = None;
                        if cfg!(target_os = "macos")
                            && matches!(decision, Permission::Denied | Permission::Restricted)
                        {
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
        if self.defer_platform_start || self.guide_waits_for_access() {
            return;
        }
        #[cfg(target_os = "macos")]
        let result = self.desktop.platform.reset_shortcuts(&self.desktop.core);
        #[cfg(not(target_os = "macos"))]
        let result = self.desktop.platform.start(&self.desktop.core);
        match result {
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
                let start = Instant::now();
                let endpoint = format!("{}/packs?limit=1", openless_core::MARKETPLACE_BASE_URL);
                openless_core::net::http()
                    .get(endpoint)
                    .timeout(Duration::from_secs(8))
                    .send()
                    .await?;
                Ok(start.elapsed().as_millis() as u64)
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
    fn hotkey_status_badge(
        &self,
        title: impl Into<SharedString>,
        tone: HotkeyBadgeTone,
    ) -> MorphButton {
        let p = self.p;
        let title = title.into();
        let amber_bg = Hsla::from(rgb(if p.dark { 0xfbbf24 } else { 0xd97706 }));
        let amber_fg = Hsla::from(rgb(if p.dark { 0xfbbf24 } else { 0xb45309 }));
        let (fg, bg, lead) = match tone {
            HotkeyBadgeTone::Success => (p.green, p.green.opacity(0.12), Some(("check", p.green))),
            HotkeyBadgeTone::Neutral => (p.secondary, p.surface, None),
            HotkeyBadgeTone::Warning => (
                amber_fg,
                amber_bg.opacity(if p.dark { 0.18 } else { 0.14 }),
                Some(("alert", amber_fg)),
            ),
            HotkeyBadgeTone::Error => (
                p.red,
                p.red.opacity(if p.dark { 0.18 } else { 0.12 }),
                Some(("alert", p.red)),
            ),
        };
        let id = ElementId::from("hotkey-status");
        let shell = row()
            .id(ElementId::NamedChild(
                Box::new(id.clone()),
                "pill".into(),
            ))
            .named(title.clone())
            .flex_shrink_0()
            .rounded_full()
            .bg(bg);
        let morph = p
            .morph(id, shell, title, fg)
            .font_size(12.)
            .font_weight(FontWeight::NORMAL)
            .pad_x(12.)
            .height(26.)
            .min_w(78.);
        match lead {
            Some((name, color)) => morph.leading(name, 12., color),
            None => morph,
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
            Some(Permission::Granted) if !mic && self.desktop.platform.scoped_app_access() => {
                ("granted", Some("settings.permissions.openSystem"))
            }
            Some(Permission::Granted) => ("granted", None),
            Some(Permission::Unsupported) => ("notApplicable", None),
            Some(Permission::NoDevice) => ("micNoDevice", None),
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
        let show_restart = !self.guide_open() && cfg!(target_os = "macos")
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
                        p.control(btn_id).bg(p.surface).named(btn_name).when_else(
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
            .when(show_restart, |d| {
                d.child(
                    p.button(
                        "restart-app",
                        self.t("settings.about.updateDialog.restartNow"),
                    )
                    .on_press(self.click(cx, |s, _, cx| {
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
                p.button("guide", self.t("desktopGuide.reopen"))
                    .on_press(self.click(cx, |s, _, cx| s.show_guide(true, cx))),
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
                    let scoped = self.desktop.platform.scoped_app_access();
                    d.child(self.setting(
                        if scoped { "desktop.appAccessLabel" } else { "settings.permissions.accLabel" },
                        if scoped { "desktop.appAccessHint" } else { "settings.permissions.accDesc" },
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
            let issue = status.and_then(classify_hotkey_status);
            let healthy =
                status.is_some_and(|s| s.state == HotkeyStatusState::Installed) && issue.is_none();
            let (trigger, tone) = match &issue {
                Some(HotkeyIssue::RegistrationFailed { partial: true, .. }) => {
                    ("desktop.hotkeyPartialFailed", HotkeyBadgeTone::Warning)
                }
                Some(HotkeyIssue::RegistrationFailed { partial: false, .. }) => (
                    "desktop.hotkeyRegistrationFailed",
                    HotkeyBadgeTone::Error,
                ),
                Some(HotkeyIssue::Unavailable { .. }) => {
                    ("settings.permissions.hotkeyFailed", HotkeyBadgeTone::Error)
                }
                None if healthy => (
                    "settings.permissions.hotkeyInstalled",
                    HotkeyBadgeTone::Success,
                ),
                None => (
                    "settings.permissions.hotkeyStarting",
                    HotkeyBadgeTone::Neutral,
                ),
            };
            let adapter = match status.map(|s| &s.adapter) {
                Some(HotkeyAdapterKind::MacEventTap) => "hotkey.adapter.macEventTap",
                Some(HotkeyAdapterKind::WindowsLowLevel) => "hotkey.adapter.windowsLowLevel",
                Some(HotkeyAdapterKind::Fcitx5) => "hotkey.adapter.fcitx5",
                Some(HotkeyAdapterKind::X11) => "hotkey.adapter.x11",
                Some(HotkeyAdapterKind::XdgGlobalShortcuts) => "hotkey.adapter.xdgGlobalShortcuts",
                Some(HotkeyAdapterKind::Unavailable) | None => "hotkey.adapter.unavailable",
            };
            let hint = if issue.is_some() {
                self.t(adapter)
            } else {
                status
                    .and_then(|s| s.message.as_deref())
                    .and_then(non_empty_text)
                    .unwrap_or_else(|| self.t(adapter))
            };
            let input_monitoring = matches!(
                issue,
                Some(HotkeyIssue::Unavailable {
                    input_monitoring: true,
                    ..
                })
            );
            card = card
                .child(
                    self.setting_label(
                        self.t("settings.permissions.hotkeyLabel"),
                        hint,
                        row()
                            .flex_wrap()
                            .justify_end()
                            .gap(dp(9.))
                            .child(self.hotkey_status_badge(self.t(trigger), tone))
                            .when(input_monitoring, |d| {
                                d.child(
                                    p.button(
                                        "input-monitoring",
                                        self.t("settings.permissions.openSystem"),
                                    )
                                    .on_press(self.click(cx, |s, _, cx| {
                                        s.open_permission("input_monitoring", cx)
                                    })),
                                )
                            })
                            .when(!healthy, |d| {
                                d.child(
                                    p.button("retry-keys", self.t("common.retry"))
                                        .on_press(self.click(cx, |s, _, cx| s.retry_shortcuts(cx))),
                                )
                            }),
                    ),
                )
                .child(crate::motion::Disclosure {
                    id: "privacy-hotkey-issue".into(),
                    body: self
                        .hotkey_issue_banner(true, cx)
                        .map(|banner| div().w_full().min_w_0().pb(dp(8.)).child(banner)),
                });
        }
        #[cfg(target_os = "linux")]
        if state
            .hotkey
            .as_ref()
            .is_some_and(|s| s.last_error.is_some())
        {
            card = card.child(crate::motion::Disclosure {
                id: "privacy-hotkey-issue".into(),
                body: self
                    .hotkey_issue_banner(true, cx)
                    .map(|banner| div().w_full().min_w_0().pb(dp(8.)).child(banner)),
            });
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
                    self.status_badge(
                        "win-ime-status",
                        self.t(key),
                        ime.state == Install::Installed,
                    ),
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
                            latency
                                .map(|ms| format!("{ms}\u{00A0}ms"))
                                .unwrap_or_default(),
                            12.,
                            p.muted,
                        )
                        .min_w(dp(56.))
                        .justify_end()
                        .flex_shrink_0(),
                    )
                    .child(self.status_badge(
                        "network-status",
                        net,
                        !state.testing && latency.is_some(),
                    )),
            ),
        );
        let max = v.history_max_entries;
        let limit = p
            .button("history-limit", max.unwrap_or(200).to_string())
            .on_press(self.click(cx, move |s, w, cx| {
                let title = s.t("settings.recording.historyMaxEntriesLabel");
                s.dialog(
                    crate::actions::DialogSpec::new(
                        title.clone(),
                        "5 – 200",
                        s.t("channelEditor.save"),
                    )
                    .fields(vec![crate::actions::Field::new(
                        title,
                        max.map(|v| v.to_string()).unwrap_or_default(),
                    )]),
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
            body: state
                .error
                .clone()
                .map(|err| div().w_full().pt(dp(8.)).child(paragraph(err, 12.5, p.red))),
        });
        col().gap(dp(14.)).child(card).child(
            self.group_card("settings.dataStorage.title")
                .child(self.number_row(
                    "/historyRetentionDays",
                    "settings.recording.historyRetentionLabel",
                    "",
                    v.history_retention_days,
                    0..=365,
                    cx,
                ))
                .child(self.setting("settings.recording.historyMaxEntriesLabel", "", limit))
                .child(self.number_row(
                    "/polishContextWindowMinutes",
                    "settings.recording.polishContextWindowLabel",
                    "",
                    v.polish_context_window_minutes,
                    0..=60,
                    cx,
                )),
        )
    }
}

#[cfg(target_os = "linux")]
impl Workspace {
    fn update_linux_input(&mut self, change: Option<(&'static str, bool)>, cx: &mut Context<Self>) {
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
    fn linux_permissions(&self, cx: &Context<Self>) -> Div {
        let p = self.p;
        let state = &self.settings.privacy;
        let data = &state.system;
        let plugin = &data["fcitx"];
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
                    .child(self.status_badge("fcitx-status", self.t(status), ready)),
            ),
        );
        for (id, key, hint) in [
            ("global", "desktop.linuxGlobal", "desktop.linuxGlobalHint"),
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
            let row_controls = row()
                .gap(dp(7.))
                .child(self.status_badge(
                    SharedString::from(format!("linux-status-{id}")),
                    self.t(title),
                    active,
                ))
                .when(!(id == "portal" && active), |d| {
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
        body
    }
}

#[cfg(test)]
mod tests {
    use super::{
        HotkeyIssue, Privacy, classify_hotkey_status, needs_permission_retry,
    };
    use openless_core::{
        HotkeyStatus,
        shared_types::{HotkeyAdapterKind, HotkeyInstallError, HotkeyStatusState},
    };

    fn status(
        state: HotkeyStatusState,
        message: Option<&str>,
        last_error: Option<(&str, &str)>,
    ) -> HotkeyStatus {
        HotkeyStatus {
            adapter: HotkeyAdapterKind::WindowsLowLevel,
            state,
            message: message.map(str::to_owned),
            last_error: last_error.map(|(code, msg)| HotkeyInstallError {
                code: code.to_owned(),
                message: msg.to_owned(),
            }),
        }
    }

    #[test]
    fn activation_during_a_read_discards_the_stale_result_and_coalesces() {
        let mut p = Privacy::default();
        assert!(p.start_query());
        for _ in 0..10 {
            assert!(!p.start_query());
        }
        assert!(!p.finish_query());
        assert!(p.start_query());
        assert!(p.finish_query());
    }

    #[test]
    fn prompt_and_external_authorization_events_supersede_a_pending_read() {
        let mut p = Privacy::default();
        assert!(p.start_query());
        p.permission_event();
        assert!(!p.finish_query());
        p.requesting_mic = true;
        assert!(!p.start_query());
        p.requesting_mic = false;
        assert!(p.start_query());
        assert!(p.finish_query());
    }

    #[test]
    fn installed_with_registration_failed_is_not_hidden_or_treated_as_permission_error() {
        let s = status(
            HotkeyStatusState::Installed,
            Some("Ctrl+Shift+D: already registered"),
            Some(("registration_failed", "Ctrl+Shift+D: already registered")),
        );
        assert_eq!(
            classify_hotkey_status(&s),
            Some(HotkeyIssue::RegistrationFailed {
                partial: true,
                body: Some("Ctrl+Shift+D: already registered".into()),
            })
        );
        assert!(!needs_permission_retry(&s));
    }

    #[test]
    fn installed_with_other_error_is_still_surfaced() {
        let s = status(
            HotkeyStatusState::Installed,
            Some("Input Monitoring unconfirmed"),
            Some(("input_monitoring_unconfirmed", "Input Monitoring unconfirmed")),
        );
        assert_eq!(
            classify_hotkey_status(&s),
            Some(HotkeyIssue::Unavailable {
                body: Some("Input Monitoring unconfirmed".into()),
                input_monitoring: true,
            })
        );
        assert!(!needs_permission_retry(&s));
    }

    #[test]
    fn failed_with_registration_failed_preserves_multiline_status_message() {
        let s = status(
            HotkeyStatusState::Failed,
            Some("Ctrl+Shift+D: conflict\nAlt+Q: conflict"),
            Some(("registration_failed", "Ctrl+Shift+D: conflict")),
        );
        assert_eq!(
            classify_hotkey_status(&s),
            Some(HotkeyIssue::RegistrationFailed {
                partial: false,
                body: Some("Ctrl+Shift+D: conflict\nAlt+Q: conflict".into()),
            })
        );
        assert!(!needs_permission_retry(&s));
    }

    #[test]
    fn blank_status_message_falls_back_to_last_error_message() {
        let s = status(
            HotkeyStatusState::Installed,
            Some("   \n  "),
            Some(("registration_failed", "Alt+Space: occupied")),
        );
        assert_eq!(
            classify_hotkey_status(&s),
            Some(HotkeyIssue::RegistrationFailed {
                partial: true,
                body: Some("Alt+Space: occupied".into()),
            })
        );
    }

    #[test]
    fn failed_without_last_error_stays_unavailable_and_allows_permission_retry() {
        let s = status(
            HotkeyStatusState::Failed,
            Some("Accessibility permission required"),
            None,
        );
        assert_eq!(
            classify_hotkey_status(&s),
            Some(HotkeyIssue::Unavailable {
                body: Some("Accessibility permission required".into()),
                input_monitoring: false,
            })
        );
        assert!(needs_permission_retry(&s));
    }

    #[test]
    fn clean_installed_and_starting_have_no_issue() {
        let installed = status(HotkeyStatusState::Installed, None, None);
        let starting = status(HotkeyStatusState::Starting, Some("Installing"), None);
        assert_eq!(classify_hotkey_status(&installed), None);
        assert_eq!(classify_hotkey_status(&starting), None);
        assert!(!needs_permission_retry(&installed));
        assert!(!needs_permission_retry(&starting));
    }
}
