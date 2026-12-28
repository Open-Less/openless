use futures_util::future::BoxFuture;
use openless_core::domains::{MicrophoneDevice, PlatformApi};
use openless_core::shared_types::{HotkeyAdapterKind, HotkeyStatusState};
use openless_core::{
    BackendError, BackendErrorCode, HotkeyStatus, PermissionSnapshot, PermissionState,
    PlatformCapabilities,
};

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum LinuxDesktopSession {
    X11,
    Wayland,
    Headless,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct LinuxCapabilitySnapshot {
    pub session: LinuxDesktopSession,
    pub fcitx5_ready: bool,
    pub capabilities: PlatformCapabilities,
    pub permissions: PermissionSnapshot,
}

impl LinuxCapabilitySnapshot {
    pub fn from_environment(
        wayland_display: Option<&str>,
        x11_display: Option<&str>,
        fcitx5_ready: bool,
        tray_available: bool,
    ) -> Self {
        let session = if wayland_display.is_some_and(|value| !value.trim().is_empty()) {
            LinuxDesktopSession::Wayland
        } else if x11_display.is_some_and(|value| !value.trim().is_empty()) {
            LinuxDesktopSession::X11
        } else {
            LinuxDesktopSession::Headless
        };
        let desktop = session != LinuxDesktopSession::Headless;
        Self {
            session,
            fcitx5_ready,
            capabilities: PlatformCapabilities {
                platform: "linux".into(),
                supports_desktop_hotkey: desktop && fcitx5_ready,
                supports_tray: desktop && tray_available,
                supports_overlay: crate::floating_window::floating_backend(
                    wayland_display,
                    x11_display,
                    // Capability snapshots are pure functions of their
                    // arguments (no live compositor probe). Session type
                    // alone decides: any desktop session (Wayland via
                    // layer-shell or the xdg-toplevel GNOME fallback, or
                    // native X11) can show the native floating window;
                    // the exact backend is resolved at window-creation
                    // time by `floating_backend_for_environment`.
                    None,
                )
                .supports_overlay(),
                supports_ime_input: desktop && fcitx5_ready,
                supports_local_asr: crate::local_asr::AVAILABLE,
                supports_local_qwen3_mlx: false,
                supports_in_app_dictation: false,
                supports_auto_update: false,
                supports_voice_edit: desktop,
            },
            permissions: PermissionSnapshot {
                microphone: if desktop {
                    PermissionState::Unknown
                } else {
                    PermissionState::Unsupported
                },
                accessibility: PermissionState::Unsupported,
            },
        }
    }

    pub fn detect(tray_available: bool) -> Self {
        let wayland = std::env::var("WAYLAND_DISPLAY").ok();
        let x11 = std::env::var("DISPLAY").ok();
        let plugin = crate::plugin_diagnostics();
        let mut snapshot = Self::from_environment(
            wayland.as_deref(),
            x11.as_deref(),
            plugin["loaded"] == true,
            tray_available,
        );
        snapshot.capabilities.supports_ime_input &= plugin["insertionReady"] == true;
        // Desktop-hotkey support follows the same `loaded` gate as the
        // runtime hotkey manager (see runtime/hotkeys.rs). The stricter
        // `hotkeysReady` introspection summary stays a plugin diagnostic;
        // gating capability on it reported "no hotkeys" for a loaded addon
        // whose registration path tolerates older interfaces.
        snapshot
    }
}

#[derive(Debug, Clone, Default)]
pub struct LinuxPlatformApi {
    capabilities: PlatformCapabilities,
}

impl LinuxPlatformApi {
    pub fn new(capabilities: PlatformCapabilities) -> Self {
        Self { capabilities }
    }
}

// Desktop Linux has no separate TCC-style grant. Probe the same filtered
// capture sources as the picker; opening the stream remains authoritative.
fn microphone_state(devices: &[MicrophoneDevice]) -> PermissionState {
    if devices.is_empty() {
        PermissionState::NoDevice
    } else {
        PermissionState::Granted
    }
}

impl PlatformApi for LinuxPlatformApi {
    fn capabilities(&self) -> BoxFuture<'static, Result<PlatformCapabilities, BackendError>> {
        let capabilities = self.capabilities.clone();
        Box::pin(async move { Ok(capabilities) })
    }

    fn microphone_devices(
        &self,
    ) -> BoxFuture<'static, Result<Vec<MicrophoneDevice>, BackendError>> {
        Box::pin(async {
            #[cfg(target_os = "linux")]
            {
                tokio::task::spawn_blocking(enumerate_microphones)
                    .await
                    .map_err(|error| {
                        BackendError::new(
                            BackendErrorCode::Internal,
                            format!("microphone enumeration task failed: {error}"),
                        )
                    })?
            }
            #[cfg(not(target_os = "linux"))]
            {
                Err(BackendError::new(
                    BackendErrorCode::Unsupported,
                    "Linux microphone enumeration is unavailable on this target",
                ))
            }
        })
    }

    fn microphone_permission(
        &self,
    ) -> BoxFuture<'static, Result<PermissionSnapshot, BackendError>> {
        let devices = self.microphone_devices();
        Box::pin(async move {
            Ok(PermissionSnapshot {
                microphone: microphone_state(&devices.await?),
                accessibility: PermissionState::Unsupported,
            })
        })
    }

    fn accessibility_permission(
        &self,
    ) -> BoxFuture<'static, Result<PermissionSnapshot, BackendError>> {
        Box::pin(async {
            Ok(PermissionSnapshot {
                microphone: PermissionState::Unknown,
                accessibility: PermissionState::Unsupported,
            })
        })
    }

    fn request_microphone_permission(&self) -> BoxFuture<'static, Result<(), BackendError>> {
        // No OS prompt to launch. The caller rechecks microphone_permission.
        Box::pin(async { Ok(()) })
    }

    fn request_accessibility_permission(&self) -> BoxFuture<'static, Result<(), BackendError>> {
        Box::pin(async {
            Err(BackendError::new(
                BackendErrorCode::Unsupported,
                "Linux does not expose the macOS accessibility permission flow",
            ))
        })
    }

    fn hotkey_status(&self) -> BoxFuture<'static, Result<HotkeyStatus, BackendError>> {
        Box::pin(async {
            #[cfg(target_os = "linux")]
            let ready = tokio::task::spawn_blocking(|| crate::plugin_diagnostics()["loaded"] == true)
                .await
                .map_err(|error| {
                    BackendError::new(
                        BackendErrorCode::Internal,
                        format!("fcitx5 probe task failed: {error}"),
                    )
                })?;
            #[cfg(not(target_os = "linux"))]
            let ready = false;
            Ok(HotkeyStatus {
                adapter: if ready {
                    HotkeyAdapterKind::Fcitx5
                } else {
                    HotkeyAdapterKind::Unavailable
                },
                state: if ready {
                    HotkeyStatusState::Installed
                } else {
                    HotkeyStatusState::Failed
                },
                message: (!ready).then(|| "fcitx5 OpenLess plugin is unavailable".into()),
                last_error: None,
            })
        })
    }
}

#[cfg(target_os = "linux")]
fn enumerate_microphones() -> Result<Vec<MicrophoneDevice>, BackendError> {
    enumerate_microphones_on_host(&cpal::default_host())
}

#[cfg(target_os = "linux")]
pub(crate) fn enumerate_microphones_on_host(
    host: &cpal::Host,
) -> Result<Vec<MicrophoneDevice>, BackendError> {
    use cpal::traits::{DeviceTrait, HostTrait};

    let default_name = host.default_input_device().map(|device| device.to_string());
    let pulse = pulse_sources();
    let devices = host.input_devices().map_err(|error| {
        BackendError::new(
            BackendErrorCode::Platform,
            format!("failed to enumerate Linux microphones: {error}"),
        )
    })?;
    let mut out: Vec<MicrophoneDevice> = Vec::new();
    for (index, device) in devices.enumerate() {
        let name = device.to_string();
        let device_id = device
            .id()
            .ok()
            .filter(|id| matches!(id.host(), cpal::HostId::PipeWire | cpal::HostId::PulseAudio));
        let source_id = device_id.as_ref().map(|id| id.id());
        let channels = device
            .default_input_config()
            .map(|config| config.channels())
            .unwrap_or(0);
        if !keep_microphone(&name, channels, source_id, &pulse) {
            continue;
        }
        if out.iter().any(|existing| existing.name == name) {
            continue;
        }
        out.push(MicrophoneDevice {
            id: format!("cpal:{index}:{name}"),
            is_default: pulse.is_default(source_id)
                || default_name.as_deref() == Some(name.as_str()),
            name,
        });
    }
    Ok(out)
}

#[cfg(target_os = "linux")]
fn keep_microphone(
    name: &str,
    channels: u16,
    device_id: Option<&str>,
    pulse: &PulseSources,
) -> bool {
    selectable_microphone(name, channels)
        && !pulse
            .source(device_id)
            .is_some_and(|source| source.monitor_of_sink.is_some())
}

#[derive(Debug, Default, PartialEq, Eq)]
struct PulseSource {
    name: String,
    node_name: Option<String>,
    monitor_of_sink: Option<String>,
}

#[derive(Debug, Default, PartialEq, Eq)]
struct PulseSources {
    sources: Vec<PulseSource>,
    default: Option<String>,
}

#[cfg(target_os = "linux")]
impl PulseSources {
    fn source(&self, device_id: Option<&str>) -> Option<&PulseSource> {
        let device_id = device_id.filter(|id| !id.is_empty())?;
        let mut matches = self.sources.iter().filter(|source| {
            source.name == device_id
                || source.node_name.as_deref() == Some(device_id)
                || source.monitor_of_sink.as_deref() == Some(device_id)
        });
        let source = matches.next()?;
        matches.next().is_none().then_some(source)
    }

    fn is_default(&self, device_id: Option<&str>) -> bool {
        self.source(device_id).is_some_and(|source| {
            source.monitor_of_sink.is_none()
                && self.default.as_deref() == Some(source.name.as_str())
        })
    }
}

#[cfg(target_os = "linux")]
fn pulse_sources() -> PulseSources {
    let list = audio_probe(std::process::Command::new("pactl").args(["list", "sources"]),1024*1024);
    if let Some(list) = list {
        let default = audio_probe(std::process::Command::new("pactl").arg("get-default-source"),4096)
            .map(|output| String::from_utf8_lossy(&output.stdout).trim().to_string())
            .filter(|name| !name.is_empty());
        return parse_pulse_sources(&String::from_utf8_lossy(&list.stdout), default.as_deref());
    }
    let wpctl = audio_probe(std::process::Command::new("wpctl").args(["inspect", "@DEFAULT_AUDIO_SOURCE@"]),64*1024);
    if let Some(output) = wpctl {
        if let Some(default_node) = parse_wpctl_default_source(&String::from_utf8_lossy(&output.stdout)) {
            return PulseSources {
                sources: vec![PulseSource {
                    name: default_node.clone(),
                    node_name: Some(default_node.clone()),
                    monitor_of_sink: None,
                }],
                default: Some(default_node),
            };
        }
    }
    PulseSources::default()
}

#[cfg(target_os = "linux")]
fn audio_probe(command:&mut std::process::Command,limit:usize)->Option<std::process::Output>{
    crate::active_window::bounded_probe_output(command,std::time::Duration::from_millis(250),limit).filter(|output|output.status.success())
}
#[cfg(test)]
mod discovery_bound_tests {
    use super::*;
    #[test] fn hung_noisy_and_descendant_held_pipes_are_bounded(){
        for script in ["sleep 3","(sleep 3) & exit 0","yes x","yes error >&2"] {
            let start=std::time::Instant::now();
            assert!(audio_probe(std::process::Command::new("sh").args(["-c",script]),1024).is_none());
            assert!(start.elapsed()<std::time::Duration::from_secs(2));
        }
        assert!(audio_probe(std::process::Command::new("sh").args(["-c","exit 7"]),1024).is_none());
        assert_eq!(audio_probe(std::process::Command::new("sh").args(["-c","printf source"]),1024).unwrap().stdout,b"source");
    }
}
#[cfg(target_os = "linux")]
fn parse_wpctl_default_source(text: &str) -> Option<String> {
    for line in text.lines() {
        let trimmed = line.trim().trim_start_matches('*').trim();
        if let Some(value) = trimmed.strip_prefix("node.name = ") {
            let name = value.trim().trim_matches('"').trim();
            if !name.is_empty() {
                return Some(name.to_string());
            }
        }
    }
    None
}

#[cfg(target_os = "linux")]
fn parse_pulse_sources(text: &str, default_name: Option<&str>) -> PulseSources {
    let mut out = PulseSources {
        default: default_name.map(str::to_string),
        ..Default::default()
    };
    let mut source = PulseSource::default();
    for line in text.lines() {
        let Some(field) = line.strip_prefix('\t') else {
            continue;
        };
        if let Some(value) = field.strip_prefix("\tnode.name = ") {
            source.node_name = Some(value.trim().trim_matches('"').to_string());
        }
        if field.starts_with('\t') {
            continue;
        }
        if let Some(value) = field.strip_prefix("Name: ") {
            if !source.name.is_empty() {
                out.sources.push(std::mem::take(&mut source));
            }
            source.name = value.trim().to_string();
        } else if let Some(value) = field.strip_prefix("Monitor of Sink:") {
            let value = value.trim();
            source.monitor_of_sink =
                (!value.is_empty() && value != "n/a").then(|| value.to_string());
        }
    }
    if !source.name.is_empty() {
        out.sources.push(source);
    }
    out
}

#[cfg(target_os = "linux")]
fn selectable_microphone(name: &str, _channels: u16) -> bool {
    let lowered = name.trim().to_ascii_lowercase();
    if lowered.is_empty() || lowered == "unknown" {
        return false;
    }
    if lowered == "default_input" || lowered == "default_sink" {
        return false;
    }
    if lowered.starts_with("sink-") || lowered.starts_with("sink_") || lowered.ends_with(".monitor")
    {
        return false;
    }
    true
}

#[cfg(all(test, target_os = "linux"))]
mod microphone_filter_tests {
    use super::{
        keep_microphone, microphone_state, parse_pulse_sources, selectable_microphone,
        LinuxPlatformApi, MicrophoneDevice, PermissionState, PlatformApi,
    };

    #[test]
    fn permission_tracks_selectable_inputs() {
        assert_eq!(microphone_state(&[]), PermissionState::NoDevice);
        let input = MicrophoneDevice {
            id: "cpal:0:USB".into(),
            name: "USB".into(),
            is_default: false,
        };
        assert_eq!(microphone_state(&[input]), PermissionState::Granted);
    }

    #[tokio::test]
    #[ignore = "requires a desktop session with an available capture device"]
    async fn desktop_input_is_granted_without_opening_a_stream() {
        let api = LinuxPlatformApi::default();
        api.request_microphone_permission().await.unwrap();
        assert_eq!(
            api.microphone_permission().await.unwrap().microphone,
            PermissionState::Granted
        );
    }

    const PACTL_LIST_SOURCES: &str = "Source #57\n\
\tName: alsa_output.pci-0000_01_00.1.pro-output-3.monitor\n\
\tDescription: Monitor of TU116 High Definition Audio Controller Pro\n\
\tMonitor of Sink: alsa_output.pci-0000_01_00.1.pro-output-3\n\
\tProperties:\n\
\t\tnode.name = \"alsa_output.pci-0000_01_00.1.pro-output-3.monitor\"\n\
\t\tdevice.description = \"TU116 High Definition Audio Controller\"\n\
Source #5207\n\
\tName: alsa_output.pci-0000_00_1f.3.pro-output-0.monitor\n\
\tDescription: Monitor of \u{5185}\u{7f6e}\u{97f3}\u{9891} Pro\n\
\tMonitor of Sink: alsa_output.pci-0000_00_1f.3.pro-output-0\n\
Source #5208\n\
\tName: alsa_input.pci-0000_00_1f.3.pro-input-2\n\
\tDescription: \u{5185}\u{7f6e}\u{97f3}\u{9891} Pro 2\n\
\tMonitor of Sink: n/a\n\
\tProperties:\n\
\t\tdevice.description = \"\u{5185}\u{7f6e}\u{97f3}\u{9891} Pro 2\"\n";

    #[test]
    fn monitor_sources_are_not_offered_as_microphones() {
        let pulse = parse_pulse_sources(
            PACTL_LIST_SOURCES,
            Some("alsa_input.pci-0000_00_1f.3.pro-input-2"),
        );
        assert_eq!(pulse.sources.len(), 3);
        assert_eq!(
            pulse.sources[0].node_name.as_deref(),
            Some("alsa_output.pci-0000_01_00.1.pro-output-3.monitor")
        );
        assert!(pulse.sources[0].monitor_of_sink.is_some());
        assert!(pulse.sources[1].monitor_of_sink.is_some());
        assert!(pulse.sources[2].monitor_of_sink.is_none());
        assert_eq!(
            pulse.default.as_deref(),
            Some("alsa_input.pci-0000_00_1f.3.pro-input-2")
        );
    }

    #[test]
    fn real_capture_sources_survive_the_monitor_filter() {
        let pulse = parse_pulse_sources(
            PACTL_LIST_SOURCES,
            Some("alsa_input.pci-0000_00_1f.3.pro-input-2"),
        );
        let keep =
            |name: &str, channels: u16, id: &str| keep_microphone(name, channels, Some(id), &pulse);
        assert!(!keep("default_sink", 2, "sink_default"));
        assert!(!keep("default_input", 2, "input_default"));
        assert!(!keep(
            "TU116 High Definition Audio Controller Pro",
            2,
            "alsa_output.pci-0000_01_00.1.pro-output-3",
        ));
        assert!(keep(
            "TU116 High Definition Audio Controller Pro 7",
            8,
            "hdmi7"
        ));
        assert!(keep(
            "TU116 High Definition Audio Controller Pro 9",
            8,
            "hdmi9"
        ));
        assert!(!keep(
            "\u{5185}\u{7f6e}\u{97f3}\u{9891} Pro",
            2,
            "alsa_output.pci-0000_00_1f.3.pro-output-0.monitor",
        ));
        assert!(keep(
            "\u{5185}\u{7f6e}\u{97f3}\u{9891} Pro 2",
            2,
            "alsa_input.pci-0000_00_1f.3.pro-input-2",
        ));
    }

    const SAME_DESCRIPTION_SOURCES: &str = "Source #1\n\
\tName: output.monitor\n\
\tDescription: Monitor of USB Headset\n\
\tMonitor of Sink: output\n\
\tProperties:\n\
\t\tnode.name = \"output\"\n\
Source #2\n\
\tName: input\n\
\tDescription: USB Headset\n\
\tMonitor of Sink: n/a\n\
\tProperties:\n\
\t\tnode.name = \"capture-node\"\n";

    #[test]
    fn same_description_does_not_hide_the_real_default_source() {
        let pulse = parse_pulse_sources(SAME_DESCRIPTION_SOURCES, Some("input"));
        for id in ["input", "capture-node"] {
            assert!(keep_microphone("USB Headset", 2, Some(id), &pulse));
            assert!(pulse.is_default(Some(id)));
        }
        for id in ["output.monitor", "output"] {
            assert!(!keep_microphone("USB Headset", 2, Some(id), &pulse));
            assert!(!pulse.is_default(Some(id)));
        }
    }

    #[test]
    fn unavailable_or_unknown_identity_does_not_filter_by_description() {
        let pulse = parse_pulse_sources(SAME_DESCRIPTION_SOURCES, Some("input"));
        for id in [None, Some(""), Some("unknown-id")] {
            assert!(keep_microphone("USB Headset", 2, id, &pulse));
            assert!(!pulse.is_default(id));
        }
    }

    #[test]
    fn ambiguous_source_identity_is_preserved() {
        let text = SAME_DESCRIPTION_SOURCES.replace("capture-node", "output");
        let pulse = parse_pulse_sources(&text, Some("input"));
        assert!(keep_microphone("USB Headset", 2, Some("output"), &pulse));
        assert!(!pulse.is_default(Some("output")));
        assert!(keep_microphone("USB Headset", 2, Some("input"), &pulse));
    }

    #[test]
    fn monitor_role_does_not_depend_on_english_description_prefix() {
        let text = SAME_DESCRIPTION_SOURCES.replace("Monitor of USB Headset", "USB Headset");
        let pulse = parse_pulse_sources(&text, Some("output.monitor"));
        assert!(!keep_microphone(
            "USB Headset",
            2,
            Some("output.monitor"),
            &pulse
        ));
        assert!(!pulse.is_default(Some("output.monitor")));
        assert!(keep_microphone("USB Headset", 2, Some("input"), &pulse));
    }

    #[test]
    fn wpctl_inspect_parser_extracts_pipewire_default_source_node_name() {
        let sample = "id 58, type PipeWire:Interface:Node\n  * node.name = \"alsa_input.usb-Blue_Microphones-00.mono-fallback\"\n  media.class = \"Audio/Source\"\n";
        assert_eq!(
            super::parse_wpctl_default_source(sample).as_deref(),
            Some("alsa_input.usb-Blue_Microphones-00.mono-fallback")
        );
        assert!(super::parse_wpctl_default_source("id 58\n  media.class = \"Audio/Source\"\n").is_none());
    }

    #[test]
    fn without_pactl_no_device_is_dropped() {
        let pulse = parse_pulse_sources("", None);
        assert_eq!(pulse, super::PulseSources::default());
        assert!(keep_microphone("Some USB microphone", 1, None, &pulse));
        assert!(keep_microphone("USB Headset", 2, Some("input"), &pulse));
        assert!(!pulse.is_default(Some("input")));
    }

    #[test]
    fn non_capture_nodes_are_not_offered_as_microphones() {
        for junk in [
            "default_sink",
            "default_input",
            "sink-sunshine-stereo",
            "sink-sunshine-surround71",
            "unknown",
        ] {
            assert!(
                !selectable_microphone(junk, 2),
                "{junk} is not a selectable microphone"
            );
        }
        assert!(selectable_microphone(
            "TU116 High Definition Audio Controller Pro 9",
            8
        ));
        assert!(selectable_microphone(
            "TU116 High Definition Audio Controller Pro",
            6
        ));
        assert!(selectable_microphone(
            "\u{5185}\u{7f6e}\u{97f3}\u{9891} Pro",
            2
        ));
        assert!(selectable_microphone("USB microphone", 1));
        assert!(selectable_microphone("Scarlett Solo", 0));
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn x11_and_wayland_both_support_native_overlay_capabilities() {
        let x11 = LinuxCapabilitySnapshot::from_environment(None, Some(":0"), true, true);
        assert_eq!(x11.session, LinuxDesktopSession::X11);
        assert!(x11.capabilities.supports_overlay);
        assert!(x11.capabilities.supports_voice_edit);
        assert_eq!(x11.capabilities.supports_local_asr, crate::local_asr::AVAILABLE);
        assert!(!x11.capabilities.supports_auto_update);

        let wayland =
            LinuxCapabilitySnapshot::from_environment(Some("wayland-0"), Some(":0"), false, false);
        assert_eq!(wayland.session, LinuxDesktopSession::Wayland);
        // Wayland now has a native floating backend on every compositor:
        // layer-shell where advertised, xdg-toplevel on GNOME/Mutter.
        assert!(wayland.capabilities.supports_overlay);
        assert!(wayland.capabilities.supports_voice_edit);
        assert!(!wayland.capabilities.supports_desktop_hotkey);
        assert!(!wayland.capabilities.supports_auto_update);
    }

    #[test]
    fn headless_session_does_not_claim_desktop_or_microphone_support() {
        let snapshot = LinuxCapabilitySnapshot::from_environment(None, None, false, false);
        assert_eq!(snapshot.session, LinuxDesktopSession::Headless);
        assert!(!snapshot.capabilities.supports_voice_edit);
        assert_eq!(snapshot.capabilities.supports_local_asr, crate::local_asr::AVAILABLE);
        assert_eq!(
            snapshot.permissions.microphone,
            PermissionState::Unsupported
        );
    }
}
