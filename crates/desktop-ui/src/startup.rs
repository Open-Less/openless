use crate::{locale::Language, widgets::*};
use gpui::{prelude::*, *};
use gpui_component::{Root, spinner::Spinner};
#[derive(Clone, Copy, PartialEq, Eq)]
pub(super) enum Status {
    Loading,
    Failed,
    #[cfg(windows)]
    MigrationBlocked,
}

struct Waiting {
    status: Status,
    keychain: bool,
    #[cfg(target_os = "macos")]
    _watch: Option<Task<()>>,
}

impl Waiting {
    fn new(status: Status, _cx: &mut Context<Self>) -> Self {
        Self {
            status,
            keychain: false,
            #[cfg(target_os = "macos")]
            _watch: (status == Status::Loading).then(|| {
                _cx.spawn(async move |view, cx| {
                    Timer::after(std::time::Duration::from_millis(1200)).await;
                    let mut reads = openless_core::startup::CredentialActivity::subscribe();
                    while let Some(busy) = reads.next_busy().await {
                        if view
                            .update(cx, |s, cx| {
                                if s.keychain != busy {
                                    s.keychain = busy;
                                    cx.notify();
                                }
                            })
                            .is_err()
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
        let contents = if self.status != Status::Loading {
            let mapped = crate::error_map::map_error(&lang, ErrorScope::Startup, "");
            let description = mapped.description;
            #[cfg(windows)]
            let description = if self.status == Status::MigrationBlocked {
                if lang.code.starts_with("zh") {
                    "无法将 OpenLess 数据从 Roaming 安全迁移到 Local。请退出旧版，备份两个目录，检查文件冲突和访问权限后重试。没有合并或覆盖原文件。".into()
                } else {
                    "OpenLess could not safely move data from Roaming to Local. Quit the old version, back up both folders and check for conflicts or access errors before retrying. No files were merged or overwritten.".into()
                }
            } else {
                description
            };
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
                    .description(description)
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
        crate::access::root(contents, self.status != Status::Loading)
    }
}
pub(super) fn window(
    existing: Option<WindowHandle<Root>>,
    status: Status,
    cx: &mut App,
) -> anyhow::Result<WindowHandle<Root>> {
    if let Some(win) = existing {
        win.update(cx, |_, w, cx| {
            let message = cx.new(|cx| Waiting::new(status, cx));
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
        let message = cx.new(|cx| Waiting::new(status, cx));
        cx.new(|cx| Root::new(message, w, cx))
    })?;
    #[cfg(any(target_os = "macos", windows))]
    let _ = window.update(cx, |_, w, cx| {
        crate::window_manager::present_main_window(w, initial_bounds, cx)
    });
    cx.activate(true);
    Ok(window)
}
