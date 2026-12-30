mod about;
mod advanced;
mod appearance;
pub(crate) use appearance::{InterfaceBoot, Typography};
mod cloud;
mod controls;
mod general;
pub(crate) mod microphone;
mod models;
mod privacy;
mod remote;
mod services;
mod shortcuts;
pub(crate) use services::Next as ChannelDestination;

use crate::{
    shell::{
        Page, SIDEBAR_BELL_DP, SIDEBAR_HEADER_PR_DP, SIDEBAR_PAD_X_DP, SIDEBAR_WIDTH_DP, Workspace,
        sidebar_top_pt_dp,
    },
    widgets::*,
};
use gpui::{prelude::*, *};
use serde::Deserialize;
use std::{sync::LazyLock, time::Instant};
use unicode_normalization::UnicodeNormalization;

const SETTINGS_INSET: f32 = 28.;
const SETTINGS_CONTENT_MAX: f32 = 1056.;

fn settings_card_width(window_width: f32) -> f32 {
    ((window_width - SIDEBAR_WIDTH_DP - 2. * SETTINGS_INSET).min(SETTINGS_CONTENT_MAX)
        - 2. * crate::ui::space::GROUP)
        .max(0.)
}

#[derive(Deserialize)]
#[serde(rename_all = "camelCase")]
struct Target {
    section: &'static str,
    id: &'static str,
    icon: &'static str,
    title_key: &'static str,
    description_key: Option<&'static str>,
    keywords: String,
    titles: Vec<String>,
    #[serde(default)]
    beta: bool,
}
static TARGETS: LazyLock<Vec<Target>> = LazyLock::new(|| {
    serde_json::from_str(include_str!(concat!(env!("OUT_DIR"), "/settings.json")))
        .expect("settings catalog")
});

fn target(section: &str, id: &str) -> Option<&'static Target> {
    TARGETS.iter().find(|v| v.section == section && v.id == id)
}

#[derive(Default)]
pub struct Settings {
    nav_scroll: ScrollHandle,
    nav_layout: Option<(&'static str, f32)>,
    cloud: cloud::Cloud,
    models: models::Models,
    advanced: advanced::Advanced,
    services: services::Services,
    keys: shortcuts::Shortcuts,
    remote: remote::Remote,
    mic: microphone::Microphone,
    pub(crate) privacy: privacy::Privacy,
    preview: Option<Entity<crate::capsule::Preview>>,
    pub result_index: usize,
    pub previous: Page,
    pub focus_search: bool,
    pub(crate) section: &'static str,
    sub: &'static str,
    pub(crate) dir: i8,
    pub appearance: appearance::Appearance,
}

const SIDEBAR_HEADER_PL_DP: f32 = 8.;
const SIDEBAR_HEADER_GAP_DP: f32 = 12.;
const SIDEBAR_NAV_PAD_X_DP: f32 = 10.;
const SIDEBAR_NAV_ICON_DP: f32 = 16.;
const SIDEBAR_NAV_GAP_DP: f32 = 10.;

fn normalized(text: &str) -> String {
    text.nfkc().flat_map(char::to_lowercase).collect()
}

impl Workspace {
    pub(crate) fn record_shortcut(&mut self, w: &mut Window, cx: &mut Context<Self>) {
        self.capture_binding(shortcuts::Command::Record, w, cx);
    }
    pub fn open_settings(
        &mut self,
        section: &'static str,
        id: &'static str,
        cx: &mut Context<Self>,
    ) {
        if self.has_dialog() {
            return;
        }
        self.go(Page::Settings, cx);
        self.route_settings(section, id, cx);
    }
    pub fn route_settings(
        &mut self,
        section: &'static str,
        id: &'static str,
        cx: &mut Context<Self>,
    ) {
        let Some(page) = target(section, id).or_else(|| target(section, "")) else {
            return;
        };
        if self.before_channel_change(services::Next::Section(section, id), cx) {
            return;
        }
        self.leave_settings();
        self.reset_input("search");
        log::trace!("Settings {section}/{}", page.id);
        let prev_idx = TARGETS
            .iter()
            .position(|v| v.section == self.settings.section && v.id == self.settings.sub);
        let next_idx = TARGETS
            .iter()
            .position(|v| v.section == page.section && v.id == page.id);
        self.settings.dir = if self.settings.section == page.section {
            if !page.id.is_empty() && self.settings.sub.is_empty() {
                1
            } else if page.id.is_empty() && !self.settings.sub.is_empty() {
                -1
            } else if next_idx >= prev_idx {
                1
            } else {
                -1
            }
        } else if next_idx >= prev_idx {
            1
        } else {
            -1
        };
        self.settings.section = page.section;
        self.settings.sub = page.id;
        if page.id == "localModels" {
            self.fetch_models(cx)
        }
        if section == "advanced" {
            self.open_advanced(page.id, cx)
        }
        if section == "services" {
            self.services_enter(cx)
        }
        if section == "cloudServices" {
            self.cloud_on_focus(cx);
        }
        if section == "privacy" {
            self.check_permissions(cx);
            self.check_network(cx);
        }
        if page.id == "recording" {
            self.load_devices(cx)
        }
        if page.id == "phone" {
            self.load_pairing_code(cx)
        }
        self.changed = Instant::now();
        cx.notify();
    }
    pub(crate) fn settings_on_focus(&mut self, cx: &mut Context<Self>) {
        if self.settings.section == "privacy" {
            self.privacy_on_focus(cx);
        }
        if self.settings.sub == "recording" {
            self.load_devices(cx);
        }
        if !self.has_dialog() {
            if self.settings.section == "cloudServices" {
                self.cloud_on_focus(cx);
            } else if self.on_models() {
                self.refresh_models_on_focus(cx);
            } else if self.settings.section == "advanced" {
                self.advanced_on_focus(cx);
            }
        }
    }

    pub fn settings_event(
        &mut self,
        event: &openless_core::BackendEventKind,
        cx: &mut Context<Self>,
    ) {
        self.model_event(event, cx);
        use openless_core::BackendEventKind::*;
        match event {
            DictationStateChanged(_) | DictationJobsChanged(_)
                if self.page == Page::Settings && self.settings.sub == "recording" =>
            {
                self.mic_capture_changed(cx);
            }
            BackendStopping => self.settings.mic.leave(),
            MicrophoneDevicesChanged => {
                if self.guide_open()
                    || (self.page == Page::Settings && self.settings.section == "privacy")
                {
                    self.check_permissions(cx);
                }
                if self.page == Page::Settings
                    && matches!(self.settings.sub, "recording" | "smartMicrophone")
                {
                    self.load_devices(cx)
                }
            }
            SmartMicStatusChanged(_) => {
                if self.page == Page::Settings
                    && matches!(self.settings.sub, "recording" | "smartMicrophone")
                {
                    cx.notify()
                }
            }
            PermissionChanged(permissions) => {
                self.settings.privacy.permission_event();
                #[cfg(not(target_os = "macos"))]
                let retry = self.settings.privacy.retry_after_grant(permissions);
                self.settings.privacy.microphone = Some(permissions.microphone);
                self.settings.privacy.accessibility = Some(permissions.accessibility);
                self.reconcile_guide_permission_recovery(cx);
                #[cfg(target_os = "macos")]
                if permissions.accessibility == openless_core::PermissionState::Granted {
                    self.shortcut_access_granted(cx);
                }
                if self.page == Page::Settings
                    && matches!(self.settings.sub, "recording" | "smartMicrophone")
                {
                    self.load_devices(cx);
                }
                #[cfg(not(target_os = "macos"))]
                if retry {
                    self.retry_shortcuts(cx);
                }
                if self.page == Page::Settings || self.guide_open() {
                    cx.notify()
                }
            }
            HotkeyStatusChanged(status) => self.hotkey_status(status.clone(), cx),
            RemoteInputStatusChanged(status) => {
                if status.running {
                    self.settings.remote.error = None;
                    self.resolve_notification("remote-input-failed", cx);
                    self.load_pairing_code(cx)
                } else {
                    self.settings.remote.leave()
                }
                if self.page == Page::Settings && self.settings.sub == "phone" {
                    cx.notify()
                }
            }
            RemoteInputFailed(e) => {
                self.settings.remote.error = Some(e.reason.clone());
                if self.page == Page::Settings && self.settings.sub == "phone" {
                    cx.notify()
                } else {
                    let spec = crate::notifications::NotificationSpec::new(
                        self.t("desktop.remoteFailedTitle"),
                        e.reason.clone(),
                        crate::notifications::NotifKind::Error,
                    )
                    .key("remote-input-failed")
                    .action(crate::notifications::NotifAction::primary(
                        self.t("desktop.openRemote"),
                        std::rc::Rc::new(|s, _, cx| {
                            s.go(Page::Settings, cx);
                            s.route_settings("general", "phone", cx);
                        }),
                    ));
                    self.notify(spec, cx);
                }
            }
            _ => {}
        }
    }
    pub(crate) fn stop_preview(&mut self) {
        self.settings.preview = None;
    }
    pub fn leave_settings(&mut self) {
        self.settings.mic.leave();
        self.settings.cloud.leave();
        self.settings.models.support = None;
        self.stop_debug_tools();
        self.clear_search_settings();
        self.services_left();
        self.settings.remote.leave();
        self.settings.preview = None;
        self.reset_input("settings-filter");
    }
    pub fn settings_back(&mut self, w: &mut Window, cx: &mut Context<Self>) {
        if !self.input_value("search", cx).is_empty() {
            self.reset_input("search");
            self.settings.focus_search = true;
        } else if self.settings.section == "advanced"
            && self.settings.sub == "voiceEnhancement"
            && self.settings.advanced.detailed_dsp
        {
            self.settings.advanced.detailed_dsp = false;
        } else if self.channel_header().is_some() {
            self.before_channel_change(services::Next::List, cx);
        } else if !self.settings.sub.is_empty() && self.settings.section != "services" {
            self.route_settings(self.settings.section, "", cx);
        } else {
            self.go(self.settings.previous, cx);
        }
        w.focus(&self.focus);
        cx.notify();
    }
    pub fn open_search_item(&mut self, w: &mut Window, cx: &mut Context<Self>) {
        let query = self.input_value("search", cx);
        if query.trim().is_empty() || self.has_dialog() {
            return;
        }
        let items = self.matching_targets(&query);
        if let Some(item) = items
            .get(self.settings.result_index)
            .or_else(|| items.first())
        {
            w.focus(&self.focus);
            self.route_settings(item.section, item.id, cx)
        }
    }
    pub fn settings_key(
        &mut self,
        key: &str,
        cmd: bool,
        w: &mut Window,
        cx: &mut Context<Self>,
    ) -> bool {
        if self.siwc_cancel_key(key, cmd, cx) {
            return true;
        }
        if cmd && key == "f" && self.settings.section == "shortcuts" {
            self.focus_input("settings-filter", w, cx);
            return true;
        }
        if cmd && key == "n" && self.settings.section == "services" {
            return self.add_service_channel(cx);
        }
        if cmd && key == "s" && self.channel_header().is_some() {
            if self.channel_editor_ready() {
                self.before_channel_change(services::Next::List, cx);
            }
            return true;
        }
        if !cmd && matches!(key, "down" | "up") {
            let q = self.input_value("search", cx);
            if q.trim().is_empty() {
                return false;
            }
            let len = self.matching_targets(&q).len();
            if len != 0 {
                self.settings.result_index =
                    (self.settings.result_index + if key == "down" { 1 } else { len - 1 }) % len;
                cx.notify()
            }
            return true;
        }
        false
    }
    fn matching_targets(&self, query: &str) -> Vec<&'static Target> {
        let query = normalized(query.trim());
        let terms: Vec<_> = query.split_whitespace().collect();
        let contains = |haystack: &str| terms.iter().all(|term| haystack.contains(term));
        let mut matches = Vec::new();
        for item in TARGETS.iter() {
            let title = normalized(&self.t(item.title_key));
            let parent = if item.id.is_empty() {
                String::new()
            } else {
                normalized(&self.t(&format!("modal.sections.{}", item.section)))
            };
            let joined = format!("{title} {parent}");
            let score = if title == query {
                110
            } else if item.titles.contains(&query) {
                100
            } else if title.starts_with(&query) {
                80
            } else if item.titles.iter().any(|name| name.starts_with(&query)) {
                70
            } else if contains(&title) {
                55
            } else if item.titles.iter().any(|name| contains(name)) {
                45
            } else if contains(&joined) {
                25
            } else if terms.iter().all(|term| {
                joined.contains(term)
                    || item.keywords.contains(term)
                    || item.titles.iter().any(|title| title.contains(term))
            }) {
                0
            } else {
                continue;
            };
            matches.push((score + if item.id.is_empty() { 0 } else { 5 }, item));
        }
        matches.sort_by_key(|(score, _)| std::cmp::Reverse(*score));
        matches.into_iter().map(|(_, item)| item).collect()
    }
    pub fn settings_sidebar(&mut self, w: &mut Window, cx: &mut Context<Self>) -> Div {
        let p = self.p;
        let search = self.input_search("search", self.t("modal.searchPlaceholder"), w, cx);
        if std::mem::take(&mut self.settings.focus_search) {
            self.focus_input("search", w, cx)
        }
        let searching = !self.input_value("search", cx).trim().is_empty();
        let nav_layout = (self.settings.section, self.size.height);
        if self.settings.nav_layout.replace(nav_layout) != Some(nav_layout)
            && let Some(index) = TARGETS
                .iter()
                .filter(|item| item.id.is_empty())
                .position(|item| item.section == self.settings.section)
        {
            // ScrollHandle still has the old viewport until the resize frame is painted.
            let scroll = self.settings.nav_scroll.clone();
            w.on_next_frame(move |w, _| {
                scroll.scroll_to_item(index);
                w.refresh();
            });
        }
        let nav_height = if self.size.height < 630. { 38. } else { 44. };
        let nav = TARGETS
            .iter()
            .filter(|item| item.id.is_empty())
            .map(|item| {
                let active = !searching && self.settings.section == item.section;
                let color = if active { p.ink } else { p.secondary };
                let ico_key = SharedString::from(format!("set-nav-ico-{}", item.section));
                let sensor_key = SharedString::from(format!("set-nav-sensor-{}", item.section));
                row()
                    .id(item.section)
                    .relative()
                    .tab(self.t(item.title_key), active)
                    .min_h(dp(nav_height))
                    .flex_shrink_0()
                    .py(dp(8.))
                    .px(dp(SIDEBAR_NAV_PAD_X_DP))
                    .rounded(radius::md())
                    .gap(dp(SIDEBAR_NAV_GAP_DP))
                    .cursor_pointer()
                    .when(active, |d| d.bg(p.active))
                    .when(!active, |d| d.hover(move |s| s.bg(p.hover)))
                    .active(move |s| s.bg(p.pressed_bg()))
                    .child(crate::ui::hover_sensor(ico_key.clone(), sensor_key))
                    .child(
                        crate::ui::AnimatedIcon::new(item.icon, SIDEBAR_NAV_ICON_DP, color)
                            .key(ico_key),
                    )
                    .child(
                        paragraph(self.t(item.title_key), 13.5, color)
                            .w_auto()
                            .flex_1()
                            .min_w_0()
                            .font_weight(FontWeight::MEDIUM)
                            .line_height(dp(18.)),
                    )
                    .on_press(self.click(cx, move |s, w, cx| {
                        w.focus(&s.focus);
                        s.route_settings(item.section, "", cx)
                    }))
            });
        let language = if self.lang.code == "zh-CN" {
            "zh"
        } else {
            "en"
        };
        let links = [
            (
                "modal.sections.helpCenter",
                "help",
                format!("https://openless.top/{language}/docs/"),
            ),
            (
                "modal.sections.releaseNotes",
                "doc",
                "https://github.com/Open-Less/openless/releases".to_string(),
            ),
        ]
        .into_iter()
        .map(|(name, glyph, url)| {
            p.control(name)
                .h(dp(35.))
                .px(dp(10.))
                .gap(dp(9.))
                .child(icon(glyph, 14., p.secondary))
                .child(label(self.t(name), 13., p.secondary).flex_1())
                .child(icon("external", 11., p.muted))
                .on_press(self.click(cx, move |_, _, cx| cx.open_url(&url)))
        });
        let back_label = self.t("uiRefinement.back");
        col()
            .h_full()
            .flex_shrink_0()
            .w(dp(SIDEBAR_WIDTH_DP))
            .bg(p.side)
            .border_r_1()
            .border_color(p.line)
            .px(dp(SIDEBAR_PAD_X_DP))
            .pt(dp(sidebar_top_pt_dp(cfg!(target_os = "macos"))))
            .pb(dp(16.))
            .gap(dp(12.))
            .child(
                row()
                    .w_full()
                    .pl(dp(SIDEBAR_HEADER_PL_DP))
                    .pr(dp(SIDEBAR_HEADER_PR_DP))
                    .justify_between()
                    .gap(dp(SIDEBAR_HEADER_GAP_DP))
                    .child(
                        p.control("return")
                            .named(back_label.clone())
                            .flex_1()
                            .min_w_0()
                            .px(dp(6.))
                            .h(dp(SIDEBAR_BELL_DP))
                            .gap(dp(6.))
                            .justify_start()
                            .child(icon("chevLeft", 15., p.ink))
                            .child(
                                crate::access::text(div(), &back_label, false)
                                    .flex_1()
                                    .min_w_0()
                                    .truncate()
                                    .text_size(dp(14.))
                                    .line_height(dp(20.))
                                    .font_weight(FontWeight::SEMIBOLD)
                                    .text_color(p.ink)
                                    .hover_if_truncated(
                                        p,
                                        14.,
                                        FontWeight::SEMIBOLD,
                                        back_label.clone(),
                                    )
                                    .child(back_label),
                            )
                            .on_press(self.click(cx, |s, w, cx| {
                                w.focus(&s.focus);
                                s.go(s.settings.previous, cx)
                            })),
                    )
                    .child(self.bell_button(&cx.entity(), "settings-bell", cx)),
            )
            .child(search)
            .child(
                crate::ui::OverlayScroll::new("settings-links", p, col().gap(dp(4.)).children(nav))
                    .track_scroll(&self.settings.nav_scroll)
                    .surface(p.side)
                    .flex_1(),
            )
            .child(
                col()
                    .gap(dp(4.))
                    .pt(dp(12.))
                    .border_t_1()
                    .border_color(p.line)
                    .children(links),
            )
    }
    fn category_list(
        &self,
        pages: impl IntoIterator<Item = &'static Target>,
        searching: bool,
        w: &Window,
        cx: &Context<Self>,
    ) -> Div {
        let p = self.p;
        let elapsed = self.changed.elapsed().as_secs_f32() * 1000.;
        col()
            .bg(p.card)
            .rounded(radius::card())
            .p(dp(12.))
            .flex_shrink_0()
            .children(pages.into_iter().enumerate().map(|(i, item)| {
                let desc = item.description_key.map(|key| self.t(key));
                let ico_key = SharedString::from(format!("cat-ico-{}-{}", item.section, item.id));
                let chev_key = SharedString::from(format!("cat-chev-{}-{}", item.section, item.id));
                let sensor_key =
                    SharedString::from(format!("cat-sensor-{}-{}", item.section, item.id));
                let entry = row()
                    .id(SharedString::from(format!(
                        "category-{}-{}",
                        item.section, item.id
                    )))
                    .relative()
                    .rounded(radius::inner(radius::CARD, 12.))
                    .gap(dp(12.))
                    .py(dp(12.))
                    .px(dp(10.))
                    .min_h(dp(68.))
                    .when(searching && i == self.settings.result_index, |d| {
                        d.bg(p.surface)
                    })
                    .flex_shrink_0()
                    .cursor_pointer()
                    .hover(move |d| d.bg(p.surface))
                    .active(move |d| d.bg(p.pressed_bg()))
                    .child(crate::ui::hover_sensor_pair(
                        ico_key.clone(),
                        chev_key.clone(),
                        sensor_key,
                    ))
                    .child(
                        row()
                            .size(dp(34.))
                            .flex_shrink_0()
                            .rounded(radius::inner(radius::LG, 8.))
                            .justify_center()
                            .bg(p.bg)
                            .child(
                                crate::ui::AnimatedIcon::new(item.icon, 17., p.text).key(ico_key),
                            ),
                    )
                    .child(
                        col()
                            .flex_1()
                            .gap(dp(3.))
                            .child(
                                row()
                                    .gap(dp(8.))
                                    .child(
                                        label(self.t(item.title_key), 14., p.ink)
                                            .font_weight(FontWeight::SEMIBOLD),
                                    )
                                    .when(item.beta, |d| {
                                        d.child(p.badge("Beta").bg(p.subtle).text_color(p.blue))
                                    })
                                    .when(searching && !item.id.is_empty(), |d| {
                                        d.child(p.badge(
                                            self.t(&format!("modal.sections.{}", item.section)),
                                        ))
                                    }),
                            )
                            .when_some(desc, |d, desc| d.child(p.body(desc, 13., p.muted))),
                    )
                    .child(crate::ui::AnimatedIcon::new("chevRight", 16., p.muted).key(chev_key))
                    .on_press(self.click(cx, move |s, w, cx| {
                        w.focus(&s.focus);
                        s.route_settings(item.section, item.id, cx)
                    }));
                if searching {
                    entry.into_any_element()
                } else {
                    crate::motion::stagger(i, elapsed, w, entry)
                }
            }))
    }
    pub fn settings_page(&mut self, w: &mut Window, cx: &mut Context<Self>) -> Div {
        let p = self.p;
        let query = self.input_value("search", cx);
        let searching = !query.trim().is_empty();
        let section = self.settings.section;
        let id = self.settings.sub;
        self.sync_mic_preview(
            !searching && section == "general" && id == "recording",
            w,
            cx,
        );
        let child = !searching && !id.is_empty() && section != "services";
        let active = target(section, if child { id } else { "" }).unwrap_or(&TARGETS[0]);
        let (title, desc, content) = if searching {
            let results = self.matching_targets(&query);
            let desc = self.lang.count("modal.searchCount", results.len());
            let list = if results.is_empty() {
                col().flex_1().child(
                    self.empty_state(
                        "settings-search-no-results",
                        EmptySize::Page,
                        EmptyKind::NoResults,
                        self.lang.fmt(
                            "emptyStates.noResults.settingsTitle",
                            &[("query", query.clone())],
                        ),
                    )
                    .description(self.t("emptyStates.noResults.settingsDesc"))
                    .wireframe(Wireframe::NoResults)
                    .primary(EmptyAction::new(
                        "clear-search",
                        self.t("emptyStates.clearSearch"),
                        self.click(cx, |s, w, cx| s.settings_back(w, cx)),
                    )),
                )
            } else {
                self.category_list(results, true, w, cx)
            };
            (self.t("modal.searchResults"), desc, list)
        } else {
            let body = match (section, id) {
                ("general" | "advanced", "") => self.category_list(
                    TARGETS
                        .iter()
                        .filter(|item| item.section == section && !item.id.is_empty()),
                    false,
                    w,
                    cx,
                ),
                ("services", _) => self.services_page(w, cx),
                ("shortcuts", _) => self.shortcuts_page(w, cx),
                ("appearance", _) => self.appearance_page(w, cx),
                ("privacy", _) => self.privacy_page(w, cx),
                ("advanced", id) => self.advanced_page(id, w, cx),
                ("cloudServices", _) => self.cloud_page(w, cx),
                ("about", _) => self.about_page(cx),
                ("general", id) => self.general_settings(id, w, cx),
                _ => col().flex_1().child(self.empty_failed(
                    "settings-route-failed",
                    EmptySize::Page,
                    ErrorScope::Settings,
                    "",
                    false,
                    self.click(cx, |s, _, cx| s.route_settings("general", "", cx)),
                )),
            };
            (
                self.t(active.title_key),
                active
                    .description_key
                    .map(|key| self.t(key))
                    .unwrap_or_default(),
                body,
            )
        };
        let dsp = !searching
            && section == "advanced"
            && id == "voiceEnhancement"
            && self.settings.advanced.detailed_dsp;
        let (title, desc) = if dsp {
            (
                self.t("settings.recording.dsp.title"),
                self.t("settings.recording.dsp.description"),
            )
        } else {
            (title, desc)
        };
        let channel = (!searching && section == "services")
            .then(|| self.channel_header())
            .flatten();
        let editing = channel.is_some();
        let (title, desc) = channel.unwrap_or((title, desc));
        let editor_status = (!searching && section == "services")
            .then(|| self.channel_status_line(cx))
            .flatten();
        let show_auto_save = !searching
            && !editing
            && editor_status.is_none()
            && section != "cloudServices"
            && self.size.width > 950.;
        let auto_save_hint = self.t("modal.autoSaveHint");
        let saving_hint = self.t("common.saving");
        let hint = if self.saving() {
            saving_hint.clone()
        } else {
            auto_save_hint.clone()
        };
        let hint_w = p
            .text_width(w, auto_save_hint, 12., FontWeight::NORMAL)
            .max(p.text_width(w, saving_hint, 12., FontWeight::NORMAL))
            .ceil();
        let scroll_id = if searching {
            "settings-results".to_owned()
        } else {
            format!("settings-{section}-{id}-{editing}-{dsp}")
        };
        col()
            .size_full()
            .gap(dp(20.))
            .child(
                row()
                    .w_full()
                    .max_w(dp(SETTINGS_CONTENT_MAX + SETTINGS_INSET))
                    .mx_auto()
                    .pr(dp(SETTINGS_INSET))
                    .gap(dp(13.))
                    .items_start()
                    .flex_shrink_0()
                    .when(child || editing, |d| {
                        d.child(
                            p.tool("go-back", "chevLeft", self.t("modal.back"))
                                .bg(p.card)
                                .on_press(self.click(cx, |s, w, cx| s.settings_back(w, cx))),
                        )
                    })
                    .child(
                        col()
                            .gap(dp(5.))
                            .flex_1()
                            .child(
                                paragraph(title, 21., p.ink)
                                    .font_family(p.fonts.title)
                                    .font_weight(FontWeight::SEMIBOLD),
                            )
                            .map(|d| match editor_status {
                                Some(status) => d.child(status),
                                None if !desc.is_empty() => d.child(paragraph(desc, 13., p.muted)),
                                None => d,
                            }),
                    )
                    .when(show_auto_save, |d| {
                        d.child(
                            row()
                                .w(dp(hint_w))
                                .flex_shrink_0()
                                .justify_end()
                                .pt(dp(6.))
                                .child(label(hint, 12., p.muted)),
                        )
                    }),
            )
            .child(
                crate::ui::OverlayScroll::new(
                    SharedString::from(scroll_id),
                    p,
                    col().pb(dp(36.)).child(
                        col()
                            .w_full()
                            .max_w(dp(SETTINGS_CONTENT_MAX + SETTINGS_INSET))
                            .mx_auto()
                            .pr(dp(SETTINGS_INSET))
                            .flex_shrink_0()
                            .child(content.flex_shrink_0()),
                    ),
                )
                .flex_1(),
            )
    }
}

#[cfg(test)]
mod tests {
    use super::{
        SIDEBAR_BELL_DP, SIDEBAR_HEADER_GAP_DP, SIDEBAR_HEADER_PL_DP, SIDEBAR_HEADER_PR_DP,
        SIDEBAR_NAV_GAP_DP, SIDEBAR_NAV_ICON_DP, SIDEBAR_NAV_PAD_X_DP, SIDEBAR_PAD_X_DP,
        SIDEBAR_WIDTH_DP, sidebar_top_pt_dp,
    };
    use crate::shell::{SIDEBAR_BORDER_DP, sidebar_bell_origin_dp};

    fn settings_sidebar_bell_origin_dp(is_macos: bool) -> (f32, f32) {
        (
            SIDEBAR_WIDTH_DP
                - SIDEBAR_BORDER_DP
                - SIDEBAR_PAD_X_DP
                - SIDEBAR_HEADER_PR_DP
                - SIDEBAR_BELL_DP,
            sidebar_top_pt_dp(is_macos),
        )
    }

    fn settings_sidebar_nav_text_width_dp(sidebar_w_dp: f32) -> f32 {
        (sidebar_w_dp
            - SIDEBAR_PAD_X_DP * 2.
            - SIDEBAR_BORDER_DP
            - SIDEBAR_NAV_PAD_X_DP * 2.
            - SIDEBAR_NAV_ICON_DP
            - SIDEBAR_NAV_GAP_DP)
            .max(0.)
    }

    fn settings_sidebar_back_slot_width_dp(sidebar_w_dp: f32) -> f32 {
        (sidebar_w_dp
            - SIDEBAR_PAD_X_DP * 2.
            - SIDEBAR_BORDER_DP
            - SIDEBAR_HEADER_PL_DP
            - SIDEBAR_HEADER_PR_DP
            - SIDEBAR_BELL_DP
            - SIDEBAR_HEADER_GAP_DP)
            .max(0.)
    }

    #[test]
    fn settings_sidebar_bell_matches_main_sidebar_origin() {
        assert_eq!(
            settings_sidebar_bell_origin_dp(true),
            sidebar_bell_origin_dp(true)
        );
        assert_eq!(
            settings_sidebar_bell_origin_dp(false),
            sidebar_bell_origin_dp(false)
        );
        assert_eq!(settings_sidebar_bell_origin_dp(true), (181., 44.));
        assert_eq!(settings_sidebar_bell_origin_dp(false), (181., 16.));
    }

    #[test]
    fn settings_sidebar_keeps_fixed_width_and_room_for_nav_and_back_button() {
        let nav_text_w = settings_sidebar_nav_text_width_dp(SIDEBAR_WIDTH_DP);
        let back_slot_w = settings_sidebar_back_slot_width_dp(SIDEBAR_WIDTH_DP);
        assert_eq!(SIDEBAR_WIDTH_DP, 226.);
        assert_eq!(nav_text_w, 155.);
        assert!(nav_text_w > 149.);
        assert_eq!(back_slot_w, 149.);
        assert!(back_slot_w >= 120.);
        assert_eq!(
            SIDEBAR_PAD_X_DP + SIDEBAR_HEADER_PL_DP + back_slot_w + SIDEBAR_HEADER_GAP_DP,
            settings_sidebar_bell_origin_dp(true).0
        );
        assert_eq!(settings_sidebar_nav_text_width_dp(0.), 0.);
    }
}
