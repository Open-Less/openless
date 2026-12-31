mod locale;
mod playback;
mod preferences;
mod shell;
mod startup;
mod tray;
#[cfg(not(target_os = "linux"))]
mod updates;
mod window_manager;

mod access;
mod actions;
mod avatars;
mod empty;
mod error_map;
mod hover;
mod motion;
mod notifications;
mod skeleton;
mod toast;
pub mod ui;
mod widgets;

mod capsule;
mod guide;
mod history;
mod overview;
mod selection_voice;
mod settings;
mod styles;
mod translation;
mod usage;
mod vocabulary;

#[cfg(feature = "perf-bench")]
pub mod bench;
#[doc(hidden)]
pub mod overlay_selftest;

use openless_core::DesktopPlatform;
const DESKTOP: DesktopPlatform = if cfg!(target_os = "macos") {
    DesktopPlatform::MacOs
} else if cfg!(windows) {
    DesktopPlatform::Windows
} else {
    DesktopPlatform::Linux
};
pub use openless_application::playback::{PlaybackSource, Transport};

use anyhow::Result;
use gpui::{prelude::*, *};
use gpui_component::Root;
use openless_core::{BackendEvent, CliIntent, EventRecvError, HostAction, OpenLessBackend, SettingsRuntime};
use shell::{MainShell, Page, Workspace};
use std::sync::Arc;
use window_manager::WindowOverlayManager;

pub struct MicrophonePreview {
    pub device: Option<String>,
    pub level: Arc<std::sync::atomic::AtomicU32>,
    pub renewal: std::sync::mpsc::Receiver<()>,
}
pub trait Platform: SettingsRuntime {
    #[cfg(windows)]
    fn vocabulary_bounds(
        &self,
        observations: &[Option<u64>],
        policy: openless_core::shared_types::VocabularySuggestionPosition,
        size: [f64; 2],
    ) -> Option<windows::Win32::Foundation::RECT>;
    fn copy_fallback(&self, text: &str) -> Result<()>;
    fn monitor(&self, preview: MicrophonePreview) -> Result<()>;
    fn start(&self, _core: &Arc<OpenLessBackend>) -> Result<()> {
        Ok(())
    }
    #[cfg(target_os = "macos")]
    fn shortcut_permissions_changed(&self) {}
    #[cfg(target_os = "macos")]
    fn reset_shortcuts(&self, core: &Arc<OpenLessBackend>) -> Result<()> {
        self.start(core)
    }
    fn preferences_changed(&self) {}
    fn stop(&self) {}
    #[cfg(windows)]
    fn windows_ime(&self) -> openless_core::shared_types::WindowsImeStatus;
    #[cfg(target_os = "linux")]
    fn linux_input(&self, action: Option<(&str, bool)>) -> anyhow::Result<serde_json::Value>;
    #[cfg(target_os = "macos")]
    fn microphone_modes(&self) -> Result<()>;
    fn scoped_app_access(&self) -> bool { false }
    fn export_log(&self, destination: &std::path::Path) -> Result<()>;
    fn cursor_context(&self)
    -> futures_util::future::BoxFuture<'static, Result<serde_json::Value>>;
    fn silent_start(&self, _: &openless_core::UserPreferences) -> bool {
        false
    }
    fn preview_cue(&self) {}
    fn ranking_icons(
        &self,
        names: Vec<String>,
        _apps: Vec<(String, String)>,
    ) -> futures_util::future::BoxFuture<'static, std::collections::BTreeMap<String, String>> {
        self.app_icons(
            names
                .into_iter()
                .map(|name| openless_core::app_style_routing::InputApp {
                    id: name.clone(),
                    name,
                })
                .collect(),
        )
    }
    fn app_icons(
        &self,
        _apps: Vec<openless_core::app_style_routing::InputApp>,
    ) -> futures_util::future::BoxFuture<'static, std::collections::BTreeMap<String, String>> {
        Box::pin(async { Default::default() })
    }
    fn set_recording_escape(&self, _active: bool) {}
    fn capture_shortcuts(&self, active: bool) -> Result<()>;
    /// Left then right for Control, Alt, Shift and the platform key.
    /// A host without sided key state reports no directional hints.
    fn modifier_sides(&self) -> [bool; 8] {
        [false; 8]
    }
    fn at_login(&self) -> Option<bool> {
        None
    }
    fn activation_feedback(
        &self,
        _core: &OpenLessBackend,
        _state: &openless_core::VoiceActivationStateSnapshot,
    ) -> Option<bool> {
        None
    }
    fn reference_feedback(&self, id: openless_core::SessionId) -> (u32, Option<String>);
    fn play(&self, source: PlaybackSource, state: Arc<Transport>) -> Result<()>;
    fn reveal_file(&self, path: &std::path::Path) -> Result<()>;
}

pub struct Desktop {
    pub core: Arc<OpenLessBackend>,
    pub platform: Arc<dyn Platform>,
    pub inbox: async_channel::Receiver<HostMessage>,
    pub messages: async_channel::Sender<HostMessage>,
}

pub enum HostMessage {
    Window(openless_core::ports::WindowRequest),
    OnMain(Box<dyn FnOnce() + Send>),
    Started(anyhow::Result<()>),
    Command(openless_core::CliIntent),
    Tray(String),
    HoverFeedback(u64, bool),
    DismissFeedback(u64),
    FnPressed,
    RecordingControl(openless_core::SessionId, bool),
    RecordingEscape(openless_core::SessionId),
    StyleMenu(openless_capsule::style_menu::Event),
    StyleSwitched {
        pack_id: String,
        name: String,
        missing_llm: bool,
    },
    SelectionEdge(openless_core::SelectionVoiceHotkeyEdge),
    SelectionNotice(openless_core::CapsuleState, SharedString),
    SelectionConfirmClosed(openless_core::SessionId),
    SelectionRestorePreview {
        id: openless_core::SessionId,
        source: SharedString,
        text: String,
        error: SharedString,
    },
    Action(HostAction),
    UsageChanged,
    Event(Box<BackendEvent>),
    Reconcile(u64),
    TypographyChanged(Box<openless_application::desktop_files::Typography>),
    Settings,
    Quit,
}

impl HostMessage {
    fn superseded_by(&self, next: &Self) -> bool {
        use openless_core::{BackendEventKind::DictationStateChanged, DictationPhase};
        let (Self::Event(a), Self::Event(b)) = (self, next) else {
            return false;
        };
        use openless_core::BackendEventKind::{QaLevel, SelectionVoiceLevel};
        match (&a.kind, &b.kind) {
            (QaLevel(a), QaLevel(b)) => return a.session_id == b.session_id,
            (SelectionVoiceLevel(a), SelectionVoiceLevel(b)) => {
                return a.session_id == b.session_id;
            }
            _ => {}
        }
        let (DictationStateChanged(a), DictationStateChanged(b)) = (&a.kind, &b.kind) else {
            return false;
        };
        a.phase == DictationPhase::Recording
            && b.phase == a.phase
            && a.session_id == b.session_id
            && a.recording_ready == b.recording_ready
            && a.message == b.message
            && a.translation_active == b.translation_active
            && a.skip_auto_style == b.skip_auto_style
            && a.style_pack_id == b.style_pack_id
            && a.style_pack_name == b.style_pack_name
    }

    fn is_meter(&self) -> bool {
        let Self::Event(event) = self else {
            return false;
        };
        use openless_core::BackendEventKind::*;
        matches!(&event.kind, QaLevel(_) | SelectionVoiceLevel(_))
            || matches!(&event.kind, DictationStateChanged(state) if state.phase == openless_core::DictationPhase::Recording)
    }
}

pub fn system_language() -> String {
    sys_locale::get_locale().unwrap_or_else(|| "en-US".into())
}

impl Desktop {
    fn forward_events(&self) -> tokio::task::JoinHandle<()> {
        let core = self.core.clone();
        let mut events = core.subscribe();
        let send = self.messages.clone();
        tokio::spawn(async move {
            let mut cursor = 0;
            loop {
                let message = match events.recv().await {
                    Ok(event) if event.sequence <= cursor => continue,
                    Ok(event) => {
                        cursor = event.sequence;
                        HostMessage::Event(Box::new(event))
                    }
                    Err(EventRecvError::Lagged(_)) => {
                        events = core.subscribe();
                        let replay = core.replay_events_after(cursor);
                        let lost = cursor == 0 || replay.truncated;
                        cursor = replay.latest_sequence;
                        if !lost {
                            for event in replay.events {
                                if send
                                    .send(HostMessage::Event(Box::new(event)))
                                    .await
                                    .is_err()
                                {
                                    return;
                                }
                            }
                            continue;
                        }
                        HostMessage::Reconcile(cursor)
                    }
                    Err(EventRecvError::Closed) => break,
                    Err(EventRecvError::Empty) => continue,
                };
                if send.send(message).await.is_err() {
                    break;
                }
            }
        })
    }
}

actions!(openless, [Quit, Preferences, Close, Hide, Minimize, Zoom, NewLine]);

/// Native callbacks cannot wait for GPUI to make room in its own inbox.
/// Only discrete commands use this FIFO. Meter and backend traffic stay bounded.
pub fn command_sender(
    messages: async_channel::Sender<HostMessage>,
) -> tokio::sync::mpsc::UnboundedSender<HostMessage> {
    let (commands, mut pending) = tokio::sync::mpsc::unbounded_channel();
    if let Ok(handle) = tokio::runtime::Handle::try_current() {
        handle.spawn(async move {
            loop {
                tokio::select! {
                    _ = messages.closed() => break,
                    next = pending.recv() => {
                        let Some(next) = next else { break };
                        if messages.send(next).await.is_err() {
                            break;
                        }
                    }
                }
            }
        });
    } else {
        std::thread::Builder::new()
            .name("openless-ui-commands".into())
            .spawn(move || {
                while let Some(next) = pending.blocking_recv() {
                    if messages.send_blocking(next).is_err() {
                        break;
                    }
                }
            })
            .expect("spawn UI command relay thread");
    }
    commands
}

fn menus(messages: tokio::sync::mpsc::UnboundedSender<HostMessage>, cx: &mut App) {
    let shortcut = |key: &str| {
        if cfg!(target_os = "macos") {
            format!("cmd-{key}")
        } else {
            format!("ctrl-{key}")
        }
    };
    cx.bind_keys([
        KeyBinding::new("shift-enter", NewLine, Some("OpenLessQuestion")),
        KeyBinding::new(&shortcut("q"), Quit, None),
        KeyBinding::new(&shortcut(","), Preferences, None),
        KeyBinding::new(&shortcut("w"), Close, None),
        KeyBinding::new(&shortcut("m"), Minimize, None),
    ]);
    #[cfg(target_os = "macos")]
    cx.bind_keys([KeyBinding::new("cmd-h", Hide, None)]);
    let quit = messages.clone();
    cx.on_action(move |_: &Quit, _| {
        let _ = quit.send(HostMessage::Quit);
    });
    cx.on_action(move |_: &Preferences, _| {
        let _ = messages.send(HostMessage::Settings);
    });
    cx.on_action(|_: &Hide, cx| cx.hide());
    cx.on_action(|_: &Close, cx| {
        if let Some(win) = cx.active_window() {
            let _ = win.update(cx, |_, w, cx| {
                let view = w
                    .root::<Root>()
                    .flatten()
                    .and_then(|root| root.read(cx).view().clone().downcast::<MainShell>().ok())
                    .map(|shell| shell.read(cx).workspace.clone());
                if view.is_none_or(|view| {
                    view.update(cx, |s, cx| {
                        let allow = s.can_close(w, cx);
                        if allow {
                            s.saved_bounds = Some(w.window_bounds());
                        }
                        allow
                    })
                }) {
                    w.remove_window();
                }
            });
        }
    });
    cx.on_action(|_: &Minimize, cx| {
        if let Some(win) = cx.active_window() {
            let _ = win.update(cx, |_, w, _| w.minimize_window());
        }
    });
    cx.on_action(|_: &Zoom, cx| {
        if let Some(win) = cx.active_window() {
            let _ = win.update(cx, |_, w, _| w.zoom_window());
        }
    });
    cx.set_menus(vec![
        Menu {
            name: "OpenLess".into(),
            items: vec![
                MenuItem::action("Settings…", Preferences),
                MenuItem::separator(),
                MenuItem::action("Hide OpenLess", Hide),
                MenuItem::separator(),
                MenuItem::action("Quit OpenLess", Quit),
            ],
        },
        Menu {
            name: "Edit".into(),
            items: vec![
                MenuItem::action("Undo", gpui_component::input::Undo),
                MenuItem::action("Redo", gpui_component::input::Redo),
                MenuItem::separator(),
                MenuItem::action("Cut", gpui_component::input::Cut),
                MenuItem::action("Copy", gpui_component::input::Copy),
                MenuItem::action("Paste", gpui_component::input::Paste),
                MenuItem::action("Select All", gpui_component::input::SelectAll),
            ],
        },
        Menu {
            name: "Window".into(),
            items: vec![
                MenuItem::action("Close", Close),
                MenuItem::action("Minimize", Minimize),
                MenuItem::action("Zoom", Zoom),
            ],
        },
    ]);
}

fn awake(
    desktop: Arc<Desktop>,
    appearance: (settings::Typography, settings::InterfaceBoot),
    initial: Option<CliIntent>,
    startup_failure: std::sync::mpsc::SyncSender<anyhow::Error>,
    main: Option<WindowHandle<Root>>,
    cx: &mut App,
) -> Result<()> {
    // Linux has a persistent service and a launcher socket. A caption or a
    // transient capsule must never be responsible for keeping it alive.
    #[cfg(target_os = "linux")]
    cx.set_quit_on_last_window(false);
    let commands = command_sender(desktop.messages.clone());
    menus(commands.clone(), cx);
    let view = cx.new(|cx| Workspace::new(desktop.clone(), appearance, cx));
    window_manager::set_app_appearance(view.read(cx).prefs.theme_mode);
    let tray = view.update(cx, |s, cx| s.install_tray(commands, cx));
    let silent = initial.is_some()
        || ((tray || cfg!(target_os = "linux")) && desktop.platform.silent_start(&view.read(cx).prefs));
    view.update(cx, |s, cx| {
        s.hidden = silent && cfg!(windows);
        s.tray_active = tray;
        if let Some(intent) = initial {
            s.dispatch_command(intent, cx);
        }
    });
    let mut windows = WindowOverlayManager::default();
    windows.initialize_main(&view, main, silent, cx)?;
    let send = desktop.messages.clone();
    let core = desktop.core.clone();
    if std::env::var("OPENLESS_TRACE_DICTATION").as_deref() == Ok("1") {
        core.enable_main_dictation_trace();
    }
    let listener = desktop.forward_events();
    let start = tokio::spawn(async move {
        let result = async {
            if let Err(error) =
                core.seed_app_style_catalog(include_bytes!("../assets/app-catalog.json"))
            {
                log::warn!("Application catalog: {error}");
            }
            if !core.snapshot().running {
                let snapshot = core.start().await?;
                openless_core::require_backend_contract_version(&snapshot.contract_version)?;
            }
            core.ensure_runtime_ready()?;
            Ok::<_, anyhow::Error>(())
        }
        .await;
        let _ = send.send(HostMessage::Started(result)).await;
    });
    let inbox = desktop.inbox.clone();
    let cleanup = desktop.clone();
    cx.on_app_quit(move |_| {
        listener.abort();
        start.abort();
        cleanup.inbox.close();
        cleanup.platform.stop();
        let core = cleanup.core.clone();
        let task = tokio::spawn(async move { core.shutdown().await });
        async move {
            let _ = task.await;
        }
    })
    .detach();
    cx.spawn(async move |cx| {
        let mut pending = None;
        loop {
            let mut message = if let Some(message) = pending.take() {
                message
            } else {
                let Ok(message) = inbox.recv().await else {
                    break;
                };
                message
            };
            if message.is_meter() {
                for _ in 0..64 {
                    let Ok(next) = inbox.try_recv() else {
                        break;
                    };
                    if message.superseded_by(&next) {
                        message = next;
                    } else {
                        pending = Some(next);
                        break;
                    }
                }
            }
            let result = cx.update(|cx| {
                if let HostMessage::OnMain(job) = message {
                    job();
                    return;
                }
                let activate = matches!(
                    message,
                    HostMessage::Settings
                        | HostMessage::Action(
                            HostAction::ShowMain
                                | HostAction::FocusMain
                                | HostAction::ShowLessComputer
                        )
                );
                if activate {
                    windows.activate_main(&view, cx)
                }
                view.update(cx, |s, cx| match message {
                    HostMessage::Started(result) => {
                        // A command-only launch has no visible error panel. Return
                        // the startup error to main after the GPUI cleanup hooks run.
                        let result = match result {
                            Err(error) if initial.is_some() => {
                                let _ = startup_failure.try_send(error);
                                cx.stop_event_loop();
                                return;
                            }
                            result => result,
                        };
                        if result.is_ok() {
                            // A CLI intent can hide the window even on first launch.
                            s.defer_platform_start =
                                cfg!(target_os = "macos") && (!silent || initial.is_some());
                            if !s.defer_platform_start {
                                s.start_platform(cx);
                            }
                        }
                        s.started(result, cx);
                    }
                    HostMessage::Command(intent) => s.dispatch_command(intent, cx),
                    HostMessage::Tray(id) => s.tray_action(&id, cx),
                    HostMessage::HoverFeedback(id, over) => s.hover_feedback(id, over, cx),
                    HostMessage::DismissFeedback(id) => s.dismiss_feedback(id, cx),
                    HostMessage::FnPressed => s.fn_pressed(cx),
                    HostMessage::SelectionEdge(edge) => s.selection_edge(edge, cx),
                    HostMessage::SelectionNotice(phase, text) => {
                        s.selection_notice_with_phase(phase, text, cx)
                    }
                    HostMessage::SelectionConfirmClosed(id) => s.selection_confirm_closed(id),
                    HostMessage::SelectionRestorePreview {
                        id,
                        source,
                        text,
                        error,
                    } => s.restore_selection_preview(id, source, text, error, cx),
                    HostMessage::RecordingControl(id, cancel) => s.control_recording(id, cancel),
                    HostMessage::RecordingEscape(id) => handle_recording_escape(
                        id,
                        |session| s.overlay.dismiss_picker(session, cx),
                        |session| s.control_recording(session, true),
                    ),
                    HostMessage::Window(request) => {
                        if std::time::Instant::now() < request.deadline {
                            let result = s.window_command(request.command, cx);
                            let _ = request.reply.try_send(result);
                        }
                    }
                    HostMessage::StyleMenu(event) => s.overlay.style_menu_event(event, cx),
                    HostMessage::StyleSwitched {
                        pack_id,
                        name,
                        missing_llm,
                    } => {
                        // A later shortcut may have selected another style while
                        // the first call was waiting for the credential store.
                        if s.desktop.core.get_preferences().active_style_pack_id != pack_id {
                            return;
                        }
                        if !missing_llm {
                            s.resolve_notification("style-missing-llm", cx);
                            return;
                        }
                        let snapshot = s.desktop.core.snapshot();
                        if snapshot.dictation.phase != openless_core::DictationPhase::Idle
                            || !snapshot.processing_dictations.is_empty()
                        {
                            return;
                        }
                        let label = s
                            .styles
                            .iter()
                            .find(|pack| pack.id == pack_id)
                            .map(|pack| s.style_label(pack))
                            .unwrap_or_else(|| name.into());
                        let spec = crate::notifications::NotificationSpec::new(
                            s.lang.fmt(
                                "capsule.styleSwitchMissingLlmTitle",
                                &[("style", label.to_string())],
                            ),
                            s.t("capsule.styleSwitchMissingLlmBody"),
                            crate::notifications::NotifKind::Warning,
                        )
                        .key("style-missing-llm")
                        .action(
                            crate::notifications::NotifAction::primary(
                                s.t("capsule.styleSwitchConfigureLlm"),
                                std::rc::Rc::new(|s, _, cx| s.open_settings("services", "llm", cx)),
                            ),
                        );
                        s.notify(spec, cx);
                    }
                    HostMessage::OnMain(_) => unreachable!(),
                    HostMessage::Action(HostAction::OpenExternalUrl(url)) => {
                        if let Err(error) = s
                            .desktop
                            .core
                            .request_host_action(HostAction::OpenExternalUrl(url))
                        {
                            s.toast(error.to_string(), true, cx);
                        }
                    }
                    HostMessage::Action(HostAction::ShowQa | HostAction::HideQa) => {}
                    HostMessage::Action(HostAction::OpenSystemSettings(pane)) => {
                        if let Err(error) = s
                            .desktop
                            .core
                            .request_host_action(HostAction::OpenSystemSettings(pane))
                        {
                            s.toast(error.to_string(), true, cx);
                        }
                    }
                    HostMessage::Action(HostAction::RevealPath(path)) => {
                        if let Err(error) = s
                            .desktop
                            .core
                            .request_host_action(HostAction::RevealPath(path))
                        {
                            s.toast(error.to_string(), true, cx);
                        }
                    }
                    HostMessage::Action(HostAction::Notify(text)) => {
                        let spec = crate::notifications::NotificationSpec::new(
                            s.t("desktop.systemNoticeTitle"),
                            text,
                            crate::notifications::NotifKind::Warning,
                        );
                        s.notify(spec, cx);
                    }
                    HostMessage::Action(HostAction::ShowMain | HostAction::FocusMain) => {}
                    HostMessage::Action(
                        HostAction::ShowSelectionPreview | HostAction::HideSelectionPreview,
                    ) => s.sync_selection_window(cx),
                    HostMessage::Action(HostAction::ShowDictationFeedback) => {
                        s.check_recording_surface(cx)
                    }
                    HostMessage::Action(HostAction::HideDictationFeedback) => {
                        s.hide_idle_recording(cx)
                    }
                    HostMessage::Action(HostAction::RequestRestart) => s.request_restart(cx),
                    HostMessage::Action(HostAction::ShowLessComputer) => {
                        s.desktop.core.services().less_computer.cancel_pending();
                        s.toast_status(
                            s.t("desktop.agentRetired"),
                            crate::toast::ToastTone::Warning,
                            cx,
                        );
                    }
                    HostMessage::UsageChanged => {
                        if s.page == Page::Usage {
                            s.read_usage(cx);
                        }
                    }
                    HostMessage::Event(event) => s.event(*event, cx),
                    HostMessage::Reconcile(sequence) => s.reconcile(sequence, cx),
                    HostMessage::TypographyChanged(value) => {
                        if !s.settings.appearance.font_pending() {
                            s.settings.appearance.apply(*value, cx);
                            cx.notify();
                        }
                    }
                    HostMessage::Settings => {
                        if !s.guide_open() && !s.has_dialog() {
                            s.go(Page::Settings, cx);
                            s.settings.focus_search = true;
                            cx.notify()
                        }
                    }
                    HostMessage::Quit => s.request_quit(cx),
                });
            });
            if result.is_err() {
                break;
            }
        }
    })
    .detach();
    Ok(())
}

fn handle_recording_escape(
    id: openless_core::SessionId,
    dismiss_picker: impl FnOnce(openless_core::SessionId) -> bool,
    cancel: impl FnOnce(openless_core::SessionId),
) {
    if !dismiss_picker(id) {
        cancel(id);
    }
}

fn application(sender: async_channel::Sender<HostMessage>) -> Application {
    let app = Application::new().with_assets(widgets::Artwork);
    openless_core::startup::mark(openless_core::startup::Step::Platform);
    let sender = command_sender(sender);
    app.on_reopen(move |_| {
        let _ = sender.send(HostMessage::Action(HostAction::ShowMain));
    });
    app
}

fn launch(
    messages: async_channel::Sender<HostMessage>,
    start: impl FnOnce(&mut App, std::sync::mpsc::SyncSender<anyhow::Error>) + 'static,
) -> Result<()> {
    let (failure, error) = std::sync::mpsc::sync_channel(1);
    application(messages).run(move |cx| {
        openless_core::startup::mark(openless_core::startup::Step::Window);
        gpui_component::init(cx);
        start(cx, failure);
    });
    match error.try_recv() {
        Ok(error) => Err(error),
        Err(_) => Ok(()),
    }
}

pub fn run(desktop: Desktop, initial: Option<CliIntent>) -> Result<()> {
    openless_core::startup::mark(openless_core::startup::Step::Host);
    let appearance = desktop.core.initial_appearance();
    launch(desktop.messages.clone(), move |cx, failure| {
        if let Err(error) = awake(
            Arc::new(desktop),
            appearance,
            initial,
            failure.clone(),
            None,
            cx,
        ) {
            let _ = failure.try_send(error);
            cx.stop_event_loop();
        }
    })
}

pub fn bootstrap(
    messages: async_channel::Sender<HostMessage>,
    initial: Option<CliIntent>,
    connect: impl FnOnce() -> Result<Desktop> + Send + 'static,
) -> Result<()> {
    let (send, inbox) = async_channel::bounded(1);
    std::thread::Builder::new()
        .name("openless-startup".into())
        .spawn(move || {
            let result = connect().map(|desktop| {
                let appearance = desktop.core.initial_appearance();
                (desktop, appearance)
            });
            openless_core::startup::mark(openless_core::startup::Step::Host);
            let _ = send.send_blocking(result);
        })?;
    launch(messages, move |cx, failure| {
        cx.spawn(async move |cx| {
            use futures_util::future::{Either, select};
            let receive = Box::pin(inbox.recv());
            let mut screen = None;
            let result = match select(
                receive,
                Box::pin(Timer::after(std::time::Duration::from_millis(150))),
            )
            .await
            {
                Either::Left((result, _)) => result,
                Either::Right((_, wait)) => {
                    if initial.is_none() {
                        screen = cx
                            .update(|cx| startup::window(None, false, cx))
                            .ok()
                            .and_then(Result::ok);
                    }
                    wait.await
                }
            };
            let _ = cx.update(move |cx| {
                let result = result
                    .map_err(anyhow::Error::from)
                    .and_then(|value| value)
                    .and_then(|(desktop, appearance)| {
                        awake(
                            Arc::new(desktop),
                            appearance,
                            initial,
                            failure.clone(),
                            screen,
                            cx,
                        )
                    });
                if let Err(e) = result {
                    log::error!("Startup: {e:#}");
                    if initial.is_some() {
                        let _ = failure.try_send(e);
                        cx.stop_event_loop();
                    } else if let Err(error) = startup::window(screen, true, cx) {
                        let _ = failure.try_send(error);
                        cx.stop_event_loop();
                    }
                }
            });
        })
        .detach();
    })
}

#[cfg(test)]
mod command_sender_tests {
    use super::{HostMessage, command_sender, handle_recording_escape};

    #[tokio::test]
    async fn critical_commands_survive_a_full_inbox_in_order() {
        let (send, inbox) = async_channel::bounded(1);
        send.try_send(HostMessage::UsageChanged).unwrap();
        let commands = command_sender(send);
        let id = openless_core::SessionId::new();
        commands.send(HostMessage::RecordingEscape(id)).unwrap();
        commands.send(HostMessage::RecordingEscape(id)).unwrap();
        commands.send(HostMessage::Tray("mic/usb".into())).unwrap();
        commands.send(HostMessage::Settings).unwrap();
        commands.send(HostMessage::Quit).unwrap();
        drop(commands);
        tokio::task::yield_now().await;
        assert!(matches!(inbox.recv().await, Ok(HostMessage::UsageChanged)));
        let mut picker = Some(id);
        let mut cancelled = None;
        for expected in [None, Some(id)] {
            let HostMessage::RecordingEscape(session) = inbox.recv().await.unwrap() else {
                panic!("Esc must reach the picker before cancellation");
            };
            handle_recording_escape(
                session,
                |session| picker.take_if(|active| *active == session).is_some(),
                |session| cancelled = Some(session),
            );
            assert_eq!(picker, None);
            assert_eq!(cancelled, expected);
        }
        assert!(matches!(inbox.recv().await, Ok(HostMessage::Tray(key)) if key == "mic/usb"));
        assert!(matches!(inbox.recv().await, Ok(HostMessage::Settings)));
        assert!(matches!(inbox.recv().await, Ok(HostMessage::Quit)));
        assert!(inbox.recv().await.is_err());
    }

    #[::core::prelude::v1::test]
    fn command_sender_works_without_an_active_tokio_runtime() {
        let (send, inbox) = async_channel::bounded(1);
        let commands = command_sender(send);
        commands.send(HostMessage::Quit).unwrap();
        drop(commands);
        assert!(matches!(inbox.recv_blocking(), Ok(HostMessage::Quit)));
        assert!(inbox.recv_blocking().is_err());
    }
}
