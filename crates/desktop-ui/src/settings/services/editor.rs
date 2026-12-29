use super::*;
use gpui_component::input::{InputEvent, InputState};
use openless_core::{ProviderSlot, deepseek_suite, llm_protocol};
use std::{
    collections::{BTreeMap, BTreeSet},
    time::Duration,
};

#[derive(Clone, PartialEq)]
pub(super) enum Scope {
    Channel(Kind, ChannelSummary),
    Omni(String),
    Suite,
}
impl Scope {
    pub fn id(&self) -> Option<&str> {
        match self {
            Self::Channel(_, v) => Some(&v.id),
            Self::Omni(id) => Some(id),
            Self::Suite => None,
        }
    }
    pub fn kind(&self) -> Option<Kind> {
        match self {
            Self::Channel(k, _) => Some(*k),
            _ => None,
        }
    }
    pub fn provider_kind(&self) -> Provider {
        match self {
            Self::Channel(k, _) => provider(*k),
            Self::Omni(_) => Provider::Omni,
            Self::Suite => Provider::Llm,
        }
    }
    pub fn provider_id(&self) -> &str {
        match self {
            Self::Channel(_, v) => &v.provider_type,
            Self::Omni(id) => id,
            Self::Suite => "deepseek",
        }
    }
    pub fn model_key(&self) -> &'static str {
        match self.provider_kind() {
            Provider::Asr => "asr.model",
            Provider::Llm => "ark.model_id",
            Provider::Omni => "omni.model",
        }
    }
    pub fn endpoint_key(&self) -> &'static str {
        match self.provider_kind() {
            Provider::Asr => "asr.endpoint",
            Provider::Llm => "ark.endpoint",
            Provider::Omni => "omni.endpoint",
        }
    }
    pub fn descriptor(&self) -> Option<&'static Descriptor> {
        descriptor(self.provider_kind(), self.provider_id())
    }
    pub(super) fn primary_endpoint(&self, configured: &str) -> bool {
        if matches!(self, Scope::Suite)
            || !self.keys().contains(&self.endpoint_key())
            || matches!(
                self.provider_id(),
                "codex_oauth" | openless_core::siwc::PROVIDER_ID
            )
        {
            return false;
        }
        if matches!(
            self.provider_id(),
            "custom"
                | "custom_messages"
                | "custom_responses"
                | "openai-compatible"
                | "lmstudio"
                | "ollama"
                | "proxy"
        ) {
            return true;
        }
        let Some(descriptor) = self.descriptor() else {
            return true;
        };
        let Some(default) = &descriptor.default_endpoint else {
            return true;
        };
        !configured.trim().is_empty()
            && !provider_rules::equivalent_endpoint(configured, default)
            && !descriptor
                .endpoint_presets
                .iter()
                .any(|p| provider_rules::matches_endpoint_preset(configured, &p.endpoint))
    }

    fn keys(&self) -> Vec<&'static str> {
        if *self == Self::Suite {
            return vec![deepseek_suite::CONFIG_ACCOUNT];
        }
        let id = self.provider_id();
        let mut keys = match self.provider_kind() {
            Provider::Llm if id == openless_core::siwc::PROVIDER_ID => {
                vec!["ark.model_id", llm_protocol::CONTEXT_WINDOW_ACCOUNT]
            }
            Provider::Llm if id == "codex_oauth" => vec![
                "ark.model_id",
                "ark.endpoint",
                llm_protocol::CONTEXT_WINDOW_ACCOUNT,
            ],
            Provider::Llm => {
                let mut keys = vec![
                    "ark.api_key",
                    "ark.endpoint",
                    "ark.model_id",
                    "ark.extra_headers",
                    "ark.temperature",
                    llm_protocol::CONTEXT_WINDOW_ACCOUNT,
                ];
                if llm_protocol::LlmRequestFormat::selectable(id) {
                    keys.extend(llm_protocol::CONFIG_ACCOUNTS);
                }
                keys
            }
            Provider::Omni => {
                let mut keys = vec![
                    "omni.api_key",
                    "omni.endpoint",
                    "omni.model",
                    "omni.extra_headers",
                ];
                if provider_rules::is_realtime_omni_provider(id) {
                    keys.push("omni.realtime_options")
                } else {
                    keys.push("omni.temperature")
                }
                keys
            }
            Provider::Asr => match id {
                "volcengine" => vec![
                    "volcengine.service",
                    "volcengine.auth_mode",
                    "volcengine.app_key",
                    "volcengine.access_key",
                    "volcengine.api_key",
                    "volcengine.resource_id",
                    "asr.advanced_config",
                ],
                "iflytek" => vec!["xfyun.app_id", "xfyun.api_key"],
                "tencent-cloud" => vec![
                    "tencent_cloud.app_id",
                    "tencent_cloud.secret_id",
                    "tencent_cloud.secret_key",
                    "asr.model",
                ],
                _ if self
                    .descriptor()
                    .is_some_and(|d| d.auth_requirement == AuthRequirement::None) =>
                {
                    vec![]
                }
                _ => vec![
                    "asr.api_key",
                    "asr.endpoint",
                    "asr.model",
                    "asr.vocabulary_id",
                    "asr.advanced_config",
                ],
            },
        };
        if self.kind().is_some() {
            keys.insert(0, "name")
        }
        keys
    }
}

pub(super) const CONTEXT_WINDOW_PRESETS: &[u32] = &[1, 5, 15, 30, 60];

pub(super) fn custom_context_window(raw: &str) -> bool {
    match parse_context_window_limit(raw) {
        Ok(None | Some(0)) => false,
        Ok(Some(minutes)) => !CONTEXT_WINDOW_PRESETS.contains(&minutes),
        Err(_) => true,
    }
}

fn save_status_key(failed: bool, writing: bool, changed: bool) -> &'static str {
    if failed {
        "settings.channels.saveFailedRetry"
    } else if writing {
        "settings.channels.saving"
    } else if changed {
        "settings.channels.savePending"
    } else {
        "settings.channels.autoSaved"
    }
}

pub(super) fn parse_context_window_limit(raw: &str) -> Result<Option<u32>, &'static str> {
    llm_protocol::parse_context_limit(raw).map_err(|_| "settings.providers.contextWindowInvalid")
}

pub(super) fn format_context_window_limit(limit: Option<u32>) -> String {
    match limit {
        Some(minutes) => minutes.to_string(),
        None => String::new(),
    }
}

#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub(super) struct ContextWindowDraft {
    pub user_override: bool,
    pub applied_default: Option<u32>,
}

impl ContextWindowDraft {
    pub fn for_created(is_llm_channel: bool, provider_id: &str) -> Self {
        Self {
            user_override: false,
            applied_default: is_llm_channel
                .then(|| llm_protocol::default_channel_context_limit(provider_id))
                .flatten(),
        }
    }

    pub fn on_load(draft: bool, is_llm_channel: bool, vault_value: &str, carried: Self) -> Self {
        if !draft || !is_llm_channel {
            return Self::default();
        }
        if carried.user_override {
            return Self {
                user_override: true,
                applied_default: None,
            };
        }
        if carried.is_owned_vault_value(vault_value) {
            Self {
                user_override: false,
                applied_default: carried.applied_default,
            }
        } else {
            Self::default()
        }
    }

    fn is_owned_vault_value(&self, vault_value: &str) -> bool {
        self.applied_default
            .is_some_and(|applied| vault_value.trim() == applied.to_string())
    }

    pub fn mark_user_override(&mut self) {
        self.user_override = true;
        self.applied_default = None;
    }

    fn automatic_default(&mut self, draft: bool, kind: Kind) -> Option<&mut Option<u32>> {
        (draft && kind == Kind::Llm && !self.user_override).then_some(&mut self.applied_default)
    }
}

enum ProviderSwitchOutcome {
    Switched {
        scope: Scope,
        failed: bool,
        context_window: ContextWindowDraft,
    },
    Failed {
        wrote_before: Option<u32>,
    },
}

type Values = BTreeMap<&'static str, SecretValue>;
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(super) enum Activity {
    Test,
    Models,
}

pub(super) fn advanced_failure(code: &str) -> bool {
    matches!(
        code.split(':').next().unwrap_or_default(),
        "endpoint_missing"
            | "endpoint_invalid"
            | "endpoint_not_found"
            | "errEndpoint"
            | "request_format_invalid"
            | "thinking_mode_invalid"
            | "token_limit_invalid"
            | "thinking_budget_invalid"
            | "protocol_header_conflict"
            | "temperature_invalid"
            | "invalid_headers"
            | "realtime_options_invalid"
            | "thinking_required"
    )
}

pub(super) struct Editor {
    pub scope: Scope,
    pub draft: bool,
    touched: bool,
    pub problem: Option<SharedString>,
    pub fields: BTreeMap<&'static str, Entity<InputState>>,
    pub models: Vec<String>,
    pub pending: bool,
    pub advanced: bool,
    pub endpoint_in_form: bool,
    pub activity: Option<Activity>,
    pub test_result: Option<(SharedString, bool)>,
    pub saving: bool,
    pub siwc: Option<openless_core::siwc::SiwcStatus>,
    pub siwc_auth: super::account::SiwcAuthState,
    pub notice: Option<(SharedString, bool)>,
    pub json_reset: Option<&'static str>,
    pub custom_window: bool,

    saved: Values,
    changes: BTreeSet<&'static str>,
    context_window: ContextWindowDraft,
    next: Option<Next>,
    debounce: Option<Task<()>>,
}
impl Editor {
    fn saved_value(&self, key: &str) -> String {
        self.saved
            .get(key)
            .map_or_else(String::new, |value| value.expose_secret().to_owned())
    }
    fn apply_context_window_write(&mut self, minutes: u32) {
        self.context_window.applied_default = Some(minutes);
        self.saved.insert(
            llm_protocol::CONTEXT_WINDOW_ACCOUNT,
            SecretValue::new(format_context_window_limit(Some(minutes))),
        );
        self.fields.clear();
    }
    pub fn value(&self, key: &str, cx: &App) -> String {
        self.fields
            .get(key)
            .map(|state| state.read(cx).value().to_string())
            .unwrap_or_else(|| self.saved_value(key))
    }
    pub fn json(&self, key: &str, cx: &App) -> serde_json::Value {
        serde_json::from_str(&self.value(key, cx)).unwrap_or_else(|_| serde_json::json!({}))
    }
    pub(super) fn saved_key(&self, key: &str) -> bool {
        !self.changes.contains(key)
            && !self.saving
            && self
                .saved
                .get(key)
                .is_some_and(|v| !v.expose_secret().trim().is_empty())
    }

    pub fn blocked(&self) -> bool {
        self.pending || self.next.is_some()
    }
    pub fn dirty(&self) -> bool {
        self.saving || !self.changes.is_empty()
    }
    pub fn save_status(&self) -> &'static str {
        save_status_key(
            self.problem.is_some(),
            self.saving,
            !self.changes.is_empty(),
        )
    }
    async fn load(
        core: &OpenLessBackend,
        scope: Scope,
        draft: bool,
        context_window_state: ContextWindowDraft,
    ) -> anyhow::Result<Self> {
        let mut saved = Values::new();
        let mut siwc = None;
        if scope.provider_id() == openless_core::siwc::PROVIDER_ID
            && let Some(id) = scope.id()
        {
            let api = core.siwc_for_channel(id).await?;
            siwc = api.status(id).await.ok()
        }
        for key in scope.keys() {
            let value = if key == "name" {
                let Scope::Channel(_, value) = &scope else {
                    unreachable!()
                };
                SecretValue::new(value.name.clone())
            } else {
                read(core, scope.id(), key)
                    .await?
                    .unwrap_or_else(|| SecretValue::new(""))
            };
            saved.insert(key, value);
        }
        if let Some(raw) = saved.get(deepseek_suite::CONFIG_ACCOUNT) {
            let config = if raw.expose_secret().is_empty() {
                Default::default()
            } else {
                deepseek_suite::DeepSeekSuiteConfig::parse(raw.expose_secret())?
            };
            saved.insert("suite.key", SecretValue::new(config.api_key));
            saved.insert("suite.voice", SecretValue::new(config.voice));
        }
        let context_window_vault = saved
            .get(llm_protocol::CONTEXT_WINDOW_ACCOUNT)
            .map_or("", SecretValue::expose_secret);
        let context_window = ContextWindowDraft::on_load(
            draft,
            scope.kind() == Some(Kind::Llm),
            context_window_vault,
            context_window_state,
        );
        let custom_window = custom_context_window(context_window_vault);
        let endpoint_in_form = scope.primary_endpoint(
            saved
                .get(scope.endpoint_key())
                .map_or("", SecretValue::expose_secret),
        );
        Ok(Self {
            scope,
            endpoint_in_form,
            advanced: false,
            activity: None,
            test_result: None,
            draft,
            touched: false,
            saved,
            siwc,
            siwc_auth: Default::default(),
            problem: None,
            fields: Default::default(),
            models: vec![],
            pending: false,
            saving: false,
            notice: None,
            json_reset: None,
            custom_window,
            changes: Default::default(),
            context_window,
            next: None,
            debounce: None,
        })
    }
    fn validate(&self, cx: &App) -> Result<(), &'static str> {
        if self.scope.kind() == Some(Kind::Llm) {
            parse_context_window_limit(&self.value(llm_protocol::CONTEXT_WINDOW_ACCOUNT, cx))?;
        }
        let mut protocol = llm_protocol::LlmProtocolConfig {
            format: llm_protocol::LlmRequestFormat::default_for(self.scope.provider_id()),
            ..Default::default()
        };
        if self.scope.kind() == Some(Kind::Llm)
            && llm_protocol::LlmRequestFormat::selectable(self.scope.provider_id())
        {
            for key in llm_protocol::CONFIG_ACCOUNTS {
                if protocol.apply(key, &self.value(key, cx)).is_err() {
                    return Err(match key {
                        "ark.max_tokens" => "settings.providers.llmTokenLimitInvalid",
                        "ark.thinking_budget" => "settings.providers.llmThinkingBudgetInvalid",
                        _ => "settings.providers.llmRequestFormatInvalid",
                    });
                }
            }
            protocol
                .validate()
                .map_err(|_| "settings.providers.llmThinkingBudgetInvalid")?;
        }
        for key in self.fields.keys().filter(|k| {
            matches!(
                **k,
                "ark.extra_headers"
                    | "omni.extra_headers"
                    | "ark.temperature"
                    | "omni.temperature"
                    | "ark.endpoint"
                    | "asr.endpoint"
                    | "omni.endpoint"
                    | "asr.advanced_config"
                    | "omni.realtime_options"
            )
        }) {
            let text = self.value(key, cx);
            match *key {
                "asr.advanced_config" | "omni.realtime_options" => {
                    validate_options(key, &text)?;
                }
                "ark.extra_headers" | "omni.extra_headers" if !text.trim().is_empty() => {
                    let headers = provider_rules::parse_extra_headers(&text)
                        .map_err(|_| "settings.channels.headersInvalid")?;
                    protocol
                        .validate_headers(&headers)
                        .map_err(|_| "settings.providers.llmProtocolHeaderConflict")?;
                }
                "ark.temperature" | "omni.temperature" => {
                    openless_core::parse_temperature(&text)
                        .map_err(|_| "settings.providers.temperaturePlaceholder")?;
                }
                "ark.endpoint" | "asr.endpoint" | "omni.endpoint" if !text.trim().is_empty() => {
                    let parsed = url::Url::parse(text.trim())
                        .map_err(|_| "settings.providers.endpointInvalid")?;
                    if !matches!(parsed.scheme(), "https" | "wss" | "http" | "ws")
                        || parsed.host_str().is_none()
                        || !parsed.username().is_empty()
                        || parsed.password().is_some()
                    {
                        return Err("settings.providers.endpointInvalid");
                    }
                }
                _ => {}
            }
        }
        Ok(())
    }
}

fn validate_options(key: &str, text: &str) -> Result<(), &'static str> {
    if text.trim().is_empty() {
        return Ok(());
    }
    let valid = if key == "omni.realtime_options" {
        openless_core::omni::realtime_options::RealtimeOptions::parse(text).is_ok()
    } else {
        serde_json::from_str::<serde_json::Value>(text).is_ok_and(|v| v.is_object())
    };
    valid
        .then_some(())
        .ok_or("settings.channels.optionsInvalid")
}

pub(super) fn masked(key: &str) -> bool {
    matches!(
        key,
        "suite.key"
            | "volcengine.app_key"
            | "volcengine.access_key"
            | "tencent_cloud.secret_id"
            | "tencent_cloud.secret_key"
    ) || key.ends_with(".api_key")
        || key.ends_with(".extra_headers")
}
pub(super) async fn defaults(core: &OpenLessBackend, scope: &Scope) -> anyhow::Result<()> {
    let Some(descriptor) = scope.descriptor() else {
        return Ok(());
    };
    let id = scope.id();
    let overwrite = scope.provider_id() == "orcarouter";
    for (key, value) in [
        (scope.endpoint_key(), &descriptor.default_endpoint),
        (scope.model_key(), &descriptor.default_model),
    ] {
        if let Some(value) = value.as_ref().filter(|v| !v.is_empty())
            && scope.keys().contains(&key)
            && (overwrite
                || read(core, id, key)
                    .await?
                    .is_none_or(|v| v.expose_secret().trim().is_empty()))
        {
            write(core, id, key, value.clone()).await?
        }
    }
    Ok(())
}

impl Workspace {
    pub(crate) fn channel_dirty(&self) -> bool {
        self.settings
            .services
            .editor
            .as_ref()
            .is_some_and(Editor::dirty)
    }
    pub(super) fn new_channel(&mut self, kind: Kind, cx: &mut Context<Self>) {
        let services = &mut self.settings.services;
        if services.mutating || services.opening || services.collapsing.is_some() {
            return;
        }
        let Some(first) = descriptors(provider(kind))
            .iter()
            .find(|d| selectable(d.provider_type.as_str()))
        else {
            return;
        };
        let preset = first.provider_type.as_str().to_owned();
        let core = self.desktop.core.clone();
        services.opening = true;
        services.opening_channel = Some(true);
        services.generation += 1;
        let epoch = services.generation;
        self.changed = std::time::Instant::now();
        self.work(
            cx,
            async move {
                let id = core
                    .create_channel(kind, preset.clone(), String::new())
                    .await?;
                let context_window = ContextWindowDraft::for_created(kind == Kind::Llm, &preset);
                let scope = Scope::Channel(
                    kind,
                    ChannelSummary {
                        id: id.clone(),
                        name: String::new(),
                        provider_type: preset,
                        enabled: false,
                        order: 0,
                        last_test: None,
                    },
                );
                let result = Editor::load(&core, scope, true, context_window).await;
                if result.is_err() {
                    let _ = core.delete_channel_if_blank(kind, id).await;
                }
                result
            },
            move |s, result, cx| s.accept_editor(epoch, result, cx),
        );
        cx.notify();
    }
    pub(super) fn open_channel(
        &mut self,
        kind: Kind,
        value: ChannelSummary,
        draft: bool,
        cx: &mut Context<Self>,
    ) {
        self.open_scope(Scope::Channel(kind, value), draft, cx)
    }
    pub(super) fn open_omni(&mut self, cx: &mut Context<Self>) {
        let id = &self.prefs.active_omni_provider;
        let provider = if descriptor(Provider::Omni, id).is_some() {
            id.clone()
        } else {
            "custom".into()
        };
        self.open_scope(Scope::Omni(provider), false, cx)
    }
    pub(super) fn open_suite(&mut self, cx: &mut Context<Self>) {
        self.open_scope(Scope::Suite, false, cx)
    }
    fn open_scope(&mut self, scope: Scope, draft: bool, cx: &mut Context<Self>) {
        self.open_scope_with_context_window(scope, draft, ContextWindowDraft::default(), cx)
    }
    fn open_scope_with_context_window(
        &mut self,
        scope: Scope,
        draft: bool,
        context_window_state: ContextWindowDraft,
        cx: &mut Context<Self>,
    ) {
        let core = self.desktop.core.clone();
        let opening_channel = scope.kind().map(|_| draft);
        let state = &mut self.settings.services;
        state.generation += 1;
        let epoch = state.generation;
        state.opening = true;
        state.opening_channel = opening_channel;
        if opening_channel.is_some() {
            self.changed = std::time::Instant::now();
        }
        self.work(
            cx,
            async move { Editor::load(&core, scope, draft, context_window_state).await },
            move |s, result, cx| s.accept_editor(epoch, result, cx),
        );
        cx.notify()
    }
    fn accept_editor(
        &mut self,
        epoch: u64,
        result: anyhow::Result<Editor>,
        cx: &mut Context<Self>,
    ) {
        let state = &mut self.settings.services;
        if state.generation != epoch {
            if let Ok(Editor {
                draft: true,
                scope: Scope::Channel(kind, value),
                ..
            }) = result
            {
                let core = self.desktop.core.clone();
                tokio::spawn(async move {
                    let _ = core.delete_channel_if_blank(kind, value.id).await;
                });
            }
            return;
        }
        let was_channel = state.opening_channel.take().is_some();
        state.opening = false;
        match result {
            Ok(editor) => {
                let watch = editor
                    .siwc
                    .as_ref()
                    .is_some_and(|s| s.state == "authorizing");
                let local = list::local(editor.scope.provider_id()) && !cfg!(target_os = "macos");
                state.editor = Some(editor);
                if local {
                    self.fetch_models(cx)
                }
                if !was_channel {
                    self.changed = std::time::Instant::now();
                }
                self.ui.refocus = true;
                if watch {
                    self.watch_sign_in(cx)
                }
            }
            Err(_) => self.toast(self.t("settings.providers.readFailed"), true, cx),
        }
    }
    pub(super) fn context_window_inherit_label(&self) -> SharedString {
        let global = self.prefs.polish_context_window_minutes;
        if global == 0 {
            self.t("settings.providers.contextWindowInheritOff")
        } else {
            self.lang.fmt(
                "settings.providers.contextWindowInherit",
                &[("minutes", global.to_string())],
            )
        }
    }
    pub(super) fn bind_channel_inputs(&mut self, w: &mut Window, cx: &mut Context<Self>) {
        let state = &mut self.settings.services;
        let generation = state.generation;
        let Some(editor) = state.editor.as_mut() else {
            return;
        };
        if !editor.fields.is_empty() {
            return;
        }
        let keys: Vec<_> = editor.saved.keys().copied().collect();
        for key in keys {
            if key == deepseek_suite::CONFIG_ACCOUNT {
                continue;
            }
            let mut initial_value = editor.saved_value(key);
            if key == "volcengine.auth_mode"
                && initial_value.is_empty()
                && editor.saved_value("volcengine.app_key").is_empty()
                && editor.saved_value("volcengine.access_key").is_empty()
            {
                initial_value = "api_key".into();
            }
            let hint = match key {
                "name" => self.lang.t("settings.channels.namePlaceholder"),
                "volcengine.resource_id" => {
                    openless_core::asr::VolcengineCredentials::default_resource_id().into()
                }
                "ark.extra_headers" | "omni.extra_headers" => {
                    self.lang.t("settings.providers.extraHeadersPlaceholder")
                }
                "ark.temperature" | "omni.temperature" => {
                    self.lang.t("settings.providers.temperaturePlaceholder")
                }
                "ark.max_tokens" => "8192".into(),
                "ark.thinking_budget" => "1024".into(),
                k if k == llm_protocol::CONTEXT_WINDOW_ACCOUNT => "1–60".into(),
                _ if key == editor.scope.endpoint_key() => editor
                    .scope
                    .descriptor()
                    .and_then(|v| v.default_endpoint.clone())
                    .unwrap_or_default()
                    .into(),
                _ if key == editor.scope.model_key() => editor
                    .scope
                    .descriptor()
                    .and_then(|v| v.default_model.clone())
                    .unwrap_or_default()
                    .into(),
                _ => SharedString::default(),
            };
            let focus_key = editor.draft
                && !editor.touched
                && initial_value.is_empty()
                && matches!(
                    key,
                    "ark.api_key" | "asr.api_key" | "xfyun.app_id" | "tencent_cloud.app_id"
                )
                && !editor.endpoint_in_form;
            let input = cx.new(|cx| {
                InputState::new(w, cx)
                    .default_value(initial_value)
                    .placeholder(hint)
                    .masked(masked(key))
            });
            cx.subscribe(&input, move |s, _, ev: &InputEvent, cx| {
                if generation != s.settings.services.generation {
                    return;
                }
                match ev {
                    InputEvent::Change => s.mark_channel_edit(key, cx),
                    InputEvent::Blur | InputEvent::PressEnter { .. } => s.flush_channel(cx),
                    _ => {}
                }
            })
            .detach();
            if focus_key {
                input.update(cx, |state, cx| state.focus(w, cx))
            }
            editor.fields.insert(key, input);
        }
        if let Err(message) = editor.validate(cx) {
            editor.problem = Some(self.lang.t(message));
            editor.advanced = true;
        }
    }
    pub(super) fn set_context_window_choice(
        &mut self,
        value: Option<String>,
        w: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let Some(editor) = self.settings.services.editor.as_mut() else {
            return;
        };
        if editor.blocked() {
            return;
        }
        let Some(field) = editor
            .fields
            .get(llm_protocol::CONTEXT_WINDOW_ACCOUNT)
            .cloned()
        else {
            return;
        };
        editor.custom_window = value.is_none();
        let Some(value) = value else {
            // Opening the custom input must not write a value or change draft ownership.
            field.update(cx, |state, cx| state.focus(w, cx));
            cx.notify();
            return;
        };
        let same = field.read(cx).value().as_ref() == value.as_str();
        if !same {
            field.update(cx, |state, cx| state.set_value(value, w, cx));
        }
        self.mark_channel_edit(llm_protocol::CONTEXT_WINDOW_ACCOUNT, cx);
    }
    pub(super) fn set_channel_field(
        &mut self,
        key: &'static str,
        value: String,
        w: &mut Window,
        cx: &mut Context<Self>,
    ) {
        if let Some(editor) = &self.settings.services.editor
            && !editor.blocked()
            && let Some(field) = editor.fields.get(key)
        {
            field.update(cx, |state, cx| state.set_value(value, w, cx));
        }
    }
    fn mark_channel_edit(&mut self, key: &'static str, cx: &mut Context<Self>) {
        let state = &mut self.settings.services;
        let Some(editor) = &mut state.editor else {
            return;
        };
        if !editor.fields.contains_key(key) {
            return;
        }
        if key == llm_protocol::CONTEXT_WINDOW_ACCOUNT {
            editor.context_window.mark_user_override();
        }
        if key == "volcengine.api_key" && editor.value("volcengine.auth_mode", cx) == "api_key" {
            editor.changes.insert("volcengine.auth_mode");
        }
        editor.touched = true;
        editor.problem = None;
        editor.test_result = None;
        editor.notice = None;
        editor.changes.insert(key);
        let generation = state.generation;
        editor.debounce = Some(cx.spawn(async move |view, cx| {
            Timer::after(Duration::from_millis(300)).await;
            let _ = view.update(cx, |s, cx| {
                if s.settings.services.generation == generation {
                    s.flush_channel(cx)
                }
            });
        }));
        cx.notify()
    }

    pub(crate) fn before_channel_change(&mut self, next: Next, cx: &mut Context<Self>) -> bool {
        let Some(editor) = self.settings.services.editor.as_mut() else {
            if self.settings.services.opening_channel.is_some() {
                if matches!(next, Next::List) {
                    self.continue_after_channel(Next::List, cx);
                    return true;
                }
                self.services_left();
            }
            return false;
        };
        if editor.pending {
            return true;
        }
        editor.next = Some(next);
        self.flush_channel(cx);
        true
    }
    pub(super) fn flush_channel(&mut self, cx: &mut Context<Self>) {
        let state = &mut self.settings.services;
        let Some(editor) = state.editor.as_mut() else {
            return;
        };
        if editor.saving || editor.pending {
            return;
        }
        if editor.changes.is_empty() {
            if matches!(editor.next, Some(Next::Test | Next::Models))
                && let Err(key) = editor.validate(cx)
            {
                editor.problem = Some(self.lang.t(key));
                editor.advanced = true;
                editor.next = None;
                cx.notify();
                return;
            }
            if let Some(action) = editor.next.take() {
                self.after_channel(action, cx)
            }
            return;
        }
        editor.debounce = None;
        if let Err(key) = editor.validate(cx) {
            editor.advanced = true;
            editor.problem = Some(self.lang.t(key));
            editor.next = None;
            cx.notify();
            return;
        }
        let scope = editor.scope.clone();
        let generation = state.generation;
        let mut updates = Vec::new();
        let changed = std::mem::take(&mut editor.changes);
        let mut desired = Values::new();
        if scope == Scope::Suite {
            let config = deepseek_suite::DeepSeekSuiteConfig {
                api_key: editor.value("suite.key", cx).trim().into(),
                voice: editor.value("suite.voice", cx),
            };
            desired.insert(
                deepseek_suite::CONFIG_ACCOUNT,
                SecretValue::new(serde_json::to_string(&config).expect("suite")),
            );
        } else {
            for &key in &changed {
                let text = if key == llm_protocol::CONTEXT_WINDOW_ACCOUNT {
                    let parsed = parse_context_window_limit(&editor.value(key, cx))
                        .expect("validated context window limit");
                    format_context_window_limit(parsed)
                } else {
                    editor.value(key, cx).trim().to_owned()
                };
                desired.insert(key, SecretValue::new(text));
            }
        }
        for (key, value) in desired {
            let original = editor.saved.get(key).map_or("", SecretValue::expose_secret);
            if value.expose_secret() != original {
                updates.push((key, SecretValue::new(original), value));
            }
        }
        editor.problem = None;
        if updates.is_empty() {
            if let Some(action) = editor.next.take() {
                self.after_channel(action, cx)
            }
            cx.notify();
            return;
        }
        editor.saving = true;
        let core = self.desktop.core.clone();
        self.work(
            cx,
            async move {
                let channel = if let Scope::Channel(kind, expected) = &scope {
                    let current = core.list_channels(*kind).await?.into_iter().find(|value| {
                        value.id == expected.id && value.provider_type == expected.provider_type
                    });
                    Some(current.ok_or_else(|| anyhow::anyhow!("Channel changed"))?)
                } else {
                    None
                };
                let mut committed = Values::new();
                for (key, before, value) in updates {
                    let actual = if key == "name" {
                        SecretValue::new(channel.as_ref().expect("channel name").name.clone())
                    } else {
                        read(&core, scope.id(), key)
                            .await?
                            .unwrap_or_else(|| SecretValue::new(""))
                    };
                    if actual.expose_secret() != value.expose_secret() {
                        anyhow::ensure!(
                            actual.expose_secret() == before.expose_secret(),
                            "Field changed"
                        );
                        if key == "name" {
                            core.rename_channel(
                                scope.kind().unwrap(),
                                scope.id().unwrap().into(),
                                value.expose_secret().to_string(),
                            )
                            .await?;
                        } else {
                            write(&core, scope.id(), key, value.expose_secret().to_string())
                                .await?;
                        }
                    }
                    committed.insert(key, value);
                }
                if let Scope::Channel(kind, value) = scope {
                    core.invalidate_channel_test(kind, value.id).await?;
                }
                Ok(committed)
            },
            move |s, result, cx| {
                let state = &mut s.settings.services;
                if state.generation != generation {
                    return;
                }
                let Some(editor) = state.editor.as_mut() else {
                    return;
                };
                editor.saving = false;
                match result {
                    Ok(values) => {
                        if let Some(raw) = values.get(deepseek_suite::CONFIG_ACCOUNT)
                            && let Ok(value) =
                                deepseek_suite::DeepSeekSuiteConfig::parse(raw.expose_secret())
                        {
                            editor
                                .saved
                                .insert("suite.key", SecretValue::new(value.api_key));
                        }
                        if let Scope::Channel(_, channel) = &mut editor.scope
                            && let Some(value) = values.get("name")
                        {
                            channel.name = value.expose_secret().to_owned();
                        }
                        editor.saved.extend(values);
                        s.flush_channel(cx);
                    }
                    Err(_) => {
                        editor.changes.extend(changed);
                        editor.debounce = None;
                        editor.next = None;
                        editor.problem = Some(s.lang.t("channelEditor.saveFailed"));
                    }
                }
            },
        );
        cx.notify();
    }
    pub(super) fn discard_channel(&mut self, w: &mut Window, cx: &mut Context<Self>) {
        self.destructive(
            self.t("desktop.discard"),
            self.t("desktop.discardHint"),
            self.t("desktop.discard"),
            w,
            cx,
            |s, _, cx| {
                s.confirmed(cx);
                if let Some(editor) = &mut s.settings.services.editor {
                    editor.changes.clear();
                    editor.next = None;
                    editor.debounce = None;
                }
                s.after_channel(Next::List, cx)
            },
        )
    }
    fn after_channel(&mut self, action: Next, cx: &mut Context<Self>) {
        let Some(editor) = self.settings.services.editor.as_mut() else {
            return;
        };
        match action {
            Next::Test => {
                let scope = editor.scope.clone();
                if let Scope::Channel(k, item) = scope {
                    self.check_channel(k, item.id, item.provider_type, cx)
                } else {
                    self.provider_request(false, cx)
                }
                return;
            }
            Next::Account(action, account) => {
                self.siwc_action(action, account, cx);
                return;
            }
            Next::Models => {
                self.provider_request(true, cx);
                return;
            }
            Next::Provider(ref id) => {
                self.change_provider(id.clone(), cx);
                return;
            }
            _ => {}
        }
        if editor.draft
            && !editor.touched
            && let Scope::Channel(kind, channel) = editor.scope.clone()
        {
            editor.pending = true;
            let core = self.desktop.core.clone();
            self.work(
                cx,
                async move { Ok(core.delete_channel_if_blank(kind, channel.id).await?) },
                move |s, result, cx| {
                    if result.is_err() {
                        s.toast(s.t("channelEditor.deleteFailed"), true, cx)
                    }
                    s.continue_after_channel(action, cx);
                },
            );
        } else {
            self.continue_after_channel(action, cx)
        }
    }
    pub(super) fn continue_after_channel(&mut self, action: Next, cx: &mut Context<Self>) {
        self.services_left();
        match action {
            Next::List => {
                self.ui.refocus = true;
                self.changed = std::time::Instant::now();
                self.services_enter(cx);
            }
            Next::Page(page) => self.go(page, cx),
            Next::Section(section, id) => self.route_settings(section, id, cx),
            Next::Quit => self.request_quit(cx),
            Next::Pipeline(mode) => self.set_pipeline(mode, cx),
            _ => {}
        }
        cx.notify()
    }
    fn change_provider(&mut self, id: String, cx: &mut Context<Self>) {
        let Some(editor) = &mut self.settings.services.editor else {
            return;
        };
        if editor.scope.provider_id() == id {
            return;
        }
        let scope = editor.scope.clone();
        let core = self.desktop.core.clone();
        editor.pending = true;
        let draft = editor.draft;
        let mut context_window = editor.context_window.clone();
        let generation = self.settings.services.generation;
        let default_name = self
            .provider_label(provider(scope.kind().unwrap_or(Kind::Asr)), &id)
            .to_string();
        self.work(
            cx,
            async move {
                let (scope, failed) = match scope {
                    Scope::Channel(kind, mut value) => {
                        let previous_limit = context_window.applied_default;
                        let switched =
                            if let Some(limit) = context_window.automatic_default(draft, kind) {
                                core.switch_llm_draft_provider(&value.id, &id, limit).await
                            } else {
                                core.set_channel_provider_type(kind, value.id.clone(), id.clone())
                                    .await
                            };
                        if switched.is_err() {
                            // A late cleanup failure can occur after the protocol
                            // was saved. Re-open its actual settings in that case.
                            if let Ok(channels) = core.list_channels(kind).await
                                && let Some(saved) = channels.into_iter().find(|c| c.id == value.id)
                            {
                                return Ok(ProviderSwitchOutcome::Switched {
                                    scope: Scope::Channel(kind, saved),
                                    failed: true,
                                    context_window,
                                });
                            }
                            return Ok(ProviderSwitchOutcome::Failed {
                                wrote_before: context_window
                                    .applied_default
                                    .filter(|n| Some(*n) != previous_limit),
                            });
                        }
                        value.provider_type = id;
                        let mut failed = false;
                        if value.name.trim().is_empty() {
                            // Give blank drafts a visible name so they survive
                            // `delete_channel_if_blank` when the user leaves.
                            if core
                                .rename_channel(kind, value.id.clone(), default_name.clone())
                                .await
                                .is_ok()
                            {
                                value.name = default_name.clone()
                            } else {
                                failed = true
                            }
                        }
                        let scope = Scope::Channel(kind, value);
                        if defaults(&core, &scope).await.is_err() {
                            failed = true;
                        }
                        (scope, failed)
                    }
                    Scope::Omni(_) => {
                        let scope = Scope::Omni(id.clone());
                        if id != "custom" && defaults(&core, &scope).await.is_err() {
                            return Ok(ProviderSwitchOutcome::Failed { wrote_before: None });
                        }
                        if core
                            .set_active_provider(ProviderSlot::Omni, id)
                            .await
                            .is_err()
                        {
                            return Ok(ProviderSwitchOutcome::Failed { wrote_before: None });
                        }
                        (scope, false)
                    }
                    Scope::Suite => unreachable!(),
                };
                Ok(ProviderSwitchOutcome::Switched {
                    scope,
                    failed,
                    context_window,
                })
            },
            move |s, result, cx| {
                if generation != s.settings.services.generation {
                    return;
                }
                match result {
                    Ok(ProviderSwitchOutcome::Switched {
                        scope,
                        failed,
                        context_window,
                    }) => {
                        if let Scope::Omni(id) = &scope {
                            s.edit("/activeOmniProvider", id.clone(), cx);
                        }
                        s.settings.services.editor = None;
                        s.open_scope_with_context_window(scope, draft, context_window, cx);
                        if failed {
                            s.toast(s.t("channelEditor.saveFailed"), true, cx)
                        }
                    }
                    Ok(ProviderSwitchOutcome::Failed { wrote_before }) => {
                        if let Some(editor) = s.settings.services.editor.as_mut() {
                            editor.pending = false;
                            if let Some(minutes) = wrote_before {
                                editor.apply_context_window_write(minutes);
                            }
                        }
                        s.toast(s.t("common.operationFailed"), true, cx)
                    }
                    Err(_) => {
                        if let Some(editor) = s.settings.services.editor.as_mut() {
                            editor.pending = false;
                        }
                        s.toast(s.t("common.operationFailed"), true, cx)
                    }
                }
            },
        );
    }
    fn provider_request(&mut self, models: bool, cx: &mut Context<Self>) {
        let Some(editor) = self.settings.services.editor.as_mut() else {
            return;
        };
        if editor.pending {
            return;
        }
        editor.pending = true;
        editor.activity = Some(if models {
            Activity::Models
        } else {
            Activity::Test
        });
        if !models {
            editor.test_result = None;
        }
        editor.notice = None;
        let provider_id = editor.scope.provider_id().to_owned();
        let request = ProviderRequest {
            kind: editor.scope.provider_kind(),
            channel_id: editor.scope.id().map(str::to_owned),
            thinking_enabled: self.prefs.llm_thinking_enabled,
        };
        let generation = self.settings.services.generation;
        let core = self.desktop.core.clone();
        let success = if provider_rules::is_realtime_omni_provider(&provider_id) {
            "settings.providers.validateSuccessRealtime"
        } else {
            "settings.providers.validateSuccessOmni"
        };
        self.work(
            cx,
            async move {
                if models {
                    if provider_id == openless_core::siwc::PROVIDER_ID {
                        let id = request.channel_id.unwrap();
                        let api = core.siwc_for_channel(&id).await?;
                        let result = api
                            .list_models(&id)
                            .await
                            .map_err(openless_core::siwc::SiwcError::into_backend)?;
                        return Ok(result.into_iter().map(|item| item.slug).collect());
                    }
                    return Ok(core.services().provider.list_models(request).await?.models);
                }
                anyhow::ensure!(
                    core.services().provider.validate(request).await?.ok,
                    "Validation failed"
                );
                Ok(Vec::new())
            },
            move |s, result, _| {
                if s.settings.services.generation != generation {
                    return;
                }
                let Some(editor) = &mut s.settings.services.editor else {
                    return;
                };
                editor.pending = false;
                editor.activity = None;
                let notice = match result {
                    Ok(items) if models => {
                        editor.models = items;
                        if editor.models.is_empty() {
                            (s.lang.t("settings.providers.modelsEmpty"), true)
                        } else {
                            (
                                s.lang
                                    .count("settings.providers.modelsLoaded", editor.models.len()),
                                false,
                            )
                        }
                    }
                    Ok(_) => (s.lang.t(success), false),
                    Err(error) => {
                        let message = if let Some(err) =
                            error.downcast_ref::<openless_core::BackendError>()
                        {
                            editor.advanced |=
                                advanced_failure(&crate::error_map::channel_test_error_code(err));
                            let detail = crate::error_map::format_provider_error(&s.lang, err);
                            if models {
                                format!("{} · {detail}", s.lang.t("desktop.fetchModelsFailed"))
                                    .into()
                            } else {
                                detail
                            }
                        } else {
                            log::warn!(
                                "[openless:provider_request] {}",
                                openless_core::BackendError::sanitize_detail(&error.to_string())
                            );
                            s.lang.t(if models {
                                "desktop.fetchModelsFailed"
                            } else {
                                "settings.providers.validateFailed"
                            })
                        };
                        (message, true)
                    }
                };
                if models {
                    editor.notice = Some(notice);
                } else {
                    editor.test_result = Some(notice);
                }
            },
        );
        cx.notify();
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn llm_scope(provider_type: &str) -> Scope {
        Scope::Channel(
            Kind::Llm,
            ChannelSummary {
                id: "ch-1".into(),
                name: String::new(),
                provider_type: provider_type.into(),
                enabled: false,
                order: 0,
                last_test: None,
            },
        )
    }

    #[::core::prelude::v1::test]
    fn failed_saves_win_over_pending_edits_and_writes() {
        for writing in [false, true] {
            for changed in [false, true] {
                assert_eq!(
                    save_status_key(true, writing, changed),
                    "settings.channels.saveFailedRetry"
                );
            }
        }
        assert_eq!(
            save_status_key(false, true, true),
            "settings.channels.saving"
        );
        assert_eq!(
            save_status_key(false, true, false),
            "settings.channels.saving"
        );
        assert_eq!(
            save_status_key(false, false, true),
            "settings.channels.savePending"
        );
        assert_eq!(
            save_status_key(false, false, false),
            "settings.channels.autoSaved"
        );
    }

    #[::core::prelude::v1::test]
    fn custom_input_opens_only_for_non_presets_or_invalid_stored_values() {
        for raw in ["", " ", "0", "1", "05", "15", "30", "60"] {
            assert!(!custom_context_window(raw), "{raw}");
        }
        for raw in ["2", "13", "59", "61", "bad"] {
            assert!(custom_context_window(raw), "{raw}");
        }
    }

    #[::core::prelude::v1::test]
    fn context_window_account_is_llm_only_and_not_masked() {
        let key = llm_protocol::CONTEXT_WINDOW_ACCOUNT;
        assert!(!masked(key));
        assert!(!llm_protocol::CONFIG_ACCOUNTS.contains(&key));
        for provider_id in [
            "ark",
            "deepseek",
            "openai",
            "gemini",
            "lmstudio",
            "tencentTokenHub",
            "custom",
            "custom_responses",
            "custom_messages",
            "codex_oauth",
            openless_core::siwc::PROVIDER_ID,
        ] {
            assert!(
                llm_scope(provider_id).keys().contains(&key),
                "missing context window key for LLM provider {provider_id}"
            );
        }
        assert!(!Scope::Omni("custom".into()).keys().contains(&key));
        assert!(!Scope::Suite.keys().contains(&key));
        let asr = Scope::Channel(
            Kind::Asr,
            ChannelSummary {
                id: "asr-1".into(),
                name: String::new(),
                provider_type: "openai-compatible".into(),
                enabled: false,
                order: 0,
                last_test: None,
            },
        );
        assert!(!asr.keys().contains(&key));
    }

    #[::core::prelude::v1::test]
    fn parse_context_window_limit_accepts_empty_zero_and_1_to_60_only() {
        assert_eq!(parse_context_window_limit(""), Ok(None));
        assert_eq!(parse_context_window_limit("   "), Ok(None));
        assert_eq!(parse_context_window_limit("0"), Ok(Some(0)));
        assert_eq!(parse_context_window_limit(" 0 "), Ok(Some(0)));
        assert_eq!(parse_context_window_limit("1"), Ok(Some(1)));
        assert_eq!(parse_context_window_limit("05"), Ok(Some(5)));
        assert_eq!(parse_context_window_limit("60"), Ok(Some(60)));
        assert_eq!(format_context_window_limit(None), "");
        assert_eq!(format_context_window_limit(Some(0)), "0");
        assert_eq!(format_context_window_limit(Some(15)), "15");

        for invalid in [
            "-1",
            "+5",
            "61",
            "100",
            "1.5",
            "10m",
            "abc",
            "٥",
            "999999999999",
        ] {
            assert_eq!(
                parse_context_window_limit(invalid),
                Err("settings.providers.contextWindowInvalid"),
                "expected invalid for {invalid:?}"
            );
        }
    }

    #[::core::prelude::v1::test]
    fn defaults_belong_only_to_new_unedited_llm_drafts() {
        let mut draft = ContextWindowDraft::for_created(true, "ark");
        assert!(draft.automatic_default(false, Kind::Llm).is_none());
        assert!(draft.automatic_default(true, Kind::Asr).is_none());
        *draft.automatic_default(true, Kind::Llm).unwrap() = Some(0);
        let mut reopened = ContextWindowDraft::on_load(true, true, "0", draft);
        assert_eq!(reopened.applied_default, Some(0));
        reopened.mark_user_override();
        for explicit in ["", "0", "15"] {
            let mut edited = ContextWindowDraft::on_load(true, true, explicit, reopened.clone());
            assert!(edited.automatic_default(true, Kind::Llm).is_none());
        }
        let auto = ContextWindowDraft::for_created(true, "custom");
        assert_eq!(
            ContextWindowDraft::on_load(true, true, "15", auto).applied_default,
            None
        );
    }

    #[::core::prelude::v1::test]
    fn primary_form_always_exposes_required_or_overridden_endpoints() {
        for id in [
            "custom",
            "custom_messages",
            "custom_responses",
            "lmstudio",
            "ollama",
            "proxy",
        ] {
            assert!(llm_scope(id).primary_endpoint(""), "{id}");
        }
        let asr = |id: &str| {
            Scope::Channel(
                Kind::Asr,
                ChannelSummary {
                    id: "asr".into(),
                    name: String::new(),
                    provider_type: id.into(),
                    enabled: true,
                    order: 0,
                    last_test: None,
                },
            )
        };
        assert!(asr("openai-compatible").primary_endpoint(""));
        assert!(Scope::Omni("custom".into()).primary_endpoint(""));
        for scope in [
            llm_scope("openai"),
            llm_scope("deepseek"),
            asr("whisper"),
            Scope::Omni("gemini".into()),
        ] {
            let descriptor = scope.descriptor().unwrap();
            assert!(!scope.primary_endpoint(""));
            assert!(!scope.primary_endpoint(descriptor.default_endpoint.as_deref().unwrap()));
            assert!(scope.primary_endpoint("http://localhost:4000/v1"));
        }
        for preset in &llm_scope("ark").descriptor().unwrap().endpoint_presets {
            assert!(!llm_scope("ark").primary_endpoint(&preset.endpoint));
        }
        for scope in [
            Scope::Suite,
            asr("apple-speech"),
            asr("volcengine"),
            asr("iflytek"),
            llm_scope("codex_oauth"),
        ] {
            assert!(!scope.primary_endpoint(""));
        }
    }

    #[::core::prelude::v1::test]
    fn authentication_is_masked_and_advanced_errors_reveal_their_controls() {
        for id in [
            "volcengine.api_key",
            "asr.api_key",
            "ark.api_key",
            "omni.api_key",
            "suite.key",
            "xfyun.api_key",
            "tencent_cloud.secret_key",
            "ark.extra_headers",
        ] {
            assert!(masked(id), "{id}");
        }
        for id in [
            "endpoint_invalid",
            "endpoint_not_found:404",
            "request_format_invalid",
            "thinking_budget_invalid",
            "protocol_header_conflict",
            "realtime_options_invalid",
        ] {
            assert!(advanced_failure(id), "{id}");
        }
        assert!(!advanced_failure("auth_failed:401"));
        assert!(!advanced_failure("model_invalid"));
        for key in ["asr.advanced_config", "omni.realtime_options"] {
            assert!(validate_options(key, "").is_ok());
            assert!(validate_options(key, "{}").is_ok());
            for raw in ["invalid", "[1]", "null", "{"] {
                assert_eq!(
                    validate_options(key, raw),
                    Err("settings.channels.optionsInvalid")
                );
            }
        }
        assert!(validate_options("omni.realtime_options", r#"{"authMode":"unknown"}"#).is_err());
        assert!(validate_options("omni.realtime_options", r#"{"authMode":"headers"}"#).is_ok());
    }
}
