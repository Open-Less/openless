pub use openless_gpui_native::{import_official_credentials, open};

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
        // The GPUI capsule is driven directly by DictationStateChanged snapshots;
        // never let a full UI inbox abort Core's dictation startup on feedback actions.
        if matches!(
            action,
            HostAction::ShowDictationFeedback | HostAction::HideDictationFeedback
        ) {
            return Ok(());
        }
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

pub fn acquire(dir: &Path, sender: Sender<Message>) -> anyhow::Result<Option<File>> {
    std::fs::create_dir_all(dir)?;
    let lock = OpenOptions::new()
        .create(true)
        .truncate(false)
        .read(true)
        .write(true)
        .open(dir.join("desktop.lock"))?;
    match fs2::FileExt::try_lock_exclusive(&lock) {
        Ok(()) => {
            listen_for_activation(dir, sender)?;
            Ok(Some(lock))
        }
        Err(error)
            if error.kind() == std::io::ErrorKind::WouldBlock
                || error.raw_os_error() == Some(33) =>
        {
            // A concurrent launch can see the writer lock just before the endpoint is bound.
            for attempt in 0..=10 {
                match activate_primary(dir) {
                    Ok(()) => return Ok(None),
                    Err(error) if attempt == 10 => return Err(error.into()),
                    Err(_) => std::thread::sleep(std::time::Duration::from_millis(20)),
                }
            }
            unreachable!()
        }
        Err(error) => Err(error.into()),
    }
}

#[cfg(target_os = "macos")]
fn listen_for_activation(dir: &Path, sender: Sender<Message>) -> std::io::Result<()> {
    use std::os::unix::fs::{FileTypeExt, PermissionsExt};
    let path = dir.join("desktop.sock");
    // Only the lock owner may replace a stale socket inside this installation's directory.
    if std::fs::symlink_metadata(&path).is_ok_and(|m| m.file_type().is_socket()) {
        std::fs::remove_file(&path)?;
    }
    let listener = tokio::net::UnixListener::bind(&path)?;
    std::fs::set_permissions(&path, std::fs::Permissions::from_mode(0o600))?;
    tokio::spawn(async move {
        loop {
            tokio::select! {
                _ = sender.closed() => break,
                connection = listener.accept() => {
                    let Ok((stream, _)) = connection else { break };
                    if stream.peer_cred().is_ok_and(|cred| cred.uid() == unsafe { libc_uid() }) {
                        let _ = sender.send(Message::Host(HostAction::ShowMain)).await;
                    }
                }
            }
        }
    });
    Ok(())
}

#[cfg(target_os = "macos")]
unsafe extern "C" {
    #[link_name = "geteuid"]
    fn libc_uid() -> u32;
}

#[cfg(target_os = "macos")]
fn activate_primary(dir: &Path) -> std::io::Result<()> {
    std::os::unix::net::UnixStream::connect(dir.join("desktop.sock")).map(drop)
}

#[cfg(windows)]
const ACTIVATION_PIPE: &str = concat!(r"\\.\pipe\", env!("OPENLESS_APP_ID"), ".desktop");

#[cfg(windows)]
fn listen_for_activation(_: &Path, sender: Sender<Message>) -> std::io::Result<()> {
    let pipe = tokio::net::windows::named_pipe::ServerOptions::new()
        .first_pipe_instance(true)
        .reject_remote_clients(true)
        .create(ACTIVATION_PIPE)?;
    tokio::spawn(async move {
        loop {
            tokio::select! {
                _ = sender.closed() => break,
                connection = pipe.connect() => {
                    // A client can close as soon as CreateFile succeeds, before ConnectNamedPipe.
                    if let Err(error) = connection {
                        if error.raw_os_error() != Some(232) { break; }
                    }
                    let _ = pipe.disconnect();
                    let _ = sender.send(Message::Host(HostAction::ShowMain)).await;
                }
            }
        }
    });
    Ok(())
}

#[cfg(windows)]
fn activate_primary(_: &Path) -> std::io::Result<()> {
    tokio::net::windows::named_pipe::ClientOptions::new()
        .open(ACTIVATION_PIPE)
        .map(drop)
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
    let open = MenuItem::with_id("show", env!("OPENLESS_DATA_DIR_NAME"), true, None);
    let quit = MenuItem::with_id("quit", catalog.quit(), true, None);
    let styles = Submenu::new(catalog.text("style.title"), true);
    let microphones = Submenu::new(catalog.text("settings.recording.microphoneLabel"), true);
    let menus = Menus {
        styles: styles.clone(),
        microphones: microphones.clone(),
        system_default: catalog.text("settings.recording.microphoneDefault"),
    };
    menus.update(backend, &[])?;
    MENUS.with(|slot| *slot.borrow_mut() = Some(menus));
    let settings = MenuItem::with_id("settings", catalog.text("settings.title"), true, None);
    let edit = MenuItem::with_id("voice-edit", catalog.text("voiceEdit.title"), true, None);
    menu.append_items(&[&open, &styles, &microphones, &edit, &settings, &quit])?;
    let tray = TrayIconBuilder::new()
        .with_menu(Box::new(menu))
        .with_icon(icon)
        .with_tooltip(env!("OPENLESS_DATA_DIR_NAME"))
        .with_menu_on_left_click(cfg!(target_os = "macos"))
        .build()?;
    // Native callbacks cannot wait for the bounded UI inbox. One FIFO relay
    // waits for capacity without allowing later clicks to overtake a retry.
    let (controls, mut pending) = tokio::sync::mpsc::unbounded_channel::<Message>();
    tokio::spawn(async move {
        while let Some(message) = pending.recv().await {
            if sender.send(message).await.is_err() {
                break;
            }
        }
    });
    let menu_sender = controls.clone();
    MenuEvent::set_event_handler(Some(move |event: MenuEvent| {
        let id = event.id.as_ref();
        let message = match id {
            "show" => Message::Host(HostAction::ShowMain),
            "voice-edit" => {
                crate::platform_voice_edit::start();
                return;
            }
            _ if id.starts_with("mic/") => Message::Microphone(id[4..].to_owned()),
            "settings" => Message::Settings,
            "quit" => Message::Quit,
            _ => match id.strip_prefix("style/") {
                Some(id) => Message::ActivateStyle(id.to_owned()),
                None => return,
            },
        };
        let _ = menu_sender.send(message);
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
            let _ = controls.send(Message::Host(HostAction::ShowMain));
        }
    }));
    Ok(tray)
}

use raw_window_handle::{HasWindowHandle, RawWindowHandle};
use std::ffi::c_void;

unsafe extern "C" {
    #[cfg(target_os = "macos")]
    fn openless_panel_show(raw: *mut c_void);
    #[cfg(windows)]
    fn openless_panel_show_at(raw: *mut c_void, x: i32, y: i32, width: i32, height: i32);
    #[cfg(windows)]
    fn openless_panel_scale(id: u32) -> f32;
    fn openless_panel_pointer(raw: *mut c_void, x: *mut f32, y: *mut f32);
    fn openless_panel_input(raw: *mut c_void, enabled: i32);
    #[cfg(target_os = "macos")]
    fn openless_order_out(raw: *mut c_void);
    fn openless_panel_display(foreground: i32) -> u32;
    fn openless_panel_work_area(
        display_id: u32,
        x: *mut f32,
        y: *mut f32,
        w: *mut f32,
        h: *mut f32,
    ) -> i32;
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
#[cfg(target_os = "macos")]
pub fn hide_main(window: &mut gpui::Window) {
    if let Some(raw) = native_handle(window) {
        unsafe { openless_order_out(raw) };
    } else {
        window.minimize_window();
    }
}

pub fn show_panel_at(
    window: &gpui::Window,
    display: gpui::DisplayId,
    bounds: gpui::Bounds<gpui::Pixels>,
) {
    if let Some(raw) = native_handle(window) {
        #[cfg(windows)]
        {
            // GPUI divides the entire virtual-screen rect (including negative
            // origins) by the target DPI. The hidden HWND may still be on the
            // default monitor, so its current scale is only a fallback.
            let scale = unsafe { openless_panel_scale(display.into()) };
            let scale = if scale > 0. {
                scale
            } else {
                window.scale_factor()
            };
            let x = (f32::from(bounds.origin.x) * scale).round() as i32;
            let y = (f32::from(bounds.origin.y) * scale).round() as i32;
            let w = (f32::from(bounds.size.width) * scale).round() as i32;
            let h = (f32::from(bounds.size.height) * scale).round() as i32;
            unsafe { openless_panel_show_at(raw, x, y, w, h) };
        }
        #[cfg(target_os = "macos")]
        {
            let _ = (display, bounds);
            unsafe { openless_panel_show(raw) };
        }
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

pub fn panel_display(foreground: bool) -> u32 {
    unsafe { openless_panel_display(foreground.into()) }
}

pub fn panel_work_area(display: gpui::DisplayId) -> Option<(f32, f32, f32, f32)> {
    let (mut x, mut y, mut w, mut h) = (0.0f32, 0.0f32, 0.0f32, 0.0f32);
    let ok = unsafe { openless_panel_work_area(u32::from(display), &mut x, &mut y, &mut w, &mut h) };
    (ok != 0 && w > 0.0 && h > 0.0).then_some((x, y, w, h))
}

struct Menus {
    styles: Submenu,
    microphones: Submenu,
    system_default: String,
}

thread_local! {
    static MENUS: std::cell::RefCell<Option<Menus>> = const { std::cell::RefCell::new(None) };
}

impl Menus {
    fn update(&self, backend: &OpenLessBackend, devices: &[String]) -> anyhow::Result<()> {
        let prefs = backend.get_preferences();
        let active = prefs.active_style_pack_id;
        let packs = backend.list_style_packs(&active)?;
        for menu in [&self.styles, &self.microphones] {
            for index in (0..menu.items().len()).rev() {
                menu.remove_at(index);
            }
        }
        let checked = |name: &str, selected: bool| {
            if selected {
                format!("✓ {name}")
            } else {
                name.to_owned()
            }
        };
        for pack in packs.into_iter().filter(|pack| pack.enabled) {
            self.styles.append(&MenuItem::with_id(
                format!("style/{}", pack.id),
                checked(&pack.name, pack.id == active),
                true,
                None,
            ))?;
        }
        for device in std::iter::once("").chain(devices.iter().map(String::as_str)) {
            let name = if device.is_empty() {
                &self.system_default
            } else {
                device
            };
            self.microphones.append(&MenuItem::with_id(
                format!("mic/{device}"),
                checked(name, device == prefs.microphone_device_name),
                true,
                None,
            ))?;
        }
        Ok(())
    }
}

pub fn watch_tray(backend: std::sync::Arc<OpenLessBackend>, cx: &mut gpui::App) {
    use openless_core::{BackendEventKind as Event, EventRecvError};
    let mut events = backend.subscribe();
    cx.spawn(async move |_| {
        let mut devices = Vec::new();
        let mut refresh_devices = true;
        loop {
            if refresh_devices {
                let core = backend.clone();
                let query =
                    tokio::spawn(
                        async move { core.services().platform.microphone_devices().await },
                    );
                if let Ok(Ok(available)) = query.await {
                    devices = available.into_iter().map(|device| device.name).collect();
                }
            }
            MENUS.with(|slot| {
                if let Some(menus) = slot.borrow().as_ref() {
                    if let Err(error) = menus.update(&backend, &devices) {
                        eprintln!("OpenLess tray: {error}");
                    }
                }
            });
            loop {
                refresh_devices = match events.recv().await {
                    Ok(event) => match event.kind {
                        Event::MicrophoneDevicesChanged => true,
                        Event::PreferencesChanged(_) | Event::StylePacksChanged(_) => false,
                        Event::BackendStopping => return,
                        _ => continue,
                    },
                    Err(EventRecvError::Lagged(_)) => true,
                    Err(EventRecvError::Empty) => continue,
                    Err(EventRecvError::Closed) => return,
                };
                break;
            }
        }
    })
    .detach();
}
