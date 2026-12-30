use gpui::{App, DisplayId, Pixels, Size, Window};
use raw_window_handle::{HasWindowHandle, RawWindowHandle};
use windows::Win32::{
    Foundation::{BOOL, HWND, LPARAM, POINT, RECT},
    Graphics::Dwm::{
        DWMNCRP_DISABLED, DWMWA_BORDER_COLOR, DWMWA_COLOR_NONE, DWMWA_NCRENDERING_POLICY,
        DWMWA_WINDOW_CORNER_PREFERENCE, DWMWCP_DONOTROUND, DwmSetWindowAttribute,
    },
    Graphics::Gdi::{
        EnumDisplayMonitors, GetMonitorInfoW, HDC, HMONITOR, MONITOR_DEFAULTTONEAREST, MONITORINFO,
        MonitorFromPoint, MonitorFromWindow,
    },
    UI::{
        HiDpi::{GetDpiForMonitor, MDT_EFFECTIVE_DPI},
        WindowsAndMessaging::*,
    },
};

#[path = "../../../../windows/host/src/capsule_hit_test.rs"]
mod hit_test;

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

pub(super) fn display(foreground: bool, cx: &App) -> Option<usize> {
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

pub(super) fn reduced_motion() -> bool {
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

pub(super) fn prepare(
    w: &Window,
    id: DisplayId,
    area: Size<Pixels>,
    card: Option<super::CardPlacement>,
    cx: &mut App,
) {
    let Some(raw) = hwnd(w) else { return };
    configure(raw);
    reposition(w, id, area, card, cx);
}

pub(super) fn reposition(
    w: &Window,
    id: DisplayId,
    area: Size<Pixels>,
    card: Option<super::CardPlacement>,
    cx: &mut App,
) {
    let window = w.window_handle();
    cx.spawn(async move |cx| {
        let Ok(Some(target)) = window.update(cx, |_, w, _| hwnd(w)) else {
            return;
        };
        place(target, id, area, card);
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

fn configure(hwnd: HWND) {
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
            (DWMWA_NCRENDERING_POLICY, DWMNCRP_DISABLED.0 as u32),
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
fn place(hwnd: HWND, id: DisplayId, area: Size<Pixels>, card: Option<super::CardPlacement>) {
    if let Some(r) = card.and_then(|c| c.bounds) {
        return show(hwnd, r.left, r.top, r.right - r.left, r.bottom - r.top);
    }
    let corner = card.is_some();
    unsafe {
        let monitor = monitors()
            .get(u32::from(id) as usize)
            .copied()
            .unwrap_or_else(|| MonitorFromWindow(hwnd, MONITOR_DEFAULTTONEAREST));
        let mut info = MONITORINFO {
            cbSize: std::mem::size_of::<MONITORINFO>() as u32,
            ..Default::default()
        };
        if !GetMonitorInfoW(monitor, &mut info).as_bool() {
            let _ = ShowWindowAsync(hwnd, SW_SHOWNOACTIVATE);
            return;
        }
        let mut x_dpi = 96;
        let mut y_dpi = 96;
        let _ = GetDpiForMonitor(monitor, MDT_EFFECTIVE_DPI, &mut x_dpi, &mut y_dpi);
        let scale = x_dpi.max(96) as f32 / 96.;
        let r = info.rcWork;
        let width = (f32::from(area.width) * scale).round() as i32;
        let height = (f32::from(area.height) * scale).round() as i32;
        let margin = (12. * scale).round() as i32;
        let x = if corner {
            r.right - width - margin
        } else {
            r.left + (r.right - r.left - width) / 2
        };
        let y = r.bottom - height - if corner { margin } else { 0 };
        show(
            hwnd,
            x.max(r.left),
            y.max(r.top),
            width.min(r.right - r.left),
            height.min(r.bottom - r.top),
        );
    }
}

fn show(hwnd: HWND, x: i32, y: i32, width: i32, height: i32) {
    unsafe {
        if let Err(error) = SetWindowPos(
            hwnd,
            HWND_TOPMOST,
            x,
            y,
            width,
            height,
            SWP_NOACTIVATE | SWP_FRAMECHANGED | SWP_SHOWWINDOW,
        ) {
            log::warn!("Could not position the floating window: {error}");
            let _ = ShowWindowAsync(hwnd, SW_SHOWNOACTIVATE);
        }
    }
}

pub(crate) fn regions(w: &Window, areas: &[[f32; 4]]) {
    let Some(hwnd) = hwnd(w) else { return };
    let scale = w.scale_factor();
    let rects = areas
        .iter()
        .map(|[x, y, width, height]| hit_test::CapsuleHitTestRect {
            left: (x * scale).floor() as i32,
            top: (y * scale).floor() as i32,
            right: ((x + width) * scale).ceil() as i32,
            bottom: ((y + height) * scale).ceil() as i32,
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
