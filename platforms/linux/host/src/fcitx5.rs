use std::path::{Path, PathBuf};
#[cfg(target_os = "linux")]
use std::time::Duration;

use futures_util::future::BoxFuture;
use openless_core::{
    BackendError, BackendErrorCode, InsertOutcome, InsertWriteResult, TextInserter,
    TextInsertionSession,
};

use crate::LinuxResourceLayout;

#[cfg(target_os = "linux")]
pub(crate) const DESTINATION: &str = "org.fcitx.Fcitx5";
#[cfg(target_os = "linux")]
pub(crate) const OBJECT_PATH: &str = "/openless";
#[cfg(target_os = "linux")]
pub(crate) const INTERFACE: &str = "org.fcitx.Fcitx.OpenLess1";
#[cfg(target_os = "linux")]
const TIMEOUT: Duration = Duration::from_secs(3);
#[cfg(target_os = "linux")]
const READY_TIMEOUT: Duration = Duration::from_secs(15);
#[cfg(target_os = "linux")]
const OWNER_CHANGE_GRACE: Duration = Duration::from_secs(3);
#[cfg(target_os = "linux")]
const POLL_INTERVAL: Duration = Duration::from_millis(100);
#[cfg(target_os = "linux")]
pub(crate) const CONTROLLER_PATH: &str = "/controller";
#[cfg(target_os = "linux")]
pub(crate) const CONTROLLER_INTERFACE: &str = "org.fcitx.Fcitx.Controller1";
#[cfg(target_os = "linux")]
const CONTROLLER_TIMEOUT: Duration = Duration::from_secs(2);

const REQUIRED_HOTKEY_METHODS: &[(&str, &[&str], &[&str])] = &[
    ("SetHotkeyRaw", &["u", "u"], &[]),
    ("SetQaHotkeyRaw", &["u", "u"], &[]),
    ("SetSelectionPolishHotkeyRaw", &["u", "u"], &[]),
    ("SetTranslationHotkeyRaw", &["u", "u"], &[]),
    ("SetSkipAutoStyleHotkeyRaw", &["u", "u"], &[]),
];
const REQUIRED_HOTKEY_SIGNALS: &[(&str, &[&str])] = &[
    ("DictationKeyEvent", &["u", "u", "b"]),
    ("DictationKeyCombined", &["u", "u", "b"]),
    ("QaShortcutEvent", &["u", "u", "b"]),
    ("SelectionPolishEvent", &["u", "u", "b"]),
    ("TranslationModifierEvent", &["u", "u", "b"]),
    ("SkipAutoStyleEvent", &["u", "u", "b"]),
];

#[derive(Debug, Clone, PartialEq, Eq)]
struct IntrospectedPlugin {
    loaded: bool,
    insertion_ready: bool,
    metadata_ready: bool,
    enter_finish_ready: bool,
    auto_enter_ready: bool,
    missing_hotkey_members: Vec<String>,
}

impl IntrospectedPlugin {
    fn hotkeys_ready(&self) -> bool {
        self.loaded && self.missing_hotkey_members.is_empty()
    }
}

fn missing_interface_plugin() -> IntrospectedPlugin {
    IntrospectedPlugin {
        loaded: false,
        insertion_ready: false,
        metadata_ready: false,
        enter_finish_ready: false,
        auto_enter_ready: false,
        missing_hotkey_members: vec![format!("interface:{INTERFACE}")],
    }
}

fn has_method(interface: roxmltree::Node<'_, '_>, name: &str) -> bool {
    interface
        .children()
        .any(|node| node.has_tag_name("method") && node.attribute("name") == Some(name))
}

pub(crate) fn dictation_protocol(interface: roxmltree::Node<'_, '_>) -> bool {
    has_method_signature(interface, "CaptureFocusedDictationTarget", &["s"], &["i"])
        && has_method_signature(interface, "CommitDictationTarget", &["s", "s"], &["i"])
}

fn has_method_signature(
    interface: roxmltree::Node<'_, '_>,
    name: &str,
    expected_in: &[&str],
    expected_out: &[&str],
) -> bool {
    interface.children().any(|node| {
        if !node.has_tag_name("method") || node.attribute("name") != Some(name) {
            return false;
        }
        let mut actual_in = Vec::new();
        let mut actual_out = Vec::new();
        for arg in node.children().filter(|child| child.has_tag_name("arg")) {
            let Some(arg_type) = arg.attribute("type") else {
                return false;
            };
            match arg.attribute("direction") {
                None | Some("in") => actual_in.push(arg_type),
                Some("out") => actual_out.push(arg_type),
                Some(_) => return false,
            }
        }
        actual_in.as_slice() == expected_in && actual_out.as_slice() == expected_out
    })
}

fn has_signal_signature(
    interface: roxmltree::Node<'_, '_>,
    name: &str,
    expected_out: &[&str],
) -> bool {
    interface.children().any(|node| {
        if !node.has_tag_name("signal") || node.attribute("name") != Some(name) {
            return false;
        }
        let mut actual_out = Vec::new();
        for arg in node.children().filter(|child| child.has_tag_name("arg")) {
            let Some(arg_type) = arg.attribute("type") else {
                return false;
            };
            match arg.attribute("direction") {
                None | Some("out") => actual_out.push(arg_type),
                Some(_) => return false,
            }
        }
        actual_out.as_slice() == expected_out
    })
}

fn inspect_plugin_xml(xml: Option<&str>, daemon_running: bool) -> IntrospectedPlugin {
    let Some(xml) = xml.filter(|_| daemon_running) else {
        return missing_interface_plugin();
    };
    let Ok(document) = roxmltree::Document::parse_with_options(
        xml,
        roxmltree::ParsingOptions {
            allow_dtd: true,
            ..Default::default()
        },
    ) else {
        return missing_interface_plugin();
    };
    let root = document.root_element();
    if !root.has_tag_name("node") {
        return missing_interface_plugin();
    }
    let Some(interface) = root
        .children()
        .find(|node| node.has_tag_name("interface") && node.attribute("name") == Some(INTERFACE))
    else {
        return missing_interface_plugin();
    };
    let mut missing_hotkey_members = Vec::new();
    for &(name, expected_in, expected_out) in REQUIRED_HOTKEY_METHODS {
        if !has_method_signature(interface, name, expected_in, expected_out) {
            missing_hotkey_members.push(format!("method:{name}({})", expected_in.concat()));
        }
    }
    for &(name, expected_out) in REQUIRED_HOTKEY_SIGNALS {
        if !has_signal_signature(interface, name, expected_out) {
            missing_hotkey_members.push(format!("signal:{name}({})", expected_out.concat()));
        }
    }
    IntrospectedPlugin {
        loaded: true,
        insertion_ready: dictation_protocol(interface),
        metadata_ready: has_method(interface, "DictationTargetProgram"),
        enter_finish_ready: has_method_signature(interface, "SetRecordingEnterFinish", &["b"], &[])
            && has_signal_signature(interface, "RecordingEnterFinishEvent", &["u", "u", "b"]),
        auto_enter_ready: has_method_signature(
            interface,
            "SendReturnDictationTarget",
            &["s"],
            &["b"],
        ),
        missing_hotkey_members,
    }
}

pub(crate) fn plugin_status(xml: Option<&str>, daemon_running: bool) -> serde_json::Value {
    let installed = system_plugin_available() || std::env::var("HOME").ok().is_some_and(|home|
        Path::new(&home).join(".local/lib/fcitx5/libopenless.so").is_file());
    let introspected = inspect_plugin_xml(xml, daemon_running);
    serde_json::json!({
        "installed": installed,
        "daemonRunning": daemon_running,
        "loaded": introspected.loaded,
        "insertionReady": introspected.insertion_ready,
        "hotkeysReady": introspected.hotkeys_ready(),
        "metadataReady": introspected.metadata_ready,
        "enterFinishReady": introspected.enter_finish_ready,
        "autoEnterReady": introspected.auto_enter_ready,
        "missingHotkeyMembers": introspected.missing_hotkey_members,
    })
}

pub fn plugin_diagnostics() -> serde_json::Value {
    #[cfg(target_os = "linux")]
    if let Ok(address) = std::env::var("DBUS_SESSION_BUS_ADDRESS") {
        let Ok(connection) = dbus::blocking::Connection::new_address(&address) else {
            return plugin_status(None, false);
        };
        let bus = connection.with_proxy("org.freedesktop.DBus", "/org/freedesktop/DBus", Duration::from_millis(750));
        let owner: Result<(String,), _> = bus.method_call("org.freedesktop.DBus", "GetNameOwner", (DESTINATION,));
        if let Ok((owner,)) = owner {
            let addon = connection.with_proxy(owner, OBJECT_PATH, Duration::from_millis(750));
            let xml: Result<(String,), _> = addon.method_call("org.freedesktop.DBus.Introspectable", "Introspect", ());
            return plugin_status(xml.as_ref().ok().map(|(xml,)| xml.as_str()), true);
        }
    }
    plugin_status(None, false)
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct FcitxPluginInstallPlan {
    pub target_library: PathBuf,
    pub target_config: PathBuf,
}

impl FcitxPluginInstallPlan {
    pub fn for_layout(layout: &LinuxResourceLayout, home: &Path) -> Result<Self, BackendError> {
        let target_library = home.join(".local/lib/fcitx5/libopenless.so");
        let target_config = home.join(".local/share/fcitx5/addon/openless.conf");
        let _ = layout;
        Ok(Self {
            target_library,
            target_config,
        })
    }
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum FcitxPluginStatus {
    Ready,
    Missing,
}

#[cfg(any(target_os = "linux", test))]
impl FcitxPluginStatus {
    fn require_ready(self) -> Result<(), BackendError> {
        match self {
            Self::Ready => Ok(()),
            Self::Missing => Err(BackendError::new(
                BackendErrorCode::Platform,
                "OpenLess fcitx5 plugin is missing; reinstall the OpenLess package and enable its addon",
            )),
        }
    }
}

pub fn ensure_plugin_installed(
    plan: &FcitxPluginInstallPlan,
) -> Result<FcitxPluginStatus, BackendError> {
    if system_plugin_available() || user_plugin_available(plan) {
        Ok(FcitxPluginStatus::Ready)
    } else {
        Ok(FcitxPluginStatus::Missing)
    }
}

fn user_plugin_available(plan: &FcitxPluginInstallPlan) -> bool {
    plan.target_library.is_file() && plan.target_config.is_file()
}

fn system_plugin_available() -> bool {
    let config_dirs = [
        std::env::var_os("FCITX5_ADDON_DIR").map(PathBuf::from),
        std::env::var_os("FCITX_ADDON_DIR").map(PathBuf::from),
        Some(PathBuf::from("/usr/share/fcitx5/addon")),
        Some(PathBuf::from("/usr/local/share/fcitx5/addon")),
    ];
    let config = config_dirs
        .into_iter()
        .flatten()
        .find(|dir| dir.join("openless.conf").is_file());
    let Some(config) = config else { return false };
    let mut library_dirs = vec![
        PathBuf::from("/usr/lib64/fcitx5"),
        PathBuf::from("/usr/lib/fcitx5"),
        PathBuf::from("/usr/local/lib/fcitx5"),
    ];
    if let Ok(entries) = std::fs::read_dir("/usr/lib") {
        library_dirs.extend(entries.flatten().map(|entry| entry.path().join("fcitx5")));
    }
    if let Some(parent) = config.parent() {
        library_dirs.push(parent.to_path_buf());
    }
    library_dirs
        .iter()
        .any(|dir| dir.join("libopenless.so").is_file())
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) enum PluginSource {
    System,
    User,
    None,
}

pub(crate) fn resolve_plugin_source(system: Option<&Path>, user: &Path) -> PluginSource {
    if system.is_some() {
        PluginSource::System
    } else if user.is_file() {
        PluginSource::User
    } else {
        PluginSource::None
    }
}

pub(crate) fn shadows_package_plugin(system_present: bool, user_library: &Path) -> bool {
    system_present && user_library.is_file()
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) enum ReloadReason {
    ContentChanged,
    NewerThanDaemon,
    DaemonHoldsOtherCopy,
}

pub(crate) fn reload_reason(
    marker: Option<&str>,
    current: &str,
    newer_than_daemon: bool,
    daemon_holds_installed_copy: bool,
) -> Option<ReloadReason> {
    if !daemon_holds_installed_copy {
        return Some(ReloadReason::DaemonHoldsOtherCopy);
    }
    if marker != Some(current) {
        return Some(ReloadReason::ContentChanged);
    }
    if newer_than_daemon {
        return Some(ReloadReason::NewerThanDaemon);
    }
    None
}

pub fn plugin_fingerprint_path(data_dir: &Path) -> PathBuf {
    data_dir.join("fcitx5-plugin.sha256")
}

pub(crate) fn file_fingerprint(path: &Path) -> Option<String> {
    use sha2::{Digest, Sha256};
    let bytes = std::fs::read(path).ok()?;
    let mut hasher = Sha256::new();
    hasher.update(&bytes);
    Some(
        hasher
            .finalize()
            .iter()
            .map(|byte| format!("{byte:02x}"))
            .collect(),
    )
}

fn remove_shadowing_user_copy(plan: &FcitxPluginInstallPlan, system_present: bool) -> bool {
    if !shadows_package_plugin(system_present, &plan.target_library) {
        return false;
    }
    log::warn!(
        "[fcitx] removing the per-user addon copy {} — the package provides a newer \
         plugin and fcitx5 loads the user copy first",
        plan.target_library.display()
    );
    let mut removed = false;
    for path in [&plan.target_library, &plan.target_config] {
        match std::fs::remove_file(path) {
            Ok(()) => removed = true,
            Err(error) if error.kind() == std::io::ErrorKind::NotFound => {}
            Err(error) => log::warn!("[fcitx] could not remove {}: {error}", path.display()),
        }
    }
    removed
}

fn installed_plugin_library(plan: &FcitxPluginInstallPlan) -> Option<PathBuf> {
    let system = system_plugin_library();
    match resolve_plugin_source(system.as_deref(), &plan.target_library) {
        PluginSource::System => system,
        PluginSource::User => Some(plan.target_library.clone()),
        PluginSource::None => None,
    }
}

pub(crate) fn plugin_library_search_dirs(usr_lib_subdirs: &[String]) -> Vec<PathBuf> {
    let mut dirs = Vec::new();
    let mut push = |dir: PathBuf| {
        if !dirs.contains(&dir) {
            dirs.push(dir);
        }
    };
    for subdir in usr_lib_subdirs {
        push(PathBuf::from("/usr/lib").join(subdir).join("fcitx5"));
    }
    push(PathBuf::from("/usr/lib/fcitx5"));
    push(PathBuf::from("/usr/lib64/fcitx5"));
    dirs
}

fn usr_lib_subdirs() -> Vec<String> {
    std::fs::read_dir("/usr/lib")
        .map(|entries| {
            entries
                .flatten()
                .filter(|entry| entry.path().is_dir())
                .map(|entry| entry.file_name().to_string_lossy().into_owned())
                .collect()
        })
        .unwrap_or_default()
}

fn system_plugin_library() -> Option<PathBuf> {
    plugin_library_search_dirs(&usr_lib_subdirs())
        .into_iter()
        .map(|dir| dir.join("libopenless.so"))
        .find(|candidate| candidate.is_file())
}

pub(crate) fn parse_maps_plugin_path(maps: &str) -> Option<PathBuf> {
    maps.lines().find_map(|line| {
        let line = line.strip_suffix(" (deleted)").unwrap_or(line);
        let path = line.split_whitespace().last()?;
        path.ends_with("/libopenless.so")
            .then(|| PathBuf::from(path))
    })
}

#[cfg(target_os = "linux")]
fn running_daemon_plugin() -> Option<PathBuf> {
    let pid = fcitx5_process_id()?;
    let maps = std::fs::read_to_string(format!("/proc/{pid}/maps")).ok()?;
    parse_maps_plugin_path(&maps)
}

#[cfg(not(target_os = "linux"))]
fn running_daemon_plugin() -> Option<PathBuf> {
    None
}

fn report_stale_manual_plugin(installed: &Path, installed_fingerprint: &str) {
    let library = PathBuf::from("/usr/local/lib/fcitx5/libopenless.so");
    let config = PathBuf::from("/usr/local/share/fcitx5/addon/openless.conf");
    if library == installed || !library.is_file() {
        return;
    }
    let Some(fingerprint) = file_fingerprint(&library) else {
        return;
    };
    if fingerprint == installed_fingerprint {
        return;
    }
    match std::fs::remove_file(&library) {
        Ok(()) => {
            log::warn!(
                "[fcitx] removed the stale manual addon {} — the packaged plugin {} wins",
                library.display(),
                installed.display()
            );
            match std::fs::remove_file(&config) {
                Ok(()) => log::warn!("[fcitx] removed the stale manual addon config {}", config.display()),
                Err(error) if error.kind() == std::io::ErrorKind::NotFound => {}
                Err(error) => log::warn!(
                    "[fcitx] could not remove {}: {error}; sudo rm -f {} {}",
                    config.display(),
                    library.display(),
                    config.display()
                ),
            }
        }
        Err(error) => log::warn!(
            "[fcitx] the manual addon {} (fingerprint {}) differs from the packaged plugin \
             and is not replaced by the package manager; remove it with: sudo rm -f {} {} ({error})",
            library.display(),
            &fingerprint[..fingerprint.len().min(12)],
            library.display(),
            config.display()
        ),
    }
}

pub(crate) fn parse_boot_time(proc_stat: &str) -> Option<u64> {
    proc_stat.lines().find_map(|line| {
        line.strip_prefix("btime ")
            .and_then(|value| value.trim().parse::<u64>().ok())
    })
}

pub(crate) fn parse_process_start_ticks(proc_pid_stat: &str) -> Option<u64> {
    let after_comm = proc_pid_stat.rsplit_once(')')?.1;
    let mut fields = after_comm.split_whitespace();
    fields.nth(19)?.parse::<u64>().ok()
}

const PROC_CLOCK_TICKS: u64 = 100;

pub(crate) fn plugin_is_newer_than_running_fcitx5(
    plugin_modified: u64,
    boot_time: u64,
    process_start_ticks: u64,
) -> bool {
    let process_started = boot_time + process_start_ticks / PROC_CLOCK_TICKS;
    plugin_modified > process_started.saturating_add(1)
}

pub fn reload_fcitx5_if_plugin_updated(plan: &FcitxPluginInstallPlan, data_dir: &Path) -> bool {
    let system = system_plugin_library();
    remove_shadowing_user_copy(plan, system.is_some());
    let Some(library) = installed_plugin_library(plan) else {
        return false;
    };
    let Some(current) = file_fingerprint(&library) else {
        return false;
    };
    let fingerprint_path = plugin_fingerprint_path(data_dir);
    let marker = std::fs::read_to_string(&fingerprint_path)
        .ok()
        .map(|text| text.trim().to_string())
        .filter(|text| !text.is_empty());
    let newer = plugin_written_after_running_daemon(&library);
    let loaded = running_daemon_plugin();
    let daemon_loaded = loaded.as_deref();
    report_stale_manual_plugin(&library, &current);
    let daemon_holds_installed_copy = match daemon_loaded {
        Some(loaded) => file_fingerprint(loaded).as_deref() == Some(current.as_str()),
        None => true,
    };
    log::info!(
        "[fcitx] addon {} fingerprint={} loaded={} recorded={} newer_than_daemon={}",
        library.display(),
        &current[..current.len().min(12)],
        daemon_loaded
            .map(|path| path.display().to_string())
            .unwrap_or_else(|| "<not running>".to_string()),
        marker
            .as_deref()
            .map(|value| &value[..value.len().min(12)])
            .unwrap_or("<none>"),
        newer,
    );
    let reason = reload_reason(
        marker.as_deref(),
        &current,
        newer,
        daemon_holds_installed_copy,
    );
    if let Some(parent) = fingerprint_path.parent() {
        let _ = std::fs::create_dir_all(parent);
    }
    if let Err(error) = std::fs::write(&fingerprint_path, &current) {
        log::warn!("[fcitx] could not record the plugin fingerprint: {error}");
    }
    let Some(reason) = reason else {
        return false;
    };
    log::info!("[fcitx] restarting fcitx5 to load the addon update ({reason:?})");
    reload_running_fcitx5()
}

fn plugin_written_after_running_daemon(library: &Path) -> bool {
    let Some(modified) = std::fs::metadata(library)
        .and_then(|metadata| metadata.modified())
        .ok()
        .and_then(|time| time.duration_since(std::time::UNIX_EPOCH).ok())
        .map(|duration| duration.as_secs())
    else {
        return false;
    };
    let (Some(proc_stat), Some(pid)) = (
        std::fs::read_to_string("/proc/stat").ok(),
        fcitx5_process_id(),
    ) else {
        return false;
    };
    let Some(proc_pid_stat) = std::fs::read_to_string(format!("/proc/{pid}/stat")).ok() else {
        return false;
    };
    let (Some(boot_time), Some(start_ticks)) = (
        parse_boot_time(&proc_stat),
        parse_process_start_ticks(&proc_pid_stat),
    ) else {
        return false;
    };
    plugin_is_newer_than_running_fcitx5(modified, boot_time, start_ticks)
}

#[cfg(target_os = "linux")]
fn fcitx5_process_id() -> Option<u32> {
    for entry in std::fs::read_dir("/proc").ok()?.flatten() {
        let name = entry.file_name();
        let pid = name.to_string_lossy().parse::<u32>().ok();
        let Some(pid) = pid else { continue };
        let Ok(comm) = std::fs::read_to_string(entry.path().join("comm")) else {
            continue;
        };
        if comm.trim() == "fcitx5" {
            return Some(pid);
        }
    }
    None
}

#[cfg(not(target_os = "linux"))]
fn fcitx5_process_id() -> Option<u32> {
    None
}

fn linux_input_app(program: &str) -> Option<openless_core::app_style_routing::InputApp> {
    #[cfg(target_os = "linux")]
    { crate::active_window::input_app_from_program(program) }
    #[cfg(not(target_os = "linux"))]
    { let _ = program; None }
}

#[cfg(target_os = "linux")]
pub(crate) fn focused_input_program() -> Option<String> {
    request_reply(
        "GetFocusedInputProgram",
        |message| message,
        Duration::from_millis(150),
    )
    .ok()
}

#[derive(Clone)]
pub struct Fcitx5TextInserter {
    references: crate::dictation_references::Registry,
    clipboard: crate::LinuxClipboard,
    clipboard_fallback: bool,
    bound: Option<std::sync::Arc<FcitxTargetLease>>,
    #[cfg(target_os = "linux")]
    access: Option<std::sync::Arc<crate::TextAccess>>,
}

impl std::fmt::Debug for Fcitx5TextInserter {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("Fcitx5TextInserter")
            .field("clipboard_fallback", &self.clipboard_fallback)
            .field("bound", &self.bound.is_some())
            .finish_non_exhaustive()
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Capture {
    Missing,
    Blocked,
    WholeText,
    Observable,
}

impl TryFrom<i32> for Capture {
    type Error = BackendError;
    fn try_from(reply: i32) -> Result<Self, Self::Error> {
        match reply {
            -1 => Ok(Self::Missing),
            0 => Ok(Self::Blocked),
            1 => Ok(Self::WholeText),
            2 => Ok(Self::Observable),
            _ => Err(BackendError::new(BackendErrorCode::Platform, "Invalid Fcitx capture reply")),
        }
    }
}

struct FcitxTargetLease {
    id: openless_core::SessionId,
    ticket: String,
    program: String,
    capture: Capture,
    released: std::sync::atomic::AtomicBool,
    #[cfg(target_os = "linux")]
    editor: Option<crate::text_access::InsertionTarget>,
}

impl FcitxTargetLease {
    fn new(id: openless_core::SessionId) -> Self {
        Self {
            id,
            ticket: id.to_string(),
            program: String::new(),
            capture: Capture::Blocked,
            released: false.into(),
            #[cfg(target_os = "linux")]
            editor: None,
        }
    }

    // Scintilla in Geany replays an IM commit one character at a time,
    // inserting the previous indentation again at every line break.
    fn buffers_transcript(&self) -> bool {
        // A failed program lookup cannot establish that a streaming commit is safe.
        self.program.trim().is_empty() || self.program == "geany"
    }

    #[cfg(target_os = "linux")]
    fn capture(mut self, method: &str, access: Option<&crate::TextAccess>) -> Result<Self, BackendError> {
        self.capture = Capture::try_from(request_reply::<i32>(
            method,
            |message| message.append1(self.ticket.clone()),
            Duration::from_millis(150),
        )?)?;
        if matches!(self.capture, Capture::Observable | Capture::WholeText) {
            self.program = self.target_program().unwrap_or_default();
            if self.buffers_transcript() && !self.program.trim().is_empty() {
                self.editor = access
                    .and_then(|access| access.capture_insertion().ok())
                    .filter(|field| field.program() == self.program);
            }
        }
        Ok(self)
    }

    #[cfg(target_os = "linux")]
    fn target_program(&self) -> Result<String, BackendError> {
        send_string_message("DictationTargetProgram", |message| message.append1(self.ticket.clone()))
    }

    #[cfg(target_os = "linux")]
    fn insert_block(
        &self,
        text: &str,
        cancelled: &std::sync::atomic::AtomicBool,
    ) -> Result<InsertOutcome, BackendError> {
        if self.program.trim().is_empty() {
            return Err(BackendError::new(
                BackendErrorCode::Unsupported,
                "Cannot verify the original application for multiline input",
            ));
        }
        let editor = self.editor.as_ref().ok_or_else(|| BackendError::new(
            BackendErrorCode::Unsupported,
            "Enable Linux text access and focus the editor to preserve multiline indentation",
        ))?;
        if self.target_program()? != self.program {
            return Err(BackendError::new(BackendErrorCode::Cancelled, "The original editor lost focus"));
        }
        editor.insert(text, cancelled)?;
        Ok(InsertOutcome::Inserted)
    }

    fn claim_release(&self) -> Option<String> { (!self.released.swap(true, std::sync::atomic::Ordering::AcqRel)).then(|| self.ticket.clone()) }
}
impl crate::host_context::SurroundingReader for FcitxTargetLease {
    fn read(&self) -> Result<Option<SurroundingText>, BackendError> {
        if self.program.is_empty() || crate::host_context::is_sensitive_program(&self.program) { return Ok(None); }
        #[cfg(target_os = "linux")]
        {
            let raw = send_string_message("DictationTargetSurrounding", |message| message.append1(self.ticket.clone()))?;
            Ok(parse_surrounding_text(&raw))
        }
        #[cfg(not(target_os = "linux"))]
        Ok(None)
    }
}

impl Drop for FcitxTargetLease {
    fn drop(&mut self) {
        #[cfg(target_os = "linux")]
        if let Some(ticket) = self.claim_release() {
            let _ = std::thread::Builder::new().name("openless-target-release".into()).spawn(move || {
                let _ = send_bool_message("CancelDictationTarget", |message| message.append1(ticket));
            });
        }
    }
}

impl Fcitx5TextInserter {
    pub fn new(
        clipboard: crate::LinuxClipboard,
        clipboard_fallback: bool,
        references: crate::dictation_references::Registry,
    ) -> Self {
        Self {
            references,
            clipboard,
            clipboard_fallback,
            bound: None,
            #[cfg(target_os = "linux")]
            access: None,
        }
    }

    #[cfg(target_os = "linux")]
    pub(crate) fn with_text_access(
        access: std::sync::Arc<crate::TextAccess>,
        clipboard: crate::LinuxClipboard,
        references: crate::dictation_references::Registry,
    ) -> Self {
        Self {
            access: Some(access),
            ..Self::new(clipboard, true, references)
        }
    }
}

impl TextInserter for Fcitx5TextInserter {
    fn capture_target_for_session(&self, session_id: openless_core::SessionId) -> Option<openless_core::CapturedTextTarget> {
        let lease = FcitxTargetLease::new(session_id);
        #[cfg(target_os = "linux")]
        let lease = match lease.capture("CaptureFocusedDictationTarget", self.access.as_deref()) {
            Ok(capture) => capture,
            Err(error) => return Some(openless_core::text_delivery::refused_target(error)),
        };
        match lease.capture {
            Capture::Missing => return None,
            Capture::Blocked => return Some(openless_core::text_delivery::refused_target(
                BackendError::new(BackendErrorCode::PermissionDenied, "Fcitx input is protected or unverified"),
            )),
            Capture::WholeText | Capture::Observable => {}
        }
        let app = linux_input_app(&lease.program);
        let target = std::sync::Arc::new(lease);
        Some(openless_core::CapturedTextTarget {
            inserter: std::sync::Arc::new(Self { bound: Some(target.clone()), ..self.clone() }),
            host_context: std::sync::Arc::new(crate::host_context::LinuxHostContextAdapter::for_target(target, app)),
        })
    }
    fn enrich_dictation_text(&self, session_id: openless_core::SessionId, text: String, duration_ms: u64) -> String {
        self.references.enrich(session_id, text, duration_ms)
    }
    fn dictation_references(&self, session_id: openless_core::SessionId) -> Vec<openless_core::dictation_references::Reference> {
        self.references.references(session_id)
    }
    fn discard_unpublished_references(&self, id: openless_core::SessionId) -> BoxFuture<'static, ()> {
        self.references.discard_unpublished(id)
    }
    fn begin(
        &self,
        session_id: openless_core::SessionId,
        context: std::sync::Arc<openless_core::DictationContext>,
    ) -> BoxFuture<'static, Result<std::sync::Arc<dyn TextInsertionSession>, BackendError>> {
        if self.bound.as_ref().is_some_and(|bound| bound.id != session_id || bound.released.load(std::sync::atomic::Ordering::Acquire)) {
            return Box::pin(async { Err(BackendError::new(BackendErrorCode::InvalidState, "captured Fcitx target is no longer current for this session")) });
        }
        let clipboard_fallback = self.clipboard_fallback;
        let references = self.references.clone();
        let clipboard = self.clipboard.for_dictation();
        let bound = self.bound.clone();
        #[cfg(target_os = "linux")]
        let access = self.access.clone();
        Box::pin(async move {
            let target = match bound {
                Some(target) => target,
                None => {
                    let lease = FcitxTargetLease::new(session_id);
                    #[cfg(target_os = "linux")]
                    let lease = tokio::task::spawn_blocking(move || {
                        lease.capture("CaptureDictationTarget", access.as_deref())
                    }).await.map_err(|error| platform_error(error.to_string()))??;
                    std::sync::Arc::new(lease)
                }
            };
            let ticket = target.ticket.clone();
            Ok(std::sync::Arc::new(Fcitx5InsertionSession {
                references,
                clipboard,
                clipboard_fallback,
                ticket,
                target,
                references_enabled: context.dictation_references_enabled,
                restore_clipboard: context.insertion.restore_clipboard_after_paste,
                auto_enter_after_insert: context.insertion.auto_enter_after_insert,
                closed: std::sync::Arc::new(std::sync::atomic::AtomicBool::new(false)),
                cancelled: std::sync::Arc::new(std::sync::atomic::AtomicBool::new(false)),
                pending_return: std::sync::Arc::new(std::sync::atomic::AtomicBool::new(false)),
                delivery: Default::default(),
            }) as std::sync::Arc<dyn TextInsertionSession>)
        })
    }
}

#[derive(Clone)]
struct Fcitx5InsertionSession {
    references: crate::dictation_references::Registry,
    clipboard: crate::clipboard::DictationClipboard,
    clipboard_fallback: bool,
    ticket: String,
    target: std::sync::Arc<FcitxTargetLease>,
    references_enabled: bool,
    restore_clipboard: bool,
    auto_enter_after_insert: bool,
    closed: std::sync::Arc<std::sync::atomic::AtomicBool>,
    cancelled: std::sync::Arc<std::sync::atomic::AtomicBool>,
    pending_return: std::sync::Arc<std::sync::atomic::AtomicBool>,
    delivery: std::sync::Arc<tokio::sync::Mutex<Option<BackendError>>>,
}

impl Fcitx5InsertionSession {
    async fn write_chunk(&self, text: String) -> Result<InsertWriteResult, BackendError> {
        let mut uncertainty = self.delivery.lock().await;
        if let Some(error) = uncertainty.as_ref() { return Err(error.clone()); }
        if self.closed.load(std::sync::atomic::Ordering::Acquire) || self.target.released.load(std::sync::atomic::Ordering::Acquire) { return Err(BackendError::new(BackendErrorCode::Cancelled, "Fcitx insertion session is closed")); }
        if self.cancelled.load(std::sync::atomic::Ordering::Acquire)
            || matches!(self.target.capture, Capture::Missing | Capture::Blocked)
        {
            return Err(BackendError::new(
                BackendErrorCode::Cancelled,
                "Fcitx input revoked",
            ));
        }
        if !self.supports_streaming() {
            return Ok(InsertWriteResult { written_chars: 0 });
        }
        #[cfg(target_os = "linux")]
        {
            let expected = text.chars().count();
            let insertion_text = text.clone();
            let closed = std::sync::Arc::clone(&self.closed);
            let ticket = self.ticket.clone();
            *uncertainty = Some(unknown_write("write acknowledgement not received"));
            let result = tokio::task::spawn_blocking(move || {
                if closed.load(std::sync::atomic::Ordering::Acquire) {
                    return Err(BackendError::new(
                        BackendErrorCode::Cancelled,
                        "fcitx5 insertion session is closed",
                    ));
                }
                match commit_dictation_target(&ticket, &insertion_text)? {
                    InsertOutcome::Inserted => Ok(()),
                    _ => Err(unknown_write(
                        "the client has not confirmed the streamed chunk",
                    )),
                }
            })
            .await.unwrap_or_else(|error| Err(unknown_write(error)));
            remember_unknown(&mut uncertainty, &result);
            result?;
            Ok(InsertWriteResult {
                written_chars: expected,
            })
        }
        #[cfg(not(target_os = "linux"))]
        {
            let _ = text;
            Err(BackendError::new(
                BackendErrorCode::Unsupported,
                "fcitx5 insertion is only available on Linux",
            ))
        }
    }

    async fn insert_or_copy(&self, text: String) -> Result<InsertOutcome, BackendError> {
        if self
            .target
            .released
            .load(std::sync::atomic::Ordering::Acquire)
        {
            return Err(BackendError::new(
                BackendErrorCode::Cancelled,
                "Fcitx target is released",
            ));
        }
        if matches!(self.target.capture, Capture::Missing | Capture::Blocked)
            || self.cancelled.load(std::sync::atomic::Ordering::Acquire)
        {
            return Err(BackendError::new(
                BackendErrorCode::Cancelled,
                "Fcitx input revoked",
            ));
        }
        let clipboard_fallback = self.clipboard_fallback;
        Box::pin(async move {
            #[cfg(target_os = "linux")]
            {
                if self.target.buffers_transcript() && text.contains(['\n', '\r']) {
                    let target = self.target.clone();
                    let cancelled = self.cancelled.clone();
                    // The final text already includes the paths of attached files.
                    // A plain-text editor receives them in the same verified edit,
                    // without a second image paste or an unverified Return.
                    let payload = text.clone();
                    let result = tokio::task::spawn_blocking(move || target.insert_block(&payload, &cancelled))
                        .await
                        .unwrap_or_else(|error| Err(unknown_write(error)));
                    return openless_core::text_delivery::recover_rejected(
                        result, clipboard_fallback && !self.cancelled.load(std::sync::atomic::Ordering::Acquire),
                        || self.clipboard.clone().recover_text(text, self.cancelled.clone()),
                    ).await;
                }
                let insertion_text = text.clone();
                let ticket = self.ticket.clone();
                let restore = self.restore_clipboard;
                let plan = (self.target.capture == Capture::Observable && self.references_enabled)
                    .then(|| self.references.delivery_plan(self.target.id, &insertion_text))
                    .and_then(openless_core::text_delivery::material_delivery::image_plan);
                let material_delivery = plan.is_some();
                let clipboard = self.clipboard.clone();
                let pending_return = std::sync::Arc::clone(&self.pending_return);
                let allow_return = !self.target.program.is_empty()
                    && !crate::host_context::is_sensitive_program(&self.target.program);
                let cancelled = self.cancelled.clone();
                let result = tokio::task::spawn_blocking(move || {
                    if cancelled.load(std::sync::atomic::Ordering::Acquire) {
                        return Err(BackendError::new(
                            BackendErrorCode::Cancelled,
                            "Fcitx delivery cancelled",
                        ));
                    }
                    if let Some(parts) = plan {
                        let mut method = materials::FcitxMaterials::begin(&ticket, &cancelled, &clipboard.board)?;
                        return openless_core::text_delivery::material_delivery::input_method::deliver(
                            &clipboard.board.session, &mut method, &parts, restore, clipboard.expected,
                        );
                    }
                    let outcome = commit_dictation_target(&ticket, &insertion_text)?;
                    if allow_return && outcome == InsertOutcome::Inserted {
                        pending_return.store(true, std::sync::atomic::Ordering::Release);
                    }
                    Ok(outcome)
                })
                .await.unwrap_or_else(|error| Err(unknown_write(error)));
                openless_core::text_delivery::recover_rejected(
                    result,
                    clipboard_fallback
                        && !material_delivery
                        && !self.cancelled.load(std::sync::atomic::Ordering::Acquire),
                    || self.clipboard.clone().recover_text(text, self.cancelled.clone()),
                )
                .await
            }
            #[cfg(not(target_os = "linux"))]
            {
                let _ = (text, clipboard_fallback);
                Err(BackendError::new(
                    BackendErrorCode::Unsupported,
                    "fcitx5 insertion is only available on Linux",
                ))
            }
        })
        .await
    }
}

impl TextInsertionSession for Fcitx5InsertionSession {
    fn supports_streaming(&self) -> bool {
        !self.references_enabled
            && self.target.capture == Capture::Observable
            && !self.target.buffers_transcript()
            && !self.target.released.load(std::sync::atomic::Ordering::Acquire)
    }
    fn write(&self, text: String) -> BoxFuture<'static, Result<InsertWriteResult, BackendError>> {
        let session = self.clone();
        Box::pin(async move { session.write_chunk(text).await })
    }

    fn copy(&self, text: String) -> BoxFuture<'static, Result<(), BackendError>> {
        let session = self.clone();
        Box::pin(async move {
            let mut uncertainty = session.delivery.lock().await;
            if let Some(error) = uncertainty.as_ref() { return Err(error.clone()); }
            #[cfg(target_os = "linux")]
            {
                *uncertainty = Some(unknown_write("clipboard acknowledgement not received"));
            }
            let result = session
                .clipboard
                .clone()
                .recover_text(text, session.cancelled.clone())
                .await;
            remember_unknown(&mut uncertainty, &result);
            result
        })
    }

    fn finish(
        &self,
        final_text: String,
    ) -> BoxFuture<'static, Result<InsertOutcome, BackendError>> {
        let session = self.clone();
        Box::pin(async move {
            let mut uncertainty = session.delivery.lock().await;
            if session.closed.swap(true, std::sync::atomic::Ordering::AcqRel) {
                return Err(uncertainty.clone().unwrap_or_else(|| BackendError::new(
                    BackendErrorCode::InvalidState, "fcitx5 insertion session is already closed",
                )));
            }
            let has_payload = !final_text.trim().is_empty();
            let result = if let Some(error) = uncertainty.as_ref() {
                Err(error.clone())
            } else if final_text.is_empty() {
                Ok(InsertOutcome::Inserted)
            } else {
                #[cfg(target_os = "linux")]
                { *uncertainty = Some(unknown_write("write acknowledgement not received")); }
                session.insert_or_copy(final_text).await
            };
            let should_defer_release = result
                .as_ref()
                .is_ok_and(|outcome| matches!(outcome, InsertOutcome::Inserted))
                && session.auto_enter_after_insert
                && session
                    .pending_return
                    .load(std::sync::atomic::Ordering::Acquire)
                && has_payload
                && !session
                    .cancelled
                    .load(std::sync::atomic::Ordering::Acquire);
            remember_unknown(&mut uncertainty, &result);
            if !should_defer_release {
                session.release_target().await;
            }
            result
        })
    }

    fn request_cancel(&self) {
        self.cancelled
            .store(true, std::sync::atomic::Ordering::Release);
    }

    fn send_return_after_insert(&self) -> BoxFuture<'static, Result<bool, BackendError>> {
        let session = self.clone();
        Box::pin(async move {
            let outcome = async {
                let uncertainty = session.delivery.lock().await;
                if uncertainty.is_some()
                    || session
                        .cancelled
                        .load(std::sync::atomic::Ordering::Acquire)
                    || !session.auto_enter_after_insert
                    || !session
                        .pending_return
                        .swap(false, std::sync::atomic::Ordering::AcqRel)
                    || session
                        .target
                        .released
                        .load(std::sync::atomic::Ordering::Acquire)
                    || crate::session_lifecycle::capture_blocked()
                {
                    return Ok(false);
                }
                drop(uncertainty);
                #[cfg(target_os = "linux")]
                {
                    let ticket = session.ticket.clone();
                    let cancelled = std::sync::Arc::clone(&session.cancelled);
                    tokio::task::spawn_blocking(move || {
                        if cancelled.load(std::sync::atomic::Ordering::Acquire)
                            || crate::session_lifecycle::capture_blocked()
                        {
                            return Ok(false);
                        }
                        match send_return_dictation_target(&ticket) {
                            Ok(sent) => Ok(sent),
                            Err(error) => {
                                log::warn!("[fcitx] post-insert Return failed: {error}");
                                Ok(false)
                            }
                        }
                    })
                    .await
                    .unwrap_or(Ok(false))
                }
                #[cfg(not(target_os = "linux"))]
                Ok(false)
            }
            .await;
            session.release_target().await;
            outcome
        })
    }

    fn cancel(&self) -> BoxFuture<'static, Result<(), BackendError>> {
        self.closed
            .store(true, std::sync::atomic::Ordering::Release);
        let session = self.clone();
        Box::pin(async move {
            session.release_target().await;
            Ok(())
        })
    }
}

impl Fcitx5InsertionSession {
    async fn release_target(&self) {
        #[cfg(target_os = "linux")]
        if let Some(ticket) = self.target.claim_release() {
            let _ = tokio::task::spawn_blocking(move || {
                send_bool_message("CancelDictationTarget", |message| message.append1(ticket))
            })
            .await;
        }
        #[cfg(not(target_os = "linux"))]
        let _ = &self.ticket;
    }
}

fn remember_unknown<T>(slot: &mut Option<BackendError>, result: &Result<T, BackendError>) {
    *slot = result.as_ref().err().filter(|error| error.code == BackendErrorCode::OutcomeUnknown).cloned();
}

#[cfg(target_os = "linux")]
fn unknown_write(error: impl std::fmt::Display) -> BackendError {
    BackendError::new(BackendErrorCode::OutcomeUnknown,
        format!("Fcitx write result is unknown; inspect the original application before retrying: {error}"))
}

#[cfg(target_os = "linux")]
fn submission(reply: Result<i32, BackendError>) -> Result<(), BackendError> {
    match reply {
        Ok(1) => Ok(()),
        Ok(0) => Err(BackendError::new(
            BackendErrorCode::Cancelled,
            "Fcitx input revoked",
        )),
        Ok(-1) => Err(BackendError::new(
            BackendErrorCode::Unsupported,
            "Fcitx input is read-only or unsupported",
        )),
        Ok(_) => Err(unknown_write("invalid submission receipt")),
        Err(error) => Err(unknown_write(error)),
    }
}

#[cfg(target_os = "linux")]
fn commit_dictation_target(ticket: &str, text: &str) -> Result<InsertOutcome, BackendError> {
    submission(request_reply(
        "CommitDictationTarget",
        |message| message.append2(ticket, text),
        TIMEOUT,
    ))?;
    Ok(observe_commit("MaterialTargetStatus", ticket))
}

#[cfg(target_os = "linux")]
fn without_activation(mut message: dbus::Message) -> dbus::Message {
    message.set_auto_start(false);
    message
}

#[cfg(target_os = "linux")]
pub(crate) fn ask_target_status(ticket: &str) -> Result<i32, BackendError> {
    target_status("AskTargetStatus", ticket)
}

#[cfg(target_os = "linux")]
fn target_status(method: &str, ticket: &str) -> Result<i32, BackendError> {
    use dbus::blocking::BlockingSender;
    let connection = dbus::blocking::Connection::new_session().map_err(dbus_error)?;
    let message = dbus::Message::new_method_call(DESTINATION, OBJECT_PATH, INTERFACE, method)
        .map_err(dbus_error)?
        .append1(ticket.to_owned());
    connection
        .send_with_reply_and_block(without_activation(message), Duration::from_millis(150))
        .map_err(dbus_error)?
        .read1::<i32>()
        .map_err(dbus_error)
}

#[cfg(target_os = "linux")]
fn wait_target(method: &str, ticket: &str) -> bool {
    let deadline = std::time::Instant::now() + Duration::from_millis(200);
    loop {
        match target_status(method, ticket) {
            Ok(1) => return true,
            Ok(0) if std::time::Instant::now() < deadline => {
                std::thread::sleep(Duration::from_millis(10))
            }
            _ => return false,
        }
    }
}

#[cfg(target_os = "linux")]
fn observe_commit(method: &str, ticket: &str) -> InsertOutcome {
    if wait_target(method, ticket) {
        InsertOutcome::Inserted
    } else {
        InsertOutcome::PasteSent
    }
}
#[cfg(target_os = "linux")]
mod materials;

#[cfg(target_os = "linux")]
fn send_message(
    method: &str,
    append: impl FnOnce(dbus::Message) -> dbus::Message,
) -> Result<(), BackendError> {
    use dbus::blocking::BlockingSender;
    let connection = dbus::blocking::Connection::new_session().map_err(dbus_error)?;
    let message = dbus::Message::new_method_call(DESTINATION, OBJECT_PATH, INTERFACE, method)
        .map_err(|error| {
            platform_error(format!("failed to build fcitx5 {method} call: {error}"))
        })?;
    connection
        .send_with_reply_and_block(without_activation(append(message)), TIMEOUT)
        .map_err(dbus_error)?;
    Ok(())
}

pub fn owner()->Option<String>{
    use dbus::blocking::Connection;
    let connection=Connection::new_session().ok()?;
    let result:Result<(String,),_>=connection.with_proxy("org.freedesktop.DBus","/org/freedesktop/DBus",Duration::from_millis(150)).method_call("org.freedesktop.DBus","GetNameOwner",(DESTINATION,));
    result.ok().map(|(owner,)|owner)
}
#[cfg(target_os = "linux")]
pub(crate) fn send_bool_message(
    method: &str,
    append: impl FnOnce(dbus::Message) -> dbus::Message,
) -> Result<bool, BackendError> {
    request_reply(method, append, TIMEOUT)
}

#[cfg(target_os = "linux")]
pub(crate) fn send_string_message(
    method: &str,
    append: impl FnOnce(dbus::Message) -> dbus::Message,
) -> Result<String, BackendError> {
    request_reply(method, append, TIMEOUT)
}

#[cfg(target_os = "linux")]
fn request_reply<R: dbus::arg::Arg + for<'a> dbus::arg::Get<'a>>(
    method: &str,
    append: impl FnOnce(dbus::Message) -> dbus::Message,
    timeout: Duration,
) -> Result<R, BackendError> {
    use dbus::blocking::BlockingSender;
    let connection = dbus::blocking::Connection::new_session().map_err(dbus_error)?;
    let message = dbus::Message::new_method_call(DESTINATION, OBJECT_PATH, INTERFACE, method)
        .map_err(|error| {
            platform_error(format!("failed to build fcitx5 {method} call: {error}"))
        })?;
    connection
        .send_with_reply_and_block(without_activation(append(message)), timeout)
        .map_err(dbus_error)?
        .read1::<R>()
        .map_err(|error| platform_error(format!("invalid fcitx5 {method} reply: {error}")))
}

#[cfg(target_os = "linux")]
pub fn shortcut_capture_lease() -> Result<Option<dbus::blocking::SyncConnection>, BackendError> {
    use dbus::blocking::BlockingSender;
    if !available() { return Ok(None); }
    let bus = dbus::blocking::SyncConnection::new_session().map_err(dbus_error)?;
    let request = dbus::Message::new_method_call(DESTINATION, OBJECT_PATH, INTERFACE, "BeginShortcutCapture").map_err(dbus_error)?;
    bus.send_with_reply_and_block(without_activation(request), TIMEOUT).map_err(dbus_error)?;
    Ok(Some(bus))
}

#[cfg(target_os = "linux")]
fn is_unknown_dbus_method(error: &dbus::Error) -> bool {
    error.name() == Some("org.freedesktop.DBus.Error.UnknownMethod")
}

#[cfg(target_os = "linux")]
pub fn set_recording_enter_finish(enabled: bool) -> Result<bool, BackendError> {
    use dbus::blocking::BlockingSender;
    let connection = dbus::blocking::Connection::new_session().map_err(dbus_error)?;
    let message = dbus::Message::new_method_call(
        DESTINATION,
        OBJECT_PATH,
        INTERFACE,
        "SetRecordingEnterFinish",
    )
    .map_err(|error| {
        platform_error(format!(
            "failed to build fcitx5 SetRecordingEnterFinish call: {error}"
        ))
    })?
    .append1(enabled);
    match connection.send_with_reply_and_block(
        without_activation(message),
        Duration::from_millis(250),
    ) {
        Ok(_) => Ok(true),
        Err(error) if is_unknown_dbus_method(&error) => Ok(false),
        Err(error) => Err(dbus_error(error)),
    }
}

#[cfg(not(target_os = "linux"))]
pub fn set_recording_enter_finish(_enabled: bool) -> Result<bool, BackendError> {
    Ok(false)
}

#[cfg(target_os = "linux")]
fn send_return_dictation_target(ticket: &str) -> Result<bool, BackendError> {
    use dbus::blocking::BlockingSender;
    let connection = dbus::blocking::Connection::new_session().map_err(dbus_error)?;
    let message = dbus::Message::new_method_call(
        DESTINATION,
        OBJECT_PATH,
        INTERFACE,
        "SendReturnDictationTarget",
    )
    .map_err(|error| {
        platform_error(format!(
            "failed to build fcitx5 SendReturnDictationTarget call: {error}"
        ))
    })?
    .append1(ticket);
    match connection.send_with_reply_and_block(without_activation(message), TIMEOUT) {
        Ok(reply) => reply.read1::<bool>().map_err(|error| {
            platform_error(format!(
                "invalid fcitx5 SendReturnDictationTarget reply: {error}"
            ))
        }),
        Err(error) if is_unknown_dbus_method(&error) => Ok(false),
        Err(error) => Err(dbus_error(error)),
    }
}

#[cfg(target_os = "linux")]
pub(crate) fn set_raw_hotkey(method: &str, symbol: u32, states: u32) -> Result<(), BackendError> {
    send_message(method, |message| message.append2(symbol, states))
}

#[cfg(target_os = "linux")]
pub(crate) fn set_style_pack_hotkeys(
    bindings: Vec<(String, u32, u32)>,
) -> Result<(), BackendError> {
    send_message("SetStylePackHotkeys", |message| message.append1(bindings))
}

#[cfg(not(target_os = "linux"))]
pub(crate) fn set_style_pack_hotkeys(
    _bindings: Vec<(String, u32, u32)>,
) -> Result<(), BackendError> {
    Err(BackendError::new(
        BackendErrorCode::Unsupported,
        "fcitx5 hotkey settings are only available on Linux",
    ))
}

#[cfg(not(target_os = "linux"))]
pub(crate) fn set_raw_hotkey(
    _method: &str,
    _symbol: u32,
    _states: u32,
) -> Result<(), BackendError> {
    Err(BackendError::new(
        BackendErrorCode::Unsupported,
        "fcitx5 hotkey settings are only available on Linux",
    ))
}

pub(crate) fn capture_selection_target(
    session_id: &str,
    focused: bool,
) -> Result<String, BackendError> {
    #[cfg(target_os = "linux")]
    {
        let method = if focused {
            "CaptureFocusedSelectionTarget"
        } else {
            "CaptureSelectionTarget"
        };
        send_string_message(method, |message| message.append1(session_id))
    }
    #[cfg(not(target_os = "linux"))]
    {
        let _ = (session_id, focused);
        Err(BackendError::new(
            BackendErrorCode::Unsupported,
            "fcitx5 is only available on Linux",
        ))
    }
}

pub(crate) fn apply_selection_target(
    session_id: &str,
    source: &str,
    replacement: &str,
    focused: bool,
) -> Result<InsertOutcome, BackendError> {
    #[cfg(target_os = "linux")]
    {
        let method = if focused {
            "ApplyFocusedSelectionTarget"
        } else {
            "ApplySelectionTarget"
        };
        submission(request_reply(
            method,
            |message| message.append3(session_id, source, replacement),
            TIMEOUT,
        ))?;
        Ok(observe_commit("SelectionTargetStatus", session_id))
    }
    #[cfg(not(target_os = "linux"))]
    {
        let _ = (session_id, source, replacement, focused);
        Err(BackendError::new(
            BackendErrorCode::Unsupported,
            "fcitx5 is only available on Linux",
        ))
    }
}

#[cfg(target_os = "linux")]
pub(crate) fn revert_selection_target(session_id: &str) -> Result<(), BackendError> {
    if send_bool_message("RevertSelectionTarget", |message| {
        message.append1(session_id)
    }).map_err(unknown_write)? {
        Ok(())
    } else {
        Err(BackendError::new(
            BackendErrorCode::Cancelled,
            "fcitx5 selection text changed before revert",
        ))
    }
}

#[cfg(not(target_os = "linux"))]
pub(crate) fn revert_selection_target(_: &str) -> Result<(), BackendError> {
    Err(BackendError::new(
        BackendErrorCode::Unsupported,
        "fcitx5 is only available on Linux",
    ))
}

#[cfg(target_os = "linux")]
pub(crate) fn cancel_selection_target(session_id: &str) -> Result<(), BackendError> {
    let _ = send_bool_message("CancelSelectionTarget", |message| {
        message.append1(session_id)
    })?;
    Ok(())
}

#[cfg(not(target_os = "linux"))]
pub(crate) fn cancel_selection_target(_: &str) -> Result<(), BackendError> {
    Err(BackendError::new(
        BackendErrorCode::Unsupported,
        "fcitx5 is only available on Linux",
    ))
}

#[cfg(target_os = "linux")]
pub(crate) fn rekey_selection_target(from: &str, to: &str) -> Result<(), BackendError> {
    if send_bool_message("RekeySelectionTarget", |message| message.append2(from, to))? {
        Ok(())
    } else {
        Err(BackendError::new(
            BackendErrorCode::Cancelled,
            "fcitx5 selection target is no longer active",
        ))
    }
}

#[cfg(not(target_os = "linux"))]
pub(crate) fn rekey_selection_target(_: &str, _: &str) -> Result<(), BackendError> {
    Err(BackendError::new(
        BackendErrorCode::Unsupported,
        "fcitx5 is only available on Linux",
    ))
}

#[derive(Debug, Clone, PartialEq, Eq, Default)]
pub struct SurroundingText {
    pub program: String,
    pub text: String,
    pub cursor: usize,
    pub anchor: usize,
}

#[cfg(target_os = "linux")]
pub fn surrounding_text() -> Result<Option<SurroundingText>, BackendError> {
    if !available() { return Ok(None); }
    let raw = send_string_message("GetFocusedSurroundingText", |message| message)?;
    Ok(parse_surrounding_text(&raw))
}

pub(crate) fn parse_surrounding_text(raw: &str) -> Option<SurroundingText> {
    const SEP: char = '\u{1f}';
    let mut parts = raw.splitn(5, SEP);
    let valid = parts.next()? == "1";
    let program = parts.next()?.to_string();
    let cursor = parts.next()?.parse::<usize>().unwrap_or(0);
    let anchor = parts.next()?.parse::<usize>().unwrap_or(0);
    let text = parts.next().unwrap_or_default().to_string();
    valid.then_some(SurroundingText {
        program,
        text,
        cursor,
        anchor,
    })
}

#[cfg(not(target_os = "linux"))]
pub fn surrounding_text() -> Result<Option<SurroundingText>, BackendError> {
    Ok(None)
}

#[cfg(target_os = "linux")]
pub fn selection_text() -> Result<String, BackendError> {
    use dbus::blocking::BlockingSender;
    let connection = dbus::blocking::Connection::new_session().map_err(dbus_error)?;
    let message =
        dbus::Message::new_method_call(DESTINATION, OBJECT_PATH, INTERFACE, "GetSelectionText")
            .map_err(|error| {
                platform_error(format!("failed to build fcitx5 selection call: {error}"))
            })?;
    let reply = connection
        .send_with_reply_and_block(message, TIMEOUT)
        .map_err(dbus_error)?;
    reply
        .read1::<String>()
        .map_err(|error| platform_error(format!("invalid fcitx5 selection reply: {error}")))
}

#[cfg(not(target_os = "linux"))]
pub fn selection_text() -> Result<String, BackendError> {
    Err(BackendError::new(
        BackendErrorCode::Unsupported,
        "fcitx5 is only available on Linux",
    ))
}

#[cfg(target_os = "linux")]
pub fn available() -> bool {
    plugin_diagnostics()["loaded"].as_bool().unwrap_or(false)
}

#[cfg(any(target_os = "linux", test))]
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) enum ReloadWait {
    Wait,
    Probe,
    KeptPreviousCopy,
}

#[cfg(any(target_os = "linux", test))]
pub(crate) fn reload_wait(
    previous: &str,
    current: Option<&str>,
    grace_elapsed: bool,
) -> ReloadWait {
    match current {
        Some(current) if current != previous => ReloadWait::Probe,
        Some(_) if grace_elapsed => ReloadWait::KeptPreviousCopy,
        Some(_) | None => ReloadWait::Wait,
    }
}

#[cfg(target_os = "linux")]
pub fn prepare_fcitx5(plan: &FcitxPluginInstallPlan, data_dir: &Path) -> Result<(), BackendError> {
    use dbus::blocking::BlockingSender;
    ensure_plugin_installed(plan)?.require_ready()?;
    let connection = dbus::blocking::Connection::new_session().map_err(dbus_error)?;
    let owner = |timeout| -> Result<String, BackendError> {
        let message = dbus::Message::new_method_call(
            "org.freedesktop.DBus",
            "/org/freedesktop/DBus",
            "org.freedesktop.DBus",
            "GetNameOwner",
        )
        .map_err(dbus_error)?
        .append1(DESTINATION);
        connection
            .send_with_reply_and_block(message, timeout)
            .map_err(dbus_error)?
            .read1::<String>()
            .map_err(dbus_error)
    };
    let previous_owner = owner(TIMEOUT)?;
    let reloaded = reload_fcitx5_if_plugin_updated(plan, data_dir);
    let interface_ready = |timeout: Duration| -> bool {
        let Ok(message) = dbus::Message::new_method_call(
            DESTINATION,
            OBJECT_PATH,
            "org.freedesktop.DBus.Introspectable",
            "Introspect",
        ) else {
            return false;
        };
        connection
            .send_with_reply_and_block(message, timeout)
            .ok()
            .and_then(|reply| reply.read1::<String>().ok())
            .is_some_and(|xml| xml.contains(INTERFACE))
    };
    let deadline = std::time::Instant::now() + READY_TIMEOUT;
    let owner_grace = std::time::Instant::now() + OWNER_CHANGE_GRACE;
    let mut awaiting_replacement = reloaded;
    loop {
        let remaining = deadline.saturating_duration_since(std::time::Instant::now());
        if remaining.is_zero() {
            return Err(BackendError::new(
                BackendErrorCode::Platform,
                format!(
                    "fcitx5 OpenLess interface did not become ready within {} seconds; enable the \
                     addon and restart fcitx5",
                    READY_TIMEOUT.as_secs()
                ),
            ));
        }
        if awaiting_replacement {
            let current = owner(TIMEOUT.min(remaining)).ok();
            match reload_wait(
                &previous_owner,
                current.as_deref(),
                std::time::Instant::now() >= owner_grace,
            ) {
                ReloadWait::Probe => awaiting_replacement = false,
                ReloadWait::KeptPreviousCopy => {
                    log::warn!(
                        "[fcitx] fcitx5 kept the addon copy it was started with (the daemon did \
                         not replace itself); the running copy still serves the interface"
                    );
                    awaiting_replacement = false;
                }
                ReloadWait::Wait => {
                    std::thread::sleep(POLL_INTERVAL.min(remaining));
                    continue;
                }
            }
        }
        if interface_ready(TIMEOUT.min(remaining)) {
            return Ok(());
        }
        std::thread::sleep(POLL_INTERVAL.min(remaining));
    }
}

#[cfg(not(target_os = "linux"))]
pub fn available() -> bool {
    false
}

#[cfg(any(target_os = "linux", test))]
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) enum ReloadPlan {
    Replaced,
    KeepRunningCopy,
    CliFallback,
}

#[cfg(any(target_os = "linux", test))]
pub(crate) fn reload_plan(can_restart: Option<bool>, dispatched: bool) -> ReloadPlan {
    if can_restart == Some(false) {
        return ReloadPlan::KeepRunningCopy;
    }
    if dispatched {
        return ReloadPlan::Replaced;
    }
    ReloadPlan::CliFallback
}

#[cfg(target_os = "linux")]
pub fn reload_running_fcitx5() -> bool {
    if !fcitx5_name_has_owner() {
        return false;
    }
    let can_restart = fcitx5_can_restart();
    let dispatched = can_restart != Some(false) && dispatch_fcitx5_restart();
    match reload_plan(can_restart, dispatched) {
        ReloadPlan::Replaced => {
            log::info!("[fcitx] reloaded fcitx5 after addon update");
            true
        }
        ReloadPlan::KeepRunningCopy => {
            log::info!(
                "[fcitx] the session owns fcitx5 and it does not replace itself; the running addon \
                 copy keeps serving and the installed copy loads when the daemon next starts"
            );
            false
        }
        ReloadPlan::CliFallback => spawn_detached_fcitx5_restart(),
    }
}

#[cfg(target_os = "linux")]
fn fcitx5_can_restart() -> Option<bool> {
    use dbus::blocking::BlockingSender;
    let connection = dbus::blocking::Connection::new_session().ok()?;
    let message = dbus::Message::new_method_call(
        DESTINATION,
        CONTROLLER_PATH,
        CONTROLLER_INTERFACE,
        "CanRestart",
    )
    .ok()?;
    connection
        .send_with_reply_and_block(message, CONTROLLER_TIMEOUT)
        .ok()?
        .read1::<bool>()
        .ok()
}

#[cfg(target_os = "linux")]
fn dispatch_fcitx5_restart() -> bool {
    use dbus::blocking::BlockingSender;
    let Ok(connection) = dbus::blocking::Connection::new_session() else {
        return false;
    };
    let Ok(message) = dbus::Message::new_method_call(
        DESTINATION,
        CONTROLLER_PATH,
        CONTROLLER_INTERFACE,
        "Restart",
    ) else {
        return false;
    };
    match connection.send_with_reply_and_block(message, CONTROLLER_TIMEOUT) {
        Ok(_) => true,
        Err(error) => {
            log::warn!(
                "[fcitx] D-Bus Restart unavailable ({error}); falling back to a detached fcitx5 -r"
            );
            false
        }
    }
}

#[cfg(target_os = "linux")]
fn spawn_detached_fcitx5_restart() -> bool {
    use std::process::Stdio;
    match std::process::Command::new("fcitx5")
        .arg("-r")
        .stdin(Stdio::null())
        .stdout(Stdio::null())
        .stderr(Stdio::null())
        .spawn()
    {
        Ok(child) => {
            let pid = child.id();
            drop(child);
            log::info!("[fcitx] spawned a detached fcitx5 -r (pid {pid})");
            true
        }
        Err(error) => {
            log::warn!("[fcitx] could not spawn fcitx5 -r: {error}");
            false
        }
    }
}

#[cfg(not(target_os = "linux"))]
pub fn reload_running_fcitx5() -> bool {
    false
}

#[cfg(target_os = "linux")]
fn fcitx5_name_has_owner() -> bool {
    use dbus::blocking::BlockingSender;
    let Ok(connection) = dbus::blocking::Connection::new_session() else {
        return false;
    };
    let Ok(message) = dbus::Message::new_method_call(
        "org.freedesktop.DBus",
        "/org/freedesktop/DBus",
        "org.freedesktop.DBus",
        "NameHasOwner",
    ) else {
        return false;
    };
    connection
        .send_with_reply_and_block(message.append1(DESTINATION), Duration::from_millis(1000))
        .map(|reply| reply.read1::<bool>().unwrap_or(false))
        .unwrap_or(false)
}

#[cfg(target_os = "linux")]
pub(crate) fn publish_clipboard(text: &str) -> Result<(), BackendError> {
    use dbus::blocking::BlockingSender;
    let connection = dbus::blocking::Connection::new_session().map_err(dbus_error)?;
    let message =
        dbus::Message::new_method_call(DESTINATION, OBJECT_PATH, INTERFACE, "SetClipboardText")
            .map_err(|error| {
                platform_error(format!("failed to build fcitx5 clipboard call: {error}"))
            })?
            .append1(text.to_string());
    let reply = connection
        .send_with_reply_and_block(without_activation(message), TIMEOUT)
        .map_err(unknown_write)?;
    if reply.read1::<bool>().map_err(unknown_write)? {
        Ok(())
    } else {
        Err(platform_error(
            "fcitx5 clipboard addon is unavailable".to_string(),
        ))
    }
}

#[cfg(target_os = "linux")]
fn dbus_error(error: impl std::fmt::Display) -> BackendError {
    BackendError::new(
        BackendErrorCode::Unsupported,
        format!("fcitx5 DBus service is unavailable: {error}"),
    )
}

#[cfg(target_os = "linux")]
fn platform_error(message: String) -> BackendError {
    BackendError::new(BackendErrorCode::Platform, message)
}

#[cfg(test)]
mod tests {
    #[test]
    fn plugin_status_validates_exact_hotkey_interface_members_and_signatures() {
        let full_xml = r#"<!DOCTYPE node PUBLIC "-//freedesktop//DTD D-BUS Object Introspection 1.0//EN"
 "http://www.freedesktop.org/standards/dbus/1.0/introspect.dtd">
<node>
  <interface name="org.fcitx.Fcitx.OpenLess1">
    <method name="CaptureFocusedDictationTarget"><arg type="s" direction="in"/><arg type="i" direction="out"/></method>
    <method name="CommitDictationTarget"><arg type="s" direction="in"/><arg type="s" direction="in"/><arg type="i" direction="out"/></method>
    <method name="DictationTargetProgram"><arg type="s" direction="in"/><arg type="s" direction="out"/></method>
    <method name="SetHotkeyRaw"><arg type="u" direction="in"/><arg type="u" direction="in"/></method>
    <method name="SetQaHotkeyRaw"><arg type="u"/><arg type="u" direction="in"/></method>
    <method name="SetSelectionPolishHotkeyRaw"><arg type="u" direction="in"/><arg type="u" direction="in"/></method>
    <method name="SetTranslationHotkeyRaw"><arg type="u" direction="in"/><arg type="u" direction="in"/></method>
    <method name="SetSkipAutoStyleHotkeyRaw"><arg type="u" direction="in"/><arg type="u" direction="in"/></method>
    <signal name="DictationKeyEvent"><arg type="u"/><arg type="u"/><arg type="b"/></signal>
    <signal name="DictationKeyCombined"><arg type="u" direction="out"/><arg type="u" direction="out"/><arg type="b" direction="out"/></signal>
    <signal name="QaShortcutEvent"><arg type="u"/><arg type="u"/><arg type="b"/></signal>
    <signal name="SelectionPolishEvent"><arg type="u"/><arg type="u"/><arg type="b"/></signal>
    <signal name="TranslationModifierEvent"><arg type="u"/><arg type="u"/><arg type="b"/></signal>
    <signal name="SkipAutoStyleEvent"><arg type="u"/><arg type="u"/><arg type="b"/></signal>
  </interface>
</node>"#;
        let old = full_xml.replace(r#"type="i" direction="out""#, r#"type="b" direction="out""#);
        assert_eq!(plugin_status(Some(&old), true)["insertionReady"], false);
        let ready = plugin_status(Some(full_xml), true);
        assert_eq!(ready["loaded"], true);
        assert_eq!(ready["insertionReady"], true);
        assert_eq!(ready["metadataReady"], true);
        assert_eq!(ready["hotkeysReady"], true);
        assert_eq!(ready["enterFinishReady"], false);
        assert_eq!(ready["autoEnterReady"], false);
        assert_eq!(ready["missingHotkeyMembers"], serde_json::json!([]));

        let with_enter_xml = full_xml.replace(
            r#"<signal name="SkipAutoStyleEvent"><arg type="u"/><arg type="u"/><arg type="b"/></signal>"#,
            concat!(
                r#"<signal name="SkipAutoStyleEvent"><arg type="u"/><arg type="u"/><arg type="b"/></signal>"#,
                r#"<method name="SetRecordingEnterFinish"><arg type="b" direction="in"/></method>"#,
                r#"<method name="SendReturnDictationTarget"><arg type="s" direction="in"/><arg type="b" direction="out"/></method>"#,
                r#"<signal name="RecordingEnterFinishEvent"><arg type="u"/><arg type="u"/><arg type="b"/></signal>"#,
            ),
        );
        let with_enter = plugin_status(Some(&with_enter_xml), true);
        assert_eq!(with_enter["hotkeysReady"], true);
        assert_eq!(with_enter["enterFinishReady"], true);
        assert_eq!(with_enter["autoEnterReady"], true);

        let stopped = plugin_status(Some(full_xml), false);
        assert_eq!(stopped["loaded"], false);
        assert_eq!(stopped["insertionReady"], false);
        assert_eq!(stopped["metadataReady"], false);
        assert_eq!(stopped["hotkeysReady"], false);

        let style_pack_only_xml = r#"<node>
  <interface name="org.fcitx.Fcitx.OpenLess1">
    <method name="SetHotkeyRaw"><arg type="u" direction="in"/><arg type="u" direction="in"/></method>
    <method name="SetQaHotkeyRaw"><arg type="u" direction="in"/><arg type="u" direction="in"/></method>
    <method name="SetSelectionPolishHotkeyRaw"><arg type="u" direction="in"/><arg type="u" direction="in"/></method>
    <method name="SetTranslationHotkeyRaw"><arg type="u" direction="in"/><arg type="u" direction="in"/></method>
    <method name="SetSkipAutoStyleHotkeyRaw"><arg type="u" direction="in"/><arg type="u" direction="in"/></method>
    <signal name="QaShortcutEvent"><arg type="u"/><arg type="u"/><arg type="b"/></signal>
    <signal name="SelectionPolishEvent"><arg type="u"/><arg type="u"/><arg type="b"/></signal>
    <signal name="TranslationModifierEvent"><arg type="u"/><arg type="u"/><arg type="b"/></signal>
    <signal name="SkipAutoStyleEvent"><arg type="u"/><arg type="u"/><arg type="b"/></signal>
    <signal name="StylePackHotkeyEvent"><arg type="u"/><arg type="u"/><arg type="b"/></signal>
  </interface>
</node>"#;
        let missing_dictation = plugin_status(Some(style_pack_only_xml), true);
        assert_eq!(missing_dictation["loaded"], true);
        assert_eq!(missing_dictation["hotkeysReady"], false);
        let missing = missing_dictation["missingHotkeyMembers"]
            .as_array()
            .unwrap();
        assert!(missing.contains(&serde_json::json!("signal:DictationKeyEvent(uub)")));
        assert!(missing.contains(&serde_json::json!("signal:DictationKeyCombined(uub)")));

        let wrong_kind = full_xml.replace(
            r#"<signal name="DictationKeyEvent"><arg type="u"/><arg type="u"/><arg type="b"/></signal>"#,
            r#"<method name="DictationKeyEvent"><arg type="u"/><arg type="u"/><arg type="b"/></method>"#,
        );
        assert_eq!(plugin_status(Some(&wrong_kind), true)["hotkeysReady"], false);

        let wrong_sig = full_xml.replace(
            r#"<method name="SetHotkeyRaw"><arg type="u" direction="in"/><arg type="u" direction="in"/></method>"#,
            r#"<method name="SetHotkeyRaw"><arg type="s" direction="in"/></method>"#,
        );
        assert_eq!(plugin_status(Some(&wrong_sig), true)["hotkeysReady"], false);

        let nested_and_comment = format!(
            "<node><!-- {INTERFACE} SetHotkeyRaw DictationKeyEvent DictationKeyCombined -->\
             <interface name=\"{INTERFACE}0\"><method name=\"SetHotkeyRaw\"/></interface>\
             <node name=\"child\">{}</node></node>",
            full_xml.split_once("<node>").unwrap().1.rsplit_once("</node>").unwrap().0
        );
        let nested_status = plugin_status(Some(&nested_and_comment), true);
        assert_eq!(nested_status["loaded"], false);
        assert_eq!(nested_status["hotkeysReady"], false);

        assert_eq!(plugin_status(Some("<node><broken"), true)["hotkeysReady"], false);
    }

    #[cfg(target_os = "linux")]
    #[test]
    fn addon_calls_never_activate_an_absent_input_method() {
        let message = dbus::Message::new_method_call(super::DESTINATION, super::OBJECT_PATH, super::INTERFACE, "SetHotkeyRaw").unwrap();
        assert!(!super::without_activation(message).get_auto_start());
    }
    #[test]
    fn linux_app_identity_is_stable_and_never_accepts_a_path_or_command() {
        assert_eq!(super::linux_input_app("google-chrome").unwrap().id, "linux:google-chrome");
        assert!(super::linux_input_app("/usr/bin/chrome").is_none());
        assert!(super::linux_input_app("chrome --flag").is_none());
        assert!(super::linux_input_app("").is_none());
    }
    use super::*;

    #[cfg(target_os = "linux")]
    #[test]
    fn only_a_known_read_only_refusal_allows_a_manual_copy() {
        assert_eq!(Capture::try_from(-1).unwrap(), Capture::Missing);
        assert_eq!(Capture::try_from(0).unwrap(), Capture::Blocked);
        assert_eq!(Capture::try_from(1).unwrap(), Capture::WholeText);
        assert_eq!(Capture::try_from(2).unwrap(), Capture::Observable);
        assert_eq!(Capture::try_from(3).unwrap_err().code, BackendErrorCode::Platform);
        assert!(submission(Ok(1)).is_ok());
        for (reply, expected) in [
            (0, BackendErrorCode::Cancelled),
            (-1, BackendErrorCode::Unsupported),
            (42, BackendErrorCode::OutcomeUnknown),
        ] {
            let error = submission(Ok(reply)).unwrap_err();
            assert_eq!(error.code, expected);
            assert_eq!(
                openless_core::text_delivery::preflight_rejected(&error),
                reply == -1
            );
        }
    }

    #[cfg(target_os = "linux")]
    #[test]
    fn lost_commit_reply_never_copies_or_recommits_on_private_bus() {
        let status = std::process::Command::new("dbus-run-session")
            .arg("--").arg(std::env::current_exe().unwrap())
            .args(["--exact", "fcitx5::tests::lost_commit_reply_private_bus_child"])
            .env("OPENLESS_TEST_LOST_COMMIT", "1")
            .env_remove("DISPLAY").env_remove("WAYLAND_DISPLAY")
            .status().unwrap();
        assert!(status.success());
    }

    #[cfg(target_os = "linux")]
    #[tokio::test]
    async fn lost_commit_reply_private_bus_child() {
        if std::env::var_os("OPENLESS_TEST_LOST_COMMIT").is_none() { return; }
        use dbus::{channel::{MatchingReceiver, Sender}, message::MatchRule};
        use std::sync::{Arc, atomic::{AtomicBool, AtomicUsize, Ordering}};
        let commits = Arc::new(AtomicUsize::new(0));
        let copies = Arc::new(AtomicUsize::new(0));
        let running = Arc::new(AtomicBool::new(true));
        let (server_commits, server_copies, server_running) = (commits.clone(), copies.clone(), running.clone());
        let (ready, started) = std::sync::mpsc::channel();
        let server = std::thread::spawn(move || {
            let connection = dbus::blocking::Connection::new_session().unwrap();
            connection.request_name(DESTINATION, false, true, false).unwrap();
            let mut rule = MatchRule::new();
            rule.msg_type = Some(dbus::MessageType::MethodCall);
            rule.path = Some(OBJECT_PATH.into());
            connection.start_receive(rule, Box::new(move |message, connection| {
                match message.member().as_deref() {
                    Some("CommitDictationTarget") => { server_commits.fetch_add(1, Ordering::SeqCst); }
                    Some("SetClipboardText") => {
                        server_copies.fetch_add(1, Ordering::SeqCst);
                        let _ = connection.send(message.method_return().append1(true));
                    }
                    Some("CancelDictationTarget") => { let _ = connection.send(message.method_return().append1(true)); }
                    _ => {}
                }
                true
            }));
            ready.send(()).unwrap();
            while server_running.load(Ordering::Acquire) { connection.process(Duration::from_millis(20)).unwrap(); }
        });
        started.recv_timeout(Duration::from_secs(2)).unwrap();
        let session_for = |program: &str| {
            let mut lease = FcitxTargetLease::new(openless_core::SessionId::new());
            lease.capture = Capture::Observable;
            lease.program = program.to_owned();
            let target = Arc::new(lease);
            Fcitx5InsertionSession {
                references: Default::default(),
                clipboard: crate::LinuxClipboard::default().for_dictation(),
                clipboard_fallback: true,
                ticket: target.ticket.clone(),
                target,
                references_enabled: false,
                restore_clipboard: false,
                auto_enter_after_insert: false,
                closed: Arc::default(),
                cancelled: Arc::default(),
                pending_return: Arc::default(),
                delivery: Default::default(),
            }
        };
        for program in ["geany", "", " "] {
            let mut editor = session_for(program);
            editor.clipboard_fallback = false;
            assert!(!editor.supports_streaming());
            assert_eq!(editor.write("part".into()).await.unwrap().written_chars, 0);
            let error = editor.finish("ident\n    next_line".into()).await.unwrap_err();
            assert_eq!(error.code, BackendErrorCode::Unsupported);
            assert!(!editor.send_return_after_insert().await.unwrap());
        }
        assert_eq!(commits.load(Ordering::SeqCst), 0);
        assert_eq!(copies.load(Ordering::SeqCst), 0);
        let recoverable = session_for("geany");
        let protected = recoverable
            .finish("first\n  second".into())
            .await
            .unwrap_err();
        assert_eq!(protected.message, "insert_clipboard_protected");
        assert_eq!(commits.load(Ordering::SeqCst), 0);
        assert_eq!(copies.load(Ordering::SeqCst), 0);
        let mut blocked = session_for("password");
        Arc::get_mut(&mut blocked.target).unwrap().capture = Capture::Blocked;
        assert_eq!(
            blocked.finish("private".into()).await.unwrap_err().code,
            BackendErrorCode::Cancelled
        );
        assert_eq!(commits.load(Ordering::SeqCst), 0);
        assert_eq!(copies.load(Ordering::SeqCst), 0);
        let mut whole = session_for("unobservable-client");
        Arc::get_mut(&mut whole.target).unwrap().capture = Capture::WholeText;
        assert!(!whole.supports_streaming());
        for text in ["first", " and last"] {
            assert_eq!(whole.write(text.into()).await.unwrap().written_chars, 0);
        }
        assert_eq!(commits.load(Ordering::SeqCst), 0);
        assert_eq!(
            whole
                .finish("first and last".into())
                .await
                .unwrap_err()
                .code,
            BackendErrorCode::OutcomeUnknown
        );
        assert_eq!(commits.load(Ordering::SeqCst), 1);
        for streaming in [false, true] {
            let session = session_for("xfce4-terminal");
            assert!(session.supports_streaming());
            let before = commits.load(Ordering::SeqCst);
            if streaming {
                assert_eq!(session.write("first chunk".into()).await.unwrap_err().code, BackendErrorCode::OutcomeUnknown);
            }
            for _ in 0..2 {
                assert_eq!(session.finish("final text".into()).await.unwrap_err().code, BackendErrorCode::OutcomeUnknown);
            }
            assert_eq!(session.copy("must not copy".into()).await.unwrap_err().code, BackendErrorCode::OutcomeUnknown);
            assert_eq!(commits.load(Ordering::SeqCst), before + 1);
            assert_eq!(copies.load(Ordering::SeqCst), 0);
        }
        running.store(false, Ordering::Release);
        server.join().unwrap();
    }

    #[cfg(target_os = "linux")]
    #[tokio::test]
    async fn material_delivery_outcome_unknown_never_runs_fallback() {
        let result = openless_core::text_delivery::recover_rejected(
            Err(unknown_write("lost material reply")),
            true,
            || async { panic!("ambiguous material must not be copied") },
        )
        .await;
        assert_eq!(result.unwrap_err().code, BackendErrorCode::OutcomeUnknown);
    }

    #[test]
    fn missing_plugin_is_a_startup_error_with_recovery_instructions() {
        let error = FcitxPluginStatus::Missing.require_ready().unwrap_err();
        assert_eq!(error.code, BackendErrorCode::Platform);
        assert!(error.message.contains("reinstall"));
        assert!(FcitxPluginStatus::Ready.require_ready().is_ok());
    }

    #[test]
    fn boot_time_and_process_start_are_parsed_from_proc() {
        let stat = "cpu  1 2 3\nbtime 1700000000\nprocesses 42\n";
        assert_eq!(parse_boot_time(stat), Some(1_700_000_000));
        assert_eq!(parse_boot_time("cpu 1 2 3\n"), None);

        let pid_stat = "38066 (bash) S 32218 38066 38066 0 -1 4194304 245 0 0 0 0 0 0 0 20 0 1 0 284037 10760192 917 18446744073709551615 93845596229632";
        assert_eq!(parse_process_start_ticks(pid_stat), Some(284037));
        let paren_comm =
            "999 (fcitx5 (5.1)) S 1 999 999 0 -1 4194304 1 0 0 0 0 0 0 0 20 0 1 0 77777 13";
        assert_eq!(parse_process_start_ticks(paren_comm), Some(77777));
        assert_eq!(parse_process_start_ticks(""), None);
        assert_eq!(parse_process_start_ticks("1 (short) S 1"), None);
    }

    #[test]
    fn a_plugin_newer_than_the_running_fcitx5_asks_for_a_restart() {
        let boot = 1_700_000_000;
        let started = 2500;
        assert!(!plugin_is_newer_than_running_fcitx5(
            boot + 10,
            boot,
            started
        ));
        assert!(!plugin_is_newer_than_running_fcitx5(
            boot + 25,
            boot,
            started
        ));
        assert!(plugin_is_newer_than_running_fcitx5(
            boot + 600,
            boot,
            started
        ));
    }

    #[test]
    fn a_daemon_holding_another_copy_always_asks_for_a_restart() {
        assert_eq!(
            reload_reason(Some("abc"), "abc", false, false),
            Some(ReloadReason::DaemonHoldsOtherCopy)
        );
        assert_eq!(reload_reason(Some("abc"), "abc", false, true), None);
    }

    #[test]
    fn a_daemon_that_cannot_replace_itself_keeps_serving_the_installed_addon() {
        assert_eq!(
            reload_wait(":1.27", Some(":1.27"), true),
            ReloadWait::KeptPreviousCopy
        );
        assert_eq!(reload_wait(":1.27", None, true), ReloadWait::Wait);
        assert_eq!(reload_wait(":1.27", Some(":1.27"), false), ReloadWait::Wait);
        assert_eq!(
            reload_wait(":1.27", Some(":1.471"), true),
            ReloadWait::Probe
        );
    }

    #[test]
    fn a_session_owned_daemon_is_not_replaced_by_a_competing_one() {
        assert_eq!(reload_plan(Some(false), false), ReloadPlan::KeepRunningCopy);
        assert_eq!(reload_plan(Some(false), true), ReloadPlan::KeepRunningCopy);
        assert_eq!(reload_plan(Some(true), true), ReloadPlan::Replaced);
        assert_eq!(reload_plan(Some(true), false), ReloadPlan::CliFallback);
        assert_eq!(reload_plan(None, true), ReloadPlan::Replaced);
        assert_eq!(reload_plan(None, false), ReloadPlan::CliFallback);
    }

    #[test]
    fn a_deleted_plugin_mapping_still_reports_the_copy_the_daemon_loaded() {
        let replaced = "7f8e028d1000-7f8e028e1000 r--p 00000000 08:01 1056766 \
             /usr/lib/x86_64-linux-gnu/fcitx5/libopenless.so (deleted)\n";
        assert_eq!(
            parse_maps_plugin_path(replaced),
            Some(PathBuf::from(
                "/usr/lib/x86_64-linux-gnu/fcitx5/libopenless.so"
            ))
        );
        let live =
            "7f8e028d1000-7f8e028e1000 r--p 00000000 08:01 1056766 /usr/lib/fcitx5/libopenless.so\n";
        assert_eq!(
            parse_maps_plugin_path(live),
            Some(PathBuf::from("/usr/lib/fcitx5/libopenless.so"))
        );
        assert_eq!(
            parse_maps_plugin_path("1-2 r--p 00000000 00:00 0 /usr/lib/libgtk.so\n"),
            None
        );
    }

    #[test]
    fn the_packaged_addon_is_searched_before_a_manual_install() {
        let dirs = plugin_library_search_dirs(&["x86_64-linux-gnu".to_string()]);
        assert!(
            !dirs.contains(&PathBuf::from("/usr/local/lib/fcitx5")),
            "a manual install must not masquerade as the packaged addon: {dirs:?}"
        );
        let multiarch = dirs
            .iter()
            .position(|dir| dir == Path::new("/usr/lib/x86_64-linux-gnu/fcitx5"))
            .expect("multiarch addon dir");
        assert!(
            multiarch == 0,
            "the multiarch package dir must be searched first: {dirs:?}"
        );
        let twice = plugin_library_search_dirs(&[
            "x86_64-linux-gnu".to_string(),
            "x86_64-linux-gnu".to_string(),
        ]);
        assert_eq!(twice, dirs);
    }

    #[test]
    fn the_daemon_maps_the_plugin_we_read_from_proc() {
        let maps = "7f00-8000 r-xp 00000000 08:01 42 /usr/lib/fcitx5/libother.so
\
                    8000-9000 r-xp 00000000 08:01 43 /usr/lib/x86_64-linux-gnu/fcitx5/libopenless.so
";
        assert_eq!(
            parse_maps_plugin_path(maps),
            Some(PathBuf::from(
                "/usr/lib/x86_64-linux-gnu/fcitx5/libopenless.so"
            ))
        );
        assert_eq!(parse_maps_plugin_path(""), None);
        assert_eq!(
            parse_maps_plugin_path("1-2 r-xp 0 00:00 0 /usr/lib/fcitx5/libopenless.so.old"),
            None
        );
    }

    #[test]
    fn the_package_plugin_wins_over_a_per_user_copy() {
        let system = Path::new("/usr/lib/x86_64-linux-gnu/fcitx5/libopenless.so");
        let user = Path::new("/home/u/.local/lib/fcitx5/libopenless.so");
        assert_eq!(
            resolve_plugin_source(Some(system), user),
            PluginSource::System
        );
        let missing = Path::new("/definitely/not/here/libopenless.so");
        assert_eq!(
            resolve_plugin_source(None, &PathBuf::from("/tmp/x")),
            PluginSource::None
        );
        assert!(!missing.is_file());
        assert_eq!(
            resolve_plugin_source(None, Path::new("/definitely/not/here")),
            PluginSource::None
        );
    }

    #[test]
    fn a_per_user_copy_only_shadows_when_the_package_has_the_addon() {
        let home = tempfile::tempdir().expect("temp home");
        let user = home.path().join(".local/lib/fcitx5/libopenless.so");
        assert!(!shadows_package_plugin(true, &user));
        assert!(!shadows_package_plugin(false, &user));
        std::fs::create_dir_all(user.parent().expect("user addon dir"))
            .expect("create user addon dir");
        std::fs::write(&user, b"stale per-user copy").expect("write user addon");
        assert!(shadows_package_plugin(true, &user));
        assert!(!shadows_package_plugin(false, &user));
    }

    #[test]
    fn reload_is_driven_by_content_before_mtime() {
        assert_eq!(
            reload_reason(Some("abc"), "abc", true, true),
            Some(ReloadReason::NewerThanDaemon)
        );
        assert_eq!(reload_reason(Some("abc"), "abc", false, true), None);
        assert_eq!(
            reload_reason(Some("abc"), "def", false, true),
            Some(ReloadReason::ContentChanged)
        );
        assert_eq!(
            reload_reason(None, "abc", false, true),
            Some(ReloadReason::ContentChanged)
        );
    }

    #[test]
    fn probing_the_plugin_never_writes_anything() {
        let home = tempfile::tempdir().unwrap();
        let layout = LinuxResourceLayout {
            package_kind: crate::LinuxPackageKind::SystemPackage,
            resource_root: PathBuf::from("/usr/lib/openless/resources"),
        };
        let plan = FcitxPluginInstallPlan::for_layout(&layout, home.path()).unwrap();
        let library_dir = plan.target_library.parent().unwrap().to_path_buf();
        let config_dir = plan.target_config.parent().unwrap().to_path_buf();

        assert!(
            !library_dir.exists(),
            "probe must not create {}",
            library_dir.display()
        );
        assert!(
            !config_dir.exists(),
            "probe must not create {}",
            config_dir.display()
        );
    }

    #[test]
    fn removing_a_shadowing_copy_leaves_other_addons_alone() {
        let home = tempfile::tempdir().unwrap();
        let layout = LinuxResourceLayout {
            package_kind: crate::LinuxPackageKind::SystemPackage,
            resource_root: PathBuf::from("/usr/lib/openless/resources"),
        };
        let plan = FcitxPluginInstallPlan::for_layout(&layout, home.path()).unwrap();
        for path in [&plan.target_library, &plan.target_config] {
            std::fs::create_dir_all(path.parent().unwrap()).unwrap();
            std::fs::write(path, b"stale").unwrap();
        }
        let neighbour = plan
            .target_config
            .parent()
            .unwrap()
            .join("other-addon.conf");
        std::fs::write(&neighbour, b"keep me").unwrap();

        assert!(!remove_shadowing_user_copy(&plan, false));
        assert!(plan.target_library.is_file());

        assert!(remove_shadowing_user_copy(&plan, true));
        assert!(!plan.target_library.exists());
        assert!(!plan.target_config.exists());
        assert_eq!(std::fs::read(&neighbour).unwrap(), b"keep me");
    }

    #[test]
    fn plugin_plan_is_probe_only_for_system_packages() {
        let layout = LinuxResourceLayout {
            package_kind: crate::LinuxPackageKind::SystemPackage,
            resource_root: PathBuf::from("/usr/lib/openless/resources"),
        };
        let plan = FcitxPluginInstallPlan::for_layout(&layout, Path::new("/home/test")).unwrap();
        assert_eq!(
            plan.target_library,
            PathBuf::from("/home/test/.local/lib/fcitx5/libopenless.so")
        );
        assert_eq!(
            plan.target_config,
            PathBuf::from("/home/test/.local/share/fcitx5/addon/openless.conf")
        );
    }
}
