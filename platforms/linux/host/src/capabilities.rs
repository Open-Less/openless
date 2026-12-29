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

impl LinuxDiscovery {
    pub fn plugin_generation(&self) -> u64 {
        self.0.read().unwrap().plugin_generation
    }

    pub fn plugin_hotkeys_ready(&self) -> Option<bool> {
        self.0
            .read()
            .unwrap()
            .plugin
            .get("hotkeysReady")
            .and_then(Value::as_bool)
    }

    pub fn set_hotkey_capturing(&self, capturing: bool, pre_capture: Option<HotkeyStatus>) {
        let mut current = self.0.write().unwrap();
        current.hotkeys.capturing = capturing;
        current.hotkeys.pre_capture = if capturing { pre_capture } else { None };
    }

    pub fn set_portal_restoring(&self, restoring: bool) {
        let mut current = self.0.write().unwrap();
        current.hotkeys.reported = true;
        current.hotkeys.portal_restoring = restoring;
    }

    pub fn set_portal_reauth_required(&self, required: bool) {
        let mut current = self.0.write().unwrap();
        current.hotkeys.reported = true;
        current.hotkeys.portal_reauth_required = required;
    }

    pub fn set_fcitx5_inactive(&self) {
        let mut current = self.0.write().unwrap();
        current.hotkeys.reported = true;
        current.hotkeys.fcitx5 = Fcitx5RuntimeState::Inactive;
    }

    pub fn set_fcitx5_starting(&self) {
        let mut current = self.0.write().unwrap();
        current.hotkeys.reported = true;
        current.hotkeys.fcitx5 = Fcitx5RuntimeState::Starting;
    }

    pub fn set_fcitx5_applied(&self, skipped_configured: Vec<String>) {
        let mut current = self.0.write().unwrap();
        current.hotkeys.reported = true;
        current.hotkeys.fcitx5 = Fcitx5RuntimeState::Applied { skipped_configured };
    }

    pub fn set_fcitx5_not_ready(
        &self,
        daemon_running: bool,
        loaded: bool,
        missing_members: Vec<String>,
    ) {
        let mut current = self.0.write().unwrap();
        current.hotkeys.reported = true;
        current.hotkeys.fcitx5 = Fcitx5RuntimeState::NotReady {
            daemon_running,
            loaded,
            missing_members,
        };
    }

    pub fn set_fcitx5_failed(&self, code: impl Into<String>, message: impl Into<String>) {
        let mut current = self.0.write().unwrap();
        current.hotkeys.reported = true;
        current.hotkeys.fcitx5 = Fcitx5RuntimeState::Failed {
            code: code.into(),
            message: message.into(),
        };
    }

    pub fn set_x11_inactive(&self) {
        let mut current = self.0.write().unwrap();
        current.hotkeys.reported = true;
        current.hotkeys.x11 = X11RuntimeState::Inactive;
    }

    #[cfg(target_os = "linux")]
    pub fn observe_x11(&self, listener: &crate::X11HotkeyListener) -> bool {
        let state = listener.registration();
        let mut current = self.0.write().unwrap();
        current.hotkeys.reported = true;
        current.hotkeys.x11 = match (state.registered_count, state.last_error) {
            (0, Some(error)) => X11RuntimeState::Failed {
                code: error.code,
                message: error.message,
                registration_error: !state.disconnected,
            },
            (0, None) => X11RuntimeState::Inactive,
            (_, Some(error)) => X11RuntimeState::Partial {
                code: error.code,
                message: error.message,
                dictation_registered: state.dictation_registered,
            },
            (_, None) => X11RuntimeState::Active,
        };
        !state.disconnected
    }

    pub fn set_x11_failed(
        &self,
        code: impl Into<String>,
        message: impl Into<String>,
        registration_error: bool,
    ) {
        let mut current = self.0.write().unwrap();
        current.hotkeys.reported = true;
        current.hotkeys.x11 = X11RuntimeState::Failed {
            code: code.into(),
            message: message.into(),
            registration_error,
        };
    }
}

#[derive(Clone, Debug, Default, PartialEq, Eq)]
enum Fcitx5RuntimeState {
    #[default]
    Inactive,
    Starting,
    Applied {
        skipped_configured: Vec<String>,
    },
    NotReady {
        daemon_running: bool,
        loaded: bool,
        missing_members: Vec<String>,
    },
    Failed {
        code: String,
        message: String,
    },
}

#[derive(Clone, Debug, Default, PartialEq, Eq)]
enum X11RuntimeState {
    #[default]
    Inactive,
    Active,
    Partial {
        dictation_registered: bool,
        code: String,
        message: String,
    },
    Failed {
        code: String,
        message: String,
        registration_error: bool,
    },
}

#[derive(Clone, Debug, Default, PartialEq, Eq)]
struct HotkeyRuntimeState {
    reported: bool,
    capturing: bool,
    pre_capture: Option<HotkeyStatus>,
    portal_restoring: bool,
    portal_reauth_required: bool,
    fcitx5: Fcitx5RuntimeState,
    x11: X11RuntimeState,
}

#[derive(Clone, Default)]
struct Discovery {
    plugin: Value,
    plugin_generation: u64,
    atspi_discoverable: Option<bool>,
    atspi_enabled: Option<bool>,
    shortcut_portal: Option<bool>,
    keyboard_portal: Option<bool>,
    tray_host: Option<bool>,
    ibus_daemon: Option<bool>,
    toplevel: Option<bool>,
    activation: Option<bool>,
    microphones: Vec<MicrophoneDevice>,
    hotkeys: HotkeyRuntimeState,
}

#[derive(Clone, Default)]
pub struct LinuxPlatformState {
    pub headless: bool,
    #[cfg(target_os = "linux")]
    pub text_access: Option<Arc<crate::TextAccess>>,
    #[cfg(target_os = "linux")]
    pub global_shortcuts: Option<Arc<crate::GlobalShortcuts>>,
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
        let probe = self.discovery.0.read().unwrap().clone();
        let session = self.session();
        let resolved = resolve_hotkeys(session, &probe.plugin, &self.shortcuts(), &probe.hotkeys);
        self.capabilities_for(&probe, session, &resolved)
    }

    fn capabilities_for(
        &self,
        probe: &Discovery,
        session: LinuxDesktopSession,
        resolved: &ResolvedHotkeys,
    ) -> PlatformCapabilities {
        let desktop = session != LinuxDesktopSession::Headless;
        let mut caps = LinuxCapabilitySnapshot::baseline(session, false, false).capabilities;
        caps.supports_desktop_hotkey = desktop && resolved.desktop_hotkey_ready;
        caps.supports_ime_input =
            desktop && (probe.plugin["insertionReady"] == true || self.ibus()["selected"] == true);
        caps.supports_tray =
            desktop && (self.flag(&self.tray_active) || probe.tray_host == Some(true));
        caps
    }

    pub fn x11_hotkeys_active(&self) -> bool {
        self.resolved_hotkeys().x11_active
    }

    fn resolved_hotkeys(&self) -> ResolvedHotkeys {
        let portal = self.shortcuts();
        let probe = self.discovery.0.read().unwrap();
        resolve_hotkeys(self.session(), &probe.plugin, &portal, &probe.hotkeys)
    }

    /// Project both CLI views from the same listener and portal state.
    pub fn capabilities_with_hotkeys(&self) -> (PlatformCapabilities, Value) {
        let session = self.session();
        let probe = self.discovery.0.read().unwrap().clone();
        let portal = self.shortcuts();
        let resolved = resolve_hotkeys(session, &probe.plugin, &portal, &probe.hotkeys);
        (
            self.capabilities_for(&probe, session, &resolved),
            hotkey_diagnostics_value(&resolved, &probe.hotkeys, &portal),
        )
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
                probe.hotkeys = std::mem::take(&mut current.hotkeys);
                probe.plugin_generation = current.plugin_generation.wrapping_add(1);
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
        let session = self.session();
        let desktop = session != LinuxDesktopSession::Headless;
        let probe = self.discovery.0.read().unwrap().clone();
        let text = self.text();
        let portal = self.shortcuts();
        let remote = self.remote_desktop();
        let ibus = self.ibus();
        let permissions = self.permissions();
        let resolved = resolve_hotkeys(session, &probe.plugin, &portal, &probe.hotkeys);
        let hotkeys = hotkey_diagnostics_value(&resolved, &probe.hotkeys, &portal);
        let shown = |value| if desktop { value } else { Some(false) };
        let flatpak = crate::sandbox_secret::sandboxed();
        #[cfg(target_os = "linux")]
        let secret = flatpak && crate::sandbox_secret::ready();
        #[cfg(not(target_os = "linux"))]
        let secret = false;
        let microphone_present = (!probe.microphones.is_empty()).then_some(true);
        json!({
            "session": session.as_str(),
            "desktop": crate::permissions::desktop_environment(),
            "permissions": permissions,
            "hotkeys": hotkeys,
            "fcitx5": feature(shown(probe.plugin["daemonRunning"].as_bool()), None, desktop && probe.plugin["insertionReady"] == true),
            "atspi": feature(shown(probe.atspi_discoverable), probe.atspi_enabled, desktop && text["enabled"] == true && text["targetAvailable"] == true),
            "globalShortcuts": feature(shown(probe.shortcut_portal), portal["enabled"].as_bool(), desktop && resolved.portal_active),
            "remoteDesktopKeyboard": feature(shown(probe.keyboard_portal), remote["enabled"].as_bool(), desktop && remote["enabled"] == true && text["targetAvailable"] == true),
            "ibusEngine": feature(shown(if ibus["registered"] == true { Some(true) } else { probe.ibus_daemon }), None, desktop && ibus["selected"] == true),
            "extForeignToplevelList": feature(shown(probe.toplevel), None, desktop && probe.toplevel == Some(true)),
            "xdgActivation": feature(shown(probe.activation), None, desktop && probe.activation == Some(true)),
            "sandboxSecrets": feature(Some(flatpak), Some(secret), secret),
            "microphone": feature(microphone_present, None, microphone_present == Some(true)),
            "statusNotifierTray": feature(shown(probe.tray_host), None, self.flag(&self.tray_active) || (desktop && probe.tray_host == Some(true))),
            "x11Hotkeys": feature(Some(session == LinuxDesktopSession::X11), None, resolved.x11_active),
            "unknownMeansNotProbed": true
        })
    }

    pub fn hotkey_status(&self) -> HotkeyStatus {
        self.resolved_hotkeys().status
    }
}

struct ResolvedHotkeys {
    status: HotkeyStatus,
    desktop_hotkey_ready: bool,
    fcitx5_active: bool,
    fcitx5_partial: bool,
    x11_active: bool,
    x11_partial: bool,
    portal_active: bool,
    portal_partial: bool,
}

fn status(adapter: HotkeyAdapterKind, state: HotkeyStatusState) -> HotkeyStatus {
    HotkeyStatus {
        adapter,
        state,
        message: None,
        last_error: None,
    }
}

fn issue(
    adapter: HotkeyAdapterKind,
    state: HotkeyStatusState,
    code: &str,
    reason: impl Into<String>,
) -> HotkeyStatus {
    let message = reason.into();
    HotkeyStatus {
        adapter,
        state,
        message: Some(message.clone()),
        last_error: Some(HotkeyInstallError {
            code: code.into(),
            message,
        }),
    }
}

fn registration(adapter: HotkeyAdapterKind, missing: &[&str]) -> HotkeyStatus {
    if missing.is_empty() {
        status(adapter, HotkeyStatusState::Installed)
    } else {
        issue(
            adapter,
            HotkeyStatusState::Installed,
            "registration_failed",
            format!("Unavailable shortcuts: {}", missing.join(", ")),
        )
    }
}

fn resolve_hotkeys(
    session: LinuxDesktopSession,
    plugin: &Value,
    portal: &Value,
    runtime: &HotkeyRuntimeState,
) -> ResolvedHotkeys {
    use HotkeyAdapterKind::{Fcitx5, Unavailable, XdgGlobalShortcuts as Portal, X11};
    use HotkeyStatusState::{Failed, Installed, Starting};

    let inactive = |status, desktop_hotkey_ready| ResolvedHotkeys {
        status,
        desktop_hotkey_ready,
        fcitx5_active: false,
        fcitx5_partial: false,
        x11_active: false,
        x11_partial: false,
        portal_active: false,
        portal_partial: false,
    };
    if session == LinuxDesktopSession::Headless {
        return inactive(status(Unavailable, Failed), false);
    }
    if runtime.capturing {
        let before = runtime.pre_capture.as_ref();
        return inactive(
            status(before.map_or(Unavailable, |s| s.adapter), Starting),
            before.is_some_and(|s| s.state == Installed),
        );
    }
    let portal_active = portal["enabled"] == true;
    let owns = |id: &str| {
        portal_active
            && portal["shortcuts"]
                .as_array()
                .is_some_and(|items| items.iter().any(|item| item["id"] == id))
    };
    let missing = portal["missingShortcuts"]
        .as_array()
        .into_iter()
        .flatten()
        .filter_map(Value::as_str)
        .collect::<Vec<_>>();
    let portal_partial = portal_active && (portal["partial"] == true || !missing.is_empty());
    let fcitx5_active = matches!(runtime.fcitx5, Fcitx5RuntimeState::Applied { .. });
    let skipped = match &runtime.fcitx5 {
        Fcitx5RuntimeState::Applied { skipped_configured } => skipped_configured.as_slice(),
        _ => &[],
    };
    let x11_active = matches!(
        runtime.x11,
        X11RuntimeState::Active | X11RuntimeState::Partial { .. }
    );
    let x11_partial = matches!(runtime.x11, X11RuntimeState::Partial { .. });

    // Follow event ownership. A portal that only granted a secondary
    // shortcut cannot displace the active dictation listener.
    let status = if owns("dictation") || fcitx5_active {
        let adapter = if owns("dictation") { Portal } else { Fcitx5 };
        let uncovered = if fcitx5_active {
            skipped
                .iter()
                .map(String::as_str)
                .filter(|id| !owns(id))
                .collect::<Vec<_>>()
        } else {
            missing
        };
        registration(adapter, &uncovered)
    } else if x11_active {
        match &runtime.x11 {
            X11RuntimeState::Partial {
                message,
                dictation_registered,
                ..
            } => {
                let state = if *dictation_registered {
                    Installed
                } else {
                    Failed
                };
                issue(X11, state, "registration_failed", message.clone())
            }
            _ => status(X11, Installed),
        }
    } else if portal_active {
        issue(
            Portal,
            Failed,
            "registration_failed",
            "The desktop has not authorized the dictation shortcut",
        )
    } else if portal["authorizing"] == true || runtime.portal_restoring {
        status(Portal, Starting)
    } else if matches!(runtime.fcitx5, Fcitx5RuntimeState::Starting)
        || (!runtime.reported && plugin["hotkeysReady"] == true)
    {
        status(Fcitx5, Starting)
    } else if let X11RuntimeState::Failed {
        code,
        message,
        registration_error,
    } = &runtime.x11
    {
        issue(
            X11,
            Failed,
            if *registration_error {
                "registration_failed"
            } else {
                code
            },
            message.clone(),
        )
    } else if let Some(message) = portal_failure_message(portal, runtime) {
        issue(Portal, Failed, "portal_global_shortcuts", message)
    } else {
        match &runtime.fcitx5 {
            Fcitx5RuntimeState::Failed { code, message } => {
                issue(Fcitx5, Failed, code, message.clone())
            }
            Fcitx5RuntimeState::NotReady {
                daemon_running: true,
                loaded,
                missing_members,
            } => {
                let reason = if !loaded {
                    "Fcitx5 is running, but the OpenLess addon is not loaded".into()
                } else {
                    format!(
                        "Fcitx5 addon missing required interface: {}",
                        missing_members.join(", ")
                    )
                };
                issue(Fcitx5, Failed, "fcitx5_not_ready", reason)
            }
            _ => status(Unavailable, Failed),
        }
    };
    ResolvedHotkeys {
        desktop_hotkey_ready: status.state == Installed,
        status,
        fcitx5_active,
        fcitx5_partial: !skipped.is_empty(),
        x11_active,
        x11_partial,
        portal_active,
        portal_partial,
    }
}

fn portal_failure_message(portal: &Value, runtime: &HotkeyRuntimeState) -> Option<String> {
    if let Some(error) = portal["error"].as_str().filter(|s| !s.is_empty()) {
        return Some(error.to_owned());
    }
    if portal["reauthorizationRequired"] == true || runtime.portal_reauth_required {
        return Some("Shortcut settings changed; authorize desktop shortcuts again".into());
    }
    None
}

fn hotkey_diagnostics_value(
    resolved: &ResolvedHotkeys,
    runtime: &HotkeyRuntimeState,
    portal: &Value,
) -> Value {
    let (fcitx_skipped, fcitx_error) = match &runtime.fcitx5 {
        Fcitx5RuntimeState::Applied { skipped_configured } => {
            (json!(skipped_configured), Value::Null)
        }
        Fcitx5RuntimeState::NotReady {
            daemon_running,
            loaded,
            missing_members,
        } => (
            json!([]),
            json!({
                "code": "fcitx5_not_ready",
                "daemonRunning": daemon_running,
                "loaded": loaded,
                "missingMembers": missing_members,
            }),
        ),
        Fcitx5RuntimeState::Failed { code, message } => {
            (json!([]), json!({ "code": code, "message": message }))
        }
        _ => (json!([]), Value::Null),
    };
    let (x11_error_code, x11_error) = match &runtime.x11 {
        X11RuntimeState::Partial { code, message, .. }
        | X11RuntimeState::Failed { code, message, .. } => (json!(code), json!(message)),
        _ => (Value::Null, Value::Null),
    };
    json!({
        "effective": resolved.status,
        "capturing": runtime.capturing,
        "fcitx5": {
            "active": resolved.fcitx5_active,
            "partial": resolved.fcitx5_partial,
            "skippedConfigured": fcitx_skipped,
            "error": fcitx_error,
        },
        "x11": {
            "active": resolved.x11_active,
            "partial": resolved.x11_partial,
            "errorCode": x11_error_code,
            "error": x11_error,
        },
        "globalShortcuts": {
            "active": resolved.portal_active,
            "partial": resolved.portal_partial,
            "restoring": runtime.portal_restoring,
            "reauthorizationRequired": portal["reauthorizationRequired"] == true || runtime.portal_reauth_required,
            "missingShortcuts": portal.get("missingShortcuts").cloned().unwrap_or_else(|| json!([])),
            "error": portal.get("error").cloned().unwrap_or(Value::Null),
        }
    })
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

    #[cfg(target_os = "linux")]
    fn microphone_preview(
        &self,
        device: Option<String>,
    ) -> Option<openless_core::MicrophoneLevelReader> {
        use openless_desktop_audio::{input::InputError, preview::InputPreview};
        if self.state.as_ref()?.headless {
            return None;
        }
        let mut preview = InputPreview::start(move |session| {
            // A native Linux desktop has no permission switch. Only the audio
            // server can admit passive capture. Never probe a sandbox (Unknown).
            if !matches!(
                crate::permissions::microphone_permission(),
                PermissionState::Granted | PermissionState::Unsupported
            ) {
                return Err(InputError::PermissionDenied);
            }
            if session.cancelled() || crate::session_lifecycle::capture_blocked() {
                return Err(InputError::Cancelled);
            }
            let source = session.clone();
            let monitor = crate::MicrophoneMonitor::start_cancellable(
                device.clone(),
                move |rms| source.publish(rms),
                || session.cancelled(),
            )
            .map_err(|error| InputError::EngineFailed(error.message))?;
            session.listen(|| monitor.renew())
        })
        .ok()?;
        Some(Box::new(move || {
            preview.read().map_err(|error| {
                BackendError::new(openless_core::BackendErrorCode::Platform, error.to_string())
            })
        }))
    }

    fn permission_snapshot(&self) -> BoxFuture<'static, Result<PermissionSnapshot, BackendError>> {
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

// During capture, enumerate only the selected CPAL host. The settings inventory
// remains passive and never opens a device to probe its configuration.
#[cfg(target_os = "linux")]
pub(super) fn enumerate_microphones_on_host(
    host: &cpal::Host,
) -> Result<Vec<MicrophoneDevice>, BackendError> {
    use cpal::traits::{DeviceTrait, HostTrait};
    let default_name = host.default_input_device().map(|device| device.to_string());
    // PipeWire reports a moving alias as the default. Resolve it once so an
    // excluded room cannot re-enter the mix under a second, generic name.
    let default_name = match default_name.as_deref() {
        Some("default_input") => discover_microphones()
            .and_then(|devices| devices.into_iter().find(|device| device.is_default))
            .map(|device| device.name),
        _ => default_name,
    };
    let devices = host.input_devices().map_err(|error| {
        crate::audio::classify_audio_error("enumerate Linux microphones", error)
    })?;
    let mut microphones = Vec::new();
    let mut seen = std::collections::HashSet::new();
    for (index, device) in devices.enumerate() {
        let name = device.to_string();
        if !selectable_microphone(&name)
            || crate::audio::is_playback_monitor(&device)
            || !seen.insert(name.clone())
        {
            continue;
        }
        microphones.push(MicrophoneDevice {
            id: device
                .id()
                .map(|id| id.to_string())
                .unwrap_or_else(|_| format!("cpal:{index}:{name}")),
            is_default: default_name.as_deref() == Some(name.as_str()),
            name,
        });
    }
    Ok(microphones)
}

#[cfg(target_os = "linux")]
fn selectable_microphone(name: &str) -> bool {
    let name = name.trim().to_ascii_lowercase();
    !matches!(
        name.as_str(),
        "" | "unknown" | "default_input" | "default_sink"
    ) && !name.starts_with("sink-")
        && !name.starts_with("sink_")
        && !name.ends_with(".monitor")
}

#[cfg(all(test, target_os = "linux"))]
#[test]
fn smart_microphone_skips_default_aliases_and_output_nodes() {
    for name in [
        "",
        "Unknown",
        "default_input",
        "default_sink",
        "sink-1",
        "sink_1",
        "USB.monitor",
    ] {
        assert!(!selectable_microphone(name), "{name}");
    }
    assert!(selectable_microphone("Office USB"));
}

#[cfg(target_os = "linux")]
fn discover_microphones() -> Option<Vec<MicrophoneDevice>> {
    use cpal::traits::{DeviceTrait, HostTrait};
    use std::process::Command;
    use std::time::Duration;

    let servers = openless_linux_native::audio_server::discover();
    let (pipewire, pulse) = (servers.pipewire, servers.pulse);
    let run = |command: &mut Command| {
        openless_linux_native::process::bounded_probe_output(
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

#[cfg(test)]
mod hotkey_status_tests {
    use super::*;

    fn portal_disabled() -> Value {
        json!({
            "enabled": false,
            "authorizing": false,
            "reauthorizationRequired": false,
            "partial": false,
            "shortcuts": [],
            "missingShortcuts": [],
            "error": Value::Null,
        })
    }

    #[test]
    fn headless_never_claims_installed_or_desktop_hotkey_capability() {
        let runtime = HotkeyRuntimeState {
            reported: true,
            fcitx5: Fcitx5RuntimeState::Applied {
                skipped_configured: Vec::new(),
            },
            ..Default::default()
        };
        let resolved = resolve_hotkeys(
            LinuxDesktopSession::Headless,
            &json!({"hotkeysReady": true}),
            &portal_disabled(),
            &runtime,
        );
        assert_eq!(resolved.status.adapter, HotkeyAdapterKind::Unavailable);
        assert_eq!(resolved.status.state, HotkeyStatusState::Failed);
        assert!(!resolved.desktop_hotkey_ready);
        assert!(!resolved.x11_active);
        assert!(!resolved.fcitx5_active);
    }

    #[test]
    fn fcitx5_distinguishes_unreported_starting_full_partial_and_failed() {
        let plugin_ready = json!({"daemonRunning": true, "loaded": true, "hotkeysReady": true});

        // Introspection alone before runtime registers must not claim Installed.
        let starting = resolve_hotkeys(
            LinuxDesktopSession::X11,
            &plugin_ready,
            &portal_disabled(),
            &HotkeyRuntimeState::default(),
        );
        assert_eq!(starting.status.adapter, HotkeyAdapterKind::Fcitx5);
        assert_eq!(starting.status.state, HotkeyStatusState::Starting);
        assert!(!starting.desktop_hotkey_ready);

        // Full applied with stale portal error must NOT leak portal error.
        let stale_portal = json!({
            "enabled": false,
            "authorizing": false,
            "reauthorizationRequired": true,
            "error": "No previously authorized shortcuts were returned",
        });
        let full = resolve_hotkeys(
            LinuxDesktopSession::Wayland,
            &plugin_ready,
            &stale_portal,
            &HotkeyRuntimeState {
                reported: true,
                fcitx5: Fcitx5RuntimeState::Applied {
                    skipped_configured: Vec::new(),
                },
                ..Default::default()
            },
        );
        assert_eq!(full.status.adapter, HotkeyAdapterKind::Fcitx5);
        assert_eq!(full.status.state, HotkeyStatusState::Installed);
        assert_eq!(full.status.last_error, None);
        assert!(full.desktop_hotkey_ready);
        assert!(full.fcitx5_active);
        assert!(!full.fcitx5_partial);

        // Partial applied reports Installed + registration_failed.
        let partial = resolve_hotkeys(
            LinuxDesktopSession::X11,
            &plugin_ready,
            &portal_disabled(),
            &HotkeyRuntimeState {
                reported: true,
                fcitx5: Fcitx5RuntimeState::Applied {
                    skipped_configured: vec!["quick_note".into()],
                },
                ..Default::default()
            },
        );
        assert_eq!(partial.status.adapter, HotkeyAdapterKind::Fcitx5);
        assert_eq!(partial.status.state, HotkeyStatusState::Installed);
        assert_eq!(
            partial.status.last_error.as_ref().map(|e| e.code.as_str()),
            Some("registration_failed")
        );
        assert!(partial.fcitx5_partial);

        // Listener failure must NOT claim Installed even if D-Bus XML says hotkeysReady.
        let failed = resolve_hotkeys(
            LinuxDesktopSession::Wayland,
            &plugin_ready,
            &portal_disabled(),
            &HotkeyRuntimeState {
                reported: true,
                fcitx5: Fcitx5RuntimeState::Failed {
                    code: "fcitx5_listener_lost".into(),
                    message: "session bus disconnected".into(),
                },
                ..Default::default()
            },
        );
        assert_eq!(failed.status.adapter, HotkeyAdapterKind::Fcitx5);
        assert_eq!(failed.status.state, HotkeyStatusState::Failed);
        assert!(!failed.desktop_hotkey_ready);
        assert_eq!(
            failed.status.last_error.as_ref().map(|e| e.code.as_str()),
            Some("fcitx5_listener_lost")
        );
    }

    #[test]
    fn x11_distinguishes_active_partial_conflict_and_disconnected_without_fake_unavailable() {
        let active = resolve_hotkeys(
            LinuxDesktopSession::X11,
            &Value::Null,
            &portal_disabled(),
            &HotkeyRuntimeState {
                reported: true,
                x11: X11RuntimeState::Active,
                ..Default::default()
            },
        );
        assert_eq!(active.status.adapter, HotkeyAdapterKind::X11);
        assert_eq!(active.status.state, HotkeyStatusState::Installed);
        assert_eq!(active.status.last_error, None);
        assert!(active.desktop_hotkey_ready);
        assert!(active.x11_active);

        let partial = resolve_hotkeys(
            LinuxDesktopSession::X11,
            &Value::Null,
            &portal_disabled(),
            &HotkeyRuntimeState {
                reported: true,
                x11: X11RuntimeState::Partial {
                    dictation_registered: true,
                    code: "x11_grab_conflict".into(),
                    message:
                        "X11 shortcut already grabbed by another application: qa (Ctrl+Shift+;)"
                            .into(),
                },
                ..Default::default()
            },
        );
        assert_eq!(partial.status.adapter, HotkeyAdapterKind::X11);
        assert_eq!(partial.status.state, HotkeyStatusState::Installed);
        assert_eq!(
            partial.status.last_error.as_ref().map(|e| e.code.as_str()),
            Some("registration_failed")
        );
        assert!(partial.x11_active);
        assert!(partial.x11_partial);

        let conflict = resolve_hotkeys(
            LinuxDesktopSession::X11,
            &Value::Null,
            &portal_disabled(),
            &HotkeyRuntimeState {
                reported: true,
                x11: X11RuntimeState::Failed {
                    code: "x11_grab_conflict".into(),
                    message: "X11 shortcut already grabbed by another application: dictation (Ctrl+Alt+Space)".into(),
                    registration_error: true,
                },
                ..Default::default()
            },
        );
        assert_eq!(conflict.status.adapter, HotkeyAdapterKind::X11);
        assert_eq!(conflict.status.state, HotkeyStatusState::Failed);
        assert!(!conflict.desktop_hotkey_ready);
        assert!(!conflict.x11_active);
        assert_eq!(
            conflict.status.last_error.as_ref().map(|e| e.code.as_str()),
            Some("registration_failed")
        );

        let disconnected = resolve_hotkeys(
            LinuxDesktopSession::X11,
            &Value::Null,
            &portal_disabled(),
            &HotkeyRuntimeState {
                reported: true,
                x11: X11RuntimeState::Failed {
                    code: "x11_disconnected".into(),
                    message: "X11 hotkey connection disconnected".into(),
                    registration_error: false,
                },
                ..Default::default()
            },
        );
        assert_eq!(disconnected.status.adapter, HotkeyAdapterKind::X11);
        assert_eq!(disconnected.status.state, HotkeyStatusState::Failed);
        assert_eq!(
            disconnected
                .status
                .last_error
                .as_ref()
                .map(|e| e.code.as_str()),
            Some("x11_disconnected")
        );
    }

    #[test]
    fn portal_distinguishes_full_partial_dictation_missing_hybrid_and_restoring() {
        let partial_dictation = json!({
            "enabled": true,
            "authorizing": false,
            "reauthorizationRequired": false,
            "partial": true,
            "shortcuts": [{"id": "dictation", "trigger": "Ctrl+Alt+Space"}],
            "missingShortcuts": ["qa", "open_app"],
            "error": Value::Null,
        });
        let portal_only = resolve_hotkeys(
            LinuxDesktopSession::Wayland,
            &Value::Null,
            &partial_dictation,
            &HotkeyRuntimeState {
                reported: true,
                ..Default::default()
            },
        );
        assert_eq!(
            portal_only.status.adapter,
            HotkeyAdapterKind::XdgGlobalShortcuts
        );
        assert_eq!(portal_only.status.state, HotkeyStatusState::Installed);
        assert_eq!(
            portal_only
                .status
                .last_error
                .as_ref()
                .map(|e| e.code.as_str()),
            Some("registration_failed")
        );
        assert!(portal_only.portal_partial);

        // When Fcitx5 is also active and covers remaining actions, hybrid is healthy.
        let hybrid = resolve_hotkeys(
            LinuxDesktopSession::Wayland,
            &Value::Null,
            &partial_dictation,
            &HotkeyRuntimeState {
                reported: true,
                fcitx5: Fcitx5RuntimeState::Applied {
                    skipped_configured: Vec::new(),
                },
                ..Default::default()
            },
        );
        assert_eq!(hybrid.status.adapter, HotkeyAdapterKind::XdgGlobalShortcuts);
        assert_eq!(hybrid.status.state, HotkeyStatusState::Installed);
        assert_eq!(hybrid.status.last_error, None);

        // Portal bound only a secondary shortcut without dictation and without Fcitx5 -> Failed.
        let missing_dictation = json!({
            "enabled": true,
            "authorizing": false,
            "reauthorizationRequired": false,
            "partial": true,
            "shortcuts": [{"id": "qa", "trigger": "Ctrl+Shift+;"}],
            "missingShortcuts": ["dictation"],
            "error": Value::Null,
        });
        let no_dictation = resolve_hotkeys(
            LinuxDesktopSession::Wayland,
            &Value::Null,
            &missing_dictation,
            &HotkeyRuntimeState {
                reported: true,
                ..Default::default()
            },
        );
        assert_eq!(
            no_dictation.status.adapter,
            HotkeyAdapterKind::XdgGlobalShortcuts
        );
        assert_eq!(no_dictation.status.state, HotkeyStatusState::Failed);
        assert!(!no_dictation.desktop_hotkey_ready);

        // Passive startup/capture restore reports Starting instead of Failed.
        let restoring = resolve_hotkeys(
            LinuxDesktopSession::Wayland,
            &Value::Null,
            &portal_disabled(),
            &HotkeyRuntimeState {
                reported: true,
                portal_restoring: true,
                ..Default::default()
            },
        );
        assert_eq!(
            restoring.status.adapter,
            HotkeyAdapterKind::XdgGlobalShortcuts
        );
        assert_eq!(restoring.status.state, HotkeyStatusState::Starting);
        assert_eq!(restoring.status.last_error, None);
    }

    #[test]
    fn capturing_preserves_pre_capture_readiness_without_flashing_failure() {
        let discovery = LinuxDiscovery::default();
        discovery.0.write().unwrap().hotkeys.x11 = X11RuntimeState::Active;
        let pre = HotkeyStatus {
            adapter: HotkeyAdapterKind::X11,
            state: HotkeyStatusState::Installed,
            message: Some("X11 global shortcuts are active".into()),
            last_error: None,
        };
        discovery.set_hotkey_capturing(true, Some(pre));
        discovery.set_x11_inactive();
        let runtime = discovery.0.read().unwrap().hotkeys.clone();
        let paused = resolve_hotkeys(
            LinuxDesktopSession::X11,
            &Value::Null,
            &portal_disabled(),
            &runtime,
        );
        assert_eq!(paused.status.adapter, HotkeyAdapterKind::X11);
        assert_eq!(paused.status.state, HotkeyStatusState::Starting);
        assert_eq!(paused.status.last_error, None);
        assert!(paused.desktop_hotkey_ready);
    }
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
            assert!(openless_linux_native::process::bounded_probe_output(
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
