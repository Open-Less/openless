extern crate gpui;
extern crate gpui_component;

use crate::std::{cell::RefCell, collections::HashMap, prelude::rust_2024::*, rc::Rc};
use crate::{Control, Id, Input, Intent, Interface, Key, Kind, Scene, Theme, WindowStyle, tokens};
use gpui::{
    Application, Context, FocusHandle, KeyDownEvent, Render, TitlebarOptions, Window,
    WindowBackgroundAppearance, WindowKind, WindowOptions, div, prelude::*,
};
use gpui_component::{Root, ThemeMode};

mod editor;
mod paint;

pub(super) fn run(
    style: WindowStyle,
    initial: Scene,
    intent: impl FnMut(Intent) + 'static,
    mut updates: impl AsyncFnMut() -> Option<Scene> + 'static,
) -> Result<(), String> {
    let outcome = Rc::new(RefCell::new(Ok(())));
    let result = outcome.clone();
    Application::new().run(move |cx| {
        gpui_component::init(cx);
        let (options, regions) = match style {
            WindowStyle::Native { title, visible } => (
                WindowOptions {
                    // Use the system content rectangle. No full-size content or custom offsets.
                    show: visible,
                    focus: visible,
                    titlebar: Some(TitlebarOptions {
                        title: Some(title.into()),
                        ..Default::default()
                    }),
                    window_background: if cfg!(target_os = "macos") {
                        WindowBackgroundAppearance::Blurred
                    } else {
                        WindowBackgroundAppearance::Opaque
                    },
                    ..Default::default()
                },
                None,
            ),
            WindowStyle::Overlay { input_regions } => (
                WindowOptions {
                    titlebar: None,
                    kind: WindowKind::PopUp,
                    focus: false,
                    is_movable: false,
                    is_resizable: false,
                    is_minimizable: false,
                    window_background: WindowBackgroundAppearance::Transparent,
                    ..Default::default()
                },
                Some(input_regions),
            ),
        };
        let open = cx.open_window(options, move |window, cx| {
            if let Some(regions) = &regions {
                window.set_input_regions(regions);
            }
            let surface = cx.new(|cx| {
                let mut surface = Surface {
                    ui: Interface::new(initial),
                    intent: Box::new(intent),
                    focus: cx.focus_handle(),
                    editors: HashMap::new(),
                    overlay: regions.is_some(),
                    menu_scroll: gpui::ScrollHandle::new(),
                };
                surface.set_theme(window, cx);
                surface.prepare(window, cx);
                cx.spawn_in(window, async move |view, cx| {
                    loop {
                        let scene = updates().await;
                        let closing = scene.is_none();
                        if view
                            .update_in(cx, |surface, window, cx| {
                                if let Some(scene) = scene {
                                    let changed = scene.theme != surface.ui.scene.theme;
                                    surface.ui.update(scene);
                                    if changed {
                                        surface.set_theme(window, cx);
                                    }
                                    surface.prepare(window, cx);
                                    cx.notify();
                                } else {
                                    window.remove_window();
                                }
                            })
                            .is_err()
                            || closing
                        {
                            break;
                        }
                    }
                })
                .detach();
                surface
            });
            cx.new(|cx| Root::new(surface, window, cx))
        });
        if let Err(error) = open {
            *result.borrow_mut() = Err(error.to_string());
            cx.stop_event_loop();
            return;
        }
        cx.on_window_closed(|cx| {
            if cx.windows().is_empty() {
                cx.stop_event_loop()
            }
        })
        .detach();
    });
    outcome.replace(Ok(()))
}

struct Surface {
    ui: Interface,
    intent: Box<dyn FnMut(Intent)>,
    focus: FocusHandle,
    editors: HashMap<Id, editor::Editor>,
    overlay: bool,
    menu_scroll: gpui::ScrollHandle,
}

impl Surface {
    fn set_theme(&self, window: &mut Window, cx: &mut Context<Self>) {
        let dark = self.ui.scene.theme == Theme::Dark;
        gpui_component::Theme::change(
            if dark {
                ThemeMode::Dark
            } else {
                ThemeMode::Light
            },
            Some(window),
            cx,
        );
        if dark {
            let theme = cx.global_mut::<gpui_component::Theme>();
            theme.background = gpui::rgb(0x18181b).into();
            theme.input = gpui::rgb(0x323236).into();
            theme.muted_foreground = gpui::rgb(0x94949e).into();
        }
    }

    fn send(&mut self, input: Input, window: &mut Window, cx: &mut Context<Self>) {
        if let Some(intent) = self.ui.input(input) {
            (self.intent)(intent);
        }
        if let Some((_, row)) = self.ui.focused().and_then(|id| self.ui.search(id)) {
            self.menu_scroll.scroll_to_item(row);
        }
        self.prepare(window, cx);
        cx.notify();
    }

    fn key_down(&mut self, event: &KeyDownEvent, window: &mut Window, cx: &mut Context<Self>) {
        let stroke = &event.keystroke;
        let modifiers = stroke.modifiers;
        if modifiers.control || modifiers.alt || modifiers.platform || self.composing(window, cx) {
            return;
        }
        let focused = self.ui.focused();
        let editor = focused.is_some_and(|id| self.editors.contains_key(&id));
        let dropdown = matches!(self.ui.target(), Some(Kind::Dropdown { .. }));
        let key = match stroke.key.as_str() {
            "tab" if modifiers.shift => Key::BackTab,
            "tab" => Key::Tab,
            "escape" => Key::Escape,
            "enter" if !editor => Key::Enter,
            "space" if !editor => Key::Space,
            "up" if dropdown => Key::Up,
            "down" if dropdown => Key::Down,
            "right" if !editor => Key::Right,
            "left" if !editor => Key::Left,
            _ => return,
        };
        cx.stop_propagation();
        window.prevent_default();
        self.send(Input::Key(key), window, cx);
    }
}

impl Render for Surface {
    fn render(&mut self, window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        self.paint(window, cx)
    }
}
