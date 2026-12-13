use serde_json::Value;

use super::Settings;

pub(super) struct Draft {
    source: Value,
    text: String,
    candidate: Option<Value>,
    focused: bool,
    submitted: bool,
}

impl Draft {
    fn new(source: &Value) -> Self {
        let text = match source {
            Value::String(text) => text.clone(),
            Value::Null => String::new(),
            Value::Array(lines) => lines
                .iter()
                .filter_map(Value::as_str)
                .collect::<Vec<_>>()
                .join("\n"),
            value => value.to_string(),
        };
        Self {
            source: source.clone(),
            text,
            candidate: None,
            focused: false,
            submitted: false,
        }
    }
}

pub(super) fn card(ui: &mut egui::Ui, title: &str, content: impl FnOnce(&mut egui::Ui)) {
    crate::ui::panel(ui).show(ui, |ui| {
        ui.set_width(ui.available_width());
        ui.label(egui::RichText::new(title).font(crate::ui::semibold(15.0)));
        ui.add_space(6.0);
        content(ui);
    });
    ui.add_space(10.0);
}

impl Settings {
    fn draft(&mut self, key: &'static str, source: &Value) -> &mut Draft {
        let draft = self.drafts.entry(key).or_insert_with(|| Draft::new(source));
        if &draft.source != source && draft.candidate.is_none() {
            *draft = Draft::new(source);
        }
        draft
    }

    pub(crate) fn finish_edits(&mut self, view: &mut crate::View<'_>) {
        let busy = view.busy("update_setting_fields");
        self.drafts.retain(|key, draft| {
            if std::mem::take(&mut draft.focused) {
                return true;
            }
            if draft.submitted {
                return busy || view.loading("get_settings_snapshot");
            }
            if let Some(value) = draft.candidate.take() {
                if value != draft.source && view.prefs().pointer(key) == Some(&draft.source) {
                    view.edit(*key, value);
                    draft.submitted = true;
                    return true;
                }
            }
            false
        });
    }

    pub(super) fn cancel_edit(&mut self) -> bool {
        let editing = self.drafts.values().any(|draft| !draft.submitted);
        self.drafts.retain(|_, draft| draft.submitted);
        editing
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
            let changed = ui
                .add_enabled_ui(!view.busy("update_setting_fields"), |ui| {
                    crate::ui::toggle(ui, view.t(label), hint.map(|key| view.t(key)), &mut enabled)
                })
                .inner;
            if changed {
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
            ui.horizontal_wrapped(|ui| {
                ui.label(view.t(label));
                let draft = self.draft(pointer, &source);
                let edit = ui.add_enabled(
                    !draft.submitted,
                    egui::TextEdit::singleline(&mut draft.text).desired_width(94.0),
                );
                draft.focused = edit.has_focus();
                let text = draft.text.trim();
                let optional =
                    matches!(pointer, "/historyMaxEntries" | "/audioRecordingMaxEntries");
                let parsed = if text.is_empty() && optional {
                    Some(Value::Null)
                } else if integer {
                    text.parse::<i64>()
                        .ok()
                        .filter(|value| (minimum..=maximum).contains(&(*value as f64)))
                        .map(Value::from)
                } else {
                    text.parse::<f64>()
                        .ok()
                        .filter(|value| value.is_finite() && (minimum..=maximum).contains(value))
                        .map(Value::from)
                };
                if parsed.is_none() && edit.has_focus() {
                    ui.painter().rect_stroke(
                        edit.rect,
                        8,
                        egui::Stroke::new(1.0, ui.visuals().error_fg_color),
                        egui::StrokeKind::Inside,
                    );
                    ui.weak(format!("{minimum} – {maximum}"));
                }
                if edit.changed() {
                    draft.candidate = parsed;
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
            .filter(|value| {
                value.is_string() || (pointer == "/selectionVoiceEditKeywords" && value.is_array())
            })
            .cloned()
        else {
            return;
        };
        ui.push_id(pointer, |ui| {
            ui.label(view.t(label));
            let draft = self.draft(pointer, &source);
            let edit = if multiline {
                egui::TextEdit::multiline(&mut draft.text)
                    .desired_rows(10)
                    .desired_width(f32::INFINITY)
                    .code_editor()
            } else {
                egui::TextEdit::singleline(&mut draft.text)
                    .desired_width(ui.available_width().min(360.0))
            };
            let response = ui.add_enabled(!draft.submitted, edit);
            draft.focused = response.has_focus();
            if response.changed() {
                draft.candidate = Some(if source.is_array() {
                    Value::Array(
                        draft
                            .text
                            .lines()
                            .map(str::trim)
                            .filter(|line| !line.is_empty())
                            .map(Value::from)
                            .collect(),
                    )
                } else {
                    Value::String(draft.text.clone())
                });
            }
        });
        ui.add_space(6.0);
    }
}
