use super::components::{ButtonSize, ButtonVariant, EmptyStateKind, PillSize, PillTone};
use super::theme::{RADIUS_CONTROL, RADIUS_PANEL};
use super::{Desktop, Message, Page};
use gpui::{Context, Div, Entity, FontWeight, Window, div, prelude::*, px};
use gpui_component::input::{InputEvent, InputState};
use openless_core::cloud_sync_e2ee::{
    AuthState, CONSENT_VERSION, ConflictSide, ConsentScope, EnableStep, EncryptedSyncSignIn,
    EncryptedSyncSignInResult, KeyState, RestoreMode, RestorePreview, SyncConflictChoice,
    SyncState,
};
use std::{collections::BTreeMap, time::Duration};

pub(crate) enum SyncEvent {
    Login(EncryptedSyncSignIn),
    LoginFinished(Option<String>),
    Prepared(EnableStep, Option<String>),
    Review(RestorePreview, bool),
    Completed,
}

pub(super) struct SyncUi {
    epoch: u64,
    login: Option<EncryptedSyncSignIn>,
    prepare: Option<(EnableStep, Option<String>)>,
    review: Option<RestorePreview>,
    choices: BTreeMap<String, ConflictSide>,
    mode: Option<RestoreMode>,
    acknowledged: bool,
    remember: bool,
    enable_after: bool,
    changing: bool,
    current: Entity<InputState>,
    password: Entity<InputState>,
    confirm: Entity<InputState>,
    _subs: Vec<gpui::Subscription>,
}

impl SyncUi {
    pub fn new(window: &mut Window, cx: &mut Context<Desktop>) -> Self {
        let current = cx.new(|cx| InputState::new(window, cx).masked(true));
        let password = cx.new(|cx| InputState::new(window, cx).masked(true));
        let confirm = cx.new(|cx| InputState::new(window, cx).masked(true));
        let _subs = [&current, &password, &confirm]
            .into_iter()
            .map(|input| {
                cx.subscribe(input, |_, _, event: &InputEvent, cx| {
                    if matches!(event, InputEvent::Focus | InputEvent::Blur) {
                        cx.notify();
                    }
                })
            })
            .collect();
        Self {
            epoch: 0,
            login: None,
            prepare: None,
            review: None,
            choices: BTreeMap::new(),
            mode: None,
            acknowledged: false,
            remember: true,
            enable_after: false,
            changing: false,
            current,
            password,
            confirm,
            _subs,
        }
    }
}

impl Desktop {
    pub(super) fn set_conflict_review(&mut self, preview: RestorePreview) {
        self.sync.enable_after = false;
        self.sync.acknowledged = false;
        self.sync.review = Some(preview);
        self.sync.choices.clear();
        self.sync.mode = None;
    }
    pub(super) fn leave_sync(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        if let Some(flow) = self.sync.login.take() {
            let backend = self.backend.clone();
            tokio::spawn(async move {
                let _ = backend
                    .cloud_sync_e2ee_cancel_sign_in(flow.authorization_session_id)
                    .await;
            });
        }
        let epoch = self.sync.epoch + 1;
        self.sync = SyncUi::new(window, cx);
        self.sync.epoch = epoch;
    }

    pub(super) fn receive_sync(
        &mut self,
        epoch: u64,
        event: SyncEvent,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        if self.page != Page::Sync || self.sync.epoch != epoch {
            if let SyncEvent::Login(login) = event {
                let backend = self.backend.clone();
                tokio::spawn(async move {
                    let _ = backend
                        .cloud_sync_e2ee_cancel_sign_in(login.authorization_session_id)
                        .await;
                });
            }
            return;
        }
        match event {
            SyncEvent::Login(flow) => self.sync.login = Some(flow),
            SyncEvent::LoginFinished(error) => {
                self.sync.login = None;
                self.notice = error;
            }
            SyncEvent::Prepared(step, revision) => self.sync.prepare = Some((step, revision)),
            SyncEvent::Review(preview, enable_after) => {
                self.sync.enable_after = enable_after;
                self.sync.acknowledged = false;
                self.sync.review = Some(preview);
                self.sync.choices.clear();
                self.sync.mode = None;
            }
            SyncEvent::Completed => self.leave_sync(window, cx),
        }
        self.reload(cx);
    }

    fn sign_in(&mut self, cx: &mut Context<Self>) {
        let backend = self.backend.clone();
        let sender = self.sender.clone();
        let epoch = self.sync.epoch;
        self.perform(cx, async move {
            let flow = backend.cloud_sync_e2ee_begin_sign_in().await?;
            let id = flow.authorization_session_id.clone();
            let mut interval = flow.interval_seconds.max(1);
            if sender
                .send(Message::Sync(epoch, Box::new(SyncEvent::Login(flow))))
                .await
                .is_err()
            {
                backend.cloud_sync_e2ee_cancel_sign_in(id).await?;
                return Ok(());
            }
            tokio::spawn(async move {
                let error = loop {
                    tokio::time::sleep(Duration::from_secs(interval)).await;
                    match backend.cloud_sync_e2ee_poll_sign_in(id.clone()).await {
                        Ok(EncryptedSyncSignInResult::Pending { slow_down }) => {
                            if slow_down {
                                interval = interval.saturating_add(5);
                            }
                        }
                        Ok(EncryptedSyncSignInResult::SignedIn { .. }) => break None,
                        Ok(
                            EncryptedSyncSignInResult::Expired | EncryptedSyncSignInResult::Denied,
                        ) => break Some("GitHub OAuth".into()),
                        Err(error) => break Some(error.to_string()),
                    }
                };
                let _ = sender
                    .send(Message::Sync(
                        epoch,
                        Box::new(SyncEvent::LoginFinished(error)),
                    ))
                    .await;
            });
            Ok(())
        });
    }

    fn marketplace_account_section(&self, cx: &Context<Self>) -> Div {
        let s = self.scale();
        let c = self.colors;
        let login = self
            .backend
            .get_preferences()
            .marketplace_dev_login
            .trim()
            .to_owned();
        let mut section = self
            .settings_section()
            .child(self.section_title(self.t("settings.marketplace.title")));
        if let Some(flow) = &self.market.login {
            let code = flow.user_code.clone();
            let url = flow.verification_uri.clone();
            return section.child(
                div()
                    .w_full()
                    .p(px(14. * s))
                    .rounded(px(RADIUS_PANEL * s))
                    .bg(c.surface_raised)
                    .flex()
                    .flex_wrap()
                    .items_center()
                    .gap(px(10. * s))
                    .child(self.kbd_badge(code.clone()))
                    .child(self.ol_button_icon(
                        "sync-market-copy",
                        "copy",
                        self.t("common.copy"),
                        ButtonVariant::Secondary,
                        ButtonSize::Sm,
                        cx,
                        move |view, _, cx| view.copy(code.clone(), cx),
                    ))
                    .child(self.ol_button_icon(
                        "sync-market-open",
                        "external",
                        self.t("marketplace.oauth.openBrowserBtn"),
                        ButtonVariant::Primary,
                        ButtonSize::Sm,
                        cx,
                        move |_, _, cx| cx.open_url(&url),
                    ))
                    .child(self.ol_button(
                        "sync-market-cancel",
                        self.t("common.cancel"),
                        ButtonVariant::Ghost,
                        ButtonSize::Sm,
                        cx,
                        |view, _, cx| {
                            view.exit_market();
                            cx.notify();
                        },
                    )),
            );
        }
        if self.data.market_auth {
            let handle = if login.is_empty() {
                self.t("settings.marketplace.github.signedIn")
            } else {
                format!("@{login}")
            };
            section = section.child(
                div()
                    .w_full()
                    .px(px(14. * s))
                    .py(px(12. * s))
                    .rounded(px(RADIUS_PANEL * s))
                    .bg(c.surface_2)
                    .border_1()
                    .border_color(c.line)
                    .flex()
                    .items_center()
                    .gap(px(12. * s))
                    .child(
                        div()
                            .size(px(38. * s))
                            .rounded_full()
                            .bg(c.blue_soft)
                            .border_1()
                            .border_color(c.pill_blue_border)
                            .flex()
                            .items_center()
                            .justify_center()
                            .flex_shrink_0()
                            .child(
                                crate::assets::icon("user")
                                    .size(px(18. * s))
                                    .text_color(c.blue),
                            ),
                    )
                    .child(
                        div()
                            .flex_1()
                            .min_w_0()
                            .flex()
                            .flex_col()
                            .gap(px(2. * s))
                            .child(
                                div()
                                    .text_size(px(11.5 * s))
                                    .text_color(c.ink_3)
                                    .child(self.t("settings.marketplace.github.signedIn")),
                            )
                            .child(
                                div()
                                    .overflow_hidden()
                                    .whitespace_nowrap()
                                    .text_size(px(13.5 * s))
                                    .font_weight(FontWeight::SEMIBOLD)
                                    .text_color(c.ink)
                                    .font_family("monospace")
                                    .child(handle),
                            ),
                    )
                    .child(self.ol_button(
                        "market-sign-out",
                        self.t("settings.marketplace.github.signOut"),
                        ButtonVariant::Secondary,
                        ButtonSize::Sm,
                        cx,
                        |view, _, cx| {
                            let backend = view.backend.clone();
                            view.perform(cx, async move {
                                backend.services().marketplace.logout().await?;
                                let (mut prefs, rev) = backend.settings_snapshot();
                                if !prefs.marketplace_dev_login.is_empty() {
                                    prefs.marketplace_dev_login.clear();
                                    let _ = backend.update_settings(
                                        prefs,
                                        openless_core::SettingsUpdateOptions::STRICT
                                            .at_revision(rev),
                                        &openless_core::settings::NoopSettingsRuntime,
                                    );
                                }
                                Ok(())
                            });
                        },
                    )),
            );
        } else {
            section = section.child(self.empty_state_card(
                "user",
                EmptyStateKind::Neutral,
                self.t("emptyStates.noAccess.myPacksTitle"),
                None,
                Some(
                    self.ol_button(
                        "market-settings-login",
                        self.t("settings.marketplace.github.signIn"),
                        ButtonVariant::Primary,
                        ButtonSize::Sm,
                        cx,
                        |view, _, cx| view.market_login(cx),
                    )
                    .into_any_element(),
                ),
            ));
        }
        section
    }

    pub(super) fn sync_page(&self, cx: &Context<Self>) -> Div {
        let s = self.scale();
        let c = self.colors;
        let outer = div()
            .w_full()
            .max_w(px(1000. * s))
            .mx_auto()
            .flex()
            .flex_col()
            .gap(px(12. * s))
            .child(self.marketplace_account_section(cx));

        let Some(status) = self.data.sync.as_ref() else {
            return outer;
        };
        let backend = self.backend.clone();
        let sender = self.sender.clone();
        let epoch = self.sync.epoch;
        let mut panel = self
            .settings_section()
            .gap(px(12. * s))
            .child(self.section_title(self.t("cloudSyncE2ee.title")))
            .when(status.auth_state == AuthState::SignedIn || self.sync.login.is_some(), |s_col| {
                s_col.child(
                    div()
                        .text_size(px(12.5 * s))
                        .text_color(c.ink_3)
                        .child(self.t("cloudSyncE2ee.description")),
                )
            });
        if let Some(flow) = &self.sync.login {
            let url = flow.verification_uri.clone();
            let code = flow.user_code.clone();
            return outer.child(
                panel.child(
                    div()
                        .w_full()
                        .p(px(16. * s))
                        .rounded(px(RADIUS_PANEL * s))
                        .bg(c.surface_raised)
                        .flex()
                        .flex_wrap()
                        .items_center()
                        .gap(px(10. * s))
                        .child(self.kbd_badge(code.clone()))
                        .child(self.ol_button_icon(
                            "copy-code",
                            "copy",
                            self.t("common.copy"),
                            ButtonVariant::Secondary,
                            ButtonSize::Sm,
                            cx,
                            move |view, _, cx| view.copy(code.clone(), cx),
                        ))
                        .child(self.ol_button_icon(
                            "open-login",
                            "external",
                            self.t("marketplace.oauth.openBrowserBtn"),
                            ButtonVariant::Primary,
                            ButtonSize::Sm,
                            cx,
                            move |_, _, cx| cx.open_url(&url),
                        ))
                        .child(self.ol_button(
                            "cancel-login",
                            self.t("common.cancel"),
                            ButtonVariant::Ghost,
                            ButtonSize::Sm,
                            cx,
                            |view, window, cx| {
                                view.leave_sync(window, cx);
                                view.reload(cx);
                            },
                        )),
                ),
            );
        }
        if status.auth_state != AuthState::SignedIn
            || status.sync_state == SyncState::SignInRequired
        {
            return outer.child(panel.child(self.empty_state_card(
                "cloud",
                EmptyStateKind::Normal,
                self.t("cloudSyncE2ee.description"),
                None,
                Some(
                    self.ol_button(
                        "sign-in",
                        self.t("cloudSyncE2ee.signIn"),
                        ButtonVariant::Primary,
                        ButtonSize::Sm,
                        cx,
                        |view, _, cx| view.sign_in(cx),
                    )
                    .into_any_element(),
                ),
            )));
        }
        if let Some(account) = &status.account {
            panel = panel.child(
                div()
                    .w_full()
                    .px(px(14. * s))
                    .py(px(12. * s))
                    .rounded(px(RADIUS_PANEL * s))
                    .bg(c.surface_2)
                    .border_1()
                    .border_color(c.line)
                    .flex()
                    .items_center()
                    .justify_between()
                    .gap(px(12. * s))
                    .child(
                        div()
                            .flex()
                            .items_center()
                            .gap(px(10. * s))
                            .child(
                                div()
                                    .size(px(34. * s))
                                    .rounded_full()
                                    .bg(c.blue_soft)
                                    .flex()
                                    .items_center()
                                    .justify_center()
                                    .child(
                                        crate::assets::icon("cloud")
                                            .size(px(16. * s))
                                            .text_color(c.blue),
                                    ),
                            )
                            .child(
                                div()
                                    .text_size(px(13.5 * s))
                                    .font_weight(FontWeight::SEMIBOLD)
                                    .text_color(c.ink)
                                    .font_family("monospace")
                                    .child(format!("@{}", account.login)),
                            ),
                    )
                    .child(self.ol_button(
                        "sign-out",
                        self.t("cloudSyncE2ee.signOut"),
                        ButtonVariant::Secondary,
                        ButtonSize::Sm,
                        cx,
                        |view, _, cx| {
                            let backend = view.backend.clone();
                            view.perform(cx, async move {
                                backend.cloud_sync_e2ee_sign_out().await?;
                                Ok(())
                            });
                        },
                    )),
            );
        }
        let key = serde_json::to_value(status.sync_state).unwrap_or_default();
        let state_str = key.as_str().unwrap_or("failed");
        let state_tone = match state_str {
            "ready" => PillTone::Ok,
            "pending" | "syncing" => PillTone::Blue,
            "failed" | "conflict" | "outcome_unknown" | "recovery_required" => PillTone::Warn,
            _ => PillTone::Default,
        };
        panel = panel.child(
            self.row()
                .justify_between()
                .flex_wrap()
                .child(self.pill(
                    self.t(&format!("cloudSyncE2ee.states.{state_str}")),
                    state_tone,
                    PillSize::Md,
                ))
                .child(self.ol_button_icon(
                    "metadata",
                    "refresh",
                    self.t("cloudSyncE2ee.refreshBackup"),
                    ButtonVariant::Secondary,
                    ButtonSize::Sm,
                    cx,
                    |view, _, cx| {
                        let backend = view.backend.clone();
                        view.perform(cx, async move {
                            backend.cloud_sync_e2ee_refresh_backup_metadata().await?;
                            Ok(())
                        });
                    },
                )),
        );
        if let Some(at) = &status.last_successful_sync_at {
            panel =
                panel.child(self.label(self.t("cloudSyncE2ee.lastSync").replace("{{time}}", at)));
        }
        if let Some(error) = &status.last_error {
            let mapped = crate::app_service::sync_error_key(&error.code);
            let key = format!("cloudSyncE2ee.errors.{mapped}");
            let message = self.t(&key);
            panel = panel.child(
                div()
                    .text_size(px(12.5 * s))
                    .text_color(c.err)
                    .child(if message == key {
                        self.t("common.operationFailed")
                    } else {
                        message
                    }),
            );
        }
        if let Some(preview) = &self.sync.review {
            return outer.child(self.review(panel, preview, cx));
        }
        if status.consent_version.as_deref() != Some(CONSENT_VERSION)
            || (!status.enabled && self.sync.prepare.is_none())
        {
            let scope = ConsentScope {
                service_origin: status.service_origin.clone(),
                account_id: status
                    .account
                    .as_ref()
                    .map(|account| account.github_id.clone()),
                vault_id: status.vault_id.clone(),
            };
            let mut proto = self.card().gap(px(8. * s));
            for key in [
                "protocolTitle",
                "protocolIntro",
                "protocolPassword",
                "protocolEncryption",
                "protocolExcluded",
            ] {
                proto = proto.child(
                    div()
                        .text_size(px(if key == "protocolTitle" { 14. } else { 12.5 } * s))
                        .font_weight(if key == "protocolTitle" {
                            FontWeight::SEMIBOLD
                        } else {
                            FontWeight::NORMAL
                        })
                        .text_color(if key == "protocolTitle" {
                            c.ink
                        } else {
                            c.ink_2
                        })
                        .child(self.t(&format!("cloudSyncE2ee.{key}"))),
                );
            }
            proto = proto.child(self.sync_check("cloudSyncE2ee.protocolCheck", cx));
            if self.sync.acknowledged {
                proto = proto.child(div().pt(px(4. * s)).child(self.ol_button(
                    "consent",
                    self.t("cloudSyncE2ee.protocolConfirm"),
                    ButtonVariant::Primary,
                    ButtonSize::Sm,
                    cx,
                    move |view, _, cx| {
                        let backend = backend.clone();
                        let sender = sender.clone();
                        let scope = scope.clone();
                        let locale = view.settings.locale.clone();
                        let scale = view.settings.font_scale.clone();
                        view.perform(cx, async move {
                            backend
                                .cloud_sync_e2ee_set_ui_preferences(locale, scale)
                                .await?;
                            let response = backend
                                .cloud_sync_e2ee_prepare_enable(CONSENT_VERSION.into(), Some(scope))
                                .await?;
                            let event = route(&backend, response, true).await?;
                            let _ = sender.send(Message::Sync(epoch, Box::new(event))).await;
                            Ok(())
                        });
                    },
                )));
            }
            return outer.child(panel.child(proto));
        }
        let create = matches!(self.sync.prepare, Some((EnableStep::Create, _)));
        let changing = self.sync.changing;
        if create || changing || status.key_state == KeyState::Locked {
            let revision = self
                .sync
                .prepare
                .as_ref()
                .and_then(|(_, revision)| revision.clone())
                .or_else(|| status.remote_revision.clone());
            let title = self.t(if changing {
                "cloudSyncE2ee.changePassword"
            } else if create {
                "cloudSyncE2ee.setPassword"
            } else {
                "cloudSyncE2ee.unlock"
            });
            let pw_card = self
                .card()
                .gap(px(10. * s))
                .when(changing, |card| {
                    card.child(self.label(self.t("cloudSyncE2ee.currentPassword")))
                        .child(self.text_field(&self.sync.current).mask_toggle())
                })
                .child(self.label(self.t(if changing {
                    "cloudSyncE2ee.newPassword"
                } else {
                    "cloudSyncE2ee.password"
                })))
                .child(self.text_field(&self.sync.password).mask_toggle())
                .when(create || changing, |card| {
                    card.child(self.label(self.t("cloudSyncE2ee.passwordPolicy")))
                        .child(self.label(self.t("cloudSyncE2ee.confirmPassword")))
                        .child(self.text_field(&self.sync.confirm).mask_toggle())
                })
                .child(
                    div()
                        .id("remember-key")
                        .tab_index(0)
                        .flex()
                        .items_center()
                        .gap(px(8. * s))
                        .py(px(4. * s))
                        .cursor_pointer()
                        .child(
                            div()
                                .size(px(18. * s))
                                .rounded(px(5. * s))
                                .border_1()
                                .border_color(if self.sync.remember {
                                    c.blue
                                } else {
                                    c.line_strong
                                })
                                .bg(if self.sync.remember {
                                    c.blue
                                } else {
                                    c.surface
                                })
                                .flex()
                                .items_center()
                                .justify_center()
                                .when(self.sync.remember, |mark| {
                                    mark.child(
                                        crate::assets::icon("check")
                                            .size(px(12. * s))
                                            .text_color(gpui::white()),
                                    )
                                }),
                        )
                        .child(
                            div()
                                .text_size(px(13. * s))
                                .text_color(c.ink)
                                .child(self.t("cloudSyncE2ee.rememberKey")),
                        )
                        .on_click(cx.listener(|view, _, _, cx| {
                            view.sync.remember = !view.sync.remember;
                            cx.notify();
                        })),
                )
                .child(
                    self.row()
                        .flex_wrap()
                        .pt(px(4. * s))
                        .when(create || changing, |r| {
                            r.child(self.ol_button(
                                "cancel-password",
                                self.t("common.cancel"),
                                ButtonVariant::Secondary,
                                ButtonSize::Sm,
                                cx,
                                |view, window, cx| {
                                    view.leave_sync(window, cx);
                                    view.reload(cx);
                                },
                            ))
                        })
                        .child(self.ol_button(
                            "unlock",
                            title,
                            ButtonVariant::Primary,
                            ButtonSize::Sm,
                            cx,
                            move |view, _, cx| {
                                let current = view.sync.current.read(cx).value().to_string();
                                let remember = view.sync.remember;
                                let enable = view.sync.prepare.is_some();
                                let password = view.sync.password.read(cx).value().to_string();
                                let confirmation = view.sync.confirm.read(cx).value().to_string();
                                if create || changing {
                                    if password != confirmation {
                                        view.show_toast(
                                            view.t("cloudSyncE2ee.errors.passwordMismatch"),
                                            true,
                                            cx,
                                        );
                                        return;
                                    }
                                    if !crate::app_service::sync_password_valid(&password) {
                                        view.show_toast(
                                            view.t("cloudSyncE2ee.errors.weakPassword"),
                                            true,
                                            cx,
                                        );
                                        return;
                                    }
                                }
                                let revision = revision.clone();
                                let backend = backend.clone();
                                let sender = sender.clone();
                                view.perform(cx, async move {
                                    if changing {
                                        backend
                                            .cloud_sync_e2ee_change_password(
                                                current,
                                                password,
                                                confirmation,
                                                remember,
                                            )
                                            .await?;
                                    } else if create {
                                        backend
                                            .cloud_sync_e2ee_create(
                                                password,
                                                confirmation,
                                                remember,
                                                CONSENT_VERSION.into(),
                                                revision.ok_or_else(|| {
                                                    anyhow::anyhow!("Missing backup revision")
                                                })?,
                                            )
                                            .await?;
                                    } else {
                                        let next = backend
                                            .cloud_sync_e2ee_unlock(password, remember)
                                            .await?;
                                        if enable {
                                            let scope = ConsentScope {
                                                service_origin: next.service_origin,
                                                account_id: next.account.map(|a| a.github_id),
                                                vault_id: next.vault_id,
                                            };
                                            let response = backend
                                                .cloud_sync_e2ee_prepare_enable(
                                                    CONSENT_VERSION.into(),
                                                    Some(scope),
                                                )
                                                .await?;
                                            let event = route(&backend, response, true).await?;
                                            let _ = sender
                                                .send(Message::Sync(epoch, Box::new(event)))
                                                .await;
                                            return Ok(());
                                        }
                                    }
                                    let _ = sender
                                        .send(Message::Sync(epoch, Box::new(SyncEvent::Completed)))
                                        .await;
                                    Ok(())
                                });
                            },
                        )),
                );
            return outer.child(panel.child(pw_card));
        }

        let mut actions = self.row().flex_wrap().gap(px(8. * s));
        if status.enabled
            && !status.recovery_required
            && status.sync_state != SyncState::Conflict
        {
            actions = actions.child(self.ol_button(
                "sync-now",
                self.t("cloudSyncE2ee.syncNow"),
                ButtonVariant::Primary,
                ButtonSize::Sm,
                cx,
                |view, _, cx| {
                    let backend = view.backend.clone();
                    view.perform(cx, async move {
                        backend.cloud_sync_e2ee_sync_now().await?;
                        Ok(())
                    });
                },
            ));
        }
        if let Some(revision) = status.remote_revision.clone() {
            actions = actions.child(self.ol_button(
                "review",
                self.t("cloudSyncE2ee.restore"),
                ButtonVariant::Secondary,
                ButtonSize::Sm,
                cx,
                move |view, _, cx| {
                    let backend = view.backend.clone();
                    let sender = view.sender.clone();
                    let revision = revision.clone();
                    view.perform(cx, async move {
                        let preview = backend.cloud_sync_e2ee_preview_restore(revision).await?;
                        let _ = sender
                            .send(Message::Sync(
                                epoch,
                                Box::new(SyncEvent::Review(preview, false)),
                            ))
                            .await;
                        Ok(())
                    });
                },
            ));
        }
        actions = actions.child(self.ol_button(
            "lock",
            self.t("cloudSyncE2ee.lock"),
            ButtonVariant::Secondary,
            ButtonSize::Sm,
            cx,
            |view, _, cx| {
                let backend = view.backend.clone();
                view.perform(cx, async move {
                    backend.cloud_sync_e2ee_lock().await?;
                    Ok(())
                });
            },
        ));
        if status.enabled {
            actions = actions
                .child(self.ol_button(
                    "password-change",
                    self.t("cloudSyncE2ee.changePassword"),
                    ButtonVariant::Secondary,
                    ButtonSize::Sm,
                    cx,
                    |view, _, cx| {
                        view.sync.changing = true;
                        cx.notify();
                    },
                ))
                .child(self.ol_button(
                    "pause-sync",
                    self.t("cloudSyncE2ee.confirmDisable"),
                    ButtonVariant::Secondary,
                    ButtonSize::Sm,
                    cx,
                    |view, window, cx| {
                        let answer = window.prompt(
                            gpui::PromptLevel::Warning,
                            &view.t("cloudSyncE2ee.disableTitle"),
                            Some(&view.t("cloudSyncE2ee.disableDescription")),
                            &[
                                gpui::PromptButton::ok(view.t("cloudSyncE2ee.confirmDisable")),
                                gpui::PromptButton::cancel(view.t("common.cancel")),
                            ],
                            cx,
                        );
                        let backend = view.backend.clone();
                        view.perform(cx, async move {
                            if answer.await? == 0 {
                                backend.cloud_sync_e2ee_set_enabled(false).await?;
                            }
                            Ok(())
                        });
                    },
                ));
        }
        if let Some(id) = status.task_id.clone() {
            actions = actions.child(self.ol_button(
                "cancel-sync",
                self.t("cloudSyncE2ee.cancelTask"),
                ButtonVariant::Secondary,
                ButtonSize::Sm,
                cx,
                move |view, _, cx| {
                    if let Err(error) = view.backend.cloud_sync_e2ee_cancel(id.clone()) {
                        view.notice = Some(error.to_string());
                    }
                    view.reload(cx);
                },
            ));
        }
        if let (Some(vault), Some(revision)) =
            (status.vault_id.clone(), status.remote_revision.clone())
        {
            actions = actions.child(self.ol_button(
                "delete-backup",
                self.t("cloudSyncE2ee.delete"),
                ButtonVariant::DangerGhost,
                ButtonSize::Sm,
                cx,
                move |view, window, cx| {
                    let answer = window.prompt(
                        gpui::PromptLevel::Warning,
                        &view.t("cloudSyncE2ee.deleteTitle"),
                        Some(&view.t("cloudSyncE2ee.deleteDescription")),
                        &[
                            gpui::PromptButton::cancel(view.t("common.cancel")),
                            gpui::PromptButton::new(view.t("cloudSyncE2ee.confirmDelete")),
                        ],
                        cx,
                    );
                    let backend = view.backend.clone();
                    let vault = vault.clone();
                    let revision = revision.clone();
                    view.perform(cx, async move {
                        if answer.await? == 1 {
                            backend
                                .cloud_sync_e2ee_delete_remote(vault, revision, true)
                                .await?;
                        }
                        Ok(())
                    });
                },
            ));
        }
        outer.child(panel.child(actions))
    }

    fn sync_check(&self, key: &'static str, cx: &Context<Self>) -> gpui::Stateful<Div> {
        let s = self.scale();
        let c = self.colors;
        let checked = self.sync.acknowledged;
        self.row()
            .id(key)
            .tab_index(0)
            .cursor_pointer()
            .child(
                div()
                    .size(px(18. * s))
                    .rounded(px(5. * s))
                    .border_1()
                    .border_color(if checked { c.blue } else { c.line_strong })
                    .bg(if checked { c.blue } else { c.surface })
                    .flex()
                    .items_center()
                    .justify_center()
                    .flex_shrink_0()
                    .when(checked, |mark| {
                        mark.child(
                            crate::assets::icon("check")
                                .size(px(12. * s))
                                .text_color(gpui::white()),
                        )
                    }),
            )
            .child(div().flex_1().min_w_0().child(self.t(key)))
            .on_click(cx.listener(|view, _, _, cx| {
                view.sync.acknowledged = !view.sync.acknowledged;
                cx.notify();
            }))
    }

    fn sync_category(&self, kind: &str) -> String {
        let key = format!("cloudSyncE2ee.categories.{kind}");
        let text = self.t(&key);
        if text == key {
            self.t("cloudSyncE2ee.categories.other")
        } else {
            text
        }
    }

    fn sync_reason(&self, reason: &str) -> String {
        let key = format!("cloudSyncE2ee.conflictReasons.{reason}");
        let text = self.t(&key);
        if text == key || text.trim().is_empty() {
            self.t("cloudSyncE2ee.conflictReasons.other")
        } else {
            text
        }
    }

    fn review(&self, mut panel: Div, preview: &RestorePreview, cx: &Context<Self>) -> Div {
        let s = self.scale();
        let c = self.colors;
        panel = panel.child(
            div()
                .text_size(px(13. * s))
                .text_color(c.ink_2)
                .child(self.t("cloudSyncE2ee.restoreDescription")),
        );
        let mut counts_card = self.card().gap(px(6. * s));
        for (kind, count) in &preview.counts {
            counts_card = counts_card.child(
                self.row()
                    .justify_between()
                    .child(self.sync_category(kind))
                    .child(self.pill(count.to_string(), PillTone::Default, PillSize::Sm)),
            );
        }
        panel = panel.child(counts_card);
        let mut mode_track = self.segmented_track();
        for (key, mode) in [
            ("merge", RestoreMode::Merge),
            ("replace", RestoreMode::Replace),
            ("keepLocal", RestoreMode::KeepLocal),
        ] {
            mode_track = mode_track.child(self.segmented_option(
                key,
                self.t(&format!("cloudSyncE2ee.{key}")),
                None,
                self.sync.mode == Some(mode),
                true,
                cx,
                move |view, _, cx| {
                    view.sync.acknowledged = false;
                    view.sync.mode = Some(mode);
                    cx.notify();
                },
            ));
        }
        panel = panel.child(mode_track);
        if self.sync.mode == Some(RestoreMode::Merge) {
            panel = panel.child(self.label(self.t("cloudSyncE2ee.mergeOverwriteDirection")));
            for (index, conflict) in preview.conflicts.iter().enumerate() {
                let mut meta = div()
                    .flex_1()
                    .min_w(px(160. * s))
                    .flex()
                    .flex_col()
                    .gap(px(2. * s))
                    .child(
                        div()
                            .text_size(px(13. * s))
                            .font_weight(FontWeight::SEMIBOLD)
                            .text_color(c.ink)
                            .child(format!(
                                "{} · #{}",
                                self.sync_category(&conflict.kind),
                                index + 1
                            )),
                    )
                    .child(self.label(self.sync_reason(&conflict.reason)));
                if let Some(local) = &conflict.local_label {
                    meta = meta.child(
                        div()
                            .text_size(px(11.5 * s))
                            .text_color(c.ink_3)
                            .overflow_hidden()
                            .whitespace_nowrap()
                            .child(format!(
                                "{}: {local}",
                                self.t("cloudSyncE2ee.conflictLocal")
                            )),
                    );
                }
                if let Some(cloud) = &conflict.cloud_label {
                    meta = meta.child(
                        div()
                            .text_size(px(11.5 * s))
                            .text_color(c.ink_3)
                            .overflow_hidden()
                            .whitespace_nowrap()
                            .child(format!(
                                "{}: {cloud}",
                                self.t("cloudSyncE2ee.conflictCloud")
                            )),
                    );
                }
                let mut side_btns = self.row().flex_shrink_0().gap(px(6. * s));
                for (key, side) in [
                    ("conflictLocal", ConflictSide::Local),
                    ("conflictCloud", ConflictSide::Cloud),
                ] {
                    let id = conflict.id.clone();
                    let selected = self.sync.choices.get(&id) == Some(&side);
                    side_btns = side_btns.child(self.ol_button(
                        (key, index),
                        self.t(&format!("cloudSyncE2ee.{key}")),
                        if selected {
                            ButtonVariant::Blue
                        } else {
                            ButtonVariant::Secondary
                        },
                        ButtonSize::Sm,
                        cx,
                        move |view, _, cx| {
                            view.sync.acknowledged = false;
                            view.sync.choices.insert(id.clone(), side);
                            cx.notify();
                        },
                    ));
                }
                panel = panel.child(
                    div()
                        .w_full()
                        .p(px(12. * s))
                        .rounded(px(RADIUS_CONTROL * s))
                        .bg(c.surface_raised)
                        .flex()
                        .flex_wrap()
                        .items_center()
                        .justify_between()
                        .gap(px(10. * s))
                        .child(meta)
                        .child(side_btns),
                );
            }
        } else if self.sync.mode == Some(RestoreMode::Replace) {
            panel = panel.child(
                div()
                    .text_size(px(12.5 * s))
                    .text_color(c.warn)
                    .child(self.t("cloudSyncE2ee.replaceWarning")),
            );
        }
        if self.sync.mode.is_some() {
            panel = panel.child(self.sync_check("cloudSyncE2ee.restoreCheck", cx));
        }
        let mut footer = self.row().flex_wrap().gap(px(8. * s));
        if let Some(mode) = self.sync.mode.filter(|mode| {
            self.sync.acknowledged
                && (*mode != RestoreMode::Merge
                    || self.sync.choices.len() == preview.conflicts.len())
        }) {
            let preview_id = preview.preview_id.clone();
            footer = footer.child(self.ol_button(
                "apply",
                self.t("cloudSyncE2ee.applyRestore"),
                ButtonVariant::Primary,
                ButtonSize::Sm,
                cx,
                move |view, _, cx| {
                    let choices = if mode == RestoreMode::Merge {
                        view.sync
                            .choices
                            .iter()
                            .map(|(id, side)| SyncConflictChoice {
                                id: id.clone(),
                                side: *side,
                            })
                            .collect()
                    } else {
                        Vec::new()
                    };
                    let backend = view.backend.clone();
                    let sender = view.sender.clone();
                    let epoch = view.sync.epoch;
                    let id = preview_id.clone();
                    let enable_after = view.sync.enable_after;
                    view.perform(cx, async move {
                        let result = backend
                            .cloud_sync_e2ee_apply_restore(id, mode, choices)
                            .await?;
                        if enable_after && !result.enabled {
                            backend.cloud_sync_e2ee_set_enabled(true).await?;
                        }
                        let _ = sender
                            .send(Message::Sync(epoch, Box::new(SyncEvent::Completed)))
                            .await;
                        Ok(())
                    });
                },
            ));
        }
        panel.child(footer.child(self.ol_button(
            "cancel-review",
            self.t("common.cancel"),
            ButtonVariant::Secondary,
            ButtonSize::Sm,
            cx,
            |view, _, cx| {
                view.sync.review = None;
                view.sync.acknowledged = false;
                view.sync.prepare = None;
                cx.notify();
            },
        )))
    }
}

async fn route(
    backend: &openless_core::OpenLessBackend,
    response: openless_core::cloud_sync_e2ee::EnablePreparation,
    enable: bool,
) -> anyhow::Result<SyncEvent> {
    let status = response.status;
    match response.next_step {
        EnableStep::Ready => {
            if enable && !status.enabled {
                backend.cloud_sync_e2ee_set_enabled(true).await?;
            }
            Ok(SyncEvent::Completed)
        }
        EnableStep::RestoreReview => {
            let revision = status
                .remote_revision
                .ok_or_else(|| anyhow::anyhow!("Missing cloud revision"))?;
            Ok(SyncEvent::Review(
                backend.cloud_sync_e2ee_preview_restore(revision).await?,
                enable,
            ))
        }
        step => Ok(SyncEvent::Prepared(step, status.remote_revision)),
    }
}
