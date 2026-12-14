mod render;
mod save;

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
