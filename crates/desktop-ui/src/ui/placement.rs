use crate::widgets::dp;
use gpui::{Bounds, Corner, Pixels, Point, Size, point, px, size};

/// The anchor is expressed in window pixels, including display scaling. Expand
/// left until the margin is reached. Only move the right edge when the trigger
/// leaves too little room for even the minimum usable width.
#[derive(Clone, Copy, Debug)]
pub(crate) struct PopupPlacement {
    pub corner: Corner,
    pub position: Point<Pixels>,
    pub size: Size<Pixels>,
    pub margin: Pixels,
}

impl PopupPlacement {
    pub fn fit(
        trigger: Bounds<Pixels>,
        viewport: Size<Pixels>,
        desired: Size<Pixels>,
        min_width: Pixels,
        preferred: Corner,
        rem: Pixels,
    ) -> Self {
        let margin = dp(8.)
            .to_pixels(rem)
            .min(viewport.width / 4.)
            .min(viewport.height / 4.);
        let gap = dp(4.).to_pixels(rem);
        let available = (viewport.width - margin * 2.).max(px(0.));
        let min_width = min_width.min(available);
        let desired_width = desired.width.clamp(min_width, available);
        let right = trigger.right().clamp(margin, viewport.width - margin);
        let room = right - margin;
        let width = if room >= min_width {
            desired_width.min(room)
        } else {
            desired_width
        };
        let x = right.max(width + margin);

        let vertical = dp(16.).to_pixels(rem).min(viewport.height / 4.);
        let top = (trigger.top() - gap).clamp(vertical, viewport.height - vertical);
        let bottom = (trigger.bottom() + gap).clamp(vertical, viewport.height - vertical);
        let above = top - vertical;
        let below = (viewport.height - vertical - bottom).max(px(0.));
        let flip = match preferred {
            Corner::BottomLeft | Corner::BottomRight => above >= desired.height || above >= below,
            _ => below < desired.height && above > below,
        };
        let (corner, y, height) = if flip {
            (Corner::BottomRight, top, above)
        } else {
            (Corner::TopRight, bottom, below)
        };
        // If neither side fits a search field plus one row, use the nearest
        // part of the viewport rather than producing an inaccessible list.
        let minimum = dp(96.).to_pixels(rem).min(viewport.height - vertical * 2.);
        let height = desired.height.min(height.max(minimum));
        let y = if flip {
            y.max(vertical + height)
        } else {
            y.min(viewport.height - vertical - height)
        };
        Self {
            corner,
            position: point(x, y),
            size: size(width, height),
            margin,
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn right_edge_stays_with_trigger_and_only_crosses_it_when_unavoidable() {
        let place = |x, y, width, height| {
            PopupPlacement::fit(
                Bounds::new(point(px(x), px(y)), size(px(120.), px(32.))),
                size(px(620.), px(440.)),
                size(px(width), px(height)),
                px(120.),
                Corner::TopRight,
                px(16.),
            )
        };
        let below = place(320., 80., 320., 220.);
        assert_eq!(below.corner, Corner::TopRight);
        assert_eq!(below.position, point(px(440.), px(116.)));
        assert_eq!(below.size.width, px(320.));
        assert_eq!(place(320., 80., 30., 220.).size.width, px(120.));
        let above = place(320., 380., 320., 280.);
        assert_eq!(above.corner, Corner::BottomRight);
        assert_eq!(above.position, point(px(440.), px(376.)));
        let left = place(36., 200., 360., 600.);
        assert_eq!(left.position.x, px(156.));
        assert_eq!(left.size.width, px(148.));
        assert_eq!(left.size.height, px(188.));
        let clamped = place(0., 10., 500., 600.);
        assert_eq!(clamped.position.x - clamped.size.width, px(8.));
    }

    #[test]
    fn tiny_windows_and_scaled_triggers_never_produce_negative_or_overflowing_panels() {
        for (width, height) in [(0., 0.), (20., 32.), (250., 320.), (1024., 700.)] {
            let vp = size(px(width), px(height));
            for x in [-100., 0., width * 0.5, width - 25., width + 100.] {
                for y in [-100., 0., height * 0.5, height - 25., height + 100.] {
                    let layout = PopupPlacement::fit(
                        Bounds::new(point(px(x), px(y)), size(px(36.), px(32.))),
                        vp,
                        size(px(400.), px(400.)),
                        px(120.),
                        Corner::TopRight,
                        px(19.2),
                    );
                    let rect =
                        Bounds::from_corner_and_size(layout.corner, layout.position, layout.size);
                    assert!(rect.left() >= px(0.) && rect.top() >= px(0.));
                    assert!(rect.right() <= vp.width && rect.bottom() <= vp.height);
                }
            }
        }
    }
}
