#![cfg_attr(windows, windows_subsystem = "windows")]

#[cfg(any(windows, test))]
mod dictation;
#[cfg(any(windows, test))]
mod keyboard_layout;
mod overview;
#[cfg(windows)]
mod windows;

use gpui_kit::{
    App, Application, Bounds, Entity, QuitMode, SharedString, TitlebarOptions, WindowBounds,
    WindowHandle, WindowOptions, component, prelude::*, px, size,
};

use overview::Overview;

const TITLE: &str = "OpenLess Demo";
#[cfg(windows)]
const MOCK_TEXT: &str = "OpenLess 模拟听写，测试 123 🎙️。";

struct Demo {
    status: SharedString,
    history: Vec<Entry>,
}

#[derive(Clone)]
struct Entry {
    text: &'static str,
    time: String,
    status: &'static str,
    today: bool,
    seconds: f64,
}

impl Demo {
    fn new() -> Self {
        let fixtures = [
            ("先把今天的会议纪要整理一下，下午发给团队。", "16:42"),
            ("The first draft is ready for review.", "14:28"),
            ("更新 Windows 和 macOS 的测试计划。", "11:36"),
            ("打开文档，补充一下本周的进度。", "10:18"),
            ("周五之前确认新版本的交付时间。", "09:54"),
            ("保留原来的标点，以及 English 和 emoji ✨。", "09:12"),
        ];
        Self {
            status: "模拟数据".into(),
            history: (0..96)
                .map(|index| {
                    let (text, time) = fixtures[index % fixtures.len()];
                    Entry {
                        text,
                        time: if index < fixtures.len() {
                            time.into()
                        } else {
                            format!("{} 天前 · {time}", index / fixtures.len())
                        },
                        status: "听写",
                        today: index < fixtures.len(),
                        seconds: [12.2, 3.2, 10.8, 8.9, 8.5, 8.0][index % fixtures.len()],
                    }
                })
                .collect(),
        }
    }
}

fn open_main(model: Entity<Demo>, cx: &mut App) -> gpui_kit::Result<WindowHandle<component::Root>> {
    let bounds = Bounds::centered(None, size(px(1140.), px(760.)), cx);
    cx.open_window(
        WindowOptions {
            window_bounds: Some(WindowBounds::Windowed(bounds)),
            window_min_size: Some(size(px(400.), px(400.))),
            titlebar: Some(TitlebarOptions {
                title: Some(TITLE.into()),
                ..Default::default()
            }),
            ..Default::default()
        },
        |window, cx| {
            let view = cx.new(|cx| Overview::new(model, cx));
            cx.new(|cx| component::Root::new(view, window, cx))
        },
    )
}

fn main() {
    #[cfg(windows)]
    windows::prepare_process();

    let app: Application = gpui_kit::application().with_assets(gpui_kit::assets::AllAssets);
    app.with_quit_mode(if cfg!(windows) {
        QuitMode::Explicit
    } else {
        QuitMode::LastWindowClosed
    })
    .run(|cx| {
        component::init(cx);
        component::set_locale("zh-CN");
        let model = cx.new(|_| Demo::new());
        match open_main(model.clone(), cx) {
            Ok(main) => {
                #[cfg(windows)]
                windows::start(main, model, cx);
                #[cfg(not(windows))]
                {
                    let _ = main;
                    cx.activate(true);
                }
            }
            Err(error) => {
                #[cfg(windows)]
                windows::startup_error(&error.to_string());
                #[cfg(not(windows))]
                eprintln!("{error:#}");
                cx.quit();
            }
        }
    });
}
