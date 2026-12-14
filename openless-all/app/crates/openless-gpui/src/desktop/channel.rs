use super::Desktop;
use super::components::{ButtonSize, ButtonVariant, PillSize, PillTone, SelectOption};
use super::theme::RADIUS_CONTROL;
use crate::app_service::{
    self, ASR_ADVANCED_CONFIG_ACCOUNT, BAILIAN_PROTOCOLS, ChannelSaveRequest,
    VOLCENGINE_DEFAULT_RESOURCE_ID, ValidationOutcome,
};
use gpui::{Context, Corner, Div, Entity, FontWeight, Subscription, Window, div, prelude::*, px};
use gpui_component::input::{InputEvent, InputState};
use openless_core::{
    ChannelKind, ProviderKind,
    llm_protocol::{self, LlmProtocolConfig, LlmRequestFormat, LlmServiceTier, MessagesThinking},
    omni::realtime_options::{RealtimeAuthMode, RealtimeOptions, RealtimeReasoningEffort},
    provider_rules::{self, AdvancedAsrConfig, AuthRequirement, ProviderDescriptor, provider_descriptors},
};
use std::collections::BTreeMap;

struct Field {
    account: &'static str,
    label: &'static str,
    input: Entity<InputState>,
    secret: bool,
    default_value: Option<String>,
    mono: bool,
}

#[derive(Clone, Debug)]
enum InlineStatus {
    Idle,
    Loading(String),
    Ok(String),
    Error(String),
}

pub(super) struct Editor {
    kind: ProviderKind,
    channel_id: String,
    name: Entity<InputState>,
    provider: ProviderDescriptor,
    original_provider_type: String,
    fields: Vec<Field>,
    presets: Vec<ProviderDescriptor>,
    new: bool,
    loading: bool,
    failed_accounts: Vec<&'static str>,
    original: BTreeMap<String, String>,
    // Volcengine ASR state
    volcengine_service: String,
    volcengine_auth_mode: String,
    // LLM Protocol state
    llm_protocol: LlmProtocolConfig,
    max_tokens_input: Entity<InputState>,
    thinking_budget_input: Entity<InputState>,
    // Bailian / ASR advanced state
    bailian_protocol: String,
    asr_advanced: AdvancedAsrConfig,
    raw_asr_advanced: Option<String>,
    chunk_ms_input: Entity<InputState>,
    // Realtime Omni state
    realtime_options: RealtimeOptions,
    // Inline model fetch & validation state
    fetched_models: Vec<String>,
    tool_status: InlineStatus,
    _subs: Vec<Subscription>,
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

fn is_custom_llm(provider: &str) -> bool {
    matches!(provider, "custom" | "custom_responses" | "custom_messages")
}

fn bailian_supports_vocabulary(protocol: &str, model: &str) -> bool {
    if protocol == "dashscope-realtime" {
        return true;
    }
    if protocol != "auto" {
        return false;
    }
    let m = model.trim();
    m.is_empty()
        || m == "qwen-audio-3.0-asr-flash-streaming"
        || m.starts_with("fun-asr-realtime")
        || m.starts_with("paraformer-realtime")
        || m.starts_with("sensevoice-realtime")
}

impl Editor {
    pub fn new(
        view: &Desktop,
        kind: ProviderKind,
        id: &str,
        window: &mut Window,
        cx: &mut Context<Desktop>,
    ) -> Self {
        let omni = kind == ProviderKind::Omni;
        let channel = if omni {
            None
        } else {
            let ck = if kind == ProviderKind::Llm {
                ChannelKind::Llm
            } else {
                ChannelKind::Asr
            };
            view.data
                .channels
                .iter()
                .find(|(k, c)| *k == ck && c.id == id)
                .map(|(_, c)| c)
        };
        let active = if omni {
            id
        } else {
            channel
                .map(|c| c.provider_type.as_str())
                .unwrap_or(if kind == ProviderKind::Asr {
                    "openai-compatible"
                } else {
                    "custom"
                })
        };
        let mut presets = provider_descriptors(kind);
        presets
            .retain(|p| p.provider_type.as_str() == active || supported(p.provider_type.as_str()));
        let provider = presets
            .iter()
            .find(|p| p.provider_type.as_str() == active)
            .unwrap_or(&presets[0])
            .clone();
        let original_provider_type = provider.provider_type.as_str().to_owned();

        let name = cx.new(|cx| {
            let mut field = InputState::new(window, cx)
                .placeholder(view.t("settings.channels.namePlaceholder"));
            if let Some(channel) = channel {
                field.set_value(channel.name.clone(), window, cx);
            }
            field
        });
        let max_tokens_input = cx.new(|cx| {
            let mut input = InputState::new(window, cx).placeholder("8192");
            input.set_value("8192", window, cx);
            input
        });
        let thinking_budget_input = cx.new(|cx| {
            let mut input = InputState::new(window, cx).placeholder("1024");
            input.set_value("1024", window, cx);
            input
        });
        let chunk_ms_input = cx.new(|cx| InputState::new(window, cx).placeholder("0"));

        let mut llm_protocol = LlmProtocolConfig::default();
        llm_protocol.format = LlmRequestFormat::default_for(provider.provider_type.as_str());

        let mut editor = Self {
            kind,
            channel_id: id.to_owned(),
            name,
            provider,
            original_provider_type,
            fields: Vec::new(),
            presets,
            new: !omni && id.is_empty(),
            loading: !id.is_empty(),
            failed_accounts: Vec::new(),
            original: BTreeMap::new(),
            volcengine_service: "standard".into(),
            volcengine_auth_mode: "app_id_token".into(),
            llm_protocol,
            max_tokens_input,
            thinking_budget_input,
            bailian_protocol: "auto".into(),
            asr_advanced: AdvancedAsrConfig::default(),
            raw_asr_advanced: None,
            chunk_ms_input,
            realtime_options: RealtimeOptions::default(),
            fetched_models: Vec::new(),
            tool_status: InlineStatus::Idle,
            _subs: Vec::new(),
        };
        editor.configure(window, cx);
        editor.focus_primary(window, cx);
        if !id.is_empty() {
            editor.start_load(view, window, cx);
        }
        editor
    }

    pub fn focus_primary(&self, window: &mut Window, cx: &mut Context<Desktop>) {
        if self.kind == ProviderKind::Omni {
            if let Some(first) = self.fields.iter().find(|f| self.visible(f)) {
                first.input.update(cx, |state, cx| state.focus(window, cx));
            }
        } else {
            self.name.update(cx, |state, cx| state.focus(window, cx));
        }
    }

    fn subscribe_input(&mut self, entity: &Entity<InputState>, window: &mut Window, cx: &mut Context<Desktop>) {
        let sub = cx.subscribe_in(entity, window, |view, _, event, window, cx| match event {
            InputEvent::Focus | InputEvent::Blur | InputEvent::Change => cx.notify(),
            InputEvent::PressEnter { .. } => {
                if view.dialog.is_some() {
                    view.confirm(window, cx);
                }
            }
        });
        self._subs.push(sub);
    }

    fn start_load(&mut self, view: &Desktop, window: &mut Window, cx: &mut Context<Desktop>) {
        self.loading = true;
        self.failed_accounts.clear();
        let id = self.channel_id.clone();
        let identity = self.name.entity_id();
        let descriptor = self.provider.clone();
        // Load ALL accounts including secret fields (API keys, tokens, extra headers).
        let accounts: Vec<&'static str> = self.fields.iter().map(|f| f.account).collect();
        let backend = view.backend.clone();
        let worker = tokio::spawn(async move {
            app_service::load_channel_credentials(&backend, &descriptor, &id, &accounts).await
        });
        cx.spawn_in(window, async move |view, cx| {
            let result = worker.await;
            let _ = view.update_in(cx, |view, window, cx| {
                let read_failed_msg = view.t("settings.providers.readFailed");
                let mut had_read_error = false;
                let Some(editor) = view
                    .channel
                    .as_mut()
                    .filter(|e| e.name.entity_id() == identity)
                else {
                    return;
                };
                editor.loading = false;
                match result {
                    Ok(snap) => {
                        editor.failed_accounts = snap.failed_accounts;
                        editor.volcengine_service = snap.volcengine_service.clone();
                        editor.volcengine_auth_mode = snap.volcengine_auth_mode.clone();
                        editor.llm_protocol = snap.llm_protocol.clone();
                        editor.bailian_protocol = snap.bailian_protocol;
                        editor.asr_advanced = snap.asr_advanced;
                        editor.raw_asr_advanced = snap.raw_asr_advanced;
                        editor.realtime_options = snap.realtime_options.clone();
                        editor
                            .original
                            .insert("volcengine.service".into(), snap.volcengine_service);
                        editor
                            .original
                            .insert("volcengine.auth_mode".into(), snap.volcengine_auth_mode);
                        editor.original.insert(
                            llm_protocol::REQUEST_FORMAT_ACCOUNT.into(),
                            app_service::format_request_format(snap.llm_protocol.format).into(),
                        );
                        editor.original.insert(
                            llm_protocol::SERVICE_TIER_ACCOUNT.into(),
                            app_service::format_service_tier(snap.llm_protocol.service_tier).into(),
                        );
                        editor.original.insert(
                            llm_protocol::MESSAGES_THINKING_ACCOUNT.into(),
                            app_service::format_messages_thinking(
                                snap.llm_protocol.messages_thinking,
                            )
                            .into(),
                        );
                        editor.original.insert(
                            llm_protocol::MAX_TOKENS_ACCOUNT.into(),
                            snap.llm_protocol.max_tokens.to_string(),
                        );
                        editor.original.insert(
                            llm_protocol::THINKING_BUDGET_ACCOUNT.into(),
                            snap.llm_protocol.thinking_budget.to_string(),
                        );
                        if let Ok(rt_json) = serde_json::to_string(&snap.realtime_options) {
                            editor.original.insert(
                                openless_core::credentials::OMNI_REALTIME_OPTIONS_ACCOUNT.into(),
                                rt_json,
                            );
                        }
                        editor.max_tokens_input.update(cx, |state, cx| {
                            state.set_value(snap.llm_protocol.max_tokens.to_string(), window, cx);
                        });
                        editor.thinking_budget_input.update(cx, |state, cx| {
                            state.set_value(
                                snap.llm_protocol.thinking_budget.to_string(),
                                window,
                                cx,
                            );
                        });
                        editor.chunk_ms_input.update(cx, |state, cx| {
                            let val = snap
                                .asr_advanced
                                .chunk_duration_ms
                                .map(|n| n.to_string())
                                .unwrap_or_default();
                            state.set_value(val, window, cx);
                        });
                        for (account, value) in snap.values {
                            if let Some(field) = editor.fields.iter().find(|f| f.account == account)
                            {
                                if field.input.read(cx).value().is_empty() {
                                    field.input.update(cx, |state, cx| {
                                        state.set_value(value.clone(), window, cx)
                                    });
                                }
                            }
                            editor.original.insert(account, value);
                        }
                        if !editor.failed_accounts.is_empty() {
                            had_read_error = true;
                        }
                        editor.focus_primary(window, cx);
                    }
                    Err(_) => {
                        had_read_error = true;
                    }
                }
                if had_read_error {
                    view.notice = Some(read_failed_msg);
                    view.notice_error = true;
                }
                cx.notify();
            });
        })
        .detach();
    }

    fn configure(&mut self, window: &mut Window, cx: &mut Context<Desktop>) {
        self.fields.clear();
        self._subs.clear();
        self.fetched_models.clear();
        self.tool_status = InlineStatus::Idle;
        let name_entity = self.name.clone();
        let max_tok = self.max_tokens_input.clone();
        let think_bud = self.thinking_budget_input.clone();
        let chunk_ms = self.chunk_ms_input.clone();
        self.subscribe_input(&name_entity, window, cx);
        self.subscribe_input(&max_tok, window, cx);
        self.subscribe_input(&think_bud, window, cx);
        self.subscribe_input(&chunk_ms, window, cx);

        let asr = self.provider.kind == ProviderKind::Asr;
        let omni = self.provider.kind == ProviderKind::Omni;
        let ptype = self.provider.provider_type.as_str().to_owned();
        let is_new = self.new;
        let existing_values = self.original.clone();

        let use_defaults =
            is_new || self.provider.provider_type.as_str() != self.original_provider_type;
        let mut add_field =
            |editor: &mut Self,
             account: &'static str,
             label: &'static str,
             secret: bool,
             default: Option<String>,
             placeholder_override: Option<String>,
             mono: bool| {
                let placeholder = placeholder_override
                    .or_else(|| default.clone())
                    .unwrap_or_default();
                let prefill = existing_values.get(account).cloned().or_else(|| {
                    if use_defaults {
                        default.clone()
                    } else {
                        None
                    }
                });
                let input = cx.new(|cx| {
                    let mut input = InputState::new(window, cx).masked(secret);
                    if !placeholder.is_empty() {
                        input = input.placeholder(placeholder);
                    }
                    if let Some(value) = prefill {
                        input.set_value(value, window, cx);
                    }
                    input
                });
                editor.subscribe_input(&input, window, cx);
                editor.fields.push(Field {
                    account,
                    label,
                    input,
                    secret,
                    default_value: default,
                    mono,
                });
            };

        match self.provider.auth_requirement {
            AuthRequirement::None | AuthRequirement::Siwc => {}
            AuthRequirement::OAuth => {
                // Codex OAuth still requires model selection.
                add_field(
                    self,
                    "ark.model_id",
                    "modelLabel",
                    false,
                    self.provider.default_model.clone(),
                    None,
                    true,
                );
            }
            AuthRequirement::Volcengine => {
                add_field(self, "volcengine.app_key", "volcengineAppKeyLabel", false, None, None, true);
                add_field(
                    self,
                    "volcengine.access_key",
                    "volcengineAccessKeyLabel",
                    true,
                    None,
                    None,
                    true,
                );
                add_field(self, "volcengine.api_key", "volcengineApiKeyLabel", true, None, None, true);
                add_field(
                    self,
                    "volcengine.resource_id",
                    "volcengineResourceIdLabel",
                    false,
                    Some(VOLCENGINE_DEFAULT_RESOURCE_ID.into()),
                    Some(VOLCENGINE_DEFAULT_RESOURCE_ID.into()),
                    true,
                );
            }
            AuthRequirement::TencentCloud => {
                add_field(
                    self,
                    "tencent_cloud.app_id",
                    "tencentCloudAppIdLabel",
                    false,
                    None,
                    None,
                    true,
                );
                add_field(
                    self,
                    "tencent_cloud.secret_id",
                    "tencentCloudSecretIdLabel",
                    true,
                    None,
                    None,
                    true,
                );
                add_field(
                    self,
                    "tencent_cloud.secret_key",
                    "tencentCloudSecretKeyLabel",
                    true,
                    None,
                    None,
                    true,
                );
                add_field(
                    self,
                    "asr.model",
                    "modelLabel",
                    false,
                    self.provider
                        .default_model
                        .clone()
                        .or_else(|| Some("Hy-ASR-3.0-preview".into())),
                    None,
                    true,
                );
            }
            AuthRequirement::Xfyun => {
                add_field(self, "xfyun.app_id", "xfyunAppIdLabel", false, None, None, true);
                add_field(self, "xfyun.api_key", "xfyunApiKeyLabel", true, None, None, true);
            }
            _ => {
                let api_key_label = if self.provider.auth_requirement
                    == AuthRequirement::EndpointModelOptionalApiKey
                {
                    "apiKeyOptionalLabel"
                } else {
                    "apiKeyLabel"
                };
                add_field(
                    self,
                    if omni {
                        "omni.api_key"
                    } else if asr {
                        "asr.api_key"
                    } else {
                        "ark.api_key"
                    },
                    api_key_label,
                    true,
                    None,
                    None,
                    true,
                );
                add_field(
                    self,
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
                    Some(
                        self.provider
                            .default_endpoint
                            .clone()
                            .unwrap_or_else(|| "https://your-endpoint/v1".into()),
                    ),
                    true,
                );
                add_field(
                    self,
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
                    Some(
                        self.provider
                            .default_model
                            .clone()
                            .unwrap_or_else(|| "model-name".into()),
                    ),
                    true,
                );
                if ptype == "bailian" {
                    add_field(
                        self,
                        "asr.vocabulary_id",
                        "bailianVocabularyIdLabel",
                        false,
                        None,
                        Some("vocab-...".into()),
                        true,
                    );
                }
                let show_temperature = (!asr && !omni && is_custom_llm(&ptype))
                    || (omni && ptype == "custom");
                let show_extra_headers = (!asr && !omni && is_custom_llm(&ptype))
                    || (omni
                        && (ptype == "custom" || provider_rules::is_realtime_omni_provider(&ptype)));
                if show_temperature {
                    add_field(
                        self,
                        if omni {
                            "omni.temperature"
                        } else {
                            "ark.temperature"
                        },
                        "temperatureLabel",
                        false,
                        None,
                        Some("0.3".into()),
                        true,
                    );
                }
                if show_extra_headers {
                    add_field(
                        self,
                        if omni {
                            "omni.extra_headers"
                        } else {
                            "ark.extra_headers"
                        },
                        "extraHeadersLabel",
                        true,
                        None,
                        Some("{\"X-Custom\":\"...\"}".into()),
                        true,
                    );
                }
            }
        }
    }

    fn visible(&self, field: &Field) -> bool {
        let agent_plan = self.volcengine_service == "agent_plan";
        let api_key_mode = agent_plan || self.volcengine_auth_mode == "api_key";
        match field.account {
            "volcengine.app_key" | "volcengine.access_key" => !api_key_mode,
            "volcengine.api_key" => api_key_mode,
            _ => true,
        }
    }

    fn model_field_entity(&self) -> Option<Entity<InputState>> {
        self.fields
            .iter()
            .find(|f| matches!(f.account, "asr.model" | "ark.model_id" | "omni.model"))
            .map(|f| f.input.clone())
    }

    fn endpoint_field_entity(&self) -> Option<Entity<InputState>> {
        self.fields
            .iter()
            .find(|f| matches!(f.account, "asr.endpoint" | "ark.endpoint" | "omni.endpoint"))
            .map(|f| f.input.clone())
    }

    pub fn render(&self, panel: Div, view: &Desktop, cx: &Context<Desktop>) -> Div {
        let s = view.scale();
        let c = view.colors;
        if self.loading {
            return panel.child(
                div()
                    .py(px(24. * s))
                    .flex()
                    .items_center()
                    .justify_center()
                    .child(view.label(view.t("common.loading"))),
            );
        }

        let current_label = view.t(&format!(
            "settings.providers.presets.{}",
            self.provider.label_key
        ));
        let ptype = self.provider.provider_type.as_str();
        let mut content = div().w_full().min_w_0().flex().flex_col().gap(px(12. * s));

        if !self.failed_accounts.is_empty() {
            content = content.child(
                div()
                    .w_full()
                    .px(px(12. * s))
                    .py(px(8. * s))
                    .rounded(px(RADIUS_CONTROL * s))
                    .bg(c.warn_soft)
                    .border_1()
                    .border_color(c.warn.opacity(0.35))
                    .flex()
                    .items_center()
                    .justify_between()
                    .gap(px(8. * s))
                    .child(
                        div()
                            .flex_1()
                            .min_w_0()
                            .text_size(px(12.5 * s))
                            .text_color(c.warn)
                            .child(view.t("settings.providers.readFailed")),
                    )
                    .child(view.ol_button(
                        "channel-retry-load",
                        view.t("common.retry"),
                        ButtonVariant::Secondary,
                        ButtonSize::Sm,
                        cx,
                        |view, window, cx| {
                            if let Some(mut editor) = view.channel.take() {
                                editor.start_load(view, window, cx);
                                view.channel = Some(editor);
                                cx.notify();
                            }
                        },
                    )),
            );
        }

        // Provider selector (available for both creating and changing provider on ASR/LLM channels).
        if self.kind != ProviderKind::Omni {
            let preset_options: Vec<SelectOption> = self
                .presets
                .iter()
                .map(|p| {
                    SelectOption::new(
                        p.provider_type.as_str().to_owned(),
                        view.t(&format!("settings.providers.presets.{}", p.label_key)),
                    )
                })
                .collect();
            content = content
                .child(view.label(view.t("settings.channels.providerLabel")))
                .child(view.ol_select(
                    "channel-provider-select",
                    current_label.clone(),
                    ptype.to_owned(),
                    preset_options,
                    Corner::TopLeft,
                    Some(c.field_bg),
                    320.0,
                    cx,
                    |view, next_type, window, cx| {
                        let Some(editor) = view.channel.as_mut() else {
                            return;
                        };
                        if editor.provider.provider_type.as_str() == next_type {
                            return;
                        }
                        if let Some(next) = editor
                            .presets
                            .iter()
                            .find(|p| p.provider_type.as_str() == next_type)
                            .cloned()
                        {
                            editor.provider = next;
                            // Reset stale provider-specific endpoint/model values so the newly
                            // chosen provider's defaults populate cleanly (`ChannelEditor.tsx`).
                            for key in [
                                "ark.endpoint",
                                "ark.model_id",
                                "asr.endpoint",
                                "asr.model",
                                "omni.endpoint",
                                "omni.model",
                            ] {
                                editor.original.remove(key);
                            }
                            editor.llm_protocol = LlmProtocolConfig {
                                format: LlmRequestFormat::default_for(
                                    editor.provider.provider_type.as_str(),
                                ),
                                ..LlmProtocolConfig::default()
                            };
                            editor.configure(window, cx);
                            cx.notify();
                        }
                    },
                ));
            content = content
                .child(view.label(view.t("settings.channels.nameLabel")))
                .child(view.text_field(&self.name));
        } else {
            content = content.child(
                div()
                    .text_size(px(14.5 * s))
                    .font_weight(FontWeight::SEMIBOLD)
                    .text_color(c.ink)
                    .child(current_label.clone()),
            );
        }

        // LLM Protocol fields (Request Format + Service Tier + Messages Thinking)
        if self.kind == ProviderKind::Llm && !self.provider.supported_request_formats.is_empty() {
            let mut format_track = view.segmented_track().flex_nowrap();
            for (idx, &fmt) in self.provider.supported_request_formats.iter().enumerate() {
                let label = match fmt {
                    LlmRequestFormat::ChatCompletions => "Chat Completions",
                    LlmRequestFormat::Responses => "Responses",
                    LlmRequestFormat::Messages => "Messages",
                };
                format_track = format_track.child(view.segmented_option(
                    ("llm-fmt", idx),
                    label,
                    None,
                    self.llm_protocol.format == fmt,
                    true,
                    cx,
                    move |view, _, cx| {
                        if let Some(editor) = view.channel.as_mut() {
                            editor.llm_protocol.format = fmt;
                            cx.notify();
                        }
                    },
                ));
            }
            content = content
                .child(view.label(view.t("settings.providers.requestFormatLabel")))
                .child(format_track);

            if matches!(ptype, "ark" | "openai") {
                let fast = self.llm_protocol.service_tier == LlmServiceTier::Fast;
                let tier_label = if ptype == "openai" {
                    view.t("settings.providers.openaiServiceTierLabel")
                } else {
                    view.t("settings.providers.serviceTierLabel")
                };
                content = content.child(
                    view.row()
                        .justify_between()
                        .py(px(2. * s))
                        .child(view.label(tier_label))
                        .child(view.ol_switch(
                            "llm-service-tier",
                            fast,
                            false,
                            view.pending,
                            cx,
                            |view, next, _, cx| {
                                if let Some(editor) = view.channel.as_mut() {
                                    editor.llm_protocol.service_tier = if next {
                                        LlmServiceTier::Fast
                                    } else {
                                        LlmServiceTier::Off
                                    };
                                    cx.notify();
                                }
                            },
                        )),
                );
            }

            if self.llm_protocol.format == LlmRequestFormat::Messages {
                let mut think_track = view.segmented_track().flex_nowrap();
                for (idx, (mode, key)) in [
                    (MessagesThinking::Adaptive, "settings.providers.thinkingAdaptive"),
                    (MessagesThinking::Budget, "settings.providers.thinkingBudget"),
                ]
                .into_iter()
                .enumerate()
                {
                    think_track = think_track.child(view.segmented_option(
                        ("msg-think", idx),
                        view.t(key),
                        None,
                        self.llm_protocol.messages_thinking == mode,
                        true,
                        cx,
                        move |view, _, cx| {
                            if let Some(editor) = view.channel.as_mut() {
                                editor.llm_protocol.messages_thinking = mode;
                                cx.notify();
                            }
                        },
                    ));
                }
                content = content
                    .child(view.label(view.t("settings.providers.messagesThinkingLabel")))
                    .child(think_track)
                    .child(
                        view.row()
                            .gap(px(10. * s))
                            .child(
                                div()
                                    .flex_1()
                                    .min_w_0()
                                    .flex()
                                    .flex_col()
                                    .gap(px(4. * s))
                                    .child(view.label(view.t("settings.providers.maxTokensLabel")))
                                    .child(view.text_field(&self.max_tokens_input).mono()),
                            )
                            .when(
                                self.llm_protocol.messages_thinking == MessagesThinking::Budget,
                                |row| {
                                    row.child(
                                        div()
                                            .flex_1()
                                            .min_w_0()
                                            .flex()
                                            .flex_col()
                                            .gap(px(4. * s))
                                            .child(view.label(
                                                view.t("settings.providers.thinkingBudgetLabel"),
                                            ))
                                            .child(
                                                view.text_field(&self.thinking_budget_input).mono(),
                                            ),
                                    )
                                },
                            ),
                    );
            }
        }

        // Volcengine ASR service + auth mode selectors
        if self.provider.auth_requirement == AuthRequirement::Volcengine {
            let mut svc_track = view.segmented_track().flex_nowrap();
            for (idx, (val, label)) in [
                ("standard", view.t("settings.providers.volcengineServiceStandard")),
                ("agent_plan", "Agent Plan".into()),
            ]
            .into_iter()
            .enumerate()
            {
                svc_track = svc_track.child(view.segmented_option(
                    ("volc-svc", idx),
                    label,
                    None,
                    self.volcengine_service == val,
                    true,
                    cx,
                    move |view, _, cx| {
                        if let Some(editor) = view.channel.as_mut() {
                            editor.volcengine_service = val.into();
                            cx.notify();
                        }
                    },
                ));
            }
            content = content
                .child(view.label(view.t("settings.providers.volcengineServiceLabel")))
                .child(svc_track);

            if self.volcengine_service != "agent_plan" {
                let mut modes = view.segmented_track().flex_nowrap();
                for (key, mode) in [
                    ("volcengineAuthModeAppIdToken", "app_id_token"),
                    ("volcengineAuthModeApiKey", "api_key"),
                ] {
                    modes = modes.child(view.segmented_option(
                        key,
                        view.t(&format!("settings.providers.{key}")),
                        None,
                        self.volcengine_auth_mode == mode,
                        true,
                        cx,
                        move |view, _, cx| {
                            if let Some(editor) = view.channel.as_mut() {
                                editor.volcengine_auth_mode = mode.into();
                                cx.notify();
                            }
                        },
                    ));
                }
                content = content
                    .child(view.label(view.t("settings.providers.volcengineAuthModeLabel")))
                    .child(modes);
            }
        }

        // Realtime Omni options
        if self.kind == ProviderKind::Omni && provider_rules::is_realtime_omni_provider(ptype) {
            let mut auth_track = view.segmented_track().flex_nowrap();
            for (idx, (mode, key)) in [
                (RealtimeAuthMode::Bearer, "settings.providers.realtimeOptions.bearer"),
                (RealtimeAuthMode::ApiKey, "settings.providers.realtimeOptions.apiKey"),
                (RealtimeAuthMode::Headers, "settings.providers.realtimeOptions.headers"),
            ]
            .into_iter()
            .enumerate()
            {
                auth_track = auth_track.child(view.segmented_option(
                    ("rt-auth", idx),
                    view.t(key),
                    None,
                    self.realtime_options.auth_mode == mode,
                    true,
                    cx,
                    move |view, _, cx| {
                        if let Some(editor) = view.channel.as_mut() {
                            editor.realtime_options.auth_mode = mode;
                            cx.notify();
                        }
                    },
                ));
            }
            content = content
                .child(view.label(view.t("settings.providers.realtimeOptions.authLabel")))
                .child(auth_track);

            if ptype == provider_rules::OPENAI_REALTIME_OMNI_PROVIDER_ID {
                let efforts: [(RealtimeReasoningEffort, &str); 7] = [
                    (RealtimeReasoningEffort::Auto, "auto"),
                    (RealtimeReasoningEffort::Omit, "omit"),
                    (RealtimeReasoningEffort::None, "none"),
                    (RealtimeReasoningEffort::Minimal, "minimal"),
                    (RealtimeReasoningEffort::Low, "low"),
                    (RealtimeReasoningEffort::Medium, "medium"),
                    (RealtimeReasoningEffort::High, "high"),
                ];
                let current_effort = efforts
                    .iter()
                    .find(|(e, _)| *e == self.realtime_options.reasoning_effort)
                    .map(|(_, k)| view.t(&format!("settings.providers.realtimeOptions.{k}")))
                    .unwrap_or_else(|| "Auto".into());
                let effort_options: Vec<SelectOption> = efforts
                    .iter()
                    .map(|(_, k)| {
                        SelectOption::new(
                            *k,
                            view.t(&format!("settings.providers.realtimeOptions.{k}")),
                        )
                    })
                    .collect();
                let current_val = efforts
                    .iter()
                    .find(|(e, _)| *e == self.realtime_options.reasoning_effort)
                    .map(|(_, k)| (*k).to_owned())
                    .unwrap_or_else(|| "auto".into());
                content = content
                    .child(view.label(view.t("settings.providers.realtimeOptions.effortLabel")))
                    .child(view.ol_select(
                        "rt-effort",
                        current_effort,
                        current_val,
                        effort_options,
                        Corner::TopLeft,
                        Some(c.field_bg),
                        280.0,
                        cx,
                        |view, val, _, cx| {
                            if let Some(editor) = view.channel.as_mut() {
                                editor.realtime_options.reasoning_effort = match val.as_str() {
                                    "omit" => RealtimeReasoningEffort::Omit,
                                    "none" => RealtimeReasoningEffort::None,
                                    "minimal" => RealtimeReasoningEffort::Minimal,
                                    "low" => RealtimeReasoningEffort::Low,
                                    "medium" => RealtimeReasoningEffort::Medium,
                                    "high" => RealtimeReasoningEffort::High,
                                    "xhigh" => RealtimeReasoningEffort::Xhigh,
                                    _ => RealtimeReasoningEffort::Auto,
                                };
                                cx.notify();
                            }
                        },
                    ));
            }
        }

        // Static notices for credential-less providers
        if self.provider.auth_requirement == AuthRequirement::None {
            content = content.child(view.label(view.t(if ptype == "apple-speech" {
                "settings.providers.appleSpeechLocalNote"
            } else {
                "settings.providers.localEngineNoCredentials"
            })));
        } else if self.provider.auth_requirement == AuthRequirement::Siwc {
            content = content.child(view.label(view.t("siwc.description")));
        } else if self.provider.auth_requirement == AuthRequirement::OAuth {
            content = content.child(view.label(view.t("settings.providers.codexOAuthNotice")));
        }

        let current_model_text = self
            .model_field_entity()
            .map(|e| e.read(cx).value().to_string())
            .unwrap_or_default();

        // Render credential input fields
        for (idx, field) in self.fields.iter().enumerate() {
            if !self.visible(field) {
                continue;
            }
            if field.account == "asr.vocabulary_id"
                && ptype == "bailian"
                && !bailian_supports_vocabulary(&self.bailian_protocol, &current_model_text)
            {
                continue;
            }

            // Ark endpoint presets right above Base URL
            if field.label == "baseUrlLabel"
                && ptype == "ark"
                && !self.provider.endpoint_presets.is_empty()
                && let Some(ep_entity) = self.endpoint_field_entity()
            {
                let mut preset_row = view.row().flex_wrap().gap(px(6. * s));
                if let Some(def_ep) = self.provider.default_endpoint.clone() {
                    let st = ep_entity.clone();
                    preset_row = preset_row.child(view.ol_button(
                        "ark-ep-default",
                        view.t("settings.providers.presets.ark"),
                        ButtonVariant::Secondary,
                        ButtonSize::Sm,
                        cx,
                        move |_, window, cx| {
                            st.update(cx, |f, cx| f.set_value(def_ep.clone(), window, cx));
                        },
                    ));
                }
                for (pi, preset) in self.provider.endpoint_presets.iter().enumerate() {
                    let ep = preset.endpoint.clone();
                    let st = ep_entity.clone();
                    preset_row = preset_row.child(view.ol_button(
                        ("ark-ep", pi),
                        preset.name.clone(),
                        ButtonVariant::Secondary,
                        ButtonSize::Sm,
                        cx,
                        move |_, window, cx| {
                            st.update(cx, |f, cx| f.set_value(ep.clone(), window, cx));
                        },
                    ));
                }
                content = content
                    .child(view.label(view.t("settings.providers.volcengineServiceLabel")))
                    .child(preset_row);
            }

            let val_now = field.input.read(cx).value().to_string();
            let mut tf = view.text_field(&field.input);
            if field.secret {
                tf = tf.mask_toggle();
            }
            if field.mono {
                tf = tf.mono();
            }

            let mut row = view
                .row()
                .gap(px(6. * s))
                .child(div().flex_1().min_w_0().child(tf));

            if let Some(def) = field.default_value.clone()
                && val_now.trim().is_empty()
            {
                let state = field.input.clone();
                row = row.child(view.ol_icon_button(
                    ("fill-default", idx),
                    "check",
                    view.t("settings.providers.fillDefault"),
                    ButtonVariant::Ghost,
                    ButtonSize::Sm,
                    cx,
                    move |_, window, cx| {
                        state.update(cx, |f, cx| f.set_value(def.clone(), window, cx));
                    },
                ));
            }
            if field.secret && !val_now.is_empty() {
                let secret_copy = val_now.clone();
                row = row.child(view.ol_icon_button(
                    ("copy-secret", idx),
                    "copy",
                    view.t("common.copy"),
                    ButtonVariant::Ghost,
                    ButtonSize::Sm,
                    cx,
                    move |view, _, cx| view.copy(secret_copy.clone(), cx),
                ));
            }

            let label_text = if field.account == "omni.api_key"
                && provider_rules::is_realtime_omni_provider(ptype)
                && self.realtime_options.auth_mode == RealtimeAuthMode::Headers
            {
                view.t("settings.providers.realtimeOptions.optionalKey")
            } else {
                view.t(&format!("settings.providers.{}", field.label))
            };
            let mut label_row = view.row().justify_between().child(view.label(label_text));
            if field.secret && !val_now.trim().is_empty() {
                label_row = label_row.child(view.pill(
                    view.t("common.saved"),
                    PillTone::Ok,
                    PillSize::Sm,
                ));
            }

            content = content.child(label_row).child(row);

            // Insecure http:// warning
            if matches!(field.account, "asr.endpoint" | "ark.endpoint" | "omni.endpoint")
                && val_now.trim().to_ascii_lowercase().starts_with("http://")
            {
                content = content.child(
                    div()
                        .text_size(px(12. * s))
                        .text_color(c.warn)
                        .child(view.t("settings.providers.endpointHttpWarning")),
                );
            }

            // Static model choices + Thinking toggle right below model input
            if field.label == "modelLabel" {
                if !self.provider.static_models.is_empty() {
                    let mut models = view.row().flex_wrap().gap(px(6. * s));
                    for (index, model) in self.provider.static_models.iter().enumerate() {
                        let model = model.clone();
                        let state = field.input.clone();
                        let selected = val_now.trim() == model;
                        models = models.child(view.ol_button(
                            ("model-choice", index),
                            model.clone(),
                            if selected {
                                ButtonVariant::Blue
                            } else {
                                ButtonVariant::Secondary
                            },
                            ButtonSize::Sm,
                            cx,
                            move |_, window, cx| {
                                state.update(cx, |f, cx| f.set_value(model.clone(), window, cx))
                            },
                        ));
                    }
                    content = content.child(models);
                }
                if self.kind == ProviderKind::Llm
                    || (self.kind == ProviderKind::Omni && ptype == "gemini")
                {
                    let thinking = view.backend.get_preferences().llm_thinking_enabled;
                    content = content.child(
                        view.row()
                            .justify_between()
                            .py(px(2. * s))
                            .child(view.label(view.t("settings.providers.thinkingModeLabel")))
                            .child(view.ol_switch(
                                "channel-thinking-toggle",
                                thinking,
                                false,
                                view.pending,
                                cx,
                                |view, next, _, cx| {
                                    view.update_setting(cx, move |p| p.llm_thinking_enabled = next);
                                },
                            )),
                    );
                }
            }
        }

        // Bailian API protocol selector
        if self.kind == ProviderKind::Asr && ptype == "bailian" {
            let current_proto_label = view.t(&format!(
                "settings.providers.bailianProtocolOptions.{}",
                self.bailian_protocol
            ));
            let proto_options: Vec<SelectOption> = BAILIAN_PROTOCOLS
                .iter()
                .map(|&p| {
                    SelectOption::new(
                        p,
                        view.t(&format!("settings.providers.bailianProtocolOptions.{p}")),
                    )
                })
                .collect();
            content = content
                .child(view.label(view.t("settings.providers.bailianProtocolLabel")))
                .child(view.ol_select(
                    "bailian-protocol",
                    current_proto_label,
                    self.bailian_protocol.clone(),
                    proto_options,
                    Corner::TopLeft,
                    Some(c.field_bg),
                    320.0,
                    cx,
                    |view, val, _, cx| {
                        if let Some(editor) = view.channel.as_mut() {
                            editor.bailian_protocol = val;
                            cx.notify();
                        }
                    },
                ));
        }

        // Provider-specific ASR Advanced Options
        if self.kind == ProviderKind::Asr {
            match ptype {
                "volcengine" => {
                    content = content
                        .child(
                            view.row()
                                .justify_between()
                                .child(view.label(
                                    view.t("settings.providers.asrAdvancedEnableDdcLabel"),
                                ))
                                .child(view.ol_switch(
                                    "asr-ddc",
                                    self.asr_advanced.enable_ddc,
                                    false,
                                    view.pending,
                                    cx,
                                    |view, next, _, cx| {
                                        if let Some(ed) = view.channel.as_mut() {
                                            ed.asr_advanced.enable_ddc = next;
                                            cx.notify();
                                        }
                                    },
                                )),
                        )
                        .child(
                            view.row()
                                .justify_between()
                                .child(view.label(
                                    view.t("settings.providers.asrAdvancedEnableNonstreamLabel"),
                                ))
                                .child(view.ol_switch(
                                    "asr-nonstream",
                                    self.asr_advanced.enable_nonstream,
                                    false,
                                    view.pending,
                                    cx,
                                    |view, next, _, cx| {
                                        if let Some(ed) = view.channel.as_mut() {
                                            ed.asr_advanced.enable_nonstream = next;
                                            cx.notify();
                                        }
                                    },
                                )),
                        );
                }
                "zenmux" => {
                    content = content.child(
                        view.row()
                            .justify_between()
                            .child(
                                view.label(view.t("settings.providers.asrAdvancedEnableItnLabel")),
                            )
                            .child(view.ol_switch(
                                "asr-itn",
                                self.asr_advanced.enable_itn,
                                false,
                                view.pending,
                                cx,
                                |view, next, _, cx| {
                                    if let Some(ed) = view.channel.as_mut() {
                                        ed.asr_advanced.enable_itn = next;
                                        cx.notify();
                                    }
                                },
                            )),
                    );
                }
                "openai-compatible" => {
                    content = content
                        .child(
                            view.row()
                                .justify_between()
                                .child(view.label(
                                    view.t("settings.providers.asrAdvancedVerboseJsonLabel"),
                                ))
                                .child(view.ol_switch(
                                    "asr-verbose-json",
                                    self.asr_advanced.verbose_json,
                                    false,
                                    view.pending,
                                    cx,
                                    |view, next, _, cx| {
                                        if let Some(ed) = view.channel.as_mut() {
                                            ed.asr_advanced.verbose_json = next;
                                            cx.notify();
                                        }
                                    },
                                )),
                        )
                        .child(view.label(view.t("settings.providers.asrAdvancedChunkLabel")))
                        .child(view.text_field(&self.chunk_ms_input).mono());
                }
                _ => {}
            }
        }

        // Inline Provider Tools (Fetch Models + Test Connection) for saved/Omni providers
        let can_fetch_models = !self.new
            && self.model_field_entity().is_some()
            && !matches!(
                self.provider.auth_requirement,
                AuthRequirement::None
                    | AuthRequirement::Siwc
                    | AuthRequirement::Volcengine
                    | AuthRequirement::Xfyun
                    | AuthRequirement::TencentCloud
            );
        let can_validate = !self.new
            && self.provider.auth_requirement != AuthRequirement::None
            && self.provider.auth_requirement != AuthRequirement::Siwc;
        let can_delete = !self.new && self.kind != ProviderKind::Omni;
        if can_fetch_models || can_validate || can_delete {
            let busy = matches!(self.tool_status, InlineStatus::Loading(_));
            let mut tools = view
                .row()
                .flex_wrap()
                .gap(px(8. * s))
                .pt(px(8. * s))
                .border_t_1()
                .border_color(c.line_soft);
            if can_fetch_models {
                tools = tools.child(view.ol_button_icon(
                    "channel-fetch-models",
                    "refresh",
                    view.t("settings.providers.fetchModels"),
                    ButtonVariant::Secondary,
                    ButtonSize::Sm,
                    cx,
                    |view, window, cx| view.fetch_editor_models(window, cx),
                ));
            }
            if can_validate {
                tools = tools.child(view.ol_button_icon(
                    "channel-inline-verify",
                    "play",
                    view.t("settings.channels.verify"),
                    ButtonVariant::Secondary,
                    ButtonSize::Sm,
                    cx,
                    |view, window, cx| view.validate_editor_channel(window, cx),
                ));
            }
            if can_delete {
                let del_kind = match self.kind {
                    ProviderKind::Llm => ChannelKind::Llm,
                    ProviderKind::Asr | ProviderKind::Omni => ChannelKind::Asr,
                };
                let del_id = self.channel_id.clone();
                let del_name = {
                    let raw = self.name.read(cx).value().trim().to_owned();
                    if raw.is_empty() {
                        current_label.clone()
                    } else {
                        raw
                    }
                };
                tools = tools.child(view.ol_button_icon(
                    "channel-editor-delete",
                    "trash",
                    view.t("settings.channels.delete"),
                    ButtonVariant::DangerGhost,
                    ButtonSize::Sm,
                    cx,
                    move |view, window, cx| {
                        let answer = window.prompt(
                            gpui::PromptLevel::Warning,
                            &view.t("settings.channels.delete"),
                            Some(
                                &view
                                    .t("settings.channels.deleteScope")
                                    .replace("{{name}}", &del_name),
                            ),
                            &[
                                gpui::PromptButton::ok(view.t("common.delete")),
                                gpui::PromptButton::cancel(view.t("common.cancel")),
                            ],
                            cx,
                        );
                        let backend = view.backend.clone();
                        let id = del_id.clone();
                        cx.spawn_in(window, async move |view, cx| {
                            if !matches!(answer.await, Ok(0)) {
                                return;
                            }
                            let _ = view.update_in(cx, |view, _, cx| {
                                view.perform(cx, async move {
                                    backend.delete_channel(del_kind, id).await?;
                                    Ok(())
                                });
                            });
                        })
                        .detach();
                    },
                ));
            }
            if !busy {
                match &self.tool_status {
                    InlineStatus::Ok(msg) => {
                        tools = tools.child(view.pill(msg.clone(), PillTone::Ok, PillSize::Sm));
                    }
                    InlineStatus::Error(msg) => {
                        tools = tools.child(
                            div()
                                .text_size(px(12. * s))
                                .text_color(c.err)
                                .child(msg.clone()),
                        );
                    }
                    _ => {}
                }
            } else if let InlineStatus::Loading(msg) = &self.tool_status {
                tools = tools.child(view.pill(msg.clone(), PillTone::Blue, PillSize::Sm));
            }
            content = content.child(tools);

            if !self.fetched_models.is_empty()
                && let Some(model_state) = self.model_field_entity()
            {
                let options: Vec<SelectOption> = self
                    .fetched_models
                    .iter()
                    .map(|m| SelectOption::new(m.clone(), m.clone()))
                    .collect();
                content = content.child(view.ol_select(
                    "fetched-model-picker",
                    view.t("settings.providers.selectModel"),
                    current_model_text,
                    options,
                    Corner::TopLeft,
                    Some(c.field_bg),
                    320.0,
                    cx,
                    move |_, model, window, cx| {
                        model_state.update(cx, |f, cx| f.set_value(model, window, cx));
                    },
                ));
            }
        }

        panel.child(content)
    }

    fn build_save_request(&self, view: &Desktop, cx: &Context<Desktop>) -> Result<ChannelSaveRequest, String> {
        let mut name = self.name.read(cx).value().trim().to_owned();
        if name.is_empty() && self.kind != ProviderKind::Omni {
            name = view.t(&format!(
                "settings.providers.presets.{}",
                self.provider.label_key
            ));
        }
        let provider_type = self.provider.provider_type.as_str().to_owned();
        let mut edits: Vec<(&'static str, Option<String>)> = Vec::new();
        for field in self.fields.iter().filter(|f| self.visible(f)) {
            let value = field.input.read(cx).value().trim().to_owned();
            let previous = self.original.get(field.account);
            if previous == Some(&value) || (value.is_empty() && previous.is_none()) {
                continue;
            }
            edits.push((field.account, (!value.is_empty()).then_some(value)));
        }

        let provider_changed = provider_type != self.original_provider_type;
        let is_new = self.new;
        let original = &self.original;
        let push_if_changed =
            |edits: &mut Vec<(&'static str, Option<String>)>,
             account: &'static str,
             next: String| {
                if is_new
                    || provider_changed
                    || original.get(account).map(String::as_str) != Some(next.as_str())
                {
                    edits.push((account, Some(next)));
                }
            };

        if self.provider.auth_requirement == AuthRequirement::Volcengine {
            push_if_changed(
                &mut edits,
                "volcengine.service",
                self.volcengine_service.clone(),
            );
            push_if_changed(
                &mut edits,
                "volcengine.auth_mode",
                if self.volcengine_service == "agent_plan" {
                    "api_key".into()
                } else {
                    self.volcengine_auth_mode.clone()
                },
            );
        }

        if self.kind == ProviderKind::Llm && !self.provider.supported_request_formats.is_empty() {
            push_if_changed(
                &mut edits,
                llm_protocol::REQUEST_FORMAT_ACCOUNT,
                app_service::format_request_format(self.llm_protocol.format).into(),
            );
            if matches!(provider_type.as_str(), "ark" | "openai") {
                push_if_changed(
                    &mut edits,
                    llm_protocol::SERVICE_TIER_ACCOUNT,
                    app_service::format_service_tier(self.llm_protocol.service_tier).into(),
                );
            }
            if self.llm_protocol.format == LlmRequestFormat::Messages {
                let max_tokens = self
                    .max_tokens_input
                    .read(cx)
                    .value()
                    .trim()
                    .parse::<u32>()
                    .ok()
                    .filter(|&n| n > 0)
                    .ok_or_else(|| view.t("settings.providers.llmTokenLimitInvalid"))?;
                push_if_changed(
                    &mut edits,
                    llm_protocol::MESSAGES_THINKING_ACCOUNT,
                    app_service::format_messages_thinking(self.llm_protocol.messages_thinking)
                        .into(),
                );
                push_if_changed(
                    &mut edits,
                    llm_protocol::MAX_TOKENS_ACCOUNT,
                    max_tokens.to_string(),
                );
                if self.llm_protocol.messages_thinking == MessagesThinking::Budget {
                    let budget = self
                        .thinking_budget_input
                        .read(cx)
                        .value()
                        .trim()
                        .parse::<u32>()
                        .ok()
                        .filter(|&n| n >= 1024 && n < max_tokens)
                        .ok_or_else(|| view.t("settings.providers.llmThinkingBudgetInvalid"))?;
                    push_if_changed(
                        &mut edits,
                        llm_protocol::THINKING_BUDGET_ACCOUNT,
                        budget.to_string(),
                    );
                }
            }
        }

        if self.kind == ProviderKind::Asr
            && matches!(
                provider_type.as_str(),
                "bailian" | "volcengine" | "openai-compatible" | "zenmux"
            )
        {
            let mut adv = self.asr_advanced;
            if provider_type == "openai-compatible" {
                let raw_chunk = self.chunk_ms_input.read(cx).value().trim().to_owned();
                adv.chunk_duration_ms = raw_chunk.parse::<u64>().ok().filter(|&n| n > 0);
            }
            let serialized = app_service::serialize_asr_advanced_config(
                self.raw_asr_advanced.as_deref(),
                (provider_type == "bailian").then_some(self.bailian_protocol.as_str()),
                (provider_type != "bailian").then_some(adv),
            );
            if self.raw_asr_advanced.as_deref().unwrap_or("") != serialized {
                edits.push((
                    ASR_ADVANCED_CONFIG_ACCOUNT,
                    (!serialized.is_empty()).then_some(serialized),
                ));
            }
        }

        if self.kind == ProviderKind::Omni
            && provider_rules::is_realtime_omni_provider(&provider_type)
        {
            if let Ok(json) = serde_json::to_string(&self.realtime_options) {
                push_if_changed(
                    &mut edits,
                    openless_core::credentials::OMNI_REALTIME_OPTIONS_ACCOUNT,
                    json,
                );
            }
        }

        Ok(ChannelSaveRequest {
            kind: self.kind,
            id: self.channel_id.clone(),
            provider_type,
            original_provider_type: self.original_provider_type.clone(),
            name,
            credential_edits: edits,
        })
    }
}

impl Desktop {
    pub(super) fn save_channel(
        &mut self,
        _kind: ProviderKind,
        _id: String,
        _token: String,
        cx: &mut Context<Self>,
    ) {
        let Some(editor) = self.channel.as_ref() else {
            return;
        };
        if editor.loading {
            return;
        }
        let req = match editor.build_save_request(self, cx) {
            Ok(req) => req,
            Err(err) => {
                self.show_toast(err, true, cx);
                return;
            }
        };
        let has_key = req
            .credential_edits
            .iter()
            .any(|(acc, _)| acc.ends_with("api_key"));
        self.pending_toast = Some(self.t(if has_key {
            "common.apiKeySaved"
        } else {
            "common.saved"
        }));
        let backend = self.backend.clone();
        self.perform(cx, async move {
            app_service::save_channel(&backend, req).await?;
            Ok(())
        });
    }

    pub(super) fn fetch_editor_models(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let (req, identity, kind, id, ptype) = {
            let Some(editor) = self.channel.as_ref() else {
                return;
            };
            if editor.new || matches!(editor.tool_status, InlineStatus::Loading(_)) {
                return;
            }
            match editor.build_save_request(self, cx) {
                Ok(req) => (
                    req,
                    editor.name.entity_id(),
                    editor.kind,
                    editor.channel_id.clone(),
                    editor.provider.provider_type.as_str().to_owned(),
                ),
                Err(err) => {
                    if let Some(editor) = self.channel.as_mut() {
                        editor.tool_status = InlineStatus::Error(err);
                    }
                    cx.notify();
                    return;
                }
            }
        };
        let loading_msg = self.t("settings.providers.loadingModels");
        if let Some(editor) = self.channel.as_mut() {
            editor.tool_status = InlineStatus::Loading(loading_msg);
        }
        cx.notify();

        let backend = self.backend.clone();
        let worker = tokio::spawn(async move {
            if !req.credential_edits.is_empty() {
                app_service::save_channel(&backend, req).await?;
            }
            app_service::fetch_provider_models(&backend, kind, id, &ptype).await
        });
        cx.spawn_in(window, async move |view, cx| {
            let result = worker.await;
            let _ = view.update_in(cx, |view, _, cx| {
                let (next_models, next_status) = match result {
                    Ok(Ok(models)) if models.is_empty() => (
                        Some(Vec::new()),
                        InlineStatus::Error(view.t("settings.providers.modelsEmpty")),
                    ),
                    Ok(Ok(models)) => {
                        let count = models.len();
                        (
                            Some(models),
                            InlineStatus::Ok(
                                view.t("settings.providers.modelsLoaded")
                                    .replace("{{count}}", &count.to_string()),
                            ),
                        )
                    }
                    Ok(Err(error)) => {
                        let raw = error.to_string();
                        (None, InlineStatus::Error(view.localize_provider_error(&raw)))
                    }
                    Err(_) => (None, InlineStatus::Error(view.t("common.operationFailed"))),
                };
                let Some(editor) = view
                    .channel
                    .as_mut()
                    .filter(|e| e.name.entity_id() == identity)
                else {
                    return;
                };
                if let Some(models) = next_models {
                    editor.fetched_models = models;
                }
                editor.tool_status = next_status;
                cx.notify();
            });
        })
        .detach();
    }

    pub(super) fn validate_editor_channel(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let (req, identity, kind, id) = {
            let Some(editor) = self.channel.as_ref() else {
                return;
            };
            if editor.new || matches!(editor.tool_status, InlineStatus::Loading(_)) {
                return;
            }
            match editor.build_save_request(self, cx) {
                Ok(req) => (
                    req,
                    editor.name.entity_id(),
                    editor.kind,
                    editor.channel_id.clone(),
                ),
                Err(err) => {
                    if let Some(editor) = self.channel.as_mut() {
                        editor.tool_status = InlineStatus::Error(err);
                    }
                    cx.notify();
                    return;
                }
            }
        };
        let thinking = self.backend.get_preferences().llm_thinking_enabled;
        let validating_msg = self.t("settings.providers.validating");
        if let Some(editor) = self.channel.as_mut() {
            editor.tool_status = InlineStatus::Loading(validating_msg);
        }
        cx.notify();

        let backend = self.backend.clone();
        let worker = tokio::spawn(async move {
            if !req.credential_edits.is_empty() {
                app_service::save_channel(&backend, req).await?;
            }
            app_service::validate_provider(&backend, kind, id, thinking).await
        });
        cx.spawn_in(window, async move |view, cx| {
            let result = worker.await;
            let _ = view.update_in(cx, |view, _, cx| {
                let (next_status, should_reload) = match result {
                    Ok(Ok(ValidationOutcome::Passed { latency_ms })) => (
                        InlineStatus::Ok(format!(
                            "{} · {} ms",
                            view.t("settings.channels.passed"),
                            latency_ms
                        )),
                        true,
                    ),
                    Ok(Ok(ValidationOutcome::Failed { error })) => (
                        InlineStatus::Error(view.localize_provider_error(&error)),
                        true,
                    ),
                    Ok(Err(error)) => {
                        let raw = error.to_string();
                        (
                            InlineStatus::Error(view.localize_provider_error(&raw)),
                            false,
                        )
                    }
                    Err(_) => (InlineStatus::Error(view.t("common.operationFailed")), false),
                };
                let Some(editor) = view
                    .channel
                    .as_mut()
                    .filter(|e| e.name.entity_id() == identity)
                else {
                    return;
                };
                editor.tool_status = next_status;
                if should_reload {
                    view.reload(cx);
                }
                cx.notify();
            });
        })
        .detach();
    }

    pub(super) fn validate_channel(
        &mut self,
        kind: ChannelKind,
        id: String,
        cx: &mut Context<Self>,
    ) {
        let pkind = match kind {
            ChannelKind::Asr => ProviderKind::Asr,
            ChannelKind::Llm => ProviderKind::Llm,
        };
        self.validate_provider_card(pkind, id, cx);
    }

    pub(super) fn validate_provider_card(
        &mut self,
        pkind: ProviderKind,
        id: String,
        cx: &mut Context<Self>,
    ) {
        if self.pending {
            return;
        }
        let thinking = self.backend.get_preferences().llm_thinking_enabled;
        let backend = self.backend.clone();
        self.pending = true;
        cx.notify();
        let worker = tokio::spawn(async move {
            app_service::validate_provider(&backend, pkind, id, thinking).await
        });
        cx.spawn(async move |view, cx| {
            let result = worker.await;
            let _ = view.update(cx, |view, cx| {
                view.pending = false;
                match result {
                    Ok(Ok(ValidationOutcome::Passed { latency_ms })) => {
                        let msg = format!(
                            "{} · {} ms",
                            view.t("settings.channels.passed"),
                            latency_ms
                        );
                        view.show_toast(msg, false, cx);
                        view.invalidate_credentials();
                        view.reload(cx);
                    }
                    Ok(Ok(ValidationOutcome::Failed { error })) => {
                        let msg = view.localize_provider_error(&error);
                        view.show_toast(msg, true, cx);
                        view.invalidate_credentials();
                        view.reload(cx);
                    }
                    Ok(Err(error)) => {
                        let msg = view.localize_provider_error(&error.to_string());
                        view.show_toast(msg, true, cx);
                    }
                    Err(_) => {
                        let msg = view.t("common.operationFailed");
                        view.show_toast(msg, true, cx);
                    }
                }
            });
        })
        .detach();
    }

    pub(super) fn localize_provider_error(&self, message: &str) -> String {
        if let Some(status) = message.strip_prefix("providerHttpStatus:") {
            return self
                .t("settings.providers.providerHttpStatus")
                .replace("{{status}}", status.trim());
        }
        if let Some(key) = app_service::provider_error_key(message) {
            return self.t(key);
        }
        if message.trim().is_empty() {
            self.t("settings.providers.validateFailed")
        } else {
            message.to_owned()
        }
    }
}
