use super::components::{ButtonSize, ButtonVariant, PillSize, PillTone};
use super::{Desktop, Page};
use crate::app_service;
use gpui::{Context, Div, Entity, Subscription, Window, div, prelude::*, px};
use gpui_component::input::{InputEvent, InputState};
use openless_core::{
    ChannelKind, SecretValue, credential_accounts::credential_key, siwc::SiwcStatus,
};

pub(super) struct Accounts {
    secret: Entity<InputState>,
    loaded_key: Option<String>,
    dirty: bool,
    voice: Option<&'static str>,
    pub(super) loading: Option<String>,
    pub(super) models: Vec<openless_core::siwc::SiwcModel>,
    channel: Option<String>,
    _sub: Subscription,
}

impl Accounts {
    pub fn new(window: &mut Window, cx: &mut Context<Desktop>) -> Self {
        let secret = cx.new(|cx| InputState::new(window, cx).masked(true));
        let sub = cx.subscribe_in(&secret, window, |view, _, event, window, cx| match event {
            InputEvent::Change => {
                view.accounts.dirty = true;
                cx.notify();
            }
            InputEvent::Focus | InputEvent::Blur => cx.notify(),
            InputEvent::PressEnter { .. } => {
                if view.page == Page::Services {
                    view.save_deepseek(window, cx);
                }
            }
            _ => {}
        });
        Self {
            secret,
            loaded_key: None,
            dirty: false,
            voice: None,
            loading: None,
            models: Vec::new(),
            channel: None,
            _sub: sub,
        }
    }
}

impl Desktop {
    pub(super) fn sync_suite_inputs(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let Some(suite) = self.data.suite.as_ref() else {
            return;
        };
        if self.accounts.dirty {
            return;
        }
        if self.accounts.loaded_key.as_deref() == Some(suite.api_key.as_str()) {
            return;
        }
        let key = suite.api_key.clone();
        self.accounts.loaded_key = Some(key.clone());
        self.accounts
            .secret
            .update(cx, |field, cx| field.set_value(key, window, cx));
        self.accounts.dirty = false;
    }

    pub(super) fn save_deepseek(&mut self, _window: &mut Window, cx: &mut Context<Self>) {
        if self.pending {
            return;
        }
        let key = self.accounts.secret.read(cx).value().trim().to_owned();
        let voice = self
            .accounts
            .voice
            .or_else(|| self.data.suite.as_ref().map(|s| s.voice.as_str()))
            .unwrap_or("stella")
            .to_owned();
        let backend = self.backend.clone();
        let sender = self.sender.clone();
        let id = self.accounts.secret.entity_id();
        self.pending_toast = Some(self.t(if key.is_empty() {
            "common.saved"
        } else {
            "common.apiKeySaved"
        }));
        self.perform(cx, async move {
            app_service::save_deepseek_suite(&backend, key, voice).await?;
            let _ = sender.send(crate::Message::SuiteSaved(id)).await;
            Ok(())
        });
    }

    pub(super) fn deepseek_settings(&self, cx: &Context<Self>) -> Div {
        let s = self.scale();
        let c = self.colors;
        let suite_configured = self
            .data
            .suite
            .as_ref()
            .is_some_and(app_service::DeepSeekSuiteSnapshot::configured);
        let selected = self
            .accounts
            .voice
            .or_else(|| self.data.suite.as_ref().map(|st| st.voice.as_str()))
            .unwrap_or("stella");
        let current_key = self.accounts.secret.read(cx).value().to_string();

        let mut voices = self.segmented_track().flex_nowrap();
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

        let status_pill = self.pill(
            self.t(if suite_configured {
                "common.apiKeySaved"
            } else {
                "settings.providers.apiKeyMissing"
            }),
            if suite_configured {
                PillTone::Ok
            } else {
                PillTone::Warn
            },
            PillSize::Sm,
        );

        let key_row = self
            .row()
            .w_full()
            .max_w(px(400. * s))
            .gap(px(6. * s))
            .child(
                div()
                    .flex_1()
                    .min_w_0()
                    .child(
                        self.text_field(&self.accounts.secret)
                            .mask_toggle()
                            .cleanable(true)
                            .mono(),
                    ),
            )
            .when(!current_key.is_empty(), |row| {
                let value = current_key.clone();
                row.child(self.ol_icon_button(
                    "copy-deepseek-key",
                    "copy",
                    self.t("common.copy"),
                    ButtonVariant::Ghost,
                    ButtonSize::Sm,
                    cx,
                    move |view, _, cx| view.copy(value.clone(), cx),
                ))
            });

        self.settings_section()
            .child(
                self.row()
                    .justify_between()
                    .pb(px(10. * s))
                    .mb(px(4. * s))
                    .border_b_1()
                    .border_color(c.line)
                    .child(
                        div()
                            .text_size(px(14.5 * s))
                            .font_weight(gpui::FontWeight::SEMIBOLD)
                            .text_color(c.ink_2)
                            .child(self.t("modal.serviceViews.deepseek")),
                    )
                    .child(status_pill),
            )
            .child(
                div()
                    .pb(px(10. * s))
                    .text_size(px(13. * s))
                    .text_color(c.ink_3)
                    .child(self.t("deepseek.notice")),
            )
            .child(self.setting_row_2col("DeepSeek API Key", None, true, key_row))
            .child(self.setting_row_2col(self.t("deepseek.voice"), None, false, voices))
            .child(
                div().pt(px(12. * s)).child(self.ol_button(
                    "save-deepseek",
                    self.t("vocab.editSave"),
                    ButtonVariant::Primary,
                    ButtonSize::Sm,
                    cx,
                    |view, window, cx| view.save_deepseek(window, cx),
                )),
            )
    }

    pub(super) fn suite_saved(
        &mut self,
        id: gpui::EntityId,
        _window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        if self.accounts.secret.entity_id() == id {
            let saved = self.accounts.secret.read(cx).value().trim().to_owned();
            self.accounts.loaded_key = Some(saved);
            self.accounts.dirty = false;
            self.accounts.voice = None;
        }
    }

    pub(super) fn account_panel(&self, id: &str, status: &SiwcStatus, cx: &Context<Self>) -> Div {
        let active_model = self.data.channel_models.get(id).map(String::as_str);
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
        let has_account = status.account.is_some() || !status.accounts.is_empty();
        let actions: Vec<&str> = match status.state.as_str() {
            "authorizing" => vec!["cancel"],
            "signed_out" => vec!["signIn"],
            "connected" => vec!["refreshModels", "addAccount", "disconnect"],
            "usage_disabled" => vec!["enableUsage", "disconnect"],
            "usage_limited" => vec!["retry", "addAccount", "disconnect"],
            _ if has_account => vec!["reauthorize", "disconnect"],
            _ => vec!["reauthorize"],
        };
        for action in actions {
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
                let is_current = active_model == Some(slug.as_str());
                models = models.child(self.ol_button(
                    ("account-model", index),
                    model.display_name.clone(),
                    if is_current {
                        ButtonVariant::Blue
                    } else {
                        ButtonVariant::Secondary
                    },
                    ButtonSize::Sm,
                    cx,
                    move |view, _, cx| {
                        let backend = view.backend.clone();
                        let id = id.clone();
                        let slug = slug.clone();
                        view.pending_toast = Some(view.t("common.saved"));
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
                        view.show_toast(error.to_string(), true, cx);
                    }
                }
            });
        })
        .detach();
    }
}
