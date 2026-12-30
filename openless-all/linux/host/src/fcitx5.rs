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

#[cfg(target_os = "linux")]
fn preedit_ready(insertion_ready: bool, xml: &str) -> bool {
    insertion_ready && xml.contains("UpdateDictationPreedit") && xml.contains("UpdateOriginalDictationPreedit") && xml.contains("CancelDictationTarget")
}

pub fn plugin_diagnostics() -> serde_json::Value {
    let installed = system_plugin_available() || std::env::var("HOME").ok().is_some_and(|home|
        Path::new(&home).join(".local/lib/fcitx5/libopenless.so").is_file());
    let mut result = serde_json::json!({ "installed": installed, "daemonRunning": false,
        "loaded": false, "insertionReady": false, "preeditReady": false, "hotkeysReady": false, "metadataReady": false });
    #[cfg(target_os = "linux")]
    if let Ok(connection) = dbus::blocking::Connection::new_session() {
        let bus = connection.with_proxy("org.freedesktop.DBus", "/org/freedesktop/DBus", Duration::from_millis(750));
        let owner: Result<(String,), _> = bus.method_call("org.freedesktop.DBus", "GetNameOwner", (DESTINATION,));
        if let Ok((owner,)) = owner {
            result["daemonRunning"] = true.into();
            let addon = connection.with_proxy(owner, OBJECT_PATH, Duration::from_millis(750));
            let xml: Result<(String,), _> = addon.method_call("org.freedesktop.DBus.Introspectable", "Introspect", ());
            if let Ok((xml,)) = xml {
                let loaded = xml.contains(INTERFACE);
                result["loaded"] = loaded.into();
                result["insertionReady"] = (loaded && xml.contains("CaptureFocusedDictationTarget")
                    && xml.contains("CommitDictationTarget") && xml.contains("CommitLocalDictationTarget")
                    && xml.contains("CommitOriginalDictationTarget")).into();
                result["preeditReady"] = preedit_ready(result["insertionReady"] == true, &xml).into();
                result["hotkeysReady"] = (loaded && xml.contains("SetHotkeyRaw") && xml.contains("SetSkipAutoStyleHotkeyRaw") && xml.contains("DictationKeyEvent")).into();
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
            if let Some(text) = parse_surrounding_text(&raw) {
                return Ok(Some(text));
            }
            // GTK3/Wayland and similar apps report valid=0 for the fcitx5
            // surrounding-text round-trip; fall back to the AT-SPI `Text`
            // interface on the runtime-registered shared target.
            let Some(access) = crate::text_access::shared() else {
                return Ok(None);
            };
            let text = crate::text_access::surrounding_text_atspi(&access)?;
            if text.as_ref().is_some_and(|t| crate::host_context::is_sensitive_program(&t.program)) {
                return Ok(None);
            }
            Ok(text)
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
    fn resolve_session_policy(
        &self,
        preferences: &openless_core::shared_types::UserPreferences,
        _front_app: Option<&str>,
    ) -> openless_core::ports::InsertionSessionPolicy {
        use std::sync::atomic::Ordering;
        openless_core::ports::InsertionSessionPolicy {
            allow_streaming: false,
            composition_input: (preferences.streaming_insert || preferences.windows_composition_input) && self.bound.as_ref().is_some_and(|target| {
                target.captured.load(Ordering::Acquire) && !target.released.load(Ordering::Acquire)
            }) && streaming_preview_available(),
        }
    }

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
                let _ = tokio::task::spawn_blocking(move || {
                    let captured = send_bool_message("CaptureDictationTarget", |message| {
                        message.append1(capture_ticket)
                    }).unwrap_or(false);
                    capture_owner.captured.store(captured, std::sync::atomic::Ordering::Release);
                })
                .await;
            }
            let preedit = context.insertion.composition_input && pre_captured;
            Ok(std::sync::Arc::new(Fcitx5InsertionSession {
                preedit: std::sync::Arc::new(std::sync::atomic::AtomicBool::new(preedit)),
                clipboard_fallback,
                ticket,
                target,
                follow_cursor: context.insertion.insert_at_current_cursor,
                restore_clipboard: context.insertion.restore_clipboard_after_paste,
                closed: std::sync::Arc::new(std::sync::atomic::AtomicBool::new(false)),
                delivery: Default::default(),
            }) as std::sync::Arc<dyn TextInsertionSession>)
        })
    }
}

#[derive(Clone)]
struct Fcitx5InsertionSession {
    follow_cursor: bool,
    preedit: std::sync::Arc<std::sync::atomic::AtomicBool>,
    clipboard_fallback: bool,
    ticket: String,
    target: std::sync::Arc<FcitxTargetLease>,
    restore_clipboard: bool,
    closed: std::sync::Arc<std::sync::atomic::AtomicBool>,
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
            return if self.clipboard_fallback {
                self.copy_only(text).await
            } else {
                Err(BackendError::new(
                    BackendErrorCode::InvalidState,
                    "the original Fcitx target was not captured",
                )
                .target_unavailable())
            };
        }
        let clipboard_fallback = self.clipboard_fallback;
        Box::pin(async move {
            #[cfg(target_os = "linux")]
            {
                let insertion_text = text.clone();
                let ticket = self.ticket.clone();
                let method = if self.follow_cursor { "CommitLocalDictationTarget" } else { "CommitOriginalDictationTarget" };
                let restore = self.restore_clipboard;
                let plan = uuid::Uuid::parse_str(&ticket).ok().map(|id| crate::dictation_references::delivery_plan(openless_core::SessionId::from_uuid(id), &insertion_text))
                    .filter(|parts| parts.iter().any(|p| matches!(p, openless_core::dictation_references::DeliveryPart::Image { .. })));
                let material_delivery = plan.is_some();
                let result = tokio::task::spawn_blocking(move || {
                    if let Some(parts) = plan { return deliver_materials(&ticket, &parts, restore); }
                    // Before dispatch a missing service is a definite non-write.
                    // Once dispatched, a lost reply must remain OutcomeUnknown.
                    if owner().is_none() {
                        return Err(BackendError::new(BackendErrorCode::Unsupported, "Fcitx disconnected before commit"));
                    }
                    dispatch_dictation(method, &ticket, &insertion_text)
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
    #[cfg(target_os = "linux")]
    fn supports_polish_preview(&self) -> bool {
        true
    }
    fn supports_streaming(&self) -> bool {
        // CommitString cannot replace an earlier prefix. A revised transcript
        // or a focus change mid-stream would strand that prefix in the editor
        // and send the full result to the clipboard. Commit the final text once.
        false
    }
    #[cfg(target_os = "linux")]
    fn update_composition(&self, text: String) -> BoxFuture<'static, Result<(), BackendError>> {
        use std::sync::atomic::Ordering;
        let session = self.clone();
        Box::pin(async move {
            // Keep final delivery serialized even if this future is dropped while
            // the blocking D-Bus call is running. Preedit never commits text.
            let delivery = session.delivery.clone().lock_owned().await;
            if let Some(error) = delivery.as_ref() { return Err(error.clone()); }
            tokio::task::spawn_blocking(move || {
                let _delivery = delivery;
                if session.closed.load(Ordering::Acquire) || session.target.released.load(Ordering::Acquire)
                    || crate::session_lifecycle::capture_blocked() {
                    return Err(BackendError::new(BackendErrorCode::Cancelled, "Fcitx target is closed"));
                }
                if !session.preedit.load(Ordering::Acquire) || !session.target.captured.load(Ordering::Acquire) {
                    return Err(BackendError::new(BackendErrorCode::Unsupported, "Fcitx preedit unavailable"));
                }
                let method = if session.follow_cursor { "UpdateDictationPreedit" } else { "UpdateOriginalDictationPreedit" };
                let result = send_bool_message_with_timeout(method,
                    |message| message.append2(session.ticket, text), Duration::from_millis(250));
                if !matches!(result, Ok(true)) {
                    session.preedit.store(false, Ordering::Release);
                    result?;
                    return Err(BackendError::new(BackendErrorCode::Unsupported, "Fcitx rejected preedit"));
                }
                Ok(())
            }).await.map_err(|_| platform_error("Fcitx preedit worker stopped".into()))?
        })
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
        Err(error)
            if error.code != BackendErrorCode::OutcomeUnknown
                && clipboard_fallback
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
fn remote_target_allowed(program: &str) -> bool {
    let name = program.trim().to_ascii_lowercase();
    !name.is_empty() && !crate::host_context::is_sensitive_program(&name)
        && !["ghostty", "ptyxis", "rio-term", "tabby", "terminology", "cosmic-term", "warp-terminal"]
            .iter().any(|term| name.contains(term))
        && !matches!(name.rsplit('/').next(), Some("rio" | "warp" | "xterm" | "eterm" | "mlterm" | "rxvt"))
}

#[cfg(all(test, target_os = "linux"))]
#[test]
fn remote_text_rejects_sensitive_and_unknown_targets() {
    for name in ["", "  ", "KeePassXC", "org.gnome.Terminal", "com.mitchellh.ghostty", "ptyxis", "/usr/bin/st"] {
        assert!(!remote_target_allowed(name));
    }
    assert!(remote_target_allowed("gedit"));
}

#[cfg(target_os = "linux")]
pub(crate) fn commit_remote_text(text: &str, authorized: impl FnOnce() -> bool) -> Result<(), &'static str> {
    // Never use the general fallback path: no clipboard, synthetic keys or retargeting.
    let lease = FcitxTargetLease::new(openless_core::SessionId::new());
    let capture = send_bool_message_with_timeout("CaptureFocusedDictationTarget",
        |message| message.append1(lease.ticket.clone()), Duration::from_millis(150));
    if !matches!(capture, Ok(true)) { return Err("target-unavailable"); }
    let program = send_string_message("DictationTargetProgram", |message| message.append1(lease.ticket.clone()))
        .map_err(|_| "target-unavailable")?;
    if !remote_target_allowed(&program)
        || focused_input_program().as_deref() != Some(program.as_str()) {
        return Err("target-unavailable");
    }
    if !authorized() { return Err("not-authorized"); }
    commit_dictation_target(&lease.ticket, text).map_err(|error| {
        if error.is_target_unavailable() { "target-unavailable" } else { "outcome-unknown" }
    })
}

#[cfg(target_os = "linux")]
fn commit_dictation_target(ticket: &str, text: &str) -> Result<(), BackendError> {
    dispatch_dictation("CommitDictationTarget", ticket, text)
}

#[cfg(target_os = "linux")]
fn dispatch_dictation(method: &str, ticket: &str, text: &str) -> Result<(), BackendError> {
    match send_bool_message(method, |message| {
        message.append2(ticket, text)
    }) {
        Ok(true) => Ok(()),
        Ok(false) => Err(BackendError::new(
            BackendErrorCode::InvalidState,
            "the captured dictation target is unavailable",
        )
        .target_unavailable()),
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
        recover_material_text(&remaining, || crate::clipboard::owns(receipt), || {
            crate::clipboard::write_text_if_owned(&remaining, receipt).map(|result| result.is_some())
        })
    };
    for (index, part) in parts.iter().enumerate() {
        if !wait_material_target(ticket) || !crate::clipboard::owns(&receipt) {
            let remaining = parts[index..].iter().map(part_text).collect::<String>();
            return material_recovery_outcome(dispatched, &remaining, recover(index, &receipt));
        }
        let mut target_needs_recheck = false;
        let fallback_text: Option<&str> = match part {
            DeliveryPart::Text(text) => Some(text.as_str()),
            DeliveryPart::Image { path, fallback } => {
                target_needs_recheck = true;
                if let Some(image_receipt) = crate::clipboard::write_image(path)? {
                    receipt = image_receipt;
                    if !wait_material_target(ticket) || !crate::clipboard::owns(&receipt) {
                        let remaining = parts[index..].iter().map(part_text).collect::<String>();
                        return material_recovery_outcome(dispatched, &remaining, recover(index, &receipt));
                    }
                    match send_bool_message("PasteDictationTarget", |message| message.append1(ticket.to_owned())) {
                        Ok(true) => { dispatched = true; image_attempt = true; std::thread::sleep(Duration::from_millis(750)); None }
                        Ok(false) => Some(fallback.as_str()),
                        Err(error) => return Err(unknown_write(error)),
                    }
                } else {
                    Some(fallback.as_str())
                }
            }
        };
        let Some(text) = fallback_text else { continue; };
        if text.is_empty() { continue; }
        if target_needs_recheck && (!wait_material_target(ticket) || !crate::clipboard::owns(&receipt)) {
            let remaining = parts[index..].iter().map(part_text).collect::<String>();
            return material_recovery_outcome(dispatched, &remaining, recover(index, &receipt));
        }
        match send_bool_message("CommitDictationMaterial", |message| message.append2(ticket.to_owned(), text.to_owned())) {
            Ok(true) => {}
            Ok(false) => {
                let remaining = parts[index..].iter().map(part_text).collect::<String>();
                return material_recovery_outcome(dispatched, &remaining, recover(index, &receipt));
            }
            Err(error) => return Err(unknown_write(error)),
        }
        dispatched = true;
        if !wait_material_target(ticket) {
            let remaining = parts[index + 1..].iter().map(part_text).collect::<String>();
            return material_recovery_outcome(dispatched, &remaining, recover(index + 1, &receipt));
        }
    }
    finalize_material_delivery(
        Ok(if image_attempt { InsertOutcome::PasteSent } else { InsertOutcome::Inserted }),
        || {
            if restore {
                if let Some(previous) = previous {
                    crate::clipboard::write_text_if_owned(&previous, &receipt)?;
                }
            }
            Ok(())
        },
    )
}

#[cfg(target_os = "linux")]
fn recover_material_text(
    remaining: &str,
    owns: impl Fn() -> bool,
    replace_if_owned: impl FnOnce() -> Result<bool, BackendError>,
) -> Result<bool, BackendError> {
    // A newer user copy must not become an Unsupported error and trigger another
    // clipboard fallback. Keep the atomic ownership check at replacement too.
    if remaining.is_empty() || !owns() {
        return Ok(false);
    }
    match replace_if_owned() {
        Err(error) if error.code == BackendErrorCode::Unsupported && !owns() => Ok(false),
        result => result,
    }
}

#[cfg(target_os = "linux")]
fn material_recovery_outcome(
    dispatched: bool,
    remaining: &str,
    recovery: Result<bool, BackendError>,
) -> Result<InsertOutcome, BackendError> {
    // Recovery is a conditional clipboard replacement: on Wayland it reports
    // Unsupported. Propagating that code after a dispatch would let the
    // router treat the delivery as a non-write and replay the full text on
    // another route, duplicating what was already committed. Before any
    // dispatch the original error is safe to keep.
    match recovery {
        Ok(recovered) => material_postimage_recovery(dispatched, remaining, recovered),
        Err(error) if !dispatched => Err(error),
        Err(error) if dispatched && remaining.is_empty() => {
            let _ = error;
            Ok(InsertOutcome::PasteSent)
        }
        Err(error) => Err(unknown_write(format!(
            "material recovery failed after dispatch: {error}"
        ))),
    }
}

#[cfg(target_os = "linux")]
fn material_postimage_recovery(
    dispatched: bool,
    remaining: &str,
    recovered: bool,
) -> Result<InsertOutcome, BackendError> {
    if remaining.is_empty() {
        return if dispatched {
            Ok(InsertOutcome::PasteSent)
        } else {
            Err(BackendError::new(
                BackendErrorCode::Cancelled,
                "material target changed before the remaining text was recovered",
            ))
        };
    }
    if recovered {
        return Ok(if dispatched {
            InsertOutcome::PasteSent
        } else {
            InsertOutcome::CopiedFallback
        });
    }
    if dispatched {
        return Err(unknown_write(
            "material post-image surrounding update failed before the remaining text was recovered",
        ));
    }
    Err(BackendError::new(
        BackendErrorCode::Cancelled,
        "material target changed before the remaining text was recovered",
    ))
}

#[cfg(target_os = "linux")]
fn finalize_material_delivery(
    delivery: Result<InsertOutcome, BackendError>,
    restore: impl FnOnce() -> Result<(), BackendError>,
) -> Result<InsertOutcome, BackendError> {
    let outcome = delivery?;
    // Clipboard restoration is auxiliary and cannot invalidate completed delivery.
    let _ = restore();
    Ok(outcome)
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
    plugin_diagnostics()["loaded"].as_bool().unwrap_or(false)
}

/// Raw preview needs a replaceable preedit, not irreversible CommitString.
pub fn streaming_preview_available() -> bool {
    plugin_diagnostics()["preeditReady"] == true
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
#[derive(Debug, Clone, PartialEq, Eq)]
struct InputMethodSelection {
    group: String,
    method: Option<String>,
}

#[cfg(target_os = "linux")]
fn input_method_selection() -> Option<InputMethodSelection> {
    let connection = dbus::blocking::Connection::new_session().ok()?;
    input_method_selection_on(&connection, DESTINATION, CONTROLLER_TIMEOUT)
}

#[cfg(target_os = "linux")]
fn input_method_selection_on(
    connection: &dbus::blocking::Connection,
    owner: &str,
    timeout: Duration,
) -> Option<InputMethodSelection> {
    let controller = connection.with_proxy(owner, CONTROLLER_PATH, timeout);
    let (group,): (String,) = controller
        .method_call(CONTROLLER_INTERFACE, "CurrentInputMethodGroup", ())
        .ok()?;
    let (method,): (String,) = controller
        .method_call(CONTROLLER_INTERFACE, "CurrentInputMethod", ())
        .ok()?;
    Some(InputMethodSelection {
        group,
        method: (!method.trim().is_empty()).then_some(method),
    })
}

#[cfg(any(target_os = "linux", test))]
#[derive(Debug, PartialEq, Eq)]
enum RestoreStep {
    Wait,
    SetMethod,
    Done,
    Preserve,
}

// Only retry a stable startup fallback. Never adopt a new baseline after a
// failed write, a transient read failure or an observed user switch.
#[cfg(any(target_os = "linux", test))]
fn restore_step(
    saved: &InputMethodSelection,
    baseline: &mut Option<InputMethodSelection>,
    current: InputMethodSelection,
) -> RestoreStep {
    if current == *saved {
        return RestoreStep::Done;
    }
    if let Some(first) = baseline {
        return if *first == current {
            RestoreStep::SetMethod
        } else {
            RestoreStep::Preserve
        };
    }
    if saved.method.is_none()
        || current.group != saved.group
        || current
            .method
            .as_deref()
            .is_some_and(|m| !m.starts_with("keyboard-"))
    {
        return RestoreStep::Preserve;
    }
    *baseline = Some(current);
    RestoreStep::Wait
}

#[cfg(target_os = "linux")]
fn addon_interface_ready(connection: &dbus::blocking::Connection) -> bool {
    use dbus::blocking::BlockingSender;
    let Ok(message) = dbus::Message::new_method_call(
        DESTINATION,
        OBJECT_PATH,
        "org.freedesktop.DBus.Introspectable",
        "Introspect",
    ) else {
        return false;
    };
    connection
        .send_with_reply_and_block(message, CONTROLLER_TIMEOUT)
        .ok()
        .and_then(|reply| reply.read1::<String>().ok())
        .is_some_and(|xml| xml.contains(INTERFACE))
}

#[cfg(target_os = "linux")]
fn set_openless_addon_enabled(connection: &dbus::blocking::Connection, enabled: bool) -> bool {
    use dbus::blocking::BlockingSender;
    let Ok(message) = dbus::Message::new_method_call(
        DESTINATION,
        CONTROLLER_PATH,
        CONTROLLER_INTERFACE,
        "SetAddonsState",
    ) else {
        return false;
    };
    connection
        .send_with_reply_and_block(
            message.append1(vec![("openless".to_string(), enabled)]),
            CONTROLLER_TIMEOUT,
        )
        .is_ok()
}

#[cfg(target_os = "linux")]
fn wait_for_addon_interface(
    connection: &dbus::blocking::Connection,
    expected: bool,
    timeout: Duration,
) -> bool {
    let deadline = std::time::Instant::now() + timeout;
    loop {
        if addon_interface_ready(connection) == expected {
            return true;
        }
        let remaining = deadline.saturating_duration_since(std::time::Instant::now());
        if remaining.is_zero() {
            return false;
        }
        std::thread::sleep(POLL_INTERVAL.min(remaining));
    }
}

#[cfg(target_os = "linux")]
fn reload_openless_addon() -> bool {
    let Ok(connection) = dbus::blocking::Connection::new_session() else {
        return false;
    };
    if !addon_interface_ready(&connection) {
        return false;
    }
    if !set_openless_addon_enabled(&connection, false)
        || !wait_for_addon_interface(&connection, false, Duration::from_secs(2))
    {
        let _ = set_openless_addon_enabled(&connection, true);
        return false;
    }
    if !set_openless_addon_enabled(&connection, true)
        || !wait_for_addon_interface(&connection, true, Duration::from_secs(2))
    {
        log::warn!("[fcitx] OpenLess addon did not return after its in-place reload");
        let _ = set_openless_addon_enabled(&connection, true);
        return false;
    }
    true
}

#[cfg(target_os = "linux")]
fn restore_selection_after_restart(
    previous_owner: Option<String>,
    selection: Option<InputMethodSelection>,
) {
    let (Some(previous_owner), Some(selection)) = (previous_owner, selection) else {
        return;
    };
    let Some(method) = selection.method.as_deref() else {
        return;
    };
    let deadline = std::time::Instant::now() + READY_TIMEOUT;
    let owner = loop {
        if let Some(current) = fcitx5_name_owner().filter(|name| name != &previous_owner) {
            break current;
        }
        let remaining = deadline.saturating_duration_since(std::time::Instant::now());
        if remaining.is_zero() {
            return;
        }
        std::thread::sleep(POLL_INTERVAL.min(remaining));
    };
    let Ok(connection) = dbus::blocking::Connection::new_session() else {
        return;
    };
    // Address the replacement directly so a second restart cannot redirect a
    // delayed write. Verify each attempt on the next poll, including the last.
    let deadline = std::time::Instant::now() + Duration::from_secs(2);
    let mut baseline = None;
    let mut attempts = 0;
    loop {
        let remaining = deadline.saturating_duration_since(std::time::Instant::now());
        if remaining.is_zero() {
            break;
        }
        let timeout = remaining.min(Duration::from_millis(200));
        if let Some(current) = input_method_selection_on(&connection, &owner, timeout) {
            match restore_step(&selection, &mut baseline, current) {
                RestoreStep::Done | RestoreStep::Preserve => return,
                RestoreStep::Wait => (),
                RestoreStep::SetMethod => {
                    if attempts == 5 || std::time::Instant::now() >= deadline {
                        break;
                    }
                    attempts += 1;
                    let controller =
                        connection.with_proxy(owner.as_str(), CONTROLLER_PATH, timeout);
                    let _: Result<(), _> =
                        controller.method_call(CONTROLLER_INTERFACE, "SetCurrentIM", (method,));
                }
            }
        }
        std::thread::sleep(
            POLL_INTERVAL.min(deadline.saturating_duration_since(std::time::Instant::now())),
        );
    }
    log::warn!("[fcitx] input method restore unconfirmed after {attempts} attempts");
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
    let previous_owner = fcitx5_name_owner();
    if previous_owner.is_none() {
        return false;
    }
    if reload_openless_addon() {
        log::info!("[fcitx] reloaded only the OpenLess addon");
        return true;
    }
    log::warn!("[fcitx] OpenLess addon-only reload failed; trying a graceful fcitx5 restart");
    let can_restart = fcitx5_can_restart();
    let selection = input_method_selection();
    let dispatched = can_restart != Some(false) && dispatch_fcitx5_restart();
    let restarted = match reload_plan(can_restart, dispatched) {
        ReloadPlan::Replaced => {
            log::info!("[fcitx] requested a graceful fcitx5 restart after addon reload failure");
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
    };
    if restarted {
        restore_selection_after_restart(previous_owner, selection);
    }
    restarted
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
fn fcitx5_name_owner() -> Option<String> {
    use dbus::blocking::BlockingSender;
    let connection = dbus::blocking::Connection::new_session().ok()?;
    let message = dbus::Message::new_method_call(
        "org.freedesktop.DBus",
        "/org/freedesktop/DBus",
        "org.freedesktop.DBus",
        "GetNameOwner",
    )
    .ok()?
    .append1(DESTINATION);
    connection
        .send_with_reply_and_block(message, Duration::from_millis(1000))
        .ok()?
        .read1::<String>()
        .ok()
}

#[cfg(target_os = "linux")]
pub fn copy_to_clipboard(text: &str) -> Result<(), BackendError> {
    let _delivery = clipboard_delivery_gate().lock().unwrap();
    if crate::clipboard::write_text_receipt(text)?.is_some() { return Ok(()); }
    if crate::clipboard::supported() { return Err(platform_error("native clipboard write failed".into())); }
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
    fn restore_retries_only_the_same_startup_fallback() {
        let selection = |method: &str| InputMethodSelection {
            group: "default".into(),
            method: (!method.is_empty()).then(|| method.to_owned()),
        };
        let saved = selection("pinyin");
        for fallback in ["", "keyboard-us"] {
            let mut baseline = None;
            let mut step = |m| restore_step(&saved, &mut baseline, selection(m));
            assert_eq!(step(fallback), RestoreStep::Wait);
            assert_eq!(step(fallback), RestoreStep::SetMethod);
            assert_eq!(step(fallback), RestoreStep::SetMethod);
            assert_eq!(step("pinyin"), RestoreStep::Done);
        }
        for switched in ["rime", "keyboard-fr", ""] {
            let mut baseline = Some(selection("keyboard-us"));
            assert_eq!(
                restore_step(&saved, &mut baseline, selection(switched)),
                RestoreStep::Preserve
            );
        }
        let mut other = selection("keyboard-us");
        other.group = "other".into();
        assert_eq!(
            restore_step(&saved, &mut None, other),
            RestoreStep::Preserve
        );
        assert_eq!(
            restore_step(&saved, &mut None, selection("rime")),
            RestoreStep::Preserve
        );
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
    fn old_or_incomplete_plugin_never_advertises_preedit() {
        let methods = "UpdateDictationPreedit UpdateOriginalDictationPreedit CancelDictationTarget";
        assert!(!preedit_ready(true, "UpdateDictationPreedit CancelDictationTarget"));
        assert!(preedit_ready(true, methods));
        assert!(!preedit_ready(false, methods));
        assert!(!preedit_ready(true, "CancelDictationTarget"));
        assert!(!preedit_ready(true, "UpdateDictationPreedit"));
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
        let (submitted, received) = std::sync::mpsc::channel();
        let (updates, previews) = std::sync::mpsc::channel();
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
                    Some("Introspect") => {
                        let xml = format!("{INTERFACE} CaptureFocusedDictationTarget CommitDictationTarget CommitLocalDictationTarget CommitOriginalDictationTarget CancelDictationTarget UpdateDictationPreedit UpdateOriginalDictationPreedit");
                        connection.send(message.method_return().append1(xml)).unwrap();
                    }
                    Some("CaptureFocusedDictationTarget") => { connection.send(message.method_return().append1(true)).unwrap(); }
                    Some("DictationTargetProgram") => { connection.send(message.method_return().append1("editor")).unwrap(); }
                    Some("UpdateOriginalDictationPreedit") => {
                        let (ticket, text) = message.read2::<String, String>().unwrap();
                        let accepted = text != "拒绝";
                        updates.send((ticket, text)).unwrap();
                        connection.send(message.method_return().append1(accepted)).unwrap();
                    }
                    Some("CommitLocalDictationTarget" | "CommitOriginalDictationTarget" | "CommitDictationTarget") => {
                        let expected = match server_commits.load(Ordering::SeqCst) {
                            0 => "CommitOriginalDictationTarget",
                            1 => "CommitLocalDictationTarget",
                            _ => "CommitDictationTarget", // explicit chunk remains bound even with follow enabled
                        };
                        assert_eq!(message.member().as_deref(), Some(expected));
                        let (_, text) = message.read2::<String, String>().unwrap();
                        if server_commits.fetch_add(1, Ordering::SeqCst) == 0 {
                            submitted.send(text).unwrap();
                            let _ = connection.send(message.method_return().append1(true));
                        }
                    }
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
        // A corrected prefix must not leave the interim transcript in the field.
        let begin = |streaming, explicit| async move {
            let id = openless_core::SessionId::new();
            let target = Fcitx5TextInserter::new(false).capture_target_for_session(id).unwrap();
            let route = crate::routes::bind(vec![target], None).unwrap();
            let mut context = openless_core::DictationContext::default();
            let preferences = openless_core::shared_types::UserPreferences {
                streaming_insert: streaming,
                windows_composition_input: explicit,
                ..Default::default()
            };
            let policy = route.inserter.resolve_session_policy(&preferences, None);
            assert_eq!(policy.composition_input, streaming || explicit);
            assert!(!policy.allow_streaming);
            context.insertion.composition_input = policy.composition_input;
            (id, route.inserter.begin(id, Arc::new(context)).await.unwrap())
        };
        let (_, disabled) = begin(false, false).await;
        assert!(disabled.update_composition("关闭".into()).await.is_err());
        disabled.cancel().await.unwrap();
        let (_, both) = begin(true, true).await;
        both.cancel().await.unwrap();
        let (_, cancelled) = begin(false, true).await;
        let pending = cancelled.update_composition("过期".into());
        cancelled.cancel().await.unwrap();
        assert!(pending.await.is_err());
        let (id, session) = begin(true, false).await;
        assert!(!session.supports_streaming());
        for text in ["明天去北京", "今天去北京", "", "拒绝"] {
            assert_eq!(session.update_composition(text.into()).await.is_ok(), text != "拒绝");
            assert_eq!(previews.try_recv().unwrap(), (id.to_string(), text.to_owned()));
        }
        assert!(session.update_composition("失败后".into()).await.is_err());
        assert_eq!(commits.load(Ordering::SeqCst), 0);
        let corrected = format!("今天去北京，{}结束。", "多行长中文🙂\n".repeat(2048));
        // The isolated bus acknowledges dispatch, not client-side visibility.
        assert_eq!(session.finish(corrected.clone()).await.unwrap(), InsertOutcome::PasteSent);
        assert_eq!(received.recv_timeout(Duration::from_secs(2)).unwrap(), corrected);
        assert!(session.finish(corrected).await.is_err());
        assert!(session.update_composition("迟到".into()).await.is_err());
        assert!(previews.try_recv().is_err());
        assert_eq!(commits.load(Ordering::SeqCst), 1);
        assert_eq!(copies.load(Ordering::SeqCst), 0);
        for streaming in [false, true] {
            let target = Arc::new(FcitxTargetLease::new(openless_core::SessionId::new()));
            target.captured.store(true, Ordering::Release);
            let session = Fcitx5InsertionSession {
                follow_cursor: true, clipboard_fallback: true, ticket: target.ticket.clone(), target,
                restore_clipboard: false, preedit: Arc::default(), closed: Arc::default(), delivery: Default::default(),
            };
            assert!(!session.supports_streaming());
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
    async fn unavailable_captured_target_preserves_route_fallback_when_clipboard_is_off() {
        let mut copied = false;
        let result = settle_delivery(
            Err(BackendError::new(BackendErrorCode::InvalidState, "target unavailable")
                .target_unavailable()),
            false,
            false,
            || async {
                copied = true;
                Ok(InsertOutcome::CopiedFallback)
            },
        ).await;
        assert!(!copied);
        assert!(result.unwrap_err().is_target_unavailable());
    }

    #[cfg(target_os = "linux")]
    #[test]
    fn image_surrounding_update_preserves_pastesent_only_when_no_text_is_lost() {
        assert_eq!(
            material_postimage_recovery(true, "", false).unwrap(),
            InsertOutcome::PasteSent
        );
        assert_eq!(
            material_postimage_recovery(true, "正文", true).unwrap(),
            InsertOutcome::PasteSent
        );
        assert_eq!(
            material_postimage_recovery(false, "正文", true).unwrap(),
            InsertOutcome::CopiedFallback
        );
        let error = material_postimage_recovery(true, "正文", false).unwrap_err();
        assert_eq!(error.code, BackendErrorCode::OutcomeUnknown);
        let error = material_postimage_recovery(false, "正文", false).unwrap_err();
        assert_eq!(error.code, BackendErrorCode::Cancelled);
        let error = material_postimage_recovery(false, "", false).unwrap_err();
        assert_eq!(error.code, BackendErrorCode::Cancelled);
    }

    #[cfg(target_os = "linux")]
    #[test]
    fn surrounding_parser_keeps_object_replacement_character_after_image_paste() {
        // The plugin inserts exactly one U+FFFC for a consumed image paste
        // (`pasteDictationTarget`): cursor moves past "前" + U+FFFC to 3,
        // keeping the following "后" in the surrounding text. The parser
        // must preserve that char and those offsets verbatim so a later
        // `MaterialTargetStatus` identity check is not widened or shifted.
        let parsed = parse_surrounding_text("1\u{1f}editor\u{1f}3\u{1f}3\u{1f}前\u{fffc}后").unwrap();
        assert_eq!(parsed.text, "前\u{fffc}后");
        assert_eq!(parsed.cursor, 3);
        assert_eq!(parsed.anchor, 3);
        // Cursor/anchor are character offsets, not byte offsets: the three
        // characters above occupy 3 + 3 + 3 = 9 UTF-8 bytes.
        assert_eq!(parsed.text.chars().count(), 3);
        assert_eq!(parsed.text.len(), 9);
    }

    #[cfg(target_os = "linux")]
    #[test]
    fn newer_copy_blocks_material_recovery_before_and_after_dispatch() {
        use std::cell::Cell;
        let unsupported = BackendError::new(BackendErrorCode::Unsupported, "conditional replacement unavailable");
        for dispatched in [false, true] {
            for first_owns in [false, true] {
                let owns_calls = Cell::new(0);
                let replaced = Cell::new(0);
                let recovery = recover_material_text("正文",
                    || { let n = owns_calls.get(); owns_calls.set(n + 1); n == 0 && first_owns },
                    || { replaced.set(replaced.get() + 1); if first_owns { Err(unsupported.clone()) } else { panic!("must not replace a newer copy") } });
                let error = material_recovery_outcome(dispatched, "正文", recovery).unwrap_err();
                assert_eq!(error.code, if dispatched { BackendErrorCode::OutcomeUnknown } else { BackendErrorCode::Cancelled });
                assert_eq!(owns_calls.get(), if first_owns { 2 } else { 1 });
                assert_eq!(replaced.get(), usize::from(first_owns));
            }
        }
        let owns = Cell::new(0);
        let kept = recover_material_text("正文", || { owns.set(owns.get() + 1); true }, || Err(unsupported));
        assert_eq!(owns.get(), 2, "still owned: Unsupported must be preserved after recheck");
        assert_eq!(kept.unwrap_err().code, BackendErrorCode::Unsupported);
        let owns = Cell::new(0);
        let platform = BackendError::new(BackendErrorCode::Platform, "clipboard service failed");
        let failed = recover_material_text("正文", || { owns.set(owns.get() + 1); true }, || Err(platform));
        assert_eq!(owns.get(), 1, "Platform errors must not recheck ownership");
        assert_eq!(failed.unwrap_err().code, BackendErrorCode::Platform);
        assert!(matches!(recover_material_text("正文", || true, || Ok(true)), Ok(true)));
        assert!(matches!(recover_material_text("", || panic!("empty suffix"), || panic!("empty suffix")), Ok(false)));
    }

    #[cfg(target_os = "linux")]
    #[test]
    fn recovery_error_after_dispatch_is_outcome_unknown_not_unsupported() {
        let unsupported = BackendError::new(
            BackendErrorCode::Unsupported,
            "Conditional clipboard replacement is unavailable on this Wayland protocol",
        );
        let error = material_recovery_outcome(true, "正文", Err(unsupported.clone())).unwrap_err();
        assert_eq!(error.code, BackendErrorCode::OutcomeUnknown);
        assert!(error.message.contains("Conditional clipboard replacement"));
        assert_eq!(
            material_recovery_outcome(true, "", Err(unsupported.clone())).unwrap(),
            InsertOutcome::PasteSent
        );
        let error = material_recovery_outcome(false, "正文", Err(unsupported)).unwrap_err();
        assert_eq!(error.code, BackendErrorCode::Unsupported);
    }

    #[cfg(target_os = "linux")]
    #[test]
    fn failed_recovery_without_a_prior_dispatch_remains_target_changed() {
        let error = material_postimage_recovery(false, "正文", false).unwrap_err();
        assert_eq!(error.code, BackendErrorCode::Cancelled);
        assert!(!error.is_target_unavailable());
    }

    #[cfg(target_os = "linux")]
    #[test]
    fn finalize_material_delivery_preserves_success_when_restore_is_unsupported() {
        let mut restored = false;
        let result = finalize_material_delivery(Ok(InsertOutcome::Inserted), || {
            restored = true;
            Err(BackendError::new(
                BackendErrorCode::Unsupported,
                "conditional clipboard restore unavailable",
            ))
        });
        assert!(restored);
        assert_eq!(result.unwrap(), InsertOutcome::Inserted);
    }

    #[cfg(target_os = "linux")]
    #[test]
    fn finalize_material_delivery_preserves_success_when_restore_has_other_error() {
        let mut restored = false;
        let result = finalize_material_delivery(Ok(InsertOutcome::PasteSent), || {
            restored = true;
            Err(BackendError::new(BackendErrorCode::Platform, "clipboard restore failed"))
        });
        assert!(restored);
        assert_eq!(result.unwrap(), InsertOutcome::PasteSent);
    }

    #[cfg(target_os = "linux")]
    #[test]
    fn finalize_material_delivery_preserves_failure_without_restoring() {
        let error = BackendError::new(BackendErrorCode::InvalidState, "material delivery failed")
            .target_unavailable();
        let result = finalize_material_delivery(Err(error.clone()), || {
            panic!("failed delivery must not restore the clipboard")
        });
        let actual = result.unwrap_err();
        assert_eq!(actual.code, error.code);
        assert_eq!(actual.message, error.message);
        assert_eq!(actual.is_target_unavailable(), error.is_target_unavailable());
    }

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
        let home = tempfile::tempdir().unwrap();
        let user = home.path().join("libopenless.so");
        assert_eq!(resolve_plugin_source(None, &user), PluginSource::None);
        std::fs::write(&user, b"plugin").unwrap();
        assert_eq!(resolve_plugin_source(None, &user), PluginSource::User);
        assert_eq!(
            resolve_plugin_source(Some(system), &user),
            PluginSource::System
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
