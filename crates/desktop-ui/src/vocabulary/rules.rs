use super::*;
use gpui_component::input::Input;
use openless_core::{BackendError, BackendErrorCode, RuleSource};

fn format_rule_error(error: &anyhow::Error, lang: crate::locale::Language) -> SharedString {
    let Some(backend_error) = error.downcast_ref::<BackendError>() else {
        return lang.t("desktop.saveFailed");
    };
    if backend_error.code != BackendErrorCode::InvalidArgument {
        return lang.t("desktop.saveFailed");
    }
    let reason = backend_error
        .details
        .as_ref()
        .and_then(|details| details.get("reason"))
        .and_then(serde_json::Value::as_str);
    match reason {
        Some("empty_pattern" | "unsupported_num_wildcard") | None => {
            lang.t("vocab.corrections.invalid")
        }
        _ => lang
            .find("vocab.corrections.invalidRegex")
            .map(|template| {
                template
                    .replace("{{detail}}", &backend_error.message)
                    .into()
            })
            .unwrap_or_else(|| backend_error.message.clone().into()),
    }
}

impl Workspace {
    fn reset_rule_form(&mut self) {
        self.vocabulary.rule_error = None;
        self.vocabulary.rule_is_regex = false;
        self.vocabulary.editing_rule_id = None;
        self.reset_input("pattern");
        self.reset_input("replacement");
    }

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
                let deleted_ids = ids.clone();
                let core = s.desktop.core.clone();
                s.save_dialog(
                    cx,
                    async move { Ok(core.remove_correction_rules(&ids)?) },
                    move |s, _, cx| {
                        if s.vocabulary
                            .editing_rule_id
                            .as_ref()
                            .is_some_and(|id| deleted_ids.contains(id))
                        {
                            s.reset_rule_form();
                        }
                        s.toast(s.t("vocab.corrections.deleted"), false, cx);
                    },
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
        let regex_active = self.vocabulary.rule_is_regex;
        let is_editing = self.vocabulary.editing_rule_id.is_some();
        let regex_label = self
            .lang
            .find("vocab.corrections.regexToggle")
            .unwrap_or_else(|| "Regex".into());
        let regex_toggle = self
            .p
            .control("toggle-rule-regex")
            .named(regex_label.clone())
            .px(dp(10.))
            .h(dp(33.))
            .bg(if regex_active { p.subtle } else { p.surface })
            .text_color(if regex_active { p.blue } else { p.secondary })
            .child(regex_label.clone())
            .on_press(self.click(cx, |s, _, cx| {
                s.vocabulary.rule_is_regex = !s.vocabulary.rule_is_regex;
                s.vocabulary.rule_error = None;
                cx.notify();
            }));
        let submit_label = if is_editing {
            self.t("common.confirmAction")
        } else {
            self.t("common.add")
        };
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
            .child(regex_toggle)
            .child(
                p.primary("new-rule", submit_label)
                    .on_press(self.click(cx, |s, _, cx| {
                        let source = s.input_value("pattern", cx).trim().to_owned();
                        let corrected = s.input_value("replacement", cx).trim().to_owned();
                        let is_regex = s.vocabulary.rule_is_regex;
                        let editing_id = s.vocabulary.editing_rule_id.clone();
                        if source.is_empty() || source == corrected {
                            s.vocabulary.rule_error = Some(s.t("vocab.corrections.invalid"));
                            cx.notify();
                            return;
                        }
                        s.vocabulary.rule_error = None;
                        let core = s.desktop.core.clone();
                        s.work(
                            cx,
                            async move {
                                let rule = match editing_id.as_deref() {
                                    Some(id) => core.save_correction_rule_with_mode(
                                        Some(id),
                                        source,
                                        corrected,
                                        None,
                                        Some(is_regex),
                                    )?,
                                    None => core.add_correction_rule_with_mode(
                                        source, corrected, is_regex,
                                    )?,
                                };
                                Ok(rule)
                            },
                            |s, result, cx| match result {
                                Ok(_) => {
                                    s.reset_rule_form();
                                    s.toast(s.t("common.saved"), false, cx);
                                }
                                Err(e) => {
                                    s.vocabulary.rule_error = Some(format_rule_error(&e, s.lang));
                                }
                            },
                        );
                    })),
            )
            .when(is_editing, |d| {
                d.child(
                    p.button("cancel-rule-edit", self.t("common.cancel"))
                        .on_press(self.click(cx, |s, _, cx| {
                            s.reset_rule_form();
                            cx.notify();
                        })),
                )
            });
        let regex_hint = regex_active.then(|| {
            self.lang
                .find("vocab.corrections.regexHint")
                .unwrap_or_else(|| {
                    "Regex mode: use $1 / ${name} for captures and $$ for literal $.".into()
                })
        });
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
                id: "rule-regex-hint".into(),
                body: regex_hint.map(|hint| {
                    div()
                        .w_full()
                        .pt(dp(8.))
                        .child(paragraph(hint, 12., p.muted))
                }),
            })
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
        let pattern_edit = pattern.clone();
        let replacement_edit = replacement.clone();
        page = page.child(
            uniform_list(
                "rule-list",
                indexes.len(),
                cx.processor(move |s, range: std::ops::Range<usize>, _, cx| {
                    let regex_label = regex_label.clone();
                    let pattern_edit = pattern_edit.clone();
                    let replacement_edit = replacement_edit.clone();
                    range
                        .filter_map(|i| {
                            let rule = s.vocabulary.data.rules.get(*indexes.get(i)?)?;
                            let key = rule.id.clone();
                            let delete = key.clone();
                            let edit_id = key.clone();
                            let edit_pattern_value = rule.pattern.clone();
                            let edit_replacement_value = rule.replacement.clone();
                            let edit_is_regex = rule.is_regex;
                            let pattern_edit_row = pattern_edit.clone();
                            let replacement_edit_row = replacement_edit.clone();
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
                                    .when(rule.is_regex, |d| {
                                        d.child(
                                            p.badge(regex_label.clone())
                                                .bg(p.subtle)
                                                .text_color(p.blue),
                                        )
                                    })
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
                                        p.tool(("edit-rule", i), "pencil", s.t("vocab.edit"))
                                            .on_press(s.click(cx, move |s, w, cx| {
                                                let next_pattern = edit_pattern_value.clone();
                                                let next_replacement =
                                                    edit_replacement_value.clone();
                                                pattern_edit_row.update(cx, |input, cx| {
                                                    input.set_value(next_pattern, w, cx)
                                                });
                                                replacement_edit_row.update(cx, |input, cx| {
                                                    input.set_value(next_replacement, w, cx)
                                                });
                                                s.vocabulary.editing_rule_id =
                                                    Some(edit_id.clone());
                                                s.vocabulary.rule_is_regex = edit_is_regex;
                                                s.vocabulary.rule_error = None;
                                                s.focus_input("pattern", w, cx);
                                                cx.notify();
                                            })),
                                    )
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
