//! Statistics roll in tabular columns. Deliberately use live() for clocks,
//! level meters and anything updated more often than once per second.
use super::Palette;
use crate::{
    access,
    motion::{self, EASE_OUT_STRONG},
    widgets::{HoverExt, TABULAR, dp},
};
use gpui::{
    App, Div, ElementId, Font, FontWeight, Hsla, IntoElement, PaintTransform, Pixels, Point,
    RenderOnce, ShapedLine, SharedString, Window, canvas, div, point, prelude::*, px, size,
};
use std::{
    cmp::Ordering,
    rc::Rc,
    time::{Duration, Instant},
};

const ROLL_MS: f32 = 300.;
const CASCADE_MS: f32 = 18.;
const FADE_MS: f32 = 200.;

#[derive(Clone, Copy, Debug, PartialEq)]
enum Change {
    Up,
    Down,
    CrossFade,
}

/// Compare digits without converting rounded or localized numbers to floats.
/// Different units, decimal precision or separators change the format. The
/// leading digit run may grow/shrink on a carry (e.g. 99.9% to 100.0%).
fn change(previous: &str, next: &str) -> Change {
    fn split(value: &str) -> (&str, &str, String) {
        let start = value
            .find(|ch: char| ch.is_ascii_digit())
            .unwrap_or(value.len());
        let (prefix, number) = value.split_at(start);
        let format = number.trim_start_matches(|ch: char| ch.is_ascii_digit());
        let digits = number.chars().filter(char::is_ascii_digit).collect();
        (prefix, format, digits)
    }
    let (old_prefix, old_format, a) = split(previous);
    let (prefix, format, b) = split(next);
    let mask = |ch: char| if ch.is_ascii_digit() { '#' } else { ch };
    if prefix != old_prefix
        || a.is_empty()
        || b.is_empty()
        || !old_format.chars().map(mask).eq(format.chars().map(mask))
    {
        return Change::CrossFade;
    }
    let a = a.trim_start_matches('0');
    let b = b.trim_start_matches('0');
    let order = (b.len(), b).cmp(&(a.len(), a));
    match (order, prefix.contains(['-', '−'])) {
        (Ordering::Greater, false) | (Ordering::Less, true) => Change::Up,
        (Ordering::Less, false) | (Ordering::Greater, true) => Change::Down,
        (Ordering::Equal, _) => Change::CrossFade,
    }
}

#[derive(Clone)]
struct Glyph {
    line: ShapedLine,
    /// Right-to-left digit position. None means punctuation or a unit.
    place: Option<usize>,
    x: f32,
    /// Displacement in line heights. Positive moves towards the bottom.
    y: f32,
    alpha: f32,
}

#[derive(Default)]
struct Face {
    width: f32,
    glyphs: Vec<Glyph>,
}

impl Face {
    fn layout(text: &str, mut shape: impl FnMut(&str) -> (ShapedLine, f32)) -> Self {
        let mut face = Self::default();
        let mut digits = text.bytes().filter(u8::is_ascii_digit).count();
        let mut rest = text;
        while !rest.is_empty() {
            let digit = rest.as_bytes()[0].is_ascii_digit();
            let len = if digit {
                1
            } else {
                rest.find(|ch: char| ch.is_ascii_digit())
                    .unwrap_or(rest.len())
            };
            let (token, tail) = rest.split_at(len);
            let (line, width) = shape(token);
            let place = digit.then(|| {
                digits -= 1;
                digits
            });
            face.glyphs.push(Glyph {
                x: face.width + (width - f32::from(line.width)) * 0.5,
                line,
                place,
                y: 0.,
                alpha: 1.,
            });
            face.width += width;
            rest = tail;
        }
        face
    }

    fn paint(&self, origin: Point<Pixels>, height: Pixels, w: &mut Window, cx: &mut App) {
        for glyph in &self.glyphs {
            let at = origin + point(px(glyph.x), height * glyph.y);
            let transform = (glyph.alpha < 1.)
                .then(|| PaintTransform::new(origin, size(1., 1.), Point::default(), glyph.alpha));
            w.with_paint_transform(transform, |w| {
                let _ = glyph.line.paint(at, height, w, cx);
            });
        }
    }
}

struct Transition {
    from: Rc<Face>,
    kind: Change,
    start: Instant,
    end: Instant,
    cascade: bool,
}

impl Transition {
    fn progress(&self, now: Instant, place: usize) -> f32 {
        let elapsed = now.saturating_duration_since(self.start).as_secs_f32();
        let duration = (self.end - self.start).as_secs_f32();
        let delay = if self.cascade {
            duration * (CASCADE_MS / ROLL_MS) * place.min(5) as f32
        } else {
            0.
        };
        EASE_OUT_STRONG.at(((elapsed - delay) / (duration - delay)).clamp(0., 1.))
    }

    fn sample(&self, target: &Face, now: Instant) -> Face {
        let t = self.progress(now, 0);
        let width = self.from.width + (target.width - self.from.width) * t;
        let mut glyphs = Vec::with_capacity(self.from.glyphs.len() + target.glyphs.len());
        if self.kind == Change::CrossFade {
            for (face, weight) in [(self.from.as_ref(), 1. - t), (target, t)] {
                for glyph in &face.glyphs {
                    let alpha = glyph.alpha * weight;
                    if alpha > 0.001 {
                        glyphs.push(Glyph {
                            alpha,
                            ..glyph.clone()
                        });
                    }
                }
            }
            return Face { width, glyphs };
        }

        let sign = if self.kind == Change::Up { 1. } else { -1. };
        let mut literals = self.from.glyphs.iter().filter(|g| g.place.is_none());
        for next in &target.glyphs {
            let Some(place) = next.place else {
                let x = literals.next().map_or(next.x, |g| g.x + (next.x - g.x) * t);
                glyphs.push(Glyph { x, ..next.clone() });
                continue;
            };
            let f = self.progress(now, place);
            let x = next.x + width - target.width;
            let prior = self.from.glyphs.iter().filter(|g| g.place == Some(place));
            let returning = prior.clone().find(|g| g.line.text == next.line.text);
            // Continue from the actually painted pair, including a direction
            // reversal. Introduce a new digit just beyond the last visible one.
            let travel = returning.map_or_else(
                || sign * (1. + prior.clone().map(|g| sign * g.y).fold(0., f32::max)),
                |g| g.y,
            );
            for glyph in prior {
                let y = glyph.y - travel * f;
                if y.abs() < 1. {
                    glyphs.push(Glyph {
                        x,
                        y,
                        ..glyph.clone()
                    });
                }
            }
            let y = travel * (1. - f);
            if returning.is_none() && y.abs() < 1. {
                glyphs.push(Glyph {
                    x,
                    y,
                    ..next.clone()
                });
            }
        }
        // A carry in reverse can remove one or more leading columns.
        let places = target.glyphs.iter().filter(|g| g.place.is_some()).count();
        for old in &self.from.glyphs {
            if let Some(place) = old.place
                && place >= places
            {
                let y = old.y - sign * self.progress(now, place);
                if y.abs() < 1. {
                    glyphs.push(Glyph {
                        x: old.x + width - self.from.width,
                        y,
                        ..old.clone()
                    });
                }
            }
        }
        Face { width, glyphs }
    }
}

struct Counter {
    text: SharedString,
    target: Rc<Face>,
    transition: Option<Transition>,
}

impl Counter {
    fn new(text: SharedString, face: Face) -> Self {
        Self {
            text,
            target: Rc::new(face),
            transition: None,
        }
    }

    fn frame(&mut self, now: Instant) -> Rc<Face> {
        if let Some(transition) = &self.transition
            && now < transition.end
        {
            return Rc::new(transition.sample(&self.target, now));
        }
        self.transition = None;
        self.target.clone()
    }

    fn update(&mut self, text: SharedString, face: Face, now: Instant, reduced: bool) {
        if reduced {
            *self = Self::new(text, face);
            return;
        }
        if text == self.text {
            return;
        }
        let from = self.frame(now);
        let mut kind = change(&self.text, &text);
        if self
            .transition
            .as_ref()
            .is_some_and(|t| t.kind == Change::CrossFade)
        {
            kind = Change::CrossFade;
        }
        let duration_ms = if kind == Change::CrossFade {
            FADE_MS
        } else {
            ROLL_MS
        };
        // Retarget in place: no queued values, new delay or extended deadline.
        let end = self.transition.as_ref().map_or_else(
            || now + Duration::from_secs_f32(motion::config().scale_ms(duration_ms) * 0.001),
            |t| t.end,
        );
        self.transition = Some(Transition {
            from,
            kind,
            start: now,
            end,
            cascade: self.transition.is_none(),
        });
        self.text = text;
        self.target = Rc::new(face);
    }
}

struct State {
    font: Font,
    size: Pixels,
    color: Hsla,
    counter: Counter,
}

/// Give each statistic a stable id independent of the selected time range.
#[derive(IntoElement)]
pub struct OdometerNumber {
    id: ElementId,
    palette: Palette,
    text: SharedString,
    size: f32,
    weight: FontWeight,
    color: Hsla,
    exact: Option<SharedString>,
}

impl OdometerNumber {
    pub fn new(
        id: impl Into<ElementId>,
        palette: Palette,
        text: impl Into<SharedString>,
        size: f32,
        color: Hsla,
    ) -> Self {
        Self {
            id: id.into(),
            palette,
            text: text.into(),
            size,
            color,
            weight: FontWeight::NORMAL,
            exact: None,
        }
    }

    pub fn font_weight(mut self, weight: FontWeight) -> Self {
        self.weight = weight;
        self
    }

    /// Pair a compact display value with its exact hover and accessible value.
    pub fn exact(mut self, value: impl Into<SharedString>) -> Self {
        let value = value.into();
        self.exact = (value != self.text).then_some(value);
        self
    }

    /// A locked, tabular, non-animated live counter. No frame state or timers.
    pub fn live(
        p: Palette,
        text: impl Into<SharedString>,
        widest: impl Into<SharedString>,
        size: f32,
        color: Hsla,
    ) -> Div {
        p.locked_numeric(text, widest, size, color)
    }
}

impl RenderOnce for OdometerNumber {
    fn render(self, w: &mut Window, _: &mut App) -> impl IntoElement {
        let now = Instant::now();
        let reduced = crate::capsule::reduced_motion() || crate::capsule::transitions_disabled();
        let text = if self.text.contains(['\n', '\r']) {
            SharedString::from(self.text.replace(['\n', '\r'], " "))
        } else {
            self.text
        };
        let mut style = w.text_style();
        style.font_family = self.palette.fonts.numbers.into();
        style.font_features = TABULAR.clone();
        style.font_weight = self.weight;
        style.color = self.color;
        let size = dp(self.size).to_pixels(w.rem_size());
        let font = style.font();
        let frame = w.with_global_id(self.id, |id, w| {
            w.with_element_state(id, |prior: Option<State>, w| {
                let layout = || {
                    let shape = |s: &str| {
                        w.text_system().shape_line(
                            SharedString::new(s),
                            size,
                            &[style.to_run(s.len())],
                            None,
                        )
                    };
                    // Some selectable fonts have no tnum feature. Equal cells
                    // keep every digit aligned even when that fallback is used.
                    let digits: [ShapedLine; 10] = std::array::from_fn(|i| shape(&i.to_string()));
                    let digit_width = digits.iter().map(|d| f32::from(d.width)).fold(0., f32::max);
                    Face::layout(&text, |token| {
                        if token.as_bytes()[0].is_ascii_digit() {
                            let index = usize::from(token.as_bytes()[0] - b'0');
                            (digits[index].clone(), digit_width)
                        } else {
                            let line = shape(token);
                            let width = line.width.into();
                            (line, width)
                        }
                    })
                };
                let mut state = match prior {
                    Some(mut state)
                        if state.font == font
                            && state.size == size
                            && state.color == self.color =>
                    {
                        if state.counter.text != text {
                            state.counter.update(text.clone(), layout(), now, reduced);
                        }
                        state
                    }
                    _ => State {
                        font,
                        size,
                        color: self.color,
                        counter: Counter::new(text.clone(), layout()),
                    },
                };
                if reduced {
                    state.counter.transition = None;
                }
                let frame = state.counter.frame(now);
                if state.counter.transition.is_some() {
                    w.request_animation_frame();
                }
                (frame, state)
            })
        });
        // Keep the painted value discoverable even when the tooltip adds precision.
        access::text_with_description(div(), &text, false, self.exact.as_ref())
            .relative()
            .w(px(frame.width))
            .h(dp(self.size * 1.45))
            .flex_shrink_0()
            .overflow_hidden()
            .child(
                canvas(
                    |_, _, _| (),
                    move |bounds, _, w, cx| frame.paint(bounds.origin, bounds.size.height, w, cx),
                )
                .size_full(),
            )
            .when_some(self.exact, |d, value| d.hover_label(value))
    }
}

#[cfg(test)]
mod tests {
    use super::{
        Change, Counter, Duration, Face, Glyph, Instant, OdometerNumber, Palette, ShapedLine,
        change,
    };
    use gpui::{FontWeight, Styled};

    fn face(value: &str) -> Face {
        Face::layout(value, |token| {
            let mut line = ShapedLine::default();
            line.text = token.to_owned().into();
            (
                line,
                if token.as_bytes()[0].is_ascii_digit() {
                    10.
                } else {
                    token.len() as f32 * 6.
                },
            )
        })
    }

    fn animate(a: &'static str, b: &'static str, t: Instant) -> Counter {
        let mut c = Counter::new(a.into(), face(a));
        c.update(b.into(), face(b), t, false);
        c
    }

    fn find<'a>(face: &'a Face, label: &str) -> &'a Glyph {
        face.glyphs
            .iter()
            .find(|g| g.line.text.as_str() == label)
            .unwrap()
    }

    #[test]
    fn direction_uses_the_full_number_not_individual_digit_order() {
        assert_eq!(change("49", "50"), Change::Up);
        assert_eq!(change("9", "10"), Change::Up);
        assert_eq!(change("100.0%", "99.9%"), Change::Down);
        assert_eq!(change("-15ms", "-16ms"), Change::Down);
        assert_eq!(change("−12.0%", "−11.9%"), Change::Up);
        assert_eq!(change("1,203,999", "1,204,000"), Change::Up);
        assert_eq!(change("9,7 s", "9,3 s"), Change::Down);
        assert_eq!(change("000099", "000100"), Change::Up);
        assert_eq!(
            change("18446744073709551616", "18446744073709551615"),
            Change::Down
        );
        for (a, b) in [
            ("59s", "1m"),
            ("980", "1.2K"),
            ("1K", "1M"),
            ("1.0", "1.00"),
            ("—", "25%"),
        ] {
            assert_eq!(change(a, b), Change::CrossFade);
        }
    }

    #[test]
    fn unchanged_columns_and_literals_are_stationary_during_a_right_to_left_cascade() {
        let t = Instant::now();
        let mut c = animate("1,249ms", "1,250ms", t);
        let early = c.frame(t + Duration::from_millis(10));
        for glyph in ["1", ",", "2", "4", "ms"] {
            assert_eq!(find(&early, glyph).y, 0.);
        }
        assert!(find(&early, "9").y < 0.);
        assert!(find(&early, "0").y > 0.);
        let later = c.frame(t + Duration::from_millis(70));
        assert!(find(&later, "4").y < 0.);
        assert!(find(&later, "5").y > 0.);
        assert!(find(&later, "9").y < find(&later, "4").y);
        for literal in [",", "ms"] {
            assert_eq!(find(&early, literal).x, find(&later, literal).x);
            assert_eq!(find(&later, literal).alpha, 1.);
        }
        let settled = c.frame(t + Duration::from_millis(301));
        assert_eq!(settled.glyphs.len(), 6);
        assert!(c.transition.is_none());
    }

    #[test]
    fn decrease_moves_old_glyph_down_and_replacement_up_from_above() {
        let t = Instant::now();
        let mut c = animate("78%", "73%", t);
        let frame = c.frame(t + Duration::from_millis(50));
        assert!(find(&frame, "8").y > 0.);
        assert!(find(&frame, "3").y < 0.);
        assert_eq!(find(&frame, "7").y, 0.);
        assert_eq!(find(&frame, "%").y, 0.);
    }

    #[test]
    fn format_transition_fades_in_place_and_glides_to_the_measured_width() {
        let t = Instant::now();
        for (old, new) in [("980", "1.2K"), ("59s", "1m"), ("1.2M", "950")] {
            let mut c = animate(old, new, t);
            let old_w = face(old).width;
            let new_w = face(new).width;
            let mut previous = old_w;
            for tick in 1..20 {
                let frame = c.frame(t + Duration::from_millis(tick * 10));
                assert!(
                    frame
                        .glyphs
                        .iter()
                        .all(|g| g.y == 0. && (0. ..=1.).contains(&g.alpha))
                );
                assert!((frame.width - new_w).abs() <= (previous - new_w).abs() + 0.001);
                if tick == 2 {
                    assert!(frame.width > old_w.min(new_w) && frame.width < old_w.max(new_w));
                    assert!(frame.glyphs.iter().all(|g| g.alpha > 0. && g.alpha < 1.));
                }
                previous = frame.width;
            }
            assert_eq!(c.frame(t + Duration::from_millis(201)).width, new_w);
        }
    }

    #[test]
    fn mid_roll_updates_reuse_the_painted_frame_and_finish_at_the_original_deadline() {
        let t = Instant::now();
        let mut c = animate("17", "18", t);
        let deadline = c.transition.as_ref().unwrap().end;
        for (ms, value) in [(32, "19"), (64, "18"), (95, "21"), (151, "12"), (238, "13")] {
            let now = t + Duration::from_millis(ms);
            let before = c.frame(now);
            c.update(value.into(), face(value), now, false);
            let after = c.frame(now);
            assert_eq!(c.transition.as_ref().unwrap().end, deadline);
            assert_eq!(before.width, after.width);
            for glyph in &before.glyphs {
                assert!(after.glyphs.iter().any(|g| g.place == glyph.place
                    && g.line.text == glyph.line.text
                    && (g.y - glyph.y).abs() < 0.0001));
            }
            assert!(after.glyphs.len() <= 4);
        }
        assert_eq!(c.frame(deadline).glyphs.len(), 2);
        assert_eq!(c.text.as_str(), "13");
        assert!(c.transition.is_none());
    }

    #[test]
    fn rapid_unit_changes_do_not_extend_the_fade_or_jump_in_width() {
        let t = Instant::now();
        let mut c = animate("980", "1.2K", t);
        let now = t + Duration::from_millis(50);
        let width = c.frame(now).width;
        let deadline = c.transition.as_ref().unwrap().end;
        c.update("1M".into(), face("1M"), now, false);
        assert_eq!(c.frame(now).width, width);
        assert_eq!(c.frame(deadline).width, face("1M").width);
        assert!(c.transition.is_none());
    }

    #[test]
    fn reduced_motion_jumps_to_final_and_live_counters_are_non_shrinking() {
        let t = Instant::now();
        let mut c = animate("9", "10", t);
        c.update(
            "12s".into(),
            face("12s"),
            t + Duration::from_millis(50),
            true,
        );
        assert!(c.transition.is_none());
        assert_eq!(c.frame(t).width, face("12s").width);
        let p = Palette::new(false);
        let mut live = OdometerNumber::live(p, "0:01", "9:59", 16., p.ink);
        assert_eq!(live.style().flex_shrink, Some(0.));
        let stat = OdometerNumber::new("count", p, "1K", 22., p.ink)
            .font_weight(FontWeight::MEDIUM)
            .exact("1,000");
        assert_eq!(stat.exact.unwrap().as_str(), "1,000");
        assert!(
            OdometerNumber::new("count", p, "12", 22., p.ink)
                .exact("12")
                .exact
                .is_none()
        );
    }
}
