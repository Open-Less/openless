use super::panel::shadow;
use crate::ui::StreamingTextBuffer;
use crate::widgets::{Palette, row};
use crate::window_manager::CapsuleMetrics;
use gpui::{prelude::*, *};
use openless_capsule::motion::Spring;
use std::{cell::Cell, rc::Rc, time::Instant};
use unicode_segmentation::UnicodeSegmentation;

const MIN: f32 = 72.;
const MAX: f32 = 440.;
const PAD: f32 = 18.;
const CLIP_PAD: f32 = 8.;
pub(super) const TAIL: usize = 64;
struct Glyph {
    font: FontId,
    id: GlyphId,
    emoji: bool,
    x: f32,
    y: Pixels,
    cluster: usize,
}

struct Cluster {
    byte: usize,
    opacity: Cell<f32>,
    target: f32,
}

fn reveal_clusters(
    stream: &mut StreamingTextBuffer,
    text: SharedString,
    clusters: &[Cluster],
    now: Instant,
    reduced: bool,
) -> bool {
    stream.set_text(text, now);
    let active = stream.advance(now, reduced);
    for cluster in clusters {
        // A rolling tail can move a retained grapheme to a new byte offset.
        // Never dim it while the pacing buffer catches up to the new suffix.
        if cluster.opacity.get() < 1. {
            let opacity = stream.opacity_at(cluster.byte, now);
            cluster.opacity.set(cluster.opacity.get().max(opacity));
        }
    }
    active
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
    fn shape(w: &Window, text: &str, font: f32, old: Option<&Self>, now: f64) -> Self {
        let mut style = w.text_style();
        style.font_weight = FontWeight::MEDIUM;
        let text = SharedString::from(text.to_owned());
        let shaped =
            w.text_system()
                .shape_line(text.clone(), px(font), &[style.to_run(text.len())], None);
        let units: Vec<_> = text.grapheme_indices(true).collect();
        let previous = match_clusters(old.map_or("", |v| v.text.as_ref()), &units, TAIL);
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
        let clusters = previous
            .into_iter()
            .enumerate()
            .map(|(i, prior)| {
                let retained = prior.and_then(|index| old?.clusters.get(index));
                Cluster {
                    byte: units[i].0,
                    target: left(i) - advance,
                    opacity: Cell::new(retained.map_or(0., |c| c.opacity.get())),
                }
            })
            .collect();
        let displacement = slide.slow.abs() + slide.fast.abs();
        let until = now + 0.1 * f64::from((displacement * 50.).max(1.)).ln();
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
            let mut alpha = c.opacity.get();
            if overflow {
                let center = f32::from(x - track.left()) + self.font * 0.45;
                alpha *= ((center - bleed + offset) / 22.).clamp(0., 1.);
            }
            if alpha <= 0. {
                continue;
            }
            let origin = point(x, baseline + glyph.y);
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
}

pub(super) struct Rail {
    stream: StreamingTextBuffer,
    cached: Option<Rc<Caption>>,
    width: Spring,
    right: Spring,
    width_at: Option<(f64, f32)>,
    right_at: Option<(f64, f32)>,
}
impl Default for Rail {
    fn default() -> Self {
        Self {
            stream: StreamingTextBuffer::default(),
            cached: None,
            width: Spring::new(MIN, 330., 40., 0.9),
            right: Spring::new(MIN * 0.5, 180., 27., 1.),
            width_at: None,
            right_at: None,
        }
    }
}

impl Rail {
    pub fn reset(&mut self) {
        if self.cached.is_some() {
            *self = Self::default()
        }
    }

    fn reveal(&mut self, reduced: bool) -> bool {
        let Some(caption) = &self.cached else {
            self.stream = StreamingTextBuffer::default();
            return false;
        };
        reveal_clusters(
            &mut self.stream,
            caption.text.clone(),
            &caption.clusters,
            Instant::now(),
            reduced,
        )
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
        if self
            .cached
            .as_ref()
            .is_none_or(|c| c.text.as_ref() != text || c.font != font)
        {
            let old = self.cached.as_deref();
            let caption = Caption::shape(w, text, font, old, now);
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
        let revealing = self.reveal(reduced);
        !reduced
            && (revealing
                || self.width_at.is_some()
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
            .border_color(p.line_strong())
            .shadow(vec![shadow(p.dark)])
            .bg(p.bg)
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
}

#[cfg(test)]
mod tests {
    #[test]
    fn live_rails_hold_layout_and_only_fade_arrivals_even_on_rolling_tails() {
        use super::{Cluster, StreamingTextBuffer, match_clusters, reveal_clusters};
        use std::{
            cell::Cell,
            time::{Duration, Instant},
        };
        use unicode_segmentation::UnicodeSegmentation;

        let mut stream = StreamingTextBuffer::default();
        let now = Instant::now();
        for (text, old) in [("听写👩‍💻完成", "听写👩‍💻"), ("写👩‍💻完成了", "听写👩‍💻完成")]
        {
            let units = text.grapheme_indices(true).collect::<Vec<_>>();
            let matched = match_clusters(old, &units, 5);
            let clusters = units
                .iter()
                .zip(matched)
                .enumerate()
                .map(|(index, ((byte, _), prior))| Cluster {
                    byte: *byte,
                    opacity: Cell::new(if prior.is_some() { 1. } else { 0. }),
                    target: index as f32,
                })
                .collect::<Vec<_>>();
            assert!(reveal_clusters(
                &mut stream,
                text.into(),
                &clusters,
                now,
                false
            ));
            assert_eq!(clusters[0].opacity.get(), 1.);
            assert_eq!(clusters.last().unwrap().opacity.get(), 0.);
            let mid = now + Duration::from_millis(100);
            assert!(reveal_clusters(
                &mut stream,
                text.into(),
                &clusters,
                mid,
                false
            ));
            let alpha = clusters.last().unwrap().opacity.get();
            assert!(alpha > 0. && alpha < 1.);
            assert!(!reveal_clusters(
                &mut stream,
                text.into(),
                &clusters,
                mid,
                true
            ));
            assert!(
                clusters
                    .iter()
                    .enumerate()
                    .all(|(index, c)| c.target == index as f32 && c.opacity.get() == 1.)
            );
        }
    }
}
