use egui::{self, RichText};
use serde_json::{json, Value};

mod channel_list;
mod credentials;
mod models;
mod navigation;
mod tools;
pub(crate) use navigation::models_available;

pub(crate) const MODELS: usize = 4;
pub(crate) const CONNECTIONS: usize = 5;

const STATUS: &str = "get_credentials";
const ASR: &str = "services.channels.asr";
const LLM: &str = "services.channels.llm";
const DESCRIPTORS: &str = "services.descriptors";
const INVALIDATE: &[&str] = &[
    ASR,
    LLM,
    STATUS,
    "get_settings_snapshot",
    "services.models",
    "services.check",
];

#[derive(Default)]
pub(crate) struct Services {
    kind: usize,
    add_open: bool,
    provider: String,
    name: String,
    created_before: Option<u64>,
    editor: Option<credentials::Editor>,
    tools: tools::Tools,
    mode_save: Option<u64>,
    preparing_suite: Option<u64>,
    siwc_refresh_at: f64,
    siwc_generation: u64,
    initialized: bool,
    models: models::Models,
}

pub(crate) fn pipeline(prefs: &Value) -> &'static str {
    match prefs["pipelineMode"].as_str() {
        Some("multimodal") if prefs["multimodalPipelineEnabled"] == true => "multimodal",
        Some("deepseek") => "deepseek",
        _ => "traditional",
    }
}

pub(crate) fn activate(view: &mut crate::View<'_>, mode: &str) {
    view.edit("/pipelineMode", json!(mode));
    view.edit("/multimodalPipelineEnabled", json!(true));
    view.actions.invalidate.push(STATUS);
}

impl Services {
    pub(crate) fn pending(&self) -> bool {
        self.preparing_suite.is_some()
            || self
                .editor
                .as_ref()
                .is_some_and(credentials::Editor::pending)
    }

    pub(crate) fn select(&mut self, kind: usize) {
        self.clear_sensitive();
        self.editor = None;
        self.add_open = false;
        self.provider.clear();
        self.name.clear();
        self.created_before = None;
        self.tools = tools::Tools::default();
        self.kind = kind;
        self.initialized = true;
    }

    pub(crate) fn clear_sensitive(&mut self) {
        if let Some(editor) = &mut self.editor {
            editor.clear_sensitive();
        }
    }

    pub(crate) fn connections(&self) -> bool {
        self.kind == CONNECTIONS
    }

    pub(crate) fn show(&mut self, ui: &mut egui::Ui, view: &mut crate::View<'_>) {
        self.render(ui, view, false);
    }

    pub(crate) fn setup(&mut self, ui: &mut egui::Ui, view: &mut crate::View<'_>, kind: usize) {
        if self.kind != kind || !self.initialized {
            self.select(kind);
        }
        self.render(ui, view, true);
    }

    fn render(&mut self, ui: &mut egui::Ui, view: &mut crate::View<'_>, setup: bool) {
        if !view.busy("update_setting_fields") {
            if self
                .mode_save
                .take()
                .is_some_and(|previous| view.success("update_setting_fields") > previous)
            {
                view.actions.invalidate.push(STATUS);
                ui.ctx().request_repaint();
            }
        }
        view.read(STATUS);
        if !setup {
            self.navigation(ui, view);
            if self.kind == CONNECTIONS {
                return;
            }
            if self.kind == MODELS {
                self.models.show(ui, view);
                return;
            }
        }
        let kind = self.kind_name();
        if self.kind < 3 {
            view.query(
                DESCRIPTORS,
                "list_provider_descriptors",
                json!({"kind":kind}),
            );
            if view.loading(DESCRIPTORS) {
                ui.spinner();
                return;
            }
            if !view.data(DESCRIPTORS).is_array() {
                self.retry_editor(ui, view, DESCRIPTORS);
                return;
            }
        }
        if self.kind == 3 {
            view.read("desktop_deepseek_status");
            if view.loading("desktop_deepseek_status") {
                ui.spinner();
                return;
            }
            if !view.data("desktop_deepseek_status").is_object() {
                self.retry_editor(ui, view, "desktop_deepseek_status");
                return;
            }
            if self.editor.is_none() {
                self.editor = Some(credentials::Editor::suite());
            }
            if let Some(editor) = &mut self.editor {
                editor.show(ui, view, &Value::Null);
            }
            return;
        }
        if self.kind == 2 {
            self.omni(ui, view);
            return;
        }
        let key = self.channel_key();
        view.query(key, "list_channels", json!({"kind":kind}));
        if !view.loading(key) && view.data(key).is_null() {
            self.retry_editor(ui, view, key);
            return;
        }
        if !view.loading(key)
            && self
                .created_before
                .is_some_and(|previous| view.success("create_channel") > previous)
        {
            let created = view.data("create_channel");
            if let Some(channel) = items(view.data(key)).iter().find(|channel| {
                created.is_string()
                    && &channel["id"] == created
                    && string(channel, "providerType") == self.provider
            }) {
                let preset = descriptor(view.data(DESCRIPTORS), &self.provider);
                if !preset.is_null() && self.editor.is_none() {
                    self.editor = Some(credentials::Editor::channel(kind, channel, preset));
                    self.tools = tools::Tools::default();
                }
            }
            self.created_before = None;
            self.add_open = false;
            self.name.clear();
        }
        if self.editor.is_some()
            && !self.pending()
            && ui.button(view.t("settings.channels.backToList")).clicked()
        {
            self.clear_sensitive();
            self.editor = None;
            self.tools = tools::Tools::default();
            return;
        }
        let mut siwc_channel = None;
        if let Some(editor) = &mut self.editor {
            let channel = items(view.data(key))
                .iter()
                .find(|channel| string(channel, "id") == editor.provider);
            if let Some(channel) = channel {
                let descriptor =
                    descriptor(view.data(DESCRIPTORS), string(channel, "providerType"));
                if descriptor.is_null() {
                    self.retry_editor(ui, view, DESCRIPTORS);
                    return;
                }
                if editor.provider_type != string(channel, "providerType") {
                    if editor.pending() {
                        self.retry_editor(ui, view, key);
                        return;
                    }
                    *editor = credentials::Editor::channel(kind, channel, descriptor);
                    self.tools = tools::Tools::default();
                }
                let changing = view.busy("set_channel_provider_type") || view.loading(key);
                let editable = !changing
                    && !editor.pending()
                    && !view.loading("services.check")
                    && !view.loading("services.models");
                ui.add_enabled_ui(editable, |ui| {
                    ui.label(view.t("settings.channels.providerLabel"));
                    egui::ComboBox::from_id_salt("channel-provider")
                        .selected_text(provider_label(descriptor, &editor.provider_type, view))
                        .width(ui.available_width())
                        .show_ui(ui, |ui| {
                            for preset in items(view.data(DESCRIPTORS)).iter().filter(|item| available(item)) {
                                let provider = string(preset, "providerType");
                                let label = provider_label(preset, provider, view);
                                let selected = provider == editor.provider_type;
                                if ui.selectable_label(selected, label.as_str()).clicked() && !selected {
                                    view.confirm(
                                        format!("{} · {label}",view.t("settings.channels.providerLabel")),
                                        "set_channel_provider_type",
                                        json!({"kind":kind,"id":channel["id"],"providerType":provider}),
                                        INVALIDATE,
                                    );
                                }
                            }
                        });
                });
                ui.add_enabled_ui(!changing, |ui| editor.show(ui, view, descriptor));
                if !setup
                    && kind == "asr"
                    && models::supported(view)
                    && matches!(
                        editor.provider_type.as_str(),
                        "sherpa-onnx-local" | "foundry-local-whisper"
                    )
                {
                    let foundry = editor.provider_type == "foundry-local-whisper";
                    let manage = ui
                        .add_enabled_ui(!changing && !editor.pending(), |ui| {
                            self.models.picker(ui, view, foundry)
                        })
                        .inner;
                    if manage {
                        self.select(MODELS);
                        ui.ctx().request_repaint();
                    }
                    return;
                }
                self.tools.show(
                    ui,
                    view,
                    kind,
                    Some(string(channel, "id")),
                    descriptor,
                    changing || editor.pending(),
                );
                if !changing && string(descriptor, "authRequirement") == "siwc" {
                    siwc_channel = Some(string(channel, "id"));
                }
            } else if !view.loading(key) {
                if editor.pending() {
                    self.retry_editor(ui, view, key);
                    return;
                }
                self.clear_sensitive();
                self.editor = None;
            } else {
                loading(ui, view, key);
            }
            if let Some(channel) = siwc_channel {
                self.siwc(ui, view, channel);
            }
            return;
        }
        let can_add =
            !view.busy("create_channel") && items(view.data(DESCRIPTORS)).iter().any(available);
        if channel_list::heading(ui, view, kind, can_add) {
            self.add_open = !self.add_open;
        }
        if self.add_open {
            ui.add_enabled_ui(!view.busy("create_channel"), |ui| self.add(ui, view));
        }
        let channels = items(view.data(key));
        if channels.is_empty() && !self.add_open {
            if view.loading(key) {
                ui.spinner();
            } else if channel_list::empty(ui, view, kind, can_add) {
                self.add_open = true;
            }
        }
        let active = view.prefs()[if self.kind == 0 {
            "activeAsrProvider"
        } else {
            "activeLlmProvider"
        }]
        .as_str()
        .unwrap_or_default();
        for (index, channel) in channels.iter().enumerate() {
            let id = string(channel, "id");
            ui.push_id(id, |ui| {
                channel_list::channel(ui, id == active, |ui| {
                    let descriptor =
                        descriptor(view.data(DESCRIPTORS), string(channel, "providerType"));
                    let label = provider_label(descriptor, string(channel, "providerType"), view);
                    let name = string(channel, "name");
                    ui.horizontal_wrapped(|ui| {
                        ui.label(
                            RichText::new(if name.is_empty() { &label } else { name }).strong(),
                        );
                        if !name.is_empty() {
                            ui.weak(&label);
                        }
                        if string(channel, "id") == active {
                            ui.weak(view.t("settings.channels.current"));
                        }
                    });
                    test_status(ui, view, &channel["lastTest"]);
                    ui.horizontal_wrapped(|ui| {
                        let mut enabled = boolean(channel, "enabled");
                        if ui
                            .add_enabled(
                                !view.busy("set_channel_enabled"),
                                egui::Checkbox::new(
                                    &mut enabled,
                                    view.t("settings.channels.enabled"),
                                ),
                            )
                            .changed()
                        {
                            view.run(
                                "set_channel_enabled",
                                json!({"kind":kind,"id":channel["id"],"enabled":enabled}),
                                INVALIDATE,
                            );
                        }
                        let activate = if self.kind == 0 {
                            "set_active_asr_provider"
                        } else {
                            "set_active_llm_provider"
                        };
                        if button(
                            ui,
                            view,
                            activate,
                            "style.pack.activate",
                            enabled && string(channel, "id") != active,
                        ) {
                            view.run(activate, json!({"provider":channel["id"]}), INVALIDATE);
                        }
                        if ui.button(view.t("settings.channels.edit")).clicked()
                            && !descriptor.is_null()
                        {
                            self.editor =
                                Some(credentials::Editor::channel(kind, channel, descriptor));
                            self.tools = tools::Tools::default();
                        }
                        if button(ui, view, "delete_channel", "settings.channels.delete", true) {
                            view.confirm(
                                view.t("settings.channels.deleteScope").replace(
                                    "{{name}}",
                                    if name.is_empty() { &label } else { name },
                                ),
                                "delete_channel",
                                json!({"kind":kind,"id":channel["id"]}),
                                INVALIDATE,
                            );
                        }
                        for (direction, offset) in [("↑", -1_isize), ("↓", 1_isize)] {
                            let destination = index
                                .checked_add_signed(offset)
                                .filter(|destination| *destination < channels.len());
                            if ui
                                .add_enabled(
                                    destination.is_some() && !view.busy("reorder_channels"),
                                    egui::Button::new(direction),
                                )
                                .on_hover_text(view.t("settings.channels.orderHint"))
                                .clicked()
                            {
                                let mut identifiers: Vec<&str> = channels
                                    .iter()
                                    .map(|channel| string(channel, "id"))
                                    .collect();
                                if let Some(destination) = destination {
                                    identifiers.swap(index, destination);
                                }
                                view.run(
                                    "reorder_channels",
                                    json!({"kind":kind,"ids":identifiers}),
                                    INVALIDATE,
                                );
                            }
                        }
                    });
                });
            });
        }
        self.channel_failover(ui, view, kind, &channels, active);
        ui.add_space(38.0);
        ui.label(
            RichText::new(view.t("settings.providers.credentialStorageNotice"))
                .size(12.0)
                .line_height(Some(19.2))
                .weak(),
        );
    }

    fn channel_failover(
        &self,
        ui: &mut egui::Ui,
        view: &mut crate::View<'_>,
        kind: &str,
        channels: &[Value],
        active: &str,
    ) {
        let mode = pipeline(view.prefs());
        if mode == "deepseek" || mode == "multimodal" {
            return;
        }
        let field = if kind == "asr" {
            "asrFailoverChannels"
        } else {
            "llmFailoverChannels"
        };
        let pointer = if kind == "asr" {
            "/asrFailoverChannels"
        } else {
            "/llmFailoverChannels"
        };
        let approvals = view.prefs()[field]
            .as_array()
            .cloned()
            .unwrap_or_default();
        let descriptors = items(view.data(DESCRIPTORS));
        let choices = openless_desktop_bridge::failover::backup_choices(
            kind,
            channels,
            (!active.is_empty()).then_some(active),
            &descriptors,
            &approvals,
        );
        if choices.is_empty() {
            return;
        }
        let approved_count = choices.iter().filter(|c| c.approved).count();
        let title = view
            .t("settings.channels.failoverTitle")
            .replace("{{n}}", &approved_count.to_string());
        let desc = view.t(if kind == "asr" {
            "settings.channels.failoverAsr"
        } else {
            "settings.channels.failoverLlm"
        });
        ui.add_space(12.0);
        egui::CollapsingHeader::new(RichText::new(title).size(13.0))
            .id_salt(("channel-failover", kind))
            .show(ui, |ui| {
                ui.label(RichText::new(desc).size(12.0).weak());
                ui.add_space(6.0);
                let busy = view.busy("update_setting_fields");
                for choice in &choices {
                    let descriptor = descriptor(view.data(DESCRIPTORS), &choice.provider_type);
                    let display = if choice.name.is_empty() {
                        provider_label(descriptor, &choice.provider_type, view)
                    } else {
                        choice.name.clone()
                    };
                    let mut checked = choice.approved;
                    let label = format!("{}. {display}", choice.rank);
                    if ui
                        .add_enabled(!busy, egui::Checkbox::new(&mut checked, label))
                        .changed()
                    {
                        let updated = openless_desktop_bridge::failover::approve_backup(
                            &approvals,
                            &choice.id,
                            &choice.provider_type,
                            checked,
                        );
                        view.edit(pointer, Value::Array(updated));
                    }
                }
            });
    }

    fn retry_editor(&mut self, ui: &mut egui::Ui, view: &mut crate::View<'_>, key: &'static str) {
        if ui.button(view.t("common.retry")).clicked() {
            view.actions.invalidate.push(key);
        }
        if self.pending() && ui.button(view.t("common.cancel")).clicked() {
            self.select(self.kind);
        }
    }

    fn add(&mut self, ui: &mut egui::Ui, view: &mut crate::View<'_>) {
        panel(ui, |ui| {
            ui.strong(view.t("settings.channels.createTitle"));
            let descriptors = items(view.data(DESCRIPTORS));
            egui::ComboBox::from_id_salt("services.add.provider")
                .selected_text(provider_label(
                    descriptor(view.data(DESCRIPTORS), &self.provider),
                    &self.provider,
                    view,
                ))
                .width(ui.available_width())
                .show_ui(ui, |ui| {
                    for descriptor in descriptors
                        .iter()
                        .filter(|descriptor| available(descriptor))
                    {
                        ui.selectable_value(
                            &mut self.provider,
                            string(descriptor, "providerType").to_owned(),
                            provider_label(descriptor, string(descriptor, "providerType"), view),
                        );
                    }
                });
            ui.add(
                egui::TextEdit::singleline(&mut self.name)
                    .hint_text(view.t("settings.channels.namePlaceholder"))
                    .desired_width(f32::INFINITY),
            );
            if button(
                ui,
                view,
                "create_channel",
                "settings.channels.create",
                !view.loading(self.channel_key())
                    && descriptors.iter().any(|descriptor| {
                        string(descriptor, "providerType") == self.provider && available(descriptor)
                    }),
            ) {
                self.created_before = Some(view.success("create_channel"));
                view.run("create_channel", json!({"kind":self.kind_name(),"providerType":self.provider,"name":self.name.trim()}), INVALIDATE);
            }
        });
    }

    fn omni(&mut self, ui: &mut egui::Ui, view: &mut crate::View<'_>) {
        let current = view.prefs()["activeOmniProvider"]
            .as_str()
            .unwrap_or_default();
        let mut selected = self
            .editor
            .as_ref()
            .map(|editor| editor.provider.as_str())
            .unwrap_or(current)
            .to_owned();
        ui.add_enabled_ui(!self.pending(), |ui| {
            egui::ComboBox::from_id_salt("services.omni.provider")
                .selected_text(provider_label(
                    descriptor(view.data(DESCRIPTORS), &selected),
                    &selected,
                    view,
                ))
                .width(ui.available_width())
                .show_ui(ui, |ui| {
                    for descriptor in items(view.data(DESCRIPTORS)) {
                        ui.selectable_value(
                            &mut selected,
                            string(descriptor, "providerType").to_owned(),
                            provider_label(descriptor, string(descriptor, "providerType"), view),
                        );
                    }
                });
        });
        let descriptor = descriptor(view.data(DESCRIPTORS), &selected);
        if descriptor.is_null() {
            self.retry_editor(ui, view, DESCRIPTORS);
            return;
        }
        if self
            .editor
            .as_ref()
            .is_none_or(|editor| editor.provider != selected)
        {
            self.clear_sensitive();
            self.editor = Some(credentials::Editor::omni(&selected, descriptor));
            self.tools = tools::Tools::default();
        }
        if button(
            ui,
            view,
            "set_active_omni_provider",
            "style.pack.activate",
            selected != current && !self.pending(),
        ) {
            view.run(
                "set_active_omni_provider",
                json!({"provider":selected}),
                INVALIDATE,
            );
        }
        if let Some(editor) = &mut self.editor {
            editor.show(ui, view, descriptor);
            self.tools.show(
                ui,
                view,
                "omni",
                Some(&selected),
                descriptor,
                editor.has_input(),
            );
        }
    }

    fn siwc(&mut self, ui: &mut egui::Ui, view: &mut crate::View<'_>, channel: &str) {
        const KEY: &str = "services.siwc";
        let now = ui.input(|input| input.time);
        let status = view.data(KEY);
        if string(status, "state") == "authorizing"
            && now >= self.siwc_refresh_at
            && !view.loading(KEY)
        {
            self.siwc_generation += 1;
            self.siwc_refresh_at = now + 1.0;
        }
        view.query(
            KEY,
            "siwc_status",
            json!({"channelId":channel,"generation":self.siwc_generation}),
        );
        if view.loading(KEY) {
            ui.spinner();
            return;
        }
        panel(ui, |ui| {
            if let Some(label) = view.localized(&format!("siwc.states.{}", string(status, "state")))
            {
                ui.strong(label);
            }
            ui.horizontal_wrapped(|ui| {
                for (action, label) in [
                    ("sign_in", "siwc.reauthorize"),
                    ("add_account", "siwc.addAccount"),
                    ("enable_usage", "siwc.enableUsage"),
                    ("cancel", "siwc.cancel"),
                    ("retry", "siwc.retry"),
                ] {
                    let applicable = match action {
                        "cancel" => string(status, "state") == "authorizing",
                        "enable_usage" => string(status, "state") == "usage_disabled",
                        "retry" => string(status, "state") == "usage_limited",
                        "add_account" => {
                            string(status, "state") != "authorizing"
                                && !items(&status["accounts"]).is_empty()
                        }
                        _ => string(status, "state") != "authorizing",
                    };
                    if !applicable {
                        continue;
                    }
                    if button(ui, view, "siwc_action", label, true) {
                        view.run(
                            "siwc_action",
                            json!({"channelId":channel,"action":action,"registrationId":null}),
                            &[KEY, STATUS, LLM, "services.siwc.models"],
                        );
                    }
                }
                if button(
                    ui,
                    view,
                    "siwc_action",
                    "siwc.disconnect",
                    !status["account"].is_null(),
                ) {
                    view.confirm(
                        view.t("siwc.disconnect").to_owned(),
                        "siwc_action",
                        json!({"channelId":channel,"action":"disconnect","registrationId":null}),
                        &[KEY, STATUS, LLM, "services.siwc.models"],
                    );
                }
            });
            for account in items(&status["accounts"]) {
                if ui
                    .add_enabled(
                        !view.busy("siwc_action"),
                        egui::Button::new(string(account, "label"))
                            .selected(account["id"] == status["account"]["id"]),
                    )
                    .clicked()
                {
                    view.run("siwc_action", json!({"channelId":channel,"action":"select","registrationId":account["id"]}), &[KEY, STATUS, LLM, "services.siwc.models"]);
                }
            }
            if string(status, "state") == "connected" {
                view.query(
                    "services.siwc.models",
                    "siwc_models",
                    json!({"channelId":channel}),
                );
                if view.loading("services.siwc.models") {
                    ui.spinner();
                } else {
                    egui::CollapsingHeader::new(view.t("settings.channels.availableModels")).show(ui, |ui| {
                        for model in items(view.data("services.siwc.models")) {
                            if ui.add_enabled(!view.busy("set_credential"), egui::Button::new(string(model, "slug")).wrap()).clicked() {
                                view.run("set_credential", json!({"account":"ark.model_id","provider":channel,"value":model["slug"]}), INVALIDATE);
                            }
                        }
                    });
                }
            }
        });
        if string(status, "state") == "authorizing" {
            ui.ctx()
                .request_repaint_after(std::time::Duration::from_secs(1));
        }
    }

    fn kind_name(&self) -> &'static str {
        match self.kind {
            0 => "asr",
            1 => "llm",
            _ => "omni",
        }
    }
    fn channel_key(&self) -> &'static str {
        if self.kind == 0 {
            ASR
        } else {
            LLM
        }
    }
}

fn string<'value>(value: &'value Value, key: &str) -> &'value str {
    value[key].as_str().unwrap_or_default()
}
fn boolean(value: &Value, key: &str) -> bool {
    value[key].as_bool().unwrap_or(false)
}
fn items(value: &Value) -> &[Value] {
    value.as_array().map(Vec::as_slice).unwrap_or_default()
}
fn descriptor<'value>(catalog: &'value Value, provider: &str) -> &'value Value {
    items(catalog)
        .iter()
        .find(|descriptor| string(descriptor, "providerType") == provider)
        .unwrap_or(&Value::Null)
}
fn provider_label(descriptor: &Value, fallback: &str, view: &crate::View<'_>) -> String {
    let key = format!(
        "settings.providers.presets.{}",
        string(descriptor, "labelKey")
    );
    view.localized(&key).unwrap_or(fallback).to_owned()
}
fn panel(ui: &mut egui::Ui, content: impl FnOnce(&mut egui::Ui)) {
    egui::Frame::group(ui.style())
        .inner_margin(12.0)
        .show(ui, |ui| {
            ui.set_width(ui.available_width());
            content(ui);
        });
}
fn button(
    ui: &mut egui::Ui,
    view: &crate::View<'_>,
    command: &str,
    label: &'static str,
    enabled: bool,
) -> bool {
    ui.add_enabled(
        enabled && !view.busy(command),
        egui::Button::new(view.t(label)).wrap(),
    )
    .clicked()
}
fn loading(ui: &mut egui::Ui, view: &crate::View<'_>, key: &str) {
    if view.loading(key) {
        ui.spinner();
        ui.weak(view.t("common.loading"));
    } else {
        ui.weak(view.t("settings.channels.empty"));
    }
}
fn test_status(ui: &mut egui::Ui, view: &crate::View<'_>, test: &Value) {
    ui.weak(view.t(if test.is_null() {
        "settings.channels.notVerified"
    } else if boolean(test, "ok") {
        "settings.channels.passed"
    } else {
        "settings.channels.failedPlain"
    }));
    if let Some(latency) = test["latencyMs"].as_u64() {
        ui.weak(
            view.t("settings.channels.elapsed")
                .replace("{{ms}}", &latency.to_string()),
        );
    }
}
fn available(descriptor: &Value) -> bool {
    let provider = string(descriptor, "providerType");
    if provider.starts_with("experimental-")
        || matches!(
            provider,
            "local-qwen3" | "bailian-qwen3-realtime" | "bailian-fun-asr-flash"
        )
    {
        return false;
    }
    if cfg!(target_os = "macos")
        && matches!(
            provider,
            "local-qwen3-mlx" | "local-qwen3-c" | "local-whisper" | "apple-whisper"
        )
    {
        return false;
    }
    match provider {
        "apple-speech" => cfg!(target_os = "macos"),
        "foundry-local-whisper" => cfg!(target_os = "windows"),
        _ => true,
    }
}
