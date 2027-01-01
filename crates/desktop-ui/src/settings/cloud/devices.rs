use super::*;
use forms::Form;

impl Workspace {
    pub(super) fn device_details(&self, status: &SyncStatus, cx: &Context<Self>) -> Div {
        let mut card = col().gap(dp(12.));
        if let Some(devices) = &self.settings.cloud.devices {
            for (index, id) in devices.iter().enumerate() {
                let current = status.device_id.as_ref() == Some(id);
                let target = id.clone();
                let mut buttons = row()
                    .flex_wrap()
                    .gap(dp(6.))
                    .when(current, |d| {
                        d.child(self.p.badge(self.t("vaultSync.thisDevice")))
                    })
                    .child(
                        self.p
                            .button(("device-receipt", index), self.t("vaultSync.reissue"))
                            .on_press(self.click(cx, move |s, _, cx| {
                                s.run_sync_command(Command::Receipt(target.clone()), cx)
                            })),
                    );
                if !current {
                    let target = id.clone();
                    buttons = buttons.child(
                        self.p
                            .button(("device-revoke", index), self.t("vaultSync.revoke"))
                            .text_color(self.p.red)
                            .on_press(self.click(cx, move |s, w, cx| {
                                let id = target.clone();
                                s.destructive(
                                    s.t("vaultSync.revoke"),
                                    format!("{}\n{}", s.t("vaultSync.revokeHint"), id),
                                    s.t("vaultSync.revoke"),
                                    w,
                                    cx,
                                    move |s, _, cx| {
                                        if let Ok(status) = s.desktop.core.sync_status()
                                            && let Some(command) = s
                                                .settings
                                                .cloud
                                                .revoke(status.device_id.as_deref(), &id)
                                        {
                                            s.run_sync_command(command, cx);
                                        } else {
                                            s.problem(s.t("vaultSync.retryLater"), cx);
                                        }
                                    },
                                );
                            })),
                    );
                }
                card = card.child(
                    col()
                        .gap(dp(5.))
                        .child(paragraph(id.clone(), 13., self.p.ink))
                        .child(buttons),
                );
            }
        }
        card
    }

    pub(super) fn transfer_value(&self, key: &'static str, value: &str, cx: &Context<Self>) -> Div {
        let raw = crate::ui::SemanticText::key(value.to_owned());
        let copied = self.is_copied(key);
        let button = self
            .p
            .copy_button(
                key,
                self.t(if copied {
                    "common.copied"
                } else {
                    "vaultSync.copy"
                }),
                copied,
            )
            .on_press(self.click(cx, move |s, _, cx| {
                s.copy_for_key(key, raw.raw().to_string(), cx)
            }));
        self.setting(key, "", button)
            .when(key == "vaultSync.fingerprint", |d| {
                d.flex_col().items_start().child(
                    paragraph(value.to_owned(), 13., self.p.ink).font_family(self.p.fonts.code),
                )
            })
    }

    pub(super) fn trusted_devices(&self, status: &SyncStatus, cx: &Context<Self>) -> Div {
        let p = self.p;
        let devices = self.settings.cloud.devices.as_ref();
        let mut card = self.group_card("").gap(dp(8.)).child(
            row()
                .gap(dp(8.))
                .flex_wrap()
                .child(
                    label(self.t("vaultSync.devices"), 14., p.ink)
                        .font_weight(FontWeight::SEMIBOLD),
                )
                .when_some(devices, |d, list| {
                    d.child(p.numeric(list.len().to_string(), 14., p.secondary))
                }),
        );
        if let Some(devices) = devices {
            for (i, device) in devices.iter().enumerate() {
                let title = if status.device_id.as_ref() == Some(device) {
                    self.t("vaultSync.thisDevice")
                } else {
                    self.lang
                        .fmt("vaultSync.deviceNumber", &[("n", (i + 1).to_string())])
                };
                card = card.child(p.divider()).child(label(title, 13., p.text));
            }
        }
        if let (Some(address), Some(pin)) = (&status.vault_address, &status.remote_pin) {
            card = card.child(
                self.vault_disclosure(Panel::Invite, "vaultSync.invite", cx, || {
                    col()
                        .gap(dp(8.))
                        .child(paragraph(self.t("vaultSync.inviteHint"), 13., p.secondary))
                        .child(self.transfer_value("vaultSync.address", address, cx))
                        .child(self.transfer_value("vaultSync.pin", pin, cx))
                        .child(paragraph(self.t("vaultSync.verify"), 12., p.secondary))
                        .child(row().child(self.vault_form_button(
                            "vaultSync.approve",
                            Form::Approve,
                            cx,
                        )))
                        .when_some(self.settings.cloud.receipt.as_deref(), |d, receipt| {
                            d.child(self.transfer_value("vaultSync.receipt", receipt, cx))
                        })
                }),
            );
        }
        card
    }
}
