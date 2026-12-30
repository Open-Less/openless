use gpui::{App, PlatformDisplay, Window};
use openless_core::CapsuleDisplayMode;
#[cfg(target_os = "macos")]
use raw_window_handle::{HasWindowHandle, RawWindowHandle};
use std::rc::Rc;

#[cfg(target_os = "macos")]
unsafe extern "C" {
    fn ol_panel_prepare(view: *mut std::ffi::c_void);
    fn ol_panel_work_area(display: u32, out: *mut f64) -> bool;
    fn ol_panel_regions(view: *mut std::ffi::c_void, regions: *const [f32; 4], count: usize);
    fn ol_panel_display(foreground: bool) -> u32;
    fn ol_reduce_motion() -> bool;
}

pub fn targets(mode: CapsuleDisplayMode, cx: &App) -> Vec<Rc<dyn PlatformDisplay>> {
    if mode == CapsuleDisplayMode::AllScreens {
        return cx.displays();
    }
    if mode != CapsuleDisplayMode::PrimaryScreen {
        let foreground = mode == CapsuleDisplayMode::ForegroundWindowScreen;
        #[cfg(target_os = "macos")]
        {
            let id = unsafe { ol_panel_display(foreground) };
            if let Some(monitor) = cx.displays().into_iter().find(|d| u32::from(d.id()) == id) {
                return vec![monitor];
            }
        }
        #[cfg(not(target_os = "macos"))]
        if let Some(index) = native::display(foreground, cx)
            && let Some(screen) = cx.displays().get(index)
        {
            return vec![screen.clone()];
        }
    }
    cx.primary_display().into_iter().collect()
}

pub fn work_area(display: &dyn PlatformDisplay) -> gpui::Bounds<gpui::Pixels> {
    #[cfg(target_os = "macos")]
    {
        use gpui::{Bounds, point, px, size};
        let mut area = [0.; 4];
        if unsafe { ol_panel_work_area(display.id().into(), area.as_mut_ptr()) } {
            let [x, y, width, height] = area.map(|v| px(v as f32));
            return Bounds::new(point(x, y), size(width, height));
        }
    }
    display.bounds()
}

pub fn transitions_disabled() -> bool {
    static DISABLED: std::sync::LazyLock<bool> =
        std::sync::LazyLock::new(|| std::env::var_os("OPENLESS_NO_TRANSITION").is_some());
    *DISABLED
}

pub fn reduced_motion() -> bool {
    use std::time::Instant;
    if transitions_disabled() {
        return true;
    }
    thread_local! {
        static CACHE: std::cell::Cell<Option<(Instant, bool)>> = const { std::cell::Cell::new(None) };
    }
    CACHE.with(|cache| {
        if let Some((when, value)) = cache.get()
            && when.elapsed().as_millis() < 200
        {
            return value;
        }
        let value = system_reduced_motion();
        cache.set(Some((Instant::now(), value)));
        value
    })
}

fn system_reduced_motion() -> bool {
    #[cfg(target_os = "macos")]
    {
        unsafe { ol_reduce_motion() }
    }
    #[cfg(windows)]
    {
        native::reduced_motion()
    }
    #[cfg(target_os = "linux")]
    {
        gpui::linux_reduced_motion()
    }
}

#[cfg(target_os = "macos")]
fn prepare_mac(w: &Window) {
    if let Ok(raw) = HasWindowHandle::window_handle(w)
        && let RawWindowHandle::AppKit(view) = raw.as_raw()
    {
        unsafe {
            ol_panel_prepare(view.ns_view.as_ptr());
        }
    }
}
#[cfg(target_os = "macos")]
pub fn regions(w: &Window, regions: &[[f32; 4]]) {
    if let Ok(raw) = HasWindowHandle::window_handle(w)
        && let RawWindowHandle::AppKit(view) = raw.as_raw()
    {
        unsafe {
            ol_panel_regions(view.ns_view.as_ptr(), regions.as_ptr(), regions.len());
        }
    }
}

#[cfg(not(target_os = "macos"))]
pub(crate) use native::regions;

#[cfg(windows)]
#[path = "windows.rs"]
mod native;

#[cfg(target_os = "linux")]
mod native {
    use super::*;
    use crate::x11::X;
    use x11rb::{connection::Connection, protocol::xproto::ConnectionExt as _};
    pub fn display(foreground: bool, cx: &App) -> Option<usize> {
        if cx.compositor_name() != "X11" {
            return None;
        }
        X.with(|x| {
            let (conn, i) = x.as_ref()?;
            let root = conn.setup().roots.get(*i)?.root;
            let p = conn.query_pointer(root).ok()?.reply().ok()?;
            let mut pos = gpui::point(gpui::px(p.root_x as f32), gpui::px(p.root_y as f32));
            if foreground
                && let Ok(reply) = conn.get_input_focus().ok()?.reply()
                && let Ok(bounds) = conn.get_geometry(reply.focus).ok()?.reply()
                && let Ok(center) = conn
                    .translate_coordinates(
                        reply.focus,
                        root,
                        (bounds.width / 2) as i16,
                        (bounds.height / 2) as i16,
                    )
                    .ok()?
                    .reply()
            {
                pos = gpui::point(gpui::px(center.dst_x as f32), gpui::px(center.dst_y as f32));
            }
            cx.displays().iter().position(|d| d.bounds().contains(&pos))
        })
    }
    pub fn regions(w: &Window, areas: &[[f32; 4]]) {
        w.set_input_regions(areas)
    }
}

#[derive(Clone, Copy, Default)]
pub struct CardPlacement {
    #[cfg(windows)]
    pub bounds: Option<windows::Win32::Foundation::RECT>,
}

pub fn prepare(
    w: &mut Window,
    _display: gpui::DisplayId,
    _area: gpui::Size<gpui::Pixels>,
    _card: Option<CardPlacement>,
    _cx: &mut gpui::App,
) {
    #[cfg(windows)]
    native::prepare(w, _display, _area, _card, _cx);
    #[cfg(target_os = "linux")]
    {
        // Native Linux floating backend (decision lives in
        // openless-linux-host `floating_window`): Wayland+layer-shell, the GNOME/Mutter
        // xdg-toplevel fallback, or a native X11 popup -- never XWayland.
        // On Wayland the xdg fallback window can still receive keyboard
        // focus from Mutter, so pin focus off; layer-shell and X11
        // override-redirect windows are already focusless by
        // construction and `disable_focus` is a no-op for them.
        if _cx.compositor_name() == "Wayland" {
            w.disable_focus();
            log::debug!(
                "[capsule] native Wayland floating window (layer-shell if advertised, else xdg-toplevel)"
            );
        }
        regions(w, &[]);
    }
    #[cfg(target_os = "macos")]
    prepare_mac(w);
}

#[cfg(windows)]
pub(super) fn reposition(w: &Window, display: gpui::DisplayId, cx: &mut App) {
    native::reposition(w, display, w.viewport_size(), None, cx);
}
