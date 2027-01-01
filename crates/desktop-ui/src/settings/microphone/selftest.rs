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

struct RowFixture {
    workspace: Entity<Workspace>,
    width: Rc<Cell<f32>>,
    layout: Rc<RefCell<Vec<Bounds<Pixels>>>>,
}

impl Render for RowFixture {
    fn render(&mut self, _: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let layout = self.layout.clone();
        let row = self.workspace.update(cx, |s, cx| s.microphone_row(cx));
        col().size_full().child(
            row.w(px(self.width.get()))
                .on_children_prepainted(move |bounds, _, _| *layout.borrow_mut() = bounds.to_vec()),
        )
    }
}

fn sample_devices() -> Vec<MicrophoneDevice> {
    [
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
    .collect()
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
                let view = cx.new(|_| RowFixture {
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
            workspace.update(cx, |s, _| {
                s.page = Page::Settings;
                s.settings.section = "general";
                s.settings.sub = "recording";
            });
            // 1. Checking state before the first scan resolves.
            workspace.update(cx, |s, _| {
                s.settings.mic.permission = None;
                s.settings.mic.devices.clear();
                s.settings.mic.loading = true;
                s.settings.mic.load_error = None;
            });
            w.draw(cx).clear();
            assert!(
                !layout.borrow().is_empty(),
                "missing microphone checking state"
            );
            workspace.update(cx, |s, _| {
                s.settings.mic.loading = false;
                s.settings.mic.permission = Some(PermissionState::Denied);
            });
            w.draw(cx).clear();
            assert!(
                !layout.borrow().is_empty(),
                "missing microphone permission state"
            );
            // 2. Loaded devices with the requested default selection.
            workspace.update(cx, |s, _| {
                s.settings.mic.permission = Some(PermissionState::Granted);
                s.settings.mic.devices = sample_devices();
                s.settings.mic.load_error = None;
            });
            w.draw(cx).clear();
            // 3. Device switching follows the same preference path as the picker.
            workspace.update(cx, |s, cx| {
                assert_eq!(s.prefs.microphone_device_name, "");
                s.select_microphone_device("Studio", cx);
                assert_eq!(s.prefs.microphone_device_name, "Studio");
                s.select_microphone_device("Studio", cx);
                assert_eq!(s.prefs.microphone_device_name, "Studio");
                s.select_microphone_device("", cx);
                assert_eq!(s.prefs.microphone_device_name, "");
                let notices = s.unread_notifications;
                assert!(s.toasts_view.read(cx).active_message().is_none());
                s.select_microphone_device("Disconnected", cx);
                assert_eq!(s.prefs.microphone_device_name, "Disconnected");
                assert_eq!(
                    Input::selected(&s.prefs.microphone_device_name, &s.settings.mic.devices),
                    Input::Default,
                    "an unavailable preferred device must show the system default"
                );
                assert_eq!(s.unread_notifications, notices);
                assert!(s.toasts_view.read(cx).active_message().is_none());
                s.select_microphone_device("Studio", cx);
                assert_eq!(
                    Input::selected(&s.prefs.microphone_device_name, &s.settings.mic.devices),
                    Input::Named("Studio".into())
                );
            });
            for &(language, _) in LANGUAGES {
                for card_width in [344., 660.] {
                    for state in ["devices", "checking", "denied", "error"] {
                        width.set(card_width);
                        workspace.update(cx, |s, _| {
                            s.lang = Language::new(language);
                            s.size.width = card_width + 272.;
                            let mic = &mut s.settings.mic;
                            match state {
                                "devices" => {
                                    mic.permission = Some(PermissionState::Granted);
                                    mic.devices = sample_devices();
                                    mic.loading = false;
                                    mic.load_error = None;
                                }
                                "checking" => {
                                    mic.permission = None;
                                    mic.devices.clear();
                                    mic.loading = true;
                                    mic.load_error = None;
                                }
                                "denied" => {
                                    mic.permission = Some(PermissionState::Denied);
                                    mic.devices.clear();
                                    mic.loading = false;
                                    mic.load_error = None;
                                }
                                "error" => {
                                    mic.permission = None;
                                    mic.devices.clear();
                                    mic.loading = false;
                                    mic.load_error = Some("device scan failed".into());
                                }
                                _ => unreachable!(),
                            }
                        });
                        w.draw(cx).clear();
                        let bounds = layout.borrow();
                        assert!(
                            !bounds.is_empty(),
                            "{language} {state} width={card_width}: empty layout"
                        );
                        assert!(
                            bounds[0].size.height >= px(40.),
                            "{language} {state} width={card_width}: collapsed row {bounds:?}"
                        );
                        for row in bounds.iter() {
                            assert!(
                                row.left() >= px(0.) && row.right() <= px(card_width + 0.5),
                                "{language} {state} width={card_width}: {row:?}"
                            );
                        }
                        assert!(
                            bounds
                                .windows(2)
                                .all(|r| r[0].bottom() <= r[1].top() + px(0.5)),
                            "{language} {state} width={card_width}: {bounds:?}"
                        );
                    }
                }
            }
            workspace.update(cx, |s, _| {
                let scan = s.settings.mic.generation;
                s.leave_settings();
                assert_ne!(scan, s.settings.mic.generation);
                assert!(!s.settings.mic.loading);
                assert!(s.settings.mic.devices.is_empty());
            });
            w.remove_window();
        })
        .expect("render and release the microphone row");
    println!("PASS microphone: 64 layouts, dropdown, permission, device switch and exit");
}
