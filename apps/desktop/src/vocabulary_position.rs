use crate::{
    desktop_host::{self, AppHandle},
    types::VocabularySuggestionPosition,
    vocab_card_placement::{place_card, Rect, Screen},
};
use windows::Win32::{
    Foundation::{HWND, POINT, RECT},
    Graphics::Gdi::{
        GetMonitorInfoW, MonitorFromPoint, MonitorFromWindow, HMONITOR, MONITORINFO,
        MONITOR_DEFAULTTONULL, MONITOR_DEFAULTTOPRIMARY,
    },
    UI::{
        HiDpi::{GetDpiForMonitor, MDT_EFFECTIVE_DPI},
        WindowsAndMessaging::{
            GetForegroundWindow, GetWindowRect, GetWindowThreadProcessId, IsWindow,
        },
    },
};

fn rect(r: RECT) -> Rect {
    Rect {
        left: r.left,
        top: r.top,
        right: r.right,
        bottom: r.bottom,
    }
}

fn screen(monitor: HMONITOR) -> Option<Screen> {
    let mut info = MONITORINFO {
        cbSize: std::mem::size_of::<MONITORINFO>() as u32,
        ..Default::default()
    };
    if monitor.is_invalid() || !unsafe { GetMonitorInfoW(monitor, &mut info) }.as_bool() {
        return None;
    }
    let (mut x, mut y) = (96, 96);
    let _ = unsafe { GetDpiForMonitor(monitor, MDT_EFFECTIVE_DPI, &mut x, &mut y) };
    Some(Screen {
        bounds: rect(info.rcMonitor),
        work: rect(info.rcWork),
        scale: x.max(96) as f64 / 96.,
    })
}

fn monitor_at(bounds: Rect) -> Option<Screen> {
    if !bounds.valid() {
        return None;
    }
    let point = POINT {
        x: bounds.left.midpoint(bounds.right),
        y: bounds.top.midpoint(bounds.bottom),
    };
    screen(unsafe { MonitorFromPoint(point, MONITOR_DEFAULTTONULL) })
}

fn current_window(hwnd: HWND, pid: u32) -> Option<Rect> {
    let mut owner = 0;
    let mut bounds = RECT::default();
    unsafe {
        if !IsWindow(hwnd).as_bool() {
            return None;
        }
        GetWindowThreadProcessId(hwnd, Some(&mut owner));
        if owner == 0 || pid != owner {
            return None;
        }
        GetWindowRect(hwnd, &mut bounds).ok()?;
    }
    Some(rect(bounds))
}

pub(super) fn resolve(
    host: &AppHandle,
    observations: &[Option<u64>],
    policy: VocabularySuggestionPosition,
    size: [f64; 2],
) -> Option<RECT> {
    let state = desktop_host::placement(host)?;
    let ids: Vec<_> = observations.iter().flatten().copied().collect();
    state.retain(&ids);
    let id = ids
        .first()
        .copied()
        .filter(|id| observations.iter().all(|other| *other == Some(*id)));
    let mut source = None;
    let mut near = None;
    if let Some((id, snapshot)) = id.and_then(|id| state.snapshot(id).map(|s| (id, s))) {
        let hwnd = HWND(snapshot.window as *mut _);
        if let Some(bounds) = current_window(hwnd, snapshot.process_id) {
            source = screen(unsafe { MonitorFromWindow(hwnd, MONITOR_DEFAULTTONULL) });
            if let Some(caret) = snapshot.anchor.filter(|_| {
                policy == VocabularySuggestionPosition::NearInput
                    && bounds == snapshot.window_rect
                    && unsafe { GetForegroundWindow() } == hwnd
                    && state.source_is_current(id)
                    && unsafe { GetForegroundWindow() } == hwnd
                    && current_window(hwnd, snapshot.process_id) == Some(bounds)
                    && state.snapshot(id).is_some_and(|s| {
                        s.captured_at == snapshot.captured_at && s.anchor == snapshot.anchor
                    })
            }) {
                if let Some(display) = monitor_at(caret) {
                    near = Some(caret);
                    source = Some(display);
                }
            }
        }
        if source.is_none() {
            source = snapshot
                .screen_rect
                .and_then(|r| monitor_at(r).filter(|m| m.bounds == r));
        }
    }
    let display = source.or_else(|| {
        screen(unsafe { MonitorFromPoint(POINT::default(), MONITOR_DEFAULTTOPRIMARY) })
    })?;
    let p = place_card(display, near, size[0], size[1], 24.)?;
    Some(RECT {
        left: p.x,
        top: p.y,
        right: p.x.checked_add(p.width as i32)?,
        bottom: p.y.checked_add(p.height as i32)?,
    })
}
