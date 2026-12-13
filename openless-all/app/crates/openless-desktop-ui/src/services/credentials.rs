use super::*;

struct Field {
    account: &'static str,
    label: &'static str,
    secret: bool,
    hint: String,
    choices: Vec<String>,
}

pub(super) struct Editor {
    pub(super) provider: String,
    pub(super) provider_type: String,
    kind: &'static str,
    name: String,
    original_name: String,
    fields: Vec<Field>,
    selected: usize,
    input: String,
    drafts: std::collections::BTreeMap<usize, String>,
    saved: bool,
    save_before: Option<u64>,
    suite_voice: bool,
    saved_voice: bool,
    suite_revision: u64,
    rename_before: Option<u64>,
    submitted_name: String,
}

impl Editor {
    pub(super) fn channel(kind: &'static str, channel: &Value, descriptor: &Value) -> Self {
        Self::new(
            kind,
            string(channel, "id"),
            string(channel, "providerType"),
            string(channel, "name"),
            descriptor,
        )
    }

    pub(super) fn omni(provider: &str, descriptor: &Value) -> Self {
        Self::new("omni", provider, provider, "", descriptor)
    }

    pub(super) fn suite() -> Self {
        Self::new("deepseek", "", "deepseek", "", &Value::Null)
    }

    fn new(
        kind: &'static str,
        provider: &str,
        provider_type: &str,
        name: &str,
        descriptor: &Value,
    ) -> Self {
        Self {
            provider: provider.to_owned(),
            provider_type: provider_type.to_owned(),
            kind,
            name: name.to_owned(),
            original_name: name.to_owned(),
            fields: fields(kind, descriptor),
            selected: 0,
            input: String::new(),
            drafts: Default::default(),
            saved: false,
            save_before: None,
            suite_voice: false,
            saved_voice: false,
            suite_revision: 0,
            rename_before: None,
            submitted_name: String::new(),
        }
    }

    pub(super) fn has_input(&self) -> bool {
        !self.input.is_empty() || !self.drafts.is_empty()
    }

    pub(super) fn pending(&self) -> bool {
        self.has_input()
            || self.saved_voice != self.suite_voice
            || self.name != self.original_name
            || self.save_before.is_some()
            || self.rename_before.is_some()
    }

    pub(super) fn clear_sensitive(&mut self) {
        wipe(&mut self.input);
        for value in self.drafts.values_mut() {
            wipe(value);
        }
        self.drafts.clear();
    }

    pub(super) fn show(
        &mut self,
        ui: &mut egui::Ui,
        view: &mut crate::View<'_>,
        descriptor: &Value,
    ) {
        let native_suite = self.kind == "deepseek";
        let save_command = if native_suite {
            "desktop_deepseek_save"
        } else {
            "set_credential"
        };
        if native_suite && self.suite_revision != view.revision("desktop_deepseek_status") {
            self.suite_revision = view.revision("desktop_deepseek_status");
            if self.saved_voice == self.suite_voice || self.save_before.is_some() {
                self.suite_voice = view.data("desktop_deepseek_status")["voice"] == "tide";
            }
            self.saved_voice = view.data("desktop_deepseek_status")["voice"] == "tide";
        }
        if let Some(previous) = self.rename_before {
            if !view.busy("rename_channel") {
                if view.success("rename_channel") > previous {
                    self.original_name.clone_from(&self.submitted_name);
                    self.name.clone_from(&self.submitted_name);
                }
                self.rename_before = None;
            }
        }
        if let Some(previous) = self.save_before {
            if !view.busy(save_command) {
                self.saved = view.success(save_command) > previous;
                if self.saved {
                    self.saved_voice = self.suite_voice;
                    wipe(&mut self.input);
                }
                self.save_before = None;
            }
        }
        if self.pending() {
            ui.horizontal_wrapped(|ui| {
                ui.strong(view.t("style.pack.unsaved"));
                if ui
                    .add_enabled(
                        self.save_before.is_none() && self.rename_before.is_none(),
                        egui::Button::new(view.t("common.cancel")),
                    )
                    .clicked()
                {
                    self.clear_sensitive();
                    self.suite_voice = self.saved_voice;
                    self.name.clone_from(&self.original_name);
                    self.saved = false;
                }
            });
        }
        let enabled =
            self.rename_before.is_none() && self.save_before.is_none() && !view.busy(save_command);
        if native_suite {
            ui.add_enabled_ui(enabled, |ui| self.suite_form(ui, view));
            return;
        }
        ui.add_enabled_ui(enabled, |ui| self.form(ui, view, descriptor));
    }

    fn suite_form(&mut self, ui: &mut egui::Ui, view: &mut crate::View<'_>) {
        const SAVE: &str = "desktop_deepseek_save";
        const REFRESH: &[&str] = &["desktop_deepseek_status", STATUS, "get_settings_snapshot"];
        let configured = view.data("desktop_deepseek_status")["configured"] == true;
        ui.add_space(18.0);
        panel(ui, |ui| {
            ui.strong("DeepSeek API Key");
            let mut output = egui::TextEdit::singleline(&mut self.input)
                .password(true)
                .hint_text(if configured {
                    "••••••••"
                } else {
                    "sk-…"
                })
                .desired_width(ui.available_width().min(400.0))
                .char_limit(16384)
                .show(ui);
            output.state.clear_undoer();
            output.state.store(ui.ctx(), output.response.id);
            let chinese = view.locale.starts_with("zh");
            let previous = self.suite_voice;
            ui.horizontal_wrapped(|ui| {
                ui.label(if chinese { "朗读音色" } else { "Voice" });
                ui.selectable_value(
                    &mut self.suite_voice,
                    false,
                    if chinese {
                        "海星 · 女声"
                    } else {
                        "Stella"
                    },
                );
                ui.selectable_value(
                    &mut self.suite_voice,
                    true,
                    if chinese { "暗潮 · 男声" } else { "Tide" },
                );
            });
            if output.response.changed() || previous != self.suite_voice {
                self.saved = false;
            }
            ui.horizontal_wrapped(|ui| {
                let key = self.input.trim();
                let valid = !key.is_empty()
                    || (configured
                        && self.input.is_empty()
                        && self.suite_voice != self.saved_voice);
                if button(ui, view, SAVE, "style.pack.save", valid) {
                    self.save_before = Some(view.success(SAVE));
                    let mut args = json!({"voice":if self.suite_voice {"tide"} else {"stella"}});
                    if !key.is_empty() {
                        args["apiKey"] = json!(key);
                    }
                    view.run(SAVE, args, REFRESH);
                }
                if configured && button(ui, view, SAVE, "common.clear", !self.pending()) {
                    self.saved = false;
                    view.confirm(
                        format!("{} · DeepSeek API Key", view.t("common.clear")),
                        SAVE,
                        json!({"clear":true}),
                        REFRESH,
                    );
                }
                if self.saved {
                    ui.weak(view.t("common.saved"));
                }
            });
        });
    }

    fn form(&mut self, ui: &mut egui::Ui, view: &mut crate::View<'_>, descriptor: &Value) {
        if self.kind == "asr" || self.kind == "llm" {
            panel(ui, |ui| {
                ui.label(view.t("settings.channels.nameLabel"));
                ui.add(egui::TextEdit::singleline(&mut self.name).desired_width(f32::INFINITY));
                if button(
                    ui,
                    view,
                    "rename_channel",
                    "style.pack.save",
                    self.name != self.original_name && !view.loading("services.check"),
                ) {
                    self.rename_before = Some(view.success("rename_channel"));
                    self.submitted_name = self.name.trim().to_owned();
                    view.run(
                        "rename_channel",
                        json!({"kind":self.kind,"id":self.provider,"name":self.name.trim()}),
                        &[ASR, LLM],
                    );
                }
            });
        }
        if self.fields.is_empty() {
            ui.weak(view.t(match string(descriptor, "authRequirement") {
                "o_auth" => "settings.providers.codexOAuthNotice",
                "siwc" => "siwc.description",
                _ => "settings.providers.localEngineNoCredentials",
            }));
            if string(descriptor, "authRequirement") == "none" {
                ui.weak(view.t("settings.channels.localEngineModelHint"));
            }
            return;
        }
        panel(ui, |ui| {
            ui.strong(view.t("settings.channels.connectionTitle"));
            let previous = self.selected;
            egui::ComboBox::from_id_salt("services.credential.account")
                .width(ui.available_width())
                .selected_text(view.t(self.fields[self.selected].label))
                .show_ui(ui, |ui| {
                    for (index, field) in self.fields.iter().enumerate() {
                        let mut label = view.t(field.label).to_owned();
                        if self.drafts.contains_key(&index)
                            || (index == previous && !self.input.is_empty())
                        {
                            label.push_str(" •");
                        }
                        ui.selectable_value(&mut self.selected, index, label);
                    }
                });
            if previous != self.selected {
                if !self.input.is_empty() {
                    self.drafts
                        .insert(previous, std::mem::take(&mut self.input));
                }
                self.input = self.drafts.remove(&self.selected).unwrap_or_default();
                self.saved = false;
            }
            let field = &self.fields[self.selected];
            ui.label(view.t(field.label));
            let input_id =
                ui.make_persistent_id(("services.credential.input", &self.provider, field.account));
            let mut output = egui::TextEdit::singleline(&mut self.input)
                .id(input_id)
                .password(field.secret)
                .char_limit(16384)
                .hint_text(&field.hint)
                .desired_width(f32::INFINITY)
                .show(ui);
            output.state.clear_undoer();
            output.state.store(ui.ctx(), output.response.id);
            if output.response.changed() {
                self.saved = false;
            }
            let mut picked = None;
            if !field.choices.is_empty() {
                egui::ComboBox::from_id_salt("services.credential.presets")
                    .width(ui.available_width())
                    .selected_text(view.t("settings.providers.presetListLabel"))
                    .show_ui(ui, |ui| {
                        for choice in &field.choices {
                            if ui.selectable_label(false, choice).clicked() {
                                picked = Some(choice.clone());
                            }
                        }
                    });
            }
            if let Some(picked) = picked {
                wipe(&mut self.input);
                self.input = picked;
                self.saved = false;
            }
            let value = self.input.trim();
            let valid = match field.account {
                "ark.temperature" | "omni.temperature" => value
                    .parse::<f64>()
                    .is_ok_and(|value| (0.0..=2.0).contains(&value)),
                "ark.max_tokens" => value.parse::<u32>().is_ok_and(|limit| limit > 0),
                "ark.thinking_budget" => value.parse::<u32>().is_ok_and(|limit| limit >= 1024),
                "ark.messages_thinking"
                | "ark.service_tier"
                | "volcengine.service"
                | "volcengine.auth_mode" => field.choices.iter().any(|choice| choice == value),
                "ark.request_format" => {
                    matches!(value, "chat_completions" | "responses" | "messages")
                }
                "omni.realtime_options" => {
                    serde_json::from_str::<Value>(value).is_ok_and(|options| options.is_object())
                }
                _ => true,
            };
            if !value.is_empty() && !valid {
                let error = match field.account {
                    "ark.thinking_budget" => "settings.providers.llmThinkingBudgetInvalid",
                    "ark.max_tokens" => "settings.providers.llmTokenLimitInvalid",
                    "ark.request_format" => "settings.providers.llmRequestFormatInvalid",
                    "ark.messages_thinking" => "settings.providers.llmThinkingModeInvalid",
                    "ark.service_tier" => "settings.providers.llmServiceTierInvalid",
                    "ark.temperature" | "omni.temperature" => {
                        "settings.providers.temperaturePlaceholder"
                    }
                    _ => "common.operationFailed",
                };
                ui.colored_label(ui.visuals().error_fg_color, view.t(error));
            }
            let mut save = false;
            let mut clear = false;
            ui.horizontal_wrapped(|ui| {
                save = button(
                    ui,
                    view,
                    "set_credential",
                    "style.pack.save",
                    valid && !self.input.trim().is_empty() && !view.loading("services.check"),
                );
                clear = button(
                    ui,
                    view,
                    "set_credential",
                    "common.clear",
                    !self.has_input() && !view.loading("services.check"),
                );
                if self.saved {
                    ui.weak(view.t("common.saved"));
                }
            });
            if save {
                self.save_before = Some(view.success("set_credential"));
                let value = self.input.trim().to_owned();
                let mut args = json!({"account":field.account,"provider":if self.provider.is_empty() {None} else {Some(&self.provider)}});
                args["value"] = Value::String(value);
                view.run("set_credential", args, INVALIDATE);
                ui.ctx()
                    .data_mut(|data| data.remove::<egui::text_edit::TextEditState>(input_id));
            } else if clear {
                self.saved = false;
                view.confirm(format!("{} · {}", view.t("common.clear"), view.t(field.label)), "set_credential", json!({"account":field.account,"provider":if self.provider.is_empty() {None} else {Some(&self.provider)},"value":""}), INVALIDATE);
            }
        });
    }
}

impl Drop for Editor {
    fn drop(&mut self) {
        self.clear_sensitive();
    }
}

fn wipe(buffer: &mut String) {
    let mut bytes = std::mem::take(buffer).into_bytes();
    bytes.fill(0);
    std::hint::black_box(&mut bytes);
}

fn fields(kind: &str, descriptor: &Value) -> Vec<Field> {
    let auth = string(descriptor, "authRequirement");
    if matches!(auth, "none" | "o_auth" | "siwc") {
        return Vec::new();
    }
    let mut fields = Vec::new();
    let mut add = |account, label, secret, hint: &str, choices: Vec<String>| {
        fields.push(Field {
            account,
            label,
            secret,
            hint: hint.to_owned(),
            choices,
        });
    };
    if kind == "deepseek" {
        return fields;
    }
    if auth == "volcengine" {
        for (account, label, secret, choices) in [
            (
                "volcengine.service",
                "settings.providers.volcengineServiceLabel",
                false,
                vec!["standard".into(), "agent_plan".into()],
            ),
            (
                "volcengine.auth_mode",
                "settings.providers.volcengineAuthModeLabel",
                false,
                vec!["app_id_token".into(), "api_key".into()],
            ),
            (
                "volcengine.app_key",
                "settings.providers.volcengineAppKeyLabel",
                true,
                Vec::new(),
            ),
            (
                "volcengine.access_key",
                "settings.providers.volcengineAccessKeyLabel",
                true,
                Vec::new(),
            ),
            (
                "volcengine.api_key",
                "settings.providers.volcengineApiKeyLabel",
                true,
                Vec::new(),
            ),
            (
                "volcengine.resource_id",
                "settings.providers.volcengineResourceIdLabel",
                false,
                vec!["volc.bigasr.sauc.duration".into()],
            ),
        ] {
            add(account, label, secret, "", choices);
        }
        return fields;
    }
    if auth == "xfyun" {
        add(
            "xfyun.app_id",
            "settings.providers.xfyunAppIdLabel",
            true,
            "",
            Vec::new(),
        );
        add(
            "xfyun.api_key",
            "settings.providers.xfyunApiKeyLabel",
            true,
            "",
            Vec::new(),
        );
        return fields;
    }
    if auth == "tencent_cloud" {
        for (account, label) in [
            (
                "tencent_cloud.app_id",
                "settings.providers.tencentCloudAppIdLabel",
            ),
            (
                "tencent_cloud.secret_id",
                "settings.providers.tencentCloudSecretIdLabel",
            ),
            (
                "tencent_cloud.secret_key",
                "settings.providers.tencentCloudSecretKeyLabel",
            ),
        ] {
            add(account, label, true, "", Vec::new());
        }
    } else {
        let (key, endpoint) = match kind {
            "llm" => ("ark.api_key", "ark.endpoint"),
            "omni" => ("omni.api_key", "omni.endpoint"),
            _ => ("asr.api_key", "asr.endpoint"),
        };
        add(key, "settings.providers.apiKeyLabel", true, "", Vec::new());
        let presets = items(&descriptor["endpointPresets"])
            .iter()
            .map(|preset| string(preset, "endpoint").to_owned())
            .collect();
        add(
            endpoint,
            "settings.providers.baseUrlLabel",
            false,
            string(descriptor, "defaultEndpoint"),
            presets,
        );
    }
    add(
        match kind {
            "llm" => "ark.model_id",
            "omni" => "omni.model",
            _ => "asr.model",
        },
        "settings.providers.modelLabel",
        false,
        string(descriptor, "defaultModel"),
        items(&descriptor["staticModels"])
            .iter()
            .filter_map(Value::as_str)
            .map(str::to_owned)
            .collect(),
    );
    if kind == "llm" {
        add(
            "ark.request_format",
            "settings.providers.requestFormatLabel",
            false,
            string(descriptor, "defaultRequestFormat"),
            items(&descriptor["supportedRequestFormats"])
                .iter()
                .filter_map(Value::as_str)
                .map(str::to_owned)
                .collect(),
        );
        if matches!(string(descriptor, "providerType"), "ark" | "openai") {
            add(
                "ark.service_tier",
                if string(descriptor, "providerType") == "openai" {
                    "settings.providers.openaiServiceTierLabel"
                } else {
                    "settings.providers.serviceTierLabel"
                },
                false,
                "fast",
                vec!["fast".into()],
            );
        }
        add(
            "ark.extra_headers",
            "settings.providers.extraHeadersLabel",
            true,
            "",
            Vec::new(),
        );
        add(
            "ark.temperature",
            "settings.providers.temperatureLabel",
            false,
            "0–2",
            Vec::new(),
        );
        add(
            "ark.max_tokens",
            "settings.providers.maxTokensLabel",
            false,
            "8192",
            Vec::new(),
        );
        add(
            "ark.messages_thinking",
            "settings.providers.messagesThinkingLabel",
            false,
            "adaptive",
            vec!["adaptive".into(), "budget".into()],
        );
        add(
            "ark.thinking_budget",
            "settings.providers.thinkingBudgetLabel",
            false,
            "1024",
            Vec::new(),
        );
    } else if kind == "omni" {
        add(
            "omni.extra_headers",
            "settings.providers.extraHeadersLabel",
            true,
            "",
            Vec::new(),
        );
        add(
            "omni.temperature",
            "settings.providers.temperatureLabel",
            false,
            "0–2",
            Vec::new(),
        );
        add(
            "omni.realtime_options",
            "settings.providers.realtimeOptions.authLabel",
            true,
            "{}",
            Vec::new(),
        );
    } else {
        add(
            "asr.vocabulary_id",
            "settings.providers.bailianVocabularyIdLabel",
            false,
            "",
            Vec::new(),
        );
    }
    fields
}
