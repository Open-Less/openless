mod accounts;
mod actions;
mod ask;
#[cfg(not(target_os = "linux"))]
mod capsule;
#[cfg(not(target_os = "linux"))]
mod floating_cards;
mod channel;
mod components;
mod controls;
mod dashboard;
mod guide;
mod history;
mod sync;
mod theme;
mod vocabulary;
mod updates;
pub(crate) use sync::SyncEvent;
mod import;
mod languages;
mod marketplace;
mod pages;
mod providers;
mod report;
mod secondary;
mod settings;

use crate::{
    Message,
    locale::Catalog,
    preferences::UiPreferences,
    service::{Data, Page},
};
use async_channel::{Receiver, Sender};
#[cfg(not(target_os = "linux"))]
use capsule::Capsule;
use chrono::{Local, NaiveDate};
use controls::Dialog;
use gpui::{
    AnimationExt, AppContext, ClipboardItem, Context, Entity, FocusHandle, IntoElement,
    KeyDownEvent, Render, Subscription, Window, WindowAppearance, div, prelude::*, px,
};
#[cfg(target_os = "macos")]
use gpui_component::InteractiveElementExt;
use gpui_component::{
    Theme, ThemeMode,
    input::{InputEvent, InputState},
};
use openless_core::{
    BackendEventKind, DictationOutputTarget, DictationPhase, DictationStartOptions, HostAction,
    LocalAsrRuntime, LocalAsrRuntimeKind, OpenLessBackend,
};
use std::{
    collections::{HashMap, HashSet},
    future::Future,
    sync::Arc,
};
use theme::Palette;

#[derive(Clone, Copy, PartialEq, Eq)]
struct OverviewKey {
    history: u64,
    preferences: u64,
    credentials_epoch: u64,
    date: NaiveDate,
}

type ModelKey = (LocalAsrRuntime, String);

fn model_key(runtime: LocalAsrRuntimeKind, id: &str) -> ModelKey {
    let runtime = match runtime {
        LocalAsrRuntimeKind::Foundry => LocalAsrRuntime::Foundry,
        LocalAsrRuntimeKind::SherpaOnnx => LocalAsrRuntime::SherpaOnnx,
        LocalAsrRuntimeKind::Generic => LocalAsrRuntime::Generic,
    };
    (runtime, id.to_owned())
}

struct ShortcutCapture {
    #[cfg(target_os = "linux")]
    owner: uuid::Uuid,
    #[cfg(target_os = "linux")]
    _guard: crate::linux::ShortcutCapture,
    #[cfg(not(target_os = "linux"))]
    _guard: openless_gpui_native::ShortcutCapture,
    _blur: gpui::Subscription,
    ready: bool,
    candidate: Option<gpui::Keystroke>,
    released: bool,
    saving: Option<u64>,
}

enum TrayEdit {
    Microphone(String),
    ActivateStyle(String),
    PreviousStyle,
}

pub struct Desktop {
    #[cfg(target_os = "linux")]
    pub(crate) pending_startup_minimize: Option<Arc<std::sync::atomic::AtomicBool>>,
    #[cfg(target_os = "linux")]
    pub(crate) shortcut_portal: Option<Arc<openless_linux_host::GlobalShortcuts>>,
    #[cfg(target_os = "macos")]
    startup_activate_pending: bool,
    #[cfg(target_os = "macos")]
    hotkey_retry: Option<gpui::Task<()>>,
    #[cfg(not(target_os = "linux"))]
    hotkeys: Option<openless_gpui_native::Hotkeys>,
    backend: Arc<OpenLessBackend>,
    sender: Sender<Message>,
    settings: UiPreferences,
    catalog: Catalog,
    colors: Palette,
    focus: FocusHandle,
    page: Page,
    section: &'static str,
    detail: Option<&'static str>,
    binding_shortcut: bool,
    shortcut_capture: Option<ShortcutCapture>,
    return_page: Page,
    data: Arc<Data>,
    overview_cache: Option<(OverviewKey, Arc<Data>)>,
    overview_request: Option<OverviewKey>,
    credentials_epoch: u64,
    reload_batch: Option<bool>,
    loaded_once: bool,
    load_task: Option<tokio::task::JoinHandle<()>>,
    request: u64,
    operation: u64,
    clear_on_success: Option<(Page, String, String)>,
    updates: updates::Checks,
    loading: bool,
    pending: bool,
    deferred_tray: std::collections::VecDeque<TrayEdit>,
    notice: Option<String>,
    notice_error: bool,
    notice_timer: Option<gpui::Task<()>>,
    toast_seq: u64,
    dialog_seq: u64,
    pending_toast: Option<String>,
    input: Entity<InputState>,
    secondary: Entity<InputState>,
    _input_events: Subscription,
    _secondary_events: Subscription,
    dialog: Option<Dialog>,
    dialog_field: Option<Entity<InputState>>,
    dialog_events: Option<Subscription>,
    accounts: accounts::Accounts,
    channel: Option<channel::Editor>,
    sync: sync::SyncUi,
    ask: Option<ask::Conversation>,
    ask_panel: Option<gpui::WindowHandle<gpui_component::Root>>,
    detached: bool,
    dialog_focus: Option<FocusHandle>,
    dialog_result: Option<tokio::sync::oneshot::Sender<bool>>,
    selected: Option<String>,
    player: Option<history::Playback>,
    preview: Option<(String, String)>,
    shortcut_target: Option<String>,
    settings_ui: settings::Workspace,
    usage_days: i64,
    usage_tab: usize,
    style_selection: bool,
    market: marketplace::Workspace,
    style_editor: Option<secondary::StyleEditor>,
    records: history::Records,
    vocab: vocabulary::Workspace,
    search_open: bool,
    copied_row: Option<String>,
    expanded_style: bool,
    expanded_tools: bool,
    period: usize,
    metric: usize,
    show_apps: bool,
    model_ops: HashSet<ModelKey>,
    downloads: HashMap<ModelKey, openless_core::LocalAsrDownloadProgress>,
    tested_model: Option<Box<openless_core::LocalAsrTestResult>>,
    switch_gen: HashMap<gpui::SharedString, (u64, bool, std::time::Instant)>,
    page_scroll: gpui::ScrollHandle,
    nav_scroll: gpui::ScrollHandle,
    settings_nav_scroll: gpui::ScrollHandle,
    dialog_scroll: gpui::ScrollHandle,
    #[cfg(not(target_os = "linux"))]
    capsules: Vec<gpui::WindowHandle<Capsule>>,
    #[cfg(not(target_os = "linux"))]
    fallback_card: Option<gpui::WindowHandle<floating_cards::InsertFallbackPanel>>,
    #[cfg(not(target_os = "linux"))]
    vocab_card: Option<gpui::WindowHandle<floating_cards::VocabSuggestionPanel>>,
    #[cfg(not(target_os = "linux"))]
    selection_notice: Option<gpui::WindowHandle<floating_cards::SelectionNoticePanel>>,
    #[cfg(not(target_os = "linux"))]
    transcript: openless_core::TranscriptAccumulator,
    selection_request: u64,
    session: Option<openless_core::SessionId>,
}

impl Desktop {
    pub fn new(
        backend: Arc<OpenLessBackend>,
        settings: UiPreferences,
        sender: Sender<Message>,
        receiver: Receiver<Message>,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> Self {
        let catalog = Catalog::new(&settings.locale);
        crate::platform_voice_edit::listen(
            backend.clone(),
            sender.clone(),
            settings.locale.clone(),
            window.window_handle(),
            cx,
        );
        let focus = cx.focus_handle();
        cx.observe_window_appearance(window, |view, window, cx| {
            if view.settings.theme == "system" {
                view.apply_theme(window, cx);
            }
        })
        .detach();
        cx.observe_window_bounds(window, |view, window, cx| {
            view.settings_ui.viewport = window.viewport_size();
            if view.page == Page::Guide {
                cx.notify();
            }
        })
        .detach();
        cx.observe_window_activation(window, |view, window, cx| {
            if !window.is_window_active() {
                #[cfg(target_os = "macos")]
                {
                    view.startup_activate_pending = false;
                }
                if view.binding_shortcut {
                    view.cancel_capture(cx);
                }
                return;
            }
            #[cfg(not(target_os = "linux"))]
            view.ensure_shortcuts(cx);
            if view.page == Page::Guide
                || (view.page == Page::Settings && view.section == "privacy")
            {
                view.reload(cx);
            }
        })
        .detach();
        window.focus(&focus);
        let input = cx.new(|cx| InputState::new(window, cx));
        let secondary = cx.new(|cx| InputState::new(window, cx));
        let input_events = cx.subscribe_in(&input, window, |view, _, event, window, cx| {
            if view.dialog.is_some() {
                return;
            }
            match event {
                InputEvent::PressEnter { secondary: false }
                    if matches!(
                        view.page,
                        Page::Settings | Page::Services | Page::Models | Page::Sync
                    ) =>
                {
                    view.open_search_result(window, cx);
                }
                InputEvent::PressEnter { secondary: false } if view.page == Page::Guide => {
                    view.guide_next(window, cx)
                }
                InputEvent::PressEnter { secondary: false } => view.submit(window, cx),
                InputEvent::Focus | InputEvent::Blur => cx.notify(),
                InputEvent::Change => {
                    if view.page == Page::Marketplace {
                        view.market_query_changed(cx);
                    }
                    if matches!(view.page, Page::History | Page::QuickNote) {
                        view.records.reset_search();
                        view.selected = None;
                    } else if view.page == Page::Vocabulary || view.page == Page::Corrections {
                        view.vocab.reset_search();
                    }
                    cx.notify();
                }
                _ => {}
            }
        });
        let secondary_events = cx.subscribe_in(&secondary, window, |view, _, event, window, cx| {
            if view.dialog.is_some() {
                return;
            }
            match event {
                InputEvent::Focus | InputEvent::Blur => cx.notify(),
                InputEvent::PressEnter { secondary: false } => view.submit(window, cx),
                _ => {}
            }
        });
        cx.spawn_in(window, async move |view, cx| {
            while let Ok(message) = receiver.recv().await {
                if view
                    .update_in(cx, |view, window, cx| {
                        // Bound the drain even when audio events keep arriving. Apply all
                        // mutations in order, then read the final destination just once.
                        view.reload_batch = Some(false);
                        view.receive(message, window, cx);
                        for _ in 1..128 {
                            let Ok(message) = receiver.try_recv() else {
                                break;
                            };
                            view.receive(message, window, cx);
                        }
                        if view.reload_batch.take() == Some(true) {
                            view.load_page(cx);
                        }
                    })
                    .is_err()
                {
                    break;
                }
            }
        })
        .detach();
        let mut view = Self {
            #[cfg(target_os = "linux")]
            pending_startup_minimize: None,
            #[cfg(target_os = "linux")]
            shortcut_portal: None,
            #[cfg(target_os = "macos")]
            startup_activate_pending: false,
            #[cfg(target_os = "macos")]
            hotkey_retry: None,
            #[cfg(not(target_os = "linux"))]
            hotkeys: None,
            backend,
            sender,
            settings,
            catalog,
            focus,
            input,
            secondary,
            _input_events: input_events,
            _secondary_events: secondary_events,
            colors: Palette::light(),
            page: Page::Overview,
            section: "general",
            detail: None,
            binding_shortcut: false,
            shortcut_capture: None,
            return_page: Page::Overview,
            data: Arc::default(),
            overview_cache: None,
            overview_request: None,
            credentials_epoch: 0,
            reload_batch: None,
            loaded_once: false,
            load_task: None,
            request: 0,
            operation: 0,
            clear_on_success: None,
            updates:updates::Checks::default(),
            loading: false,
            pending: false,
            deferred_tray: Default::default(),
            notice: None,
            notice_error: false,
            notice_timer: None,
            toast_seq: 0,
            dialog_seq: 0,
            pending_toast: None,
            dialog: None,
            dialog_field: None,
            dialog_events: None,
            accounts: accounts::Accounts::new(window, cx),
            channel: None,
            sync: sync::SyncUi::new(window, cx),
            ask: None,
            ask_panel: None,
            detached: false,
            dialog_focus: None,
            dialog_result: None,
            selected: None,
            player: None,
            preview: None,
            shortcut_target: None,
            settings_ui: settings::Workspace::new(window, cx),
            usage_days: 30,
            usage_tab: 0,
            style_selection: false,
            market: marketplace::Workspace::default(),
            style_editor: None,
            records: history::Records::default(),
            vocab: vocabulary::Workspace::default(),
            search_open: false,
            copied_row: None,
            expanded_tools: false,
            expanded_style: false,
            period: 7,
            metric: 0,
            show_apps: false,
            model_ops: HashSet::new(),
            downloads: HashMap::new(),
            tested_model: None,
            switch_gen: HashMap::new(),
            page_scroll: gpui::ScrollHandle::new(),
            nav_scroll: gpui::ScrollHandle::new(),
            settings_nav_scroll: gpui::ScrollHandle::new(),
            dialog_scroll: gpui::ScrollHandle::new(),
            #[cfg(not(target_os = "linux"))]
            capsules: Vec::new(),
            #[cfg(not(target_os = "linux"))]
            fallback_card: None,
            #[cfg(not(target_os = "linux"))]
            vocab_card: None,
            #[cfg(not(target_os = "linux"))]
            selection_notice: None,
            #[cfg(not(target_os = "linux"))]
            transcript: Default::default(),
            selection_request: 0,
            session: None,
        };
        view.apply_theme(window, cx);
        #[cfg(not(target_os = "linux"))]
        view.ensure_shortcuts(cx);
        if !view.settings.onboarding_completed {
            view.page = Page::Guide;
            view.setup_name(window, cx);
        }
        view.reload(cx);
        view.schedule_update_checks(cx);
        cx.on_release(|view, _| {
            if let Some(task) = view.load_task.take() {
                task.abort();
            }
        })
        .detach();
        view
    }

    #[cfg(target_os = "macos")]
    pub(crate) fn schedule_startup_activation(&mut self, window: &mut Window, cx: &Context<Self>) {
        self.startup_activate_pending = true;
        cx.on_next_frame(window, |view, window, cx| {
            if std::mem::take(&mut view.startup_activate_pending) {
                cx.activate(true);
                window.activate_window();
                window.refresh();
            }
        });
    }

    #[cfg(target_os = "macos")]
    fn schedule_hotkey_retry(&mut self, cx: &mut Context<Self>) {
        if self.hotkey_retry.is_some() || self.detached || self.hotkeys.is_some() {
            return;
        }
        self.hotkey_retry = Some(cx.spawn(async move |view, cx| {
            loop {
                gpui::Timer::after(std::time::Duration::from_secs(2)).await;
                if view.upgrade().is_none() {
                    return;
                }
                if !openless_gpui_native::accessibility_granted() {
                    continue;
                }
                let _ = view.update(cx, |view, cx| {
                    view.hotkey_retry = None;
                    view.ensure_shortcuts(cx);
                    if view.hotkeys.is_some() {
                        view.reload(cx);
                    }
                });
                return;
            }
        }));
    }

    #[cfg(not(target_os = "linux"))]
    fn ensure_shortcuts(&mut self, cx: &mut Context<Self>) {
        if self.detached || self.hotkeys.is_some() {
            return;
        }
        if self.binding_shortcut {
            #[cfg(target_os = "macos")]
            self.schedule_hotkey_retry(cx);
            return;
        }
        #[cfg(target_os = "macos")]
        if !openless_gpui_native::accessibility_granted() {
            self.schedule_hotkey_retry(cx);
            return;
        }
        #[cfg(not(target_os = "macos"))]
        let _ = cx;
        match openless_gpui_native::start_hotkeys(self.backend.clone()) {
            Ok(handle) => {
                self.hotkeys = Some(handle);
                #[cfg(target_os = "macos")]
                {
                    self.hotkey_retry = None;
                }
            }
            Err(error) => {
                eprintln!("OpenLess hotkey registration: {error}");
                #[cfg(target_os = "macos")]
                self.schedule_hotkey_retry(cx);
            }
        }
    }

    fn t(&self, key: &str) -> String {
        self.catalog.text(key)
    }

    fn apply_theme(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let dark = match self.settings.theme.as_str() {
            "dark" => true,
            "light" => false,
            _ => matches!(
                window.appearance(),
                WindowAppearance::Dark | WindowAppearance::VibrantDark
            ),
        };
        self.colors = if dark {
            Palette::dark()
        } else {
            Palette::light()
        };
        let mode = if dark {
            ThemeMode::Dark
        } else {
            ThemeMode::Light
        };
        Theme::change(mode, Some(window), cx);
        theme::sync_gpui_theme(self.colors, window, cx);
        #[cfg(not(target_os = "linux"))]
        self.set_capsule_theme(cx);
        #[cfg(target_os = "linux")]
        if !self.detached {
            crate::linux::set_capsule_dark(self.colors.is_dark);
        }
        cx.notify();
    }

    fn navigate(&mut self, page: Page, window: &mut Window, cx: &mut Context<Self>) {
        self.switch_page(page, window, cx);
        self.reload(cx);
    }

    fn switch_page(&mut self, page: Page, window: &mut Window, cx: &mut Context<Self>) {
        if page == Page::Ask && ask::AVAILABLE && self.ask.is_none() {
            self.ask = Some(ask::Conversation::new(&self.backend, self.sender.clone()));
        }
        if self.page != page {
            if self.dialog.is_some() {
                self.dismiss(window, cx);
            }
            if self.page == Page::Ask {
                if let Some(ask) = self.ask.as_mut() {
                    ask.cancel_voice(&self.backend);
                }
            }
            if self.page == Page::Services {
                self.accounts = accounts::Accounts::new(window, cx);
            }
            if self.page == Page::Marketplace {
                self.exit_market();
            }
            if self.page == Page::Sync {
                self.leave_sync(window, cx);
            }
            if !matches!(
                self.page,
                Page::Settings | Page::Services | Page::Models | Page::Sync
            ) {
                self.return_page = self.page;
            }
            self.records = history::Records::default();
            self.vocab = vocabulary::Workspace::default();
            self.switch_gen.clear();
            self.page_scroll.set_offset(gpui::point(px(0.), px(0.)));
            self.search_open = false;
            self.copied_row = None;
            self.cancel_capture(cx);
            self.settings_ui.reset();
            self.page = page;
            self.detail = None;
            self.section = match page {
                Page::Sync => "cloudServices",
                Page::Services | Page::Models => "services",
                _ => "general",
            };
            self.data = Arc::default();
            self.loaded_once = false;
            self.selected = None;
            self.player = None;
            self.preview = None;
            self.notice = None;
            self.clear_fields(window, cx);
            let hint = match page {
                Page::History | Page::QuickNote => self.t("history.searchPlaceholder").replace(
                    "{{shortcut}}",
                    if cfg!(target_os = "macos") {
                        "⌘K"
                    } else {
                        "Ctrl+K"
                    },
                ),
                Page::Corrections => self.t("vocab.corrections.patternPlaceholder"),
                Page::Vocabulary => self.t("vocab.searchPlaceholder"),
                Page::Ask => self.t("qa.composerPlaceholder"),
                Page::Translation => self.t("translation.searchLanguages"),
                Page::AppStyles => self.t("appStyles.searchApps"),
                Page::Marketplace => self.t("marketplace.searchPlaceholder"),
                Page::Settings | Page::Models | Page::Services | Page::Sync => {
                    self.t("modal.searchPlaceholder")
                }
                _ => String::new(),
            };
            self.input
                .update(cx, |state, cx| state.set_placeholder(hint, window, cx));
            if page == Page::Corrections {
                let hint = self.t("vocab.corrections.replacementPlaceholder");
                self.secondary
                    .update(cx, |state, cx| state.set_placeholder(hint, window, cx));
            }
            if page == Page::Guide {
                self.setup_name(window, cx);
            }
            window.focus(&self.focus);
            if page == Page::Settings {
                self.input.update(cx, |field, cx| field.focus(window, cx));
            }
            self.expanded_style |=
                matches!(page, Page::Styles | Page::AppStyles | Page::Marketplace);
            self.expanded_tools |= matches!(
                page,
                Page::Ask | Page::Corrections | Page::Translation | Page::QuickNote
            );
        }
    }

    fn clear_fields(&self, window: &mut Window, cx: &mut Context<Self>) {
        for field in [&self.input, &self.secondary] {
            if !field.read(cx).value().is_empty() {
                field.update(cx, |state, cx| state.set_value("", window, cx));
            }
        }
    }

    fn overview_key(&self) -> OverviewKey {
        let snapshot = self.backend.snapshot();
        OverviewKey {
            history: snapshot.history_revision,
            preferences: snapshot.preferences_revision,
            credentials_epoch: self.credentials_epoch,
            date: Local::now().date_naive(),
        }
    }

    fn invalidate_credentials(&mut self) {
        self.credentials_epoch = self.credentials_epoch.wrapping_add(1);
        self.overview_cache = None;
    }

    fn reload(&mut self, cx: &mut Context<Self>) {
        if self.reload_batch == Some(true) {
            return;
        }
        if let Some(previous) = self.load_task.take() {
            previous.abort();
        }
        self.request += 1;
        if let Some(dirty) = &mut self.reload_batch {
            *dirty = true;
            return;
        }
        self.load_page(cx);
    }

    fn load_page(&mut self, cx: &mut Context<Self>) {
        let request = self.request;
        let page = self.page;
        self.overview_request = None;
        if page == Page::Overview {
            let key = self.overview_key();
            if let Some((cached, data)) = &self.overview_cache
                && *cached == key
            {
                self.data = data.clone();
                self.loaded_once = true;
                self.loading = false;
                cx.notify();
                return;
            }
            self.overview_cache = None;
            self.overview_request = Some(key);
        }
        self.loading = true;
        let query = self.input.read(cx).value().trim().to_owned();
        let backend = self.backend.clone();
        let sender = self.sender.clone();
        let sort = self.market.sort;
        let settings_target = self.detail.unwrap_or(self.section);
        self.load_task = Some(tokio::spawn(async move {
            let data = Data::load(&backend, page, query, sort, settings_target).await;
            let _ = sender.send(Message::Loaded(request, data)).await;
        }));
        cx.notify();
    }

    fn perform<F>(&mut self, cx: &mut Context<Self>, task: F)
    where
        F: Future<Output = anyhow::Result<()>> + Send + 'static,
    {
        if self.pending {
            return;
        }
        self.pending = true;
        self.notice = None;
        self.operation += 1;
        let token = self.operation;
        let sender = self.sender.clone();
        tokio::spawn(async move {
            let _ = sender.send(Message::Finished(token, task.await)).await;
        });
        cx.notify();
    }

    fn tray_edit(&mut self, edit: TrayEdit, cx: &mut Context<Self>) {
        // perform() rejects concurrent edits. Preserve tray choices while a
        // previous edit is waiting for its completion message.
        if self.pending {
            self.deferred_tray.push_back(edit);
            return;
        }
        match edit {
            TrayEdit::Microphone(name) => {
                self.update_setting(cx, move |prefs| prefs.microphone_device_name = name);
            }
            TrayEdit::ActivateStyle(id) => {
                let backend = self.backend.clone();
                self.perform(cx, async move {
                    backend.activate_style_pack(&id)?;
                    Ok(())
                });
            }
            TrayEdit::PreviousStyle => {
                let backend = self.backend.clone();
                self.perform(cx, async move {
                    backend.activate_previous_style_pack()?;
                    Ok(())
                });
            }
        }
    }

    fn receive(&mut self, message: Message, window: &mut Window, cx: &mut Context<Self>) {
        match message {
            Message::RestartWithCopy => cx.restart(),
            Message::SuiteSaved(id) => self.suite_saved(id, window, cx),
            Message::StyleSaved(id) => {
                if self
                    .style_editor
                    .as_ref()
                    .is_some_and(|editor| editor.id() == id)
                {
                    self.style_editor = None;
                    window.focus(&self.focus);
                    self.notice = Some(self.t("style.pack.saveSuccess"));
                }
            }
            Message::AskChanged => {
                if self.page != Page::Ask {
                    return;
                }
            }
            Message::AskVoice(id, text) => {
                if self.page == Page::Ask
                    && self.ask.as_ref().is_some_and(|ask| ask.voice == Some(id))
                {
                    if let Some(ask) = self.ask.as_mut() {
                        ask.voice = None;
                    }
                    let mut draft = self.input.read(cx).value().to_string();
                    draft.push_str(&text);
                    self.input
                        .update(cx, |state, cx| state.set_value(draft, window, cx));
                }
            }
            Message::Sync(token, event) => self.receive_sync(token, *event, window, cx),
            Message::Loaded(request, result) if request == self.request => {
                self.loading = false;
                self.load_task = None;
                let overview = self.overview_request.take();
                // Never stamp an older read with the revisions (or date) at delivery.
                if overview.is_some_and(|key| key != self.overview_key()) {
                    self.reload(cx);
                    return;
                }
                match result {
                    Ok(data) => {
                        #[cfg(not(target_os = "linux"))]
                        if data.accessibility == Some(openless_core::PermissionState::Granted) {
                            self.ensure_shortcuts(cx);
                        }
                        if self.loaded_once && data.active_group != self.data.active_group {
                            if matches!(self.dialog, Some(Dialog::Dictionary(_))) && !self.pending {
                                self.dismiss(window, cx);
                            }
                            if self.dialog.is_none() {
                                self.vocab = vocabulary::Workspace::default();
                            }
                            self.clear_fields(window, cx);
                        }
                        self.loaded_once = true;
                        if let Some(player) = &self.player {
                            if !data.history.iter().any(|entry| entry.id == player.id) {
                                self.player = None;
                            }
                        }
                        if self.page == Page::Models
                            && data.experimental_models.iter().any(|m| {
                                matches!(m.phase,
                            openless_core::experimental_asr::ExperimentalAsrPhase::Preparing |
                            openless_core::experimental_asr::ExperimentalAsrPhase::Downloading |
                            openless_core::experimental_asr::ExperimentalAsrPhase::Removing)
                            })
                        {
                            cx.spawn(async move |view, cx| {
                                gpui::Timer::after(std::time::Duration::from_millis(400)).await;
                                let _ = view.update(cx, |view, cx| {
                                    if view.page == Page::Models && view.request == request {
                                        view.reload(cx);
                                    }
                                });
                            })
                            .detach();
                        }
                        self.vocab.reconcile(&data.words);
                        if self.page == Page::Services
                            && data
                                .account_status
                                .values()
                                .any(|status| status.state == "authorizing")
                        {
                            cx.spawn(async move |view, cx| {
                                gpui::Timer::after(std::time::Duration::from_secs(2)).await;
                                let _ = view.update(cx, |view, cx| {
                                    if view.page == Page::Services && view.request == request {
                                        view.reload(cx);
                                    }
                                });
                            })
                            .detach();
                        }
                        self.data = Arc::new(data);
                        if self.page == Page::Services {
                            self.sync_suite_inputs(window, cx);
                        }
                        if let Some(key) = overview {
                            self.overview_cache = Some((key, self.data.clone()));
                        }
                    }
                    Err(error) => self.show_toast(error.to_string(), true, cx),
                }
            }
            Message::Finished(token, result) if token == self.operation => {
                self.pending = false;
                if self
                    .shortcut_capture
                    .as_ref()
                    .is_some_and(|capture| capture.saving == Some(token))
                {
                    self.shortcut_capture = None;
                }
                self.settings_edit_finished(token, result.is_ok());
                self.finish_voice_setting(token, result.is_ok());
                match result {
                    Ok(()) => {
                        self.invalidate_credentials();
                        if let Some(toast) = self.pending_toast.take() {
                            self.show_toast(toast, false, cx);
                        } else {
                            self.notice = None;
                            self.notice_error = false;
                            self.notice_timer = None;
                        }
                        if let Some((page, input, secondary)) = self.clear_on_success.take() {
                            if page == self.page
                                && self.input.read(cx).value().as_ref() == input
                                && self.secondary.read(cx).value().as_ref() == secondary
                            {
                                self.clear_fields(window, cx);
                            }
                        }
                        if self.dialog.is_some() {
                            self.resolve_dialog(true, window, cx);
                        }
                        self.reload(cx);
                    }
                    Err(error) => {
                        self.switch_gen.clear();
                        self.clear_on_success = None;
                        self.pending_toast = None;
                        self.show_toast(error.to_string(), true, cx);
                    }
                }
                if let Some(next) = self.deferred_tray.pop_front() {
                    self.tray_edit(next, cx);
                }
            }
            Message::Loaded(..) | Message::Finished(..) => return,
            Message::ModelOpFinished(runtime, id, result) => {
                let key = (runtime, id);
                self.model_ops.remove(&key);
                self.downloads.remove(&key);
                self.invalidate_credentials();
                if let Err(error) = result {
                    self.show_toast(error.to_string(), true, cx);
                }
                if matches!(self.page, Page::Models | Page::Services) {
                    self.reload(cx);
                }
            }
            Message::ModelTest(result) => self.tested_model = Some(result),
            Message::Failure(error) => self.show_toast(error, true, cx),
            Message::PlaybackEnded(generation, result) => self.playback_ended(generation, result),
            Message::HistoryPreview(id, text) => {
                if matches!(self.page, Page::History | Page::QuickNote) {
                    self.selected = Some(id.clone());
                    self.preview = Some((id, text));
                    self.records.show_repolish();
                }
            }
            Message::Core(event) => match event.kind {
                BackendEventKind::DictationCompleted(result) => {
                    self.overview_cache = None;
                    #[cfg(not(target_os = "linux"))]
                    self.capsule_receipt(&result, cx);
                    #[cfg(target_os = "linux")]
                    let _ = result;
                    if matches!(self.page, Page::History | Page::QuickNote | Page::Overview) {
                        self.reload(cx);
                    }
                }
                BackendEventKind::DictationStateChanged(state) => {
                    let previous = self.session;
                    #[cfg(target_os = "linux")]
                    {
                        self.session = state.session_id;
                    }
                    #[cfg(not(target_os = "linux"))]
                    self.sync_capsule(state, window, cx);
                    if previous == self.session {
                        return;
                    }
                }
                #[cfg(not(target_os = "linux"))]
                BackendEventKind::DictationJobsChanged(_) => {
                    self.sync_background_jobs(cx);
                    return;
                }
                #[cfg(not(target_os = "linux"))]
                BackendEventKind::TranscriptDelta(delta) if self.session == event.session_id => {
                    if self.transcript.apply(&delta).is_ok() {
                        self.update_transcript(cx);
                    }
                    return;
                }
                BackendEventKind::HistoryChanged(_) => {
                    self.overview_cache = None;
                    if matches!(
                        self.page,
                        Page::History | Page::QuickNote | Page::Overview | Page::Usage
                    ) {
                        self.reload(cx);
                    }
                }
                BackendEventKind::VocabularyChanged(_) => {
                    self.overview_cache = None;
                    if matches!(
                        self.page,
                        Page::Vocabulary | Page::Corrections | Page::Overview
                    ) {
                        self.reload(cx);
                    }
                }
                BackendEventKind::VocabularySuggestionsChanged(suggestions) => {
                    #[cfg(not(target_os = "linux"))]
                    self.show_vocab_suggestions(suggestions, window, cx);
                    #[cfg(target_os = "linux")]
                    let _ = suggestions;
                    if matches!(self.page, Page::Vocabulary | Page::Corrections) {
                        self.reload(cx);
                    }
                }
                BackendEventKind::StylePacksChanged(_) => {
                    self.overview_cache = None;
                    if matches!(
                        self.page,
                        Page::Styles | Page::AppStyles | Page::Overview | Page::Settings
                    ) {
                        self.reload(cx);
                    }
                }
                BackendEventKind::CredentialsChanged(status) => {
                    self.invalidate_credentials();
                    if let Some(data) = Arc::get_mut(&mut self.data) {
                        data.credentials = Some(status);
                    }
                    if matches!(
                        self.page,
                        Page::Overview | Page::Models | Page::Services | Page::Guide
                    ) {
                        self.reload(cx);
                    }
                }
                BackendEventKind::LocalAsrEngineChanged(_) => {
                    self.invalidate_credentials();
                    if matches!(
                        self.page,
                        Page::Overview | Page::Models | Page::Services | Page::Guide
                    ) {
                        self.reload(cx);
                    }
                }
                BackendEventKind::QaState(_) if self.page == Page::Ask => self.reload(cx),
                BackendEventKind::LocalAsrPrepareProgress(progress) => {
                    use openless_core::events::{
                        LocalAsrDownloadPhase, LocalAsrDownloadProgress, LocalAsrPreparePhase,
                    };
                    match progress.phase {
                        LocalAsrPreparePhase::Runtime
                        | LocalAsrPreparePhase::Model
                        | LocalAsrPreparePhase::Load => {
                            let pct = progress.percent.unwrap_or(0.0).clamp(0.0, 100.0);
                            self.downloads.insert(
                                model_key(progress.runtime, &progress.model_alias),
                                LocalAsrDownloadProgress {
                                    runtime: progress.runtime,
                                    model_id: progress.model_alias,
                                    file: progress.label,
                                    file_index: 0,
                                    file_count: 1,
                                    bytes_downloaded: pct.round() as u64,
                                    bytes_total: 100,
                                    phase: LocalAsrDownloadPhase::Progress,
                                    error: None,
                                },
                            );
                            if self.page != Page::Models {
                                return;
                            }
                        }
                        LocalAsrPreparePhase::Finished | LocalAsrPreparePhase::Failed => {
                            self.downloads
                                .remove(&model_key(progress.runtime, &progress.model_alias));
                            self.invalidate_credentials();
                            if let Some(error) = progress.error {
                                self.notice = Some(error);
                            }
                            if matches!(self.page, Page::Models | Page::Overview | Page::Services) {
                                self.reload(cx);
                            }
                        }
                    }
                }
                BackendEventKind::LocalAsrDownloadProgress(progress) => {
                    use openless_core::LocalAsrDownloadPhase::*;
                    match progress.phase {
                        Started | Progress => {
                            self.downloads
                                .insert(model_key(progress.runtime, &progress.model_id), progress);
                            if self.page != Page::Models {
                                return;
                            }
                        }
                        Cancelled | Finished | Failed => {
                            self.downloads
                                .remove(&model_key(progress.runtime, &progress.model_id));
                            self.invalidate_credentials();
                            if let Some(error) = progress.error {
                                self.notice = Some(error);
                            }
                            if matches!(self.page, Page::Models | Page::Overview | Page::Services) {
                                self.reload(cx);
                            }
                        }
                    }
                }
                BackendEventKind::SelectionStateChanged(selection) => {
                    #[cfg(not(target_os = "linux"))]
                    self.sync_selection_notice(&selection, window, cx);
                    // Direct replacement passes through Preview too. Only the host request below
                    // is allowed to take focus for a user-confirmed replacement.
                    if selection.phase != openless_core::SelectionPhase::Preview {
                        self.selection_request = self.selection_request.wrapping_add(1);
                        if matches!(self.dialog, Some(Dialog::Selection(..))) && !self.pending {
                            self.resolve_dialog(false, window, cx);
                        }
                    }
                }
                BackendEventKind::PreferencesChanged(_) => {
                    self.overview_cache = None;
                    #[cfg(not(target_os = "linux"))]
                    self.reconcile_capsule(window, cx);
                    self.reload(cx);
                }
                BackendEventKind::CloudSyncRestoreCompleted(restored) => {
                    self.invalidate_credentials();
                    let status = self.backend.cloud_sync_e2ee_status();
                    if status.is_ok_and(|current| {
                        current.service_origin == restored.service_origin
                            && current.vault_id.as_ref() == Some(&restored.vault_id)
                            && current
                                .account
                                .as_ref()
                                .is_some_and(|a| a.github_id == restored.account_id)
                    }) {
                        self.preference(window, cx, |prefs| {
                            if let Some(locale) = restored.ui_preferences.get("locale") {
                                prefs.locale = locale.clone();
                            }
                            if let Some(scale) = restored.ui_preferences.get("fontScale") {
                                prefs.font_scale = scale.clone();
                            }
                        });
                    }
                    self.reload(cx);
                }
                BackendEventKind::RecordingControlRequested(req) => {
                    let backend = self.backend.clone();
                    let sender = self.sender.clone();
                    tokio::spawn(async move {
                        let result = match req.action {
                            openless_core::RecordingControlAction::Stop => backend
                                .stop_dictation_session(req.session_id)
                                .await
                                .map(|_| ()),
                            openless_core::RecordingControlAction::Cancel => {
                                backend.cancel_dictation(Some(req.session_id)).await
                            }
                        };
                        if let Err(error) = result {
                            let _ = sender.send(Message::Failure(error.to_string())).await;
                        }
                    });
                    return;
                }
                BackendEventKind::InsertFallback(payload) => {
                    #[cfg(not(target_os = "linux"))]
                    if let Some(text) = payload.copied_text.filter(|t| !t.trim().is_empty()) {
                        self.show_insert_fallback_card(text, window, cx);
                        return;
                    }
                    #[cfg(target_os = "linux")]
                    if payload.copied_text.is_some() {
                        let shortcut = "Ctrl+V";
                        self.show_toast(
                            self.t("history.copiedFallback")
                                .replace("{{shortcut}}", shortcut),
                            false,
                            cx,
                        );
                        return;
                    }
                    self.show_toast(payload.reason, true, cx);
                }
                BackendEventKind::Notification(n) => {
                    let is_err = matches!(
                        n.level,
                        openless_core::NotificationLevel::Error
                            | openless_core::NotificationLevel::Warning
                    );
                    self.show_toast(n.message, is_err, cx);
                }
                BackendEventKind::CloudSyncStateChanged(_) if self.page == Page::Sync => {
                    self.reload(cx)
                }
                BackendEventKind::CloudSyncConflictDetected(ev) if self.page == Page::Sync => {
                    self.set_conflict_review(ev.preview);
                    self.reload(cx);
                }
                _ => return,
            },
            Message::Host(HostAction::ShowSelectionPreview) => {
                self.selection_request = self.selection_request.wrapping_add(1);
                let request = self.selection_request;
                let service = self.backend.services().selection.clone();
                cx.spawn_in(window, async move |view, cx| {
                    let Ok(snapshot) = service.snapshot().await else {return};
                    if snapshot.phase != openless_core::SelectionPhase::Preview {return;}
                    let (Some(id), Some(text)) = (snapshot.session_id, snapshot.preview_text) else {return};
                    let _ = view.update_in(cx, |view, window, cx| {
                        if request != view.selection_request || matches!(view.dialog,Some(Dialog::Selection(current,_)) if current==id) {return;}
                        view.present(Dialog::Selection(id,text),window,cx);
                        if matches!(view.dialog,Some(Dialog::Selection(current,_)) if current==id) {
                            cx.activate(true);
                            window.activate_window();
                        }
                    });
                }).detach();
            }
            Message::Host(HostAction::HideSelectionPreview) => {
                self.selection_request = self.selection_request.wrapping_add(1);
                if matches!(self.dialog, Some(Dialog::Selection(..))) && !self.pending {
                    self.resolve_dialog(false, window, cx);
                }
            }
            Message::Host(HostAction::ShowMain | HostAction::FocusMain) => {
                #[cfg(target_os = "linux")]
                if let Some(pending) = self.pending_startup_minimize.take() {
                    pending.store(false, std::sync::atomic::Ordering::Release);
                }
                #[cfg(target_os = "macos")]
                {
                    self.startup_activate_pending = false;
                }
                cx.activate(true);
                window.activate_window();
            }
            #[cfg(not(target_os = "linux"))]
            Message::Settings => {
                cx.activate(true);
                window.activate_window();
                self.navigate(Page::Settings, window, cx);
            }
            Message::Host(HostAction::ShowQa) if ask::AVAILABLE => self.open_ask_panel(cx),
            Message::Host(HostAction::HideQa) => {
                if let Some(panel) = self.ask_panel.take() {
                    let _ = panel.update(cx, |_, window, _| window.remove_window());
                }
            }
            Message::Host(HostAction::OpenExternalUrl(url)) => cx.open_url(&url),
            Message::Host(HostAction::Notify(text)) => self.show_toast(text, true, cx),
            Message::Host(_) => return,
            Message::Microphone(name) => self.tray_edit(TrayEdit::Microphone(name), cx),
            Message::ActivateStyle(id) => self.tray_edit(TrayEdit::ActivateStyle(id), cx),
            Message::PreviousStyle => self.tray_edit(TrayEdit::PreviousStyle, cx),
            Message::Quit => cx.quit(),
            Message::Resync => {
                self.invalidate_credentials();
                #[cfg(not(target_os = "linux"))]
                self.reconcile_capsule(window, cx);
                self.reload(cx);
            }
        }
        cx.notify();
    }

    fn record(&self, quick_note: bool) {
        let backend = self.backend.clone();
        let sender = self.sender.clone();
        let state = backend.snapshot().dictation;
        tokio::spawn(async move {
            let result = match (state.phase, state.session_id) {
                (DictationPhase::Recording, Some(id)) => {
                    backend.stop_dictation_session(id).await.map(|_| ())
                }
                (
                    DictationPhase::Idle
                    | DictationPhase::Cancelled
                    | DictationPhase::Completed
                    | DictationPhase::Failed,
                    _,
                ) => {
                    let options = DictationStartOptions {
                        output_target: if quick_note {
                            DictationOutputTarget::QuickNote
                        } else {
                            DictationOutputTarget::ForegroundApp
                        },
                        insert_text: false,
                        ..Default::default()
                    };
                    backend
                        .start_dictation_with_options(options)
                        .await
                        .map(|_| ())
                }
                _ => return,
            };
            if let Err(error) = result {
                let _ = sender.send(Message::Failure(error.to_string())).await;
            }
        });
    }

    pub(super) fn show_toast(&mut self, text: String, is_error: bool, cx: &mut Context<Self>) {
        self.toast_seq = self.toast_seq.wrapping_add(1);
        self.notice = Some(text);
        self.notice_error = is_error;
        let ttl = if is_error {
            std::time::Duration::from_millis(5500)
        } else {
            std::time::Duration::from_millis(3200)
        };
        self.notice_timer = Some(cx.spawn(async move |view, cx| {
            gpui::Timer::after(ttl).await;
            let _ = view.update(cx, |view, cx| {
                view.notice = None;
                view.notice_error = false;
                view.notice_timer = None;
                cx.notify();
            });
        }));
        cx.notify();
    }

    fn copy(&mut self, text: String, cx: &mut Context<Self>) {
        cx.write_to_clipboard(ClipboardItem::new_string(text));
        self.show_toast(self.t("common.copied"), false, cx);
    }

    fn key(&mut self, event: &KeyDownEvent, window: &mut Window, cx: &mut Context<Self>) {
        let key = &event.keystroke;
        let command = if cfg!(target_os = "macos") {
            key.modifiers.platform
        } else {
            key.modifiers.control
        };
        match key.key.as_str() {
            "escape" if self.dialog.is_some() => self.dismiss(window, cx),
            "enter" if command && self.dialog.is_some() => self.confirm(window, cx),
            _ if self.dialog.is_some() => return,
            "s" if command && self.page == Page::Styles && self.style_editor.is_some() => {
                self.save_pack(cx)
            }
            "escape" if self.page == Page::Styles && self.style_editor.is_some() => {
                self.style_editor = None;
                cx.notify();
            }
            "escape" if self.detached => window.remove_window(),
            _ if self.detached => return,
            "escape" if self.page == Page::Guide => self.explore_first(window, cx),
            "enter" if self.page == Page::Guide && self.focus.is_focused(window) => {
                self.guide_next(window, cx)
            }
            "s" | "enter"
                if command && self.page == Page::Settings && self.settings_ui.editing() =>
            {
                self.save_settings_editor(cx)
            }
            "escape" if self.page == Page::Settings && self.close_settings_editor() => cx.notify(),
            "escape" if self.page == Page::Settings && self.settings_ui.dsp => {
                self.settings_ui.dsp = false;
                cx.notify();
            }
            "escape" if self.page == Page::Settings && self.detail.is_some() => {
                self.detail = None;
                cx.notify();
            }
            "escape"
                if matches!(
                    self.page,
                    Page::Settings | Page::Services | Page::Models | Page::Sync
                ) =>
            {
                self.navigate(self.return_page, window, cx);
            }
            "escape" if self.records.close_layer() || self.vocab.close_layer() => cx.notify(),
            "escape" if self.selected.is_some() => {
                self.selected = None;
                cx.notify();
            }
            "," if command && self.dialog.is_none() => self.navigate(Page::Settings, window, cx),
            "r" if command => {
                self.invalidate_credentials();
                self.reload(cx);
            }
            "k" | "f"
                if command
                    && matches!(
                        self.page,
                        Page::Settings | Page::Services | Page::Models | Page::Sync
                    ) =>
            {
                self.input.update(cx, |input, cx| input.focus(window, cx));
            }
            "k" if command && self.dialog.is_none() => {
                if !matches!(
                    self.page,
                    Page::History
                        | Page::QuickNote
                        | Page::Vocabulary
                        | Page::Marketplace
                        | Page::Translation
                        | Page::AppStyles
                ) {
                    self.navigate(Page::History, window, cx);
                }
                if self.page == Page::Vocabulary {
                    self.search_open = true;
                }
                self.input.update(cx, |input, cx| input.focus(window, cx));
            }
            _ => return,
        }
        cx.stop_propagation();
    }
}

impl Desktop {
    fn scale(&self) -> f32 {
        match self.settings.font_scale.as_str() {
            "small" => 0.9,
            "medium" => 1.,
            _ => 1.1,
        }
    }
}

impl Render for Desktop {
    fn render(&mut self, window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let palette = self.colors;
        let scale = self.scale();
        let mac = cfg!(target_os = "macos");
        let settings = matches!(
            self.page,
            Page::Settings | Page::Services | Page::Models | Page::Sync
        );
        let overview = self.page == Page::Overview;
        let mut root = div()
            .size_full()
            .relative()
            .flex()
            .overflow_hidden()
            .track_focus(&self.focus)
            .capture_key_down(cx.listener(|view, event, window, cx| {
                #[cfg(target_os = "macos")]
                {
                    view.startup_activate_pending = false;
                }
                view.shortcut_key_down(event, window, cx);
            }))
            .capture_key_up(cx.listener(Self::shortcut_key_up))
            .on_key_down(cx.listener(Self::key))
            .text_size(px(15.5 * scale))
            .when_some(self.font_family("ui"), |root, family| {
                root.font_family(family)
            })
            .text_color(palette.ink)
            .bg(palette.surface);
        #[cfg(target_os = "macos")]
        if self.startup_activate_pending {
            root = root.capture_any_mouse_down(cx.listener(|view, _, _, _| {
                view.startup_activate_pending = false;
            }));
        }
        if self.page == Page::Guide {
            root = root.child(self.guide(cx));
        } else {
            let (top, horizontal, gap) = if settings {
                (if mac { 44. } else { 22. }, 28., 14.)
            } else if self.detached {
                (14., 16., 10.)
            } else {
                (
                    if mac { 38. } else { 20. },
                    24.,
                    if overview { 10. } else { 16. },
                )
            };
            let header = if self.detached {
                self.row().child(self.t("qa.title"))
            } else if settings {
                self.settings_header(cx)
            } else {
                self.header(cx)
            };
            if !self.detached {
                root = root.child(if settings {
                    self.settings_sidebar(cx)
                } else {
                    self.sidebar(window, cx)
                });
            }
            let body = self.body(window, cx);
            let page_anim_id = gpui::ElementId::Name(gpui::SharedString::from(format!(
                "page-in:{:?}:{}:{:?}",
                self.page, self.section, self.detail
            )));
            let page_body = div()
                .flex_1()
                .min_h_0()
                .flex()
                .flex_col()
                .child(body)
                .with_animation(
                    page_anim_id,
                    gpui::Animation::new(std::time::Duration::from_millis(95))
                        .with_easing(gpui::ease_out_quint()),
                    move |el, t| {
                        el.opacity(0.65 + 0.35 * t)
                            .relative()
                            .top(px((1.0 - t) * 4.0 * scale))
                    },
                );
            let page = div()
                .flex_1()
                .min_w_0()
                .h_full()
                .flex()
                .flex_col()
                .pt(px(top * scale))
                .px(px(horizontal * scale))
                .gap(px(gap * scale))
                .child(header.flex_shrink_0())
                .child(page_body);
            root = root.child(page);
        }
        if mac && !self.detached {
            #[cfg(target_os = "macos")]
            {
                root = root.child(
                    div()
                        .id("window-drag")
                        .absolute()
                        .top_0()
                        .left(px(86.))
                        .right_0()
                        .h(px(if self.page == Page::Guide {
                            18.
                        } else {
                            32. * scale
                        }))
                        .window_control_area(gpui::WindowControlArea::Drag)
                        .on_mouse_down(gpui::MouseButton::Left, |_, window, _| {
                            crate::app_menu::begin_drag(window)
                        })
                        .on_double_click(|_, window, _| window.titlebar_double_click()),
                );
            }
        }
        if self.dialog.is_some() {
            root = root.child(self.render_dialog(cx));
        } else if let Some(notice) = self.notice.clone().filter(|_| self.page != Page::Guide) {
            root = root.child(self.render_toast(notice, self.notice_error, cx));
        }
        root
    }
}
