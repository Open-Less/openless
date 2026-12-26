use std::{sync::OnceLock, time::Instant};
static START: OnceLock<Instant> = OnceLock::new();
static TIMES: [OnceLock<u64>; 6] = [const { OnceLock::new() }; 6];
pub fn begin() {
    START.get_or_init(Instant::now);
}
#[derive(Copy, Clone, Debug)]
pub enum Step {
    Host,
    Platform,
    Window,
    Frame,
    Core,
    Data,
}
pub fn mark(step: Step) {
    TIMES[step as usize].get_or_init(|| {
        let us = START.get_or_init(Instant::now).elapsed().as_micros() as u64;
        log::debug!("Startup {step:?} {:.2} ms", us as f64 / 1000.);
        us
    });
}
pub fn times() -> [Option<u64>; 6] {
    std::array::from_fn(|i| TIMES[i].get().copied())
}

use crate::{locale::Language, widgets::*};
use gpui::{prelude::*, *};
use gpui_component::{Root, spinner::Spinner};
#[cfg(target_os = "macos")]
static KEYCHAIN_READS: std::sync::LazyLock<tokio::sync::watch::Sender<usize>> =
    std::sync::LazyLock::new(|| tokio::sync::watch::channel(0).0);

#[cfg(target_os = "macos")]
pub fn reading_keychain() -> Option<impl Drop> {
    struct Read;
    impl Drop for Read {
        fn drop(&mut self) {
            KEYCHAIN_READS.send_modify(|count| *count -= 1);
        }
    }
    TIMES[Step::Host as usize].get().is_none().then(|| {
        KEYCHAIN_READS.send_modify(|count| *count += 1);
        Read
    })
}

struct Waiting {
    failed: bool,
    keychain: bool,
    #[cfg(target_os = "macos")]
    _watch: Option<Task<()>>,
}

impl Waiting {
    fn new(failed: bool, _cx: &mut Context<Self>) -> Self {
        Self {
            failed,
            keychain: false,
            #[cfg(target_os = "macos")]
            _watch: (!failed).then(|| {
                _cx.spawn(async move |view, cx| {
                    Timer::after(std::time::Duration::from_millis(1200)).await;
                    let mut reads = KEYCHAIN_READS.subscribe();
                    loop {
                        let busy = *reads.borrow_and_update() > 0;
                        if view
                            .update(cx, |s, cx| {
                                if s.keychain != busy {
                                    s.keychain = busy;
                                    cx.notify();
                                }
                            })
                            .is_err()
                            || reads.changed().await.is_err()
                        {
                            break;
                        }
                    }
                })
            }),
        }
    }
}

impl Render for Waiting {
    fn render(&mut self, w: &mut Window, _: &mut Context<Self>) -> impl IntoElement {
        let p = Palette::new(matches!(
            w.appearance(),
            WindowAppearance::Dark | WindowAppearance::VibrantDark
        ));
        let lang = Language::new("system");
        let contents = if self.failed {
            let mapped = crate::error_map::map_error(&lang, ErrorScope::Startup, "");
            col()
                .size_full()
                .bg(p.bg)
                .child(
                    EmptyState::new(
                        "startup-failed",
                        EmptySize::Page,
                        EmptyKind::Failed,
                        p,
                        mapped.title,
                    )
                    .description(mapped.description)
                    .icon("circle-alert")
                    .primary(EmptyAction::new(
                        "quit-loader",
                        lang.t("common.close"),
                        |_, _, cx| cx.quit(),
                    )),
                )
                .child(drag_bar())
        } else {
            let status = if self.keychain {
                "desktop.keychainWait"
            } else {
                "common.loading"
            };
            col()
                .size_full()
                .items_center()
                .justify_center()
                .gap(dp(12.))
                .bg(p.bg)
                .child(img("app/logo.png").size(dp(64.)))
                .child(label("OpenLess", 20., p.ink).font_weight(FontWeight::SEMIBOLD))
                .when_else(
                    self.keychain,
                    |d| d.child(icon("lock", 16., p.secondary)),
                    |d| {
                        if crate::capsule::reduced_motion() {
                            d.child(icon("refresh", 16., p.secondary))
                        } else {
                            d.child(Spinner::new())
                        }
                    },
                )
                .child(
                    div()
                        .w_full()
                        .max_w(dp(380.))
                        .min_h(dp(62.))
                        .flex()
                        .items_center()
                        .justify_center()
                        .child(paragraph(lang.t(status), 13., p.muted).text_center()),
                )
                .child(
                    p.button("quit-loader", lang.t("common.cancel"))
                        .on_press(|_, _, cx| cx.quit()),
                )
                .child(drag_bar())
        };
        crate::access::root(contents, self.failed)
    }
}
pub(super) fn window(
    existing: Option<WindowHandle<Root>>,
    failed: bool,
    cx: &mut App,
) -> anyhow::Result<WindowHandle<Root>> {
    if let Some(win) = existing {
        win.update(cx, |_, w, cx| {
            let message = cx.new(|cx| Waiting::new(true, cx));
            w.replace_root(cx, |w, cx| Root::new(message, w, cx));
        })?;
        return Ok(win);
    }
    crate::window_manager::set_dock_visible(true);
    let options = crate::window_manager::main_window_options(None, cx);
    #[cfg(any(target_os = "macos", windows))]
    let initial_bounds = options.window_bounds;
    let window = cx.open_window(options, |w, cx| {
        crate::window_manager::register_main_window(w, cx);
        crate::access::attach(w, cx);
        w.on_window_should_close(cx, |_, cx| {
            cx.quit();
            true
        });
        let message = cx.new(|cx| Waiting::new(failed, cx));
        cx.new(|cx| Root::new(message, w, cx))
    })?;
    #[cfg(any(target_os = "macos", windows))]
    let _ = window.update(cx, |_, w, cx| {
        crate::window_manager::present_main_window(w, initial_bounds, cx)
    });
    cx.activate(true);
    Ok(window)
}
