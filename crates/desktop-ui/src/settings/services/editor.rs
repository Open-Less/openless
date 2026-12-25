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
    pub pending_default: Option<u32>,
    pub applied_default: Option<u32>,
}

impl ContextWindowDraft {
    pub fn on_load(
        draft: bool,
        is_llm_channel: bool,
        provider_id: &str,
        vault_value: &str,
        carried: Self,
    ) -> Self {
        if !draft || !is_llm_channel {
            return Self::default();
        }
        if carried.user_override {
            return Self {
                user_override: true,
                pending_default: None,
                applied_default: None,
            };
        }
        let vault_trimmed = vault_value.trim();
        if vault_trimmed.is_empty() {
            Self {
                user_override: false,
                pending_default: llm_protocol::default_channel_context_limit(provider_id),
                applied_default: None,
            }
        } else if carried
            .applied_default
            .is_some_and(|applied| vault_trimmed == applied.to_string())
        {
            Self {
                user_override: false,
                pending_default: None,
                applied_default: carried.applied_default,
            }
        } else {
            Self::default()
        }
    }

    pub fn initial_display_value(&self, vault_value: &str) -> String {
        if vault_value.trim().is_empty()
            && !self.user_override
            && let Some(default) = self.pending_default
        {
            return default.to_string();
        }
        vault_value.to_owned()
    }

    pub fn mark_user_override(&mut self) {
        self.user_override = true;
        self.pending_default = None;
    }

    pub fn provider_switch_vault_action(
        &self,
        draft: bool,
        is_llm_channel: bool,
        next_provider_id: &str,
        current_vault_value: &str,
    ) -> Option<Option<u32>> {
        if !draft || !is_llm_channel || self.user_override {
            return None;
        }
        let applied = self.applied_default?;
        if current_vault_value.trim() != applied.to_string() {
            return None;
        }
        let next_default = llm_protocol::default_channel_context_limit(next_provider_id);
        if next_default == Some(applied) {
            None
        } else {
            Some(next_default)
        }
    }

    pub fn default_to_persist(&self, include_default: bool) -> Option<String> {
        if include_default && !self.user_override {
            self.pending_default.map(|minutes| minutes.to_string())
        } else {
            None
        }
    }

    pub fn on_default_persisted(&mut self, value: u32) {
        if !self.user_override {
            self.pending_default = None;
            self.applied_default = Some(value);
        }
    }

    pub fn on_user_value_persisted(&mut self) {
        self.user_override = true;
        self.pending_default = None;
        self.applied_default = None;
    }
}

type Values = BTreeMap<&'static str, SecretValue>;
pub(super) struct Editor {
    pub scope: Scope,
    pub draft: bool,
    touched: bool,
    pub problem: Option<SharedString>,
    pub fields: BTreeMap<&'static str, Entity<InputState>>,
    pub models: Vec<String>,
    pub pending: bool,
    pub saving: bool,
    pub siwc: Option<openless_core::siwc::SiwcStatus>,
    pub notice: Option<(SharedString, bool)>,
    pub json_reset: Option<&'static str>,

    saved: Values,
    changes: BTreeSet<&'static str>,
    context_window: ContextWindowDraft,
    next: Option<Next>,
    debounce: Option<Task<()>>,
}
impl Editor {
    fn channel_name(&self) -> &str {
        match &self.scope {
            Scope::Channel(_, value) => &value.name,
            _ => "",
        }
    }
    fn can_persist_default(&self) -> bool {
        self.touched || !self.channel_name().trim().is_empty()
    }
    fn has_persistable_context_window_default(&self) -> bool {
        self.context_window
            .default_to_persist(self.can_persist_default())
            .is_some()
    }
    pub fn initial_input_value(&self, key: &str) -> String {
        let raw = self.saved.get(key).map_or("", SecretValue::expose_secret);
        if key == llm_protocol::CONTEXT_WINDOW_ACCOUNT {
            self.context_window.initial_display_value(raw)
        } else {
            raw.to_owned()
        }
    }
    pub fn value(&self, key: &str, cx: &App) -> String {
        self.fields
            .get(key)
            .map(|state| state.read(cx).value().to_string())
            .unwrap_or_else(|| self.initial_input_value(key))
    }
    pub fn json(&self, key: &str, cx: &App) -> serde_json::Value {
        serde_json::from_str(&self.value(key, cx)).unwrap_or_else(|_| serde_json::json!({}))
    }
    pub fn blocked(&self) -> bool {
        self.pending || self.next.is_some()
    }
    pub fn dirty(&self) -> bool {
        self.saving || !self.changes.is_empty() || self.has_persistable_context_window_default()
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
            scope.provider_id(),
            context_window_vault,
            context_window_state,
        );
        Ok(Self {
            scope,
            draft,
            touched: false,
            saved,
            siwc,
            problem: None,
            fields: Default::default(),
            models: vec![],
            pending: false,
            saving: false,
            notice: None,
            json_reset: None,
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
        for key in &self.changes {
            let text = self.value(key, cx);
            match *key {
                "ark.extra_headers" | "omni.extra_headers" if !text.trim().is_empty() => {
                    let headers = provider_rules::parse_extra_headers(&text)
                        .map_err(|_| "settings.providers.llmProtocolHeaderConflict")?;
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
        if services.mutating || services.opening {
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
                let result = Editor::load(&core, scope, true, ContextWindowDraft::default()).await;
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
        let inherit_placeholder = self.context_window_inherit_label();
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
            let initial_value = editor.initial_input_value(key);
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
                k if k == llm_protocol::CONTEXT_WINDOW_ACCOUNT => inherit_placeholder.clone(),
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
            let is_empty_name = initial_value.is_empty();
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
            if key == "name" && editor.draft && !editor.touched && is_empty_name {
                input.update(cx, |state, cx| state.focus(w, cx))
            }
            editor.fields.insert(key, input);
        }
    }
    pub(super) fn set_context_window_choice(
        &mut self,
        value: String,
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
        editor.context_window.mark_user_override();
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
        editor.touched = true;
        editor.problem = None;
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
        let include_default = !matches!(editor.next, Some(Next::Provider(_) | Next::Delete))
            && editor.can_persist_default();
        let pending_default = editor.context_window.default_to_persist(include_default);
        if editor.changes.is_empty() && pending_default.is_none() {
            if let Some(action) = editor.next.take() {
                self.after_channel(action, cx)
            }
            return;
        }
        editor.debounce = None;
        if let Err(key) = editor.validate(cx) {
            editor.problem = Some(self.lang.t(key));
            editor.next = None;
            cx.notify();
            return;
        }
        let scope = editor.scope.clone();
        let generation = state.generation;
        let mut updates = Vec::new();
        let changed = std::mem::take(&mut editor.changes);
        let wrote_context_window = changed.contains(llm_protocol::CONTEXT_WINDOW_ACCOUNT);
        let mut writing_default = None;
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
            if !wrote_context_window && let Some(default_text) = pending_default {
                writing_default = parse_context_window_limit(&default_text).ok().flatten();
                desired.insert(
                    llm_protocol::CONTEXT_WINDOW_ACCOUNT,
                    SecretValue::new(default_text),
                );
            }
        }
        for (key, value) in desired {
            let original = editor.saved.get(key).map_or("", SecretValue::expose_secret);
            if value.expose_secret() != original {
                updates.push((key, SecretValue::new(original), value));
            }
        }
        if updates.is_empty() {
            if wrote_context_window {
                editor.context_window.on_user_value_persisted();
            } else if let Some(minutes) = writing_default {
                editor.context_window.on_default_persisted(minutes);
            }
            if let Some(action) = editor.next.take() {
                self.after_channel(action, cx)
            }
            return;
        }
        editor.problem = None;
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
                        if let Scope::Channel(_, channel) = &mut editor.scope
                            && let Some(value) = values.get("name")
                        {
                            channel.name = value.expose_secret().to_owned();
                        }
                        if wrote_context_window {
                            editor.context_window.on_user_value_persisted();
                        } else if let Some(minutes) = writing_default
                            && values.contains_key(llm_protocol::CONTEXT_WINDOW_ACCOUNT)
                        {
                            editor.context_window.on_default_persisted(minutes);
                        }
                        editor.saved.extend(values);
                        s.flush_channel(cx);
                    }
                    Err(_) => {
                        editor.changes.extend(changed);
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
                    editor.context_window.pending_default = None;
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
            Next::Delete => {
                self.delete_channel_confirmed(cx);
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
    fn continue_after_channel(&mut self, action: Next, cx: &mut Context<Self>) {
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
    pub(super) fn confirm_delete_channel(&mut self, w: &mut Window, cx: &mut Context<Self>) {
        let Some(editor) = &self.settings.services.editor else {
            return;
        };
        let Scope::Channel(kind, channel) = &editor.scope else {
            return;
        };
        let name = editor.value("name", cx);
        let name = if name.trim().is_empty() {
            self.provider_label(provider(*kind), &channel.provider_type)
                .to_string()
        } else {
            name
        };
        self.destructive(
            self.t("settings.channels.delete"),
            self.lang
                .fmt("settings.channels.deleteScope", &[("name", name)]),
            self.t("settings.channels.confirmDelete"),
            w,
            cx,
            |s, _, cx| {
                s.confirmed(cx);
                if let Some(editor) = &mut s.settings.services.editor {
                    editor.changes.clear();
                }
                s.before_channel_change(Next::Delete, cx);
            },
        );
    }
    fn delete_channel_confirmed(&mut self, cx: &mut Context<Self>) {
        let Some(editor) = &mut self.settings.services.editor else {
            return;
        };
        let Scope::Channel(kind, channel) = editor.scope.clone() else {
            return;
        };
        let core = self.desktop.core.clone();
        editor.pending = true;
        self.work(
            cx,
            async move { Ok(core.delete_channel(kind, channel.id).await?) },
            |s, result, cx| match result {
                Ok(()) => {
                    s.continue_after_channel(Next::List, cx);
                    s.toast(s.t("common.deleted"), false, cx)
                }
                Err(_) => {
                    if let Some(editor) = &mut s.settings.services.editor {
                        editor.pending = false
                    }
                    s.toast(s.t("channelEditor.deleteFailed"), true, cx)
                }
            },
        );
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
                let mut failed = false;
                let scope = match scope {
                    Scope::Channel(kind, mut value) => {
                        core.set_channel_provider_type(kind, value.id.clone(), id.clone())
                            .await?;
                        value.provider_type = id;
                        if value.name.trim().is_empty() {
                            // Give blank drafts a visible name so they survive
                            // `delete_channel_if_blank` when the user leaves.
                            if core
                                .rename_channel(
                                    kind,
                                    value.id.clone(),
                                    default_name.clone(),
                                )
                                .await
                                .is_ok()
                            {
                                value.name = default_name.clone()
                            } else {
                                failed = true
                            }
                        }
                        if draft
                            && kind == Kind::Llm
                            && !context_window.user_override
                            && context_window.applied_default.is_some()
                        {
                            match read(&core, Some(&value.id), llm_protocol::CONTEXT_WINDOW_ACCOUNT)
                                .await
                            {
                                Ok(current) => {
                                    let current_vault =
                                        current.map(SecretValue::into_exposed).unwrap_or_default();
                                    if let Some(next_limit) = context_window
                                        .provider_switch_vault_action(
                                            draft,
                                            true,
                                            &value.provider_type,
                                            &current_vault,
                                        )
                                    {
                                        if write(
                                            &core,
                                            Some(&value.id),
                                            llm_protocol::CONTEXT_WINDOW_ACCOUNT,
                                            format_context_window_limit(next_limit),
                                        )
                                        .await
                                        .is_ok()
                                        {
                                            context_window.applied_default = next_limit;
                                        } else {
                                            failed = true;
                                        }
                                    }
                                }
                                Err(_) => failed = true,
                            }
                        }
                        let scope = Scope::Channel(kind, value);
                        if defaults(&core, &scope).await.is_err() {
                            failed = true;
                        }
                        scope
                    }
                    Scope::Omni(_) => {
                        let scope = Scope::Omni(id.clone());
                        if id != "custom" {
                            defaults(&core, &scope).await?
                        }
                        core.set_active_provider(ProviderSlot::Omni, id).await?;
                        scope
                    }
                    Scope::Suite => unreachable!(),
                };
                Ok((scope, failed, context_window))
            },
            move |s, result, cx| {
                if generation != s.settings.services.generation {
                    return;
                }
                match result {
                    Ok((scope, failed, context_window)) => {
                        if let Scope::Omni(id) = &scope {
                            s.edit("/activeOmniProvider", id.clone(), cx);
                        }
                        s.settings.services.editor = None;
                        s.open_scope_with_context_window(scope, draft, context_window, cx);
                        if failed {
                            s.toast(s.t("channelEditor.saveFailed"), true, cx)
                        }
                    }
                    Err(_) => {
                        if let Some(editor) = s.settings.services.editor.as_mut() {
                            editor.pending = false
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
                editor.notice = Some(notice)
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
    fn existing_channels_and_non_llm_scopes_never_receive_draft_defaults() {
        let existing =
            ContextWindowDraft::on_load(false, true, "custom", "", ContextWindowDraft::default());
        assert_eq!(existing, ContextWindowDraft::default());
        assert_eq!(existing.initial_display_value(""), "");
        assert_eq!(existing.default_to_persist(true), None);
        assert_eq!(
            existing.provider_switch_vault_action(false, true, "ark", "0"),
            None
        );

        let omni =
            ContextWindowDraft::on_load(true, false, "custom", "", ContextWindowDraft::default());
        assert_eq!(omni, ContextWindowDraft::default());
        assert_eq!(omni.default_to_persist(true), None);
    }

    #[::core::prelude::v1::test]
    fn draft_defaults_apply_without_polluting_blank_draft_or_overriding_user() {
        let default_for_custom = llm_protocol::default_channel_context_limit("custom");
        let default_for_lmstudio = llm_protocol::default_channel_context_limit("lmstudio");
        let default_for_ark = llm_protocol::default_channel_context_limit("ark");

        // Fresh custom draft displays default when vault is empty, persists only when allowed.
        let mut custom =
            ContextWindowDraft::on_load(true, true, "custom", "", ContextWindowDraft::default());
        assert_eq!(custom.pending_default, default_for_custom);
        assert_eq!(custom.applied_default, None);
        assert_eq!(
            custom.initial_display_value(""),
            default_for_custom.map_or_else(String::new, |v| v.to_string())
        );
        assert_eq!(custom.default_to_persist(false), None);
        assert_eq!(
            custom.default_to_persist(true),
            default_for_custom.map(|v| v.to_string())
        );

        // Switching back to a non-default provider before persisting restores inherit.
        let back_to_ark = ContextWindowDraft::on_load(true, true, "ark", "", custom.clone());
        assert_eq!(back_to_ark.pending_default, default_for_ark);
        assert_eq!(back_to_ark.initial_display_value(""), "");

        // After a non-blank save persists the draft default, switching back reverts the vault.
        if let Some(default_value) = default_for_custom {
            custom.on_default_persisted(default_value);
            assert_eq!(custom.pending_default, None);
            assert_eq!(custom.applied_default, Some(default_value));
            let vault_text = default_value.to_string();
            let switch_to_ark = custom.provider_switch_vault_action(true, true, "ark", &vault_text);
            if default_for_ark == Some(default_value) {
                assert_eq!(switch_to_ark, None);
            } else {
                assert_eq!(switch_to_ark, Some(default_for_ark));
            }
            if default_for_lmstudio == Some(default_value) {
                assert_eq!(
                    custom.provider_switch_vault_action(true, true, "lmstudio", &vault_text),
                    None
                );
            }
            // External vault change is left untouched.
            assert_eq!(
                custom.provider_switch_vault_action(true, true, "ark", "12"),
                None
            );
        }

        // User explicitly selecting inherit is preserved across provider switches.
        let mut explicit_inherit =
            ContextWindowDraft::on_load(true, true, "custom", "", ContextWindowDraft::default());
        explicit_inherit.mark_user_override();
        assert_eq!(explicit_inherit.pending_default, None);
        assert_eq!(explicit_inherit.default_to_persist(true), None);
        let after_switch =
            ContextWindowDraft::on_load(true, true, "lmstudio", "", explicit_inherit.clone());
        assert!(after_switch.user_override);
        assert_eq!(after_switch.pending_default, None);
        assert_eq!(after_switch.initial_display_value(""), "");
        assert_eq!(
            after_switch.provider_switch_vault_action(true, true, "ark", "0"),
            None
        );

        // User explicitly saving a number clears applied_default and stays sticky.
        let mut explicit_value = custom;
        explicit_value.on_user_value_persisted();
        assert!(explicit_value.user_override);
        assert_eq!(explicit_value.applied_default, None);
        assert_eq!(
            explicit_value.provider_switch_vault_action(true, true, "ark", "5"),
            None
        );
    }

    #[::core::prelude::v1::test]
    fn on_load_does_not_claim_unexpected_preexisting_vault_value() {
        let loaded = ContextWindowDraft::on_load(
            true,
            true,
            "custom",
            "10",
            ContextWindowDraft {
                user_override: false,
                pending_default: None,
                applied_default: Some(0),
            },
        );
        assert_eq!(loaded, ContextWindowDraft::default());
        assert_eq!(loaded.initial_display_value("10"), "10");
        assert_eq!(
            loaded.provider_switch_vault_action(true, true, "ark", "10"),
            None
        );
    }
}
