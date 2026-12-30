mod locale;
mod main_window;
mod playback;
mod preferences;
mod shell;
pub mod startup;
mod tool_window;
mod tray;
#[cfg(not(target_os = "linux"))]
pub mod updates;
#[cfg(target_os = "linux")]
mod x11;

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

pub use guide::onboarding_complete;
pub use playback::Transport;

use anyhow::Result;
use gpui::{prelude::*, *};
use gpui_component::Root;
use openless_core::{BackendEvent, EventRecvError, HostAction, OpenLessBackend, SettingsRuntime};
use shell::{MainShell, Page, Workspace};
use std::sync::Arc;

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
    fn preferences_changed(&self) {}
    fn stop(&self) {}
    #[cfg(windows)]
    fn windows_ime(&self) -> openless_core::shared_types::WindowsImeStatus;
    #[cfg(target_os = "linux")]
    fn linux_input(&self, action: Option<(&str, bool)>) -> anyhow::Result<serde_json::Value>;
    #[cfg(target_os = "macos")]
    fn microphone_modes(&self) -> Result<()>;
    fn permission_guide(&self) {}
    fn reset_accessibility_permission(&self) {}
    #[cfg(not(target_os = "linux"))]
    fn check_release(
        &self,
        channel: openless_core::shared_types::UpdateChannel,
    ) -> futures_util::future::BoxFuture<'static, Result<Option<updates::Release>>>;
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
    fn recording(&self, _active: bool, _cue: bool) {}
    fn capture_shortcuts(&self, active: bool) -> Result<()>;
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
    #[cfg(target_os = "linux")]
    fn poll_offline_caption(&self, _id: openless_core::SessionId) -> Option<String> {
        None
    }
    /// Linux host temporary flag: true only while the exact session's real
    /// `session.finish` has returned Ok and read-back verification is still
    /// pending. Default false so non-Linux/test platforms never claim sent.
    #[cfg(target_os = "linux")]
    fn insertion_sent(&self, _id: openless_core::SessionId) -> bool {
        false
    }
    fn play(&self, path: std::path::PathBuf, state: Arc<Transport>) -> Result<()>;
}

pub struct Desktop {
    pub core: Arc<OpenLessBackend>,
    pub platform: Arc<dyn Platform>,
    pub inbox: async_channel::Receiver<HostMessage>,
    pub messages: async_channel::Sender<HostMessage>,
}

#[cfg(target_os = "linux")]
mod copy_order;

#[cfg(target_os = "linux")]
impl Desktop {
    // Issue on the UI thread, before worker scheduling can reorder clicks.
    fn copy_clicked(&self, text: String) -> impl std::future::Future<Output = Option<bool>> + use<> {
        static ORDER: copy_order::CopyOrder = copy_order::CopyOrder::new();
        let ticket = ORDER.issue();
        let platform = self.platform.clone();
        let task = tokio::task::spawn_blocking(move || {
            ORDER.write(ticket, || platform.copy_fallback(&text).is_ok())
        });
        async move {
            let ok = task.await.unwrap_or(false);
            ORDER.current(ticket).then_some(ok)
        }
    }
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
    #[cfg(target_os = "linux")]
    TrayUnavailable,
    Event(Box<BackendEvent>),
    Reconcile(u64),
    Refresh,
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

fn main_options(saved: Option<WindowBounds>, cx: &mut App) -> WindowOptions {
    let display = cx
        .primary_display()
        .map(|d| d.bounds().size)
        .unwrap_or(size(px(1440.), px(960.)));
    let width = (display.width - px(32.)).clamp(px(740.), px(1400.));
    let height = (display.height - px(70.)).clamp(px(520.), px(900.));
    let bounds = Bounds::centered(None, size(width, height), cx);
    #[cfg(windows)]
    let bounds = main_window::fit_work_area(bounds);
    WindowOptions {
        window_bounds: Some(saved.unwrap_or(WindowBounds::Windowed(bounds))),
        window_min_size: Some(size(
            bounds.size.width.min(px(980.)),
            bounds.size.height.min(px(640.)),
        )),
        titlebar: Some(TitlebarOptions {
            title: Some("OpenLess".into()),
            appears_transparent: cfg!(target_os = "macos"),
            traffic_light_position: Some(point(px(13.), px(13.))),
        }),
        show: !cfg!(windows),
        focus: !cfg!(windows),
        app_id: Some(WINDOW_APP_ID.into()),
        ..Default::default()
    }
}
// Linux uses the case-sensitive desktop file stem for both Wayland and X11.
const WINDOW_APP_ID: &str = if cfg!(target_os = "linux") { "openless" } else { "OpenLess" };

fn focus_workspace(view: &Entity<Workspace>, window: &mut Window, cx: &mut App) {
    main_window::register(window);
    #[cfg(target_os = "linux")]
    {
        // Wayland does not apply the initial TitlebarOptions to xdg_toplevel.
        window.set_window_title("OpenLess");
        x11::install_icon(window, cx);
    }
    let focus = view.read(cx).focus.clone();
    window.focus(&focus);
    window.on_next_frame(move |w, cx| {
        startup::mark(startup::Step::Frame);
        if w.focused(cx).is_none() {
            w.focus(&focus)
        }
    });
    view.update(cx, |_, cx| {
        cx.observe_window_activation(window, |s, w, cx| {
            access::activation(w, cx);
            if w.is_window_active() {
                s.activated(cx);
            }
        })
        .detach();
    });
    let weak = view.downgrade();
    window.on_window_should_close(cx, move |w, cx| {
        weak.update(cx, |s, cx| {
            let allow = s.can_close(w, cx);
            if allow {
                s.saved_bounds = Some(w.window_bounds());
            }
            allow
        })
        .unwrap_or(true)
    });
    let weak = view.downgrade();
    window
        .observe_window_appearance(move |_, cx| {
            let _ = weak.update(cx, |_, cx| cx.notify());
        })
        .detach();
}
fn open_main(view: &Entity<Workspace>, silent: bool, cx: &mut App) -> Result<Option<WindowHandle<Root>>> {
    if !silent {
        main_window::set_dock_visible(true);
    }
    // Linux silent start: GPUI maps every created window (Wayland has no
    // unmapped state; X11 show=false is ignored), so creating then hiding
    // would flash/minimize. Skip creating the window at all; ShowMain
    // recreates it via activate_main.
    if silent && cfg!(target_os = "linux") {
        return Ok(None);
    }
    let saved = view.read(cx).saved_bounds;
    let mut options = main_options(saved, cx);
    options.show &= !silent;
    options.focus &= !silent;
    let window = cx.open_window(options, |window, cx| {
        access::attach(window, cx);
        focus_workspace(view, window, cx);
        let shell = MainShell::new(view.clone(), window, cx);
        cx.new(|cx| Root::new(shell, window, cx))
    })?;
    if silent {
        window.update(cx, |_, w, _| main_window::visible(w, false))?;
    } else {
        #[cfg(any(target_os = "macos", windows))]
        window.update(cx, |_, w, _| main_window::present(w))?;
        cx.activate(true)
    }
    Ok(Some(window))
}
fn activate_main(main: &mut Option<WindowHandle<Root>>, view: &Entity<Workspace>, cx: &mut App) {
    if main.is_none_or(|handle| {
        handle
            .update(cx, |_, win, cx| {
                if view.read(cx).hidden && !main_window::DESTROYS_WINDOW_TO_HIDE {
                    main_window::visible(win, true);
                }
                if view.read(cx).hidden {
                    view.update(cx, |s, cx| {
                        s.hidden = false;
                        cx.notify()
                    });
                }
                main_window::present(win);
            })
            .is_err()
    }) {
        match open_main(view, false, cx) {
            Ok(Some(w)) => {
                *main = Some(w);
                // A compositor may deny focus, so do not rely on an activation
                // event to unhide the workspace after recreating the window.
                if view.read(cx).hidden {
                    view.update(cx, |s, cx| {
                        s.hidden = false;
                        cx.notify();
                    });
                }
            }
            Ok(None) => {}
            Err(e) => log::error!("Window: {e}"),
        }
    }
    cx.activate(true);
}

actions!(
    openless,
    [
        Quit,
        Preferences,
        Refresh,
        Close,
        Hide,
        Minimize,
        Zoom,
        NewLine
    ]
);

fn menus(messages: async_channel::Sender<HostMessage>, cx: &mut App) {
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
        KeyBinding::new(&shortcut("r"), Refresh, None),
        KeyBinding::new(&shortcut("w"), Close, None),
        KeyBinding::new(&shortcut("m"), Minimize, None),
    ]);
    #[cfg(target_os = "macos")]
    cx.bind_keys([KeyBinding::new("cmd-h", Hide, None)]);
    let quit = messages.clone();
    cx.on_action(move |_: &Quit, _| {
        let _ = quit.try_send(HostMessage::Quit);
    });
    let settings = messages.clone();
    cx.on_action(move |_: &Preferences, _| {
        let _ = settings.try_send(HostMessage::Settings);
    });
    cx.on_action(move |_: &Refresh, _| {
        let _ = messages.try_send(HostMessage::Refresh);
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
            name: "View".into(),
            items: vec![MenuItem::action("Refresh", Refresh)],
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

fn awake(desktop: Arc<Desktop>, mut main: Option<WindowHandle<Root>>, cx: &mut App) -> Result<()> {
    menus(desktop.messages.clone(), cx);
    let view = cx.new(|cx| Workspace::new(desktop.clone(), cx));
    main_window::set_app_appearance(view.read(cx).prefs.theme_mode);
    let tray = view.update(cx, |s, cx| s.install_tray(cx));
    let silent = tray && desktop.platform.silent_start(&view.read(cx).prefs);
    view.update(cx, |s, _| {
        s.hidden = silent && !cfg!(target_os = "macos");
        s.tray_active = tray;
    });
    if let Some(window) = main.take() {
        if window
            .update(cx, |_, w, cx| {
                if silent {
                    #[cfg(target_os = "macos")]
                    {
                        w.remove_window();
                        main_window::set_dock_visible(false);
                        return;
                    }
                    #[cfg(not(target_os = "macos"))]
                    main_window::visible(w, false);
                }
                if !(silent && main_window::DESTROYS_WINDOW_TO_HIDE) {
                    focus_workspace(&view, w, cx);
                    let shell = MainShell::new(view.clone(), w, cx);
                    w.replace_root(cx, |w, cx| Root::new(shell, w, cx));
                    if !silent {
                        main_window::present(w);
                    }
                }
            })
            .is_ok()
            && !(silent && main_window::DESTROYS_WINDOW_TO_HIDE)
            && (!silent || !cfg!(target_os = "macos"))
        {
            main = Some(window);
        }
    }
    if silent && cfg!(target_os = "macos") {
        main_window::set_dock_visible(false);
    }
    if (!silent || !cfg!(target_os = "macos")) && main.is_none() {
        main = open_main(&view, silent, cx)?;
    }
    let send = desktop.messages.clone();
    let core = desktop.core.clone();
    let platform = desktop.platform.clone();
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
                #[cfg(target_os = "linux")]
                if matches!(message, HostMessage::TrayUnavailable) && view.read(cx).hidden {
                    activate_main(&mut main, &view, cx);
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
                    activate_main(&mut main, &view, cx)
                }
                view.update(cx, |s, cx| match message {
                    HostMessage::Started(result) => {
                        if result.is_ok()
                            && let Err(error) = platform.start(&s.desktop.core)
                        {
                            let body = error.to_string();
                            let spec = crate::notifications::NotificationSpec::new(
                                s.t("desktop.hotkeyFailedTitle"),
                                body,
                                crate::notifications::NotifKind::Error,
                            )
                            .key("platform-start-failed")
                            .decision()
                            .action(crate::notifications::NotifAction::primary(
                                s.t("desktop.openPermissions"),
                                std::rc::Rc::new(|s, _, cx| {
                                    s.go(Page::Settings, cx);
                                    s.route_settings("privacy", "", cx);
                                }),
                            ));
                            s.notify(spec, cx);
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
                    HostMessage::RecordingEscape(id) => {
                        if !s.overlay.dismiss_picker(id, cx) {
                            s.control_recording(id, true);
                        }
                    }
                    HostMessage::Window(request) => {
                        if std::time::Instant::now() < request.deadline {
                            let result = s.window_command(request.command, cx);
                            let _ = request.reply.try_send(result);
                        }
                    }
                    HostMessage::StyleMenu(event) => s.overlay.style_menu_event(event, cx),
                    HostMessage::OnMain(_) => unreachable!(),
                    HostMessage::Action(HostAction::OpenExternalUrl(url)) => cx.open_url(&url),
                    HostMessage::Action(HostAction::ShowQa | HostAction::HideQa) => {}
                    HostMessage::Action(HostAction::OpenSystemSettings(pane)) => {
                        s.open_permission(&pane, cx)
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
                    #[cfg(target_os = "linux")]
                    HostMessage::TrayUnavailable => s.tray_active = false,
                    HostMessage::UsageChanged => {
                        if s.page == Page::Usage {
                            s.read_usage(cx);
                        }
                    }
                    HostMessage::Event(event) => s.event(*event, cx),
                    HostMessage::Reconcile(sequence) => s.reconcile(sequence, cx),
                    HostMessage::Refresh => s.reload(cx),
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

fn application(sender: async_channel::Sender<HostMessage>) -> Application {
    let app = Application::new().with_assets(widgets::Artwork);
    startup::mark(startup::Step::Platform);
    app.on_reopen(move |_| {
        let _ = sender.try_send(HostMessage::Action(HostAction::ShowMain));
    });
    app
}

pub fn run(desktop: Desktop) -> Result<()> {
    startup::mark(startup::Step::Host);
    application(desktop.messages.clone()).run(move |cx| {
        startup::mark(startup::Step::Window);
        gpui_component::init(cx);
        if let Err(e) = awake(Arc::new(desktop), None, cx) {
            eprintln!("OpenLess startup: {e:#}");
            cx.quit();
        }
    });
    Ok(())
}

pub fn bootstrap(
    messages: async_channel::Sender<HostMessage>,
    connect: impl FnOnce() -> Result<Desktop> + Send + 'static,
) -> Result<()> {
    let (send, inbox) = async_channel::bounded(1);
    std::thread::Builder::new()
        .name("openless-startup".into())
        .spawn(move || {
            let result = connect();
            startup::mark(startup::Step::Host);
            let _ = send.send_blocking(result);
        })?;
    application(messages).run(move |cx| {
        startup::mark(startup::Step::Window);
        gpui_component::init(cx);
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
                    screen = cx
                        .update(|cx| startup::window(None, false, cx))
                        .ok()
                        .and_then(Result::ok);
                    wait.await
                }
            };
            let _ = cx.update(move |cx| {
                let result = result
                    .map_err(anyhow::Error::from)
                    .and_then(|value| value)
                    .and_then(|desktop| awake(Arc::new(desktop), screen, cx));
                if let Err(e) = result {
                    log::error!("Startup: {e:#}");
                    if let Err(error) = startup::window(screen, true, cx) {
                        eprintln!("OpenLess startup failed: {error}");
                        cx.quit();
                    }
                }
            });
        })
        .detach();
    });
    Ok(())
}
