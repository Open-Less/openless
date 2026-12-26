use super::*;
use openless_core::{
    deepseek_suite::{CONFIG_ACCOUNT, DeepSeekSuiteConfig},
    siwc::{SiwcError, SiwcStatus},
};
use std::time::Duration;

fn official(value: &str) -> bool {
    value.trim().is_empty()
        || url::Url::parse(value.trim()).is_ok_and(|url| {
            url.scheme() == "https"
                && url.host_str() == Some("api.deepseek.com")
                && url.port().is_none()
                && url.username().is_empty()
                && url.password().is_none()
                && url.query().is_none()
                && url.fragment().is_none()
                && matches!(url.path().trim_end_matches('/'), "" | "/v1")
        })
}

pub(super) async fn ensure_suite(core: &OpenLessBackend) -> anyhow::Result<()> {
    if let Some(raw) = read(core, None, CONFIG_ACCOUNT).await? {
        DeepSeekSuiteConfig::parse(raw.expose_secret())?;
        return Ok(());
    }
    let mut channels = core.list_channels(Kind::Llm).await?;
    channels.sort_by_key(|channel| channel.order);
    for channel in channels
        .into_iter()
        .filter(|c| c.enabled && c.provider_type == "deepseek")
    {
        let id = Some(channel.id.as_str());
        let endpoint = read(core, id, "ark.endpoint")
            .await?
            .map(SecretValue::into_exposed)
            .unwrap_or_default();
        if !official(&endpoint) {
            continue;
        }
        let Some(key) = read(core, id, "ark.api_key")
            .await?
            .filter(|s| !s.expose_secret().trim().is_empty())
        else {
            continue;
        };
        if !core
            .list_channels(Kind::Llm)
            .await?
            .iter()
            .any(|c| c.enabled && c.id == channel.id && c.provider_type == "deepseek")
            || read(core, id, "ark.endpoint")
                .await?
                .as_ref()
                .map_or("", SecretValue::expose_secret)
                != endpoint
        {
            continue;
        }
        if read(core, None, CONFIG_ACCOUNT).await?.is_none() {
            let value = DeepSeekSuiteConfig {
                api_key: key.expose_secret().trim().into(),
                ..Default::default()
            };
            write(core, None, CONFIG_ACCOUNT, serde_json::to_string(&value)?).await?;
        }
        break;
    }
    Ok(())
}
#[derive(Default)]
pub(super) struct SiwcAuthState {
    watch_epoch: u64,
    pub cancel_confirm: crate::actions::CancelConfirm,
}

impl SiwcAuthState {
    fn begin_watch(&mut self) -> u64 {
        self.watch_epoch = self.watch_epoch.wrapping_add(1);
        self.watch_epoch
    }

    fn invalidate_watch(&mut self) {
        self.watch_epoch = self.watch_epoch.wrapping_add(1);
    }

    fn is_current_watch(&self, epoch: u64) -> bool {
        self.watch_epoch == epoch
    }

    fn sync_status(&mut self, state: Option<&str>) -> bool {
        let authorizing = state == Some("authorizing");
        self.cancel_confirm.sync_active(authorizing)
    }
}

impl Workspace {
    fn request_siwc_cancel(&mut self, cx: &mut Context<Self>) {
        if let Some(editor) = self.settings.services.editor.as_mut()
            && editor.siwc.as_ref().is_some_and(|s| s.state == "authorizing")
        {
            editor.siwc_auth.cancel_confirm.request(false);
            cx.notify();
        }
    }

    fn dismiss_siwc_cancel(&mut self, cx: &mut Context<Self>) {
        if let Some(editor) = self.settings.services.editor.as_mut() {
            editor.siwc_auth.cancel_confirm.dismiss();
            cx.notify();
        }
    }

    fn confirm_siwc_cancel(&mut self, cx: &mut Context<Self>) {
        let active = self.settings.services.editor.as_ref().is_some_and(|e| {
            e.siwc.as_ref().is_some_and(|s| s.state == "authorizing")
        });
        if let Some(editor) = self.settings.services.editor.as_mut() {
            editor.siwc_auth.cancel_confirm.dismiss();
        }
        if active {
            self.before_channel_change(Next::Account("cancel", None), cx);
        } else {
            cx.notify();
        }
    }

    pub(crate) fn siwc_cancel_key(
        &mut self,
        key: &str,
        cmd: bool,
        cx: &mut Context<Self>,
    ) -> bool {
        let prompting = {
            let Some(editor) = self.settings.services.editor.as_mut() else {
                return false;
            };
            let state = editor.siwc.as_ref().map(|s| s.state.as_str());
            if editor.siwc_auth.sync_status(state) {
                cx.notify();
                return false;
            }
            editor.siwc_auth.cancel_confirm.prompting
        };
        if !prompting {
            return false;
        }
        if key == "escape" {
            // Only an explicit choice inside the warning banner can dismiss it.
            return true;
        }
        if matches!(key, "tab" | "left" | "right") && !cmd {
            if let Some(editor) = self.settings.services.editor.as_mut() {
                editor.siwc_auth.cancel_confirm.toggle();
                cx.notify();
            }
            return true;
        }
        if matches!(key, "enter" | "space" | " ") && !cmd {
            let outcome = self
                .settings
                .services
                .editor
                .as_mut()
                .and_then(|e| e.siwc_auth.cancel_confirm.confirm_choice());
            match outcome {
                Some((crate::actions::CancelChoice::Keep, _)) => cx.notify(),
                Some((crate::actions::CancelChoice::Stop, _)) => {
                    self.before_channel_change(Next::Account("cancel", None), cx);
                }
                None => {}
            }
            return true;
        }
        false
    }

    pub(super) fn watch_sign_in(&mut self, cx: &mut Context<Self>) {
        let state = &mut self.settings.services;
        let Some(editor) = state.editor.as_mut() else {
            return;
        };
        let Some(id) = editor.scope.id().map(str::to_owned) else {
            return;
        };
        let watch_epoch = editor.siwc_auth.begin_watch();
        let epoch = state.generation;
        let core = self.desktop.core.clone();
        cx.spawn(async move |weak, cx| {
            loop {
                Timer::after(Duration::from_millis(950)).await;
                if !weak
                    .update(cx, |s, _| {
                        s.settings.services.generation == epoch
                            && s.settings
                                .services
                                .editor
                                .as_ref()
                                .is_some_and(|e| e.siwc_auth.is_current_watch(watch_epoch))
                    })
                    .unwrap_or(false)
                {
                    break;
                }
                let core = core.clone();
                let channel = id.clone();
                let task = tokio::spawn(async move {
                    let service = core.siwc_for_channel(&channel).await?;
                    let value = service
                        .status(&channel)
                        .await
                        .map_err(SiwcError::into_backend)?;
                    if value.state != "authorizing" {
                        core.refresh_and_publish_credentials().await?;
                    }
                    Ok::<_, openless_core::BackendError>(value)
                });
                let status = match task.await {
                    Ok(Ok(status)) => Some(status),
                    _ => None,
                };
                let pending = status.as_ref().is_some_and(|s| s.state == "authorizing");
                let applied = weak
                    .update(cx, |s, cx| {
                        if epoch == s.settings.services.generation
                            && let Some(editor) = s.settings.services.editor.as_mut()
                            && editor.siwc_auth.is_current_watch(watch_epoch)
                        {
                            editor.siwc = status;
                            editor
                                .siwc_auth
                                .sync_status(editor.siwc.as_ref().map(|v| v.state.as_str()));
                            cx.notify();
                            return true;
                        }
                        false
                    })
                    .unwrap_or(false);
                if !applied || !pending {
                    break;
                }
            }
        })
        .detach();
    }
    pub(super) fn siwc_action(
        &mut self,
        action: &'static str,
        account: Option<String>,
        cx: &mut Context<Self>,
    ) {
        let state = &mut self.settings.services;
        let Some(editor) = state.editor.as_mut() else {
            return;
        };
        let Some(id) = editor.scope.id().map(str::to_owned) else {
            return;
        };
        if editor.pending {
            return;
        }
        let epoch = state.generation;
        editor.siwc_auth.invalidate_watch();
        editor.pending = true;
        let core = self.desktop.core.clone();
        self.work(
            cx,
            async move {
                let api = core.siwc_for_channel(&id).await?;
                if matches!(action, "login" | "add" | "enable" | "select" | "disconnect") {
                    core.invalidate_channel_test(Kind::Llm, id.clone()).await?;
                }
                let mut launch = None;
                let mut unconfirmed = false;
                match action {
                    "login" | "add" | "enable" => {
                        launch = Some(
                            core.begin_siwc_sign_in(
                                id.clone(),
                                action == "add",
                                action == "enable",
                            )
                            .await?,
                        )
                    }
                    "cancel" => api
                        .cancel_sign_in(&id)
                        .await
                        .map_err(SiwcError::into_backend)?,
                    "select" => api
                        .select_account(
                            id.clone(),
                            account.ok_or_else(|| anyhow::anyhow!("Missing account"))?,
                        )
                        .await
                        .map_err(SiwcError::into_backend)?,
                    "disconnect" => {
                        unconfirmed = !api
                            .disconnect(&id)
                            .await
                            .map_err(SiwcError::into_backend)?
                            .remote_revoked
                    }
                    "acknowledge" => api
                        .acknowledge_welcome(id.clone())
                        .await
                        .map_err(SiwcError::into_backend)?,
                    "retry" => api
                        .retry_usage(id.clone())
                        .await
                        .map_err(SiwcError::into_backend)?,
                    _ => anyhow::bail!("Unknown account action"),
                }
                let status = api.status(&id).await.map_err(SiwcError::into_backend)?;
                core.refresh_and_publish_credentials().await?;
                Ok((status, launch, unconfirmed))
            },
            move |s, result, cx| {
                if epoch != s.settings.services.generation {
                    return;
                }
                let Some(editor) = s.settings.services.editor.as_mut() else {
                    return;
                };
                editor.pending = false;
                match result {
                    Ok((status, launch, unconfirmed)) => {
                        let pending = status.state == "authorizing";
                        editor.siwc_auth.sync_status(Some(status.state.as_str()));
                        editor.siwc = Some(status);
                        if let Some(launch) = launch {
                            cx.open_url(launch.authorization_url());
                        }
                        if pending {
                            s.watch_sign_in(cx)
                        }
                        if unconfirmed {
                            let spec = crate::notifications::NotificationSpec::new(
                                s.t("desktop.securityNoticeTitle"),
                                s.t("siwc.remoteUnconfirmed"),
                                crate::notifications::NotifKind::Security,
                            )
                            .key("siwc-remote-unconfirmed")
                            .decision();
                            s.notify(spec, cx);
                        }
                    }
                    Err(_) => s.toast(s.t("siwc.failed"), true, cx),
                }
            },
        );
        cx.notify()
    }
    pub(super) fn account_form(&self, status: Option<&SiwcStatus>, cx: &Context<Self>) -> Div {
        let p = self.p;
        let key = status.map_or("signed_out", |s| s.state.as_str());
        let title = self
            .lang
            .find(&format!("siwc.states.{key}"))
            .unwrap_or_else(|| self.t("siwc.failed"));
        let action = |id: &'static str, label: &str| {
            p.button(id, self.t(label))
                .on_press(self.click(cx, move |s, _, cx| {
                    s.before_channel_change(Next::Account(id, None), cx);
                }))
        };
        let dynamic_status = status.and_then(|status| {
            let mut inner = col().w_full().gap(dp(10.));
            let mut any = false;
            if !status.accounts.is_empty() {
                any = true;
                let active = status.account.as_ref();
                let accounts = status.accounts.clone();
                let options = accounts
                    .iter()
                    .map(|v| (v.label.clone().into(), active.is_some_and(|a| a.id == v.id)))
                    .collect();
                let name = active
                    .map(|v| v.label.clone().into())
                    .unwrap_or_else(|| self.t("siwc.account"));
                let picker = self.picker("account", name, options, cx, move |s, index, _, cx| {
                    s.before_channel_change(
                        Next::Account("select", Some(accounts[index].id.clone())),
                        cx,
                    );
                });
                inner = inner.child(self.setting("siwc.account", "", picker));
            }
            if status.welcome_pending {
                any = true;
                inner = inner.child(self.setting(
                    "siwc.welcome",
                    "",
                    action("acknowledge", "siwc.gotIt"),
                ));
            }
            if let Some(error) = &status.error {
                any = true;
                inner = inner.child(paragraph(
                    self.lang
                        .find(&format!("siwc.errors.{}", error.code))
                        .unwrap_or_else(|| self.t("siwc.failed")),
                    13.,
                    p.red,
                ));
            }
            any.then(|| inner.pt(dp(10.)))
        });
        let cancel_warning = (key == "authorizing")
            .then(|| {
                self.settings
                    .services
                    .editor
                    .as_ref()
                    .filter(|e| e.siwc_auth.cancel_confirm.prompting)
                    .map(|e| e.siwc_auth.cancel_confirm.choice)
            })
            .flatten()
            .map(|choice| {
                div().pt(dp(10.)).child(crate::actions::warning_banner(
                    p,
                    "siwc-cancel-confirm",
                    self.t("siwc.cancelConfirmTitle"),
                    self.t("siwc.cancelConfirmBody"),
                    "siwc-guard-keep",
                    self.t("marketplace.oauth.cancelConfirmKeep"),
                    "siwc-guard-stop",
                    self.t("siwc.cancel"),
                    choice,
                    self.click(cx, |s, _, cx| s.dismiss_siwc_cancel(cx)),
                    self.click(cx, |s, _, cx| s.confirm_siwc_cancel(cx)),
                ))
            });
        let body = col()
            .child(paragraph(self.t("siwc.description"), 13., p.muted))
            .child(crate::motion::Disclosure {
                id: "siwc-cancel-warning".into(),
                body: cancel_warning,
            })
            .child(crate::motion::Disclosure {
                id: "siwc-account-status".into(),
                body: dynamic_status,
            });
        let buttons = match key {
            "authorizing" => row().child(
                p.button("cancel", self.t("siwc.cancel"))
                    .on_press(self.click(cx, |s, _, cx| s.request_siwc_cancel(cx))),
            ),
            "signed_out" => row().child(action("login", "desktop.signIn")),
            _ => row()
                .gap(dp(7.))
                .flex_wrap()
                .when(key == "usage_disabled", |d| {
                    d.child(action("enable", "siwc.enableUsage"))
                })
                .when(key == "usage_limited", |d| {
                    d.child(action("retry", "siwc.retry"))
                })
                .when(key == "reauthorization_required", |d| {
                    d.child(action("login", "siwc.reauthorize"))
                })
                .child(action("add", "siwc.addAccount"))
                .child(
                    p.button("disconnect", self.t("siwc.disconnect"))
                        .text_color(p.red)
                        .on_press(self.click(cx, |s, w, cx| {
                            s.destructive(
                                s.t("siwc.disconnect"),
                                s.t("siwc.description"),
                                s.t("siwc.disconnect"),
                                w,
                                cx,
                                |s, _, cx| {
                                    s.confirmed(cx);
                                    s.before_channel_change(Next::Account("disconnect", None), cx);
                                },
                            );
                        })),
                ),
        };
        body.child(self.setting_label(title, "", buttons))
    }
}

#[cfg(test)]
mod tests {
    use super::SiwcAuthState;
    use crate::actions::CancelChoice;

    #[test]
    fn siwc_watch_epoch_invalidates_stale_polls_and_clears_cancel_warning() {
        let mut auth = SiwcAuthState::default();
        let w1 = auth.begin_watch();
        assert!(auth.is_current_watch(w1));

        // Starting a new watch or action invalidates older poll loops.
        let w2 = auth.begin_watch();
        assert!(!auth.is_current_watch(w1));
        assert!(auth.is_current_watch(w2));

        auth.invalidate_watch();
        assert!(!auth.is_current_watch(w2));

        // Cancel warning stays open while authorizing and clears on state transition.
        assert!(auth.cancel_confirm.request(false));
        assert_eq!(auth.cancel_confirm.choice, CancelChoice::Keep);
        assert!(!auth.sync_status(Some("authorizing")));
        assert!(auth.cancel_confirm.prompting);
        assert!(auth.sync_status(Some("connected")));
        assert!(!auth.cancel_confirm.prompting);
    }

    #[test]
    fn siwc_cancel_confirmation_keys_exist_in_all_locales() {
        for &(code, _) in crate::locale::LANGUAGES {
            let lang = crate::locale::Language::new(code);
            for key in [
                "siwc.cancelConfirmTitle",
                "siwc.cancelConfirmBody",
                "siwc.cancel",
                "marketplace.oauth.cancelConfirmKeep",
            ] {
                let text = lang
                    .find(key)
                    .unwrap_or_else(|| panic!("missing {key} for {code}"));
                assert!(!text.trim().is_empty(), "empty {key} for {code}");
            }
        }
    }
}
