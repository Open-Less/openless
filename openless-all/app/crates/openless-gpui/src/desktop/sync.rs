use super::{Desktop, Message, Page};
use gpui::{Context, Div, Entity, Window, div, prelude::*};
use gpui_component::input::{Input, InputState};
use openless_core::cloud_sync_e2ee::{
    AuthState, CONSENT_VERSION, ConflictSide, ConsentScope, EnableStep, EncryptedSyncSignIn,
    EncryptedSyncSignInResult, KeyState, RestoreMode, RestorePreview, SyncConflictChoice,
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
}

impl SyncUi {
    pub fn new(window: &mut Window, cx: &mut Context<Desktop>) -> Self {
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
            current: cx.new(|cx| InputState::new(window, cx).masked(true)),
            password: cx.new(|cx| InputState::new(window, cx).masked(true)),
            confirm: cx.new(|cx| InputState::new(window, cx).masked(true)),
        }
    }
}

impl Desktop {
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

    pub(super) fn sync_page(&self, cx: &Context<Self>) -> Div {
        let Some(status) = self.data.sync.as_ref() else {
            return div();
        };
        let backend = self.backend.clone();
        let sender = self.sender.clone();
        let epoch = self.sync.epoch;
        let mut panel = self
            .card()
            .child(self.label(self.t("cloudSyncE2ee.description")));
        if let Some(flow) = &self.sync.login {
            let url = flow.verification_uri.clone();
            let code = flow.user_code.clone();
            return panel.child(code.clone()).child(
                self.row()
                    .child(self.button(
                        "copy-code",
                        self.t("common.copy"),
                        cx,
                        move |view, _, cx| view.copy(code.clone(), cx),
                    ))
                    .child(self.button(
                        "open-login",
                        self.t("marketplace.oauth.openBrowserBtn"),
                        cx,
                        move |_, _, cx| cx.open_url(&url),
                    ))
                    .child(self.button(
                        "cancel-login",
                        self.t("common.cancel"),
                        cx,
                        |view, window, cx| {
                            view.leave_sync(window, cx);
                            view.reload(cx);
                        },
                    )),
            );
        }
        if status.auth_state != AuthState::SignedIn {
            return panel.child(self.button(
                "sign-in",
                self.t("cloudSyncE2ee.signIn"),
                cx,
                |view, _, cx| view.sign_in(cx),
            ));
        }
        if let Some(account) = &status.account {
            panel = panel.child(
                self.row()
                    .justify_between()
                    .child(account.login.clone())
                    .child(self.button(
                        "sign-out",
                        self.t("cloudSyncE2ee.signOut"),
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
        panel = panel.child(
            self.row()
                .justify_between()
                .child(self.t(&format!(
                    "cloudSyncE2ee.states.{}",
                    key.as_str().unwrap_or("failed")
                )))
                .child(self.button(
                    "metadata",
                    self.t("cloudSyncE2ee.refreshBackup"),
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
            let key = format!("cloudSyncE2ee.errors.{}", error.code);
            let message = self.t(&key);
            panel = panel.child(self.label(if message == key {
                self.t("common.operationFailed")
            } else {
                message
            }));
        }
        if let Some(preview) = &self.sync.review {
            return self.review(panel, preview, cx);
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
            for key in [
                "protocolTitle",
                "protocolIntro",
                "protocolPassword",
                "protocolEncryption",
                "protocolExcluded",
            ] {
                panel = panel.child(self.t(&format!("cloudSyncE2ee.{key}")));
            }
            panel = panel.child(self.sync_check("cloudSyncE2ee.protocolCheck", cx));
            if !self.sync.acknowledged {
                return panel;
            }
            return panel.child(self.button(
                "consent",
                self.t("cloudSyncE2ee.protocolConfirm"),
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
            ));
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
            return panel
                .when(changing, |panel| {
                    panel
                        .child(self.label(self.t("cloudSyncE2ee.currentPassword")))
                        .child(Input::new(&self.sync.current).mask_toggle())
                })
                .child(self.label(self.t(if changing {
                    "cloudSyncE2ee.newPassword"
                } else {
                    "cloudSyncE2ee.password"
                })))
                .child(Input::new(&self.sync.password).mask_toggle())
                .when(create || changing, |panel| {
                    panel
                        .child(self.label(self.t("cloudSyncE2ee.passwordPolicy")))
                        .child(self.label(self.t("cloudSyncE2ee.confirmPassword")))
                        .child(Input::new(&self.sync.confirm).mask_toggle())
                })
                .child(
                    self.button(
                        "remember-key",
                        self.t("cloudSyncE2ee.rememberKey"),
                        cx,
                        |view, _, cx| {
                            view.sync.remember = !view.sync.remember;
                            cx.notify();
                        },
                    )
                    .justify_start()
                    .when(self.sync.remember, |b| {
                        b.bg(self.colors.active).child(crate::assets::icon("check"))
                    }),
                )
                .when(changing, |p| {
                    p.child(self.button(
                        "cancel-password",
                        self.t("common.cancel"),
                        cx,
                        |view, window, cx| {
                            view.leave_sync(window, cx);
                            view.reload(cx);
                        },
                    ))
                })
                .child(self.button("unlock", title, cx, move |view, _, cx| {
                    let current = view.sync.current.read(cx).value().to_string();
                    let remember = view.sync.remember;
                    let enable = view.sync.prepare.is_some();
                    let password = view.sync.password.read(cx).value().to_string();
                    let confirmation = view.sync.confirm.read(cx).value().to_string();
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
                            let next = backend.cloud_sync_e2ee_unlock(password, remember).await?;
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
                                let _ = sender.send(Message::Sync(epoch, Box::new(event))).await;
                                return Ok(());
                            }
                        }
                        let _ = sender
                            .send(Message::Sync(epoch, Box::new(SyncEvent::Completed)))
                            .await;
                        Ok(())
                    });
                }));
        }
        if let Some(revision) = status.remote_revision.clone() {
            panel = panel.child(self.button(
                "review",
                self.t("cloudSyncE2ee.restore"),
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
        if status.enabled {
            panel = panel.child(
                self.row()
                    .flex_wrap()
                    .child(self.button(
                        "password-change",
                        self.t("cloudSyncE2ee.changePassword"),
                        cx,
                        |view, _, cx| {
                            view.sync.changing = true;
                            cx.notify();
                        },
                    ))
                    .child(self.button(
                        "pause-sync",
                        self.t("cloudSyncE2ee.confirmDisable"),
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
                    )),
            );
        }
        if let (Some(vault), Some(revision)) =
            (status.vault_id.clone(), status.remote_revision.clone())
        {
            panel = panel.child(
                self.button(
                    "delete-backup",
                    self.t("cloudSyncE2ee.delete"),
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
                )
                .text_color(gpui::rgb(0xef4444)),
            );
        }
        if let Some(id) = status.task_id.clone() {
            panel = panel.child(self.button(
                "cancel-sync",
                self.t("cloudSyncE2ee.cancelTask"),
                cx,
                move |view, _, cx| {
                    if let Err(error) = view.backend.cloud_sync_e2ee_cancel(id.clone()) {
                        view.notice = Some(error.to_string());
                    }
                    view.reload(cx);
                },
            ));
        }
        panel.child(
            self.row()
                .child(self.button(
                    "sync-now",
                    self.t("cloudSyncE2ee.syncNow"),
                    cx,
                    |view, _, cx| {
                        let backend = view.backend.clone();
                        view.perform(cx, async move {
                            backend.cloud_sync_e2ee_sync_now().await?;
                            Ok(())
                        });
                    },
                ))
                .child(
                    self.button("lock", self.t("cloudSyncE2ee.lock"), cx, |view, _, cx| {
                        let backend = view.backend.clone();
                        view.perform(cx, async move {
                            backend.cloud_sync_e2ee_lock().await?;
                            Ok(())
                        });
                    }),
                ),
        )
    }

    fn sync_check(&self, key: &'static str, cx: &Context<Self>) -> gpui::Stateful<Div> {
        let checked = self.sync.acknowledged;
        self.row()
            .id(key)
            .tab_stop(true)
            .cursor_pointer()
            .child(
                div()
                    .size(gpui::px(20.))
                    .rounded_md()
                    .border_1()
                    .border_color(self.colors.subtle)
                    .when(checked, |mark| mark.child(crate::assets::icon("check"))),
            )
            .child(div().flex_1().child(self.t(key)))
            .on_click(cx.listener(|view, _, _, cx| {
                view.sync.acknowledged = !view.sync.acknowledged;
                cx.notify();
            }))
    }

    fn review(&self, mut panel: Div, preview: &RestorePreview, cx: &Context<Self>) -> Div {
        panel = panel.child(self.t("cloudSyncE2ee.restoreDescription"));
        for (kind, count) in &preview.counts {
            panel = panel.child(
                self.row()
                    .justify_between()
                    .child(kind.clone())
                    .child(count.to_string()),
            );
        }
        for (key, mode) in [
            ("merge", RestoreMode::Merge),
            ("replace", RestoreMode::Replace),
            ("keepLocal", RestoreMode::KeepLocal),
        ] {
            panel = panel.child(
                self.button(
                    key,
                    self.t(&format!("cloudSyncE2ee.{key}")),
                    cx,
                    move |view, _, cx| {
                        view.sync.acknowledged = false;
                        view.sync.mode = Some(mode);
                        cx.notify();
                    },
                )
                .when(self.sync.mode == Some(mode), |button| {
                    button.bg(self.colors.muted)
                }),
            );
        }
        if self.sync.mode == Some(RestoreMode::Merge) {
            panel = panel.child(self.label(self.t("cloudSyncE2ee.mergeOverwriteDirection")));
            for (index, conflict) in preview.conflicts.iter().enumerate() {
                let mut row = self
                    .row()
                    .child(div().flex_1().child(conflict.kind.clone()));
                for (key, side) in [
                    ("conflictLocal", ConflictSide::Local),
                    ("conflictCloud", ConflictSide::Cloud),
                ] {
                    let id = conflict.id.clone();
                    let selected = self.sync.choices.get(&id) == Some(&side);
                    row = row.child(
                        self.button(
                            (key, index),
                            self.t(&format!("cloudSyncE2ee.{key}")),
                            cx,
                            move |view, _, cx| {
                                view.sync.acknowledged = false;
                                view.sync.choices.insert(id.clone(), side);
                                cx.notify();
                            },
                        )
                        .when(selected, |button| button.bg(self.colors.muted)),
                    );
                }
                panel = panel.child(row);
            }
        } else if self.sync.mode == Some(RestoreMode::Replace) {
            panel = panel.child(self.label(self.t("cloudSyncE2ee.replaceWarning")));
        }
        if self.sync.mode.is_some() {
            panel = panel.child(self.sync_check("cloudSyncE2ee.restoreCheck", cx));
        }
        if let Some(mode) = self.sync.mode.filter(|mode| {
            self.sync.acknowledged
                && (*mode != RestoreMode::Merge
                    || self.sync.choices.len() == preview.conflicts.len())
        }) {
            let preview_id = preview.preview_id.clone();
            panel = panel.child(self.button(
                "apply",
                self.t("cloudSyncE2ee.applyRestore"),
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
        panel.child(self.button(
            "cancel-review",
            self.t("common.cancel"),
            cx,
            |view, _, cx| {
                view.sync.review = None;
                view.sync.acknowledged = false;
                view.sync.prepare = None;
                cx.notify();
            },
        ))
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
