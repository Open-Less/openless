use crate::{
    Desktop, HostMessage, MicrophonePreview, Platform, Transport,
    capsule::panel::Panel,
    locale::Language,
    shell::{MainShell, Page, Workspace},
    widgets::{Artwork, Palette, duotone, icon},
};
use anyhow::Result;
use gpui::{prelude::*, *};
use gpui_component::Root;
use openless_capsule::{CapsulePopupState, Frame as CapsuleFrame, ThemeMode as CapsuleTheme};
use openless_core::{
    BackendConfig, BackendDependencies, BackendError, DictationSession, MarketplaceDetail,
    MarketplaceListItem, OpenLessBackend, PolishMode, SessionId, SettingsEffectFailure,
    SettingsEffectPlan, SettingsEffectReceipt, SettingsRuntime, StylePack, StylePackKind,
};
use std::{
    cell::Cell,
    path::Path,
    rc::Rc,
    sync::Arc,
    time::{Duration, Instant},
};

struct BenchPlatform;

impl SettingsRuntime for BenchPlatform {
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

impl Platform for BenchPlatform {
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
    fn cursor_context(&self) -> futures_util::future::BoxFuture<'static, Result<serde_json::Value>> {
        Box::pin(async { Ok(serde_json::json!({})) })
    }
    fn capture_shortcuts(&self, _active: bool) -> Result<()> {
        Ok(())
    }
    fn reference_feedback(&self, _id: SessionId) -> (u32, Option<String>) {
        (0, None)
    }
    fn reveal_file(&self, _path: &std::path::Path) -> Result<()> {
        Ok(())
    }
    fn play(&self, _source: crate::PlaybackSource, _state: Arc<Transport>) -> Result<()> {
        Ok(())
    }
}

pub struct AllocSnapshot {
    pub allocs: u64,
    pub bytes: u64,
}

fn synthetic_records(count: usize) -> Vec<DictationSession> {
    (0..count)
        .map(|i| {
            let id = uuid::Uuid::new_v4().to_string();
            serde_json::from_value(serde_json::json!({
                "id": id,
                "createdAt": "2026-12-16T10:15:30Z",
                "source": "voice",
                "rawTranscript": format!("This is raw transcript number {i} with multiple words and details for realistic history rendering."),
                "finalText": format!("This is polished dictation number {i} covering GPUI layout, caching, and zero-allocation frame rendering."),
                "mode": "light",
                "appName": if i % 2 == 0 { "Cursor" } else { "Safari" },
                "insertStatus": "inserted",
                "durationMs": 4200,
                "hasAudioRecording": true,
                "references": [
                    {
                        "sequence": 1,
                        "kind": "image",
                        "storedFile": format!("ref-{i}.png"),
                        "imageIndex": 1,
                        "renderedToken": "[img1]"
                    },
                    {
                        "sequence": 2,
                        "kind": "text",
                        "text": "Sample copied context snippet"
                    }
                ]
            }))
            .expect("synthetic DictationSession")
        })
        .collect()
}

fn synthetic_styles(count: usize) -> Vec<StylePack> {
    let mut packs = vec![openless_core::builtin_intent_pack()];
    for i in 0..count {
        let mut pack = openless_core::builtin_intent_pack();
        pack.id = format!("pack-{i}");
        pack.name = format!("Style Pack {i}");
        pack.description =
            format!("Custom style pack #{i} for realistic desktop rendering benchmark.");
        pack.kind = StylePackKind::Builtin;
        pack.base_mode = match i % 4 {
            0 => PolishMode::Raw,
            1 => PolishMode::Light,
            2 => PolishMode::Formal,
            _ => PolishMode::Structured,
        };
        pack.enabled = true;
        pack.prompt = format!("Polish text clearly using style #{i}.");
        pack.icon_path = None;
        packs.push(pack);
    }
    packs
}

fn synthetic_marketplace(count: usize) -> Vec<MarketplaceListItem> {
    (0..count)
        .map(|i| MarketplaceListItem {
            id: format!("mkt-{i}"),
            slug: format!("pack-{i}"),
            name: format!("Community Writing Pack #{i}"),
            description: format!("Refines voice dictation into concise engineering prose (pack #{i})."),
            author_login: format!("author{i}"),
            version: "1.2.0".into(),
            base_mode: "light".into(),
            tags: vec!["writing".into(), "tech".into()],
            like_count: 100 + i as i64,
            download_count: 500 + (i as i64) * 17,
            published_at: "2026-12-01T00:00:00Z".into(),
            updated_at: "2026-12-15T00:00:00Z".into(),
            origin_pack_id: None,
            origin_author_login: None,
        })
        .collect()
}

fn print_stats(name: &str, samples_us: &mut [u64], allocs: u64, bytes: u64, extra: &str) {
    samples_us.sort_unstable();
    let n = samples_us.len().max(1) as u64;
    let sum: u64 = samples_us.iter().sum();
    let mean = sum as f64 / n as f64;
    let p50 = samples_us[samples_us.len() / 2];
    let p95 = samples_us[((samples_us.len() as f64 * 0.95) as usize).min(samples_us.len() - 1)];
    println!(
        "{name:34} | mean={mean:8.1} us | p50={p50:6} us | p95={p95:6} us | allocs/f={:7.1} | KiB/f={:8.1}{extra}",
        allocs as f64 / n as f64,
        (bytes as f64 / n as f64) / 1024.0,
    );
}

pub fn run(snapshot: fn() -> AllocSnapshot) {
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
    let _ = core.seed_app_style_catalog(include_bytes!("../assets/app-catalog.json"));
    let routing_data = core.app_style_routing().expect("routing");

    let (messages, inbox) = async_channel::bounded::<HostMessage>(256);
    let desktop = Arc::new(Desktop {
        core: core.clone(),
        platform: Arc::new(BenchPlatform),
        inbox,
        messages,
    });

    Application::new().with_assets(Artwork).run(move |cx| {
        gpui_component::init(cx);

        let view = cx.new(|cx| {
            let mut ws = Workspace::new(desktop.clone(), Default::default(), cx);
            ws.lang = Language::new("en");
            ws.locale = "en".into();
            ws.ready = true;
            ws.records = synthetic_records(200);
            ws.history.invalidate();
            ws.styles = synthetic_styles(12);
            ws.overview.update(core.overview_for(&ws.records));
            ws.packs.routing = Some(routing_data.clone());
            ws.packs.market.catalog.items = synthetic_marketplace(50);
            ws
        });

        let bounds = Bounds::new(point(px(0.), px(0.)), size(px(1280.), px(800.)));
        let win: AnyWindowHandle = cx
            .open_window(
                WindowOptions {
                    window_bounds: Some(WindowBounds::Windowed(bounds)),
                    show: false,
                    focus: false,
                    ..Default::default()
                },
                |window, cx| {
                    let shell = MainShell::new(view.clone(), window, cx);
                    cx.new(|cx| Root::new(shell, window, cx))
                },
            )
            .expect("open hidden bench window")
            .into();

        println!("=== GPUI OpenLess-UI Frame & Allocation Profile (Release, 1280x800) ===");

        // Helper to benchmark N forced frames on the main window
        type FrameHook =
            Box<dyn FnMut(usize, &mut Workspace, &mut Window, &mut Context<Workspace>)>;
        let bench_page = |label: &str, frames: usize, mut before_frame: FrameHook, cx: &mut App| {
            // Warmup 5 frames
            for i in 0..5 {
                let _ = win.update(cx, |_, window, cx| {
                    view.update(cx, |ws, cx| {
                        before_frame(i, ws, window, cx);
                        cx.notify();
                    });
                    window.draw(cx).clear();
                });
            }
            let a0 = snapshot();
            let mut times = Vec::with_capacity(frames);
            for i in 0..frames {
                let t0 = Instant::now();
                let _ = win.update(cx, |_, window, cx| {
                    view.update(cx, |ws, cx| {
                        before_frame(i, ws, window, cx);
                        cx.notify();
                    });
                    window.draw(cx).clear();
                });
                times.push(t0.elapsed().as_micros() as u64);
            }
            let a1 = snapshot();
            print_stats(
                label,
                &mut times,
                a1.allocs.saturating_sub(a0.allocs),
                a1.bytes.saturating_sub(a0.bytes),
                "",
            );
        };

        // 1. Overview full render
        view.update(cx, |ws, cx| ws.go(Page::Overview, cx));
        bench_page("1. Overview (200 recs, heatmap)", 60, Box::new(|_, _, _, _| {}), cx);

        // 2. Overview calendar hover sweep across cells (notifying CalendarHeatmap only!)
        {
            let _ = win.update(cx, |_, window, cx| {
                view.update(cx, |_, cx| cx.notify());
                window.draw(cx).clear();
            });
            let cal = view.read(cx).overview.calendar_view.clone().expect("calendar view");
            for i in 0..5 {
                let _ = win.update(cx, |_, window, cx| {
                    cal.update(cx, |c, cx| {
                        c.hovered = Some(i % 360);
                        cx.notify();
                    });
                    window.draw(cx).clear();
                });
            }
            let a0 = snapshot();
            let mut times = Vec::with_capacity(60);
            for i in 0..60 {
                let t0 = Instant::now();
                let _ = win.update(cx, |_, window, cx| {
                    cal.update(cx, |c, cx| {
                        c.hovered = Some((i + 5) % 360);
                        cx.notify();
                    });
                    window.draw(cx).clear();
                });
                times.push(t0.elapsed().as_micros() as u64);
            }
            let a1 = snapshot();
            print_stats(
                "2. Overview calendar hover sweep",
                &mut times,
                a1.allocs.saturating_sub(a0.allocs),
                a1.bytes.saturating_sub(a0.bytes),
                "",
            );
        }

        // 3. History page (75ms audio playback tick notifying AudioPlayerView only!)
        view.update(cx, |ws, cx| {
            ws.go(Page::History, cx);
            ws.selected = ws.records.first().map(|r| r.id.clone());
        });
        {
            let _ = win.update(cx, |_, window, cx| {
                view.update(cx, |_, cx| cx.notify());
                window.draw(cx).clear();
            });
            let audio = view.read(cx).history.audio_view.clone().expect("audio player view");
            for _ in 0..5 {
                let _ = win.update(cx, |_, window, cx| {
                    audio.update(cx, |_, cx| cx.notify());
                    window.draw(cx).clear();
                });
            }
            let a0 = snapshot();
            let mut times = Vec::with_capacity(60);
            for _ in 0..60 {
                let t0 = Instant::now();
                let _ = win.update(cx, |_, window, cx| {
                    audio.update(cx, |_, cx| cx.notify());
                    window.draw(cx).clear();
                });
                times.push(t0.elapsed().as_micros() as u64);
            }
            let a1 = snapshot();
            print_stats(
                "3. History (200 recs, audio tick)",
                &mut times,
                a1.allocs.saturating_sub(a0.allocs),
                a1.bytes.saturating_sub(a0.bytes),
                "",
            );
        }

        // 4. App Style Routing (114 catalog apps x 12 styles)
        view.update(cx, |ws, cx| ws.go(Page::Rules, cx));
        bench_page("4. App Routing (114 apps x 12)", 40, Box::new(|_, _, _, _| {}), cx);

        // 5. Marketplace grid (50 cards)
        view.update(cx, |ws, cx| ws.go(Page::Marketplace, cx));
        bench_page("5. Marketplace grid (50 cards)", 40, Box::new(|_, _, _, _| {}), cx);

        // 6. Marketplace detail preview modal (check infinite RAF bug C2!)
        let detail_item = view.read(cx).packs.market.catalog.items[0].clone();
        view.update(cx, |ws, cx| {
            ws.packs.market.detail = Some(MarketplaceDetail {
                summary: detail_item,
                prompt: "Polish voice dictation cleanly.\n".repeat(20),
                state: "published".into(),
            });
            cx.notify();
        });
        let mut raf_armed_after_settle = 0usize;
        let _ = win.update(cx, |_, window, cx| {
            // Draw 10 frames with small sleeps to exceed 300ms animation duration
            for _ in 0..10 {
                view.update(cx, |_, cx| cx.notify());
                window.draw(cx).clear();
                std::thread::sleep(Duration::from_millis(45));
            }
        });
        let a0 = snapshot();
        let mut preview_times = Vec::with_capacity(40);
        for _ in 0..40 {
            let t0 = Instant::now();
            let _ = win.update(cx, |_, window, cx| {
                let animating = view.read(cx).motion.preview_close.is_animating()
                    || view.read(cx).motion.preview_actions.is_animating();
                if animating {
                    raf_armed_after_settle += 1;
                    view.update(cx, |_, cx| cx.notify());
                    window.draw(cx).clear();
                }
            });
            preview_times.push(t0.elapsed().as_micros() as u64);
        }
        let a1 = snapshot();
        print_stats(
            "6. Marketplace preview (settled)",
            &mut preview_times,
            a1.allocs.saturating_sub(a0.allocs),
            a1.bytes.saturating_sub(a0.bytes),
            &format!(" | still_animating={raf_armed_after_settle}/40"),
        );
        view.update(cx, |ws, cx| {
            ws.packs.market.detail = None;
            cx.notify();
        });

        // 7. Translation page (40 languages)
        view.update(cx, |ws, cx| ws.go(Page::Translation, cx));
        bench_page("7. Translation (40 languages)", 40, Box::new(|_, _, _, _| {}), cx);

        // 8. Hover tooltip fade animation on Overview (isolated HoverOverlay redraw!)
        view.update(cx, |ws, cx| ws.go(Page::Overview, cx));
        let _ = win.update(cx, |_, window, cx| {
            view.update(cx, |_, cx| cx.notify());
            window.draw(cx).clear();
            crate::hover::enter_cell(
                window,
                cx,
                crate::hover::CellLabel {
                    group: "bench-group".into(),
                    id: "bench-tip".into(),
                    text: "Tooltip description for hover fade benchmark testing".into(),
                    anchor: Bounds::new(point(px(200.), px(200.)), size(px(32.), px(32.))),
                    placement: crate::widgets::Placement::Top,
                },
                point(px(210.), px(210.)),
            );
            crate::hover::focus_cell(
                window,
                cx,
                "bench-group",
                "bench-tip",
                "Tooltip description for hover fade benchmark testing",
                Bounds::new(point(px(200.), px(200.)), size(px(32.), px(32.))),
                crate::widgets::Placement::Top,
            );
        });
        {
            for _ in 0..5 {
                let _ = win.update(cx, |_, window, cx| {
                    crate::hover::enter_cell(
                        window,
                        cx,
                        crate::hover::CellLabel {
                            group: "bench-group".into(),
                            id: "bench-tip-a".into(),
                            text: "Tooltip description for hover fade benchmark testing".into(),
                            anchor: Bounds::new(point(px(200.), px(200.)), size(px(32.), px(32.))),
                            placement: crate::widgets::Placement::Top,
                        },
                        point(px(210.), px(210.)),
                    );
                    window.draw(cx).clear();
                });
            }
            let a0 = snapshot();
            let mut times = Vec::with_capacity(60);
            for i in 0..60 {
                let t0 = Instant::now();
                let _ = win.update(cx, |_, window, cx| {
                    crate::hover::enter_cell(
                        window,
                        cx,
                        crate::hover::CellLabel {
                            group: "bench-group".into(),
                            id: if i % 2 == 0 {
                                "bench-tip-a"
                            } else {
                                "bench-tip-b"
                            }
                            .into(),
                            text: "Tooltip description for hover fade benchmark testing".into(),
                            anchor: Bounds::new(
                                point(px(200. + (i % 10) as f32 * 4.), px(200.)),
                                size(px(32.), px(32.)),
                            ),
                            placement: crate::widgets::Placement::Top,
                        },
                        point(px(210.), px(210.)),
                    );
                    window.draw(cx).clear();
                });
                times.push(t0.elapsed().as_micros() as u64);
            }
            let a1 = snapshot();
            print_stats(
                "8. Hover tooltip active redraw",
                &mut times,
                a1.allocs.saturating_sub(a0.allocs),
                a1.bytes.saturating_sub(a0.bytes),
                "",
            );
        }

        // 9. Capsule Panel 120Hz recording + live transcript + sweep
        let meter = Rc::new(Cell::new(0.45f32));
        let cap_frame = Rc::new(CapsuleFrame {
            session_id: uuid::Uuid::new_v4().to_string(),
            sequence: 1,
            state: CapsulePopupState {
                phase: "recording".into(),
                text: String::new(),
                translation_active: true,
                translation_target: Some("English".into()),
                audio_level: Some(0.45),
                warming: false,
                operating: false,
                inserted_chars: None,
                selection_polish: false,
                qa: false,
                style_pack_id: Some("pack-0".into()),
                style_pack_name: Some("Style Pack 0".into()),
                skip_auto_style: true,
                reference_count: 1,
                reference_notice: None,
            },
            transcript: "Live dictation streaming into the floating capsule rail at 120Hz".into(),
            show_transcript: true,
            transcript_hidden: false,
            transcript_font_size: 14.,
            transcript_style: openless_capsule::TranscriptStyle::Default,
            processing_count: 1,
            processing_translation: false,
            processing_session_id: Some(uuid::Uuid::new_v4().to_string()),
            interactive: true,
            leaving: false,
            theme: CapsuleTheme::Light,
        });
        #[cfg(target_os = "macos")]
        let starting = Rc::new(CapsuleFrame {
            state: CapsulePopupState {
                phase: "recording".into(),
                warming: true,
                ..Default::default()
            },
            transcript: String::new(),
            show_transcript: false,
            processing_count: 0,
            processing_session_id: None,
            ..(*cap_frame).clone()
        });
        #[cfg(not(target_os = "macos"))]
        let starting = cap_frame.clone();
        let cold = Instant::now();
        let panel_entity = cx.new(|_| {
            Panel::new(
                desktop.clone(),
                starting.clone(),
                Language::new("en"),
                meter.clone(),
            )
        });
        let panel_win: AnyWindowHandle = cx
            .open_window(
                WindowOptions {
                    window_bounds: Some(WindowBounds::Windowed(Bounds::new(
                        point(px(0.), px(0.)),
                        size(px(460.), px(172.)),
                    ))),
                    show: false,
                    focus: false,
                    ..Default::default()
                },
                |_, _| panel_entity.clone(),
            )
            .expect("open hidden capsule window")
            .into();
        panel_win.update(cx, |_, w, cx| w.draw(cx).clear()).expect("first hidden panel frame");
        println!("Capsule create + first hidden draw: {} us", cold.elapsed().as_micros());
        #[cfg(target_os = "macos")]
        {
            use openless_core::CapsuleStyle;
            panel_entity.read(cx).measured_controls(true);
            for style in [CapsuleStyle::Classic, CapsuleStyle::Siri] {
                let mut startup = Vec::with_capacity(30);
                let mut ready = Vec::with_capacity(30);
                for _ in 0..30 {
                    let mut frame = (*starting).clone();
                    frame.session_id = uuid::Uuid::new_v4().to_string();
                    let begin = Instant::now();
                    panel_win.update(cx, |_, w, cx| {
                        panel_entity.update(cx, |panel, cx| {
                            panel.measure_reset(w, Rc::new(frame.clone()), meter.clone());
                            panel.set_style(style);
                            cx.notify();
                        });
                        w.draw(cx).clear();
                    }).expect("draw warming controls");
                    startup.push(begin.elapsed().as_micros() as u64);
                    let bounds = panel_entity.read(cx).measured_controls(true);
                    frame.sequence += 1;
                    frame.state.warming = false;
                    frame.state.audio_level = Some(meter.get());
                    let begin = Instant::now();
                    panel_win.update(cx, |_, w, cx| {
                        panel_entity.update(cx, |panel, cx| {
                            panel.present(Rc::new(frame), Language::new("en"));
                            cx.notify();
                        });
                        w.draw(cx).clear();
                    }).expect("draw first synthetic audio frame");
                    ready.push(begin.elapsed().as_micros() as u64);
                    assert_eq!(bounds, panel_entity.read(cx).measured_controls(false));
                }
                for (step, samples) in [("warming", &mut startup), ("ready", &mut ready)] {
                    samples.sort_unstable();
                    println!("PASS Capsule {style:?} {step}: n={} clickable=2 shift=0 p50_us={} p95_us={}",
                        samples.len(), samples[samples.len() / 2], samples[samples.len() * 95 / 100]);
                }
                // Keep input dispatch out of the timing samples. Route a click
                // through GPUI's actual hit test and the panel's listener, even
                // when the first audio callback lands between down and up.
                for (warming, transition) in [(true, false), (false, false), (true, true)] {
                    for (index, cancel) in [(0, true), (1, false)] {
                        let id = SessionId::new();
                        let mut frame = (*starting).clone();
                        frame.session_id = id.to_string();
                        frame.state.warming = warming;
                        frame.state.audio_level = (!warming).then_some(meter.get());
                        panel_win.update(cx, |_, w, cx| {
                            panel_entity.update(cx, |panel, cx| {
                                panel.measure_reset(w, Rc::new(frame.clone()), meter.clone());
                                panel.set_style(style);
                                cx.notify();
                            });
                            w.draw(cx).clear();
                            let [x, y, width, height] = panel_entity.read(cx).measured_controls(warming)[index];
                            let position = point(px(x + width / 2.), px(y + height / 2.));
                            w.dispatch_event(PlatformInput::MouseDown(MouseDownEvent {
                                position,
                                button: MouseButton::Left,
                                modifiers: Modifiers::default(),
                                click_count: 1,
                                first_mouse: false,
                            }), cx);
                            if transition {
                                frame.sequence += 1;
                                frame.state.warming = false;
                                frame.state.audio_level = Some(meter.get());
                                panel_entity.update(cx, |panel, cx| {
                                    panel.present(Rc::new(frame), Language::new("en"));
                                    cx.notify();
                                });
                            }
                            w.draw(cx).clear();
                            w.dispatch_event(PlatformInput::MouseUp(MouseUpEvent {
                                position,
                                button: MouseButton::Left,
                                modifiers: Modifiers::default(),
                                click_count: 1,
                            }), cx);
                        }).expect("dispatch a synthetic first-frame click");
                        let controls = std::iter::from_fn(|| desktop.inbox.try_recv().ok())
                            .filter_map(|message| match message {
                                HostMessage::RecordingControl(session, cancel) => Some((session, cancel)),
                                _ => None,
                            }).collect::<Vec<_>>();
                        assert_eq!(controls, [(id, cancel)], "{style:?} warming={warming} transition={transition}");
                    }
                }
                println!("PASS Capsule {style:?} first clicks: warming, ready and audio during press, stop and cancel, six exact session messages");
            }
            let mut times = Vec::with_capacity(30);
            let a0 = snapshot();
            for _ in 0..30 {
                let mut fresh = (*cap_frame).clone();
                fresh.session_id = uuid::Uuid::new_v4().to_string();
                let start = Instant::now();
                panel_win.update(cx, |_, w, cx| {
                    panel_entity.update(cx, |panel, cx| {
                        panel.measure_reset(w, Rc::new(fresh), meter.clone());
                        cx.notify();
                    });
                    w.draw(cx).clear();
                }).expect("fresh frame on scrubbed hidden panel");
                times.push(start.elapsed().as_micros() as u64);
            }
            let a1 = snapshot();
            print_stats("Capsule reset + first hidden draw", &mut times,
                a1.allocs.saturating_sub(a0.allocs), a1.bytes.saturating_sub(a0.bytes), "");
        }
        for _ in 0..5 {
            let _ = panel_win.update(cx, |_, w, cx| {
                panel_entity.update(cx, |_, cx| cx.notify());
                w.draw(cx).clear();
            });
        }
        let a0 = snapshot();
        let mut cap_times = Vec::with_capacity(120);
        for i in 0..120 {
            meter.set(0.15 + ((i % 20) as f32) * 0.04);
            let t0 = Instant::now();
            let _ = panel_win.update(cx, |_, w, cx| {
                panel_entity.update(cx, |_, cx| cx.notify());
                w.draw(cx).clear();
            });
            cap_times.push(t0.elapsed().as_micros() as u64);
        }
        let a1 = snapshot();
        print_stats(
            "9. Capsule 120Hz recording+rail",
            &mut cap_times,
            a1.allocs.saturating_sub(a0.allocs),
            a1.bytes.saturating_sub(a0.bytes),
            "",
        );

        // 10. Hot-path micro-ops: 100x icon + 50x text_width + 100x motion::config
        let p = Palette::new(false);
        let a0 = snapshot();
        let mut micro_times = Vec::with_capacity(100);
        for _ in 0..100 {
            let t0 = Instant::now();
            let _ = win.update(cx, |_, w, _| {
                for _ in 0..50 {
                    std::hint::black_box(icon("settings", 16., p.ink));
                    std::hint::black_box(duotone("history", 24., p.blue));
                }
                for _ in 0..25 {
                    std::hint::black_box(p.text_width(w, SharedString::new_static("Settings"), 15., FontWeight::SEMIBOLD));
                    std::hint::black_box(p.text_width(w, SharedString::new_static("Overview"), 15., FontWeight::SEMIBOLD));
                }
                for _ in 0..100 {
                    std::hint::black_box(crate::motion::config());
                }
            });
            micro_times.push(t0.elapsed().as_micros() as u64);
        }
        let a1 = snapshot();
        print_stats(
            "10. Micro (100 icons+50 shape)",
            &mut micro_times,
            a1.allocs.saturating_sub(a0.allocs),
            a1.bytes.saturating_sub(a0.bytes),
            "",
        );

        std::process::exit(0);
    });
}
