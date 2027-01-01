use crate::{
    Desktop, HostMessage, MicrophonePreview, Platform, Transport,
    notifications::{NotifAction, NotifKind, NotificationSpec},
    shell::{MainShell, Page, Workspace},
    ui::{CompletionNotice, ToastTone},
    widgets::Artwork,
};
use anyhow::Result;
use gpui::{prelude::*, *};
use gpui_component::Root;
use openless_core::{
    BackendConfig, BackendDependencies, BackendError, BackendEventKind, HotkeyStatus,
    OpenLessBackend, RemoteInputErrorEvent, SettingsEffectFailure, SettingsEffectPlan,
    SettingsEffectReceipt, SettingsRuntime,
    shared_types::{HotkeyAdapterKind, HotkeyStatusState},
};
use std::{
    path::Path,
    rc::Rc,
    sync::{
        Arc,
        atomic::{AtomicUsize, Ordering},
    },
};

struct TestPlatform;

// Exercise the exact backdrop, window-close and keyboard handlers with a
// synthetic in-flight authorization. No OAuth credentials or network are used.
fn exercise_login_guard(ws: &mut Workspace, w: &mut Window, cx: &mut Context<Workspace>) {
    use crate::{actions::CloseGuardSpec, ui::DialogSpec};
    use std::cell::Cell;

    let stops = Rc::new(Cell::new(0));
    let count = stops.clone();
    ws.dialog(
        DialogSpec::new("Sign in", "Waiting for authorization", "Open GitHub")
            .submit_when(|_, _| false),
        w,
        cx,
        |_, _, _, _| panic!("a close attempt cannot submit the login dialog"),
    );
    let id = ws.modal_id();
    ws.dialog_close_guard(CloseGuardSpec {
        title: ws.t("marketplace.oauth.cancelConfirmTitle"),
        message: ws.t("marketplace.oauth.cancelConfirmBody"),
        keep_label: ws.t("marketplace.oauth.cancelConfirmKeep"),
        stop_label: ws.t("marketplace.oauth.cancelConfirmStop"),
        active: Rc::new(|_| true),
        on_stop: Rc::new(move |s, _, cx| {
            count.set(count.get() + 1);
            s.confirmed(cx);
        }),
    });
    let key = |value: &str| KeyDownEvent {
        keystroke: Keystroke::parse(value).unwrap(),
        is_held: false,
    };
    ws.cancel_dialog(w, cx);
    ws.cancel_dialog(w, cx);
    ws.key(&key("escape"), w, cx);
    assert!(ws.has_dialog());
    assert_eq!(ws.modal_id(), id);
    assert_eq!(stops.get(), 0);
    ws.key(&key("enter"), w, cx);
    assert!(ws.has_dialog(), "the default choice must continue sign-in");
    assert!(ws.guard_dialog_quit(cx));
    ws.check_dialog_quit(w, cx);
    ws.key(&key("enter"), w, cx);
    assert!(ws.has_dialog());
    assert_eq!(ws.modal_id(), id);
    assert_eq!(stops.get(), 0);
    ws.key(&key("escape"), w, cx);
    ws.key(&key("tab"), w, cx);
    let mut held = key("enter");
    held.is_held = true;
    ws.key(&held, w, cx);
    assert_eq!(stops.get(), 0);
    ws.key(&key("enter"), w, cx);
    assert_eq!(stops.get(), 1);
    assert!(!ws.has_dialog());
    println!("PASS guarded sign-in: outside click, Escape, close, continue and explicit cancel");
}

impl SettingsRuntime for TestPlatform {
    fn prepare(
        &self,
        _plan: &SettingsEffectPlan,
    ) -> std::result::Result<SettingsEffectReceipt, SettingsEffectFailure> {
        Ok(SettingsEffectReceipt::default())
    }
    fn commit(
        &self,
        _plan: &SettingsEffectPlan,
        _receipt: &mut SettingsEffectReceipt,
    ) -> std::result::Result<(), SettingsEffectFailure> {
        Ok(())
    }
    fn restore(
        &self,
        _plan: &SettingsEffectPlan,
        _receipt: &SettingsEffectReceipt,
    ) -> std::result::Result<(), BackendError> {
        Ok(())
    }
}

impl Platform for TestPlatform {
    #[cfg(windows)]
    fn vocabulary_bounds(
        &self,
        _observations: &[Option<u64>],
        _policy: openless_core::shared_types::VocabularySuggestionPosition,
        _size: [f64; 2],
    ) -> Option<windows::Win32::Foundation::RECT> {
        None
    }
    fn copy_fallback(&self, _text: &str) -> Result<()> {
        Ok(())
    }
    fn monitor(&self, _preview: MicrophonePreview) -> Result<()> {
        Ok(())
    }
    #[cfg(windows)]
    fn windows_ime(&self) -> openless_core::shared_types::WindowsImeStatus {
        openless_core::shared_types::WindowsImeStatus {
            state: openless_core::shared_types::WindowsImeInstallState::NotInstalled,
            using_tsf_backend: false,
            message: String::new(),
            dll_path: None,
        }
    }
    #[cfg(target_os = "linux")]
    fn linux_input(&self, _action: Option<(&str, bool)>) -> Result<serde_json::Value> {
        Ok(serde_json::json!({}))
    }
    #[cfg(target_os = "macos")]
    fn microphone_modes(&self) -> Result<()> {
        Ok(())
    }
    #[cfg(not(target_os = "linux"))]
    fn check_release(
        &self,
        _channel: openless_core::shared_types::UpdateChannel,
    ) -> futures_util::future::BoxFuture<'static, Result<Option<openless_core::updates::Release>>> {
        Box::pin(async { Ok(None) })
    }
    fn export_log(&self, _destination: &Path) -> Result<()> {
        Ok(())
    }
    fn cursor_context(
        &self,
    ) -> futures_util::future::BoxFuture<'static, Result<serde_json::Value>> {
        Box::pin(async { Ok(serde_json::json!({})) })
    }
    fn capture_shortcuts(&self, _active: bool) -> Result<()> {
        Ok(())
    }
    fn reference_feedback(&self, _id: openless_core::SessionId) -> (u32, Option<String>) {
        (0, None)
    }
    fn reveal_file(&self, _path: &std::path::Path) -> Result<()> {
        Ok(())
    }
    fn play(&self, _source: crate::PlaybackSource, _state: Arc<Transport>) -> Result<()> {
        Ok(())
    }
}

/// Regression test executed on the OS main thread via `tests/overlay_reentrancy.rs`
/// (`harness = false`) verifying that `Workspace`, `NotificationOverlay`, and `ToastOverlay`
/// never trigger re-entrant GPUI entity lease panics.
pub fn run() {
    #[cfg(all(target_os = "macos", debug_assertions))]
    if let Some(dir) = std::env::var_os("OPENLESS_VISUAL_CAPTURE_DIR").filter(|d| !d.is_empty()) {
        return visual_capture::run(std::path::PathBuf::from(dir));
    }
    use openless_application::desktop_files::{ScrollbarVisibility, Typography};
    let local = tempfile::tempdir().expect("isolated display preferences");
    let mut prefs = Typography::default();
    for mode in [
        ScrollbarVisibility::Always,
        ScrollbarVisibility::Hidden,
        ScrollbarVisibility::WhenScrolling,
        ScrollbarVisibility::System,
    ] {
        prefs.scrollbar_visibility = mode;
        prefs.sidebar_groups = [true, false];
        prefs.write(local.path()).unwrap();
        assert_eq!(Typography::read(local.path()).unwrap(), Some(prefs.clone()));
    }
    local.close().expect("remove display preferences");
    println!("PASS local appearance: four scrollbar choices and sidebar state persisted");
    let rt = tokio::runtime::Builder::new_multi_thread()
        .enable_all()
        .build()
        .expect("tokio runtime");
    let _enter = rt.enter();

    let tmp = tempfile::tempdir().expect("temp data dir");
    let config = BackendConfig {
        data_dir: tmp.path().to_path_buf(),
        cache_dir: tmp.path().join("cache"),
        home_dir: Some(tmp.path().to_path_buf()),
        locale: "en-US".into(),
        ..Default::default()
    };
    let core = Arc::new(
        OpenLessBackend::new(config, BackendDependencies::unsupported()).expect("backend"),
    );
    let (messages, inbox) = async_channel::bounded::<HostMessage>(64);
    let desktop = Arc::new(Desktop {
        core,
        platform: Arc::new(TestPlatform),
        inbox,
        messages,
    });

    // Linux's headless client cannot open even a hidden window. CI supplies Xvfb.
    #[cfg(target_os = "linux")]
    let app = Application::new();
    #[cfg(not(target_os = "linux"))]
    let app = Application::headless();
    app.with_assets(Artwork).run(move |cx| {
        gpui_component::init(cx);

        let view = cx.new(|cx| Workspace::new(desktop.clone(), Default::default(), cx));

        view.update(cx, |ws, cx| {
            ws.page = crate::shell::Page::Guide;
            ws.defer_platform_start = true;
            ws.settings_event(
                &BackendEventKind::HotkeyStatusChanged(HotkeyStatus {
                    state: HotkeyStatusState::Failed,
                    adapter: HotkeyAdapterKind::MacEventTap,
                    message: Some("Accessibility permission required".into()),
                    last_error: None,
                }), cx,
            );
            assert_eq!(ws.unread_notifications, 0);
            ws.page = crate::shell::Page::Overview;
            ws.defer_platform_start = false;
        });

        // 1. Exact startup crash path: HotkeyStatusChanged(Failed) pushes a notification
        //    from inside Workspace::settings_event while Workspace is leased.
        view.update(cx, |ws, cx| {
            ws.settings_event(
                &BackendEventKind::HotkeyStatusChanged(HotkeyStatus {
                    state: HotkeyStatusState::Failed,
                    adapter: HotkeyAdapterKind::MacEventTap,
                    message: Some("Accessibility permission required".into()),
                    last_error: None,
                }),
                cx,
            );
        });
        assert_eq!(view.read(cx).unread_notifications, 1);
        assert_eq!(view.read(cx).notifications_view.read(cx).on_screen_count(), 0);

        // 2. Second notification from Workspace::settings_event (RemoteInputFailed).
        view.update(cx, |ws, cx| {
            ws.settings_event(
                &BackendEventKind::RemoteInputFailed(RemoteInputErrorEvent {
                    port: 18765,
                    reason: "Port in use".into(),
                }),
                cx,
            );
        });
        assert_eq!(view.read(cx).unread_notifications, 2);

        // 3. Resolving hotkey notification from Workspace::settings_event while leased.
        view.update(cx, |ws, cx| {
            ws.settings_event(
                &BackendEventKind::HotkeyStatusChanged(HotkeyStatus {
                    state: HotkeyStatusState::Installed,
                    adapter: HotkeyAdapterKind::MacEventTap,
                    message: None,
                    last_error: None,
                }),
                cx,
            );
        });
        assert_eq!(view.read(cx).unread_notifications, 1);

        // 4. Direct NotificationOverlay mutation (dismiss / clear_all / inbox toggle)
        //    syncs back to Workspace via cx.observe without re-entrantly reading overlay.
        let notif_view = view.read(cx).notifications_view.clone();
        let extra_id = view.update(cx, |ws, cx| {
            ws.notify(
                NotificationSpec::new("Sync", "Done", NotifKind::Sync),
                cx,
            )
        });
        assert_eq!(view.read(cx).unread_notifications, 2);

        notif_view.update(cx, |overlay, cx| {
            overlay.dismiss_from_screen(extra_id, false, cx);
        });
        assert_eq!(view.read(cx).unread_notifications, 1);

        notif_view.update(cx, |overlay, cx| {
            overlay.toggle_inbox(cx);
        });
        assert!(view.read(cx).notification_inbox_open);

        notif_view.update(cx, |overlay, cx| {
            overlay.clear_all_screen(cx);
            let _ = overlay.close_inbox(cx);
        });
        assert_eq!(view.read(cx).unread_notifications, 0);
        assert!(!view.read(cx).notification_inbox_open);
        assert_eq!(view.read(cx).notifications_view.read(cx).total_count(), 0);

        // 5. Toast operations while Workspace is leased, including user feedback preempting
        //    an active progress toast and resolving the suspended progress into the queue.
        let toasts_pre = view.read(cx).toasts_view.clone();
        let pid = view.update(cx, |ws, cx| ws.start_progress_toast("Working...", cx));
        assert_eq!(toasts_pre.read(cx).active_message(), Some("Working..."));
        view.update(cx, |ws, cx| {
            ws.toast_status("Copied", ToastTone::Done, cx);
        });
        assert_eq!(toasts_pre.read(cx).active_message(), Some("Copied"));
        assert!(toasts_pre.read(cx).has_suspended_progress());
        view.update(cx, |ws, cx| {
            assert!(ws.finish_progress_toast(pid, CompletionNotice::inline("Done", ToastTone::Done), cx));
        });
        assert!(!toasts_pre.read(cx).has_suspended_progress());
        assert_eq!(toasts_pre.read(cx).queued_count(), 1);
        view.update(cx, |ws, cx| {
            ws.toast_status("Copy failed", ToastTone::Error, cx);
        });
        assert_eq!(toasts_pre.read(cx).active_message(), Some("Copy failed"));

        let completion_view = cx.new(|cx| Workspace::new(desktop.clone(), Default::default(), cx));
        completion_view.update(cx, |ws, cx| {
            let task = ws.start_progress_toast("Exporting", cx);
            ws.toasts_view.update(cx, |overlay, cx| overlay.dismiss(cx));
            assert!(!ws.finish_progress_toast(task, CompletionNotice::done("Exported".into(), "test.txt"), cx));
            assert_eq!(ws.notifications_view.read(cx).total_count(), 1);
            let task = ws.start_progress_toast("Installing", cx);
            assert!(ws.finish_progress_toast(
                task, CompletionNotice::failed("Installation".into(), "Unavailable").background(true), cx,
            ));
            assert_eq!(ws.notifications_view.read(cx).total_count(), 2);
        });
        drop(completion_view);
        println!("PASS completion notices: dismissed and background tasks recorded once");

        // 6. Windowed deferred action callbacks (re-entering notifications & toasts from
        //    within overlay action callbacks). Runs on macOS/Windows and any Linux display.
        let window_res = cx.open_window(
            WindowOptions {
                window_bounds: Some(WindowBounds::Windowed(Bounds::new(
                    point(px(0.), px(0.)),
                    size(px(1280.), px(800.)),
                ))),
                show: false,
                focus: false,
                ..Default::default()
            },
            |window, cx| {
                let shell = MainShell::new(view.clone(), window, cx);
                cx.new(|cx| Root::new(shell, window, cx))
            },
        );

        {
            let window: AnyWindowHandle = window_res
                .expect("GPUI interaction tests require a window (use xvfb-run on Linux)")
                .into();
            crate::ui::selftest::exercise(desktop.clone(), cx);
            crate::settings::microphone::selftest::exercise(desktop.clone(), cx);
            // Opening and activating the main window must never bring out the recording capsule (#1703).
            assert!(
                !view.read(cx).overlay.is_visible(),
                "opening main workspace window must not spawn the recording capsule"
            );
            view.update(cx, |ws, cx| ws.activated(cx));
            assert!(
                !view.read(cx).overlay.is_visible(),
                "activating main workspace window must not spawn the recording capsule"
            );

            window
                .update(cx, |_, w, cx| view.update(cx, |ws, cx| exercise_login_guard(ws, w, cx)))
                .expect("exercise protected modal with a live window");

            // Render initial workspace frame with no notifications.
            window
                .update(cx, |_, w, cx| {
                    // Verify production WindowTextSystem::shape_text_with_wrap preserves
                    // unclamped (None) state so Balance differs from Normal greedy wrapping.
                    let ts = w.text_system().clone();
                    let font = gpui::font(".SystemUIFont");
                    let heading: SharedString = "Alpha beta gamma delta epsilon".into();
                    let run = gpui::TextRun {
                        len: heading.len(),
                        font,
                        color: gpui::black(),
                        background_color: None,
                        underline: None,
                        strikethrough: None,
                    };
                    let single = ts
                        .shape_text_with_wrap(
                            heading.clone(),
                            px(16.),
                            std::slice::from_ref(&run),
                            None,
                            None,
                            gpui::TextWrap::Normal,
                        )
                        .expect("shape unwrapped");
                    let wrap_w = single[0].unwrapped_layout.width * 0.80;
                    let unbalance = ts
                        .shape_text_with_wrap(
                            heading.clone(),
                            px(16.),
                            std::slice::from_ref(&run),
                            Some(wrap_w),
                            None,
                            gpui::TextWrap::Normal,
                        )
                        .expect("shape Normal");
                    let balanced = ts
                        .shape_text_with_wrap(
                            heading,
                            px(16.),
                            &[run],
                            Some(wrap_w),
                            None,
                            gpui::TextWrap::Balance,
                        )
                        .expect("shape Balance");
                    assert_eq!(unbalance[0].wrap_boundaries.len(), 1);
                    assert_eq!(balanced[0].wrap_boundaries.len(), 1);
                    assert!(
                        balanced[0].wrap_boundaries[0] < unbalance[0].wrap_boundaries[0],
                        "TextWrap::Balance must break earlier than greedy Normal when line_clamp is None: normal={:?} balanced={:?}",
                        unbalance[0].wrap_boundaries,
                        balanced[0].wrap_boundaries,
                    );

                    w.draw(cx).clear();
                })
                .expect("draw initial frame");

            // Verify multi-line clamp + ellipsis on styled multi-run text never leaves
            // a font-run boundary inside the UTF-8 ellipsis during real window layout/paint.
            struct ClampedStyledTextCheck;
            impl Render for ClampedStyledTextCheck {
                fn render(&mut self, _window: &mut Window, _cx: &mut Context<Self>) -> impl IntoElement {
                    let styled = gpui::StyledText::new("abcd efg klmnopqrst uvwxyz")
                        .with_highlights([
                            (0..4, gpui::HighlightStyle::color(gpui::red())),
                            (4..12, gpui::HighlightStyle::color(gpui::blue())),
                        ]);
                    gpui::div()
                        .w(px(52.))
                        .line_clamp(2)
                        .text_ellipsis()
                        .child(styled)
                }
            }
            if let Ok(clamp_win) = cx.open_window(
                WindowOptions {
                    window_bounds: Some(WindowBounds::Windowed(Bounds::new(
                        point(px(0.), px(0.)),
                        size(px(120.), px(120.)),
                    ))),
                    show: false,
                    focus: false,
                    ..Default::default()
                },
                |_, cx| cx.new(|_| ClampedStyledTextCheck),
            ) {
                let clamp_win: AnyWindowHandle = clamp_win.into();
                clamp_win
                    .update(cx, |_, w, cx| {
                        w.draw(cx).clear();
                        w.remove_window();
                    })
                    .expect("draw clamped styled multi-run text");
            }

            let notif_cb_runs = Arc::new(AtomicUsize::new(0));
            let notif_cb_runs_clone = notif_cb_runs.clone();
            let action_notif_id = view.update(cx, |ws, cx| {
                ws.notify(
                    NotificationSpec::new("Retryable", "Needs action", NotifKind::Warning)
                        .key("reentrant-notif")
                        .action(NotifAction::primary(
                            "Retry",
                            Rc::new(move |ws, _, cx| {
                                notif_cb_runs_clone.fetch_add(1, Ordering::SeqCst);
                                ws.resolve_notification("reentrant-notif", cx);
                                ws.notify(
                                    NotificationSpec::new("Follow-up", "Handled", NotifKind::Info)
                                        .key("reentrant-followup"),
                                    cx,
                                );
                            }),
                        )),
                    cx,
                )
            });

            // Push 2 more notifications to exercise the 3-card stack + inbox popover render.
            view.update(cx, |ws, cx| {
                ws.notify(
                    NotificationSpec::new("Sync", "Second card", NotifKind::Sync)
                        .key("co-viewed-sync"),
                    cx,
                );
                ws.notify(
                    NotificationSpec::new("Update", "Third card", NotifKind::Update)
                        .key("co-viewed-update")
                        .decision(),
                    cx,
                );
            });

            let toast_cb_runs = Arc::new(AtomicUsize::new(0));
            let toast_cb_runs_clone = toast_cb_runs.clone();
            let toasts_view = view.read(cx).toasts_view.clone();
            view.update(cx, |ws, cx| {
                ws.toast_undo(
                    "Deleted item",
                    Rc::new(move |ws, _, cx| {
                        toast_cb_runs_clone.fetch_add(1, Ordering::SeqCst);
                        ws.toast_status("Undo callback fired", ToastTone::Done, cx);
                    }),
                    cx,
                );
            });

            // Full draw with 3-card notification stack + undo toast + sidebar bell badge.
            window
                .update(cx, |_, w, cx| {
                    w.draw(cx).clear();
                })
                .expect("draw stack + undo toast frame");

            // Open notification inbox popover and render full frame.
            view.update(cx, |ws, cx| ws.toggle_notifications(cx));
            window
                .update(cx, |_, w, cx| {
                    w.draw(cx).clear();
                })
                .expect("draw open inbox frame");

            window
                .update(cx, |_, w, cx| {
                    notif_view.update(cx, |overlay, cx| {
                        overlay.invoke_action(action_notif_id, 0, w, cx);
                    });
                    toasts_view.update(cx, |overlay, cx| {
                        overlay.trigger_action(w, cx);
                    });
                })
                .expect("trigger overlay actions");

            assert_eq!(notif_cb_runs.load(Ordering::SeqCst), 1);
            assert_eq!(toast_cb_runs.load(Ordering::SeqCst), 1);
            // Closing the panel must never acknowledge unrelated or off-screen items.
            assert!(!view.read(cx).notification_inbox_open);
            assert_eq!(notif_view.read(cx).total_count(), 3);
            assert_eq!(
                notif_view.read(cx).is_read_by_key("co-viewed-sync"),
                Some(false)
            );
            assert_eq!(
                notif_view.read(cx).is_read_by_key("co-viewed-update"),
                Some(false)
            );
            assert_eq!(
                notif_view.read(cx).is_read_by_key("reentrant-followup"),
                Some(false)
            );
            assert_eq!(view.read(cx).unread_notifications, 3);
            view.update(cx, |ws, cx| {
                for id in 0..12 {
                    ws.notify(NotificationSpec::new(format!("Row {id}"), "Unseen", NotifKind::Info)
                        .key(format!("unseen-{id}")), cx);
                }
                ws.toggle_notifications(cx);
            });
            window.update(cx, |_, w, cx| {
                w.draw(cx).clear();
                notif_view.update(cx, |overlay, cx| assert!(overlay.handle_escape(w, cx)));
            }).expect("Esc from a scrolling inbox");
            assert_eq!(view.read(cx).unread_notifications, 15);
            assert_eq!(notif_view.read(cx).is_read_by_key("co-viewed-sync"), Some(false));
            notif_view.update(cx, |overlay, cx| overlay.mark_all_read(cx));
            assert_eq!(view.read(cx).unread_notifications, 0);
            assert_eq!(notif_view.read(cx).total_count(), 15);
            view.update(cx, |ws, cx| {
                for id in 0..12 {
                    ws.resolve_notification(&format!("unseen-{id}"), cx);
                }
            });

            // Render post-action morphing toast + updated notification stack.
            window
                .update(cx, |_, w, cx| {
                    w.draw(cx).clear();
                })
                .expect("draw post-action frame");

            // Also test non-undo action toast callback re-entering toast_status.
            let action_toast_runs = Arc::new(AtomicUsize::new(0));
            let action_toast_runs_clone = action_toast_runs.clone();
            view.update(cx, |ws, cx| {
                ws.toast_action(
                    "Saved",
                    "Open",
                    Rc::new(move |ws, _, cx| {
                        action_toast_runs_clone.fetch_add(1, Ordering::SeqCst);
                        ws.toast_status("Opened", ToastTone::Done, cx);
                    }),
                    cx,
                );
            });
            window
                .update(cx, |_, w, cx| {
                    toasts_view.update(cx, |overlay, cx| {
                        overlay.trigger_action(w, cx);
                    });
                    w.draw(cx).clear();
                })
                .expect("trigger non-undo toast action");
            assert_eq!(action_toast_runs.load(Ordering::SeqCst), 1);

            // Render progress toast -> morph into Done toast + error/warning toasts,
            // plus sweep all main workspace pages in both light and dark palettes.
            let prog = view.update(cx, |ws, cx| ws.start_progress_toast("Uploading...", cx));
            window
                .update(cx, |_, w, cx| {
                    w.draw(cx).clear();
                })
                .expect("draw progress toast frame");
            view.update(cx, |ws, cx| {
                assert!(ws.finish_progress_toast(prog, CompletionNotice::inline("Uploaded", ToastTone::Done), cx));
            });
            window
                .update(cx, |_, w, cx| {
                    w.draw(cx).clear();
                })
                .expect("draw progress->done morph frame");

            for page in [
                Page::Overview,
                Page::History,
                Page::Vocab,
                Page::Styles,
                Page::Marketplace,
                Page::Rules,
                Page::Corrections,
                Page::Translation,
                Page::QuickNote,
                Page::Settings,
                Page::Usage,
            ] {
                view.update(cx, |ws, cx| ws.go(page, cx));
                window
                    .update(cx, |_, w, cx| {
                        w.draw(cx).clear();
                    })
                    .unwrap_or_else(|err| panic!("draw {page:?} frame failed: {err}"));
            }

            // Switch to zh-CN + Dark mode and exercise Chinese notifications, toasts,
            // and all Settings sections so CJK typography + dark surfaces are covered too.
            view.update(cx, |ws, cx| {
                ws.lang = crate::locale::Language::new("zh-CN");
                ws.locale = "zh-CN".into();
                ws.prefs.theme_mode = openless_core::shared_types::ThemeMode::Dark;
                ws.notify(
                    NotificationSpec::new(
                        "辅助功能权限未开启",
                        "请前往系统设置开启 OpenLess 辅助功能权限（macOS 26）后重试。",
                        NotifKind::Error,
                    )
                    .key("zh-dark-test")
                    .decision(),
                    cx,
                );
                ws.toast_status("已复制到剪贴板，共 128 字", ToastTone::Done, cx);
                ws.go(Page::Settings, cx);
                cx.notify();
            });
            for section in [
                "general",
                "shortcuts",
                "services",
                "models",
                "advanced",
                "privacy",
                "cloudServices",
                "appearance",
                "about",
            ] {
                view.update(cx, |ws, cx| ws.route_settings(section, "", cx));
                window
                    .update(cx, |_, w, cx| {
                        w.draw(cx).clear();
                    })
                    .unwrap_or_else(|err| {
                        panic!("draw dark zh-CN settings/{section} frame failed: {err}")
                    });
            }

            // Exercise live transcript in Settings and headless GPUI Panel (light & dark).
            view.update(cx, |ws, cx| {
                ws.prefs.capsule_transcript_enabled = true;
                ws.route_settings("general", "capsule", cx);
            });
            window
                .update(cx, |_, w, cx| w.draw(cx).clear())
                .expect("draw capsule settings");

            let meter = Rc::new(std::cell::Cell::new(0.42f32));
            let caption_frame = Rc::new(openless_capsule::Frame {
                session_id: uuid::Uuid::new_v4().to_string(),
                sequence: 1,
                state: openless_capsule::CapsulePopupState {
                    phase: "recording".into(),
                    audio_level: Some(0.42),
                    ..Default::default()
                },
                transcript: "识别原文 Live transcript".into(),
                show_transcript: true,
                transcript_hidden: false,
                transcript_font_size: openless_core::UserPreferences::default().capsule_transcript_font_size as f32,
                processing_count: 0,
                processing_translation: false,
                processing_session_id: None,
                theme: openless_capsule::ThemeMode::Light,
                leaving: false,
                interactive: true,
            });
            if let Ok(caption_win) = cx.open_window(
                WindowOptions {
                    window_bounds: Some(WindowBounds::Windowed(Bounds::new(
                        point(px(0.), px(0.)),
                        size(px(460.), px(172.)),
                    ))),
                    show: false,
                    focus: false,
                    ..Default::default()
                },
                |_, cx| {
                    cx.new(|_| {
                        crate::capsule::panel::Panel::new(
                            desktop.clone(),
                            caption_frame.clone(),
                            crate::locale::Language::new("zh-CN"),
                            meter.clone(),
                        )
                    })
                },
            ) {
                let caption_any: AnyWindowHandle = caption_win.into();
                for (phase, theme) in [
                    ("recording", openless_capsule::ThemeMode::Light),
                    ("polishing", openless_capsule::ThemeMode::Light),
                    ("polishing", openless_capsule::ThemeMode::Dark),
                    ("completed", openless_capsule::ThemeMode::Dark),
                ] {
                    caption_win
                        .update(cx, |panel, _, _| {
                            let mut next = (*caption_frame).clone();
                            next.state.phase = phase.into();
                            next.theme = theme;
                            panel.present(Rc::new(next), crate::locale::Language::new("zh-CN"));
                        })
                        .expect("update caption panel frame");
                    caption_any
                        .update(cx, |_, w, cx| w.draw(cx).clear())
                        .unwrap_or_else(|err| panic!("draw caption panel ({phase}/{theme:?}): {err}"));
                }
                for scale in [0.80_f32, 1.00, 1.25] {
                    for (phase, warming, selection_polish, text) in [
                        ("recording", true, false, ""),
                        ("recording", false, false, ""),
                        ("polishing", false, false, ""),
                        ("error", false, false, "Network connection timed out"),
                        ("polishing", false, true, "Polishing selection"),
                    ] {
                        caption_win
                            .update(cx, |panel, _, _| {
                                let mut next = (*caption_frame).clone();
                                next.show_transcript = false;
                                next.state.phase = phase.into();
                                next.state.warming = warming;
                                next.state.selection_polish = selection_polish;
                                next.state.text = text.into();
                                next.theme = openless_capsule::ThemeMode::Dark;
                                panel.set_scale(scale);
                                panel.present(Rc::new(next), crate::locale::Language::new("zh-CN"));
                            })
                            .expect("update scaled panel frame");
                        caption_any
                            .update(cx, |_, w, cx| w.draw(cx).clear())
                            .unwrap_or_else(|err| {
                                panic!(
                                    "draw scaled panel (scale={scale}, phase={phase}, sel={selection_polish}): {err}"
                                )
                            });
                    }
                }
                let _ = caption_any.update(cx, |_, w, _| w.remove_window());
            }

            // Actionless system Warning notifications must be dismissible via close/clear-all.
            notif_view.update(cx, |overlay, cx| {
                overlay.clear_all_screen(cx);
            });
            let before_sys_warn = view.read(cx).unread_notifications;
            view.update(cx, |ws, cx| {
                ws.event(
                    openless_core::BackendEvent {
                        sequence: 1,
                        session_id: None,
                        kind: BackendEventKind::Notification(
                            openless_core::types::NotificationPayload {
                                level: openless_core::NotificationLevel::Warning,
                                message: "Foundry transcription fallback".into(),
                            },
                        ),
                    },
                    cx,
                );
            });
            assert_eq!(view.read(cx).unread_notifications, before_sys_warn + 1);
            assert_eq!(notif_view.read(cx).on_screen_count(), 0);
            notif_view.update(cx, |overlay, cx| {
                overlay.clear_all_screen(cx);
            });
            assert_eq!(view.read(cx).unread_notifications, before_sys_warn);
            assert_eq!(notif_view.read(cx).total_count(), before_sys_warn);

            // Regular errors, decisions, updates, and misused `.urgent()` on non-high-risk kinds
            // stay in the top-left inbox only; only explicit `.urgent()` Error/Security pop.
            let urgent_id = view.update(cx, |ws, cx| {
                ws.notify(
                    NotificationSpec::new("Info", "Inbox only", NotifKind::Info).urgent(),
                    cx,
                );
                ws.notify(
                    NotificationSpec::new("Warn", "Inbox only", NotifKind::Warning).urgent(),
                    cx,
                );
                ws.notify(
                    NotificationSpec::new("Update", "Inbox only", NotifKind::Update).urgent(),
                    cx,
                );
                ws.notify(
                    NotificationSpec::new("Err", "Ordinary error", NotifKind::Error).decision(),
                    cx,
                );
                assert_eq!(ws.notifications_view.read(cx).on_screen_count(), 0);
                ws.notify(
                    NotificationSpec::new("Critical", "Immediate action", NotifKind::Error)
                        .key("dup-urgent")
                        .urgent()
                        .action(NotifAction::primary("Fix", Rc::new(|_, _, _| {}))),
                    cx,
                )
            });
            assert_eq!(notif_view.read(cx).on_screen_count(), 1);
            assert!(notif_view.read(cx).is_on_screen_by_key("dup-urgent"));

            // Draw open urgent popup + inbox open/close Surface exit frames.
            window
                .update(cx, |_, w, cx| w.draw(cx).clear())
                .expect("draw urgent popup");
            view.update(cx, |ws, cx| ws.toggle_notifications(cx));
            window
                .update(cx, |_, w, cx| w.draw(cx).clear())
                .expect("draw inbox open over urgent popup");
            view.update(cx, |ws, cx| ws.close_notification_inbox(cx));
            window
                .update(cx, |_, w, cx| w.draw(cx).clear())
                .expect("draw inbox exit animation frame");

            // Dismissing urgent sticky notification leaves it in inbox; re-pushing the same key
            // updates it in place without ever flipping `on_screen` back to true.
            notif_view.update(cx, |overlay, cx| {
                overlay.dismiss_from_screen(urgent_id, false, cx);
            });
            assert!(!notif_view.read(cx).is_on_screen_by_key("dup-urgent"));
            view.update(cx, |ws, cx| {
                ws.notify(
                    NotificationSpec::new("Critical v2", "Updated in inbox", NotifKind::Error)
                        .key("dup-urgent")
                        .urgent()
                        .action(NotifAction::primary("Fix", Rc::new(|_, _, _| {}))),
                    cx,
                );
            });
            assert!(!notif_view.read(cx).is_on_screen_by_key("dup-urgent"));
            assert_eq!(
                notif_view
                    .read(cx)
                    .title_for_key("dup-urgent")
                    .as_ref().map(|s| s.as_ref()),
                Some("Critical v2")
            );

            // Cap inbox at 40 items while preserving sticky decisions; resolve removes cleanly.
            view.update(cx, |ws, cx| {
                for i in 0..45 {
                    ws.notify(
                        NotificationSpec::new(format!("Item {i}"), "Body", NotifKind::Info),
                        cx,
                    );
                }
            });
            assert_eq!(notif_view.read(cx).total_count(), 40);
            assert!(
                notif_view
                    .read(cx)
                    .title_for_key("dup-urgent")
                    .is_some()
            );
            view.update(cx, |ws, cx| {
                ws.resolve_notification("dup-urgent", cx);
            });
            assert!(
                notif_view
                    .read(cx)
                    .title_for_key("dup-urgent")
                    .is_none()
            );
            assert!(!notif_view.read(cx).is_on_screen_by_key("dup-urgent"));
            // Restoring a resolved notification with the same key re-enters inbox cleanly.
            view.update(cx, |ws, cx| {
                ws.notify(
                    NotificationSpec::new("Critical restored", "After resolve", NotifKind::Error)
                        .key("dup-urgent"),
                    cx,
                );
            });
            assert_eq!(
                notif_view
                    .read(cx)
                    .title_for_key("dup-urgent")
                    .as_ref().map(|s| s.as_ref()),
                Some("Critical restored")
            );
            assert!(!notif_view.read(cx).is_on_screen_by_key("dup-urgent"));
            notif_view.update(cx, |overlay, cx| overlay.clear_all_screen(cx));
            assert_eq!(view.read(cx).unread_notifications, 0);

            // Warning toast stays visible in ToastOverlay without silently turning into an inbox badge.
            let warn_before = view.read(cx).unread_notifications;
            view.update(cx, |ws, cx| {
                ws.toast_status("Routine warning", ToastTone::Warning, cx);
            });
            assert_eq!(view.read(cx).unread_notifications, warn_before);
            assert_eq!(notif_view.read(cx).on_screen_count(), 0);
            assert_eq!(
                toasts_view.read(cx).active_message(),
                Some("Routine warning")
            );
            toasts_view.update(cx, |overlay, cx| overlay.dismiss(cx));
            window
                .update(cx, |_, w, cx| w.draw(cx).clear())
                .expect("draw after warning-toast check");

            // Closing the inbox through NotificationOverlay itself (scrim/Esc/action) must
            // schedule refocus via Workspace's observer without waiting for an unrelated click.
            view.update(cx, |ws, _| {
                ws.ui.refocus = false;
            });
            notif_view.update(cx, |overlay, cx| overlay.toggle_inbox(cx));
            assert!(view.read(cx).notification_inbox_open(cx));
            notif_view.update(cx, |overlay, cx| {
                assert!(overlay.close_inbox(cx));
            });
            assert!(!view.read(cx).notification_inbox_open(cx));
            assert!(view.read(cx).ui.refocus);

            // Clearing search on History/QuickNote clears the page-specific key and keeps focus.
            window
                .update(cx, |_, w, cx| {
                    view.update(cx, |ws, cx| {
                        ws.go(crate::shell::Page::History, cx);
                        let key = crate::actions::search_key_for_page(crate::shell::Page::History);
                        let input = ws.watch_input(key, "Search", w, cx);
                        input.update(cx, |state, cx| state.set_value("needle", w, cx));
                        ws.clear_and_focus_input(key, w, cx);
                        assert!(ws.input_value(key, cx).is_empty());
                        assert!(ws.input_focused(key, w, cx));
                        // Language change clears all page-specific search inputs so placeholders refresh.
                        let hist_in = ws.watch_input(
                            crate::actions::search_key_for_page(crate::shell::Page::History),
                            "Search",
                            w,
                            cx,
                        );
                        hist_in.update(cx, |state, cx| state.set_value("h", w, cx));
                        let note_in = ws.watch_input(
                            crate::actions::search_key_for_page(crate::shell::Page::QuickNote),
                            "Search",
                            w,
                            cx,
                        );
                        note_in.update(cx, |state, cx| state.set_value("n", w, cx));
                        let vocab_in = ws.watch_input(
                            crate::actions::search_key_for_page(crate::shell::Page::Vocab),
                            "Search",
                            w,
                            cx,
                        );
                        vocab_in.update(cx, |state, cx| state.set_value("v", w, cx));
                        let general = ws.watch_input("search", "Search", w, cx);
                        general.update(cx, |state, cx| state.set_value("g", w, cx));
                        let previous = ws.locale.clone();
                        ws.apply_locale(previous.clone());
                        assert_eq!(ws.input_value("search", cx), "g");
                        ws.apply_locale(if previous == "de" { "en" } else { "de" }.into());
                        assert!(ws.input_value("search", cx).is_empty());
                        ws.apply_locale(previous);
                        assert!(ws.input_value(
                            crate::actions::search_key_for_page(crate::shell::Page::History),
                            cx,
                        ).is_empty());
                        assert!(ws.input_value(
                            crate::actions::search_key_for_page(crate::shell::Page::QuickNote),
                            cx,
                        ).is_empty());
                        assert!(ws.input_value(
                            crate::actions::search_key_for_page(crate::shell::Page::Vocab),
                            cx,
                        ).is_empty());
                        // Opening a recent record clears any stale History query.
                        let hist_in = ws.watch_input(
                            crate::actions::search_key_for_page(crate::shell::Page::History),
                            "Search",
                            w,
                            cx,
                        );
                        hist_in.update(cx, |state, cx| state.set_value("stale", w, cx));
                        ws.open_recent("missing-id", cx);
                        assert!(ws.input_value(
                            crate::actions::search_key_for_page(crate::shell::Page::History),
                            cx,
                        ).is_empty());
                    });
                })
                .expect("exercise clear-search, language reset, and open_recent");

            // Style editor undo toast from Pack A must NOT overwrite Pack B after closing Pack A.
            let pack_a = openless_core::StylePack {
                id: "pack-a".into(),
                name: "Pack A".into(),
                ..openless_core::builtin_intent_pack()
            };
            let pack_b = openless_core::StylePack {
                id: "pack-b".into(),
                name: "Pack B".into(),
                ..openless_core::builtin_intent_pack()
            };
            window
                .update(cx, |_, w, cx| {
                    view.update(cx, |ws, cx| {
                        ws.open_style_editor(pack_a, w, cx);
                        ws.restore_style(w, cx);
                        ws.finish_style_editor(cx);
                        ws.open_style_editor(pack_b, w, cx);
                    });
                    toasts_view.update(cx, |overlay, cx| {
                        overlay.trigger_action(w, cx);
                    });
                })
                .expect("exercise style editor undo guard");
            assert_eq!(view.read(cx).style_editor_pack_id(), Some("pack-b"));
            view.update(cx, |ws, cx| ws.finish_style_editor(cx));

            // Clicking app-update notification while another dialog is open must preserve
            // the active dialog and retain both the notification and the deferred offer.
            #[cfg(not(target_os = "linux"))]
            {
                let dialog_action_ran = Arc::new(AtomicUsize::new(0));
                let dialog_action_ran_clone = dialog_action_ran.clone();
                let before_update_notif = view.read(cx).unread_notifications;
                window
                    .update(cx, |_, w, cx| {
                        view.update(cx, |ws, cx| {
                            ws.dialog(
                                crate::ui::DialogSpec::new(
                                    "Editing vocab",
                                    "Keep this open",
                                    "Save",
                                ),
                                w,
                                cx,
                                move |s, _, _, cx| {
                                    dialog_action_ran_clone.fetch_add(1, Ordering::SeqCst);
                                    s.confirmed(cx);
                                },
                            );
                            ws.notify_available_update(
                                openless_core::updates::Release {
                                    version: "9.9.9".into(),
                                    notes: "Test release".into(),
                                    package: None,
                                },
                                openless_core::shared_types::UpdateChannel::Beta,
                                cx,
                            );
                        });
                    })
                    .expect("open active dialog and push update notification");
                assert_eq!(view.read(cx).unread_notifications, before_update_notif + 1);
                let update_notif_id = notif_view
                    .read(cx)
                    .id_for_key("app-update")
                    .expect("app-update notif id");
                window
                    .update(cx, |_, w, cx| {
                        notif_view.update(cx, |overlay, cx| {
                            overlay.invoke_action(update_notif_id, 0, w, cx);
                        });
                    })
                    .expect("invoke app-update while dialog active");
                assert!(view.read(cx).has_dialog());
                assert_eq!(dialog_action_ran.load(Ordering::SeqCst), 0);
                assert!(notif_view.read(cx).id_for_key("app-update").is_some());
                view.update(cx, |ws, cx| {
                    ws.confirmed(cx);
                    ws.resolve_notification("app-update", cx);
                });
            }

            // Background repolish result is retained for the record even across resets.
            view.update(cx, |ws, _| {
                ws.save_background_polish(
                    "rec-bg-1",
                    crate::history::Polished {
                        text: "Full polished background result".into(),
                        pack: "pack-bg".into(),
                        title: "Formal".into(),
                    },
                );
            });
            assert_eq!(
                view.read(cx)
                    .saved_polish_for("rec-bg-1")
                    .map(|p| p.text.as_ref()),
                Some("Full polished background result")
            );

            // Background retranscription result is retained for View Record even across resets.
            view.update(cx, |ws, _| {
                ws.save_background_recognition("rec-bg-2", "Retranscribed transcript".into());
            });
            assert_eq!(
                view.read(cx)
                    .saved_recognition_for("rec-bg-2")
                    .map(|s| s.as_ref()),
                Some("Retranscribed transcript")
            );

            // Recoverable selection confirmation failure must be able to reopen the preview
            // with the user's edited text and inline error message.
            let sel_id = openless_core::SessionId::new();
            view.update(cx, |ws, cx| {
                ws.restore_selection_preview(
                    sel_id,
                    "original source".into(),
                    "user edited text".into(),
                    "Clipboard busy, retry".into(),
                    cx,
                );
            });
            assert!(view.read(cx).has_selection_preview(sel_id));
            view.update(cx, |ws, _| {
                ws.selection_confirm_closed(sel_id);
                assert!(!ws.has_selection_preview(sel_id));
            });

            // Temporary recovery notifications stay in the inbox across repeated copy/retry
            // actions, remain clearly distinguishable once read, allow explicit close/clear,
            // and prune on Core disappearance without touching ordinary dictation failures.
            {
                use crate::notifications::ActionCopyStatus;
                notif_view.update(cx, |overlay, cx| overlay.clear_all_inbox(cx));
                let base_unread = view.read(cx).unread_notifications;

                // Stale UNSAVED_DICTATION event with no live Core recovery entry is ignored.
                let stale_id = openless_core::SessionId::new();
                let stale_key = crate::capsule::cards::unsaved_dictation_key(stale_id);
                view.update(cx, |ws, cx| {
                    ws.feedback_event(
                        &openless_core::BackendEvent {
                            sequence: 90,
                            session_id: Some(stale_id),
                            kind: BackendEventKind::InsertFallback(
                                openless_core::types::InsertFallbackPayload {
                                    reason: openless_core::history::UNSAVED_DICTATION.into(),
                                    copied_text: None,
                                },
                            ),
                        },
                        cx,
                    );
                });
                assert!(notif_view.read(cx).id_for_key(&stale_key).is_none());

                // Production archive warning upgrades into the temporary recovery notification.
                let rec_id = openless_core::SessionId::new();
                let rec_key = crate::capsule::cards::unsaved_dictation_key(rec_id);
                let out_runs = Arc::new(AtomicUsize::new(0));
                let orig_runs = Arc::new(AtomicUsize::new(0));
                let out_runs_cb = out_runs.clone();
                let orig_runs_cb = orig_runs.clone();
                let rec_notif_id = view.update(cx, |ws, cx| {
                    ws.event(
                        openless_core::BackendEvent {
                            sequence: 91,
                            session_id: Some(rec_id),
                            kind: BackendEventKind::Notification(
                                openless_core::types::NotificationPayload {
                                    level: openless_core::NotificationLevel::Warning,
                                    message: openless_core::history::HISTORY_WRITE_WARNING.into(),
                                },
                            ),
                        },
                        cx,
                    );
                    let spec = NotificationSpec::new(
                        ws.t("desktop.archiveWarning"),
                        ws.t("desktop.temporaryCopy"),
                        NotifKind::Error,
                    )
                    .key(rec_key.clone())
                    .keep_on_action()
                    .action(NotifAction::primary(
                        ws.t("desktop.copyOutput"),
                        Rc::new(move |_, _, _| {
                            out_runs_cb.fetch_add(1, Ordering::SeqCst);
                        }),
                    ))
                    .action(NotifAction::secondary(
                        ws.t("desktop.copyOriginal"),
                        Rc::new(move |_, _, _| {
                            orig_runs_cb.fetch_add(1, Ordering::SeqCst);
                        }),
                    ));
                    ws.notify(spec, cx)
                });
                assert_eq!(notif_view.read(cx).on_screen_count(), 0);
                assert_eq!(view.read(cx).unread_notifications, base_unread + 1);
                assert_eq!(notif_view.read(cx).is_read_by_key(&rec_key), Some(false));

                // Open the inbox directly so this synthetic UI-only entry (not backed by Core)
                // stays visible through the copy/retry/read assertions below; pruning on
                // `Workspace::toggle_notifications` is verified separately below.
                view.update(cx, |ws, cx| {
                    ws.notifications_view.update(cx, |overlay, cx| {
                        overlay.toggle_inbox(cx);
                    });
                    ws.notification_inbox_open = true;
                    cx.notify();
                });
                assert!(view.read(cx).notification_inbox_open);
                window
                    .update(cx, |_, w, cx| w.draw(cx).clear())
                    .expect("draw unread temporary recovery notification");

                // Output copy fails: inbox stays open, card stays unread, failure stays retryable.
                window
                    .update(cx, |_, w, cx| {
                        notif_view.update(cx, |overlay, cx| {
                            overlay.invoke_action(rec_notif_id, 0, w, cx);
                        });
                    })
                    .expect("invoke recovery output action");
                assert_eq!(out_runs.load(Ordering::SeqCst), 1);
                assert!(view.read(cx).notification_inbox_open);
                assert!(notif_view.read(cx).id_for_key(&rec_key).is_some());
                view.update(cx, |ws, cx| {
                    ws.finish_unsaved_copy_feedback(&rec_key, 0, false, cx);
                });
                assert_eq!(notif_view.read(cx).is_read_by_key(&rec_key), Some(false));
                assert_eq!(view.read(cx).unread_notifications, base_unread + 1);
                assert_eq!(
                    notif_view
                        .read(cx)
                        .action_copy_status_by_key(&rec_key, 0),
                    Some(ActionCopyStatus::Failed)
                );
                window
                    .update(cx, |_, w, cx| w.draw(cx).clear())
                    .expect("draw failed temporary recovery notification");

                // Retry output copy succeeds: card stays in inbox as read, bell badge drops.
                window
                    .update(cx, |_, w, cx| {
                        notif_view.update(cx, |overlay, cx| {
                            overlay.invoke_action(rec_notif_id, 0, w, cx);
                        });
                    })
                    .expect("retry recovery output action");
                assert_eq!(out_runs.load(Ordering::SeqCst), 2);
                view.update(cx, |ws, cx| {
                    ws.finish_unsaved_copy_feedback(&rec_key, 0, true, cx);
                });
                assert!(view.read(cx).notification_inbox_open);
                assert!(notif_view.read(cx).id_for_key(&rec_key).is_some());
                assert_eq!(notif_view.read(cx).is_read_by_key(&rec_key), Some(true));
                assert_eq!(view.read(cx).unread_notifications, base_unread);
                assert_eq!(
                    notif_view
                        .read(cx)
                        .action_copy_status_by_key(&rec_key, 0),
                    Some(ActionCopyStatus::Copied)
                );
                window
                    .update(cx, |_, w, cx| w.draw(cx).clear())
                    .expect("draw read copied temporary recovery notification");

                // Copy original can fail then retry to success without removing or un-reading.
                window
                    .update(cx, |_, w, cx| {
                        notif_view.update(cx, |overlay, cx| {
                            overlay.invoke_action(rec_notif_id, 1, w, cx);
                        });
                    })
                    .expect("invoke recovery original action");
                assert_eq!(orig_runs.load(Ordering::SeqCst), 1);
                view.update(cx, |ws, cx| {
                    ws.finish_unsaved_copy_feedback(&rec_key, 1, false, cx);
                });
                assert_eq!(notif_view.read(cx).is_read_by_key(&rec_key), Some(true));
                assert_eq!(
                    notif_view
                        .read(cx)
                        .action_copy_status_by_key(&rec_key, 1),
                    Some(ActionCopyStatus::Failed)
                );
                window
                    .update(cx, |_, w, cx| w.draw(cx).clear())
                    .expect("draw original copy failed feedback");

                window
                    .update(cx, |_, w, cx| {
                        notif_view.update(cx, |overlay, cx| {
                            overlay.invoke_action(rec_notif_id, 1, w, cx);
                        });
                    })
                    .expect("retry recovery original action");
                assert_eq!(orig_runs.load(Ordering::SeqCst), 2);
                view.update(cx, |ws, cx| {
                    ws.finish_unsaved_copy_feedback(&rec_key, 1, true, cx);
                });
                assert_eq!(
                    notif_view
                        .read(cx)
                        .action_copy_status_by_key(&rec_key, 1),
                    Some(ActionCopyStatus::Copied)
                );
                // Clearing with a stale feedback sequence must not wipe the current status.
                notif_view.update(cx, |overlay, cx| {
                    overlay.clear_action_copy_feedback(&rec_key, 1, 0, cx);
                });
                assert_eq!(
                    notif_view
                        .read(cx)
                        .action_copy_status_by_key(&rec_key, 1),
                    Some(ActionCopyStatus::Copied)
                );
                assert!(notif_view.read(cx).id_for_key(&rec_key).is_some());

                // Explicit close removes the recovery notification immediately.
                notif_view.update(cx, |overlay, cx| {
                    overlay.dismiss_from_inbox(rec_notif_id, true, cx);
                });
                assert!(notif_view.read(cx).id_for_key(&rec_key).is_none());

                // Clear all removes recovery notifications while preserving sticky decisions,
                // and pruning on HistoryChanged / inbox open removes only stale recovery entries.
                view.update(cx, |ws, cx| {
                    ws.notify(
                        crate::capsule::cards::unsaved_dictation_notification_spec(ws.lang, rec_id),
                        cx,
                    );
                });
                assert!(notif_view.read(cx).id_for_key(&rec_key).is_some());
                notif_view.update(cx, |overlay, cx| overlay.clear_all_inbox(cx));
                assert!(notif_view.read(cx).id_for_key(&rec_key).is_none());

                let ordinary_fail_id = openless_core::SessionId::new();
                let ordinary_fail_key =
                    crate::capsule::cards::unsaved_dictation_key(ordinary_fail_id);
                let sticky_id = view.update(cx, |ws, cx| {
                    let sticky = ws.notify(
                        NotificationSpec::new("Keep sticky", "Decision", NotifKind::Update)
                            .key("sticky-check")
                            .decision()
                            .action(NotifAction::primary("Open", Rc::new(|_, _, _| {}))),
                        cx,
                    );
                    ws.notify(
                        NotificationSpec::new("Ordinary fail", "Saved", NotifKind::Error)
                            .key(ordinary_fail_key.clone())
                            .action(NotifAction::primary("View", Rc::new(|_, _, _| {}))),
                        cx,
                    );
                    ws.notify(
                        crate::capsule::cards::unsaved_dictation_notification_spec(ws.lang, rec_id),
                        cx,
                    );
                    ws.event(
                        openless_core::BackendEvent {
                            sequence: 92,
                            session_id: None,
                            kind: BackendEventKind::HistoryChanged(
                                openless_core::types::HistoryChange { revision: 99 },
                            ),
                        },
                        cx,
                    );
                    sticky
                });
                assert!(notif_view.read(cx).id_for_key(&rec_key).is_none());
                assert!(
                    notif_view
                        .read(cx)
                        .id_for_key(&ordinary_fail_key)
                        .is_some()
                );
                assert!(notif_view.read(cx).id_for_key("sticky-check").is_some());

                // Opening the inbox also prunes stale recovery notifications.
                view.update(cx, |ws, cx| {
                    if ws.notification_inbox_open {
                        ws.toggle_notifications(cx);
                    }
                    ws.notify(
                        crate::capsule::cards::unsaved_dictation_notification_spec(ws.lang, rec_id),
                        cx,
                    );
                    ws.toggle_notifications(cx);
                });
                assert!(view.read(cx).notification_inbox_open);
                assert!(notif_view.read(cx).id_for_key(&rec_key).is_none());
                assert!(
                    notif_view
                        .read(cx)
                        .id_for_key(&ordinary_fail_key)
                        .is_some()
                );

                // Only an explicit inbox clear removes recovery actions.
                view.update(cx, |ws, cx| {
                    ws.notify(
                        crate::capsule::cards::unsaved_dictation_notification_spec(ws.lang, rec_id),
                        cx,
                    );
                });
                notif_view.update(cx, |overlay, cx| overlay.clear_all_screen(cx));
                assert!(notif_view.read(cx).id_for_key(&rec_key).is_some());
                notif_view.update(cx, |overlay, cx| overlay.clear_all_inbox(cx));
                assert!(notif_view.read(cx).id_for_key(&rec_key).is_none());
                assert!(notif_view.read(cx).id_for_key("sticky-check").is_some());

                // Viewing a keyed decision closes the inbox but does not resolve the issue.
                view.update(cx, |ws, cx| {
                    if !ws.notification_inbox_open {
                        ws.toggle_notifications(cx);
                    }
                });
                window
                    .update(cx, |_, w, cx| {
                        notif_view.update(cx, |overlay, cx| {
                            overlay.invoke_action(sticky_id, 0, w, cx);
                        });
                    })
                    .expect("invoke sticky decision action");
                assert!(!view.read(cx).notification_inbox_open);
                assert_eq!(notif_view.read(cx).id_for_key("sticky-check"), Some(sticky_id));
                view.update(cx, |ws, cx| ws.resolve_notification("sticky-check", cx));
                assert!(notif_view.read(cx).id_for_key("sticky-check").is_none());

                // Danger action keeps original close-and-remove semantics.
                let danger_runs = Arc::new(AtomicUsize::new(0));
                let danger_runs_cb = danger_runs.clone();
                let danger_id = view.update(cx, |ws, cx| {
                    let id = ws.notify(
                        NotificationSpec::new("Danger", "Confirm", NotifKind::Security)
                            .key("danger-check")
                            .urgent()
                            .action(NotifAction::danger(
                                "Delete",
                                Rc::new(move |_, _, _| {
                                    danger_runs_cb.fetch_add(1, Ordering::SeqCst);
                                }),
                            )),
                        cx,
                    );
                    ws.toggle_notifications(cx);
                    id
                });
                window
                    .update(cx, |_, w, cx| {
                        notif_view.update(cx, |overlay, cx| {
                            overlay.invoke_action(danger_id, 0, w, cx);
                        });
                    })
                    .expect("invoke danger action");
                assert_eq!(danger_runs.load(Ordering::SeqCst), 1);
                assert!(!view.read(cx).notification_inbox_open);
                assert!(notif_view.read(cx).id_for_key("danger-check").is_none());

                // Immediately re-pushing the same key during exit animation allocates a new ID,
                // never lets the stale ID fire either callback or remove the new notification.
                let danger_v2_runs = Arc::new(AtomicUsize::new(0));
                let danger_v2_runs_cb = danger_v2_runs.clone();
                let danger_v2_id = view.update(cx, |ws, cx| {
                    ws.notify(
                        NotificationSpec::new("Danger v2", "Confirm again", NotifKind::Security)
                            .key("danger-check")
                            .urgent()
                            .action(NotifAction::danger(
                                "Delete",
                                Rc::new(move |_, _, _| {
                                    danger_v2_runs_cb.fetch_add(1, Ordering::SeqCst);
                                }),
                            )),
                        cx,
                    )
                });
                assert_ne!(danger_v2_id, danger_id);
                assert_eq!(
                    notif_view.read(cx).id_for_key("danger-check"),
                    Some(danger_v2_id)
                );
                assert!(notif_view.read(cx).is_on_screen_by_key("danger-check"));
                window
                    .update(cx, |_, w, cx| {
                        w.draw(cx).clear();
                        notif_view.update(cx, |overlay, cx| {
                            overlay.invoke_action(danger_id, 0, w, cx);
                            overlay.invoke_screen_action(danger_id, 0, w, cx);
                        });
                    })
                    .expect("draw exiting shell alongside new danger card and ignore stale ID");
                assert_eq!(danger_runs.load(Ordering::SeqCst), 1);
                assert_eq!(danger_v2_runs.load(Ordering::SeqCst), 0);
                assert_eq!(
                    notif_view.read(cx).id_for_key("danger-check"),
                    Some(danger_v2_id)
                );
                window
                    .update(cx, |_, w, cx| {
                        notif_view.update(cx, |overlay, cx| {
                            overlay.invoke_action(danger_v2_id, 0, w, cx);
                        });
                    })
                    .expect("invoke re-pushed danger action");
                assert_eq!(danger_runs.load(Ordering::SeqCst), 1);
                assert_eq!(danger_v2_runs.load(Ordering::SeqCst), 1);
                assert!(notif_view.read(cx).id_for_key("danger-check").is_none());

                // Resolving an urgent card immediately releases key and callback before exit ends.
                let resolve_token = Arc::new(());
                let resolve_token_cb = resolve_token.clone();
                let resolve_old_id = view.update(cx, |ws, cx| {
                    ws.notify(
                        NotificationSpec::new("Resolve exit", "Pending", NotifKind::Security)
                            .key("resolve-exit-check")
                            .urgent()
                            .action(NotifAction::danger(
                                "Act",
                                Rc::new(move |_, _, _| {
                                    let _strong = Arc::strong_count(&resolve_token_cb);
                                }),
                            )),
                        cx,
                    )
                });
                assert_eq!(Arc::strong_count(&resolve_token), 2);
                view.update(cx, |ws, cx| {
                    ws.resolve_notification("resolve-exit-check", cx);
                });
                assert!(
                    notif_view
                        .read(cx)
                        .id_for_key("resolve-exit-check")
                        .is_none()
                );
                assert!(
                    !notif_view
                        .read(cx)
                        .is_on_screen_by_key("resolve-exit-check")
                );
                assert_eq!(Arc::strong_count(&resolve_token), 1);
                let resolve_v2_runs = Arc::new(AtomicUsize::new(0));
                let resolve_v2_runs_cb = resolve_v2_runs.clone();
                let resolve_new_id = view.update(cx, |ws, cx| {
                    ws.notify(
                        NotificationSpec::new("Resolve exit v2", "Pending", NotifKind::Security)
                            .key("resolve-exit-check")
                            .urgent()
                            .action(NotifAction::danger(
                                "Act",
                                Rc::new(move |_, _, _| {
                                    resolve_v2_runs_cb.fetch_add(1, Ordering::SeqCst);
                                }),
                            )),
                        cx,
                    )
                });
                assert_ne!(resolve_new_id, resolve_old_id);
                window
                    .update(cx, |_, w, cx| {
                        notif_view.update(cx, |overlay, cx| {
                            overlay.invoke_action(resolve_old_id, 0, w, cx);
                        });
                    })
                    .expect("ignore stale resolved ID");
                assert_eq!(resolve_v2_runs.load(Ordering::SeqCst), 0);
                assert_eq!(
                    notif_view.read(cx).id_for_key("resolve-exit-check"),
                    Some(resolve_new_id)
                );
                view.update(cx, |ws, cx| {
                    ws.resolve_notification("resolve-exit-check", cx);
                });
                assert!(
                    notif_view
                        .read(cx)
                        .id_for_key("resolve-exit-check")
                        .is_none()
                );

                // Force-closing from inbox immediately releases key and callback before exit ends.
                let close_token = Arc::new(());
                let close_token_cb = close_token.clone();
                let close_old_id = view.update(cx, |ws, cx| {
                    ws.notify(
                        NotificationSpec::new("Close exit", "Pending", NotifKind::Error)
                            .key("close-exit-check")
                            .urgent()
                            .action(NotifAction::primary(
                                "Fix",
                                Rc::new(move |_, _, _| {
                                    let _strong = Arc::strong_count(&close_token_cb);
                                }),
                            )),
                        cx,
                    )
                });
                assert_eq!(Arc::strong_count(&close_token), 2);
                notif_view.update(cx, |overlay, cx| {
                    overlay.dismiss_from_inbox(close_old_id, true, cx);
                });
                assert!(notif_view.read(cx).id_for_key("close-exit-check").is_none());
                assert!(!notif_view.read(cx).is_on_screen_by_key("close-exit-check"));
                assert_eq!(Arc::strong_count(&close_token), 1);
                let close_v2_runs = Arc::new(AtomicUsize::new(0));
                let close_v2_runs_cb = close_v2_runs.clone();
                let close_new_id = view.update(cx, |ws, cx| {
                    ws.notify(
                        NotificationSpec::new("Close exit v2", "Pending", NotifKind::Error)
                            .key("close-exit-check")
                            .urgent()
                            .action(NotifAction::primary(
                                "Fix",
                                Rc::new(move |_, _, _| {
                                    close_v2_runs_cb.fetch_add(1, Ordering::SeqCst);
                                }),
                            )),
                        cx,
                    )
                });
                assert_ne!(close_new_id, close_old_id);
                window
                    .update(cx, |_, w, cx| {
                        notif_view.update(cx, |overlay, cx| {
                            overlay.invoke_action(close_old_id, 0, w, cx);
                        });
                    })
                    .expect("ignore stale closed ID");
                assert_eq!(close_v2_runs.load(Ordering::SeqCst), 0);
                assert_eq!(
                    notif_view.read(cx).id_for_key("close-exit-check"),
                    Some(close_new_id)
                );
                notif_view.update(cx, |overlay, cx| {
                    overlay.dismiss_from_inbox(close_new_id, true, cx);
                });
                assert!(notif_view.read(cx).id_for_key("close-exit-check").is_none());

                // Clear-all (screen and inbox) releases non-sticky exiting keys immediately.
                let clear_old_id = view.update(cx, |ws, cx| {
                    ws.notify(
                        NotificationSpec::new("Clear exit", "Actionless", NotifKind::Error)
                            .key("clear-exit-check")
                            .urgent(),
                        cx,
                    )
                });
                notif_view.update(cx, |overlay, cx| overlay.clear_all_screen(cx));
                assert!(notif_view.read(cx).id_for_key("clear-exit-check").is_none());
                assert!(!notif_view.read(cx).is_on_screen_by_key("clear-exit-check"));
                let clear_mid_id = view.update(cx, |ws, cx| {
                    ws.notify(
                        NotificationSpec::new("Clear exit v2", "Actionless", NotifKind::Error)
                            .key("clear-exit-check")
                            .urgent(),
                        cx,
                    )
                });
                assert_ne!(clear_mid_id, clear_old_id);
                notif_view.update(cx, |overlay, cx| overlay.clear_all_inbox(cx));
                assert!(notif_view.read(cx).id_for_key("clear-exit-check").is_none());
                let clear_new_id = view.update(cx, |ws, cx| {
                    ws.notify(
                        NotificationSpec::new("Clear exit v3", "Actionless", NotifKind::Error)
                            .key("clear-exit-check")
                            .urgent(),
                        cx,
                    )
                });
                assert_ne!(clear_new_id, clear_mid_id);
                notif_view.update(cx, |overlay, cx| overlay.clear_all_inbox(cx));
                assert!(notif_view.read(cx).id_for_key("clear-exit-check").is_none());

                // A sticky decision dismissed from screen stays in the inbox, merges in place
                // with the same ID, blocks stale screen clicks, and runs the new inbox action.
                let sticky_old_runs = Arc::new(AtomicUsize::new(0));
                let sticky_old_runs_cb = sticky_old_runs.clone();
                let sticky_old_token = Arc::new(());
                let sticky_old_token_cb = sticky_old_token.clone();
                let sticky_old_id = view.update(cx, |ws, cx| {
                    ws.notify(
                        NotificationSpec::new("Sticky original", "Pending", NotifKind::Error)
                            .key("sticky-merge-exit")
                            .urgent()
                            .action(NotifAction::primary(
                                "Review",
                                Rc::new(move |_, _, _| {
                                    let _strong = Arc::strong_count(&sticky_old_token_cb);
                                    sticky_old_runs_cb.fetch_add(1, Ordering::SeqCst);
                                }),
                            )),
                        cx,
                    )
                });
                notif_view.update(cx, |overlay, cx| {
                    overlay.dismiss_from_screen(sticky_old_id, false, cx);
                });
                assert!(!notif_view.read(cx).is_on_screen_by_key("sticky-merge-exit"));
                assert_eq!(
                    notif_view.read(cx).id_for_key("sticky-merge-exit"),
                    Some(sticky_old_id)
                );
                let sticky_new_runs = Arc::new(AtomicUsize::new(0));
                let sticky_new_runs_cb = sticky_new_runs.clone();
                let sticky_merged_id = view.update(cx, |ws, cx| {
                    ws.notify(
                        NotificationSpec::new("Sticky merged", "Updated", NotifKind::Error)
                            .key("sticky-merge-exit")
                            .urgent()
                            .action(NotifAction::primary(
                                "Review",
                                Rc::new(move |_, _, _| {
                                    sticky_new_runs_cb.fetch_add(1, Ordering::SeqCst);
                                }),
                            )),
                        cx,
                    )
                });
                assert_eq!(sticky_merged_id, sticky_old_id);
                assert_eq!(Arc::strong_count(&sticky_old_token), 1);
                assert!(!notif_view.read(cx).is_on_screen_by_key("sticky-merge-exit"));
                assert_eq!(
                    notif_view
                        .read(cx)
                        .title_for_key("sticky-merge-exit")
                        .as_ref()
                        .map(|s| s.as_ref()),
                    Some("Sticky merged")
                );
                window
                    .update(cx, |_, w, cx| {
                        notif_view.update(cx, |overlay, cx| {
                            overlay.invoke_screen_action(sticky_old_id, 0, w, cx);
                        });
                    })
                    .expect("block stale screen click on hidden sticky decision");
                assert_eq!(sticky_old_runs.load(Ordering::SeqCst), 0);
                assert_eq!(sticky_new_runs.load(Ordering::SeqCst), 0);
                assert_eq!(
                    notif_view.read(cx).id_for_key("sticky-merge-exit"),
                    Some(sticky_old_id)
                );
                window
                    .update(cx, |_, w, cx| {
                        notif_view.update(cx, |overlay, cx| {
                            overlay.invoke_action(sticky_old_id, 0, w, cx);
                        });
                    })
                    .expect("invoke merged sticky decision from inbox");
                assert_eq!(sticky_old_runs.load(Ordering::SeqCst), 0);
                assert_eq!(sticky_new_runs.load(Ordering::SeqCst), 1);
                assert_eq!(notif_view.read(cx).id_for_key("sticky-merge-exit"), Some(sticky_old_id));
                assert_eq!(notif_view.read(cx).is_read_by_key("sticky-merge-exit"), Some(true));
                view.update(cx, |ws, cx| ws.resolve_notification("sticky-merge-exit", cx));
                assert!(notif_view.read(cx).id_for_key("sticky-merge-exit").is_none());
                assert_eq!(notif_view.read(cx).on_screen_count(), 0);

                // Shared recovery reconciliation handles dropped events, archive warning
                // upgrade, late-warning suppression, replay idempotence, manual close/clear,
                // expiry, and fifth-entry replacement without touching ordinary notices.
                let ids: Vec<openless_core::SessionId> =
                    (0..5).map(|_| openless_core::SessionId::new()).collect();
                let keys: Vec<String> = ids
                    .iter()
                    .map(|id| crate::capsule::cards::unsaved_dictation_key(*id))
                    .collect();
                let ordinary_warn_id = openless_core::SessionId::new();
                let ordinary_warn_key =
                    crate::capsule::cards::unsaved_dictation_key(ordinary_warn_id);
                let live_initial = [
                    (ids[0], std::time::Duration::from_secs(30)),
                    (ids[1], std::time::Duration::from_secs(60)),
                ];
                let unread_before = view.read(cx).unread_notifications;
                let (sticky_keep_id, id1_notif) = view.update(cx, |ws, cx| {
                    let sticky = ws.notify(
                        NotificationSpec::new("Keep decision", "Pending", NotifKind::Update)
                            .key("sticky-reconcile")
                            .decision()
                            .action(NotifAction::primary("Open", Rc::new(|_, _, _| {}))),
                        cx,
                    );
                    ws.event(
                        openless_core::BackendEvent {
                            sequence: 93,
                            session_id: Some(ordinary_warn_id),
                            kind: BackendEventKind::Notification(
                                openless_core::types::NotificationPayload {
                                    level: openless_core::NotificationLevel::Warning,
                                    message: openless_core::history::HISTORY_WRITE_WARNING.into(),
                                },
                            ),
                        },
                        cx,
                    );
                    ws.event(
                        openless_core::BackendEvent {
                            sequence: 94,
                            session_id: Some(ids[1]),
                            kind: BackendEventKind::Notification(
                                openless_core::types::NotificationPayload {
                                    level: openless_core::NotificationLevel::Warning,
                                    message: openless_core::history::HISTORY_WRITE_WARNING.into(),
                                },
                            ),
                        },
                        cx,
                    );
                    ws.apply_unsaved_dictations(&live_initial, true, cx);
                    let id1_notif = ws
                        .notifications_view
                        .read(cx)
                        .id_for_key(&keys[1])
                        .expect("rebuilt recovery entry for ids[1]");
                    ws.finish_unsaved_copy_feedback(&keys[1], 0, true, cx);
                    ws.finish_unsaved_copy_feedback(&keys[1], 1, false, cx);
                    (sticky, id1_notif)
                });
                assert_eq!(notif_view.read(cx).on_screen_count(), 0);
                assert!(notif_view.read(cx).id_for_key(&keys[0]).is_some());
                assert!(notif_view.read(cx).id_for_key(&keys[1]).is_some());
                assert!(notif_view.read(cx).id_for_key(&ordinary_warn_key).is_some());
                assert_eq!(
                    notif_view.read(cx).id_for_key("sticky-reconcile"),
                    Some(sticky_keep_id)
                );
                assert_eq!(notif_view.read(cx).is_read_by_key(&keys[1]), Some(true));
                assert_eq!(
                    notif_view
                        .read(cx)
                        .action_copy_status_by_key(&keys[1], 0),
                    Some(ActionCopyStatus::Copied)
                );
                assert_eq!(
                    notif_view
                        .read(cx)
                        .action_copy_status_by_key(&keys[1], 1),
                    Some(ActionCopyStatus::Failed)
                );
                // Unread count reflects sticky + ordinary archive warning + unread ids[0].
                assert_eq!(view.read(cx).unread_notifications, unread_before + 3);

                // Replaying reconciliation and a late archive warning preserve read/copy state.
                view.update(cx, |ws, cx| {
                    ws.event(
                        openless_core::BackendEvent {
                            sequence: 95,
                            session_id: Some(ids[1]),
                            kind: BackendEventKind::Notification(
                                openless_core::types::NotificationPayload {
                                    level: openless_core::NotificationLevel::Warning,
                                    message: openless_core::history::HISTORY_WRITE_WARNING.into(),
                                },
                            ),
                        },
                        cx,
                    );
                    ws.apply_unsaved_dictations(
                        &[
                            (ids[0], std::time::Duration::from_secs(20)),
                            (ids[1], std::time::Duration::from_secs(50)),
                        ],
                        true,
                        cx,
                    );
                });
                assert_eq!(notif_view.read(cx).id_for_key(&keys[1]), Some(id1_notif));
                assert_eq!(notif_view.read(cx).is_read_by_key(&keys[1]), Some(true));
                assert_eq!(
                    notif_view
                        .read(cx)
                        .action_copy_status_by_key(&keys[1], 0),
                    Some(ActionCopyStatus::Copied)
                );
                assert_eq!(
                    notif_view
                        .read(cx)
                        .action_copy_status_by_key(&keys[1], 1),
                    Some(ActionCopyStatus::Failed)
                );
                assert_eq!(view.read(cx).unread_notifications, unread_before + 3);

                // Manual close suppresses resurrection while the session remains live.
                let id0_notif = notif_view
                    .read(cx)
                    .id_for_key(&keys[0])
                    .expect("ids[0] present");
                notif_view.update(cx, |overlay, cx| {
                    overlay.dismiss_from_inbox(id0_notif, true, cx);
                });
                view.update(cx, |ws, cx| {
                    ws.event(
                        openless_core::BackendEvent {
                            sequence: 96,
                            session_id: Some(ids[0]),
                            kind: BackendEventKind::Notification(
                                openless_core::types::NotificationPayload {
                                    level: openless_core::NotificationLevel::Warning,
                                    message: openless_core::history::HISTORY_WRITE_WARNING.into(),
                                },
                            ),
                        },
                        cx,
                    );
                    ws.apply_unsaved_dictations(&live_initial, true, cx);
                });
                assert!(notif_view.read(cx).id_for_key(&keys[0]).is_none());
                assert!(view.read(cx).has_presented_unsaved_dictation(ids[0]));
                assert!(notif_view.read(cx).id_for_key(&keys[1]).is_some());

                // Clear all suppresses live entries from rebuilding while preserving sticky decisions.
                notif_view.update(cx, |overlay, cx| overlay.clear_all_inbox(cx));
                view.update(cx, |ws, cx| {
                    ws.apply_unsaved_dictations(&live_initial, true, cx);
                });
                assert!(notif_view.read(cx).id_for_key(&keys[0]).is_none());
                assert!(notif_view.read(cx).id_for_key(&keys[1]).is_none());
                assert!(notif_view.read(cx).id_for_key("sticky-reconcile").is_some());

                // Expiry cleans tracked IDs without touching sticky decisions or ordinary warnings.
                let ordinary_after_clear_id = openless_core::SessionId::new();
                let ordinary_after_clear_key =
                    crate::capsule::cards::unsaved_dictation_key(ordinary_after_clear_id);
                view.update(cx, |ws, cx| {
                    ws.notify(
                        NotificationSpec::new("Ordinary fail", "Saved", NotifKind::Error)
                            .key(ordinary_after_clear_key.clone())
                            .action(NotifAction::primary("View", Rc::new(|_, _, _| {}))),
                        cx,
                    );
                    ws.apply_unsaved_dictations(&[], false, cx);
                });
                assert!(!view.read(cx).has_presented_unsaved_dictation(ids[0]));
                assert!(!view.read(cx).has_presented_unsaved_dictation(ids[1]));
                assert!(
                    notif_view
                        .read(cx)
                        .id_for_key(&ordinary_after_clear_key)
                        .is_some()
                );
                assert!(notif_view.read(cx).id_for_key("sticky-reconcile").is_some());

                // Fifth entry evicts oldest and rebuilds only the missing new entry.
                let four = [
                    (ids[0], std::time::Duration::from_secs(30)),
                    (ids[1], std::time::Duration::from_secs(60)),
                    (ids[2], std::time::Duration::from_secs(90)),
                    (ids[3], std::time::Duration::from_secs(120)),
                ];
                let replaced = [
                    (ids[1], std::time::Duration::from_secs(50)),
                    (ids[2], std::time::Duration::from_secs(80)),
                    (ids[3], std::time::Duration::from_secs(110)),
                    (ids[4], std::time::Duration::from_secs(150)),
                ];
                view.update(cx, |ws, cx| {
                    ws.apply_unsaved_dictations(&four, true, cx);
                    ws.finish_unsaved_copy_feedback(&keys[1], 0, true, cx);
                    ws.apply_unsaved_dictations(&replaced, true, cx);
                });
                assert!(notif_view.read(cx).id_for_key(&keys[0]).is_none());
                assert!(!view.read(cx).has_presented_unsaved_dictation(ids[0]));
                assert!(notif_view.read(cx).id_for_key(&keys[1]).is_some());
                assert_eq!(notif_view.read(cx).is_read_by_key(&keys[1]), Some(true));
                assert_eq!(
                    notif_view
                        .read(cx)
                        .action_copy_status_by_key(&keys[1], 0),
                    Some(ActionCopyStatus::Copied)
                );
                assert!(notif_view.read(cx).id_for_key(&keys[4]).is_some());
                assert!(view.read(cx).has_presented_unsaved_dictation(ids[4]));

                // Final expiry clears all recovery notifications and tracked IDs.
                view.update(cx, |ws, cx| {
                    ws.apply_unsaved_dictations(&[], false, cx);
                });
                for (id, key) in ids.iter().zip(keys.iter()) {
                    assert!(notif_view.read(cx).id_for_key(key).is_none());
                    assert!(!view.read(cx).has_presented_unsaved_dictation(*id));
                }
                assert!(notif_view.read(cx).id_for_key("sticky-reconcile").is_some());
            }

            let _ = window.update(cx, |_, w, _| {
                w.remove_window();
            });
        }

        // All assertions passed — exit cleanly without blocking on headless event loop.
        std::process::exit(0);
    });
}

// Run the overlay_reentrancy integration test with OPENLESS_VISUAL_CAPTURE_DIR
// set to an output directory.
// All inputs and stores are synthetic.
// UI actions are dispatched directly to the test window, never to the system.
#[cfg(all(target_os = "macos", debug_assertions))]
mod visual_capture {
    use super::*;
    use crate::locale::Language;
    use openless_core::{
        ChannelKind, HistoryInsertStatus, MicrophoneDevice, PermissionSnapshot, PermissionState,
        PlatformApi, SecretValue,
        credential_accounts::credential_key,
        shared_types::{CredentialsStatus, PipelineMode, PlatformCapabilities, ThemeMode},
        sync::{CreatedVault, SyncMode, SyncState, SyncStatus},
        usage_ledger::{
            ReportedTokens, ServiceKind, ServiceOutcome, ServicePurpose, UsageLedger, UsageRecord,
            UsageRecorder,
        },
    };
    use raw_window_handle::{HasWindowHandle, RawWindowHandle};
    use serde_json::json;
    use std::{
        cell::Cell,
        ffi::{c_char, c_void},
        path::PathBuf,
        process::Command,
        time::Duration,
    };

    type Reply<T> = futures_util::future::BoxFuture<'static, Result<T, BackendError>>;

    #[derive(Default)]
    struct Devices;

    impl PlatformApi for Devices {
        fn capabilities(&self) -> Reply<PlatformCapabilities> {
            Box::pin(async { Ok(PlatformCapabilities::default()) })
        }
        fn microphone_devices(&self) -> Reply<Vec<MicrophoneDevice>> {
            Box::pin(async {
                Ok(["MacBook Pro 麦克风", "AirPods Pro", "Shure MV7+"]
                    .into_iter()
                    .enumerate()
                    .map(|(i, name)| MicrophoneDevice {
                        id: i.to_string(),
                        name: name.into(),
                        is_default: i == 0,
                    })
                    .collect())
            })
        }
        fn permission_snapshot(&self) -> Reply<PermissionSnapshot> {
            Box::pin(async {
                Ok(PermissionSnapshot {
                    microphone: PermissionState::Granted,
                    accessibility: PermissionState::Denied,
                })
            })
        }
        fn request_permission(
            &self,
            _: openless_core::permissions::PermissionTarget,
        ) -> Reply<PermissionSnapshot> {
            panic!("capture cannot prompt for permissions")
        }
        fn hotkey_status(&self) -> Reply<HotkeyStatus> {
            Box::pin(async {
                Ok(HotkeyStatus {
                    adapter: HotkeyAdapterKind::MacEventTap,
                    state: HotkeyStatusState::Installed,
                    last_error: None,
                    message: None,
                })
            })
        }
    }

    const NOTES: &[(&str, &str)] = &[
        (
            "Notion",
            "明天下午三点和设计组过一下新版录音流程。\n\n先试试在咖啡店里用蓝牙耳机听写，再换回电脑麦克风，看看字幕能不能接上。把两次的结果都记在 Notion 里。",
        ),
        (
            "Slack",
            "Could you send me the updated Figma link before our design review?",
        ),
        ("微信", "我到车站了，在北门旁边的书店等你。"),
        (
            "备忘录",
            "周六的市集要带帆布袋、保温杯，还有上次没用完的胶卷。",
        ),
        (
            "Mail",
            "Thanks for the notes. I’ll add a short example and send the revised draft by Friday.",
        ),
        (
            "Linear",
            "切换到深色模式后，检查输入框的光标和选中文字的对比度。",
        ),
        (
            "Obsidian",
            "访谈里有个小细节，大家经常在走路的时候记下灵感。",
        ),
        ("微信", "这家店的手冲很好喝，下次试试云南的豆子。"),
        (
            "Notion",
            "把新同事的入职指南分成三部分，先介绍团队，再讲项目，最后附上常用链接。",
        ),
        (
            "Slack",
            "I’ve moved the weekly sync to 10:30. The calendar invite is up to date.",
        ),
        (
            "Mail",
            "谢谢你整理这些采访记录。我读完第二篇后还有几个问题，周四一起聊聊。",
        ),
        ("备忘录", "回家路上买一小袋橙子，顺便去取冲洗好的相片。"),
        (
            "Linear",
            "给 Safari 里的多行文本框补一个回归测试，覆盖粘贴后光标的位置。",
        ),
        (
            "Notion",
            "The first prototype is ready. Let’s test the keyboard shortcuts with a new account.",
        ),
        (
            "Obsidian",
            "今天读到一个有意思的比喻，写作像收拾房间，先把不需要的东西拿走。",
        ),
        ("Slack", "刚把演示视频传到共享文件夹了，字幕有中英文两版。"),
        ("备忘录", "下次去台南要早点出门，赶上清晨的第一班车。"),
    ];

    fn provider_usage(n: usize, ms: i64, duration: u64, text: &str) -> UsageRecord {
        let hits = 1024 + n % 7 * 128;
        let fresh = 196 + n * 47 % 891;
        let output = text.chars().count() + 8;
        let (provider, model, protocol, usage) = match n % 3 {
            0 => (
                "deepseek",
                "deepseek-chat",
                "chat_completions",
                json!({
                    "prompt_tokens": hits + fresh, "prompt_cache_hit_tokens": hits,
                    "prompt_cache_miss_tokens": fresh, "completion_tokens": output
                }),
            ),
            1 => (
                "openai",
                "gpt-4.1-mini",
                "responses",
                json!({
                    "input_tokens": hits + fresh, "input_tokens_details":{"cached_tokens": hits},
                    "output_tokens": output
                }),
            ),
            _ => (
                "anthropic",
                "claude-sonnet-4-5",
                "messages",
                json!({
                    "input_tokens": fresh, "cache_read_input_tokens": hits,
                    "cache_creation_input_tokens": 128 + n % 5 * 32, "output_tokens": output
                }),
            ),
        };
        let tokens = ReportedTokens::from_response(&json!({"usage":usage})).unwrap();
        let omni = n % 12 == 10;
        UsageRecord {
            id: uuid::Uuid::new_v4(),
            occurred_at_ms: ms,
            kind: if omni {
                ServiceKind::Multimodal
            } else {
                ServiceKind::Llm
            },
            purpose: if omni {
                ServicePurpose::Dictation
            } else if n % 11 == 5 {
                ServicePurpose::Translation
            } else {
                ServicePurpose::DictationPostprocess
            },
            outcome: ServiceOutcome::Succeeded,
            provider: Some(provider.into()),
            service: Some(provider.into()),
            protocol: Some(protocol.into()),
            channel: Some(provider.into()),
            model: Some(if omni { "gpt-4o-audio-preview" } else { model }.into()),
            input_accounting: tokens.input_accounting,
            input_tokens: tokens.input,
            output_tokens: tokens.output,
            cached_input_tokens: tokens.cached_input,
            cache_write_input_tokens: tokens.cache_write_input,
            reasoning_tokens: None,
            synthesized_characters: None,
            audio_ms: omni.then_some(duration),
        }
    }

    fn seed_vocabulary(core: &OpenLessBackend) -> Result<()> {
        for term in [
            "多模态",
            "设计系统",
            "Apple Silicon",
            "SwiftUI",
            "Hugging Face",
            "本地模型",
            "Claude",
            "文字润色",
            "OpenAI",
            "音频设备",
            "Zed",
            "模型上下文",
            "实时字幕",
            "TypeScript",
            "向量检索",
            "听写记录",
            "提示缓存",
            "智能分段",
            "语音转写",
            "Rust",
            "OpenLess",
            "GPUI",
            "Figma",
            "思源黑体",
            "Linear",
            "MacBook Pro",
            "GitHub Actions",
            "跨设备同步",
            "Obsidian",
            "Core Audio",
            "DeepSeek",
            "语音听写",
            "Notion",
            "Prompt Cache",
            "智能麦克风",
            "WebDAV",
            "AirPods Pro",
            "设计评审",
        ] {
            let entry = core.add_vocabulary(term.into(), None)?;
            if matches!(
                term,
                "Core Audio" | "WebDAV" | "TypeScript" | "GitHub Actions" | "本地模型" | "Figma"
            ) {
                core.set_vocabulary_enabled(&entry.id, false)?;
            }
        }
        for text in NOTES.iter().map(|(_, text)| text) {
            core.record_vocabulary_hits(text)?;
        }
        Ok(())
    }

    fn seed(core: &OpenLessBackend, ledger: &UsageLedger) -> Result<()> {
        use jiff::{Span, Timestamp, ZonedDateTime};
        let now = ZonedDateTime::now();
        let activity = core.repositories().activity;
        let mut sessions = Vec::new();
        for day in 0..30 {
            let date = now.date().checked_sub(Span::new().days(day))?;
            let midnight = date
                .to_zoned_datetime(now.time_zone().clone())?
                .timestamp()
                .as_millisecond();
            let end = if day == 0 {
                now.timestamp().as_millisecond()
            } else {
                midnight + 78_000_000
            };
            let count = [
                9, 4, 6, 2, 8, 7, 3, 5, 1, 4, 6, 7, 5, 3, 2, 4, 8, 6, 5, 4, 7, 2, 5, 3, 4, 6, 8, 5,
                2, 4,
            ][day as usize];
            for i in 0..count {
                let ms = end - (end - midnight) * (i + 1) / (count + 1);
                let n = sessions.len();
                let (app, text) = NOTES[n % NOTES.len()];
                let duration =
                    1200 + text.chars().count() as u64 * if text.is_ascii() { 72 } else { 236 };
                let record = provider_usage(n, ms, duration, text);
                let status = if n % 7 == 1 {
                    HistoryInsertStatus::PasteSent
                } else {
                    HistoryInsertStatus::Inserted
                };
                let session = serde_json::from_value(json!({
                    "id": uuid::Uuid::new_v4().to_string(), "source": "voice",
                    "createdAt": openless_core::timestamps::utc_text(Timestamp::from_millisecond(ms)?),
                    "rawTranscript": text.replace(['，', '。', '\n'], " "), "finalText": text,
                    "mode": "light", "appName": app, "insertStatus": status, "durationMs": duration,
                    "pipelineMode": if record.kind == ServiceKind::Multimodal { "multimodal" } else { "traditional" },
                    "translationActive": record.purpose == ServicePurpose::Translation,
                    "asrProvider": "openai", "asrModel": "whisper-1", "llmProvider": record.provider,
                    "llmModel": record.model,
                    "asrMs": 175 + n % 8 * 13, "polishMs": 358 + n % 9 * 39
                }))?;
                assert!(ledger.append(ledger.generation(), record)?);
                sessions.push(session);
                core.record_activity(&date.to_string(), text.chars().count() as u64, duration)?;
                activity.bump_app(&date.to_string(), Some(app))?;
            }
        }
        let n = sessions.len();
        for session in sessions.into_iter().rev() {
            core.append_history(session, 365, Some(200))?;
        }
        for day in (31..365).filter(|d| (d * 71 + d * d * 53) % 97 < 34) {
            let date = now.date().checked_sub(Span::new().days(day))?;
            for _ in 0..1 + (day * 17 + day * day * 31) % 5 {
                core.record_activity(&date.to_string(), 52, 13800)?;
            }
        }
        seed_vocabulary(core)?;
        let records = core.list_history()?;
        let logs = ledger.list()?;
        assert_eq!(records.len(), n);
        assert_eq!(logs.len(), n);
        assert_eq!(records[0].final_text, NOTES[0].1);
        assert_eq!(records[0].insert_status, HistoryInsertStatus::Inserted);
        assert_eq!(records[1].insert_status, HistoryInsertStatus::PasteSent);
        assert!(logs.iter().any(|r| r.cache_write_input_tokens.is_some()));
        println!(
            "Seeded {n} dictations, {} ledger entries and {} terms",
            logs.len(),
            core.list_vocabulary()?.len()
        );
        Ok(())
    }

    async fn seed_channels(core: &OpenLessBackend) -> Result<()> {
        for (provider, name, model) in [
            ("deepseek", "DeepSeek", "deepseek-chat"),
            ("openai", "OpenAI", "gpt-4.1-mini"),
        ] {
            let id = core
                .create_channel(ChannelKind::Llm, provider.into(), name.into())
                .await?;
            for (account, value) in [
                ("ark.model_id", model),
                ("ark.api_key", "visual-fixture-not-a-real-key"),
            ] {
                core.set_credential(
                    credential_key(account, Some(id.clone()))?,
                    SecretValue::new(value),
                )
                .await?;
            }
        }
        assert_eq!(core.list_channels(ChannelKind::Llm).await?.len(), 2);
        Ok(())
    }

    fn notify(s: &mut Workspace, cx: &mut Context<Workspace>) {
        for (kind, title, body, action) in [
            (
                NotifKind::Update,
                "有新版本可用",
                "这次更新改善了蓝牙耳机切换时的录音体验。",
                "查看更新",
            ),
            (
                NotifKind::Security,
                "辅助功能权限已关闭",
                "重新开启后，听写结果就能自动插入光标位置。",
                "查看权限",
            ),
            (
                NotifKind::Sync,
                "有一处同步冲突",
                "你在两台设备上修改了「会议纪要」，请选择要保留的版本。",
                "查看更改",
            ),
        ] {
            s.notify(
                NotificationSpec::new(title, body, kind)
                    .decision()
                    .action(NotifAction::primary(action, Rc::new(|_, _, _| {}))),
                cx,
            );
        }
        assert_eq!(s.unread_notifications, 3);
    }

    // Open each offline sync state in a separate disposable local store.
    // Never configure a remote, issue a challenge, or submit a reset.
    fn sync_desktop(parent: &Desktop, state: SyncStatus) -> Result<Arc<Desktop>> {
        let mut config = parent.core.config().clone();
        config
            .data_dir
            .push(format!("sync-{:?}-{:?}", state.mode, state.state));
        config.cache_dir = config.data_dir.join("cache");
        std::fs::create_dir_all(&config.data_dir)?;
        let _schema =
            openless_core::BackendRepositories::open(&config.data_dir, &config.platform_profile)?;
        let fixture = json!({"revision":"visual","status":state}).to_string();
        let path = openless_core::store::database_path(&config.data_dir);
        let status = Command::new("/usr/bin/sqlite3")
            .args(["-batch", "-init", "/dev/null"])
            .arg(path)
            .arg(format!(
                "INSERT INTO sync_settings VALUES (1,CAST('{}' AS BLOB));",
                fixture.replace('\'', "''")
            ))
            .status()?;
        anyhow::ensure!(status.success(), "unable to seed the isolated sync fixture");
        let core = Arc::new(OpenLessBackend::new(
            config,
            BackendDependencies::unsupported(),
        )?);
        assert_eq!(core.sync_status()?.state, state.state);
        let (messages, inbox) = async_channel::bounded(64);
        Ok(Arc::new(Desktop {
            core,
            platform: Arc::new(TestPlatform),
            messages,
            inbox,
        }))
    }

    fn window_number(window: &Window) -> i64 {
        #[link(name = "objc")]
        unsafe extern "C" {
            fn sel_registerName(name: *const c_char) -> *const c_void;
            fn objc_msgSend();
        }
        let RawWindowHandle::AppKit(view) =
            HasWindowHandle::window_handle(window).unwrap().as_raw()
        else {
            panic!("expected a macOS view");
        };
        // SAFETY: GPUI owns this live NSView on the main thread. The two
        // selectors have no arguments and return NSWindow* and NSInteger.
        unsafe {
            let parent: unsafe extern "C" fn(*mut c_void, *const c_void) -> *mut c_void =
                std::mem::transmute(objc_msgSend as *const ());
            let number: unsafe extern "C" fn(*mut c_void, *const c_void) -> i64 =
                std::mem::transmute(objc_msgSend as *const ());
            let native = parent(view.ns_view.as_ptr(), sel_registerName(c"window".as_ptr()));
            assert!(!native.is_null());
            let id = number(native, sel_registerName(c"windowNumber".as_ptr()));
            assert!(id > 0);
            id
        }
    }

    async fn wait(ms: u64) {
        Timer::after(Duration::from_millis(ms)).await;
    }

    async fn capture(
        win: AnyWindowHandle,
        cx: &mut AsyncApp,
        dir: &Path,
        name: &str,
        delay: u64,
    ) -> Result<()> {
        wait(delay).await;
        let (id, viewport, scale) = win.update(cx, |_, w, _| {
            (window_number(w), w.viewport_size(), w.scale_factor())
        })?;
        anyhow::ensure!(scale == 2., "visual capture needs a Retina display at @2x");
        let path = dir.join(format!("{name}.png"));
        println!("Capturing {name} window #{id} {viewport:?} @{scale}x");
        tokio::task::spawn_blocking(move || -> Result<()> {
            let staging = tempfile::Builder::new()
                .prefix("capture-")
                .tempdir_in(path.parent().unwrap())?;
            let file = staging.path().join("frame.png");
            let status = Command::new("/usr/sbin/screencapture")
                .args(["-x", "-o", "-l", &id.to_string()])
                .arg(&file)
                .status()?;
            anyhow::ensure!(status.success(), "screencapture failed: {status}");
            let image = image::open(&file)?.into_rgba8();
            let expected = (
                f32::from(viewport.width) * scale,
                f32::from(viewport.height) * scale,
            );
            anyhow::ensure!(
                image.dimensions() == (expected.0 as u32, expected.1 as u32),
                "PNG size {:?} differs from live window {expected:?}",
                image.dimensions()
            );
            let (mut n, mut sum, mut square) = (0f64, 0f64, 0f64);
            for pixel in image.pixels().step_by(13) {
                let [r, g, b, a] = pixel.0;
                if a < 192 {
                    continue;
                }
                let y = (f64::from(r) + 2. * f64::from(g) + f64::from(b)) / 4.;
                n += 1.;
                sum += y;
                square += y * y;
            }
            let deviation = (square / n - (sum / n).powi(2)).sqrt();
            anyhow::ensure!(
                n > 200. && deviation > 2.,
                "empty or uniform image at {}",
                path.display()
            );
            std::fs::rename(file, &path)?;
            println!(
                "Captured {} {}×{} (brightness SD {deviation:.2})",
                path.display(),
                image.width(),
                image.height()
            );
            Ok(())
        })
        .await?
    }

    mod history_scroll;

    struct Tour {
        win: AnyWindowHandle,
        view: Entity<Workspace>,
        dir: PathBuf,
    }

    const LIGHT_100: ThemeMode = ThemeMode::Light;
    const DARK_100: ThemeMode = ThemeMode::Dark;
    const STANDARD: (f32, f32) = (1000., 700.);

    impl Tour {
        fn update(
            &self,
            cx: &mut AsyncApp,
            f: impl FnOnce(&mut Workspace, &mut Window, &mut Context<Workspace>),
        ) -> Result<()> {
            self.win.update(cx, |_, w, cx| {
                self.view.update(cx, |s, cx| {
                    f(s, w, cx);
                    cx.notify();
                })
            })
        }

        fn page(
            &self,
            cx: &mut AsyncApp,
            page: Page,
            (width, height): (f32, f32),
            theme: ThemeMode,
        ) -> Result<()> {
            self.update(cx, |s, w, cx| {
                let wanted = size(px(width), px(height));
                if w.viewport_size() != wanted {
                    w.resize(wanted);
                }
                s.go(page, cx);
                s.prefs.theme_mode = theme;
            })
        }

        async fn shot(&self, cx: &mut AsyncApp, name: &str) -> Result<()> {
            capture(self.win, cx, &self.dir, name, 500).await
        }

        async fn dark_shot(&self, cx: &mut AsyncApp, name: &str) -> Result<()> {
            self.update(cx, |s, _, _| s.prefs.theme_mode = ThemeMode::Dark)?;
            self.shot(cx, &format!("supplemental/{name}")).await?;
            self.update(cx, |s, _, _| s.prefs.theme_mode = ThemeMode::Light)
        }

        fn click(&self, cx: &mut AsyncApp, x: f32, y: f32) -> Result<()> {
            self.win.update(cx, |_, w, cx| {
                let position = point(px(x), px(y));
                for event in [
                    PlatformInput::MouseMove(MouseMoveEvent {
                        position,
                        ..Default::default()
                    }),
                    PlatformInput::MouseDown(MouseDownEvent {
                        position,
                        button: MouseButton::Left,
                        click_count: 1,
                        ..Default::default()
                    }),
                    PlatformInput::MouseUp(MouseUpEvent {
                        position,
                        button: MouseButton::Left,
                        click_count: 1,
                        ..Default::default()
                    }),
                    PlatformInput::MouseMove(MouseMoveEvent {
                        position: point(px(4.), px(32.)),
                        ..Default::default()
                    }),
                ] {
                    w.dispatch_event(event, cx);
                    w.draw(cx).clear();
                }
                w.refresh();
            })
        }

        fn scroll(&self, cx: &mut AsyncApp, dy: f32) -> Result<()> {
            self.win.update(cx, |_, w, cx| {
                w.dispatch_event(
                    PlatformInput::ScrollWheel(ScrollWheelEvent {
                        position: point(px(560.), px(386.)),
                        delta: ScrollDelta::Pixels(point(px(0.), px(dy))),
                        ..Default::default()
                    }),
                    cx,
                );
                w.refresh();
            })
        }

        fn escape(&self, cx: &mut AsyncApp) -> Result<()> {
            self.win.update(cx, |_, w, cx| {
                w.dispatch_event(
                    PlatformInput::KeyDown(KeyDownEvent {
                        keystroke: Keystroke::parse("escape").unwrap(),
                        is_held: false,
                    }),
                    cx,
                );
                w.refresh();
            })
        }

        async fn cloud(&self, cx: &mut AsyncApp) -> Result<()> {
            self.page(cx, Page::Settings, STANDARD, LIGHT_100)?;
            self.update(cx, |s, _, cx| {
                s.settings.focus_search = false;
                s.route_settings("cloudServices", "", cx);
                s.prefs.theme_mode = ThemeMode::Light;
            })?;
            self.shot(cx, "09-cloud-sync-onboarding-light").await?;
            self.dark_shot(cx, "D02-cloud-sync-onboarding-dark").await?;
            let desktop = cx.update(|cx| self.view.read(cx).desktop.clone())?;
            let connected = sync_desktop(
                &desktop,
                SyncStatus {
                    mode: SyncMode::OfficialWebDav,
                    ..Default::default()
                },
            )?;
            self.update(cx, |s, _, _| s.desktop = connected)?;
            self.shot(cx, "evidence/09-cloud-choose-vault").await?;
            let state = SyncStatus {
                mode: SyncMode::OfficialWebDav,
                state: SyncState::Locked,
                passphrase_required: true,
                device_id: Some("sample-device".into()),
                last_synced_at: Some(jiff::Timestamp::now().as_millisecond() - 2_700_000),
                remote_pin: Some("sample-vault".into()),
                ..Default::default()
            };
            let locked = sync_desktop(&desktop, state)?;
            self.update(cx, |s, _, _| {
                let phrase = concat!(
                    "F17A20C9-73B4AD26-819DE04C-",
                    "C7FB124A-3D915FFF-6C2E88A1-",
                    "526AD234-00DFA514-B7C26A91"
                );
                s.seed_capture_recovery(Some(CreatedVault {
                    recovery_phrase: phrase.into(),
                    status: SyncStatus {
                        mode: SyncMode::OfficialWebDav,
                        remote_pin: Some("sample-vault".into()),
                        state: SyncState::Ready,
                        ..Default::default()
                    },
                }));
            })?;
            self.shot(cx, "10-cloud-sync-recovery-key").await?;
            self.dark_shot(cx, "D03-cloud-sync-recovery-key-dark")
                .await?;
            self.update(cx, |s, _, _| {
                s.desktop = locked;
                s.seed_capture_recovery(None);
            })?;
            wait(380).await;
            self.click(cx, 345., 240.)?;
            self.shot(cx, "evidence/11-locked").await?;
            self.click(cx, 326., 546.)?;
            self.shot(cx, "11-cloud-sync-manage-and-keyloss").await?;
            self.dark_shot(cx, "D04-cloud-sync-keyloss-modal-dark")
                .await?;
            self.update(cx, |s, w, cx| {
                assert!(s.has_dialog(), "the disconnect impact dialog must be open");
                s.cancel_dialog(w, cx);
                s.desktop = desktop;
            })?;
            Ok(())
        }

        async fn capsule(&self, cx: &mut AsyncApp) -> Result<()> {
            use crate::window_manager::{self, CapsuleMetrics, OverlayAnchor};
            let meter = Rc::new(Cell::new(0.0f32));
            let lang = Language::new("zh-CN");
            let mut frame = openless_capsule::Frame {
                session_id: uuid::Uuid::new_v4().to_string(),
                sequence: 1,
                state: openless_capsule::CapsulePopupState {
                    phase: "recording".into(),
                    warming: true,
                    audio_level: Some(0.),
                    ..Default::default()
                },
                transcript: String::new(),
                show_transcript: true,
                transcript_hidden: false,
                transcript_font_size: openless_core::UserPreferences::default()
                    .capsule_transcript_font_size as f32,
                processing_count: 0,
                processing_translation: false,
                processing_session_id: None,
                theme: openless_capsule::ThemeMode::Light,
                leaving: false,
                interactive: true,
            };
            let overlay = cx.update(|cx| {
                let display = cx.primary_display().unwrap();
                let metrics = CapsuleMetrics::default();
                let desktop = self.view.read(cx).desktop.clone();
                window_manager::open_popup_overlay(
                    display.id(),
                    window_manager::work_area(display.as_ref()),
                    window_manager::logical_size_ceil(metrics.stage_width, metrics.stage_height),
                    OverlayAnchor::BottomCenter,
                    cx,
                    |_, cx| {
                        cx.new(|_| {
                            let mut panel = crate::capsule::panel::Panel::new(
                                desktop,
                                Rc::new(frame.clone()),
                                lang,
                                meter.clone(),
                            );
                            panel.set_scale(metrics.scale);
                            panel
                        })
                    },
                )
            })??;
            let win: AnyWindowHandle = overlay.handle.into();
            capture(win, cx, &self.dir, "evidence/19-capsule-starting", 85).await?;
            frame.state.warming = false;
            let light = [
                "明天",
                "的设计",
                "评审，",
                "我们",
                "先看",
                "新版",
                "录音",
                "流程。",
            ];
            // As in capsule::transcript_tail, line breaks become spaces. The
            // production caption rail shows only the trailing single line.
            let dark = [
                "\n接着试试",
                "蓝牙耳机，",
                "\n切换设备时，",
                "实时字幕",
                "能不能接上？",
            ];
            for (i, word) in light.into_iter().chain(dark).enumerate() {
                if i == light.len() {
                    frame.theme = openless_capsule::ThemeMode::Dark;
                }
                frame.transcript.push_str(&word.replace('\n', " "));
                frame.sequence += 1;
                meter.set(if i % 2 == 0 { 0.22 } else { 0.58 });
                frame.state.audio_level = Some(meter.get());
                overlay.handle.update(cx, |panel, _, cx| {
                    panel.present(Rc::new(frame.clone()), lang);
                    cx.notify();
                })?;
                wait(72).await;
                if i == 2 {
                    capture(win, cx, &self.dir, "evidence/19-capsule-partial", 500).await?;
                } else if i + 1 == light.len() {
                    capture(win, cx, &self.dir, "19-capsule-starting-and-streaming", 500).await?;
                }
            }
            capture(
                win,
                cx,
                &self.dir,
                "supplemental/D11-capsule-dark-multiline",
                350,
            )
            .await?;
            cx.update(|cx| overlay.close(cx))?;
            Ok(())
        }

        async fn dashboard(&self, cx: &mut AsyncApp, name: &str) -> Result<()> {
            // Use the same pointer position for both frames. A wheel event also
            // updates GPUI's hover target, including the column under the pointer.
            let park_pointer = |cx: &mut AsyncApp| {
                self.win.update(cx, |_, w, cx| {
                    w.dispatch_event(
                        PlatformInput::MouseMove(MouseMoveEvent {
                            position: point(px(4.), px(32.)),
                            ..Default::default()
                        }),
                        cx,
                    );
                    w.draw(cx).clear();
                })
            };
            park_pointer(cx)?;
            self.shot(cx, name).await?;
            self.scroll(cx, -440.)?;
            park_pointer(cx)?;
            let after = format!("evidence/{name}-after-scroll");
            self.shot(cx, &after).await?;
            let before = self.dir.join(format!("{name}.png"));
            let after = self.dir.join(format!("{after}.png"));
            // Compare the entire Retina frame, including the sidebar and macOS chrome.
            tokio::task::spawn_blocking(move || -> Result<()> {
                let a = std::fs::read(before)?;
                let b = std::fs::read(after)?;
                anyhow::ensure!(a == b, "dashboard PNG changed after vertical scrolling");
                Ok(())
            })
            .await??;
            println!("Dashboard {name} byte-identical after a 440 pt wheel gesture");
            Ok(())
        }

        async fn desktop_controls(&self, cx: &mut AsyncApp) -> Result<()> {
            use openless_core::{history::report::ReportPeriod, usage_ledger::ServicePurpose};

            self.page(cx, Page::Overview, STANDARD, LIGHT_100)?;
            self.shot(cx, "activity").await?;
            self.click(cx, 346., 237.)?;
            self.click(cx, 596., 237.)?;
            self.shot(cx, "activity-30-days-characters").await?;
            self.page(cx, Page::Usage, STANDARD, LIGHT_100)?;
            self.shot(cx, "usage").await?;
            self.dark_shot(cx, "usage-dark").await?;

            // In the seeded Chinese ledger choose post-processing, 7 days and Purpose.
            self.click(cx, 875., 100.)?;
            self.click(cx, 586., 100.)?;
            self.click(cx, 325., 100.)?;
            self.shot(cx, "usage-purpose-7-days-postprocess").await?;
            self.update(cx, |s, _, _| {
                assert_eq!(
                    s.usage.visible_filters(),
                    (
                        1,
                        ReportPeriod::Last7Days,
                        Some(ServicePurpose::DictationPostprocess)
                    )
                );
            })?;
            self.click(cx, 938., 54.)?;
            self.update(cx, |s, _, _| {
                assert!(s.has_dialog(), "Clear must ask first")
            })?;
            self.shot(cx, "confirm").await?;
            self.escape(cx)?;
            self.update(cx, |s, _, _| {
                assert!(!s.has_dialog(), "Escape must dismiss confirmation");
            })?;
            // A hidden window has no display ticks. Paint both ends of the exit.
            for delay in [0, crate::motion::PANEL_EXIT_MS.ceil() as u64] {
                wait(delay).await;
                self.win.update(cx, |_, w, cx| {
                    w.refresh();
                    w.draw(cx).clear();
                })?;
            }
            self.click(cx, 275., 100.)?;
            self.click(cx, 736., 100.)?;
            self.click(cx, 654., 100.)?;
            self.update(cx, |s, _, _| {
                assert_eq!(
                    s.usage.visible_filters(),
                    (0, ReportPeriod::Last30Days, None)
                );
            })?;

            self.page(cx, Page::Settings, STANDARD, LIGHT_100)?;
            self.update(cx, |s, _, cx| {
                s.route_settings("general", "", cx);
                s.settings.section = "privacy";
                s.check_permissions(cx);
            })?;
            self.shot(cx, "permissions").await?;
            self.page(cx, Page::Usage, (740., 520.), LIGHT_100)?;
            self.shot(cx, "usage-narrow").await?;
            self.update(cx, |s, _, _| s.apply_locale("en".into()))?;
            self.shot(cx, "usage-en-narrow").await?;
            self.update(cx, |s, _, cx| {
                s.apply_locale("zh-CN".into());
                s.toast_status(s.t("common.copied"), ToastTone::Done, cx);
            })?;
            self.shot(cx, "toast").await
        }

        async fn play(&self, cx: &mut AsyncApp) -> Result<()> {
            std::fs::create_dir_all(self.dir.join("evidence"))?;
            std::fs::create_dir_all(self.dir.join("supplemental"))?;
            if std::env::var("OPENLESS_VISUAL_CAPTURE_ONLY").as_deref() == Ok("history_scroll") {
                return self.history_scroll(cx).await;
            }
            if std::env::var("OPENLESS_VISUAL_CAPTURE_ONLY").as_deref() == Ok("desktop_controls") {
                return self.desktop_controls(cx).await;
            }
            if std::env::var("OPENLESS_VISUAL_CAPTURE_ONLY")
                .ok()
                .as_deref()
                == Some("polish_showcase")
            {
                return self.polish_showcase(cx).await;
            }
            if std::env::var("OPENLESS_VISUAL_CAPTURE_ONLY")
                .ok()
                .as_deref()
                == Some("routing_mic")
            {
                return self.routing_mic(cx).await;
            }
            self.overview_and_usage(cx).await?;
            self.history(cx).await?;
            self.cloud(cx).await?;
            self.channels(cx).await?;
            self.recording_and_privacy(cx).await?;
            self.appearance_and_inbox(cx).await?;
            self.vocabulary_and_styles(cx).await?;
            self.capsule(cx).await?;
            self.special_states(cx).await?;
            self.corner_zoom()
        }

        async fn routing_mic(&self, cx: &mut AsyncApp) -> Result<()> {
            use openless_core::app_style_routing::{query::RouteTarget, AppStyleAssignment};

            self.update(cx, |s, _, _| {
                s.apply_locale("zh-CN".into());
                let core = &s.desktop.core;
                core.seed_app_style_catalog(include_bytes!("../assets/app-catalog.json"))
                    .expect("seed app catalog");
                for (cat, pack) in [
                    ("coding", "builtin.light"),
                    ("chat", "builtin.light"),
                    ("email", "builtin.formal"),
                    ("office", "builtin.formal"),
                    ("writing", "builtin.formal"),
                    ("browser", "builtin.light"),
                ] {
                    core.set_app_style_assignment(AppStyleAssignment::Category {
                        category: cat.into(),
                        style_pack_id: Some(pack.into()),
                    })
                    .expect("set category style");
                }
                let style_pack_id = Some(openless_core::BUILTIN_INTENT_ID.to_string());
                core.set_app_style_assignment(AppStyleAssignment::Category {
                    category: "coding".into(),
                    style_pack_id,
                })
                .expect("set coding intent pack");
                s.styles = core
                    .list_style_packs(&s.prefs.active_style_pack_id)
                    .expect("list style packs");
            })?;

            self.page(cx, Page::Rules, (1160., 780.), LIGHT_100)?;
            self.update(cx, |s, _, cx| {
                s.routing(true, cx);
                s.packs.route_selected = Some(RouteTarget::Category("coding".into()));
                s.packs.route_detail_open = true;
            })?;
            wait(900).await;
            self.shot(cx, "routing-category-detail-wide-light").await?;

            self.update(cx, |s, _, cx| {
                let target = s
                    .desktop
                    .core
                    .app_style_routing()
                    .ok()
                    .and_then(|r| r.catalog.clients.first().map(|c| c.id.clone()))
                    .map(RouteTarget::App);
                if let Some(id) = s
                    .desktop
                    .core
                    .app_style_routing()
                    .ok()
                    .and_then(|r| r.catalog.clients.first().map(|c| c.id.clone()))
                {
                    let _ = s.desktop.core.set_app_style_assignment(AppStyleAssignment::App {
                        app_id: id,
                        style_pack_id: Some("builtin.structured".into()),
                    });
                }
                s.routing(true, cx);
                s.packs.route_selected = target;
                s.packs.route_detail_open = true;
            })?;
            wait(700).await;
            self.shot(cx, "routing-app-detail-wide-light").await?;

            self.page(cx, Page::Rules, (1160., 780.), DARK_100)?;
            self.update(cx, |s, _, _| {
                s.packs.route_selected = Some(RouteTarget::Category("coding".into()));
            })?;
            wait(400).await;
            self.shot(cx, "routing-wide-dark").await?;

            self.page(cx, Page::Rules, (740., 640.), LIGHT_100)?;
            self.update(cx, |s, _, _| {
                s.packs.route_selected = None;
                s.packs.route_detail_open = false;
            })?;
            wait(400).await;
            self.shot(cx, "routing-narrow-list-light").await?;

            self.page(cx, Page::Settings, STANDARD, LIGHT_100)?;
            self.update(cx, |s, _, cx| {
                s.route_settings("general", "recording", cx);
            })?;
            wait(900).await;
            self.shot(cx, "mic-dropdown-recording-light").await?;
            Ok(())
        }

        async fn polish_showcase(&self, cx: &mut AsyncApp) -> Result<()> {
            // 1. Overview light & dark
            self.page(cx, Page::Overview, STANDARD, LIGHT_100)?;
            wait(250).await;
            self.shot(cx, "01-overview-light").await?;
            self.page(cx, Page::Overview, STANDARD, DARK_100)?;
            wait(250).await;
            self.shot(cx, "02-overview-dark").await?;

            // 2. Vocabulary (no per-word switches) light & dark
            self.page(cx, Page::Vocab, STANDARD, LIGHT_100)?;
            wait(300).await;
            self.shot(cx, "03-vocab-light").await?;
            self.page(cx, Page::Vocab, STANDARD, DARK_100)?;
            wait(250).await;
            self.shot(cx, "04-vocab-dark").await?;

            // 3. AI channels list & DeepSeek editor
            self.page(cx, Page::Settings, STANDARD, LIGHT_100)?;
            self.update(cx, |s, _, cx| {
                s.prefs.pipeline_mode = PipelineMode::Traditional;
                s.route_settings("services", "llm", cx);
            })?;
            wait(350).await;
            self.shot(cx, "05-ai-channels-light").await?;
            self.click(cx, 859., 413.)?;
            wait(350).await;
            self.update(cx, |s, _, _| {
                assert!(s.channel_editor_ready(), "channel editor did not open");
            })?;
            self.shot(cx, "06-ai-channel-editor-light").await?;

            // 4. Translation
            self.page(cx, Page::Translation, STANDARD, LIGHT_100)?;
            wait(250).await;
            self.shot(cx, "07-translation-light").await?;

            // 5. Styles
            self.page(cx, Page::Styles, STANDARD, LIGHT_100)?;
            wait(350).await;
            self.shot(cx, "08-styles-light").await?;

            // 6. Usage
            self.page(cx, Page::Usage, STANDARD, LIGHT_100)?;
            wait(300).await;
            self.shot(cx, "09-usage-light").await?;

            // Exercise the full gallery, including the two-row header at minimum size.
            self.page(cx, Page::Overview, STANDARD, LIGHT_100)?;
            self.update(cx, |s, w, cx| {
                s.gallery.tab = 0;
                s.open_gallery(w, cx);
            })?;
            wait(200).await;
            self.shot(cx, "10-gallery-tokens").await?;
            self.update(cx, |s, _, cx| {
                s.gallery.tab = 1;
                cx.notify();
            })?;
            wait(200).await;
            self.shot(cx, "11-gallery-icons").await?;
            self.update(cx, |s, _, cx| {
                s.gallery.tab = 2;
                cx.notify();
            })?;
            wait(200).await;
            self.shot(cx, "12-gallery-controls").await?;
            self.page(cx, Page::Overview, (760., 520.), DARK_100)?;
            self.update(cx, |s, _, _| s.gallery.tab = 3)?;
            self.shot(cx, "12-gallery-feedback-narrow").await?;
            self.update(cx, Workspace::close_gallery)?;

            self.page(cx, Page::Overview, STANDARD, LIGHT_100)?;
            self.update(cx, |s, _, cx| {
                s.show_guide(true, cx);
            })?;
            wait(300).await;
            self.shot(cx, "13-onboarding-progress").await?;
            for step in [
                "microphone",
                "accessibility",
                "mode",
                "recognition",
                "polish",
                "shortcut",
                "tutorialShortcut",
                "tutorialAdvanced",
                "tutorialMaterials",
                "finish",
            ] {
                self.update(cx, |s, _, cx| s.guide_jump(step, cx))?;
                self.shot(cx, &format!("supplemental/guide-{step}")).await?;
            }
            self.escape(cx)?;

            // 9. Mic settings (no manual refresh button)
            self.page(cx, Page::Settings, STANDARD, LIGHT_100)?;
            self.update(cx, |s, _, cx| s.route_settings("general", "recording", cx))?;
            wait(350).await;
            self.shot(cx, "14-mic-settings-light").await?;
            Ok(())
        }

        async fn overview_and_usage(&self, cx: &mut AsyncApp) -> Result<()> {
            self.shot(cx, "01-overview-light-1000x700").await?;
            self.update(cx, |s, _, cx| notify(s, cx))?;
            self.page(cx, Page::Overview, STANDARD, DARK_100)?;
            self.shot(cx, "02-overview-dark-1000x700").await?;
            self.page(cx, Page::Usage, STANDARD, LIGHT_100)?;
            self.dashboard(cx, "03-usage-overview-light-1000x700")
                .await?;
            self.page(cx, Page::Usage, STANDARD, DARK_100)?;
            self.dashboard(cx, "04-usage-overview-dark-1000x700")
                .await?;
            self.page(cx, Page::Usage, (740., 520.), LIGHT_100)?;
            self.shot(cx, "05-usage-narrow-740x520").await?;
            self.scroll(cx, -520.)?;
            self.shot(cx, "evidence/05-usage-stacked").await?;
            Ok(())
        }

        async fn history(&self, cx: &mut AsyncApp) -> Result<()> {
            self.page(cx, Page::History, STANDARD, LIGHT_100)?;
            wait(440).await;
            self.click(cx, 901., 156.)?;
            self.shot(cx, "06-history-split-light-1000x700").await?;
            self.dark_shot(cx, "D01-history-split-dark-1000x700")
                .await?;
            assert!(
                self.win
                    .update(cx, |_, w, cx| crate::ui::popconfirm_focused(w, cx))?,
                "single-item delete popconfirm was not focused"
            );
            self.escape(cx)?;
            self.page(cx, Page::History, (800., 640.), LIGHT_100)?;
            self.update(cx, |s, _, _| s.show_history_list())?;
            self.shot(cx, "07-history-narrow-list-800x640").await?;
            self.update(cx, |s, _, cx| s.select_record(0, true, cx))?;
            self.shot(cx, "08-history-narrow-detail-800x640").await?;
            Ok(())
        }

        async fn channels(&self, cx: &mut AsyncApp) -> Result<()> {
            self.update(cx, |s, _, cx| {
                s.prefs.pipeline_mode = PipelineMode::Traditional;
                s.route_settings("services", "llm", cx);
            })?;
            self.shot(cx, "evidence/12-channels").await?;
            self.click(cx, 859., 413.)?;
            self.shot(cx, "12-ai-channel-default-light").await?;
            self.update(cx, |s, _, _| {
                assert!(s.channel_editor_ready());
                s.prefs.theme_mode = ThemeMode::Dark;
            })?;
            wait(300).await;
            self.click(cx, 310., 554.)?;
            self.update(cx, |s, _, _| {
                assert!(
                    s.channel_advanced_open(),
                    "advanced channel settings are still collapsed"
                );
            })?;
            anyhow::ensure!(
                !self
                    .win
                    .update(cx, |_, w, cx| crate::ui::popconfirm_focused(w, cx))?,
                "the advanced settings click hit a delete action"
            );
            wait(430).await;
            self.scroll(cx, -360.)?;
            self.shot(cx, "13-ai-channel-advanced-dark").await?;
            self.update(cx, |s, _, _| s.prefs.theme_mode = ThemeMode::Light)?;
            Ok(())
        }

        async fn recording_and_privacy(&self, cx: &mut AsyncApp) -> Result<()> {
            self.update(cx, |s, window, cx| {
                if !window.is_window_active() {
                    cx.activate(true);
                    window.activate_window();
                }
                s.route_settings("general", "recording", cx);
            })?;
            wait(400).await;
            self.shot(cx, "14-mic-settings").await?;
            self.dark_shot(cx, "D05-mic-settings-dark").await?;
            self.update(cx, |s, _, cx| {
                // Skip the real marketplace connectivity probe on this route.
                s.route_settings("general", "", cx);
                s.settings.section = "privacy";
                s.check_permissions(cx);
            })?;
            self.shot(cx, "15-permissions-granted-and-denied").await?;
            self.dark_shot(cx, "D06-permissions-dark").await?;
            self.update(cx, |s, _, _| {
                assert_eq!(
                    s.settings.privacy.microphone,
                    Some(PermissionState::Granted)
                );
                assert_eq!(
                    s.settings.privacy.accessibility,
                    Some(PermissionState::Denied)
                );
                s.settings.privacy.accessibility = Some(PermissionState::Unknown);
            })?;
            self.shot(cx, "evidence/15-permissions-unknown").await?;
            Ok(())
        }

        async fn appearance_and_inbox(&self, cx: &mut AsyncApp) -> Result<()> {
            self.update(cx, |s, _, cx| s.route_settings("appearance", "", cx))?;
            wait(400).await;
            self.click(cx, 936., 437.)?;
            self.shot(cx, "16-appearance-scrollbar-and-dropdown")
                .await?;
            self.dark_shot(cx, "D07-appearance-dropdown-dark").await?;
            self.update(cx, |s, window, cx| {
                crate::access::Menu::assert_open_font_menu(window, cx, s.p)
            })?;
            assert!(
                self.win
                    .update(cx, |_, w, cx| crate::access::menu_key("escape", w, cx))?,
                "the font dropdown should be open"
            );
            // The language selector sits just above the 700 pt window edge.
            wait(300).await;
            self.click(cx, 936., 615.)?;
            self.shot(cx, "supplemental/S05-dropdown-upward-flip")
                .await?;
            assert!(
                self.win
                    .update(cx, |_, w, cx| crate::access::menu_key("escape", w, cx))?
            );
            self.page(cx, Page::Overview, STANDARD, LIGHT_100)?;
            self.update(cx, |s, _, cx| {
                assert_eq!(s.unread_notifications, 3);
                s.toggle_notifications(cx);
                assert!(s.notification_inbox_open);
            })?;
            self.shot(cx, "17-notifications-popover-open").await?;
            self.dark_shot(cx, "D08-notifications-popover-dark").await?;
            self.update(cx, |s, _, cx| {
                let (height, overflow) = s.notifications_view.read(cx).inbox_scroll_metrics();
                println!("Three inbox rows height {height:?} overflow {overflow:?}");
                assert!(height > px(0.) && height < px(300.) && overflow <= px(1.5));
                s.close_notification_inbox(cx);
            })?;
            Ok(())
        }

        async fn vocabulary_and_styles(&self, cx: &mut AsyncApp) -> Result<()> {
            self.page(cx, Page::Vocab, STANDARD, LIGHT_100)?;
            self.shot(cx, "evidence/18-vocabulary").await?;
            self.click(cx, 711., 232.)?;
            self.shot(cx, "18-vocabulary-and-styles-light").await?;
            self.dark_shot(cx, "D10-vocabulary-dark-1000x700").await?;
            assert!(
                self.win
                    .update(cx, |_, w, cx| crate::ui::popconfirm_focused(w, cx))?,
                "vocabulary confirmation missing"
            );
            self.escape(cx)?;
            self.page(cx, Page::Styles, STANDARD, LIGHT_100)?;
            self.shot(cx, "evidence/18-styles").await?;
            wait(1100).await;
            self.win.update(cx, |_, w, _| w.refresh())?;
            self.shot(cx, "evidence/18-styles-refreshed").await?;
            self.scroll(cx, -720.)?;
            self.shot(cx, "evidence/18-styles-scrolled").await?;
            self.page(cx, Page::Styles, (1240., 740.), LIGHT_100)?;
            self.scroll(cx, 1200.)?;
            self.shot(cx, "evidence/18-styles-wide").await?;
            self.page(cx, Page::Styles, STANDARD, DARK_100)?;
            wait(400).await;
            self.scroll(cx, 1200.)?;
            self.shot(cx, "supplemental/D09-styles-grid-dark-1000x700")
                .await
        }

        async fn special_states(&self, cx: &mut AsyncApp) -> Result<()> {
            self.page(cx, Page::Overview, STANDARD, LIGHT_100)?;
            self.update(cx, |s, _, cx| {
                for i in s.unread_notifications..12 {
                    s.notify(
                        NotificationSpec::new(
                            format!("同步提醒 {}", i + 1),
                            "有待处理的更改。",
                            NotifKind::Sync,
                        ),
                        cx,
                    );
                }
                assert_eq!(s.unread_notifications, 12);
            })?;
            self.shot(cx, "supplemental/S01-bell-badge-9plus").await?;

            // Use a second disposable database so a refresh still yields zero results.
            let desktop = cx.update(|cx| self.view.read(cx).desktop.clone())?;
            let empty = sync_desktop(&desktop, SyncStatus::default())?;
            assert!(empty.core.list_history()?.is_empty());
            assert!(empty.core.list_vocabulary()?.is_empty());
            self.update(cx, |s, _, _| {
                s.desktop = empty;
                s.records.clear();
                s.history.invalidate();
                s.history.loaded_revision = Some(s.desktop.core.history_revision());
                s.vocabulary = Default::default();
            })?;
            self.page(cx, Page::History, STANDARD, LIGHT_100)?;
            self.shot(cx, "supplemental/S02-empty-history").await?;
            self.page(cx, Page::Vocab, STANDARD, LIGHT_100)?;
            self.shot(cx, "supplemental/S03-empty-vocabulary").await?;

            self.page(cx, Page::Styles, STANDARD, LIGHT_100)?;
            self.update(cx, |s, w, cx| {
                let pack = openless_core::StylePack {
                    id: "capture-draft".into(),
                    kind: openless_core::StylePackKind::Imported,
                    name: "会议纪要".into(),
                    ..openless_core::builtin_intent_pack()
                };
                s.open_style_editor(pack, w, cx);
                let field = s.style_fields().next().unwrap().clone();
                field.update(cx, |state, cx| state.set_value("小组会议纪要", w, cx));
            })?;
            wait(400).await;
            self.update(cx, |s, w, cx| {
                assert!(s.style_editor_dirty());
                s.restore_style(w, cx);
                assert!(!s.style_editor_dirty());
                assert_eq!(
                    s.toasts_view.read(cx).active_message(),
                    Some(s.t("desktop.draftReverted").as_ref())
                );
            })?;
            self.shot(cx, "supplemental/S04-ephemeral-toast").await
        }

        fn corner_zoom(&self) -> Result<()> {
            // The lower left of the centered disconnect dialog at 1000×700 pt, @2x.
            let source =
                image::open(self.dir.join("11-cloud-sync-manage-and-keyloss.png"))?.into_rgba8();
            anyhow::ensure!(
                source.dimensions() == (2000, 1400),
                "unexpected dialog capture size {:?}",
                source.dimensions()
            );
            let crop = image::imageops::crop_imm(&source, 528, 864, 128, 128).to_image();
            let zoomed =
                image::imageops::resize(&crop, 512, 512, image::imageops::FilterType::Nearest);
            zoomed.save(self.dir.join("supplemental/S06-squircle-4x-zoom.png"))?;
            Ok(())
        }
    }

    pub(super) fn run(dir: PathBuf) {
        std::fs::create_dir_all(&dir).unwrap();
        let rt = tokio::runtime::Builder::new_multi_thread()
            .enable_all()
            .build()
            .unwrap();
        let _enter = rt.enter();
        let tmp = tempfile::tempdir_in(&dir).expect("isolated capture data");
        let mut config = BackendConfig {
            data_dir: tmp.path().to_owned(),
            cache_dir: tmp.path().join("cache"),
            home_dir: Some(tmp.path().to_owned()),
            locale: "zh-CN".into(),
            ..Default::default()
        };
        config
            .platform_profile
            .hotkeys
            .capability
            .requires_accessibility_permission = true;
        config.platform_profile.hotkeys.capability.adapter = HotkeyAdapterKind::MacEventTap;
        let mut deps = BackendDependencies::unsupported();
        let devices = Arc::new(Devices);
        deps.services.platform = devices.clone();
        let memory = Arc::new(openless_core::InMemoryCredentialStore::default());
        memory.set_status(CredentialsStatus {
            active_asr_provider: "openai".into(),
            active_llm_provider: "deepseek".into(),
            pipeline_mode: PipelineMode::Traditional,
            asr_configured: true,
            llm_configured: true,
            ..Default::default()
        });
        deps.credential_store = memory;
        let ledger = Arc::new(UsageLedger::at_data_dir(tmp.path()).unwrap());
        deps.services.usage_recorder =
            Some(Arc::new(UsageRecorder::start(ledger.clone()).unwrap()));
        let core = Arc::new(OpenLessBackend::new(config, deps).unwrap());
        seed(&core, &ledger).unwrap();
        rt.block_on(seed_channels(&core)).unwrap();
        let (messages, inbox) = async_channel::bounded::<HostMessage>(64);
        let desktop = Arc::new(Desktop {
            core,
            platform: Arc::new(TestPlatform),
            inbox,
            messages,
        });
        Application::new().with_assets(Artwork).run(move |cx| {
            gpui_component::init(cx);
            let view = cx.new(|cx| {
                let mut s = Workspace::new(desktop, Default::default(), cx);
                s.apply_locale("zh-CN".into());
                let mut typography = crate::settings::Typography::default();
                typography.scrollbar_visibility = crate::ui::ScrollbarVisibility::Always;
                s.settings.appearance.apply(typography, cx);
                let core = &s.desktop.core;
                let history = core.history_snapshot().unwrap();
                s.records = history.records;
                s.history.invalidate();
                s.history.loaded_revision = Some(history.revision);
                s.styles = core
                    .list_style_packs(&s.prefs.active_style_pack_id)
                    .unwrap();
                assert!(s.styles.len() >= 2);
                s.overview.update(history.overview);
                s.services = core.snapshot().credentials;
                s.ready = true;
                s.defer_platform_start = true;
                s.prefs.theme_mode = ThemeMode::Light;
                s
            });
            let bounds = Bounds::centered(None, size(px(1000.), px(700.)), cx);
            let mut options = crate::window_manager::main_window_options(
                Some(WindowBounds::Windowed(bounds)),
                cx,
            );
            // Also cover a 740pt viewport just below the normal 760pt minimum.
            options.window_min_size = Some(size(px(740.), px(520.)));
            let win: AnyWindowHandle = cx
                .open_window(options, |w, cx| {
                    let shell = MainShell::new(view.clone(), w, cx);
                    cx.new(|cx| Root::new(shell, w, cx))
                })
                .unwrap()
                .into();
            cx.activate(true);
            win.update(cx, |_, w, _| w.activate_window()).unwrap();
            cx.spawn(async move |cx| {
                let tour = Tour { win, view, dir };
                let result = tour.play(cx).await;
                let _ = win.update(cx, |_, w, _| w.remove_window());
                drop(tour);
                tmp.close().unwrap();
                if let Err(e) = result {
                    eprintln!("Visual capture failed: {e:#}");
                    std::process::exit(1);
                }
                std::process::exit(0);
            })
            .detach();
        });
    }
}
