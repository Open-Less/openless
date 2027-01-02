use super::{BUNDLE_ID, Directories};
use openless_lifecycle_contract::*;
use openless_values::BoxFuture;
use std::{
    ffi::{CStr, CString, c_char, c_void},
    fs::{self, OpenOptions},
    io::{self, IsTerminal, Write},
    os::unix::fs::OpenOptionsExt,
    path::{Path, PathBuf},
    time::UNIX_EPOCH,
};

unsafe extern "C" {
    fn ol_identity(version: *mut *mut c_char) -> u32;
    fn ol_login(enable: i32) -> i32;
    fn ol_home() -> *mut c_char;
    fn ol_startup_alert(reason: *const c_char);
    fn ol_defaults(
        suite: *const c_char,
        key: *const c_char,
        input: *const u8,
        n: usize,
        write: bool,
        len: *mut usize,
    ) -> *mut u8;
    fn ol_permission(kind: i32, request: bool) -> i32;
    fn ol_open(link: *const c_char, reveal: bool) -> bool;
    fn free(ptr: *mut c_void);
}

pub(super) fn take(ptr: *mut c_char) -> Option<String> {
    if ptr.is_null() {
        return None;
    }
    // Cocoa returns a malloc-owned copy so the autorelease pool can drain independently.
    unsafe {
        let value = CStr::from_ptr(ptr).to_str().ok().map(str::to_owned);
        free(ptr.cast());
        value
    }
}
fn cstring(value: &str) -> Result<CString, PlatformError> {
    CString::new(value).map_err(|_| PlatformError::Unsupported)
}

/// Finder launches do not inherit the user's interactive shell PATH.
pub fn agent_search_paths() -> Vec<PathBuf> {
    let mut paths = vec![
        PathBuf::from("/opt/homebrew/bin"),
        PathBuf::from("/usr/local/bin"),
    ];
    if let Some(home) = take(unsafe { ol_home() }) {
        let home = Path::new(&home);
        paths.extend(
            [
                ".local/bin",
                ".npm-global/bin",
                ".npm/bin",
                ".bun/bin",
                ".opencode/bin",
            ]
            .map(|relative| home.join(relative)),
        );
    }
    paths
}

impl Directories {
    pub fn current() -> Result<Self, PlatformError> {
        let home = take(unsafe { ol_home() }).ok_or(PlatformError::Unavailable)?;
        Ok(Self::under(Path::new(&home)))
    }

    fn append_startup_error(&self, message: &str) -> io::Result<()> {
        fs::create_dir_all(&self.0.logs)?;
        let mut file = OpenOptions::new()
            .create(true)
            .append(true)
            .mode(0o600)
            .open(self.0.logs.join("startup.log"))?;
        let timestamp = UNIX_EPOCH.elapsed().unwrap_or_default().as_secs();
        writeln!(file, "{timestamp} ERROR {message}")
    }
}

/// Called on the main thread with a non-sensitive stage name, even if profile setup failed.
pub fn report_startup_failure(reason: &'static str) {
    let message = format!("OpenLess could not start ({reason})");
    let _ = writeln!(io::stderr(), "{message}");
    if isolated() {
        return;
    }
    if let Ok(dirs) = Directories::current()
        && let Err(error) = dirs.append_startup_error(&message)
    {
        let _ = writeln!(io::stderr(), "Could not write startup log ({error})");
    }
    // A command sent to the bundled executable must never wait for a modal dialog.
    if !io::stderr().is_terminal()
        && !std::env::args_os()
            .skip(1)
            .any(|arg| arg.as_encoded_bytes().starts_with(b"--"))
        && let Ok(reason) = cstring(reason)
    {
        unsafe { ol_startup_alert(reason.as_ptr()) };
    }
}

pub struct Installation;
impl ApplicationIdentity for Installation {
    fn inspect(&self) -> BoxFuture<'_, Result<AppIdentity, PlatformError>> {
        Box::pin(async {
            let mut version = std::ptr::null_mut();
            let flags = unsafe { ol_identity(&mut version) };
            Ok(AppIdentity {
                identifier: if flags & 1 != 0 {
                    BUNDLE_ID.into()
                } else {
                    String::new()
                },
                version: take(version).unwrap_or_default(),
                packaged: flags & 1 != 0,
                signed: flags & 2 != 0,
                icon_available: flags & 4 != 0,
            })
        })
    }
}
fn login(change: i32) -> BoxFuture<'static, Result<RegistrationStatus, PlatformError>> {
    Box::pin(async move {
        if change >= 0 && isolated() {
            return Err(PlatformError::PermissionDenied);
        }
        let native = unsafe { ol_login(change) };
        let status = match native {
            0 | 4 => Ok(RegistrationStatus::Disabled),
            1 => Ok(RegistrationStatus::Enabled),
            2 => Ok(RegistrationStatus::ApprovalRequired),
            3 => Ok(RegistrationStatus::Unsupported),
            _ => Err(PlatformError::Unavailable),
        };
        if change < 0 {
            let state = match native {
                0 => "notRegistered",
                1 => "enabled",
                2 => "requiresApproval",
                3 => "unavailable bundle",
                4 => "notFound",
                _ => "unavailable",
            };
            eprintln!("OpenLess SMAppService.mainApp {state} ({status:?})");
        }
        status
    })
}
impl StartupRegistration for Installation {
    fn status(&self) -> BoxFuture<'_, Result<RegistrationStatus, PlatformError>> {
        login(-1)
    }
    fn set_enabled(&self, on: bool) -> BoxFuture<'_, Result<RegistrationStatus, PlatformError>> {
        login(on.into())
    }
}

/// Standard defaults domain. Migration and preference revision arbitration belong to storage.
pub struct Defaults(CString);
impl Defaults {
    pub fn application() -> Self {
        Self(CString::new(BUNDLE_ID).unwrap())
    }
    pub fn suite(domain: &str) -> Result<Self, PlatformError> {
        if !domain.starts_with("com.openless.") || domain.contains('/') {
            return Err(PlatformError::PermissionDenied);
        }
        Ok(Self(cstring(domain)?))
    }
    pub fn read(&self, key: &str) -> Result<Option<Vec<u8>>, PlatformError> {
        let mut len = 0;
        let data = unsafe {
            ol_defaults(
                self.0.as_ptr(),
                cstring(key)?.as_ptr(),
                std::ptr::null(),
                0,
                false,
                &mut len,
            )
        };
        if data.is_null() {
            return if len == 0 {
                Ok(None)
            } else {
                Err(PlatformError::Unavailable)
            };
        }
        unsafe {
            let bytes = std::slice::from_raw_parts(data, len).to_vec();
            free(data.cast());
            Ok(Some(bytes))
        }
    }
    pub fn write(&self, key: &str, value: Option<&[u8]>) -> Result<(), PlatformError> {
        let mut ok = 0;
        unsafe {
            ol_defaults(
                self.0.as_ptr(),
                cstring(key)?.as_ptr(),
                value.map_or(std::ptr::null(), |s| s.as_ptr()),
                value.map_or(0, <[u8]>::len),
                true,
                &mut ok,
            )
        };
        if ok == 1 {
            Ok(())
        } else {
            Err(PlatformError::Unavailable)
        }
    }
}

fn permission(
    which: Permission,
    request: bool,
) -> BoxFuture<'static, Result<PermissionStatus, PlatformError>> {
    Box::pin(async move {
        if request && isolated() {
            return Err(PlatformError::PermissionDenied);
        }
        let kind = match which {
            Permission::Microphone => 0,
            Permission::GlobalInput => 1,
            Permission::DocumentAccess => 2,
            Permission::SystemAudio => 3,
            Permission::Notifications => 4,
        };
        match unsafe { ol_permission(kind, request) } {
            0 => Ok(PermissionStatus::PromptRequired),
            1 => Ok(PermissionStatus::Granted),
            2 => Ok(PermissionStatus::Denied),
            3 => Ok(PermissionStatus::Restricted),
            _ => Err(PlatformError::Unavailable),
        }
    })
}
impl PermissionManager for Installation {
    fn status(&self, p: Permission) -> BoxFuture<'_, Result<PermissionStatus, PlatformError>> {
        permission(p, false)
    }
    fn request(&self, p: Permission) -> BoxFuture<'_, Result<PermissionStatus, PlatformError>> {
        permission(p, true)
    }
}

pub fn open_url(link: &str) -> Result<(), PlatformError> {
    if isolated() {
        return Err(PlatformError::PermissionDenied);
    }
    let url = url::Url::parse(link).map_err(|_| PlatformError::Unsupported)?;
    if !matches!(url.scheme(), "http" | "https") {
        return Err(PlatformError::Unsupported);
    }
    unsafe { ol_open(cstring(url.as_str())?.as_ptr(), false) }
        .then_some(())
        .ok_or(PlatformError::Unavailable)
}
pub fn reveal(path: &Path) -> Result<(), PlatformError> {
    let name = path
        .canonicalize()
        .map_err(|_| PlatformError::Unavailable)?;
    unsafe {
        ol_open(
            cstring(name.to_str().ok_or(PlatformError::Unsupported)?)?.as_ptr(),
            true,
        )
    }
    .then_some(())
    .ok_or(PlatformError::Unavailable)
}

/// An explicitly isolated profile has no authority to affect other applications.
pub fn isolated() -> bool {
    std::env::var_os("OPENLESS_PROFILE").is_some()
}

pub fn isolate() -> Result<(), PlatformError> {
    unsafe extern "C" {
        fn ol_isolate() -> bool;
    }
    if !isolated() || !unsafe { ol_isolate() } {
        return Err(PlatformError::PermissionDenied);
    }
    Ok(())
}
