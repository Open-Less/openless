use super::*;

fn delete_colors(p: Palette) -> (Hsla, Hsla) {
    (
        rgb(if p.dark { 0xffb4b8 } else { 0xb4232c }).into(),
        p.red.opacity(if p.dark { 0.16 } else { 0.10 }),
    )
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(super) struct SelectionActions {
    pub(super) select_all: bool,
    pub(super) delete: bool,
    pub(super) done: bool,
}

pub(super) fn selection_actions(visible_len: usize, selected_len: usize) -> SelectionActions {
    SelectionActions {
        select_all: visible_len > 0,
        delete: selected_len > 0,
        done: true,
    }
}

pub(super) fn learned_bar_visible(filter: usize, visible_len: usize) -> bool {
    filter == 1 && visible_len > 0
}

impl Vocabulary {
    pub(super) fn exit_selection(&mut self) {
        self.selecting = false;
        self.selected.clear();
        self.anchor = None;
    }

    pub(super) fn toggle_selection(&mut self) {
        if self.selecting {
            self.exit_selection();
        } else {
            self.selecting = true;
            self.selected.clear();
            self.anchor = None;
        }
    }
}

impl Workspace {
    pub(super) fn vocab_selection_bar(&self, w: &Window, cx: &Context<Self>) -> Option<Div> {
        let v = &self.vocabulary;
        if !v.selecting {
            return None;
        }
        let p = self.p;
        let selected_len = v.selected.len();
        let actions = selection_actions(v.visible.len(), selected_len);
        let count_text = self.lang.count("vocab.selectedCount", selected_len);
        let count = crate::access::status_text(
            div().max_w_full().overflow_hidden().child(
                p.numeric(count_text.clone(), 13., p.ink)
                    .font_weight(FontWeight::MEDIUM),
            ),
            &count_text,
            false,
        );
        let secondary_btn = |id: &'static str, text: SharedString, enabled: bool| {
            p.button(id, text)
                .max_w_full()
                .overflow_hidden()
                .bg(p.bg)
                .border_1()
                .border_color(if enabled { p.line_strong() } else { p.line })
                .when(!enabled, |d| d.opacity(0.42).cursor_default())
        };
        let select_all = secondary_btn(
            "select-terms",
            self.t("vocab.selectAllVisible"),
            actions.select_all,
        )
        .when(actions.select_all, |d| {
            d.on_press(self.click(cx, |s, _, cx| {
                s.select_visible();
                cx.notify();
            }))
        });
        let delete_text = self.lang.count("vocab.deleteSelected", selected_len);
        let delete_min_w = p.text_width(
            w,
            self.lang.count("vocab.deleteSelected", 999),
            13.,
            FontWeight::MEDIUM,
        ) + 26.;
        let (delete_fg, delete_bg) = delete_colors(p);
        let delete = p
            .tabular(p.button("delete-terms", delete_text))
            .font_family(p.fonts.numbers)
            .min_w(dp(delete_min_w))
            .max_w_full()
            .overflow_hidden()
            .border_1()
            .text_color(delete_fg)
            .when_else(
                actions.delete,
                |d| {
                    d.bg(delete_bg)
                        .border_color(p.red.opacity(if p.dark { 0.35 } else { 0.25 }))
                        .on_press(self.click(cx, |s, w, cx| {
                            s.remove_words(s.vocabulary.selected.clone(), w, cx)
                        }))
                },
                |d| {
                    d.bg(p.bg)
                        .border_color(p.line)
                        .opacity(0.42)
                        .cursor_default()
                },
            );
        let done = secondary_btn("finish", self.t("vocab.doneSelecting"), actions.done)
            .text_color(p.ink)
            .on_press(self.click(cx, |s, _, cx| {
                s.vocabulary.exit_selection();
                cx.notify();
            }));
        Some(
            div().w_full().flex_shrink_0().pt(dp(12.)).child(
                row()
                    .w_full()
                    .justify_between()
                    .flex_wrap()
                    .gap(dp(8.))
                    .px(dp(12.))
                    .py(dp(8.))
                    .rounded(radius::md())
                    .bg(p.subtle)
                    .border_1()
                    .border_color(p.blue.opacity(0.28))
                    .child(count)
                    .child(
                        row()
                            .max_w_full()
                            .flex_wrap()
                            .gap(dp(8.))
                            .child(select_all)
                            .child(delete)
                            .child(done),
                    ),
            ),
        )
    }
}

#[cfg(test)]
mod tests {
    use super::{Vocabulary, delete_colors, learned_bar_visible, selection_actions};
    use crate::widgets::{Palette, contrast_ratio};

    #[test]
    fn selection_actions_gate_controls_across_empty_and_filtered_states() {
        let idle = selection_actions(10, 0);
        assert!(idle.select_all);
        assert!(!idle.delete);
        assert!(idle.done);

        let selected = selection_actions(10, 3);
        assert!(selected.select_all);
        assert!(selected.delete);
        assert!(selected.done);

        // Filtered-empty after selecting retains Delete and Done while disabling Select All.
        let filtered_empty = selection_actions(0, 3);
        assert!(!filtered_empty.select_all);
        assert!(filtered_empty.delete);
        assert!(filtered_empty.done);

        let empty = selection_actions(0, 0);
        assert!(!empty.select_all);
        assert!(!empty.delete);
        assert!(empty.done);
    }

    #[test]
    fn learned_bar_visibility_only_depends_on_filter_and_results() {
        assert!(learned_bar_visible(1, 5));
        assert!(!learned_bar_visible(1, 0));
        assert!(!learned_bar_visible(0, 5));
        assert!(!learned_bar_visible(2, 5));
    }

    #[test]
    fn selection_lifecycle_clears_selection_and_anchor() {
        let mut vocab = Vocabulary::default();
        vocab.selected.insert("stale".into());
        vocab.anchor = Some("stale".into());

        vocab.toggle_selection();
        assert!(vocab.selecting);
        assert!(vocab.selected.is_empty());
        assert!(vocab.anchor.is_none());

        vocab.selected.insert("word-1".into());
        vocab.anchor = Some("word-1".into());
        vocab.toggle_selection();
        assert!(!vocab.selecting);
        assert!(vocab.selected.is_empty());
        assert!(vocab.anchor.is_none());

        vocab.toggle_selection();
        vocab.selected.insert("word-2".into());
        vocab.anchor = Some("word-2".into());
        vocab.exit_selection();
        assert!(!vocab.selecting);
        assert!(vocab.selected.is_empty());
        assert!(vocab.anchor.is_none());
    }

    #[test]
    fn localized_selection_bar_labels_resolve_without_placeholders() {
        for code in ["en", "zh-CN", "zh-TW", "ja", "ko", "de", "fr", "es"] {
            let lang = crate::locale::Language::new(code);
            for label in [
                lang.count("vocab.selectedCount", 0),
                lang.count("vocab.selectedCount", 1),
                lang.count("vocab.selectedCount", 60),
                lang.t("vocab.selectAllVisible"),
                lang.count("vocab.deleteSelected", 0),
                lang.count("vocab.deleteSelected", 60),
                lang.t("vocab.doneSelecting"),
            ] {
                assert!(
                    !label.trim().is_empty()
                        && !label.starts_with("vocab.")
                        && !label.contains("{{"),
                    "unresolved selection bar label for {code}: {label:?}"
                );
            }
        }
    }

    #[test]
    fn active_delete_label_meets_aa_contrast_in_both_themes() {
        for dark in [false, true] {
            let p = Palette::new(dark);
            let (fg, fill) = delete_colors(p);
            for surface in [p.bg, p.card] {
                let bar = surface.blend(p.subtle);
                assert!(contrast_ratio(fg, bar.blend(fill)) >= 4.5);
                assert!(contrast_ratio(fg, surface.blend(fill)) >= 4.5);
            }
        }
    }
}
