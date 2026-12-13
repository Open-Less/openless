mod actions;
mod ask;
#[cfg(not(target_os = "linux"))]
mod capsule;
mod channel;
mod controls;
mod dashboard;
mod guide;
mod history;
mod sync;
mod vocabulary;
pub(crate) use sync::SyncEvent;
mod import;
mod languages;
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
use controls::{Dialog, Palette};
use gpui::{
    Animation, AnimationExt, AppContext, ClipboardItem, Context, Entity, FocusHandle, IntoElement,
    KeyDownEvent, Render, Subscription, Window, WindowAppearance, div, prelude::*, px,
};
use gpui_component::{
    InteractiveElementExt, Theme, ThemeMode,
    input::{InputEvent, InputState},
};
use openless_core::{
    BackendEventKind, DictationOutputTarget, DictationPhase, DictationStartOptions, HostAction,
    OpenLessBackend,
};
use std::{future::Future, sync::Arc};

pub struct Desktop {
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
    return_page: Page,
    data: Data,
    request: u64,
    operation: u64,
    clear_on_success: Option<(Page, String, String)>,
    loading: bool,
    pending: bool,
    notice: Option<String>,
    input: Entity<InputState>,
    secondary: Entity<InputState>,
    _input_events: Subscription,
    dialog: Option<Dialog>,
    dialog_field: Option<Entity<InputState>>,
    dialog_events: Option<Subscription>,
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
    market_newest: bool,
    style_editor: Option<secondary::StyleEditor>,
    records: history::Records,
    vocab: vocabulary::Workspace,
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
            return_page: Page::Overview,
            data: Data::default(),
            request: 0,
            operation: 0,
            clear_on_success: None,
            loading: false,
            pending: false,
            notice: None,
            dialog: None,
            dialog_field: None,
            dialog_events: None,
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
            market_newest: false,
            style_editor: None,
            records: history::Records::default(),
            vocab: vocabulary::Workspace::default(),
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
            session: None,
        };
        view.apply_theme(window, cx);
        if !view.settings.onboarding_completed {
            view.page = Page::Guide;
            view.setup_name(window, cx);
        }
        view.reload(cx);
        view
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
            self.copied_row = None;
            self.shortcut_target = None;
            self.settings_ui.reset();
            self.page = page;
            self.binding_shortcut = false;
            self.detail = None;
            self.section = match page {
                Page::Sync => "cloudServices",
                Page::Services | Page::Models => "services",
                _ => "general",
            };
            self.data = Data::default();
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
            field.update(cx, |state, cx| state.set_value("", window, cx));
        }
    }

    fn reload(&mut self, cx: &mut Context<Self>) {
        self.request += 1;
        self.loading = true;
        let request = self.request;
        let page = self.page;
        let query = self.input.read(cx).value().trim().to_owned();
        let backend = self.backend.clone();
        let sender = self.sender.clone();
        let newest = self.market_newest;
        tokio::spawn(async move {
            let data = Data::load(&backend, page, query, newest).await;
            let _ = sender.send(Message::Loaded(request, data)).await;
        });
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

    fn receive(&mut self, message: Message, window: &mut Window, cx: &mut Context<Self>) {
        match message {
            Message::RestartWithCopy => cx.restart(),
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
                match result {
                    Ok(data) => {
                        if data.active_group != self.data.active_group {
                            if matches!(self.dialog, Some(Dialog::Dictionary(_))) && !self.pending {
                                self.dismiss(window, cx);
                            }
                            if self.dialog.is_none() {
                                self.vocab = vocabulary::Workspace::default();
                            }
                            self.clear_fields(window, cx);
                        }
                        if let Some(player) = &self.player {
                            if !data.history.iter().any(|entry| entry.id == player.id) {
                                self.player = None;
                            }
                        }
                        self.vocab.reconcile(&data.words);
                        self.data = data;
                    }
                    Err(error) => self.notice = Some(error.to_string()),
                }
            }
            Message::Finished(token, result) if token == self.operation => {
                self.pending = false;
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
                    if selection.phase == openless_core::SelectionPhase::Preview {
                        if let (Some(id), Some(text)) =
                            (selection.session_id, selection.preview_text)
                        {
                            self.present(Dialog::Selection(id, text), window, cx);
                            window.activate_window();
                        }
                    } else if matches!(self.dialog, Some(Dialog::Selection(..))) && !self.pending {
                        self.resolve_dialog(false, window, cx);
                    }
                }
                BackendEventKind::PreferencesChanged(_) => {
                    #[cfg(not(target_os = "linux"))]
                    self.sync_capsule(self.backend.snapshot().dictation, window, cx);
                    self.reload(cx);
                }
                BackendEventKind::CloudSyncStateChanged(_)
                | BackendEventKind::CloudSyncRestoreCompleted(_)
                | BackendEventKind::CloudSyncConflictDetected(_)
                    if self.page == Page::Sync =>
                {
                    self.reload(cx)
                }
                _ => return,
            },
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
            Message::Host(HostAction::ShowQa) => return,
            Message::Host(HostAction::HideQa) => {
                if let Some(panel) = self.ask_panel.take() {
                    let _ = panel.update(cx, |_, window, _| window.remove_window());
                }
            }
            Message::Host(HostAction::OpenExternalUrl(url)) => cx.open_url(&url),
            Message::Host(HostAction::Notify(text)) => self.notice = Some(text),
            Message::Host(_) => return,
            Message::Microphone(name) => {
                self.update_setting(cx, move |prefs| prefs.microphone_device_name = name);
            }
            Message::ActivateStyle(id) => {
                let backend = self.backend.clone();
                self.perform(cx, async move {
                    backend.activate_style_pack(&id)?;
                    Ok(())
                });
            }
            Message::PreviousStyle => {
                let backend = self.backend.clone();
                self.perform(cx, async move {
                    backend.activate_previous_style_pack()?;
                    Ok(())
                });
            }
            Message::Quit => cx.quit(),
            Message::Resync => {
                #[cfg(not(target_os = "linux"))]
                self.sync_capsule(self.backend.snapshot().dictation, window, cx);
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
        if self.binding_shortcut {
            self.capture_binding(key, cx);
            cx.stop_propagation();
            return;
        }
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
                    if mac { 38. } else { 8. },
                    24.,
                    if overview { 24. } else { 32. },
                    if overview { 2. } else { 16. },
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
            if cfg!(target_os = "linux") {
                // Present an opaque first frame even before the compositor resumes frame callbacks.
                root = root.child(page);
            } else {
                let transition = Animation::new(std::time::Duration::from_millis(35))
                    .with_easing(gpui::ease_out_quint());
                root = root.child(page.with_animation(
                    self.page.title(),
                    transition,
                    |page, progress| page.opacity(progress),
                ));
            }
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
            root = root.child(
                div()
                    .absolute()
                    .bottom(px(18.))
                    .left_0()
                    .right_0()
                    .flex()
                    .justify_center()
                    .child(
                        self.row()
                            .max_w(gpui::relative(0.75))
                            .bg(palette.card)
                            .shadow_lg()
                            .rounded(px(14.))
                            .pl_4()
                            .pr_1()
                            .py_1()
                            .child(div().min_w_0().child(notice))
                            .child(self.button("dismiss-notice", "×", cx, |view, _, cx| {
                                view.notice = None;
                                cx.notify();
                            })),
                    ),
            );
        }
        root
    }
}
