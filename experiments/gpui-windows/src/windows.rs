mod native;

use std::{
    io::Write,
    path::PathBuf,
    time::{Duration, Instant},
};

use global_hotkey::{
    GlobalHotKeyEvent, GlobalHotKeyManager, HotKeyState,
    hotkey::{Code, HotKey, Modifiers},
};
use gpui_kit::{
    App, AsyncApp, Bounds, Context, Entity, IntoElement, Render, Window,
    WindowBackgroundAppearance, WindowBounds, WindowHandle, WindowKind, WindowOptions, component,
    div, prelude::*, px, rgb, size,
};
use tray_icon::{
    Icon, TrayIcon, TrayIconBuilder,
    menu::{CheckMenuItem, Menu, MenuEvent, MenuItem},
};

use crate::{Demo, Entry, MOCK_TEXT, TITLE, dictation::Phase, open_main};
use native::{InsertAttempt, NativeOverlay, Target};

const RECORD: &str = "Ctrl+Alt+F8";
const CANCEL: &str = "Ctrl+Alt+F9";
const READY: &str = "模拟听写  ·  Ctrl+Alt+F8 开始 / 停止  ·  Ctrl+Alt+F9 取消";
const OVERLAY_SIZE: (f32, f32) = (290., 64.);
const MOCK_TRANSCRIPTION_TIME: Duration = Duration::from_millis(650);
const MODIFIER_RETRY_INTERVAL: Duration = Duration::from_millis(40);

enum Event {
    Toggle(Option<Target>),
    Finish,
    Cancel,
    Complete(u64),
    ShowMain,
    TogglePassthrough,
    Quit,
}

struct Session {
    id: u64,
    target: Option<Target>,
    phase: Phase,
    started: Instant,
    seconds: f64,
}

struct Runtime {
    main: WindowHandle<component::Root>,
    model: Entity<Demo>,
    overlay: Option<Overlay>,
    events: async_channel::Sender<Event>,
    passthrough: bool,
    session: Option<Session>,
    sequence: u64,
    _hotkeys: Option<GlobalHotKeyManager>,
    tray: Option<TrayIcon>,
    tray_toggle: Option<CheckMenuItem>,
}

fn register_shortcuts(
    events: &async_channel::Sender<Event>,
) -> Result<GlobalHotKeyManager, String> {
    let manager = GlobalHotKeyManager::new().map_err(|error| {
        log(&format!("hotkey manager initialization failed: {error}"));
        "无法初始化全局快捷键".to_owned()
    })?;
    let record = HotKey::new(Some(Modifiers::CONTROL | Modifiers::ALT), Code::F8);
    let cancel = HotKey::new(Some(Modifiers::CONTROL | Modifiers::ALT), Code::F9);
    for (key, name) in [(record, RECORD), (cancel, CANCEL)] {
        if let Err(error) = manager.register(key) {
            log(&format!("hotkey registration failed: {name} · {error}"));
            return Err(match error {
                global_hotkey::Error::AlreadyRegistered(_) => {
                    format!("无法注册快捷键 {name} · 已被其他程序占用")
                }
                _ => format!("无法注册快捷键 {name}"),
            });
        }
    }
    let events = events.clone();
    GlobalHotKeyEvent::set_event_handler(Some(move |event: GlobalHotKeyEvent| {
        if event.state == HotKeyState::Pressed {
            if event.id == record.id() {
                let _ = events.try_send(Event::Toggle(Target::capture()));
            } else if event.id == cancel.id() {
                let _ = events.try_send(Event::Cancel);
            }
        }
    }));
    Ok(manager)
}

fn create_tray(events: &async_channel::Sender<Event>) -> Result<(TrayIcon, CheckMenuItem), String> {
    let show = MenuItem::new("打开 OpenLess", true, None);
    let toggle = CheckMenuItem::new("悬浮窗鼠标穿透", true, false, None);
    let quit = MenuItem::new("退出", true, None);
    let menu = Menu::new();
    menu.append_items(&[&show, &toggle, &quit])
        .map_err(|error| error.to_string())?;
    let (show_id, toggle_id, quit_id) = (show.id().clone(), toggle.id().clone(), quit.id().clone());
    let events = events.clone();
    MenuEvent::set_event_handler(Some(move |event: MenuEvent| {
        let action = if event.id == show_id {
            Event::ShowMain
        } else if event.id == toggle_id {
            Event::TogglePassthrough
        } else if event.id == quit_id {
            Event::Quit
        } else {
            return;
        };
        let _ = events.try_send(action);
    }));
    let mut pixels = Vec::with_capacity(32 * 32 * 4);
    for y in 0i32..32 {
        for x in 0i32..32 {
            let bar_height = [5, 9, 12, 8, 4]
                .get(((x - 5).max(0) / 5) as usize)
                .copied()
                .unwrap_or(0);
            let on = (5..28).contains(&x) && (x - 5) % 5 < 3 && (y - 16).abs() < bar_height;
            pixels.extend_from_slice(if on {
                &[255, 255, 255, 255]
            } else {
                &[37, 99, 235, 255]
            });
        }
    }
    let icon = Icon::from_rgba(pixels, 32, 32).map_err(|error| error.to_string())?;
    let tray = TrayIconBuilder::new()
        .with_icon(icon)
        .with_tooltip(TITLE)
        .with_menu(Box::new(menu))
        .build()
        .map_err(|error| error.to_string())?;
    Ok((tray, toggle))
}

pub fn start(main: WindowHandle<component::Root>, model: Entity<Demo>, cx: &mut App) {
    let (events, receiver) = async_channel::unbounded();
    let hotkeys = register_shortcuts(&events);
    let tray_result = create_tray(&events);
    let mut status = READY.to_owned();
    if let Err(error) = &hotkeys {
        status = error.clone();
    }
    if let Err(error) = &tray_result {
        log(&format!("tray creation failed: {error}"));
        status.push_str(" · 系统托盘启动失败");
    }
    model.update(cx, |model, cx| {
        model.status = status.into();
        cx.notify();
    });
    let (tray, tray_toggle) = tray_result
        .map(|(tray, toggle)| (Some(tray), Some(toggle)))
        .unwrap_or_default();
    if tray.is_none() {
        let close_events = events.clone();
        let _ = main.update(cx, |_, window, cx| {
            window.on_window_should_close(cx, move |_, _| {
                let _ = close_events.try_send(Event::Quit);
                true
            });
        });
    }
    log(concat!("demo started version=", env!("CARGO_PKG_VERSION")));
    let mut runtime = Runtime {
        main,
        model,
        overlay: None,
        events,
        passthrough: false,
        session: None,
        sequence: 0,
        _hotkeys: hotkeys.ok(),
        tray,
        tray_toggle,
    };
    cx.spawn(async move |cx| {
        while let Ok(event) = receiver.recv().await {
            if let Event::Toggle(target) = &event
                && runtime.session.is_none()
            {
                runtime.begin(*target, cx);
                continue;
            }
            if cx.update(|cx| runtime.handle(event, cx)) {
                break;
            }
        }
    })
    .detach();
}

impl Runtime {
    fn handle(&mut self, event: Event, cx: &mut App) -> bool {
        match event {
            Event::Toggle(_) | Event::Finish => self.finish(cx),
            Event::Cancel => self.cancel(cx),
            Event::Complete(id) => self.complete(id, cx),
            Event::ShowMain => {
                if self
                    .main
                    .update(cx, |_, window, _| window.activate_window())
                    .is_err()
                {
                    match open_main(self.model.clone(), cx) {
                        Ok(main) => self.main = main,
                        Err(error) => startup_error(&error.to_string()),
                    }
                }
            }
            Event::TogglePassthrough => {
                let requested = !self.passthrough;
                if let Some(overlay) = &self.overlay {
                    match overlay.native.set_passthrough(requested) {
                        Ok(()) => {
                            self.passthrough = requested;
                            let _ = overlay.window.update(cx, |view, _, cx| {
                                view.passthrough = requested;
                                cx.notify();
                            });
                        }
                        Err(error) => {
                            log(&format!("overlay passthrough failed: {error}"));
                            self.set_status(format!("无法切换悬浮窗鼠标穿透 · {error}"), cx);
                        }
                    }
                } else {
                    self.passthrough = requested;
                }
                if let Some(toggle) = &self.tray_toggle {
                    toggle.set_checked(self.passthrough);
                }
                log(&format!("overlay passthrough: {}", self.passthrough));
            }
            Event::Quit => {
                if let Some(overlay) = &self.overlay {
                    overlay.native.hide();
                }
                self.tray.take();
                log("quit");
                cx.quit();
                return true;
            }
        }
        false
    }

    fn begin(&mut self, target: Option<Target>, cx: &mut AsyncApp) {
        self.sequence += 1;
        let result = self.show_overlay(target, cx);
        if let Err(error) = result {
            log(&format!("overlay show failed: {error}"));
            cx.update(|cx| self.set_status(format!("无法显示听写悬浮窗 · {error}"), cx));
            return;
        }
        log(&format!(
            "recording id={} target={target:?} current={:?}",
            self.sequence,
            Target::capture()
        ));
        self.session = Some(Session {
            id: self.sequence,
            target,
            phase: Phase::Recording,
            started: Instant::now(),
            seconds: 0.,
        });
        cx.update(|cx| self.set_status("录音中…", cx));
    }

    fn finish(&mut self, cx: &mut App) {
        let Some(session) = self.session.as_mut() else {
            return;
        };
        if !matches!(session.phase, Phase::Recording) {
            log(&format!(
                "stop ignored id={} transcription already requested",
                session.id
            ));
            return;
        }
        session.phase = Phase::Transcribing;
        session.seconds = session.started.elapsed().as_secs_f64();
        let id = session.id;
        log(&format!(
            "transcribing id={id} current={:?}",
            Target::capture()
        ));
        self.show_phase(Phase::Transcribing, cx);
        self.schedule_completion(id, MOCK_TRANSCRIPTION_TIME, cx);
    }

    fn schedule_completion(&self, id: u64, delay: Duration, cx: &mut App) {
        let events = self.events.clone();
        let timer = cx.background_executor().timer(delay);
        cx.spawn(async move |_| {
            timer.await;
            let _ = events.try_send(Event::Complete(id));
        })
        .detach();
    }

    fn cancel(&mut self, cx: &mut App) {
        if let Some(session) = self.session.take() {
            if let Some(overlay) = &self.overlay {
                overlay.native.hide();
            }
            log(&format!(
                "cancelled id={} current={:?}",
                session.id,
                Target::capture()
            ));
            self.set_status("已取消", cx);
        }
    }

    fn complete(&mut self, id: u64, cx: &mut App) {
        let Some(session) = self.session.as_mut().filter(|session| session.id == id) else {
            return;
        };
        let now = Instant::now();
        let result = match session.target {
            None => Err("未检测到外部输入目标".to_owned()),
            Some(_) if session.phase.writeback_expired(now) => Err("等待松开修饰键超时".to_owned()),
            Some(target) => match target.insert(MOCK_TEXT) {
                InsertAttempt::Sent => Ok(()),
                InsertAttempt::Blocked(error) => Err(error),
                InsertAttempt::ModifiersHeld => {
                    if matches!(session.phase, Phase::Transcribing) {
                        let waiting = Phase::wait_for_modifiers(now);
                        session.phase = waiting;
                        log(&format!("waiting for modifiers id={id}"));
                        self.show_phase(waiting, cx);
                    }
                    self.schedule_completion(id, MODIFIER_RETRY_INTERVAL, cx);
                    return;
                }
            },
        };
        let session = self.session.take().expect("session checked above");
        if let Some(overlay) = &self.overlay {
            overlay.native.hide();
        }
        let (label, status) = match &result {
            Ok(()) => ("已发送", "已向目标应用发送文字".to_owned()),
            Err(error) => ("已保留", format!("{error} · 结果已保留在最近识别")),
        };
        log(&format!(
            "complete id={id} target={:?} current={:?} result={result:?}",
            session.target,
            Target::capture()
        ));
        self.model.update(cx, |model, cx| {
            model.status = status.into();
            model.history.insert(
                0,
                Entry {
                    text: MOCK_TEXT,
                    time: "刚刚".into(),
                    status: label,
                    today: true,
                    seconds: session.seconds,
                },
            );
            model.history.truncate(200);
            cx.notify();
        });
    }

    fn show_phase(&self, phase: Phase, cx: &mut App) {
        if let Some(overlay) = &self.overlay {
            let _ = overlay.window.update(cx, |view, _, cx| {
                view.phase = phase;
                cx.notify();
            });
        }
        self.set_status(phase.label(), cx);
    }

    fn set_status(&self, status: impl Into<gpui_kit::SharedString>, cx: &mut App) {
        self.model.update(cx, |model, cx| {
            model.status = status.into();
            cx.notify();
        });
    }

    fn show_overlay(&mut self, target: Option<Target>, cx: &mut AsyncApp) -> Result<(), String> {
        if self.overlay.is_none() {
            self.overlay = Some(cx.update(|cx| Overlay::new(self.events.clone(), cx))?);
        }
        let overlay = self.overlay.as_ref().unwrap();
        cx.update(|cx| {
            overlay.window.update(cx, |view, _, cx| {
                view.phase = Phase::Recording;
                view.passthrough = self.passthrough;
                cx.notify();
            })
        })
        .map_err(|error| error.to_string())?;
        overlay.native.set_passthrough(self.passthrough)?;
        // SetWindowPos and ShowWindow can call into GPUI synchronously via
        // WM_SIZE and WM_SHOWWINDOW. Keep the app available for those callbacks.
        overlay.native.show(target)?;
        let id = self.sequence;
        let update = cx.update(|cx| {
            overlay.window.update(cx, |_, window, cx| {
                window.bounds_changed(cx);
                let size = window.viewport_size();
                log(&format!(
                    "overlay viewport id={id} logical={}x{} scale={}",
                    size.width,
                    size.height,
                    window.scale_factor()
                ));
                window.on_next_frame(move |_, _| {
                    log(&format!("overlay frame callback id={id}"));
                });
            })
        });
        if let Err(error) = update {
            overlay.native.hide();
            return Err(error.to_string());
        }
        overlay.native.request_paint();
        Ok(())
    }
}

struct Overlay {
    window: WindowHandle<Capsule>,
    native: NativeOverlay,
}

impl Overlay {
    fn new(events: async_channel::Sender<Event>, cx: &mut App) -> Result<Self, String> {
        let bounds = Bounds::centered(None, size(px(OVERLAY_SIZE.0), px(OVERLAY_SIZE.1)), cx);
        let window = cx
            .open_window(
                WindowOptions {
                    window_bounds: Some(WindowBounds::Windowed(bounds)),
                    titlebar: None,
                    focus: false,
                    show: false,
                    kind: WindowKind::PopUp,
                    is_movable: false,
                    is_resizable: false,
                    is_minimizable: false,
                    inactive_frame_interval: None,
                    window_background: WindowBackgroundAppearance::Transparent,
                    ..Default::default()
                },
                |_, cx| {
                    cx.new(|_| Capsule {
                        phase: Phase::Recording,
                        passthrough: false,
                        events,
                    })
                },
            )
            .map_err(|error| error.to_string())?;
        let native = window
            .update(cx, |_, window, _| NativeOverlay::new(window))
            .map_err(|error| error.to_string())?;
        match native {
            Ok(native) => Ok(Self { window, native }),
            Err(error) => {
                let _ = window.update(cx, |_, window, _| window.remove_window());
                Err(error)
            }
        }
    }
}

struct Capsule {
    phase: Phase,
    passthrough: bool,
    events: async_channel::Sender<Event>,
}

impl Render for Capsule {
    fn render(&mut self, _: &mut Window, _: &mut Context<Self>) -> impl IntoElement {
        let recording = matches!(self.phase, Phase::Recording);
        let wave = div().flex().items_center().gap(px(2.)).children(
            [6., 12., 18., 10., 6.].into_iter().map(|height| {
                div()
                    .w(px(3.))
                    .h(px(if recording { height } else { 6. }))
                    .rounded_full()
                    .bg(rgb(if recording { 0xff736c } else { 0x74b7ff }))
            }),
        );
        let finish = self.events.clone();
        let cancel = self.events.clone();
        div()
            .size_full()
            .flex()
            .items_center()
            .justify_center()
            .p(px(7.))
            .child(
                div()
                    .w_full()
                    .h(px(42.))
                    .flex()
                    .items_center()
                    .gap_2()
                    .px_3()
                    .rounded_full()
                    .bg(rgb(0x18181b))
                    .text_color(rgb(0xfafafa))
                    .text_sm()
                    .shadow_md()
                    .child(wave)
                    .child(div().flex_1().child(self.phase.label()))
                    .when(self.passthrough, |capsule| {
                        capsule.child(div().text_xs().text_color(rgb(0xd4d4d8)).child(RECORD))
                    })
                    .when(!self.passthrough, |capsule| {
                        capsule
                            .when(recording, |capsule| {
                                capsule.child(capsule_button("停止").on_click(move |_, _, _| {
                                    let _ = finish.try_send(Event::Finish);
                                }))
                            })
                            .child(capsule_button("取消").on_click(move |_, _, _| {
                                let _ = cancel.try_send(Event::Cancel);
                            }))
                    }),
            )
    }
}

fn capsule_button(label: &'static str) -> gpui_kit::Stateful<gpui_kit::Div> {
    div()
        .id(label)
        .cursor_pointer()
        .px_2()
        .py_1()
        .rounded_full()
        .bg(rgb(0x3f3f46))
        .hover(|style| style.bg(rgb(0x52525b)))
        .child(label)
}

fn log_path() -> PathBuf {
    let dir = std::env::var_os("LOCALAPPDATA")
        .map(PathBuf::from)
        .unwrap_or_else(std::env::temp_dir)
        .join("OpenLess GPUI Demo");
    let _ = std::fs::create_dir_all(&dir);
    dir.join("demo.log")
}

fn log(message: &str) {
    if let Ok(mut file) = std::fs::OpenOptions::new()
        .create(true)
        .append(true)
        .open(log_path())
    {
        let instant = std::time::SystemTime::now()
            .duration_since(std::time::UNIX_EPOCH)
            .unwrap_or_default();
        let line = format!(
            "{}.{:03} pid={} {message}\n",
            instant.as_secs(),
            instant.subsec_millis(),
            std::process::id(),
        );
        let _ = file.write_all(line.as_bytes());
    }
}

struct GpuiLogger;

impl log::Log for GpuiLogger {
    fn enabled(&self, metadata: &log::Metadata<'_>) -> bool {
        metadata.level() <= log::Level::Warn && metadata.target().starts_with("gpui")
    }

    fn log(&self, record: &log::Record<'_>) {
        if self.enabled(record.metadata()) {
            log(&format!(
                "{} {}: {}",
                record.level(),
                record.target(),
                record.args()
            ));
        }
    }

    fn flush(&self) {}
}

pub fn prepare_process() {
    if log::set_logger(&GpuiLogger).is_ok() {
        log::set_max_level(log::LevelFilter::Warn);
    }
    std::panic::set_hook(Box::new(|panic| log(&format!("panic: {panic}"))));
    native::enable_per_monitor_dpi();
}

pub fn startup_error(error: &str) {
    log(&format!("window error: {error}"));
    native::message_box(error);
}
