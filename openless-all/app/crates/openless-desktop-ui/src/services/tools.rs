use super::*;
use crate::ui as design;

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
                    view.run(
                        "record_channel_test",
                        json!({
                            "kind": kind,
                            "id": channel,
                            "ok": passed,
                            "latencyMs": if passed { Some(latency) } else { None },
                            "error": if passed { None } else { Some("validateFailed") },
                        }),
                        &[ASR, LLM],
                    );
                }
            }
        }
        credentials::hairline(ui);
        ui.add_space(14.0);
        credentials::section_heading(ui, "bolt", view.t("settings.channels.validationTitle"));
        ui.add_space(4.0);
        ui.label(
            RichText::new(view.t(if kind == "omni" {
                "settings.channels.validationHintOmni"
            } else {
                "settings.channels.validationHint"
            }))
            .size(12.0)
            .weak(),
        );
        let supported = string(descriptor, "validationProbe") != "unsupported";
        if !supported {
            ui.add_space(4.0);
            ui.label(
                RichText::new(view.t("settings.channels.verificationUnavailable"))
                    .size(12.0)
                    .weak(),
            );
        }
        let blocked = dirty
            || view.busy("set_credential")
            || self.checking
            || view.loading("services.models");
        ui.add_space(10.0);
        ui.horizontal_wrapped(|ui| {
            ui.spacing_mut().item_spacing.x = 8.0;
            if ui
                .add_enabled(
                    supported && !blocked,
                    egui::Button::new(view.t("settings.channels.verify")).corner_radius(10),
                )
                .clicked()
            {
                self.check_attempt += 1;
                self.started_at = now;
                self.checking = true;
                self.result = None;
                view.query(
                    "services.check",
                    "validate_provider_credentials",
                    json!({
                        "kind": kind,
                        "channelId": channel,
                        "attempt": self.check_attempt,
                        "frame": ui.ctx().cumulative_frame_nr(),
                    }),
                );
            }
            if ui
                .add_enabled(
                    !blocked && !matches!(string(descriptor, "authRequirement"), "none" | "siwc"),
                    egui::Button::new(view.t("settings.providers.fetchModels"))
                        .corner_radius(10)
                        .wrap(),
                )
                .clicked()
            {
                self.models_attempt += 1;
                self.models_requested = true;
                view.query(
                    "services.models",
                    "list_provider_models",
                    json!({
                        "kind": kind,
                        "channelId": channel,
                        "attempt": self.models_attempt,
                        "frame": ui.ctx().cumulative_frame_nr(),
                    }),
                );
            }
            if self.checking {
                ui.spinner();
                ui.label(
                    RichText::new(view.t("settings.channels.verifying"))
                        .size(12.0)
                        .weak(),
                );
            }
            if let Some(passed) = self.result {
                design::pill_badge(
                    ui,
                    view.t(if passed {
                        "settings.channels.passed"
                    } else {
                        "settings.channels.failedPlain"
                    }),
                    if passed {
                        design::BadgeTone::Success
                    } else {
                        design::BadgeTone::Danger
                    },
                );
            }
        });
        if self.models_requested {
            ui.add_space(8.0);
            if view.loading("services.models") {
                ui.spinner();
            } else {
                let models = items(&view.data("services.models")["models"]);
                if models.is_empty() {
                    ui.label(
                        RichText::new(view.t("settings.providers.modelsEmpty"))
                            .size(12.0)
                            .weak(),
                    );
                } else {
                    egui::CollapsingHeader::new(view.t("settings.channels.availableModels"))
                        .default_open(true)
                        .show(ui, |ui| {
                            ui.horizontal_wrapped(|ui| {
                                for model in models.iter().filter_map(Value::as_str) {
                                    if ui
                                        .add_enabled(
                                            !view.busy("set_credential") && !dirty,
                                            egui::Button::new(RichText::new(model).size(12.0))
                                                .corner_radius(10)
                                                .wrap(),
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
                            });
                        });
                }
            }
        }
    }
}
