use serde_json::{json, Value};

use super::{
    controls::card,
    Settings,
};

impl Settings {
    pub(super) fn remote(&mut self, ui: &mut egui::Ui, view: &mut crate::View<'_>) {
        card(ui, view.t("settings.remoteInput.title"), |ui| {
            self.toggle(
                ui,
                view,
                "/remoteInputEnabled",
                "settings.remoteInput.enableLabel",
                Some("settings.remoteInput.enableDesc"),
            );
            self.number(
                ui,
                view,
                "/remoteInputPort",
                "settings.remoteInput.portLabel",
                1024.0,
                65535.0,
                true,
            );
            self.choice(
                ui,
                view,
                "/remoteInputDefaultMode",
                "settings.remoteInput.defaultModeLabel",
                &[
                    ("toggle", "settings.remoteInput.modeToggle"),
                    ("hold", "settings.remoteInput.modeHold"),
                ],
            );
            view.query(
                "settings_remote_status",
                "get_remote_input_status",
                json!({}),
            );
            let status = view.data("settings_remote_status").clone();
            if status["starting"] == true {
                ui.label(view.t("settings.remoteInput.starting"));
            } else if status["running"] == true {
                ui.label(view.t("settings.remoteInput.urlLabel"));
                if let Some(urls) = status["urls"].as_array() {
                    for url in urls.iter().filter_map(Value::as_str) {
                        ui.horizontal_wrapped(|ui| {
                            ui.label(url);
                            if ui.small_button(view.t("common.copy")).clicked() {
                                ui.ctx().copy_text(format!(
                                    "{url}\n{}: {}",
                                    view.t("settings.remoteInput.pinLabel"),
                                    status["pin"].as_str().unwrap_or_default()
                                ));
                            }
                            let verified =
                                status["caFingerprintSha256"].as_str().is_some_and(|value| {
                                    value.len() == 64
                                        && value.bytes().all(|byte| byte.is_ascii_hexdigit())
                                });
                            if ui
                                .add_enabled(
                                    verified,
                                    egui::Button::new(view.t("settings.remoteInput.certSetupLink")),
                                )
                                .clicked()
                            {
                                ui.ctx().copy_text(format!(
                                    "{}/cert.mobileconfig",
                                    url.trim_end_matches('/')
                                ));
                            }
                        });
                    }
                }
                if status["urlsStale"] == true {
                    ui.small(view.t("settings.remoteInput.urlsStale"));
                }
                ui.label(view.t("settings.remoteInput.pinLabel"));
                ui.monospace(status["pin"].as_str().unwrap_or_default());
                if ui
                    .add_enabled(
                        !view.busy("regenerate_remote_pin"),
                        egui::Button::new(view.t("settings.remoteInput.regeneratePin")),
                    )
                    .clicked()
                {
                    view.run(
                        "regenerate_remote_pin",
                        json!({}),
                        &["settings_remote_status"],
                    );
                }
                ui.label(view.t("settings.remoteInput.certFingerprintLabel"));
                if let Some(fingerprint) = status["caFingerprintSha256"].as_str().filter(|value| {
                    value.len() == 64 && value.bytes().all(|byte| byte.is_ascii_hexdigit())
                }) {
                    let formatted = fingerprint
                        .as_bytes()
                        .chunks(2)
                        .map(|pair| {
                            std::str::from_utf8(pair)
                                .unwrap_or_default()
                                .to_ascii_uppercase()
                        })
                        .collect::<Vec<_>>()
                        .join(" ");
                    ui.monospace(&formatted);
                    if ui
                        .button(view.t("settings.remoteInput.certFingerprintCopy"))
                        .clicked()
                    {
                        ui.ctx().copy_text(formatted);
                    }
                    ui.small(view.t("settings.remoteInput.certVerifyHint"));
                } else {
                    ui.small(view.t("settings.remoteInput.certFingerprintUnavailable"));
                }
            }
            if ui
                .add_enabled(
                    !view.busy("get_remote_input_status"),
                    egui::Button::new(view.t("emptyStates.tryAgain")),
                )
                .clicked()
            {
                view.run(
                    "get_remote_input_status",
                    json!({}),
                    &["settings_remote_status"],
                );
            }
            ui.small(view.t("settings.remoteInput.securityHint"));
        });
    }
}
