use openless_core::app_style_routing::InputApp;
use serde_json::Value;
use std::io::Read;
use std::os::fd::AsRawFd;
use std::os::unix::process::CommandExt;
use std::process::{Child, Command, Stdio};
use std::time::{Duration, Instant};

const PROBE_TIMEOUT: Duration = Duration::from_millis(250);
const PROBE_MAX_BYTES: usize = 1024 * 1024;

fn bounded_probe(command: &mut Command, timeout: Duration, limit: usize) -> Option<Vec<u8>> {
    let output = bounded_probe_output(command, timeout, limit)?;
    output.status.success().then_some(output.stdout)
}

pub(crate) fn bounded_probe_output(
    command: &mut Command,
    timeout: Duration,
    limit: usize,
) -> Option<std::process::Output> {
    struct ProbeChild(Child, bool);
    impl Drop for ProbeChild {
        fn drop(&mut self) {
            if !self.1 {
                unsafe {
                    libc::kill(-(self.0.id() as i32), libc::SIGKILL);
                }
                let _ = self.0.wait();
            }
        }
    }
    let deadline = Instant::now() + timeout;
    let mut child = ProbeChild(
        command
            .stdin(Stdio::null())
            .stdout(Stdio::piped())
            .stderr(Stdio::null())
            .process_group(0)
            .spawn()
            .ok()?,
        false,
    );
    let mut stdout = child.0.stdout.take()?;
    let fd = stdout.as_raw_fd();
    let flags = unsafe { libc::fcntl(fd, libc::F_GETFL) };
    if flags < 0 || unsafe { libc::fcntl(fd, libc::F_SETFL, flags | libc::O_NONBLOCK) } < 0 {
        return None;
    }
    let mut output = Vec::new();
    let mut eof = false;
    loop {
        if Instant::now() >= deadline {
            return None;
        }
        if !eof {
            let mut buffer = [0; 4096];
            match stdout.read(&mut buffer) {
                Ok(0) => eof = true,
                Ok(count) => {
                    if count > limit.saturating_sub(output.len()) {
                        return None;
                    }
                    output.extend_from_slice(&buffer[..count]);
                    continue;
                }
                Err(error) if error.kind() == std::io::ErrorKind::WouldBlock => {}
                Err(error) if error.kind() == std::io::ErrorKind::Interrupted => continue,
                Err(_) => return None,
            }
        }
        if eof {
            if let Some(status) = child.0.try_wait().ok()? {
                child.1 = true;
                return Some(std::process::Output {
                    status,
                    stdout: output,
                    stderr: Vec::new(),
                });
            }
        }
        let mut pollfd = libc::pollfd {
            fd: if eof { -1 } else { fd },
            events: libc::POLLIN,
            revents: 0,
        };
        let wait = deadline
            .saturating_duration_since(Instant::now())
            .as_millis()
            .min(10) as i32;
        unsafe {
            libc::poll(&mut pollfd, 1, wait.max(1));
        }
    }
}

#[derive(Debug, Clone, PartialEq, Eq, serde::Serialize)]
#[serde(rename_all = "camelCase")]
pub struct ActiveApp {
    pub app_id: String,
    pub app_name: String,
    pub window_title: Option<String>,
}
impl ActiveApp {
    pub(crate) fn from_metadata(
        id: Option<&str>,
        program: Option<&str>,
        name: Option<&str>,
        title: Option<&str>,
    ) -> Option<Self> {
        if [id, program].into_iter().flatten().any(is_openless) {
            return None;
        }
        let id = id
            .and_then(clean_id)
            .or_else(|| program.and_then(clean_id))?;
        let name = name
            .and_then(clean_label)
            .or_else(|| desktop_entry_name(id));
        let canonical_id = canonical_linux_app_id(id);
        Some(Self {
            app_id: format!("linux:{canonical_id}"),
            app_name: canonical_linux_app_label(&canonical_id, name.as_deref()),
            window_title: title.and_then(clean_label),
        })
    }
    pub(crate) fn input_app(&self) -> InputApp {
        InputApp {
            id: self.app_id.clone(),
            name: self.app_name.clone(),
        }
    }
}
pub(crate) fn canonical_linux_app_id(raw_id: &str) -> String {
    let trimmed = raw_id.trim();
    let without_prefix = trimmed.strip_prefix("linux:").unwrap_or(trimmed);
    let without_suffix = without_prefix
        .strip_suffix(".desktop")
        .unwrap_or(without_prefix);
    let lower = without_suffix.to_ascii_lowercase();
    match lower.as_str() {
        "google-chrome" | "google-chrome-stable" | "com.google.chrome" | "chrome" => {
            "google-chrome".to_string()
        }
        _ => lower,
    }
}

pub(crate) fn canonical_linux_app_label(id: &str, name: Option<&str>) -> String {
    let candidate = name.map(str::trim).filter(|text| !text.is_empty());
    let label_key = |value: &str| -> String {
        value
            .chars()
            .filter(|character| character.is_alphanumeric())
            .flat_map(char::to_lowercase)
            .collect()
    };
    let from_id = label_key(id) == "googlechrome";
    let from_name = candidate.is_some_and(|value| label_key(value) == "googlechrome" || value == "谷歌浏览器");
    let from_canonical_id = canonical_linux_app_id(id) == "google-chrome";
    if from_id || from_name || from_canonical_id {
        return "谷歌浏览器".to_string();
    }
    candidate
        .map(str::to_string)
        .unwrap_or_else(|| id.to_string())
}

fn id_part(id: &str) -> &str {
    let id = id.trim();
    id.strip_suffix(".desktop").unwrap_or(id)
}
fn is_openless(id: &str) -> bool {
    let id = id_part(id).to_ascii_lowercase();
    matches!(
        id.as_str(),
        "openless"
            | "openless-qt"
            | "openless-gtk"
            | "openless-cli"
            | "top.openless.openless"
    )
}
fn clean_id(id: &str) -> Option<&str> {
    let id = id_part(id);
    let lower = id.to_ascii_lowercase();
    (!id.is_empty()
        && id.len() <= 200
        && !id.starts_with('.')
        && id.chars().all(|c| c.is_alphanumeric() || "._-".contains(c))
        && !is_openless(id)
        && !matches!(
            lower.as_str(),
            "electron"
                | "node"
                | "java"
                | "webkitwebprocess"
                | "qtwebengineprocess"
                | "wayland"
                | "xwayland"
        )
        && !lower.starts_with("python"))
    .then_some(id)
}
fn clean_label(text: &str) -> Option<String> {
    let text = text.trim();
    if text.is_empty() || text.chars().any(char::is_control) {
        return None;
    }
    Some(text.chars().take(512).collect())
}
fn desktop_entry_name(id: &str) -> Option<String> {
    let home = std::env::var_os("XDG_DATA_HOME")
        .filter(|v| !v.is_empty())
        .map(std::path::PathBuf::from)
        .or_else(|| {
            std::env::var_os("HOME").map(|home| std::path::PathBuf::from(home).join(".local/share"))
        });
    let dirs = std::env::var_os("XDG_DATA_DIRS")
        .filter(|v| !v.is_empty())
        .unwrap_or_else(|| "/usr/local/share:/usr/share".into());
    for dir in home
        .into_iter()
        .chain(std::env::split_paths(&dirs))
        .filter(|dir| dir.is_absolute())
    {
        let path = dir.join("applications").join(format!("{id}.desktop"));
        if !std::fs::metadata(&path).is_ok_and(|m| m.is_file() && m.len() <= 65536) {
            continue;
        }
        let Ok(file) = std::fs::File::open(path) else {
            continue;
        };
        let mut bytes = Vec::new();
        if file.take(65537).read_to_end(&mut bytes).is_err() || bytes.len() > 65536 {
            continue;
        }
        if let Ok(text) = std::str::from_utf8(&bytes) {
            if let Some(name) = desktop_name(text) {
                return Some(name);
            }
        }
    }
    None
}
fn desktop_name(text: &str) -> Option<String> {
    let mut in_entry = false;
    for line in text.lines().map(str::trim) {
        if line.starts_with('[') {
            in_entry = line == "[Desktop Entry]";
        }
        if in_entry {
            if let Some(name) = line.strip_prefix("Name=").and_then(clean_label) {
                return Some(name);
            }
        }
    }
    None
}

pub fn window_inventory() -> Option<Vec<crate::foreign_toplevel::WindowIdentity>> { crate::foreign_toplevel::inventory() }
pub fn detect_active_program() -> Option<String> {
    detect_active_input_app().and_then(|app| app.id.strip_prefix("linux:").map(str::to_owned))
}
pub fn detect_active_input_app() -> Option<InputApp> {
    detect_active_app(false).map(|app| app.input_app())
}
pub(crate) fn input_app_from_program(program: &str) -> Option<InputApp> {
    ActiveApp::from_metadata(None, Some(program), None, None).map(|app| app.input_app())
}
pub fn active_app_metadata(access: &crate::TextAccess) -> Option<ActiveApp> {
    // Confirmed focus fallback: 1 fcitx5 -> 2 AT-SPI2 -> 4 foreign-toplevel/
    // xdg-activation (compositor) -> 3 PRIMARY (no app identity; handled by
    // selection capture, not here).
    detect_fcitx()
        .or_else(|| access.focused_app(true))
        .or_else(|| detect_foreign_toplevel_fallback(true))
        .or_else(|| detect_compositor(true))
}
pub(crate) fn active_input_app(access: &crate::TextAccess) -> Option<InputApp> {
    detect_fcitx()
        .or_else(|| access.focused_app(false))
        .or_else(|| detect_foreign_toplevel_fallback(false))
        .or_else(|| detect_compositor(false))
        .map(|app| app.input_app())
}
fn detect_active_app(include_title: bool) -> Option<ActiveApp> {
    detect_fcitx()
        .or_else(|| detect_foreign_toplevel_fallback(include_title))
        .or_else(|| detect_compositor(include_title))
}
/// Step 4: ext-foreign-toplevel-list inventory + xdg-activation presence.
/// The inventory carries no focus flag, so it can only identify a plausible
/// focused app when exactly one non-OpenLess toplevel exists; otherwise it
/// must not guess. Compositor probes (Hyprland/sway/GNOME/X11) remain the
/// authoritative fallback after this step.
fn detect_foreign_toplevel_fallback(include_title: bool) -> Option<ActiveApp> {
    let (has_list, has_activation) = crate::foreign_toplevel::protocols()?;
    if !has_list && !has_activation { return None; }
    let windows = crate::foreign_toplevel::inventory()?;
    let mut candidates = windows.iter().filter(|w| !is_openless(&w.app_id));
    let only = candidates.next()?;
    if candidates.next().is_some() { return None; }
    let _ = include_title;
    ActiveApp::from_metadata(Some(&only.app_id), None, None, None)
}
/// Confirmed focus/selection fallback order (documented for tests/callers):
/// 1 fcitx5, 2 AT-SPI2, 4 foreign-toplevel/xdg-activation, 3 PRIMARY.
pub(crate) const FOCUS_FALLBACK_ORDER: [&str; 4] = ["fcitx5", "atspi2", "foreign-toplevel/xdg-activation", "primary"];
/// Confirmed insertion order:
/// fcitx5 -> RemoteDesktop -> AT-SPI -> IBus -> synthetic Ctrl+V.
pub(crate) const INSERTION_ORDER: [&str; 5] = ["fcitx5", "remoteDesktop", "atspi", "ibus", "syntheticCtrlV"];
#[cfg(test)]
mod priority_tests {
    use super::*;
    #[test]
    fn confirmed_orders_are_stable_literals() {
        assert_eq!(FOCUS_FALLBACK_ORDER, ["fcitx5", "atspi2", "foreign-toplevel/xdg-activation", "primary"]);
        assert_eq!(INSERTION_ORDER, ["fcitx5", "remoteDesktop", "atspi", "ibus", "syntheticCtrlV"]);
    }
}
fn detect_fcitx() -> Option<ActiveApp> {
    let program = crate::fcitx5::focused_input_program()?;
    ActiveApp::from_metadata(None, Some(&program), None, None)
}
fn has_env(key: &str) -> bool {
    std::env::var(key).is_ok_and(|s| !s.trim().is_empty())
}
fn detect_compositor(include_title: bool) -> Option<ActiveApp> {
    if has_env("HYPRLAND_INSTANCE_SIGNATURE") {
        if let Some(output) = bounded_probe(
            Command::new("hyprctl").args(["activewindow", "-j"]),
            PROBE_TIMEOUT,
            PROBE_MAX_BYTES,
        ) {
            if let Some(app) = serde_json::from_slice(&output)
                .ok()
                .and_then(|window| parse_hyprland(window, include_title, exe_name_for_pid))
            {
                return Some(app);
            }
        }
    }
    if has_env("NIRI_SOCKET") {
        if let Some(output) = bounded_probe(Command::new("niri").args(["msg","-j","focused-window"]),PROBE_TIMEOUT,PROBE_MAX_BYTES) {
            if let Some(app) = serde_json::from_slice(&output).ok().and_then(|window| parse_niri(window,include_title,exe_name_for_pid)) { return Some(app); }
        }
    }
    if has_env("SWAYSOCK") {
        if let Some(output) = bounded_probe(
            Command::new("swaymsg").args(["-r", "-t", "get_tree"]),
            PROBE_TIMEOUT,
            PROBE_MAX_BYTES,
        ) {
            if let Some(app) = serde_json::from_slice(&output)
                .ok()
                .and_then(|tree| parse_sway(tree, include_title, exe_name_for_pid))
            {
                return Some(app);
            }
        }
    }
    if has_env("WAYLAND_DISPLAY") || std::env::var("XDG_SESSION_TYPE").is_ok_and(|s| s == "wayland")
    {
        return std::env::var("XDG_CURRENT_DESKTOP")
            .ok()
            .filter(|value| {
                value
                    .split(':')
                    .any(|part| part.eq_ignore_ascii_case("gnome"))
            })
            .and_then(|_| detect_gnome(include_title));
    }
    if has_env("DISPLAY") {
        return detect_x11(include_title);
    }
    None
}
fn exe_name_for_pid(pid: u32) -> Option<String> {
    if pid == 0 {
        return None;
    }
    if pid == std::process::id() {
        return Some("openless".into());
    }
    std::fs::read_link(format!("/proc/{pid}/exe"))
        .ok()?
        .file_name()
        .map(|name| name.to_string_lossy().into_owned())
}
fn window_program(value: &Value, lookup: impl Fn(u32) -> Option<String>) -> Option<String> {
    lookup(value["pid"].as_u64()?.try_into().ok()?)
}
fn parse_hyprland(
    value: Value,
    title: bool,
    lookup: impl Fn(u32) -> Option<String>,
) -> Option<ActiveApp> {
    let id = [value["initialClass"].as_str(), value["class"].as_str()]
        .into_iter()
        .flatten()
        .find(|candidate| clean_id(candidate).is_some() || is_openless(candidate));
    let program = window_program(&value, lookup);
    ActiveApp::from_metadata(
        id,
        program.as_deref(),
        None,
        title.then(|| value["title"].as_str()).flatten(),
    )
}
fn parse_niri(value: Value, title: bool, lookup: impl Fn(u32) -> Option<String>) -> Option<ActiveApp> {
    if !value.is_object() || value["is_focused"].as_bool() == Some(false) { return None; }
    let program = window_program(&value,lookup);
    ActiveApp::from_metadata(value["app_id"].as_str(),program.as_deref(),None,
        title.then(|| value["title"].as_str()).flatten())
}
fn parse_sway(
    value: Value,
    title: bool,
    lookup: impl Fn(u32) -> Option<String>,
) -> Option<ActiveApp> {
    fn focused(node: &Value) -> Option<&Value> {
        for child in ["nodes", "floating_nodes"]
            .into_iter()
            .filter_map(|k| node[k].as_array())
            .flatten()
        {
            if let Some(found) = focused(child) {
                return Some(found);
            }
        }
        (node["focused"].as_bool() == Some(true)
            && (node["pid"].is_number()
                || node["app_id"].is_string()
                || node["window_properties"].is_object()))
        .then_some(node)
    }
    let node = focused(&value)?;
    let id = [
        node["app_id"].as_str(),
        node["window_properties"]["class"].as_str(),
        node["window_properties"]["instance"].as_str(),
    ]
    .into_iter()
    .flatten()
    .find(|candidate| clean_id(candidate).is_some() || is_openless(candidate));
    let program = window_program(node, lookup);
    ActiveApp::from_metadata(
        id,
        program.as_deref(),
        None,
        title.then(|| node["name"].as_str()).flatten(),
    )
}
fn detect_gnome(include_title: bool) -> Option<ActiveApp> {
    type Apps = std::collections::HashMap<String, dbus::arg::PropMap>;
    type Windows = std::collections::HashMap<u64, dbus::arg::PropMap>;
    use dbus::blocking::BlockingSender;
    let connection = dbus::blocking::Connection::new_session().ok()?;
    let query = |method| {
        let mut message = dbus::Message::new_method_call(
            "org.gnome.Shell.Introspect",
            "/org/gnome/Shell/Introspect",
            "org.gnome.Shell.Introspect",
            method,
        )
        .ok()?;
        message.set_auto_start(false);
        connection
            .send_with_reply_and_block(message, PROBE_TIMEOUT)
            .ok()
    };
    if include_title {
        let windows = query("GetWindows")?.read1::<Windows>().ok()?;
        return gnome_focused_window(windows.values());
    }
    let apps = query("GetRunningApplications")?.read1::<Apps>().ok()?;
    let mut active = apps.iter().filter(|(_, properties)| {
        dbus::arg::prop_cast::<Vec<String>>(properties, "active-on-seats")
            .is_some_and(|seats| seats.iter().any(|seat| seat == "seat0"))
    });
    let (id, _) = active.next()?;
    if active.next().is_some() {
        return None;
    }
    ActiveApp::from_metadata(Some(id), None, None, None)
}
fn gnome_focused_window<'a>(
    windows: impl IntoIterator<Item = &'a dbus::arg::PropMap>,
) -> Option<ActiveApp> {
    let mut focused = windows
        .into_iter()
        .filter(|props| dbus::arg::prop_cast::<bool>(props, "has-focus") == Some(&true));
    let props = focused.next()?;
    if focused.next().is_some() {
        return None;
    }
    let get = |key| dbus::arg::prop_cast::<String>(props, key).map(String::as_str);
    ActiveApp::from_metadata(get("app-id"), get("wm-class"), None, get("title"))
}

#[cfg(test)]
mod niri_tests {
    use super::*;
    #[test]
    fn focused_niri_identity_is_bounded_and_title_is_opt_in() {
        let value = serde_json::json!({"id":9,"app_id":"org.gnome.TextEditor","pid":42,"title":"private document","is_focused":true});
        let app = parse_niri(value.clone(),false,|_|Some("editor".into())).unwrap();
        assert_eq!(app.app_id,"linux:org.gnome.texteditor"); assert!(app.window_title.is_none());
        assert_eq!(parse_niri(value,true,|_|None).unwrap().window_title.as_deref(),Some("private document"));
        for value in [serde_json::json!(null),serde_json::json!({}),serde_json::json!({"app_id":"electron"}),serde_json::json!({"app_id":"org.editor","is_focused":false}),serde_json::json!({"app_id":"OpenLess"})] {
            assert!(parse_niri(value,false,|_|None).is_none());
        }
    }
}
#[cfg(feature = "x11-clipboard")]
fn detect_x11(title: bool) -> Option<ActiveApp> {
    use x11rb::connection::Connection;
    use x11rb::protocol::xproto::{AtomEnum, ConnectionExt};
    let (connection, screen) = x11rb::connect(None).ok()?;
    let root = connection.setup().roots.get(screen)?.root;
    let atom = |name: &[u8]| {
        connection
            .intern_atom(true, name)
            .ok()?
            .reply()
            .ok()
            .map(|a| a.atom)
            .filter(|a| *a != 0)
    };
    let get = |window, property, kind| {
        connection
            .get_property(false, window, property, kind, 0, 1024)
            .ok()?
            .reply()
            .ok()
            .filter(|r| r.bytes_after == 0)
    };
    let active_atom = atom(b"_NET_ACTIVE_WINDOW");
    let focus = || {
        active_atom
            .and_then(|a| get(root, a, AtomEnum::WINDOW.into())?.value32()?.next())
            .filter(|id| *id > 1 && *id != root)
            .or_else(|| {
                connection
                    .get_input_focus()
                    .ok()?
                    .reply()
                    .ok()
                    .map(|r| r.focus)
                    .filter(|id| *id > 1 && *id != root)
            })
    };
    let first = focus()?;
    let mut window = first;
    for _ in 0..8 {
        let class = get(window, AtomEnum::WM_CLASS.into(), AtomEnum::STRING.into())
            .and_then(|r| wm_class(&r.value));
        let gtk_id = atom(b"_GTK_APPLICATION_ID")
            .and_then(|a| get(window, a, AtomEnum::ANY.into()))
            .and_then(|r| String::from_utf8(r.value).ok());
        let program = atom(b"_NET_WM_PID")
            .and_then(|a| get(window, a, AtomEnum::CARDINAL.into())?.value32()?.next())
            .and_then(exe_name_for_pid);
        let id = gtk_id
            .as_deref()
            .filter(|id| clean_id(id).is_some() || is_openless(id))
            .or(class.as_deref());
        if [id, program.as_deref()]
            .into_iter()
            .flatten()
            .any(is_openless)
        {
            return None;
        }
        if id.is_some() || program.is_some() {
            let name = if title {
                atom(b"_NET_WM_NAME")
                    .and_then(|a| get(window, a, atom(b"UTF8_STRING")?))
                    .and_then(|r| String::from_utf8(r.value).ok())
                    .filter(|s| clean_label(s).is_some())
                    .or_else(|| {
                        get(window, AtomEnum::WM_NAME.into(), AtomEnum::STRING.into())
                            .map(|r| r.value.into_iter().map(char::from).collect())
                    })
            } else {
                None
            };
            if let Some(app) =
                ActiveApp::from_metadata(id, program.as_deref(), None, name.as_deref())
            {
                return (focus()? == first).then_some(app);
            }
        }
        window = connection.query_tree(window).ok()?.reply().ok()?.parent;
        if window == 0 || window == root {
            break;
        }
    }
    None
}
#[cfg(not(feature = "x11-clipboard"))]
fn detect_x11(_: bool) -> Option<ActiveApp> {
    None
}
#[cfg(any(feature = "x11-clipboard", test))]
fn wm_class(bytes: &[u8]) -> Option<String> {
    let mut fields = bytes.split(|byte| *byte == 0);
    let instance = fields.next().and_then(|v| std::str::from_utf8(v).ok());
    let class = fields.next().and_then(|v| std::str::from_utf8(v).ok());
    [class, instance]
        .into_iter()
        .flatten()
        .find(|id| clean_id(id).is_some() || is_openless(id))
        .map(str::to_owned)
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;

    #[test]
    fn probe_bounds_missing_failed_hung_and_oversized_helpers() {
        let timeout = Duration::from_millis(100);
        assert_eq!(
            bounded_probe(
                Command::new("/bin/sh").args(["-c", "printf ok"]),
                Duration::from_secs(2),
                64
            )
            .unwrap(),
            b"ok"
        );
        assert!(bounded_probe(&mut Command::new("/openless-missing-probe"), timeout, 64).is_none());
        for script in [
            "exit 1",
            "exec sleep 20",
            "sleep 20 & exit 0",
            "exec 1>&-; exec sleep 20",
            "while :; do printf '0123456789'; done",
        ] {
            let start = Instant::now();
            assert!(
                bounded_probe(Command::new("/bin/sh").args(["-c", script]), timeout, 64).is_none()
            );
            assert!(start.elapsed() < Duration::from_secs(2));
        }
    }
    #[test]
    fn compositor_identity_beats_wrappers_and_title_is_opt_in() {
        let window = json!({"initialClass":" ","class":"org.example.Editor.desktop","pid":4242,"title":"Private document"});
        let app = parse_hyprland(window.clone(), false, |_| Some("electron".into())).unwrap();
        assert_eq!(app.app_id, "linux:org.example.editor");
        assert_eq!(app.window_title, None);
        assert_eq!(
            parse_hyprland(window, true, |_| None)
                .unwrap()
                .window_title
                .as_deref(),
            Some("Private document")
        );
    }
    #[test]
    fn floating_xwayland_identity_falls_through_empty_fields() {
        let sway = json!({"nodes":[{"focused":true}],"floating_nodes":[{"focused":true,"app_id":"", "window_properties":{"class":"","instance":"code"},"name":"Editor"}]});
        let app = parse_sway(sway, true, |_| None).unwrap();
        assert_eq!(app.app_id, "linux:code");
        assert_eq!(app.window_title.as_deref(), Some("Editor"));
        assert_eq!(wm_class(b"renderer\0Code\0").as_deref(), Some("Code"));
        assert_eq!(wm_class(b"code\0\0").as_deref(), Some("code"));
    }
    #[test]
    fn gnome_title_is_from_the_unique_focused_window() {
        use dbus::arg::Variant;
        let window = |focus: bool, title: &str| {
            dbus::arg::PropMap::from([
                (
                    "has-focus".into(),
                    Variant(Box::new(focus) as Box<dyn dbus::arg::RefArg>),
                ),
                (
                    "app-id".into(),
                    Variant(Box::new("org.gnome.TextEditor.desktop".to_owned())
                        as Box<dyn dbus::arg::RefArg>),
                ),
                (
                    "title".into(),
                    Variant(Box::new(title.to_owned()) as Box<dyn dbus::arg::RefArg>),
                ),
            ])
        };
        let (focused, background) = (
            window(true, "Focused File"),
            window(false, "Background File"),
        );
        let app = gnome_focused_window([&background, &focused]).unwrap();
        assert_eq!(app.app_id, "linux:org.gnome.texteditor");
        assert_eq!(app.window_title.as_deref(), Some("Focused File"));
        assert!(gnome_focused_window([&focused, &focused]).is_none());
    }
    #[test]
    fn chrome_identity_variants_canonicalize_to_one_app() {
        for (id, name, expected_id) in [
            (Some("google-chrome"), None, "linux:google-chrome"),
            (Some("Google-chrome"), None, "linux:google-chrome"),
            (Some("com.google.Chrome"), None, "linux:google-chrome"),
            (Some("google-chrome-stable"), None, "linux:google-chrome"),
            (Some("Google Chrome"), None, "linux:google-chrome"),
        ] {
            let program = if id == Some("Google Chrome") { Some("google-chrome") } else { None };
            let app = ActiveApp::from_metadata(id, program, name, None).unwrap();
            assert_eq!(app.app_id, expected_id);
            assert_eq!(app.app_name, "谷歌浏览器");
        }
        let localized = ActiveApp::from_metadata(
            Some("google-chrome"),
            None,
            Some("谷歌浏览器"),
            None,
        )
        .unwrap();
        assert_eq!(localized.app_name, "谷歌浏览器");
        let chromium = ActiveApp::from_metadata(Some("chromium"), None, None, None).unwrap();
        assert_eq!(chromium.app_id, "linux:chromium");
        assert_ne!(chromium.app_name, "谷歌浏览器");
    }

    #[test]
    fn normalize_metadata_without_guessing_from_titles_or_executables() {
        for name in [
            "openless-qt",
            "openless-gtk",
            "top.openless.OpenLess.desktop",
            "electron",
            "python3.12",
            "../program",
        ] {
            assert!(input_app_from_program(name).is_none());
        }
        assert!(
            ActiveApp::from_metadata(Some("org.editor"), Some("openless-qt"), None, None).is_none()
        );
        let app = ActiveApp::from_metadata(
            Some(" Code.desktop "),
            Some("node"),
            Some(" Visual Studio Code "),
            Some("invalid\0title"),
        )
        .unwrap();
        assert_eq!(app.app_id, "linux:code");
        assert_eq!(app.app_name, "Visual Studio Code");
        assert!(app.window_title.is_none());
        assert_eq!(
            desktop_name("[Desktop Action Run]\nName=Wrong\n[Desktop Entry]\nName=Firefox"),
            Some("Firefox".into())
        );
    }
}
