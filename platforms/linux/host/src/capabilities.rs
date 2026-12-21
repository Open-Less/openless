use std::sync::{
    atomic::{AtomicBool, Ordering},
    Arc, RwLock,
};

use futures_util::future::BoxFuture;
use openless_core::domains::{MicrophoneDevice, PlatformApi};
use openless_core::shared_types::{HotkeyAdapterKind, HotkeyInstallError, HotkeyStatusState};
use openless_core::{
    BackendError, HotkeyStatus, PermissionSnapshot, PermissionState, PlatformCapabilities,
};
use serde_json::{json, Value};

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum LinuxDesktopSession {
    X11,
    Wayland,
    Headless,
}

impl LinuxDesktopSession {
    fn from_env_values(wayland: Option<&str>, x11: Option<&str>) -> Self {
        if wayland.is_some_and(|value| !value.trim().is_empty()) {
            Self::Wayland
        } else if x11.is_some_and(|value| !value.trim().is_empty()) {
            Self::X11
        } else {
            Self::Headless
        }
    }

    pub fn detect() -> Self {
        let wayland = std::env::var("WAYLAND_DISPLAY").ok();
        let x11 = std::env::var("DISPLAY").ok();
        Self::from_env_values(wayland.as_deref(), x11.as_deref())
    }

    pub fn as_str(self) -> &'static str {
        match self {
            Self::X11 => "x11",
            Self::Wayland => "wayland",
            Self::Headless => "headless",
        }
    }
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct LinuxCapabilitySnapshot {
    pub session: LinuxDesktopSession,
    pub fcitx5_ready: bool,
    pub capabilities: PlatformCapabilities,
}

impl LinuxCapabilitySnapshot {
    pub fn from_environment(
        wayland: Option<&str>,
        x11: Option<&str>,
        fcitx5_ready: bool,
        tray_available: bool,
    ) -> Self {
        let session = LinuxDesktopSession::from_env_values(wayland, x11);
        Self::baseline(session, fcitx5_ready, tray_available)
    }

    pub fn baseline(
        session: LinuxDesktopSession,
        fcitx5_ready: bool,
        tray_available: bool,
    ) -> Self {
        let desktop = session != LinuxDesktopSession::Headless;
        Self {
            session,
            fcitx5_ready,
            capabilities: PlatformCapabilities {
                platform: "linux".into(),
                supports_desktop_hotkey: desktop && fcitx5_ready,
                supports_tray: desktop && tray_available,
                supports_overlay: session == LinuxDesktopSession::X11,
                supports_ime_input: desktop && fcitx5_ready,
                supports_local_asr: crate::local_asr::AVAILABLE,
                supports_local_qwen3_mlx: false,
                supports_in_app_dictation: false,
                supports_auto_update: false,
                supports_voice_edit: desktop,
            },
        }
    }
}

#[derive(Clone, Default)]
pub struct LinuxDiscovery(Arc<RwLock<Discovery>>);

#[derive(Clone, Default)]
struct Discovery {
    plugin: Value,
    atspi_discoverable: Option<bool>,
    atspi_enabled: Option<bool>,
    shortcut_portal: Option<bool>,
    keyboard_portal: Option<bool>,
    tray_host: Option<bool>,
    ibus_daemon: Option<bool>,
    toplevel: Option<bool>,
    activation: Option<bool>,
    microphones: Vec<MicrophoneDevice>,
}

#[derive(Clone, Default)]
pub struct LinuxPlatformState {
    pub headless: bool,
    #[cfg(target_os = "linux")]
    pub text_access: Option<Arc<crate::TextAccess>>,
    #[cfg(target_os = "linux")]
    pub global_shortcuts: Option<Arc<crate::GlobalShortcuts>>,
    pub x11_hotkeys_active: Option<Arc<AtomicBool>>,
    pub tray_active: Option<Arc<AtomicBool>>,
    pub discovery: LinuxDiscovery,
}

impl LinuxPlatformState {
    pub fn session(&self) -> LinuxDesktopSession {
        if self.headless {
            LinuxDesktopSession::Headless
        } else {
            LinuxDesktopSession::detect()
        }
    }

    fn desktop(&self) -> bool {
        self.session() != LinuxDesktopSession::Headless
    }

    pub fn plugin(&self) -> Value {
        self.discovery.0.read().unwrap().plugin.clone()
    }

    fn text(&self) -> Value {
        #[cfg(target_os = "linux")]
        if self.desktop() {
            if let Some(access) = &self.text_access {
                return access.status();
            }
        }
        json!({ "enabled": false, "targetAvailable": false })
    }

    pub fn shortcuts(&self) -> Value {
        #[cfg(target_os = "linux")]
        if self.desktop() {
            if let Some(shortcuts) = &self.global_shortcuts {
                return shortcuts.status();
            }
        }
        json!({ "enabled": false })
    }

    fn ibus(&self) -> Value {
        #[cfg(target_os = "linux")]
        if self.desktop() {
            return crate::ibus::status();
        }
        json!({ "registered": false, "selected": false })
    }

    fn remote_desktop(&self) -> Value {
        #[cfg(target_os = "linux")]
        if self.desktop() {
            return crate::remote_desktop::status();
        }
        json!({ "enabled": false })
    }

    fn flag(&self, flag: &Option<Arc<AtomicBool>>) -> bool {
        self.desktop()
            && flag
                .as_ref()
                .is_some_and(|flag| flag.load(Ordering::Acquire))
    }

    pub fn permissions(&self) -> PermissionSnapshot {
        let accessibility = if !self.desktop() {
            PermissionState::Unsupported
        } else {
            match self.discovery.0.read().unwrap().atspi_enabled {
                Some(true) => PermissionState::Granted,
                Some(false) => PermissionState::Denied,
                None => PermissionState::Unknown,
            }
        };
        PermissionSnapshot {
            microphone: crate::permissions::microphone_permission(),
            accessibility,
        }
    }

    pub fn capabilities(&self) -> PlatformCapabilities {
        let session = self.session();
        let probe = self.discovery.0.read().unwrap();
        let desktop = self.desktop();
        let mut caps = LinuxCapabilitySnapshot::baseline(session, false, false).capabilities;
        caps.supports_desktop_hotkey = desktop
            && (probe.plugin["hotkeysReady"] == true
                || self.shortcuts()["enabled"] == true
                || self.flag(&self.x11_hotkeys_active));
        caps.supports_ime_input =
            desktop && (probe.plugin["insertionReady"] == true || self.ibus()["selected"] == true);
        caps.supports_tray =
            desktop && (self.flag(&self.tray_active) || probe.tray_host == Some(true));
        caps
    }

    pub fn microphones(&self) -> Vec<MicrophoneDevice> {
        self.discovery.0.read().unwrap().microphones.clone()
    }

    pub async fn refresh_desktop(&self) {
        #[cfg(target_os = "linux")]
        {
            if self.desktop() {
                let mut probe =
                    tokio::time::timeout(std::time::Duration::from_millis(800), discover_session())
                        .await
                        .unwrap_or_default();
                let previous_wayland = {
                    let previous = self.discovery.0.read().unwrap();
                    previous.toplevel.zip(previous.activation)
                };
                if self.session() == LinuxDesktopSession::Wayland {
                    let protocols = if previous_wayland.is_some() {
                        previous_wayland
                    } else if let Some(connection) = connect_wayland_probe().await {
                        tokio::task::spawn_blocking(move || {
                            probe_wayland_registry_protocols(connection)
                        })
                        .await
                        .ok()
                        .flatten()
                    } else {
                        None
                    };
                    probe.toplevel = protocols.map(|flags| flags.0);
                    probe.activation = protocols.map(|flags| flags.1);
                }
                let mut current = self.discovery.0.write().unwrap();
                probe.microphones = std::mem::take(&mut current.microphones);
                *current = probe;
            }
        }
    }

    pub fn refresh_microphones(&self) -> bool {
        #[cfg(target_os = "linux")]
        if let Some(mut devices) = discover_microphones() {
            devices.sort_by(|left, right| {
                left.name
                    .cmp(&right.name)
                    .then_with(|| right.is_default.cmp(&left.is_default))
                    .then_with(|| left.id.cmp(&right.id))
            });
            devices.dedup_by(|left, right| left.name == right.name);
            let mut current = self.discovery.0.write().unwrap();
            if current.microphones != devices {
                current.microphones = devices;
                return true;
            }
        }
        false
    }

    pub fn matrix(&self) -> Value {
        fn feature(discoverable: Option<bool>, authorized: Option<bool>, ready: bool) -> Value {
            json!({ "compiled": true, "discoverable": discoverable, "authorized": authorized,
                "available": ready && discoverable != Some(false) && authorized != Some(false) })
        }
        let probe = self.discovery.0.read().unwrap().clone();
        let desktop = self.desktop();
        let text = self.text();
        let portal = self.shortcuts();
        let remote = self.remote_desktop();
        let ibus = self.ibus();
        let permissions = self.permissions();
        let shown = |value| if desktop { value } else { Some(false) };
        let flatpak = crate::sandbox_secret::sandboxed();
        #[cfg(target_os = "linux")]
        let secret = flatpak && crate::sandbox_secret::ready();
        #[cfg(not(target_os = "linux"))]
        let secret = false;
        let microphone_present = (!probe.microphones.is_empty()).then_some(true);
        json!({
            "session": self.session().as_str(),
            "desktop": crate::permissions::desktop_environment(),
            "permissions": permissions,
            "fcitx5": feature(shown(probe.plugin["daemonRunning"].as_bool()), None, desktop && probe.plugin["insertionReady"] == true),
            "atspi": feature(shown(probe.atspi_discoverable), probe.atspi_enabled, desktop && text["enabled"] == true && text["targetAvailable"] == true),
            "globalShortcuts": feature(shown(probe.shortcut_portal), portal["enabled"].as_bool(), desktop && portal["enabled"] == true),
            "remoteDesktopKeyboard": feature(shown(probe.keyboard_portal), remote["enabled"].as_bool(), desktop && remote["enabled"] == true && text["targetAvailable"] == true),
            "ibusEngine": feature(shown(if ibus["registered"] == true { Some(true) } else { probe.ibus_daemon }), None, desktop && ibus["selected"] == true),
            "extForeignToplevelList": feature(shown(probe.toplevel), None, desktop && probe.toplevel == Some(true)),
            "xdgActivation": feature(shown(probe.activation), None, desktop && probe.activation == Some(true)),
            "sandboxSecrets": feature(Some(flatpak), Some(secret), secret),
            "microphone": feature(microphone_present, None, microphone_present == Some(true)),
            "statusNotifierTray": feature(shown(probe.tray_host), None, self.flag(&self.tray_active) || (desktop && probe.tray_host == Some(true))),
            "x11Hotkeys": feature(Some(self.session() == LinuxDesktopSession::X11), None, self.flag(&self.x11_hotkeys_active)),
            "unknownMeansNotProbed": true
        })
    }

    pub fn hotkey_status(&self) -> HotkeyStatus {
        let portal = self.shortcuts();
        let (adapter, state, message) = if !self.desktop() {
            (
                HotkeyAdapterKind::Unavailable,
                HotkeyStatusState::Failed,
                Some("Desktop shortcuts are unavailable in a headless session"),
            )
        } else if self.plugin()["hotkeysReady"] == true && !self.flag(&self.x11_hotkeys_active) {
            (
                HotkeyAdapterKind::Fcitx5,
                HotkeyStatusState::Installed,
                None,
            )
        } else if self.flag(&self.x11_hotkeys_active) {
            (
                HotkeyAdapterKind::Unavailable,
                HotkeyStatusState::Installed,
                Some("X11 global shortcuts are active"),
            )
        } else if portal["enabled"] == true {
            (
                HotkeyAdapterKind::Unavailable,
                HotkeyStatusState::Installed,
                Some("XDG GlobalShortcuts portal is active"),
            )
        } else if portal["authorizing"] == true {
            (
                HotkeyAdapterKind::Unavailable,
                HotkeyStatusState::Starting,
                Some("Waiting for XDG GlobalShortcuts authorization"),
            )
        } else {
            (
                HotkeyAdapterKind::Unavailable,
                HotkeyStatusState::Failed,
                Some("Enable a Linux global shortcut adapter in OpenLess settings"),
            )
        };
        HotkeyStatus {
            adapter,
            state,
            message: message.map(str::to_owned),
            last_error: portal["error"].as_str().map(|message| HotkeyInstallError {
                code: "portal_global_shortcuts".into(),
                message: message.into(),
            }),
        }
    }
}

#[derive(Clone, Default)]
pub struct LinuxPlatformApi {
    capabilities: PlatformCapabilities,
    state: Option<LinuxPlatformState>,
}

impl LinuxPlatformApi {
    pub fn new(capabilities: PlatformCapabilities) -> Self {
        Self {
            capabilities,
            state: None,
        }
    }

    pub fn with_live_state(capabilities: PlatformCapabilities, state: LinuxPlatformState) -> Self {
        Self {
            capabilities,
            state: Some(state),
        }
    }

    fn request_settings(&self, pane: &str) -> BoxFuture<'static, Result<(), BackendError>> {
        let pane = pane.to_owned();
        let headless = self.state.as_ref().is_some_and(|state| state.headless);
        Box::pin(async move {
            crate::open_permission_settings_async(pane, headless)
                .await
                .map(|_| ())
        })
    }
}

impl PlatformApi for LinuxPlatformApi {
    fn capabilities(&self) -> BoxFuture<'static, Result<PlatformCapabilities, BackendError>> {
        let capabilities = self.state.as_ref().map_or_else(
            || self.capabilities.clone(),
            LinuxPlatformState::capabilities,
        );
        Box::pin(async move { Ok(capabilities) })
    }

    fn microphone_devices(
        &self,
    ) -> BoxFuture<'static, Result<Vec<MicrophoneDevice>, BackendError>> {
        let microphones = self
            .state
            .as_ref()
            .map(LinuxPlatformState::microphones)
            .unwrap_or_default();
        Box::pin(async move { Ok(microphones) })
    }

    fn permission_snapshot(
        &self,
    ) -> BoxFuture<'static, Result<PermissionSnapshot, BackendError>> {
        let snapshot = self.state.clone().unwrap_or_default().permissions();
        Box::pin(async move { Ok(snapshot) })
    }


    fn request_microphone_permission(&self) -> BoxFuture<'static, Result<(), BackendError>> {
        self.request_settings("microphone")
    }

    fn request_accessibility_permission(&self) -> BoxFuture<'static, Result<(), BackendError>> {
        if self
            .state
            .as_ref()
            .is_some_and(|state| state.permissions().accessibility == PermissionState::Granted)
        {
            return Box::pin(async { Ok(()) });
        }
        self.request_settings("accessibility")
    }

    fn hotkey_status(&self) -> BoxFuture<'static, Result<HotkeyStatus, BackendError>> {
        let status = self.state.clone().unwrap_or_default().hotkey_status();
        Box::pin(async move { Ok(status) })
    }
}

#[cfg(target_os = "linux")]
async fn discover_session() -> Discovery {
    use oo7::zbus::{connection::Builder, fdo::DBusProxy, zvariant::OwnedValue, Connection};

    async fn property<T: TryFrom<OwnedValue>>(
        connection: &Connection,
        owner: &str,
        path: &str,
        interface: &str,
        key: &str,
    ) -> Option<T> {
        connection
            .call_method(
                Some(owner),
                path,
                Some("org.freedesktop.DBus.Properties"),
                "Get",
                &(interface, key),
            )
            .await
            .ok()?
            .body()
            .deserialize::<OwnedValue>()
            .ok()?
            .try_into()
            .ok()
    }

    let mut probe = Discovery::default();
    let Ok(address) = std::env::var("DBUS_SESSION_BUS_ADDRESS") else {
        return probe;
    };
    // Never use autolaunch or an implicit fallback to a newly created login bus.
    let Ok(builder) = Builder::address(address.as_str()) else {
        return probe;
    };
    let Ok(connection) = builder.build().await else {
        return probe;
    };
    let Ok(bus) = DBusProxy::new(&connection).await else {
        return probe;
    };
    let bus = &bus;
    let owner =
        |name: &'static str| async move { bus.get_name_owner(name.try_into().ok()?).await.ok() };

    let atspi = owner("org.a11y.Bus");
    let portal = owner("org.freedesktop.portal.Desktop");
    let tray = owner("org.kde.StatusNotifierWatcher");
    let ibus = owner("org.freedesktop.IBus");
    let fcitx = owner(crate::fcitx5::DESTINATION);
    let (atspi, portal, tray, ibus, fcitx) = tokio::join!(atspi, portal, tray, ibus, fcitx);
    if let Some(owner) = atspi {
        probe.atspi_discoverable = Some(true);
        probe.atspi_enabled = property(
            &connection,
            owner.as_str(),
            "/org/a11y/bus",
            "org.a11y.Status",
            "IsEnabled",
        )
        .await;
    } else if let Ok(names) = bus.list_activatable_names().await {
        probe.atspi_discoverable = Some(names.iter().any(|name| name.as_str() == "org.a11y.Bus"));
    }
    let portal_path = "/org/freedesktop/portal/desktop";
    if let Some(owner) = portal {
        let (version, keyboard, remote_version) = tokio::join!(
            property::<u32>(
                &connection,
                owner.as_str(),
                portal_path,
                "org.freedesktop.portal.GlobalShortcuts",
                "version"
            ),
            property::<u32>(
                &connection,
                owner.as_str(),
                portal_path,
                "org.freedesktop.portal.RemoteDesktop",
                "AvailableDeviceTypes"
            ),
            property::<u32>(
                &connection,
                owner.as_str(),
                portal_path,
                "org.freedesktop.portal.RemoteDesktop",
                "version"
            ),
        );
        probe.shortcut_portal = Some(version.is_some_and(|version| version >= 1));
        probe.keyboard_portal = Some(
            remote_version.is_some_and(|version| version >= 2)
                && keyboard.is_some_and(|devices| devices & 1 != 0),
        );
    } else {
        probe.shortcut_portal = Some(false);
        probe.keyboard_portal = Some(false);
    }
    probe.tray_host = if let Some(owner) = tray {
        property(
            &connection,
            owner.as_str(),
            "/StatusNotifierWatcher",
            "org.kde.StatusNotifierWatcher",
            "IsStatusNotifierHostRegistered",
        )
        .await
    } else {
        Some(false)
    };
    probe.ibus_daemon = Some(ibus.is_some());
    let xml = if let Some(owner) = &fcitx {
        connection
            .call_method(
                Some(owner.as_str()),
                crate::fcitx5::OBJECT_PATH,
                Some("org.freedesktop.DBus.Introspectable"),
                "Introspect",
                &(),
            )
            .await
            .ok()
            .and_then(|reply| reply.body().deserialize::<String>().ok())
    } else {
        None
    };
    probe.plugin = crate::fcitx5::plugin_status(xml.as_deref(), fcitx.is_some());
    probe
}
#[cfg(target_os = "linux")]
async fn connect_wayland_probe() -> Option<wayland_client::Connection> {
    use std::{path::PathBuf, time::Duration};
    // Open an independent connection. WAYLAND_SOCKET belongs to the GUI.
    let display = PathBuf::from(std::env::var_os("WAYLAND_DISPLAY")?);
    let socket = if display.is_absolute() {
        display
    } else {
        PathBuf::from(std::env::var_os("XDG_RUNTIME_DIR")?).join(display)
    };
    let stream = tokio::time::timeout(
        Duration::from_millis(150),
        tokio::net::UnixStream::connect(socket),
    )
    .await
    .ok()?
    .ok()?;
    wayland_client::Connection::from_socket(stream.into_std().ok()?).ok()
}

#[cfg(target_os = "linux")]
fn probe_wayland_registry_protocols(
    connection: wayland_client::Connection,
) -> Option<(bool, bool)> {
    use std::os::fd::AsRawFd;
    use std::time::{Duration, Instant};
    use wayland_client::{
        protocol::{wl_callback, wl_registry},
        Connection, Dispatch, QueueHandle,
    };

    #[derive(Default)]
    struct State {
        ext_foreign_toplevel_list: bool,
        xdg_activation: bool,
        done: bool,
    }

    impl Dispatch<wl_registry::WlRegistry, ()> for State {
        fn event(
            state: &mut Self,
            _: &wl_registry::WlRegistry,
            event: wl_registry::Event,
            _: &(),
            _: &Connection,
            _: &QueueHandle<Self>,
        ) {
            if let wl_registry::Event::Global {
                interface, version, ..
            } = event
            {
                if interface == "ext_foreign_toplevel_list_v1" && version >= 1 {
                    state.ext_foreign_toplevel_list = true;
                } else if interface == "xdg_activation_v1" && version >= 1 {
                    state.xdg_activation = true;
                }
            }
        }
    }

    impl Dispatch<wl_callback::WlCallback, ()> for State {
        fn event(
            state: &mut Self,
            _: &wl_callback::WlCallback,
            _: wl_callback::Event,
            _: &(),
            _: &Connection,
            _: &QueueHandle<Self>,
        ) {
            state.done = true;
        }
    }

    let mut queue = connection.new_event_queue::<State>();
    let qh = queue.handle();
    let display = connection.display();
    let _registry = display.get_registry(&qh, ());
    display.sync(&qh, ());
    let mut state = State::default();
    let deadline = Instant::now() + Duration::from_millis(150);
    while !state.done {
        queue.dispatch_pending(&mut state).ok()?;
        if state.done {
            break;
        }
        connection.flush().ok()?;
        if Instant::now() >= deadline {
            return None;
        }
        if let Some(reader) = queue.prepare_read() {
            let mut fd = libc::pollfd {
                fd: reader.connection_fd().as_raw_fd(),
                events: libc::POLLIN,
                revents: 0,
            };
            let wait = deadline
                .saturating_duration_since(Instant::now())
                .as_millis()
                .min(150) as i32;
            if unsafe { libc::poll(&mut fd, 1, wait.max(1)) } <= 0 {
                return None;
            }
            reader.read().ok()?;
        }
    }
    Some((state.ext_foreign_toplevel_list, state.xdg_activation))
}

#[cfg(target_os = "linux")]
fn discover_microphones() -> Option<Vec<MicrophoneDevice>> {
    use cpal::traits::{DeviceTrait, HostTrait};
    use std::process::Command;
    use std::time::Duration;

    // Connecting to an idle systemd socket starts the corresponding service.
    // Only query transports whose server process is already running for this uid.
    let runtime = std::env::var_os("XDG_RUNTIME_DIR").map(std::path::PathBuf::from);
    let pipewire = std::env::var_os("PIPEWIRE_RUNTIME_DIR")
        .map(std::path::PathBuf::from)
        .or_else(|| runtime.clone())
        .map(|dir| dir.join("pipewire-0"));
    let pulse = runtime.map(|dir| dir.join("pulse/native"));
    let sockets = running_audio_servers(pipewire.as_deref(), pulse.as_deref());
    let pipewire = pipewire.filter(|_| sockets.0);
    let pulse = pulse.filter(|_| sockets.1);
    let run = |command: &mut Command| {
        crate::active_window::bounded_probe_output(
            command.env("LC_ALL", "C"),
            Duration::from_millis(350),
            4 * 1024 * 1024,
        )
        .filter(|output| output.status.success())
        .map(|output| output.stdout)
    };
    if let Some(socket) = &pipewire {
        if let Some(graph) = run(Command::new("pw-dump").arg("--remote").arg(socket))
            .and_then(|bytes| serde_json::from_slice::<Vec<Value>>(&bytes).ok())
        {
            let default = graph
                .iter()
                .find(|item| item["props"]["metadata.name"] == "default")
                .and_then(|item| item["metadata"].as_array())
                .and_then(|metadata| {
                    metadata
                        .iter()
                        .find(|entry| entry["key"] == "default.audio.source")
                })
                .and_then(|entry| entry["value"]["name"].as_str());
            let devices = pipewire_microphones(&graph, default);
            if !devices.is_empty() || pulse.is_none() {
                return Some(devices);
            }
        }
    }
    if let Some(socket) = &pulse {
        // An explicit unix server prevents libpulse's implicit autospawn.
        let mut server = std::ffi::OsString::from("unix:");
        server.push(socket);
        let mut pactl = Command::new("pactl");
        pactl
            .env("PULSE_SERVER", &server)
            .args(["--format=json", "list", "sources"]);
        if let Some(sources) =
            run(&mut pactl).and_then(|bytes| serde_json::from_slice::<Vec<Value>>(&bytes).ok())
        {
            let default = run(Command::new("pactl")
                .env("PULSE_SERVER", server)
                .arg("get-default-source"))
            .and_then(|bytes| String::from_utf8(bytes).ok());
            return Some(pulse_microphones(
                &sources,
                default.as_deref().map(str::trim),
            ));
        }
    }

    let Ok(hardware) = std::fs::read_to_string("/proc/asound/pcm") else {
        return if pipewire.is_some() || pulse.is_some() {
            None
        } else {
            Some(Vec::new())
        };
    };
    if !hardware.lines().any(|line| line.contains(": capture ")) {
        return if pipewire.is_some() || pulse.is_some() {
            None
        } else {
            Some(Vec::new())
        };
    }
    // Locked CPAL's ALSA Host::input_devices uses hint direction only. Avoid
    // default_input_config, which would open a PCM and can load audio plugins.
    let host = cpal::host_from_id(cpal::HostId::Alsa).ok()?;
    let default = host
        .default_input_device()
        .and_then(|device| device.id().ok());
    Some(
        host.input_devices()
            .ok()?
            .filter_map(|device| {
                let id = device.id().ok()?;
                // Only advertise physical ALSA PCM endpoints on this path.
                if !id.id().starts_with("hw:") && !id.id().starts_with("plughw:") {
                    return None;
                }
                Some(MicrophoneDevice {
                    is_default: default.as_ref() == Some(&id),
                    name: device.to_string(),
                    id: id.to_string(),
                })
            })
            .collect(),
    )
}

#[cfg(target_os = "linux")]
fn pulse_microphones(sources: &[Value], default: Option<&str>) -> Vec<MicrophoneDevice> {
    sources
        .iter()
        .filter_map(|item| {
            let id = item["name"].as_str()?;
            let monitor = item.get("monitor_source")?;
            // pactl emits either null or an empty sink name for real inputs
            // (Ubuntu 24.04 / PulseAudio 16). A missing role is ambiguous.
            if !monitor.is_null() && monitor.as_str() != Some("") {
                return None;
            }
            Some(MicrophoneDevice {
                id: format!("pulseaudio:{id}"),
                name: item["description"].as_str().unwrap_or(id).into(),
                is_default: default == Some(id),
            })
        })
        .collect()
}

#[cfg(target_os = "linux")]
fn running_audio_servers(
    pipewire: Option<&std::path::Path>,
    pulse: Option<&std::path::Path>,
) -> (bool, bool) {
    use std::os::unix::fs::MetadataExt;
    // A socket owned only by the service manager is eligible for activation.
    // Require the corresponding running daemon to hold the listener itself.
    let Ok(sockets) = std::fs::read_to_string("/proc/net/unix") else {
        return (false, false);
    };
    let listener = |path: Option<&std::path::Path>| {
        let path = path?.to_str()?;
        sockets.lines().skip(1).find_map(|line| {
            let fields: Vec<_> = line.split_whitespace().collect();
            (fields.get(7).copied() == Some(path) && fields[3] == "00010000")
                .then(|| format!("socket:[{}]", fields[6]))
        })
    };
    let pipewire = listener(pipewire);
    let pulse = listener(pulse);
    if pipewire.is_none() && pulse.is_none() {
        return (false, false);
    }

    let uid = unsafe { libc::geteuid() };
    let (mut have_pipewire, mut have_pulse) = (false, false);
    let Ok(processes) = std::fs::read_dir("/proc") else {
        return (false, false);
    };
    for process in processes.flatten() {
        if !process
            .file_name()
            .to_string_lossy()
            .bytes()
            .all(|byte| byte.is_ascii_digit())
            || !process
                .metadata()
                .is_ok_and(|metadata| metadata.uid() == uid)
        {
            continue;
        }
        let dir = process.path();
        let Ok(name) = std::fs::read_to_string(dir.join("comm")) else {
            continue;
        };
        let (active, listener) = match name.trim() {
            "pipewire" => (&mut have_pipewire, pipewire.as_deref()),
            "pipewire-pulse" | "pulseaudio" => (&mut have_pulse, pulse.as_deref()),
            _ => continue,
        };
        if let Some(listener) = listener {
            *active |= std::fs::read_dir(dir.join("fd")).is_ok_and(|mut fds| {
                fds.any(|entry| {
                    entry
                        .ok()
                        .and_then(|entry| std::fs::read_link(entry.path()).ok())
                        .is_some_and(|target| target == std::path::Path::new(listener))
                })
            });
        }
        if have_pipewire && have_pulse {
            break;
        }
    }
    (have_pipewire, have_pulse)
}

#[cfg(target_os = "linux")]
fn pipewire_microphones(graph: &[Value], default: Option<&str>) -> Vec<MicrophoneDevice> {
    graph
        .iter()
        .filter_map(|item| {
            let props = &item["info"]["props"];
            if item["type"] != "PipeWire:Interface:Node"
                || !matches!(
                    props["media.class"].as_str(),
                    Some(
                        "Audio/Source"
                            | "Audio/Source/Internal"
                            | "Audio/Duplex"
                            | "Audio/Duplex/Internal"
                    )
                )
            {
                return None;
            }
            let id = props["node.name"].as_str()?;
            Some(MicrophoneDevice {
                id: format!("pipewire:{id}"),
                name: props["node.description"].as_str().unwrap_or(id).into(),
                is_default: default == Some(id),
            })
        })
        .collect()
}

#[cfg(all(test, target_os = "linux"))]
mod tests {
    use super::*;

    #[test]
    fn pulse_device_inventory_excludes_playback_monitors() {
        let sources = [
            json!({"name":"alsa_output.test.monitor","monitor_source":"alsa_output.test","description":"Monitor"}),
            json!({"name":"unknown_source","description":"No role evidence"}),
            json!({"name":"alsa_input.test","monitor_source":null,"description":"USB Mic"}),
            json!({"name":"ol_fixture","monitor_source":"","description":"OpenLessFixture"}),
        ];
        let devices = pulse_microphones(&sources, Some("ol_fixture"));
        assert_eq!(devices.len(), 2);
        assert_eq!(devices[0].name, "USB Mic");
        assert!(!devices[0].is_default);
        assert_eq!(devices[1].id, "pulseaudio:ol_fixture");
        assert!(devices[1].is_default);
    }

    #[test]
    fn inventory_helpers_have_a_deadline_and_reap_hung_process_groups() {
        use std::{
            process::Command,
            time::{Duration, Instant},
        };
        for script in ["sleep 5", "(sleep 5) & exit 0", "yes x"] {
            let before = Instant::now();
            let mut command = Command::new("sh");
            command.args(["-c", script]);
            assert!(crate::active_window::bounded_probe_output(
                &mut command,
                Duration::from_millis(65),
                1024
            )
            .is_none());
            assert!(before.elapsed() < Duration::from_secs(2));
        }
    }

    #[test]
    fn pipewire_device_inventory_uses_node_roles() {
        let graph = [
            json!({"type":"PipeWire:Interface:Node","info":{"props":{"media.class":"Audio/Sink","node.name":"alsa_output.test","node.description":"Built-in Audio"}}}),
            json!({"type":"PipeWire:Interface:Node","info":{"props":{"media.class":"Stream/Input/Audio","node.name":"pipewire.stream","node.description":"Browser"}}}),
            json!({"type":"PipeWire:Interface:Node","info":{"props":{"media.class":"Audio/Source","node.name":"alsa_input.test","node.description":"Built-in Mic"}}}),
        ];
        let devices = pipewire_microphones(&graph, Some("alsa_input.test"));
        assert_eq!(devices.len(), 1);
        assert_eq!(devices[0].name, "Built-in Mic");
        assert!(devices[0].is_default);
    }
}
