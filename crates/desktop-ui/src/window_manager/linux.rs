#![cfg(target_os = "linux")]

use super::geometry::OverlayAnchor;
use gpui::{App, Bounds, DisplayId, Pixels, PlatformDisplay, Size, Window, WindowBounds, point, px};
use openless_core::shared_types::ThemeMode;
use raw_window_handle::{HasWindowHandle, RawWindowHandle};
use x11rb::{
    connection::Connection,
    properties::WmSizeHints,
    protocol::{
        randr,
        xproto::{AtomEnum, ConnectionExt as _, PropMode},
    },
    rust_connection::RustConnection,
    wrapper::ConnectionExt as _,
};

thread_local! {
    static X: Option<(RustConnection, usize)> = x11rb::connect(None).ok();
}

pub(super) fn set_dock_visible(_visible: bool) {}

pub(super) fn register_main_window(w: &Window, cx: &App) {
    install_x11_icon(w, cx);
}

fn install_x11_icon(w: &Window, cx: &App) {
    if cx.compositor_name() != "X11" {
        return;
    }
    let Ok(handle) = HasWindowHandle::window_handle(w) else {
        return;
    };
    let RawWindowHandle::Xcb(native) = handle.as_raw() else {
        return;
    };
    X.with(|x| {
        let (conn, _) = x.as_ref()?;
        let atom = conn
            .intern_atom(false, b"_NET_WM_ICON")
            .ok()?
            .reply()
            .ok()?
            .atom;
        let image =
            image::load_from_memory(include_bytes!("../../../../shared/assets/desktop/64x64.png"))
                .ok()?
                .into_rgba8();
        let mut data = vec![image.width(), image.height()];
        data.extend(image.pixels().map(|p| {
            let [r, g, b, a] = p.0;
            u32::from_be_bytes([a, r, g, b])
        }));
        conn.change_property32(
            PropMode::REPLACE,
            native.window.get(),
            atom,
            AtomEnum::CARDINAL,
            &data,
        )
        .ok()?;
        conn.flush().ok()
    });
}

pub(crate) fn present_main_window(
    w: &Window,
    _initial_bounds: Option<WindowBounds>,
    _cx: &mut App,
) {
    w.activate_window();
}

pub(super) fn present_tool_window(
    _w: &Window,
    _display_id: Option<DisplayId>,
    _initial_bounds: Bounds<Pixels>,
    _cx: &mut App,
) {
}

pub(crate) fn hide_main_window(w: &Window, _cx: &mut App) {
    w.minimize_window();
}

pub(super) fn set_app_appearance(_mode: ThemeMode) {}

/// Resolves the target monitor on X11 via pointer or active-window geometry.
/// Wayland intentionally returns `None` so callers keep primary/compositor-assigned output
/// without violating Wayland's isolation model.
pub(super) fn display_index(foreground: bool, cx: &App) -> Option<usize> {
    if cx.compositor_name() != "X11" {
        return None;
    }
    X.with(|x| {
        let (conn, i) = x.as_ref()?;
        let root = conn.setup().roots.get(*i)?.root;
        let p = conn.query_pointer(root).ok()?.reply().ok()?;
        let mut pos = point(px(p.root_x as f32), px(p.root_y as f32));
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
            pos = point(px(center.dst_x as f32), px(center.dst_y as f32));
        }
        cx.displays().iter().position(|d| d.bounds().contains(&pos))
    })
}

pub(super) fn work_area(display: &dyn PlatformDisplay) -> Bounds<Pixels> {
    display.bounds()
}

// GPUI's X11 display covers the entire X screen, which may span several monitors.
pub(super) fn x11_monitor(
    display: &dyn PlatformDisplay,
    bounds: Option<Bounds<Pixels>>,
    cx: &App,
) -> Option<Bounds<Pixels>> {
    if cx.compositor_name() != "X11" {
        return None;
    }
    X.with(|x| {
        let (conn, _) = x.as_ref()?;
        let screen = conn.setup().roots.get(u32::from(display.id()) as usize)?;
        let scale = f32::from(screen.width_in_pixels) / f32::from(display.bounds().size.width);
        let monitors = randr::get_monitors(conn, screen.root, true)
            .ok()?
            .reply()
            .ok()?;
        super::workspace_monitor(
            monitors.monitors.iter().map(|m| {
                let area = super::PhysicalRect::new(
                    i32::from(m.x),
                    i32::from(m.y),
                    i32::from(m.width),
                    i32::from(m.height),
                )
                .to_logical(scale);
                (area, m.primary)
            }),
            bounds,
        )
    })
}

pub(super) fn main_work_area(w: &Window, cx: &App) -> Option<Bounds<Pixels>> {
    // Wayland exposes wl_surface, not the xdg_toplevel that owns the minimum.
    let display = w.display(cx)?;
    x11_monitor(display.as_ref(), Some(w.bounds()), cx)
}

pub(super) fn update_main_minimum(w: &Window, minimum: Size<Pixels>) {
    let Ok(handle) = HasWindowHandle::window_handle(w) else {
        return;
    };
    let RawWindowHandle::Xcb(native) = handle.as_raw() else {
        return;
    };
    X.with(|x| {
        let Some((conn, _)) = x.as_ref() else { return };
        let xid = native.window.get();
        let write_hints = || -> anyhow::Result<()> {
            let mut hints = WmSizeHints::get_normal_hints(conn, xid)?
                .reply()?
                .unwrap_or_default();
            let pixels = super::geometry::physical_size_ceil(minimum, w.scale_factor());
            if hints.min_size != Some(pixels) {
                hints.min_size = Some(pixels);
                hints.set_normal_hints(conn, xid)?.check()?;
            }
            Ok(())
        };
        if let Err(error) = write_hints() {
            log::warn!("Could not update the X11 window minimum: {error}");
        }
    });
}

pub(super) fn system_reduced_motion() -> bool {
    gpui::linux_reduced_motion()
}

pub(super) fn system_text_scale() -> f32 {
    1.0
}

pub(super) fn prepare_overlay(
    w: &Window,
    _display: DisplayId,
    _logical_size: Size<Pixels>,
    _anchor: OverlayAnchor,
    _cx: &mut App,
) {
    // Keep empty input regions immediately on both X11 (XShape) and Wayland (wl_region)
    // so overlays pass pointer events through until interactive regions are prepainted.
    set_overlay_regions(w, &[]);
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
    w.set_input_regions(areas);
}
