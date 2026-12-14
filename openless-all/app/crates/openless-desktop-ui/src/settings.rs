mod about;
mod about_entry;
mod advanced;
mod appearance;
mod audio_dsp;
mod awareness;
mod capsule;
mod controls;
#[cfg(target_os = "linux")]
mod linux_permissions;
#[cfg(target_os = "linux")]
mod linux_voice_edit;
mod network_debug;
mod privacy;
mod recording;
mod remote;
mod shortcuts;
pub(crate) use shortcuts::keycap;
mod text_input;
mod translation;
mod workspace;

use crate::ui as design;
use std::collections::BTreeMap;

use serde_json::{json, Value};

#[derive(Default)]
pub(crate) struct Settings {
    pub(crate) services: crate::services::Services,
    cloud: crate::cloud::Cloud,
    app_icon: Option<egui::TextureHandle>,
    navigation: workspace::Navigation,
    search_settings: advanced::Search,
    pub(crate) startup: BTreeMap<&'static str, u128>,
    drafts: BTreeMap<&'static str, controls::Draft>,
    language_query: String,
    capture: Option<egui::Id>,
    reopen_guide: bool,
    shortcuts: shortcuts::Shortcuts,
    hotword_capture_id: Option<String>,
    hotword_started: Option<f64>,
    hotword_last_poll: f64,
    probe_deadline: Option<f64>,
    probe_attempt: u64,
    #[cfg(target_os = "linux")]
    linux_permissions: linux_permissions::Permissions,
    #[cfg(target_os = "linux")]
    linux_voice_edit: linux_voice_edit::VoiceEdit,
    capture_visible: bool,
}

impl Settings {
    pub(crate) fn take_reopen_guide(&mut self) -> bool {
        std::mem::take(&mut self.reopen_guide)
    }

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
        #[cfg(target_os = "linux")]
        {
            self.linux_permissions.leave();
            self.linux_voice_edit.leave();
        }
        self.capture = None;
        self.shortcuts = shortcuts::Shortcuts::default();
        self.search_settings = advanced::Search::default();
        self.services.clear_sensitive();
        self.cloud.clear_sensitive();
    }

    fn ask(&mut self, ui: &mut egui::Ui, view: &mut crate::View<'_>, target: &str) {
        if target != "askHistory" {
            view.read("ask_get_entry_settings");
        }
        if target != "intentRouting" {
            view.read("ask_get_context_permission");
            view.read("ask_get_read_permissions");
        }
        let title = match target {
            "intentRouting" => "askEntrySettings.routing",
            "askHistory" => "selectionAsk.history.title",
            _ => "askEntrySettings.title",
        };
        controls::card(ui, view.t(title), |ui| {
            if target != "askHistory" {
                let settings = view.data("ask_get_entry_settings").clone();
                ui.add_enabled_ui(
                    settings.is_object() && !view.busy("ask_set_entry_settings"),
                    |ui| {
                        if target == "askEntry" {
                            let mut auto_voice =
                                settings["autoVoiceOnOpen"].as_bool().unwrap_or(false);
                            if ui
                                .checkbox(
                                    &mut auto_voice,
                                    view.t("askEntrySettings.autoVoiceOnOpen"),
                                )
                                .on_hover_text(view.t("askEntrySettings.autoVoiceHint"))
                                .changed()
                            {
                                view.run(
                                    "ask_set_entry_settings",
                                    json!({"settings":{"autoVoiceOnOpen":auto_voice}}),
                                    &["ask_get_entry_settings"],
                                );
                            }
                            return;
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
                                    ui.selectable_value(
                                        &mut selected,
                                        value.to_owned(),
                                        view.t(label),
                                    );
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
                if !settings.is_object()
                    && !view.loading("ask_get_entry_settings")
                    && ui.button(view.t("common.retry")).clicked()
                {
                    view.actions.invalidate.push("ask_get_entry_settings");
                }
            }
            if target == "intentRouting" {
                return;
            }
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
        let status = view.data(read).as_str().unwrap_or("");
        let granted = status == "granted";
        let invalidate = if pane == "microphone" {
            &["check_microphone_permission"][..]
        } else {
            &["check_accessibility_permission"][..]
        };
        ui.add_space(10.0);
        ui.horizontal(|ui| {
            ui.label(egui::RichText::new(view.t(label)).font(design::medium(13.5)));
            ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                ui.spacing_mut().item_spacing.x = 8.0;
                if granted {
                    let badge = format!("✓ {}", view.t("settings.permissions.granted"));
                    design::pill_badge(ui, &badge, design::BadgeTone::Success);
                } else {
                    if ui
                        .add_enabled(
                            !view.busy(read),
                            egui::Button::new(
                                egui::RichText::new(view.t("emptyStates.tryAgain")).size(12.0),
                            )
                            .corner_radius(14),
                        )
                        .clicked()
                    {
                        view.run(read, json!({}), invalidate);
                    }
                    if ui
                        .add(
                            egui::Button::new(
                                egui::RichText::new(view.t("settings.permissions.openSystem"))
                                    .size(12.0),
                            )
                            .corner_radius(14),
                        )
                        .clicked()
                    {
                        view.run("open_system_settings", json!({"pane":pane}), &[]);
                    }
                    if ui
                        .add_enabled(
                            !view.busy(request) && !view.loading(read),
                            egui::Button::new(
                                egui::RichText::new(view.t("settings.permissions.grant"))
                                    .size(12.0),
                            )
                            .corner_radius(14),
                        )
                        .clicked()
                    {
                        view.run(request, json!({}), invalidate);
                    }
                    let (text_key, tone) = match status {
                        "noDevice" => (
                            "settings.permissions.micNoDevice",
                            design::BadgeTone::Danger,
                        ),
                        "denied" | "restricted" => (
                            "settings.permissions.denied",
                            design::BadgeTone::Danger,
                        ),
                        "notApplicable" => (
                            "settings.permissions.notApplicable",
                            design::BadgeTone::Neutral,
                        ),
                        _ => (
                            "settings.permissions.indeterminate",
                            design::BadgeTone::Neutral,
                        ),
                    };
                    design::pill_badge(ui, view.t(text_key), tone);
                }
            });
        });
        ui.add_space(10.0);
    }
}
