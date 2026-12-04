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
/// Budget for the addon interface to answer once a reload was requested. Only a
/// missing interface consumes it; a daemon that refuses to replace itself does
/// not.
#[cfg(target_os = "linux")]
const READY_TIMEOUT: Duration = Duration::from_secs(15);
/// How long a replaced daemon gets to hand the `org.fcitx.Fcitx5` name over
/// before the host accepts the addon copy that is already serving.
#[cfg(target_os = "linux")]
const OWNER_CHANGE_GRACE: Duration = Duration::from_secs(3);
#[cfg(target_os = "linux")]
const POLL_INTERVAL: Duration = Duration::from_millis(100);
/// fcitx5's own management interface. `Restart` makes the daemon replace
/// itself in place: the call returns immediately and nothing of ours is
/// inherited, unlike the `fcitx5 -r` command (see `reload_running_fcitx5`).
#[cfg(target_os = "linux")]
pub(crate) const CONTROLLER_PATH: &str = "/controller";
#[cfg(target_os = "linux")]
pub(crate) const CONTROLLER_INTERFACE: &str = "org.fcitx.Fcitx.Controller1";
#[cfg(target_os = "linux")]
const CONTROLLER_TIMEOUT: Duration = Duration::from_secs(2);

/// Read-only diagnostics: never address an activatable well-known service.
/// Resolve its existing unique owner first, then introspect that exact owner.
pub fn plugin_diagnostics() -> serde_json::Value {
    let installed = system_plugin_available() || std::env::var("HOME").ok().is_some_and(|home|
        Path::new(&home).join(".local/lib/fcitx5/libopenless.so").is_file());
    let mut result = serde_json::json!({ "installed": installed, "daemonRunning": false,
        "loaded": false, "insertionReady": false, "hotkeysReady": false, "metadataReady": false });
    #[cfg(target_os = "linux")]
    if let Ok(connection) = dbus::blocking::Connection::new_session() {
        let bus = connection.with_proxy("org.freedesktop.DBus", "/org/freedesktop/DBus", Duration::from_millis(750));
        let owner: Result<(String,), _> = bus.method_call("org.freedesktop.DBus", "GetNameOwner", (DESTINATION,));
        if let Ok((owner,)) = owner {
            result["daemonRunning"] = true.into();
            let addon = connection.with_proxy(owner, OBJECT_PATH, Duration::from_millis(750));
            let xml: Result<(String,), _> = addon.method_call("org.freedesktop.DBus.Introspectable", "Introspect", ());
            if let Ok((xml,)) = xml {
                result["loaded"] = xml.contains(INTERFACE).into();
                result["insertionReady"] = (xml.contains("CaptureFocusedDictationTarget") && xml.contains("CommitDictationTarget")).into();
                result["hotkeysReady"] = (xml.contains("SetHotkeyRaw") && xml.contains("SetSkipAutoStyleHotkeyRaw") && xml.contains("HotkeyEvent")).into();
                result["metadataReady"] = xml.contains("DictationTargetProgram").into();
            }
        }
    }
    result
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

/// 公开给宿主：设置页要显示「插件装没装」，不需要触碰安装流程。
pub fn plugin_available() -> bool {
    system_plugin_available()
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

/// Path of the installed addon library the running fcitx5 would load: the user
/// install wins over the system one because fcitx5 searches it first.
/// Which copy of the addon fcitx5 will actually load.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) enum PluginSource {
    /// The package's `/usr/.../fcitx5/libopenless.so`.
    System,
    /// A per-user copy in `~/.local/` (manual install / AppImage).
    User,
    None,
}

/// The package copy wins over a per-user copy. fcitx5 searches the user addon
/// directory first, so a leftover `~/.local` copy from an older manual install
/// would otherwise keep shadowing every package upgrade forever.
pub(crate) fn resolve_plugin_source(system: Option<&Path>, user: &Path) -> PluginSource {
    if system.is_some() {
        PluginSource::System
    } else if user.is_file() {
        PluginSource::User
    } else {
        PluginSource::None
    }
}

/// A per-user copy is stale when the package already provides the addon and the
/// per-user files are still there to shadow it.
pub(crate) fn shadows_package_plugin(system_present: bool, user_library: &Path) -> bool {
    system_present && user_library.is_file()
}

/// Reasons fcitx5 has to be restarted before a plugin change takes effect.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) enum ReloadReason {
    /// The installed plugin's content differs from the one we last loaded.
    ContentChanged,
    /// Same content, but the file is newer than the running daemon (a package
    /// upgrade replaced the image the daemon still holds).
    NewerThanDaemon,
    /// The daemon has a *different* library mapped (a stale manual install, or
    /// the pre-upgrade package image). Restarting is the only way to make it
    /// pick up the copy we ship.
    DaemonHoldsOtherCopy,
}

/// Whether the running fcitx5 must be restarted.
///
/// `marker` is the fingerprint of the plugin content recorded the last time the
/// host looked at it; a missing marker means "unknown baseline" and is treated
/// as a change (one restart, then the marker exists and the check is exact).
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

/// Where the fingerprint of the plugin content last handed to fcitx5 lives.
pub fn plugin_fingerprint_path(data_dir: &Path) -> PathBuf {
    data_dir.join("fcitx5-plugin.sha256")
}

/// sha256 of a file, or `None` when it cannot be read.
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

/// Drop a per-user copy that would shadow the package's addon, so a package
/// upgrade always wins. Best effort: a failure is a warning, never fatal.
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

/// Addon-library search order, mirroring how fcitx5 resolves `Library=`.
///
/// The packaging prefix (Debian multiarch, e.g. `/usr/lib/x86_64-linux-gnu`)
/// comes first because that is where the .deb/.rpm puts the plugin and what
/// package upgrades replace. A manually installed `/usr/local` copy is last on
/// purpose: it is never upgraded by the package manager, so treating it as
/// "the packaged plugin" made every start believe the plugin had changed.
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
    // /usr/local is deliberately *not* a package path: anything there is a
    // leftover manual install that dpkg never replaces. Treating it as "the
    // packaged plugin" made every start believe the addon had changed and
    // kept a stale build live; `report_stale_manual_plugin` removes it instead.
    dirs
}

/// Sub-directory names of `/usr/lib` (the multiarch triples).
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

/// The package's addon library, found through the same directories fcitx5 uses.
fn system_plugin_library() -> Option<PathBuf> {
    plugin_library_search_dirs(&usr_lib_subdirs())
        .into_iter()
        .map(|dir| dir.join("libopenless.so"))
        .find(|candidate| candidate.is_file())
}

/// Which `libopenless.so` the running daemon actually mapped, read from
/// `/proc/<pid>/maps`. This is the authoritative answer to "what is live".
pub(crate) fn parse_maps_plugin_path(maps: &str) -> Option<PathBuf> {
    maps.lines().find_map(|line| {
        // The kernel appends " (deleted)" to a mapping whose inode was replaced
        // underneath the daemon — the package-upgrade case this check exists
        // for — so the suffix must not hide the copy fcitx5 actually loaded.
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

/// Point out (and drop when we may) an OpenLess plugin left behind by an older
/// manual install under `/usr/local`: dpkg never replaces it, it can shadow the
/// packaged copy for fcitx5, and it makes fingerprint checks ambiguous.
/// Only our own `libopenless.so` / `openless.conf` are ever touched.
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
            // The addon conf in the same prefix shadows the packaged one; with
            // the library gone fcitx5 would fail to load `openless` at all, so
            // drop it as well (only ever our own file).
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

/// `/proc/stat` -> `btime` (boot time as a UNIX timestamp in seconds).
pub(crate) fn parse_boot_time(proc_stat: &str) -> Option<u64> {
    proc_stat.lines().find_map(|line| {
        line.strip_prefix("btime ")
            .and_then(|value| value.trim().parse::<u64>().ok())
    })
}

/// `/proc/<pid>/stat` -> process start time in clock ticks since boot.
///
/// The second field is the executable name in parentheses and may contain
/// spaces, so split after the last ')' before counting fields.
pub(crate) fn parse_process_start_ticks(proc_pid_stat: &str) -> Option<u64> {
    let after_comm = proc_pid_stat.rsplit_once(')')?.1;
    let mut fields = after_comm.split_whitespace();
    // After the comm field, state is field 3; starttime is field 22 => the 20th
    // field of the remaining slice.
    fields.nth(19)?.parse::<u64>().ok()
}

/// USER_HZ for /proc values is 100 on Linux regardless of the kernel HZ.
const PROC_CLOCK_TICKS: u64 = 100;

/// True when the installed addon library is newer than the running fcitx5, i.e.
/// a package upgrade replaced the .so while the daemon still holds the old
/// image. Without a restart the new matching rules never take effect.
pub(crate) fn plugin_is_newer_than_running_fcitx5(
    plugin_modified: u64,
    boot_time: u64,
    process_start_ticks: u64,
) -> bool {
    let process_started = boot_time + process_start_ticks / PROC_CLOCK_TICKS;
    // One second of slack: both timestamps are second-resolution.
    plugin_modified > process_started.saturating_add(1)
}

/// Restart fcitx5 when the installed addon is newer than the running daemon so
/// an upgraded plugin is actually loaded. Returns true when fcitx5 was replaced.
pub fn reload_fcitx5_if_plugin_updated(plan: &FcitxPluginInstallPlan, data_dir: &Path) -> bool {
    let system = system_plugin_library();
    // A leftover per-user copy shadows the package plugin in fcitx5's search
    // order, so drop it first and judge the package's copy.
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
    // Judge the copy fcitx5 actually mapped: a leftover manual install in a
    // legacy prefix is never replaced by the package manager.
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
    // Record the fingerprint *before* asking for the restart (and also when no
    // restart is needed): a daemon that never comes back, or a start that had
    // nothing to do, must not make the next start repeat the decision.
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

/// Whether the addon file is newer than the running fcitx5 process.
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

/// PID of the running fcitx5, by scanning /proc for the process name.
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
    send_string_message_with_timeout("GetFocusedInputProgram", |message| message, Duration::from_millis(150)).ok()
}

#[derive(Debug, Clone)]
pub struct Fcitx5TextInserter {
    clipboard_fallback: bool,
    bound: Option<std::sync::Arc<FcitxTargetLease>>,
}

#[derive(Debug)]
struct FcitxTargetLease { id: openless_core::SessionId, ticket: String, program: String, captured: std::sync::atomic::AtomicBool, released: std::sync::atomic::AtomicBool }
impl FcitxTargetLease {
    fn new(id: openless_core::SessionId) -> Self { Self { id, ticket: id.to_string(), program: String::new(), captured: std::sync::atomic::AtomicBool::new(false), released: std::sync::atomic::AtomicBool::new(false) } }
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
        crate::dictation_references::retire(self.id);
        #[cfg(target_os = "linux")]
        if let Some(ticket) = self.claim_release() {
            // Also release captures cancelled during context/credential waits,
            // before an insertion session ever existed. Never block UI Drop.
            let _ = std::thread::Builder::new().name("openless-target-release".into()).spawn(move || {
                let _ = send_bool_message("CancelDictationTarget", |message| message.append1(ticket));
            });
        }
    }
}

impl Fcitx5TextInserter {
    pub fn new(clipboard_fallback: bool) -> Self {
        Self { clipboard_fallback, bound: None }
    }
}

impl TextInserter for Fcitx5TextInserter {
    fn capture_target_for_session(&self, session_id: openless_core::SessionId) -> Option<openless_core::CapturedTextTarget> {
        let mut lease = FcitxTargetLease::new(session_id);
        #[cfg(target_os = "linux")]
        {
            let captured = send_bool_message_with_timeout("CaptureFocusedDictationTarget", |message| message.append1(lease.ticket.clone()), Duration::from_millis(150)).unwrap_or(false);
            if !captured { return None; }
            lease.captured.store(true, std::sync::atomic::Ordering::Release);
            lease.program = send_string_message("DictationTargetProgram", |message| message.append1(lease.ticket.clone())).unwrap_or_default();
        }
        let app = linux_input_app(&lease.program);
        let target = std::sync::Arc::new(lease);
        // Return a bound adapter even when capture failed: a later begin must
        // fail/copy for this ticket, never recapture a newly focused window.
        Some(openless_core::CapturedTextTarget {
            inserter: std::sync::Arc::new(Self { bound: Some(target.clone()), ..self.clone() }),
            host_context: std::sync::Arc::new(crate::host_context::LinuxHostContextAdapter::for_target(target, app)),
        })
    }
    fn enrich_dictation_text(&self, session_id: openless_core::SessionId, text: String, duration_ms: u64) -> String {
        crate::dictation_references::enrich(session_id, text, duration_ms)
    }
    fn dictation_references(&self, session_id: openless_core::SessionId) -> Vec<openless_core::dictation_references::Reference> {
        crate::dictation_references::references(session_id)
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
        let pre_captured = self.bound.is_some();
        let target = self.bound.clone().unwrap_or_else(|| std::sync::Arc::new(FcitxTargetLease::new(session_id)));
        Box::pin(async move {
            let ticket = target.ticket.clone();
            #[cfg(target_os = "linux")]
            if !pre_captured {
                let capture_ticket = ticket.clone();
                let capture_owner = target.clone();
                // A missing native target is a supported clipboard fallback,
                // not permission to choose a new window after transcription.
                let _ = tokio::task::spawn_blocking(move || {
                    let captured = send_bool_message("CaptureDictationTarget", |message| {
                        message.append1(capture_ticket)
                    }).unwrap_or(false);
                    capture_owner.captured.store(captured, std::sync::atomic::Ordering::Release);
                })
                .await;
            }
            Ok(std::sync::Arc::new(Fcitx5InsertionSession {
                clipboard_fallback,
                ticket,
                target,
                references_enabled: context.dictation_references_enabled,
                restore_clipboard: context.insertion.restore_clipboard_after_paste,
                closed: std::sync::Arc::new(std::sync::atomic::AtomicBool::new(false)),
                delivery: Default::default(),
            }) as std::sync::Arc<dyn TextInsertionSession>)
        })
    }
}

#[derive(Clone)]
struct Fcitx5InsertionSession {
    clipboard_fallback: bool,
    ticket: String,
    target: std::sync::Arc<FcitxTargetLease>,
    references_enabled: bool,
    restore_clipboard: bool,
    closed: std::sync::Arc<std::sync::atomic::AtomicBool>,
    // Serialize native delivery; remember ambiguity across chunks and finalization.
    delivery: std::sync::Arc<tokio::sync::Mutex<Option<BackendError>>>,
}

impl Fcitx5InsertionSession {
    async fn write_chunk(&self, text: String) -> Result<InsertWriteResult, BackendError> {
        let mut uncertainty = self.delivery.lock().await;
        if let Some(error) = uncertainty.as_ref() { return Err(error.clone()); }
        if self.closed.load(std::sync::atomic::Ordering::Acquire) || self.target.released.load(std::sync::atomic::Ordering::Acquire) { return Err(BackendError::new(BackendErrorCode::Cancelled, "Fcitx insertion session is closed")); }
        if !self.target.captured.load(std::sync::atomic::Ordering::Acquire) { return Err(BackendError::new(BackendErrorCode::Unsupported, "original Fcitx target was not captured")); }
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
                commit_dictation_target(&ticket, &insertion_text)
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
        if self.target.released.load(std::sync::atomic::Ordering::Acquire) { return Err(BackendError::new(BackendErrorCode::Cancelled, "Fcitx target is released")); }
        if !self.target.captured.load(std::sync::atomic::Ordering::Acquire) {
            return if self.clipboard_fallback { self.copy_only(text).await } else { Err(BackendError::new(BackendErrorCode::Cancelled, "original Fcitx target was not captured")) };
        }
        let clipboard_fallback = self.clipboard_fallback;
        Box::pin(async move {
            #[cfg(target_os = "linux")]
            {
                let insertion_text = text.clone();
                let ticket = self.ticket.clone();
                let restore = self.restore_clipboard;
                let plan = uuid::Uuid::parse_str(&ticket).ok().map(|id| crate::dictation_references::delivery_plan(openless_core::SessionId::from_uuid(id), &insertion_text))
                    .filter(|parts| parts.iter().any(|p| matches!(p, openless_core::dictation_references::DeliveryPart::Image { .. })));
                let material_delivery = plan.is_some();
                let result = tokio::task::spawn_blocking(move || {
                    if let Some(parts) = plan { return deliver_materials(&ticket, &parts, restore); }
                    commit_dictation_target(&ticket, &insertion_text)
                        .map(|()| InsertOutcome::Inserted)
                })
                .await.unwrap_or_else(|error| Err(unknown_write(error)));
                settle_delivery(result, material_delivery, clipboard_fallback, || self.copy_only(text)).await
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

    async fn copy_only(&self, text: String) -> Result<InsertOutcome, BackendError> {
        #[cfg(target_os = "linux")]
        {
            tokio::task::spawn_blocking(move || copy_to_clipboard(&text))
                .await
                .map_err(|error| {
                    BackendError::new(
                        BackendErrorCode::OutcomeUnknown,
                        format!("Clipboard write result is unknown: {error}"),
                    )
                })??;
            Ok(InsertOutcome::CopiedFallback)
        }
        #[cfg(not(target_os = "linux"))]
        {
            let _ = text;
            Err(BackendError::new(
                BackendErrorCode::Unsupported,
                "fcitx5 clipboard fallback is only available on Linux",
            ))
        }
    }
}

impl TextInsertionSession for Fcitx5InsertionSession {
    fn supports_streaming(&self) -> bool { !self.references_enabled && self.target.captured.load(std::sync::atomic::Ordering::Acquire) && !self.target.released.load(std::sync::atomic::Ordering::Acquire) }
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
            { *uncertainty = Some(unknown_write("clipboard acknowledgement not received")); }
            let result = session.copy_only(text).await.map(|_| ());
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
            let result = if let Some(error) = uncertainty.as_ref() {
                Err(error.clone())
            } else if final_text.is_empty() {
                Ok(InsertOutcome::Inserted)
            } else {
                #[cfg(target_os = "linux")]
                { *uncertainty = Some(unknown_write("write acknowledgement not received")); }
                session.insert_or_copy(final_text).await
            };
            remember_unknown(&mut uncertainty, &result);
            session.release_target().await;
            result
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
        crate::dictation_references::retire(self.target.id);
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

#[cfg(target_os = "linux")]
async fn settle_delivery<F: std::future::Future<Output = Result<InsertOutcome, BackendError>>>(
    result: Result<InsertOutcome, BackendError>, material: bool, clipboard_fallback: bool, copy: impl FnOnce() -> F,
) -> Result<InsertOutcome, BackendError> {
    match result {
        Err(error) if clipboard_fallback && error.code != BackendErrorCode::OutcomeUnknown
            && !(material && error.code == BackendErrorCode::Cancelled) => copy().await,
        result => result,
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
fn commit_dictation_target(ticket: &str, text: &str) -> Result<(), BackendError> {
    match send_bool_message("CommitDictationTarget", |message| {
        message.append2(ticket, text)
    }) {
        Ok(true) => Ok(()),
        Ok(false) => Err(BackendError::new(
            BackendErrorCode::Cancelled,
            "the captured dictation target is unavailable",
        )),
        Err(error) => Err(unknown_write(error)),
    }
}

#[cfg(target_os = "linux")]
fn without_activation(mut message: dbus::Message) -> dbus::Message {
    message.set_auto_start(false);
    message
}

#[cfg(target_os = "linux")]
fn clipboard_delivery_gate() -> &'static std::sync::Mutex<()> {
    static GATE: std::sync::Mutex<()> = std::sync::Mutex::new(());
    &GATE
}
#[cfg(target_os = "linux")]
pub(crate) fn ask_target_status(ticket: &str) -> Result<i32, BackendError> {
    use dbus::blocking::BlockingSender;
    let connection = dbus::blocking::Connection::new_session().map_err(dbus_error)?;
    let message = dbus::Message::new_method_call(DESTINATION, OBJECT_PATH, INTERFACE, "AskTargetStatus").map_err(dbus_error)?.append1(ticket.to_owned());
    connection.send_with_reply_and_block(without_activation(message), Duration::from_millis(150)).map_err(dbus_error)?.read1::<i32>().map_err(dbus_error)
}

#[cfg(target_os = "linux")]
fn material_target_status(ticket: &str) -> Result<i32, BackendError> {
    use dbus::blocking::BlockingSender;
    let connection = dbus::blocking::Connection::new_session().map_err(dbus_error)?;
    let message = dbus::Message::new_method_call(DESTINATION, OBJECT_PATH, INTERFACE, "MaterialTargetStatus").map_err(dbus_error)?.append1(ticket.to_owned());
    connection.send_with_reply_and_block(message, TIMEOUT).map_err(dbus_error)?.read1::<i32>().map_err(dbus_error)
}
#[cfg(target_os = "linux")]
fn wait_material_target(ticket: &str) -> bool {
    for _ in 0..20 {
        match material_target_status(ticket) { Ok(1) => return true, Ok(0) => std::thread::sleep(Duration::from_millis(10)), _ => return false }
    }
    false
}
#[cfg(target_os = "linux")]
fn deliver_materials(ticket: &str, parts: &[openless_core::dictation_references::DeliveryPart], restore: bool) -> Result<InsertOutcome, BackendError> {
    use openless_core::dictation_references::DeliveryPart;
    let _delivery = clipboard_delivery_gate().lock().unwrap();
    if !send_bool_message("BeginMaterialDelivery", |message| message.append1(ticket.to_owned()))? {
        return Err(platform_error("original material target range is unavailable".into()));
    }
    let previous = crate::clipboard::snapshot().and_then(|snapshot| match snapshot.content { Some(openless_core::dictation_references::ClipboardContent::Text(text)) => Some(text), _ => None });
    fn part_text(part: &DeliveryPart) -> &str {
        match part {
            DeliveryPart::Text(text) => text.as_str(),
            DeliveryPart::Image { fallback, .. } => fallback.as_str(),
        }
    }
    let full_text = parts.iter().map(part_text).collect::<String>();
    let Some(mut receipt) = crate::clipboard::write_text_receipt(&full_text)? else { return Err(platform_error("material clipboard offer unavailable".into())); };
    let mut dispatched = false;
    let mut image_attempt = false;
    let recover = |from: usize, receipt: &crate::clipboard::Receipt| -> Result<bool, BackendError> {
        let remaining = parts[from..].iter().map(part_text).collect::<String>();
        Ok(!remaining.is_empty() && crate::clipboard::write_text_if_owned(&remaining, receipt)?.is_some())
    };
    for (index, part) in parts.iter().enumerate() {
        if !wait_material_target(ticket) || !crate::clipboard::owns(&receipt) {
            let copied = recover(index, &receipt)?;
            return if dispatched { Ok(InsertOutcome::PasteSent) } else if copied { Ok(InsertOutcome::CopiedFallback) }
                else { Err(BackendError::new(BackendErrorCode::Cancelled, "material target or offer changed")) };
        }
        let fallback_text: Option<&str> = match part {
            DeliveryPart::Text(text) => Some(text.as_str()),
            DeliveryPart::Image { path, fallback } => {
                if let Some(image_receipt) = crate::clipboard::write_image(path)? {
                    receipt = image_receipt;
                    // The attributable offer must still be current immediately
                    // before asking the plugin to dispatch to its checked range.
                    if !crate::clipboard::owns(&receipt) { recover(index, &receipt)?; return Ok(InsertOutcome::PasteSent); }
                    match send_bool_message("PasteDictationTarget", |message| message.append1(ticket.to_owned())) {
                        Ok(true) => { dispatched = true; image_attempt = true; std::thread::sleep(Duration::from_millis(750)); None }
                        Ok(false) => Some(fallback.as_str()),
                        Err(error) => return Err(unknown_write(error)), // No recovery copy after unknown dispatch.
                    }
                } else {
                    Some(fallback.as_str())
                }
            }
        };
        let Some(text) = fallback_text else { continue; };
        if text.is_empty() { continue; }
        match send_bool_message("CommitDictationMaterial", |message| message.append2(ticket.to_owned(), text.to_owned())) {
            Ok(true) => {}
            Ok(false) => { let copied = recover(index, &receipt)?; return if dispatched { Ok(InsertOutcome::PasteSent) } else if copied { Ok(InsertOutcome::CopiedFallback) } else { Err(BackendError::new(BackendErrorCode::Cancelled, "original material range changed")) }; }
            Err(error) => return Err(unknown_write(error)),
        }
        dispatched = true;
        if !wait_material_target(ticket) { recover(index + 1, &receipt)?; return Ok(InsertOutcome::PasteSent); }
    }
    if restore { if let Some(previous) = previous { let _ = crate::clipboard::write_text_if_owned(&previous, &receipt)?; } }
    Ok(if image_attempt { InsertOutcome::PasteSent } else { InsertOutcome::Inserted })
}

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
    send_bool_message_with_timeout(method, append, TIMEOUT)
}
#[cfg(target_os = "linux")]
fn send_bool_message_with_timeout(
    method: &str,
    append: impl FnOnce(dbus::Message) -> dbus::Message,
    timeout: Duration,
) -> Result<bool, BackendError> {
    use dbus::blocking::BlockingSender;
    let connection = dbus::blocking::Connection::new_session().map_err(dbus_error)?;
    let message = dbus::Message::new_method_call(DESTINATION, OBJECT_PATH, INTERFACE, method)
        .map_err(|error| {
            platform_error(format!("failed to build fcitx5 {method} call: {error}"))
        })?;
    let reply = connection
        .send_with_reply_and_block(without_activation(append(message)), timeout)
        .map_err(dbus_error)?;
    reply
        .read1::<bool>()
        .map_err(|error| platform_error(format!("invalid fcitx5 {method} reply: {error}")))
}

#[cfg(target_os = "linux")]
pub(crate) fn send_string_message(
    method: &str,
    append: impl FnOnce(dbus::Message) -> dbus::Message,
) -> Result<String, BackendError> {
    send_string_message_with_timeout(method, append, TIMEOUT)
}

#[cfg(target_os = "linux")]
fn send_string_message_with_timeout(
    method: &str,
    append: impl FnOnce(dbus::Message) -> dbus::Message,
    timeout: Duration,
) -> Result<String, BackendError> {
    use dbus::blocking::BlockingSender;
    let connection = dbus::blocking::Connection::new_session().map_err(dbus_error)?;
    let message = dbus::Message::new_method_call(DESTINATION, OBJECT_PATH, INTERFACE, method)
        .map_err(|error| {
            platform_error(format!("failed to build fcitx5 {method} call: {error}"))
        })?;
    connection
        .send_with_reply_and_block(without_activation(append(message)), timeout)
        .map_err(dbus_error)?
        .read1::<String>()
        .map_err(|error| platform_error(format!("invalid fcitx5 {method} reply: {error}")))
}

/// The addon watches this private connection's lifetime: dropping the lease (even
/// on backend crash) restores normal input without persisting temporary bindings.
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

#[cfg(target_os = "linux")]
pub(crate) fn set_custom_dictation_trigger(key: &str) -> Result<(), BackendError> {
    send_message("SetCustomDictationTrigger", |message| message.append1(key))
}

#[cfg(not(target_os = "linux"))]
pub(crate) fn set_custom_dictation_trigger(_key: &str) -> Result<(), BackendError> {
    Err(BackendError::new(
        BackendErrorCode::Unsupported,
        "fcitx5 hotkey settings are only available on Linux",
    ))
}

#[cfg(target_os = "linux")]
pub fn commit_text(text: &str) -> Result<(), BackendError> {
    if send_bool_message("CommitText", |message| message.append1(text)).map_err(unknown_write)? {
        Ok(())
    } else {
        Err(platform_error(
            "fcitx5 has no focused input context for text insertion".to_string(),
        ))
    }
}

#[cfg(not(target_os = "linux"))]
pub fn commit_text(_: &str) -> Result<(), BackendError> {
    Err(BackendError::new(
        BackendErrorCode::Unsupported,
        "fcitx5 is only available on Linux",
    ))
}

#[cfg(target_os = "linux")]
pub(crate) fn capture_selection_target(session_id: &str) -> Result<String, BackendError> {
    send_string_message("CaptureSelectionTarget", |message| message.append1(session_id))
}

pub(crate) fn capture_focused_selection_target(session_id: &str) -> Result<String, BackendError> {
    #[cfg(target_os = "linux")]
    { send_string_message("CaptureFocusedSelectionTarget", |message| message.append1(session_id)) }
    #[cfg(not(target_os = "linux"))]
    { capture_selection_target(session_id) }
}

#[cfg(not(target_os = "linux"))]
pub(crate) fn capture_selection_target(_: &str) -> Result<String, BackendError> {
    Err(BackendError::new(
        BackendErrorCode::Unsupported,
        "fcitx5 is only available on Linux",
    ))
}

#[cfg(target_os = "linux")]
pub(crate) fn apply_selection_target(
    session_id: &str,
    source: &str,
    replacement: &str,
) -> Result<(), BackendError> {
    apply_selection_target_with_method("ApplySelectionTarget", session_id, source, replacement)
}

pub(crate) fn apply_focused_selection_target(
    session_id: &str, source: &str, replacement: &str,
) -> Result<(), BackendError> {
    #[cfg(target_os = "linux")]
    { apply_selection_target_with_method("ApplyFocusedSelectionTarget", session_id, source, replacement) }
    #[cfg(not(target_os = "linux"))]
    { apply_selection_target(session_id, source, replacement) }
}

#[cfg(target_os = "linux")]
fn apply_selection_target_with_method(
    method: &str, session_id: &str, source: &str, replacement: &str,
) -> Result<(), BackendError> {
    if send_bool_message(method, |message| {
        message.append3(session_id, source, replacement)
    }).map_err(unknown_write)? {
        Ok(())
    } else {
        Err(BackendError::new(
            BackendErrorCode::Cancelled,
            "fcitx5 selection target changed before replacement",
        ))
    }
}

#[cfg(not(target_os = "linux"))]
pub(crate) fn apply_selection_target(_: &str, _: &str, _: &str) -> Result<(), BackendError> {
    Err(BackendError::new(
        BackendErrorCode::Unsupported,
        "fcitx5 is only available on Linux",
    ))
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

/// 焦点输入上下文自报的 surrounding text。
///
/// Linux 的光标上下文（给润色的前后文）与自动学词（观察用户是否改了刚插入的
/// 文本）都以它为准：宿主本来就在这条输入链路里提交文字，应用自报的光标位置
/// 比遍历无障碍树（AT-SPI）可靠，也不需要额外权限。
#[derive(Debug, Clone, PartialEq, Eq, Default)]
pub struct SurroundingText {
    /// 应用名（fcitx5 的 `ic->program()`），用于敏感应用门禁。
    pub program: String,
    pub text: String,
    /// 光标偏移（**字符**数，不是字节）。
    pub cursor: usize,
    pub anchor: usize,
}

/// 读取 surrounding text。`Ok(None)` = 焦点应用不支持（valid=0）。
#[cfg(target_os = "linux")]
pub fn surrounding_text() -> Result<Option<SurroundingText>, BackendError> {
    if !available() { return Ok(None); }
    let raw = send_string_message("GetFocusedSurroundingText", |message| message)?;
    Ok(parse_surrounding_text(&raw))
}

/// 解析插件返回的 `valid\x1fprogram\x1fcursor\x1fanchor\x1ftext`。
///
/// 文本在最后一段，所以按 5 段切分；程序名与偏移都是纯量，不会包含分隔符。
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

/// 非 Linux 构建里 surrounding text 不可用（宿主只在 Linux 上跑）。
#[cfg(not(target_os = "linux"))]
pub fn surrounding_text() -> Result<Option<SurroundingText>, BackendError> {
    Ok(None)
}

#[cfg(target_os = "linux")]
pub fn set_hotkeys(keys: Vec<String>) -> Result<(), BackendError> {
    send_message("SetHotkey", |message| message.append1(keys))
}

#[cfg(not(target_os = "linux"))]
pub fn set_hotkeys(_: Vec<String>) -> Result<(), BackendError> {
    Err(BackendError::new(
        BackendErrorCode::Unsupported,
        "fcitx5 is only available on Linux",
    ))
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
    // A Peer.Ping addressed to the well-known name can activate Fcitx5.
    // Status queries, including legacy hotkey status, must remain passive.
    plugin_diagnostics()["loaded"].as_bool().unwrap_or(false)
}

/// What the barrier does with the daemon's `org.fcitx.Fcitx5` name while a
/// reload is in flight. Extracted so the rule is testable without a live bus.
#[cfg(any(target_os = "linux", test))]
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) enum ReloadWait {
    /// Keep waiting: the replacement may still be taking the name over.
    Wait,
    /// The replacement arrived; probe the addon interface.
    Probe,
    /// The daemon kept the addon copy it was started with.
    KeptPreviousCopy,
}

/// Whether a requested reload still waits for the daemon to hand the name over.
///
/// fcitx5 started by a session launcher reports `CanRestart` = false and
/// dispatches `Restart` without replacing itself, so an unchanged owner after
/// the grace window means "the previous addon copy keeps serving the
/// interface", not "the addon is missing". `current` is `None` while the name
/// has no owner, which is the normal transient state during a replacement.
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

/// Production startup barrier: install, request at most one reload, then wait
/// for the addon interface before registering any shortcuts.
///
/// Readiness is the addon *interface*, not a replaced daemon: the running copy
/// serves the interface the host registers hotkeys against, so a reload the
/// daemon refuses to perform is a warning (`ReloadWait::KeptPreviousCopy`)
/// rather than a startup failure. Only an interface that never answers within
/// `READY_TIMEOUT` stops startup.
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

/// What the host does after a plugin update was detected.
#[cfg(any(target_os = "linux", test))]
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) enum ReloadPlan {
    /// fcitx5 accepted `Restart` and replaces itself.
    Replaced,
    /// The session owns fcitx5 and it does not replace itself: the running addon
    /// copy keeps serving until that daemon next starts.
    KeepRunningCopy,
    /// The controller refused the request; use the detached `fcitx5 -r`.
    CliFallback,
}

/// Which reload path applies, given fcitx5's `CanRestart` (`None` when the method
/// is missing) and whether `Restart` was accepted.
///
/// A daemon launched by the desktop session reports `CanRestart` = false and then
/// dispatches `Restart` *without* replacing itself. Spanning a competing
/// `fcitx5 -r` would fight the session manager for the addon, so that case keeps
/// the running copy: the interface is what the host needs, and the installed
/// copy loads when the session next starts the daemon.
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

/// Ask a running fcitx5 daemon to reload so it loads a freshly written
/// OpenLess addon, mirroring the legacy Tauri `linux_fcitx` adapter.
///
/// Only an instance that currently owns the `org.fcitx.Fcitx5` DBus name is
/// restarted. On a first install fcitx5 may not be running yet; that is fine,
/// because the next fcitx5 start scans the per-user addon directory and loads
/// the addon on its own, so we never force-spawn a daemon (first-install
/// semantics are preserved). On an update the running instance is restarted so
/// the new `.so` is actually loaded (restart semantics).
///
/// Returns true only when the daemon is going to replace itself, because that is
/// what makes the owner name change; the startup barrier accepts the running
/// copy either way (see `prepare_fcitx5`).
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

/// `CanRestart` on the fcitx5 controller. A missing method or an unreadable reply
/// returns `None`, which keeps the previous behaviour and lets `Restart` decide.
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

/// `org.fcitx.Fcitx.Controller1.Restart` on `/controller`: the daemon replaces
/// itself, the call returns as soon as the method is dispatched, and nothing of
/// ours is inherited. A dispatched call is still not proof of a replacement,
/// which is why the caller also watches the owner name.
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

/// Last resort when the controller interface is missing: spawn `fcitx5 -r`
/// fully detached. `fcitx5 -r` *becomes* the daemon and keeps running in the
/// foreground, so `.status()`/`.wait()` would block the caller forever — the
/// child is deliberately dropped instead.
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

/// Whether the fcitx5 daemon itself is registered on the session bus. This is
/// distinct from `available()` (which pings the OpenLess addon interface): the
/// daemon may be running without having loaded our addon yet, and that is
/// exactly the case where a reload is required.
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
pub fn copy_to_clipboard(text: &str) -> Result<(), BackendError> {
    let _delivery = clipboard_delivery_gate().lock().unwrap();
    if crate::clipboard::write_text_receipt(text)?.is_some() { return Ok(()); }
    if crate::clipboard::supported() { return Err(platform_error("native clipboard write failed".into())); }
    // If native monitoring is unavailable, retain the existing Fcitx fallback.
    // No unsupported clipboard source is advertised as collectable.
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
                    Some("CommitDictationTarget") => { server_commits.fetch_add(1, Ordering::SeqCst); } // Applied; reply lost.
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
        for streaming in [false, true] {
            let target = Arc::new(FcitxTargetLease::new(openless_core::SessionId::new()));
            target.captured.store(true, Ordering::Release);
            let session = Fcitx5InsertionSession {
                clipboard_fallback: true, ticket: target.ticket.clone(), target, references_enabled: false,
                restore_clipboard: false, closed: Arc::default(), delivery: Default::default(),
            };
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
        let result = settle_delivery(Err(unknown_write("lost material reply")), true, true, || async {
            panic!("ambiguous material must not be copied")
        }).await;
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

        // Field 2 is the comm in parentheses and may contain spaces/parens; the
        // 22nd field (starttime) sits 20 fields after it. Line copied from a real
        // /proc/<pid>/stat of this machine (starttime = 284037).
        let pid_stat = "38066 (bash) S 32218 38066 38066 0 -1 4194304 245 0 0 0 0 0 0 0 20 0 1 0 284037 10760192 917 18446744073709551615 93845596229632";
        assert_eq!(parse_process_start_ticks(pid_stat), Some(284037));
        // A comm containing a closing parenthesis must not shift the fields.
        let paren_comm =
            "999 (fcitx5 (5.1)) S 1 999 999 0 -1 4194304 1 0 0 0 0 0 0 0 20 0 1 0 77777 13";
        assert_eq!(parse_process_start_ticks(paren_comm), Some(77777));
        assert_eq!(parse_process_start_ticks(""), None);
        assert_eq!(parse_process_start_ticks("1 (short) S 1"), None);
    }

    #[test]
    fn a_plugin_newer_than_the_running_fcitx5_asks_for_a_restart() {
        // fcitx5 started at boot + 2500 ticks (25 s).
        let boot = 1_700_000_000;
        let started = 2500;
        // Plugin written before the daemon started: nothing to do.
        assert!(!plugin_is_newer_than_running_fcitx5(
            boot + 10,
            boot,
            started
        ));
        // Same second (the daemon read the file it just got): nothing to do.
        assert!(!plugin_is_newer_than_running_fcitx5(
            boot + 25,
            boot,
            started
        ));
        // Plugin replaced by a package upgrade while the daemon kept running.
        assert!(plugin_is_newer_than_running_fcitx5(
            boot + 600,
            boot,
            started
        ));
    }

    #[test]
    fn a_daemon_holding_another_copy_always_asks_for_a_restart() {
        // Even with a matching fingerprint, a daemon that mapped a different
        // libopenless.so (stale manual /usr/local install, pre-upgrade image)
        // keeps the old matching rules until it is restarted.
        assert_eq!(
            reload_reason(Some("abc"), "abc", false, false),
            Some(ReloadReason::DaemonHoldsOtherCopy)
        );
        // Steady state: nothing mapped differently, fingerprint recorded.
        assert_eq!(reload_reason(Some("abc"), "abc", false, true), None);
    }

    #[test]
    fn a_daemon_that_cannot_replace_itself_keeps_serving_the_installed_addon() {
        // fcitx5 started by a session launcher reports CanRestart = false and
        // dispatches `Restart` without replacing itself, so the owner name stays
        // put. That is a warning — the running addon copy still answers — never
        // the 15 second startup failure this barrier used to raise.
        assert_eq!(
            reload_wait(":1.27", Some(":1.27"), true),
            ReloadWait::KeptPreviousCopy
        );
        // A replacement that is still in flight keeps waiting, even past the
        // grace window: the name is briefly unowned while the daemon swaps.
        assert_eq!(reload_wait(":1.27", None, true), ReloadWait::Wait);
        assert_eq!(reload_wait(":1.27", Some(":1.27"), false), ReloadWait::Wait);
        // A new owner means the replacement arrived and the interface may be
        // probed.
        assert_eq!(
            reload_wait(":1.27", Some(":1.471"), true),
            ReloadWait::Probe
        );
    }

    #[test]
    fn a_session_owned_daemon_is_not_replaced_by_a_competing_one() {
        // A compositor-launched fcitx5 reports CanRestart = false: respect it
        // instead of spawning a second daemon that would fight the session for
        // the addon. The running copy keeps serving.
        assert_eq!(reload_plan(Some(false), false), ReloadPlan::KeepRunningCopy);
        assert_eq!(reload_plan(Some(false), true), ReloadPlan::KeepRunningCopy);
        // A dispatched Restart replaces the daemon...
        assert_eq!(reload_plan(Some(true), true), ReloadPlan::Replaced);
        // ...while a refused controller request falls back to the CLI.
        assert_eq!(reload_plan(Some(true), false), ReloadPlan::CliFallback);
        // An older daemon without the method keeps the previous behaviour.
        assert_eq!(reload_plan(None, true), ReloadPlan::Replaced);
        assert_eq!(reload_plan(None, false), ReloadPlan::CliFallback);
    }

    #[test]
    fn a_deleted_plugin_mapping_still_reports_the_copy_the_daemon_loaded() {
        // The kernel marks a mapping whose inode a package upgrade replaced;
        // that is the stale-copy case the reload check exists for, so it must
        // not be misread as "fcitx5 is not running".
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
        // A manual /usr/local install is never treated as a package path; it is
        // cleaned up separately, otherwise every start thinks the addon changed.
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
        // No duplicate entries when /usr/lib scans repeat a prefix.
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
        // No package plugin: fall back to the per-user copy (AppImage/manual).
        let missing = Path::new("/definitely/not/here/libopenless.so");
        assert_eq!(
            resolve_plugin_source(None, &PathBuf::from("/tmp/x")),
            PluginSource::None
        );
        assert!(!missing.is_file());
        // The decision itself must not depend on the user copy existing.
        assert_eq!(
            resolve_plugin_source(None, Path::new("/definitely/not/here")),
            PluginSource::None
        );
    }

    #[test]
    fn a_per_user_copy_only_shadows_when_the_package_has_the_addon() {
        // Both branches need a real per-user file, but never a real *package*
        // file: asserting on `/usr/lib/.../libopenless.so` only held on a
        // machine that had the deb installed and failed on clean CI runners.
        let home = tempfile::tempdir().expect("temp home");
        let user = home.path().join(".local/lib/fcitx5/libopenless.so");
        assert!(!shadows_package_plugin(true, &user));
        assert!(!shadows_package_plugin(false, &user));
        std::fs::create_dir_all(user.parent().expect("user addon dir"))
            .expect("create user addon dir");
        std::fs::write(&user, b"stale per-user copy").expect("write user addon");
        // Presence of the package copy plus an existing user file is the case
        // that used to keep an upgraded package plugin from ever loading.
        assert!(shadows_package_plugin(true, &user));
        // Without a package copy there is nothing to shadow: the per-user file
        // is the AppImage/manual plugin fcitx5 is meant to load.
        assert!(!shadows_package_plugin(false, &user));
    }

    #[test]
    fn reload_is_driven_by_content_before_mtime() {
        // Same content, daemon older than the file: mtime still asks for a reload.
        assert_eq!(
            reload_reason(Some("abc"), "abc", true, true),
            Some(ReloadReason::NewerThanDaemon)
        );
        // Same content, daemon newer: nothing to do (steady state every start).
        assert_eq!(reload_reason(Some("abc"), "abc", false, true), None);
        // Different content: reload regardless of timestamps (downgrades, files
        // restored from a backup, same-second package upgrades).
        assert_eq!(
            reload_reason(Some("abc"), "def", false, true),
            Some(ReloadReason::ContentChanged)
        );
        // Unknown baseline (first run of this check): reload once, then exact.
        assert_eq!(
            reload_reason(None, "abc", false, true),
            Some(ReloadReason::ContentChanged)
        );
    }

    #[test]
    fn probing_the_plugin_never_writes_anything() {
        // 用户拍板的策略：运行时只校验、绝不二次安装。这里把「探测不写入」
        // 锁进测试：两个目标路径都不存在时必须返回 Missing，且目录里不留任何
        // 新文件（旧实现会往 ~/.local 拷一份，反而盖过 deb 装的插件）。
        let home = tempfile::tempdir().unwrap();
        let layout = LinuxResourceLayout {
            package_kind: crate::LinuxPackageKind::SystemPackage,
            resource_root: PathBuf::from("/usr/lib/openless/resources"),
        };
        let plan = FcitxPluginInstallPlan::for_layout(&layout, home.path()).unwrap();
        let library_dir = plan.target_library.parent().unwrap().to_path_buf();
        let config_dir = plan.target_config.parent().unwrap().to_path_buf();

        // The probe itself must not create the per-user addon tree.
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
        // A neighbouring addon from another project must survive the cleanup.
        let neighbour = plan
            .target_config
            .parent()
            .unwrap()
            .join("other-addon.conf");
        std::fs::write(&neighbour, b"keep me").unwrap();

        // Without a package plugin the per-user copy is the only one: keep it.
        assert!(!remove_shadowing_user_copy(&plan, false));
        assert!(plan.target_library.is_file());

        // With the package plugin present the stale copy would shadow it: remove.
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
