use crate::window_manager::CapsuleMetrics;
use gpui::{prelude::*, *};
use std::f32::consts::{PI, TAU};

pub(super) fn waveform(heights: [f32; 11], ink: Hsla, metrics: CapsuleMetrics) -> impl IntoElement {
    let max_bar = metrics.classic_wave_height.max(4.);
    let bar_w = metrics.classic_wave_bar_width;
    let pitch = metrics.classic_wave_bar_pitch;
    let bar_scale = metrics.scale.clamp(0.75, 1.35);
    canvas(
        |_, _, _| (),
        move |bounds, _, w, _| {
            let center = bounds.center();
            for (i, magnitude) in heights.into_iter().enumerate() {
                let height = px((magnitude * bar_scale).clamp(2., max_bar));
                let start = point(
                    center.x + px((i as f32 - 5.) * pitch - bar_w * 0.5),
                    center.y - height * 0.5,
                );
                w.paint_quad(
                    fill(Bounds::new(start, size(px(bar_w), height)), ink)
                        .corner_radii(px(bar_w * 0.5)),
                );
            }
        },
    )
    .w(px(metrics.classic_wave_width))
    .h(px(metrics.classic_wave_height))
}

pub(super) fn sweep(progress: f32, clock: f32, alpha: f32, dark: bool) -> impl IntoElement {
    canvas(
        |_, _, _| (),
        move |bounds, _, w, _| {
            let phase = clock * TAU / 3.2;
            let width = f32::from(bounds.size.width).max(1.);
            let height = f32::from(bounds.size.height).max(1.);
            let radius = height * 0.5;
            let radius_sq = radius * radius;
            let origin = bounds.origin;
            let edge = |y: f32| {
                (width * progress + 2.8 * (y * TAU / height + phase).sin()).clamp(0., width)
            };
            let inset = |y: f32| radius - (radius_sq - (y - radius).powi(2)).max(0.).sqrt();
            let mut water = PathBuilder::fill();
            let mut crest = PathBuilder::stroke(px(1.1));
            let mut drawing = false;
            const STEPS: usize = 32;
            for i in 0..=STEPS {
                let y = height * (i as f32 / STEPS as f32);
                let edge_inset = inset(y).min(width * 0.5);
                let x = edge(y).clamp(edge_inset, width - edge_inset);
                let pos = origin + point(px(x), px(y));
                if i == 0 {
                    water.move_to(pos);
                } else {
                    water.line_to(pos);
                }
                if x > edge_inset && x < width - edge_inset {
                    if drawing {
                        crest.line_to(pos);
                    } else {
                        crest.move_to(pos);
                        drawing = true;
                    }
                } else {
                    drawing = false;
                }
            }
            for i in (0..=STEPS).rev() {
                let y = height * (i as f32 / STEPS as f32);
                water.line_to(origin + point(px(inset(y).min(width * 0.5)), px(y)));
            }
            water.close();
            if let Ok(path) = water.build() {
                let water_color = if dark {
                    Hsla::from(rgb(0x60a5fa)).opacity(alpha * 0.22)
                } else {
                    Hsla::from(rgb(0x3b82f6)).opacity(alpha * 0.14)
                };
                w.paint_path(path, water_color);
            }
            if let Ok(path) = crest.build() {
                let crest_color = if dark {
                    Hsla::from(rgb(0x93c5fd)).opacity(0.45 * alpha)
                } else {
                    white().opacity(0.72 * alpha)
                };
                w.paint_path(path, crest_color);
            }
            for (x, y, diameter, delay, period) in [
                (0.18, 0.58, 3.5, 0., 2.8),
                (0.42, 0.34, 2.5, 0.6, 3.1),
                (0.64, 0.62, 3., 1.1, 2.6),
                (0.82, 0.44, 2.5, 0.3, 2.9),
            ] {
                let f = (clock - delay).max(0.) % period / period;
                let drift = openless_capsule::motion::EASE_OUT.at(f);
                let bubble_d = diameter * (height / 32.).clamp(0.75, 1.35);
                let x = x * width + 5. * drift;
                let y = y * height - 5. * drift;
                if x + bubble_d < edge(y) {
                    let bubble = if dark {
                        Hsla::from(rgb(0x93c5fd)).opacity(0.40 * (f * PI).sin() * alpha)
                    } else {
                        white().opacity(0.55 * (f * PI).sin() * alpha)
                    };
                    w.paint_quad(
                        fill(
                            Bounds::new(
                                origin + point(px(x), px(y)),
                                size(px(bubble_d), px(bubble_d)),
                            ),
                            bubble,
                        )
                        .corner_radii(px(bubble_d / 2.)),
                    );
                }
            }
        },
    )
    .absolute()
    .inset_0()
    .size_full()
}

pub(super) fn spinner(turns: f32, color: Hsla, size_px: f32) -> impl IntoElement {
    let size_px = size_px.max(10.);
    let radius = size_px * (5. / 13.);
    let stroke = (size_px * (1.8 / 13.)).clamp(1.4, 2.6);
    canvas(
        |_, _, _| (),
        move |bounds, _, w, _| {
            let center = bounds.center();
            let mut track = PathBuilder::stroke(px(stroke));
            for i in 0..=24 {
                let a = (i as f32 / 24.) * TAU;
                let pt = center + point(px(a.cos() * radius), px(a.sin() * radius));
                if i == 0 {
                    track.move_to(pt);
                } else {
                    track.line_to(pt);
                }
            }
            if let Ok(path) = track.build() {
                w.paint_path(path, color.opacity(0.28));
            }
            let start = turns * TAU - PI * 0.5;
            let mut arc = PathBuilder::stroke(px(stroke));
            for i in 0..=10 {
                let a = start + (i as f32 / 10.) * (PI * 0.65);
                let pt = center + point(px(a.cos() * radius), px(a.sin() * radius));
                if i == 0 {
                    arc.move_to(pt);
                } else {
                    arc.line_to(pt);
                }
            }
            if let Ok(path) = arc.build() {
                w.paint_path(path, color);
            }
        },
    )
    .size(px(size_px))
    .flex_shrink_0()
}
