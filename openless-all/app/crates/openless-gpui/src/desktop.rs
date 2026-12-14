mod accounts;
mod actions;
mod ask;
#[cfg(not(target_os = "linux"))]
mod capsule;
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
use controls::Dialog;
use theme::Palette;
use gpui::{
    AppContext, ClipboardItem, Context, Entity, FocusHandle, IntoElement, KeyDownEvent, Render,
    Subscription, Window, WindowAppearance, div, prelude::*, px,
};
#[cfg(target_os = "macos")]
use gpui_component::InteractiveElementExt;
use gpui_component::{
    Theme, ThemeMode,
    input::{InputEvent, InputState},
};
use openless_core::{
    BackendEventKind, DictationOutputTarget, DictationPhase, DictationStartOptions, HostAction,
    OpenLessBackend,
};
use std::{future::Future, sync::Arc};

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
    data: Data,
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
    input: Entity<InputState>,
    secondary: Entity<InputState>,
    _input_events: Subscription,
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
    downloads: std::collections::BTreeMap<String, openless_core::LocalAsrDownloadProgress>,
    tested_model: Option<Box<openless_core::LocalAsrTestResult>>,
    #[cfg(not(target_os = "linux"))]
    capsules: Vec<gpui::WindowHandle<Capsule>>,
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
                if view.binding_shortcut {
                    view.cancel_capture(cx);
                }
                return;
            }
            #[cfg(not(target_os = "linux"))]
            view.ensure_shortcuts();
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
        cx.spawn_in(window, async move |view, cx| {
            while let Ok(message) = receiver.recv().await {
                if view
                    .update_in(cx, |view, window, cx| {
                        view.receive(message, window, cx);
                    })
                    .is_err()
                {
                    break;
                }
            }
        })
        .detach();
        let mut view = Self {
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
            colors: Palette::light(),
            page: Page::Overview,
            section: "general",
            detail: None,
            binding_shortcut: false,
            shortcut_capture: None,
            return_page: Page::Overview,
            data: Data::default(),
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
            downloads: Default::default(),
            tested_model: None,
            #[cfg(not(target_os = "linux"))]
            capsules: Vec::new(),
            #[cfg(not(target_os = "linux"))]
            transcript: Default::default(),
            selection_request: 0,
            session: None,
        };
        view.apply_theme(window, cx);
        #[cfg(not(target_os = "linux"))]
        view.ensure_shortcuts();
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

    #[cfg(not(target_os = "linux"))]
    fn ensure_shortcuts(&mut self) {
        if self.detached || self.hotkeys.is_some() || self.binding_shortcut {
            return;
        }
        #[cfg(target_os = "macos")]
        if !openless_gpui_native::accessibility_granted() {
            return;
        }
        match openless_gpui_native::start_hotkeys(self.backend.clone()) {
            Ok(handle) => self.hotkeys = Some(handle),
            Err(error) => eprintln!("OpenLess hotkey registration: {error}"),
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
        cx.notify();
    }

    fn navigate(&mut self, page: Page, window: &mut Window, cx: &mut Context<Self>) {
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
            self.data = Data::default();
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
        self.reload(cx);
    }

    fn clear_fields(&self, window: &mut Window, cx: &mut Context<Self>) {
        for field in [&self.input, &self.secondary] {
            if !field.read(cx).value().is_empty() {
                field.update(cx, |state, cx| state.set_value("", window, cx));
            }
        }
    }

    fn reload(&mut self, cx: &mut Context<Self>) {
        if let Some(previous) = self.load_task.take() {
            previous.abort();
        }
        self.request += 1;
        self.loading = true;
        let request = self.request;
        let page = self.page;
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
                match result {
                    Ok(data) => {
                        #[cfg(not(target_os = "linux"))]
                        if data.accessibility == Some(openless_core::PermissionState::Granted) {
                            self.ensure_shortcuts();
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
                        self.data = data;
                    }
                    Err(error) => self.notice = Some(error.to_string()),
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
                        self.notice = None;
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
                        self.clear_on_success = None;
                        self.notice = Some(error.to_string());
                    }
                }
                if let Some(next) = self.deferred_tray.pop_front() {
                    self.tray_edit(next, cx);
                }
            }
            Message::Loaded(..) | Message::Finished(..) => return,
            Message::ModelTest(result) => self.tested_model = Some(result),
            Message::Failure(error) => self.notice = Some(error),
            Message::PlaybackEnded(generation, result) => self.playback_ended(generation, result),
            Message::HistoryPreview(id, text) => {
                if matches!(self.page, Page::History | Page::QuickNote) {
                    self.preview = Some((id, text));
                }
            }
            Message::Core(event) => match event.kind {
                BackendEventKind::DictationCompleted(result) => {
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
                BackendEventKind::TranscriptDelta(delta) if self.session == event.session_id => {
                    if self.transcript.apply(&delta).is_ok() {
                        self.update_transcript(cx);
                    }
                    return;
                }
                BackendEventKind::HistoryChanged(_)
                    if matches!(self.page, Page::History | Page::QuickNote | Page::Overview) =>
                {
                    self.reload(cx)
                }
                BackendEventKind::VocabularyChanged(_)
                | BackendEventKind::VocabularySuggestionsChanged(_)
                    if matches!(self.page, Page::Vocabulary | Page::Corrections) =>
                {
                    self.reload(cx)
                }
                BackendEventKind::StylePacksChanged(_)
                    if matches!(self.page, Page::Styles | Page::AppStyles) =>
                {
                    self.reload(cx)
                }
                BackendEventKind::CredentialsChanged(status) => {
                    self.data.credentials = Some(status)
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
                                progress.model_alias.clone(),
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
                            self.downloads.remove(&progress.model_alias);
                            if let Some(error) = progress.error {
                                self.notice = Some(error);
                            }
                            if self.page == Page::Models {
                                self.reload(cx);
                            }
                        }
                    }
                }
                BackendEventKind::LocalAsrDownloadProgress(progress) => {
                    use openless_core::LocalAsrDownloadPhase::*;
                    match progress.phase {
                        Started | Progress => {
                            self.downloads.insert(progress.model_id.clone(), progress);
                            if self.page != Page::Models {
                                return;
                            }
                        }
                        Cancelled | Finished | Failed => {
                            self.downloads.remove(&progress.model_id);
                            if let Some(error) = progress.error {
                                self.notice = Some(error);
                            }
                            if self.page == Page::Models {
                                self.reload(cx);
                            }
                        }
                    }
                }
                BackendEventKind::SelectionStateChanged(selection) => {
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
                    #[cfg(not(target_os = "linux"))]
                    self.reconcile_capsule(window, cx);
                    self.reload(cx);
                }
                BackendEventKind::CloudSyncRestoreCompleted(restored) => {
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
                BackendEventKind::CloudSyncStateChanged(_)
                | BackendEventKind::CloudSyncConflictDetected(_)
                    if self.page == Page::Sync =>
                {
                    self.reload(cx)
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
            Message::Host(HostAction::Notify(text)) => self.notice = Some(text),
            Message::Host(_) => return,
            Message::Microphone(name) => self.tray_edit(TrayEdit::Microphone(name), cx),
            Message::ActivateStyle(id) => self.tray_edit(TrayEdit::ActivateStyle(id), cx),
            Message::PreviousStyle => self.tray_edit(TrayEdit::PreviousStyle, cx),
            Message::Quit => cx.quit(),
            Message::Resync => {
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

    fn copy(&mut self, text: String, cx: &mut Context<Self>) {
        cx.write_to_clipboard(ClipboardItem::new_string(text));
        self.notice = Some(self.t("common.copied"));
        cx.notify();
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
            "r" if command => self.reload(cx),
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
                    Page::History | Page::QuickNote | Page::Vocabulary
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
            .capture_key_down(cx.listener(Self::shortcut_key_down))
            .capture_key_up(cx.listener(Self::shortcut_key_up))
            .on_key_down(cx.listener(Self::key))
            .text_size(px(14. * scale))
            .when_some(self.font_family("ui"), |root, family| {
                root.font_family(family)
            })
            .text_color(palette.ink)
            .bg(palette.surface);
        if self.page == Page::Guide {
            root = root.child(self.guide(cx));
        } else {
            let (top, horizontal, bottom, gap) = if settings {
                (if mac { 48. } else { 24. }, 28., 28., 16.)
            } else if self.detached {
                (14., 16., 16., 10.)
            } else {
                (
                    if mac { 38. } else { 20. },
                    24.,
                    if overview { 24. } else { 32. },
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
            let page = div()
                .flex_1()
                .min_w_0()
                .h_full()
                .flex()
                .flex_col()
                .pt(px(top * scale))
                .px(px(horizontal * scale))
                .pb(px(bottom * scale))
                .gap(px(gap * scale))
                .child(header.flex_shrink_0())
                .child(div().flex_1().min_h_0().flex().flex_col().child(body));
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
            root = root.child(self.render_toast(notice, cx));
        }
        root
    }
}
