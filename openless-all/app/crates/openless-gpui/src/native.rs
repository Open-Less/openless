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
    let bytes = include_bytes!("../../../../windows/src-tauri/icons/32x32.png");
    let rgba = image::load_from_memory(bytes)?.into_rgba8();
    let (width, height) = rgba.dimensions();
    let icon = Icon::from_rgba(rgba.into_raw(), width, height)?;
    let menu = Menu::new();
    let open = MenuItem::with_id("show", "OpenLess", true, None);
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
    menu.append_items(&[&open, &styles, &settings, &quit])?;
    let tray = TrayIconBuilder::new()
        .with_menu(Box::new(menu))
        .with_icon(icon)
        .with_tooltip("OpenLess")
        .with_menu_on_left_click(cfg!(target_os = "macos"))
        .build()?;
    let menu_sender = sender.clone();
    MenuEvent::set_event_handler(Some(move |event: MenuEvent| {
        let id = event.id.as_ref();
        let message = match id {
            "show" => Message::Host(HostAction::ShowMain),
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
        if matches!(
            event,
            TrayIconEvent::Click {
                button: MouseButton::Left,
                button_state: MouseButtonState::Up,
                ..
            }
        ) {
            let _ = sender.try_send(Message::Host(HostAction::ShowMain));
        }
    }));
    Ok(tray)
}
