#![cfg(windows)]

use super::geometry::{
    OverlayAnchor, PhysicalRect, fit_outer_window_physical, place_popup_physical, scale_input_rects,
};
use gpui::{
    AnyWindowHandle, App, Bounds, DisplayId, Pixels, PlatformDisplay, Size, Window, WindowBounds,
};
use openless_core::shared_types::ThemeMode;
use raw_window_handle::{HasWindowHandle, RawWindowHandle};
use std::{collections::HashMap, time::Instant};
use windows::Win32::{
    Foundation::{BOOL, HWND, LPARAM, LRESULT, POINT, RECT, WPARAM},
    Graphics::Dwm::{
        DWMWA_BORDER_COLOR, DWMWA_COLOR_NONE, DWMWA_WINDOW_CORNER_PREFERENCE, DWMWCP_DONOTROUND,
        DwmSetWindowAttribute,
    },
    Graphics::Gdi::{
        EnumDisplayMonitors, GetMonitorInfoW, HDC, HMONITOR, MONITOR_DEFAULTTONEAREST,
        MONITOR_DEFAULTTOPRIMARY, MONITORINFO, MonitorFromPoint, MonitorFromWindow,
    },
    UI::{
        HiDpi::{GetDpiForMonitor, GetDpiForWindow, MDT_EFFECTIVE_DPI},
        Input::KeyboardAndMouse::{SetActiveWindow, SetFocus},
        Shell::{DefSubclassProc, RemoveWindowSubclass, SetWindowSubclass},
        WindowsAndMessaging::*,
    },
};

mod hit_test;

#[link(name = "advapi32")]
unsafe extern "system" {
    fn RegGetValueW(
        hkey: isize,
        lp_sub_key: *const u16,
        lp_value: *const u16,
        dw_flags: u32,
        pdw_type: *mut u32,
        pv_data: *mut std::ffi::c_void,
        pcb_data: *mut u32,
    ) -> i32;
}

const HKEY_CURRENT_USER: isize = 0x8000_0001u32 as i32 as isize;
const RRF_RT_REG_DWORD: u32 = 0x0000_0010;

fn hwnd(w: &Window) -> Option<HWND> {
    let RawWindowHandle::Win32(raw) = HasWindowHandle::window_handle(w).ok()?.as_raw() else {
        return None;
    };
    Some(HWND(raw.hwnd.get() as *mut _))
}

fn monitors() -> Vec<HMONITOR> {
    unsafe extern "system" fn found(m: HMONITOR, _: HDC, _: *mut RECT, data: LPARAM) -> BOOL {
        unsafe { (*(data.0 as *mut Vec<HMONITOR>)).push(m) };
        BOOL(1)
    }
    let mut monitors = Vec::new();
    unsafe {
        let _ = EnumDisplayMonitors(
            HDC::default(),
            None,
            Some(found),
            LPARAM(std::ptr::from_mut(&mut monitors) as isize),
        );
    }
    monitors
}

fn monitor_work(monitor: HMONITOR) -> Option<PhysicalRect> {
    if monitor.is_invalid() {
        return None;
    }
    let mut info = MONITORINFO {
        cbSize: std::mem::size_of::<MONITORINFO>() as u32,
        ..Default::default()
    };
    if !unsafe { GetMonitorInfoW(monitor, &mut info) }.as_bool() {
        return None;
    }
    let r = info.rcWork;
    Some(PhysicalRect {
        left: r.left,
        top: r.top,
        right: r.right,
        bottom: r.bottom,
    })
}

fn monitor_work_and_scale(monitor: HMONITOR) -> Option<(PhysicalRect, f32)> {
    let work = monitor_work(monitor)?;
    let mut x_dpi = 96;
    let mut y_dpi = 96;
    let _ = unsafe { GetDpiForMonitor(monitor, MDT_EFFECTIVE_DPI, &mut x_dpi, &mut y_dpi) };
    Some((work, x_dpi.max(96) as f32 / 96.0))
}

fn monitor_for_display_id(id: DisplayId, fallback_hwnd: Option<HWND>) -> HMONITOR {
    monitors()
        .get(u32::from(id) as usize)
        .copied()
        .unwrap_or_else(|| unsafe {
            if let Some(hwnd) = fallback_hwnd {
                MonitorFromWindow(hwnd, MONITOR_DEFAULTTONEAREST)
            } else {
                MonitorFromPoint(POINT::default(), MONITOR_DEFAULTTOPRIMARY)
            }
        })
}

pub(super) fn set_dock_visible(_visible: bool) {}

pub(super) fn register_main_window(w: &Window, _cx: &App) {
    if let Some(handle) = hwnd(w)
        && !unsafe { SetWindowSubclass(handle, Some(main_size_proc), 1, 0) }.as_bool()
    {
        log::warn!("Could not attach the main window size handler");
    }
}

fn main_monitor(handle: HWND) -> Option<(PhysicalRect, f32)> {
    let monitor = unsafe { MonitorFromWindow(handle, MONITOR_DEFAULTTONEAREST) };
    let work = monitor_work(monitor)?;
    let dpi = unsafe { GetDpiForWindow(handle) };
    (dpi > 0).then_some((work, dpi as f32 / 96.))
}

pub(super) fn main_work_area(w: &Window, _cx: &App) -> Option<Bounds<Pixels>> {
    let (work, scale) = main_monitor(hwnd(w)?)?;
    Some(work.to_logical(scale))
}

unsafe extern "system" fn main_size_proc(
    handle: HWND,
    message: u32,
    wparam: WPARAM,
    lparam: LPARAM,
    id: usize,
    _: usize,
) -> LRESULT {
    if message == WM_NCDESTROY {
        unsafe {
            let _ = RemoveWindowSubclass(handle, Some(main_size_proc), id);
        }
    }
    // Let GPUI supply the maximize bounds and other tracking limits first.
    let result = unsafe { DefSubclassProc(handle, message, wparam, lparam) };
    if message == WM_GETMINMAXINFO
        && lparam.0 != 0
        && let Some((work, scale)) = main_monitor(handle)
    {
        let (x, y) = super::minimum_track_size(work, scale, frame_size(handle));
        // WM_GETMINMAXINFO owns this writable structure for the call.
        unsafe {
            (*(lparam.0 as *mut MINMAXINFO)).ptMinTrackSize = POINT { x, y };
        }
        return LRESULT(0);
    }
    result
}

fn frame_size(hwnd: HWND) -> (i32, i32) {
    let mut win_rect = RECT::default();
    let mut cli_rect = RECT::default();
    unsafe {
        if GetWindowRect(hwnd, &mut win_rect).is_ok() && GetClientRect(hwnd, &mut cli_rect).is_ok()
        {
            (
                ((win_rect.right - win_rect.left) - (cli_rect.right - cli_rect.left)).max(0),
                ((win_rect.bottom - win_rect.top) - (cli_rect.bottom - cli_rect.top)).max(0),
            )
        } else {
            (0, 0)
        }
    }
}

pub(super) fn client_limit(w: &Window, available: Size<Pixels>) -> Size<Pixels> {
    let Some(handle) = hwnd(w) else {
        return available;
    };
    let (width, height) = frame_size(handle);
    let scale = w.scale_factor();
    gpui::size(
        (available.width - gpui::px(width as f32 / scale)).max(gpui::px(1.)),
        (available.height - gpui::px(height as f32 / scale)).max(gpui::px(1.)),
    )
}

pub(super) fn set_app_appearance(_mode: ThemeMode) {}

#[derive(Default)]
struct PendingPresentations(HashMap<AnyWindowHandle, Presentation>);
impl gpui::Global for PendingPresentations {}

struct Presentation {
    visible: bool,
    placement: Option<(Option<DisplayId>, WindowBounds)>,
}

impl Presentation {
    fn merge(&mut self, next: Self) {
        // Adopting a startup window can request focus again before the first
        // presentation runs. Keep its restore bounds through that transition.
        self.visible = next.visible;
        if next.placement.is_some() {
            self.placement = next.placement;
        }
    }

    fn apply(self, raw: HWND) {
        if unsafe { !IsWindow(raw).as_bool() } {
            return;
        }
        if let Some((display, bounds)) = self.placement {
            apply_framed_window_bounds(raw, display, bounds.get_bounds());
            if unsafe { !IsWindow(raw).as_bool() } {
                return;
            }
        }
        if self.visible {
            let maximized = matches!(self.placement, Some((_, WindowBounds::Maximized(_))));
            present_hwnd_without_synthetic_input(raw, maximized);
        } else {
            unsafe {
                let _ = ShowWindow(raw, SW_HIDE);
            }
        }
    }
}

fn schedule_presentation(w: &Window, cx: &mut App, next: Presentation) {
    let handle = w.window_handle();
    let pending = &mut cx.default_global::<PendingPresentations>().0;
    if let Some(previous) = pending.get_mut(&handle) {
        previous.merge(next);
        return;
    }
    pending.insert(handle, next);
    // ShowWindow and SetWindowPos can synchronously enter GPUI again. Release
    // all App/Window borrows before calling Win32, and resolve the live handle
    // only when the queued operation runs.
    cx.spawn(async move |cx| {
        let Ok(Some(request)) =
            cx.update(|cx| cx.global_mut::<PendingPresentations>().0.remove(&handle))
        else {
            return;
        };
        if let Ok(Some(raw)) = handle.update(cx, |_, w, _| hwnd(w)) {
            request.apply(raw);
        }
    })
    .detach();
}

pub(crate) fn present_main_window(w: &Window, bounds: Option<WindowBounds>, cx: &mut App) {
    let placement = bounds.map(|bounds| (None, bounds));
    schedule_presentation(
        w,
        cx,
        Presentation {
            visible: true,
            placement,
        },
    );
}

pub(crate) fn hide_main_window(w: &Window, cx: &mut App) {
    schedule_presentation(
        w,
        cx,
        Presentation {
            visible: false,
            placement: None,
        },
    );
}

pub(super) fn present_tool_window(
    w: &Window,
    display_id: Option<DisplayId>,
    initial_bounds: Bounds<Pixels>,
    cx: &mut App,
) {
    let placement = Some((display_id, WindowBounds::Windowed(initial_bounds)));
    schedule_presentation(
        w,
        cx,
        Presentation {
            visible: true,
            placement,
        },
    );
}

fn apply_framed_window_bounds(
    hwnd: HWND,
    display_id: Option<DisplayId>,
    logical_bounds: Bounds<Pixels>,
) {
    let monitor = if let Some(id) = display_id {
        monitor_for_display_id(id, Some(hwnd))
    } else {
        let center = logical_bounds.center();
        let current_dpi = unsafe { GetDpiForWindow(hwnd) }.max(96) as f32 / 96.0;
        let probe = POINT {
            x: (f32::from(center.x) * current_dpi).round() as i32,
            y: (f32::from(center.y) * current_dpi).round() as i32,
        };
        unsafe {
            let m = MonitorFromPoint(probe, MONITOR_DEFAULTTONEAREST);
            if m.is_invalid() {
                MonitorFromWindow(hwnd, MONITOR_DEFAULTTOPRIMARY)
            } else {
                m
            }
        }
    };
    let Some((work, scale)) = monitor_work_and_scale(monitor) else {
        return;
    };
    let (frame_w, frame_h) = frame_size(hwnd);
    let target = fit_outer_window_physical(logical_bounds, work, scale, frame_w, frame_h);
    unsafe {
        let _ = SetWindowPos(
            hwnd,
            HWND::default(),
            target.left,
            target.top,
            target.width(),
            target.height(),
            SWP_NOZORDER | SWP_NOACTIVATE | SWP_FRAMECHANGED,
        );
    }
}

fn present_hwnd_without_synthetic_input(hwnd: HWND, maximized: bool) {
    unsafe {
        let cmd = if maximized {
            SW_SHOWMAXIMIZED
        } else if IsIconic(hwnd).as_bool() {
            SW_RESTORE
        } else {
            SW_SHOW
        };
        let _ = ShowWindow(hwnd, cmd);
        let _ = BringWindowToTop(hwnd);
        if !SetForegroundWindow(hwnd).as_bool() {
            // Raise cleanly through Z-order without injecting Alt/VK_MENU keyboard events.
            let _ = SetWindowPos(
                hwnd,
                HWND_TOPMOST,
                0,
                0,
                0,
                0,
                SWP_NOMOVE | SWP_NOSIZE | SWP_NOACTIVATE,
            );
            let _ = SetWindowPos(hwnd, HWND_NOTOPMOST, 0, 0, 0, 0, SWP_NOMOVE | SWP_NOSIZE);
            let _ = SetForegroundWindow(hwnd);
        }
        let _ = SetActiveWindow(hwnd);
        let _ = SetFocus(hwnd);
    }
}

pub(super) fn display_index(foreground: bool, cx: &App) -> Option<usize> {
    let selected = unsafe {
        let front = GetForegroundWindow();
        if foreground && !front.is_invalid() {
            MonitorFromWindow(front, MONITOR_DEFAULTTONEAREST)
        } else {
            let mut point = POINT::default();
            GetCursorPos(&mut point).ok()?;
            MonitorFromPoint(point, MONITOR_DEFAULTTONEAREST)
        }
    };
    let index = monitors().iter().position(|m| *m == selected)?;
    cx.displays()
        .iter()
        .position(|d| u32::from(d.id()) as usize == index)
}

pub(super) fn work_area(display: &dyn PlatformDisplay) -> Bounds<Pixels> {
    let monitor = monitor_for_display_id(display.id(), None);
    if let Some((work, scale)) = monitor_work_and_scale(monitor) {
        return work.to_logical(scale);
    }
    display.bounds()
}

pub(super) fn system_reduced_motion() -> bool {
    let mut animate = BOOL(1);
    unsafe {
        SystemParametersInfoW(
            SPI_GETCLIENTAREAANIMATION,
            0,
            Some(std::ptr::from_mut(&mut animate).cast()),
            SYSTEM_PARAMETERS_INFO_UPDATE_FLAGS(0),
        )
        .is_ok()
            && !animate.as_bool()
    }
}

/// Reads Windows Accessibility "Text size" (`TextScaleFactor`, 100..225%) with a short cache
/// so capsule layout adapts without polling the registry on every animation frame.
pub(super) fn system_text_scale() -> f32 {
    thread_local! {
        static CACHE: std::cell::Cell<Option<(Instant, f32)>> = const { std::cell::Cell::new(None) };
    }
    CACHE.with(|cache| {
        if let Some((when, value)) = cache.get()
            && when.elapsed().as_millis() < 500
        {
            return value;
        }
        let value = query_windows_text_scale().unwrap_or(1.0);
        cache.set(Some((Instant::now(), value)));
        value
    })
}

fn query_windows_text_scale() -> Option<f32> {
    const SUBKEY: &[u16] = &[
        b'S' as u16, b'o' as u16, b'f' as u16, b't' as u16, b'w' as u16, b'a' as u16,
        b'r' as u16, b'e' as u16, b'\\' as u16, b'M' as u16, b'i' as u16, b'c' as u16,
        b'r' as u16, b'o' as u16, b's' as u16, b'o' as u16, b'f' as u16, b't' as u16,
        b'\\' as u16, b'A' as u16, b'c' as u16, b'c' as u16, b'e' as u16, b's' as u16,
        b's' as u16, b'i' as u16, b'b' as u16, b'i' as u16, b'l' as u16, b'i' as u16,
        b't' as u16, b'y' as u16, 0,
    ];
    const VALUE: &[u16] = &[
        b'T' as u16, b'e' as u16, b'x' as u16, b't' as u16, b'S' as u16, b'c' as u16,
        b'a' as u16, b'l' as u16, b'e' as u16, b'F' as u16, b'a' as u16, b'c' as u16,
        b't' as u16, b'o' as u16, b'r' as u16, 0,
    ];
    let mut data: u32 = 0;
    let mut size: u32 = std::mem::size_of::<u32>() as u32;
    let status = unsafe {
        RegGetValueW(
            HKEY_CURRENT_USER,
            SUBKEY.as_ptr(),
            VALUE.as_ptr(),
            RRF_RT_REG_DWORD,
            std::ptr::null_mut(),
            std::ptr::from_mut(&mut data).cast(),
            &mut size,
        )
    };
    if status == 0 && size == std::mem::size_of::<u32>() as u32 && (50..=300).contains(&data) {
        Some(data as f32 / 100.0)
    } else {
        None
    }
}

fn dpi_policy_for(logical_size: Size<Pixels>, anchor: OverlayAnchor) -> hit_test::OverlayDpiPolicy {
    match anchor {
        OverlayAnchor::BottomCenter => hit_test::OverlayDpiPolicy::BottomCenter {
            width: f32::from(logical_size.width),
            height: f32::from(logical_size.height),
        },
        OverlayAnchor::BottomRight { x_gap, y_gap } => hit_test::OverlayDpiPolicy::BottomRight {
            width: f32::from(logical_size.width),
            height: f32::from(logical_size.height),
            x_gap,
            y_gap,
        },
        OverlayAnchor::ExplicitPhysical(_) => hit_test::OverlayDpiPolicy::FixedPhysical,
    }
}

pub(super) fn prepare_overlay(
    w: &Window,
    id: DisplayId,
    logical_size: Size<Pixels>,
    anchor: OverlayAnchor,
    cx: &mut App,
) {
    let Some(raw) = hwnd(w) else { return };
    configure_popup_hwnd(raw, logical_size, anchor);
    reposition_overlay(w, id, logical_size, anchor, cx);
}

pub(super) fn reposition_overlay(
    w: &Window,
    id: DisplayId,
    logical_size: Size<Pixels>,
    anchor: OverlayAnchor,
    cx: &mut App,
) {
    let window = w.window_handle();
    cx.spawn(async move |cx| {
        let Ok(Some(target)) = window.update(cx, |_, w, _| hwnd(w)) else {
            return;
        };
        let _ =
            hit_test::configure_capsule_overlay_window(target, true, dpi_policy_for(logical_size, anchor));
        place_popup_hwnd(target, id, logical_size, anchor);
        let _ = window.update(cx, |_, w, _| {
            log::trace!(
                "Floating window viewport {:?} at {}x",
                w.viewport_size(),
                w.scale_factor()
            );
            w.refresh();
        });
    })
    .detach();
}

fn configure_popup_hwnd(hwnd: HWND, logical_size: Size<Pixels>, anchor: OverlayAnchor) {
    // Install borderless + WM_DPICHANGED + MA_NOACTIVATE subclass BEFORE any SWP_FRAMECHANGED
    // so GPUI's framed-window WM_NCCALCSIZE never chops insets off the popup client area.
    if let Err(err) =
        hit_test::configure_capsule_overlay_window(hwnd, true, dpi_policy_for(logical_size, anchor))
    {
        log::warn!("Could not install floating window borderless subclass: {err}");
    }
    unsafe {
        let old = GetWindowLongW(hwnd, GWL_EXSTYLE);
        SetWindowLongW(
            hwnd,
            GWL_EXSTYLE,
            old | (WS_EX_TOOLWINDOW | WS_EX_NOACTIVATE | WS_EX_TRANSPARENT).0 as i32,
        );
        let style = GetWindowLongW(hwnd, GWL_STYLE) as u32;
        SetWindowLongW(
            hwnd,
            GWL_STYLE,
            ((style & !(WS_CAPTION | WS_THICKFRAME | WS_SYSMENU).0) | WS_POPUP.0) as i32,
        );
        for (attribute, value) in [
            (DWMWA_BORDER_COLOR, DWMWA_COLOR_NONE),
            (DWMWA_WINDOW_CORNER_PREFERENCE, DWMWCP_DONOTROUND.0 as u32),
        ] {
            let _ = DwmSetWindowAttribute(
                hwnd,
                attribute,
                std::ptr::from_ref(&value).cast(),
                std::mem::size_of::<u32>() as u32,
            );
        }
    }
}

fn place_popup_hwnd(hwnd: HWND, id: DisplayId, logical_size: Size<Pixels>, anchor: OverlayAnchor) {
    if let OverlayAnchor::ExplicitPhysical(r) = anchor {
        return show_topmost_noactivate(hwnd, r);
    }
    let monitor = monitor_for_display_id(id, Some(hwnd));
    let Some((work, scale)) = monitor_work_and_scale(monitor) else {
        unsafe {
            let _ = ShowWindowAsync(hwnd, SW_SHOWNOACTIVATE);
        }
        return;
    };
    let placed = place_popup_physical(work, logical_size, scale, anchor);
    show_topmost_noactivate(hwnd, placed);
}

fn show_topmost_noactivate(hwnd: HWND, rect: PhysicalRect) {
    unsafe {
        if let Err(error) = SetWindowPos(
            hwnd,
            HWND_TOPMOST,
            rect.left,
            rect.top,
            rect.width(),
            rect.height(),
            SWP_NOACTIVATE | SWP_FRAMECHANGED | SWP_SHOWWINDOW,
        ) {
            log::warn!("Could not position the floating window: {error}");
            let _ = ShowWindowAsync(hwnd, SW_SHOWNOACTIVATE);
        }
    }
}

pub(super) fn set_overlay_regions(w: &Window, areas: &[[f32; 4]]) {
    let Some(hwnd) = hwnd(w) else { return };
    let rects = scale_input_rects(areas, w.scale_factor())
        .into_iter()
        .map(|[left, top, right, bottom]| hit_test::CapsuleHitTestRect {
            left,
            top,
            right,
            bottom,
        })
        .collect();
    let enabled = match hit_test::install_capsule_hit_test_rects(hwnd, rects) {
        Ok(()) => {
            hit_test::set_capsule_no_activate(hwnd, true);
            !areas.is_empty()
        }
        Err(e) => {
            log::warn!("Could not install the floating window input mask: {e}");
            false
        }
    };
    unsafe {
        let old = GetWindowLongW(hwnd, GWL_EXSTYLE);
        let flag = WS_EX_TRANSPARENT.0 as i32;
        let new = if enabled { old & !flag } else { old | flag };
        if new != old {
            SetWindowLongW(hwnd, GWL_EXSTYLE, new);
        }
    }
}

#[cfg(test)]
mod tests {
    use super::{Presentation, WindowBounds};

    #[test]
    fn adopting_or_hiding_a_pending_window_preserves_its_initial_placement() {
        let bounds = WindowBounds::Maximized(Default::default());
        let mut pending = Presentation {
            visible: true,
            placement: Some((None, bounds)),
        };
        pending.merge(Presentation {
            visible: false,
            placement: None,
        });
        assert!(!pending.visible);
        pending.merge(Presentation {
            visible: true,
            placement: None,
        });
        assert!(pending.visible);
        assert_eq!(pending.placement, Some((None, bounds)));

        let replacement = WindowBounds::Windowed(Default::default());
        pending.merge(Presentation {
            visible: true,
            placement: Some((None, replacement)),
        });
        assert_eq!(pending.placement, Some((None, replacement)));
    }
}
