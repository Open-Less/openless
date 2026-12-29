//! Short, bounded pacing for a streamed transcript or completion. The whole
//! incoming string participates in layout. Reveals only change text opacity.
use crate::{access, motion::EASE_OUT_STRONG, widgets::dp};
use gpui::{
    App, Div, ElementId, HighlightStyle, Hsla, IntoElement, RenderOnce, SharedString,
    StyleRefinement, Styled, StyledText, Window, div, prelude::*,
};
use std::{
    collections::VecDeque,
    ops::Range,
    time::{Duration, Instant},
};
use unicode_segmentation::UnicodeSegmentation;

const LEAD: Duration = Duration::from_millis(16);
const TICK: Duration = Duration::from_millis(24);
const STEPS: usize = 4;
const FADE: Duration = Duration::from_millis(120);

struct Reveal {
    bytes: Range<usize>,
    at: Instant,
}

impl Reveal {
    fn opacity(&self, now: Instant) -> f32 {
        let elapsed = now.saturating_duration_since(self.at).as_secs_f32();
        EASE_OUT_STRONG.at((elapsed / FADE.as_secs_f32()).clamp(0., 1.))
    }
}

/// Drive with append-only deltas via push(), or revision-capable full
/// snapshots via set_text(). Times are supplied by the caller for replay.
#[derive(Default)]
pub struct StreamingTextBuffer {
    text: SharedString,
    visible: usize,
    pending: VecDeque<usize>,
    next: Option<Instant>,
    steps: usize,
    fading: VecDeque<Reveal>,
}

impl StreamingTextBuffer {
    pub fn push(&mut self, delta: &str, now: Instant) {
        if !delta.is_empty() {
            self.set_text(format!("{}{delta}", self.text), now);
        }
    }

    pub fn set_text(&mut self, text: impl Into<SharedString>, now: Instant) {
        let text = text.into();
        if self.text == text {
            return;
        }
        self.advance(now, false);
        // A revised transcript can retract part of a word. Never leave a
        // byte index or a fading range inside the replacement grapheme.
        if !text.starts_with(self.visible()) {
            self.visible = self
                .visible()
                .graphemes(true)
                .zip(text.graphemes(true))
                .take_while(|(a, b)| a == b)
                .map(|(s, _)| s.len())
                .sum();
            self.fading.retain_mut(|span| {
                span.bytes.end = span.bytes.end.min(self.visible);
                !span.bytes.is_empty()
            });
        } else if self.visible > 0 && self.visible < text.len() {
            // Combining marks, flags and ZWJ emoji may straddle two packets.
            let last = self.visible().grapheme_indices(true).next_back().unwrap().0;
            let end = last + text[last..].graphemes(true).next().unwrap().len();
            if let Some(span) = self.fading.back_mut()
                && span.bytes.end == self.visible
            {
                span.bytes.end = end;
            }
            self.visible = end;
        }
        self.text = text;
        self.pending.clear();
        self.pending.extend(
            self.text[self.visible..]
                .grapheme_indices(true)
                .map(|(i, grapheme)| self.visible + i + grapheme.len()),
        );
        if self.pending.is_empty() {
            self.next = None;
        } else if self.next.is_none() {
            self.next = Some(now + LEAD);
            self.steps = STEPS;
        }
    }

    pub fn visible(&self) -> &str {
        &self.text[..self.visible]
    }

    /// Opacity for a custom-shaped glyph at a UTF-8 byte offset. Call
    /// advance once before painting so every glyph sees the same frame.
    pub(crate) fn opacity_at(&self, byte: usize, now: Instant) -> f32 {
        if byte >= self.visible {
            return 0.;
        }
        self.fading
            .iter()
            .find(|reveal| reveal.bytes.contains(&byte))
            .map_or(1., |reveal| reveal.opacity(now))
    }

    /// Flush a final response immediately, also used for reduced motion.
    pub fn finish(&mut self) {
        self.visible = self.text.len();
        self.next = None;
        self.pending.clear();
        self.fading.clear();
    }

    /// Returns whether another frame is needed. A burst drains within 88 ms.
    /// New packets share the scheduled tick rather than extending the delay.
    pub fn advance(&mut self, now: Instant, reduced_motion: bool) -> bool {
        if reduced_motion {
            self.finish();
            return false;
        }
        while let Some(at) = self.next
            && now >= at
        {
            let count = self.pending.len().div_ceil(self.steps);
            let end = self.pending[count - 1];
            self.pending.drain(..count);
            self.fading.push_back(Reveal {
                bytes: self.visible..end,
                at,
            });
            self.visible = end;
            self.steps -= 1;
            self.next = (!self.pending.is_empty()).then_some(at + TICK);
        }
        while self
            .fading
            .front()
            .is_some_and(|r| now.saturating_duration_since(r.at) >= FADE)
        {
            self.fading.pop_front();
        }
        self.next.is_some() || !self.fading.is_empty()
    }

    fn highlights(
        &self,
        now: Instant,
    ) -> impl Iterator<Item = (Range<usize>, HighlightStyle)> + '_ {
        let fade = |factor| HighlightStyle {
            fade_out: Some(factor),
            ..Default::default()
        };
        self.fading
            .iter()
            .map(move |reveal| (reveal.bytes.clone(), fade(1. - reveal.opacity(now))))
            .chain(
                (self.visible < self.text.len()).then(|| (self.visible..self.text.len(), fade(1.))),
            )
    }
}

/// Render successive full snapshots with the same stable id. GPUI measures a
/// single text run tree so words and line breaks never move during a fade.
#[derive(IntoElement)]
pub struct StreamingText {
    id: ElementId,
    text: SharedString,
    frame: Div,
}

impl StreamingText {
    pub fn new(
        id: impl Into<ElementId>,
        text: impl Into<SharedString>,
        size: f32,
        color: Hsla,
    ) -> Self {
        Self {
            id: id.into(),
            text: text.into(),
            frame: div()
                .w_full()
                .min_w_0()
                .whitespace_normal()
                .text_size(dp(size))
                .line_height(dp(size * 1.55))
                .text_color(color),
        }
    }
}

impl Styled for StreamingText {
    fn style(&mut self) -> &mut StyleRefinement {
        self.frame.style()
    }
}

impl RenderOnce for StreamingText {
    fn render(self, w: &mut Window, _: &mut App) -> impl IntoElement {
        let now = Instant::now();
        let reduced = crate::capsule::reduced_motion() || crate::capsule::transitions_disabled();
        w.with_global_id(self.id, |id, w| {
            w.with_element_state(id, |prior: Option<StreamingTextBuffer>, w| {
                let mut state = prior.unwrap_or_default();
                state.set_text(self.text.clone(), now);
                if state.advance(now, reduced) {
                    w.request_animation_frame();
                }
                let label = access::text(self.frame, &self.text, false);
                let text = StyledText::new(self.text).with_highlights(state.highlights(now));
                (label.child(text), state)
            })
        })
    }
}

#[cfg(test)]
mod tests {
    use super::{Duration, FADE, Instant, LEAD, StreamingTextBuffer, TICK};

    #[test]
    fn bursts_drain_in_four_even_steps_without_moving_the_first_deadline() {
        let mut buffer = StreamingTextBuffer::default();
        let start = Instant::now();
        buffer.push("abcd", start);
        buffer.push("efgh", start + Duration::from_millis(8));
        assert!(buffer.advance(start + Duration::from_millis(15), false));
        assert_eq!(buffer.visible(), "");
        for i in 0..4 {
            let now = start + LEAD + TICK * i;
            assert!(buffer.advance(now, false));
            assert_eq!(buffer.visible().len(), 2 * (i + 1) as usize);
        }
        assert_eq!(buffer.visible(), "abcdefgh");
        assert!(!buffer.advance(start + LEAD + TICK * 3 + FADE, false));
        assert!(buffer.highlights(start + FADE * 2).next().is_none());
    }

    #[test]
    fn only_arrivals_fade_and_completed_prefixes_remain_opaque() {
        let mut buffer = StreamingTextBuffer::default();
        let start = Instant::now();
        buffer.push("old", start);
        buffer.finish();
        buffer.push("新", start);
        let now = start + LEAD;
        buffer.advance(now, false);
        let fade = |at| buffer.highlights(at).next().unwrap();
        assert_eq!(fade(now).0, 3..6);
        assert_eq!(fade(now).1.fade_out, Some(1.));
        let midway = fade(now + FADE / 2).1.fade_out.unwrap();
        assert!(midway > 0. && midway < 1.);
        assert!(!buffer.advance(now + FADE, false));
    }

    #[test]
    fn corrections_late_frames_and_reduced_motion_never_replay_stale_text() {
        let mut buffer = StreamingTextBuffer::default();
        let start = Instant::now();
        buffer.push("说错了", start);
        buffer.advance(start + Duration::from_millis(80), false);
        buffer.set_text("说对了", start + Duration::from_millis(85));
        assert_eq!(buffer.visible(), "说");
        assert!(!buffer.advance(start + Duration::from_secs(2), false));
        assert_eq!(buffer.visible(), "说对了");
        buffer.set_text("完整段落\n第二行", start + Duration::from_secs(3));
        assert!(!buffer.advance(start + Duration::from_secs(3), true));
        assert_eq!(buffer.visible(), "完整段落\n第二行");
        assert!(buffer.fading.is_empty());
    }

    #[test]
    fn glyph_opacity_matches_the_styled_text_for_pending_and_revised_graphemes() {
        let mut buffer = StreamingTextBuffer::default();
        let start = Instant::now();
        buffer.set_text("旧", start);
        buffer.finish();
        buffer.set_text("旧文👩‍💻字", start);
        let now = start + LEAD + TICK / 2;
        buffer.advance(now, false);
        assert_eq!(buffer.opacity_at(0, now), 1.);
        let first = buffer.opacity_at("旧".len(), now);
        assert!((0.0..1.0).contains(&first));
        let (_, highlight) = buffer.highlights(now).next().unwrap();
        assert!((1. - first - highlight.fade_out.unwrap()).abs() < f32::EPSILON);
        assert_eq!(buffer.opacity_at("旧文".len(), now), 0.);
        buffer.set_text("旧新", now);
        assert_eq!(buffer.opacity_at("旧".len(), now), 0.);
        buffer.advance(now, true);
        assert_eq!(buffer.opacity_at("旧".len(), now), 1.);
        assert_eq!(buffer.opacity_at("旧新".len(), now), 0.);
    }

    #[test]
    fn split_emoji_and_combining_marks_always_get_whole_grapheme_ranges() {
        let mut b = StreamingTextBuffer::default();
        let t = Instant::now();
        b.push("👩", t);
        b.advance(t + LEAD, false);
        b.push("‍💻e", t + LEAD);
        assert_eq!(b.visible(), "👩‍💻");
        b.advance(t + LEAD * 2, false);
        b.push("\u{301}!", t + LEAD * 2);
        assert_eq!(b.visible(), "👩‍💻e\u{301}");
        let spans: Vec<_> = b
            .highlights(t + LEAD * 2)
            .map(|(r, _)| b.text[r].to_string())
            .collect();
        assert_eq!(spans, ["👩‍💻", "e\u{301}", "!"]);
    }
}
