mod editor;
mod input;
mod tray;
use dbus::blocking::Connection;
pub use editor::Fcitx;
pub use input::input;
use openless_lifecycle_contract::*;
use openless_os_common::{Shell, UiEffect, UiRequest, notification_text};
use openless_values::BoxFuture;
use std::{
    path::Path,
    process::Command,
    sync::{Arc, OnceLock},
    time::Duration,
};

pub(super) fn wayland() -> bool {
    std::env::var_os("WAYLAND_DISPLAY").is_some()
        || std::env::var("XDG_SESSION_TYPE").as_deref() == Ok("wayland")
}

pub struct Installation;

impl ApplicationIdentity for Installation {
    fn inspect(&self) -> BoxFuture<'_, Result<AppIdentity, PlatformError>> {
        Box::pin(async {
            let mut roots: Vec<_> = std::env::split_paths(
                &std::env::var_os("XDG_DATA_DIRS")
                    .unwrap_or_else(|| "/usr/local/share:/usr/share".into()),
            )
            .filter(|d| d.is_absolute())
            .collect();
            roots.insert(
                0,
                crate::Directories::current()?
                    .app
                    .data
                    .parent()
                    .unwrap()
                    .to_owned(),
            );
            let packaged = roots
                .iter()
                .any(|d| d.join("applications/openless.desktop").is_file());
            let icon_available = roots.iter().any(|d| {
                [
                    "icons/hicolor/scalable/apps/openless.svg",
                    "icons/hicolor/256x256/apps/openless.png",
                    "pixmaps/openless.png",
                ]
                .iter()
                .any(|icon| d.join(icon).is_file())
            });
            Ok(AppIdentity {
                identifier: "openless".into(),
                version: env!("CARGO_PKG_VERSION").into(),
                packaged,
                signed: false,
                icon_available,
            })
        })
    }
}
fn owner(name: &str) -> bool {
    let Ok(bus) = Connection::new_session() else {
        return false;
    };
    let result: Result<(bool,), _> = bus
        .with_proxy(
            "org.freedesktop.DBus",
            "/org/freedesktop/DBus",
            Duration::from_millis(250),
        )
        .method_call("org.freedesktop.DBus", "NameHasOwner", (name,));
    matches!(result, Ok((true,)))
}
impl PermissionManager for Installation {
    fn status(&self, p: Permission) -> BoxFuture<'_, Result<PermissionStatus, PlatformError>> {
        Box::pin(async move {
            use PermissionStatus::*;
            Ok(match p {
                Permission::GlobalInput if wayland() => Restricted,
                Permission::GlobalInput if x11rb::connect(None).is_err() => Denied,
                Permission::DocumentAccess
                    if !owner(editor::SERVICE)
                        || editor::ime::<_, (String,)>("GetFocusedInputProgram", ()).is_err() =>
                {
                    Restricted
                }
                Permission::Notifications if !owner("org.freedesktop.Notifications") => Restricted,
                _ => NotRequired,
            })
        })
    }
    fn request(&self, p: Permission) -> BoxFuture<'_, Result<PermissionStatus, PlatformError>> {
        Box::pin(async move {
            let status = self.status(p).await?;
            if matches!(
                status,
                PermissionStatus::Denied | PermissionStatus::Restricted
            ) {
                let panel = match p {
                    Permission::GlobalInput => "keyboard",
                    Permission::DocumentAccess => "region",
                    Permission::Microphone | Permission::SystemAudio => "sound",
                    Permission::Notifications => "notifications",
                };
                launch(Command::new("gnome-control-center").arg(panel))?;
            }
            Ok(status)
        })
    }
}

fn launch(cmd: &mut Command) -> Result<(), PlatformError> {
    let mut child = cmd.spawn().map_err(|_| PlatformError::Unavailable)?;
    std::thread::spawn(move || {
        let _ = child.wait();
    });
    Ok(())
}
pub fn open_url(link: &str) -> Result<(), PlatformError> {
    let url = url::Url::parse(link).map_err(|_| PlatformError::Unsupported)?;
    if !matches!(url.scheme(), "http" | "https") {
        return Err(PlatformError::Unsupported);
    }
    launch(Command::new("xdg-open").arg(url.as_str()))
}
pub fn reveal(file: &Path) -> Result<(), PlatformError> {
    let path = file
        .canonicalize()
        .map_err(|_| PlatformError::Unavailable)?;
    let uri = url::Url::from_file_path(&path).map_err(|_| PlatformError::Unsupported)?;
    let bus = Connection::new_session().map_err(|_| PlatformError::Unavailable)?;
    let result: Result<(), _> = bus
        .with_proxy(
            "org.freedesktop.FileManager1",
            "/org/freedesktop/FileManager1",
            Duration::from_secs(2),
        )
        .method_call(
            "org.freedesktop.FileManager1",
            "ShowItems",
            (vec![uri.as_str()], ""),
        );
    if result.is_err() {
        launch(Command::new("xdg-open").arg(path.parent().unwrap_or(&path)))?;
    }
    Ok(())
}
pub fn shell() -> &'static Arc<Shell> {
    static SHELL: OnceLock<Arc<Shell>> = OnceLock::new();
    SHELL.get_or_init(|| Arc::new(Shell::new()))
}

/// The compositor's surface owner must apply Wayland visibility and keyboard interactivity.
pub fn handle(
    request: UiRequest,
    window: impl FnOnce(Window, WindowAction) -> Result<(), PlatformError>,
) {
    let result = match request.effect {
        UiEffect::Window(w, a) => window(w, a),
        UiEffect::Notify(note) => notify(note),
        UiEffect::Tray(state) => tray::update(state),
    };
    request.finish(result);
}

fn notify(note: Notification) -> Result<(), PlatformError> {
    let bus = Connection::new_session().map_err(|_| PlatformError::Unavailable)?;
    let _: (u32,) = bus
        .with_proxy(
            "org.freedesktop.Notifications",
            "/org/freedesktop/Notifications",
            Duration::from_secs(1),
        )
        .method_call(
            "org.freedesktop.Notifications",
            "Notify",
            (
                "OpenLess",
                0u32,
                "openless",
                "OpenLess",
                notification_text(note),
                Vec::<String>::new(),
                dbus::arg::PropMap::new(),
                -1i32,
            ),
        )
        .map_err(|_| PlatformError::Unavailable)?;
    Ok(())
}

pub fn x11_window(id: u32, window: Window, action: WindowAction) -> Result<(), PlatformError> {
    use PlatformError::Unavailable;
    use x11rb::{
        protocol::xproto::{AtomEnum, ConnectionExt, InputFocus, PropMode, Window as XWindow},
        wrapper::ConnectionExt as _,
    };
    let (bus, _) = x11rb::connect(None).map_err(|_| Unavailable)?;
    let id: XWindow = id;
    if action == WindowAction::Hide {
        bus.unmap_window(id)
            .map_err(|_| Unavailable)?
            .check()
            .map_err(|_| Unavailable)?;
    } else {
        if matches!(
            window,
            Window::Capsule | Window::SelectionPreview | Window::StyleMenu
        ) {
            let atom = |name: &[u8]| {
                bus.intern_atom(false, name)
                    .map_err(|_| Unavailable)?
                    .reply()
                    .map(|r| r.atom)
                    .map_err(|_| Unavailable)
            };
            bus.change_property32(
                PropMode::REPLACE,
                id,
                atom(b"_NET_WM_WINDOW_TYPE")?,
                AtomEnum::ATOM,
                &[atom(b"_NET_WM_WINDOW_TYPE_NOTIFICATION")?],
            )
            .map_err(|_| Unavailable)?
            .check()
            .map_err(|_| Unavailable)?;
        }
        bus.map_window(id)
            .map_err(|_| Unavailable)?
            .check()
            .map_err(|_| Unavailable)?;
        if action == WindowAction::Focus {
            bus.set_input_focus(InputFocus::PARENT, id, x11rb::CURRENT_TIME)
                .map_err(|_| Unavailable)?
                .check()
                .map_err(|_| Unavailable)?;
        }
    }
    Ok(())
}
