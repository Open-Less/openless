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
    edited_at: f64,
    save_before: Option<u64>,
    suite_voice: bool,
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
            edited_at: 0.0,
            save_before: None,
            suite_voice: false,
            rename_before: None,
            submitted_name: String::new(),
        }
    }

    pub(super) fn has_input(&self) -> bool {
        !self.input.is_empty()
    }

    pub(super) fn clear_sensitive(&mut self) {
        wipe(&mut self.input);
    }

    pub(super) fn show(
        &mut self,
        ui: &mut egui::Ui,
        view: &mut crate::View<'_>,
        descriptor: &Value,
    ) {
        let now = ui.input(|input| input.time);
        if self
            .rename_before
            .is_some_and(|previous| view.success("rename_channel") > previous)
        {
            self.original_name.clone_from(&self.submitted_name);
            self.rename_before = None;
        }
        if !self.input.is_empty() && now - self.edited_at >= 60.0 {
            self.clear_sensitive();
        }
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
                        ui.selectable_value(&mut self.selected, index, view.t(field.label));
                    }
                });
            if previous != self.selected {
                self.clear_sensitive();
                self.save_before = None;
            }
            let field = &self.fields[self.selected];
            ui.label(view.t(field.label));
            let input_id = ui.make_persistent_id("services.credential.input");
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
                self.edited_at = now;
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
                self.edited_at = now;
            }
            if self.kind == "deepseek" {
                ui.horizontal_wrapped(|ui| {
                    ui.selectable_value(&mut self.suite_voice, false, "Stella");
                    ui.selectable_value(&mut self.suite_voice, true, "Tide");
                });
            }
            let mut save = false;
            let mut clear = false;
            ui.horizontal_wrapped(|ui| {
                save = button(
                    ui,
                    view,
                    "set_credential",
                    "style.pack.save",
                    !self.input.is_empty() && !view.loading("services.check"),
                );
                clear = button(
                    ui,
                    view,
                    "set_credential",
                    "common.clear",
                    !view.loading("services.check"),
                );
                if self
                    .save_before
                    .is_some_and(|previous| view.success("set_credential") > previous)
                {
                    ui.weak(view.t("common.saved"));
                }
            });
            if save {
                self.save_before = Some(view.success("set_credential"));
                let value = if self.kind == "deepseek" {
                    let mut config = json!({"apiKey":"","voice":if self.suite_voice { "tide" } else { "stella" }});
                    config["apiKey"] = Value::String(std::mem::take(&mut self.input));
                    let serialized = config.to_string();
                    if let Value::String(secret) = &mut config["apiKey"] {
                        wipe(secret);
                    }
                    serialized
                } else {
                    std::mem::take(&mut self.input)
                };
                let mut args = json!({"account":field.account,"provider":if self.provider.is_empty() {None} else {Some(&self.provider)}});
                args["value"] = Value::String(value);
                view.run("set_credential", args, INVALIDATE);
                ui.ctx()
                    .data_mut(|data| data.remove::<egui::text_edit::TextEditState>(input_id));
            } else if clear {
                self.clear_sensitive();
                let field = &self.fields[self.selected];
                view.confirm(format!("{} · {}", view.t("common.clear"), view.t(field.label)), "set_credential", json!({"account":field.account,"provider":if self.provider.is_empty() {None} else {Some(&self.provider)},"value":""}), INVALIDATE);
            }
        });
        if !self.input.is_empty() {
            ui.ctx()
                .request_repaint_after(std::time::Duration::from_secs(1));
        }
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
        add(
            "deepseek_suite.config",
            "settings.providers.apiKeyLabel",
            true,
            "",
            Vec::new(),
        );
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
