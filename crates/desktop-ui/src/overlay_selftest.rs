use crate::{
    Desktop, HostMessage, MicrophonePreview, Platform, Transport,
    notifications::{NotifAction, NotifKind, NotificationSpec},
    shell::{MainShell, Page, Workspace},
    toast::ToastTone,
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
    use crate::actions::{CloseGuardSpec, DialogSpec};
    use std::cell::Cell;

    let stops = Rc::new(Cell::new(0));
    let count = stops.clone();
    ws.dialog(
        DialogSpec::new("Sign in", "Waiting for authorization", "Open GitHub"),
        w,
        cx,
        |_, _, _, _| panic!("a close attempt cannot submit the login dialog"),
    );
    let id = ws.modal_id();
    ws.dialog_options(440., false, false);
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
    ) -> futures_util::future::BoxFuture<'static, Result<Option<crate::updates::Release>>> {
        Box::pin(async { Ok(None) })
    }
    fn export_log(&self, _destination: &Path) -> Result<()> {
        Ok(())
    }
    fn cursor_context(&self) -> futures_util::future::BoxFuture<'static, Result<serde_json::Value>> {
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

    Application::headless().with_assets(Artwork).run(move |cx| {
        gpui_component::init(cx);

        let view = cx.new(|cx| Workspace::new(desktop.clone(), cx));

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
            assert!(ws.finish_progress_toast(pid, "Done", ToastTone::Done, None, cx));
        });
        assert!(!toasts_pre.read(cx).has_suspended_progress());
        assert_eq!(toasts_pre.read(cx).queued_count(), 1);
        view.update(cx, |ws, cx| {
            ws.toast_status("Copy failed", ToastTone::Error, cx);
        });
        assert_eq!(toasts_pre.read(cx).active_message(), Some("Copy failed"));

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

        #[cfg(target_os = "macos")]
        assert!(
            window_res.is_ok(),
            "headless macOS window failed to open: {:?}",
            window_res.err()
        );

        if let Ok(window) = window_res {
            let window: AnyWindowHandle = window.into();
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
            // Action click closes the inbox via finish_close_inbox(), marking co-viewed ordinary
            // items read while the follow-up pushed after close remains unread.
            assert!(!view.read(cx).notification_inbox_open);
            assert_eq!(notif_view.read(cx).total_count(), 3);
            assert_eq!(
                notif_view.read(cx).is_read_by_key("co-viewed-sync"),
                Some(true)
            );
            assert_eq!(
                notif_view.read(cx).is_read_by_key("co-viewed-update"),
                Some(true)
            );
            assert_eq!(
                notif_view.read(cx).is_read_by_key("reentrant-followup"),
                Some(false)
            );
            assert_eq!(view.read(cx).unread_notifications, 1);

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
                assert!(ws.finish_progress_toast(prog, "Uploaded", ToastTone::Done, None, cx));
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

            // Exercise Aurora transcript style in Settings and headless GPUI Panel (light & dark).
            view.update(cx, |ws, cx| {
                ws.prefs.capsule_transcript_enabled = true;
                ws.prefs.capsule_transcript_style = openless_core::CapsuleTranscriptStyle::Aurora;
                ws.route_settings("general", "capsule", cx);
            });
            window
                .update(cx, |_, w, cx| w.draw(cx).clear())
                .expect("draw Aurora capsule settings");

            let meter = Rc::new(std::cell::Cell::new(0.42f32));
            let aurora_frame = Rc::new(openless_capsule::Frame {
                session_id: uuid::Uuid::new_v4().to_string(),
                sequence: 1,
                state: openless_capsule::CapsulePopupState {
                    phase: "recording".into(),
                    audio_level: Some(0.42),
                    ..Default::default()
                },
                transcript: "极光实时字幕 Aurora live transcript strip".into(),
                show_transcript: true,
                transcript_hidden: false,
                transcript_font_size: 15.,
                transcript_style: openless_capsule::TranscriptStyle::Aurora,
                processing_count: 0,
                processing_translation: false,
                processing_session_id: None,
                theme: openless_capsule::ThemeMode::Light,
                leaving: false,
                interactive: true,
            });
            if let Ok(aurora_win) = cx.open_window(
                WindowOptions {
                    window_bounds: Some(WindowBounds::Windowed(Bounds::new(
                        point(px(0.), px(0.)),
                        size(px(720.), px(188.)),
                    ))),
                    show: false,
                    focus: false,
                    ..Default::default()
                },
                |_, cx| {
                    cx.new(|_| {
                        crate::capsule::panel::Panel::new(
                            desktop.clone(),
                            aurora_frame.clone(),
                            crate::locale::Language::new("zh-CN"),
                            meter.clone(),
                        )
                    })
                },
            ) {
                let aurora_any: AnyWindowHandle = aurora_win.into();
                for (phase, theme) in [
                    ("recording", openless_capsule::ThemeMode::Light),
                    ("polishing", openless_capsule::ThemeMode::Light),
                    ("polishing", openless_capsule::ThemeMode::Dark),
                    ("completed", openless_capsule::ThemeMode::Dark),
                ] {
                    aurora_win
                        .update(cx, |panel, _, _| {
                            let mut next = (*aurora_frame).clone();
                            next.state.phase = phase.into();
                            next.theme = theme;
                            panel.present(Rc::new(next), crate::locale::Language::new("zh-CN"));
                        })
                        .expect("update Aurora panel frame");
                    aurora_any
                        .update(cx, |_, w, cx| w.draw(cx).clear())
                        .unwrap_or_else(|err| panic!("draw Aurora panel ({phase}/{theme:?}): {err}"));
                }
                // Exercise Classic & Siri (#1657) capsule layouts across 0.80 / 1.00 / 1.25 scale (#1696).
                for style in [
                    openless_core::CapsuleStyle::Classic,
                    openless_core::CapsuleStyle::Siri,
                ] {
                    for scale in [0.80_f32, 1.00, 1.25] {
                        for (phase, selection_polish, text) in [
                            ("recording", false, ""),
                            ("polishing", false, ""),
                            ("error", false, "Network connection timed out"),
                            ("polishing", true, "Polishing selection"),
                        ] {
                            aurora_win
                                .update(cx, |panel, _, _| {
                                    let mut next = (*aurora_frame).clone();
                                    next.show_transcript = false;
                                    next.transcript_style = openless_capsule::TranscriptStyle::Default;
                                    next.state.phase = phase.into();
                                    next.state.selection_polish = selection_polish;
                                    next.state.text = text.into();
                                    next.theme = openless_capsule::ThemeMode::Dark;
                                    panel.set_style(style);
                                    panel.set_scale(scale);
                                    panel.present(Rc::new(next), crate::locale::Language::new("zh-CN"));
                                })
                                .expect("update scaled panel frame");
                            aurora_any
                                .update(cx, |_, w, cx| w.draw(cx).clear())
                                .unwrap_or_else(|err| {
                                    panic!(
                                        "draw scaled panel ({style:?}, scale={scale}, phase={phase}, sel={selection_polish}): {err}"
                                    )
                                });
                        }
                    }
                }
                let _ = aurora_any.update(cx, |_, w, _| w.remove_window());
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
                                crate::actions::DialogSpec::new(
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
                                crate::updates::Release {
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

                // Ordinary sticky decision action still closes inbox and removes the entry.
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
