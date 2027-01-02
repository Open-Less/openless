extern crate gpui;
extern crate gpui_component;

use crate::std::{cell::RefCell, collections::HashMap, prelude::rust_2024::*, rc::Rc};
use crate::{
    Control, Id, Input, Intent, Interface, Key, Kind, Shortcut, Theme, WindowStyle, tokens,
};
use gpui::{
    Application, Context, FocusHandle, KeyDownEvent, Render, TitlebarOptions, Window,
    WindowBackgroundAppearance, WindowKind, WindowOptions, div, prelude::*,
};
use gpui_component::{Root, ThemeMode};

#[cfg(target_os = "macos")]
mod accessibility;
mod assets;
mod editor;
mod paint;
mod reveal;
mod tutorial;

mod windows;
pub(super) use windows::run;

struct Surface {
    ui: Interface,
    movie: Option<tutorial::Playback>,
    anchors: paint::Anchors,
    visible: paint::Visible,
    motion: paint::Motion,
    #[cfg(target_os = "macos")]
    accessibility: accessibility::Accessibility,
    intent: Box<dyn FnMut(Intent)>,
    focus: FocusHandle,
    editors: HashMap<Id, editor::Editor>,
    overlay: bool,
    focusable: bool,
    menu_scroll: gpui::ScrollHandle,
    scrolls: HashMap<Id, gpui::ScrollHandle>,
    page_scroll: gpui::ScrollHandle,
    dialog_scroll: gpui::ScrollHandle,
    reveal: Option<reveal::Reveal>,
    revealed: Option<Id>,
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
        // Root paints this global color underneath every view. Leave the native
        // material and transparent, nonactivating panels to their own surfaces.
        let theme = cx.global_mut::<gpui_component::Theme>();
        theme.background = gpui::transparent_black();
        if dark {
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
        if self.composing(window, cx) {
            return;
        }
        let command = if cfg!(target_os = "macos") {
            modifiers.platform && !modifiers.control
        } else {
            modifiers.control && !modifiers.platform
        };
        if command && !modifiers.alt {
            let input = match stroke.key.as_str() {
                "m" | "M" if modifiers.shift => Input::Shortcut(Shortcut::MotionTuning),
                "g" | "G" if modifiers.shift => Input::Shortcut(Shortcut::Gallery),
                _ if modifiers.shift => return,
                "f" if self.ui.scene.shortcuts.contains(&Shortcut::Find) => {
                    Input::Shortcut(Shortcut::Find)
                }
                "f" | "k" if self.ui.scene.dialog.is_none() => Input::Key(Key::Search),
                "enter" => Input::Shortcut(Shortcut::CommandEnter),
                "s" => Input::Shortcut(Shortcut::Save),
                "u" => Input::Shortcut(Shortcut::Usage),
                "n" => Input::Shortcut(Shortcut::New),
                number if matches!(number.as_bytes(), [b'1'..=b'9']) => {
                    Input::Shortcut(Shortcut::Navigate(number.as_bytes()[0] - b'0'))
                }
                _ => return,
            };
            if let Some(intent) = self.ui.input(input) {
                cx.stop_propagation();
                window.prevent_default();
                if !event.is_held {
                    (self.intent)(intent);
                    cx.notify();
                }
            }
            return;
        }
        if modifiers.control || modifiers.alt || modifiers.platform {
            return;
        }
        let focused = self.ui.focused();
        let editor = focused.is_some_and(|id| self.editors.contains_key(&id));
        let dropdown = matches!(self.ui.target(), Some(Kind::Dropdown { .. }));
        let searching = self.ui.scene.dialog.is_none()
            && focused.is_some()
            && focused == self.ui.scene.record_list;
        let key = match stroke.key.as_str() {
            "tab" if modifiers.shift => Key::BackTab,
            "tab" => Key::Tab,
            _ if modifiers.shift => return,
            "escape" => Key::Escape,
            "enter" if !editor => Key::Enter,
            "space" if !editor => Key::Space,
            "up" if dropdown || searching || !editor => Key::Up,
            "down" if dropdown || searching || !editor => Key::Down,
            "home" if !editor => Key::Home,
            "end" if !editor => Key::End,
            "right" if !editor => Key::Right,
            "left" if !editor => Key::Left,
            _ => return,
        };
        cx.stop_propagation();
        window.prevent_default();
        if key != Key::Space || !event.is_held {
            self.send(Input::Key(key), window, cx);
        }
    }
}

impl Render for Surface {
    fn render(&mut self, window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let body = self.paint(window, cx);
        self.reveal = None;
        #[cfg(target_os = "macos")]
        let body = self.accessibility.present(body, &self.ui);
        body
    }
}
