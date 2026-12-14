use super::Desktop;
use super::components::{ButtonSize, ButtonVariant};
use super::theme::RADIUS_CONTROL;
use gpui::{Context, Div, Entity, Window, div, prelude::*, px};
use gpui_component::input::InputState;
use openless_core::{
    ChannelKind, CredentialKey, OpenLessBackend, ProviderKind, ProviderRequest, SecretValue,
    credential_accounts::credential_key,
    provider_rules::{AuthRequirement, ProviderDescriptor, provider_descriptors},
};
use std::time::Instant;

struct Field {
    account: &'static str,
    label: &'static str,
    input: Entity<InputState>,
    secret: bool,
}

pub(super) struct Editor {
    name: Entity<InputState>,
    provider: ProviderDescriptor,
    fields: Vec<Field>,
    presets: Vec<ProviderDescriptor>,
    picking: bool,
    new: bool,
    api_key_mode: bool,
    loading: bool,
    original: std::collections::BTreeMap<String, String>,
}

fn provider_kind(kind: ChannelKind) -> ProviderKind {
    match kind {
        ChannelKind::Asr => ProviderKind::Asr,
        ChannelKind::Llm => ProviderKind::Llm,
    }
}

fn supported(provider: &str) -> bool {
    match provider {
        "apple-speech" => cfg!(target_os = "macos"),
        "foundry-local-whisper" => cfg!(windows),
        "sherpa-onnx-local" => !cfg!(target_os = "macos"),
        "local-qwen3"
        | "local-qwen3-c"
        | "local-qwen3-mlx"
        | "local-whisper"
        | "apple-whisper"
        | "bailian-qwen3-realtime"
        | "bailian-fun-asr-flash" => false,
        name => !name.starts_with("experimental-"),
    }
}

impl Editor {
    pub fn new(
        view: &Desktop,
        kind: ChannelKind,
        id: &str,
        window: &mut Window,
        cx: &mut Context<Desktop>,
    ) -> Self {
        let channel = view
            .data
            .channels
            .iter()
            .find(|(k, c)| *k == kind && c.id == id)
            .map(|(_, c)| c);
        let active =
            channel
                .map(|c| c.provider_type.as_str())
                .unwrap_or(if kind == ChannelKind::Asr {
                    "openai-compatible"
                } else {
                    "custom"
                });
        let omni = view.detail == Some("omni") && !id.is_empty();
        let active = if omni { id } else { active };
        let mut presets = provider_descriptors(if omni {
            ProviderKind::Omni
        } else {
            provider_kind(kind)
        });
        presets
            .retain(|p| p.provider_type.as_str() == active || supported(p.provider_type.as_str()));
        let provider = presets
            .iter()
            .find(|p| p.provider_type.as_str() == active)
            .unwrap_or(&presets[0])
            .clone();
        let name = cx.new(|cx| {
            let mut field = InputState::new(window, cx)
                .placeholder(view.t("settings.channels.namePlaceholder"));
            if let Some(channel) = channel {
                field.set_value(channel.name.clone(), window, cx);
            }
            field
        });
        let mut editor = Self {
            name,
            provider,
            fields: Vec::new(),
            presets,
            picking: id.is_empty(),
            new: id.is_empty(),
            api_key_mode: false,
            loading: !id.is_empty(),
            original: Default::default(),
        };
        editor.configure(window, cx);
        if !id.is_empty() {
            let id = id.to_owned();
            let identity = editor.name.entity_id();
            let mut accounts: Vec<_> = editor
                .fields
                .iter()
                .filter(|field| !field.secret)
                .map(|field| field.account)
                .collect();
            if editor.provider.auth_requirement == AuthRequirement::Volcengine {
                accounts.push("volcengine.auth_mode");
            }
            let backend = view.backend.clone();
            let worker = tokio::spawn(async move {
                let mut values = Vec::new();
                for account in accounts {
                    let key = credential_key(account, Some(id.clone()))?;
                    if let Some(value) = backend.read_credential(key).await? {
                        values.push((account, value.into_exposed()));
                    }
                }
                Ok::<_, openless_core::BackendError>(values)
            });
            cx.spawn_in(window, async move |view, cx| {
                let values = worker.await;
                let _ = view.update_in(cx, |view, window, cx| {
                    let Some(editor) = view
                        .channel
                        .as_mut()
                        .filter(|e| e.name.entity_id() == identity)
                    else {
                        return;
                    };
                    if let Ok(Ok(values)) = values {
                        editor.loading = false;
                        for (account, value) in values {
                            if account == "volcengine.auth_mode" {
                                editor.api_key_mode = value == "api_key";
                            }
                            if let Some(field) = editor.fields.iter().find(|f| f.account == account)
                            {
                                if field.input.read(cx).value().is_empty() {
                                    field.input.update(cx, |state, cx| {
                                        state.set_value(value.clone(), window, cx)
                                    });
                                }
                            }
                            editor.original.insert(account.into(), value);
                        }
                    } else {
                        view.notice = Some(view.t("settings.providers.readFailed"));
                    }
                    cx.notify();
                });
            })
            .detach();
        }
        editor
    }

    fn configure(&mut self, window: &mut Window, cx: &mut Context<Desktop>) {
        self.fields.clear();
        let asr = self.provider.kind == ProviderKind::Asr;
        let omni = self.provider.kind == ProviderKind::Omni;
        let mut field = |account, label, secret, default: Option<String>| {
            let input = cx.new(|cx| {
                let mut input = InputState::new(window, cx).masked(secret);
                if let Some(value) = default {
                    if self.new {
                        input.set_value(value, window, cx);
                    } else {
                        input = input.placeholder(value);
                    }
                }
                input
            });
            self.fields.push(Field {
                account,
                label,
                input,
                secret,
            });
        };
        match self.provider.auth_requirement {
            AuthRequirement::None | AuthRequirement::Siwc | AuthRequirement::OAuth => {}
            AuthRequirement::Volcengine => {
                field("volcengine.app_key", "volcengineAppKeyLabel", false, None);
                field(
                    "volcengine.access_key",
                    "volcengineAccessKeyLabel",
                    true,
                    None,
                );
                field("volcengine.api_key", "volcengineApiKeyLabel", true, None);
                field(
                    "volcengine.resource_id",
                    "volcengineResourceIdLabel",
                    false,
                    None,
                );
            }
            AuthRequirement::TencentCloud => {
                field(
                    "tencent_cloud.app_id",
                    "tencentCloudAppIdLabel",
                    false,
                    None,
                );
                field(
                    "tencent_cloud.secret_id",
                    "tencentCloudSecretIdLabel",
                    true,
                    None,
                );
                field(
                    "tencent_cloud.secret_key",
                    "tencentCloudSecretKeyLabel",
                    true,
                    None,
                );
            }
            AuthRequirement::Xfyun => {
                field("xfyun.app_id", "xfyunAppIdLabel", false, None);
                field("xfyun.api_key", "xfyunApiKeyLabel", true, None);
            }
            _ => {
                field(
                    if omni {
                        "omni.api_key"
                    } else if asr {
                        "asr.api_key"
                    } else {
                        "ark.api_key"
                    },
                    "apiKeyLabel",
                    true,
                    None,
                );
                field(
                    if omni {
                        "omni.endpoint"
                    } else if asr {
                        "asr.endpoint"
                    } else {
                        "ark.endpoint"
                    },
                    "baseUrlLabel",
                    false,
                    self.provider.default_endpoint.clone(),
                );
                field(
                    if omni {
                        "omni.model"
                    } else if asr {
                        "asr.model"
                    } else {
                        "ark.model_id"
                    },
                    "modelLabel",
                    false,
                    self.provider.default_model.clone(),
                );
                if self.provider.provider_type.as_str() == "bailian" {
                    field("asr.vocabulary_id", "bailianVocabularyIdLabel", false, None);
                }
                if !asr {
                    field(
                        if omni {
                            "omni.temperature"
                        } else {
                            "ark.temperature"
                        },
                        "temperatureLabel",
                        false,
                        None,
                    );
                    field(
                        if omni {
                            "omni.extra_headers"
                        } else {
                            "ark.extra_headers"
                        },
                        "extraHeadersLabel",
                        true,
                        None,
                    );
                }
            }
        }
    }

    fn visible(&self, field: &Field) -> bool {
        match field.account {
            "volcengine.app_key" | "volcengine.access_key" => !self.api_key_mode,
            "volcengine.api_key" => self.api_key_mode,
            _ => true,
        }
    }

    pub fn render(&self, panel: Div, view: &Desktop, cx: &Context<Desktop>) -> Div {
        let s = view.scale();
        let c = view.colors;
        if self.loading {
            return panel.child(view.label(view.t("common.loading")));
        }
        let current = view.t(&format!(
            "settings.providers.presets.{}",
            self.provider.label_key
        ));
        let mut content = div()
            .id("channel-fields")
            .max_h(px(390. * s))
            .overflow_y_scroll()
            .flex()
            .flex_col()
            .gap(px(10. * s));
        if self.new {
            content = content.child(
                div()
                    .id("select-provider")
                    .tab_index(0)
                    .w_full()
                    .h(px(36. * s))
                    .px(px(12. * s))
                    .rounded(px(RADIUS_CONTROL * s))
                    .bg(c.field_bg)
                    .cursor_pointer()
                    .flex()
                    .items_center()
                    .justify_between()
                    .text_size(px(13. * s))
                    .text_color(c.ink)
                    .hover(move |st| st.bg(c.choice_active_bg))
                    .child(current)
                    .child(crate::assets::icon("chevDown").size(px(12. * s)).text_color(c.ink_3))
                    .on_click(cx.listener(|view, _, _, cx| {
                        if let Some(editor) = view.channel.as_mut() {
                            editor.picking = !editor.picking;
                            cx.notify();
                        }
                    })),
            );
        } else {
            content = content.child(view.label(current));
        }
        if self.picking {
            let mut list = div().flex().flex_col().gap(px(4. * s));
            for (i, preset) in self.presets.iter().enumerate() {
                let label = view.t(&format!("settings.providers.presets.{}", preset.label_key));
                list = list.child(
                    view.ol_button(
                        ("preset", i),
                        label,
                        ButtonVariant::Ghost,
                        ButtonSize::Sm,
                        cx,
                        move |view, window, cx| {
                            if let Some(editor) = view.channel.as_mut() {
                                editor.provider = editor.presets[i].clone();
                                editor.picking = false;
                                editor.configure(window, cx);
                                editor.name.update(cx, |input, cx| input.focus(window, cx));
                                cx.notify();
                            }
                        },
                    )
                    .w_full()
                    .justify_start(),
                );
            }
            return panel.child(content.child(list));
        }
        if self.provider.kind != ProviderKind::Omni {
            content = content
                .child(view.label(view.t("settings.channels.nameLabel")))
                .child(view.text_field(&self.name));
        }
        if self.provider.auth_requirement == AuthRequirement::Volcengine {
            let mut modes = view.segmented_track();
            for (key, mode) in [
                ("volcengineAuthModeAppIdToken", false),
                ("volcengineAuthModeApiKey", true),
            ] {
                modes = modes.child(view.segmented_option(
                    key,
                    view.t(&format!("settings.providers.{key}")),
                    None,
                    self.api_key_mode == mode,
                    true,
                    cx,
                    move |view, _, cx| {
                        if let Some(editor) = view.channel.as_mut() {
                            editor.api_key_mode = mode;
                            cx.notify();
                        }
                    },
                ));
            }
            content = content.child(modes);
        }
        if self.fields.is_empty() {
            content = content.child(view.label(view.t(
                if self.provider.auth_requirement == AuthRequirement::None {
                    "settings.providers.localEngineNoCredentials"
                } else if self.provider.auth_requirement == AuthRequirement::Siwc {
                    "siwc.description"
                } else {
                    "settings.providers.codexOAuthNotice"
                },
            )));
        }
        for field in self.fields.iter().filter(|f| self.visible(f)) {
            let tf = if field.secret {
                view.text_field(&field.input).mask_toggle()
            } else {
                view.text_field(&field.input)
            };
            content = content
                .child(view.label(view.t(&format!("settings.providers.{}", field.label))))
                .child(tf);
            if field.label == "modelLabel" && !self.provider.static_models.is_empty() {
                let mut models = view.row().flex_wrap().gap(px(6. * s));
                for (index, model) in self.provider.static_models.iter().enumerate() {
                    let model = model.clone();
                    let state = field.input.clone();
                    models = models.child(view.ol_button(
                        ("model-choice", index),
                        model.clone(),
                        ButtonVariant::Secondary,
                        ButtonSize::Sm,
                        cx,
                        move |_, window, cx| {
                            state.update(cx, |field, cx| field.set_value(model.clone(), window, cx))
                        },
                    ));
                }
                content = content.child(models);
            }
        }
        panel.child(content)
    }
}

impl Desktop {
    pub(super) fn save_channel(
        &mut self,
        kind: ChannelKind,
        id: String,
        _token: String,
        cx: &mut Context<Self>,
    ) {
        let Some(editor) = self.channel.as_ref() else {
            return;
        };
        if editor.loading {
            return;
        }
        if editor.picking {
            self.notice = Some(self.t("settings.channels.providerLabel"));
            cx.notify();
            return;
        }
        let mut name = editor.name.read(cx).value().trim().to_owned();
        if name.is_empty() {
            name = self.t(&format!(
                "settings.providers.presets.{}",
                editor.provider.label_key
            ));
        }
        let provider = editor.provider.provider_type.as_str().to_owned();
        let omni = editor.provider.kind == ProviderKind::Omni;
        if omni {
            name.clear();
        }
        let mut values: Vec<_> = editor
            .fields
            .iter()
            .filter(|field| editor.visible(field))
            .filter_map(|field| {
                let value = field.input.read(cx).value().trim().to_owned();
                let previous = editor.original.get(field.account);
                if previous == Some(&value)
                    || (value.is_empty() && (field.secret || previous.is_none()))
                {
                    return None;
                }
                Some((field.account, (!value.is_empty()).then_some(value)))
            })
            .collect();
        if editor.provider.auth_requirement == AuthRequirement::Volcengine {
            values.push((
                "volcengine.auth_mode",
                Some(
                    if editor.api_key_mode {
                        "api_key"
                    } else {
                        "app_id_token"
                    }
                    .into(),
                ),
            ));
        }
        let backend = self.backend.clone();
        self.perform(cx, async move {
            let new = id.is_empty();
            let id = if new {
                backend.create_channel(kind, provider, name.clone()).await?
            } else {
                id
            };
            let result = async {
                let mut edits = Vec::new();
                for (account, value) in values {
                    if let Some(headers) = value
                        .as_deref()
                        .filter(|_| account.ends_with(".extra_headers"))
                    {
                        openless_core::provider_rules::parse_extra_headers(headers)?;
                    }
                    edits.push((
                        credential_key(account, Some(id.clone()))?,
                        value.map(SecretValue::new),
                    ));
                }
                if !omni && !edits.is_empty() {
                    backend.invalidate_channel_test(kind, id.clone()).await?;
                }
                update(&backend, kind, &id, &name, edits).await
            }
            .await;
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
    edits: Vec<(CredentialKey, Option<SecretValue>)>,
) -> anyhow::Result<()> {
    let mut original = Vec::new();
    for (key, _) in &edits {
        original.push((key.clone(), backend.read_credential(key.clone()).await?));
    }
    let mut applied = 0;
    let result: anyhow::Result<()> = async {
        for (key, value) in edits {
            applied += 1;
            if let Some(value) = value {
                backend.set_credential(key, value).await?;
            } else {
                backend.remove_credential(key).await?;
            }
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
