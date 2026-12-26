//! Paginated, version-bound review of redacted conflicts.
use super::*;

impl Workspace {
    pub(super) fn open_external_review(
        &mut self,
        review_token: String,
        conflicts: Vec<ExternalConflict>,
        w: &mut Window,
        cx: &mut Context<Self>,
    ) {
        if self.settings.cloud.external.is_busy() {
            return;
        }
        let has_conflicts = !conflicts.is_empty();
        self.settings
            .cloud
            .external
            .begin_review(review_token.clone(), conflicts.clone());
        let submit_token = review_token.clone();
        let submit_conflicts = conflicts.clone();
        let desc_key = if has_conflicts {
            "desktop.extSyncReviewItemsDesc"
        } else {
            "desktop.extSyncReviewNoConflictsDesc"
        };
        self.dialog(
            crate::actions::DialogSpec::new(
                self.t("desktop.extSyncReviewTitle"),
                self.t(desc_key),
                self.t("desktop.extSyncReviewApply"),
            ),
            w,
            cx,
            move |s, _, _, cx| {
                let live_ok = !s.settings.cloud.external.review_stale
                    && s.settings
                        .cloud
                        .external
                        .status
                        .as_ref()
                        .is_some_and(|st| review_matches(st, &submit_token, &submit_conflicts));
                if !live_ok {
                    s.settings.cloud.external.invalidate_review();
                    s.problem(s.t("desktop.extSyncErrStaleReview"), cx);
                    s.dialog_options(REVIEW_WIDTH, false, false);
                    return;
                }
                if !s.settings.cloud.external.review_checked {
                    return;
                }
                if submit_conflicts.is_empty() {
                    let Some(choice) = s.settings.cloud.external.review_choice else {
                        return;
                    };
                    s.run_external_op(
                        ExternalOp::Resolve {
                            review: submit_token.clone(),
                            choice,
                        },
                        cx,
                    );
                } else {
                    let choices = s.settings.cloud.external.review_choices.clone();
                    if let Err(code) = validate_resolve_choices(&submit_conflicts, &choices) {
                        if code == "stale_review" {
                            s.settings.cloud.external.invalidate_review();
                        }
                        s.problem(external_error_message(s.lang, code), cx);
                        s.dialog_options(REVIEW_WIDTH, false, false);
                        return;
                    }
                    s.run_external_op(
                        ExternalOp::ResolveItems {
                            review: submit_token.clone(),
                            choices,
                        },
                        cx,
                    );
                }
            },
        );
        self.settings.cloud.external.review_modal_id = Some(self.modal_id());
        self.dialog_content(move |s, cx| {
            let p = s.p;
            let ext = &s.settings.cloud.external;
            let checked = ext.review_checked;
            let disabled = ext.is_busy();
            let stale = ext.review_stale
                || !ext
                    .status
                    .as_ref()
                    .is_some_and(|st| review_matches(st, &review_token, &conflicts));
            let interactive = !disabled && !stale;
            let mut body = col().gap(dp(10.)).flex_shrink_0();

            if conflicts.is_empty() {
                let selected_choice = ext.review_choice;
                let option_row = |id: &'static str,
                                  choice: ExternalChoice,
                                  title_key: &'static str,
                                  desc_key: &'static str| {
                    let active = selected_choice == Some(choice);
                    row()
                        .id(id)
                        .p(dp(12.))
                        .gap(dp(10.))
                        .items_start()
                        .rounded(radius::inner(radius::DIALOG, 20.))
                        .bg(if active { p.subtle } else { p.card })
                        .when_else(
                            interactive,
                            |d| {
                                d.cursor_pointer()
                                    .hover(move |d| d.bg(if active { p.subtle } else { p.hover }))
                                    .active(move |d| d.bg(p.pressed_bg()))
                                    .on_press(s.click(cx, move |s, _, cx| {
                                        if s.settings.cloud.external.is_busy()
                                            || s.settings.cloud.external.review_stale
                                        {
                                            return;
                                        }
                                        s.settings.cloud.external.review_choice = Some(choice);
                                        s.settings.cloud.external.review_checked = false;
                                        let allowed = s.settings.cloud.external.review_can_submit();
                                        s.dialog_options(REVIEW_WIDTH, false, allowed);
                                        cx.notify();
                                    }))
                            },
                            |d| d.cursor_default().opacity(0.45),
                        )
                        .child(div().mt(dp(2.)).flex_shrink_0().child(p.check(active)))
                        .child(
                            col()
                                .flex_1()
                                .min_w_0()
                                .gap(dp(2.))
                                .child(
                                    paragraph(s.t(title_key), 13.5, p.ink)
                                        .font_weight(FontWeight::MEDIUM),
                                )
                                .child(paragraph(s.t(desc_key), 12., p.secondary)),
                        )
                };
                body = body
                    .child(option_row(
                        "ext-sync-choice-local",
                        ExternalChoice::Local,
                        "desktop.extSyncChoiceLocal",
                        "desktop.extSyncChoiceLocalDesc",
                    ))
                    .child(option_row(
                        "ext-sync-choice-remote",
                        ExternalChoice::Remote,
                        "desktop.extSyncChoiceRemote",
                        "desktop.extSyncChoiceRemoteDesc",
                    ));
            } else {
                let total = conflicts.len();
                let (selected_count, local_count, remote_count) =
                    conflict_counts(&conflicts, &ext.review_choices);
                let all_selected = selected_count == total && !stale && ext.review_complete();
                let summary = s.lang.fmt(
                    "desktop.extSyncSelectionSummary",
                    &[
                        ("selected", selected_count.to_string()),
                        ("total", total.to_string()),
                        ("local", local_count.to_string()),
                        ("remote", remote_count.to_string()),
                    ],
                );
                let hint_text = s.t(if all_selected {
                    "desktop.extSyncAllSelectedHint"
                } else {
                    "desktop.extSyncRemainingHint"
                });
                let bulk_button =
                    |id: &'static str, side: ExternalChoice, label_key: &'static str| {
                        row()
                            .id(id)
                            .flex_1()
                            .min_w_0()
                            .min_h(dp(34.))
                            .px(dp(10.))
                            .py(dp(6.))
                            .justify_center()
                            .rounded(radius::md())
                            .bg(p.surface)
                            .when_else(
                                interactive,
                                |d| {
                                    d.cursor_pointer()
                                        .hover(move |d| d.bg(p.hover))
                                        .active(move |d| d.bg(p.pressed_bg()))
                                        .on_press(s.click(cx, move |s, _, cx| {
                                            if s.settings.cloud.external.is_busy() {
                                                return;
                                            }
                                            if s.settings.cloud.external.fill_all_choices(side) {
                                                let allowed =
                                                    s.settings.cloud.external.review_can_submit();
                                                s.dialog_options(REVIEW_WIDTH, false, allowed);
                                            } else {
                                                s.dialog_options(REVIEW_WIDTH, false, false);
                                            }
                                            cx.notify();
                                        }))
                                },
                                |d| d.cursor_default().opacity(0.45),
                            )
                            .child(paragraph(s.t(label_key), 12.5, p.text).text_center())
                    };
                body = body
                    .child(
                        col()
                            .gap(dp(4.))
                            .flex_shrink_0()
                            .child(
                                p.tabular(
                                    paragraph(summary, 13., p.ink).font_weight(FontWeight::MEDIUM),
                                )
                                .min_h(dp(20.)),
                            )
                            .child(
                                paragraph(
                                    hint_text,
                                    12.,
                                    if all_selected { p.secondary } else { p.muted },
                                )
                                .min_h(dp(18.)),
                            ),
                    )
                    .child(
                        row()
                            .gap(dp(8.))
                            .child(bulk_button(
                                "ext-sync-fill-local",
                                ExternalChoice::Local,
                                "desktop.extSyncFillAllLocal",
                            ))
                            .child(bulk_button(
                                "ext-sync-fill-remote",
                                ExternalChoice::Remote,
                                "desktop.extSyncFillAllRemote",
                            )),
                    );

                let page = ext.clamped_review_page();
                let tz = jiff::tz::TimeZone::system();
                for (index, item) in conflicts
                    .iter()
                    .enumerate()
                    .skip(page * REVIEW_PAGE_SIZE)
                    .take(REVIEW_PAGE_SIZE)
                {
                    let category = s.t(conflict_category_key(&item.kind));
                    let item_title = s.lang.fmt(
                        "cloudSyncE2ee.conflictItem",
                        &[
                            ("index", (index + 1).to_string()),
                            ("category", category.to_string()),
                        ],
                    );
                    let reason_text = s.t(conflict_reason_key(&item.reason));
                    let chosen = ext.review_choices.get(&item.id).copied();
                    let local_time =
                        conflict_time_display(s.lang, item, ExternalChoice::Local, tz.clone());
                    let remote_time =
                        conflict_time_display(s.lang, item, ExternalChoice::Remote, tz.clone());
                    let side_button =
                        |prefix: &'static str, side: ExternalChoice, label_key: &'static str| {
                            let active = chosen == Some(side);
                            let item_id = item.id.clone();
                            row()
                                .id((prefix, index))
                                .flex_1()
                                .min_w_0()
                                .min_h(dp(34.))
                                .px(dp(10.))
                                .py(dp(6.))
                                .gap(dp(8.))
                                .rounded(radius::inner(radius::CARD, 20.))
                                .bg(if active { p.subtle } else { p.bg })
                                .border_1()
                                .border_color(if active { p.accent() } else { p.line })
                                .when_else(
                                    interactive,
                                    |d| {
                                        d.cursor_pointer()
                                            .hover(move |d| {
                                                d.bg(if active { p.subtle } else { p.hover })
                                            })
                                            .active(move |d| d.bg(p.pressed_bg()))
                                            .on_press(s.click(cx, move |s, _, cx| {
                                                if s.settings.cloud.external.is_busy() {
                                                    return;
                                                }
                                                let _ = s
                                                    .settings
                                                    .cloud
                                                    .external
                                                    .set_item_choice(&item_id, side);
                                                let allowed =
                                                    s.settings.cloud.external.review_can_submit();
                                                s.dialog_options(REVIEW_WIDTH, false, allowed);
                                                cx.notify();
                                            }))
                                    },
                                    |d| d.cursor_default().opacity(0.45),
                                )
                                .child(p.check(active))
                                .child(paragraph(s.t(label_key), 12.5, p.text).flex_1())
                        };

                    let meta_block = if item.sensitive {
                        col()
                            .gap(dp(3.))
                            .child(paragraph(s.t("desktop.extSyncTimeUnknown"), 12., p.muted))
                            .child(paragraph(s.t("desktop.extSyncSensitiveRisk"), 12., p.red))
                    } else {
                        col()
                            .gap(dp(2.))
                            .child(p.tabular(paragraph(local_time, 12., p.muted)))
                            .child(p.tabular(paragraph(remote_time, 12., p.muted)))
                    };

                    body = body.child(
                        col()
                            .p(dp(12.))
                            .gap(dp(8.))
                            .rounded(radius::inner(radius::DIALOG, 20.))
                            .bg(p.surface)
                            .child(
                                row()
                                    .justify_between()
                                    .gap(dp(8.))
                                    .items_start()
                                    .child(
                                        paragraph(item_title, 13., p.ink)
                                            .font_weight(FontWeight::SEMIBOLD)
                                            .flex_1()
                                            .min_w_0(),
                                    )
                                    .when(item.sensitive, |d| {
                                        d.child(
                                            p.badge(s.t("desktop.extSyncSensitiveBadge"))
                                                .bg(p.red.opacity(0.10))
                                                .text_color(p.red),
                                        )
                                    }),
                            )
                            .child(paragraph(reason_text, 12., p.secondary))
                            .child(meta_block)
                            .child(
                                row()
                                    .gap(dp(8.))
                                    .child(side_button(
                                        "ext-sync-item-local",
                                        ExternalChoice::Local,
                                        "desktop.extSyncChoiceShortLocal",
                                    ))
                                    .child(side_button(
                                        "ext-sync-item-remote",
                                        ExternalChoice::Remote,
                                        "desktop.extSyncChoiceShortRemote",
                                    )),
                            ),
                    );
                }

                if total > REVIEW_PAGE_SIZE {
                    let pages = total.div_ceil(REVIEW_PAGE_SIZE);
                    let page_btn = |id: &'static str, target: usize, enabled: bool| {
                        p.button(id, s.t(id)).min_w(dp(96.)).when_else(
                            enabled && interactive,
                            |d| {
                                d.on_press(s.click(cx, move |s, _, cx| {
                                    s.settings.cloud.external.review_page = target;
                                    cx.notify();
                                }))
                            },
                            |d| d.opacity(0.35).cursor_default(),
                        )
                    };
                    body = body.child(
                        row()
                            .gap(dp(10.))
                            .justify_center()
                            .child(page_btn(
                                "cloudSyncE2ee.previous",
                                page.saturating_sub(1),
                                page > 0,
                            ))
                            .child(
                                p.numeric(format!("{} / {pages}", page + 1), 13., p.text)
                                    .min_w(dp(56.))
                                    .justify_center()
                                    .flex_shrink_0(),
                            )
                            .child(page_btn(
                                "cloudSyncE2ee.next",
                                (page + 1).min(pages.saturating_sub(1)),
                                page + 1 < pages,
                            )),
                    );
                }
            }

            let check_key = if conflicts.is_empty() {
                "desktop.extSyncReviewNoConflictsCheck"
            } else {
                "desktop.extSyncReviewItemsCheck"
            };
            body.child(crate::motion::Disclosure {
                id: "ext-sync-review-stale".into(),
                body: stale.then(|| {
                    div()
                        .w_full()
                        .px(dp(12.))
                        .py(dp(8.))
                        .rounded(radius::inner(radius::DIALOG, 20.))
                        .bg(p.red.opacity(0.08))
                        .child(paragraph(
                            s.t("desktop.extSyncReviewStaleHint"),
                            12.5,
                            p.red,
                        ))
                }),
            })
            .child(
                row()
                    .id("ext-sync-review-check")
                    .p(dp(12.))
                    .gap(dp(12.))
                    .rounded(radius::inner(radius::DIALOG, 20.))
                    .when_else(
                        interactive,
                        |d| {
                            d.cursor_pointer()
                                .hover(move |d| d.bg(p.card))
                                .active(move |d| d.bg(p.pressed_bg()))
                                .on_press(s.click(cx, |s, _, cx| {
                                    if s.settings.cloud.external.is_busy()
                                        || s.settings.cloud.external.review_stale
                                    {
                                        return;
                                    }
                                    s.settings.cloud.external.review_checked =
                                        !s.settings.cloud.external.review_checked;
                                    let allowed = s.settings.cloud.external.review_can_submit();
                                    s.dialog_options(REVIEW_WIDTH, false, allowed);
                                    cx.notify();
                                }))
                        },
                        |d| d.cursor_default().opacity(0.45),
                    )
                    .child(p.check(checked))
                    .child(paragraph(s.t(check_key), 13., p.text).flex_1()),
            )
        });
        self.dialog_dismiss_label(self.t("common.cancel"));
        self.dialog_options(REVIEW_WIDTH, false, false);
    }
}
