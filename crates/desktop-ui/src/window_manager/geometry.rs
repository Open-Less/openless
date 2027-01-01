use gpui::{Bounds, Pixels, Point, Size, point, px, size};

/// Physical pixel rectangle using standard top-left origin `(left, top, right, bottom)`.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) struct PhysicalRect {
    pub left: i32,
    pub top: i32,
    pub right: i32,
    pub bottom: i32,
}

#[cfg_attr(not(windows), allow(dead_code))]
impl PhysicalRect {
    pub(crate) fn new(x: i32, y: i32, width: i32, height: i32) -> Self {
        Self {
            left: x,
            top: y,
            right: x + width.max(1),
            bottom: y + height.max(1),
        }
    }

    pub(crate) fn width(self) -> i32 {
        (self.right - self.left).max(1)
    }

    pub(crate) fn height(self) -> i32 {
        (self.bottom - self.top).max(1)
    }

    pub(crate) fn to_logical(self, dpi_scale: f32) -> Bounds<Pixels> {
        let scale = sanitize_dpi_scale(dpi_scale);
        Bounds::new(
            point(px(self.left as f32 / scale), px(self.top as f32 / scale)),
            size(
                px(self.width() as f32 / scale),
                px(self.height() as f32 / scale),
            ),
        )
    }
}

/// Anchor rule for positioning floating non-activating overlays inside a display work area.
#[derive(Clone, Copy, Debug, PartialEq)]
pub(crate) enum OverlayAnchor {
    /// Recording/status capsule centered along the bottom edge of the display work area.
    BottomCenter,
    /// Auxiliary fallback/vocabulary card tucked into the bottom-right corner with logical gaps.
    BottomRight { x_gap: f32, y_gap: f32 },
    /// Explicit physical screen bounds (e.g. Windows NearInput vocabulary placement).
    ExplicitPhysical(PhysicalRect),
}

#[cfg_attr(not(windows), allow(dead_code))]
pub(crate) fn sanitize_dpi_scale(scale: f32) -> f32 {
    if scale.is_finite() && scale > 0.25 {
        scale
    } else {
        1.0
    }
}

/// Converts a logical size to physical pixels using ceiling rounding so fractional DPI
/// (`1.25x`, `1.5x`, `1.75x`) or scaled stages (`0.80x`) never truncate the backing surface
/// below the logical layout bounds.
#[cfg_attr(not(windows), allow(dead_code))]
pub(crate) fn physical_size_ceil(logical: Size<Pixels>, dpi_scale: f32) -> (i32, i32) {
    let scale = sanitize_dpi_scale(dpi_scale);
    let w = (f32::from(logical.width).max(1.0) * scale).ceil() as i32;
    let h = (f32::from(logical.height).max(1.0) * scale).ceil() as i32;
    (w.max(1), h.max(1))
}

/// Converts a logical size to integer logical pixels using ceiling rounding.
pub(crate) fn logical_size_ceil(width: f32, height: f32) -> Size<Pixels> {
    size(px(width.max(1.0).ceil()), px(height.max(1.0).ceil()))
}

/// Places a floating overlay inside `work_area` in logical coordinates.
///
/// Note for Wayland `zwlr_layer_shell_v1`: GPUI selects `Anchor::Bottom` (centered) vs
/// `Anchor::Bottom | Anchor::Right` by checking `(screen.center().x - bounds.center().x).abs() > 1.`.
/// `OverlayAnchor::BottomCenter` centers strictly within `< 0.5px` of `work_area.center().x`.
pub(crate) fn place_popup_in_work_area(
    work_area: Bounds<Pixels>,
    desired: Size<Pixels>,
    anchor: OverlayAnchor,
) -> Bounds<Pixels> {
    let clamped_w = desired
        .width
        .min(work_area.size.width)
        .max(px(1.0));
    let clamped_h = desired
        .height
        .min(work_area.size.height)
        .max(px(1.0));
    let final_size = size(px(f32::from(clamped_w).ceil()), px(f32::from(clamped_h).ceil()));
    let final_size = size(
        final_size.width.min(work_area.size.width).max(px(1.0)),
        final_size.height.min(work_area.size.height).max(px(1.0)),
    );

    let origin: Point<Pixels> = match anchor {
        OverlayAnchor::BottomCenter => {
            let x = work_area.origin.x + (work_area.size.width - final_size.width) * 0.5;
            let y = (work_area.bottom() - final_size.height).max(work_area.origin.y);
            point(x.max(work_area.origin.x), y)
        }
        OverlayAnchor::BottomRight { x_gap, y_gap } => {
            let x = (work_area.right() - final_size.width - px(x_gap.max(0.0)))
                .max(work_area.origin.x);
            let y = (work_area.bottom() - final_size.height - px(y_gap.max(0.0)))
                .max(work_area.origin.y);
            point(x, y)
        }
        OverlayAnchor::ExplicitPhysical(_) => {
            let x = (work_area.right() - final_size.width - px(12.0)).max(work_area.origin.x);
            let y = (work_area.bottom() - final_size.height - px(12.0)).max(work_area.origin.y);
            point(x, y)
        }
    };
    Bounds::new(origin, final_size)
}

/// Computes exact physical placement of a floating overlay inside a physical monitor `work_rect`
/// at `dpi_scale`. Uses ceiling rounding for size so client bounds never undershoot logical size.
#[cfg_attr(not(windows), allow(dead_code))]
pub(crate) fn place_popup_physical(
    work_rect: PhysicalRect,
    logical_size: Size<Pixels>,
    dpi_scale: f32,
    anchor: OverlayAnchor,
) -> PhysicalRect {
    if let OverlayAnchor::ExplicitPhysical(rect) = anchor {
        return rect;
    }
    let scale = sanitize_dpi_scale(dpi_scale);
    let (raw_w, raw_h) = physical_size_ceil(logical_size, scale);
    let max_w = work_rect.width();
    let max_h = work_rect.height();
    let width = raw_w.min(max_w);
    let height = raw_h.min(max_h);
    let (x, y) = match anchor {
        OverlayAnchor::BottomCenter => (
            (work_rect.left + (max_w - width) / 2).max(work_rect.left),
            (work_rect.bottom - height).max(work_rect.top),
        ),
        OverlayAnchor::BottomRight { x_gap, y_gap } => {
            let gx = (x_gap.max(0.0) * scale).round() as i32;
            let gy = (y_gap.max(0.0) * scale).round() as i32;
            (
                (work_rect.right - width - gx).max(work_rect.left),
                (work_rect.bottom - height - gy).max(work_rect.top),
            )
        }
        OverlayAnchor::ExplicitPhysical(_) => unreachable!(),
    };
    PhysicalRect::new(x, y, width, height)
}

/// Clamps and centers a normal/tool window's logical bounds inside a monitor work area.
pub(crate) fn fit_bounds_in_work_area(
    desired: Bounds<Pixels>,
    work_area: Bounds<Pixels>,
    margin_x: f32,
    margin_y: f32,
    min_w: f32,
    min_h: f32,
) -> Bounds<Pixels> {
    let avail_w = (f32::from(work_area.size.width) - margin_x).max(min_w);
    let avail_h = (f32::from(work_area.size.height) - margin_y).max(min_h);
    let width = f32::from(desired.size.width)
        .min(avail_w)
        .min(f32::from(work_area.size.width))
        .max(1.0)
        .ceil();
    let height = f32::from(desired.size.height)
        .min(avail_h)
        .min(f32::from(work_area.size.height))
        .max(1.0)
        .ceil();
    let origin_x = f32::from(work_area.origin.x)
        + ((f32::from(work_area.size.width) - width) * 0.5).max(0.0);
    let origin_y = f32::from(work_area.origin.y)
        + ((f32::from(work_area.size.height) - height) * 0.5).max(0.0);
    Bounds::new(
        point(px(origin_x.round()), px(origin_y.round())),
        size(px(width), px(height)),
    )
}

/// Converts a logical client rectangle + non-client border frame into a physical outer window rect
/// clamped inside `work_rect` so title bars and borders never spill off-screen.
#[cfg_attr(not(windows), allow(dead_code))]
pub(crate) fn fit_outer_window_physical(
    logical_bounds: Bounds<Pixels>,
    work_rect: PhysicalRect,
    dpi_scale: f32,
    frame_w: i32,
    frame_h: i32,
) -> PhysicalRect {
    let scale = sanitize_dpi_scale(dpi_scale);
    let (client_w, client_h) = physical_size_ceil(logical_bounds.size, scale);
    let max_w = work_rect.width();
    let max_h = work_rect.height();
    let outer_w = (client_w + frame_w.max(0)).clamp(1, max_w);
    let outer_h = (client_h + frame_h.max(0)).clamp(1, max_h);
    let left_frame = frame_w.max(0) / 2;
    let top_frame = frame_h.max(0) / 2;
    let desired_x = (f32::from(logical_bounds.origin.x) * scale).round() as i32 - left_frame;
    let desired_y = (f32::from(logical_bounds.origin.y) * scale).round() as i32 - top_frame;
    let max_x = (work_rect.right - outer_w).max(work_rect.left);
    let max_y = (work_rect.bottom - outer_h).max(work_rect.top);
    let x = desired_x.clamp(work_rect.left, max_x);
    let y = desired_y.clamp(work_rect.top, max_y);
    PhysicalRect::new(x, y, outer_w, outer_h)
}

/// Conservatively expands logical hit-test regions into physical pixel coordinates
/// (`floor` on top-left, `ceil` on bottom-right) so fractional DPI never drops edge clicks.
#[cfg_attr(not(windows), allow(dead_code))]
pub(crate) fn scale_input_rects(areas: &[[f32; 4]], dpi_scale: f32) -> Vec<[i32; 4]> {
    let scale = sanitize_dpi_scale(dpi_scale);
    areas
        .iter()
        .filter(|&&[_, _, w, h]| w > 0.0 && h > 0.0)
        .map(|&[x, y, w, h]| {
            let left = (x * scale).floor() as i32;
            let top = (y * scale).floor() as i32;
            let right = ((x + w) * scale).ceil() as i32;
            let bottom = ((y + h) * scale).ceil() as i32;
            [left, top, right.max(left + 1), bottom.max(top + 1)]
        })
        .collect()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn physical_size_ceil_never_truncates_fractional_dpi() {
        for dpi in [1.0_f32, 1.25, 1.5, 1.75, 2.0] {
            let logical = size(px(568.8889), px(188.4));
            let (pw, ph) = physical_size_ceil(logical, dpi);
            assert!(
                pw as f32 / dpi >= f32::from(logical.width) - 1e-4,
                "dpi={dpi}: physical width {pw} shrank below logical width"
            );
            assert!(
                ph as f32 / dpi >= f32::from(logical.height) - 1e-4,
                "dpi={dpi}: physical height {ph} shrank below logical height"
            );
        }
    }

    #[test]
    fn bottom_center_popup_stays_within_wayland_center_threshold() {
        let work = Bounds::new(point(px(0.0), px(0.0)), size(px(1920.0), px(1040.0)));
        let placed =
            place_popup_in_work_area(work, size(px(460.0), px(172.0)), OverlayAnchor::BottomCenter);
        assert!(
            (f32::from(work.center().x) - f32::from(placed.center().x)).abs() <= 0.5,
            "BottomCenter must stay centered so Wayland layer-shell selects Anchor::Bottom"
        );
        assert_eq!(placed.bottom(), work.bottom());
    }

    #[test]
    fn bottom_right_popup_offsets_from_center_for_wayland_corner_anchor() {
        let work = Bounds::new(point(px(0.0), px(0.0)), size(px(1920.0), px(1040.0)));
        let placed = place_popup_in_work_area(
            work,
            size(px(320.0), px(144.0)),
            OverlayAnchor::BottomRight {
                x_gap: 18.0,
                y_gap: 40.0,
            },
        );
        assert!(
            (f32::from(work.center().x) - f32::from(placed.center().x)).abs() > 1.0,
            "BottomRight card must be off-center for Wayland Anchor::Bottom | Anchor::Right"
        );
        assert_eq!(placed.right(), px(1920.0 - 18.0));
        assert_eq!(placed.bottom(), px(1040.0 - 40.0));
    }

    #[test]
    fn physical_placement_preserves_logical_size_across_dpi_ratio_080() {
        // Simulates moving from a 125% primary display to a 100% secondary display (0.80x ratio).
        let secondary_work = PhysicalRect::new(1920, 0, 1920, 1040);
        let placed = place_popup_physical(
            secondary_work,
            size(px(460.0), px(172.0)),
            1.0,
            OverlayAnchor::BottomCenter,
        );
        assert_eq!(placed.width(), 460);
        assert_eq!(placed.height(), 172);
        assert_eq!(placed.bottom, 1040);

        // And on a 125% display with fractional stage width.
        let hidpi_work = PhysicalRect::new(0, 0, 1920, 1032);
        let hidpi = place_popup_physical(
            hidpi_work,
            size(px(568.9), px(188.0)),
            1.25,
            OverlayAnchor::BottomCenter,
        );
        assert_eq!(hidpi.width(), 712); // ceil(568.9 * 1.25 = 711.125)
        assert_eq!(hidpi.height(), 235); // ceil(188.0 * 1.25 = 235.0)
        assert_eq!(hidpi.bottom, 1032);
    }

    #[test]
    fn scale_input_rects_expands_outward_conservatively() {
        let rects = scale_input_rects(&[[10.2, 5.8, 24.0, 24.0]], 1.25);
        assert_eq!(rects, vec![[12, 7, 43, 38]]);
    }
}
