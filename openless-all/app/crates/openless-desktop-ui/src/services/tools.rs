use super::*;

#[derive(Default)]
pub(super) struct Tools {
    check_attempt: u64,
    models_attempt: u64,
    checking: bool,
    started_at: f64,
    result: Option<bool>,
    models_requested: bool,
    credential_revision: u64,
}

impl Tools {
    pub(super) fn show(
        &mut self,
        ui: &mut egui::Ui,
        view: &mut crate::View<'_>,
        kind: &'static str,
        channel: Option<&str>,
        descriptor: &Value,
        dirty: bool,
    ) {
        if self.credential_revision != view.success("set_credential") {
            self.credential_revision = view.success("set_credential");
            self.result = None;
            self.models_requested = false;
        }
        let now = ui.input(|input| input.time);
        if self.checking && !view.loading("services.check") {
            self.checking = false;
            self.result = view.data("services.check")["ok"]
                .as_bool()
                .filter(|_| view.settled("services.check"));
            if let Some(passed) = self.result.filter(|_| kind != "omni") {
                if let Some(channel) = channel {
                    let latency =
                        ((now - self.started_at).max(0.0) * 1000.0).min(u32::MAX as f64) as u32;
                    view.run("record_channel_test", json!({"kind":kind,"id":channel,"ok":passed,"latencyMs":if passed {Some(latency)} else {None},"error":if passed {None} else {Some("validateFailed")}}), &[ASR, LLM]);
                }
            }
        }
        panel(ui, |ui| {
            ui.strong(view.t("settings.channels.validationTitle"));
            ui.weak(view.t(if kind == "omni" {
                "settings.channels.validationHintOmni"
            } else {
                "settings.channels.validationHint"
            }));
            let supported = string(descriptor, "validationProbe") != "unsupported";
            if !supported {
                ui.weak(view.t("settings.channels.verificationUnavailable"));
            }
            let blocked = dirty
                || view.busy("set_credential")
                || self.checking
                || view.loading("services.models");
            ui.horizontal_wrapped(|ui| {
                if ui.add_enabled(supported && !blocked, egui::Button::new(view.t("settings.channels.verify"))).clicked() {
                    self.check_attempt += 1;
                    self.started_at = now;
                    self.checking = true;
                    self.result = None;
                    view.query("services.check", "validate_provider_credentials", json!({"kind":kind,"channelId":channel,"attempt":self.check_attempt,"frame":ui.ctx().cumulative_frame_nr()}));
                }
                if ui.add_enabled(!blocked && !matches!(string(descriptor, "authRequirement"), "none" | "siwc"), egui::Button::new(view.t("settings.providers.fetchModels")).wrap()).clicked() {
                    self.models_attempt += 1;
                    self.models_requested = true;
                    view.query("services.models", "list_provider_models", json!({"kind":kind,"channelId":channel,"attempt":self.models_attempt,"frame":ui.ctx().cumulative_frame_nr()}));
                }
                if self.checking { ui.spinner(); ui.weak(view.t("settings.channels.verifying")); }
                if let Some(passed) = self.result { ui.weak(view.t(if passed { "settings.channels.passed" } else { "settings.channels.failedPlain" })); }
            });
            if self.models_requested {
                if view.loading("services.models") {
                    ui.spinner();
                } else {
                    let models = items(&view.data("services.models")["models"]);
                    if models.is_empty() {
                        ui.weak(view.t("settings.providers.modelsEmpty"));
                    }
                    egui::CollapsingHeader::new(view.t("settings.channels.availableModels")).show(
                        ui,
                        |ui| {
                            for model in models.iter().filter_map(Value::as_str) {
                                if ui
                                    .add_enabled(
                                        !view.busy("set_credential") && !dirty,
                                        egui::Button::new(model).wrap(),
                                    )
                                    .clicked()
                                {
                                    let account = match kind {
                                        "asr" => "asr.model",
                                        "omni" => "omni.model",
                                        _ => "ark.model_id",
                                    };
                                    view.run(
                                        "set_credential",
                                        json!({"account":account,"provider":channel,"value":model}),
                                        INVALIDATE,
                                    );
                                }
                            }
                        },
                    );
                }
            }
        });
    }
}
