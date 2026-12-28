use super::*;
use forms::Form;
use gpui_component::Disableable;

impl Workspace {
    fn vault_button(
        &self,
        key: &'static str,
        cx: &Context<Self>,
        action: impl Fn(&mut Self, &mut Window, &mut Context<Self>) + 'static,
    ) -> Stateful<Div> {
        self.p.button(key, self.t(key)).when_else(
            !self.settings.cloud.busy,
            |d| d.on_press(self.click(cx, action)),
            |d| d.cursor_default().opacity(0.45),
        )
    }

    fn vault_form_button(
        &self,
        key: &'static str,
        form: Form,
        cx: &Context<Self>,
    ) -> Stateful<Div> {
        self.vault_button(key, cx, move |s, w, cx| s.sync_form(form, w, cx))
    }

    pub(crate) fn cloud_page(&mut self, _: &mut Window, cx: &mut Context<Self>) -> Div {
        let p = self.p;
        if let Some(created) = &self.settings.cloud.created {
            return self
                .group_card("vaultSync.phrase")
                .gap(dp(14.))
                .child(paragraph(self.t("vaultSync.saveHint"), 13., p.secondary))
                .child(
                    paragraph(created.recovery_phrase.clone(), 16., p.ink)
                        .font_weight(FontWeight::MEDIUM),
                )
                .child(
                    row()
                        .id("vault-key-saved")
                        .gap(dp(8.))
                        .cursor_pointer()
                        .child(p.check(self.settings.cloud.checked))
                        .child(paragraph(self.t("vaultSync.saved"), 13., p.text))
                        .on_press(self.click(cx, |s, _, cx| {
                            s.settings.cloud.checked = !s.settings.cloud.checked;
                            cx.notify();
                        })),
                )
                .child(
                    row().child(
                        p.primary("vault-key-confirm", self.t("vaultSync.confirm"))
                            .when_else(
                                self.settings.cloud.checked,
                                |d| {
                                    d.on_press(self.click(cx, |s, _, cx| {
                                        if s.settings.cloud.acknowledge() {
                                            s.schedule_sync(cx);
                                            cx.notify();
                                        }
                                    }))
                                },
                                |d| d.cursor_default().opacity(0.45),
                            ),
                    ),
                );
        }
        let mut root = col()
            .gap(dp(15.))
            .when_some(self.local_recovery_card(cx), |d, card| d.child(card));
        let Ok(status) = self.desktop.core.sync_status() else {
            return root.child(paragraph(self.t("vaultSync.storageError"), 13., p.red));
        };
        let connection = ConnectionView::from_status(&status);
        let problem = if connection == ConnectionView::RetryDisconnect {
            Some(self.t("vaultSync.cleanupPending"))
        } else {
            self.settings.cloud.error.clone().or_else(|| {
                status
                    .error_code
                    .as_deref()
                    .map(|code| error_message(self.lang, code))
            })
        };
        let mut summary = self
            .group_card("vaultSync.title")
            .gap(dp(10.))
            .child(paragraph(self.t("vaultSync.intro"), 13., p.secondary))
            .when_some(warning_key(&status), |d, key| {
                d.child(paragraph(self.t(key), 13., p.red))
            })
            .when_some(problem, |d, message| {
                d.child(paragraph(message, 13., p.red))
            });
        if self.settings.cloud.busy || status.state == SyncState::Syncing {
            summary = summary.child(paragraph(self.t("vaultSync.syncing"), 13., p.muted));
        }
        match connection {
            ConnectionView::RetryDisconnect => {
                summary = summary.child(row().child(self.vault_button(
                    "vaultSync.retryDisconnect",
                    cx,
                    |s, _, cx| {
                        s.run_sync_command(Command::Disconnect, cx);
                    },
                )));
            }
            ConnectionView::Configure => summary = summary.child(self.vault_connection(cx)),
            ConnectionView::Manage => {
                let mode = if status.mode == SyncMode::OfficialWebDav {
                    "vaultSync.official"
                } else {
                    "vaultSync.custom"
                };
                let disconnect = self.vault_button("vaultSync.disconnect", cx, |s, w, cx| {
                    s.destructive(
                        s.t("vaultSync.disconnect"),
                        s.t("vaultSync.disconnectHint"),
                        s.t("vaultSync.disconnect"),
                        w,
                        cx,
                        |s, _, cx| s.run_sync_command(Command::Disconnect, cx),
                    );
                });
                summary = summary.child(self.setting(mode, "vaultSync.disconnectHint", disconnect));
                summary = summary.child(self.vault_actions(&status, cx));
            }
        }
        root = root.child(summary);
        if connection == ConnectionView::Manage
            && !matches!(
                status.state,
                SyncState::Locked | SyncState::Revoked | SyncState::NeedsRecovery
            )
        {
            if status.remote_pin.is_some() {
                root = root.child(self.trusted_devices(&status, cx));
                if status.conflict_count > 0 {
                    root = root.child(self.conflict_card(cx));
                }
            } else if let Some(request) = &self.settings.cloud.pairing {
                root = root.child(
                    self.group_card("vaultSync.pair")
                        .gap(dp(10.))
                        .child(self.transfer_value(
                            "vaultSync.fingerprint",
                            &request.device_fingerprint,
                            cx,
                        ))
                        .child(self.transfer_value("vaultSync.request", &request.request_json, cx))
                        .child(paragraph(self.t("vaultSync.verify"), 13., p.secondary)),
                );
            }
            root = root.child(self.vault_scopes(&status, cx));
        }
        if !self.setup_open() {
            let login = self.prefs.marketplace_dev_login.clone();
            if self.settings.cloud.marketplace == Some(true) && !login.trim().is_empty() {
                self.prefetch_avatar(&login, None, cx);
            }
            root = root.child(self.marketplace_account(cx));
        }
        root
    }

    fn vault_connection(&self, cx: &Context<Self>) -> Div {
        if let Some(tested) = &self.settings.cloud.tested {
            return col()
                .gap(dp(8.))
                .child(paragraph(self.t("vaultSync.passed"), 13., self.p.green))
                .child(paragraph(tested.url.clone(), 13., self.p.text))
                .child(
                    row()
                        .gap(dp(8.))
                        .child(self.vault_button("vaultSync.connect", cx, |s, _, cx| {
                            if let Some(command) = s.settings.cloud.connect() {
                                s.run_sync_command(command, cx);
                            }
                        }))
                        .child(self.vault_button("vaultSync.back", cx, |s, _, cx| {
                            s.settings.cloud.tested = None;
                            cx.notify();
                        })),
                );
        }
        row()
            .flex_wrap()
            .gap(dp(8.))
            .child(self.vault_button("vaultSync.official", cx, |s, w, cx| {
                if let Some(command) = s.settings.cloud.official() {
                    s.run_sync_command(command, cx);
                } else if !s.settings.cloud.market_loading {
                    s.sign_in_for_sync(w, cx);
                }
            }))
            .child(self.vault_form_button("vaultSync.custom", Form::Custom, cx))
    }

    fn vault_actions(&self, status: &SyncStatus, cx: &Context<Self>) -> Div {
        let mut actions = row().gap(dp(8.)).flex_wrap();
        match status.state {
            SyncState::Locked => {
                return actions.child(self.vault_button(
                    "vaultSync.unlock",
                    cx,
                    move |s, w, cx| {
                        if s.desktop
                            .core
                            .sync_status()
                            .is_ok_and(|st| st.passphrase_required)
                        {
                            s.sync_form(Form::Unlock, w, cx);
                        } else {
                            s.run_sync_command(Command::Unlock(String::new()), cx);
                        }
                    },
                ));
            }
            SyncState::Revoked => {
                return actions.child(paragraph(self.t("vaultSync.revoked"), 13., self.p.red));
            }
            SyncState::NeedsRecovery => {
                return actions.child(paragraph(
                    self.t("vaultSync.integrityError"),
                    13.,
                    self.p.red,
                ));
            }
            _ => {}
        }
        if status.mode == SyncMode::OfficialWebDav
            && status.error_code.as_deref() == Some("sign_in_required")
        {
            return actions.child(
                self.vault_button("vaultSync.signIn", cx, |s, w, cx| s.sign_in_for_sync(w, cx)),
            );
        }
        if status.remote_pin.is_none() {
            if status.device_id.is_some() && status.state == SyncState::Error {
                actions = actions.child(self.vault_button("common.retry", cx, |s, _, cx| {
                    s.run_sync_command(Command::Sync, cx)
                }));
            }
            if status.device_id.is_none() {
                actions =
                    actions.child(self.vault_form_button("vaultSync.create", Form::Create, cx));
            } else {
                actions =
                    actions.child(self.vault_form_button("vaultSync.enroll", Form::Enroll, cx));
            }
            return actions
                .child(self.vault_form_button("vaultSync.pair", Form::Pair, cx))
                .child(self.vault_form_button("vaultSync.recover", Form::Recover, cx));
        }
        actions
            .when(status.state == SyncState::Ready, |d| {
                d.child(self.p.badge(self.t("vaultSync.ready")))
            })
            .when(status.state == SyncState::Error, |d| {
                d.child(self.vault_button("common.retry", cx, |s, _, cx| {
                    s.run_sync_command(Command::Sync, cx)
                }))
            })
            .child(self.vault_button("vaultSync.lock", cx, |s, _, cx| {
                s.run_sync_command(Command::Lock, cx)
            }))
            .child(self.vault_form_button("vaultSync.change", Form::Change, cx))
    }

    fn vault_scopes(&self, status: &SyncStatus, cx: &Context<Self>) -> Div {
        let mut card = self.group_card("vaultSync.scopes").child(paragraph(
            self.t("vaultSync.core"),
            13.,
            self.p.text,
        ));
        for (scope, key) in [
            (SyncScope::History, "vaultSync.history"),
            (SyncScope::Credentials, "vaultSync.credentials"),
        ] {
            let scopes = status.scopes.clone();
            let toggle = self
                .switch_control(
                    key,
                    self.t(key),
                    scopes.contains(&scope),
                    cx,
                    move |s, enabled, _, cx| {
                        s.run_sync_command(Command::scope(scopes.clone(), scope, enabled), cx);
                    },
                )
                .disabled(self.settings.cloud.busy);
            card = card.child(self.setting(key, "", toggle));
        }
        card.child(paragraph(self.t("vaultSync.scopeHint"), 12., self.p.muted))
    }

    fn transfer_value(&self, key: &'static str, value: &str, cx: &Context<Self>) -> Div {
        let raw = value.to_owned();
        let preview = if matches!(
            key,
            "vaultSync.fingerprint" | "vaultSync.pin" | "vaultSync.address"
        ) {
            raw.clone()
        } else {
            raw.chars().take(64).collect::<String>()
                + if raw.chars().count() > 64 { "…" } else { "" }
        };
        col()
            .gap(dp(4.))
            .child(
                self.setting(
                    key,
                    "",
                    self.p
                        .button(key, self.t("vaultSync.copy"))
                        .on_press(self.click(cx, move |s, _, cx| s.copy(raw.clone(), cx))),
                ),
            )
            .child(paragraph(preview, 12., self.p.secondary))
    }

    fn trusted_devices(&self, status: &SyncStatus, cx: &Context<Self>) -> Div {
        let mut card = self.group_card("vaultSync.devices").gap(dp(10.)).child(
            row()
                .flex_wrap()
                .gap(dp(8.))
                .child(self.vault_button("vaultSync.devices", cx, |s, _, cx| {
                    s.run_sync_command(Command::Devices, cx)
                }))
                .child(self.vault_button("vaultSync.rotate", cx, |s, w, cx| {
                    s.destructive(
                        s.t("vaultSync.rotate"),
                        s.t("vaultSync.rotateHint"),
                        s.t("vaultSync.confirm"),
                        w,
                        cx,
                        |s, _, cx| s.run_sync_command(Command::Rotate, cx),
                    );
                })),
        );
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
        if let (Some(address), Some(pin)) = (&status.vault_address, &status.remote_pin) {
            card = card
                .child(self.transfer_value("vaultSync.address", address, cx))
                .child(self.transfer_value("vaultSync.pin", pin, cx))
                .child(paragraph(self.t("vaultSync.verify"), 12., self.p.secondary))
                .child(row().child(self.vault_form_button("vaultSync.approve", Form::Approve, cx)));
        }
        if let Some(receipt) = &self.settings.cloud.receipt {
            card = card.child(self.transfer_value("vaultSync.receipt", receipt, cx));
        }
        card
    }

    fn conflict_card(&self, cx: &Context<Self>) -> Div {
        let mut card = self.group_card("vaultSync.conflicts").gap(dp(12.));
        if self.settings.cloud.conflicts.is_empty() {
            return card.child(row().child(self.vault_button(
                "vaultSync.conflicts",
                cx,
                |s, _, cx| s.run_sync_command(Command::Conflicts, cx),
            )));
        }
        for (i, item) in self.settings.cloud.conflicts.iter().enumerate() {
            if !safe_conflict(item) {
                card = card.child(paragraph(
                    self.t("vaultSync.integrityError"),
                    13.,
                    self.p.red,
                ));
                continue;
            }
            card = card.child(
                paragraph(item.conflict_id.clone(), 13., self.p.ink)
                    .font_weight(FontWeight::SEMIBOLD),
            );
            if item.scope == SyncScope::Credentials {
                card = card.child(paragraph(
                    self.t("vaultSync.fingerprintHint"),
                    12.,
                    self.p.muted,
                ));
            }
            for (j, choice) in item.reviewed_versions.iter().enumerate() {
                let key = if choice.is_some() {
                    "vaultSync.confirm"
                } else {
                    "vaultSync.delete"
                };
                let versions = item.reviewed_versions.clone();
                let id = item.conflict_id.clone();
                let choice = choice.clone();
                card = card.child(
                    col()
                        .gap(dp(5.))
                        .when_some(choice.clone(), |d, text| {
                            d.child(paragraph(text, 13., self.p.text))
                        })
                        .child(
                            row().child(
                                self.p
                                    .button(
                                        SharedString::from(format!("conflict-{i}-{j}")),
                                        self.t(key),
                                    )
                                    .on_press(self.click(cx, move |s, _, cx| {
                                        if let Some(current) = s.settings.cloud.conflicts.get(i)
                                            && current.conflict_id == id
                                            && current.reviewed_versions == versions
                                            && let Some(command) =
                                                Command::resolve(current, choice.clone())
                                        {
                                            s.run_sync_command(command, cx);
                                        }
                                    })),
                            ),
                        ),
                );
            }
        }
        card
    }
}
