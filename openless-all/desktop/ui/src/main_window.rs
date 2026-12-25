use gpui::Window;
use openless_core::shared_types::ThemeMode;
#[cfg(any(target_os = "macos", windows))]
use raw_window_handle::{HasWindowHandle, RawWindowHandle};

#[cfg(target_os = "macos")]
unsafe extern "C" {
    fn ol_set_dock_visible(visible: bool);
    fn ol_register_dock_window(view: *mut std::ffi::c_void);
    fn ol_present_main_window(view: *mut std::ffi::c_void);
    fn ol_set_app_appearance(mode: i8);
}

#[cfg(target_os = "macos")]
fn ns_view(w: &Window) -> Option<*mut std::ffi::c_void> {
    let RawWindowHandle::AppKit(view) = HasWindowHandle::window_handle(w).ok()?.as_raw() else {
        return None;
    };
    Some(view.ns_view.as_ptr())
}

pub(super) fn set_dock_visible(visible: bool) {
    #[cfg(target_os = "macos")]
    unsafe {
        ol_set_dock_visible(visible);
    }
    #[cfg(not(target_os = "macos"))]
    let _ = visible;
}

pub(super) fn register(w: &Window) {
    #[cfg(target_os = "macos")]
    if let Some(view) = ns_view(w) {
        unsafe {
            ol_register_dock_window(view);
        }
    }
    #[cfg(not(target_os = "macos"))]
    let _ = w;
}

pub(super) fn present(w: &Window) {
    #[cfg(target_os = "macos")]
    if let Some(view) = ns_view(w) {
        unsafe {
            ol_present_main_window(view);
        }
    }
    #[cfg(not(target_os = "macos"))]
    w.activate_window();
}

pub(crate) fn set_app_appearance(mode: ThemeMode) {
    #[cfg(target_os = "macos")]
    {
        let code = match mode {
            ThemeMode::System => 0,
            ThemeMode::Light => 1,
            ThemeMode::Dark => 2,
        };
        unsafe {
            ol_set_app_appearance(code);
        }
    }
    #[cfg(not(target_os = "macos"))]
    let _ = mode;
}

#[cfg(target_os = "macos")]
pub(super) fn visible(_: &Window, _: bool) {}

#[cfg(windows)]
pub(super) fn visible(w: &Window, show: bool) {
    use windows::Win32::{
        Foundation::HWND,
        UI::WindowsAndMessaging::{IsIconic, SW_HIDE, SW_RESTORE, SW_SHOW, ShowWindowAsync},
    };
    if let Ok(handle) = HasWindowHandle::window_handle(w)
        && let RawWindowHandle::Win32(native) = handle.as_raw()
    {
        let hwnd = HWND(native.hwnd.get() as *mut _);
        unsafe {
            let mode = if !show {
                SW_HIDE
            } else if IsIconic(hwnd).as_bool() {
                SW_RESTORE
            } else {
                SW_SHOW
            };
            let _ = ShowWindowAsync(hwnd, mode);
        }
    }
}

#[cfg(target_os = "linux")]
pub(super) fn visible(w: &mut Window, show: bool) {
    // GPUI on Linux has no unmap/hide primitive: Wayland surfaces are mapped
    // on creation and X11 MapWindow/UnmapWindow is not exposed on Window.
    // The previous implementation called minimize_window() here, so every
    // "hide" (tray close interception, silent start) silently became a
    // minimize-to-taskbar. Closing/hiding must destroy the window instead;
    // callers recreate it on demand via open_main/activate_main. Showing is
    // a no-op because a live Linux window is already mapped by GPUI.
    if !show {
        w.remove_window();
    }
}

/// Whether Linux has no live-window hide primitive, so "hidden" windows are
/// actually destroyed and must be recreated rather than re-shown.
#[cfg(target_os = "linux")]
pub(super) const DESTROYS_WINDOW_TO_HIDE: bool = true;

#[cfg(not(target_os = "linux"))]
pub(super) const DESTROYS_WINDOW_TO_HIDE: bool = false;

#[cfg(windows)]
pub(super) fn fit_work_area(mut bounds: gpui::Bounds<gpui::Pixels>) -> gpui::Bounds<gpui::Pixels> {
    use gpui::px;
    use windows::Win32::{
        Foundation::RECT,
        UI::{
            HiDpi::GetDpiForSystem,
            WindowsAndMessaging::{
                SPI_GETWORKAREA, SYSTEM_PARAMETERS_INFO_UPDATE_FLAGS, SystemParametersInfoW,
            },
        },
    };
    let mut work = RECT::default();
    let result = unsafe {
        SystemParametersInfoW(
            SPI_GETWORKAREA,
            0,
            Some((&mut work as *mut RECT).cast()),
            SYSTEM_PARAMETERS_INFO_UPDATE_FLAGS(0),
        )
    };
    if result.is_err() {
        return bounds;
    }
    let scale = (unsafe { GetDpiForSystem() } as f32 / 96.).max(1.);
    let width = (work.right - work.left) as f32 / scale;
    let height = (work.bottom - work.top) as f32 / scale;
    bounds.size.width = bounds.size.width.min(px((width - 32.).max(400.)));
    bounds.size.height = bounds.size.height.min(px((height - 62.).max(320.)));
    bounds.origin.x = px(work.left as f32 / scale) + ((px(width) - bounds.size.width) / 2.);
    bounds.origin.y = px(work.top as f32 / scale) + ((px(height) - bounds.size.height) / 2.);
    bounds
}
