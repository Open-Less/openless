#![cfg(target_os = "macos")]

use super::geometry::OverlayAnchor;
use gpui::{App, Bounds, DisplayId, Pixels, PlatformDisplay, Size, Window, point, px, size};
use openless_core::shared_types::ThemeMode;
use raw_window_handle::{HasWindowHandle, RawWindowHandle};

unsafe extern "C" {
    fn ol_set_dock_visible(visible: bool);
    fn ol_register_dock_window(view: *mut std::ffi::c_void);
    fn ol_update_main_minimum(view: *mut std::ffi::c_void, width: f64, height: f64) -> bool;
    fn ol_present_main_window(view: *mut std::ffi::c_void);
    fn ol_set_app_appearance(mode: i8);
    fn ol_panel_prepare(view: *mut std::ffi::c_void);
    fn ol_panel_prepare_deferred(
        view: *mut std::ffi::c_void,
        display: u32,
        x: f64,
        y: f64,
        w: f64,
        h: f64,
    ) -> bool;
    fn ol_panel_reveal(view: *mut std::ffi::c_void);
    fn ol_panel_park(view: *mut std::ffi::c_void);
    fn ol_panel_display_scale(display: u32) -> f64;
    fn ol_panel_work_area(display: u32, out: *mut f64) -> bool;
    fn ol_panel_regions(view: *mut std::ffi::c_void, regions: *const [f32; 4], count: usize);
    fn ol_panel_display(foreground: bool) -> u32;
    fn ol_reduce_motion() -> bool;
}

fn ns_view(w: &Window) -> Option<*mut std::ffi::c_void> {
    let RawWindowHandle::AppKit(view) = HasWindowHandle::window_handle(w).ok()?.as_raw() else {
        return None;
    };
    Some(view.ns_view.as_ptr())
}

pub(super) fn set_dock_visible(visible: bool) {
    unsafe {
        ol_set_dock_visible(visible);
    }
}

pub(super) fn register_main_window(w: &Window, _cx: &App) {
    if let Some(view) = ns_view(w) {
        unsafe {
            ol_register_dock_window(view);
        }
    }
}

pub(super) fn update_main_minimum(w: &Window, minimum: Size<Pixels>) -> bool {
    ns_view(w).is_some_and(|view| unsafe {
        ol_update_main_minimum(view, minimum.width.to_f64(), minimum.height.to_f64())
    })
}

pub(crate) fn present_main_window(
    w: &Window,
    _initial_bounds: Option<gpui::WindowBounds>,
    _cx: &mut App,
) {
    if let Some(view) = ns_view(w) {
        unsafe {
            ol_present_main_window(view);
        }
    }
}

pub(super) fn present_tool_window(
    _w: &Window,
    _display_id: Option<DisplayId>,
    _initial_bounds: Bounds<Pixels>,
    _cx: &mut App,
) {
}

pub(crate) fn hide_main_window(_w: &Window, _cx: &mut App) {}

pub(super) fn set_app_appearance(mode: ThemeMode) {
    let code = match mode {
        ThemeMode::System => 0,
        ThemeMode::Light => 1,
        ThemeMode::Dark => 2,
    };
    unsafe {
        ol_set_app_appearance(code);
    }
}

pub(super) fn display_index(foreground: bool, cx: &App) -> Option<usize> {
    let id = unsafe { ol_panel_display(foreground) };
    cx.displays()
        .into_iter()
        .position(|display| u32::from(display.id()) == id)
}

pub(super) fn work_area(display: &dyn PlatformDisplay) -> Bounds<Pixels> {
    let mut area = [0.; 4];
    if unsafe { ol_panel_work_area(display.id().into(), area.as_mut_ptr()) } {
        let [x, y, width, height] = area.map(|v| px(v as f32));
        return Bounds::new(point(x, y), size(width, height));
    }
    display.bounds()
}

pub(super) fn system_reduced_motion() -> bool {
    unsafe { ol_reduce_motion() }
}

pub(super) fn system_text_scale() -> f32 {
    1.0
}

pub(super) fn display_scale(display: DisplayId) -> Option<f32> {
    let scale = unsafe { ol_panel_display_scale(display.into()) };
    (scale.is_finite() && scale > 0.0).then_some(scale as f32)
}

pub(super) fn prepare_overlay(
    w: &Window,
    _display: DisplayId,
    _logical_size: Size<Pixels>,
    _anchor: OverlayAnchor,
    _cx: &mut App,
) {
    if let Some(view) = ns_view(w) {
        unsafe {
            ol_panel_prepare(view);
        }
    }
}

pub(super) fn prepare_deferred_overlay(
    w: &Window,
    display: DisplayId,
    placed: Bounds<Pixels>,
) -> bool {
    let Some(view) = ns_view(w) else {
        return false;
    };
    unsafe {
        ol_panel_prepare_deferred(
            view,
            display.into(),
            f32::from(placed.origin.x) as f64,
            f32::from(placed.origin.y) as f64,
            f32::from(placed.size.width) as f64,
            f32::from(placed.size.height) as f64,
        )
    }
}

pub(super) fn reveal_overlay(w: &Window) {
    if let Some(view) = ns_view(w) {
        unsafe {
            ol_panel_reveal(view);
        }
    }
}

pub(super) fn park_overlay(w: &Window) {
    if let Some(view) = ns_view(w) {
        unsafe {
            ol_panel_park(view);
        }
    }
}

pub(super) fn reposition_overlay(
    _w: &Window,
    _display: DisplayId,
    _logical_size: Size<Pixels>,
    _anchor: OverlayAnchor,
    _cx: &mut App,
) {
}

pub(super) fn set_overlay_regions(w: &Window, areas: &[[f32; 4]]) {
    if let Some(view) = ns_view(w) {
        unsafe {
            ol_panel_regions(view, areas.as_ptr(), areas.len());
        }
    }
}
