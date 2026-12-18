use crate::motion::{self, Effect};
use crate::{Desktop, locale::Language, overview::Overview, widgets::*};
use gpui::{prelude::*, *};
use gpui_component::{Theme, ThemeMode};
use openless_core::{
    BackendEvent, BackendEventKind as Event, DictationSession, StylePack, UserPreferences,
    shared_types::{CredentialsStatus, ThemeMode as Appearance},
};
use std::{
    sync::Arc,
    time::{Duration, Instant},
};

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Hash)]
pub enum Page {
    #[default]
    Overview,
    History,
    Vocab,
    Styles,
    Marketplace,
    Rules,
    Corrections,
    Translation,
    QuickNote,
    Settings,
    Usage,
    Guide,
}

impl Page {
    fn label(self) -> &'static str {
        match self {
            Self::Overview => "nav.overview",
            Self::History => "nav.history",
            Self::Vocab => "nav.vocab",
            Self::Styles => "nav.polishMode",
            Self::Marketplace => "nav.marketplace",
            Self::Rules => "appStyles.title",
            Self::Corrections => "nav.corrections",
            Self::Translation => "nav.translation",
            Self::QuickNote => "nav.quickNote",
            Self::Settings => "shell.footer.settings",
            Self::Usage => "shell.footer.usage",
            Self::Guide => "desktopGuide.title",
        }
    }
    fn group(self) -> Option<usize> {
        match self {
            Self::Styles | Self::Marketplace | Self::Rules => Some(0),
            Self::Corrections | Self::Translation | Self::QuickNote => Some(1),
            _ => None,
        }
    }
    fn order(self) -> usize {
        match self {
            Self::Overview => 0,
            Self::History => 1,
            Self::Vocab => 2,
            Self::Styles => 3,
            Self::Marketplace => 4,
            Self::Rules => 5,
            Self::Corrections => 6,
            Self::Translation => 7,
            Self::QuickNote => 8,
            Self::Settings => 9,
            Self::Usage => 10,
            Self::Guide => 11,
        }
    }
}

#[derive(Default)]
struct Branch {
    open: bool,
    start: Option<Instant>,
    from: f32,
}
impl Branch {
    fn pose(&self) -> (f32, f32, f32, bool) {
        let target = self.open as u8 as f32;
        let Some(start) = self.start else {
            return (target, target, 0., false);
        };
        let cfg = motion::config();
        let ms = start.elapsed().as_secs_f32() * 1000.;
        let dur = cfg.scale_ms(if self.open {
            cfg.accordion_duration_ms
        } else {
            cfg.accordion_collapse_ms()
        });
        let raw_t = (ms / dur).clamp(0., 1.);
        if raw_t >= 1. || crate::capsule::reduced_motion() || crate::capsule::transitions_disabled() {
            return (target, target, 0., false);
        }
        let eased = motion::EASE_IN_OUT.at(raw_t);
        let height = self.from + (target - self.from) * eased;
        let unscaled = ms * cfg.effective_speed();
        let (alpha, offset) = if self.open {
            let content_t = ((unscaled - cfg.accordion_delay_ms) / cfg.accordion_duration_ms.max(1.))
                .clamp(0., 1.);
            let alpha_t = ((unscaled - cfg.accordion_delay_ms) / (cfg.accordion_duration_ms * 0.6).max(1.))
                .clamp(0., 1.);
            (
                motion::EASE_OUT.at(alpha_t),
                -cfg.accordion_offset * (1. - motion::EASE_OUT.at(content_t)),
            )
        } else {
            let fade_t = (unscaled / (cfg.accordion_collapse_ms() * 0.6).max(1.)).clamp(0., 1.);
            (
                1. - motion::EASE_IN.at(fade_t),
                -cfg.accordion_offset * motion::EASE_IN.at(raw_t),
            )
        };
        (height, alpha.clamp(0., 1.), offset, true)
    }
    fn set(&mut self, open: bool) {
        if open == self.open {
            return;
        }
        self.from = self.pose().0;
        self.open = open;
        self.start = (!crate::capsule::reduced_motion()).then(Instant::now);
    }
}

struct ToastEntry {
    id: u64,
    message: SharedString,
    error: bool,
    dismissed: bool,
    surface: motion::Surface,
    offset_y: motion::Scalar,
}

#[derive(Clone, Copy, PartialEq, Eq)]
pub(crate) enum Refresh {
    All,
    History,
    Styles,
}
struct Snapshot {
    guide: Option<crate::guide::Startup>,
    ui_read: bool,
    typography: Option<crate::settings::Typography>,
    history: Option<(Vec<DictationSession>, Overview)>,
    styles: Option<Vec<StylePack>>,
    locale: String,
    scale: String,
    revision: Option<String>,
}

pub struct Workspace {
    pub(crate) hidden: bool,
    pub(crate) tray_active: bool,
    pub(crate) saved_bounds: Option<WindowBounds>,
    last_app_appearance: Option<Appearance>,
    #[cfg(not(target_os = "linux"))]
    pub updates: crate::updates::Updates,
    pub guide: crate::guide::Guide,
    pub settings: crate::settings::Settings,
    pub usage: crate::usage::Usage,
    pub packs: crate::styles::Packs,
    pub avatars: crate::avatars::Avatars,
    pub vocabulary: crate::vocabulary::Vocabulary,
    pub overlay: crate::capsule::Overlay,
    pub history: crate::history::History,
    pub edits: crate::preferences::Edits,
    pub ui: crate::actions::Interaction,
    pub motion: motion::Motion,
    pub(crate) tuning: motion::tuning::TuningPanel,
    pub tray: crate::tray::Tray,
    commands: std::collections::VecDeque<openless_core::CliIntent>,
    pub focus: FocusHandle,
    pub desktop: Arc<Desktop>,
    pub prefs: UserPreferences,
    pub services: CredentialsStatus,
    pub lang: Language,
    pub locale: String,
    pub scale: String,
    pub revision: Option<String>,
    pub p: Palette,
    pub page: Page,
    pub records: Vec<DictationSession>,
    pub styles: Vec<StylePack>,
    pub overview: Overview,
    pub copied: Option<String>,
    pub selected: Option<String>,
    pub loading: bool,
    pub ready: bool,
    initialized_interface: bool,
    reload_after: Option<Refresh>,
    pub(crate) history_unavailable: bool,
    groups: [Branch; 2],
    page_dir: i8,
    pub changed: Instant,
    toasts: Vec<ToastEntry>,
    message_id: u64,
    copy_id: u64,
    pub size: Size<f32>,
}

impl Workspace {
    pub fn new(desktop: Arc<Desktop>, cx: &mut Context<Self>) -> Self {
        let prefs = desktop.core.get_preferences();
        let services = desktop.core.snapshot().credentials;
        Self {
            #[cfg(not(target_os = "linux"))]
            updates: Default::default(),
            history: Default::default(),
            tray_active: false,
            hidden: false,
            saved_bounds: None,
            last_app_appearance: None,
            guide: Default::default(),
            edits: Default::default(),
            overlay: Default::default(),
            vocabulary: Default::default(),
            packs: Default::default(),
            avatars: Default::default(),
            settings: Default::default(),
            usage: Default::default(),
            ui: Default::default(),
            motion: Default::default(),
            tuning: Default::default(),
            desktop,
            prefs,
            services,
            lang: Language::new("system"),
            locale: "system".into(),
            scale: "large".into(),
            revision: None,
            p: Palette::new(false),
            page: Page::Overview,
            tray: Default::default(),
            commands: Default::default(),
            focus: cx.focus_handle(),
            groups: Default::default(),
            page_dir: 1,
            records: vec![],
            styles: vec![],
            overview: Overview::default(),
            selected: None,
            copied: None,
            changed: Instant::now(),
            toasts: Vec::new(),
            message_id: 0,
            copy_id: 0,
            loading: false,
            initialized_interface: false,
            reload_after: None,
            history_unavailable: false,
            ready: false,
            size: size(0., 0.),
        }
    }
    pub fn t(&self, key: &str) -> SharedString {
        self.lang.t(key)
    }

    pub fn started(&mut self, result: anyhow::Result<()>, cx: &mut Context<Self>) {
        if let Err(error) = result {
            log::error!("Core startup: {error:#}");
            self.toast(error.to_string(), true, cx);
            return;
        }
        crate::startup::mark(crate::startup::Step::Core);
        self.ready = true;
        self.watch_date(cx);
        #[cfg(not(target_os = "linux"))]
        self.schedule_updates(cx);
        while let Some(intent) = self.commands.pop_front() {
            self.dispatch_command(intent, cx)
        }
        #[cfg(debug_assertions)]
        if std::env::var_os("OPENLESS_PREVIEW_CAPSULE").is_some() {
            self.preview_capsule(cx);
        }
        self.reload(cx);
    }
    pub fn dispatch_command(&mut self, intent: openless_core::CliIntent, cx: &mut Context<Self>) {
        if matches!(intent, openless_core::CliIntent::ToggleQa) {
            return;
        }
        if !self.ready {
            if self.commands.len() < 32 {
                self.commands.push_back(intent)
            }
            return;
        }
        let core = self.desktop.core.clone();
        self.work(
            cx,
            async move {
                core.dispatch_cli_intent(intent).await?;
                Ok(())
            },
            |s, result, cx| {
                if let Err(e) = result {
                    s.toast(e.to_string(), true, cx)
                }
            },
        );
    }
    pub fn can_close(&mut self, w: &mut Window, cx: &mut Context<Self>) -> bool {
        if self.has_dialog() {
            self.cancel_dialog(w, cx);
            return false;
        }
        if self.setup_open() {
            self.close_setup(cx);
            return false;
        }
        if self.channel_dirty() {
            self.before_channel_change(crate::settings::ChannelDestination::List, cx);
            return false;
        }
        self.leave_settings();
        self.stop_debug_tools();
        self.stop_preview();
        self.stop_guide_video();
        self.history.leave(&self.desktop.core);
        // Linux: GPUI has no live-window hide primitive there (the old
        // visible(false) minimized instead), so a real close destroys the
        // window; the vendored GPUI Linux backends keep the event loop
        // alive with zero windows and tray/ShowMain recreates the window.
        // With an active tray the process must stay resident in the
        // background (tray icon, global hotkeys, backend keep running);
        // without a tray there is nothing to bring the window back, so
        // allow the close to proceed as a real quit.
        if cfg!(target_os = "linux") && self.tray_active {
            self.hidden = true;
            return true;
        }
        if self.tray_active && !cfg!(target_os = "macos") && !cfg!(target_os = "linux") {
            self.hidden = true;
            crate::main_window::visible(w, false);
            cx.notify();
            return false;
        }
        if cfg!(target_os = "linux") {
            self.hidden = true;
        }
        true
    }
    pub(crate) fn activate_page(&mut self, page: Page, cx: &mut Context<Self>) {
        self.go(page, cx);
    }
    pub fn go(&mut self, page: Page, cx: &mut Context<Self>) {
        if self.has_dialog() {
            return;
        }
        if self.page == page {
            if let Some(index) = page.group()
                && !self.groups[index].open
            {
                self.groups[index].set(true);
                cx.notify();
            }
            return;
        }
        if page == Page::Settings {
            self.settings.previous = self.page;
            self.settings.focus_search = true;
        }
        if self.page == Page::Settings {
            if self.before_channel_change(crate::settings::ChannelDestination::Page(page), cx) {
                return;
            }
            self.leave_settings();
            self.setup_closed();
            self.ui.refocus = true;
        }
        if let Some(index) = page.group() {
            self.groups[index].set(true);
        }
        self.history.leave(&self.desktop.core);
        self.packs.market.detail = None;
        self.reset_input("search");
        self.page_dir = if page.order() >= self.page.order() {
            1
        } else {
            -1
        };
        self.page = page;
        log::trace!("Navigation {page:?}");
        match page {
            Page::Settings => self.route_settings("general", "", cx),
            Page::Overview => self.check_date(cx),
            Page::Rules => self.routing(true, cx),
            Page::Marketplace => self.market_load(cx),
            Page::Usage => self.read_usage(cx),
            Page::Styles => self.fetch_icons(cx),
            _ => {}
        }
        if matches!(page, Page::Vocab | Page::Corrections) {
            self.refresh_vocabulary(cx);
        }
        self.changed = Instant::now();
        cx.notify();
    }
    pub fn event(&mut self, event: BackendEvent, cx: &mut Context<Self>) {
        self.capsule_event(&event, cx);
        self.feedback_event(&event, cx);
        self.settings_event(&event.kind, cx);
        self.sync_event(&event.kind, cx);
        match event.kind {
            Event::HistoryChanged(_) => self.refresh(Refresh::History, cx),
            Event::StylePacksChanged(_) => self.refresh(Refresh::Styles, cx),
            Event::CloudSyncRestoreCompleted(_) => {
                self.desktop.platform.preferences_changed();
                self.reload(cx);
            }
            Event::PreferencesChanged(_) => {
                if self.ready {
                    self.desktop.platform.preferences_changed();
                }
                self.refresh_preferences();
                if self.last_app_appearance != Some(self.prefs.theme_mode) {
                    self.last_app_appearance = Some(self.prefs.theme_mode);
                    crate::main_window::set_app_appearance(self.prefs.theme_mode);
                }
                self.sync_live_capsule(event.sequence, cx);
                self.update_remote(cx);
                self.channel_settings_changed(cx);
                self.sync_tray();
                cx.notify();
            }
            Event::CredentialsChanged(status) => {
                self.services = status;
                self.refresh_channels(cx);
                cx.notify();
            }
            Event::VocabularyChanged(_) if matches!(self.page, Page::Vocab | Page::Corrections) => {
                self.refresh_vocabulary(cx)
            }
            Event::MicrophoneDevicesChanged => self.refresh_tray_devices(cx),
            Event::Notification(n) => self.toast(n.message, false, cx),
            _ => {}
        }
    }

    pub fn reconcile(&mut self, sequence: u64, cx: &mut Context<Self>) {
        if self.ready {
            self.desktop.platform.preferences_changed();
        }
        self.refresh_preferences();
        self.sync_selection_window(cx);
        let snapshot = self.desktop.core.snapshot();
        self.services = snapshot.credentials;
        self.recover_capsule(
            sequence,
            snapshot.dictation,
            snapshot.processing_dictations,
            cx,
        );
        self.refresh_channels(cx);
        if matches!(self.page, Page::Vocab | Page::Corrections) {
            self.refresh_vocabulary(cx);
        }
        self.update_remote(cx);
        self.refresh_tray_devices(cx);
        self.reload(cx);
    }
    pub fn reload(&mut self, cx: &mut Context<Self>) {
        self.refresh(Refresh::All, cx)
    }

    pub(crate) fn refresh(&mut self, scope: Refresh, cx: &mut Context<Self>) {
        if self.loading {
            self.reload_after = Some(match self.reload_after {
                Some(pending) if pending != scope => Refresh::All,
                _ => scope,
            });
            return;
        }
        self.loading = true;
        let core = self.desktop.core.clone();
        let initial = !self.initialized_interface;
        let scope = if initial { Refresh::All } else { scope };
        let generation = self.settings.appearance.generation;
        let bundle_id = self.desktop.platform.bundle_id();
        let task = tokio::spawn(async move {
            let mut ui = if scope == Refresh::All {
                core.cloud_sync_e2ee_get_ui_preferences_snapshot()
                    .await
                    .ok()
            } else {
                None
            };
            let mut typography = None;
            let mut guide = None;
            let mut fallback = None;
            if initial {
                let root = core.config().data_dir.clone();
                let need_interface = ui.as_ref().is_none_or(|v| v.preferences.is_none());
                let want_legacy = need_interface
                    || !root.join("typography.json").exists()
                    || !root.join("desktop-onboarding.json").exists();
                let (typo, (legacy, mut startup)) = tokio::task::spawn_blocking(move || {
                    let values = if want_legacy {
                        crate::legacy::read(bundle_id)
                    } else {
                        Default::default()
                    };
                    (
                        crate::settings::Typography::load(&root, values.typography.as_ref()),
                        {
                            let mut values = values;
                            let startup =
                                crate::guide::Startup::load(&root, values.guide.take().as_deref());
                            (values, startup)
                        },
                    )
                })
                .await?;
                typography = Some(typo);
                startup.check(&core).await;
                guide = Some(startup);
                if need_interface && (legacy.locale.is_some() || legacy.scale.is_some()) {
                    let locale = legacy.locale.unwrap_or_else(|| "system".into());
                    let scale = legacy.scale.unwrap_or_else(|| "large".into());
                    if ui.is_some() {
                        let _ = core
                            .cloud_sync_e2ee_set_ui_preferences_checked(
                                locale.clone(),
                                scale.clone(),
                                None,
                            )
                            .await;
                        ui = core
                            .cloud_sync_e2ee_get_ui_preferences_snapshot()
                            .await
                            .ok();
                    }
                    fallback = Some((locale, scale));
                }
            }
            let saved = ui.as_ref().and_then(|v| v.preferences.as_ref());
            let ui_read = saved.is_some();
            let (locale, scale) = if let Some(saved) = saved {
                let values = serde_json::to_value(saved)?;
                (
                    values["locale"].as_str().unwrap_or("system").to_owned(),
                    values["fontScale"].as_str().unwrap_or("large").to_owned(),
                )
            } else {
                fallback.unwrap_or_else(|| ("system".into(), "large".into()))
            };
            tokio::task::spawn_blocking(move || {
                let history = if scope != Refresh::Styles {
                    core.list_history().ok().map(|records| {
                        let overview = Overview::load(&core, &records);
                        (records, overview)
                    })
                } else {
                    None
                };
                Ok::<_, anyhow::Error>(Snapshot {
                    typography,
                    guide,
                    ui_read,
                    history,
                    styles: if scope != Refresh::History {
                        core.list_style_packs(&core.get_preferences().active_style_pack_id)
                            .ok()
                    } else {
                        None
                    },
                    locale,
                    scale,
                    revision: ui.and_then(|v| v.revision),
                })
            })
            .await?
        });
        cx.spawn(async move |this, cx| {
            let result = task.await.map_err(anyhow::Error::from).and_then(|r| r);
            let _ = this.update(cx, |s, cx| {
                s.loading = false;
                match result {
                    Ok(snapshot) => {
                        crate::startup::mark(crate::startup::Step::Data);
                        if let Some((records, overview)) = snapshot.history {
                            s.history.invalidate();
                            s.history_unavailable = false;
                            s.records = records;
                            s.overview.update(overview);
                            s.load_rank_icons(cx);
                            if s.page == Page::Usage {
                                s.read_usage(cx)
                            }
                        } else if scope != Refresh::Styles {
                            s.history_unavailable = true;
                            s.toast(s.t("emptyStates.failed.historyTitle"), true, cx)
                        }
                        if let Some(styles) = snapshot.styles {
                            s.styles = styles;
                            if s.page == Page::Styles {
                                s.fetch_icons(cx)
                            }
                            if s.page == Page::Rules {
                                s.routing(false, cx)
                            }
                            if scope == Refresh::Styles {
                                s.sync_tray()
                            }
                        } else if scope != Refresh::History {
                            s.toast(s.t("emptyStates.failed.genericTitle"), true, cx);
                        }
                        if scope == Refresh::All {
                            s.refresh_preferences();
                            s.services = s.desktop.core.snapshot().credentials;
                        }
                        if let Some(typography) = snapshot.typography {
                            s.initialized_interface = true;
                            if !s.settings.appearance.font_pending() {
                                s.settings.appearance.apply(typography, cx)
                            }
                        }
                        if (snapshot.ui_read || initial)
                            && generation == s.settings.appearance.generation
                            && !s.settings.appearance.ui_write
                        {
                            s.lang = Language::new(&snapshot.locale);
                            log::debug!("Snapshot ready, locale {}", s.lang.code);
                            s.scale = snapshot.scale;
                            s.locale = snapshot.locale;
                            s.revision = snapshot.revision;
                            gpui_component::set_locale(s.lang.code);
                            s.sync_tray();
                            s.update_remote(cx);
                        }
                        if let Some(startup) = snapshot.guide {
                            s.guide_start(startup, cx);
                            s.schedule_cloud_prompt(cx)
                        }
                        cx.notify();
                    }
                    Err(e) => s.toast(e.to_string(), true, cx),
                }
                if let Some(next) = s.reload_after.take() {
                    s.refresh(next, cx);
                }
            });
        })
        .detach();
    }

    pub fn toast(&mut self, message: impl Into<SharedString>, error: bool, cx: &mut Context<Self>) {
        self.message_id += 1;
        let id = self.message_id;
        self.toasts.insert(
            0,
            ToastEntry {
                id,
                message: message.into(),
                error,
                dismissed: false,
                surface: motion::Surface::default(),
                offset_y: motion::Scalar::at(0.),
            },
        );
        let mut active = 0usize;
        for entry in &mut self.toasts {
            if !entry.dismissed {
                active += 1;
                if active > 4 {
                    entry.dismissed = true;
                }
            }
        }
        cx.notify();
        cx.spawn(async move |this, cx| {
            Timer::after(Duration::from_millis(if error { 4800 } else { 2200 })).await;
            let _ = this.update(cx, |s, cx| {
                if let Some(entry) = s.toasts.iter_mut().find(|t| t.id == id && !t.dismissed) {
                    entry.dismissed = true;
                    cx.notify();
                }
            });
        })
        .detach();
    }

    pub(crate) fn has_preview(&self, cx: &App) -> bool {
        (self.page == Page::Marketplace && self.packs.market.detail.is_some())
            || self.guide_video_expanded(cx)
    }

    pub(crate) fn close_preview(&mut self, cx: &mut Context<Self>) {
        if self.guide_video_expanded(cx) {
            self.close_guide_video(cx);
        }
        if self.packs.market.detail.is_some() {
            self.packs.market.detail = None;
        }
        cx.notify();
    }

    fn preview_layer(&self, w: &Window, cx: &Context<Self>) -> Option<AnyElement> {
        if let Some(video) = self.guide_video_preview_layer(w, cx) {
            return Some(video);
        }
        if self.page == Page::Marketplace
            && let Some(detail) = self.market_preview_layer(w, cx)
        {
            return Some(detail);
        }
        self.motion.preview.fade_out(w)
    }

    fn notification(&mut self, w: &Window, cx: &Context<Self>) -> Option<AnyElement> {
        if self.toasts.is_empty() {
            return None;
        }
        let p = self.p;
        let mut active_slot = 0usize;
        let mut items: Vec<AnyElement> = Vec::with_capacity(self.toasts.len());
        let mut alive = vec![false; self.toasts.len()];
        for (idx, entry) in self.toasts.iter_mut().enumerate() {
            if entry.dismissed {
                if let Some(el) = entry.surface.hide(w) {
                    alive[idx] = true;
                    items.push(el);
                }
                continue;
            }
            alive[idx] = true;
            let target_y = active_slot as f32 * 68.;
            active_slot += 1;
            let current_y =
                entry
                    .offset_y
                    .value(target_y, motion::DURATION_MD_MS, motion::EASE_IN_OUT, w);
            let tone = Hsla::from(rgb(match (entry.error, p.dark) {
                (true, false) => 0xff3b30,
                (true, true) => 0xff453a,
                (false, false) => 0x34c759,
                (false, true) => 0x30d158,
            }));
            let id = entry.id;
            let card = row()
                .id(("notice", id))
                .named(entry.message.clone())
                .occlude()
                .w(dp(356.))
                .max_w_full()
                .p(dp(12.))
                .gap(dp(12.))
                .rounded(dp(24.))
                .bg(if p.dark { rgb(0x1c1c1e) } else { rgb(0xffffff) })
                .border_1()
                .border_color(p.ink.opacity(if p.dark { 0.10 } else { 0.07 }))
                .shadow_md()
                .child(
                    row()
                        .flex_shrink_0()
                        .size(dp(36.))
                        .rounded(dp(12.))
                        .bg(tone)
                        .justify_center()
                        .child(icon(if entry.error { "x" } else { "check" }, 18., white())),
                )
                .child(
                    p.body(entry.message.clone(), 13., p.ink)
                        .flex_1()
                        .font_weight(FontWeight::MEDIUM),
                )
                .on_press(cx.listener(move |s, _, _, cx| {
                    cx.stop_propagation();
                    if let Some(item) = s.toasts.iter_mut().find(|t| t.id == id) {
                        item.dismissed = true;
                        cx.notify();
                    }
                }));
            let shown = entry.surface.show(id, Effect::Notice, card, w);
            let shifted = motion::project(
                shown,
                1.,
                point(px(0.), dp(current_y).to_pixels(w.rem_size())),
                1.,
                false,
            );
            items.push(
                row()
                    .absolute()
                    .left_0()
                    .right_0()
                    .top(dp(8.))
                    .px(dp(14.))
                    .justify_center()
                    .child(shifted)
                    .into_any_element(),
            );
        }
        let mut keep = alive.into_iter();
        self.toasts.retain(|_| keep.next().unwrap_or(false));
        (!items.is_empty()).then(|| {
            div()
                .absolute()
                .inset_0()
                .children(items)
                .into_any_element()
        })
    }
    pub fn copy_record(&mut self, id: &str, cx: &mut Context<Self>) {
        if let Some(record) = self.records.iter().find(|r| r.id == id) {
            cx.write_to_clipboard(ClipboardItem::new_string(record.final_text.clone()));
            self.copied = Some(id.to_owned());
            self.copy_id += 1;
            let seq = self.copy_id;
            cx.notify();
            cx.spawn(async move |this, cx| {
                Timer::after(Duration::from_millis(1500)).await;
                let _ = this.update(cx, |s, cx| {
                    if seq == s.copy_id {
                        s.copied = None;
                        cx.notify();
                    }
                });
            })
            .detach();
        }
    }

    pub fn click(
        &self,
        cx: &Context<Self>,
        action: impl Fn(&mut Self, &mut Window, &mut Context<Self>) + 'static,
    ) -> impl Fn(&ClickEvent, &mut Window, &mut App) + 'static {
        cx.listener(move |this, event: &ClickEvent, window, cx| {
            cx.stop_propagation();
            this.ui.record_trigger(event.position());
            action(this, window, cx);
        })
    }

    fn nav(&self, page: Page, glyph: Option<&'static str>, cx: &Context<Self>) -> Stateful<Div> {
        let p = self.p;
        let active = page == self.page;
        let color = if active { p.ink } else { p.idle };
        let id = page.label();
        let hint = self.lang.find(&format!(
            "shell.navHint.{}",
            match page {
                Page::Styles => "style",
                Page::Rules => "appStyles",
                Page::Settings => "settings",
                _ => id.split('.').next_back().unwrap_or_default(),
            }
        ));
        row()
            .id(id)
            .tab(self.t(id), active)
            .h(dp(33.))
            .px(dp(10.))
            .rounded(dp(8.))
            .gap(dp(10.))
            .cursor_pointer()
            .text_size(dp(15.))
            .text_color(color)
            .font_weight(FontWeight::MEDIUM)
            .when(active, |d| d.bg(p.active))
            .when(!active, |d| {
                d.hover(move |s| s.bg(p.hover).text_color(p.ink))
            })
            .when_some(glyph, |d, g| d.child(icon(g, 16., color)))
            .when(glyph.is_none(), |d| d.pl(dp(30.)))
            .when_some(hint, |d, h| d.hover_label_in("sidebar-nav", Placement::Right, h))
            .child(div().truncate().child(self.t(id)))
            .on_press(self.click(cx, move |s, window, cx| {
                if page.group().is_some_and(|i| !s.groups[i].open) {
                    return;
                }
                window.focus(&s.focus);
                s.activate_page(page, cx);
            }))
    }

    fn group(&self, index: usize, window: &Window, cx: &Context<Self>) -> Div {
        use Page::*;
        let (glyph, id, items): (_, _, &[Page]) = if index == 0 {
            ("style", "nav.group.style", &[Styles, Marketplace, Rules])
        } else {
            (
                "selectionAsk",
                "nav.group.tools",
                &[Corrections, Translation, QuickNote],
            )
        };
        let state = &self.groups[index];
        let p = self.p;
        let active = !state.open && self.page.group() == Some(index);
        let color = if active { p.ink } else { p.idle };
        let (f, alpha, offset, animating) = state.pose();
        if animating {
            window.request_animation_frame();
        }
        let button = row()
            .id(id)
            .disclosure(self.t(id), state.open)
            .h(dp(33.))
            .px(dp(10.))
            .rounded(dp(8.))
            .gap(dp(10.))
            .cursor_pointer()
            .text_size(dp(15.))
            .text_color(color)
            .font_weight(FontWeight::MEDIUM)
            .when(active, |d| d.bg(p.active))
            .hover(move |s| s.bg(p.hover).text_color(p.ink))
            .child(icon(glyph, 16., color))
            .child(div().flex_1().child(self.t(id)))
            .child(
                icon("chevRight", 12., color)
                    .with_transformation(Transformation::rotate(percentage(f * 0.25))),
            )
            .on_press(self.click(cx, move |s, _, cx| {
                let item = &mut s.groups[index];
                item.set(!item.open);
                cx.notify();
            }));
        col().flex_shrink_0().child(button).when(f > 0., |d| {
            let list = col()
                .gap(dp(1.))
                .pt(dp(1.))
                .children(
                    items
                        .iter()
                        .map(|page| self.nav(*page, None, cx).flex_shrink_0()),
                );
            d.child(
                col()
                    .h(dp((34. * items.len() as f32 + 2.) * f))
                    .overflow_hidden()
                    .child(motion::project(
                        list,
                        1.,
                        point(px(0.), dp(offset).to_pixels(window.rem_size())),
                        alpha,
                        false,
                    )),
            )
        })
    }

    fn sidebar(&self, window: &Window, cx: &Context<Self>) -> Div {
        let p = self.p;
        let footer_text = [Page::Settings, Page::Usage]
            .map(|page| p.text_width(window, self.t(page.label()), 15., FontWeight::SEMIBOLD));
        let compact_footer =
            footer_text.iter().sum::<f32>() > 226. - 20. - 4. - 2. * (20. + 16. + 10.);
        col()
            .w(dp(226.))
            .h_full()
            .flex_shrink_0()
            .bg(p.side)
            .border_r_1()
            .border_color(p.line)
            .px(dp(10.))
            .pb(dp(12.))
            .pt(dp(if cfg!(target_os = "macos") { 44. } else { 16. }))
            .child(
                row()
                    .id("brand")
                    .px(dp(10.))
                    .pb(dp(12.))
                    .gap(dp(8.))
                    .cursor_pointer()
                    .when(cfg!(target_os = "linux"), |brand| {
                        brand.child(img("app/logo.png").size(dp(20.)))
                    })
                    .child(
                        label("OpenLess", 15., p.ink)
                            .line_height(dp(18.))
                            .font_weight(FontWeight::BOLD),
                    )
                    .child(
                        label(self.t("shell.betaTag"), 10., p.blue)
                            .font_weight(FontWeight::SEMIBOLD)
                            .bg(p.subtle)
                            .px(dp(6.))
                            .py(dp(1.))
                            .rounded(dp(5.)),
                    )
                    .on_press(self.click(cx, |s, _, cx| s.go(Page::Overview, cx))),
            )
            .child(
                col()
                    .id("navigation")
                    .flex_1()
                    .overflow_y_scroll()
                    .child(
                        col()
                            .hover_group("sidebar-nav")
                            .gap(dp(1.))
                            .child(self.nav(Page::Overview, Some("overview"), cx))
                            .child(self.nav(Page::History, Some("history"), cx))
                            .child(self.nav(Page::Vocab, Some("vocab"), cx))
                            .child(self.group(0, window, cx))
                            .child(self.group(1, window, cx)),
                    ),
            )
            .child(
                row()
                    .hover_group("sidebar-nav")
                    .flex_none()
                    .flex_wrap()
                    .gap(dp(4.))
                    .justify_between()
                    .children(
                        [(Page::Settings, "settings"), (Page::Usage, "overview")].map(
                            |(page, glyph)| {
                                self.nav(page, Some(glyph), cx)
                                    .flex_shrink_0()
                                    .max_w_full()
                                    .when(compact_footer, |d| {
                                        d.text_size(dp(13.5)).px(dp(6.)).gap(dp(6.))
                                    })
                            },
                        ),
                    ),
            )
    }

    fn apply_theme(&mut self, window: &mut Window, cx: &mut App) {
        if self.last_app_appearance != Some(self.prefs.theme_mode) {
            self.last_app_appearance = Some(self.prefs.theme_mode);
            crate::main_window::set_app_appearance(self.prefs.theme_mode);
        }
        let dark = match self.prefs.theme_mode {
            Appearance::System => matches!(
                window.appearance(),
                WindowAppearance::Dark | WindowAppearance::VibrantDark
            ),
            Appearance::Dark => true,
            Appearance::Light => false,
        };
        self.p = Palette::new(dark);
        self.p.fonts = self.settings.appearance.fonts;
        if dark != Theme::global(cx).is_dark() {
            Theme::change(
                if dark {
                    ThemeMode::Dark
                } else {
                    ThemeMode::Light
                },
                Some(window),
                cx,
            );
        }
        let ratio = match self.scale.as_str() {
            "small" => 0.9,
            "medium" => 1.,
            _ => 1.1,
        };
        let rem = px(16. * ratio);
        let current = Theme::global(cx);
        let fonts = self.p.fonts;
        if current.font_size != rem
            || current.font_family.as_ref() != fonts.ui
            || current.mono_font_family.as_ref() != fonts.code
        {
            let theme = Theme::global_mut(cx);
            theme.font_size = rem;
            theme.font_family = fonts.ui.into();
            theme.mono_font_family = fonts.code.into();
        }
        window.set_rem_size(rem);
        let viewport = window.viewport_size();
        self.size = size(
            f32::from(viewport.width) / ratio,
            f32::from(viewport.height) / ratio,
        );
    }
}

impl Render for Workspace {
    fn render(&mut self, window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        if self.hidden {
            return crate::access::root(div().size_full(), ());
        }
        self.apply_theme(window, cx);
        self.check_dialog_quit(window, cx);
        self.check_style_quit(window, cx);
        if self.initialized_interface {
            self.maybe_offer_cloud(window, cx);
        }
        #[cfg(not(target_os = "linux"))]
        self.offer_update(window, cx);
        if std::mem::take(&mut self.ui.refocus) || window.focused(cx).is_none() {
            let focus = self.ui.restore_focus.take();
            window.focus(focus.as_ref().unwrap_or(&self.focus));
        }
        let guide = self.guide_open();
        let settings = self.page == Page::Settings && !guide;
        let p = self.p;
        let top = if cfg!(target_os = "macos") { 38. } else { 12. };
        let mode = (settings, guide);
        let switching = self
            .motion
            .previous
            .replace(mode)
            .is_some_and(|old| old != mode);
        let content = match self.page {
            Page::Vocab => self.vocabulary_page(window, cx).into_any_element(),
            Page::Corrections => self.corrections_page(window, cx).into_any_element(),
            Page::Translation => self.translation_page(window, cx).into_any_element(),
            Page::Usage => self.usage_page(cx).into_any_element(),
            Page::Marketplace => self.marketplace(window, cx).into_any_element(),
            Page::Styles => self.styles_page(window, cx).into_any_element(),
            Page::Rules => self.routing_page(window, cx).into_any_element(),
            Page::Overview => self.overview_page(window, cx).into_any_element(),
            Page::History | Page::QuickNote => self.history_page(window, cx).into_any_element(),
            Page::Settings if !guide => self.settings_page(window, cx).into_any_element(),
            Page::Settings | Page::Guide => self.guide_with_setup(window, cx).into_any_element(),
        };
        let sidebar = if guide {
            div()
        } else if settings {
            self.settings_sidebar(window, cx)
        } else {
            self.sidebar(window, cx)
        };
        let effect = if switching || guide {
            Effect::Direct
        } else if settings {
            Effect::Section(self.settings.dir)
        } else {
            Effect::Page(self.page_dir)
        };
        let content = self.motion.page.show(
            (self.page, settings.then_some(self.changed)),
            effect,
            content,
            window,
        );
        let screen = row()
            .size_full()
            .bg(p.bg)
            .overflow_hidden()
            .child(sidebar)
            .child(
                col()
                    .flex_1()
                    .h_full()
                    .pt(dp(if guide {
                        0.
                    } else if settings && cfg!(target_os = "macos") {
                        48.
                    } else {
                        top
                    }))
                    .px(dp(if guide {
                        0.
                    } else if settings {
                        28.
                    } else {
                        24.
                    }))
                    .pb(dp(if settings || guide { 0. } else { 24. }))
                    .overflow_hidden()
                    .child(content),
            );
        let screen = self.motion.screen.show(
            mode,
            if guide {
                Effect::Direct
            } else {
                Effect::Settings
            },
            screen,
            window,
        );
        #[cfg(not(windows))]
        let screen = self.motion.launch.show((), Effect::Window, screen, window);
        let dimmed = self.has_dialog() || self.has_preview(cx);
        let screen = self.motion.backdrop(dimmed, screen, window);
        let preview = self.preview_layer(window, cx);
        let style_editor = self.style_editor_layer(window, cx);
        let dialog = self.dialog_layer(window, cx);
        let notifications = self.notification(window, cx);
        let tuning = self.tuning_layer(window, cx);
        let scope = (
            self.page,
            self.changed,
            self.modal_id(),
            self.has_dialog(),
            self.has_preview(cx),
        );
        crate::hover::sync_scope(scope, window, cx);
        let hover_layer = crate::hover::layer(p, window, cx);
        let shell = row()
            .relative()
            .size_full()
            .overflow_hidden()
            .bg(p.bg)
            .text_color(p.ink)
            .text_size(dp(14.))
            .font_family(p.fonts.ui)
            .track_focus(&self.focus)
            .key_context("OpenLess")
            .when(self.has_dialog(), |d| {
                use gpui_component::input::{IndentInline, OutdentInline};
                d.capture_action(
                    cx.listener(|s, _: &IndentInline, w, cx| s.tab_form_field(false, w, cx)),
                )
                .capture_action(
                    cx.listener(|s, _: &OutdentInline, w, cx| s.tab_form_field(true, w, cx)),
                )
            })
            .capture_key_down(cx.listener(Self::key))
            .on_modifiers_changed(cx.listener(Self::capture_modifiers))
            .capture_key_up(cx.listener(Self::capture_released))
            .capture_any_mouse_down(cx.listener(Self::capture_mouse))
            .child(screen)
            .when(cfg!(target_os = "macos"), |d| d.child(drag_bar()))
            .children(preview)
            .children(style_editor)
            .children(dialog)
            .children(notifications)
            .children(tuning)
            .children(hover_layer);
        crate::access::root(
            crate::hover::attach_root(shell),
            (self.page, self.changed, self.modal_id(), self.has_dialog()),
        )
    }
}
