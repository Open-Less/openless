//! OpenLess paint-only transitions. A recording is a range in GPUI's
//! existing display list. It cannot retain an entity, listener or hitbox.
use super::*;
use crate::Primitive;

/// A range valid only for the following paint pass on the same window.
#[derive(Clone)]
pub struct PaintRecording {
    window: AnyWindowHandle,
    generation: u64,
    scale: f32,
    size: Size<Pixels>,
    range: Range<usize>,
}

/// Axis-aligned, layout-independent transformation for a painted subtree.
#[derive(Clone, Copy, Debug)]
pub struct PaintTransform {
    scale: Size<f32>,
    offset: Point<Pixels>,
    alpha: f32,
}

impl PaintTransform {
    /// Scale around a logical pivot, then translate in window coordinates.
    pub fn new(pivot: Point<Pixels>, scale: Size<f32>, offset: Point<Pixels>, alpha: f32) -> Self {
        Self {
            scale,
            offset: offset + point(pivot.x * (1. - scale.width), pivot.y * (1. - scale.height)),
            alpha: alpha.clamp(0., 1.),
        }
    }

    fn compose(self, inner: Self) -> Self {
        Self {
            scale: size(
                self.scale.width * inner.scale.width,
                self.scale.height * inner.scale.height,
            ),
            offset: self.offset
                + point(
                    inner.offset.x * self.scale.width,
                    inner.offset.y * self.scale.height,
                ),
            alpha: self.alpha * inner.alpha,
        }
    }

    fn bounds(self, b: Bounds<Pixels>) -> Bounds<Pixels> {
        Bounds::new(
            point(
                b.origin.x * self.scale.width,
                b.origin.y * self.scale.height,
            ) + self.offset,
            size(
                b.size.width * self.scale.width,
                b.size.height * self.scale.height,
            ),
        )
    }
}

#[derive(Clone, Copy)]
pub(crate) struct Projection {
    scale: Size<f32>,
    offset: Point<ScaledPixels>,
    pub(crate) alpha: f32,
}

impl Projection {
    fn project(self, p: Point<ScaledPixels>) -> Point<ScaledPixels> {
        point(p.x * self.scale.width, p.y * self.scale.height) + self.offset
    }

    pub(crate) fn bounds(self, b: Bounds<ScaledPixels>) -> Bounds<ScaledPixels> {
        Bounds::new(
            self.project(b.origin),
            size(
                b.size.width * self.scale.width,
                b.size.height * self.scale.height,
            ),
        )
    }

    pub(crate) fn apply(self, primitive: &mut Primitive) {
        let radius = self.scale.width.min(self.scale.height);
        let alpha = self.alpha;
        let (bounds, clip) = match primitive {
            Primitive::Quad(q) => {
                q.background = q.background.opacity(alpha);
                q.border_color = q.border_color.opacity(alpha);
                q.corner_radii = q.corner_radii.map(|v| *v * radius);
                q.border_widths = q.border_widths.map(|v| *v * radius);
                (&mut q.bounds, &mut q.content_mask)
            }
            Primitive::Path(p) => {
                p.color = p.color.opacity(alpha);
                for v in &mut p.vertices {
                    v.xy_position = self.project(v.xy_position);
                    v.content_mask.bounds = self.bounds(v.content_mask.bounds);
                }
                (&mut p.bounds, &mut p.content_mask)
            }
            Primitive::Shadow(s) => {
                s.color = s.color.opacity(alpha);
                s.corner_radii = s.corner_radii.map(|v| *v * radius);
                s.blur_radius *= radius;
                (&mut s.bounds, &mut s.content_mask)
            }
            Primitive::Underline(u) => {
                u.color = u.color.opacity(alpha);
                u.thickness *= self.scale.height;
                (&mut u.bounds, &mut u.content_mask)
            }
            Primitive::PolychromeSprite(s) => {
                s.opacity *= alpha;
                s.corner_radii = s.corner_radii.map(|v| *v * radius);
                (&mut s.bounds, &mut s.content_mask)
            }
            Primitive::MonochromeSprite(s) => {
                s.color = s.color.opacity(alpha);
                // A rotated SVG already uses an absolute pivot. Conjugate
                // its matrix to keep the pivot attached to the scaled icon.
                if s.transformation != TransformationMatrix::unit() {
                    let inverse = size(self.scale.width.recip(), self.scale.height.recip());
                    s.transformation = TransformationMatrix::unit()
                        .translate(self.offset)
                        .scale(self.scale)
                        .compose(s.transformation)
                        .scale(inverse)
                        .translate(self.offset * -1.);
                }
                (&mut s.bounds, &mut s.content_mask)
            }
            Primitive::Surface(s) => (&mut s.bounds, &mut s.content_mask),
        };
        *bounds = self.bounds(*bounds);
        clip.bounds = self.bounds(clip.bounds);
    }
}

impl Window {
    /// Apply the same geometry in prepaint (hit testing) and paint. This
    /// keeps layout, scrolling, line breaking and font rasterization stable.
    pub fn with_paint_transform<R>(
        &mut self,
        transform: Option<PaintTransform>,
        f: impl FnOnce(&mut Self) -> R,
    ) -> R {
        let Some(t) = transform else { return f(self) };
        self.invalidator.debug_assert_paint_or_prepaint();
        let prior = self.paint_transform;
        let t = prior.map_or(t, |parent| parent.compose(t));
        self.paint_transform = Some(t);
        let projection = Projection {
            scale: t.scale,
            offset: t.offset.scale(self.scale_factor()),
            alpha: t.alpha,
        };
        let prev = self.next_frame.scene.projection.replace(projection);
        let value = f(self);
        self.next_frame.scene.projection = prev;
        self.paint_transform = prior;
        value
    }

    /// Return the bounds seen by the user, including any active animation.
    pub fn visual_bounds(&self, b: Bounds<Pixels>) -> Bounds<Pixels> {
        self.paint_transform.map_or(b, |t| t.bounds(b))
    }

    /// Paint normally and mark the operations, without copying the scene.
    pub fn record_paint(&mut self, paint: impl FnOnce(&mut Self)) -> PaintRecording {
        self.invalidator.debug_assert_paint();
        let start = self.next_frame.scene.len();
        let generation = self.paint_generation;
        paint(self);
        PaintRecording {
            window: self.handle,
            generation,
            size: self.viewport_size(),
            scale: self.scale_factor(),
            range: start..self.next_frame.scene.len(),
        }
    }

    /// Check a range before beginning an incoming transition. This avoids
    /// hiding the destination if the outgoing frame can no longer be drawn.
    pub fn can_replay_paint(&self, from: &PaintRecording) -> bool {
        from.window == self.handle
            && from.generation.wrapping_add(1) == self.paint_generation
            && from.size == self.viewport_size()
            && from.scale == self.scale_factor()
            && !from.range.is_empty()
            && from.range.end <= self.rendered_frame.scene.len()
    }

    /// Repaint pixels only, refreshing the recording for one more frame.
    /// Resizing, changing display scale, skipping a frame or evicting an
    /// atlas image invalidates it before any sprite can be reused.
    pub fn replay_paint(&mut self, from: &PaintRecording) -> Option<PaintRecording> {
        if !self.can_replay_paint(from) {
            return None;
        }
        Some(self.record_paint(|window| {
            window
                .next_frame
                .scene
                .replay(from.range.clone(), &window.rendered_frame.scene);
        }))
    }
}

impl Window {
    /// Blur already-painted content in an opaque window, leaving controls
    /// painted afterwards sharp. At most one barrier is needed per frame.
    pub fn blur_backdrop(&mut self, region: Bounds<Pixels>, radius: Pixels) {
        self.invalidator.debug_assert_paint();
        let scale = self.scale_factor();
        let bounds = Bounds::new(Point::default(), self.viewport_size());
        let region = bounds.intersect(&region);
        if radius * scale >= px(0.45) && !region.is_empty() {
            self.next_frame.scene.backdrop(
                bounds.scale(scale),
                region.scale(scale),
                radius.min(px(12.)).scale(scale),
            );
        }
    }
}
