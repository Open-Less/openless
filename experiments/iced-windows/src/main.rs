#![cfg_attr(not(debug_assertions), windows_subsystem = "windows")]
#[cfg(windows)]
mod platform;
mod session;
#[cfg(not(windows))]
compile_error!("This isolated framework probe targets Windows only.");

use iced::widget::{button, column, container, row, scrollable, text, text_input};
use iced::{window, Element, Fill, Size, Subscription, Task, Theme};
use raw_window_handle::RawWindowHandle;
use session::{Phase, Session};
use std::{
    io::Write,
    time::{Duration, Instant},
};

fn main() -> iced::Result {
    iced::daemon(App::new, App::update, App::view)
        .title(App::title)
        .subscription(App::subscription)
        .theme(|_: &App, _| Theme::Light)
        .scale_factor(|app: &App, _| app.scale)
        .default_font(iced::Font::with_name("Microsoft YaHei UI"))
        .run()
}

#[derive(Debug, Clone)]
enum Message {
    Tick,
    Opened(window::Id),
    WindowReady(window::Id, Result<usize, String>),
    OverlayReady(Result<usize, String>),
    Close(window::Id),
    Cancel,
    Ask,
    AskInput(String),
    Reply,
    MockInput(String),
    Scale,
    Language,
    Copy(String),
}

/// Programmatic popup API owns creation, parameters, results and disposal.
struct Popups {
    overlay: window::Id,
    raw: Option<usize>,
    ask: Option<window::Id>,
}
impl Popups {
    fn new() -> (Self, Task<Message>) {
        let (overlay, task) = window::open(window::Settings {
            size: Size::new(440., 168.),
            visible: false,
            decorations: false,
            resizable: false,
            level: window::Level::AlwaysOnTop,
            exit_on_close_request: false,
            platform_specific: window::settings::PlatformSpecific {
                skip_taskbar: true,
                ..Default::default()
            },
            ..Default::default()
        });
        (
            Self {
                overlay,
                raw: None,
                ask: None,
            },
            task.map(Message::Opened),
        )
    }
    fn show(&self, target: usize) -> Result<(), String> {
        platform::show_overlay(self.raw.ok_or("Overlay not ready")?, target)
    }
    fn hide(&self) {
        if let Some(raw) = self.raw {
            platform::hide(raw);
        }
    }
    fn ask(&mut self) -> Task<Message> {
        if let Some(id) = self.ask {
            return window::gain_focus(id);
        }
        let (id, task) = window::open(window::Settings {
            size: Size::new(560., 400.),
            min_size: Some(Size::new(340., 260.)),
            exit_on_close_request: false,
            ..Default::default()
        });
        self.ask = Some(id);
        task.map(Message::Opened)
    }
    fn close_ask(&mut self) -> Task<Message> {
        self.ask
            .take()
            .map(window::close)
            .unwrap_or_else(Task::none)
    }
}

struct App {
    main: window::Id,
    popups: Popups,
    hotkeys: platform::Hotkeys,
    session: Session,
    deadline: Option<(u64, Instant)>,
    status: String,
    mock: String,
    history: Vec<String>,
    question: String,
    answer: String,
    scale: f32,
    chinese: bool,
    log: Option<std::fs::File>,
    target: Option<platform::Target>,
}

impl App {
    fn new() -> (Self, Task<Message>) {
        let report = std::env::var_os("OPENLESS_PROBE_REPORT").unwrap_or_else(|| {
            std::env::temp_dir()
                .join(format!("openless-iced-probe-{}.jsonl", std::process::id()))
                .into_os_string()
        });
        let log = Some(report).and_then(|path| {
            std::fs::OpenOptions::new()
                .create(true)
                .append(true)
                .open(path)
                .ok()
        });
        let (main, task) = window::open(window::Settings {
            size: Size::new(840., 700.),
            min_size: Some(Size::new(400., 360.)),
            exit_on_close_request: false,
            ..Default::default()
        });
        let (popups, overlay_task) = Popups::new();
        (
            Self {
                main,
                popups,
                hotkeys: platform::Hotkeys::new(),
                session: Session::default(),
                deadline: None,
                status: "准备浮窗中".into(),
                mock: "你好，OpenLess Iced! 🦀".into(),
                history: vec![
                    "Mock · 今天的会议改到下午三点。".into(),
                    "Mock · Please review the Windows demo.".into(),
                ],
                question: String::new(),
                answer: String::new(),
                scale: 1.,
                chinese: true,
                log,
                target: None,
            },
            Task::batch([task.map(Message::Opened), overlay_task]),
        )
    }
    fn record(&mut self, event: &str, detail: &str) {
        if let Some(log) = &mut self.log {
            let _ = writeln!(
                log,
                "{}",
                serde_json::json!({"event":event, "detail":detail,
                "generation": self.session.generation, "target":self.session.target,
                "focus":self.target.map(|target| target.focus),
                "timestamp_ms": std::time::SystemTime::now().duration_since(std::time::UNIX_EPOCH).unwrap_or_default().as_millis(),
                "foreground":platform::foreground()})
            );
            let _ = log.flush();
        }
    }
    fn begin(&mut self, target: Option<platform::Target>, rewrite: bool) {
        if self.session.phase != Phase::Idle {
            self.cancel();
            return;
        }
        let Some(target) = target else {
            self.status = self
                .label("Focus an external text field first", "请先聚焦外部输入框")
                .into();
            return;
        };
        if let Err(e) = self.popups.show(target.window) {
            self.status = e;
            return;
        }
        self.target = Some(target);
        let value = if rewrite {
            "Mock rewritten selection / 模拟改写结果".into()
        } else {
            self.mock.clone()
        };
        let g = self.session.start(target.window, value);
        self.deadline = Some((g, Instant::now() + Duration::from_secs(3)));
        self.status = self.label("Recording · mock", "录音中 · 模拟").into();
        self.record("recording", "overlay shown");
    }
    fn cancel(&mut self) {
        self.session.cancel();
        self.deadline = None;
        self.popups.hide();
        self.status = self.label("Cancelled", "已取消").into();
        self.record("cancelled", "no insertion");
        self.target = None;
    }
    fn update(&mut self, message: Message) -> Task<Message> {
        match message {
            Message::Opened(id) if id == self.popups.overlay => {
                return window::run(id, |w| {
                    let handle = w.window_handle().map_err(|e| e.to_string())?;
                    if let RawWindowHandle::Win32(handle) = handle.as_raw() {
                        let raw = handle.hwnd.get() as usize;
                        platform::configure_overlay(raw)?;
                        Ok(raw)
                    } else {
                        Err("Expected Win32 window".into())
                    }
                })
                .map(Message::OverlayReady);
            }
            Message::OverlayReady(result) => match result {
                Ok(raw) => {
                    self.popups.raw = Some(raw);
                    self.status = self.label("Ready", "就绪").into();
                    self.record("ready", &raw.to_string());
                }
                Err(e) => {
                    self.status = e.clone();
                    self.record("error", &e);
                }
            },
            Message::Tick => {
                while let Ok(event) = self.hotkeys.events.try_recv() {
                    match event {
                        platform::NativeEvent::Hotkey(8, target) => self.begin(target, false),
                        platform::NativeEvent::Hotkey(9, _) => self.cancel(),
                        platform::NativeEvent::Hotkey(10, _) => return self.popups.ask(),
                        platform::NativeEvent::Hotkey(11, target) => self.begin(target, true),
                        platform::NativeEvent::Ready => {
                            self.record("hotkeys_ready", "F8/F9/F10/F11")
                        }
                        platform::NativeEvent::Error(e) => {
                            self.status = e.clone();
                            self.record("error", &e);
                        }
                        _ => {}
                    }
                }
                if let Some((g, deadline)) = self.deadline {
                    if Instant::now() >= deadline && self.session.advance(g) {
                        match self.session.phase {
                            Phase::Transcribing | Phase::Polishing => {
                                self.status = match self.session.phase {
                                    Phase::Transcribing => {
                                        self.label("Transcribing · mock", "转写中 · 模拟")
                                    }
                                    _ => self.label("Polishing · mock", "润色中 · 模拟"),
                                }
                                .into();
                                self.record("phase", &format!("{:?}", self.session.phase));
                                self.deadline =
                                    Some((g, Instant::now() + Duration::from_millis(600)));
                            }
                            Phase::Idle => {
                                self.deadline = None;
                                self.popups.hide();
                                let value = self.session.text.clone();
                                let result = self
                                    .target
                                    .ok_or_else(|| "Missing target".to_string())
                                    .and_then(|target| platform::insert(target, &value));
                                self.status = match result {
                                    Ok(()) => {
                                        self.record("input_sent", &value);
                                        self.label(
                                            "Sent · verify target text",
                                            "已发送 · 请核对目标文本",
                                        )
                                        .into()
                                    }
                                    Err(e) => {
                                        self.record("blocked", &e);
                                        e
                                    }
                                };
                                self.history.insert(0, value);
                                self.target = None;
                            }
                            _ => {}
                        }
                    }
                }
            }
            Message::Close(id) if id == self.main => {
                self.cancel();
                return iced::exit();
            }
            Message::Close(id) if Some(id) == self.popups.ask => return self.popups.close_ask(),
            Message::Close(_) => self.cancel(),
            Message::Cancel => self.cancel(),
            Message::Ask => return self.popups.ask(),
            Message::AskInput(q) => self.question = q,
            Message::Reply => {
                self.answer = format!("Mock: {}", self.question);
                self.record("ask", &self.answer.clone());
            }
            Message::MockInput(value) => self.mock = value,
            Message::Scale => {
                self.scale = if self.scale < 1.5 {
                    self.scale + 0.25
                } else {
                    1.
                }
            }
            Message::Language => self.chinese = !self.chinese,
            Message::Copy(value) => return iced::clipboard::write(value),
            Message::Opened(id) => {
                self.record("window_opened", &self.title(id));
                let ready = window::run(id, |w| {
                    let handle = w.window_handle().map_err(|e| e.to_string())?;
                    match handle.as_raw() {
                        RawWindowHandle::Win32(handle) => Ok(handle.hwnd.get() as usize),
                        _ => Err("Expected Win32 window".into()),
                    }
                })
                .map(move |raw| Message::WindowReady(id, raw));
                if Some(id) == self.popups.ask {
                    return Task::batch([ready, iced::widget::operation::focus("ask-question")]);
                }
                return ready;
            }
            Message::WindowReady(id, Ok(raw)) => {
                let event = if id == self.main {
                    "main_ready"
                } else {
                    "ask_ready"
                };
                self.record(event, &raw.to_string());
                if Some(id) == self.popups.ask {
                    return window::gain_focus(id)
                        .chain(iced::widget::operation::focus("ask-question"));
                }
            }
            Message::WindowReady(_, Err(error)) => self.record("error", &error),
        }
        Task::none()
    }
    fn title(&self, id: window::Id) -> String {
        if id == self.popups.overlay {
            "OpenLess · Voice"
        } else if Some(id) == self.popups.ask {
            "OpenLess · Ask"
        } else {
            "OpenLess · Iced Windows Probe"
        }
        .into()
    }
    fn subscription(&self) -> Subscription<Message> {
        Subscription::batch([
            iced::time::every(Duration::from_millis(40)).map(|_| Message::Tick),
            window::close_requests().map(Message::Close),
        ])
    }
    fn label<'a>(&self, english: &'a str, chinese: &'a str) -> &'a str {
        if self.chinese {
            chinese
        } else {
            english
        }
    }
    fn view(&self, id: window::Id) -> Element<'_, Message> {
        if id == self.popups.overlay {
            return container(scrollable(
                column![
                    text(&self.status).size(18),
                    button(text(self.label("Cancel", "取消"))).on_press(Message::Cancel),
                ]
                .spacing(8),
            ))
            .padding(16)
            .width(Fill)
            .height(Fill)
            .into();
        }
        if Some(id) == self.popups.ask {
            return container(scrollable(
                column![
                    text(self.label("Ask · mock", "问答 · 模拟")).size(24),
                    text_input(self.label("Question", "输入问题"), &self.question)
                        .id("ask-question")
                        .on_input(Message::AskInput)
                        .on_submit(Message::Reply),
                    button(text(self.label("Send", "发送"))).on_press(Message::Reply),
                    text(&self.answer),
                ]
                .spacing(16),
            ))
            .padding(20)
            .into();
        }
        let mut history = column![text(self.label("History", "历史记录")).size(22)].spacing(12);
        for entry in &self.history {
            history = history.push(
                container(
                    column![
                        text(entry),
                        button(text(self.label("Copy", "复制")))
                            .on_press(Message::Copy(entry.clone())),
                    ]
                    .spacing(6),
                )
                .padding(12)
                .width(Fill)
                .style(container::rounded_box),
            );
        }
        let content = column![
            text("OpenLess").size(32),
            text("Iced · Windows · Mock").size(14),
            row![button("中文 / EN").on_press(Message::Language),
                button(text(format!("{}%", (self.scale * 100.) as i32))).on_press(Message::Scale)].spacing(8),
            text(self.label("Mock transcript", "模拟识别结果")).size(20),
            text_input("", &self.mock).on_input(Message::MockInput),
            text(self.label("Ctrl + Alt + F8  ·  Voice\nCtrl + Alt + F9  ·  Cancel\nCtrl + Alt + F10 ·  Ask\nCtrl + Alt + F11 ·  Replace selection", "Ctrl + Alt + F8  ·  语音输入\nCtrl + Alt + F9  ·  取消\nCtrl + Alt + F10 ·  问答\nCtrl + Alt + F11 ·  替换选区")).size(16),
            row![button(text(self.label("Ask", "问答"))).on_press(Message::Ask),
                button(text(self.label("Cancel", "取消"))).on_press(Message::Cancel)].spacing(8),
            text(&self.status), history,
        ].spacing(18).width(Fill);
        container(scrollable(content))
            .padding(24)
            .width(Fill)
            .height(Fill)
            .into()
    }
}
