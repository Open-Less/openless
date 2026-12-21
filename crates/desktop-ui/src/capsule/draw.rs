use gpui::{prelude::*, *};
use std::f32::consts::{PI, TAU};

pub(super) fn waveform(heights: [f32; 11], ink: Hsla) -> impl IntoElement {
    canvas(
        |_, _, _| (),
        move |bounds, _, w, _| {
            let center = bounds.center();
            for (i, magnitude) in heights.into_iter().enumerate() {
                let height = px(magnitude);
                let start = point(
                    center.x + px((i as f32 - 5.) * 3.5 - 0.75),
                    center.y - height * 0.5,
                );
                w.paint_quad(
                    fill(Bounds::new(start, size(px(1.5), height)), ink).corner_radii(px(0.75)),
                );
            }
        },
    )
    .w(px(40.))
    .h(px(18.))
}

pub(super) fn sweep(progress: f32, clock: f32, alpha: f32, dark: bool) -> impl IntoElement {
    canvas(
        |_, _, _| (),
        move |bounds, _, w, _| {
            let phase = clock * TAU / 3.2;
            let width = f32::from(bounds.size.width);
            let origin = bounds.origin;
            let edge =
                |y: f32| (width * progress + 2.8 * (y * TAU / 32. + phase).sin()).clamp(0., width);
            let inset = |y: f32| 16. - (256. - (y - 16.).powi(2)).max(0.).sqrt();
            let mut water = PathBuilder::fill();
            let mut crest = PathBuilder::stroke(px(1.1));
            let mut drawing = false;
            for i in 0..=32 {
                let y = i as f32;
                let x = edge(y).clamp(inset(y), width - inset(y));
                let pos = origin + point(px(x), px(y));
                if i == 0 {
                    water.move_to(pos);
                } else {
                    water.line_to(pos);
                }
                if x > inset(y) && x < width - inset(y) {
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
            for i in (0..=32).rev() {
                water.line_to(origin + point(px(inset(i as f32)), px(i as f32)));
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
                let x = x * width + 5. * drift;
                let y = y * 32. - 5. * drift;
                if x + diameter < edge(y) {
                    let bubble = if dark {
                        Hsla::from(rgb(0x93c5fd)).opacity(0.40 * (f * PI).sin() * alpha)
                    } else {
                        white().opacity(0.55 * (f * PI).sin() * alpha)
                    };
                    w.paint_quad(
                        fill(
                            Bounds::new(
                                origin + point(px(x), px(y)),
                                size(px(diameter), px(diameter)),
                            ),
                            bubble,
                        )
                        .corner_radii(px(diameter / 2.)),
                    );
                }
            }
        },
    )
    .absolute()
    .inset_0()
    .size_full()
}

pub(super) fn spinner(turns: f32, color: Hsla) -> impl IntoElement {
    canvas(
        |_, _, _| (),
        move |bounds, _, w, _| {
            let center = bounds.center();
            let radius = 5.;
            let mut track = PathBuilder::stroke(px(1.8));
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
            let mut arc = PathBuilder::stroke(px(1.8));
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
    .size(px(13.))
    .flex_shrink_0()
}
