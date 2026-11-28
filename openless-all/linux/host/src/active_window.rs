//! Multi-API Linux active-window program detection (metadata only; never reads
//! window titles or document contents).
//!
//! Fallback order:
//! 1. Hyprland (`hyprctl activewindow -j`, when `HYPRLAND_INSTANCE_SIGNATURE` is set)
//! 2. Sway (`swaymsg -t get_tree`, when `SWAYSOCK` is set)
//! 3. X11 (`_NET_ACTIVE_WINDOW` -> `_NET_WM_PID` / `WM_CLASS` via `dlopen("libX11.so.6")`)
use std::ffi::{c_char, c_int, c_long, c_uchar, c_ulong, c_void, CStr};
use std::io::Read;
use std::os::fd::AsRawFd;
use std::os::unix::process::CommandExt;
use std::process::{Child, Command, Stdio};
use std::time::{Duration, Instant};

const PROBE_TIMEOUT: Duration = Duration::from_millis(250);
const PROBE_MAX_BYTES: usize = 1024 * 1024;

/// Probe tools are optional: a hung compositor client must not stall recording.
/// A private process group also bounds descendants holding the stdout pipe open.
fn bounded_probe(command: &mut Command, timeout: Duration, limit: usize) -> Option<Vec<u8>> {
    let output = bounded_probe_output(command, timeout, limit)?;
    output.status.success().then_some(output.stdout)
}

pub(crate) fn bounded_probe_output(command: &mut Command, timeout: Duration, limit: usize) -> Option<std::process::Output> {
    struct ProbeChild(Child, bool);
    impl Drop for ProbeChild {
        fn drop(&mut self) {
            // Only the group created for this probe, never the desktop/IME.
            if !self.1 {
                unsafe { libc::kill(-(self.0.id() as i32), libc::SIGKILL); }
                let _ = self.0.wait();
            }
        }
    }
    let deadline = Instant::now() + timeout;
    let mut child = ProbeChild(command.stdin(Stdio::null()).stdout(Stdio::piped())
        .stderr(Stdio::null()).process_group(0).spawn().ok()?, false);
    let mut stdout = child.0.stdout.take()?;
    let fd = stdout.as_raw_fd();
    let flags = unsafe { libc::fcntl(fd, libc::F_GETFL) };
    if flags < 0 || unsafe { libc::fcntl(fd, libc::F_SETFL, flags | libc::O_NONBLOCK) } < 0 { return None; }
    let mut output = Vec::new();
    let mut eof = false;
    loop {
        if Instant::now() >= deadline { return None; }
        if !eof {
            let mut buffer = [0; 4096];
            match stdout.read(&mut buffer) {
                Ok(0) => eof = true,
                Ok(count) => {
                    if count > limit.saturating_sub(output.len()) { return None; }
                    output.extend_from_slice(&buffer[..count]);
                    continue;
                }
                Err(error) if error.kind() == std::io::ErrorKind::WouldBlock => {},
                Err(error) if error.kind() == std::io::ErrorKind::Interrupted => continue,
                Err(_) => return None,
            }
        }
        if eof {
            if let Some(status) = child.0.try_wait().ok()? {
                child.1 = true;
                return Some(std::process::Output { status, stdout: output, stderr: Vec::new() });
            }
        }
        let mut pollfd = libc::pollfd { fd: if eof { -1 } else { fd }, events: libc::POLLIN, revents: 0 };
        let wait = deadline.saturating_duration_since(Instant::now()).as_millis().min(10) as i32;
        unsafe { libc::poll(&mut pollfd, 1, wait.max(1)); }
    }
}

use openless_core::app_style_routing::InputApp;

/// Resolves the executable/program name of the currently focused application
/// across Hyprland, Sway, and X11 sessions. Never reads window titles.
pub fn detect_active_program() -> Option<String> {
    if std::env::var_os("HYPRLAND_INSTANCE_SIGNATURE").is_some() {
        if let Some(program) = detect_hyprland_program() {
            return Some(program);
        }
    }
    if std::env::var_os("SWAYSOCK").is_some() {
        if let Some(program) = detect_sway_program() {
            return Some(program);
        }
    }
    if std::env::var("DISPLAY")
        .ok()
        .is_some_and(|value| !value.trim().is_empty())
    {
        if let Some(program) = detect_x11_program() {
            return Some(program);
        }
    }
    None
}

/// Returns a classified `linux:<program>` identity for automatic app-style routing,
/// filtering out OpenLess itself and generic runtime wrappers.
pub fn detect_active_input_app() -> Option<InputApp> {
    let program = detect_active_program()?;
    input_app_from_program(&program)
}

pub(crate) fn input_app_from_program(program: &str) -> Option<InputApp> {
    let trimmed = program.trim();
    if trimmed.is_empty() {
        return None;
    }
    let lower = trimmed.to_ascii_lowercase();
    if matches!(
        lower.as_str(),
        "openless" | "openless-qt" | "openless-gtk" | "openless-linux-web" | "electron" | "node" | "java"
    ) || lower.starts_with("python")
    {
        return None;
    }
    Some(InputApp {
        id: format!("linux:{trimmed}"),
        name: trimmed.to_string(),
    })
}

fn exe_name_for_pid(pid: u32) -> Option<String> {
    if pid == 0 || pid == std::process::id() {
        return None;
    }
    std::fs::read_link(format!("/proc/{pid}/exe"))
        .ok()
        .and_then(|path| path.file_name().map(|name| name.to_string_lossy().into_owned()))
        .filter(|name| !name.is_empty())
}

fn detect_hyprland_program() -> Option<String> {
    let output = bounded_probe(Command::new("hyprctl").args(["activewindow", "-j"]), PROBE_TIMEOUT, PROBE_MAX_BYTES)?;
    parse_hyprland_activewindow(std::str::from_utf8(&output).ok()?, exe_name_for_pid)
}

fn parse_hyprland_activewindow(
    json_text: &str,
    pid_lookup: impl Fn(u32) -> Option<String>,
) -> Option<String> {
    let value: serde_json::Value = serde_json::from_str(json_text).ok()?;
    if let Some(pid) = value.get("pid").and_then(serde_json::Value::as_u64) {
        if let Some(program) = u32::try_from(pid).ok().and_then(pid_lookup) {
            return Some(program);
        }
    }
    value
        .get("initialClass")
        .or_else(|| value.get("class"))
        .and_then(serde_json::Value::as_str)
        .map(str::trim)
        .filter(|s| !s.is_empty())
        .map(str::to_string)
}

fn detect_sway_program() -> Option<String> {
    let output = bounded_probe(Command::new("swaymsg").args(["-r", "-t", "get_tree"]), PROBE_TIMEOUT, PROBE_MAX_BYTES)?;
    parse_sway_tree(std::str::from_utf8(&output).ok()?, exe_name_for_pid)
}

fn parse_sway_tree(
    json_text: &str,
    pid_lookup: impl Fn(u32) -> Option<String>,
) -> Option<String> {
    let root: serde_json::Value = serde_json::from_str(json_text).ok()?;
    let focused = find_focused_sway_node(&root)?;
    if let Some(pid) = focused.get("pid").and_then(serde_json::Value::as_u64) {
        if let Some(program) = u32::try_from(pid).ok().and_then(pid_lookup) {
            return Some(program);
        }
    }
    focused
        .get("app_id")
        .and_then(serde_json::Value::as_str)
        .or_else(|| {
            focused
                .get("window_properties")
                .and_then(|props| props.get("class").or_else(|| props.get("instance")))
                .and_then(serde_json::Value::as_str)
        })
        .map(str::trim)
        .filter(|s| !s.is_empty())
        .map(str::to_string)
}

fn find_focused_sway_node(node: &serde_json::Value) -> Option<&serde_json::Value> {
    if node.get("focused").and_then(serde_json::Value::as_bool) == Some(true)
        && (node.get("pid").is_some() || node.get("app_id").is_some())
    {
        return Some(node);
    }
    for key in ["nodes", "floating_nodes"] {
        if let Some(children) = node.get(key).and_then(serde_json::Value::as_array) {
            for child in children {
                if let Some(found) = find_focused_sway_node(child) {
                    return Some(found);
                }
            }
        }
    }
    None
}

fn detect_x11_program() -> Option<String> {
    type XOpenDisplayFn = unsafe extern "C" fn(*const c_char) -> *mut c_void;
    type XCloseDisplayFn = unsafe extern "C" fn(*mut c_void) -> c_int;
    type XDefaultRootWindowFn = unsafe extern "C" fn(*mut c_void) -> c_ulong;
    type XInternAtomFn = unsafe extern "C" fn(*mut c_void, *const c_char, c_int) -> c_ulong;
    type XGetWindowPropertyFn = unsafe extern "C" fn(
        *mut c_void,
        c_ulong,
        c_ulong,
        c_long,
        c_long,
        c_int,
        c_ulong,
        *mut c_ulong,
        *mut c_int,
        *mut c_ulong,
        *mut c_ulong,
        *mut *mut c_uchar,
    ) -> c_int;
    type XFreeFn = unsafe extern "C" fn(*mut c_void) -> c_int;

    unsafe {
        let handle = libc::dlopen(c"libX11.so.6".as_ptr(), libc::RTLD_LAZY | libc::RTLD_LOCAL);
        if handle.is_null() {
            return None;
        }
        macro_rules! sym {
            ($name:literal, $ty:ty) => {{
                let ptr = libc::dlsym(handle, $name.as_ptr());
                if ptr.is_null() {
                    libc::dlclose(handle);
                    return None;
                }
                std::mem::transmute::<*mut c_void, $ty>(ptr)
            }};
        }
        let open_display = sym!(c"XOpenDisplay", XOpenDisplayFn);
        let close_display = sym!(c"XCloseDisplay", XCloseDisplayFn);
        let default_root = sym!(c"XDefaultRootWindow", XDefaultRootWindowFn);
        let intern_atom = sym!(c"XInternAtom", XInternAtomFn);
        let get_prop = sym!(c"XGetWindowProperty", XGetWindowPropertyFn);
        let xfree = sym!(c"XFree", XFreeFn);

        let display = open_display(std::ptr::null());
        if display.is_null() {
            libc::dlclose(handle);
            return None;
        }
        let result = (|| -> Option<String> {
            let root = default_root(display);
            let active_atom = intern_atom(display, c"_NET_ACTIVE_WINDOW".as_ptr(), 1);
            if active_atom == 0 {
                return None;
            }
            let (mut actual_type, mut actual_format, mut nitems, mut bytes_after) = (0, 0, 0, 0);
            let mut prop: *mut c_uchar = std::ptr::null_mut();
            let status = get_prop(
                display,
                root,
                active_atom,
                0,
                1,
                0,
                0, // AnyPropertyType
                &mut actual_type,
                &mut actual_format,
                &mut nitems,
                &mut bytes_after,
                &mut prop,
            );
            if status != 0 || prop.is_null() || nitems == 0 || actual_format != 32 {
                if !prop.is_null() {
                    xfree(prop.cast());
                }
                return None;
            }
            let active_window = *(prop as *const c_ulong);
            xfree(prop.cast());
            if active_window == 0 {
                return None;
            }

            // 1. Try _NET_WM_PID -> /proc/<pid>/exe
            let pid_atom = intern_atom(display, c"_NET_WM_PID".as_ptr(), 1);
            if pid_atom != 0 {
                let mut pid_prop: *mut c_uchar = std::ptr::null_mut();
                let (mut t, mut f, mut n, mut b) = (0, 0, 0, 0);
                if get_prop(
                    display,
                    active_window,
                    pid_atom,
                    0,
                    1,
                    0,
                    0,
                    &mut t,
                    &mut f,
                    &mut n,
                    &mut b,
                    &mut pid_prop,
                ) == 0
                    && !pid_prop.is_null()
                    && n > 0
                    && f == 32
                {
                    let pid = *(pid_prop as *const c_ulong) as u32;
                    xfree(pid_prop.cast());
                    if let Some(program) = exe_name_for_pid(pid) {
                        return Some(program);
                    }
                } else if !pid_prop.is_null() {
                    xfree(pid_prop.cast());
                }
            }

            // 2. Fall back to WM_CLASS instance string (null-separated instance\0class\0)
            let class_atom = intern_atom(display, c"WM_CLASS".as_ptr(), 1);
            if class_atom != 0 {
                let mut class_prop: *mut c_uchar = std::ptr::null_mut();
                let (mut t, mut f, mut n, mut b) = (0, 0, 0, 0);
                if get_prop(
                    display,
                    active_window,
                    class_atom,
                    0,
                    256,
                    0,
                    0,
                    &mut t,
                    &mut f,
                    &mut n,
                    &mut b,
                    &mut class_prop,
                ) == 0
                    && !class_prop.is_null()
                    && n > 0
                    && f == 8
                {
                    let first = CStr::from_ptr(class_prop.cast::<c_char>())
                        .to_string_lossy()
                        .trim()
                        .to_string();
                    xfree(class_prop.cast());
                    if !first.is_empty() {
                        return Some(first);
                    }
                } else if !class_prop.is_null() {
                    xfree(class_prop.cast());
                }
            }
            None
        })();
        close_display(display);
        libc::dlclose(handle);
        result
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn probe_success_missing_failure_and_output_limit() {
        assert_eq!(bounded_probe(Command::new("/bin/sh").args(["-c", "printf '{\"pid\":1}'"]), Duration::from_secs(1), 64).unwrap(), b"{\"pid\":1}");
        assert!(bounded_probe(&mut Command::new("/openless-missing-probe"), Duration::from_secs(1), 64).is_none());
        assert!(bounded_probe(Command::new("/bin/sh").args(["-c", "exit 1"]), Duration::from_secs(1), 64).is_none());
        assert!(bounded_probe(Command::new("/bin/sh").args(["-c", "while :; do printf '0123456789'; done"]), Duration::from_secs(1), 64).is_none());
    }

    #[test]
    fn probe_deadline_covers_running_process_and_inherited_stdout() {
        for script in ["exec sleep 20", "sleep 20 & exit 0", "exec 1>&-; exec sleep 20"] {
            let start = Instant::now();
            assert!(bounded_probe(Command::new("/bin/sh").args(["-c", script]), Duration::from_millis(60), 64).is_none());
            assert!(start.elapsed() < Duration::from_secs(2));
        }
    }

    #[test]
    fn timed_out_probe_is_killed_and_reaped() {
        use std::os::unix::fs::DirBuilderExt;
        let directory = std::env::temp_dir().join(format!("openless-probe-test-{}", std::process::id()));
        std::fs::DirBuilder::new().mode(0o700).create(&directory).unwrap();
        let file = directory.join("pid");
        let output = bounded_probe(Command::new("/bin/sh").args(["-c", "echo $$ > \"$OPENLESS_PROBE_PID_FILE\"; exec sleep 20"]).env("OPENLESS_PROBE_PID_FILE", &file), Duration::from_millis(100), 64);
        assert!(output.is_none());
        let pid = std::fs::read_to_string(&file).unwrap().trim().parse::<i32>().unwrap();
        let _ = std::fs::remove_file(file);
        let _ = std::fs::remove_dir(directory);
        assert_eq!(unsafe { libc::kill(pid, 0) }, -1, "probe must not survive its deadline");
        assert_eq!(std::io::Error::last_os_error().raw_os_error(), Some(libc::ESRCH));
    }

    #[test]
    fn parses_hyprland_and_sway_focused_programs_without_reading_titles() {
        let hypr = r#"{"class":"firefox","initialClass":"firefox","pid":4242,"title":"Secret Document"}"#;
        assert_eq!(
            parse_hyprland_activewindow(hypr, |pid| (pid == 4242).then(|| "firefox".into())).as_deref(),
            Some("firefox")
        );
        assert_eq!(
            parse_hyprland_activewindow(hypr, |_| None).as_deref(),
            Some("firefox")
        );

        let sway = r#"{"nodes":[{"focused":false,"nodes":[{"focused":true,"pid":777,"app_id":"org.kde.kate","name":"Secret"}]}]}"#;
        assert_eq!(
            parse_sway_tree(sway, |_| None).as_deref(),
            Some("org.kde.kate")
        );
        assert_eq!(
            parse_sway_tree(sway, |pid| (pid == 777).then(|| "kate".into())).as_deref(),
            Some("kate")
        );
    }

    #[test]
    fn filters_openless_and_generic_runtime_wrappers() {
        assert!(input_app_from_program("openless-qt").is_none());
        assert!(input_app_from_program("openless-gtk").is_none());
        assert!(input_app_from_program("electron").is_none());
        assert!(input_app_from_program("python3.12").is_none());
        let app = input_app_from_program("code").unwrap();
        assert_eq!(app.id, "linux:code");
        assert_eq!(app.name, "code");
    }
}
