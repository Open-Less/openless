use super::*;
use gpui_component::Disableable;

impl Workspace {
    fn sync_password(&mut self, step: Sheet, scope: Scope, w: &mut Window, cx: &mut Context<Self>) {
        let (title, fields, submit) = match step {
            Sheet::Create(_) => ("createTitle", vec!["password", "confirmPassword"], "create"),
            Sheet::Unlock(_) => ("unlockTitle", vec!["password"], "unlock"),
            Sheet::Password => (
                "passwordTitle",
                vec!["currentPassword", "newPassword", "confirmPassword"],
                "changePassword",
            ),
            _ => return,
        };
        self.settings.cloud.remember = true;
        let inputs = fields
            .into_iter()
            .map(|field| Field::new(self.t(&format!("cloudSyncE2ee.{field}")), "").secret())
            .collect();
        self.dialog(
            crate::actions::DialogSpec::new(
                self.t(&format!("cloudSyncE2ee.{title}")),
                self.t("cloudSyncE2ee.passwordWarning"),
                self.t(&format!("cloudSyncE2ee.{submit}")),
            )
            .fields(inputs),
            w,
            cx,
            move |s, values, _, cx| {
                if values.iter().any(String::is_empty) {
                    return s.problem(s.t("cloudSyncE2ee.passwordPolicy"), cx);
                }
                let remember = s.settings.cloud.remember;
                let mut fields = values.into_iter();
                let op = match &step {
                    Sheet::Create(revision) => Operation::Create {
                        password: fields.next().unwrap(),
                        confirmation: fields.next().unwrap(),
                        revision: revision.clone(),
                        remember,
                    },
                    Sheet::Unlock(intent) => Operation::Unlock {
                        password: fields.next().unwrap(),
                        remember,
                        intent: *intent,
                    },
                    Sheet::Password => Operation::Change {
                        current: fields.next().unwrap(),
                        password: fields.next().unwrap(),
                        confirmation: fields.next().unwrap(),
                        remember,
                    },
                    _ => unreachable!(),
                };
                s.cloud_operation(op, scope.clone(), cx)
            },
        );
        self.dialog_content(|s, cx| {
            let checked = s.settings.cloud.remember;
            col()
                .gap(dp(10.))
                .child(paragraph(
                    s.t("cloudSyncE2ee.passwordPolicy"),
                    12.,
                    s.p.muted,
                ))
                .child(
                    s.setting(
                        "cloudSyncE2ee.rememberKey",
                        "",
                        s.switch_control(
                            "remember",
                            s.t("cloudSyncE2ee.rememberKey"),
                            checked,
                            cx,
                            |s, value, _, cx| {
                                s.settings.cloud.remember = value;
                                cx.notify()
                            },
                        )
                        .disabled(s.settings.cloud.busy),
                    ),
                )
        });
        self.dialog_options(500., false, true)
    }
    fn sync_delete(&mut self, status: &Status, w: &mut Window, cx: &mut Context<Self>) {
        let (Some(vault), Some(revision)) =
            (status.vault_id.clone(), status.remote_revision.clone())
        else {
            return;
        };
        let scope = Scope::new(status);
        let mut warning = self.t("cloudSyncE2ee.deleteDescription").to_string();
        if let Some(days) = status.backup_retention_days {
            warning.push_str("\n\n");
            warning.push_str(&self.lang.fmt(
                "cloudSyncE2ee.backupRetention",
                &[("days", days.to_string())],
            ));
        }
        self.settings.cloud.checked = false;
        self.dialog(
            crate::actions::DialogSpec::new(
                self.t("cloudSyncE2ee.deleteTitle"),
                warning,
                self.t("cloudSyncE2ee.confirmDelete"),
            ),
            w,
            cx,
            move |s, _, _, cx| {
                if !s.settings.cloud.checked {
                    return;
                }
                if !scope.check(&s.desktop.core).is_ok_and(|current| {
                    current.remote_revision.as_deref() == Some(revision.as_str())
                        && current.pending_operation_id.is_none()
                }) {
                    return s.problem(s.t("cloudSyncE2ee.errors.changed"), cx);
                }
                s.cloud_operation(
                    Operation::Remove {
                        vault: vault.clone(),
                        revision: revision.clone(),
                    },
                    scope.clone(),
                    cx,
                )
            },
        );
        self.dialog_content(|s, cx| col().child(s.review_check("cloudSyncE2ee.deleteCheck", cx)));
        self.dialog_options(580., true, false);
    }
    fn sync_disable(&mut self, w: &mut Window, cx: &mut Context<Self>) {
        let Ok(status) = self.desktop.core.cloud_sync_e2ee_status() else {
            return;
        };
        let scope = Scope::new(&status);
        self.destructive(
            self.t("cloudSyncE2ee.disableTitle"),
            self.t("cloudSyncE2ee.disableDescription"),
            self.t("cloudSyncE2ee.confirmDisable"),
            w,
            cx,
            move |s, _, cx| s.cloud_operation(Operation::Disable, scope.clone(), cx),
        );
    }
    fn edit_sync_server(&mut self, w: &mut Window, cx: &mut Context<Self>) {
        let Ok(status) = self.desktop.core.cloud_sync_e2ee_status() else {
            return;
        };
        let scope = Scope::new(&status);
        let origin = self
            .prefs
            .sync_custom_server_origin
            .clone()
            .unwrap_or_default();
        self.dialog(
            crate::actions::DialogSpec::new(
                self.t("cloudSyncE2ee.customServerTitle"),
                self.t("cloudSyncE2ee.customServerHint"),
                self.t("cloudSyncE2ee.customServerSave"),
            )
            .fields(vec![
                Field::new(self.t("cloudSyncE2ee.customServerOrigin"), origin.clone()),
                Field::new(self.t("cloudSyncE2ee.customServerToken"), "").secret(),
            ]),
            w,
            cx,
            move |s, values, _, cx| {
                let server = values[0].trim();
                let token = values[1].trim().to_owned();
                if server == origin && token.is_empty() {
                    s.confirmed(cx);
                    return;
                }
                let address = if server.is_empty() && token.is_empty() {
                    None
                } else {
                    let Ok(url) = url::Url::parse(server) else {
                        return s.problem(s.t("cloudSyncE2ee.customServerHint"), cx);
                    };
                    if token.is_empty()
                        || url.scheme() != "https"
                        || url.username() != ""
                        || url.password().is_some()
                        || url.path() != "/"
                        || url.query().is_some()
                        || url.fragment().is_some()
                    {
                        return s.problem(s.t("cloudSyncE2ee.customServerHint"), cx);
                    }
                    Some(url.origin().ascii_serialization())
                };
                s.cloud_operation(
                    Operation::Server {
                        origin: address,
                        token,
                    },
                    scope.clone(),
                    cx,
                )
            },
        );
        self.protect_draft(self.t("desktop.discardHint"), cx);
        self.dialog_options(570., false, true)
    }
    pub(crate) fn custom_sync_page(&self, _: &Window, cx: &Context<Self>) -> Div {
        let p = self.p;
        let origin = self
            .prefs
            .sync_custom_server_origin
            .clone()
            .unwrap_or_else(|| DEFAULT_SYNC_SERVICE_ORIGIN.to_owned());
        self.group_card("cloudSyncE2ee.customServerTitle")
            .gap(dp(12.))
            .child(paragraph(
                self.t("cloudSyncE2ee.customServerHint"),
                13.,
                p.muted,
            ))
            .child(
                self.setting(
                    "cloudSyncE2ee.customServerOrigin",
                    "",
                    p.button("change-server", origin)
                        .child(icon("pencil", 14., p.muted))
                        .on_press(self.click(cx, |s, w, cx| s.edit_sync_server(w, cx))),
                ),
            )
            .child(crate::motion::Disclosure {
                id: "cloud-custom-error".into(),
                body: Some(
                    div()
                        .w_full()
                        .min_h(dp(21.))
                        .flex_shrink_0()
                        .when_some(self.settings.cloud.error.clone(), |d, e| {
                            d.child(paragraph(e, 13., p.red))
                        }),
                ),
            })
    }
    fn marketplace_account(&self, cx: &Context<Self>) -> Div {
        let p = self.p;
        let mut card = self.group_card("settings.marketplace.title");
        let Some(active) = self.settings.cloud.marketplace else {
            if self.settings.cloud.market_loading || self.settings.cloud.busy {
                return card.child(crate::skeleton::settings_rows_sized(
                    "cloud-market-skel",
                    p,
                    1,
                    33.,
                    0.,
                    0.,
                ));
            }
            return card.child(self.empty_failed(
                "cloud-market-failed",
                EmptySize::Card,
                ErrorScope::Marketplace,
                "",
                self.settings.cloud.market_loading || self.settings.cloud.busy,
                self.click(cx, |s, _, cx| s.refresh_cloud(cx)),
            ));
        };
        if active {
            let login = self.prefs.marketplace_dev_login.trim();
            let title: SharedString = if login.is_empty() {
                self.t("settings.marketplace.github.signedIn")
            } else {
                format!("@{login}").into()
            };
            let sign_out = p
                .button("logout", self.t("settings.marketplace.github.signOut"))
                .on_press(self.click(cx, |s, w, cx| {
                    let title = s.t("settings.marketplace.github.signOut");
                    s.destructive(
                        title.clone(),
                        s.t("settings.marketplace.title"),
                        title,
                        w,
                        cx,
                        |s, _, cx| {
                            let core = s.desktop.core.clone();
                            s.save_dialog(
                                cx,
                                async move { Ok(core.sign_out_account().await?) },
                                |s, _, cx| {
                                    s.edit("/marketplaceDevLogin", "", cx);
                                    s.refresh_cloud(cx);
                                    s.toast(s.t("desktop.signedOut"), false, cx);
                                },
                            );
                        },
                    );
                }));
            card = card.child(
                row()
                    .justify_between()
                    .gap(dp(12.))
                    .child(
                        row()
                            .gap(dp(10.))
                            .min_w_0()
                            .flex_1()
                            .child(
                                row()
                                    .size(dp(28.))
                                    .justify_center()
                                    .flex_shrink_0()
                                    .when_else(
                                        !login.is_empty(),
                                        |d| d.child(self.github_avatar(login, 28.)),
                                        |d| d.child(icon("user", 16., p.muted)),
                                    ),
                            )
                            .child(
                                label(title, 14., p.ink)
                                    .font_weight(FontWeight::MEDIUM)
                                    .min_w_0()
                                    .truncate(),
                            ),
                    )
                    .child(sign_out),
            )
        } else {
            card = card.child(
                self.setting(
                    "settings.marketplace.github.signedOut",
                    "",
                    p.button("github", self.t("settings.marketplace.github.signIn"))
                        .on_press(self.click(cx, |s, w, cx| s.sign_in(w, cx))),
                ),
            )
        }
        card
    }
    pub(crate) fn cloud_page(&mut self, w: &mut Window, cx: &mut Context<Self>) -> Div {
        let market_login = self.prefs.marketplace_dev_login.clone();
        if self.settings.cloud.marketplace == Some(true) && !market_login.trim().is_empty() {
            self.prefetch_avatar(&market_login, None, cx);
        }
        let p = self.p;
        let root = col().gap(dp(15.)).when(!self.setup_open(), |d| {
            d.child(self.marketplace_account(cx))
        });
        let Ok(status) = self.desktop.core.cloud_sync_e2ee_status() else {
            return root.child(
                self.group_card("cloudSyncE2ee.title").child(
                    self.empty_state(
                        "cloud-sync-unavailable",
                        EmptySize::Card,
                        EmptyKind::Failed,
                        self.t("emptyStates.failed.cloudSyncUnavailableTitle"),
                    )
                    .icon("circle-alert")
                    .primary(
                        EmptyAction::new(
                            "retry-cloud-sync-status",
                            self.t("emptyStates.tryAgain"),
                            self.click(cx, |s, _, cx| s.refresh_cloud(cx)),
                        )
                        .retry(self.settings.cloud.busy),
                    ),
                ),
            );
        };
        if let Some(account) = status.account.as_ref() {
            self.prefetch_avatar(&account.login, Some(&account.github_id), cx);
        }
        let scope = Scope::new(&status);
        if !self.has_dialog()
            && let Some(pending) = self.settings.cloud.next.take()
        {
            match pending.sheet {
                _ if pending.scope != scope => {
                    self.settings.cloud.error = Some(self.t("cloudSyncE2ee.errors.changed"))
                }
                Sheet::Review(preview, _) if !review::matches(&status, &preview) => {
                    self.settings.cloud.error = Some(self.t("cloudSyncE2ee.errors.changed"))
                }
                Sheet::Review(preview, enable) => {
                    self.restore_review(pending.scope, *preview, enable, w, cx)
                }
                other => self.sync_password(other, pending.scope, w, cx),
            }
        }
        let signed = status.auth_state == AuthState::SignedIn;
        let unlocked = status.key_state == KeyState::Unlocked;
        let busy = self.settings.cloud.busy || status.sync_state == SyncState::Syncing;
        let task = status.task_id.is_some();
        let consent_current = status.consent_version.as_deref() == Some(CONSENT_VERSION);
        let consent_outdated = status.consent_version.is_some() && !consent_current;
        let login = status
            .account
            .as_ref()
            .map(|v| format!("@{}", v.login))
            .unwrap_or_default();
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
                    .child(icon("cloud", 20., p.secondary)),
            )
            .child(
                col()
                    .flex_1()
                    .min_w_0()
                    .gap(dp(4.))
                    .child(
                        label(self.t("cloudSyncE2ee.title"), 15., p.ink)
                            .font_weight(FontWeight::SEMIBOLD),
                    )
                    .child(paragraph(
                        self.t("cloudSyncE2ee.description"),
                        12.5,
                        p.muted,
                    )),
            );
        let mut card = self
            .group_card("")
            .gap(dp(14.))
            .child(header)
            .child(
                self.setting(
                    "cloudSyncE2ee.enable",
                    "",
                    self.switch_control(
                        "sync",
                        self.t("cloudSyncE2ee.enable"),
                        status.enabled,
                        cx,
                        |s, on, w, cx| {
                            if on {
                                s.open_sync_step(Intent::Enable, w, cx)
                            } else {
                                s.sync_disable(w, cx)
                            }
                        },
                    )
                    .disabled(!signed || busy || status.recovery_required),
                ),
            );
        if !signed {
            card = card.child(
                self.empty_state(
                    "cloud-sync-signed-out",
                    EmptySize::Card,
                    EmptyKind::NoAccess,
                    self.t("emptyStates.noAccess.cloudSyncSignedOutTitle"),
                )
                .icon("lock")
                .primary(EmptyAction::new(
                    "authorize",
                    self.t("emptyStates.noAccess.cloudSyncSignIn"),
                    self.click(cx, |s, w, cx| {
                        if s.prefs.sync_custom_server_origin.is_some() {
                            s.edit_sync_server(w, cx)
                        } else {
                            s.sign_in(w, cx)
                        }
                    }),
                )),
            );
        } else {
            let title = if status.service_origin == DEFAULT_SYNC_SERVICE_ORIGIN {
                login
            } else {
                format!("{login} · {}", status.service_origin)
            };
            let op = |key: &'static str, enabled: bool, action: fn() -> Operation| {
                let scope = scope.clone();
                p.button(key, self.t(key)).when_else(
                    !busy && enabled,
                    |d| {
                        d.on_press(self.click(cx, move |s, _, cx| {
                            s.cloud_operation(action(), scope.clone(), cx)
                        }))
                    },
                    |d| d.cursor_default().opacity(0.45),
                )
            };
            card = card.child(
                row()
                    .justify_between()
                    .gap(dp(10.))
                    .child(
                        row()
                            .gap(dp(8.))
                            .min_w_0()
                            .child(
                                row()
                                    .size(dp(24.))
                                    .justify_center()
                                    .flex_shrink_0()
                                    .when_else(
                                        status.account.is_some(),
                                        |d| {
                                            d.child(self.github_avatar(
                                                &status.account.as_ref().unwrap().login,
                                                24.,
                                            ))
                                        },
                                        |d| d.child(icon("user", 15., p.muted)),
                                    ),
                            )
                            .child(label(self.t("cloudSyncE2ee.account"), 13., p.secondary))
                            .child(p.truncated(title, 13., FontWeight::SEMIBOLD, p.ink)),
                    )
                    .child(op("cloudSyncE2ee.signOut", true, || Operation::Logout)),
            );
            let state_text = self.t(match status.sync_state {
                SyncState::Disabled => "cloudSyncE2ee.states.disabled",
                SyncState::SignInRequired => "cloudSyncE2ee.states.sign_in_required",
                SyncState::UnlockRequired => "cloudSyncE2ee.states.unlock_required",
                SyncState::Ready => "cloudSyncE2ee.states.ready",
                SyncState::Pending => "cloudSyncE2ee.states.pending",
                SyncState::Syncing => "cloudSyncE2ee.states.syncing",
                SyncState::Conflict => "cloudSyncE2ee.states.conflict",
                SyncState::Failed => "cloudSyncE2ee.states.failed",
                SyncState::OutcomeUnknown => "cloudSyncE2ee.states.outcome_unknown",
                SyncState::RecoveryRequired => "cloudSyncE2ee.states.recovery_required",
            });
            let snapshot = match status.has_cloud_snapshot {
                Some(true) => "cloudSyncE2ee.hasSnapshot",
                Some(false) => "cloudSyncE2ee.noSnapshot",
                None => "cloudSyncE2ee.snapshotUnknown",
            };
            let key = if unlocked {
                "cloudSyncE2ee.keyUnlocked"
            } else {
                "cloudSyncE2ee.keyLocked"
            };
            let last_sync_line = status.last_successful_sync_at.clone().map(|stamp| {
                let time = chrono::DateTime::parse_from_rfc3339(&stamp)
                    .map(|dt| {
                        dt.with_timezone(&chrono::Local)
                            .format("%Y-%m-%d %H:%M")
                            .to_string()
                    })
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
                            label(state_text, 13.5, p.ink).font_weight(FontWeight::SEMIBOLD),
                        )
                        .child(
                            row()
                                .gap(dp(6.))
                                .flex_wrap()
                                .child(self.status_badge("cloud-key-status", self.t(key), unlocked))
                                .child(p.badge(self.t(snapshot))),
                        ),
                )
                .child(crate::motion::Disclosure {
                    id: "cloud-last-sync".into(),
                    body: (status.enabled || last_sync_line.is_some()).then(|| {
                        div()
                            .pt(dp(10.))
                            .min_h(dp(29.))
                            .flex_shrink_0()
                            .children(last_sync_line)
                    }),
                })
                .child(crate::motion::Disclosure {
                    id: "cloud-syncing".into(),
                    body: (busy || task).then(|| {
                        row()
                            .pt(dp(10.))
                            .min_h(dp(43.))
                            .justify_between()
                            .gap(dp(10.))
                            .child(label(self.t("cloudSyncE2ee.syncing"), 12.5, p.blue))
                            .when(task, |r| {
                                r.child(
                                    p.button("cancel-cloud", self.t("cloudSyncE2ee.cancelTask"))
                                        .on_press(self.click(cx, |s, _, cx| s.cancel_sync(cx))),
                                )
                            })
                    }),
                });
            card = card.child(status_box).child(crate::motion::Disclosure {
                id: "cloud-consent-outdated".into(),
                body: consent_outdated.then(|| {
                    let mut outdated_row = row().flex_wrap().gap(dp(8.));
                    if status.enabled {
                        outdated_row = outdated_row.child(
                            p.primary("update-consent", self.t("cloudSyncE2ee.enable"))
                                .when_else(
                                    !busy,
                                    |d| {
                                        d.on_press(self.click(cx, |s, w, cx| {
                                            s.open_sync_step(Intent::Enable, w, cx)
                                        }))
                                    },
                                    |d| d.cursor_default().opacity(0.45),
                                ),
                        );
                    }
                    outdated_row.child(op(
                        "cloudSyncE2ee.refreshBackup",
                        true,
                        || Operation::Refresh,
                    ))
                }),
            });
            let can_sync = !busy
                && consent_current
                && !status.recovery_required
                && (status.pending_operation_id.is_some()
                    || (status.enabled
                        && unlocked
                        && status.sync_state != SyncState::Conflict));
            let sync_key = if status.pending_operation_id.is_some() {
                "cloudSyncE2ee.checkPending"
            } else {
                "cloudSyncE2ee.syncNow"
            };
            let mut controls = row().flex_wrap().gap(dp(8.));
            if (!status.enabled || !consent_current) && !status.recovery_required {
                controls = controls.child(
                    p.primary("setup", self.t("cloudSyncE2ee.enable"))
                        .when_else(
                            !busy,
                            |d| {
                                d.on_press(self.click(cx, |s, w, cx| {
                                    s.open_sync_step(Intent::Enable, w, cx)
                                }))
                            },
                            |d| d.cursor_default().opacity(0.45),
                        ),
                );
            }
            if !unlocked && status.has_cloud_snapshot == Some(true) {
                controls = controls.child(
                    p.button("unlock", self.t("cloudSyncE2ee.unlock"))
                        .when_else(
                            !busy && !status.recovery_required,
                            |d| {
                                d.on_press(self.click(cx, |s, w, cx| {
                                    s.open_sync_step(Intent::Unlock, w, cx)
                                }))
                            },
                            |d| d.cursor_default().opacity(0.45),
                        ),
                );
            }
            let sync_label = self.t(sync_key);
            let sync_fg = if can_sync { p.bg } else { p.text };
            let sync_shell = if can_sync {
                let scope = scope.clone();
                p.solid("sync-now", p.ink)
                    .named(sync_label.clone())
                    .on_press(self.click(cx, move |s, _, cx| {
                        s.cloud_operation(Operation::Sync, scope.clone(), cx)
                    }))
            } else {
                p.control("sync-now")
                    .bg(p.surface)
                    .named(sync_label.clone())
                    .cursor_default()
                    .opacity(0.45)
            };
            controls = controls.child(
                p.morph("sync-now-morph", sync_shell, sync_label, sync_fg)
                    .pad_x(14.),
            );
            if status.has_cloud_snapshot == Some(true) {
                controls = controls.child(
                    p.button("restore", self.t("cloudSyncE2ee.restore"))
                        .when_else(
                            !busy && !status.recovery_required,
                            |d| {
                                d.on_press(self.click(cx, |s, w, cx| {
                                    s.open_sync_step(Intent::Restore, w, cx)
                                }))
                            },
                            |d| d.cursor_default().opacity(0.45),
                        ),
                );
            }
            if unlocked {
                let scope = scope.clone();
                controls = controls
                    .child(op("cloudSyncE2ee.lock", !status.recovery_required, || {
                        Operation::Lock
                    }))
                    .child(
                        p.button("password", self.t("cloudSyncE2ee.changePassword"))
                            .when_else(
                                !busy && !status.recovery_required,
                                |d| {
                                    d.on_press(self.click(cx, move |s, w, cx| {
                                        s.sync_password(Sheet::Password, scope.clone(), w, cx)
                                    }))
                                },
                                |d| d.cursor_default().opacity(0.45),
                            ),
                    );
            }
            if status.has_cloud_snapshot == Some(true)
                && status.pending_operation_id.is_none()
                && status.vault_id.is_some()
            {
                let observed = status.clone();
                controls = controls.child(
                    p.button("delete-vault", self.t("cloudSyncE2ee.delete"))
                        .text_color(p.red)
                        .child(icon("trash", 14., p.red))
                        .when_else(
                            !busy && !status.recovery_required,
                            |d| {
                                d.on_press(self.click(cx, move |s, w, cx| {
                                    s.sync_delete(&observed, w, cx)
                                }))
                            },
                            |d| d.cursor_default().opacity(0.45),
                        ),
                );
            }
            card = card.child(controls);
            card = card.child(paragraph(
                self.t("cloudSyncE2ee.passwordWarning"),
                12.,
                p.muted,
            ));
        }
        let active_error = status
            .last_error
            .as_ref()
            .filter(|e| e.code != "cancelled")
            .map(|e| (error_message(self.lang, &e.code), e.retry_after_seconds))
            .or_else(|| self.settings.cloud.error.clone().map(|msg| (msg, None)));
        let error_banner = active_error.map(|(message, retry_after)| {
            let scope = scope.clone();
            let can_retry =
                signed && !busy && !status.recovery_required && status.enabled && unlocked;
            row()
                .justify_between()
                .gap(dp(12.))
                .px(dp(12.))
                .py(dp(12.))
                .rounded(radius::inner(radius::CARD, 16.))
                .bg(p.red.opacity(0.08))
                .child(
                    col()
                        .flex_1()
                        .min_w_0()
                        .gap(dp(3.))
                        .child(paragraph(message, 12.5, p.red))
                        .when_some(retry_after, |d, seconds| {
                            d.child(paragraph(
                                self.lang.fmt(
                                    "cloudSyncE2ee.retryAfter",
                                    &[("seconds", seconds.to_string())],
                                ),
                                11.5,
                                p.muted,
                            ))
                        }),
                )
                .when(can_retry, |d| {
                    d.child(
                        p.button("retry-sync", self.t("common.retry"))
                            .on_press(self.click(cx, move |s, _, cx| {
                                s.cloud_operation(Operation::Sync, scope.clone(), cx)
                            })),
                    )
                })
        });
        card = card.child(crate::motion::Disclosure {
            id: "cloud-active-error".into(),
            body: error_banner,
        });
        root.child(card)
    }
}
