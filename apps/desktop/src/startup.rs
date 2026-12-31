//! Autostart ("launch at login") port, product policy and platform backends.
//!
//! [`StartupManager`] owns every product decision (idempotency, honest
//! `RequiresApproval` reporting, first-run gating) on top of the narrow
//! [`LoginItemBackend`] port. All OS side effects live behind that port:
//! SMAppService on macOS, the per-user Run registry key on Windows. Tests
//! drive the full state machine with an in-memory fake backend and pure
//! decision functions with injected paths, never touching real OS state.

use anyhow::Result;
use std::path::{Path, PathBuf};
use std::sync::OnceLock;

/// Observed state of this app's login item.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub(crate) enum LoginItemStatus {
    Enabled,
    #[default]
    Disabled,
    // Only macOS SMAppService reports approval-pending; shared port type keeps it on Windows tests.
    #[cfg_attr(all(windows, not(test)), allow(dead_code))]
    RequiresApproval,
    NotFound,
}

/// Narrow port over the OS autostart mechanism. Implementations perform the
/// OS calls; the manager and the tests decide when they run.
pub(crate) trait LoginItemBackend: Send + Sync {
    fn status(&self) -> Result<LoginItemStatus>;
    fn enable(&self) -> Result<LoginItemStatus>;
    fn disable(&self) -> Result<LoginItemStatus>;
    fn open_settings(&self) -> Result<()>;
}

/// Product policy on top of [`LoginItemBackend`].
pub(crate) struct StartupManager {
    backend: Box<dyn LoginItemBackend>,
}

impl StartupManager {
    pub(crate) fn new(backend: Box<dyn LoginItemBackend>) -> Self {
        Self { backend }
    }

    pub(crate) fn status(&self) -> Result<LoginItemStatus> {
        self.backend.status()
    }

    /// Settings toggle. Enabling while a system approval is still pending
    /// stays `Ok(())`: the registration is in place and
    /// [`Self::requires_approval`] surfaces it instead of faking `Enabled`.
    pub(crate) fn set_enabled(&self, enabled: bool) -> Result<()> {
        if enabled && self.enabled()? {
            return Ok(()); // already confirmed enabled: no repeat OS write
        }
        if enabled {
            self.backend.enable()?;
        } else {
            self.backend.disable()?;
        }
        Ok(())
    }

    /// Only a confirmed `Enabled` item counts; `RequiresApproval` reports
    /// `false` because the OS has not launched the app through it yet.
    pub(crate) fn enabled(&self) -> Result<bool> {
        Ok(self.status()? == LoginItemStatus::Enabled)
    }

    pub(crate) fn requires_approval(&self) -> bool {
        matches!(self.status(), Ok(LoginItemStatus::RequiresApproval))
    }

    pub(crate) fn open_settings(&self) -> Result<()> {
        self.backend.open_settings()
    }

    /// First-run default. Personal (non-official) builds never touch
    /// autostart, and the Core onboarding gate keeps the OS call to one
    /// attempt per data root.
    pub(crate) fn init_if_needed(&self, root: &Path, launch_at_login: bool) {
        if crate::build_identity::BUNDLE_ID != "com.openless.app" {
            return;
        }
        self.init_gated(root, launch_at_login);
    }

    /// The gate half of [`Self::init_if_needed`], split out so tests can run
    /// it against a fake backend and a temporary root.
    fn init_gated(&self, root: &Path, launch_at_login: bool) {
        let result = openless_core::onboarding::initialize_autostart(root, || {
            if launch_at_login && !self.enabled()? {
                self.set_enabled(true)?;
            }
            Ok(())
        });
        if let Err(error) = result {
            log::warn!("[autostart] initialization failed: {error}");
        }
    }
}

// Frozen public surface, called from shortcuts.rs / native_open.rs / services.rs.

pub fn set_enabled(enabled: bool) -> Result<()> {
    manager().set_enabled(enabled)
}

pub fn enabled() -> Result<bool> {
    manager().enabled()
}

pub fn init_if_needed(root: &Path, launch_at_login: bool) {
    manager().init_if_needed(root, launch_at_login)
}

/// Opens the system Login Items settings so the user can approve or toggle
/// OpenLess.
pub(crate) fn open_login_items_settings() -> Result<()> {
    manager().open_settings()
}

/// Whether the OS requires manual approval in Login Items before autostart
/// activates. Cached briefly so GPUI hover/render passes never hammer the
/// synchronous status query.
pub fn requires_approval() -> bool {
    static CACHE: OnceLock<parking_lot::Mutex<Option<(std::time::Instant, bool)>>> =
        OnceLock::new();
    let cell = CACHE.get_or_init(|| parking_lot::Mutex::new(None));
    let mut guard = cell.lock();
    if let Some((at, value)) = *guard {
        if at.elapsed() < std::time::Duration::from_millis(1500) {
            return value;
        }
    }
    let value = manager().requires_approval();
    *guard = Some((std::time::Instant::now(), value));
    value
}

fn manager() -> &'static StartupManager {
    static MANAGER: OnceLock<StartupManager> = OnceLock::new();
    MANAGER.get_or_init(|| StartupManager::new(Box::new(production_backend())))
}

/// Canonical path of the running executable. `canonicalize` can produce an
/// extended-length `\\?\` path on Windows; Explorer cannot launch such
/// entries from the Run key, so the prefix is stripped.
#[cfg(any(target_os = "macos", windows))]
fn canonical_exe() -> Result<PathBuf> {
    let path = std::env::current_exe()?.canonicalize()?;
    #[cfg(windows)]
    {
        let text = path.to_str().unwrap_or("");
        if let Some(stripped) = text.strip_prefix(r"\\?\UNC\") {
            return Ok(PathBuf::from(format!("\\\\{stripped}")));
        }
        if let Some(stripped) = text.strip_prefix(r"\\?\") {
            return Ok(PathBuf::from(stripped));
        }
    }
    Ok(path)
}

#[cfg(target_os = "macos")]
fn production_backend() -> impl LoginItemBackend {
    mac::MacBackend::new()
}

#[cfg(windows)]
fn production_backend() -> impl LoginItemBackend {
    windows_impl::WindowsBackend
}

#[cfg(not(any(target_os = "macos", windows)))]
fn production_backend() -> impl LoginItemBackend {
    unsupported::UnsupportedBackend
}

/// macOS backend: one mechanism, SMAppService, replacing the old auto_launch
/// LaunchAgent mode (whose leftover plists get cleaned up below).
#[cfg(target_os = "macos")]
mod mac {
    use super::{canonical_exe, LoginItemBackend, LoginItemStatus};
    use anyhow::{anyhow, Result};
    use std::path::{Path, PathBuf};

    unsafe extern "C" {
        fn openless_startup_sma_status() -> i32;
        fn openless_startup_sma_register() -> i32;
        fn openless_startup_sma_unregister() -> i32;
        fn openless_startup_sma_open_login_items();
    }

    /// Status codes handed over the C bridge in `platforms/macos/src/startup.m`:
    /// 0 = Enabled, 1 = RequiresApproval, 2 = NotRegistered, 3 = NotFound.
    /// `NotRegistered` maps to `Disabled` (nothing to approve, just off);
    /// `NotFound` means the registration target itself vanished.
    fn map_status(code: i32) -> LoginItemStatus {
        match code {
            0 => LoginItemStatus::Enabled,
            1 => LoginItemStatus::RequiresApproval,
            2 => LoginItemStatus::Disabled,
            _ => LoginItemStatus::NotFound,
        }
    }

    pub(crate) struct MacBackend {
        /// Captured once so the legacy cleanup never re-reads a changed
        /// environment mid-run; `None` disables the cleanup entirely.
        home: Option<PathBuf>,
    }

    impl Default for MacBackend {
        fn default() -> Self {
            Self::new()
        }
    }

    impl MacBackend {
        pub(crate) fn new() -> Self {
            let home = std::env::var_os("HOME").map(PathBuf::from);
            let backend = Self { home };
            // One process-lifetime sweep: an install updated in place can
            // still carry the old auto_launch LaunchAgent plist, which would
            // launch the app twice at the next login.
            backend.cleanup_legacy_launch_agents();
            backend
        }

        fn cleanup_legacy_launch_agents(&self) {
            let Some(home) = &self.home else { return };
            match canonical_exe() {
                Ok(exe) => remove_owned_legacy_launch_agents(home, &exe),
                Err(error) => {
                    log::warn!("[autostart] skipping legacy cleanup, cannot resolve the executable: {error}")
                }
            }
        }
    }

    impl LoginItemBackend for MacBackend {
        fn status(&self) -> Result<LoginItemStatus> {
            Ok(map_status(unsafe { openless_startup_sma_status() }))
        }

        fn enable(&self) -> Result<LoginItemStatus> {
            if self.status()? == LoginItemStatus::Enabled {
                return Ok(LoginItemStatus::Enabled); // idempotent
            }
            let code = unsafe { openless_startup_sma_register() };
            // 0 = registered now, -2 = kSMErrorAlreadyRegistered (idempotent).
            if code != 0 && code != -2 {
                return Err(anyhow!("SMAppService register failed (code {code})"));
            }
            self.cleanup_legacy_launch_agents();
            // Truthful re-check: a pending approval is reported as such, and
            // the product layer still treats this enable as successful.
            self.status()
        }

        fn disable(&self) -> Result<LoginItemStatus> {
            let code = unsafe { openless_startup_sma_unregister() };
            // 0 = unregistered now, -3 = kSMErrorJobNotFound (idempotent).
            if code != 0 && code != -3 {
                return Err(anyhow!("SMAppService unregister failed (code {code})"));
            }
            self.cleanup_legacy_launch_agents();
            self.status()
        }

        fn open_settings(&self) -> Result<()> {
            unsafe { openless_startup_sma_open_login_items() };
            Ok(())
        }
    }

    // -- Legacy LaunchAgent cleanup -------------------------------------

    /// File names the old auto_launch LaunchAgent mode could have written.
    /// Each candidate is checked individually; never a directory scan.
    fn legacy_launch_agent_paths(home: &Path, directory: &str) -> Vec<PathBuf> {
        [
            format!("{directory}.plist"),
            "OpenLess.plist".to_owned(),
            "com.openless.app.plist".to_owned(),
        ]
        .into_iter()
        .map(|name| home.join("Library").join("LaunchAgents").join(name))
        .collect()
    }

    /// Value of the first `<string>` after `<key>{key}</key>`.
    fn plist_string_after_key<'a>(xml: &'a str, key: &str) -> Option<&'a str> {
        let marker = format!("<key>{key}</key>");
        let (_, after_key) = xml.split_once(marker.as_str())?;
        let (_, after_open) = after_key.split_once("<string>")?;
        let (value, _) = after_open.split_once("</string>")?;
        Some(value)
    }

    /// All `<string>` entries of the `<array>` after `<key>{key}</key>`.
    fn plist_array_strings_after_key<'a>(xml: &'a str, key: &str) -> Vec<&'a str> {
        let marker = format!("<key>{key}</key>");
        let Some((_, after_key)) = xml.split_once(marker.as_str()) else {
            return Vec::new();
        };
        let Some((_, after_open)) = after_key.split_once("<array>") else {
            return Vec::new();
        };
        let Some((body, _)) = after_open.split_once("</array>") else {
            return Vec::new();
        };
        body.split("<string>")
            .skip(1)
            .filter_map(|chunk| chunk.split_once("</string>").map(|(value, _)| value))
            .collect()
    }

    /// The `.app` bundle that contains `exe`, e.g.
    /// `/Applications/OpenLess.app/Contents/MacOS/openless` becomes
    /// `/Applications/OpenLess.app`.
    fn app_bundle_root(exe: &Path) -> Option<String> {
        let text = exe.to_str()?;
        let end = text.find(".app/")? + ".app".len();
        Some(text[..end].to_owned())
    }

    /// True when some argument is the running executable itself, or a path
    /// inside the `.app` bundle the executable belongs to.
    fn arguments_reference_app(arguments: &[&str], exe: &Path) -> bool {
        let exe_text = exe.to_string_lossy().into_owned();
        if arguments.iter().any(|argument| *argument == exe_text) {
            return true;
        }
        app_bundle_root(exe).is_some_and(|bundle| {
            arguments.iter().any(|argument| {
                *argument == bundle
                    || (argument.len() > bundle.len()
                        && argument.starts_with(&bundle)
                        && argument.as_bytes()[bundle.len()] == b'/')
            })
        })
    }

    /// A legacy plist may only be deleted when its label is one of ours AND
    /// its program arguments point at this app. Anything unconfirmable stays.
    fn owns_legacy_launch_agent_plist(label: &str, arguments: &[&str], exe: &Path) -> bool {
        let known_labels = [
            crate::build_identity::DIRECTORY,
            "OpenLess",
            "com.openless.app",
        ];
        known_labels.contains(&label) && arguments_reference_app(arguments, exe)
    }

    /// Deletes legacy auto_launch LaunchAgent plists that provably belong to
    /// this app. Safety invariants:
    /// - only the three candidate file names are considered, one by one;
    /// - symlinks and non-regular files are never deleted (`symlink_metadata`);
    /// - files over 64 KiB are never read, hence never deleted;
    /// - content must be an XML plist whose Label matches AND whose program
    ///   arguments reference the running app, otherwise it is kept with a
    ///   warning;
    /// - no external process is ever spawned and nothing is asked of launchd:
    ///   launchd only reads these files at login, so removing the file cannot
    ///   affect any running job, including one that started this process.
    fn remove_owned_legacy_launch_agents(home: &Path, exe: &Path) {
        for path in legacy_launch_agent_paths(home, crate::build_identity::DIRECTORY) {
            let Ok(metadata) = std::fs::symlink_metadata(&path) else {
                continue;
            };
            if !metadata.is_file() {
                continue; // missing, symlinked, or a directory: never touch
            }
            let bytes = match read_limited(&path, 64 * 1024) {
                Ok(bytes) => bytes,
                Err(_) => continue,
            };
            let Ok(text) = std::str::from_utf8(&bytes) else {
                continue;
            };
            let Some(label) = plist_string_after_key(text, "Label") else {
                continue;
            };
            let arguments = plist_array_strings_after_key(text, "ProgramArguments");
            if !owns_legacy_launch_agent_plist(label, &arguments, exe) {
                log::warn!(
                    "[autostart] keeping unrecognized legacy LaunchAgent {}",
                    path.display()
                );
                continue;
            }
            match std::fs::remove_file(&path) {
                Ok(()) => log::info!("[autostart] removed legacy LaunchAgent {}", path.display()),
                Err(error) => log::warn!(
                    "[autostart] could not remove legacy LaunchAgent {}: {error}",
                    path.display()
                ),
            }
        }
    }

    fn read_limited(path: &Path, limit: u64) -> std::io::Result<Vec<u8>> {
        use std::io::Read;
        let file = std::fs::File::open(path)?;
        let mut bytes = Vec::new();
        file.take(limit).read_to_end(&mut bytes)?;
        Ok(bytes)
    }

    #[cfg(test)]
    mod tests {
        use super::*;

        const SAMPLE_EXE: &str = "/Users/dev/Applications/OpenLess.app/Contents/MacOS/openless";

        fn plist_with(label: &str, argument: &str) -> String {
            format!(
                "<plist><dict>\n  <key>Label</key>\n  <string>{label}</string>\n  \
                 <key>ProgramArguments</key>\n  <array>\n    \
                 <string>{argument}</string>\n  </array>\n</dict></plist>\n"
            )
        }

        #[test]
        fn status_mapping_is_explicit() {
            assert_eq!(map_status(0), LoginItemStatus::Enabled);
            assert_eq!(map_status(1), LoginItemStatus::RequiresApproval);
            assert_eq!(map_status(2), LoginItemStatus::Disabled);
            assert_eq!(map_status(3), LoginItemStatus::NotFound);
            assert_eq!(map_status(99), LoginItemStatus::NotFound);
        }

        #[test]
        fn legacy_paths_cover_every_candidate_name() {
            let paths = legacy_launch_agent_paths(Path::new("/Users/dev"), "DevApp");
            let rendered: Vec<String> = paths
                .iter()
                .map(|path| path.display().to_string())
                .collect();
            assert_eq!(
                rendered,
                vec![
                    "/Users/dev/Library/LaunchAgents/DevApp.plist",
                    "/Users/dev/Library/LaunchAgents/OpenLess.plist",
                    "/Users/dev/Library/LaunchAgents/com.openless.app.plist",
                ]
            );
        }

        #[test]
        fn plist_parsing_extracts_label_and_arguments() {
            let xml = plist_with("OpenLess", SAMPLE_EXE);
            assert_eq!(plist_string_after_key(&xml, "Label"), Some("OpenLess"));
            assert_eq!(
                plist_array_strings_after_key(&xml, "ProgramArguments"),
                vec![SAMPLE_EXE]
            );
            assert_eq!(plist_string_after_key(&xml, "Missing"), None);
            assert!(plist_array_strings_after_key(&xml, "Missing").is_empty());
        }

        #[test]
        fn ownership_requires_known_label_and_app_path() {
            let exe = Path::new(SAMPLE_EXE);
            assert!(owns_legacy_launch_agent_plist(
                "OpenLess",
                &[SAMPLE_EXE],
                exe
            ));
            assert!(owns_legacy_launch_agent_plist(
                "OpenLess",
                &[
                    "/Users/dev/Applications/OpenLess.app/Contents/MacOS/openless",
                    "--flag"
                ],
                exe
            ));
            assert!(owns_legacy_launch_agent_plist(
                "OpenLess",
                &["/Users/dev/Applications/OpenLess.app"],
                exe
            ));
            assert!(!owns_legacy_launch_agent_plist(
                "com.example.other",
                &[SAMPLE_EXE],
                exe
            ));
            assert!(!owns_legacy_launch_agent_plist(
                "OpenLess",
                &["/Applications/Other.app/Contents/MacOS/other"],
                exe
            ));
            assert!(!owns_legacy_launch_agent_plist(
                "OpenLess",
                &["/usr/bin/open"],
                exe
            ));
            assert!(!owns_legacy_launch_agent_plist("OpenLess", &[], exe));
        }

        #[test]
        fn cleanup_removes_only_owned_plists() -> std::io::Result<()> {
            let home = tempfile::tempdir()?;
            let agents = home.path().join("Library").join("LaunchAgents");
            std::fs::create_dir_all(&agents)?;
            let exe = Path::new(SAMPLE_EXE);

            let owned = agents.join("com.openless.app.plist");
            std::fs::write(&owned, plist_with("com.openless.app", SAMPLE_EXE))?;

            let directory_candidate =
                agents.join(format!("{}.plist", crate::build_identity::DIRECTORY));
            if directory_candidate != agents.join("OpenLess.plist") {
                // Right label, but another installation's path: must survive.
                std::fs::write(
                    &directory_candidate,
                    plist_with(
                        crate::build_identity::DIRECTORY,
                        "/Applications/Other.app/Contents/MacOS/other",
                    ),
                )?;
            }

            // A symlink at a candidate path is never followed or removed.
            let symlinked = agents.join("OpenLess.plist");
            std::os::unix::fs::symlink(&owned, &symlinked)?;

            // An unrelated file is never considered at all.
            let unrelated = agents.join("unrelated.plist");
            std::fs::write(&unrelated, plist_with("OpenLess", SAMPLE_EXE))?;

            remove_owned_legacy_launch_agents(home.path(), exe);

            assert!(!owned.exists());
            assert!(symlinked.exists());
            assert!(unrelated.exists());
            if directory_candidate != agents.join("OpenLess.plist") {
                assert!(directory_candidate.exists());
            }
            Ok(())
        }

        #[test]
        fn cleanup_keeps_files_that_do_not_parse() -> std::io::Result<()> {
            let home = tempfile::tempdir()?;
            let agents = home.path().join("Library").join("LaunchAgents");
            std::fs::create_dir_all(&agents)?;

            let garbage = agents.join("com.openless.app.plist");
            std::fs::write(&garbage, vec![0u8; 70 * 1024])?;

            remove_owned_legacy_launch_agents(home.path(), Path::new(SAMPLE_EXE));

            assert!(garbage.exists());
            Ok(())
        }
    }
}

/// Windows backend: the per-user `Run` registry key, replacing auto_launch.
#[cfg(windows)]
mod windows_impl {
    use super::{canonical_exe, LoginItemBackend, LoginItemStatus};
    use anyhow::{anyhow, Result};
    use std::path::Path;
    use windows::core::PCWSTR;
    use windows::Win32::Foundation::{ERROR_FILE_NOT_FOUND, ERROR_SUCCESS};
    use windows::Win32::System::Registry::{
        RegCloseKey, RegCreateKeyExW, RegDeleteValueW, RegOpenKeyExW, RegQueryValueExW,
        RegSetValueExW, HKEY, HKEY_CURRENT_USER, KEY_QUERY_VALUE, KEY_SET_VALUE, REG_BINARY,
        REG_OPTION_NON_VOLATILE, REG_SAM_FLAGS, REG_SZ, REG_VALUE_TYPE,
    };

    const RUN_SUBKEY: &str = "Software\\Microsoft\\Windows\\CurrentVersion\\Run";
    const APPROVED_SUBKEY: &str =
        "Software\\Microsoft\\Windows\\CurrentVersion\\Explorer\\StartupApproved\\Run";

    /// Same value name the old auto_launch `set_app_name` used, so an update
    /// in place reuses the existing entry instead of leaving a second one.
    const VALUE_NAME: &str = crate::build_identity::DIRECTORY;

    /// The 12-byte record Windows writes for a startup entry the user has not
    /// disabled (first byte 0x02; disabled records start with 0x03).
    const APPROVED_ENABLED: [u8; 12] = [0x02, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0];

    pub(crate) struct WindowsBackend;

    fn wide_null_terminated(text: &str) -> Vec<u16> {
        text.encode_utf16().chain(std::iter::once(0)).collect()
    }

    /// REG_SZ payload: UTF-16 including the terminating NUL (the byte length
    /// must count the NUL; `RegSetValueExW` derives it from the slice).
    fn reg_sz_bytes(text: &str) -> Vec<u8> {
        text.encode_utf16()
            .chain(std::iter::once(0))
            .flat_map(u16::to_le_bytes)
            .collect()
    }

    /// The command line Windows runs at login: the executable path quoted as
    /// a whole (arguments would each be quoted the same way; there are none).
    fn run_command(exe: &Path) -> String {
        format!("\"{}\"", exe.display())
    }

    /// Opens a subkey; `Ok(None)` when it does not exist.
    fn open_key_if_exists(subkey: &str, access: REG_SAM_FLAGS) -> Result<Option<HKEY>> {
        let subkey_wide = wide_null_terminated(subkey);
        let mut hkey = HKEY(std::ptr::null_mut());
        let status = unsafe {
            RegOpenKeyExW(
                HKEY_CURRENT_USER,
                PCWSTR::from_raw(subkey_wide.as_ptr()),
                0,
                access,
                &mut hkey,
            )
        };
        match status {
            ERROR_SUCCESS => Ok(Some(hkey)),
            ERROR_FILE_NOT_FOUND => Ok(None),
            error => Err(anyhow!("RegOpenKeyExW({subkey}) failed: {error:?}")),
        }
    }

    fn create_run_key() -> Result<HKEY> {
        let subkey_wide = wide_null_terminated(RUN_SUBKEY);
        let mut hkey = HKEY(std::ptr::null_mut());
        let status = unsafe {
            RegCreateKeyExW(
                HKEY_CURRENT_USER,
                PCWSTR::from_raw(subkey_wide.as_ptr()),
                0,
                PCWSTR::null(),
                REG_OPTION_NON_VOLATILE,
                KEY_SET_VALUE,
                None,
                &mut hkey,
                None,
            )
        };
        if status != ERROR_SUCCESS {
            return Err(anyhow!("RegCreateKeyExW({RUN_SUBKEY}) failed: {status:?}"));
        }
        Ok(hkey)
    }

    fn close(hkey: HKEY) {
        let _ = unsafe { RegCloseKey(hkey) };
    }

    /// Value existence probe; `Ok(false)` when the value is absent.
    fn value_present(hkey: HKEY, name: &str) -> Result<bool> {
        let name_wide = wide_null_terminated(name);
        let status = unsafe {
            RegQueryValueExW(
                hkey,
                PCWSTR::from_raw(name_wide.as_ptr()),
                None,
                None,
                None,
                None,
            )
        };
        match status {
            ERROR_SUCCESS => Ok(true),
            ERROR_FILE_NOT_FOUND => Ok(false),
            error => Err(anyhow!("RegQueryValueExW({name}) failed: {error:?}")),
        }
    }

    /// Raw bytes of a value, if it exists. `Ok(None)` when absent.
    fn value_bytes(
        hkey: HKEY,
        name: &str,
        out: &mut [u8],
    ) -> Result<Option<(u32, REG_VALUE_TYPE)>> {
        let name_wide = wide_null_terminated(name);
        let mut kind = REG_VALUE_TYPE::default();
        let mut length = out.len() as u32;
        let status = unsafe {
            RegQueryValueExW(
                hkey,
                PCWSTR::from_raw(name_wide.as_ptr()),
                None,
                Some(&mut kind),
                Some(out.as_mut_ptr()),
                Some(&mut length),
            )
        };
        match status {
            ERROR_SUCCESS => Ok(Some((length, kind))),
            ERROR_FILE_NOT_FOUND => Ok(None),
            error => Err(anyhow!("RegQueryValueExW({name}) failed: {error:?}")),
        }
    }

    fn write_value(hkey: HKEY, name: &str, kind: REG_VALUE_TYPE, data: &[u8]) -> Result<()> {
        let name_wide = wide_null_terminated(name);
        let status = unsafe {
            RegSetValueExW(
                hkey,
                PCWSTR::from_raw(name_wide.as_ptr()),
                0,
                kind,
                Some(data),
            )
        };
        if status != ERROR_SUCCESS {
            return Err(anyhow!("RegSetValueExW({name}) failed: {status:?}"));
        }
        Ok(())
    }

    /// Deletes a value; `Ok(false)` when it was already gone (idempotent).
    fn delete_value(hkey: HKEY, name: &str) -> Result<bool> {
        let name_wide = wide_null_terminated(name);
        let status = unsafe { RegDeleteValueW(hkey, PCWSTR::from_raw(name_wide.as_ptr())) };
        match status {
            ERROR_SUCCESS => Ok(true),
            ERROR_FILE_NOT_FOUND => Ok(false),
            error => Err(anyhow!("RegDeleteValueW({name}) failed: {error:?}")),
        }
    }

    // -- Pure Run-key policy (all decision tests target these) ----------

    /// Actions to perform against the registry, decided from observations so
    /// tests can pin the state machine without touching a real registry.
    struct RunKeyPlan {
        write_command: Option<String>,
        delete_run_value: bool,
        write_approved_enabled: bool,
    }

    /// True when the Task Manager disabled-record bit (first byte, 0x01 flag)
    /// is set: disabled records start with 0x03, enabled ones with 0x02.
    fn approved_entry_disabled(bytes: &[u8]) -> bool {
        bytes.first().is_some_and(|first| first & 0x01 == 0x01)
    }

    /// A present, unapproved Run value means enabled; a Task Manager
    /// disabled record downgrades it to `Disabled`; nothing registered is
    /// `NotFound` (still honestly `false` for `enabled()`).
    fn status_from_run_state(run_present: bool, approved_disabled: bool) -> LoginItemStatus {
        match (run_present, approved_disabled) {
            (true, false) => LoginItemStatus::Enabled,
            (true, true) => LoginItemStatus::Disabled,
            (false, _) => LoginItemStatus::NotFound,
        }
    }

    fn enable_plan(command: &str, approved_present: bool, approved_disabled: bool) -> RunKeyPlan {
        RunKeyPlan {
            write_command: Some(command.to_owned()),
            delete_run_value: false,
            // Repair a Task Manager disabled record only when it exists; a
            // missing record already means enabled on Windows.
            write_approved_enabled: approved_present && approved_disabled,
        }
    }

    fn disable_plan(run_present: bool) -> RunKeyPlan {
        RunKeyPlan {
            write_command: None,
            delete_run_value: run_present,
            // StartupApproved is the user's own Task Manager record: once the
            // Run value is gone it is inert, and rewriting or deleting it
            // would erase user intent. It stays untouched on disable.
            write_approved_enabled: false,
        }
    }

    impl LoginItemBackend for WindowsBackend {
        fn status(&self) -> Result<LoginItemStatus> {
            let run_present = match open_key_if_exists(RUN_SUBKEY, KEY_QUERY_VALUE)? {
                Some(hkey) => {
                    let outcome = value_present(hkey, VALUE_NAME);
                    close(hkey);
                    outcome?
                }
                None => false,
            };
            let mut approved_disabled = false;
            if run_present {
                if let Some(hkey) = open_key_if_exists(APPROVED_SUBKEY, KEY_QUERY_VALUE)? {
                    let outcome = approved_record_disabled(hkey);
                    close(hkey);
                    approved_disabled = outcome?;
                }
            }
            Ok(status_from_run_state(run_present, approved_disabled))
        }

        fn enable(&self) -> Result<LoginItemStatus> {
            let command = run_command(&canonical_exe()?);
            // Fix a Task Manager disabled record first so the final state is
            // consistent even if a later step fails. Every handle is closed
            // before an error propagates.
            if let Some(hkey) =
                open_key_if_exists(APPROVED_SUBKEY, KEY_QUERY_VALUE | KEY_SET_VALUE)?
            {
                let outcome = repair_approved_record(hkey, &command);
                close(hkey);
                outcome?;
            }
            let hkey = create_run_key()?;
            let plan = enable_plan(&command, false, false);
            let outcome = match plan.write_command {
                Some(command) => write_value(hkey, VALUE_NAME, REG_SZ, &reg_sz_bytes(&command)),
                None => Ok(()),
            };
            close(hkey);
            outcome?;
            self.status()
        }

        fn disable(&self) -> Result<LoginItemStatus> {
            if let Some(hkey) = open_key_if_exists(RUN_SUBKEY, KEY_QUERY_VALUE | KEY_SET_VALUE)? {
                let outcome = remove_run_value(hkey);
                close(hkey);
                outcome?;
            }
            self.status()
        }

        fn open_settings(&self) -> Result<()> {
            crate::native_open::open_ms_settings_uri("ms-settings:startupapps")
                .map_err(|error| anyhow!(error.to_string()))
        }
    }

    /// Reads the Task Manager disable bit of our StartupApproved record.
    fn approved_record_disabled(hkey: HKEY) -> Result<bool> {
        let mut bytes = [0u8; 16]; // records are 12 bytes
        let Some((length, kind)) = value_bytes(hkey, VALUE_NAME, &mut bytes)? else {
            return Ok(false);
        };
        if kind != REG_BINARY {
            return Ok(false);
        }
        let end = (length as usize).min(bytes.len());
        Ok(approved_entry_disabled(&bytes[..end]))
    }

    /// Writes the enabled StartupApproved header when the existing record is
    /// a disabled REG_BINARY one. Read problems leave the record untouched.
    fn repair_approved_record(hkey: HKEY, command: &str) -> Result<()> {
        let mut bytes = [0u8; 16]; // records are 12 bytes
        let (present, disabled) = match value_bytes(hkey, VALUE_NAME, &mut bytes) {
            Ok(Some((length, kind))) => {
                let end = (length as usize).min(bytes.len());
                (
                    true,
                    kind == REG_BINARY && approved_entry_disabled(&bytes[..end]),
                )
            }
            _ => (false, false),
        };
        let plan = enable_plan(command, present, disabled);
        if plan.write_approved_enabled {
            write_value(hkey, VALUE_NAME, REG_BINARY, &APPROVED_ENABLED)?;
        }
        Ok(())
    }

    /// Removes the Run value when present; the StartupApproved record is the
    /// user's own and stays untouched (see `disable_plan`).
    fn remove_run_value(hkey: HKEY) -> Result<()> {
        let run_present = value_present(hkey, VALUE_NAME)?;
        let plan = disable_plan(run_present);
        if plan.delete_run_value {
            delete_value(hkey, VALUE_NAME)?;
        }
        Ok(())
    }

    #[cfg(test)]
    mod tests {
        use super::*;

        #[test]
        fn approved_flag_distinguishes_disabled_records() {
            assert!(approved_entry_disabled(&[
                0x03, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0
            ]));
            assert!(approved_entry_disabled(&[0x01]));
            assert!(!approved_entry_disabled(&[
                0x02, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0
            ]));
            assert!(!approved_entry_disabled(&[]));
        }

        #[test]
        fn run_state_maps_to_honest_statuses() {
            assert_eq!(status_from_run_state(true, false), LoginItemStatus::Enabled);
            assert_eq!(status_from_run_state(true, true), LoginItemStatus::Disabled);
            assert_eq!(
                status_from_run_state(false, false),
                LoginItemStatus::NotFound
            );
            assert_eq!(
                status_from_run_state(false, true),
                LoginItemStatus::NotFound
            );
        }

        #[test]
        fn enable_plan_writes_run_and_repairs_task_manager_disable() {
            let plan = enable_plan("\"C:\\Apps\\OpenLess.exe\"", true, true);
            assert_eq!(
                plan.write_command.as_deref(),
                Some("\"C:\\Apps\\OpenLess.exe\"")
            );
            assert!(plan.write_approved_enabled);
            assert!(!plan.delete_run_value);

            let already_enabled = enable_plan("\"C:\\Apps\\OpenLess.exe\"", true, false);
            assert!(!already_enabled.write_approved_enabled);

            let no_record = enable_plan("\"C:\\Apps\\OpenLess.exe\"", false, false);
            assert!(!no_record.write_approved_enabled);
        }

        #[test]
        fn disable_plan_only_deletes_the_run_value() {
            let plan = disable_plan(true);
            assert!(plan.delete_run_value);
            assert_eq!(plan.write_command, None);
            assert!(!plan.write_approved_enabled);

            assert!(!disable_plan(false).delete_run_value);
        }

        #[test]
        fn run_command_quotes_the_whole_path() {
            assert_eq!(
                run_command(Path::new(r"C:\Apps\OpenLess.exe")),
                "\"C:\\Apps\\OpenLess.exe\""
            );
        }

        #[test]
        fn reg_sz_payload_includes_the_terminating_nul() {
            assert_eq!(reg_sz_bytes("AB"), vec![0x41, 0x00, 0x42, 0x00, 0x00, 0x00]);
        }
    }
}

#[cfg(not(any(target_os = "macos", windows)))]
mod unsupported {
    use super::{LoginItemBackend, LoginItemStatus};
    use anyhow::{anyhow, Result};

    pub(crate) struct UnsupportedBackend;

    impl LoginItemBackend for UnsupportedBackend {
        fn status(&self) -> Result<LoginItemStatus> {
            Ok(LoginItemStatus::NotFound)
        }

        fn enable(&self) -> Result<LoginItemStatus> {
            Err(anyhow!("autostart is not supported on this platform"))
        }

        fn disable(&self) -> Result<LoginItemStatus> {
            Err(anyhow!("autostart is not supported on this platform"))
        }

        fn open_settings(&self) -> Result<()> {
            Err(anyhow!(
                "login item settings are unavailable on this platform"
            ))
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    /// In-memory backend recording every call, with a programmable status.
    #[derive(Clone)]
    struct RecordingFakeBackend {
        inner: std::sync::Arc<FakeInner>,
    }

    #[derive(Default)]
    struct FakeInner {
        calls: parking_lot::Mutex<Vec<String>>,
        status: parking_lot::Mutex<LoginItemStatus>,
        enable_result: parking_lot::Mutex<LoginItemStatus>,
    }

    impl RecordingFakeBackend {
        fn new(initial: LoginItemStatus) -> Self {
            let backend = Self {
                inner: std::sync::Arc::new(FakeInner::default()),
            };
            *backend.inner.status.lock() = initial;
            *backend.inner.enable_result.lock() = initial;
            backend
        }

        fn set_enable_result(&self, status: LoginItemStatus) {
            *self.inner.enable_result.lock() = status;
        }

        fn calls(&self) -> Vec<String> {
            self.inner.calls.lock().clone()
        }
    }

    impl LoginItemBackend for RecordingFakeBackend {
        fn status(&self) -> Result<LoginItemStatus> {
            Ok(*self.inner.status.lock())
        }

        fn enable(&self) -> Result<LoginItemStatus> {
            self.inner.calls.lock().push("enable".to_owned());
            let status = *self.inner.enable_result.lock();
            *self.inner.status.lock() = status;
            Ok(status)
        }

        fn disable(&self) -> Result<LoginItemStatus> {
            self.inner.calls.lock().push("disable".to_owned());
            *self.inner.status.lock() = LoginItemStatus::NotFound;
            Ok(LoginItemStatus::NotFound)
        }

        fn open_settings(&self) -> Result<()> {
            self.inner.calls.lock().push("open_settings".to_owned());
            Ok(())
        }
    }

    #[test]
    fn set_enabled_true_is_idempotent_when_already_enabled() {
        let fake = RecordingFakeBackend::new(LoginItemStatus::Enabled);
        let manager = StartupManager::new(Box::new(fake.clone()));
        manager.set_enabled(true).unwrap();
        assert!(fake.calls().is_empty()); // no repeat OS write
    }

    #[test]
    fn set_enabled_true_reports_pending_approval_honestly() {
        let fake = RecordingFakeBackend::new(LoginItemStatus::Disabled);
        fake.set_enable_result(LoginItemStatus::RequiresApproval);
        let manager = StartupManager::new(Box::new(fake.clone()));
        manager.set_enabled(true).unwrap(); // Ok: registered, awaiting approval
        assert_eq!(fake.calls(), vec!["enable"]);
        assert!(!manager.enabled().unwrap());
        assert!(manager.requires_approval());
    }

    #[test]
    fn set_enabled_true_retries_registration_while_pending_approval() {
        let fake = RecordingFakeBackend::new(LoginItemStatus::RequiresApproval);
        let manager = StartupManager::new(Box::new(fake.clone()));
        manager.set_enabled(true).unwrap();
        assert_eq!(fake.calls(), vec!["enable"]); // pending approval is not "enabled"
    }

    #[test]
    fn set_enabled_false_always_runs_disable_for_cleanup() {
        let fake = RecordingFakeBackend::new(LoginItemStatus::NotFound);
        let manager = StartupManager::new(Box::new(fake.clone()));
        manager.set_enabled(false).unwrap();
        assert_eq!(fake.calls(), vec!["disable"]);
    }

    #[test]
    fn set_enabled_false_clears_an_enabled_item() {
        let fake = RecordingFakeBackend::new(LoginItemStatus::Enabled);
        let manager = StartupManager::new(Box::new(fake.clone()));
        manager.set_enabled(false).unwrap();
        assert_eq!(fake.calls(), vec!["disable"]);
        assert!(!manager.enabled().unwrap());
    }

    #[test]
    fn enabled_is_only_true_for_the_enabled_status() {
        for status in [
            LoginItemStatus::Enabled,
            LoginItemStatus::Disabled,
            LoginItemStatus::RequiresApproval,
            LoginItemStatus::NotFound,
        ] {
            let fake = RecordingFakeBackend::new(status);
            let manager = StartupManager::new(Box::new(fake.clone()));
            assert_eq!(
                manager.enabled().unwrap(),
                status == LoginItemStatus::Enabled
            );
            assert_eq!(
                manager.requires_approval(),
                status == LoginItemStatus::RequiresApproval
            );
        }
    }

    #[test]
    fn init_gated_enables_once_per_data_root() {
        let root = tempfile::tempdir().unwrap();
        let fake = RecordingFakeBackend::new(LoginItemStatus::Disabled);
        let manager = StartupManager::new(Box::new(fake.clone()));
        manager.init_gated(root.path(), true);
        assert_eq!(fake.calls(), vec!["enable"]);
        manager.init_gated(root.path(), true);
        assert_eq!(fake.calls(), vec!["enable"]); // gate remembered the first run
    }

    #[test]
    fn init_gated_remembered_denial_never_prompts_later() {
        let root = tempfile::tempdir().unwrap();
        let fake = RecordingFakeBackend::new(LoginItemStatus::Disabled);
        let manager = StartupManager::new(Box::new(fake.clone()));
        manager.init_gated(root.path(), false);
        assert!(fake.calls().is_empty());
        manager.init_gated(root.path(), true);
        assert!(fake.calls().is_empty()); // first-run claim already spent
    }

    /// The legacy plist cleanup must never spawn a process or ask launchd to
    /// kill anything; this scan guards against reintroducing such calls.
    #[test]
    fn startup_source_never_spawns_or_kills_processes() {
        let source = include_str!("startup.rs");
        for needle in [
            concat!("boot", "out"),
            concat!("launch", "ctl"),
            concat!("kick", "start"),
            concat!("Command", "::new"),
        ] {
            assert!(
                !source.contains(needle),
                "forbidden token {needle:?} in startup.rs"
            );
        }
    }
}
