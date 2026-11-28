//! Multi-API Linux active-window program detection (metadata only; never reads
//! window titles or document contents).
//!
//! Fallback order:
//! 1. Hyprland (`hyprctl activewindow -j`, when `HYPRLAND_INSTANCE_SIGNATURE` is set)
//! 2. Sway (`swaymsg -t get_tree`, when `SWAYSOCK` is set)
//! 3. X11 (`_NET_ACTIVE_WINDOW` -> `_NET_WM_PID` / `WM_CLASS` via `dlopen("libX11.so.6")`)
use std::ffi::{c_char, c_int, c_long, c_uchar, c_ulong, c_void, CStr};
use std::process::{Command, Stdio};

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
    let output = Command::new("hyprctl")
        .args(["activewindow", "-j"])
        .stdin(Stdio::null())
        .stderr(Stdio::null())
        .output()
        .ok()?;
    if !output.status.success() {
        return None;
    }
    parse_hyprland_activewindow(&String::from_utf8_lossy(&output.stdout), exe_name_for_pid)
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
    let output = Command::new("swaymsg")
        .args(["-t", "get_tree"])
        .stdin(Stdio::null())
        .stderr(Stdio::null())
        .output()
        .ok()?;
    if !output.status.success() {
        return None;
    }
    parse_sway_tree(&String::from_utf8_lossy(&output.stdout), exe_name_for_pid)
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
