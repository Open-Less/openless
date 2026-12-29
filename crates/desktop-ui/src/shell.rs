use crate::{
    Desktop,
    locale::Language,
    motion::{self, Effect},
    notifications::{NotifAction, NotifKind, NotificationOverlay, NotificationSpec},
    overview::Overview,
    toast::{ToastAction, ToastCallback, ToastOverlay, ToastRequest, ToastTone},
    ui::{OverlayScroll, ScrollbarVisibility, space, type_size},
    widgets::*,
};
use gpui::{prelude::*, *};
use gpui_component::{Theme, ThemeMode};
use openless_core::{
    BackendEvent, BackendEventKind as Event, DictationSession, NotificationLevel, StylePack,
    UserPreferences,
    shared_types::{CredentialsStatus, ThemeMode as Appearance},
};
use std::{
    rc::Rc,
    sync::Arc,
    time::{Duration, Instant},
};

pub(crate) const SIDEBAR_WIDTH_DP: f32 = 226.;
#[cfg(test)]
pub(crate) const SIDEBAR_BORDER_DP: f32 = 1.;
pub(crate) const SIDEBAR_PAD_X_DP: f32 = 12.;
pub(crate) const SIDEBAR_HEADER_PR_DP: f32 = 4.;
pub(crate) const SIDEBAR_BELL_DP: f32 = 28.;
pub(crate) const SIDEBAR_BELL_BADGE_TOP_DP: f32 = -5.;
pub(crate) const SIDEBAR_BELL_BADGE_RIGHT_DP: f32 = -6.;
pub(crate) const SIDEBAR_BELL_BADGE_MIN_W_DP: f32 = 16.;
pub(crate) const SIDEBAR_BELL_BADGE_H_DP: f32 = 16.;
pub(crate) const SIDEBAR_BELL_BADGE_PAD_X_DP: f32 = 3.5;

const NAV_WEIGHT: FontWeight = FontWeight::MEDIUM;
const NAV_ROW: f32 = 32.;
const MAIN_SIDEBAR_HEADER_PL_DP: f32 = 12.;
const MAIN_SIDEBAR_HEADER_GAP_DP: f32 = 8.;

pub(crate) fn sidebar_top_pt_dp(is_macos: bool) -> f32 {
    if is_macos { 44. } else { 16. }
}

#[cfg(test)]
pub(crate) fn sidebar_bell_origin_dp(is_macos: bool) -> (f32, f32) {
    (
        SIDEBAR_WIDTH_DP
            - SIDEBAR_BORDER_DP
            - SIDEBAR_PAD_X_DP
            - SIDEBAR_HEADER_PR_DP
            - SIDEBAR_BELL_DP,
        sidebar_top_pt_dp(is_macos),
    )
}

pub(crate) fn unread_badge_text(count: usize) -> Option<String> {
    match count {
        0 => None,
        1..=9 => Some(count.to_string()),
        _ => Some("9+".into()),
    }
}

fn bell_colors(p: Palette, count: usize) -> (Hsla, Option<Hsla>) {
    if count == 0 {
        (p.muted, None)
    } else {
        (p.ink, Some(p.blue))
    }
}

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
        if raw_t >= 1. || crate::capsule::reduced_motion() || crate::capsule::transitions_disabled()
        {
            return (target, target, 0., false);
        }
        let eased = if self.open {
            motion::EASE_OUT_STRONG
        } else {
            motion::EASE_IN
        }
        .at(raw_t);
        let height = self.from + (target - self.from) * eased;
        let unscaled = ms * cfg.effective_speed();
        let (alpha, offset) = if self.open {
            let content_t = ((unscaled - cfg.accordion_delay_ms)
                / cfg.accordion_duration_ms.max(1.))
            .clamp(0., 1.);
            let alpha_t = ((unscaled - cfg.accordion_delay_ms)
                / (cfg.accordion_duration_ms * 0.6).max(1.))
            .clamp(0., 1.);
            (
                motion::EASE_OUT_STRONG.at(alpha_t),
                -cfg.accordion_offset * (1. - motion::EASE_OUT_STRONG.at(content_t)),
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

/// Thin main-window shell mounting the cached `Workspace` beneath isolated floating overlays
/// (`NotificationOverlay`, `ToastOverlay`, `HoverOverlay`) so 120Hz animations replay the full
/// Workspace GPU scene in O(1) without layout or text reshaping.
pub struct MainShell {
    pub workspace: Entity<Workspace>,
    notifications: Entity<NotificationOverlay>,
    toasts: Entity<ToastOverlay>,
    hover: Entity<crate::hover::HoverOverlay>,
}

impl MainShell {
    pub fn new(workspace: Entity<Workspace>, window: &Window, cx: &mut App) -> Entity<Self> {
        let (notifications, toasts, palette) = {
            let ws = workspace.read(cx);
            (
                ws.notifications_view.clone(),
                ws.toasts_view.clone(),
                ws.p,
            )
        };
        let hover = cx.new(|_| crate::hover::HoverOverlay::new(palette));
        crate::hover::attach_overlay(&hover, window, cx);
        cx.new(|_| Self {
            workspace,
            notifications,
            toasts,
            hover,
        })
    }
}

impl Render for MainShell {
    fn render(&mut self, _window: &mut Window, _cx: &mut Context<Self>) -> impl IntoElement {
        // Keep `MainShell` uncached so leaf `AnyView::cached()` panels inside `Workspace`
        // (`SidebarView`, `OverviewUpperView`, `CalendarHeatmap`, `HistoryListView`,
        // `HistoryDocumentView`, `PageBodyView`) can replay independently without an outer
        // cached view flipping `window.refreshing = true`.
        let root = div()
            .relative()
            .size_full()
            .child(self.workspace.clone())
            .child(self.notifications.clone())
            .child(self.toasts.clone())
            .child(self.hover.clone());
        crate::hover::attach_root(root)
    }
}

struct PageBodyView {
    workspace: WeakEntity<Workspace>,
}

impl Render for PageBodyView {
    fn render(&mut self, window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let Some(ws) = self.workspace.upgrade() else {
            return div().into_any_element();
        };
        ws.update(cx, |s, cx| s.render_page_body(window, cx))
    }
}

struct SidebarView {
    workspace: WeakEntity<Workspace>,
}

impl Render for SidebarView {
    fn render(&mut self, window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let Some(ws) = self.workspace.upgrade() else {
            return div();
        };
        ws.read(cx).render_sidebar(ws.clone(), window, cx)
    }
}

fn nav_hint_key(page: Page) -> &'static str {
    match page {
        Page::Overview => "shell.navHint.overview",
        Page::History => "shell.navHint.history",
        Page::Vocab => "shell.navHint.vocab",
        Page::Styles => "shell.navHint.style",
        Page::Marketplace => "shell.navHint.marketplace",
        Page::Rules => "shell.navHint.appStyles",
        Page::Corrections => "shell.navHint.corrections",
        Page::Translation => "shell.navHint.translation",
        Page::QuickNote => "shell.navHint.quickNote",
        Page::Settings => "shell.navHint.settings",
        Page::Usage => "shell.navHint.usage",
        Page::Guide => "shell.navHint.guide",
    }
}

#[derive(Clone, Copy, PartialEq, Eq)]
pub(crate) enum Refresh {
    All,
    History,
    Styles,
}
impl Refresh {
    fn merge(self, pending: Option<Self>) -> Self {
        if pending.is_some_and(|scope| scope != self) { Self::All } else { self }
    }
}
struct Snapshot {
    ui_read: bool,
    history: Option<(u64, Vec<DictationSession>, Overview)>,
    styles: Option<Vec<StylePack>>,
    locale: String,
    scale: String,
    revision: Option<String>,
}

fn can_start_deferred_platform(
    defer_platform_start: bool,
    startup_guide_ready: bool,
    guide_waits_for_access: bool,
) -> bool {
    defer_platform_start && startup_guide_ready && !guide_waits_for_access
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum CopyToast {
    Always,
    ErrorOnly,
    Never,
}

fn should_emit_copy_toast(policy: CopyToast, succeeded: bool) -> bool {
    match policy {
        CopyToast::Always => true,
        CopyToast::ErrorOnly => !succeeded,
        CopyToast::Never => false,
    }
}

#[derive(PartialEq, Eq)]
struct OverlayKey {
    dark: bool,
    ui: &'static str,
    numbers: &'static str,
    language: &'static str,
    settings: bool,
    history: bool,
    scrollbars: ScrollbarVisibility,
}

pub struct Workspace {
    pub(crate) hidden: bool,
    pub(crate) tray_active: bool,
    pub(crate) defer_platform_start: bool,
    pub(crate) saved_bounds: Option<WindowBounds>,
    last_app_appearance: Option<Appearance>,
    #[cfg(not(target_os = "linux"))]
    pub updates: crate::updates::Updates,
    pub guide: crate::guide::Guide,
    pub settings: crate::settings::Settings,
    pub usage: crate::usage::Usage,
    pub packs: crate::styles::Packs,
    pub(crate) translation_cache: crate::translation::TranslationCache,
    pub avatars: crate::avatars::Avatars,
    pub vocabulary: crate::vocabulary::Vocabulary,
    pub overlay: crate::capsule::Overlay,
    pub history: crate::history::History,
    pub edits: crate::preferences::Edits,
    pub ui: crate::actions::Interaction,
    pub motion: motion::Motion,
    pub(crate) tuning: motion::tuning::TuningPanel,
    #[cfg(any(windows, target_os = "macos"))]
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
    pub(crate) recent_scroll: UniformListScrollHandle,
    pub copied: Option<String>,
    pub(crate) copy_feedback: Option<(String, CopyStatus, u64)>,
    pub selected: Option<String>,
    pub loading: bool,
    pub ready: bool,
    initialized_interface: bool,
    pub(crate) startup_guide_ready: bool,
    startup_guide_loading: bool,
    reload_after: Option<Refresh>,
    pub(crate) history_unavailable: bool,
    groups: [Branch; 2],
    page_dir: i8,
    pub changed: Instant,
    pub(crate) notifications_view: Entity<NotificationOverlay>,
    pub(crate) unread_notifications: usize,
    pub(crate) notification_inbox_open: bool,
    pub(crate) toasts_view: Entity<ToastOverlay>,
    sidebar_view: Entity<SidebarView>,
    sidebar_key: u64,
    page_body_view: Entity<PageBodyView>,
    page_body_key: u64,
    self_rev: u64,
    last_theme_state: Option<(bool, &'static str, &'static str, u32)>,
    last_overlay_sync: Option<OverlayKey>,
    copy_state: CopyTracker<CopyRequest>,
    pub size: Size<f32>,
}

impl Workspace {
    pub(crate) fn activated(&mut self, cx: &mut Context<Self>) {
        if self.hidden {
            self.hidden = false;
            cx.notify()
        }
        if !self.ready {
            return;
        }
        #[cfg(target_os = "macos")]
        self.desktop.platform.shortcut_permissions_changed();
        self.check_date(cx);
        if matches!(self.page, Page::Overview | Page::History | Page::QuickNote) {
            self.reconcile_history(cx);
        }
        self.schedule_sync(cx);
        match self.page {
            Page::Settings => self.settings_on_focus(cx),
            Page::Rules if !self.has_dialog() => self.routing_on_focus(cx),
            Page::Marketplace if !self.has_dialog() => self.market_on_focus(cx),
            _ => {}
        }
        if self.guide_open() {
            self.check_permissions(cx)
        }
    }

    pub fn new(desktop: Arc<Desktop>, cx: &mut Context<Self>) -> Self {
        let prefs = desktop.core.get_preferences();
        let services = desktop.core.snapshot().credentials;
        let data_dir = desktop.core.config().data_dir.clone();
        let mut settings = crate::settings::Settings::default();
        let boot_typography = crate::settings::Typography::load(&data_dir);
        let groups = boot_typography.sidebar_groups.map(|open| Branch {
            open,
            ..Branch::default()
        });
        settings.appearance.apply(boot_typography, cx);
        let (locale, scale) = crate::settings::InterfaceBoot::load(&data_dir)
            .map(|b| (b.locale, b.scale))
            .unwrap_or_else(|| ("system".into(), "large".into()));
        let lang = Language::new(&locale);
        gpui_component::set_locale(lang.code);
        let mut palette = Palette::new(false);
        palette.fonts = settings.appearance.fonts;
        palette.scrollbar_visibility = settings.appearance.scrollbar_visibility();
        let weak = cx.weak_entity();
        let close_label = lang.t("common.close");
        let toasts_view =
            cx.new(|cx| ToastOverlay::new(palette, weak.clone(), close_label, cx));
        let notifications_view =
            cx.new(|cx| NotificationOverlay::new(palette, lang, weak.clone(), cx));
        cx.observe(&notifications_view, |ws, overlay, cx| {
            ws.sync_notification_badge(&overlay, cx);
        })
        .detach();
        let sidebar_view = cx.new(|_| SidebarView {
            workspace: weak.clone(),
        });
        let page_body_view = cx.new(|_| PageBodyView { workspace: weak });
        cx.observe_self(|ws, _| {
            ws.self_rev = ws.self_rev.wrapping_add(1);
        })
        .detach();
        let mut ui = crate::actions::Interaction::default();
        ui.refocus = true;
        Self {
            #[cfg(not(target_os = "linux"))]
            updates: Default::default(),
            history: Default::default(),
            tray_active: false,
            defer_platform_start: false,
            hidden: false,
            saved_bounds: None,
            last_app_appearance: None,
            guide: Default::default(),
            edits: Default::default(),
            overlay: Default::default(),
            vocabulary: Default::default(),
            packs: Default::default(),
            translation_cache: Default::default(),
            avatars: Default::default(),
            settings,
            usage: Default::default(),
            ui,
            motion: Default::default(),
            tuning: Default::default(),
            desktop,
            prefs,
            services,
            lang,
            locale,
            scale,
            revision: None,
            p: palette,
            page: Page::Overview,
            #[cfg(any(windows, target_os = "macos"))]
            tray: Default::default(),
            commands: Default::default(),
            focus: cx.focus_handle(),
            groups,
            page_dir: 1,
            records: vec![],
            styles: vec![],
            overview: Overview::default(),
            recent_scroll: UniformListScrollHandle::new(),
            selected: None,
            copied: None,
            copy_feedback: None,
            changed: Instant::now(),
            notifications_view,
            unread_notifications: 0,
            notification_inbox_open: false,
            toasts_view,
            sidebar_view,
            sidebar_key: 0,
            page_body_view,
            page_body_key: 0,
            self_rev: 0,
            last_theme_state: None,
            last_overlay_sync: None,
            copy_state: CopyTracker::default(),
            loading: false,
            initialized_interface: false,
            startup_guide_ready: false,
            startup_guide_loading: false,
            reload_after: None,
            history_unavailable: false,
            ready: false,
            size: size(0., 0.),
        }
    }
    pub fn t(&self, key: &str) -> SharedString {
        self.lang.t(key)
    }

    pub(crate) fn start_platform(&mut self, cx: &mut Context<Self>) {
        self.defer_platform_start = false;
        match self.desktop.platform.start(&self.desktop.core) {
            Ok(()) => self.resolve_notification("platform-start-failed", cx),
            Err(error) if self.guide_open() => {
                log::warn!("Setup is waiting for platform permissions: {error}");
            }
            Err(error) => {
                let spec = NotificationSpec::new(
                    self.t("desktop.hotkeyFailedTitle"),
                    error.to_string(),
                    NotifKind::Error,
                )
                .key("platform-start-failed")
                .decision()
                .action(NotifAction::primary(
                    self.t("desktop.openPermissions"),
                    Rc::new(|s, _, cx| s.open_settings("privacy", "", cx)),
                ));
                self.notify(spec, cx);
            }
        }
    }
    pub(crate) fn start_after_setup(&mut self, cx: &mut Context<Self>) {
        // Platform hotkeys depend on the lightweight guide/permission check rather than
        // full history/style snapshots so a slow or failing data read cannot stall startup.
        if can_start_deferred_platform(
            self.defer_platform_start,
            self.startup_guide_ready,
            self.guide_waits_for_access(),
        ) {
            self.start_platform(cx)
        }
    }
    fn start_initial_guide(&mut self, cx: &mut Context<Self>) {
        if self.startup_guide_ready || self.startup_guide_loading {
            return;
        }
        self.startup_guide_loading = true;
        let core = self.desktop.core.clone();
        let configured = self.services.setup_complete();
        let task = tokio::spawn(async move {
            let root = core.config().data_dir.clone();
            let fallback_root = root.clone();
            match tokio::task::spawn_blocking(move || crate::guide::Startup::load(&root)).await {
                Ok(mut startup) => {
                    startup.check(&core, configured).await;
                    Ok(startup)
                }
                Err(error) => {
                    let onboarded =
                        crate::guide::onboarding_complete(&fallback_root) || configured;
                    Err((error, onboarded))
                }
            }
        });
        cx.spawn(async move |this, cx| {
            let result = task.await;
            let _ = this.update(cx, |s, cx| {
                s.startup_guide_loading = false;
                match result {
                    Ok(Ok(startup)) => {
                        let ready = s.guide_start(startup, cx);
                        s.startup_guide_ready = ready;
                    }
                    Ok(Err((error, onboarded))) => {
                        log::warn!("Initial guide check failed: {error}");
                        if onboarded {
                            s.startup_guide_ready = true;
                        } else {
                            // Never bypass first-time onboarding if the startup load task failed.
                            s.startup_guide_ready =
                                s.guide_start(crate::guide::Startup::fallback_new(), cx);
                        }
                    }
                    Err(error) => {
                        log::warn!("Initial guide task aborted: {error}");
                        let onboarded =
                            crate::guide::onboarding_complete(&s.desktop.core.config().data_dir)
                                || s.services.setup_complete();
                        if onboarded {
                            s.startup_guide_ready = true;
                        } else {
                            s.startup_guide_ready =
                                s.guide_start(crate::guide::Startup::fallback_new(), cx);
                        }
                    }
                }
                s.start_after_setup(cx);
                cx.notify();
            });
        })
        .detach();
    }
    pub fn started(&mut self, result: anyhow::Result<()>, cx: &mut Context<Self>) {
        if let Err(error) = result {
            log::error!("Core startup: {error:#}");
            let spec = NotificationSpec::new(
                self.t("emptyStates.failed.startupTitle"),
                error.to_string(),
                NotifKind::Error,
            )
            .key("core-start-failed")
            .decision()
            .urgent()
            .action(NotifAction::primary(
                self.t("modal.about.exportErrorLogBtn"),
                Rc::new(|s, _, cx| s.export_diagnostics(cx)),
            ));
            self.notify(spec, cx);
            return;
        }
        self.resolve_notification("core-start-failed", cx);
        crate::startup::mark(crate::startup::Step::Core);
        self.ready = true;
        self.refresh_preferences();
        self.services = self.desktop.core.snapshot().credentials;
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
        self.start_initial_guide(cx);
        self.schedule_sync(cx);
        self.reload(cx);
    }
    pub fn dispatch_command(&mut self, intent: openless_core::CliIntent, cx: &mut Context<Self>) {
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
        if self.tray_active && !cfg!(target_os = "macos") {
            self.saved_bounds = Some(w.window_bounds());
            self.hidden = true;
            crate::window_manager::hide_main_window(w, cx);
            cx.notify();
            return false;
        }
        true
    }
    pub(crate) fn activate_page(&mut self, page: Page, cx: &mut Context<Self>) {
        self.go(page, cx);
    }
    fn reconcile_history(&mut self, cx: &mut Context<Self>) {
        if self.ready
            && (self.history_unavailable
                || self.history.loaded_revision != Some(self.desktop.core.history_revision()))
        {
            self.refresh(Refresh::History, cx);
        }
    }
    pub fn go(&mut self, page: Page, cx: &mut Context<Self>) {
        if self.has_dialog() {
            return;
        }
        if self.page == page {
            if let Some(index) = page.group()
                && !self.groups[index].open
            {
                self.set_sidebar_group(index, true, cx);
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
            self.set_sidebar_group(index, true, cx);
        }
        if matches!(self.page, Page::History | Page::QuickNote) {
            self.history.save_selected_for(self.page, self.selected.clone());
        }
        self.history.leave(&self.desktop.core);
        self.packs.market.close_detail();
        self.reset_input("search");
        if page != Page::Settings {
            self.ui.refocus = true;
        }
        self.page_dir = if page.order() >= self.page.order() {
            1
        } else {
            -1
        };
        self.page = page;
        log::trace!("Navigation {page:?}");
        match page {
            Page::Settings => self.route_settings("general", "", cx),
            Page::Overview => {
                self.check_date(cx);
                self.reconcile_history(cx);
            }
            Page::History | Page::QuickNote => {
                let restored = self.history.restored_selected_for(page);
                self.selected = restored.clone();
                if let Some(id) = restored.as_deref() {
                    self.history.restore_record_caches(id);
                    self.history.mark_dirty();
                } else {
                    self.history.show_latest();
                }
                self.reconcile_history(cx);
            }
            Page::Rules => self.routing(true, cx),
            Page::Marketplace => self.market_load(cx),
            Page::Usage => self.read_usage(cx),
            Page::Styles => self.fetch_icons(cx),
            _ => {}
        }
        if matches!(page, Page::Vocab | Page::Corrections) {
            self.refresh_vocabulary(cx);
        }
        if page == Page::Overview && !self.has_dialog() {
            self.flush_deferred_startup_guide(cx);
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
            Event::HistoryChanged(change) => {
                if self.history.loaded_revision.is_none_or(|seen| seen < change.revision) {
                    self.refresh(Refresh::History, cx);
                } else {
                    self.sync_unsaved_dictations(cx);
                }
            }
            Event::StylePacksChanged(_) => self.refresh(Refresh::Styles, cx),
            Event::PreferencesChanged(_) => {
                if self.ready {
                    self.desktop.platform.preferences_changed();
                }
                self.refresh_preferences();
                if self.last_app_appearance != Some(self.prefs.theme_mode) {
                    self.last_app_appearance = Some(self.prefs.theme_mode);
                    crate::window_manager::set_app_appearance(self.prefs.theme_mode);
                }
                self.sync_live_capsule(event.sequence, cx);
                self.update_remote(cx);
                self.channel_settings_changed(cx);
                self.sync_tray();
                cx.notify();
            }
            Event::CredentialsChanged(status) => {
                if status.polish_ready() {
                    self.resolve_notification("style-missing-llm", cx);
                }
                self.services = status;
                self.refresh_channels(cx);
                cx.notify();
            }
            Event::VocabularyChanged(_) if matches!(self.page, Page::Vocab | Page::Corrections) => {
                self.refresh_vocabulary(cx)
            }
            Event::MicrophoneDevicesChanged | Event::PermissionChanged(_) => {
                self.refresh_tray_devices(cx)
            }
            Event::Notification(n) => {
                let kind = match n.level {
                    NotificationLevel::Info => NotifKind::Info,
                    NotificationLevel::Success => NotifKind::Success,
                    NotificationLevel::Warning => NotifKind::Warning,
                    NotificationLevel::Error => NotifKind::Error,
                };
                let archive_warning = n.message == openless_core::history::HISTORY_WRITE_WARNING;
                if !(archive_warning
                    && event
                        .session_id
                        .is_some_and(|id| self.has_presented_unsaved_dictation(id)))
                {
                    let message = if archive_warning {
                        self.t("desktop.archiveWarning")
                    } else {
                        n.message.into()
                    };
                    let mut spec =
                        NotificationSpec::new(self.t("desktop.systemNoticeTitle"), message, kind);
                    if archive_warning && let Some(id) = event.session_id {
                        // Upgrade the same entry to recovery actions if text delivery failed too.
                        spec = spec.key(format!("dictation-{id}"));
                    }
                    self.notify(spec, cx);
                }
            }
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
        if scope != Refresh::Styles {
            self.sync_unsaved_dictations(cx);
        }
        if self.loading {
            self.reload_after = Some(scope.merge(self.reload_after));
            return;
        }
        self.loading = true;
        let core = self.desktop.core.clone();
        let initial = !self.initialized_interface;
        let scope = if initial { Refresh::All } else { scope };
        let generation = self.settings.appearance.generation;
        let task = tokio::spawn(async move {
            let ui = if scope == Refresh::All {
                core.sync_ui_preferences_snapshot().await.ok()
            } else {
                None
            };
            let saved = ui.as_ref().and_then(|v| v.preferences.as_ref());
            let ui_read = saved.is_some();
            let (locale, scale) = if let Some(saved) = saved {
                let values = serde_json::to_value(saved)?;
                (
                    values["locale"].as_str().unwrap_or("system").to_owned(),
                    values["fontScale"].as_str().unwrap_or("large").to_owned(),
                )
            } else {
                ("system".into(), "large".into())
            };
            tokio::task::spawn_blocking(move || {
                let history = if scope != Refresh::Styles {
                    // Sample before reading the database. A commit during this
                    // load must leave a newer generation for reconciliation.
                    let revision = core.history_revision();
                    core.list_history().inspect_err(|e| {
                        log::warn!("history view read failed ({:?})", e.code);
                    }).ok().map(|records| {
                        let overview = Overview::load(&core, &records);
                        (revision, records, overview)
                    })
                } else {
                    None
                };
                Ok::<_, anyhow::Error>(Snapshot {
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
                        if let Some((revision, records, overview)) = snapshot.history {
                            let prev_first = s.records.first().map(|r| r.id.clone());
                            let new_first = records.first().map(|r| r.id.clone());
                            let (recent_offset, recent_item_h) = {
                                let st = s.recent_scroll.0.borrow();
                                (
                                    st.base_handle.offset(),
                                    st.last_item_size
                                        .map(|sz| sz.item.height)
                                        .unwrap_or(px(0.)),
                                )
                            };
                            let recent_anchor = if recent_offset.y < px(-1.)
                                && recent_item_h > px(1.)
                            {
                                let top_ix =
                                    (f32::from(-recent_offset.y) / f32::from(recent_item_h))
                                        .floor() as usize;
                                s.records
                                    .get(top_ix)
                                    .map(|r| (top_ix, r.id.clone()))
                            } else {
                                None
                            };
                            s.history.invalidate();
                            s.history.loaded_revision = Some(revision);
                            s.history_unavailable = false;
                            s.resolve_notification("history-load-failed", cx);
                            s.records = records;
                            s.overview.update(overview);
                            let core_rev = s.desktop.core.history_revision();
                            if core_rev != revision {
                                s.reload_after = Some(Refresh::History.merge(s.reload_after));
                            }
                            let has_more_history =
                                s.reload_after.is_some_and(|scope| scope != Refresh::Styles);
                            s.apply_pending_open(
                                revision,
                                core_rev,
                                has_more_history,
                                prev_first.as_deref(),
                                new_first.as_deref(),
                                cx,
                            );
                            if let Some((old_ix, anchor_id)) = recent_anchor
                                && let Some(new_ix) =
                                    s.records.iter().position(|r| r.id == anchor_id)
                                && new_ix != old_ix
                            {
                                let delta =
                                    recent_item_h * (new_ix as f32 - old_ix as f32);
                                let new_y = (recent_offset.y - delta).min(px(0.));
                                s.recent_scroll
                                    .0
                                    .borrow()
                                    .base_handle
                                    .set_offset(point(recent_offset.x, new_y));
                            }
                            s.load_rank_icons(cx);
                            if s.page == Page::Usage {
                                s.read_usage(cx)
                            }
                        } else if scope != Refresh::Styles {
                            s.history_unavailable = true;
                            if !s.reload_after.is_some_and(|next| next != Refresh::Styles) {
                                s.history.clear_pending_open();
                            }
                            if !s.records.is_empty() {
                                let spec = NotificationSpec::new(
                                    s.t("emptyStates.failed.historyTitle"),
                                    s.t("emptyStates.failed.historyDesc"),
                                    NotifKind::Error,
                                )
                                .key("history-load-failed")
                                .action(NotifAction::primary(
                                    s.t("emptyStates.tryAgain"),
                                    Rc::new(|s, _, cx| s.refresh(Refresh::History, cx)),
                                ));
                                s.notify(spec, cx);
                            }
                        }
                        if let Some(styles) = snapshot.styles {
                            s.styles = styles;
                            s.history.snapshot_generation = s.history.snapshot_generation.wrapping_add(1);
                            s.resolve_notification("styles-load-failed", cx);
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
                            let spec = NotificationSpec::new(
                                s.t("emptyStates.failed.genericTitle"),
                                s.t("emptyStates.failed.genericDesc"),
                                NotifKind::Error,
                            )
                            .key("styles-load-failed")
                            .action(NotifAction::primary(
                                s.t("emptyStates.tryAgain"),
                                Rc::new(|s, _, cx| s.refresh(Refresh::Styles, cx)),
                            ));
                            s.notify(spec, cx);
                        }
                        if scope == Refresh::All {
                            s.refresh_preferences();
                            s.services = s.desktop.core.snapshot().credentials;
                        }
                        s.initialized_interface = true;
                        if (snapshot.ui_read || initial)
                            && generation == s.settings.appearance.generation
                            && !s.settings.appearance.ui_write
                        {
                            let changed =
                                s.locale != snapshot.locale || s.scale != snapshot.scale;
                            s.revision = snapshot.revision;
                            if snapshot.ui_read {
                                let dir = s.desktop.core.config().data_dir.clone();
                                let boot = crate::settings::InterfaceBoot {
                                    locale: snapshot.locale.clone(),
                                    scale: snapshot.scale.clone(),
                                };
                                tokio::task::spawn_blocking(move || {
                                    let _ = boot.write(&dir);
                                });
                            }
                            if changed {
                                s.apply_locale(snapshot.locale);
                                log::debug!("Snapshot ready, locale {}", s.lang.code);
                                s.scale = snapshot.scale;
                                s.sync_tray();
                                s.sync_live_capsule(0, cx);
                                s.update_remote(cx);
                            }
                        }
                        cx.notify();
                    }
                    Err(e) => {
                        if !s.reload_after.is_some_and(|next| next != Refresh::Styles) {
                            s.history.clear_pending_open();
                        }
                        s.start_after_setup(cx);
                        s.toast(e.to_string(), true, cx);
                    }
                }
                if let Some(next) = s.reload_after.take() {
                    s.refresh(next, cx);
                }
            });
        })
        .detach();
    }

    pub fn toast(&mut self, message: impl Into<SharedString>, error: bool, cx: &mut Context<Self>) {
        self.toast_status(
            message,
            if error {
                ToastTone::Error
            } else {
                ToastTone::Done
            },
            cx,
        );
    }

    pub(crate) fn toast_status(
        &mut self,
        message: impl Into<SharedString>,
        tone: ToastTone,
        cx: &mut Context<Self>,
    ) {
        let req = ToastRequest::status(message.into(), tone);
        self.toasts_view
            .update(cx, |overlay, cx| {
                overlay.push(req, cx);
            });
    }

    pub(crate) fn toast_action(
        &mut self,
        message: impl Into<SharedString>,
        action_label: impl Into<SharedString>,
        callback: ToastCallback,
        cx: &mut Context<Self>,
    ) {
        let req = ToastRequest::action(message, action_label, callback);
        self.toasts_view
            .update(cx, |overlay, cx| {
                overlay.push(req, cx);
            });
    }

    pub(crate) fn toast_undo(
        &mut self,
        message: impl Into<SharedString>,
        callback: ToastCallback,
        cx: &mut Context<Self>,
    ) {
        let undo = self.t("desktop.undo");
        let restored = self.t("desktop.restored");
        let req = ToastRequest::undo(message, undo, restored, callback);
        self.toasts_view
            .update(cx, |overlay, cx| {
                overlay.push(req, cx);
            });
    }

    pub(crate) fn start_progress_toast(
        &mut self,
        message: impl Into<SharedString>,
        cx: &mut Context<Self>,
    ) -> u64 {
        let req = ToastRequest::progress(message);
        self.toasts_view
            .update(cx, |overlay, cx| overlay.push(req, cx))
    }

    pub(crate) fn finish_progress_toast(
        &mut self,
        progress_id: u64,
        message: impl Into<SharedString>,
        tone: ToastTone,
        action: Option<ToastAction>,
        cx: &mut Context<Self>,
    ) -> bool {
        let message = message.into();
        self.toasts_view.update(cx, |overlay, cx| {
            overlay.resolve_progress(progress_id, message, tone, action, cx)
        })
    }

    pub(crate) fn notify(&mut self, spec: NotificationSpec, cx: &mut Context<Self>) -> u64 {
        let (id, count) = self.notifications_view.update(cx, |overlay, cx| {
            let id = overlay.push(spec, cx);
            (id, overlay.unread_count())
        });
        if self.unread_notifications != count {
            self.unread_notifications = count;
            cx.notify();
        }
        id
    }

    pub(crate) fn resolve_notification(&mut self, key: &str, cx: &mut Context<Self>) {
        let count = self.notifications_view.update(cx, |overlay, cx| {
            overlay.resolve_by_key(key, cx);
            overlay.unread_count()
        });
        if self.unread_notifications != count {
            self.unread_notifications = count;
            cx.notify();
        }
    }

    pub(crate) fn sync_notification_badge(
        &mut self,
        overlay: &Entity<NotificationOverlay>,
        cx: &mut Context<Self>,
    ) {
        let (count, open) = {
            let overlay = overlay.read(cx);
            (overlay.unread_count(), overlay.inbox_open())
        };
        if self.unread_notifications != count || self.notification_inbox_open != open {
            let was_open = self.notification_inbox_open;
            self.unread_notifications = count;
            self.notification_inbox_open = open;
            if should_refocus_after_inbox_close(
                was_open,
                open,
                self.has_dialog(),
                self.setup_open(),
            ) {
                self.ui.refocus = true;
            }
            cx.notify();
        }
    }

    pub(crate) fn toggle_notifications(&mut self, cx: &mut Context<Self>) {
        if !self.notification_inbox_open {
            self.sync_unsaved_dictations(cx);
        }
        let was_open = self.notification_inbox_open;
        let (open, count) = self.notifications_view.update(cx, |overlay, cx| {
            overlay.toggle_inbox(cx);
            (overlay.inbox_open(), overlay.unread_count())
        });
        self.notification_inbox_open = open;
        self.unread_notifications = count;
        if should_refocus_after_inbox_close(was_open, open, self.has_dialog(), self.setup_open()) {
            self.ui.refocus = true;
        }
        cx.notify();
    }

    pub(crate) fn notification_inbox_open(&self, _cx: &App) -> bool {
        self.notification_inbox_open
    }

    pub(crate) fn close_notification_inbox(&mut self, cx: &mut Context<Self>) -> bool {
        let was_open = self.notification_inbox_open;
        let (closed, count) = self.notifications_view.update(cx, |overlay, cx| {
            (overlay.close_inbox(cx), overlay.unread_count())
        });
        if closed {
            self.notification_inbox_open = false;
            self.unread_notifications = count;
            if should_refocus_after_inbox_close(
                was_open,
                false,
                self.has_dialog(),
                self.setup_open(),
            ) {
                self.ui.refocus = true;
            }
            cx.notify();
        }
        closed
    }

    pub(crate) fn handle_overlay_escape(&mut self, w: &Window, cx: &mut Context<Self>) -> bool {
        let was_open = self.notification_inbox_open;
        let (handled, count, open) = self.notifications_view.update(cx, |overlay, cx| {
            let handled = overlay.handle_escape(w, cx);
            (handled, overlay.unread_count(), overlay.inbox_open())
        });
        if handled {
            self.unread_notifications = count;
            self.notification_inbox_open = open;
            if should_refocus_after_inbox_close(
                was_open,
                open,
                self.has_dialog(),
                self.setup_open(),
            ) {
                self.ui.refocus = true;
            }
            cx.notify();
            return true;
        }
        if self.toasts_view.read(cx).is_focused(w)
            || (!self.has_dialog() && !self.setup_open() && self.toasts_view.read(cx).has_active())
        {
            return self
                .toasts_view
                .update(cx, |overlay, cx| overlay.handle_escape(cx));
        }
        false
    }

    pub(crate) fn bell_button(&self, ws: &Entity<Workspace>, id: &'static str, cx: &App) -> Stateful<Div> {
        let p = self.p;
        let count = self.unread_notifications;
        let open = self.notification_inbox_open(cx);
        let ws_bell = ws.clone();
        let base_label = self.t("desktop.notifications");
        let (icon_color, badge_color) = bell_colors(p, count);
        let a11y_label = if count > 0 {
            SharedString::from(format!("{base_label} ({count})"))
        } else {
            base_label.clone()
        };
        row()
            .id(id)
            .disclosure(a11y_label, open)
            .hover_label(base_label)
            .relative()
            .size(dp(SIDEBAR_BELL_DP))
            .flex_shrink_0()
            .justify_center()
            .rounded_full()
            .cursor_pointer()
            .when(open, |d| d.bg(p.active))
            .hover(move |s| s.bg(p.hover))
            .active(move |s| s.bg(p.pressed_bg()))
            .child(icon("bell", 17., icon_color))
            .when_some(
                unread_badge_text(count).zip(badge_color),
                |d, (badge_text, badge_bg)| {
                    d.child(
                        row()
                            .absolute()
                            .top(dp(SIDEBAR_BELL_BADGE_TOP_DP))
                            .right(dp(SIDEBAR_BELL_BADGE_RIGHT_DP))
                            .min_w(dp(SIDEBAR_BELL_BADGE_MIN_W_DP))
                            .h(dp(SIDEBAR_BELL_BADGE_H_DP))
                            .px(dp(SIDEBAR_BELL_BADGE_PAD_X_DP))
                            .flex_shrink_0()
                            .whitespace_nowrap()
                            .justify_center()
                            .rounded_full()
                            .bg(badge_bg)
                            .border_1()
                            .border_color(p.side)
                            .child(
                                p.numeric(badge_text, 10., p.bg)
                                    .flex_shrink_0()
                                    .font_weight(FontWeight::SEMIBOLD)
                                    .line_height(dp(12.)),
                            ),
                    )
                },
            )
            .on_press(move |event: &ClickEvent, _, cx| {
                cx.stop_propagation();
                ws_bell.update(cx, |s, cx| {
                    s.ui.record_trigger(event.position());
                    s.toggle_notifications(cx);
                });
            })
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
            self.packs.market.close_detail();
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

    pub(crate) fn switch_history_page_for_open(
        &mut self,
        target: Page,
        cx: &mut Context<Self>,
    ) -> bool {
        if self.has_dialog() {
            return false;
        }
        if self.page == target {
            if let Some(index) = target.group()
                && !self.groups[index].open
            {
                self.set_sidebar_group(index, true, cx);
            }
            let search_key = crate::actions::search_key_for_page(target);
            if !self.input_value(search_key, cx).is_empty() || self.history.has_query() {
                self.reset_input(search_key);
                self.history.clear_query();
                self.history.mark_dirty();
            }
            return true;
        }
        if self.page == Page::Settings {
            if self.before_channel_change(crate::settings::ChannelDestination::Page(target), cx) {
                return false;
            }
            self.leave_settings();
            self.setup_closed();
            self.ui.refocus = true;
        }
        if let Some(index) = target.group() {
            self.set_sidebar_group(index, true, cx);
        }
        if matches!(self.page, Page::History | Page::QuickNote) {
            self.history.save_selected_for(self.page, self.selected.clone());
        }
        self.history.leave(&self.desktop.core);
        self.packs.market.close_detail();
        self.reset_input(crate::actions::search_key_for_page(target));
        self.history.clear_query();
        self.history.mark_dirty();
        self.page_dir = if target.order() >= self.page.order() {
            1
        } else {
            -1
        };
        self.page = target;
        self.changed = Instant::now();
        true
    }

    fn apply_pending_open(
        &mut self,
        revision: u64,
        core_rev: u64,
        has_more_history: bool,
        prev_first: Option<&str>,
        new_first: Option<&str>,
        cx: &mut Context<Self>,
    ) {
        match self
            .history
            .resolve_pending_open(&self.records, revision, core_rev, has_more_history)
        {
            crate::history::PendingOpenOutcome::None => {
                if self.page == Page::History
                    && self.history.follows_latest(self.selected.as_deref(), prev_first)
                    && prev_first != new_first
                {
                    self.selected = None;
                    self.history.show_latest();
                }
            }
            crate::history::PendingOpenOutcome::Waiting => {
                if !has_more_history {
                    self.reload_after = Some(Refresh::History.merge(self.reload_after));
                }
            }
            crate::history::PendingOpenOutcome::Found { index, source } => {
                let target = if source == openless_core::HistorySource::QuickNote {
                    Page::QuickNote
                } else {
                    Page::History
                };
                if self.switch_history_page_for_open(target, cx) {
                    self.select_record(index, true, cx);
                }
            }
            crate::history::PendingOpenOutcome::Missing { id } => {
                self.selected = None;
                self.history.missing_open = Some(id);
                self.history.set_detail(false);
                self.toast(self.t("desktop.entryUnavailable"), true, cx);
            }
        }
    }

    pub(crate) fn copy_status(&self, key: &str) -> CopyStatus {
        match &self.copy_feedback {
            Some((k, status, _)) if k == key => *status,
            _ if self.copied.as_deref() == Some(key) => CopyStatus::Copied,
            _ => CopyStatus::Idle,
        }
    }

    pub(crate) fn copy_feedback_fingerprint(&self) -> Option<(&str, CopyStatus, u64)> {
        self.copy_feedback
            .as_ref()
            .map(|(k, status, seq)| (k.as_str(), *status, *seq))
    }

    pub(crate) fn copy_for_key(
        &mut self,
        key: impl Into<String>,
        text: String,
        cx: &mut Context<Self>,
    ) {
        self.copy_for_key_then(key, text, cx, |_, _, _| {});
    }

    pub(crate) fn copy_for_key_quiet(
        &mut self,
        key: impl Into<String>,
        text: String,
        cx: &mut Context<Self>,
    ) {
        self.copy_for_key_quiet_then(key, text, cx, |_, _, _| {});
    }

    pub(crate) fn copy_for_key_then(
        &mut self,
        key: impl Into<String>,
        text: String,
        cx: &mut Context<Self>,
        on_success: impl FnOnce(&mut Self, u64, &mut Context<Self>) + 'static,
    ) {
        self.enqueue_copy(
            text,
            Some(key.into()),
            CopyToast::Always,
            cx,
            move |s, ok, seq, cx| {
                if ok {
                    on_success(s, seq, cx);
                }
            },
        );
    }

    pub(crate) fn copy_for_key_quiet_then(
        &mut self,
        key: impl Into<String>,
        text: String,
        cx: &mut Context<Self>,
        on_success: impl FnOnce(&mut Self, u64, &mut Context<Self>) + 'static,
    ) {
        self.enqueue_copy(
            text,
            Some(key.into()),
            CopyToast::ErrorOnly,
            cx,
            move |s, ok, seq, cx| {
                if ok {
                    on_success(s, seq, cx);
                }
            },
        );
    }

    pub(crate) fn copy_for_key_result(
        &mut self,
        key: impl Into<String>,
        text: String,
        cx: &mut Context<Self>,
        on_complete: impl FnOnce(&mut Self, bool, u64, &mut Context<Self>) + 'static,
    ) {
        self.enqueue_copy(text, Some(key.into()), CopyToast::Never, cx, on_complete);
    }

    pub(crate) fn copy_with_success(
        &mut self,
        text: String,
        cx: &mut Context<Self>,
        on_success: impl FnOnce(&mut Self, u64, &mut Context<Self>) + 'static,
    ) {
        self.enqueue_copy(text, None, CopyToast::Always, cx, move |s, ok, seq, cx| {
            if ok {
                on_success(s, seq, cx);
            }
        });
    }

    fn enqueue_copy(
        &mut self,
        text: String,
        feedback_key: Option<String>,
        toast_policy: CopyToast,
        cx: &mut Context<Self>,
        on_complete: impl FnOnce(&mut Self, bool, u64, &mut Context<Self>) + 'static,
    ) {
        let req = CopyRequest {
            text,
            feedback_key,
            toast_policy,
            on_complete: Box::new(on_complete),
        };
        let next = self.copy_state.submit(req);
        self.ui.copy_seq = self.copy_state.latest_seq();
        self.copied = None;
        self.copy_feedback = None;
        if let Some((seq, req)) = next {
            self.start_copy(seq, req, cx);
        }
        cx.notify();
    }

    fn start_copy(&mut self, seq: u64, req: CopyRequest, cx: &mut Context<Self>) {
        let platform = self.desktop.platform.clone();
        let CopyRequest {
            text,
            feedback_key,
            toast_policy,
            on_complete,
        } = req;
        self.work(
            cx,
            run_copy_blocking(text, move |text| platform.copy_fallback(text)),
            move |s, result, cx| {
                if let Err(error) = &result {
                    log::warn!("[openless:copy] clipboard write failed: {error}");
                }
                let finish = s.copy_state.finish(seq, result.is_ok());
                if let Some(completion) = finish.completion {
                    s.ui.copy_seq = completion.seq;
                    s.copied = None;
                    s.copy_feedback = None;
                    if should_emit_copy_toast(toast_policy, completion.succeeded) {
                        s.toast_status(s.t(completion.toast_key), completion.tone, cx);
                    }
                    if completion.succeeded {
                        if let Some(key) = feedback_key {
                            s.copied = Some(key.clone());
                            s.copy_feedback =
                                Some((key, CopyStatus::Copied, completion.seq));
                            s.schedule_copy_clear(completion.seq, 1500, cx);
                        }
                    } else if let Some(key) = feedback_key {
                        s.copy_feedback = Some((key, CopyStatus::Failed, completion.seq));
                        s.schedule_copy_clear(completion.seq, 2500, cx);
                    }
                    on_complete(s, completion.succeeded, completion.seq, cx);
                }
                if let Some((next_seq, next_req)) = finish.next {
                    s.start_copy(next_seq, next_req, cx);
                }
            },
        );
    }

    fn schedule_copy_clear(&self, seq: u64, delay_ms: u64, cx: &mut Context<Self>) {
        cx.spawn(async move |this, cx| {
            Timer::after(Duration::from_millis(delay_ms)).await;
            let _ = this.update(cx, |s, cx| {
                if s.copy_state.should_clear_copied(seq) {
                    let mut changed = false;
                    if s.copied.is_some() {
                        s.copied = None;
                        changed = true;
                    }
                    if s.copy_feedback
                        .as_ref()
                        .is_some_and(|(_, _, owner)| *owner == seq)
                    {
                        s.copy_feedback = None;
                        changed = true;
                    }
                    if changed {
                        cx.notify();
                    }
                }
            });
        })
        .detach();
    }

    pub fn copy_record(&mut self, id: &str, cx: &mut Context<Self>) {
        let Some(text) = self
            .records
            .iter()
            .find(|r| r.id == id)
            .map(|r| r.final_text.clone())
        else {
            return;
        };
        let id = id.to_owned();
        self.copy_for_key(id, text, cx);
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

    pub(crate) fn ws_click(
        ws: &Entity<Self>,
        action: impl Fn(&mut Self, &mut Window, &mut Context<Self>) + 'static,
    ) -> impl Fn(&ClickEvent, &mut Window, &mut App) + 'static {
        let ws = ws.clone();
        move |event: &ClickEvent, window, cx| {
            cx.stop_propagation();
            ws.update(cx, |this, cx| {
                this.ui.record_trigger(event.position());
                action(this, window, cx);
            });
        }
    }

    fn nav_for(
        &self,
        ws: &Entity<Workspace>,
        page: Page,
        glyph: Option<&'static str>,
    ) -> Stateful<Div> {
        let p = self.p;
        let active = page == self.page;
        let color = if active { p.ink } else { p.idle };
        let id = page.label();
        let hint = self.lang.find(nav_hint_key(page));
        let ws = ws.clone();
        row()
            .id(id)
            .tab(self.t(id), active)
            .h(dp(NAV_ROW))
            .px(dp(space::CONTROL))
            .rounded(radius::sm())
            .gap(dp(space::ITEM))
            .cursor_pointer()
            .text_size(dp(type_size::NAVIGATION))
            .text_color(color)
            .font_weight(NAV_WEIGHT)
            .when(active, |d| d.bg(p.active))
            .when(!active, |d| {
                d.hover(move |s| s.bg(p.hover).text_color(p.ink))
            })
            .active(move |s| s.bg(p.active).text_color(p.ink))
            .when_some(glyph, |d, g| d.child(icon(g, 16., color)))
            .when(glyph.is_none(), |d| d.pl(dp(36.)))
            .when_some(hint, |d, h| {
                d.hover_label_in("sidebar-nav", Placement::Right, h)
            })
            .child(
                div()
                    .flex_1()
                    .min_w_0()
                    .truncate()
                    .hover_if_truncated(p, 15., NAV_WEIGHT, self.t(id))
                    .child(self.t(id)),
            )
            .on_press(move |event: &ClickEvent, window, cx| {
                cx.stop_propagation();
                ws.update(cx, |s, cx| {
                    s.ui.record_trigger(event.position());
                    if page.group().is_some_and(|i| !s.groups[i].open) {
                        return;
                    }
                    window.focus(&s.focus);
                    s.activate_page(page, cx);
                });
            })
    }

    fn set_sidebar_group(&mut self, index: usize, open: bool, cx: &mut Context<Self>) {
        self.groups[index].set(open);
        self.save_sidebar_groups(self.groups.each_ref().map(|group| group.open), cx);
    }

    fn group_for(
        &self,
        ws: &Entity<Workspace>,
        index: usize,
        window: &Window,
    ) -> Div {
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
        let ws_click = ws.clone();
        let button = row()
            .id(id)
            .disclosure(self.t(id), state.open)
            .h(dp(NAV_ROW))
            .px(dp(space::CONTROL))
            .rounded(radius::sm())
            .gap(dp(space::ITEM))
            .cursor_pointer()
            .text_size(dp(type_size::NAVIGATION))
            .text_color(color)
            .font_weight(NAV_WEIGHT)
            .when(active, |d| d.bg(p.active))
            .when(!active, |d| {
                d.hover(move |s| s.bg(p.hover).text_color(p.ink))
            })
            .active(move |s| s.bg(p.active).text_color(p.ink))
            .child(icon(glyph, 16., color))
            .child(
                div()
                    .flex_1()
                    .min_w_0()
                    .truncate()
                    .hover_if_truncated(p, 15., NAV_WEIGHT, self.t(id))
                    .child(self.t(id)),
            )
            .child(
                icon("chevRight", 12., color)
                    .with_transformation(Transformation::rotate(percentage(f * 0.25))),
            )
            .on_press(move |event: &ClickEvent, _, cx| {
                cx.stop_propagation();
                ws_click.update(cx, |s, cx| {
                    s.ui.record_trigger(event.position());
                    s.set_sidebar_group(index, !s.groups[index].open, cx);
                });
            });
        col().flex_shrink_0().child(button).when(f > 0., |d| {
            let list = col().gap(dp(space::INSET)).pt(dp(space::INSET)).children(
                items
                    .iter()
                    .map(|page| self.nav_for(ws, *page, None).flex_shrink_0()),
            );
            d.child(
                col()
                    .h(dp((NAV_ROW + space::INSET) * items.len() as f32 * f))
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

    fn render_sidebar(&self, ws: Entity<Workspace>, window: &Window, _cx: &App) -> Div {
        let p = self.p;
        let footer_text = [Page::Settings, Page::Usage].map(|page| {
            p.text_width(
                window,
                self.t(page.label()),
                type_size::NAVIGATION,
                NAV_WEIGHT,
            )
        });
        let compact_footer = footer_text.iter().sum::<f32>()
            > SIDEBAR_WIDTH_DP - SIDEBAR_PAD_X_DP * 2. - 4. - 2. * (24. + 16. + 8.);
        let ws_brand = ws.clone();
        col()
            .size_full()
            .bg(p.side)
            .border_r_1()
            .border_color(p.hairline())
            .px(dp(SIDEBAR_PAD_X_DP))
            .pb(dp(12.))
            .pt(dp(sidebar_top_pt_dp(cfg!(target_os = "macos"))))
            .child(
                row()
                    .w_full()
                    .pl(dp(MAIN_SIDEBAR_HEADER_PL_DP))
                    .pr(dp(SIDEBAR_HEADER_PR_DP))
                    .pb(dp(12.))
                    .justify_between()
                    .gap(dp(MAIN_SIDEBAR_HEADER_GAP_DP))
                    .child(
                        row()
                            .id("brand")
                            .named("OpenLess")
                            .min_w_0()
                            .gap(dp(space::ITEM))
                            .cursor_pointer()
                            .hover(|s| s.opacity(0.84))
                            .active(|s| s.opacity(0.68))
                            .child(
                                label("OpenLess", 15., p.ink)
                                    .flex_shrink_0()
                                    .line_height(dp(18.))
                                    .font_weight(FontWeight::BOLD),
                            )
                            .child(
                                label(self.t("shell.betaTag"), 10., p.blue)
                                    .flex_shrink_0()
                                    .font_weight(FontWeight::SEMIBOLD)
                                    .bg(p.subtle)
                                    .px(dp(8.))
                                    .py(dp(1.))
                                    .rounded(radius::micro()),
                            )
                            .on_press(move |event: &ClickEvent, _, cx| {
                                cx.stop_propagation();
                                ws_brand.update(cx, |s, cx| {
                                    s.ui.record_trigger(event.position());
                                    s.go(Page::Overview, cx);
                                });
                            }),
                    )
                    .child(self.bell_button(&ws, "sidebar-bell", _cx)),
            )
            .child(
                OverlayScroll::new(
                    "navigation",
                    p,
                    col().child(
                        col()
                            .flex_shrink_0()
                            .hover_group("sidebar-nav")
                            .gap(dp(space::INSET))
                            .child(self.nav_for(&ws, Page::Overview, Some("overview")))
                            .child(self.nav_for(&ws, Page::History, Some("history")))
                            .child(self.nav_for(&ws, Page::Vocab, Some("vocab")))
                            .child(self.group_for(&ws, 0, window))
                            .child(self.group_for(&ws, 1, window)),
                    ),
                )
                .surface(p.side)
                .flex_1(),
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
                                self.nav_for(&ws, page, Some(glyph))
                                    .flex_shrink_0()
                                    .max_w_full()
                                    .when(compact_footer, |d| {
                                        d.text_size(dp(13.5)).px(dp(8.)).gap(dp(4.))
                                    })
                            },
                        ),
                    ),
            )
    }

    fn sidebar_cache_key(&self, cx: &App) -> (u64, bool) {
        use std::hash::{DefaultHasher, Hash, Hasher};
        let mut h = DefaultHasher::new();
        self.page.hash(&mut h);
        self.groups[0].open.hash(&mut h);
        self.groups[1].open.hash(&mut h);
        self.lang.code.hash(&mut h);
        self.p.dark.hash(&mut h);
        self.p.scrollbar_visibility.hash(&mut h);
        self.p.fonts.ui.hash(&mut h);
        self.scale.hash(&mut h);
        self.unread_notifications.hash(&mut h);
        self.notification_inbox_open(cx).hash(&mut h);
        let animating = self.groups[0].pose().3 || self.groups[1].pose().3;
        (h.finish(), animating)
    }

    fn page_body_cache_key(&self, guide: bool) -> u64 {
        use std::hash::{DefaultHasher, Hash, Hasher};
        let mut h = DefaultHasher::new();
        self.self_rev.hash(&mut h);
        self.page.hash(&mut h);
        guide.hash(&mut h);
        self.lang.code.hash(&mut h);
        self.p.dark.hash(&mut h);
        self.p.scrollbar_visibility.hash(&mut h);
        self.p.fonts.ui.hash(&mut h);
        self.p.fonts.code.hash(&mut h);
        self.p.fonts.body.hash(&mut h);
        self.scale.hash(&mut h);
        self.size.width.to_bits().hash(&mut h);
        self.size.height.to_bits().hash(&mut h);
        h.finish()
    }

    fn render_page_body(&mut self, window: &mut Window, cx: &mut Context<Self>) -> AnyElement {
        let guide = self.guide_open();
        match self.page {
            Page::Vocab => self.vocabulary_page(window, cx).into_any_element(),
            Page::Corrections => self.corrections_page(window, cx).into_any_element(),
            Page::Translation => self.translation_page(window, cx).into_any_element(),
            Page::Usage => self.usage_page(cx).into_any_element(),
            Page::Marketplace => self.marketplace(window, cx).into_any_element(),
            Page::Styles => self.styles_page(window, cx).into_any_element(),
            Page::Rules => self.routing_page(window, cx).into_any_element(),
            Page::Settings if !guide => self.settings_page(window, cx).into_any_element(),
            Page::Settings | Page::Guide => self.guide_with_setup(window, cx).into_any_element(),
            Page::Overview | Page::History | Page::QuickNote => div().into_any_element(),
        }
    }

    fn apply_theme(&mut self, window: &mut Window, cx: &mut App) {
        if self.last_app_appearance != Some(self.prefs.theme_mode) {
            self.last_app_appearance = Some(self.prefs.theme_mode);
            crate::window_manager::set_app_appearance(self.prefs.theme_mode);
        }
        let dark = match self.prefs.theme_mode {
            Appearance::System => matches!(
                window.appearance(),
                WindowAppearance::Dark | WindowAppearance::VibrantDark
            ),
            Appearance::Dark => true,
            Appearance::Light => false,
        };
        let ratio = crate::window_manager::parse_ui_scale(&self.scale);
        let fonts = self.settings.appearance.fonts;
        let theme_key = (dark, fonts.ui, fonts.code, ratio.to_bits());
        if self.last_theme_state != Some(theme_key) {
            self.last_theme_state = Some(theme_key);
            self.p = Palette::new(dark);
            self.p.fonts = fonts;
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
            self.p.apply_input_theme(Theme::global_mut(cx));
            let rem = px(16. * ratio);
            let current = Theme::global(cx);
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
        } else {
            self.p.fonts = fonts;
        }
        self.p.scrollbar_visibility = self.settings.appearance.scrollbar_visibility();
        for (branch, open) in self
            .groups
            .iter_mut()
            .zip(self.settings.appearance.sidebar_groups())
        {
            branch.set(open);
        }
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
        #[cfg(not(target_os = "linux"))]
        self.offer_update(window, cx);
        if std::mem::take(&mut self.ui.refocus) {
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
            Page::Overview => self.overview_page(window, cx).into_any_element(),
            Page::History | Page::QuickNote => self.history_page(window, cx).into_any_element(),
            _ => {
                let key = self.page_body_cache_key(guide);
                if key != self.page_body_key || crate::access::is_active() {
                    self.page_body_key = key;
                    window.mark_view_dirty_now(self.page_body_view.entity_id());
                }
                let mut body_style = StyleRefinement::default();
                body_style.size.width = Some(relative(1.).into());
                body_style.size.height = Some(relative(1.).into());
                AnyView::from(self.page_body_view.clone())
                    .cached(body_style)
                    .into_any_element()
            }
        };
        let sidebar: AnyElement = if guide {
            div().into_any_element()
        } else if settings {
            self.settings_sidebar(window, cx).into_any_element()
        } else {
            let (key, animating) = self.sidebar_cache_key(cx);
            if key != self.sidebar_key || animating || crate::access::is_active() {
                self.sidebar_key = key;
                window.mark_view_dirty_now(self.sidebar_view.entity_id());
            }
            let mut style = StyleRefinement::default();
            style.size.width = Some(dp(SIDEBAR_WIDTH_DP).into());
            style.size.height = Some(relative(1.).into());
            style.flex_shrink = Some(0.);
            AnyView::from(self.sidebar_view.clone())
                .cached(style)
                .into_any_element()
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
                    .pl(dp(if guide {
                        0.
                    } else if settings {
                        28.
                    } else {
                        24.
                    }))
                    .when(
                        !guide
                            && !matches!(
                                self.page,
                                Page::Settings | Page::Usage | Page::Styles | Page::Vocab
                            ),
                        |d| d.pr(dp(24.)),
                    )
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
        let tuning = self.tuning_layer(window, cx);
        let scope = (
            self.page,
            self.changed,
            self.modal_id(),
            self.has_dialog(),
            self.has_preview(cx),
        );
        crate::hover::sync_palette(p, window, cx);
        let in_history = self.page == Page::History;
        let overlay_key = OverlayKey {
            dark: p.dark,
            ui: p.fonts.ui,
            numbers: p.fonts.numbers,
            language: self.lang.code,
            settings,
            history: in_history,
            scrollbars: p.scrollbar_visibility,
        };
        if self.last_overlay_sync.as_ref() != Some(&overlay_key) {
            self.last_overlay_sync = Some(overlay_key);
            let close_label = self.t("common.close");
            let lang = self.lang;
            self.toasts_view.update(cx, |overlay, cx| {
                overlay.set_close_label(close_label);
                overlay.set_palette(p, cx);
            });
            self.notifications_view.update(cx, |overlay, cx| {
                overlay.set_in_settings(settings);
                overlay.set_in_history(in_history, cx);
                overlay.set_lang(lang, cx);
                overlay.set_palette(p, cx);
            });
        }
        crate::hover::sync_scope(scope, window, cx);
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
            .children(tuning);
        crate::access::root(
            shell,
            (self.page, self.changed, self.modal_id(), self.has_dialog()),
        )
    }
}

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Hash)]
pub(crate) enum CopyStatus {
    #[default]
    Idle,
    Copied,
    Failed,
}

type CopyCallback = Box<dyn FnOnce(&mut Workspace, bool, u64, &mut Context<Workspace>) + 'static>;

struct CopyRequest {
    text: String,
    feedback_key: Option<String>,
    toast_policy: CopyToast,
    on_complete: CopyCallback,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
struct CopyCompletion {
    seq: u64,
    succeeded: bool,
    toast_key: &'static str,
    tone: ToastTone,
}

impl CopyCompletion {
    fn from_result(seq: u64, ok: bool) -> Self {
        if ok {
            Self {
                seq,
                succeeded: true,
                toast_key: "common.copied",
                tone: ToastTone::Done,
            }
        } else {
            Self {
                seq,
                succeeded: false,
                toast_key: "insertFallbackCard.copyFailed",
                tone: ToastTone::Error,
            }
        }
    }
}

#[derive(Debug, PartialEq, Eq)]
struct CopyFinish<T> {
    completion: Option<CopyCompletion>,
    next: Option<(u64, T)>,
}

struct CopyTracker<T> {
    in_flight: Option<u64>,
    latest_seq: u64,
    pending: Option<(u64, T)>,
}

impl<T> Default for CopyTracker<T> {
    fn default() -> Self {
        Self {
            in_flight: None,
            latest_seq: 0,
            pending: None,
        }
    }
}

impl<T> CopyTracker<T> {
    fn submit(&mut self, payload: T) -> Option<(u64, T)> {
        self.latest_seq = self.latest_seq.wrapping_add(1).max(1);
        let seq = self.latest_seq;
        if self.in_flight.is_none() {
            self.in_flight = Some(seq);
            Some((seq, payload))
        } else {
            self.pending = Some((seq, payload));
            None
        }
    }

    fn finish(&mut self, seq: u64, ok: bool) -> CopyFinish<T> {
        if self.in_flight != Some(seq) {
            return CopyFinish {
                completion: None,
                next: None,
            };
        }
        self.in_flight = None;
        let completion = (seq == self.latest_seq).then(|| CopyCompletion::from_result(seq, ok));
        let next = self.pending.take().map(|(next_seq, payload)| {
            self.in_flight = Some(next_seq);
            (next_seq, payload)
        });
        CopyFinish { completion, next }
    }

    fn latest_seq(&self) -> u64 {
        self.latest_seq
    }

    fn should_clear_copied(&self, seq: u64) -> bool {
        self.latest_seq == seq
    }
}

async fn run_copy_blocking(
    text: String,
    copy: impl FnOnce(&str) -> anyhow::Result<()> + Send + 'static,
) -> anyhow::Result<()> {
    tokio::task::spawn_blocking(move || copy(&text))
        .await
        .map_err(anyhow::Error::from)?
}

fn should_refocus_after_inbox_close(
    was_open: bool,
    is_open: bool,
    has_dialog: bool,
    setup_open: bool,
) -> bool {
    was_open && !is_open && !has_dialog && !setup_open
}

#[cfg(test)]
mod tests {
    use super::{CopyCompletion, CopyFinish, CopyTracker, ToastTone, run_copy_blocking};
    use crate::locale::{LANGUAGES, Language};

    #[test]
    fn hollow_bell_is_quiet_until_unread_and_caps_only_the_visible_count() {
        use super::{Artwork, Palette, bell_colors, unread_badge_text};
        use gpui::AssetSource;
        let svg = Artwork.load("app/bell.svg").unwrap().unwrap();
        let svg = std::str::from_utf8(&svg).unwrap();
        assert!(svg.contains(r#"fill="none""#) && svg.contains("stroke="));
        assert_eq!(unread_badge_text(0), None);
        for count in 1..=9 {
            assert_eq!(unread_badge_text(count), Some(count.to_string()));
        }
        for count in [10usize, 40, 100, usize::MAX] {
            assert_eq!(unread_badge_text(count).as_deref(), Some("9+"));
        }
        for dark in [false, true] {
            let p = Palette::new(dark);
            assert_eq!(bell_colors(p, 0), (p.muted, None));
            assert_eq!(bell_colors(p, 1), (p.ink, Some(p.blue)));
            assert!(crate::widgets::contrast_ratio(p.bg, p.blue) >= 4.5);
        }
    }

    #[test]
    fn sidebar_bell_anchors_on_right_without_clipping_or_drag_bar_overlap() {
        use super::{
            MAIN_SIDEBAR_HEADER_GAP_DP, MAIN_SIDEBAR_HEADER_PL_DP, SIDEBAR_BELL_BADGE_MIN_W_DP,
            SIDEBAR_BELL_BADGE_PAD_X_DP, SIDEBAR_BELL_BADGE_RIGHT_DP, SIDEBAR_BELL_BADGE_TOP_DP,
            SIDEBAR_BELL_DP, SIDEBAR_BORDER_DP, SIDEBAR_HEADER_PR_DP, SIDEBAR_PAD_X_DP,
            SIDEBAR_WIDTH_DP, sidebar_bell_origin_dp, unread_badge_text,
        };

        let (mac_x, mac_y) = sidebar_bell_origin_dp(true);
        let (other_x, other_y) = sidebar_bell_origin_dp(false);
        assert_eq!((mac_x, mac_y), (181., 44.));
        assert_eq!((other_x, other_y), (181., 16.));

        let inner_right = SIDEBAR_WIDTH_DP - SIDEBAR_BORDER_DP;
        let bell_right = mac_x + SIDEBAR_BELL_DP;
        let badge_right = bell_right - SIDEBAR_BELL_BADGE_RIGHT_DP;
        assert_eq!(bell_right, 209.);
        assert_eq!(badge_right, 215.);
        assert!(badge_right < inner_right);
        assert!(bell_right + 3. < inner_right);

        // macOS drag_bar occupies [0, 27]dp; badge must stay cleanly below it.
        assert!(mac_y + SIDEBAR_BELL_BADGE_TOP_DP > 27.);
        assert!(mac_y - 3. > 27.);
        assert!(other_y + SIDEBAR_BELL_BADGE_TOP_DP >= 0.);
        assert!(other_y - 3. >= 0.);

        // Brand slot keeps OpenLess + BETA uncrowded and clear of multi-digit badges.
        let brand_left = SIDEBAR_PAD_X_DP + MAIN_SIDEBAR_HEADER_PL_DP;
        let brand_slot_w = SIDEBAR_WIDTH_DP
            - SIDEBAR_BORDER_DP
            - SIDEBAR_PAD_X_DP * 2.
            - MAIN_SIDEBAR_HEADER_PL_DP
            - SIDEBAR_HEADER_PR_DP
            - SIDEBAR_BELL_DP
            - MAIN_SIDEBAR_HEADER_GAP_DP;
        assert_eq!(brand_slot_w, 149.);
        let estimated_brand_right = brand_left + 118.;
        for count in [1usize, 12, 99, 100, 1234, 12345] {
            let digits = unread_badge_text(count).expect("badge text").len() as f32;
            let est_w = (digits * 7. + SIDEBAR_BELL_BADGE_PAD_X_DP * 2. + 2.)
                .max(SIDEBAR_BELL_BADGE_MIN_W_DP);
            let badge_left = badge_right - est_w;
            assert!(
                badge_left > estimated_brand_right,
                "badge for {count} overlapped estimated brand bounds"
            );
            assert!(badge_right < inner_right);
        }
    }

    #[test]
    fn deferred_platform_start_gates_on_guide_check_not_data_snapshot() {
        use super::can_start_deferred_platform;
        assert!(!can_start_deferred_platform(false, true, false));
        assert!(!can_start_deferred_platform(true, false, false));
        assert!(!can_start_deferred_platform(true, true, true));
        assert!(can_start_deferred_platform(true, true, false));
    }

    #[test]
    fn copy_toast_policy_suppresses_only_redundant_success_toast() {
        use super::{CopyToast, should_emit_copy_toast};
        assert!(should_emit_copy_toast(CopyToast::Always, true));
        assert!(should_emit_copy_toast(CopyToast::Always, false));
        assert!(!should_emit_copy_toast(CopyToast::ErrorOnly, true));
        assert!(should_emit_copy_toast(CopyToast::ErrorOnly, false));
        assert!(!should_emit_copy_toast(CopyToast::Never, true));
        assert!(!should_emit_copy_toast(CopyToast::Never, false));
    }

    #[test]
    fn midnight_and_late_recording_updates_coalesce_without_losing_other_changes() {
        use super::Refresh::*;
        assert!(matches!(History.merge(None), History));
        assert!(matches!(History.merge(Some(History)), History));
        assert!(matches!(Styles.merge(Some(History)), All));
        assert!(matches!(History.merge(Some(Styles)), All));
        assert!(matches!(History.merge(Some(All)), All));
    }

    #[test]
    fn copy_tracker_serializes_retains_latest_and_blocks_stale_callbacks() {
        let mut tracker = CopyTracker::<&'static str>::default();
        assert_eq!(tracker.submit("A"), Some((1, "A")));
        assert_eq!(tracker.submit("B"), None);
        assert_eq!(tracker.submit("C"), None);
        assert_eq!(tracker.latest_seq(), 3);
        assert!(!tracker.should_clear_copied(1));
        assert!(!tracker.should_clear_copied(2));
        assert!(tracker.should_clear_copied(3));

        // Bogus/out-of-order completion is ignored without releasing in_flight.
        assert_eq!(
            tracker.finish(99, true),
            CopyFinish {
                completion: None,
                next: None,
            }
        );
        // Stale A failure cannot emit feedback or clobber latest C; it dispatches C immediately.
        assert_eq!(
            tracker.finish(1, false),
            CopyFinish {
                completion: None,
                next: Some((3, "C")),
            }
        );
        // Latest C failure IS emitted and unlocks the queue for recovery.
        assert_eq!(
            tracker.finish(3, false),
            CopyFinish {
                completion: Some(CopyCompletion {
                    seq: 3,
                    succeeded: false,
                    toast_key: "insertFallbackCard.copyFailed",
                    tone: ToastTone::Error,
                }),
                next: None,
            }
        );
        // Subsequent copy succeeds cleanly.
        assert_eq!(tracker.submit("D"), Some((4, "D")));
        assert!(!tracker.should_clear_copied(3));
        assert!(tracker.should_clear_copied(4));
        assert_eq!(
            tracker.finish(4, true),
            CopyFinish {
                completion: Some(CopyCompletion {
                    seq: 4,
                    succeeded: true,
                    toast_key: "common.copied",
                    tone: ToastTone::Done,
                }),
                next: None,
            }
        );
    }

    #[test]
    fn copy_tracker_stale_success_does_not_override_newer_failure() {
        let mut tracker = CopyTracker::<&'static str>::default();
        assert_eq!(tracker.submit("first"), Some((1, "first")));
        assert_eq!(tracker.submit("latest"), None);
        assert_eq!(
            tracker.finish(1, true),
            CopyFinish {
                completion: None,
                next: Some((2, "latest")),
            }
        );
        assert_eq!(
            tracker.finish(2, false),
            CopyFinish {
                completion: Some(CopyCompletion {
                    seq: 2,
                    succeeded: false,
                    toast_key: "insertFallbackCard.copyFailed",
                    tone: ToastTone::Error,
                }),
                next: None,
            }
        );
    }

    #[test]
    fn copy_feedback_keys_exist_in_all_locales_without_placeholders() {
        for &(code, _) in LANGUAGES {
            let lang = Language::new(code);
            let ok = lang
                .find("common.copied")
                .unwrap_or_else(|| panic!("missing common.copied for {code}"));
            let err = lang
                .find("insertFallbackCard.copyFailed")
                .unwrap_or_else(|| panic!("missing insertFallbackCard.copyFailed for {code}"));
            assert!(!ok.trim().is_empty(), "empty common.copied for {code}");
            assert!(
                !err.trim().is_empty(),
                "empty insertFallbackCard.copyFailed for {code}"
            );
            assert!(!ok.contains("{{"), "placeholder in common.copied for {code}");
            assert!(
                !err.contains("{{"),
                "placeholder in insertFallbackCard.copyFailed for {code}"
            );
            assert_ne!(ok, err, "identical copy messages for {code}");
        }
    }

    #[test]
    fn run_copy_blocking_executes_off_thread_and_hides_diagnostics_and_content() {
        let rt = tokio::runtime::Builder::new_current_thread()
            .build()
            .expect("current-thread runtime");
        let caller_thread = std::thread::current().id();
        let mut tracker = CopyTracker::<&'static str>::default();
        let lang = Language::new("en");

        let (ok_seq, ok_text) = tracker.submit("hello").expect("begin ok");
        let ok_res = rt.block_on(run_copy_blocking(ok_text.to_owned(), move |text| {
            assert_eq!(text, "hello");
            assert_ne!(std::thread::current().id(), caller_thread);
            Ok(())
        }));
        let ok_done = tracker
            .finish(ok_seq, ok_res.is_ok())
            .completion
            .expect("ok completion");
        assert!(ok_done.succeeded);
        assert_eq!(ok_done.tone, ToastTone::Done);
        assert_eq!(ok_done.toast_key, "common.copied");

        let (err_seq, secret) = tracker
            .submit("private-dictation-secret")
            .expect("begin err");
        let err_res = rt.block_on(run_copy_blocking(secret.to_owned(), move |text| {
            assert_eq!(text, secret);
            assert_ne!(std::thread::current().id(), caller_thread);
            Err(anyhow::anyhow!("wl-copy diagnostic: {secret}"))
        }));
        let err_done = tracker
            .finish(err_seq, err_res.is_ok())
            .completion
            .expect("err completion");
        assert!(!err_done.succeeded);
        assert_eq!(err_done.tone, ToastTone::Error);
        let toast = lang.t(err_done.toast_key);
        assert!(!toast.contains(secret));
        assert!(!toast.contains("wl-copy"));

        let (panic_seq, panic_text) = tracker.submit("boom").expect("begin panic");
        let panic_res = rt.block_on(run_copy_blocking(panic_text.to_owned(), |_| {
            panic!("simulated clipboard backend panic");
        }));
        let panic_done = tracker
            .finish(panic_seq, panic_res.is_ok())
            .completion
            .expect("panic completion");
        assert!(!panic_done.succeeded);
        assert_eq!(tracker.submit("recovered").map(|(seq, _)| seq), Some(panic_seq + 1));
    }

    #[test]
    fn cross_page_search_keys_and_history_selection_stay_isolated() {
        use super::Page;
        use crate::actions::search_key_for_page;
        let history_key = search_key_for_page(Page::History);
        let notes_key = search_key_for_page(Page::QuickNote);
        let vocab_key = search_key_for_page(Page::Vocab);
        assert_ne!(history_key, notes_key);
        assert_ne!(history_key, vocab_key);
        assert_ne!(notes_key, vocab_key);
        assert_ne!(history_key, "search");
        assert_eq!(search_key_for_page(Page::Settings), "search");
        assert_eq!(search_key_for_page(Page::Marketplace), "search");
        assert_eq!(search_key_for_page(Page::Translation), "search");

        let mut history = crate::history::History::default();
        history.save_selected_for(Page::History, Some("h-1".into()));
        history.save_selected_for(Page::QuickNote, Some("n-1".into()));
        assert_eq!(
            history.restored_selected_for(Page::History),
            Some("h-1".into())
        );
        assert_eq!(
            history.restored_selected_for(Page::QuickNote),
            Some("n-1".into())
        );
        history.clear_saved_state();
        assert_eq!(history.restored_selected_for(Page::History), None);
        assert_eq!(history.restored_selected_for(Page::QuickNote), None);
    }

    #[test]
    fn closing_inbox_refocuses_only_without_active_dialog_or_setup() {
        use super::should_refocus_after_inbox_close;
        assert!(should_refocus_after_inbox_close(true, false, false, false));
        assert!(!should_refocus_after_inbox_close(false, false, false, false));
        assert!(!should_refocus_after_inbox_close(true, true, false, false));
        assert!(!should_refocus_after_inbox_close(true, false, true, false));
        assert!(!should_refocus_after_inbox_close(true, false, false, true));
    }
}
