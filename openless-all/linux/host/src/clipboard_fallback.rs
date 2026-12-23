use std::io::Write;
use std::os::fd::AsRawFd;
use std::os::unix::process::CommandExt;
use std::process::{Child, Command, Stdio};
use std::time::{Duration, Instant};

const TOOL_TIMEOUT: Duration = Duration::from_secs(2);
const TEXT_LIMIT: usize = 4 * 1024 * 1024;

use openless_core::{BackendError, BackendErrorCode};

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum ClipboardBackend {
    WaylandWlCopy,
    X11Xclip,
    X11Xsel,
    Fcitx5,
    Native,
}

impl ClipboardBackend {
    pub fn as_str(self) -> &'static str {
        match self {
            Self::WaylandWlCopy => "wl-copy",
            Self::X11Xclip => "xclip",
            Self::X11Xsel => "xsel",
            Self::Fcitx5 => "fcitx5",
            Self::Native => "native",
        }
    }
}

pub fn clipboard_tool_present(backend: ClipboardBackend) -> bool {
    let program = match backend {
        ClipboardBackend::WaylandWlCopy => "wl-copy",
        ClipboardBackend::X11Xclip => "xclip",
        ClipboardBackend::X11Xsel => "xsel",
        ClipboardBackend::Fcitx5 => return crate::fcitx5::available(),
        ClipboardBackend::Native => return crate::clipboard::supported(),
    };
    let path = std::env::var_os("PATH").unwrap_or_else(|| "/usr/bin:/bin".into());
    executable_in_path(program, &path)
}

fn executable_in_path(program: &str, path: &std::ffi::OsStr) -> bool {
    use std::os::unix::fs::PermissionsExt;
    std::env::split_paths(path).any(|dir| {
        std::fs::metadata(dir.join(program))
            .is_ok_and(|metadata| metadata.is_file() && metadata.permissions().mode() & 0o111 != 0)
    })
}

fn clipboard_backend_applicable(
    backend: ClipboardBackend,
    has_wayland: bool,
    has_x11: bool,
    fcitx5_ready: bool,
) -> bool {
    match backend {
        // wl-copy only speaks to a Wayland compositor; do not invoke it on X11.
        ClipboardBackend::WaylandWlCopy => has_wayland,
        // xclip/xsel only speak to an X11 (or XWayland) server.
        ClipboardBackend::X11Xclip | ClipboardBackend::X11Xsel => has_x11,
        ClipboardBackend::Fcitx5 => fcitx5_ready,
        // The native worker self-gates in connect() on the session protocol
        // it can actually open (Wayland ext/wlr-data-control or X11), so it
        // stays a candidate and simply fails there when unsupported.
        ClipboardBackend::Native => true,
    }
}

fn parse_clipboard_backend(token: &str) -> Option<ClipboardBackend> {
    match token.trim().to_ascii_lowercase().as_str() {
        "wl-copy" => Some(ClipboardBackend::WaylandWlCopy),
        "xclip" => Some(ClipboardBackend::X11Xclip),
        "xsel" => Some(ClipboardBackend::X11Xsel),
        "fcitx5" => Some(ClipboardBackend::Fcitx5),
        "native" => Some(ClipboardBackend::Native),
        _ => None,
    }
}

fn parse_clipboard_spec(spec: &str) -> Vec<ClipboardBackend> {
    let mut backends = Vec::new();
    for token in spec.split(',') {
        if let Some(backend) = parse_clipboard_backend(token) {
            if !backends.contains(&backend) {
                backends.push(backend);
            }
        }
    }
    backends
}

/// OPENLESS_LINUX_BACKEND_CLIPBOARD accepts a single value or a comma list
/// (e.g. "xsel,native"). Named backends that are applicable to this session
/// come first, in the given order; every unmentioned applicable backend is
/// appended afterwards in the historical default order. Unknown tokens and
/// backends inapplicable to the session (wl-copy without Wayland, xclip/xsel
/// without X11, fcitx5 when not ready) are skipped, never forced open.
fn ordered_clipboard_backends(
    spec: Option<&str>,
    has_wayland: bool,
    has_x11: bool,
    fcitx5_ready: bool,
) -> Vec<ClipboardBackend> {
    let mut ordered = Vec::new();
    let mut push = |backend: ClipboardBackend, ordered: &mut Vec<ClipboardBackend>| {
        if clipboard_backend_applicable(backend, has_wayland, has_x11, fcitx5_ready)
            && !ordered.contains(&backend)
        {
            ordered.push(backend);
        }
    };
    if let Some(spec) = spec {
        for backend in parse_clipboard_spec(spec) {
            push(backend, &mut ordered);
        }
    }
    for backend in [
        ClipboardBackend::WaylandWlCopy,
        ClipboardBackend::X11Xclip,
        ClipboardBackend::X11Xsel,
        ClipboardBackend::Fcitx5,
        ClipboardBackend::Native,
    ] {
        push(backend, &mut ordered);
    }
    ordered
}

pub fn clipboard_candidates(
    wayland_display: Option<&str>,
    x11_display: Option<&str>,
    fcitx5_ready: bool,
) -> Vec<ClipboardBackend> {
    let has_wayland = wayland_display.is_some_and(|value| !value.trim().is_empty());
    let has_x11 = x11_display.is_some_and(|value| !value.trim().is_empty());
    // Historical public contract: external tools only. `native` stays in the
    // internal copy-ordered list, so capability probes do not start the
    // native worker merely by listing candidates.
    ordered_clipboard_backends(None, has_wayland, has_x11, fcitx5_ready)
        .into_iter()
        .filter(|backend| *backend != ClipboardBackend::Native)
        .collect()
}

fn run_clipboard_tool(program: &str, args: &[&str], text: &str) -> Result<(), BackendError> {
    run_clipboard_tool_with_budget(program, args, text, TOOL_TIMEOUT)
}

fn run_clipboard_tool_with_budget(
    program: &str,
    args: &[&str],
    text: &str,
    budget: Duration,
) -> Result<(), BackendError> {
    struct Owner(Child, bool);
    impl Drop for Owner {
        fn drop(&mut self) {
            if !self.1 {
                unsafe {
                    libc::kill(-(self.0.id() as i32), libc::SIGKILL);
                }
                let _ = self.0.wait();
            }
        }
    }
    let failed = || {
        BackendError::new(
            BackendErrorCode::Platform,
            format!("Clipboard tool {program} failed"),
        )
    };
    let unknown = || {
        BackendError::new(BackendErrorCode::OutcomeUnknown, "Clipboard delivery was sent but could not be confirmed; inspect the clipboard before retrying")
    };
    if text.len() > TEXT_LIMIT {
        return Err(BackendError::new(
            BackendErrorCode::InvalidArgument,
            "Clipboard text exceeds 4 MiB",
        ));
    }
    let deadline = Instant::now() + budget;
    let mut child = Owner(
        Command::new(program)
            .args(args)
            .stdin(Stdio::piped())
            .stdout(Stdio::null())
            .stderr(Stdio::null())
            .process_group(0)
            .spawn()
            .map_err(|error| {
                BackendError::new(
                    if error.kind() == std::io::ErrorKind::NotFound {
                        BackendErrorCode::Unsupported
                    } else {
                        BackendErrorCode::Platform
                    },
                    format!("Clipboard tool {program} could not start: {}", error.kind()),
                )
            })?,
        false,
    );
    let mut stdin = child.0.stdin.take().ok_or_else(failed)?;
    let fd = stdin.as_raw_fd();
    let flags = unsafe { libc::fcntl(fd, libc::F_GETFL) };
    if flags < 0 || unsafe { libc::fcntl(fd, libc::F_SETFL, flags | libc::O_NONBLOCK) } < 0 {
        return Err(failed());
    }
    let mut sent = 0;
    while sent < text.len() {
        if Instant::now() >= deadline {
            return Err(if sent > 0 { unknown() } else { failed() });
        }
        match stdin.write(&text.as_bytes()[sent..]) {
            Ok(0) => return Err(if sent > 0 { unknown() } else { failed() }),
            Ok(size) => sent += size,
            Err(error) if error.kind() == std::io::ErrorKind::Interrupted => {}
            Err(error) if error.kind() == std::io::ErrorKind::WouldBlock => {
                let mut descriptor = libc::pollfd {
                    fd,
                    events: libc::POLLOUT,
                    revents: 0,
                };
                unsafe {
                    libc::poll(&mut descriptor, 1, 10);
                }
            }
            Err(_) => return Err(if sent > 0 { unknown() } else { failed() }),
        }
    }
    drop(stdin);
    loop {
        match child.0.try_wait() {
            Ok(Some(status)) => {
                child.1 = true;
                return if status.success() {
                    Ok(())
                } else if sent != 0 || text.is_empty() {
                    Err(unknown())
                } else {
                    Err(BackendError::new(
                        BackendErrorCode::Platform,
                        format!("Clipboard tool {program} exited with {status}"),
                    ))
                };
            }
            Ok(None) => {}
            Err(_) => return Err(unknown()),
        }
        if Instant::now() >= deadline {
            return Err(unknown());
        }
        std::thread::sleep(Duration::from_millis(5));
    }
}

pub fn copy_to_system_clipboard(text: &str) -> Result<ClipboardBackend, BackendError> {
    let wayland = std::env::var("WAYLAND_DISPLAY").ok();
    let x11 = std::env::var("DISPLAY").ok();
    let fcitx5_ready = crate::fcitx5::available();
    let candidates = ordered_clipboard_backends(
        crate::backend_options::get("clipboard"),
        wayland.as_deref().is_some_and(|value| !value.trim().is_empty()),
        x11.as_deref().is_some_and(|value| !value.trim().is_empty()),
        fcitx5_ready,
    );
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
            ClipboardBackend::Fcitx5 => crate::fcitx5::copy_to_clipboard(text),
            ClipboardBackend::Native => crate::clipboard::write_text_receipt(text).and_then(|receipt| {
                if receipt.is_some() {
                    Ok(())
                } else {
                    Err(BackendError::new(
                        BackendErrorCode::Unsupported,
                        "native clipboard service unavailable",
                    ))
                }
            }),
        };
        match attempt {
            Ok(()) => return Ok(backend),
            Err(error)
                if matches!(
                    error.code,
                    BackendErrorCode::OutcomeUnknown | BackendErrorCode::InvalidArgument
                ) =>
            {
                return Err(error)
            }
            Err(error) => errors.push(error.to_string()),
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
    let output = crate::active_window::bounded_probe_output(
        Command::new(program).args(args),
        TOOL_TIMEOUT,
        TEXT_LIMIT,
    )
    .ok_or_else(|| format!("{program}: unavailable, timed out, or exceeded the output limit"))?;
    if output.status.success() {
        let text = String::from_utf8(output.stdout)
            .map_err(|_| format!("{program}: selection is not UTF-8"))?;
        return Ok((!text.trim().is_empty()).then_some(text));
    }
    if output.status.code() == Some(1) {
        return Ok(None);
    }
    Err(format!("{program} exited with {}", output.status))
}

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
    let mut saw_empty = false;
    // wl-copy's reading counterpart is wl-paste; xclip/xsel read PRIMARY
    // directly. `native` speaks the clipboard (not PRIMARY) selection and
    // fcitx5 exposes no primary-read interface here, so neither is opened
    // for this operation; the env order only reorders the tools below.
    let spec = crate::backend_options::get("clipboard");
    let mut steps: Vec<(&str, &[&str])> = Vec::new();
    let mut push_step = |backend: ClipboardBackend, steps: &mut Vec<(&str, &[&str])>| {
        let step = match backend {
            ClipboardBackend::WaylandWlCopy if has_wayland => {
                Some(("wl-paste", &["--primary", "--no-newline"][..]))
            }
            ClipboardBackend::X11Xclip if has_x11 => {
                Some(("xclip", &["-o", "-selection", "primary"][..]))
            }
            ClipboardBackend::X11Xsel if has_x11 => {
                Some(("xsel", &["--primary", "--output"][..]))
            }
            _ => None,
        };
        if let Some(step) = step {
            if !steps.iter().any(|existing| existing.0 == step.0) {
                steps.push(step);
            }
        }
    };
    if let Some(spec) = spec.as_deref() {
        for backend in parse_clipboard_spec(spec) {
            push_step(backend, &mut steps);
        }
    }
    for backend in [
        ClipboardBackend::WaylandWlCopy,
        ClipboardBackend::X11Xclip,
        ClipboardBackend::X11Xsel,
    ] {
        push_step(backend, &mut steps);
    }
    let mut skip_xsel = false;
    for (program, args) in steps {
        if skip_xsel && program == "xsel" {
            continue;
        }
        match read_tool_stdout(program, args) {
            Ok(Some(text)) => return Ok(Some(text)),
            Ok(None) => {
                saw_empty = true;
                if program == "xclip" {
                    skip_xsel = true;
                }
            }
            Err(error) => errors.push(error),
        }
    }
    if saw_empty || errors.is_empty() {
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
    fn tool_presence_does_not_confuse_missing_or_nonexecutable_files() {
        use std::os::unix::fs::{DirBuilderExt, PermissionsExt};
        let directory = std::env::temp_dir().join(format!(
            "openless-clipboard-presence-{}",
            uuid::Uuid::new_v4()
        ));
        std::fs::DirBuilder::new()
            .mode(0o700)
            .create(&directory)
            .unwrap();
        assert!(!executable_in_path("test-copy", directory.as_os_str()));
        let file = directory.join("test-copy");
        std::fs::write(&file, "not executed").unwrap();
        std::fs::set_permissions(&file, std::fs::Permissions::from_mode(0o600)).unwrap();
        assert!(!executable_in_path("test-copy", directory.as_os_str()));
        std::fs::set_permissions(&file, std::fs::Permissions::from_mode(0o700)).unwrap();
        assert!(executable_in_path("test-copy", directory.as_os_str()));
        std::fs::remove_dir_all(directory).unwrap();
    }

    #[test]
    fn clipboard_helpers_bound_hangs_and_preserve_uncertain_outcomes() {
        assert!(run_clipboard_tool_with_budget(
            "/bin/sh",
            &["-c", "cat >/dev/null"],
            "unicode \u{4e2d}\u{6587}",
            Duration::from_secs(1)
        )
        .is_ok());
        let error = run_clipboard_tool_with_budget(
            "/openless-missing-copy-tool",
            &[],
            "text",
            Duration::from_secs(1),
        )
        .unwrap_err();
        assert_eq!(error.code, BackendErrorCode::Unsupported);
        let start = Instant::now();
        let error = run_clipboard_tool_with_budget(
            "/bin/sh",
            &["-c", "exec sleep 20"],
            &"x".repeat(1024 * 1024),
            Duration::from_millis(80),
        )
        .unwrap_err();
        assert_eq!(error.code, BackendErrorCode::OutcomeUnknown);
        assert!(start.elapsed() < Duration::from_secs(2));
        let error = run_clipboard_tool_with_budget(
            "/bin/sh",
            &["-c", "cat >/dev/null; exec sleep 20"],
            "",
            Duration::from_millis(80),
        )
        .unwrap_err();
        assert_eq!(error.code, BackendErrorCode::OutcomeUnknown);
        let error = run_clipboard_tool_with_budget(
            "/bin/sh", &["-c", "cat >/dev/null; exit 1"], "copied but not confirmed", Duration::from_secs(1),
        ).unwrap_err();
        assert_eq!(error.code, BackendErrorCode::OutcomeUnknown);
        assert!(read_tool_stdout("/bin/sh", &["-c", "exit 1"])
            .unwrap()
            .is_none());
        assert!(read_tool_stdout("/bin/sh", &["-c", "printf '\\377'"]).is_err());
    }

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
    fn pure_headless_without_display_or_fcitx5_reports_no_external_candidates() {
        assert!(clipboard_candidates(None, None, false).is_empty());
        assert!(clipboard_candidates(Some("  "), Some(""), false).is_empty());
        // The internal copy order still ends with the self-gating native backend.
        assert_eq!(
            ordered_clipboard_backends(None, false, false, false),
            vec![ClipboardBackend::Native]
        );
    }

    #[test]
    fn env_named_backends_come_first_then_unmentioned_defaults_without_duplicates() {
        assert_eq!(
            ordered_clipboard_backends(Some("xsel, native, wl-copy, xsel, bogus"), true, true, true),
            vec![
                ClipboardBackend::X11Xsel,
                ClipboardBackend::Native,
                ClipboardBackend::WaylandWlCopy,
                ClipboardBackend::X11Xclip,
                ClipboardBackend::Fcitx5,
            ]
        );
        // wl-copy is inapplicable without Wayland and is skipped, not forced.
        assert_eq!(
            ordered_clipboard_backends(Some("wl-copy"), false, true, false),
            vec![
                ClipboardBackend::X11Xclip,
                ClipboardBackend::X11Xsel,
                ClipboardBackend::Native,
            ]
        );
        assert_eq!(
            ordered_clipboard_backends(None, true, false, true),
            vec![
                ClipboardBackend::WaylandWlCopy,
                ClipboardBackend::Fcitx5,
                ClipboardBackend::Native,
            ]
        );
    }
}
