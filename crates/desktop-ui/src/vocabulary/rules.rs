use super::*;
use gpui_component::input::Input;
use openless_core::RuleSource;

impl Workspace {
    fn remove_rules(
        &mut self,
        ids: HashSet<String>,
        text: SharedString,
        w: &mut Window,
        cx: &mut Context<Self>,
    ) {
        self.destructive(
            self.t("vocab.corrections.removeAria"),
            self.lang.fmt(
                "vocab.corrections.deleteScope",
                &[("target", text.to_string())],
            ),
            self.t("common.delete"),
            w,
            cx,
            move |s, _, cx| {
                let ids = ids.clone();
                let core = s.desktop.core.clone();
                s.save_dialog(
                    cx,
                    async move { Ok(core.remove_correction_rules(&ids)?) },
                    |s, _, cx| s.toast(s.t("vocab.corrections.deleted"), false, cx),
                );
            },
        );
    }
    pub fn corrections_page(&mut self, w: &mut Window, cx: &mut Context<Self>) -> Div {
        let p = self.p;
        let pattern = self.watch_input(
            "pattern",
            self.t("vocab.corrections.patternPlaceholder"),
            w,
            cx,
        );
        let replacement = self.watch_input(
            "replacement",
            self.t("vocab.corrections.replacementPlaceholder"),
            w,
            cx,
        );
        let input = row()
            .gap(dp(12.))
            .child(
                div()
                    .flex_1()
                    .child(Input::new(&pattern).rounded(radius::inner(radius::CARD, 16.))),
            )
            .child(icon("arrowRight", 14., p.muted))
            .child(
                div()
                    .flex_1()
                    .child(Input::new(&replacement).rounded(radius::inner(radius::CARD, 16.))),
            )
            .child(
                p.primary("new-rule", self.t("common.add"))
                    .on_press(self.click(cx, |s, _, cx| {
                        let source = s.input_value("pattern", cx).trim().to_owned();
                        let corrected = s.input_value("replacement", cx).trim().to_owned();
                        if source.is_empty() || source == corrected {
                            s.vocabulary.rule_error = Some(s.t("vocab.corrections.invalid"));
                            cx.notify();
                            return;
                        }
                        s.vocabulary.rule_error = None;
                        let core = s.desktop.core.clone();
                        s.work(
                            cx,
                            async move { Ok(core.add_correction_rule(source, corrected)?) },
                            |s, result, cx| match result {
                                Ok(_) => {
                                    s.vocabulary.rule_error = None;
                                    s.reset_input("pattern");
                                    s.reset_input("replacement");
                                    s.toast(s.t("common.saved"), false, cx);
                                }
                                Err(e) => {
                                    let msg = e.to_string();
                                    s.vocabulary.rule_error = Some(
                                        if msg.to_lowercase().contains("invalid")
                                            || msg.to_lowercase().contains("wildcard")
                                            || msg.to_lowercase().contains("rule")
                                        {
                                            s.t("vocab.corrections.invalid")
                                        } else {
                                            s.t("desktop.saveFailed")
                                        },
                                    );
                                }
                            },
                        );
                    })),
            );
        let learned = self
            .vocabulary
            .data
            .rules
            .iter()
            .filter(|r| r.source == RuleSource::Learned)
            .count();
        let filter = self.vocabulary.learned_only && learned > 0;
        let settings = p
            .card()
            .flex_shrink_0()
            .child(input)
            .child(crate::motion::Disclosure {
                id: "rule-form-error".into(),
                body: self.vocabulary.rule_error.clone().map(|err| {
                    div()
                        .w_full()
                        .pt(dp(8.))
                        .child(paragraph(err, 12.5, p.red))
                }),
            })
            .child(crate::motion::Disclosure {
                id: "rules-learned-bar".into(),
                body: (learned > 0).then(|| {
                    row()
                        .pt(dp(10.))
                        .justify_between()
                        .flex_wrap()
                        .gap(dp(8.))
                        .child(
                            row()
                                .id("learned-only")
                                .gap(dp(8.))
                                .cursor_pointer()
                                .child(p.check(filter))
                                .child(p.numeric(
                                    self.lang.count("vocab.corrections.onlyLearned", learned),
                                    13.,
                                    p.text,
                                ))
                                .on_press(self.click(cx, move |s, _, cx| {
                                    s.vocabulary.learned_only = !filter;
                                    cx.notify();
                                })),
                        )
                        .child(
                            p.button("remove-auto", self.t("vocab.corrections.removeAllLearned"))
                                .text_color(p.red)
                                .on_press(self.click(cx, move |s, w, cx| {
                                    let keys = s
                                        .vocabulary
                                        .data
                                        .rules
                                        .iter()
                                        .filter(|r| r.source == RuleSource::Learned)
                                        .map(|r| r.id.clone())
                                        .collect();
                                    s.remove_rules(
                                        keys,
                                        s.lang.count(
                                            "vocab.corrections.deleteLearnedTarget",
                                            learned,
                                        ),
                                        w,
                                        cx,
                                    );
                                })),
                        )
                }),
            });
        let mut page = col()
            .size_full()
            .gap(dp(14.))
            .child(
                p.heading(
                    "",
                    self.t("vocab.corrections.title"),
                    self.t("vocab.corrections.tip"),
                )
                .flex_none()
                .mb(dp(10.)),
            )
            .child(settings);
        if self.vocabulary.data.rules.is_empty() {
            if self.vocabulary.loading && !self.vocabulary.loaded && self.vocabulary.error.is_none()
            {
                let skel_rows = crate::skeleton::fill_rows(
                    (self.size.height - 300.).max(250.),
                    59.,
                    5,
                    16,
                );
                return page.child(
                    div()
                        .flex_1()
                        .min_h_0()
                        .overflow_hidden()
                        .child(crate::skeleton::list_rows_sized(
                            "rules-skel",
                            p,
                            skel_rows,
                            59.,
                            0.,
                            false,
                        )),
                );
            }
            if let Some(raw) = &self.vocabulary.error {
                return page.child(self.empty_failed(
                    "rules-failed",
                    EmptySize::Page,
                    ErrorScope::Corrections,
                    raw,
                    self.vocabulary.loading,
                    self.click(cx, |s, _, cx| s.refresh_vocabulary(cx)),
                ));
            }
            return page.child(
                self.empty_state(
                    "rules-first-use",
                    EmptySize::Page,
                    EmptyKind::FirstUse,
                    self.t("emptyStates.firstUse.correctionsTitle"),
                )
                .description(self.t("vocab.corrections.tip"))
                .icon("arrow-left-right")
                .primary(EmptyAction::new(
                    "rule-focus",
                    self.t("emptyStates.firstUse.correctionsAdd"),
                    self.click(cx, |s, w, cx| s.focus_input("pattern", w, cx)),
                )),
            );
        }
        let indexes = self
            .vocabulary
            .data
            .rules
            .iter()
            .enumerate()
            .filter(|(_, rule)| !filter || rule.source == RuleSource::Learned)
            .map(|(i, _)| i)
            .collect::<Vec<_>>();
        page = page.child(
            uniform_list(
                "rule-list",
                indexes.len(),
                cx.processor(move |s, range: std::ops::Range<usize>, _, cx| {
                    range
                        .filter_map(|i| {
                            let rule = s.vocabulary.data.rules.get(*indexes.get(i)?)?;
                            let key = rule.id.clone();
                            let delete = key.clone();
                            let text = SharedString::from(format!(
                                "{} → {}",
                                rule.pattern, rule.replacement
                            ));
                            Some(
                                row()
                                    .id(("rule", i))
                                    .w_full()
                                    .h(dp(59.))
                                    .px(dp(13.))
                                    .gap(dp(14.))
                                    .border_b_1()
                                    .border_color(p.line)
                                    .child(
                                        p.truncated(
                                            rule.pattern.clone(),
                                            14.,
                                            FontWeight::NORMAL,
                                            p.text,
                                        )
                                        .flex_1(),
                                    )
                                    .child(icon("arrowRight", 15., p.muted))
                                    .child(
                                        p.truncated(
                                            rule.replacement.clone(),
                                            14.,
                                            FontWeight::NORMAL,
                                            p.ink,
                                        )
                                        .flex_1(),
                                    )
                                    .when(rule.source == RuleSource::Learned, |d| {
                                        d.child(
                                            p.badge(s.t("vocab.corrections.learnedBadge"))
                                                .bg(p.subtle),
                                        )
                                    })
                                    .child(s.switch_control(
                                        ("enable-rule", i),
                                        text.clone(),
                                        rule.enabled,
                                        cx,
                                        move |s, yes, _, cx| {
                                            let core = s.desktop.core.clone();
                                            let key = key.clone();
                                            s.work(
                                                cx,
                                                async move {
                                                    Ok(core
                                                        .set_correction_rule_enabled(&key, yes)?)
                                                },
                                                |s, r, cx| {
                                                    if let Err(e) = r {
                                                        s.toast(e.to_string(), true, cx);
                                                    }
                                                },
                                            );
                                        },
                                    ))
                                    .child(
                                        p.tool(
                                            ("remove-rule", i),
                                            "trash",
                                            s.t("vocab.corrections.removeAria"),
                                        )
                                        .on_press(s.click(
                                            cx,
                                            move |s, w, cx| {
                                                s.remove_rules(
                                                    [delete.clone()].into(),
                                                    text.clone(),
                                                    w,
                                                    cx,
                                                )
                                            },
                                        )),
                                    ),
                            )
                        })
                        .collect::<Vec<_>>()
                }),
            )
            .flex_1()
            .min_h_0(),
        );
        page
    }
}
