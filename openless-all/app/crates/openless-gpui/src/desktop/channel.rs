use gpui::{Context, Div, Entity, Window, prelude::*};
use gpui_component::input::{Input, InputState};
use openless_core::{
    ChannelKind, CredentialKey, OpenLessBackend, ProviderKind, ProviderRequest, SecretValue,
    credential_accounts::credential_key,
};
use std::time::Instant;

use super::Desktop;

pub(super) struct Editor {
    name: Entity<InputState>,
    endpoint: Entity<InputState>,
    model: Entity<InputState>,
}

impl Editor {
    pub fn new(view: &Desktop, id: &str, window: &mut Window, cx: &mut Context<Desktop>) -> Self {
        let name = view
            .data
            .channels
            .iter()
            .find(|(_, channel)| channel.id == id)
            .map(|(_, channel)| channel.name.as_str())
            .unwrap_or_default();
        let mut field = |value: &str, placeholder: &str| {
            cx.new(|cx| {
                let mut input = InputState::new(window, cx).placeholder(placeholder.to_owned());
                input.set_value(value.to_owned(), window, cx);
                input
            })
        };
        Self {
            name: field(name, &view.t("settings.channels.nameLabel")),
            endpoint: field("", "Base URL"),
            model: field("", "Model ID"),
        }
    }

    pub fn render(&self, panel: Div, view: &Desktop) -> Div {
        panel
            .child(Input::new(&self.name))
            .child(Input::new(&self.endpoint))
            .child(Input::new(&self.model))
            .child(view.label("API Key"))
            .child(Input::new(view.dialog_field.as_ref().unwrap()))
    }
}

impl Desktop {
    pub(super) fn save_channel(
        &mut self,
        kind: ChannelKind,
        id: String,
        token: String,
        cx: &mut Context<Self>,
    ) {
        let Some(editor) = self.channel.as_ref() else {
            return;
        };
        let name = editor.name.read(cx).value().trim().to_owned();
        let endpoint = editor.endpoint.read(cx).value().trim().to_owned();
        let model = editor.model.read(cx).value().trim().to_owned();
        let backend = self.backend.clone();
        self.perform(cx, async move {
            let (provider, accounts) = match kind {
                ChannelKind::Asr => (
                    "openai-compatible",
                    ["asr.endpoint", "asr.model", "asr.api_key"],
                ),
                ChannelKind::Llm => ("custom", ["ark.endpoint", "ark.model_id", "ark.api_key"]),
            };
            let new = id.is_empty();
            let id = if new {
                let label = if name.is_empty() {
                    "OpenAI Compatible".into()
                } else {
                    name.clone()
                };
                backend
                    .create_channel(kind, provider.to_owned(), label)
                    .await?
            } else {
                id
            };
            let values = [endpoint, model, token];
            let mut edits = Vec::new();
            for (account, value) in accounts.into_iter().zip(values) {
                if !value.trim().is_empty() {
                    edits.push((
                        credential_key(account, Some(id.clone()))?,
                        SecretValue::new(value),
                    ));
                }
            }
            let result = update(&backend, kind, &id, &name, edits).await;
            if new && result.is_err() {
                backend.delete_channel(kind, id).await?;
            }
            result
        });
    }

    pub(super) fn validate_channel(
        &mut self,
        kind: ChannelKind,
        id: String,
        cx: &mut Context<Self>,
    ) {
        let backend = self.backend.clone();
        self.perform(cx, async move {
            let started = Instant::now();
            let result = backend
                .services()
                .provider
                .validate(ProviderRequest {
                    kind: match kind {
                        ChannelKind::Asr => ProviderKind::Asr,
                        ChannelKind::Llm => ProviderKind::Llm,
                    },
                    thinking_enabled: false,
                    channel_id: Some(id.clone()),
                })
                .await;
            let latency = started.elapsed().as_millis().min(u32::MAX as u128) as u32;
            backend
                .record_channel_test(
                    kind,
                    id,
                    result.is_ok_and(|check| check.ok),
                    Some(latency),
                    None,
                )
                .await?;
            Ok(())
        });
    }
}

async fn update(
    backend: &OpenLessBackend,
    kind: ChannelKind,
    id: &str,
    name: &str,
    edits: Vec<(CredentialKey, SecretValue)>,
) -> anyhow::Result<()> {
    let mut original = Vec::new();
    for (key, _) in &edits {
        original.push((key.clone(), backend.read_credential(key.clone()).await?));
    }
    let mut applied = 0;
    let result: anyhow::Result<()> = async {
        for (key, value) in edits {
            backend.set_credential(key, value).await?;
            applied += 1;
        }
        if !name.is_empty() {
            backend
                .rename_channel(kind, id.to_owned(), name.to_owned())
                .await?;
        }
        Ok(())
    }
    .await;
    if result.is_err() {
        for (key, value) in original.into_iter().take(applied).rev() {
            match value {
                Some(previous) => {
                    backend.set_credential(key, previous).await?;
                }
                None => {
                    backend.remove_credential(key).await?;
                }
            }
        }
    }
    result
}
