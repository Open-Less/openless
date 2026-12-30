use super::*;
use crate::{
    Desktop,
    locale::{LANGUAGES, Language},
    shell::Page,
};
use std::{
    cell::{Cell, RefCell},
    rc::Rc,
    sync::Arc,
};

struct CardFixture {
    workspace: Entity<Workspace>,
    width: Rc<Cell<f32>>,
    layout: Rc<RefCell<Vec<Bounds<Pixels>>>>,
}

impl Render for CardFixture {
    fn render(&mut self, _: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let layout = self.layout.clone();
        let card = self.workspace.update(cx, |s, cx| s.microphone_card(cx));
        col().size_full().child(
            card.w(px(self.width.get()))
                .on_children_prepainted(move |bounds, _, _| *layout.borrow_mut() = bounds.to_vec()),
        )
    }
}

// Exercise production layout and page/stream ownership without touching
// any platform input, permission dialog, or user preferences.
pub(crate) fn exercise(desktop: Arc<Desktop>, cx: &mut App) {
    let workspace = cx.new(|cx| Workspace::new(desktop, Default::default(), cx));
    let width = Rc::new(Cell::new(660.));
    let layout = Rc::new(RefCell::new(Vec::new()));
    let window: AnyWindowHandle = cx
        .open_window(
            WindowOptions {
                window_bounds: Some(WindowBounds::Windowed(Bounds::new(
                    Point::default(),
                    size(px(720.), px(780.)),
                ))),
                show: false,
                focus: false,
                ..Default::default()
            },
            |w, cx| {
                let view = cx.new(|_| CardFixture {
                    workspace: workspace.clone(),
                    width: width.clone(),
                    layout: layout.clone(),
                });
                cx.new(|cx| gpui_component::Root::new(view, w, cx))
            },
        )
        .expect("hidden microphone fixture")
        .into();
    window
        .update(cx, |_, w, cx| {
            let lease = Arc::new(());
            let opens = Cell::new(0);
            let open = |device: Option<String>| -> Option<openless_core::MicrophoneLevelReader> {
                assert_eq!(Arc::strong_count(&lease), 1, "old input still held");
                opens.set(opens.get() + 1);
                let guard = lease.clone();
                Some(Box::new(move || {
                    let _keep_alive = &guard;
                    Ok(Some(if device.is_some() { 0.04 } else { 0.12 }))
                }))
            };
            workspace.update(cx, |s, cx| {
                s.page = Page::Settings;
                s.settings.section = "general";
                s.settings.sub = "recording";
                s.settings.mic.permission = Some(PermissionState::Granted);
                s.reconcile_mic_preview(true, w, cx, open);
                assert_eq!(opens.get(), 0);
            });
            w.draw(cx).clear();
            assert!(
                !layout.borrow().is_empty(),
                "missing microphone empty state"
            );
            workspace.update(cx, |s, cx| {
                s.settings.mic.devices = [
                    "Studio",
                    "客厅 · Very long USB headset microphone — Input 2",
                ]
                .into_iter()
                .enumerate()
                .map(|(i, name)| MicrophoneDevice {
                    id: i.to_string(),
                    name: name.into(),
                    is_default: i == 0,
                })
                .collect();
                s.settings.mic.permission = Some(PermissionState::Denied);
                s.reconcile_mic_preview(true, w, cx, open);
                assert_eq!(opens.get(), 0);
                s.settings.mic.permission = Some(PermissionState::Granted);
                s.reconcile_mic_preview(true, w, cx, open);
                assert!(s.poll_mic_preview(cx));
                let bars = s
                    .settings
                    .mic
                    .preview
                    .as_ref()
                    .unwrap()
                    .bars
                    .as_ref()
                    .unwrap();
                assert!(bars.read(cx).waveform.bars[BAR_COUNT - 1] > 0);
                s.reconcile_mic_preview(true, w, cx, open);
                assert_eq!(opens.get(), 1);
                s.prefs.microphone_device_name = "Studio".into();
                s.reconcile_mic_preview(true, w, cx, open);
                assert_eq!(opens.get(), 2);
                assert!(s.poll_mic_preview(cx));
            });
            for &(language, _) in LANGUAGES {
                for smart in [false, true] {
                    for card_width in [344., 660.] {
                        width.set(card_width);
                        workspace.update(cx, |s, _| {
                            s.lang = Language::new(language);
                            s.prefs.smart_microphone_enabled = smart;
                            s.size.width = card_width + 272.;
                        });
                        w.draw(cx).clear();
                        // group_card's absolute hover sensor spans the entire
                        // card. Only its following siblings participate in flow.
                        let bounds = layout.borrow();
                        let (sensor, rows) = bounds.split_first().unwrap();
                        assert_eq!(sensor.size.width, px(card_width));
                        assert!(rows.len() >= 6);
                        for row in rows.iter() {
                            assert!(
                                row.left() >= px(0.) && row.right() <= px(card_width + 0.5),
                                "{language} smart={smart} width={card_width}: {row:?}"
                            );
                        }
                        assert!(
                            rows.windows(2)
                                .all(|r| r[0].bottom() <= r[1].top() + px(0.5)),
                            "{language} smart={smart} width={card_width}: {rows:?}"
                        );
                    }
                }
            }
            workspace.update(cx, |s, cx| {
                s.overlay.audio = Some(openless_core::SessionId::new());
                s.mic_capture_changed(cx);
                assert_eq!(Arc::strong_count(&lease), 1);
                s.reconcile_mic_preview(true, w, cx, open);
                assert_eq!(opens.get(), 2);
                s.overlay.audio = None;
                s.mic_capture_changed(cx);
                s.reconcile_mic_preview(true, w, cx, open);
                assert_eq!(opens.get(), 3);
                s.hidden = true;
                s.reconcile_mic_preview(true, w, cx, open);
                assert_eq!(Arc::strong_count(&lease), 1);
                s.hidden = false;
                s.reconcile_mic_preview(true, w, cx, open);
                s.reconcile_mic_preview(false, w, cx, open);
                assert_eq!(Arc::strong_count(&lease), 1);
                s.reconcile_mic_preview(true, w, cx, open);
                assert_eq!(opens.get(), 5);
                s.leave_settings();
                assert_eq!(Arc::strong_count(&lease), 1);
                s.reconcile_mic_preview(true, w, cx, open);
                assert_eq!(opens.get(), 5);
            });
            w.remove_window();
        })
        .expect("render and release the microphone preview");
    println!(
        "PASS microphone: 32 layouts, permission, no input, device switch, capture, hide, search and exit"
    );
}
