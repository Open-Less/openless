//! External storage status and actions on the sync settings page.
use super::*;

impl Workspace {
    pub(in crate::settings::cloud) fn external_sync_card(
        &self,
        official_status: Option<&Status>,
        cx: &Context<Self>,
    ) -> Div {
        let p = self.p;
        let ext = &self.settings.cloud.external;
        let official_active = is_official_active(official_status);
        let default_status = ExternalSyncStatus::default();
        let status = ext.status.as_ref().unwrap_or(&default_status);
        let configured = status.provider.is_some();
        let actions = external_actions(
            status,
            official_active,
            ext.op_busy,
            ext.pause_pending,
            ext.is_disconnecting(),
        );
        let busy = ext.is_busy() || status.busy;

        let header = row()
            .items_start()
            .gap(dp(12.))
            .child(
                div()
                    .size(dp(40.))
                    .flex_shrink_0()
                    .flex()
                    .items_center()
                    .justify_center()
                    .rounded(radius::inner(radius::CARD, 16.))
                    .bg(p.surface)
                    .child(icon("shield", 20., p.secondary)),
            )
            .child(
                col()
                    .flex_1()
                    .min_w_0()
                    .gap(dp(4.))
                    .child(
                        label(self.t("desktop.extSyncTitle"), 15., p.ink)
                            .font_weight(FontWeight::SEMIBOLD),
                    )
                    .child(paragraph(self.t("desktop.extSyncDesc"), 12.5, p.muted)),
            );

        let last_sync_line = status.last_success.clone().map(|stamp| {
            let time = openless_core::timestamps::local_timestamp(&stamp)
                .map(|dt| dt.strftime("%Y-%m-%d %H:%M").to_string())
                .unwrap_or(stamp);
            p.tabular(paragraph(
                self.lang.fmt("cloudSyncE2ee.lastSync", &[("time", time)]),
                12.,
                p.muted,
            ))
        });

        let status_box = col()
            .p(dp(12.))
            .rounded(radius::inner(radius::CARD, 16.))
            .bg(p.surface)
            .child(
                row()
                    .justify_between()
                    .flex_wrap()
                    .gap(dp(8.))
                    .child(
                        label(self.t(state_label_key(actions.state)), 13.5, p.ink)
                            .font_weight(FontWeight::SEMIBOLD),
                    )
                    .when_some(status.provider, |d, provider| {
                        d.child(
                            row()
                                .gap(dp(6.))
                                .flex_wrap()
                                .child(p.badge(self.t(provider_name_key(provider))))
                                .child(self.status_badge(
                                    "ext-sync-lock-status",
                                    self.t(if status.locked {
                                        "cloudSyncE2ee.keyLocked"
                                    } else {
                                        "cloudSyncE2ee.keyUnlocked"
                                    }),
                                    !status.locked,
                                ))
                                .child(p.badge(self.t(if status.remembered {
                                    "desktop.extSyncKeyRemembered"
                                } else {
                                    "desktop.extSyncKeySessionOnly"
                                }))),
                        )
                    }),
            )
            .child(crate::motion::Disclosure {
                id: "ext-sync-last-success".into(),
                body: (configured && last_sync_line.is_some()).then(|| {
                    div()
                        .pt(dp(10.))
                        .min_h(dp(29.))
                        .flex_shrink_0()
                        .children(last_sync_line)
                }),
            })
            .child(crate::motion::Disclosure {
                id: "ext-sync-busy".into(),
                body: busy.then(|| {
                    row().pt(dp(10.)).min_h(dp(29.)).gap(dp(8.)).child(label(
                        self.t(if ext.pause_pending {
                            "desktop.extSyncPausePending"
                        } else {
                            "desktop.extSyncBusy"
                        }),
                        12.5,
                        p.blue,
                    ))
                }),
            });

        let mut card = self.group_card("").gap(dp(14.)).child(header);

        if !ext.loaded && ext.loading {
            card = card.child(crate::skeleton::settings_rows_sized(
                "ext-sync-skel",
                p,
                1,
                49.,
                0.,
                0.,
            ));
        } else if let Some(provider) = status.provider {
            card = card.child(status_box);

            let review_token = status.review.clone();
            let review_conflicts = status.conflicts.clone();
            let review_notice = review_token.as_ref().map(|_| {
                let message = if status.locked {
                    self.t("desktop.extSyncReviewLockedHint")
                } else if status.conflicts.is_empty() {
                    self.t("desktop.extSyncReviewBanner")
                } else {
                    self.lang
                        .count("desktop.extSyncReviewBannerCount", status.conflicts.len())
                };
                div()
                    .w_full()
                    .px(dp(12.))
                    .py(dp(10.))
                    .rounded(radius::inner(radius::CARD, 16.))
                    .bg(p.subtle)
                    .child(paragraph(message, 12.5, p.ink))
            });
            card = card.child(crate::motion::Disclosure {
                id: "ext-sync-review-notice".into(),
                body: review_notice,
            });

            let mut controls = row().flex_wrap().gap(dp(8.));
            if let Some(token) = review_token {
                let review_btn = if status.locked {
                    p.button("ext-sync-review", self.t("desktop.extSyncReviewAction"))
                } else {
                    p.primary("ext-sync-review", self.t("desktop.extSyncReviewAction"))
                };
                controls = controls.child(review_btn.when_else(
                    actions.can_review,
                    |d| {
                        d.on_press(self.click(cx, move |s, w, cx| {
                            s.open_external_review(token.clone(), review_conflicts.clone(), w, cx)
                        }))
                    },
                    |d| d.cursor_default().opacity(0.45),
                ));
            }
            if status.locked {
                controls = controls.child(
                    p.primary("ext-sync-unlock", self.t("desktop.extSyncUnlock"))
                        .when_else(
                            actions.can_unlock,
                            |d| {
                                d.on_press(self.click(cx, |s, w, cx| s.open_external_unlock(w, cx)))
                            },
                            |d| d.cursor_default().opacity(0.45),
                        ),
                );
            }
            controls = controls.child(
                p.morph(
                    "ext-sync-sync-now-state",
                    p.control("ext-sync-sync-now")
                        .bg(p.surface)
                        .rounded(radius::md())
                        .when_else(
                            actions.can_sync_now,
                            |d| {
                                d.on_press(self.click(cx, |s, _, cx| {
                                    s.run_external_op(ExternalOp::SyncNow, cx)
                                }))
                            },
                            |d| d.cursor_default().opacity(0.45),
                        ),
                    self.t("desktop.extSyncSyncNow"),
                    p.text,
                )
                .leading("refresh", 14., p.secondary)
                .pad_x(12.)
                .height(33.)
                .min_w(104.)
                .busy(busy),
            );
            if status.enabled {
                let pause_idle = self.t("desktop.extSyncPause");
                let pause_waiting = self.t("desktop.extSyncPausePendingShort");
                let pause_label = if ext.pause_pending {
                    pause_waiting.clone()
                } else {
                    pause_idle.clone()
                };
                controls = controls.child(
                    p.morph(
                        "ext-sync-pause-state",
                        p.control("ext-sync-pause")
                            .bg(p.surface)
                            .rounded(radius::md())
                            .when_else(
                                actions.can_pause,
                                |d| {
                                    d.on_press(
                                        self.click(cx, |s, w, cx| s.open_external_pause(w, cx)),
                                    )
                                },
                                |d| d.cursor_default().opacity(0.45),
                            ),
                        pause_label,
                        p.text,
                    )
                    .leading("pause", 13., p.secondary)
                    .lock_labels([pause_idle, pause_waiting])
                    .pad_x(12.)
                    .height(33.)
                    .busy(false),
                );
            } else {
                controls = controls
                    .child(
                        p.button("ext-sync-resume", self.t("desktop.extSyncResume"))
                            .child(icon("play", 13., p.secondary))
                            .when_else(
                                actions.can_resume,
                                |d| {
                                    d.on_press(self.click(cx, |s, _, cx| {
                                        s.run_external_op(ExternalOp::SetEnabled(true), cx)
                                    }))
                                },
                                |d| d.cursor_default().opacity(0.45),
                            ),
                    )
                    .child(
                        p.button(
                            "ext-sync-update-credentials",
                            self.t("desktop.extSyncUpdateCredsAction"),
                        )
                        .child(icon("pencil", 13., p.secondary))
                        .when_else(
                            actions.can_update_credentials,
                            |d| {
                                d.on_press(self.click(cx, |s, w, cx| {
                                    s.open_external_update_credentials(w, cx)
                                }))
                            },
                            |d| d.cursor_default().opacity(0.45),
                        ),
                    );
            }
            controls = controls.child(
                p.button("ext-sync-disconnect", self.t("desktop.extSyncDisconnect"))
                    .text_color(p.red)
                    .child(icon("link", 13., p.red))
                    .when_else(
                        actions.can_disconnect,
                        |d| {
                            d.on_press(self.click(cx, |s, w, cx| s.open_external_disconnect(w, cx)))
                        },
                        |d| d.cursor_default().opacity(0.45),
                    ),
            );
            card = card
                .child(controls)
                .child(paragraph(self.t(provider_hint_key(provider)), 12., p.muted))
                .child(paragraph(
                    self.t("desktop.extSyncConfiguredNote"),
                    12.,
                    p.muted,
                ));
        } else {
            card = card.child(status_box);
            let allow_setup =
                ext.loaded && can_configure_external(official_active, configured, ext.is_busy());
            let selected = ext.selected_provider;
            let segs = p.segments();
            let mut picker = segs.equal_track().w_full();
            for provider in PROVIDERS {
                let is_sel = selected == Some(provider);
                picker = picker.child(
                    segs.equal_item(
                        provider_id(provider),
                        self.t(provider_name_key(provider)),
                        is_sel,
                    )
                    .when_else(
                        allow_setup,
                        |d| {
                            d.on_press(self.click(cx, move |s, _, cx| {
                                s.settings.cloud.external.selected_provider = Some(provider);
                                s.settings.cloud.external.op_error = None;
                                cx.notify();
                            }))
                        },
                        |d| d.cursor_default().opacity(0.45),
                    ),
                );
            }
            let summary_text = selected
                .map(|prov| self.t(provider_hint_key(prov)))
                .unwrap_or_else(|| self.t("desktop.extSyncSelectTargetPrompt"));
            let can_open = allow_setup && selected.is_some();
            card = card
                .child(crate::motion::Disclosure {
                    id: "ext-sync-official-active".into(),
                    body: official_active.then(|| {
                        div()
                            .w_full()
                            .px(dp(12.))
                            .py(dp(10.))
                            .rounded(radius::inner(radius::CARD, 16.))
                            .bg(p.surface)
                            .child(paragraph(
                                self.t("desktop.extSyncOfficialActiveHint"),
                                12.5,
                                p.secondary,
                            ))
                    }),
                })
                .child(picker)
                .child(
                    row()
                        .justify_between()
                        .flex_wrap()
                        .gap(dp(12.))
                        .child(div().flex_1().min_w_0().min_h(dp(20.)).child(paragraph(
                            summary_text,
                            12.,
                            p.muted,
                        )))
                        .child(
                            p.primary("ext-sync-setup", self.t("desktop.extSyncSetupAction"))
                                .min_w(dp(92.))
                                .when_else(
                                    can_open,
                                    |d| {
                                        if let Some(target) = selected.filter(|_| allow_setup) {
                                            d.on_press(self.click(cx, move |s, w, cx| {
                                                s.open_external_consent(target, w, cx)
                                            }))
                                        } else {
                                            d.cursor_default().opacity(0.45)
                                        }
                                    },
                                    |d| d.cursor_default().opacity(0.45),
                                ),
                        ),
                );
        }

        // Always reserve 1 line height so errors in narrow windows do not jump layout (#028).
        let active_error = status
            .error
            .as_deref()
            .map(|code| external_error_message(self.lang, code))
            .or_else(|| ext.op_error.clone());
        let retry_load = !ext.loaded && ext.op_error.is_some();
        card.child(crate::motion::Disclosure {
            id: "ext-sync-error".into(),
            body: Some(div().w_full().min_h(dp(21.)).flex_shrink_0().when_some(
                active_error,
                |d, message| {
                    d.child(
                        row()
                            .justify_between()
                            .flex_wrap()
                            .gap(dp(8.))
                            .px(dp(12.))
                            .py(dp(10.))
                            .rounded(radius::inner(radius::CARD, 16.))
                            .bg(p.red.opacity(0.08))
                            .child(paragraph(message, 12.5, p.red).flex_1())
                            .when(retry_load, |r| {
                                r.child(
                                    p.button(
                                        "ext-sync-retry-load",
                                        self.t("desktop.extSyncRetryLoad"),
                                    )
                                    .when_else(
                                        !ext.loading,
                                        |b| {
                                            b.on_press(
                                                self.click(cx, |s, _, cx| s.refresh_external(cx)),
                                            )
                                        },
                                        |b| b.cursor_default().opacity(0.45),
                                    ),
                                )
                            }),
                    )
                },
            )),
        })
    }
}
