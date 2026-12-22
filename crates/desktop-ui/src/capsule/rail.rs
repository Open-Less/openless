use super::panel::shadow;
use crate::motion::{self, EASE_IN, EASE_IN_OUT, EASE_OUT, config};
use crate::widgets::{Palette, row};
use crate::window_manager::CapsuleMetrics;
use gpui::{prelude::*, *};
use openless_capsule::{
    TranscriptStyle,
    motion::{EASE_OUT_STRONG, Spring, Tween},
};
use std::rc::Rc;
use unicode_segmentation::UnicodeSegmentation;

const MIN: f32 = 72.;
const MAX: f32 = 440.;
const PAD: f32 = 18.;
const CLIP_PAD: f32 = 8.;
const FADE: f64 = 0.22;
pub(super) const TAIL: usize = 64;

pub(super) const AURORA_TAIL: usize = 160;
#[cfg(test)]
pub(super) const AURORA_STAGE_HEIGHT: f32 = 188.;
const AURORA_MAX_STAGE_WIDTH: f32 = 880.;
/// Transparent margin on each horizontal side of the Aurora strip so GPUI's `3σ` Gaussian shadow quad never clips.
const AURORA_GLOW_BLEED: f32 = 44.;
const AURORA_MIN_WIDTH: f32 = 152.;
const AURORA_CLOSE_WIDTH: f32 = 60.;
const AURORA_BAND_HEIGHT: f32 = 50.;
const AURORA_BOTTOM: f32 = 68.;
const AURORA_PAD: f32 = 24.;
const AURORA_CLIP_PAD: f32 = 12.;
/// Vertical distance from the Aurora strip center (`bottom=68+25=93`) to the capsule pill center (`16+16=32`).
const AURORA_RISE_Y: f32 = 61.;
const AURORA_OPEN_MS: f32 = 340.;
const AURORA_CLOSE_MS: f32 = 300.;
const AURORA_FOCUS_SECS: f64 = 0.36;
const TYPEWRITER_MAX_STEP_MS: f32 = 75.;
const TYPEWRITER_CATCH_UP_MS: f32 = 380.;
const AURORA_POLISH_BLUR_IN: f32 = 0.45;
const AURORA_POLISH_BLUR_HOLD: f32 = 0.10;
const AURORA_POLISH_SWEEP: f32 = 1.00;
const AURORA_POLISH_FOCUS: f32 = 0.42;
const AURORA_POLISH_HOLD: f32 = 0.35;
const AURORA_POLISH_CYCLE: f32 =
    AURORA_POLISH_BLUR_IN + AURORA_POLISH_BLUR_HOLD + AURORA_POLISH_SWEEP + AURORA_POLISH_HOLD;

pub(super) fn tail_limit(style: TranscriptStyle) -> usize {
    match style {
        TranscriptStyle::Default => TAIL,
        TranscriptStyle::Aurora => AURORA_TAIL,
    }
}

pub(super) fn aurora_stage_width(screen_width: f32) -> f32 {
    let screen = screen_width.max(1.);
    (screen / 2.7)
        .clamp(super::STAGE_WIDTH, AURORA_MAX_STAGE_WIDTH)
        .min(screen)
}

fn aurora_max_strip_width(viewport: f32) -> f32 {
    let available = (viewport - AURORA_GLOW_BLEED * 2.).max(1.);
    available.min(AURORA_MAX_STAGE_WIDTH - AURORA_GLOW_BLEED * 2.)
}

pub(super) fn aurora_band_present(
    show_transcript: bool,
    transcript_hidden: bool,
    selection_polish: bool,
    leaving: bool,
    phase: &str,
    warming: bool,
) -> bool {
    if !show_transcript || transcript_hidden || selection_polish || leaving {
        return false;
    }
    match phase {
        "recording" => !warming,
        "transcribing" | "polishing" => true,
        _ => false,
    }
}

pub(super) fn plan_aurora_birth_delays(born: &[bool]) -> Vec<f32> {
    let count = born.iter().filter(|&&b| b).count();
    if count == 0 {
        return vec![0.; born.len()];
    }
    let step = (TYPEWRITER_CATCH_UP_MS / count as f32).min(TYPEWRITER_MAX_STEP_MS);
    let mut order = 0usize;
    born.iter()
        .map(|&is_born| {
            if !is_born {
                return 0.;
            }
            let delay = (order as f32 * step).min(TYPEWRITER_CATCH_UP_MS);
            order += 1;
            delay
        })
        .collect()
}

fn aurora_visible_progress(x_in_track: f32, bleed: f32, visible: f32) -> f32 {
    ((x_in_track - bleed) / visible.max(1.)).clamp(0., 1.)
}

/// Returns `(alpha, scale)` for a glyph at normalized visible x-position `progress` (`0.0..=1.0`)
/// during Aurora polish sweep.
pub(super) fn aurora_polish_focus(progress: f32, elapsed: f32) -> (f32, f32) {
    let progress = progress.clamp(0., 1.);
    let t = elapsed.rem_euclid(AURORA_POLISH_CYCLE);
    let blurred_at = AURORA_POLISH_BLUR_IN + AURORA_POLISH_BLUR_HOLD;
    let focus = if t < AURORA_POLISH_BLUR_IN {
        1. - EASE_IN_OUT.at(t / AURORA_POLISH_BLUR_IN)
    } else if t < blurred_at {
        0.
    } else {
        let start = blurred_at + progress * (AURORA_POLISH_SWEEP - AURORA_POLISH_FOCUS);
        if t <= start {
            0.
        } else if t >= start + AURORA_POLISH_FOCUS {
            1.
        } else {
            EASE_IN_OUT.at((t - start) / AURORA_POLISH_FOCUS)
        }
    };
    (0.54 + 0.46 * focus, 1. + 0.045 * (1. - focus))
}

fn step_aurora_center(
    spring: &mut Spring,
    target_center: f32,
    first_caption: bool,
    reduced: bool,
    dt: f32,
) {
    if reduced || first_caption {
        spring.jump(target_center);
    } else {
        spring.target = target_center;
        spring.step(dt);
    }
}

struct Glyph {
    font: FontId,
    id: GlyphId,
    emoji: bool,
    x: f32,
    y: Pixels,
    cluster: usize,
}

struct Cluster {
    born: f64,
    target: f32,
}

#[derive(Default)]
struct Slide {
    start: f64,
    slow: f32,
    fast: f32,
}

impl Slide {
    fn at(&self, now: f64) -> (f32, f32) {
        let t = (now - self.start).max(0.) as f32;
        if t > 1.1 {
            return (0., 0.);
        }
        let a = self.slow * (-10. * t).exp();
        let b = self.fast * (-26. * t).exp();
        (a + b, -10. * a - 26. * b)
    }

    fn retarget(&self, now: f64, delta: f32, limit: f32) -> Self {
        let (x, v) = self.at(now);
        let distance = (x + delta).clamp(-limit, limit);
        if distance.abs() < 0.02 {
            return Self::default();
        }
        let velocity = -distance * (-v / distance).clamp(0., 26.);
        let slow = (velocity + 26. * distance) / 16.;
        Self {
            start: now,
            slow,
            fast: distance - slow,
        }
    }
}

struct Caption {
    text: SharedString,
    font: f32,
    baseline: Pixels,
    advance: f32,
    glyphs: Vec<Glyph>,
    clusters: Vec<Cluster>,
    slide: Slide,
    origin: f32,
    until: f64,
}

fn match_clusters(previous: &str, units: &[(usize, &str)], tail: usize) -> Vec<Option<usize>> {
    let old: Vec<_> = previous.graphemes(true).collect();
    let mut matches = vec![None; units.len()];
    if old.is_empty() {
        return matches;
    }
    let common = |a: usize, b: usize| {
        old[a..]
            .iter()
            .copied()
            .zip(&units[b..])
            .take_while(|(x, (_, y))| x == y)
            .count()
    };
    let (mut old_start, mut new_start, mut prefix) = (0, 0, common(0, 0));
    if old.len() == tail || units.len() == tail {
        for shift in 1..tail {
            if tail - shift <= prefix.max(2) {
                break;
            }
            for (i, j) in [(shift, 0), (0, shift)] {
                if i >= old.len() || j >= units.len() || old[i] != units[j].1 {
                    continue;
                }
                let run = common(i, j);
                if run > prefix.max(2) {
                    (old_start, new_start, prefix) = (i, j, run);
                }
            }
        }
    }
    let before = &old[old_start..];
    let after = &units[new_start..];
    for (i, (a, b)) in before.iter().zip(after).enumerate() {
        if i < prefix || before.len() == after.len() && *a == b.1 {
            matches[new_start + i] = Some(old_start + i)
        }
    }
    for (i, (a, b)) in before[prefix..]
        .iter()
        .rev()
        .zip(after[prefix..].iter().rev())
        .enumerate()
    {
        if *a != b.1 {
            break;
        }
        matches[units.len() - 1 - i] = Some(old.len() - 1 - i);
    }
    matches
}

impl Caption {
    fn shape(
        w: &Window,
        text: &str,
        font: f32,
        old: Option<&Self>,
        now: f64,
        aurora: bool,
    ) -> Self {
        let mut style = w.text_style();
        style.font_weight = FontWeight::MEDIUM;
        let text = SharedString::from(text.to_owned());
        let shaped =
            w.text_system()
                .shape_line(text.clone(), px(font), &[style.to_run(text.len())], None);
        let units: Vec<_> = text.grapheme_indices(true).collect();
        let tail = if aurora { AURORA_TAIL } else { TAIL };
        let previous = match_clusters(old.map_or("", |v| v.text.as_ref()), &units, tail);
        let mut glyphs = Vec::with_capacity(units.len());
        let mut starts = vec![None; units.len()];
        let mut gap = 0.;
        let mut last = None;
        for run in &shaped.runs {
            for glyph in &run.glyphs {
                let cluster = units
                    .partition_point(|(byte, _)| *byte <= glyph.index)
                    .saturating_sub(1);
                let Some(start) = starts.get_mut(cluster) else {
                    continue;
                };
                if last.is_some_and(|prev| prev != cluster) {
                    gap += 1.4;
                }
                last = Some(cluster);
                let x = f32::from(glyph.position.x) + gap;
                let origin = *start.get_or_insert(x);
                glyphs.push(Glyph {
                    font: run.font_id,
                    id: glyph.id,
                    emoji: glyph.is_emoji,
                    x: x - origin,
                    y: glyph.position.y,
                    cluster,
                });
            }
        }
        let advance = f32::from(shaped.width) + gap;
        let left = |i: usize| starts.get(i).copied().flatten().unwrap_or(advance);
        let center = |i: usize| (left(i) + left(i + 1)) * 0.5;
        let first = previous
            .iter()
            .position(Option::is_none)
            .unwrap_or(units.len());
        let origin = center(first);
        let anchor = previous.iter().enumerate().rev().find_map(|(i, prior)| {
            let cluster = old?.clusters.get((*prior)?)?;
            Some(cluster.target - (left(i) - advance))
        });
        let slide = match (old, anchor) {
            (Some(old), Some(delta)) if old.font == font => {
                old.slide.retarget(now, delta, font * 5.)
            }
            _ => Slide::default(),
        };
        let aurora_delays = aurora.then(|| {
            let born: Vec<bool> = previous
                .iter()
                .map(|prior| prior.and_then(|index| old?.clusters.get(index)).is_none())
                .collect();
            plan_aurora_birth_delays(&born)
        });
        let mut clusters = Vec::with_capacity(units.len());
        let mut max_birth_end = now + 0.55;
        for (i, prior) in previous.into_iter().enumerate() {
            let old = prior.and_then(|index| old?.clusters.get(index));
            let born = old.map_or_else(
                || {
                    let delay = if let Some(delays) = &aurora_delays {
                        delays[i]
                    } else {
                        ((center(i) - origin).abs() / 2.35 + i.saturating_sub(first) as f32 * 8.)
                            .min(96.)
                    };
                    let at = now + f64::from(delay) * 0.001;
                    if aurora {
                        max_birth_end = max_birth_end.max(at + AURORA_FOCUS_SECS + 0.08);
                    }
                    at
                },
                |c| c.born,
            );
            clusters.push(Cluster {
                target: left(i) - advance,
                born,
            });
        }
        let displacement = slide.slow.abs() + slide.fast.abs();
        let until = max_birth_end
            .max(now + 0.1 * f64::from((displacement * 50.).max(1.)).ln());
        Self {
            text,
            font,
            baseline: (shaped.ascent - shaped.descent) * 0.5,
            advance,
            glyphs,
            clusters,
            slide,
            origin,
            until,
        }
    }

    fn paint(&self, track: Bounds<Pixels>, w: &mut Window, now: f64, ink: Hsla, reduced: bool) {
        let baseline = track.center().y + self.baseline;
        let bleed = PAD - CLIP_PAD;
        let visible = f32::from(track.size.width) - 2. * bleed;
        let deficit = self.advance.min(MAX - 2. * PAD) - visible;
        let slide = if reduced { 0. } else { self.slide.at(now).0 };
        let offset = slide.max(deficit * 0.5).min(bleed);
        let right = track.right() - px(bleed - offset);
        let overflow = self.advance + 2. * PAD >= MAX - 0.5;
        for glyph in &self.glyphs {
            let c = &self.clusters[glyph.cluster];
            let x = right + px(glyph.x + c.target);
            if x < track.left() - px(self.font * 2.) || x > track.right() {
                continue;
            }
            let age = now - c.born;
            if !reduced && age <= 0. {
                continue;
            }
            let mut alpha = if reduced || age >= FADE {
                1.
            } else {
                EASE_OUT_STRONG.at((age / FADE) as f32)
            };
            if overflow {
                let center = f32::from(x - track.left()) + self.font * 0.45;
                alpha *= ((center - bleed + offset) / 22.).clamp(0., 1.);
            }
            if alpha <= 0. {
                continue;
            }
            let lift = if reduced || age > 0.45 {
                0.
            } else {
                let t = age as f32;
                7. * (40.963 * (-14.037 * t).exp() - 14.037 * (-40.963 * t).exp()) / 26.926
            };
            let origin = point(x, baseline + glyph.y + px(lift));
            if glyph.emoji {
                let tint = (alpha < 1.).then(|| {
                    PaintTransform::new(Point::default(), size(1., 1.), Point::default(), alpha)
                });
                w.with_paint_transform(tint, |w| {
                    let _ = w.paint_emoji(origin, glyph.font, glyph.id, px(self.font));
                });
            } else {
                let _ = w.paint_glyph(
                    origin,
                    glyph.font,
                    glyph.id,
                    px(self.font),
                    ink.opacity(alpha),
                );
            }
        }
    }

    #[allow(clippy::too_many_arguments)]
    fn paint_aurora(
        &self,
        track: Bounds<Pixels>,
        w: &mut Window,
        now: f64,
        max_width: f32,
        center_offset: f32,
        settled_elapsed: Option<f32>,
        reduced: bool,
    ) {
        let baseline = track.center().y + self.baseline;
        let bleed = AURORA_PAD - AURORA_CLIP_PAD;
        let visible = (f32::from(track.size.width) - 2. * bleed).max(1.);
        let deficit = self.advance.min((max_width - 2. * AURORA_PAD).max(1.)) - visible;
        let slide = if reduced { 0. } else { self.slide.at(now).0 };
        let offset = slide.max(deficit * 0.5).min(bleed);
        let right = track.right() - px(bleed - offset + center_offset);
        let overflow = self.advance + 2. * AURORA_PAD >= max_width - 0.5;
        let ink = white();
        let shadow_ink = black();
        for glyph in &self.glyphs {
            let c = &self.clusters[glyph.cluster];
            let x = right + px(glyph.x + c.target);
            if x < track.left() - px(self.font * 2.) || x > track.right() + px(self.font) {
                continue;
            }
            let age = now - c.born;
            if !reduced && age <= 0. {
                continue;
            }
            let mut alpha = if reduced || age >= FADE {
                1.
            } else {
                EASE_OUT.at((age / FADE) as f32)
            };
            let focus = if reduced || age >= AURORA_FOCUS_SECS {
                1.
            } else {
                EASE_OUT_STRONG.at((age / AURORA_FOCUS_SECS) as f32)
            };
            let mut scale = if reduced { 1. } else { 1. + 0.14 * (1. - focus) };
            let lift = if reduced { 0. } else { 3. * (1. - focus) };
            if let Some(elapsed) = settled_elapsed.filter(|_| !reduced) {
                let cluster_x = f32::from(right - track.left()) + c.target + self.font * 0.35;
                let progress = aurora_visible_progress(cluster_x, bleed, visible);
                let (polish_alpha, polish_scale) = aurora_polish_focus(progress, elapsed);
                alpha *= polish_alpha;
                scale *= polish_scale;
            }
            if overflow {
                let edge = f32::from(x - track.left()) + self.font * 0.45;
                alpha *= ((edge - bleed + offset) / 36.).clamp(0., 1.);
            }
            if alpha <= 0.005 {
                continue;
            }
            let origin = point(x, baseline + glyph.y + px(lift));
            let transform = ((scale - 1.).abs() > 0.002 || (glyph.emoji && alpha < 1.)).then(|| {
                let pivot = point(x + px(self.font * 0.35), baseline - px(self.font * 0.35));
                PaintTransform::new(
                    pivot,
                    size(scale, scale),
                    Point::default(),
                    if glyph.emoji { alpha } else { 1. },
                )
            });
            w.with_paint_transform(transform, |w| {
                if glyph.emoji {
                    let _ = w.paint_emoji(origin, glyph.font, glyph.id, px(self.font));
                } else {
                    let _ = w.paint_glyph(
                        origin + point(px(0.), px(1.)),
                        glyph.font,
                        glyph.id,
                        px(self.font),
                        shadow_ink.opacity(alpha * 0.36),
                    );
                    let _ = w.paint_glyph(
                        origin,
                        glyph.font,
                        glyph.id,
                        px(self.font),
                        ink.opacity(alpha),
                    );
                }
            });
        }
    }
}

pub(super) fn aurora_colors(dark: bool) -> (Hsla, Hsla, Hsla, f32) {
    if dark {
        (
            Hsla::from(rgb(0x3b82f6)).opacity(0.86),
            Hsla::from(rgb(0x7c3aed)).opacity(0.86),
            Hsla::from(rgb(0xdb2777)).opacity(0.84),
            0.24,
        )
    } else {
        (
            Hsla::from(rgb(0x2563eb)).opacity(0.90),
            Hsla::from(rgb(0x6d28d9)).opacity(0.90),
            Hsla::from(rgb(0xbe185d)).opacity(0.88),
            0.38,
        )
    }
}

pub(super) fn aurora_gradient_halves(dark: bool, half_w: f32) -> Div {
    let (blue, violet, pink, _) = aurora_colors(dark);
    let left_grad = linear_gradient(90., linear_color_stop(blue, 0.), linear_color_stop(violet, 1.))
        .color_space(ColorSpace::Oklab);
    let right_grad =
        linear_gradient(90., linear_color_stop(violet, 0.), linear_color_stop(pink, 1.))
            .color_space(ColorSpace::Oklab);
    row()
        .absolute()
        .inset_0()
        .child(div().w(px(half_w)).h_full().bg(left_grad))
        .child(div().flex_1().h_full().bg(right_grad))
}

fn aurora_shadows(dark: bool) -> Vec<BoxShadow> {
    // GPUI treats `blur_radius` as Gaussian `1σ` and expands the shadow quad by `3σ`.
    // Keep `|offset.x| + spread + 3 * blur <= AURORA_GLOW_BLEED` so the glow never clips
    // at the popup window edge in light or dark mode.
    let specs: [(f32, f32, f32, f32, u32, f32); 4] = if dark {
        [
            (-8., 2., 11., -1., 0x3b82f6, 0.34),
            (0., 3., 12., -1., 0x7c3aed, 0.34),
            (8., 2., 11., -1., 0xdb2777, 0.30),
            (0., 4., 10., 0., 0x000000, 0.36),
        ]
    } else {
        [
            (-7., 2., 10., -2., 0x2563eb, 0.22),
            (0., 3., 11., -2., 0x6d28d9, 0.24),
            (7., 2., 10., -2., 0xbe185d, 0.20),
            (0., 4., 9., -1., 0x0f172a, 0.16),
        ]
    };
    specs
        .into_iter()
        .map(|(dx, dy, blur, spread, hex, alpha)| BoxShadow {
            offset: point(px(dx), px(dy)),
            blur_radius: px(blur),
            spread_radius: px(spread),
            color: Hsla::from(rgb(hex)).opacity(alpha),
        })
        .collect()
}

pub(super) struct Rail {
    cached: Option<Rc<Caption>>,
    width: Spring,
    right: Spring,
    width_at: Option<(f64, f32)>,
    right_at: Option<(f64, f32)>,
    aurora_active: bool,
    aurora_closing: bool,
    aurora_presence: Tween,
    aurora_center: Spring,
    aurora_settled_at: Option<f64>,
}
impl Default for Rail {
    fn default() -> Self {
        Self {
            cached: None,
            width: Spring::new(MIN, 330., 40., 0.9),
            right: Spring::new(MIN * 0.5, 180., 27., 1.),
            width_at: None,
            right_at: None,
            aurora_active: false,
            aurora_closing: false,
            aurora_presence: Tween::at(0.),
            aurora_center: Spring::new(0., 260., 34., 1.),
            aurora_settled_at: None,
        }
    }
}

impl Rail {
    pub fn reset(&mut self) {
        if self.cached.is_some() || self.aurora_active {
            *self = Self::default()
        }
    }

    pub fn aurora_visible(&self, now: f64) -> bool {
        self.aurora_active && (self.aurora_presence.value(now) > 0.001 || !self.aurora_closing)
    }

    pub fn update(
        &mut self,
        w: &Window,
        text: &str,
        font: f32,
        now: f64,
        dt: f32,
        reduced: bool,
    ) -> bool {
        if self.aurora_active {
            *self = Self::default();
        }
        if self
            .cached
            .as_ref()
            .is_none_or(|c| c.text.as_ref() != text || c.font != font)
        {
            let old = self.cached.as_deref();
            let caption = Caption::shape(w, text, font, old, now, false);
            let before = caption.origin;
            let target = (caption.advance + 2. * PAD).clamp(MIN, MAX);
            if reduced {
                self.width_at = Some((now, target));
                self.right_at = Some((now, target * 0.5));
            } else {
                let delay = (12. + (before / 2.35).min(96.)) as f64 * 0.001;
                let start = self.width_at.map_or(now + delay, |v| v.0);
                self.width_at = Some((start, target));
                self.right_at = Some((self.right_at.map_or(start + 0.14, |v| v.0), target * 0.5));
            }
            self.cached = Some(Rc::new(caption));
        }
        for (spring, scheduled) in [
            (&mut self.width, &mut self.width_at),
            (&mut self.right, &mut self.right_at),
        ] {
            if reduced {
                let target = scheduled.take().map_or(spring.target, |v| v.1);
                spring.jump(target);
                continue;
            }
            if let Some((at, target)) = *scheduled
                && now >= at
            {
                let after = ((now - at) as f32).min(dt);
                spring.step(dt - after);
                spring.target = target;
                *scheduled = None;
                spring.step(after);
            } else {
                spring.step(dt);
            }
        }
        !reduced
            && (self.width_at.is_some()
                || self.right_at.is_some()
                || self.width.active()
                || self.right.active()
                || self.cached.as_ref().is_some_and(|c| now < c.until))
    }

    pub fn render(
        &self,
        w: &Window,
        p: Palette,
        now: f64,
        reduced: bool,
        metrics: CapsuleMetrics,
    ) -> Div {
        let Some(caption) = self.cached.clone() else {
            return div();
        };
        let viewport = f32::from(w.viewport_size().width).min(metrics.stage_width);
        let width = self.width.value.min(viewport);
        let right = (viewport * 0.5 + self.right.value).clamp(width, viewport);
        row()
            .absolute()
            .bottom(px(metrics.rail_bottom))
            .left(px(right - width))
            .w(px(width))
            .h(px(metrics.rail_height))
            .rounded_full()
            .border_1()
            .border_color(p.line.opacity(0.8))
            .shadow(vec![shadow(p.dark)])
            .bg(p.bg.opacity(0.95))
            .justify_center()
            .child(
                div()
                    .overflow_hidden()
                    .w(px((width - 2. * CLIP_PAD).max(1.)))
                    .h_full()
                    .child(
                        canvas(
                            |_, _, _| (),
                            move |track, _, w, _| caption.paint(track, w, now, p.ink, reduced),
                        )
                        .size_full(),
                    ),
            )
    }

    #[allow(clippy::too_many_arguments)]
    pub fn update_aurora(
        &mut self,
        w: &Window,
        present: bool,
        settled: bool,
        text: &str,
        font: f32,
        now: f64,
        dt: f32,
        reduced: bool,
    ) -> bool {
        let cfg = config();
        let seconds = |ms: f32| f64::from(cfg.scale_ms(ms)) * 0.001;
        let viewport = f32::from(w.viewport_size().width);
        let max_w = aurora_max_strip_width(viewport);
        let min_w = AURORA_MIN_WIDTH.min(max_w);
        let close_w = AURORA_CLOSE_WIDTH.min(max_w);

        if present {
            if !self.aurora_active || self.aurora_closing {
                let fresh = !self.aurora_active;
                self.aurora_active = true;
                self.aurora_closing = false;
                if reduced {
                    if fresh {
                        self.width.jump(min_w);
                    }
                    self.aurora_presence.jump(1.);
                } else {
                    if fresh {
                        self.width.jump(close_w);
                        self.aurora_presence.jump(0.);
                    }
                    self.aurora_presence
                        .set(now, 1., seconds(AURORA_OPEN_MS), 0., EASE_OUT_STRONG);
                }
            }

            let had_caption = self.cached.is_some();
            if text.is_empty() {
                self.cached = None;
            } else if self
                .cached
                .as_ref()
                .is_none_or(|c| c.text.as_ref() != text || c.font != font)
            {
                let old = self.cached.as_deref();
                let caption = Caption::shape(w, text, font, old, now, true);
                self.cached = Some(Rc::new(caption));
            }
            let first_caption = !had_caption && self.cached.is_some();

            let target_w = self.cached.as_ref().map_or(min_w, |caption| {
                (caption.advance + AURORA_PAD * 2. + font * 2.5).clamp(min_w, max_w)
            });
            let inner_w = (target_w - AURORA_PAD * 2.).max(1.);
            let target_center = self
                .cached
                .as_ref()
                .map_or(0., |caption| ((inner_w - caption.advance) * 0.5).max(0.));

            if reduced {
                self.width.jump(target_w);
            } else {
                self.width.target = target_w;
                self.width.step(dt);
            }
            step_aurora_center(
                &mut self.aurora_center,
                target_center,
                first_caption,
                reduced,
                dt,
            );

            if settled {
                self.aurora_settled_at.get_or_insert(now);
            } else {
                self.aurora_settled_at = None;
            }
        } else if self.aurora_active {
            if reduced {
                self.reset();
                return false;
            }
            if !self.aurora_closing {
                self.aurora_closing = true;
                self.aurora_settled_at = None;
                self.width.target = close_w;
                self.aurora_presence
                    .set(now, 0., seconds(AURORA_CLOSE_MS), 0., EASE_IN);
            }
            self.width.step(dt);
            self.aurora_center.step(dt);
            if !self.aurora_presence.active(now) && self.aurora_presence.value(now) <= 0.001 {
                self.reset();
                return false;
            }
        } else {
            return false;
        }

        // While active (visible or closing), Aurora animates its sheen/transition unless reduced motion is enabled.
        !reduced
    }

    pub fn render_aurora(
        &self,
        w: &Window,
        p: Palette,
        now: f64,
        reduced: bool,
        metrics: CapsuleMetrics,
    ) -> Option<AnyElement> {
        if !self.aurora_active {
            return None;
        }
        let presence = if reduced {
            1.
        } else {
            self.aurora_presence.value(now).clamp(0., 1.)
        };
        if presence <= 0.001 {
            return None;
        }
        let viewport = f32::from(w.viewport_size().width);
        let max_w = aurora_max_strip_width(viewport);
        let width = self.width.value.clamp(AURORA_CLOSE_WIDTH.min(max_w), max_w);
        let left = (viewport - width) * 0.5;
        let caption = self.cached.clone();
        let center_offset = self.aurora_center.value.max(0.);
        let settled_elapsed = self
            .aurora_settled_at
            .map(|start| (now - start).max(0.) as f32);

        let (_, _, _, border_alpha) = aurora_colors(p.dark);
        let top_sheen = linear_gradient(
            180.,
            linear_color_stop(white().opacity(if p.dark { 0.16 } else { 0.22 }), 0.),
            linear_color_stop(white().opacity(0.), 1.),
        );
        let sheen = (!reduced).then(|| {
            let (phase, peak) = if let Some(elapsed) = settled_elapsed {
                let cycle_t = elapsed.rem_euclid(AURORA_POLISH_CYCLE);
                let blurred_at = AURORA_POLISH_BLUR_IN + AURORA_POLISH_BLUR_HOLD;
                if cycle_t >= blurred_at && cycle_t <= blurred_at + AURORA_POLISH_SWEEP {
                    ((cycle_t - blurred_at) / AURORA_POLISH_SWEEP, 0.26)
                } else {
                    (0., 0.)
                }
            } else {
                (((now as f32) / 4.2).fract(), 0.12)
            };
            let band_w = (width * 0.42).clamp(64., 180.);
            let sheen_left = -band_w + (width + band_w * 2.) * phase;
            let lead = linear_gradient(90., linear_color_stop(white().opacity(0.), 0.), linear_color_stop(white().opacity(peak), 1.));
            let trail = linear_gradient(90., linear_color_stop(white().opacity(peak), 0.), linear_color_stop(white().opacity(0.), 1.));
            row()
                .absolute()
                .top_0()
                .bottom_0()
                .left(px(sheen_left))
                .w(px(band_w))
                .child(div().w(px(band_w * 0.5)).h_full().bg(lead))
                .child(div().w(px(band_w * 0.5)).h_full().bg(trail))
        });

        let half_w = (width * 0.5).max(1.);
        let aurora_bottom = (metrics.stage_bottom_pad
            + metrics.siri_pill_height.max(metrics.classic_pill_height)
            + (20. * metrics.scale).round().max(16.))
        .max(AURORA_BOTTOM * metrics.scale.min(1.0));
        let aurora_height = (AURORA_BAND_HEIGHT * metrics.scale).round().max(42.);
        let strip = div()
            .absolute()
            .bottom(px(aurora_bottom))
            .left(px(left))
            .w(px(width))
            .h(px(aurora_height))
            .rounded_full()
            .shadow(aurora_shadows(p.dark))
            .child(
                row()
                    .relative()
                    .size_full()
                    .rounded_full()
                    .overflow_hidden()
                    .border_1()
                    .border_color(white().opacity(border_alpha))
                    .justify_center()
                    .child(aurora_gradient_halves(p.dark, half_w))
                    .child(div().absolute().inset_0().bg(top_sheen))
                    .children(sheen)
                    .when_some(caption, |el, caption| {
                        el.child(
                            div()
                                .relative()
                                .overflow_hidden()
                                .w(px((width - 2. * AURORA_CLIP_PAD).max(1.)))
                                .h_full()
                                .child(
                                    canvas(
                                        |_, _, _| (),
                                        move |track, _, w, _| {
                                            caption.paint_aurora(track, w, now, max_w, center_offset, settled_elapsed, reduced)
                                        },
                                    )
                                    .size_full(),
                                ),
                        )
                    }),
            );

        let dy = if reduced { 0. } else { (1. - presence) * AURORA_RISE_Y };
        let scale = if reduced { 1. } else { 0.58 + 0.42 * presence };
        let opacity = if reduced { 1. } else if self.aurora_closing { presence } else { EASE_OUT.at((presence * 1.45).min(1.)) };
        Some(motion::project(strip, scale, point(px(0.), px(dy)), opacity, false))
    }
}

#[cfg(test)]
mod tests {
    use super::{
        AURORA_BAND_HEIGHT, AURORA_BOTTOM, AURORA_GLOW_BLEED, AURORA_POLISH_CYCLE,
        AURORA_STAGE_HEIGHT, AURORA_TAIL, Spring, TAIL, TYPEWRITER_CATCH_UP_MS,
        TYPEWRITER_MAX_STEP_MS, TranscriptStyle, aurora_band_present, aurora_max_strip_width,
        aurora_polish_focus, aurora_shadows, aurora_stage_width, aurora_visible_progress,
        plan_aurora_birth_delays, step_aurora_center, tail_limit,
    };

    #[test]
    fn aurora_stage_width_scales_with_display_and_clamps_safely() {
        assert_eq!(aurora_stage_width(2560.), 880.);
        assert!((aurora_stage_width(1920.) - 1920. / 2.7).abs() < 0.01);
        assert_eq!(aurora_stage_width(1024.), 460.);
        assert_eq!(aurora_stage_width(360.), 360.);
    }

    #[test]
    fn aurora_shadows_fit_within_stage_bleed_in_light_and_dark() {
        let top_clearance = AURORA_STAGE_HEIGHT - AURORA_BOTTOM - AURORA_BAND_HEIGHT;
        let bottom_clearance = AURORA_BOTTOM;
        for dark in [false, true] {
            for shadow in aurora_shadows(dark) {
                let blur = f32::from(shadow.blur_radius);
                let spread = f32::from(shadow.spread_radius);
                let dx = f32::from(shadow.offset.x).abs();
                let dy = f32::from(shadow.offset.y);
                // GPUI expands each shadow quad by 3σ around the spread-dilated bounds.
                let horizontal_extent = dx + spread + 3.0 * blur;
                let top_extent = -dy + spread + 3.0 * blur;
                let bottom_extent = dy + spread + 3.0 * blur;
                assert!(
                    horizontal_extent <= AURORA_GLOW_BLEED,
                    "dark={dark}: horizontal 3σ extent {horizontal_extent} exceeds bleed {AURORA_GLOW_BLEED}"
                );
                assert!(
                    top_extent <= top_clearance,
                    "dark={dark}: top 3σ extent {top_extent} exceeds clearance {top_clearance}"
                );
                assert!(
                    bottom_extent <= bottom_clearance,
                    "dark={dark}: bottom 3σ extent {bottom_extent} exceeds clearance {bottom_clearance}"
                );
                for screen_w in [2560., 1920., 1440., 1024., 360.] {
                    let stage_w = aurora_stage_width(screen_w);
                    let max_w = aurora_max_strip_width(stage_w);
                    let side_margin = (stage_w - max_w) * 0.5;
                    assert!(
                        side_margin >= horizontal_extent,
                        "dark={dark}, screen_w={screen_w}: side margin {side_margin} < {horizontal_extent}"
                    );
                }
            }
        }
    }

    #[test]
    fn aurora_band_presence_waits_for_mic_and_hides_on_terminal_or_suppressed_states() {
        assert!(!aurora_band_present(true, false, false, false, "recording", true));
        assert!(aurora_band_present(true, false, false, false, "recording", false));
        assert!(aurora_band_present(true, false, false, false, "transcribing", false));
        assert!(aurora_band_present(true, false, false, false, "polishing", false));
        assert!(!aurora_band_present(true, false, false, false, "completed", false));
        assert!(!aurora_band_present(true, false, false, false, "cancelled", false));
        assert!(!aurora_band_present(true, false, false, false, "error", false));
        assert!(!aurora_band_present(false, false, false, false, "recording", false));
        assert!(!aurora_band_present(true, true, false, false, "recording", false));
        assert!(!aurora_band_present(true, false, true, false, "recording", false));
        assert!(!aurora_band_present(true, false, false, true, "recording", false));
    }

    #[test]
    fn aurora_birth_delays_stagger_new_glyphs_in_order_and_keep_retained_at_zero() {
        assert!(plan_aurora_birth_delays(&[]).is_empty());
        assert_eq!(plan_aurora_birth_delays(&[false, false]), vec![0., 0.]);
        assert_eq!(plan_aurora_birth_delays(&[false, true]), vec![0., 0.]);
        assert_eq!(
            plan_aurora_birth_delays(&[false, true, true, true]),
            vec![0., 0., TYPEWRITER_MAX_STEP_MS, TYPEWRITER_MAX_STEP_MS * 2.]
        );
        let many = plan_aurora_birth_delays(&[true; 20]);
        assert_eq!(many[0], 0.);
        assert!(many[1] > 0. && many[1] < TYPEWRITER_MAX_STEP_MS);
        assert!(many.windows(2).all(|pair| pair[1] > pair[0]));
        assert!(*many.last().unwrap() <= TYPEWRITER_CATCH_UP_MS);
        let mixed = plan_aurora_birth_delays(&[true, false, true]);
        assert_eq!(mixed[0], 0.);
        assert_eq!(mixed[1], 0.);
        assert!(mixed[2] > mixed[0]);
    }

    #[test]
    fn aurora_birth_delays_cap_large_bursts_within_catch_up_budget() {
        for count in [50usize, 160, 320] {
            let delays = plan_aurora_birth_delays(&vec![true; count]);
            assert_eq!(delays.len(), count);
            assert_eq!(delays[0], 0.);
            assert!(delays.windows(2).all(|pair| pair[1] > pair[0]));
            let last = *delays.last().unwrap();
            assert!(
                last <= TYPEWRITER_CATCH_UP_MS,
                "burst of {count} graphemes lasted {last}ms, exceeding {TYPEWRITER_CATCH_UP_MS}ms"
            );
        }

        let mut mixed = vec![false; 40];
        mixed.extend(std::iter::repeat_n(true, 160));
        let delays = plan_aurora_birth_delays(&mixed);
        assert!(delays[..40].iter().all(|&d| d == 0.));
        assert_eq!(delays[40], 0.);
        assert!(delays[40..].windows(2).all(|pair| pair[1] > pair[0]));
        assert!(*delays.last().unwrap() <= TYPEWRITER_CATCH_UP_MS);
    }

    #[test]
    fn aurora_polish_focus_softens_then_sweeps_left_to_right() {
        let (a0, s0) = aurora_polish_focus(0.0, 0.0);
        assert!((a0 - 1.0).abs() < 1e-4);
        assert!((s0 - 1.0).abs() < 1e-4);

        let (a_soft, s_soft) = aurora_polish_focus(0.0, 0.50);
        assert!(a_soft < 0.60);
        assert!(s_soft > 1.04);

        // During left-to-right sweep, earlier visible x-positions regain focus before later ones.
        let (a_left, _) = aurora_polish_focus(0.0, 0.90);
        let (a_right, _) = aurora_polish_focus(1.0, 0.90);
        assert!(a_left > a_right);

        // At end of cycle, all glyphs rest sharp again.
        let (a_end, s_end) = aurora_polish_focus(1.0, AURORA_POLISH_CYCLE - 0.05);
        assert!((a_end - 1.0).abs() < 1e-4);
        assert!((s_end - 1.0).abs() < 1e-4);
    }

    #[test]
    fn aurora_visible_progress_syncs_overflowing_text_with_sheen() {
        let bleed = 12.;
        let visible = 500.;
        // Even when long overflowing text pushes earlier clusters off-screen left,
        // the leftmost visible glyph starts at progress 0.0 and focuses with the leading sheen.
        let left_visible = aurora_visible_progress(bleed, bleed, visible);
        let mid_visible = aurora_visible_progress(bleed + visible * 0.5, bleed, visible);
        let right_visible = aurora_visible_progress(bleed + visible, bleed, visible);
        assert_eq!(left_visible, 0.0);
        assert!((mid_visible - 0.5).abs() < 1e-5);
        assert_eq!(right_visible, 1.0);
        assert_eq!(aurora_visible_progress(-120., bleed, visible), 0.0);
        assert_eq!(aurora_visible_progress(bleed + visible + 40., bleed, visible), 1.0);

        // Early in the sweep (t = 0.75s, just 0.20s after blurred_at = 0.55s),
        // the leftmost visible glyph is already focusing while the midpoint and right edge lag behind.
        let (a_left, _) = aurora_polish_focus(left_visible, 0.75);
        let (a_mid, _) = aurora_polish_focus(mid_visible, 0.75);
        let (a_right, _) = aurora_polish_focus(right_visible, 0.75);
        assert!(a_left > a_mid);
        assert!(a_mid >= a_right);
        assert!(a_left > 0.70);
    }

    #[test]
    fn aurora_center_snaps_on_first_caption_and_springs_on_updates() {
        let mut center = Spring::new(0., 260., 34., 1.);
        // Empty strip stays at 0.
        step_aurora_center(&mut center, 0., false, false, 1. / 60.);
        assert_eq!(center.value, 0.);

        // First non-empty caption snaps straight to target_center instead of sliding from flush-right.
        step_aurora_center(&mut center, 32., true, false, 1. / 60.);
        assert_eq!(center.value, 32.);
        assert_eq!(center.target, 32.);
        assert!(!center.active());

        // Subsequent caption updates spring smoothly toward the new center offset.
        step_aurora_center(&mut center, 12., false, false, 1. / 60.);
        assert!(center.value < 32. && center.value > 12.);
        assert!(center.active());
    }

    #[test]
    fn tail_limit_preserves_default_and_widens_aurora() {
        assert_eq!(tail_limit(TranscriptStyle::Default), TAIL);
        assert_eq!(tail_limit(TranscriptStyle::Aurora), AURORA_TAIL);
        const { assert!(AURORA_TAIL > TAIL) };
    }
}
