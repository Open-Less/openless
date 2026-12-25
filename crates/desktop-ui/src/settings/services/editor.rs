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
            Provider::Llm if id == openless_core::siwc::PROVIDER_ID => vec!["ark.model_id"],
            Provider::Llm if id == "codex_oauth" => vec!["ark.model_id", "ark.endpoint"],
            Provider::Llm => {
                let mut keys = vec![
                    "ark.api_key",
                    "ark.endpoint",
                    "ark.model_id",
                    "ark.extra_headers",
                    "ark.temperature",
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
    next: Option<Next>,
    debounce: Option<Task<()>>,
}
impl Editor {
    pub fn value(&self, key: &str, cx: &App) -> String {
        self.fields
            .get(key)
            .map(|state| state.read(cx).value().to_string())
            .or_else(|| self.saved.get(key).map(|v| v.expose_secret().to_owned()))
            .unwrap_or_default()
    }
    pub fn json(&self, key: &str, cx: &App) -> serde_json::Value {
        serde_json::from_str(&self.value(key, cx)).unwrap_or_else(|_| serde_json::json!({}))
    }
    pub fn blocked(&self) -> bool {
        self.pending || self.next.is_some()
    }
    pub fn dirty(&self) -> bool {
        self.saving || !self.changes.is_empty()
    }
    async fn load(core: &OpenLessBackend, scope: Scope, draft: bool) -> anyhow::Result<Self> {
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
            next: None,
            debounce: None,
        })
    }
    fn validate(&self, cx: &App) -> Result<(), &'static str> {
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
                let result = Editor::load(&core, scope, true).await;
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
            async move { Editor::load(&core, scope, draft).await },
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
    pub(super) fn bind_channel_inputs(&mut self, w: &mut Window, cx: &mut Context<Self>) {
        let state = &mut self.settings.services;
        let generation = state.generation;
        let Some(editor) = state.editor.as_mut() else {
            return;
        };
        if !editor.fields.is_empty() {
            return;
        }
        for (&key, raw) in &editor.saved {
            if key == deepseek_suite::CONFIG_ACCOUNT {
                continue;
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
            let input = cx.new(|cx| {
                InputState::new(w, cx)
                    .default_value(raw.expose_secret().to_owned())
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
            if key == "name" && editor.draft && !editor.touched && raw.expose_secret().is_empty() {
                input.update(cx, |state, cx| state.focus(w, cx))
            }
            editor.fields.insert(key, input);
        }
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
        if editor.changes.is_empty() {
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
                desired.insert(
                    key,
                    SecretValue::new(editor.value(key, cx).trim().to_owned()),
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
                Ok((scope, failed))
            },
            move |s, result, cx| {
                if generation != s.settings.services.generation {
                    return;
                }
                match result {
                    Ok((scope, failed)) => {
                        if let Scope::Omni(id) = &scope {
                            s.edit("/activeOmniProvider", id.clone(), cx);
                        }
                        s.settings.services.editor = None;
                        s.open_scope(scope, draft, cx);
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
