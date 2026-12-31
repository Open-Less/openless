//! Desktop host native sink for external URLs, settings panes, and Finder/Explorer reveal.
//! Actions handled here never round-trip into the UI inbox (`HostMessage`), so
//! `core.request_host_action(...)` from UI or Core terminates natively without loops.
use openless_core::{BackendError, BackendErrorCode, HostAction, SettingsPane};
use std::path::Path;
use std::sync::Arc;
#[cfg(target_os = "macos")]
use std::sync::{Mutex, Once, OnceLock, Weak};

/// Actions that terminate natively in the host (never queued into UI `HostMessage`).
/// Keeping them out of the inbox is what prevents Core -> UI -> Core loops.
pub(crate) fn is_native_host_action(action: &HostAction) -> bool {
    matches!(
        action,
        HostAction::OpenExternalUrl(_) | HostAction::OpenSystemSettings(_) | HostAction::RevealPath(_)
    )
}

fn backend_platform_error(message: impl Into<String>) -> BackendError {
    BackendError::new(BackendErrorCode::Platform, message.into())
}

fn invalid_input(message: impl Into<String>) -> BackendError {
    BackendError::new(BackendErrorCode::InvalidArgument, message.into())
}

pub(crate) fn execute_host_action(
    action: &HostAction,
    backend: Option<&Arc<openless_core::OpenLessBackend>>,
) -> Result<(), BackendError> {
    match action {
        HostAction::OpenExternalUrl(url) => open_url(url),
        HostAction::OpenSystemSettings(pane) => open_settings_pane(*pane, backend),
        HostAction::RevealPath(path) => reveal_path(path),
        _ => Err(BackendError::new(
            BackendErrorCode::Unsupported,
            "action is not a native open/reveal action",
        )),
    }
}

pub(crate) fn open_url(url: &str) -> Result<(), BackendError> {
    openless_core::validate_external_url(url).map_err(invalid_input)?;
    #[cfg(target_os = "macos")]
    {
        if openless_macos::workspace::open_url(url) {
            Ok(())
        } else {
            Err(backend_platform_error("NSWorkspace could not open URL"))
        }
    }
    #[cfg(windows)]
    {
        shell_execute_open(url)
    }
}

pub(crate) fn open_settings_pane(
    pane: SettingsPane,
    backend: Option<&Arc<openless_core::OpenLessBackend>>,
) -> Result<(), BackendError> {
    #[cfg(target_os = "macos")]
    {
        let scopes_available = openless_macos::permissions::has_scoped_access_settings();
        let opened = if pane == SettingsPane::LoginItems {
            crate::startup::open_login_items_settings()
                .is_ok()
                || openless_macos::workspace::open_settings_pane_url(pane, scopes_available)
        } else {
            openless_macos::workspace::open_settings_pane_url(pane, scopes_available)
        };
        if !opened {
            return Err(backend_platform_error("could not open system settings pane"));
        }
        // Shared external frosted guide for Mac permissions that require manual
        // settings toggling. Triggered natively here, never from UI `permission_guide`.
        let guide_kind = match pane {
            SettingsPane::Accessibility if !openless_macos::permissions::accessibility_allows(None) => {
                Some(if scopes_available { 1 } else { 0 })
            }
            SettingsPane::InputMonitoring
                if openless_macos::permissions::input_monitoring()
                    != openless_core::PermissionState::Granted =>
            {
                Some(2)
            }
            SettingsPane::Microphone
                if openless_macos::permissions::check_microphone()
                    != openless_core::PermissionState::Granted =>
            {
                Some(3)
            }
            _ => None,
        };
        if let Some(kind) = guide_kind {
            if let Some(backend) = backend {
                remember_guide_backend(backend);
            }
            install_guide_callback_once();
            unsafe { openless_show_permission_guide_for_kind(kind) };
        }
        Ok(())
    }
    #[cfg(windows)]
    {
        let _ = backend;
        if pane == SettingsPane::LoginItems {
            return crate::startup::open_login_items_settings()
                .map_err(|error| backend_platform_error(error.to_string()));
        }
        let uri = match pane {
            SettingsPane::Microphone => "ms-settings:privacy-microphone",
            SettingsPane::Accessibility => "ms-settings:easeofaccess",
            SettingsPane::InputMonitoring | SettingsPane::Speech | SettingsPane::Shortcuts | SettingsPane::Privacy => {
                "ms-settings:easeofaccess"
            }
            SettingsPane::LoginItems => "ms-settings:startupapps",
        };
        open_ms_settings_uri(uri)
    }
}

pub(crate) fn reveal_path(path: &Path) -> Result<(), BackendError> {
    if !path.is_absolute() {
        return Err(invalid_input("reveal path must be absolute"));
    }
    #[cfg(target_os = "macos")]
    {
        if openless_macos::workspace::reveal_path(path) {
            Ok(())
        } else {
            Err(backend_platform_error("NSWorkspace could not reveal path"))
        }
    }
    #[cfg(windows)]
    {
        reveal_windows(path)
    }
}

#[cfg(target_os = "macos")]
static GUIDE_BACKEND: OnceLock<Mutex<Option<Weak<openless_core::OpenLessBackend>>>> = OnceLock::new();

#[cfg(target_os = "macos")]
fn remember_guide_backend(backend: &Arc<openless_core::OpenLessBackend>) {
    let cell = GUIDE_BACKEND.get_or_init(|| Mutex::new(None));
    if let Ok(mut guard) = cell.lock() {
        *guard = Some(Arc::downgrade(backend));
    }
}

#[cfg(target_os = "macos")]
unsafe extern "C" fn on_permission_guide_granted() {
    let weak = GUIDE_BACKEND
        .get()
        .and_then(|cell| cell.lock().ok().and_then(|guard| guard.clone()));
    if let Some(core) = weak.and_then(|w| w.upgrade()) {
        // Run checks off the UI/timer callback thread and publish the standard event.
        std::thread::spawn(move || {
            let snapshot = openless_core::PermissionSnapshot {
                microphone: openless_macos::permissions::check_microphone(),
                accessibility: openless_macos::permissions::check_accessibility(),
            };
            core.event_publisher().publish(
                None,
                openless_core::BackendEventKind::PermissionChanged(snapshot),
            );
        });
    }
}

#[cfg(target_os = "macos")]
fn install_guide_callback_once() {
    static INSTALL: Once = Once::new();
    INSTALL.call_once(|| {
        unsafe {
            openless_set_permission_guide_granted_callback(Some(on_permission_guide_granted));
            openless_set_permission_guide_check_callback(Some(permission_guide_is_granted));
        }
        // permissions.rs stores only a Rust fn pointer and never links the host
        // panel symbols itself; the host (this crate) owns the panel linkage.
        openless_macos::permissions::install_auto_guide_hook(show_auto_ax_guide);
    });
}

/// Installed during startup after the backend exists so both manual and
/// auto-reset permission prompts share the same check/granted/backend wiring.
#[cfg(target_os = "macos")]
pub(crate) fn install_permission_guides_early(backend: &Arc<openless_core::OpenLessBackend>) {
    remember_guide_backend(backend);
    install_guide_callback_once();
}

#[cfg(target_os = "macos")]
fn show_auto_ax_guide() {
    let kind = if openless_macos::permissions::has_scoped_access_settings() {
        1
    } else {
        0
    };
    unsafe { openless_show_permission_guide_for_kind(kind) };
}

/// Shared source-of-truth permission query used by the external frosted guide's
/// timer, matching Rust permission snapshots (all non-blocking checks).
#[cfg(target_os = "macos")]
unsafe extern "C" fn permission_guide_is_granted(kind: i32) -> i32 {
    use openless_core::PermissionState;
    let granted = match kind {
        0 => openless_macos::permissions::check_accessibility() == PermissionState::Granted,
        1 => matches!(
            openless_macos::permissions::check_accessibility(),
            PermissionState::Granted | PermissionState::Restricted
        ),
        2 => openless_macos::permissions::input_monitoring() == PermissionState::Granted,
        3 => openless_macos::permissions::check_microphone() == PermissionState::Granted,
        _ => false,
    };
    i32::from(granted)
}

#[cfg(target_os = "macos")]
unsafe extern "C" {
    fn openless_show_permission_guide_for_kind(kind: i32);
    fn openless_set_permission_guide_granted_callback(cb: Option<unsafe extern "C" fn()>);
    fn openless_set_permission_guide_check_callback(cb: Option<unsafe extern "C" fn(i32) -> i32>);
}

#[cfg(windows)]
fn wide_nul(text: &str) -> Vec<u16> {
    text.encode_utf16().chain(std::iter::once(0)).collect()
}

#[cfg(windows)]
pub(crate) fn open_ms_settings_uri(uri: &str) -> Result<(), BackendError> {
    shell_execute_open(uri)
}

#[cfg(windows)]
fn shell_execute_open(target: &str) -> Result<(), BackendError> {
    use windows::core::{w, PCWSTR};
    use windows::Win32::Foundation::HWND;
    use windows::Win32::UI::Shell::ShellExecuteW;
    use windows::Win32::UI::WindowsAndMessaging::SW_SHOWNORMAL;
    let wide = wide_nul(target);
    let result = unsafe {
        ShellExecuteW(
            HWND::default(),
            w!("open"),
            PCWSTR(wide.as_ptr()),
            PCWSTR::null(),
            PCWSTR::null(),
            SW_SHOWNORMAL,
        )
    };
    if (result.0 as usize) > 32 {
        Ok(())
    } else {
        Err(backend_platform_error(format!("ShellExecuteW failed for {target}")))
    }
}

#[cfg(windows)]
fn reveal_windows(path: &Path) -> Result<(), BackendError> {
    use windows::core::PCWSTR;
    use windows::Win32::System::Com::{
        CoInitializeEx, CoTaskMemFree, CoUninitialize, IBindCtx, COINIT_APARTMENTTHREADED,
    };
    use windows::Win32::UI::Shell::Common::ITEMIDLIST;
    use windows::Win32::UI::Shell::{
        ILFindChild, SHOpenFolderAndSelectItems, SHParseDisplayName,
    };
    let target_str = path.to_string_lossy().replace('/', "\\");
    let parent = path.parent().unwrap_or(path);
    let parent_str = parent.to_string_lossy().replace('/', "\\");
    let target_wide = wide_nul(&target_str);
    let parent_wide = wide_nul(&parent_str);

    unsafe {
        let initialized = CoInitializeEx(None, COINIT_APARTMENTTHREADED);
        let owns_apartment = initialized.is_ok();
        let result = (|| {
            let mut parent_pidl: *mut ITEMIDLIST = std::ptr::null_mut();
            let mut child_pidl: *mut ITEMIDLIST = std::ptr::null_mut();
            let bind_ctx: Option<&IBindCtx> = None;
            SHParseDisplayName(
                PCWSTR(parent_wide.as_ptr()),
                bind_ctx,
                &mut parent_pidl,
                0,
                None,
            )
            .map_err(|e| backend_platform_error(format!("SHParseDisplayName parent: {e}")))?;
            let child_result = SHParseDisplayName(
                PCWSTR(target_wide.as_ptr()),
                bind_ctx,
                &mut child_pidl,
                0,
                None,
            );
            if let Err(e) = child_result {
                if !parent_pidl.is_null() {
                    CoTaskMemFree(Some(parent_pidl as *const core::ffi::c_void));
                }
                return Err(backend_platform_error(format!("SHParseDisplayName item: {e}")));
            }
            let rel = if !parent_pidl.is_null() && !child_pidl.is_null() {
                ILFindChild(parent_pidl, child_pidl) as *const ITEMIDLIST
            } else {
                std::ptr::null()
            };
            let outcome = if !parent_pidl.is_null() && !rel.is_null() {
                let slice = [rel];
                SHOpenFolderAndSelectItems(parent_pidl, Some(&slice[..]), 0)
                    .map_err(|e| backend_platform_error(format!("SHOpenFolderAndSelectItems: {e}")))
            } else {
                Err(backend_platform_error("could not resolve shell PIDLs for reveal"))
            };
            if !parent_pidl.is_null() {
                CoTaskMemFree(Some(parent_pidl as *const core::ffi::c_void));
            }
            if !child_pidl.is_null() {
                CoTaskMemFree(Some(child_pidl as *const core::ffi::c_void));
            }
            outcome
        })();
        if owns_apartment {
            CoUninitialize();
        }
        result
    }
}


#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn external_url_settings_and_reveal_actions_never_enter_inbox() {
        assert!(is_native_host_action(&HostAction::OpenExternalUrl("https://example.com".into())));
        assert!(is_native_host_action(&HostAction::OpenSystemSettings(SettingsPane::Microphone)));
        assert!(is_native_host_action(&HostAction::RevealPath("/tmp/file.wav".into())));
        for inbox_only in [
            HostAction::ShowMain,
            HostAction::FocusMain,
            HostAction::RequestRestart,
            HostAction::Notify("x".into()),
        ] {
            assert!(!is_native_host_action(&inbox_only));
        }
    }
}
