use crate::ui as design;
use egui::{vec2, Align, Color32, Layout, Rect, RichText, Stroke, Ui};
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

pub(super) fn group(ui: &mut Ui, title: &str, filled: bool, body: impl FnOnce(&mut Ui)) {
    let frame = if filled {
        design::panel(ui).corner_radius(27)
    } else {
        egui::Frame::new()
    };
    frame.show(ui, |ui| {
        ui.set_width(ui.available_width());
        ui.spacing_mut().item_spacing.y = 0.0;
        ui.label(
            RichText::new(title)
                .font(design::semibold(12.5))
                .color(design::secondary(ui)),
        );
        ui.add_space(10.0);
        body(ui);
    });
    ui.add_space(if filled { 14.0 } else { 30.0 });
}

fn caption(ui: &mut Ui, label: &str, hint: Option<&str>) {
    let response = ui.add(egui::Label::new(RichText::new(label).font(design::medium(13.0))).wrap());
    if let Some(hint) = hint.filter(|hint| !hint.is_empty()) {
        let rect = response.rect;
        let mut x = rect.left();
        while x + 1.5 < rect.right() {
            ui.painter().line_segment(
                [
                    egui::pos2(x, rect.bottom() + 2.0),
                    egui::pos2(x + 1.5, rect.bottom() + 2.0),
                ],
                Stroke::new(0.8, design::dim(ui)),
            );
            x += 3.5;
        }
        response.on_hover_text(hint);
    }
}

pub(super) fn row<R>(
    ui: &mut Ui,
    label: &str,
    hint: Option<&str>,
    control: impl FnOnce(&mut Ui) -> R,
) -> R {
    let width = ui.available_width();
    let column = (width * 0.34).clamp(190.0, 280.0);
    let stacked = width < 432.0;
    let line = ui.available_rect_before_wrap().left_top();
    ui.painter()
        .line_segment([line, line + vec2(width, 0.0)], ui.visuals().window_stroke);
    ui.add_space(if stacked { 10.0 } else { 13.0 });
    let result = ui
        .scope(|ui| {
            ui.spacing_mut().item_spacing = vec2(16.0, 8.0);
            if stacked {
                caption(ui, label, hint);
                control(ui)
            } else {
                ui.horizontal(|ui| {
                    ui.allocate_ui_with_layout(
                        vec2(column, 30.0),
                        Layout::left_to_right(Align::Center),
                        |ui| {
                            ui.set_width(column);
                            caption(ui, label, hint);
                        },
                    );
                    ui.allocate_ui_with_layout(
                        vec2(ui.available_width().max(0.0), 30.0),
                        Layout::top_down(Align::Min),
                        |ui| {
                            ui.spacing_mut().item_spacing.x = 8.0;
                            control(ui)
                        },
                    )
                    .inner
                })
                .inner
            }
        })
        .inner;
    ui.add_space(if stacked { 10.0 } else { 13.0 });
    result
}

pub(super) fn switch(ui: &mut Ui, label: &str, on: &mut bool) -> bool {
    let (rect, response) = ui.allocate_exact_size(vec2(38.0, 30.0), egui::Sense::click());
    response.widget_info(|| {
        egui::WidgetInfo::selected(egui::Role::CheckBox, ui.is_enabled(), *on, label)
    });
    if response.clicked() {
        *on = !*on;
    }
    let amount = crate::motion::spring_bool(
        ui,
        response.id,
        *on,
        0.22,
        crate::motion::ease_spring_soft,
    )
    .clamp(0.0, 1.0);
    let press = crate::motion::spring_bool(
        ui,
        response.id.with("press"),
        response.is_pointer_button_down_on(),
        0.12,
        crate::motion::ease_out,
    );
    let track = Rect::from_center_size(rect.center(), vec2(38.0, 22.0));
    let off = if ui.visuals().dark_mode {
        Color32::from_rgb(67, 67, 73)
    } else {
        Color32::from_rgb(207, 207, 213)
    };
    ui.painter().rect_filled(
        track,
        11,
        off.lerp_to_gamma(ui.visuals().hyperlink_color, amount),
    );
    if response.has_focus() && !response.hovered() {
        ui.painter().rect_stroke(
            track.expand(2.0),
            13,
            Stroke::new(1.0, ui.visuals().hyperlink_color),
            egui::StrokeKind::Outside,
        );
    }
    let stretch = 3.0 * press;
    let knob_w = 17.0 + stretch;
    let travel = (16.0 - stretch).max(0.0);
    let knob_x = track.min.x + 2.5 + travel * amount;
    let knob_rect = Rect::from_min_size(
        egui::pos2(knob_x, track.center().y - 8.5),
        vec2(knob_w, 17.0),
    );
    ui.painter().rect_filled(
        knob_rect.translate(vec2(0.0, 1.0)),
        8.5,
        Color32::from_rgba_unmultiplied(0, 0, 0, 38),
    );
    ui.painter().rect_filled(knob_rect, 8.5, Color32::WHITE);
    response.clicked()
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
                if value != draft.source
                    && view.prefs().pointer(key).unwrap_or(&Value::Null) == &draft.source
                {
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
                    if pointer == "/skipAutoStylePickerEnabled" {
                        return design::toggle(ui, view.t(label), None, &mut enabled);
                    }
                    row(ui, view.t(label), hint.map(|key| view.t(key)), |ui| {
                        switch(ui, view.t(label), &mut enabled)
                    })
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
    }

    pub(super) fn choice(
        &mut self,
        ui: &mut egui::Ui,
        view: &mut crate::View<'_>,
        pointer: &'static str,
        label: &'static str,
        options: &[(&str, &'static str)],
    ) {
        let current = view.prefs().pointer(pointer).and_then(Value::as_str);
        let previous = match (pointer, current) {
            ("/selectionVoiceEditPlanFormat", None) => "xml",
            ("/windowsInsertionMode", None) => {
                if view.prefs()["windowsSendInputInsertionOnly"] == true {
                    "sendInput"
                } else {
                    "tsf"
                }
            }
            ("/capsuleDisplayMode", Some("primaryScreen" | "foregroundWindowScreen"))
                if cfg!(target_os = "macos") =>
            {
                "cursorScreen"
            }
            (_, Some(value)) => value,
            _ => return,
        };
        let mut selected = previous;
        let hint = match pointer {
            "/hotkey/mode" => Some("settings.recording.modeDesc"),
            "/selectionVoiceEditPlanFormat" => {
                Some("settings.selectionWorkspace.editPlanFormatDesc")
            }
            "/capsuleDisplayMode" => Some("settings.recording.capsuleDisplayModeDesc"),
            "/windowsInsertionMode" => Some("settings.recording.windowsInsertionModeDesc"),
            "/windowsSendInputNewlineMode" => {
                Some("settings.recording.windowsSendInputNewlineModeDesc")
            }
            "/macosNewlineMode" => Some("settings.recording.macosNewlineModeDesc"),
            "/pasteShortcut" => Some("settings.recording.pasteShortcutDesc"),
            _ => None,
        };
        let segmented = matches!(
            pointer,
            "/hotkey/mode" | "/themeMode" | "/capsuleStyle" | "/selectionVoiceEditPlanFormat"
        );
        let caption = |key: &'static str| if key.contains('.') { view.t(key) } else { key };
        ui.push_id(pointer, |ui| {
            row(ui, view.t(label), hint.map(|key| view.t(key)), |ui| {
                ui.add_enabled_ui(!view.busy("update_setting_fields"), |ui| {
                    if segmented {
                        design::segments(ui, |ui| {
                            for &(value, key) in options {
                                design::segment_value(ui, &mut selected, value, caption(key));
                            }
                        });
                    } else {
                        let title = options
                            .iter()
                            .find(|option| option.0 == previous)
                            .map(|option| caption(option.1))
                            .unwrap_or(previous);
                        egui::ComboBox::from_id_salt("value")
                            .width(ui.available_width().min(240.0))
                            .truncate()
                            .selected_text(title)
                            .show_ui(ui, |ui| {
                                for &(value, key) in options {
                                    ui.selectable_value(&mut selected, value, caption(key));
                                }
                            });
                    }
                });
            });
        });
        if selected != previous {
            view.edit(pointer, Value::from(selected));
            if pointer == "/windowsInsertionMode" {
                view.edit(
                    "/windowsSendInputInsertionOnly",
                    Value::Bool(selected == "sendInput"),
                );
            }
        }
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
            row(ui, view.t(label), None, |ui| {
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
    }

    pub(crate) fn open_selection_controls(&mut self) {
        self.navigation.selection_open = true;
    }

    pub(super) fn selection_controls(&mut self, ui: &Ui, view: &mut crate::View<'_>) {
        let close = design::dialog(
            ui,
            "selection-extra-controls",
            view.t("settings.selectionWorkspace.extraControls"),
            560.0,
            |ui| {
                ui.weak(view.t("settings.selectionWorkspace.extraControlsDesc"));
                let mut automatic = view.prefs()["selectionVoiceIntentMode"] == "auto";
                if row(
                    ui,
                    view.t("settings.selectionWorkspace.autoIntent"),
                    Some(view.t("settings.selectionWorkspace.autoIntentDesc")),
                    |ui| {
                        switch(
                            ui,
                            view.t("settings.selectionWorkspace.autoIntent"),
                            &mut automatic,
                        )
                    },
                ) {
                    view.edit(
                        "/selectionVoiceIntentMode",
                        Value::from(if automatic { "auto" } else { "heuristic" }),
                    );
                }
                if !automatic {
                    self.text(
                        ui,
                        view,
                        "/selectionVoiceEditKeywords",
                        "settings.selectionWorkspace.editKeywords",
                        true,
                    );
                }
                self.choice(
                    ui,
                    view,
                    "/selectionVoiceEditPlanFormat",
                    "settings.selectionWorkspace.editPlanFormat",
                    &[
                        ("xml", "settings.selectionWorkspace.editPlanFormatXml"),
                        ("json", "settings.selectionWorkspace.editPlanFormatJson"),
                    ],
                );
                const PROMPT: &str = "/selectionVoiceEditSystemPrompt";
                self.text(
                    ui,
                    view,
                    PROMPT,
                    "settings.selectionWorkspace.editSystemPrompt",
                    true,
                );
                let mut done = false;
                ui.horizontal_wrapped(|ui| {
                    if ui
                        .button(view.t("settings.selectionWorkspace.editSystemPromptReset"))
                        .clicked()
                    {
                        self.drafts.remove(PROMPT);
                        view.edit(PROMPT, Value::from(""));
                    }
                    ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
                        done = ui
                            .button(view.t("settings.selectionWorkspace.extraControlsDone"))
                            .clicked();
                    });
                });
                ui.weak(view.t("settings.selectionWorkspace.extraControlsSaveHint"));
                done
            },
        );
        if close {
            self.navigation.selection_open = false;
            ui.ctx().request_repaint();
        }
    }

    pub(super) fn text(
        &mut self,
        ui: &mut Ui,
        view: &mut crate::View<'_>,
        pointer: &'static str,
        label: &'static str,
        multiline: bool,
    ) {
        let keywords = pointer == "/selectionVoiceEditKeywords";
        let prompt = pointer == "/selectionVoiceEditSystemPrompt";
        let source = view.prefs().pointer(pointer).cloned().unwrap_or_default();
        if !(source.is_string()
            || (keywords && source.is_array())
            || ((keywords || prompt) && source.is_null()))
        {
            return;
        }
        ui.push_id(pointer, |ui| {
            let draft = self.draft(pointer, &source);
            if multiline {
                ui.strong(view.t(label));
                if keywords || prompt {
                    ui.weak(view.t(if keywords {
                        "settings.selectionWorkspace.editKeywordsDesc"
                    } else {
                        "settings.selectionWorkspace.editSystemPromptDesc"
                    }));
                }
            }
            let mut field = |ui: &mut Ui| {
                let edit = if multiline {
                    let mut edit = egui::TextEdit::multiline(&mut draft.text)
                        .desired_rows(if keywords {
                            5
                        } else if prompt {
                            7
                        } else {
                            10
                        })
                        .desired_width(f32::INFINITY);
                    if prompt {
                        edit = edit.hint_text(
                            view.t("settings.selectionWorkspace.editSystemPromptPlaceholder"),
                        );
                    }
                    if !keywords && !prompt {
                        edit = edit.code_editor();
                    }
                    edit
                } else {
                    egui::TextEdit::singleline(&mut draft.text)
                        .desired_width(ui.available_width().min(360.0))
                };
                ui.add_enabled(!draft.submitted, edit)
            };
            let response = if multiline {
                field(ui)
            } else {
                row(ui, view.t(label), None, field)
            };
            draft.focused = response.has_focus();
            if response.changed() {
                if keywords
                    && view.prefs()["selectionVoiceIntentMode"] != "heuristic"
                    && !view.busy("update_setting_fields")
                {
                    view.edit("/selectionVoiceIntentMode", Value::from("heuristic"));
                }
                draft.candidate = Some(if keywords {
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
    }
}
