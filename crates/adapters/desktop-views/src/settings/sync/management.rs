use super::*;
impl Desktop {
    pub(super) fn disconnect_sync(&mut self) {
        self.clear_cloud_inputs();
        self.submit(Command::Sync(SyncCommand::Disconnect), |d, _, _| {
            d.settings.cloud.invalidate();
            d.settings.cloud.state = None;
            d.settings.cloud.details = None;
            d.read_sync()
        })
    }
    pub(super) fn locked_status(&self, u: &Ui, details: &SyncDetails) -> Control {
        let passphrase = details.passphrase_required;
        let mut rows = vec![
            u.heading("vaultSync.locked"),
            u.row(vec![u.button(
                "vaultSync.unlock",
                Button::Primary,
                move |d| {
                    if passphrase {
                        d.open_sync_form(Form::Unlock)
                    } else {
                        d.sync_action(SyncOperation::Unlock(protected(String::new())))
                    }
                },
            )]),
        ];
        rows.push(disclosure(
            u,
            "vaultSync.lost",
            self.settings.cloud.lost,
            |c, v| c.lost = v,
        ));
        if self.settings.cloud.lost {
            rows.extend([
                u.hint("vaultSync.recoverHint"),
                u.row(vec![u.button(
                    "vaultSync.recover",
                    Button::Secondary,
                    |d| d.open_sync_form(Form::Recover),
                )]),
                u.hint("vaultSync.keptItems"),
                u.hint("vaultSync.unlinkCloud"),
                u.row(vec![u.button(
                    "vaultSync.startOver",
                    Button::Destructive,
                    |d| {
                        d.confirm(
                            "vaultSync.reset",
                            "vaultSync.unlinkCloud",
                            Self::disconnect_sync,
                        )
                    },
                )]),
            ])
        }
        u.card(rows)
    }
    pub(super) fn sync_status(&self, u: &Ui, details: &SyncDetails) -> Control {
        let mut title = vec![u.text(
            u.t(if details.conflict_count > 0 {
                "vaultSync.attention"
            } else {
                "vaultSync.ready"
            }),
            15.,
            Weight::Semibold,
            u.p.ink,
        )];
        if let Some(t) = details.last_synced_at {
            let time = u.env.resources.timestamp(t, crate::DateFormat::DateTime);
            title.push(u.text(
                u.fmt("vaultSync.lastSync", &[("time", time)]),
                13.,
                Weight::Regular,
                u.p.secondary,
            ));
        }
        u.card(vec![u.row(title).wrap()])
    }
    pub(super) fn sync_scopes(&self, u: &Ui, config: &SyncConfig) -> Control {
        let mut rows = vec![u.heading("vaultSync.scopes"), u.label("vaultSync.core")];
        for scope in [Scope::History, Scope::Credentials] {
            let current = config.clone();
            rows.push(u.toggle(
                name(scope),
                config.scopes.contains(&scope),
                move |d, enabled| {
                    let mut scopes = current.scopes.clone();
                    if enabled {
                        scopes.insert(scope);
                    } else {
                        scopes.remove(&scope);
                    }
                    let destination = match &current.destination {
                        Destination::Official => DestinationInput::Official,
                        Destination::WebDav { endpoint, account } => DestinationInput::WebDav {
                            address: protected(endpoint.clone()),
                            account: account.clone(),
                        },
                    };
                    d.submit(
                        Command::Sync(SyncCommand::Configure {
                            destination,
                            scopes,
                        }),
                        |d, _, _| d.read_sync(),
                    )
                },
            ));
        }
        rows.push(u.hint("vaultSync.scopeHint"));
        u.card(rows)
    }
    pub(super) fn sync_devices(
        &self,
        u: &Ui,
        details: &SyncDetails,
        devices: &[DeviceId],
    ) -> Control {
        let mut rows = vec![u.heading("vaultSync.devices")];
        for &id in devices {
            let mut identity = vec![u.text(
                u.count("vaultSync.deviceNumber", id.0),
                14.,
                Weight::Medium,
                u.p.ink,
            )];
            if let Some(device) = details.devices.iter().find(|v| v.id == id) {
                identity.push(u.document(&device.fingerprint))
            }
            let mut row = vec![u.col(identity).gap(4.).grow()];
            if details.current_device == Some(id) {
                row.push(u.hint("vaultSync.thisDevice"))
            } else {
                row.push(u.tap(
                    ("reissue", id),
                    u.t("vaultSync.reissue"),
                    Kind::Button(Button::Secondary),
                    move |d| d.sync_action(SyncOperation::DeviceReceipt(id)),
                ));
                row.push(u.tap(
                    ("revoke", id),
                    u.t("vaultSync.revoke"),
                    Kind::Button(Button::Destructive),
                    move |d| {
                        d.confirm("vaultSync.revoke", "vaultSync.revokeHint", move |d| {
                            d.sync_action(SyncOperation::Revoke(id))
                        })
                    },
                ))
            }
            rows.push(u.row(row).wrap())
        }
        rows.push(
            u.row(vec![
                u.button("vaultSync.invite", Button::Secondary, |d| {
                    d.sync_action(SyncOperation::Invitation)
                }),
                u.button("vaultSync.approve", Button::Secondary, |d| {
                    d.open_sync_form(Form::Approve)
                }),
            ])
            .wrap(),
        );
        u.card(rows)
    }
    pub(super) fn sync_advanced(
        &self,
        u: &Ui,
        details: &SyncDetails,
        state: &SyncState,
    ) -> Control {
        let open = self.settings.cloud.advanced;
        let mut rows = vec![disclosure(u, "vaultSync.advanced", open, |c, v| {
            c.advanced = v
        })];
        if !open {
            return u.col(rows).align(Align::Start);
        }
        if let Some(config) = &details.config {
            match &config.destination {
                Destination::Official => rows.push(u.label("vaultSync.officialMode")),
                Destination::WebDav { endpoint, .. } => rows.push(u.document(endpoint)),
            }
        }
        if let Some(account) = &details.account {
            rows.push(u.row(vec![
                    u.text(&account.username, 14., Weight::Medium, u.p.ink)
                        .grow(),
                    u.button(
                        "settings.marketplace.github.signOut",
                        Button::Secondary,
                        |d| {
                            d.submit(
                                Command::Sync(SyncCommand::SignIn(SyncSignIn::SignOut)),
                                |d, _, _| d.read_sync(),
                            )
                        },
                    ),
                ]))
        }
        if let Some(code) = &details.device_fingerprint {
            rows.extend([u.label("vaultSync.fingerprint"), u.document(code)]);
        }
        if let Some(vault) = &details.vault_fingerprint {
            rows.extend([u.label("vaultSync.address"), u.document(vault)]);
        }
        if !details.locked
            && details.current_device.is_some()
            && matches!(state, SyncState::Ready { .. })
        {
            rows.push(
                u.row(vec![
                    u.button("vaultSync.lock", Button::Secondary, |d| {
                        d.sync_action(SyncOperation::Lock)
                    }),
                    u.button("vaultSync.change", Button::Secondary, |d| {
                        d.open_sync_form(Form::Change)
                    }),
                    u.button("vaultSync.rotate", Button::Secondary, |d| {
                        d.confirm("vaultSync.rotate", "vaultSync.rotateHint", |d| {
                            d.sync_action(SyncOperation::Rotate)
                        })
                    }),
                ])
                .wrap(),
            )
        }
        if !matches!(state, SyncState::Disconnected) {
            rows.extend([
                u.hint("vaultSync.disconnectHint"),
                u.row(vec![u.button(
                    "vaultSync.disconnect",
                    Button::Destructive,
                    |d| {
                        d.confirm(
                            "vaultSync.disconnect",
                            "vaultSync.disconnectHint",
                            Self::disconnect_sync,
                        )
                    },
                )]),
            ])
        }
        u.card(rows)
    }
    pub(super) fn sync_conflicts(&self, u: &Ui, list: &[ConflictSummary], body: &mut Vec<Control>) {
        body.push(u.heading("vaultSync.conflicts"));
        for conflict in list {
            let mut items = vec![u.label(name(conflict.scope))];
            for candidate in &conflict.candidates {
                let id = conflict.id.clone();
                let choice = candidate.clone();
                let reviewed = conflict.reviewed;
                items.push(u.tap(
                    (&conflict.id.0, &candidate.0),
                    &candidate.0,
                    Kind::Button(Button::Secondary),
                    move |d| {
                        let id = id.clone();
                        let choice = choice.clone();
                        d.confirm("vaultSync.confirm", "vaultSync.fingerprintHint", move |d| {
                            d.sync_action(SyncOperation::Resolve {
                                conflict: id.clone(),
                                reviewed,
                                choice: choice.clone(),
                            })
                        })
                    },
                ))
            }
            body.push(u.card(items));
        }
    }
}
