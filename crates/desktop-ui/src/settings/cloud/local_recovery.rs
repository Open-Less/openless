use super::*;
use openless_core::cloud_sync_e2ee_store::{
    LocalRecoveryKind, LocalRecoveryReport, QuarantinedCandidateSummary,
};

enum RecoveryAction {
    Retry,
    Quarantine,
    AcceptLocal(String),
}

fn recovery_error_key(error: &anyhow::Error) -> String {
    if let Some(reason) = error.downcast_ref::<openless_core::BackendError>() {
        reason
            .details
            .as_ref()
            .and_then(|v| v["reason"].as_str())
            .unwrap_or(&reason.message)
            .to_owned()
    } else {
        error.to_string()
    }
}

fn format_timestamp(raw: &str) -> Option<String> {
    chrono::DateTime::parse_from_rfc3339(raw).ok().map(|dt| {
        dt.with_timezone(&chrono::Local)
            .format("%Y-%m-%d %H:%M")
            .to_string()
    })
}

impl Workspace {
    /// Strictly read-only off-main-thread query of local sync recovery state.
    /// Never runs disk I/O on the UI thread and never writes to local stores.
    pub(super) fn refresh_local_recovery(&mut self, cx: &mut Context<Self>) {
        let core = self.desktop.core.clone();
        self.settings.cloud.recovery_epoch += 1;
        self.settings.cloud.recovery_loading = true;
        let epoch = self.settings.cloud.recovery_epoch;
        self.work(
            cx,
            async move {
                tokio::task::spawn_blocking(move || core.local_sync_recovery_report())
                    .await
                    .map_err(anyhow::Error::from)?
                    .map_err(anyhow::Error::from)
            },
            move |s, result, _| {
                if epoch != s.settings.cloud.recovery_epoch {
                    return;
                }
                s.settings.cloud.recovery_loading = false;
                match result {
                    Ok(report) => {
                        let active_changed = s
                            .settings
                            .cloud
                            .local_recovery
                            .as_ref()
                            .and_then(state::active_quarantine)
                            != state::active_quarantine(&report);
                        if active_changed {
                            s.settings.cloud.quarantine_inspection = None;
                        }
                        s.settings.cloud.local_recovery = Some(report);
                        s.settings.cloud.recovery_error = None;
                    }
                    Err(error) => {
                        let key = recovery_error_key(&error);
                        s.settings.cloud.recovery_error = Some(error_message(s.lang, &key));
                    }
                }
            },
        );
    }

    fn run_local_recovery_action(&mut self, action: RecoveryAction, cx: &mut Context<Self>) {
        if self.settings.cloud.busy {
            return;
        }
        let success_key = match &action {
            RecoveryAction::Retry => "cloudSyncE2ee.localRecovery.retryDone",
            RecoveryAction::Quarantine => "cloudSyncE2ee.localRecovery.quarantineDone",
            RecoveryAction::AcceptLocal(_) => "cloudSyncE2ee.localRecovery.acceptDone",
        };
        let modal = self.has_dialog().then(|| self.modal_id());
        self.dialog_busy(true);
        self.settings.cloud.busy = true;
        self.settings.cloud.recovery_error = None;
        let core = self.desktop.core.clone();
        self.work(
            cx,
            async move {
                match action {
                    RecoveryAction::Retry => Ok(core.retry_local_sync_recovery().await?),
                    RecoveryAction::Quarantine => Ok(core.quarantine_local_sync_recovery().await?),
                    RecoveryAction::AcceptLocal(quarantine_id) => {
                        Ok(core.accept_quarantined_local_state(&quarantine_id).await?)
                    }
                }
            },
            move |s, result, cx| {
                s.settings.cloud.busy = false;
                let owner = modal.is_some_and(|id| s.modal_id() == id && s.has_dialog());
                match result {
                    Ok(report) => {
                        if owner {
                            s.confirmed(cx);
                        }
                        s.settings.cloud.quarantine_inspection = None;
                        s.settings.cloud.recovery_error = None;
                        s.settings.cloud.error = None;
                        s.settings.cloud.local_recovery = Some(report);
                        s.reload(cx);
                        s.refresh_cloud(cx);
                        let msg = s.t(success_key);
                        s.toast(msg, false, cx);
                    }
                    Err(error) => {
                        let key = recovery_error_key(&error);
                        let label = error_message(s.lang, &key);
                        if owner {
                            s.problem(label, cx);
                        } else {
                            s.settings.cloud.recovery_error = Some(label);
                        }
                        s.refresh_local_recovery(cx);
                    }
                }
            },
        );
        cx.notify();
    }

    fn inspect_active_quarantine(&mut self, quarantine_id: String, cx: &mut Context<Self>) {
        if self.settings.cloud.busy || self.settings.cloud.recovery_inspecting {
            return;
        }
        self.settings.cloud.recovery_inspecting = true;
        self.settings.cloud.recovery_error = None;
        let core = self.desktop.core.clone();
        self.work(
            cx,
            async move {
                Ok(core
                    .inspect_quarantined_sync_recovery(&quarantine_id)
                    .await?)
            },
            move |s, result, _| {
                s.settings.cloud.recovery_inspecting = false;
                match result {
                    Ok(summary) => {
                        if !s
                            .settings
                            .cloud
                            .local_recovery
                            .as_ref()
                            .and_then(state::active_quarantine)
                            .is_some_and(|record| record.quarantine_id == summary.quarantine_id)
                        {
                            return;
                        }
                        s.settings.cloud.quarantine_inspection = Some(summary);
                        s.settings.cloud.recovery_error = None;
                    }
                    Err(error) => {
                        let key = recovery_error_key(&error);
                        s.settings.cloud.recovery_error = Some(error_message(s.lang, &key));
                    }
                }
            },
        );
        cx.notify();
    }

    fn open_quarantine_confirmation(
        &mut self,
        report: &LocalRecoveryReport,
        w: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let is_identity_fault = report.kind == LocalRecoveryKind::IdentityUnavailable;
        let runtime_blocked = !report.local_runtime_available || !report.local_editing_available;
        self.settings.cloud.checked = false;
        self.dialog(
            crate::actions::DialogSpec::new(
                self.t("cloudSyncE2ee.localRecovery.quarantineTitle"),
                self.t("cloudSyncE2ee.localRecovery.quarantineDescription"),
                self.t("cloudSyncE2ee.localRecovery.quarantineConfirm"),
            ),
            w,
            cx,
            |s, _, _, cx| {
                if !s.settings.cloud.checked {
                    return;
                }
                s.run_local_recovery_action(RecoveryAction::Quarantine, cx);
            },
        );
        self.dialog_content(move |s, cx| {
            let p = s.p;
            col()
                .gap(dp(10.))
                .when(runtime_blocked, |d| {
                    d.child(paragraph(
                        s.t("cloudSyncE2ee.localRecovery.quarantineUnblocksLocal"),
                        13.,
                        p.ink,
                    ))
                })
                .child(paragraph(
                    s.t("cloudSyncE2ee.localRecovery.quarantinePreservesEvidence"),
                    13.,
                    p.secondary,
                ))
                .when(is_identity_fault, |d| {
                    d.child(paragraph(
                        s.t("cloudSyncE2ee.localRecovery.quarantineIdentityHint"),
                        13.,
                        p.secondary,
                    ))
                })
                .child(paragraph(
                    s.t("cloudSyncE2ee.localRecovery.quarantineKeepsPaused"),
                    13.,
                    p.secondary,
                ))
                .child(s.review_check("cloudSyncE2ee.localRecovery.quarantineCheck", cx))
        });
        self.dialog_dismiss_label(self.t("common.cancel"));
        self.dialog_options(580., false, false);
    }

    fn open_accept_local_confirmation(
        &mut self,
        quarantine_id: String,
        w: &mut Window,
        cx: &mut Context<Self>,
    ) {
        self.settings.cloud.checked = false;
        self.dialog(
            crate::actions::DialogSpec::new(
                self.t("cloudSyncE2ee.localRecovery.acceptTitle"),
                self.t("cloudSyncE2ee.localRecovery.acceptDescription"),
                self.t("cloudSyncE2ee.localRecovery.acceptConfirm"),
            ),
            w,
            cx,
            move |s, _, _, cx| {
                if !s.settings.cloud.checked {
                    return;
                }
                s.run_local_recovery_action(RecoveryAction::AcceptLocal(quarantine_id.clone()), cx);
            },
        );
        self.dialog_content(|s, cx| {
            let p = s.p;
            col()
                .gap(dp(10.))
                .child(paragraph(
                    s.t("cloudSyncE2ee.localRecovery.acceptKeepsCurrent"),
                    13.,
                    p.secondary,
                ))
                .child(paragraph(
                    s.t("cloudSyncE2ee.localRecovery.acceptReviewCloudHint"),
                    13.,
                    p.secondary,
                ))
                .child(s.review_check("cloudSyncE2ee.localRecovery.acceptCheck", cx))
        });
        self.dialog_dismiss_label(self.t("common.cancel"));
        self.dialog_options(580., false, false);
    }

    fn open_reset_local_cache_confirmation(&mut self, w: &mut Window, cx: &mut Context<Self>) {
        self.destructive(
            self.t("cloudSyncE2ee.resetCache.title"),
            self.t("cloudSyncE2ee.resetCache.description"),
            self.t("cloudSyncE2ee.resetCache.confirm"),
            w,
            cx,
            |s, _, cx| {
                if s.settings.cloud.busy {
                    return;
                }
                let modal = s.has_dialog().then(|| s.modal_id());
                s.dialog_busy(true);
                s.settings.cloud.busy = true;
                s.settings.cloud.error = None;
                let core = s.desktop.core.clone();
                s.work(
                    cx,
                    async move {
                        core.cloud_sync_e2ee_reset_local_state().await?;
                        Ok(())
                    },
                    move |s, result, cx| {
                        s.settings.cloud.busy = false;
                        let owner = modal.is_some_and(|id| s.modal_id() == id && s.has_dialog());
                        match result {
                            Ok(()) => {
                                if owner {
                                    s.confirmed(cx);
                                }
                                s.settings.cloud.error = None;
                                s.refresh_cloud(cx);
                                s.toast(s.t("cloudSyncE2ee.resetCache.done"), false, cx);
                            }
                            Err(error) => {
                                let key = recovery_error_key(&error);
                                let label = error_message(s.lang, &key);
                                if owner {
                                    s.problem(label, cx);
                                } else {
                                    s.settings.cloud.error = Some(label);
                                }
                                s.refresh_local_recovery(cx);
                            }
                        }
                    },
                );
                cx.notify();
            },
        );
    }

    fn quarantine_inspection_box(&self, summary: &QuarantinedCandidateSummary) -> Div {
        let p = self.p;
        let phase_key = if summary.durable_phase_committed {
            "cloudSyncE2ee.localRecovery.inspectionCommitted"
        } else {
            "cloudSyncE2ee.localRecovery.inspectionUncommitted"
        };
        let counts = self.lang.fmt(
            "cloudSyncE2ee.localRecovery.inspectionCounts",
            &[
                ("before", summary.before_document_count.to_string()),
                ("after", summary.after_document_count.to_string()),
            ],
        );
        col()
            .p(dp(12.))
            .gap(dp(6.))
            .rounded(radius::inner(radius::CARD, 16.))
            .bg(p.surface)
            .child(
                label(
                    self.t("cloudSyncE2ee.localRecovery.inspectionTitle"),
                    12.5,
                    p.ink,
                )
                .font_weight(FontWeight::SEMIBOLD),
            )
            .child(paragraph(
                self.t(state::candidate_match_key(summary.local_match)),
                12.,
                p.secondary,
            ))
            .child(p.tabular(paragraph(counts, 12., p.muted)))
            .child(paragraph(self.t(phase_key), 12., p.muted))
            .child(paragraph(
                self.t("cloudSyncE2ee.localRecovery.noAutoCandidateReplay"),
                11.5,
                p.muted,
            ))
    }

    pub(super) fn local_recovery_card(&self, cx: &Context<Self>) -> Option<Div> {
        let p = self.p;
        let busy = self.settings.cloud.busy;
        let inspecting = self.settings.cloud.recovery_inspecting;
        let Some(report) = self.settings.cloud.local_recovery.as_ref() else {
            let error = self.settings.cloud.recovery_error.clone()?;
            return Some(
                self.group_card("cloudSyncE2ee.localRecovery.title")
                    .gap(dp(12.))
                    .child(paragraph(error, 12.5, p.red))
                    .child(
                        row().child(
                            p.button("retry-local-recovery-report", self.t("common.retry"))
                                .when_else(
                                    !self.settings.cloud.recovery_loading,
                                    |d| {
                                        d.on_press(
                                            self.click(cx, |s, _, cx| s.refresh_local_recovery(cx)),
                                        )
                                    },
                                    |d| d.cursor_default().opacity(0.45),
                                ),
                        ),
                    ),
            );
        };
        if !state::has_local_recovery_issue(report) {
            return None;
        }
        let runtime_text = if report.local_runtime_available {
            "cloudSyncE2ee.localRecovery.runtimeReady"
        } else {
            "cloudSyncE2ee.localRecovery.runtimePaused"
        };
        let editing_text = if report.local_editing_available {
            "cloudSyncE2ee.localRecovery.editingReady"
        } else {
            "cloudSyncE2ee.localRecovery.editingPaused"
        };
        let sync_text = if report.sync_fenced {
            "cloudSyncE2ee.localRecovery.syncPaused"
        } else {
            "cloudSyncE2ee.localRecovery.syncUnfenced"
        };
        let active_record = state::active_quarantine(report);
        let detail_key = match report.kind {
            LocalRecoveryKind::PendingRestore if report.pending_journal_ready => {
                "cloudSyncE2ee.localRecovery.detailPendingReady"
            }
            LocalRecoveryKind::PendingRestore => "cloudSyncE2ee.localRecovery.detailPendingUnready",
            LocalRecoveryKind::SyncMetadataDirty => {
                "cloudSyncE2ee.localRecovery.detailMetadataDirty"
            }
            LocalRecoveryKind::Quarantined => "cloudSyncE2ee.localRecovery.detailQuarantined",
            LocalRecoveryKind::IdentityUnavailable => {
                "cloudSyncE2ee.localRecovery.detailIdentityUnavailable"
            }
            LocalRecoveryKind::Healthy => "cloudSyncE2ee.localRecovery.detailSyncFenced",
        };
        let mut actions = row().flex_wrap().gap(dp(8.));
        if state::can_retry_local_recovery(report) {
            actions = actions.child(
                p.primary(
                    "local-recovery-retry",
                    self.t("cloudSyncE2ee.localRecovery.retryAction"),
                )
                .when_else(
                    !busy,
                    |d| {
                        d.on_press(self.click(cx, |s, _, cx| {
                            s.run_local_recovery_action(RecoveryAction::Retry, cx)
                        }))
                    },
                    |d| d.cursor_default().opacity(0.45),
                ),
            );
        }
        if state::can_accept_quarantined_local(report)
            && let Some(record) = state::active_quarantine(report)
        {
            let quarantine_id = record.quarantine_id.clone();
            actions = actions.child(
                p.primary(
                    "local-recovery-accept",
                    self.t("cloudSyncE2ee.localRecovery.acceptAction"),
                )
                .when_else(
                    !busy,
                    |d| {
                        d.on_press(self.click(cx, move |s, w, cx| {
                            s.open_accept_local_confirmation(quarantine_id.clone(), w, cx)
                        }))
                    },
                    |d| d.cursor_default().opacity(0.45),
                ),
            );
        }
        if state::can_quarantine_local_recovery(report) {
            let snapshot = report.clone();
            actions = actions.child(
                p.button(
                    "local-recovery-quarantine",
                    self.t("cloudSyncE2ee.localRecovery.quarantineAction"),
                )
                .when_else(
                    !busy,
                    |d| {
                        d.on_press(self.click(cx, move |s, w, cx| {
                            s.open_quarantine_confirmation(&snapshot, w, cx)
                        }))
                    },
                    |d| d.cursor_default().opacity(0.45),
                ),
            );
        }
        if state::can_inspect_active_quarantine(report)
            && let Some(quarantine_id) =
                state::active_quarantine(report).map(|record| record.quarantine_id.clone())
        {
            actions = actions.child(
                p.button(
                    "local-recovery-inspect",
                    self.t("cloudSyncE2ee.localRecovery.inspectAction"),
                )
                .when_else(
                    !busy && !inspecting,
                    |d| {
                        d.on_press(self.click(cx, move |s, _, cx| {
                            s.inspect_active_quarantine(quarantine_id.clone(), cx)
                        }))
                    },
                    |d| d.cursor_default().opacity(0.45),
                ),
            );
        }

        let mut card = self
            .group_card("cloudSyncE2ee.localRecovery.title")
            .gap(dp(12.))
            .child(
                row()
                    .justify_between()
                    .flex_wrap()
                    .gap(dp(8.))
                    .child(
                        label(self.t(state::recovery_kind_key(&report.kind)), 13.5, p.ink)
                            .font_weight(FontWeight::SEMIBOLD),
                    )
                    .child(
                        row()
                            .gap(dp(6.))
                            .flex_wrap()
                            .child(self.status_badge(
                                "local-recovery-runtime",
                                self.t(runtime_text),
                                report.local_runtime_available,
                            ))
                            .child(self.status_badge(
                                "local-recovery-editing",
                                self.t(editing_text),
                                report.local_editing_available,
                            ))
                            .child(p.badge(self.t(sync_text))),
                    ),
            )
            .child(paragraph(self.t(detail_key), 12.5, p.secondary))
            .when_some(active_record, |d, record| {
                let mut evidence = row().gap(dp(6.)).flex_wrap();
                evidence =
                    evidence.child(p.badge(self.t(state::quarantine_reason_key(&record.reason))));
                if let Some(time) = format_timestamp(&record.created_at) {
                    evidence = evidence.child(p.badge(time));
                }
                if record.preserved_journal {
                    evidence = evidence
                        .child(p.badge(self.t("cloudSyncE2ee.localRecovery.preservedJournal")));
                }
                if record.preserved_local_snapshot {
                    evidence = evidence
                        .child(p.badge(self.t("cloudSyncE2ee.localRecovery.preservedSnapshot")));
                }
                if record.preserved_protected_cache {
                    evidence = evidence
                        .child(p.badge(self.t("cloudSyncE2ee.localRecovery.preservedCache")));
                }
                d.child(evidence)
            })
            .when(report.active_restore_in_progress, |d| {
                d.child(paragraph(
                    self.t("cloudSyncE2ee.localRecovery.restoreInProgress"),
                    12.,
                    p.muted,
                ))
            })
            .child(actions)
            .when_some(
                self.settings.cloud.quarantine_inspection.as_ref(),
                |d, summary| d.child(self.quarantine_inspection_box(summary)),
            )
            .child(crate::motion::Disclosure {
                id: "local-recovery-error".into(),
                body: self
                    .settings
                    .cloud
                    .recovery_error
                    .clone()
                    .map(|msg| div().child(paragraph(msg, 12.5, p.red))),
            });
        if report.kind == LocalRecoveryKind::Quarantined
            && active_record.is_some_and(|record| record.preserved_journal)
            && self.settings.cloud.quarantine_inspection.is_none()
        {
            card = card.child(paragraph(
                self.t("cloudSyncE2ee.localRecovery.noAutoCandidateReplay"),
                11.5,
                p.muted,
            ));
        }
        Some(card)
    }

    pub(super) fn cloud_reset_cache_card(&self, cx: &Context<Self>) -> Div {
        let p = self.p;
        let busy = self.settings.cloud.busy;
        self.group_card("cloudSyncE2ee.resetCache.title")
            .gap(dp(12.))
            .child(paragraph(
                self.t("cloudSyncE2ee.resetCache.description"),
                12.5,
                p.secondary,
            ))
            .child(
                row().child(
                    p.button(
                        "reset-local-sync-cache",
                        self.t("cloudSyncE2ee.resetCache.action"),
                    )
                    .text_color(p.red)
                    .child(icon("trash", 14., p.red))
                    .when_else(
                        !busy,
                        |d| {
                            d.on_press(
                                self.click(cx, |s, w, cx| {
                                    s.open_reset_local_cache_confirmation(w, cx)
                                }),
                            )
                        },
                        |d| d.cursor_default().opacity(0.45),
                    ),
                ),
            )
    }
}
