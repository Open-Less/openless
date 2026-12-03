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
/// Timeout waiting for the fcitx5 addon DBus interface after a reload.
#[cfg(target_os = "linux")]
const READY_TIMEOUT: Duration = Duration::from_secs(15);
/// Grace window for a replaced fcitx5 daemon to hand over `org.fcitx.Fcitx5`.
#[cfg(target_os = "linux")]
const OWNER_CHANGE_GRACE: Duration = Duration::from_secs(3);
#[cfg(target_os = "linux")]
const POLL_INTERVAL: Duration = Duration::from_millis(100);
/// fcitx5 management controller DBus object path.
#[cfg(target_os = "linux")]
pub(crate) const CONTROLLER_PATH: &str = "/controller";
#[cfg(target_os = "linux")]
pub(crate) const CONTROLLER_INTERFACE: &str = "org.fcitx.Fcitx.Controller1";
#[cfg(target_os = "linux")]
const CONTROLLER_TIMEOUT: Duration = Duration::from_secs(2);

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

/// Which copy of the addon library fcitx5 will load.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) enum PluginSource {
    System,
    User,
    None,
}

/// Resolve the active addon source, preferring system over per-user.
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

/// Determine whether the running fcitx5 must be restarted for a plugin change.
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

/// Addon-library search directories in fcitx5 `Library=` resolution order.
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

/// Extract the `libopenless.so` path mapped by the running daemon from `/proc/<pid>/maps`.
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

/// Log and remove stale `/usr/local` OpenLess plugin files.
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

/// `/proc/stat` -> `btime` (boot time as a UNIX timestamp in seconds).
pub(crate) fn parse_boot_time(proc_stat: &str) -> Option<u64> {
    proc_stat.lines().find_map(|line| {
        line.strip_prefix("btime ")
            .and_then(|value| value.trim().parse::<u64>().ok())
    })
}

/// Parse process start time in clock ticks since boot from `/proc/<pid>/stat`.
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

#[derive(Debug, Clone)]
pub struct Fcitx5TextInserter {
    clipboard_fallback: bool,
    bound: Option<std::sync::Arc<FcitxTargetLease>>,
}

#[derive(Debug)]
struct FcitxTargetLease { id: openless_core::SessionId, ticket: String, captured: std::sync::atomic::AtomicBool, released: std::sync::atomic::AtomicBool }
impl FcitxTargetLease {
    fn new(id: openless_core::SessionId) -> Self { Self { id, ticket: id.to_string(), captured: std::sync::atomic::AtomicBool::new(false), released: std::sync::atomic::AtomicBool::new(false) } }
    fn claim_release(&self) -> Option<String> { (!self.released.swap(true, std::sync::atomic::Ordering::AcqRel)).then(|| self.ticket.clone()) }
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
    fn capture_target_for_session(&self, session_id: openless_core::SessionId) -> Option<openless_core::CapturedTextTarget> {
        let target = std::sync::Arc::new(FcitxTargetLease::new(session_id));
        #[cfg(target_os = "linux")]
        target.captured.store(send_bool_message_with_timeout("CaptureDictationTarget", |message| message.append1(target.ticket.clone()), Duration::from_millis(150)).unwrap_or(false), std::sync::atomic::Ordering::Release);
        Some(openless_core::CapturedTextTarget {
            inserter: std::sync::Arc::new(Self { bound: Some(target), ..self.clone() }),
            host_context: std::sync::Arc::new(openless_core::NoopHostContextAdapter),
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
            Ok(std::sync::Arc::new(Fcitx5InsertionSession {
                clipboard_fallback,
                ticket,
                target,
                references_enabled: context.dictation_references_enabled,
                restore_clipboard: context.insertion.restore_clipboard_after_paste,
                closed: std::sync::Arc::new(std::sync::atomic::AtomicBool::new(false)),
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
}

impl Fcitx5InsertionSession {
    async fn write_chunk(&self, text: String) -> Result<InsertWriteResult, BackendError> {
        if self.closed.load(std::sync::atomic::Ordering::Acquire) || self.target.released.load(std::sync::atomic::Ordering::Acquire) { return Err(BackendError::new(BackendErrorCode::Cancelled, "Fcitx insertion session is closed")); }
        if !self.target.captured.load(std::sync::atomic::Ordering::Acquire) { return Err(BackendError::new(BackendErrorCode::Unsupported, "original Fcitx target was not captured")); }
        #[cfg(target_os = "linux")]
        {
            let expected = text.chars().count();
            let insertion_text = text.clone();
            let closed = std::sync::Arc::clone(&self.closed);
            let ticket = self.ticket.clone();
            let result = tokio::task::spawn_blocking(move || {
                if closed.load(std::sync::atomic::Ordering::Acquire) {
                    return Err(BackendError::new(
                        BackendErrorCode::Cancelled,
                        "fcitx5 insertion session is closed",
                    ));
                }
                commit_dictation_target(&ticket, &insertion_text)
            })
            .await
            .map_err(|error| {
                BackendError::new(
                    BackendErrorCode::Platform,
                    format!("fcitx5 insertion task failed: {error}"),
                )
            })?;
            let written = if result.is_ok() { expected } else { 0 };
            Ok(InsertWriteResult {
                written_chars: written,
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
                .await
                .map_err(|error| {
                    BackendError::new(
                        BackendErrorCode::Platform,
                        format!("fcitx5 insertion task failed: {error}"),
                    )
                })?;
                let error = match result { Ok(outcome) => return Ok(outcome), Err(error) => error };
                if material_delivery && matches!(error.code, BackendErrorCode::Cancelled | BackendErrorCode::OutcomeUnknown) { return Err(error); }
                if clipboard_fallback {
                    tokio::task::spawn_blocking(move || copy_to_clipboard(&text))
                        .await
                        .map_err(|error| {
                            BackendError::new(
                                BackendErrorCode::Platform,
                                format!("clipboard fallback task failed: {error}"),
                            )
                        })??;
                    return Ok(InsertOutcome::CopiedFallback);
                }
                Err(error)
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
                        BackendErrorCode::Platform,
                        format!("clipboard fallback task failed: {error}"),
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
        if self.closed.load(std::sync::atomic::Ordering::Acquire) {
            return Box::pin(async {
                Err(BackendError::new(
                    BackendErrorCode::Cancelled,
                    "fcitx5 insertion session is closed",
                ))
            });
        }
        let session = self.clone();
        Box::pin(async move { session.write_chunk(text).await })
    }

    fn copy(&self, text: String) -> BoxFuture<'static, Result<(), BackendError>> {
        let session = self.clone();
        Box::pin(async move { session.copy_only(text).await.map(|_| ()) })
    }

    fn finish(
        &self,
        final_text: String,
    ) -> BoxFuture<'static, Result<InsertOutcome, BackendError>> {
        let session = self.clone();
        Box::pin(async move {
            if session
                .closed
                .swap(true, std::sync::atomic::Ordering::AcqRel)
            {
                return Err(BackendError::new(
                    BackendErrorCode::InvalidState,
                    "fcitx5 insertion session is already closed",
                ));
            }
            let result = if final_text.is_empty() {
                Ok(InsertOutcome::Inserted)
            } else {
                session.insert_or_copy(final_text).await
            };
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
fn commit_dictation_target(ticket: &str, text: &str) -> Result<(), BackendError> {
    if send_bool_message("CommitDictationTarget", |message| {
        message.append2(ticket, text)
    })? {
        Ok(())
    } else {
        Err(BackendError::new(
            BackendErrorCode::Cancelled,
            "the captured dictation target is unavailable",
        ))
    }
}

#[cfg(target_os = "linux")]
fn clipboard_delivery_gate() -> &'static std::sync::Mutex<()> {
    static GATE: std::sync::Mutex<()> = std::sync::Mutex::new(());
    &GATE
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
    let Some(mut receipt) = crate::clipboard::write_text_receipt(&full_text) else { return Err(platform_error("material clipboard offer unavailable".into())); };
    let mut dispatched = false;
    let mut image_attempt = false;
    let recover = |from: usize, receipt: &crate::clipboard::Receipt| {
        let remaining = parts[from..].iter().map(part_text).collect::<String>();
        !remaining.is_empty() && crate::clipboard::write_text_if_owned(&remaining, receipt).is_some()
    };
    for (index, part) in parts.iter().enumerate() {
        if !wait_material_target(ticket) || !crate::clipboard::owns(&receipt) {
            let copied = recover(index, &receipt);
            return if dispatched { Ok(InsertOutcome::PasteSent) } else if copied { Ok(InsertOutcome::CopiedFallback) }
                else { Err(BackendError::new(BackendErrorCode::Cancelled, "material target or offer changed")) };
        }
        let fallback_text: Option<&str> = match part {
            DeliveryPart::Text(text) => Some(text.as_str()),
            DeliveryPart::Image { path, fallback } => {
                if let Some(image_receipt) = crate::clipboard::write_image(path) {
                    receipt = image_receipt;
                    if !crate::clipboard::owns(&receipt) { recover(index, &receipt); return Ok(InsertOutcome::PasteSent); }
                    match send_bool_message("PasteDictationTarget", |message| message.append1(ticket.to_owned())) {
                        Ok(true) => { dispatched = true; image_attempt = true; std::thread::sleep(Duration::from_millis(750)); None }
                        Ok(false) => Some(fallback.as_str()),
                        Err(_) => { recover(index + 1, &receipt); return Ok(InsertOutcome::PasteSent); }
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
            Ok(false) => { let copied = recover(index, &receipt); return if dispatched { Ok(InsertOutcome::PasteSent) } else if copied { Ok(InsertOutcome::CopiedFallback) } else { Err(BackendError::new(BackendErrorCode::Cancelled, "original material range changed")) }; }
            Err(_) => { recover(index + 1, &receipt); return Ok(InsertOutcome::PasteSent); }
        }
        dispatched = true;
        if !wait_material_target(ticket) { recover(index + 1, &receipt); return Ok(InsertOutcome::PasteSent); }
    }
    if restore { if let Some(previous) = previous { let _ = crate::clipboard::write_text_if_owned(&previous, &receipt); } }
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
        .send_with_reply_and_block(append(message), TIMEOUT)
        .map_err(dbus_error)?;
    Ok(())
}

#[cfg(target_os = "linux")]
fn send_bool_message(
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
        .send_with_reply_and_block(append(message), timeout)
        .map_err(dbus_error)?;
    reply
        .read1::<bool>()
        .map_err(|error| platform_error(format!("invalid fcitx5 {method} reply: {error}")))
}

#[cfg(target_os = "linux")]
fn send_string_message(
    method: &str,
    append: impl FnOnce(dbus::Message) -> dbus::Message,
) -> Result<String, BackendError> {
    use dbus::blocking::BlockingSender;
    let connection = dbus::blocking::Connection::new_session().map_err(dbus_error)?;
    let message = dbus::Message::new_method_call(DESTINATION, OBJECT_PATH, INTERFACE, method)
        .map_err(|error| {
            platform_error(format!("failed to build fcitx5 {method} call: {error}"))
        })?;
    connection
        .send_with_reply_and_block(append(message), TIMEOUT)
        .map_err(dbus_error)?
        .read1::<String>()
        .map_err(|error| platform_error(format!("invalid fcitx5 {method} reply: {error}")))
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
    if send_bool_message("CommitText", |message| message.append1(text))? {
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
    send_string_message("CaptureSelectionTarget", |message| {
        message.append1(session_id)
    })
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
    if send_bool_message("ApplySelectionTarget", |message| {
        message.append3(session_id, source, replacement)
    })? {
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
    })? {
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
    use dbus::blocking::BlockingSender;
    let Ok(connection) = dbus::blocking::Connection::new_session() else {
        return false;
    };
    let Ok(message) = dbus::Message::new_method_call(
        DESTINATION,
        OBJECT_PATH,
        "org.freedesktop.DBus.Peer",
        "Ping",
    ) else {
        return false;
    };
    connection
        .send_with_reply_and_block(message, TIMEOUT)
        .is_ok()
}

/// Barrier state for `org.fcitx.Fcitx5` name ownership during reload.
#[cfg(any(target_os = "linux", test))]
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) enum ReloadWait {
    Wait,
    Probe,
    KeptPreviousCopy,
}

/// Decide whether a reload barrier should keep waiting, probe, or accept the running copy.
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

/// Startup barrier: install, optionally reload fcitx5, and wait for the addon interface.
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

/// Select the reload strategy from `CanRestart` and whether `Restart` was dispatched.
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

/// Ask a running `org.fcitx.Fcitx5` DBus owner to reload and return whether it will replace itself.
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

/// Query `CanRestart` on the fcitx5 controller.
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

/// Call `org.fcitx.Fcitx.Controller1.Restart` on `/controller`.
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

/// Spawn `fcitx5 -r` detached when the controller interface is missing.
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

/// Check whether `org.fcitx.Fcitx5` is registered on the session DBus.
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
    if crate::clipboard::write_text(text) { return Ok(()); }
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
        .send_with_reply_and_block(message, TIMEOUT)
        .map_err(dbus_error)?;
    if reply.read1::<bool>().unwrap_or(false) {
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
    use super::*;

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
