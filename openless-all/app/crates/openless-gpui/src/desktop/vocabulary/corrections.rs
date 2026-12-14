use super::*;

impl Desktop {
    pub(super) fn corrections(&self, cx: &Context<Self>) -> Div {
        let s = self.scale();
        let c = self.colors;
        let mut card = self.card().gap(px(12. * s)).child(self.form("common.add", cx));

        for (i, (id, pattern, replacement)) in self.data.suggestions.iter().enumerate() {
            let mut suggestion = self
                .inset_frame()
                .flex_row()
                .items_center()
                .gap(px(10. * s))
                .px(px(12. * s))
                .py(px(8. * s))
                .border_1()
                .border_color(c.line)
                .id(("suggestion", i))
                .child(self.pill(
                    self.t("vocab.corrections.suggestTitle"),
                    PillTone::Blue,
                    PillSize::Sm,
                ))
                .child(
                    div()
                        .flex_1()
                        .min_w_0()
                        .overflow_hidden()
                        .whitespace_nowrap()
                        .font_family("monospace")
                        .text_size(px(12.5 * s))
                        .child(format!("{pattern} → {replacement}")),
                );
            for (key, accept) in [
                ("vocab.corrections.suggestAccept", true),
                ("vocab.corrections.suggestDismiss", false),
            ] {
                let id = id.clone();
                suggestion = suggestion.child(self.ol_button(
                    key,
                    self.t(key),
                    if accept {
                        ButtonVariant::Blue
                    } else {
                        ButtonVariant::Ghost
                    },
                    ButtonSize::Sm,
                    cx,
                    move |view, _, cx| {
                        let id = id.clone();
                        let backend = view.backend.clone();
                        view.perform(cx, async move {
                            if accept {
                                backend.accept_pending_correction(&id)?;
                            } else {
                                backend.reject_pending_correction(&id);
                            }
                            Ok(())
                        });
                    },
                ));
            }
            card = card.child(suggestion);
        }

        let learned: Vec<_> = self
            .data
            .rules
            .iter()
            .filter(|r| learned_rule(r))
            .map(|r| r.id.clone())
            .collect();
        let only_learned = self.vocab.filter == 1 && !learned.is_empty();
        if !learned.is_empty() {
            card = card.child(
                self.row()
                    .flex_wrap()
                    .gap(px(8. * s))
                    .child(self.ol_button(
                        "only-learned",
                        self.t("vocab.corrections.onlyLearned")
                            .replace("{{count}}", &learned.len().to_string()),
                        if only_learned {
                            ButtonVariant::Blue
                        } else {
                            ButtonVariant::Secondary
                        },
                        ButtonSize::Sm,
                        cx,
                        move |view, _, cx| {
                            view.vocab.filter = usize::from(!only_learned);
                            view.vocab.reset_search();
                            cx.notify();
                        },
                    ))
                    .child(self.ol_button(
                        "remove-learned",
                        self.t("vocab.corrections.removeAllLearned"),
                        ButtonVariant::Ghost,
                        ButtonSize::Sm,
                        cx,
                        move |view, window, cx| {
                            view.present(
                                Dialog::Dictionary(Editor::RemoveRules(learned.clone())),
                                window,
                                cx,
                            );
                        },
                    )),
            );
        }

        let rules: Vec<&CorrectionRule> = self
            .data
            .rules
            .iter()
            .filter(|rule| !only_learned || learned_rule(rule))
            .collect();

        if rules.is_empty() {
            if self.loading {
                card = card.child(self.label(self.t("common.loading")));
            } else {
                card = card.child(self.empty_state_card(
                    "arrowRight",
                    EmptyStateKind::Normal,
                    self.t_opt("emptyStates.firstUse.correctionsTitle")
                        .unwrap_or_else(|| self.t("vocab.corrections.empty")),
                    None,
                    None,
                ));
            }
        } else {
            let mut chips = div()
                .w_full()
                .flex()
                .flex_wrap()
                .gap(px(8. * s));
            for (i, rule) in rules.into_iter().enumerate() {
                let edit = rule.clone();
                let toggle_id = rule.id.clone();
                let delete_id = rule.id.clone();
                let enabled = rule.enabled;
                let mut chip = div()
                    .id(("correction", i))
                    .flex()
                    .items_center()
                    .gap(px(4. * s))
                    .pl(px(10. * s))
                    .pr(px(5. * s))
                    .py(px(4. * s))
                    .rounded(px(RADIUS_PANEL * s))
                    .border_1()
                    .border_color(c.line_strong)
                    .bg(if enabled { c.surface } else { c.surface_2 })
                    .when(!enabled, |el| el.opacity(0.55))
                    .child(
                        div()
                            .id(("corr-toggle", i))
                            .tab_index(0)
                            .px(px(4. * s))
                            .py(px(2. * s))
                            .rounded(px(8. * s))
                            .cursor_pointer()
                            .font_family("monospace")
                            .text_size(px(12. * s))
                            .text_color(c.ink)
                            .hover(move |st| st.bg(c.surface_2))
                            .child(format!("{} → {}", rule.pattern, rule.replacement))
                            .on_click(cx.listener(move |view, _, _, cx| {
                                let backend = view.backend.clone();
                                let id = toggle_id.clone();
                                view.perform(cx, async move {
                                    backend.set_correction_rule_enabled(&id, !enabled)?;
                                    Ok(())
                                });
                            })),
                    );
                if learned_rule(rule) {
                    chip = chip.child(self.pill(
                        self.t("vocab.corrections.learnedBadge"),
                        PillTone::Blue,
                        PillSize::Sm,
                    ));
                }
                chip = chip
                    .child(self.icon_button(
                        ("corr-edit", i),
                        "pencil",
                        self.t("vocab.edit"),
                        cx,
                        move |view, window, cx| {
                            view.present(
                                Dialog::Dictionary(Editor::Rule(edit.clone())),
                                window,
                                cx,
                            );
                        },
                    ))
                    .child(self.icon_button(
                        ("corr-del", i),
                        "close",
                        self.t("common.delete"),
                        cx,
                        move |view, window, cx| {
                            view.present(
                                Dialog::Delete(Page::Corrections, delete_id.clone()),
                                window,
                                cx,
                            );
                        },
                    ));
                chips = chips.child(chip);
            }
            card = card.child(chips);
        }

        div()
            .flex_1()
            .min_h_0()
            .flex()
            .flex_col()
            .child(
                div()
                    .id("corrections-scroll")
                    .flex_1()
                    .min_h_0()
                    .overflow_y_scroll()
                    .pb(px(28. * s))
                    .flex()
                    .flex_col()
                    .child(card),
            )
    }
}
