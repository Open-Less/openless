use super::*;
use forms::Form;
use gpui_component::Disableable;

impl Workspace {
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
            let scopes = self
                .settings
                .cloud
                .pending_scopes
                .as_ref()
                .unwrap_or(&status.scopes)
                .clone();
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

    pub(super) fn vault_button(
        &self,
        key: &'static str,
        cx: &Context<Self>,
        action: impl Fn(&mut Self, &mut Window, &mut Context<Self>) + 'static,
    ) -> Stateful<Div> {
        self.p.secondary_on_card(key, self.t(key)).when_else(
            !self.settings.cloud.busy,
            |d| d.on_press(self.click(cx, action)),
            |d| d.cursor_default().opacity(0.45),
        )
    }

    pub(super) fn vault_primary(
        &self,
        key: &'static str,
        cx: &Context<Self>,
        action: impl Fn(&mut Self, &mut Window, &mut Context<Self>) + 'static,
    ) -> Stateful<Div> {
        if self.settings.cloud.busy {
            self.p.disabled_primary(key, self.t(key)).h(dp(36.))
        } else {
            self.p
                .primary(key, self.t(key))
                .h(dp(36.))
                .on_press(self.click(cx, action))
        }
    }

    pub(super) fn vault_form_button(
        &self,
        key: &'static str,
        form: Form,
        cx: &Context<Self>,
    ) -> Stateful<Div> {
        self.vault_button(key, cx, move |s, w, cx| s.sync_form(form, w, cx))
    }

    pub(super) fn vault_disclosure(
        &self,
        panel: Panel,
        key: &'static str,
        cx: &Context<Self>,
        content: impl FnOnce() -> Div,
    ) -> Div {
        let expanded = self.settings.cloud.panel == panel;
        let title = self.t(key);
        col()
            .child(
                row().child(
                    self.p
                        .control(key)
                        .disclosure(title.clone(), expanded)
                        .px(dp(4.))
                        .h(dp(32.))
                        .child(crate::motion::chevron(
                            ("vault-chevron", panel as usize),
                            "chevRight",
                            13.,
                            self.p.muted,
                            expanded,
                            0.25,
                        ))
                        .child(title)
                        .on_press(self.click(cx, move |s, _, cx| {
                            s.settings.cloud.panel = if expanded { Panel::Closed } else { panel };
                            cx.notify();
                        })),
                ),
            )
            .child(crate::motion::Disclosure {
                id: ("vault-panel", panel as usize).into(),
                body: expanded.then(|| content().pt(dp(12.))),
            })
    }

    pub(crate) fn cloud_page(&mut self, _: &mut Window, cx: &mut Context<Self>) -> Div {
        if let Some(created) = &self.settings.cloud.created {
            return self.save_recovery_key(created, cx);
        }
        let p = self.p;
        let mut root = col()
            .gap(dp(16.))
            .when_some(self.local_recovery_card(cx), |d, card| d.child(card));
        let Ok(status) = self.desktop.core.sync_status() else {
            return root.child(paragraph(self.t("vaultSync.storageError"), 13., p.red));
        };
        let cloud = &self.settings.cloud;
        let screen = cloud.screen(&status);
        let sign_in = status.mode == SyncMode::OfficialWebDav
            && status.error_code.as_deref() == Some("sign_in_required");
        let problem = cloud.error.clone().or_else(|| {
            status
                .error_code
                .as_deref()
                .filter(|code| {
                    !matches!(
                        *code,
                        "sign_in_required" | "unlock_required" | "device_revoked"
                    )
                })
                .map(|code| error_message(self.lang, code))
        });
        root = root.when_some(warning_key(&status), |d, key| {
            d.child(paragraph(self.t(key), 13., p.secondary))
        });
        if screen == Screen::Cleanup {
            return root.child(
                self.group_card("vaultSync.attention")
                    .gap(dp(12.))
                    .child(paragraph(self.t("vaultSync.cleanupPending"), 13., p.red))
                    .child(row().child(self.vault_button(
                        "vaultSync.retryDisconnect",
                        cx,
                        |s, _, cx| {
                            s.run_sync_command(Command::Disconnect, cx);
                        },
                    ))),
            );
        }
        root = root.when_some(problem, |d, message| {
            d.child(paragraph(message, 13., p.red))
        });
        if sign_in {
            root = root.child(row().child(self.vault_primary(
                "vaultSync.signIn",
                cx,
                |s, w, cx| s.sign_in_for_sync(w, cx),
            )));
        }
        if sign_in && screen != Screen::Blocked {
            root = root.child(self.key_help(&status, cx));
        } else {
            root = match screen {
                Screen::Method => root.child(self.sync_method(cx)),
                Screen::Vault => root.child(self.setup_vault(&status, cx)),
                Screen::Manage | Screen::Blocked => {
                    let mut page = root.child(self.vault_status(&status, cx));
                    if screen == Screen::Manage {
                        page = page
                            .child(self.vault_scopes(&status, cx))
                            .child(self.trusted_devices(&status, cx));
                        if status.conflict_count > 0 {
                            page = page.child(self.conflict_card(cx));
                        }
                    }
                    page
                }
                Screen::SaveKey | Screen::Cleanup => return root,
            };
        }
        if screen != Screen::Method || !self.setup_open() {
            let login = self.prefs.marketplace_dev_login.clone();
            if cloud.panel == Panel::Advanced
                && cloud.marketplace == Some(true)
                && !login.trim().is_empty()
            {
                self.prefetch_avatar(&login, None, cx);
            }
            root = root.child(self.advanced_sync(&status, cx));
        }
        root
    }

    fn vault_status(&self, status: &SyncStatus, cx: &Context<Self>) -> Div {
        let p = self.p;
        let key = status_label(status);
        let last = status
            .last_synced_at
            .and_then(|ms| jiff::Timestamp::from_millisecond(ms).ok())
            .map(|ts| {
                ts.to_zoned_datetime(jiff::tz::TimeZone::system())
                    .strftime("%Y-%m-%d %H:%M")
                    .to_string()
            });
        let mut summary = self.group_card("").gap(dp(12.)).child(
            row()
                .flex_wrap()
                .gap(dp(8.))
                .child(label(self.t(key), 15., p.ink).font_weight(FontWeight::SEMIBOLD))
                .when_some(last, |d, time| {
                    d.child(p.numeric(
                        self.lang.fmt("vaultSync.lastSync", &[("time", time)]),
                        13.,
                        p.secondary,
                    ))
                }),
        );
        match status.state {
            SyncState::Locked => {
                summary = summary.child(row().child(self.vault_primary(
                    "vaultSync.unlock",
                    cx,
                    |s, w, cx| {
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
                )));
            }
            SyncState::Revoked => {
                summary = summary.child(paragraph(self.t("vaultSync.revoked"), 13., p.secondary));
            }
            SyncState::NeedsRecovery if status.error_code.is_none() => {
                summary = summary.child(paragraph(
                    self.t("vaultSync.integrityError"),
                    13.,
                    p.secondary,
                ));
            }
            SyncState::Error => {
                summary = summary.child(row().child(self.vault_button(
                    "common.retry",
                    cx,
                    |s, _, cx| s.run_sync_command(Command::Sync, cx),
                )));
            }
            _ => {}
        }
        summary.child(self.key_help(status, cx))
    }

    fn advanced_sync(&self, status: &SyncStatus, cx: &Context<Self>) -> Div {
        let cloud = &self.settings.cloud;
        let mode = match status.mode {
            SyncMode::OfficialWebDav => Some("vaultSync.officialMode"),
            SyncMode::CustomWebDav => Some("vaultSync.custom"),
            SyncMode::Disabled => None,
        };
        self.vault_disclosure(Panel::Advanced, "vaultSync.advanced", cx, || {
            let mut body = col().gap(dp(12.));
            if let Some(mode) = mode {
                body = body.child(self.setting(
                    mode,
                    "vaultSync.disconnectHint",
                    self.vault_button("vaultSync.disconnect", cx, |s, w, cx| {
                        s.destructive(
                            s.t("vaultSync.disconnect"),
                            s.t("vaultSync.disconnectHint"),
                            s.t("vaultSync.disconnect"),
                            w,
                            cx,
                            |s, _, cx| s.run_sync_command(Command::Disconnect, cx),
                        );
                    }),
                ));
            }
            if status.mode == SyncMode::CustomWebDav
                && let Some(origin) = &cloud.custom_origin
            {
                body = body.child(crate::ui::SemanticText::path(origin.clone()).label(
                    self.p,
                    13.,
                    FontWeight::NORMAL,
                    self.p.secondary,
                ));
            }
            if let Some(id) = &status.device_id
                && cloud.pairing.is_none()
            {
                body = body.child(self.transfer_value("vaultSync.fingerprint", id, cx));
            }
            if cloud.screen(status) == Screen::Manage {
                body = body
                    .child(
                        row()
                            .gap(dp(8.))
                            .flex_wrap()
                            .child(self.vault_button("vaultSync.lock", cx, |s, _, cx| {
                                s.run_sync_command(Command::Lock, cx)
                            }))
                            .child(self.vault_form_button("vaultSync.change", Form::Change, cx))
                            .child(self.vault_button("vaultSync.rotate", cx, |s, w, cx| {
                                s.destructive(
                                    s.t("vaultSync.rotate"),
                                    s.t("vaultSync.rotateHint"),
                                    s.t("vaultSync.rotate"),
                                    w,
                                    cx,
                                    |s, _, cx| s.run_sync_command(Command::Rotate, cx),
                                );
                            })),
                    )
                    .child(self.device_details(status, cx));
            }
            if !self.setup_open() {
                body = body.child(self.marketplace_account(cx));
            }
            body
        })
    }
}

fn status_label(status: &SyncStatus) -> &'static str {
    match status.state {
        SyncState::Locked => "vaultSync.locked",
        SyncState::Syncing => "vaultSync.syncing",
        SyncState::Ready if status.conflict_count == 0 => "vaultSync.ready",
        _ => "vaultSync.attention",
    }
}
