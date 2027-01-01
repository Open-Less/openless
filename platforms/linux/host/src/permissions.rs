use openless_core::{BackendError, BackendErrorCode, PermissionState};

use crate::LinuxDesktopSession;

#[derive(Clone, Copy)]
pub(crate) enum Pane {
    Microphone,
    Accessibility,
    Shortcuts,
    Privacy,
}

impl Pane {
    fn parse(name: &str) -> Result<Self, BackendError> {
        match name {
            "microphone" => Ok(Self::Microphone),
            "accessibility" | "input_monitoring" | "inputMonitoring" => Ok(Self::Accessibility),
            "shortcuts" | "keyboard" => Ok(Self::Shortcuts),
            "" | "privacy" => Ok(Self::Privacy),
            _ => Err(BackendError::new(
                BackendErrorCode::Unsupported,
                format!("Unsupported Linux settings pane: {name}"),
            )),
        }
    }

    pub(crate) fn as_str(self) -> &'static str {
        match self {
            Self::Microphone => "microphone",
            Self::Accessibility => "accessibility",
            Self::Shortcuts => "shortcuts",
            Self::Privacy => "privacy",
        }
    }

    fn hint(self) -> &'static str {
        match self {
            Self::Microphone => {
                "Check input devices with `wpctl status` or `pactl list sources short`."
            }
            Self::Accessibility => "Check the accessibility controls in your desktop settings.",
            Self::Shortcuts => "Open your desktop's keyboard shortcut settings.",
            Self::Privacy => "Open your desktop's privacy settings.",
        }
    }
}

pub fn desktop_environment() -> &'static str {
    let current = std::env::var("XDG_CURRENT_DESKTOP").unwrap_or_default();
    let session = std::env::var("DESKTOP_SESSION").unwrap_or_default();
    let desktop = current
        .split(':')
        .chain([session.as_str()])
        .find_map(|token| {
            let token = token.trim().to_ascii_lowercase();
            [
                ("gnome", ["gnome", "ubuntu", "budgie", "zorin"].as_slice()),
                ("kde", ["kde", "plasma"].as_slice()),
                ("xfce", ["xfce", "xubuntu"].as_slice()),
                ("cinnamon", ["cinnamon"].as_slice()),
                ("mate", ["mate"].as_slice()),
                ("lxqt", ["lxqt", "lubuntu"].as_slice()),
                ("cosmic", ["cosmic"].as_slice()),
            ]
            .into_iter()
            .find_map(|(desktop, aliases)| {
                aliases
                    .iter()
                    .any(|alias| token.contains(alias))
                    .then_some(desktop)
            })
        });
    desktop.unwrap_or("generic")
}

// Input discovery does not establish capture authorization. Native Linux has no
// cross-desktop microphone permission to query. Inside a sandbox the policy
// depends on the exposed audio transport and the server, and remains unknown.
pub(crate) fn microphone_permission() -> PermissionState {
    if cfg!(target_os = "linux") && crate::sandbox_secret::sandboxed() {
        PermissionState::Unknown
    } else {
        PermissionState::Unsupported
    }
}

#[derive(Debug)]
pub struct SettingsLaunchOutcome {
    pub program: &'static str,
    pub args: &'static [&'static str],
    pub pane: &'static str,
}

fn candidates(desktop: &str, pane: Pane) -> Vec<(&'static str, &'static [&'static str])> {
    let primary: (&str, &[&str]) = match (desktop, pane) {
        ("gnome", Pane::Microphone) => ("gnome-control-center", &["sound"]),
        ("gnome", Pane::Accessibility) => ("gnome-control-center", &["universal-access"]),
        ("gnome", Pane::Shortcuts) => ("gnome-control-center", &["keyboard"]),
        ("gnome", Pane::Privacy) => ("gnome-control-center", &["privacy"]),
        ("kde", Pane::Microphone) => ("systemsettings", &["kcm_pulseaudio"]),
        ("kde", Pane::Accessibility) => ("systemsettings", &["kcm_access"]),
        ("kde", Pane::Shortcuts) => ("systemsettings", &["kcm_keys"]),
        ("kde", Pane::Privacy) => ("systemsettings", &[]),
        ("xfce" | "generic", Pane::Microphone) => ("pavucontrol", &[]),
        ("xfce", Pane::Accessibility) => ("xfce4-accessibility-settings", &[]),
        ("xfce", Pane::Shortcuts) => ("xfce4-keyboard-settings", &[]),
        ("xfce", Pane::Privacy) => ("xfce4-settings-manager", &[]),
        ("cinnamon", Pane::Microphone) => ("cinnamon-settings", &["sound"]),
        ("cinnamon", _) => ("cinnamon-settings", &[]),
        ("mate", Pane::Microphone) => ("mate-volume-control", &[]),
        ("mate", _) => ("mate-control-center", &[]),
        ("lxqt", Pane::Microphone) => ("pavucontrol-qt", &[]),
        ("lxqt", _) => ("lxqt-config", &[]),
        ("cosmic", Pane::Microphone) => ("cosmic-settings", &["sound"]),
        ("cosmic", _) => ("cosmic-settings", &[]),
        (_, Pane::Accessibility) => ("gnome-control-center", &["universal-access"]),
        (_, Pane::Shortcuts) => ("gnome-control-center", &["keyboard"]),
        (_, Pane::Privacy) => ("gnome-control-center", &["privacy"]),
        (_, Pane::Microphone) => ("pavucontrol", &[]),
    };
    let mut launchers = vec![primary];
    match pane {
        Pane::Microphone => {
            for fallback in ["pavucontrol", "pwvucontrol", "pavucontrol-qt"] {
                if fallback != primary.0 {
                    launchers.push((fallback, &[]));
                }
            }
        }
        _ if desktop == "generic" => launchers.push(("systemsettings", &[])),
        _ => {}
    }
    launchers
}

pub async fn open_permission_settings_async(
    name: String,
    headless: bool,
) -> Result<SettingsLaunchOutcome, BackendError> {
    use std::process::Stdio;
    use std::time::Duration;

    let pane = Pane::parse(&name)?;
    let session = LinuxDesktopSession::detect();
    if !cfg!(target_os = "linux") || headless || session == LinuxDesktopSession::Headless {
        return Err(BackendError::new(
            BackendErrorCode::Unsupported,
            format!(
                "Cannot open settings in a headless Linux session. {}",
                pane.hint()
            ),
        ));
    }
    #[cfg(target_os = "linux")]
    let activation = if session == LinuxDesktopSession::Wayland {
        tokio::task::spawn_blocking(crate::activation::launch_token)
            .await
            .ok()
            .flatten()
    } else {
        None
    };
    #[cfg(not(target_os = "linux"))]
    let activation: Option<String> = None;

    let desktop = desktop_environment();
    let mut failure = None;
    for (program, args) in candidates(desktop, pane) {
        let mut command = tokio::process::Command::new(program);
        command
            .args(args)
            .stdin(Stdio::null())
            .stdout(Stdio::null())
            .stderr(Stdio::null());
        if let Some(token) = activation.as_deref() {
            command.env("XDG_ACTIVATION_TOKEN", token);
        }
        let mut child = match command.spawn() {
            Ok(child) => child,
            Err(error) if error.kind() == std::io::ErrorKind::NotFound => continue,
            Err(error) => {
                failure = Some(format!("{program}: {error}"));
                continue;
            }
        };
        match tokio::time::timeout(Duration::from_millis(150), child.wait()).await {
            Ok(Ok(status)) if status.success() => {}
            Err(_) => {
                tokio::spawn(async move {
                    let _ = child.wait().await;
                });
            }
            Ok(result) => {
                failure = Some(format!("{program}: {result:?}"));
                continue;
            }
        }
        return Ok(SettingsLaunchOutcome {
            program,
            args,
            pane: pane.as_str(),
        });
    }
    let detail = failure
        .map(|error| format!(" {error}."))
        .unwrap_or_default();
    Err(BackendError::new(
        BackendErrorCode::Platform,
        format!(
            "Could not start {} settings on {desktop}.{detail} {}",
            pane.as_str(),
            pane.hint()
        ),
    ))
}
