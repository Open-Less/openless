mod controls;
mod preferences;
mod translation;

use std::collections::BTreeMap;

use serde_json::{json, Value};

#[derive(Default)]
pub(crate) struct Settings {
    pub(crate) services: crate::services::Services,
    cloud: crate::cloud::Cloud,
    section: usize,
    drafts: BTreeMap<&'static str, controls::Draft>,
    language_query: String,
    capture: Option<&'static str>,
    capture_visible: bool,
    shortcut_drafts: BTreeMap<&'static str, Value>,
    shortcut_success: BTreeMap<&'static str, u64>,
}

impl Settings {
    pub(crate) fn begin_capture_frame(&mut self, cancel: bool) {
        self.capture_visible = false;
        if cancel {
            self.capture = None;
        }
    }

    pub(crate) fn capturing(&self) -> bool {
        self.capture.is_some()
    }

    pub(crate) fn finish_capture_frame(&mut self) -> bool {
        if !self.capture_visible {
            self.capture = None;
        }
        self.capturing()
    }

    pub(crate) fn close(&mut self) {
        self.capture = None;
        self.services.clear_sensitive();
        self.cloud.clear_sensitive();
    }

    pub(crate) fn show(&mut self, ui: &mut egui::Ui, view: &mut crate::View<'_>) {
        let sections = [
            "modal.sections.general",
            "modal.sections.shortcuts",
            "modal.sections.services",
            "modal.sections.cloudServices",
            "modal.sections.appearance",
            "modal.sections.privacy",
            "modal.sections.advanced",
            "modal.sections.about",
        ];
        ui.horizontal_wrapped(|ui| {
            for (index, title) in sections.iter().enumerate() {
                ui.selectable_value(&mut self.section, index, view.t(title));
            }
        });
        ui.separator();
        if self.section != 1 {
            self.capture = None;
        }
        if self.section != 2 {
            self.services.clear_sensitive();
        }
        if self.section != 3 {
            self.cloud.clear_sensitive();
        }
        egui::ScrollArea::vertical()
            .id_salt(("settings", self.section))
            .auto_shrink([false, false])
            .show(ui, |ui| {
                ui.set_min_width(0.0);
                if self.section == 2 {
                    self.services.show(ui, view);
                    return;
                }
                if !view.prefs().is_object() {
                    ui.spinner();
                    ui.label(view.t("common.loading"));
                    return;
                }
                match self.section {
                    0 => self.general(ui, view),
                    1 => self.shortcuts(ui, view),
                    3 => self.cloud.show(ui, view),
                    4 => self.appearance(ui, view),
                    5 => self.privacy(ui, view),
                    6 => self.advanced(ui, view),
                    7 => self.about(ui, view),
                    _ => {}
                }
            });
    }

    fn ask(&mut self, ui: &mut egui::Ui, view: &mut crate::View<'_>) {
        view.read("ask_get_entry_settings");
        view.read("ask_get_context_permission");
        view.read("ask_get_read_permissions");
        controls::card(ui, view.t("askEntrySettings.title"), |ui| {
            let settings = view.data("ask_get_entry_settings").clone();
            ui.add_enabled_ui(
                settings.is_object() && !view.busy("ask_set_entry_settings"),
                |ui| {
                    let mut auto_voice = settings["autoVoiceOnOpen"].as_bool().unwrap_or(false);
                    if ui
                        .checkbox(&mut auto_voice, view.t("askEntrySettings.autoVoiceOnOpen"))
                        .on_hover_text(view.t("askEntrySettings.autoVoiceHint"))
                        .changed()
                    {
                        view.run(
                            "ask_set_entry_settings",
                            json!({"settings":{"autoVoiceOnOpen":auto_voice}}),
                            &["ask_get_entry_settings"],
                        );
                    }
                    let previous = settings["intentMode"].as_str().unwrap_or("");
                    let mut selected = previous.to_owned();
                    ui.label(view.t("askEntrySettings.routing"));
                    egui::ComboBox::from_id_salt("ask-intent")
                        .selected_text(view.t(match previous {
                            "semanticHybrid" => "askEntrySettings.semanticHybrid",
                            "mainModelTool" => "askEntrySettings.mainModelTool",
                            _ => "askEntrySettings.separateModel",
                        }))
                        .show_ui(ui, |ui| {
                            for (value, label) in [
                                ("semanticHybrid", "askEntrySettings.semanticHybrid"),
                                ("separateModel", "askEntrySettings.separateModel"),
                                ("mainModelTool", "askEntrySettings.mainModelTool"),
                            ] {
                                ui.selectable_value(&mut selected, value.to_owned(), view.t(label));
                            }
                        });
                    if selected != previous {
                        view.run(
                            "ask_set_entry_settings",
                            json!({"settings":{"intentMode":selected}}),
                            &["ask_get_entry_settings"],
                        );
                    }
                },
            );
            self.toggle(
                ui,
                view,
                "/qaSaveHistory",
                "selectionAsk.history.title",
                Some("selectionAsk.history.desc"),
            );
            let context = view.data("ask_get_context_permission").as_bool();
            let permissions = view.data("ask_get_read_permissions").clone();
            let permission_busy =
                view.busy("ask_set_context_permission") || view.busy("ask_set_read_permissions");
            ui.add_enabled_ui(context.is_some() && !permission_busy, |ui| {
                let mut allowed = context.unwrap_or(false);
                if ui
                    .checkbox(&mut allowed, view.t("selectionAsk.desktopContext.title"))
                    .on_hover_text(view.t("selectionAsk.desktopContext.description"))
                    .changed()
                {
                    view.run(
                        "ask_set_context_permission",
                        json!({"allowed":allowed}),
                        &["ask_get_context_permission", "ask_get_read_permissions"],
                    );
                }
            });
            for (field, label, hint) in [
                (
                    "browserTab",
                    "askEntrySettings.browserTab",
                    "askEntrySettings.browserTabHint",
                ),
                (
                    "browserSelection",
                    "askTurnReference.originalInputAccessibility",
                    "askTurnReference.permissionHint",
                ),
                (
                    "voiceHistory",
                    "askEntrySettings.voiceHistory",
                    "askEntrySettings.voiceHistoryHint",
                ),
            ] {
                if field == "browserSelection" && !cfg!(target_os = "macos") {
                    continue;
                }
                let available = permissions.is_object()
                    && !permission_busy
                    && (field != "browserSelection"
                        || (context == Some(true)
                            && permissions["browserTab"].as_bool() == Some(true)));
                ui.add_enabled_ui(available, |ui| {
                    let mut allowed = permissions[field].as_bool().unwrap_or(false);
                    if ui
                        .checkbox(&mut allowed, view.t(label))
                        .on_hover_text(view.t(hint))
                        .changed()
                    {
                        let mut next = permissions.clone();
                        next[field] = Value::Bool(allowed);
                        if next["browserTab"].as_bool() != Some(true) || context != Some(true) {
                            next["browserSelection"] = Value::Bool(false);
                        }
                        view.run(
                            "ask_set_read_permissions",
                            json!({"permissions":next}),
                            &["ask_get_read_permissions"],
                        );
                    }
                });
            }
        });
    }

    pub(crate) fn permission(
        ui: &mut egui::Ui,
        view: &mut crate::View<'_>,
        label: &'static str,
        read: &'static str,
        request: &'static str,
        pane: &'static str,
    ) {
        view.read(read);
        ui.group(|ui| {
            ui.label(egui::RichText::new(view.t(label)).strong());
            let status = view.data(read).as_str().unwrap_or("");
            ui.label(view.t(match status {
                "granted" => "settings.permissions.granted",
                "denied" => "settings.permissions.denied",
                "notApplicable" => "settings.permissions.notApplicable",
                _ => "settings.permissions.indeterminate",
            }));
            ui.horizontal_wrapped(|ui| {
                if ui
                    .add_enabled(
                        !view.busy(request) && !view.loading(read),
                        egui::Button::new(view.t("settings.permissions.grant")),
                    )
                    .clicked()
                {
                    view.run(
                        request,
                        json!({}),
                        if pane == "microphone" {
                            &["check_microphone_permission"]
                        } else {
                            &["check_accessibility_permission"]
                        },
                    );
                }
                if ui
                    .button(view.t("settings.permissions.openSystem"))
                    .clicked()
                {
                    view.run("open_system_settings", json!({"pane":pane}), &[]);
                }
                if ui
                    .add_enabled(
                        !view.busy(read),
                        egui::Button::new(view.t("emptyStates.tryAgain")),
                    )
                    .clicked()
                {
                    view.run(
                        read,
                        json!({}),
                        if pane == "microphone" {
                            &["check_microphone_permission"]
                        } else {
                            &["check_accessibility_permission"]
                        },
                    );
                }
            });
        });
    }
}
