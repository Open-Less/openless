use serde_json::Value;

use super::Settings;

pub(super) struct Draft {
    source: Value,
    pub(super) text: String,
}

pub(super) fn card(ui: &mut egui::Ui, title: &str, content: impl FnOnce(&mut egui::Ui)) {
    egui::Frame::group(ui.style())
        .fill(ui.visuals().window_fill())
        .inner_margin(12.0)
        .corner_radius(egui::CornerRadius::same(12))
        .show(ui, |ui| {
            ui.set_width(ui.available_width());
            ui.label(egui::RichText::new(title).strong());
            ui.add_space(6.0);
            content(ui);
        });
    ui.add_space(10.0);
}

impl Settings {
    pub(super) fn draft(&mut self, key: &'static str, source: Value) -> &mut String {
        let text = source.as_str().map(str::to_owned).unwrap_or_else(|| {
            if source.is_null() {
                String::new()
            } else {
                source.to_string()
            }
        });
        let draft = self.drafts.entry(key).or_insert_with(|| Draft {
            source: source.clone(),
            text: text.clone(),
        });
        if draft.source != source {
            let previous = draft.source.as_str().map(str::to_owned).unwrap_or_else(|| {
                if draft.source.is_null() {
                    String::new()
                } else {
                    draft.source.to_string()
                }
            });
            if draft.text == previous {
                draft.text = text;
            }
            draft.source = source;
        }
        &mut draft.text
    }

    pub(super) fn toggle(
        &mut self,
        ui: &mut egui::Ui,
        view: &mut crate::View<'_>,
        pointer: &'static str,
        label: &'static str,
        hint: Option<&'static str>,
    ) {
        let Some(mut enabled) = view.prefs().pointer(pointer).and_then(Value::as_bool) else {
            return;
        };
        ui.push_id(pointer, |ui| {
            let response = ui.add_enabled(
                !view.busy("update_setting_fields"),
                egui::Checkbox::new(&mut enabled, view.t(label)),
            );
            let response = if let Some(hint) = hint {
                response.on_hover_text(view.t(hint))
            } else {
                response
            };
            if response.changed() {
                view.edit(pointer, Value::Bool(enabled));
                if pointer == "/recordAudioForDebug"
                    && enabled
                    && view.prefs()["debugArchiveProcessed"] != true
                    && view.prefs()["debugArchiveRaw"] != true
                {
                    view.edit("/debugArchiveProcessed", Value::Bool(true));
                }
                if pointer == "/debugArchiveProcessed"
                    && !enabled
                    && view.prefs()["debugArchiveRaw"] != true
                {
                    view.edit("/debugArchiveRaw", Value::Bool(true));
                }
                if pointer == "/debugArchiveRaw"
                    && !enabled
                    && view.prefs()["debugArchiveProcessed"] != true
                {
                    view.edit("/debugArchiveProcessed", Value::Bool(true));
                }
            }
        });
        ui.add_space(4.0);
    }

    pub(super) fn choice(
        &mut self,
        ui: &mut egui::Ui,
        view: &mut crate::View<'_>,
        pointer: &'static str,
        label: &'static str,
        options: &[(&str, &'static str)],
    ) {
        let Some(previous) = view
            .prefs()
            .pointer(pointer)
            .and_then(Value::as_str)
            .map(str::to_owned)
        else {
            return;
        };
        let mut selected = previous.clone();
        ui.push_id(pointer, |ui| {
            ui.label(view.t(label));
            ui.add_enabled_ui(!view.busy("update_setting_fields"), |ui| {
                let title = options
                    .iter()
                    .find(|option| option.0 == previous)
                    .map(|option| {
                        if option.1.contains('.') {
                            view.t(option.1)
                        } else {
                            option.1
                        }
                    })
                    .unwrap_or(&previous);
                egui::ComboBox::from_id_salt("value")
                    .width(ui.available_width().min(280.0))
                    .selected_text(title)
                    .show_ui(ui, |ui| {
                        for (value, title) in options {
                            ui.selectable_value(
                                &mut selected,
                                (*value).to_owned(),
                                if title.contains('.') {
                                    view.t(title)
                                } else {
                                    title
                                },
                            );
                        }
                    });
            });
        });
        if selected != previous {
            view.edit(pointer, Value::String(selected));
        }
        ui.add_space(6.0);
    }

    pub(super) fn number(
        &mut self,
        ui: &mut egui::Ui,
        view: &mut crate::View<'_>,
        pointer: &'static str,
        label: &'static str,
        minimum: f64,
        maximum: f64,
        integer: bool,
    ) {
        let Some(source) = view.prefs().pointer(pointer).cloned() else {
            return;
        };
        if !source.is_number() && !source.is_null() {
            return;
        }
        ui.push_id(pointer, |ui| {
            ui.label(view.t(label));
            let draft = self.draft(pointer, source.clone());
            ui.horizontal_wrapped(|ui| {
                ui.add(egui::TextEdit::singleline(draft).desired_width(90.0));
                let optional =
                    matches!(pointer, "/historyMaxEntries" | "/audioRecordingMaxEntries");
                let parsed = if draft.trim().is_empty() && optional {
                    Some(Value::Null)
                } else if integer {
                    draft
                        .trim()
                        .parse::<i64>()
                        .ok()
                        .filter(|value| (*value as f64) >= minimum && (*value as f64) <= maximum)
                        .map(Value::from)
                } else {
                    draft
                        .trim()
                        .parse::<f64>()
                        .ok()
                        .filter(|value| value.is_finite() && *value >= minimum && *value <= maximum)
                        .map(Value::from)
                };
                let changed = parsed.as_ref().is_some_and(|value| value != &source);
                if ui
                    .add_enabled(
                        changed && !view.busy("update_setting_fields"),
                        egui::Button::new(view.t("style.pack.save")),
                    )
                    .clicked()
                {
                    if let Some(value) = parsed {
                        view.edit(pointer, value);
                    }
                }
                if ui.small_button(view.t("common.cancel")).clicked() {
                    *draft = if source.is_null() {
                        String::new()
                    } else {
                        source.to_string()
                    };
                }
            });
        });
        ui.add_space(6.0);
    }

    pub(super) fn text(
        &mut self,
        ui: &mut egui::Ui,
        view: &mut crate::View<'_>,
        pointer: &'static str,
        label: &'static str,
        multiline: bool,
    ) {
        let Some(source) = view
            .prefs()
            .pointer(pointer)
            .filter(|value| value.is_string())
            .cloned()
        else {
            return;
        };
        ui.push_id(pointer, |ui| {
            ui.label(view.t(label));
            let draft = self.draft(pointer, source.clone());
            if multiline {
                ui.add(
                    egui::TextEdit::multiline(draft)
                        .desired_rows(10)
                        .desired_width(f32::INFINITY)
                        .code_editor(),
                );
            } else {
                ui.add(
                    egui::TextEdit::singleline(draft)
                        .desired_width(ui.available_width().min(360.0)),
                );
            }
            ui.horizontal_wrapped(|ui| {
                if ui
                    .add_enabled(
                        source.as_str() != Some(draft.as_str())
                            && !view.busy("update_setting_fields"),
                        egui::Button::new(view.t("style.pack.save")),
                    )
                    .clicked()
                {
                    view.edit(pointer, Value::String(draft.clone()));
                }
                if ui.small_button(view.t("common.cancel")).clicked() {
                    *draft = source.as_str().unwrap_or_default().to_owned();
                }
            });
        });
        ui.add_space(6.0);
    }
}
