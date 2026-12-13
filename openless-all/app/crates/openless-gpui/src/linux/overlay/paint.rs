use super::{Rect, Scene};
use crate::platform_capsule::{HEIGHT, WIDTH};
use cosmic_text::{Attrs, Buffer, Color, FontSystem, Metrics, Shaping, SwashCache};
use tiny_skia::{FillRule, Paint, PathBuilder, Pixmap, Transform};

pub(super) struct Painter {
    fonts: FontSystem,
    cache: SwashCache,
    image: Pixmap,
}

impl Painter {
    pub(super) fn new() -> Self {
        Self {
            fonts: FontSystem::new(),
            cache: SwashCache::new(),
            image: Pixmap::new(WIDTH, HEIGHT).unwrap(),
        }
    }

    pub(super) fn paint(&mut self, scene: &Scene, scale: u32) -> &[u8] {
        if self.image.width() != WIDTH * scale {
            self.image = Pixmap::new(WIDTH * scale, HEIGHT * scale).unwrap();
        }
        self.image.fill(tiny_skia::Color::TRANSPARENT);
        let scale = scale as f32;
        for layer in &scene.layers {
            let [r, g, b, a] = layer.color.to_be_bytes();
            if let Some((text, size)) = &layer.text {
                self.label(text, *size, Color::rgba(r, g, b, a), layer.rect, scale);
                continue;
            }
            let Rect { x, y, w, h } = layer.rect;
            let radius = layer.radius.min(w * 0.5).min(h * 0.5);
            let mut path = PathBuilder::new();
            path.move_to(x + radius, y);
            path.line_to(x + w - radius, y);
            path.quad_to(x + w, y, x + w, y + radius);
            path.line_to(x + w, y + h - radius);
            path.quad_to(x + w, y + h, x + w - radius, y + h);
            path.line_to(x + radius, y + h);
            path.quad_to(x, y + h, x, y + h - radius);
            path.line_to(x, y + radius);
            path.quad_to(x, y, x + radius, y);
            path.close();
            if let Some(path) = path.finish() {
                let mut paint = Paint::default();
                paint.set_color_rgba8(r, g, b, a);
                self.image.fill_path(
                    &path,
                    &paint,
                    FillRule::Winding,
                    Transform::from_scale(scale, scale),
                    None,
                );
            }
        }
        // Both XRender ARGB32 and wl_shm::Argb8888 use premultiplied native-endian words.
        for pixel in self.image.data_mut().chunks_exact_mut(4) {
            let argb = u32::from_be_bytes([pixel[3], pixel[0], pixel[1], pixel[2]]);
            pixel.copy_from_slice(&argb.to_ne_bytes());
        }
        self.image.data()
    }

    fn label(&mut self, text: &str, size: f32, color: Color, rect: Rect, scale: f32) {
        let height = size * scale * 1.35;
        let mut buffer = Buffer::new(&mut self.fonts, Metrics::new(size * scale, height));
        buffer.set_text(&mut self.fonts, text, &Attrs::new(), Shaping::Advanced);
        buffer.shape_until_scroll(&mut self.fonts, false);
        let Some(run) = buffer.layout_runs().next() else {
            return;
        };
        let left = (rect.x * scale).round() as i32;
        let right = ((rect.x + rect.w) * scale).round() as i32;
        let origin = right - ((rect.w * scale + run.line_w) * 0.5).round() as i32;
        let top = ((rect.y + rect.h * 0.5) * scale - height * 0.5).round() as i32;
        let width = self.image.width() as i32;
        let pixels = self.image.data_mut();
        buffer.draw(
            &mut self.fonts,
            &mut self.cache,
            color,
            |x, y, _, _, color| {
                let x = origin + x;
                let y = top + y;
                if x < left.max(0) || x >= right.min(width) || y < 0 {
                    return;
                }
                let start = ((y * width + x) * 4) as usize;
                let Some(dst) = pixels.get_mut(start..start + 4) else {
                    return;
                };
                let alpha = color.a() as u16;
                for (out, src) in dst.iter_mut().zip([color.r(), color.g(), color.b(), 255]) {
                    *out = ((src as u16 * alpha + *out as u16 * (255 - alpha) + 127) / 255) as u8;
                }
            },
        );
    }
}
