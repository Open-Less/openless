use crate::{
    access, hover,
    widgets::{Palette, dp},
};
use gpui::{Div, FontWeight, Hsla, SharedString, canvas, div, prelude::*};
use std::{cell::Cell, rc::Rc};
use unicode_segmentation::UnicodeSegmentation;

#[derive(Clone, Copy)]
enum Kind {
    Path,
    Model,
    Key,
}

/// The raw value remains separate from the width-dependent display string.
/// Only use key() for an already revealed key. It is not a password mask.
#[derive(Clone)]
pub struct SemanticText {
    raw: SharedString,
    kind: Kind,
}

impl SemanticText {
    pub fn path(text: impl Into<SharedString>) -> Self {
        Self {
            raw: text.into(),
            kind: Kind::Path,
        }
    }

    pub fn model(text: impl Into<SharedString>) -> Self {
        Self {
            raw: text.into(),
            kind: Kind::Model,
        }
    }

    pub fn key(text: impl Into<SharedString>) -> Self {
        Self {
            raw: text.into(),
            kind: Kind::Key,
        }
    }

    /// Use this for copy and export, even after the label has been resized.
    pub fn raw(&self) -> SharedString {
        self.raw.clone()
    }

    fn fit(&self, mut fits: impl FnMut(&SharedString) -> bool) -> (SharedString, bool) {
        let text = if self.raw.contains(['\n', '\r']) {
            SharedString::from(self.raw.replace(['\n', '\r'], "↵"))
        } else {
            self.raw.clone()
        };
        if fits(&text) {
            return (text, false);
        }
        let mut best = SharedString::from("…");
        if !fits(&best) {
            return (SharedString::default(), true);
        }

        let mut boundaries: Vec<_> = text.grapheme_indices(true).map(|(i, _)| i).collect();
        let count = boundaries.len();
        boundaries.push(text.len());
        let basename = match self.kind {
            Kind::Path => text.rsplit(['/', '\\']).next(),
            Kind::Model => text.rsplit('/').next(),
            Kind::Key => None,
        }
        .map(|last| last.graphemes(true).count())
        .unwrap_or(0);

        // Binary search on complete graphemes. Measure the whole candidate to
        // account for proportional glyphs, kerning and font fallback.
        let mut lo = 1;
        let mut hi = count.saturating_sub(1);
        while lo <= hi {
            let keep = (lo + hi) / 2;
            let head = match self.kind {
                Kind::Key => keep / 2,
                Kind::Path | Kind::Model => {
                    let usual = keep / 3;
                    let preserve_suffix = keep.saturating_sub(basename);
                    if basename < count {
                        usual.min(preserve_suffix).max(1).min(keep / 2)
                    } else {
                        usual.max(1).min(keep / 2)
                    }
                }
            };
            let prefix = &text[..boundaries[head]];
            let suffix = &text[boundaries[count - keep + head]..];
            let candidate = SharedString::from(format!("{prefix}…{suffix}"));
            if fits(&candidate) {
                best = candidate;
                lo = keep + 1;
            } else {
                hi = keep - 1;
            }
        }
        (best, true)
    }

    /// A single-line label that uses the actual GPUI layout width. Give it a
    /// width or flex_1() when placing it next to a copy button.
    pub fn label(&self, p: Palette, size: f32, weight: FontWeight, color: Hsla) -> Div {
        let value = self.clone();
        let truncated = Rc::new(Cell::new(false));
        let measured = truncated.clone();
        let content = canvas(
            move |bounds, w, _| {
                let mut style = w.text_style();
                style.font_family = p.fonts.ui.into();
                style.font_weight = weight;
                style.color = color;
                let size = dp(size).to_pixels(w.rem_size());
                let shape = |s: &SharedString| {
                    w.text_system()
                        .shape_line(s.clone(), size, &[style.to_run(s.len())], None)
                };
                let (text, clipped) = value.fit(|s| shape(s).width <= bounds.size.width);
                measured.set(clipped && bounds.size.width > gpui::px(0.));
                shape(&text)
            },
            |bounds, line, w, cx| {
                let _ = line.paint(bounds.origin, bounds.size.height, w, cx);
            },
        )
        .size_full();
        access::text(div(), &self.raw, false)
            .relative()
            .w_full()
            .min_w_0()
            .h(dp(size * 1.45))
            .overflow_hidden()
            .child(content)
            .child(hover::measured_hint(self.raw(), truncated))
    }
}

#[cfg(test)]
mod tests {
    use super::{SemanticText, UnicodeSegmentation};

    fn display(value: &SemanticText, capacity: usize) -> (String, bool) {
        let (text, clipped) = value.fit(|s| s.graphemes(true).count() <= capacity);
        (text.to_string(), clipped)
    }

    #[test]
    fn preserves_basename_and_model_suffix_on_both_path_styles() {
        for path in ["/Users/me/Documents/run.csv", r"D:\archive\2026\run.csv"] {
            let (label, clipped) = display(&SemanticText::path(path), 11);
            assert!(clipped && label.contains('…') && label.ends_with("run.csv"));
        }
        let model = SemanticText::model("provider/version/model-42");
        assert!(display(&model, 12).0.ends_with("model-42"));
    }

    #[test]
    fn keys_keep_both_ends_and_copy_never_uses_the_visible_fragment() {
        let key = SemanticText::key("ABCD-1234-5678-WXYZ");
        assert_eq!(display(&key, 9), ("ABCD…WXYZ".into(), true));
        assert_eq!(display(&key, 1), ("…".into(), true));
        assert_eq!(display(&key, 0), (String::new(), true));
        assert_eq!(display(&key, 19), (key.raw().to_string(), false));
        assert_eq!(key.raw().as_str(), "ABCD-1234-5678-WXYZ");
    }

    #[test]
    fn a_grapheme_is_indivisible_and_width_uses_measured_glyphs() {
        let key = SemanticText::key("👩‍💻测试文字e\u{301}");
        assert_eq!(display(&key, 3).0, "👩‍💻…e\u{301}");
        let path = SemanticText::path("root/宽宽新.txt");
        let measure = |s: &str| {
            s.chars()
                .map(|c| if c.is_ascii() { 1 } else { 2 })
                .sum::<usize>()
        };
        let (label, truncated) = path.fit(|s| measure(s) <= 10);
        assert!(truncated && measure(&label) <= 10 && label.ends_with(".txt"));
        let split = SemanticText::path("line\nname");
        assert!(!display(&split, 20).0.contains('\n'));
        assert_eq!(split.raw().as_str(), "line\nname");
    }
}
