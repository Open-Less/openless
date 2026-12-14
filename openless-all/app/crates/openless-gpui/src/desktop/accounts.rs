use super::components::{ButtonSize, ButtonVariant};
use super::{Desktop, Page};
use gpui::{Context, Div, Entity, Window, div, prelude::*, px};
use gpui_component::input::InputState;
use openless_core::{
    ChannelKind, SecretValue,
    credential_accounts::credential_key,
    deepseek_suite::{CONFIG_ACCOUNT, DeepSeekSuiteConfig},
    siwc::SiwcStatus,
};

pub(super) struct Accounts {
    secret: Entity<InputState>,
    voice: Option<&'static str>,
    pub(super) loading: Option<String>,
    pub(super) models: Vec<openless_core::siwc::SiwcModel>,
    channel: Option<String>,
}

impl Accounts {
    pub fn new(window: &mut Window, cx: &mut Context<Desktop>) -> Self {
        Self {
            secret: cx.new(|cx| InputState::new(window, cx).masked(true)),
            voice: None,
            loading: None,
            models: Vec::new(),
            channel: None,
        }
    }
}

impl Desktop {
    pub(super) fn deepseek_settings(&self, cx: &Context<Self>) -> Div {
        let s = self.scale();
        let selected = self
            .accounts
            .voice
            .or(self.data.suite_voice.as_deref())
            .unwrap_or("stella");
        let mut voices = self.segmented_track();
        for voice in ["stella", "tide"] {
            voices = voices.child(self.segmented_option(
                voice,
                self.t(&format!("deepseek.{voice}")),
                None,
                voice == selected,
                true,
                cx,
                move |view, _, cx| {
                    view.accounts.voice = Some(voice);
                    cx.notify();
                },
            ));
        }
        self.settings_section()
            .child(self.section_title(self.t("modal.serviceViews.deepseek")))
            .child(
                div()
                    .pb(px(10. * s))
                    .text_size(px(12.5 * s))
                    .text_color(self.colors.ink_3)
                    .child(self.t("deepseek.notice")),
            )
            .child(self.setting_row_2col(
                "DeepSeek API Key",
                None,
                true,
                div()
                    .w_full()
                    .max_w(px(360. * s))
                    .child(self.text_field(&self.accounts.secret).mask_toggle()),
            ))
            .child(self.setting_row_2col(self.t("deepseek.voice"), None, false, voices))
            .child(
                div().pt(px(12. * s)).child(self.ol_button(
                    "save-deepseek",
                    self.t("vocab.editSave"),
                    ButtonVariant::Primary,
                    ButtonSize::Sm,
                    cx,
                    |view, _, cx| {
                        let key = view.accounts.secret.read(cx).value().trim().to_owned();
                        let voice = view.accounts.voice;
                        let backend = view.backend.clone();
                        let sender = view.sender.clone();
                        let id = view.accounts.secret.entity_id();
                        view.perform(cx, async move {
                            let account = credential_key(CONFIG_ACCOUNT, None)?;
                            let mut cfg = match backend.read_credential(account.clone()).await? {
                                Some(raw) => DeepSeekSuiteConfig::parse(raw.expose_secret())?,
                                None => DeepSeekSuiteConfig::default(),
                            };
                            if !key.is_empty() {
                                cfg.api_key = key;
                            }
                            if let Some(voice) = voice {
                                cfg.voice = voice.to_string();
                            }
                            backend
                                .set_credential(
                                    account,
                                    SecretValue::new(serde_json::to_string(&cfg)?),
                                )
                                .await?;
                            let _ = sender.send(crate::Message::SuiteSaved(id)).await;
                            Ok(())
                        });
                    },
                )),
            )
    }

    pub(super) fn suite_saved(
        &mut self,
        id: gpui::EntityId,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        if self.accounts.secret.entity_id() == id {
            if !self.accounts.secret.read(cx).value().is_empty() {
                self.accounts
                    .secret
                    .update(cx, |field, cx| field.set_value("", window, cx));
            }
            self.accounts.voice = None;
        }
    }

    pub(super) fn account_panel(&self, id: &str, status: &SiwcStatus, cx: &Context<Self>) -> Div {
        let mut card = div()
            .flex()
            .flex_col()
            .gap_2()
            .child(self.label(self.t(&format!("siwc.states.{}", status.state))));
        let mut buttons = self.row().flex_wrap();
        for account in &status.accounts {
            let selected = status.account.as_ref().is_some_and(|a| a.id == account.id);
            let account_id = account.id.clone();
            let channel = id.to_owned();
            buttons = buttons.child(self.ol_button(
                gpui::SharedString::from(format!("siwc-{}-{}", channel, account_id)),
                account.label.clone(),
                if selected {
                    ButtonVariant::Blue
                } else {
                    ButtonVariant::Secondary
                },
                ButtonSize::Sm,
                cx,
                move |view, _, cx| {
                    let backend = view.backend.clone();
                    let channel = channel.clone();
                    let account = account_id.clone();
                    view.perform(cx, async move {
                        let service = backend.siwc_for_channel(&channel).await?;
                        backend
                            .invalidate_channel_test(ChannelKind::Llm, channel.clone())
                            .await?;
                        service
                            .select_account(channel, account)
                            .await
                            .map_err(|e| e.into_backend())?;
                        backend.refresh_and_publish_credentials().await?;
                        Ok(())
                    });
                },
            ));
        }
        let actions: &[&str] = match status.state.as_str() {
            "authorizing" => &["cancel"],
            "signed_out" => &["addAccount"],
            "connected" => &["refreshModels", "addAccount", "disconnect"],
            "usage_disabled" => &["enableUsage", "disconnect"],
            "usage_limited" => &["retry", "addAccount", "disconnect"],
            _ => &["reauthorize", "disconnect"],
        };
        for &action in actions {
            let id = id.to_owned();
            let variant = if action == "disconnect" {
                ButtonVariant::DangerGhost
            } else {
                ButtonVariant::Secondary
            };
            buttons = buttons.child(self.ol_button(
                gpui::SharedString::from(format!("account-{id}-{action}")),
                self.t(&format!("siwc.{action}")),
                variant,
                ButtonSize::Sm,
                cx,
                move |view, window, cx| {
                    view.account_action(id.clone(), action, window, cx);
                },
            ));
        }
        card = card.child(buttons);
        if self.accounts.channel.as_deref() == Some(id) {
            let mut models = self.row().flex_wrap();
            for (index, model) in self.accounts.models.iter().enumerate() {
                let id = id.to_owned();
                let slug = model.slug.clone();
                models = models.child(self.ol_button(
                    ("account-model", index),
                    model.display_name.clone(),
                    ButtonVariant::Secondary,
                    ButtonSize::Sm,
                    cx,
                    move |view, _, cx| {
                        let backend = view.backend.clone();
                        let id = id.clone();
                        let slug = slug.clone();
                        view.perform(cx, async move {
                            backend
                                .set_credential(
                                    credential_key("ark.model_id", Some(id.clone()))?,
                                    SecretValue::new(slug),
                                )
                                .await?;
                            backend
                                .invalidate_channel_test(ChannelKind::Llm, id)
                                .await?;
                            Ok(())
                        });
                    },
                ));
            }
            card = card.child(models);
        }
        card
    }

    fn account_action(
        &mut self,
        id: String,
        action: &'static str,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        if self.accounts.loading.is_some() {
            return;
        }
        let backend = self.backend.clone();
        let confirmation = (action == "disconnect").then(|| {
            window.prompt(
                gpui::PromptLevel::Warning,
                &self.t("siwc.disconnect"),
                Some(&self.t("siwc.account")),
                &[
                    gpui::PromptButton::ok(self.t("siwc.disconnect")),
                    gpui::PromptButton::cancel(self.t("common.cancel")),
                ],
                cx,
            )
        });
        self.accounts.loading = Some(id.clone());
        let channel = id.clone();
        let task = tokio::spawn(async move {
            let service = backend.siwc_for_channel(&channel).await?;
            let mut models = None;
            let mut url = None;
            match action {
                "cancel" => service
                    .cancel_sign_in(&channel)
                    .await
                    .map_err(|e| e.into_backend())?,
                "retry" => service
                    .retry_usage(channel.clone())
                    .await
                    .map_err(|e| e.into_backend())?,
                "refreshModels" => {
                    models = Some(
                        service
                            .list_models(&channel)
                            .await
                            .map_err(|e| e.into_backend())?,
                    )
                }
                "disconnect" => {
                    if confirmation.unwrap().await? == 0 {
                        backend
                            .invalidate_channel_test(ChannelKind::Llm, channel.clone())
                            .await?;
                        service
                            .disconnect(&channel)
                            .await
                            .map_err(|e| e.into_backend())?;
                    }
                }
                _ => {
                    backend
                        .invalidate_channel_test(ChannelKind::Llm, channel.clone())
                        .await?;
                    url = Some(
                        backend
                            .begin_siwc_sign_in(
                                channel.clone(),
                                action == "addAccount",
                                action == "enableUsage",
                            )
                            .await?,
                    );
                }
            }
            backend.refresh_and_publish_credentials().await?;
            Ok::<_, anyhow::Error>((models, url))
        });
        cx.spawn(async move |view, cx| {
            let result = task
                .await
                .map_err(anyhow::Error::from)
                .and_then(|result| result);
            let _ = view.update(cx, |view, cx| {
                if view.accounts.loading.as_deref() != Some(&id) || view.page != Page::Services {
                    return;
                }
                view.accounts.loading = None;
                match result {
                    Ok((models, launch)) => {
                        if let Some(launch) = launch {
                            cx.open_url(launch.authorization_url());
                        }
                        view.accounts.channel = Some(id);
                        view.accounts.models = models.unwrap_or_default();
                        view.reload(cx);
                    }
                    Err(error) => {
                        view.notice = Some(error.to_string());
                        cx.notify();
                    }
                }
            });
        })
        .detach();
    }
}
