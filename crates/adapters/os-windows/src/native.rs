use crate::{Directories, RunEntry};
use openless_dictation_contract::{Clipboard, ForegroundScene, HostError, TargetReceipt};
use openless_lifecycle_contract::*;
use openless_os_common::{
    Document, Editor, Input, Mutation, Shell, UiEffect, UiRequest, notification_text, physical_key,
    tray_intent, tray_status,
};
use openless_values::BoxFuture;
use std::{
    ffi::c_void,
    path::Path,
    ptr::null_mut,
    sync::{Arc, OnceLock},
};

unsafe extern "C" {
    fn ol_free(ptr: *mut c_void);
    fn ol_folder(roaming: bool) -> *mut u16;
    fn ol_identity(exe: *const u16) -> u32;
    fn ol_read_login(command: *mut u16, capacity: u32) -> i32;
    fn ol_write_login(command: *const u16) -> bool;
    fn ol_mic_denied(machine: bool, desktop: bool) -> bool;
    fn ol_open(value: *const u16, reveal: bool) -> bool;
    fn ol_dpi() -> bool;
    fn ol_scale(hwnd: isize) -> u32;
    fn ol_window(hwnd: isize, action: i32, floating: bool) -> bool;
    fn ol_tap(on: bool) -> bool;
    fn ol_tray(label: *const u16, notify: bool) -> bool;
    fn ol_capture(selected: *mut *mut u16) -> *mut c_void;
    fn ol_scene(focus: *mut c_void, terminal: *mut bool) -> *mut u16;
    fn ol_observed(focus: *mut c_void) -> *mut u16;
    fn ol_replace(focus: *mut c_void, text: *const u16, next: *mut *mut c_void) -> i32;
    fn ol_icon(focus: *mut c_void, len: *mut usize) -> *mut u8;
    fn ol_copy(text: *const u16) -> bool;
    fn ol_release(focus: *mut c_void);
    fn ol_continuation(focus: *mut c_void) -> *mut c_void;
}

fn take(data: *mut u16) -> Option<String> {
    if data.is_null() {
        return None;
    }
    // All returned strings are terminated, owned CoTaskMem allocations.
    unsafe {
        let mut n = 0;
        while *data.add(n) != 0 {
            n += 1;
        }
        let text = String::from_utf16(std::slice::from_raw_parts(data, n)).ok();
        ol_free(data.cast());
        text
    }
}
fn wide(value: &str) -> Vec<u16> {
    value.encode_utf16().chain([0]).collect()
}

impl Directories {
    pub fn current() -> Result<Self, PlatformError> {
        let local = take(unsafe { ol_folder(false) }).ok_or(PlatformError::Unavailable)?;
        let roaming = take(unsafe { ol_folder(true) }).ok_or(PlatformError::Unavailable)?;
        Ok(Self::under(Path::new(&local), Path::new(&roaming)))
    }
}
pub struct Installation;
fn executable() -> Result<String, PlatformError> {
    std::env::current_exe()
        .ok()
        .and_then(|exe| exe.to_str().map(String::from))
        .ok_or(PlatformError::Unavailable)
}
impl ApplicationIdentity for Installation {
    fn inspect(&self) -> BoxFuture<'_, Result<AppIdentity, PlatformError>> {
        Box::pin(async {
            let flags = unsafe { ol_identity(wide(&executable()?).as_ptr()) };
            Ok(AppIdentity {
                identifier: "com.openless.app".into(),
                version: env!("CARGO_PKG_VERSION").into(),
                packaged: flags & 4 != 0,
                signed: flags & 2 != 0,
                icon_available: flags & 1 != 0,
            })
        })
    }
}

fn startup(enable: Option<bool>) -> BoxFuture<'static, Result<RegistrationStatus, PlatformError>> {
    Box::pin(async move {
        let entry = RunEntry::new(&executable()?)?;
        let mut command = [0u16; 261];
        let stored = match unsafe { ol_read_login(command.as_mut_ptr(), command.len() as u32) } {
            0 => None,
            1 => {
                let length = command
                    .iter()
                    .position(|c| *c == 0)
                    .ok_or(PlatformError::Unavailable)?;
                Some(
                    String::from_utf16(&command[..length])
                        .map_err(|_| PlatformError::Unavailable)?,
                )
            }
            _ => return Err(PlatformError::PermissionDenied),
        };
        entry.startup(stored.as_deref(), enable, |new| unsafe {
            match new {
                Some(value) => ol_write_login(wide(value).as_ptr()),
                None => ol_write_login(std::ptr::null()),
            }
        })
    })
}
impl StartupRegistration for Installation {
    fn status(&self) -> BoxFuture<'_, Result<RegistrationStatus, PlatformError>> {
        startup(None)
    }
    fn set_enabled(&self, on: bool) -> BoxFuture<'_, Result<RegistrationStatus, PlatformError>> {
        startup(Some(on))
    }
}
impl PermissionManager for Installation {
    fn status(&self, p: Permission) -> BoxFuture<'_, Result<PermissionStatus, PlatformError>> {
        Box::pin(async move {
            Ok(if p == Permission::Microphone {
                crate::registry::microphone(|machine, desktop| unsafe {
                    ol_mic_denied(machine, desktop)
                })
            } else {
                PermissionStatus::NotRequired
            })
        })
    }
    fn request(&self, p: Permission) -> BoxFuture<'_, Result<PermissionStatus, PlatformError>> {
        Box::pin(async move {
            let status = PermissionManager::status(self, p).await?;
            if status == PermissionStatus::Denied {
                open("ms-settings:privacy-microphone", false)?;
            }
            Ok(status)
        })
    }
}
fn open(text: &str, reveal: bool) -> Result<(), PlatformError> {
    unsafe { ol_open(wide(text).as_ptr(), reveal) }
        .then_some(())
        .ok_or(PlatformError::Unavailable)
}
pub fn open_url(link: &str) -> Result<(), PlatformError> {
    let url = url::Url::parse(link).map_err(|_| PlatformError::Unsupported)?;
    if !matches!(url.scheme(), "https" | "http") {
        return Err(PlatformError::Unsupported);
    }
    open(url.as_str(), false)
}
pub fn reveal(path: &Path) -> Result<(), PlatformError> {
    open(
        path.canonicalize()
            .map_err(|_| PlatformError::Unavailable)?
            .to_str()
            .ok_or(PlatformError::Unsupported)?,
        true,
    )
}
pub fn enable_per_monitor_dpi() -> Result<(), PlatformError> {
    unsafe { ol_dpi() }
        .then_some(())
        .ok_or(PlatformError::Unavailable)
}
pub fn window_scale(hwnd: isize) -> Result<f32, PlatformError> {
    let dpi = unsafe { ol_scale(hwnd) };
    if dpi == 0 {
        return Err(PlatformError::Unavailable);
    }
    Ok(dpi as f32 / 96.)
}

pub fn input() -> &'static Input {
    static SOURCE: OnceLock<Input> = OnceLock::new();
    SOURCE.get_or_init(|| {
        Input::new(
            || {
                unsafe { ol_tap(true) }
                    .then_some(())
                    .ok_or(HostError::PermissionDenied)
            },
            || {
                unsafe { ol_tap(false) };
            },
        )
    })
}
#[unsafe(no_mangle)]
extern "C" fn ol_key(usage: u16, down: bool, modified: bool) -> bool {
    physical_key(usage).is_some_and(|key| input().dispatch_with_modifiers(key, down, modified))
}
pub fn shell() -> &'static Arc<Shell> {
    static SHELL: OnceLock<Arc<Shell>> = OnceLock::new();
    SHELL.get_or_init(|| Arc::new(Shell::new()))
}
#[unsafe(no_mangle)]
extern "C" fn ol_action(index: usize) {
    if let Some(intent) = tray_intent(index) {
        let _ = shell().trigger(intent);
    }
}
pub fn handle(request: UiRequest, hwnd: impl FnOnce(Window) -> Option<isize>) {
    let ok = match request.effect {
        UiEffect::Window(window, action) => hwnd(window).is_some_and(|id| unsafe {
            ol_window(
                id,
                match action {
                    WindowAction::Show => 0,
                    WindowAction::Hide => 1,
                    WindowAction::Focus => 2,
                },
                matches!(
                    window,
                    Window::Capsule | Window::StyleMenu | Window::SelectionPreview
                ),
            )
        }),
        UiEffect::Tray(state) => unsafe { ol_tray(wide(tray_status(state)).as_ptr(), false) },
        UiEffect::Notify(notification) => unsafe {
            ol_tray(wide(notification_text(notification)).as_ptr(), true)
        },
    };
    request.finish(ok.then_some(()).ok_or(PlatformError::Unavailable))
}
pub fn remove_tray() {
    unsafe { ol_tray(std::ptr::null(), false) };
}

/// Native snapshots are immutable values without COM apartment affinity.
pub struct Focus(*mut c_void);
unsafe impl Send for Focus {}
unsafe impl Sync for Focus {}
impl Drop for Focus {
    fn drop(&mut self) {
        unsafe { ol_release(self.0) }
    }
}
pub struct Win32;
impl Win32 {
    /// Top-down, premultiplied BGRA pixels at 32×32.
    pub fn icon(document: &Document<Self>, target: TargetReceipt) -> Result<Vec<u8>, HostError> {
        document.at_target(target, |_, focus| {
            let mut len = 0;
            let data = unsafe { ol_icon(focus.0, &mut len) };
            if data.is_null() {
                return Err(HostError::Unavailable);
            }
            unsafe {
                let pixels = std::slice::from_raw_parts(data, len).to_vec();
                ol_free(data.cast());
                Ok(pixels)
            }
        })
    }
}
impl Editor for Win32 {
    type Focus = Arc<Focus>;
    const CAN_CONTINUE: bool = true;
    fn continuation(&self, edit: &Self::Focus) -> Result<Self::Focus, HostError> {
        let next = unsafe { ol_continuation(edit.0) };
        if next.is_null() {
            return Err(HostError::StaleReceipt);
        }
        Ok(Arc::new(Focus(next)))
    }
    fn capture(&self) -> Result<(Self::Focus, String), HostError> {
        let mut text = null_mut();
        let focus = unsafe { ol_capture(&mut text) };
        if focus.is_null() {
            return Err(HostError::Unavailable);
        }
        Ok((
            Arc::new(Focus(focus)),
            take(text).ok_or(HostError::Unsupported)?,
        ))
    }
    fn context(&self, focus: &Self::Focus) -> Result<ForegroundScene, HostError> {
        let mut terminal = false;
        let application =
            take(unsafe { ol_scene(focus.0, &mut terminal) }).ok_or(HostError::StaleReceipt)?;
        Ok(ForegroundScene {
            application,
            browser_domain: None,
            terminal,
        })
    }
    fn replace(&self, focus: &Self::Focus, text: &str) -> Result<Mutation<Self::Focus>, HostError> {
        if text.contains('\0') {
            return Ok(Mutation::Rejected);
        }
        let mut handle = null_mut();
        Ok(
            match unsafe { ol_replace(focus.0, wide(text).as_ptr(), &mut handle) } {
                1 if !handle.is_null() => Mutation::Confirmed(Arc::new(Focus(handle))),
                0 => Mutation::Changed,
                -1 => Mutation::Rejected,
                _ => Mutation::Uncertain,
            },
        )
    }
    fn observed(&self, focus: &Self::Focus) -> Result<String, HostError> {
        take(unsafe { ol_observed(focus.0) }).ok_or(HostError::StaleReceipt)
    }
}
impl Clipboard for Win32 {
    fn copy(&self, text: String) -> BoxFuture<'_, Result<(), HostError>> {
        Box::pin(async move {
            if text.contains('\0') {
                return Err(HostError::Unsupported);
            }
            unsafe { ol_copy(wide(&text).as_ptr()) }
                .then_some(())
                .ok_or(HostError::Unavailable)
        })
    }
}
