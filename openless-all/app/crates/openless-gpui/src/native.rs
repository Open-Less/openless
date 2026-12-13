pub use openless_gpui_native::open;

pub fn data_dir() -> anyhow::Result<std::path::PathBuf> {
    anyhow::ensure!(
        openless_gpui_native::INSTALL_ID == env!("OPENLESS_APP_ID")
            && openless_gpui_native::INSTALL_DIRECTORY == env!("OPENLESS_DATA_DIR_NAME"),
        "Native host and GPUI build identities differ"
    );
    openless_gpui_native::data_dir()
}

use crate::{Message, locale::Catalog};

pub struct WindowActions(pub Sender<Message>);

impl openless_core::HostActions for WindowActions {
    fn request(&self, action: HostAction) -> Result<(), openless_core::BackendError> {
        self.0.try_send(Message::Host(action)).map_err(|_| {
            openless_core::BackendError::new(
                openless_core::BackendErrorCode::Busy,
                "OpenLess could not dispatch the window action",
            )
        })
    }
}
use async_channel::Sender;
use openless_core::{HostAction, OpenLessBackend};
use std::{
    fs::{File, OpenOptions},
    path::Path,
};
use tray_icon::{
    Icon, MouseButton, MouseButtonState, TrayIcon, TrayIconBuilder, TrayIconEvent,
    menu::{Menu, MenuEvent, MenuItem, Submenu},
};

pub fn acquire(dir: &Path) -> anyhow::Result<Option<File>> {
    std::fs::create_dir_all(dir)?;
    let lock = OpenOptions::new()
        .create(true)
        .truncate(false)
        .read(true)
        .write(true)
        .open(dir.join("desktop.lock"))?;
    match fs2::FileExt::try_lock_exclusive(&lock) {
        Ok(()) => Ok(Some(lock)),
        Err(error)
            if error.kind() == std::io::ErrorKind::WouldBlock
                || error.raw_os_error() == Some(33) =>
        {
            // Coalesce simultaneous launches. Never truncate or follow a pre-existing marker.
            match OpenOptions::new()
                .create_new(true)
                .write(true)
                .open(dir.join("desktop.activate"))
            {
                Ok(_) => (),
                Err(error) if error.kind() == std::io::ErrorKind::AlreadyExists => (),
                Err(error) => return Err(error.into()),
            }
            Ok(None)
        }
        Err(error) => Err(error.into()),
    }
}

pub fn tray(
    backend: &OpenLessBackend,
    catalog: &Catalog,
    sender: Sender<Message>,
) -> anyhow::Result<TrayIcon> {
    let activation = data_dir()?.join("desktop.activate");
    let primary = sender.clone();
    tokio::spawn(async move {
        let mut timer = tokio::time::interval(std::time::Duration::from_millis(350));
        loop {
            tokio::select! {
                _ = primary.closed() => break,
                _ = timer.tick() => {
                    if activation.try_exists().unwrap_or(false) && std::fs::remove_file(&activation).is_ok() {
                        let _ = primary.send(Message::Host(HostAction::ShowMain)).await;
                    }
                }
            }
        }
    });
    let bytes = include_bytes!("../../../../windows/src-tauri/icons/32x32.png");
    let rgba = image::load_from_memory(bytes)?.into_rgba8();
    let (width, height) = rgba.dimensions();
    let icon = Icon::from_rgba(rgba.into_raw(), width, height)?;
    let menu = Menu::new();
    let open = MenuItem::with_id("show", env!("OPENLESS_DATA_DIR_NAME"), true, None);
    let quit = MenuItem::with_id("quit", catalog.quit(), true, None);
    let styles = Submenu::new(catalog.text("style.title"), true);
    let active = backend.get_preferences().active_style_pack_id;
    for pack in backend
        .list_style_packs(&active)?
        .into_iter()
        .filter(|pack| pack.enabled)
    {
        let label = if pack.id == active {
            format!("✓ {}", pack.name)
        } else {
            pack.name
        };
        styles.append(&MenuItem::with_id(
            format!("style/{}", pack.id),
            label,
            true,
            None,
        ))?;
    }
    let settings = MenuItem::with_id("settings", catalog.text("settings.title"), true, None);
    let edit = MenuItem::with_id("voice-edit", catalog.text("voiceEdit.title"), true, None);
    menu.append_items(&[&open, &styles, &edit, &settings, &quit])?;
    let tray = TrayIconBuilder::new()
        .with_menu(Box::new(menu))
        .with_icon(icon)
        .with_tooltip(env!("OPENLESS_DATA_DIR_NAME"))
        .with_menu_on_left_click(cfg!(target_os = "macos"))
        .build()?;
    let menu_sender = sender.clone();
    MenuEvent::set_event_handler(Some(move |event: MenuEvent| {
        let id = event.id.as_ref();
        let message = match id {
            "show" => Message::Host(HostAction::ShowMain),
            "voice-edit" => {
                crate::platform_voice_edit::start();
                return;
            }
            "settings" => Message::Settings,
            "quit" => Message::Quit,
            _ => match id.strip_prefix("style/") {
                Some(id) => Message::ActivateStyle(id.to_owned()),
                None => return,
            },
        };
        let _ = menu_sender.try_send(message);
    }));
    TrayIconEvent::set_event_handler(Some(move |event: TrayIconEvent| {
        if !cfg!(target_os = "macos")
            && matches!(
                event,
                TrayIconEvent::Click {
                    button: MouseButton::Left,
                    button_state: MouseButtonState::Up,
                    ..
                }
            )
        {
            let _ = sender.try_send(Message::Host(HostAction::ShowMain));
        }
    }));
    Ok(tray)
}

use raw_window_handle::{HasWindowHandle, RawWindowHandle};
use std::ffi::c_void;

unsafe extern "C" {
    fn openless_panel_show(raw: *mut c_void);
    fn openless_panel_pointer(raw: *mut c_void, x: *mut f32, y: *mut f32);
    fn openless_panel_input(raw: *mut c_void, enabled: i32);
    fn openless_order_out(raw: *mut c_void);
    fn openless_panel_screen(x: *mut f32, y: *mut f32);
}

fn native_handle(window: &gpui::Window) -> Option<*mut c_void> {
    match HasWindowHandle::window_handle(window).ok()?.as_raw() {
        #[cfg(target_os = "macos")]
        RawWindowHandle::AppKit(handle) => Some(handle.ns_view.as_ptr()),
        #[cfg(windows)]
        RawWindowHandle::Win32(handle) => Some(handle.hwnd.get() as *mut c_void),
        _ => None,
    }
}

// All native pointers are borrowed from a live GPUI window on the UI thread.
pub fn hide_main(window: &mut gpui::Window) {
    if let Some(raw) = native_handle(window) {
        unsafe { openless_order_out(raw) };
    } else {
        window.minimize_window();
    }
}

pub fn show_panel(window: &gpui::Window) {
    if let Some(raw) = native_handle(window) {
        unsafe { openless_panel_show(raw) };
    }
}

pub fn panel_pointer(window: &gpui::Window) -> Option<(f32, f32)> {
    let raw = native_handle(window)?;
    let (mut x, mut y) = (-1., -1.);
    unsafe { openless_panel_pointer(raw, &mut x, &mut y) };
    Some((x, y))
}

pub fn panel_input(window: &gpui::Window, enabled: bool) {
    if let Some(raw) = native_handle(window) {
        unsafe { openless_panel_input(raw, enabled.into()) };
    }
}

pub fn cursor_position() -> gpui::Point<gpui::Pixels> {
    let (mut x, mut y) = (0., 0.);
    unsafe { openless_panel_screen(&mut x, &mut y) };
    gpui::point(gpui::px(x), gpui::px(y))
}
