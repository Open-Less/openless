//! Multi-API Linux clipboard delivery for Wayland, X11, and Fcitx5 sessions.
//! Never activates Fcitx5 or leaves child stdout/stderr pipes hanging open.
use std::io::Write;
use std::process::{Command, Stdio};

use openless_core::{BackendError, BackendErrorCode};

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum ClipboardBackend {
    WaylandWlCopy,
    X11Xclip,
    X11Xsel,
    Fcitx5,
}

impl ClipboardBackend {
    pub fn as_str(self) -> &'static str {
        match self {
            Self::WaylandWlCopy => "wl-copy",
            Self::X11Xclip => "xclip",
            Self::X11Xsel => "xsel",
            Self::Fcitx5 => "fcitx5",
        }
    }
}

/// Ordered fallback backends for the active session environment.
pub fn clipboard_candidates(
    wayland_display: Option<&str>,
    x11_display: Option<&str>,
    fcitx5_ready: bool,
) -> Vec<ClipboardBackend> {
    let mut backends = Vec::new();
    let has_wayland = wayland_display.is_some_and(|value| !value.trim().is_empty());
    let has_x11 = x11_display.is_some_and(|value| !value.trim().is_empty());
    if has_wayland {
        backends.push(ClipboardBackend::WaylandWlCopy);
    }
    if has_x11 {
        backends.push(ClipboardBackend::X11Xclip);
        backends.push(ClipboardBackend::X11Xsel);
    }
    if fcitx5_ready {
        backends.push(ClipboardBackend::Fcitx5);
    }
    backends
}

fn run_clipboard_tool(program: &str, args: &[&str], text: &str) -> Result<(), String> {
    // Discard stdout/stderr so background clipboard owners forked by wl-copy or
    // xclip never inherit open pipes that would block wait().
    let mut child = Command::new(program)
        .args(args)
        .stdin(Stdio::piped())
        .stdout(Stdio::null())
        .stderr(Stdio::null())
        .spawn()
        .map_err(|error| format!("{program}: {error}"))?;
    if let Some(mut stdin) = child.stdin.take() {
        stdin
            .write_all(text.as_bytes())
            .map_err(|error| format!("{program} stdin: {error}"))?;
    }
    let status = child
        .wait()
        .map_err(|error| format!("{program} wait: {error}"))?;
    if status.success() {
        Ok(())
    } else {
        Err(format!("{program} exited with {status}"))
    }
}

/// Copies UTF-8 text to the best available Linux clipboard backend.
///
/// Order: `wl-copy` (Wayland) -> `xclip` / `xsel` (X11/XWayland) -> running
/// Fcitx5 addon (passive check only; never activates Fcitx5).
pub fn copy_to_system_clipboard(text: &str) -> Result<ClipboardBackend, BackendError> {
    let wayland = std::env::var("WAYLAND_DISPLAY").ok();
    let x11 = std::env::var("DISPLAY").ok();
    let fcitx5_ready = crate::fcitx5::available();
    let candidates = clipboard_candidates(wayland.as_deref(), x11.as_deref(), fcitx5_ready);
    let mut errors = Vec::new();
    for backend in candidates {
        let attempt = match backend {
            ClipboardBackend::WaylandWlCopy => {
                run_clipboard_tool("wl-copy", &["--type", "text/plain;charset=utf-8"], text)
            }
            ClipboardBackend::X11Xclip => {
                run_clipboard_tool("xclip", &["-selection", "clipboard", "-in"], text)
            }
            ClipboardBackend::X11Xsel => {
                run_clipboard_tool("xsel", &["--clipboard", "--input"], text)
            }
            ClipboardBackend::Fcitx5 => {
                crate::fcitx5::copy_to_clipboard(text).map_err(|error| error.to_string())
            }
        };
        match attempt {
            Ok(()) => {
                // Best-effort sync to a running Fcitx5 clipboard cache when a
                // Wayland/X11 tool handled the primary system clipboard write.
                if backend != ClipboardBackend::Fcitx5 && fcitx5_ready {
                    let _ = crate::fcitx5::copy_to_clipboard(text);
                }
                return Ok(backend);
            }
            Err(error) => errors.push(error),
        }
    }
    let detail = if errors.is_empty() {
        "No Linux clipboard backend is available in this session (install wl-clipboard on Wayland or xclip/xsel on X11)".to_string()
    } else {
        format!("Linux clipboard delivery failed ({})", errors.join("; "))
    };
    Err(BackendError::new(BackendErrorCode::Unsupported, detail))
}

fn read_tool_stdout(program: &str, args: &[&str]) -> Result<Option<String>, String> {
    let output = Command::new(program)
        .args(args)
        .stdin(Stdio::null())
        .stderr(Stdio::null())
        .output()
        .map_err(|error| format!("{program}: {error}"))?;
    if output.status.success() {
        let text = String::from_utf8_lossy(&output.stdout).into_owned();
        return Ok((!text.trim().is_empty()).then_some(text));
    }
    // wl-paste / xclip / xsel exit with code 1 when the PRIMARY selection is empty.
    if output.status.code() == Some(1) {
        return Ok(None);
    }
    Err(format!("{program} exited with {}", output.status))
}

/// Reads the current X11/Wayland PRIMARY selection as a fallback when neither
/// Fcitx5 nor AT-SPI2 provided a selection target. Refuses to read when the
/// detected active application is a sensitive app (password manager / terminal).
pub fn read_primary_selection() -> Result<Option<String>, BackendError> {
    if let Some(program) = crate::active_window::detect_active_program() {
        if crate::host_context::is_sensitive_program(&program) {
            return Err(BackendError::new(
                BackendErrorCode::PermissionDenied,
                "Selection reading is blocked for sensitive applications",
            ));
        }
    }
    let wayland = std::env::var("WAYLAND_DISPLAY").ok();
    let x11 = std::env::var("DISPLAY").ok();
    let has_wayland = wayland.as_deref().is_some_and(|v| !v.trim().is_empty());
    let has_x11 = x11.as_deref().is_some_and(|v| !v.trim().is_empty());
    let mut errors = Vec::new();
    if has_wayland {
        match read_tool_stdout("wl-paste", &["--primary", "--no-newline"]) {
            Ok(Some(text)) => return Ok(Some(text)),
            Ok(None) => {}
            Err(error) => errors.push(error),
        }
    }
    if has_x11 {
        for (program, args) in [
            ("xclip", &["-o", "-selection", "primary"][..]),
            ("xsel", &["--primary", "--output"][..]),
        ] {
            match read_tool_stdout(program, args) {
                Ok(Some(text)) => return Ok(Some(text)),
                Ok(None) => return Ok(None),
                Err(error) => errors.push(error),
            }
        }
    }
    if errors.is_empty() {
        Ok(None)
    } else {
        Err(BackendError::new(
            BackendErrorCode::Unsupported,
            format!("PRIMARY selection unavailable ({})", errors.join("; ")),
        ))
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn wayland_with_xwayland_orders_wl_copy_before_x11_and_fcitx5() {
        assert_eq!(
            clipboard_candidates(Some("wayland-0"), Some(":0"), true),
            vec![
                ClipboardBackend::WaylandWlCopy,
                ClipboardBackend::X11Xclip,
                ClipboardBackend::X11Xsel,
                ClipboardBackend::Fcitx5,
            ]
        );
    }

    #[test]
    fn pure_x11_without_fcitx5_uses_xclip_then_xsel() {
        assert_eq!(
            clipboard_candidates(None, Some(":0"), false),
            vec![ClipboardBackend::X11Xclip, ClipboardBackend::X11Xsel]
        );
    }

    #[test]
    fn pure_headless_without_display_or_fcitx5_reports_no_candidates() {
        assert!(clipboard_candidates(None, None, false).is_empty());
        assert!(clipboard_candidates(Some("  "), Some(""), false).is_empty());
    }
}
