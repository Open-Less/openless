use super::*;

pub(super) struct Review {
    scope: Scope,
    preview: RestorePreview,
    mode: RestoreMode,
    page: usize,
    choices: BTreeMap<String, ConflictSide>,
    enable: bool,
}
const PAGE: usize = 20;
pub(super) fn matches(status: &Status, view: &RestorePreview) -> bool {
    status.remote_revision.as_deref() == Some(view.observed_revision.as_str())
        && status.local_generation == view.local_generation
}
impl Review {
    fn complete(&self) -> bool {
        self.mode != RestoreMode::Merge
            || self
                .preview
                .conflicts
                .iter()
                .all(|item| self.choices.contains_key(&item.id))
    }
    fn current(&self, core: &OpenLessBackend) -> bool {
        self.scope
            .check(core)
            .is_ok_and(|status| matches(&status, &self.preview) && !status.recovery_required)
    }
    fn changes(&self) -> Vec<SyncConflictChoice> {
        if self.mode != RestoreMode::Merge {
            return Vec::new();
        }
        self.preview
            .conflicts
            .iter()
            .filter_map(|item| {
                self.choices.get(&item.id).map(|side| SyncConflictChoice {
                    id: item.id.clone(),
                    side: *side,
                })
            })
            .collect()
    }
}
impl Workspace {
    pub(super) fn refresh_review(&mut self, cx: &mut Context<Self>) {
        if let Some(review) = &self.settings.cloud.review {
            let allowed = self.settings.cloud.checked
                && review.complete()
                && review.current(&self.desktop.core);
            self.dialog_options(655., review.mode != RestoreMode::Merge, allowed);
            cx.notify()
        }
    }
    pub(super) fn restore_review(
        &mut self,
        scope: Scope,
        preview: RestorePreview,
        enable: bool,
        w: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let mode = preview.recommended_mode.unwrap_or(RestoreMode::Merge);
        self.settings.cloud.review = Some(Review {
            scope,
            preview,
            mode,
            page: 0,
            choices: Default::default(),
            enable,
        });
        self.settings.cloud.checked = false;
        self.dialog(
            crate::actions::DialogSpec::new(
                self.t("cloudSyncE2ee.restoreTitle"),
                self.t("cloudSyncE2ee.restoreDescription"),
                self.t("cloudSyncE2ee.applyRestore"),
            ),
            w,
            cx,
            |s, _, _, cx| {
                let Some(review) = &s.settings.cloud.review else {
                    return;
                };
                if !review.current(&s.desktop.core) {
                    return s.problem(s.t("cloudSyncE2ee.errors.changed"), cx);
                }
                if !review.complete() || !s.settings.cloud.checked {
                    return;
                }
                let op = Operation::Apply {
                    preview: review.preview.preview_id.clone(),
                    mode: review.mode,
                    choices: review.changes(),
                    enable: review.enable,
                };
                s.cloud_operation(op, review.scope.clone(), cx);
            },
        );
        self.dialog_content(|s, cx| s.review_contents(cx));
        self.refresh_review(cx);
    }
    fn review_contents(&self, cx: &Context<Self>) -> Div {
        let Some(review) = &self.settings.cloud.review else {
            return col();
        };
        let p = self.p;
        let view = &review.preview;
        let category = |key: &str| {
            self.lang
                .find(&format!("cloudSyncE2ee.categories.{key}"))
                .unwrap_or_else(|| self.t("cloudSyncE2ee.categories.other"))
        };
        let mut contents = col()
            .gap(dp(12.))
            .flex_shrink_0()
            .when(view.unconfirmed_operation_id.is_some(), |d| {
                d.child(paragraph(
                    self.t("cloudSyncE2ee.errors.outcomeUnknown"),
                    13.,
                    p.red,
                ))
            })
            .child(
                row().gap(dp(6.)).flex_wrap().children(
                    view.counts
                        .iter()
                        .filter(|(_, n)| **n > 0)
                        .map(|(key, count)| {
                            p.badge(format!("{} · {}", category(key), self.lang.number(count)))
                                .bg(p.card)
                        }),
                ),
            )
            .when(!view.device_settings_to_review.is_empty(), |d| {
                d.child(paragraph(
                    self.lang.count(
                        "cloudSyncE2ee.deviceReview",
                        view.device_settings_to_review.len(),
                    ),
                    13.,
                    p.secondary,
                ))
            })
            .child(paragraph(
                self.t("cloudSyncE2ee.platformKeysPreserved"),
                12.,
                p.secondary,
            ))
            .child(
                label(self.t("cloudSyncE2ee.restoreMode"), 14., p.ink)
                    .font_weight(FontWeight::SEMIBOLD),
            );
        for (mode, key, time, os) in [
            (
                RestoreMode::KeepLocal,
                "cloudSyncE2ee.keepLocal",
                view.local_updated_at.as_ref(),
                view.local_device_os.as_ref(),
            ),
            (
                RestoreMode::Replace,
                "cloudSyncE2ee.replace",
                view.remote_updated_at.as_ref(),
                view.remote_device_os.as_ref(),
            ),
            (RestoreMode::Merge, "cloudSyncE2ee.merge", None, None),
        ] {
            let selected = review.mode == mode;
            let detail = time
                .and_then(|s| chrono::DateTime::parse_from_rfc3339(s).ok())
                .map(|time| {
                    time.with_timezone(&chrono::Local)
                        .format("%Y-%m-%d %H:%M")
                        .to_string()
                });
            contents = contents.child(
                row()
                    .id(key)
                    .gap(dp(8.))
                    .p(dp(12.))
                    .rounded(radius::inner(radius::DIALOG, 20.))
                    .cursor_pointer()
                    .bg(if selected { p.subtle } else { p.card })
                    .child(p.check(selected))
                    .child(paragraph(self.t(key), 13., p.ink).flex_1())
                    .when(view.recommended_mode == Some(mode), |d| {
                        d.child(p.badge(self.t("cloudSyncE2ee.latestTag")))
                    })
                    .when_some(os, |d, os| d.child(label(os.clone(), 11., p.muted)))
                    .when_some(detail, |d, text| d.child(label(text, 11., p.muted)))
                    .on_press(self.click(cx, move |s, _, cx| {
                        if s.settings.cloud.busy {
                            return;
                        }
                        if let Some(active) = &mut s.settings.cloud.review {
                            active.mode = mode;
                        }
                        s.settings.cloud.checked = false;
                        s.refresh_review(cx)
                    })),
            );
        }
        match review.mode {
            RestoreMode::KeepLocal => {
                contents = contents.child(paragraph(
                    self.t("cloudSyncE2ee.keepLocalHint"),
                    13.,
                    p.text,
                ))
            }
            RestoreMode::Replace => {
                contents = contents.child(paragraph(
                    self.t("cloudSyncE2ee.replaceWarning"),
                    13.,
                    p.red,
                ))
            }
            RestoreMode::Merge if !view.conflicts.is_empty() => {
                let total = view.conflicts.len();
                let progress = self.lang.fmt(
                    "cloudSyncE2ee.conflictProgress",
                    &[
                        ("selected", review.choices.len().to_string()),
                        ("total", total.to_string()),
                    ],
                );
                contents = contents
                    .child(paragraph(
                        self.t("cloudSyncE2ee.mergeOverwriteDirection"),
                        13.,
                        p.secondary,
                    ))
                    .child(p.numeric(progress, 13., p.ink));
                for (index, item) in view
                    .conflicts
                    .iter()
                    .enumerate()
                    .skip(review.page * PAGE)
                    .take(PAGE)
                {
                    let title = self.lang.fmt(
                        "cloudSyncE2ee.conflictItem",
                        &[
                            ("index", (index + 1).to_string()),
                            ("category", category(&item.kind).to_string()),
                        ],
                    );
                    let reason = self
                        .lang
                        .find(&format!("cloudSyncE2ee.conflictReasons.{}", item.reason))
                        .unwrap_or_else(|| self.t("cloudSyncE2ee.conflictReasons.other"));
                    let mut group = self
                        .group_card("")
                        .gap(dp(7.))
                        .child(paragraph(title, 13., p.ink).font_weight(FontWeight::SEMIBOLD))
                        .child(paragraph(reason, 12., p.muted));
                    for (side, key, name) in [
                        (
                            ConflictSide::Local,
                            "cloudSyncE2ee.conflictLocal",
                            &item.local_label,
                        ),
                        (
                            ConflictSide::Cloud,
                            "cloudSyncE2ee.conflictCloud",
                            &item.cloud_label,
                        ),
                    ] {
                        let active = review.choices.get(&item.id) == Some(&side);
                        let id = item.id.clone();
                        group = group.child(
                            p.control((key, index))
                                .justify_start()
                                .p(dp(9.))
                                .child(p.check(active))
                                .child(label(self.t(key), 13., p.text))
                                .when_some(name.as_ref(), |d, name| {
                                    d.child(
                                        p.truncated(name.clone(), 12., FontWeight::NORMAL, p.muted)
                                            .flex_1(),
                                    )
                                })
                                .on_press(self.click(cx, move |s, _, cx| {
                                    if s.settings.cloud.busy {
                                        return;
                                    }
                                    if let Some(review) = &mut s.settings.cloud.review {
                                        review.choices.insert(id.clone(), side);
                                    }
                                    s.settings.cloud.checked = false;
                                    s.refresh_review(cx)
                                })),
                        );
                    }
                    contents = contents.child(group)
                }
                if total > PAGE {
                    let pages = total.div_ceil(PAGE);
                    let button = |id: &'static str, index: usize, enabled: bool| {
                        p.button(id, self.t(id)).when_else(
                            enabled,
                            |d| {
                                d.on_press(self.click(cx, move |s, _, cx| {
                                    if let Some(r) = s.settings.cloud.review.as_mut() {
                                        r.page = index;
                                        cx.notify()
                                    }
                                }))
                            },
                            |d| d.opacity(0.35).cursor_default(),
                        )
                    };
                    contents = contents.child(
                        row()
                            .gap(dp(10.))
                            .justify_center()
                            .child(button(
                                "cloudSyncE2ee.previous",
                                review.page.saturating_sub(1),
                                review.page > 0,
                            ))
                            .child(
                                p.numeric(format!("{} / {pages}", review.page + 1), 13., p.text)
                                    .min_w(dp(48.))
                                    .justify_center()
                                    .flex_shrink_0(),
                            )
                            .child(button(
                                "cloudSyncE2ee.next",
                                (review.page + 1).min(pages.saturating_sub(1)),
                                review.page + 1 < pages,
                            )),
                    )
                }
            }
            RestoreMode::Merge => {
                contents = contents.child(self.empty_state(
                    "cloud-merge-no-conflicts",
                    EmptySize::Row,
                    EmptyKind::AllDone,
                    self.t("emptyStates.allDone.mergeNoConflictsTitle"),
                ));
            }
        }
        contents
            .child(crate::motion::Disclosure {
                id: "cloud-review-stale".into(),
                body: (!review.current(&self.desktop.core)).then(|| {
                    div().child(paragraph(
                        self.t("cloudSyncE2ee.errors.changed"),
                        13.,
                        p.red,
                    ))
                }),
            })
            .child(self.review_check("cloudSyncE2ee.restoreCheck", cx))
    }
}
