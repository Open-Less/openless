use super::*;

pub(super) struct Voice {
    intent: bool,
    snapshot: Value,
    state_read: bool,
    full_field: bool,
    reverted: bool,
    closing: bool,
    action: Option<&'static str>,
    next_read: Instant,
}

impl Voice {
    pub(super) fn new(kind: Panel) -> Self {
        Self {
            intent: kind == Panel::SelectionIntent,
            snapshot: Value::Null,
            state_read: false,
            full_field: false,
            reverted: false,
            closing: false,
            action: None,
            next_read: Instant::now(),
        }
    }

    pub(super) fn event(&mut self, connection: &mut Connection, name: &str) {
        if self.intent && name == "selection-voice-intent:shown" {
            connection.pending.clear();
            connection.error = None;
            *self = Self::new(Panel::SelectionIntent);
        }
        connection.refresh = true;
    }

    pub(super) fn failed(&mut self, command: &str, connection: &mut Connection) {
        if command == "get_linux_text_access_status" {
            self.full_field = false;
            return;
        }
        if command.starts_with("get_") {
            self.state_read = false;
            self.closing = false;
            connection.refresh = false;
            return;
        }
        self.closing = false;
        self.action = None;
        connection.refresh = true;
    }

    pub(super) fn reply(
        &mut self,
        connection: &mut Connection,
        command: &str,
        args: Value,
        data: Value,
    ) {
        match command {
            "get_linux_text_access_status" => self.full_field = data["enabled"] == true,
            "get_voice_edit_state" | "get_selection_voice_intent_prompt" => {
                if self.action.is_none() {
                    self.reverted &= self.snapshot["sessionId"] == data["sessionId"];
                    self.snapshot = data;
                    self.state_read = true;
                }
            }
            "cancel_voice_edit_session" if self.closing => {
                self.action = None;
                self.snapshot = data;
                self.closing = connection.send("voice_edit_window_close", args);
                if self.closing {
                    self.action = Some("voice_edit_window_close");
                }
            }
            "voice_edit_window_close"
            | "confirm_selection_voice_intent_prompt"
            | "cancel_selection_voice_intent_prompt" => {}
            _ if self.action == Some(command) => {
                self.reverted = command == "revert_voice_edit";
                self.action = None;
                self.snapshot = data;
                connection.refresh = true;
            }
            _ => {}
        }
    }

    fn run(&mut self, connection: &mut Connection, command: &'static str, intent: Option<&str>) {
        let args = if self.intent {
            intent.map_or(Value::Null, |intent| json!({"intent":intent}))
        } else if matches!(
            command,
            "start_voice_edit_session" | "capture_voice_edit_field"
        ) {
            Value::Null
        } else {
            json!({"sessionId":self.snapshot["sessionId"]})
        };
        if connection.send(command, args) {
            // A concurrent read or superseded instruction cannot restore a cancelled session.
            connection
                .pending
                .retain(|_, (name, _)| *name == command || *name == "get_linux_text_access_status");
            self.action = Some(command);
            connection.error = None;
            connection.refresh = false;
        } else {
            self.closing = false;
        }
    }

    pub(super) fn show(
        &mut self,
        ui: &mut Ui,
        labels: &Labels,
        connection: &mut Connection,
        dismiss: bool,
    ) {
        let command = if self.intent {
            "get_selection_voice_intent_prompt"
        } else {
            "get_voice_edit_state"
        };
        let periodic = !self.intent && !cfg!(target_os = "linux");
        if self.action.is_none()
            && !connection.busy(command)
            && (connection.refresh || (periodic && Instant::now() >= self.next_read))
        {
            if cfg!(target_os = "linux") && !self.intent && connection.refresh {
                connection.send("get_linux_text_access_status", Value::Null);
            }
            connection.refresh = false;
            connection.send(command, Value::Null);
            self.next_read = Instant::now() + Duration::from_millis(500);
        }
        if periodic && self.action.is_none() && !connection.busy(command) {
            ui.ctx()
                .request_repaint_after(self.next_read.saturating_duration_since(Instant::now()));
        }
        let close = if self.intent {
            header(
                ui,
                labels,
                "sparkle",
                labels.t("selectionVoiceIntent.title"),
                labels.t("selectionVoiceIntent.subtitle"),
            )
        } else {
            header(
                ui,
                labels,
                "mic",
                labels.t("voiceEdit.title"),
                labels.t("voiceEdit.description"),
            )
        };
        if dismiss || close {
            self.closing = true;
        }
        if self.closing {
            if self.intent && self.action.is_none() {
                self.run(connection, "cancel_selection_voice_intent_prompt", None);
            } else if !self.intent
                && !matches!(
                    self.action,
                    Some(
                        "cancel_voice_edit_session"
                            | "voice_edit_window_close"
                            | "start_voice_edit_session"
                            | "capture_voice_edit_field"
                    )
                )
            {
                if self.state_read {
                    self.run(connection, "cancel_voice_edit_session", None);
                } else if !connection.busy(command) {
                    self.run(connection, "voice_edit_window_close", None);
                }
            }
        }
        if !self.state_read {
            if !connection.busy(command) {
                if ui.button(labels.t("common.retry")).clicked() {
                    connection.refresh = true;
                    connection.error = None;
                    ui.ctx().request_repaint();
                }
            } else {
                ui.spinner();
            }
            return;
        }
        if self.intent {
            self.picker(ui, labels, connection);
        } else {
            self.editor(ui, labels, connection);
        }
    }

    fn picker(&mut self, ui: &mut Ui, labels: &Labels, connection: &mut Connection) {
        let source = self.snapshot["sourceText"].as_str().unwrap_or_default();
        let editable = !source.trim().is_empty();
        egui::ScrollArea::vertical()
            .max_height((ui.available_height() - 82.0).max(36.0))
            .show(ui, |ui| {
                ui.strong(
                    self.snapshot["instruction"]
                        .as_str()
                        .unwrap_or(labels.t("selectionVoiceIntent.loading")),
                );
                if editable {
                    ui.weak(format!(
                        "{}{source}",
                        labels.t("selectionVoiceIntent.sourcePrefix")
                    ));
                }
            });
        ui.add_enabled_ui(self.action.is_none() && !self.closing, |ui| {
            ui.horizontal_wrapped(|ui| {
                ui.add_enabled_ui(
                    self.snapshot["instruction"].is_string()
                        && self.snapshot["sourceText"].is_string(),
                    |ui| {
                        if editable && ui.button(labels.t("selectionVoiceIntent.edit")).clicked() {
                            self.run(
                                connection,
                                "confirm_selection_voice_intent_prompt",
                                Some("edit"),
                            );
                        }
                        if ui
                            .button(labels.t("selectionVoiceIntent.compose"))
                            .clicked()
                        {
                            self.run(
                                connection,
                                "confirm_selection_voice_intent_prompt",
                                Some("compose"),
                            );
                        }
                    },
                );
                if ui.button(labels.t("selectionVoiceIntent.cancel")).clicked() {
                    self.run(connection, "cancel_selection_voice_intent_prompt", None);
                }
            });
        });
    }

    fn editor(&mut self, ui: &mut Ui, labels: &Labels, connection: &mut Connection) {
        let phase = self.snapshot["phase"].as_str().unwrap_or_default();
        let terminal = matches!(phase, "" | "completed" | "cancelled" | "outcome_unknown");
        let mut commands = Vec::new();
        if terminal {
            if !cfg!(target_os = "linux") || self.full_field {
                commands.push((
                    "start_voice_edit_session",
                    if phase.is_empty() {
                        "emptyStates.firstUse.voiceEditStart"
                    } else {
                        "voiceEdit.restart"
                    },
                ));
            }
            if cfg!(target_os = "linux") && self.full_field {
                commands.push((
                    "capture_voice_edit_field",
                    labels.text("读取并编辑当前字段", "Capture and edit the current field"),
                ));
                if phase == "completed" && !self.reverted {
                    commands.push((
                        "revert_voice_edit",
                        labels.text("撤销字段替换", "Undo field replacement"),
                    ));
                }
            }
        } else {
            match phase {
                "dictating" => {
                    commands.push(("finalize_voice_edit_dictation", "voiceEdit.finishDraft"))
                }
                "draft_ready" | "preview" => {
                    commands.push(("start_voice_edit_instruction", "voiceEdit.nextInstruction"));
                    commands.push(("commit_voice_edit_session", "voiceEdit.commit"));
                }
                "editing" => commands.push((
                    "finalize_voice_edit_instruction",
                    "voiceEdit.finishInstruction",
                )),
                _ => {}
            }
            commands.push(("cancel_voice_edit_session", "common.cancel"));
        }
        let context = &self.snapshot["context"];
        let turns = context["turns"]
            .as_array()
            .map(Vec::as_slice)
            .unwrap_or_default();
        let height = (ui.available_height() - 88.0).max(40.0);
        egui::ScrollArea::vertical()
            .max_height(height)
            .auto_shrink([false, false])
            .show(ui, |ui| {
                if terminal {
                    ui.add_space(((height - 125.0) * 0.35).max(0.0));
                    ui.vertical_centered(|ui| {
                        icons::icon(ui, "mic", 36.0, ui.visuals().hyperlink_color);
                        ui.strong(labels.t("emptyStates.firstUse.voiceEditTitle"));
                        ui.weak(labels.t("emptyStates.firstUse.voiceEditDesc"));
                        if cfg!(target_os = "linux") && !self.full_field {
                            ui.weak(labels.t("voiceEditLinuxHint"));
                        }
                        if phase == "outcome_unknown" {
                            ui.colored_label(
                                ui.visuals().warn_fg_color,
                                labels.text(
                                    "请先核对原输入框的内容",
                                    "Check the original field before trying again.",
                                ),
                            );
                        } else if phase == "completed" && !self.reverted {
                            ui.strong(labels.t("voiceEdit.phase.completed"));
                        } else if phase == "cancelled" {
                            ui.weak(labels.t("voiceEdit.phase.cancelled"));
                        }
                    });
                    return;
                }
                let phase_name = match phase {
                    "dictating" => "voiceEdit.phase.dictating",
                    "draft_ready" => "voiceEdit.phase.draft_ready",
                    "editing" => "voiceEdit.phase.editing",
                    "applying" => "voiceEdit.phase.applying",
                    "preview" => "voiceEdit.phase.preview",
                    "committing" => "voiceEdit.phase.committing",
                    _ => "common.loading",
                };
                ui.horizontal_wrapped(|ui| {
                    ui.strong(
                        labels
                            .t("voiceEdit.status")
                            .replace("{{phase}}", labels.t(phase_name)),
                    );
                    ui.weak(
                        labels
                            .t("voiceEdit.turns")
                            .replace("{{count}}", &turns.len().to_string()),
                    );
                });
                for (field, label) in [
                    ("draft", "voiceEdit.draft"),
                    ("preview", "voiceEdit.preview"),
                ] {
                    if let Some(text) = context[field].as_str().filter(|text| !text.is_empty()) {
                        if field == "preview" && context["preview"] == context["draft"] {
                            continue;
                        }
                        design::panel(ui).show(ui, |ui| {
                            ui.set_width(ui.available_width());
                            ui.weak(labels.t(label));
                            ui.label(text);
                        });
                    }
                }
                if !turns.is_empty() {
                    ui.strong(labels.t("voiceEdit.history"));
                }
                for (index, turn) in turns.iter().enumerate() {
                    let label = labels
                        .t("voiceEdit.turn")
                        .replace("{{count}}", &(index + 1).to_string());
                    ui.label(format!(
                        "{}  {}",
                        label,
                        turn["instructionRaw"].as_str().unwrap_or_default()
                    ));
                    if turn["instructionRaw"] != turn["instructionPolished"] {
                        ui.weak(labels.t("voiceEdit.polishedInstruction").replace(
                            "{{text}}",
                            turn["instructionPolished"].as_str().unwrap_or_default(),
                        ));
                    }
                    ui.weak(labels.t("voiceEdit.turnPreview").replace(
                        "{{text}}",
                        turn["previewAfter"].as_str().unwrap_or_default(),
                    ));
                    ui.separator();
                }
            });
        ui.horizontal_wrapped(|ui| {
            for (command, key) in commands {
                let can_cancel =
                    command == "cancel_voice_edit_session" && self.action != Some(command);
                let enabled = !self.closing && (self.action.is_none() || can_cancel);
                if ui
                    .add_enabled(enabled, egui::Button::new(labels.t(key)).wrap())
                    .clicked()
                {
                    self.run(connection, command, None);
                }
            }
            if self.action.is_some() {
                ui.spinner();
            }
        });
    }
}
