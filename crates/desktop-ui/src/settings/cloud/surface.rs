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
        let local_recovery_card = self.local_recovery_card(cx);
        let root = col()
            .gap(dp(15.))
            .when_some(local_recovery_card, |d, card| d.child(card))
            .when(!self.setup_open(), |d| {
                d.child(self.marketplace_account(cx))
            });
        let Ok(status) = self.desktop.core.cloud_sync_e2ee_status() else {
            return root
                .child(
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
                )
                .child(self.external_sync_card(None, cx));
        };
        self.settings.cloud.sync_origin(&status.service_origin);
        let (target, access) = state::resolve_access(state::AccessInput {
            status: &status,
            custom_server_origin: self.prefs.sync_custom_server_origin.as_deref(),
            marketplace_signed_in: self.settings.cloud.marketplace,
            market_loading: self.settings.cloud.market_loading,
            signed_out_custom_origin: self.settings.cloud.signed_out_custom_origin.as_deref(),
        });
        let signed = access.is_session_signed_in();
        if signed && let Some(account) = status.account.as_ref() {
            self.prefetch_avatar(&account.login, Some(&account.github_id), cx);
        }
        let scope = Scope::new(&status);
        if !self.has_dialog()
            && let Some(pending) = self.settings.cloud.next.take()
            && signed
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
        let unlocked = signed && status.key_state == KeyState::Unlocked;
        let busy = self.settings.cloud.busy || status.sync_state == SyncState::Syncing;
        let external_configured = self.settings.cloud.external.is_configured();
        let external_busy = self.settings.cloud.external.is_busy();
        let external_blocks_enable = external_configured || external_busy;
        let task = status.task_id.is_some();
        let consent_current = status.consent_version.as_deref() == Some(CONSENT_VERSION)
            && !self
                .settings
                .cloud
                .unverified_custom_origin
                .as_deref()
                .is_some_and(|origin| state::same_origin(origin, &status.service_origin));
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
                    .disabled(
                        !access.can_toggle()
                            || busy
                            || status.recovery_required
                            || (!status.enabled && external_blocks_enable),
                    ),
                ),
            )
            .child(crate::motion::Disclosure {
                id: "ext-sync-official-blocked".into(),
                body: external_configured.then(|| {
                    div()
                        .w_full()
                        .px(dp(12.))
                        .py(dp(10.))
                        .rounded(radius::inner(radius::CARD, 16.))
                        .bg(p.surface)
                        .child(paragraph(
                            self.t("desktop.extSyncOfficialBlockedHint"),
                            12.5,
                            p.secondary,
                        ))
                }),
            });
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
        let status_box = |unlocked: bool, status_origin: Option<String>| {
            let state_text = self.t(state::status_state_key(&status, access, consent_current));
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
                let time = openless_core::timestamps::local_timestamp(&stamp)
                    .map(|dt| dt.strftime("%Y-%m-%d %H:%M").to_string())
                    .unwrap_or(stamp);
                p.tabular(paragraph(
                    self.lang.fmt("cloudSyncE2ee.lastSync", &[("time", time)]),
                    12.,
                    p.muted,
                ))
            });
            col()
                .p(dp(12.))
                .rounded(radius::inner(radius::CARD, 16.))
                .bg(p.surface)
                .child(
                    row()
                        .justify_between()
                        .flex_wrap()
                        .gap(dp(8.))
                        .child(
                            col()
                                .gap(dp(2.))
                                .min_w_0()
                                .child(
                                    label(state_text, 13.5, p.ink)
                                        .font_weight(FontWeight::SEMIBOLD),
                                )
                                .when_some(status_origin, |d, origin| {
                                    d.child(p.truncated(
                                        origin,
                                        12.,
                                        FontWeight::NORMAL,
                                        p.muted,
                                    ))
                                }),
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
                })
        };
        match access {
            state::AuthAccess::CheckingHostCredential => {
                card = card.child(crate::skeleton::settings_rows_sized(
                    "cloud-sync-check-skel",
                    p,
                    1,
                    33.,
                    0.,
                    0.,
                ));
            }
            state::AuthAccess::HostCredentialUnavailable | state::AuthAccess::OriginMismatch => {
                let refresh_prefs = access == state::AuthAccess::OriginMismatch;
                card = card.child(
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
                            self.click(cx, move |s, _, cx| {
                                if refresh_prefs {
                                    s.refresh_preferences();
                                }
                                s.refresh_cloud(cx);
                            }),
                        )
                        .retry(busy),
                    ),
                );
            }
            state::AuthAccess::SignedOut => {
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
                        self.click(cx, move |s, w, cx| match target {
                            state::AuthTarget::CustomServer => s.edit_sync_server(w, cx),
                            state::AuthTarget::Github => s.sign_in(w, cx),
                        }),
                    )),
                );
            }
            state::AuthAccess::ReauthRequired {
                host_credential_available,
            } => {
                let mut empty = self
                    .empty_state(
                        "cloud-sync-signed-out",
                        EmptySize::Card,
                        EmptyKind::NoAccess,
                        self.t("emptyStates.noAccess.cloudSyncSignedOutTitle"),
                    )
                    .icon("lock")
                    .primary(EmptyAction::new(
                        "authorize",
                        self.t("emptyStates.noAccess.cloudSyncSignIn"),
                        self.click(cx, move |s, w, cx| match target {
                            state::AuthTarget::CustomServer => s.edit_sync_server(w, cx),
                            state::AuthTarget::Github => s.sign_in(w, cx),
                        }),
                    ));
                if target == state::AuthTarget::Github
                    && host_credential_available
                    && !status.recovery_required
                    && !external_blocks_enable
                {
                    empty = empty.secondary(EmptyAction::new(
                        "setup",
                        self.t("cloudSyncE2ee.enable"),
                        self.click(cx, |s, w, cx| s.open_sync_step(Intent::Enable, w, cx)),
                    ));
                }
                card = card.child(empty);
            }
            state::AuthAccess::GithubCredentialAvailable
            | state::AuthAccess::CustomTokenConfigured => {
                let is_custom = target == state::AuthTarget::CustomServer;
                card = card.child(status_box(
                    false,
                    is_custom.then(|| status.service_origin.clone()),
                ));
                let mut controls = row().flex_wrap().gap(dp(8.));
                if is_custom {
                    let scope = scope.clone();
                    controls = controls.child(
                        p.primary("authorize", self.t("emptyStates.noAccess.cloudSyncSignIn"))
                            .when_else(
                                !busy,
                                |d| {
                                    d.on_press(self.click(cx, move |s, _, cx| {
                                        s.cloud_operation(
                                            Operation::TokenSignIn,
                                            scope.clone(),
                                            cx,
                                        )
                                    }))
                                },
                                |d| d.cursor_default().opacity(0.45),
                            ),
                    );
                }
                if (!status.enabled || !consent_current) && !status.recovery_required {
                    let setup_btn = if is_custom {
                        p.button("setup", self.t("cloudSyncE2ee.enable"))
                    } else {
                        p.primary("setup", self.t("cloudSyncE2ee.enable"))
                    };
                    controls = controls.child(setup_btn.when_else(
                        !busy && !external_blocks_enable,
                        |d| {
                            d.on_press(self.click(cx, |s, w, cx| {
                                s.open_sync_step(Intent::Enable, w, cx)
                            }))
                        },
                        |d| d.cursor_default().opacity(0.45),
                    ));
                }
                if state::can_offer_unlock(&status, consent_current) {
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
                if is_custom {
                    controls = controls.child(
                        p.button(
                            "change-server-inline",
                            self.t("cloudSyncE2ee.customServerTitle"),
                        )
                        .child(icon("pencil", 14., p.muted))
                        .when_else(
                            !busy,
                            |d| d.on_press(self.click(cx, |s, w, cx| s.edit_sync_server(w, cx))),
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
            state::AuthAccess::SessionSignedIn => {
                let title = if status.service_origin == DEFAULT_SYNC_SERVICE_ORIGIN {
                    login
                } else {
                    format!("{login} · {}", status.service_origin)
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
                card = card.child(status_box(unlocked, None));
                let mut controls = row().flex_wrap().gap(dp(8.));
                if (!status.enabled || !consent_current) && !status.recovery_required {
                    controls = controls.child(
                        p.primary("setup", self.t("cloudSyncE2ee.enable"))
                            .when_else(
                                !busy && !external_blocks_enable,
                                |d| {
                                    d.on_press(self.click(cx, |s, w, cx| {
                                        s.open_sync_step(Intent::Enable, w, cx)
                                    }))
                                },
                                |d| d.cursor_default().opacity(0.45),
                            ),
                    );
                }
                if state::can_offer_unlock(&status, consent_current) {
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
                // Normal changes are synchronized by Core. A cancelled transfer or an
                // unconfirmed upload needs an explicit recovery path.
                let cancelled = status.last_error.as_ref().is_some_and(|e| e.code == "cancelled");
                if consent_current && !status.recovery_required {
                    if status.pending_operation_id.is_some() {
                        controls = controls.child(op("cloudSyncE2ee.checkPending", true, || Operation::Sync));
                    } else if cancelled && status.enabled && unlocked && status.sync_state == SyncState::Pending {
                        controls = controls.child(op("common.retry", true, || Operation::Sync));
                    }
                }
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
        }
        let local_recovery_active = self
            .settings
            .cloud
            .local_recovery
            .as_ref()
            .is_some_and(state::has_local_recovery_issue);
        let show_reset_cache = state::can_reset_remote_cache(
            self.settings.cloud.local_recovery.as_ref(),
            Some(&status),
        );
        let active_error = if access == state::AuthAccess::OriginMismatch {
            None
        } else {
            status
                .last_error
                .as_ref()
                .filter(|e| e.code != "cancelled")
                .filter(|e| !(local_recovery_active && e.code == "recovery_required"))
                .map(|e| (error_message(self.lang, &e.code), e.retry_after_seconds))
                .or_else(|| self.settings.cloud.error.clone().map(|msg| (msg, None)))
        };
        let error_banner = active_error.map(|(message, retry_after)| {
            let scope = scope.clone();
            let can_retry = signed
                && !busy
                && consent_current
                && !status.recovery_required
                && !local_recovery_active
                && status.pending_operation_id.is_none()
                && status.sync_state != SyncState::Conflict
                && status.enabled
                && unlocked;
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
            .child(self.external_sync_card(Some(&status), cx))
            .when(show_reset_cache, |d| {
                d.child(self.cloud_reset_cache_card(cx))
            })
    }
}
