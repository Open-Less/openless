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

fn executable_in_path(program: &str, path: &std::ffi::OsStr) -> bool {
    use std::os::unix::fs::PermissionsExt;
    std::env::split_paths(path).any(|dir| {
        std::fs::metadata(dir.join(program))
            .is_ok_and(|metadata| metadata.is_file() && metadata.permissions().mode() & 0o111 != 0)
    })
}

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

fn select_backend(
    candidates: impl IntoIterator<Item = ClipboardBackend>,
    present: impl Fn(ClipboardBackend) -> bool,
) -> Result<ClipboardBackend, BackendError> {
    candidates
        .into_iter()
        .find(|candidate| present(*candidate))
        .ok_or_else(|| {
            BackendError::new(
                BackendErrorCode::Unsupported,
                "No Linux clipboard backend is available in this session",
            )
        })
}

impl crate::LinuxClipboard {
    pub fn tool_present(&self, backend: ClipboardBackend) -> bool {
        let program = match backend {
            ClipboardBackend::WaylandWlCopy => "wl-copy",
            ClipboardBackend::X11Xclip => "xclip",
            ClipboardBackend::X11Xsel => "xsel",
            ClipboardBackend::Fcitx5 => return crate::fcitx5::available(),
            ClipboardBackend::Native => return self.supported(),
        };
        let path = std::env::var_os("PATH").unwrap_or_else(|| "/usr/bin:/bin".into());
        executable_in_path(program, &path)
    }

    pub fn copy_text(&self, text: &str) -> Result<ClipboardBackend, BackendError> {
        let _delivery = self.session.lock();
        // Resolve capabilities before sending any bytes. A failed process or
        // D-Bus reply cannot authorize replay through another backend.
        let backend = if self.supported() {
            ClipboardBackend::Native
        } else {
            let wayland = std::env::var("WAYLAND_DISPLAY").ok();
            let x11 = std::env::var("DISPLAY").ok();
            let candidates = clipboard_candidates(wayland.as_deref(), x11.as_deref(), true);
            select_backend(candidates, |backend| self.tool_present(backend))?
        };
        match backend {
            ClipboardBackend::WaylandWlCopy => {
                run_clipboard_tool("wl-copy", &["--type", "text/plain;charset=utf-8"], text)?
            }
            ClipboardBackend::X11Xclip => {
                run_clipboard_tool("xclip", &["-selection", "clipboard", "-in"], text)?
            }
            ClipboardBackend::X11Xsel => {
                run_clipboard_tool("xsel", &["--clipboard", "--input"], text)?
            }
            ClipboardBackend::Fcitx5 => crate::fcitx5::publish_clipboard(text)?,
            ClipboardBackend::Native => {
                self.write_text(text, crate::clipboard::WriteGuard::Explicit)?
                    .ok_or_else(|| {
                        BackendError::new(
                            BackendErrorCode::Unsupported,
                            "native clipboard service unavailable",
                        )
                    })?;
            }
        }
        Ok(backend)
    }
}

fn read_tool_stdout(program: &str, args: &[&str]) -> Result<Option<String>, String> {
    let output = openless_linux_native::process::bounded_probe_output(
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
    if !has_wayland && !has_x11 {
        return Ok(None);
    }
    let path = std::env::var_os("PATH").unwrap_or_else(|| "/usr/bin:/bin".into());
    let (program, args) = [
        (has_wayland, "wl-paste", &["--primary", "--no-newline"][..]),
        (has_x11, "xclip", &["-o", "-selection", "primary"][..]),
        (has_x11, "xsel", &["--primary", "--output"][..]),
    ]
    .into_iter()
    .find(|(enabled, program, _)| *enabled && executable_in_path(program, &path))
    .map(|(_, program, args)| (program, args))
    .ok_or_else(|| {
        BackendError::new(
            BackendErrorCode::Unsupported,
            "PRIMARY selection reader unavailable",
        )
    })?;
    read_tool_stdout(program, args)
        .map_err(|error| BackendError::new(BackendErrorCode::Unsupported, error))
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
    fn capabilities_choose_one_backend_before_publication() {
        let choices = clipboard_candidates(Some("wayland-0"), Some(":0"), true);
        assert_eq!(
            select_backend(choices.clone(), |candidate| match candidate {
                ClipboardBackend::WaylandWlCopy => false,
                ClipboardBackend::X11Xclip => true,
                _ => panic!("must stop after the first available backend"),
            })
            .unwrap(),
            ClipboardBackend::X11Xclip
        );
        assert_eq!(
            select_backend(choices, |_| false).unwrap_err().code,
            BackendErrorCode::Unsupported
        );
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
    fn pure_headless_without_display_or_fcitx5_reports_no_candidates() {
        assert!(clipboard_candidates(None, None, false).is_empty());
        assert!(clipboard_candidates(Some("  "), Some(""), false).is_empty());
    }
}
