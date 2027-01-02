//! Small animated indicators. Motion state belongs to the rendered element, so
//! replacing or dismissing an overlay also retires its transcript and timers.
extern crate unicode_segmentation;
use super::*;
use crate::std::{f32::consts::TAU, time::Instant};
use gpui::{Bounds, ContentMask, PathBuilder, Window, fill, point, size};
use unicode_segmentation::UnicodeSegmentation;

fn phase(window: &mut Window, id: Id, animated: bool) -> f32 {
    if !animated {
        return 0.;
    }
    window.request_animation_frame();
    window.with_global_id(("phase", id).into(), |key, w| {
        w.with_element_state(key, |start: Option<Instant>, _| {
            let start = start.unwrap_or_else(Instant::now);
            (start.elapsed().as_secs_f32(), start)
        })
    })
}

pub(super) fn signal(samples: &[u16], ink: Hsla) -> AnyElement {
    let levels: [u16; 11] = crate::std::array::from_fn(|i| samples[i]);
    canvas(
        |_, _, _| (),
        move |area, _, w, _| {
            let scale = f32::from(area.size.width) / 40.;
            let pitch = px((scale * 3.5).clamp(2.8, 5.25));
            let width = px((scale * 1.5).clamp(1.2, 2.25));
            for (index, level) in levels.iter().enumerate() {
                let height = (area.size.height * (f32::from(*level) / 1000.))
                    .max(px(2.))
                    .min(area.size.height);
                let center = area.center() + point(pitch * (index as f32 - 5.), px(0.));
                w.paint_quad(
                    fill(Bounds::centered_at(center, size(width, height)), ink)
                        .corner_radii(width * 0.5),
                );
            }
        },
    )
    .size_full()
    .into_any_element()
}

pub(super) fn spinner(id: Id, ink: Hsla, animated: bool) -> AnyElement {
    canvas(
        |_, _, _| (),
        move |area, _, w, _| {
            let turns = phase(w, id, animated);
            let diameter = f32::from(area.size.width.min(area.size.height));
            let radius = px(diameter * 5. / 13.);
            let stroke = px((diameter * 1.8 / 13.).clamp(1.4, 2.6));
            for (ink, steps) in [(ink.opacity(0.28), 32), (ink, 10)] {
                let mut arc = PathBuilder::stroke(stroke);
                for step in 0..=steps {
                    let angle = (turns - 0.25 + step as f32 / 32.) * TAU;
                    let p = area.center() + point(radius * angle.cos(), radius * angle.sin());
                    if step == 0 {
                        arc.move_to(p)
                    } else {
                        arc.line_to(p)
                    }
                }
                if let Ok(path) = arc.build() {
                    w.paint_path(path, ink)
                }
            }
        },
    )
    .size_full()
    .into_any_element()
}

pub(super) fn sweep(id: Id, progress: f32, dark: bool, animated: bool) -> AnyElement {
    let fraction = progress.clamp(0., 1.);
    canvas(
        |_, _, _| (),
        move |area, _, w, _| {
            if fraction <= 0. || area.size.width <= px(0.) || area.size.height <= px(0.) {
                return;
            }
            let time = phase(w, id, animated);
            let width = f32::from(area.size.width);
            let height = f32::from(area.size.height);
            let radius = height * 0.5;
            let edge = |y: f32| width * fraction + 2.8 * ((time / 3.2 + y / height) * TAU).sin();
            let mut fill_path = PathBuilder::fill();
            let mut stroke = PathBuilder::stroke(px(1.1));
            let mut drawing = false;
            let span = |y: f32| {
                (radius - (radius * radius - (y - radius).powi(2)).max(0.).sqrt()).min(width / 2.)
            };
            for i in 0..=64 {
                let y = (32 - (i - 32_i32).abs()) as f32 * height / 32.;
                let inset = span(y);
                let x = if i > 32 {
                    inset
                } else {
                    edge(y).clamp(inset, width - inset)
                };
                let p = area.origin + point(px(x), px(y));
                if i == 0 {
                    fill_path.move_to(p)
                } else {
                    fill_path.line_to(p)
                }
                if i <= 32 && x > inset && x < width - inset {
                    if drawing {
                        stroke.line_to(p)
                    } else {
                        stroke.move_to(p)
                    }
                    drawing = true;
                } else {
                    drawing = false;
                }
            }
            fill_path.close();
            if let Ok(path) = fill_path.build() {
                w.paint_path(
                    path,
                    if dark {
                        color(0x60a5fa).opacity(0.22)
                    } else {
                        color(0x3b82f6).opacity(0.14)
                    },
                );
            }
            if let Ok(path) = stroke.build() {
                w.paint_path(
                    path,
                    if dark {
                        color(0x93c5fd).opacity(0.45)
                    } else {
                        color(0xffffff).opacity(0.72)
                    },
                );
            }
            if animated {
                for (x, y, d, period) in [
                    (0.24, 0.58, 2., 3.0),
                    (0.48, 0.3, 3., 2.6),
                    (0.82, 0.44, 2.5, 2.9),
                ] {
                    let age = (time / period + x).fract();
                    let x = x * width + 5. * age;
                    let y = y * height - 5. * age;
                    let d = px(d * (height / 32.).clamp(0.75, 1.35));
                    if x + f32::from(d) < edge(y) && x > span(y) {
                        let alpha = (TAU * 0.5 * age).sin();
                        let ink = if dark {
                            color(0x93c5fd).opacity(0.4 * alpha)
                        } else {
                            color(0xffffff).opacity(0.55 * alpha)
                        };
                        w.paint_quad(
                            fill(
                                Bounds::new(area.origin + point(px(x), px(y)), size(d, d)),
                                ink,
                            )
                            .corner_radii(d * 0.5),
                        );
                    }
                }
            }
        },
    )
    .size_full()
    .into_any_element()
}

struct Rail {
    text: String,
    previous_width: f32,
    width: f32,
    started: Instant,
    retained: usize,
}

impl Rail {
    fn current(&self, now: Instant) -> f32 {
        let elapsed = now.duration_since(self.started).as_secs_f32();
        let remaining = (1. - elapsed / 0.28).max(0.);
        self.width + (self.previous_width - self.width) * remaining.powi(3)
    }
    fn next(old: Option<Self>, text: String, width: f32, now: Instant) -> Self {
        if let Some(prior) = old {
            if prior.text == text && prior.width == width {
                return prior;
            }
            let retained = prior
                .text
                .graphemes(true)
                .zip(text.graphemes(true))
                .take_while(|(a, b)| a == b)
                .count();
            return Self {
                text,
                previous_width: prior.current(now),
                width,
                started: now,
                retained,
            };
        }
        Self {
            text,
            previous_width: 72.,
            width,
            started: now,
            retained: 0,
        }
    }
}

impl Style {
    pub(super) fn rail(
        &self,
        id: Id,
        caption: &str,
        font_size: f32,
        tint: Option<u32>,
        window: &Window,
    ) -> AnyElement {
        let mut text = caption.graphemes(true).rev().take(64).collect::<Vec<_>>();
        text.reverse();
        let text = text.concat().replace(['\r', '\n'], " ");
        let clusters = text
            .grapheme_indices(true)
            .map(|(i, _)| i)
            .collect::<Vec<_>>();
        let mut label = window.text_style();
        label.font_family = self.fonts.ui.into();
        label.font_weight = FontWeight::MEDIUM;
        let font = px(font_size);
        let line = window.text_system().shape_line(
            text.clone().into(),
            font,
            &[label.to_run(text.len())],
            None,
        );
        let advance = f32::from(line.width) + 1.4 * clusters.len().saturating_sub(1) as f32;
        let colors = self.p;
        let dark = self.dark;
        let animate = self.animated;
        let ink = color(tint.unwrap_or(colors.ink));
        canvas(
            |_, _, _| (),
            move |area, _, w, _| {
                let now = Instant::now();
                let limit = f32::from(area.size.width).min(440.);
                if limit <= 16. {
                    return;
                }
                let target = (advance + 36.).max(72.).min(limit);
                let (width, retained, elapsed) = w.with_global_id(("rail", id).into(), |key, w| {
                    w.with_element_state(key, |prior: Option<Rail>, _| {
                        let next = Rail::next(prior, text, target, now);
                        let width = if animate {
                            next.current(now).min(limit)
                        } else {
                            target
                        };
                        (
                            (
                                width,
                                next.retained,
                                now.duration_since(next.started).as_secs_f32(),
                            ),
                            next,
                        )
                    })
                });
                if animate && elapsed < 0.38 {
                    w.request_animation_frame()
                }
                let rect = Bounds::centered_at(area.center(), size(px(width), area.size.height));
                let radius = rect.size.height / 2.;
                let edge = color(if dark { 0x3f3f46 } else { 0xd4d4d8 });
                w.paint_shadows(
                    rect,
                    radius.into(),
                    &[gpui::BoxShadow {
                        offset: point(px(0.), px(3.)),
                        blur_radius: px(10.),
                        spread_radius: px(0.),
                        color: if dark {
                            black().opacity(0.38)
                        } else {
                            color(0x0f172a).opacity(0.18)
                        },
                    }],
                );
                w.paint_quad(
                    fill(rect, rgb(colors.background))
                        .corner_radii(radius)
                        .border_widths(px(1.))
                        .border_color(edge),
                );
                let clip = Bounds::centered_at(
                    rect.center(),
                    size(rect.size.width - px(16.), rect.size.height),
                );
                let offset = (width - advance - 36.).min(0.) / 2.;
                let left = rect.center().x - px(advance / 2.) + px(offset);
                let baseline = rect.center().y + (line.ascent - line.descent) / 2.;
                w.with_content_mask(Some(ContentMask { bounds: clip }), |w| {
                    for run in &line.runs {
                        for glyph in &run.glyphs {
                            let i = clusters
                                .partition_point(|byte| *byte <= glyph.index)
                                .saturating_sub(1);
                            let x = left + glyph.position.x + px(i as f32 * 1.4);
                            if x < clip.left() - font * 2. || x >= clip.right() {
                                continue;
                            }
                            let mut alpha = if animate && i >= retained {
                                ((elapsed - 0.008 * (i - retained).min(26) as f32) / 0.16)
                                    .clamp(0., 1.)
                            } else {
                                1.
                            };
                            if advance + 36. > width {
                                alpha *= ((f32::from(x - clip.left()) + font_size * 0.45 - 10.)
                                    / 22.)
                                    .clamp(0., 1.);
                            }
                            if alpha <= 0. {
                                continue;
                            }
                            let origin = point(x, baseline + glyph.position.y);
                            if glyph.is_emoji {
                                let _ = w.paint_emoji(origin, run.font_id, glyph.id, font);
                            } else {
                                let _ = w.paint_glyph(
                                    origin,
                                    run.font_id,
                                    glyph.id,
                                    font,
                                    ink.opacity(alpha),
                                );
                            }
                        }
                    }
                });
            },
        )
        .size_full()
        .into_any_element()
    }
}
