use super::*;
use forms::Form;

/// Only kept while reconnecting. Never persist a phrase in settings or UI snapshots.
pub(super) struct PendingRecovery {
    pub mode: SyncMode,
    pub phrase: SecretValue,
    pub receipt: Option<String>,
    pub pass: Option<SecretValue>,
}

impl Cloud {
    pub(super) fn resume_recovery(&mut self, status: &SyncStatus) -> Option<Command> {
        if self.screen(status) != Screen::Vault
            || status.device_id.is_some()
            || self.pending_recovery.as_ref()?.mode != status.mode
        {
            return None;
        }
        let request = self.pending_recovery.take()?;
        Some(Command::Recover(
            request.phrase.into_exposed(),
            request.receipt,
            request.pass.map(SecretValue::into_exposed),
        ))
    }
}

fn key_rows(phrase: &str) -> Vec<Vec<&str>> {
    phrase
        .split('-')
        .collect::<Vec<_>>()
        .chunks(3)
        .map(<[_]>::to_vec)
        .collect()
}

impl Workspace {
    pub(super) fn save_recovery_key(&self, vault: &CreatedVault, cx: &Context<Self>) -> Div {
        let p = self.p;
        let checked = self.settings.cloud.checked;
        let saved = self.t("vaultSync.saved");
        let feedback = "vault-recovery-copy";
        let copied = self.is_copied(feedback);
        let copy = self.t("vaultSync.copyKey");
        let done = self.t("common.copied");
        let title = if copied { done.clone() } else { copy.clone() };
        let color = if copied { p.green } else { p.ink };
        let button = p
            .morph(
                "vault-key-copy-label",
                p.control(feedback)
                    .bg(p.secondary_fill())
                    .border_1()
                    .border_color(p.secondary_border())
                    .named(title.clone())
                    .on_press(self.click(cx, move |s, _, cx| {
                        if let Some(vault) = &s.settings.cloud.created {
                            s.copy_for_key(feedback, vault.recovery_phrase.clone(), cx);
                        }
                    })),
                title,
                color,
            )
            .leading(if copied { "check" } else { "copy" }, 15., color)
            .lock_labels([copy, done])
            .height(36.);
        let pending = vault.status.remote_pin.is_none();
        let action = self.t(if pending {
            "vaultSync.savedRetry"
        } else {
            "vaultSync.startSync"
        });
        let confirm = if checked && !self.settings.cloud.busy {
            p.primary("vault-key-confirm", action)
                .on_press(self.click(cx, |s, _, cx| {
                    if s.settings.cloud.acknowledge() {
                        if s.desktop
                            .core
                            .sync_status()
                            .is_ok_and(|st| st.remote_pin.is_none() && st.device_id.is_some())
                        {
                            s.run_sync_command(Command::Sync, cx);
                        } else {
                            s.schedule_sync(cx);
                        }
                        cx.notify();
                    }
                }))
        } else {
            p.disabled_primary("vault-key-confirm", action)
        };
        self.setup_step(3, "vaultSync.saveKey")
            .child(paragraph(self.t("vaultSync.saveHint"), 13., p.secondary))
            .child(
                col()
                    .w_full()
                    .rounded(radius::inner(radius::CARD, 16.))
                    .border_1()
                    .border_color(p.secondary_border())
                    .bg(rgb(if p.dark { 0x18181b } else { 0xffffff }))
                    .p(dp(16.))
                    .gap(dp(6.))
                    .children(key_rows(&vault.recovery_phrase).into_iter().map(|groups| {
                        row().w_full().max_w(dp(336.)).mx_auto().children(
                            groups.into_iter().enumerate().map(|(i, group)| {
                                row()
                                    .flex_1()
                                    .when(i > 0, |d| d.child(label("-", 14., p.muted)))
                                    .child(
                                        label(group.to_owned(), 16., p.ink)
                                            .flex_1()
                                            .justify_center()
                                            .font_family(p.fonts.code)
                                            .font_weight(FontWeight::MEDIUM),
                                    )
                            }),
                        )
                    })),
            )
            .child(row().child(button))
            .when(pending, |d| {
                d.child(paragraph(self.t("vaultSync.pendingUpload"), 13., p.red))
            })
            .child(p.divider())
            .child(
                row()
                    .id("vault-key-saved")
                    .gap(dp(8.))
                    .cursor_pointer()
                    .checkbox(saved.clone(), checked)
                    .child(p.check(checked))
                    .child(paragraph(saved, 13., p.text).flex_1())
                    .on_press(self.click(cx, |s, _, cx| {
                        s.settings.cloud.checked = !s.settings.cloud.checked;
                        cx.notify();
                    })),
            )
            .child(row().child(confirm))
    }

    fn disconnect_impact(&self) -> Div {
        let p = self.p;
        col()
            .w_full()
            .rounded(radius::inner(radius::CARD, 16.))
            .bg(p.green.opacity(if p.dark { 0.07 } else { 0.05 }))
            .p(dp(12.))
            .gap(dp(8.))
            .child(
                row()
                    .gap(dp(7.))
                    .items_start()
                    .child(div().pt(dp(2.)).child(icon("check", 16., p.green)))
                    .child(
                        col()
                            .gap(dp(3.))
                            .flex_1()
                            .child(
                                paragraph(self.t("vaultSync.keepLocal"), 14., p.green)
                                    .font_weight(FontWeight::SEMIBOLD),
                            )
                            .child(paragraph(self.t("vaultSync.keptItems"), 13., p.text)),
                    ),
            )
            .child(p.divider())
            .child(
                row()
                    .gap(dp(7.))
                    .items_start()
                    .child(div().pt(dp(2.)).child(icon("info", 15., p.secondary)))
                    .child(paragraph(self.t("vaultSync.unlinkCloud"), 13., p.secondary).flex_1()),
            )
    }

    pub(super) fn key_help(&self, status: &SyncStatus, cx: &Context<Self>) -> Div {
        let p = self.p;
        let expected = status.clone();
        self.vault_disclosure(Panel::LostKey, "vaultSync.lost", cx, || {
            col()
                .gap(dp(12.))
                .child(paragraph(self.t("vaultSync.recoverHint"), 13., p.secondary))
                .child(row().child(self.vault_form_button("vaultSync.recover", Form::Recover, cx)))
                .child(p.divider())
                .child(
                    paragraph(self.t("vaultSync.startOver"), 14., p.ink)
                        .font_weight(FontWeight::MEDIUM),
                )
                .child(self.disconnect_impact())
                .child(
                    row().child(
                        self.vault_button("vaultSync.reset", cx, move |s, w, cx| {
                            let binding = expected.clone();
                            s.destructive(
                                s.t("vaultSync.startOver"),
                                SharedString::default(),
                                s.t("vaultSync.reset"),
                                w,
                                cx,
                                move |s, _, cx| {
                                    s.run_sync_command(
                                        Command::Restart(Box::new(binding.clone()), None),
                                        cx,
                                    )
                                },
                            );
                            s.dialog_content(|s, _| s.disconnect_impact());
                        })
                        .text_color(p.red),
                    ),
                )
        })
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[::core::prelude::v1::test]
    fn key_groups_keep_every_character_and_separator() {
        let phrase =
            "12345678-90123456-789ABCDE-FEDCBA98-76543210-01234567-89ABCDEF-12345678-90ABCDEF";
        let rows = key_rows(phrase);
        assert_eq!(rows.len(), 3);
        assert!(rows.iter().all(|line| line.len() == 3));
        assert!(rows.iter().all(|line| !line.join("-").ends_with('-')));
        assert_eq!(rows.concat().join("-"), phrase);
        assert_eq!(key_rows("synthetic").concat(), ["synthetic"]);
        assert_eq!(
            key_rows("one-two-three-four").concat().join("-"),
            "one-two-three-four"
        );
    }

    #[::core::prelude::v1::test]
    fn verified_key_only_resumes_on_the_chosen_service_and_is_discarded_on_exit() {
        let plan = || PendingRecovery {
            mode: SyncMode::CustomWebDav,
            phrase: SecretValue::new("fixture"),
            receipt: None,
            pass: Some(SecretValue::new("new-password")),
        };
        let mut cloud = Cloud::default();
        cloud.apply(Outcome::Restart(Some(plan())));
        let mut status = SyncStatus::default();
        assert!(cloud.resume_recovery(&status).is_none());
        status.mode = SyncMode::OfficialWebDav;
        assert!(cloud.resume_recovery(&status).is_none());
        status.mode = SyncMode::CustomWebDav;
        status.device_id = Some("already-bound".into());
        assert!(cloud.resume_recovery(&status).is_none());
        status.device_id = None;
        cloud.apply(Outcome::Connected(Some("https://dav.example".into())));
        assert!(
            matches!(cloud.resume_recovery(&status), Some(Command::Recover(key, None, Some(pass))) if key == "fixture" && pass == "new-password")
        );
        assert!(cloud.resume_recovery(&status).is_none());
        cloud.apply(Outcome::Restart(Some(plan())));
        cloud.leave();
        assert!(cloud.pending_recovery.is_none());
    }
}
