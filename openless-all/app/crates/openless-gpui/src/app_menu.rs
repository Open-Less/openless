use crate::{Message, locale::Catalog};
use async_channel::Sender;
use gpui::{App, KeyBinding, Menu, MenuItem, OsAction, Window, actions};
use gpui_component::input;
use raw_window_handle::{HasWindowHandle, RawWindowHandle};

actions!(openless, [Quit, ShowSettings, Hide]);

pub fn install(catalog: &Catalog, sender: Sender<Message>, cx: &mut App) {
    cx.on_action(|_: &Quit, cx| cx.quit());
    cx.on_action(|_: &Hide, cx| cx.hide());
    cx.on_action(move |_: &ShowSettings, _| {
        let _ = sender.try_send(Message::Settings);
    });
    cx.bind_keys([
        KeyBinding::new("cmd-q", Quit, None),
        KeyBinding::new("cmd-h", Hide, None),
        KeyBinding::new("cmd-,", ShowSettings, None),
    ]);
    update(catalog, cx);
}

pub fn update(catalog: &Catalog, cx: &mut App) {
    let label = |key: &str| catalog.text(&format!("appMenu.{key}"));
    cx.set_menus(vec![
        Menu {
            name: env!("OPENLESS_DATA_DIR_NAME").into(),
            items: vec![
                MenuItem::action(catalog.text("settings.title"), ShowSettings),
                MenuItem::separator(),
                MenuItem::action(label("hide"), Hide),
                MenuItem::action(catalog.quit(), Quit),
            ],
        },
        Menu {
            name: label("edit").into(),
            items: vec![
                MenuItem::os_action(label("undo"), input::Undo, OsAction::Undo),
                MenuItem::os_action(label("redo"), input::Redo, OsAction::Redo),
                MenuItem::separator(),
                MenuItem::os_action(label("cut"), input::Cut, OsAction::Cut),
                MenuItem::os_action(catalog.text("common.copy"), input::Copy, OsAction::Copy),
                MenuItem::os_action(label("paste"), input::Paste, OsAction::Paste),
                MenuItem::os_action(label("all"), input::SelectAll, OsAction::SelectAll),
            ],
        },
    ]);
}

pub fn begin_drag(window: &Window) {
    unsafe extern "C" {
        fn openless_drag_titlebar(view: *mut std::ffi::c_void);
    }
    if let Ok(handle) = HasWindowHandle::window_handle(window) {
        if let RawWindowHandle::AppKit(appkit) = handle.as_raw() {
            unsafe { openless_drag_titlebar(appkit.ns_view.as_ptr()) };
        }
    }
}
