mod composer;
mod conversation;
mod materials;

use super::*;
use composer::Composer;
use materials::Materials;
use uuid::Uuid;

struct Sent {
    text: String,
    turn: Option<String>,
    cancel: bool,
}

pub(super) struct Ask {
    quick: bool,
    conversation: Option<String>,
    snapshot: Value,
    connected: bool,
    read_current: bool,
    next_read: Instant,
    expanded: bool,
    presentation: Option<u64>,
    expanding: Option<String>,
    composer: Composer,
    materials: Materials,
    deep: bool,
    sent: Option<Sent>,
    recover: Option<String>,
    result_edit: (String, String, String),
    qa_preview: Option<Value>,
    qa_outcome: Option<String>,
    retry: Option<(Value, String)>,
    sources: Option<String>,
    jump: bool,
    closing: bool,
}

impl Ask {
    pub(super) fn new(panel: Panel) -> Self {
        Self {
            quick: panel == Panel::QuickAnswer,
            conversation: None,
            snapshot: Value::Null,
            connected: false,
            read_current: panel == Panel::Ask,
            next_read: Instant::now(),
            expanded: false,
            presentation: None,
            expanding: None,
            composer: Composer::new(),
            materials: Materials::default(),
            deep: false,
            sent: None,
            recover: None,
            result_edit: Default::default(),
            qa_preview: None,
            qa_outcome: None,
            retry: None,
            sources: None,
            jump: false,
            closing: false,
        }
    }

    pub(super) fn composing(&self, context: &Context) -> bool {
        self.composer.composing(context)
    }

    pub(super) fn activate(&mut self, connection: &mut Connection) {
        if self.closing {
            connection.pending.clear();
            self.change_session(connection, None);
        }
        self.closing = false;
        self.read_current = !self.quick;
        self.composer.activate();
        connection.refresh = true;
    }

    fn change_session(&mut self, connection: &mut Connection, id: Option<String>) {
        if self.conversation == id {
            return;
        }
        // Never let a previous editor, preview or delayed receipt affect the new conversation.
        connection.pending.retain(|_, (name, _)| {
            matches!(
                *name,
                "ask_focused" | "ask_window_hide" | "qa_window_dismiss"
            )
        });
        self.conversation = id;
        self.snapshot = Value::Null;
        self.connected = false;
        self.sent = None;
        self.retry = None;
        self.recover = None;
        self.result_edit = Default::default();
        self.qa_preview = None;
        self.qa_outcome = None;
        self.materials = Materials::default();
        self.composer.reset();
        self.deep = false;
        self.sources = None;
        self.expanding = None;
        self.jump = true;
        connection.refresh = true;
    }

    pub(super) fn event(
        &mut self,
        context: &Context,
        connection: &mut Connection,
        name: &str,
        event: Value,
    ) {
        if self.quick {
            connection.refresh = true;
            return;
        }
        match name {
            "ask:window" => match event["type"].as_str() {
                Some("activated" | "sessionChanged") => {
                    self.composer.focus_packet(&event);
                    if event["type"] == "activated" {
                        self.activate(connection);
                        context.send_viewport_cmd(ViewportCommand::Focus);
                    } else {
                        // A reference command creates a new session before returning its id.
                        self.read_current = true;
                        connection.refresh = true;
                        if !self.materials.changing(connection)
                            && event.get("conversationId").is_some()
                        {
                            self.change_session(
                                connection,
                                event["conversationId"].as_str().map(str::to_owned),
                            );
                        }
                    }
                }
                Some("themeChanged") => {
                    apply_theme(context, event["themeMode"].as_str().unwrap_or("system"))
                }
                Some("notice") => connection.error = Some(error_text(&event["error"])),
                Some("hidden") => {
                    self.change_session(connection, None);
                    self.closing = true;
                }
                Some("referenceInvalidated") => self.invalidate_reference(connection, &event),
                _ => {}
            },
            "ask-reference-invalidated" => self.invalidate_reference(connection, &event),
            "ask:voice" => self.composer.voice(context, connection, event),
            "ask:event" => self.feed(connection, &event),
            "refresh" => {
                self.read_current = true;
                connection.refresh = true;
            }
            _ => {}
        }
    }

    fn invalidate_reference(&mut self, connection: &mut Connection, event: &Value) {
        if event["conversationId"].is_string()
            && event["conversationId"].as_str() != self.conversation.as_deref()
        {
            return;
        }
        self.change_session(connection, None);
        self.read_current = true;
        connection.error = Some("askReferenceUnavailable".into());
    }

    fn feed(&mut self, connection: &mut Connection, event: &Value) {
        if self.conversation.as_deref() != event["conversationId"].as_str() {
            return;
        }
        let sequence = self.snapshot["sequence"].as_u64().unwrap_or_default();
        let Some(next) = event["sequence"].as_u64() else {
            connection.refresh = true;
            return;
        };
        if next <= sequence {
            return;
        }
        // Apply only contiguous chunks. Coalesce structural changes and gaps into a snapshot.
        if next == sequence + 1 && event["type"] == "answerDelta" {
            if let Some(turn) = self.snapshot["turns"].as_array_mut().and_then(|turns| {
                turns.iter_mut().find(|turn| {
                    turn["turnId"] == event["turnId"]
                        && turn["assistantMessage"]["messageId"] == event["messageId"]
                })
            }) {
                if let (Value::String(text), Some(delta)) = (
                    &mut turn["assistantMessage"]["text"],
                    event["text"].as_str(),
                ) {
                    text.push_str(delta);
                    turn["status"] = json!("writing");
                    self.snapshot["sequence"] = json!(next);
                    return;
                }
            }
        }
        connection.refresh = true;
    }

    fn refresh(&mut self, ui: &Ui, connection: &mut Connection) {
        if self.materials.changing(connection)
            || (self.quick && self.qa_busy(connection))
            || connection.busy("ask_current")
            || connection.busy("ask_snapshot")
            || connection.busy("qa_get_snapshot")
        {
            return;
        }
        let now = Instant::now();
        if !connection.refresh {
            if !self.connected || (!self.quick && self.conversation.is_none()) {
                return;
            }
            if now < self.next_read {
                ui.ctx().request_repaint_after(self.next_read - now);
                return;
            }
        }
        let sent = if self.quick {
            connection.send("qa_get_snapshot", Value::Null)
        } else if self.read_current {
            self.read_current = false;
            connection.send("ask_current", Value::Null)
        } else if let Some(id) = &self.conversation {
            connection.send("ask_snapshot", json!({"conversationId":id}))
        } else {
            false
        };
        connection.refresh = false;
        if !sent {
            self.connected = false;
        }
    }

    pub(super) fn failed(&mut self, command: &str, connection: &mut Connection) {
        match command {
            "ask_current" | "ask_snapshot" | "qa_get_snapshot" => {
                self.connected = false;
                connection.refresh = false;
                self.read_current = !self.quick;
            }
            "ask_submit" | "qa_submit_text" => {
                if connection.error.as_deref() == Some("askReferenceNewConversationRequired") {
                    self.materials.invalidated = true;
                }
                self.restore_draft();
                connection.refresh = true;
            }
            "ask_window_hide" | "qa_window_dismiss" => self.closing = false,
            "ask_ack_voice" | "ask_sync_editor" | "ask_focused" => self.composer.failed(command),
            "ask_set_turn_reference" | "ask_revoke_turn_reference" | "ask_new_conversation" => {
                self.read_current = true;
                connection.refresh = true;
            }
            _ => connection.refresh = true,
        }
    }

    pub(super) fn reply(
        &mut self,
        context: &Context,
        connection: &mut Connection,
        command: &str,
        args: Value,
        data: Value,
    ) {
        match command {
            "ask_current" | "ask_snapshot" if self.materials.changing(connection) => {
                self.read_current = true;
                connection.refresh = true;
            }
            "ask_current" => {
                self.apply_layout(context, &data["layout"]);
                self.composer.focus_packet(&data);
                if let Some(mode) = data["themeMode"].as_str() {
                    apply_theme(context, mode);
                }
                if data["notice"].is_object() {
                    connection.error = Some(error_text(&data["notice"]));
                }
                self.change_session(
                    connection,
                    data["conversationId"].as_str().map(str::to_owned),
                );
                self.connected = self.conversation.is_none() || self.snapshot.is_object();
                connection.refresh = self.conversation.is_some() || self.read_current;
            }
            "ask_snapshot" | "qa_get_snapshot" => {
                if !data.is_object() || (!self.quick && data["sequence"].as_u64().is_none()) {
                    connection.error = Some("common.operationFailed".into());
                    self.failed(command, connection);
                    return;
                }
                if self.quick {
                    let id = data["conversationId"].as_str().map(str::to_owned);
                    if data["sessionId"] != self.snapshot["sessionId"]
                        || data["editApplyAvailable"] != true
                    {
                        self.qa_preview = None;
                    }
                    if self.conversation.is_some() && self.conversation != id {
                        self.change_session(connection, id);
                    } else {
                        self.conversation = id;
                    }
                } else if data["conversationId"].as_str() != self.conversation.as_deref() {
                    self.read_current = true;
                    connection.refresh = true;
                    return;
                } else if data["sequence"].as_u64() < self.snapshot["sequence"].as_u64() {
                    return;
                }
                if !self.quick
                    && self.snapshot["turnReference"].is_object()
                    && data["turnReference"].is_null()
                {
                    self.materials.invalidated = true;
                    connection.error = Some("askReferenceUnavailable".into());
                }
                self.connected = true;
                self.snapshot = data;
                self.next_read = Instant::now()
                    + if self.working() || self.sent.is_some() || self.processing() {
                        Duration::from_millis(500)
                    } else {
                        Duration::from_secs(3)
                    };
                if !self.quick {
                    self.reconcile(context, connection);
                    self.materials.validate(&self.snapshot, connection);
                }
            }
            "ask_submit" | "qa_submit_text" => {
                if !self.quick && !data["turnId"].is_string() {
                    self.failed(command, connection);
                    connection.error = Some("qa.compact.sendError".into());
                    return;
                }
                self.retry = None;
                if let Some(sent) = &mut self.sent {
                    sent.turn = data["turnId"].as_str().map(str::to_owned);
                    if sent.cancel {
                        if self.quick {
                            connection.send("qa_cancel_turn", Value::Null);
                        } else {
                            connection.send(
                                "ask_cancel",
                                json!({"conversationId":self.conversation,"turnId":sent.turn}),
                            );
                        }
                        self.restore_draft();
                    } else if self.quick {
                        self.sent = None;
                    }
                }
                connection.refresh = true;
            }
            "ask_expand_chat" => {
                if data["generation"].is_number() {
                    self.apply_layout(context, &data);
                } else {
                    self.expand(context);
                }
            }
            "get_selection_voice_preview" if args["qaSessionId"] == self.snapshot["sessionId"] => {
                if data["text"].is_string() && self.snapshot["editApplyAvailable"] == true {
                    self.qa_preview = Some(data);
                    self.jump = true;
                } else {
                    connection.error = Some("qa.editApplyUnavailable".into());
                }
            }
            "confirm_selection_voice_preview" | "revert_selection_voice_preview" => {
                if args["qaSessionId"] == self.snapshot["sessionId"] {
                    self.qa_preview = None;
                    self.qa_outcome = data.as_str().map(str::to_owned);
                }
                connection.refresh = true;
            }
            "ask_ack_voice" | "ask_sync_editor" | "ask_focused" => {
                self.composer.reply(command, &args, data)
            }
            "ask_set_turn_reference"
            | "ask_revoke_turn_reference"
            | "ask_new_conversation"
            | "ask_get_attachment_preview" => {
                self.material_reply(context, connection, command, args, data)
            }
            "ask_window_hide" | "qa_window_dismiss" => self.closing = true,
            "ask_open_source" => {}
            _ => connection.refresh = true,
        }
    }

    fn apply_layout(&mut self, context: &Context, layout: &Value) {
        let Some(generation) = layout["generation"].as_u64() else {
            return;
        };
        let expanded = layout["expanded"] == true;
        if self.presentation.is_some_and(|old| {
            old > generation || (old == generation && (!expanded || self.expanded))
        }) {
            return;
        }
        self.presentation = Some(generation);
        self.expanding = None;
        let bounds = rows(&layout["bounds"]);
        if let [x, y, width, height] = bounds {
            if let (Some(x), Some(y), Some(width), Some(height)) =
                (x.as_f64(), y.as_f64(), width.as_f64(), height.as_f64())
            {
                self.expanded = expanded;
                context.send_viewport_cmd(ViewportCommand::InnerSize(vec2(
                    width as f32,
                    height as f32,
                )));
                context.send_viewport_cmd(ViewportCommand::OuterPosition(egui::pos2(
                    x as f32, y as f32,
                )));
                return;
            }
        }
        if expanded {
            self.expand(context);
        }
    }

    fn expand(&mut self, context: &Context) {
        if self.expanded {
            return;
        }
        self.expanded = true;
        let current = context.content_rect().size();
        context.send_viewport_cmd(ViewportCommand::InnerSize(current.max(vec2(800.0, 600.0))));
    }

    fn reconcile(&mut self, context: &Context, connection: &mut Connection) {
        let submission = &self.snapshot["submission"];
        let id = submission["currentTurnId"].as_str();
        if !self.expanded && !rows(&self.snapshot["turns"]).is_empty() {
            if let Some(turn) = id.filter(|_| {
                matches!(
                    submission["route"].as_str(),
                    Some("answer" | "selectionAnswer")
                )
            }) {
                if self.expanding.as_deref() != Some(turn)
                    && connection.send(
                        "ask_expand_chat",
                        json!({"conversationId":self.conversation,"turnId":turn}),
                    )
                {
                    self.expanding = Some(turn.to_owned());
                }
            } else {
                self.expand(context);
                return;
            }
        }
        let Some(turn) = self.sent.as_ref().and_then(|sent| sent.turn.as_deref()) else {
            return;
        };
        if self.snapshot["activeTurnId"] == turn {
            return;
        }
        if id == Some(turn)
            && (matches!(
                submission["delivery"].as_str(),
                Some("retained" | "unknown")
            ) || matches!(submission["status"].as_str(), Some("failed" | "cancelled"))
                || submission["route"] == "clarify")
        {
            self.restore_draft();
        } else if id == Some(turn)
            || rows(&self.snapshot["turns"])
                .iter()
                .any(|item| item["turnId"] == turn)
        {
            self.sent = None;
        }
    }

    fn working(&self) -> bool {
        self.snapshot["activeTurnId"].is_string()
            || matches!(
                self.snapshot["phase"].as_str(),
                Some("recording" | "thinking" | "transcribing")
            )
    }

    fn processing(&self) -> bool {
        rows(&self.snapshot["attachments"])
            .iter()
            .any(|item| item["state"] == "processing")
    }

    fn restore_draft(&mut self) {
        if let Some(sent) = self.sent.take() {
            if self.composer.text.is_empty() {
                self.composer.replace(sent.text);
            } else {
                self.recover = Some(sent.text);
            }
        }
    }

    fn submit(&mut self, connection: &mut Connection) {
        let text = self.composer.text.trim();
        if text.is_empty() {
            return;
        }
        let submitted = if self.quick {
            connection.send(
                "qa_submit_text",
                json!({"text":text,"expectedSessionId":self.snapshot["sessionId"]}),
            )
        } else {
            let mut request = json!({"conversationId":self.conversation,"text":text,
                "attachmentIds":rows(&self.snapshot["attachments"]).iter().map(|item| &item["attachmentId"]).collect::<Vec<_>>(),
                "options":{"deepThinking":self.deep}});
            let id = self
                .retry
                .as_ref()
                .filter(|(previous, _)| previous == &request)
                .map(|(_, id)| id.clone())
                .unwrap_or_else(|| Uuid::new_v4().simple().to_string());
            self.retry = Some((request.clone(), id.clone()));
            request["clientRequestId"] = json!(id);
            connection.send("ask_submit", json!({"request":request}))
        };
        if submitted {
            connection.error = None;
            self.qa_outcome = None;
            self.sent = Some(Sent {
                text: std::mem::take(&mut self.composer.text),
                turn: None,
                cancel: false,
            });
            self.composer.replace(String::new());
            self.jump = true;
        }
    }

    fn stop(&mut self, connection: &mut Connection) {
        if let Some(sent) = &mut self.sent {
            if sent.turn.is_none() {
                sent.cancel = true;
                return;
            }
        }
        if self.quick {
            connection.send("qa_cancel_turn", Value::Null);
        } else if let Some(turn) = self.snapshot["activeTurnId"]
            .as_str()
            .or_else(|| self.sent.as_ref()?.turn.as_deref())
        {
            connection.send(
                "ask_cancel",
                json!({"conversationId":self.conversation,"turnId":turn}),
            );
        }
    }

    pub(super) fn show(
        &mut self,
        ui: &mut Ui,
        labels: &Labels,
        connection: &mut Connection,
        dismiss: bool,
        window_close: bool,
    ) {
        if self.closing {
            return;
        }
        if !self.quick {
            self.composer.report_focus(ui, connection);
        }
        let close = header(
            ui,
            labels,
            "selectionAsk",
            labels.t(if self.quick {
                "qa.title"
            } else {
                "selectionAsk.title"
            }),
            "",
        );
        let pending = connection.busy("ask_submit") || connection.busy("qa_submit_text");
        if dismiss && !window_close && self.qa_preview.is_some() {
            if !self.qa_busy(connection) {
                self.qa_preview = None;
            }
        } else if dismiss && !window_close && self.materials.dismiss(connection) {
            self.composer.activate();
        } else if dismiss && !window_close && pending {
            self.stop(connection);
        } else if close || dismiss {
            self.closing = connection.send(
                if self.quick {
                    "qa_window_dismiss"
                } else {
                    "ask_window_hide"
                },
                Value::Null,
            );
            return;
        }
        self.refresh(ui, connection);
        if !self.connected && self.snapshot.is_null() {
            ui.vertical_centered(|ui| {
                if connection.busy("ask_current")
                    || connection.busy("ask_snapshot")
                    || connection.busy("qa_get_snapshot")
                    || self.materials.changing(connection)
                {
                    ui.spinner();
                } else if ui.button(labels.t("common.retry")).clicked() {
                    self.activate(connection);
                    connection.error = None;
                }
            });
            return;
        }
        if !self.quick && self.conversation.is_none() {
            if ui
                .add_enabled(
                    !connection.busy("ask_new_conversation"),
                    egui::Button::new(labels.t("askTurnReference.fresh")),
                )
                .clicked()
            {
                connection.send("ask_new_conversation", Value::Null);
            }
            return;
        }
        if !self.connected && ui.button(labels.t("common.retry")).clicked() {
            self.activate(connection);
            connection.error = None;
        }
        let working = self.working() || self.sent.is_some();
        let editable = self.connected
            && !pending
            && !self.materials.changing(connection)
            && (!self.quick
                || (!working && self.qa_preview.is_none() && !self.qa_busy(connection)));
        if self.materials.open() {
            self.composer
                .inactive(connection, self.conversation.as_deref());
            self.show_material(ui, labels, connection);
            return;
        }
        let reference_used = self.reference_used();
        let available = editable && !working && !reference_used && !self.materials.busy(connection);
        let can_send = available
            && rows(&self.snapshot["attachments"])
                .iter()
                .all(|a| a["state"] == "ready");
        let narrow = ui.available_width() < 465.0;
        let footer = if narrow { 132.0 } else { 104.0 };
        let history_height = (ui.available_height() - footer).max(26.0);
        self.conversation_view(ui, labels, connection, history_height);
        let enter = self.composer.show(
            ui,
            labels,
            connection,
            if self.quick {
                None
            } else {
                self.conversation.as_deref()
            },
            editable,
        );
        let mut send = enter && can_send;
        ui.horizontal_wrapped(|ui| {
            if working {
                let stopping = connection.busy("qa_cancel_turn")
                    || connection.busy("ask_cancel")
                    || self.sent.as_ref().is_some_and(|sent| sent.cancel);
                if ui
                    .add_enabled(!stopping, egui::Button::new(labels.t("qa.stop")))
                    .clicked()
                {
                    self.stop(connection);
                }
            } else {
                send |= ui
                    .add_enabled(
                        can_send && !self.composer.text.trim().is_empty(),
                        egui::Button::new(labels.t("qa.composerSend"))
                            .fill(ui.visuals().selection.bg_fill),
                    )
                    .clicked();
            }
            if self.quick {
                let recording = self.snapshot["phase"] == "recording";
                let mic = if recording {
                    "qa_stop_recording"
                } else {
                    "qa_toggle_recording"
                };
                let ready = self.connected
                    && (!working || recording)
                    && !self.qa_busy(connection)
                    && self.qa_preview.is_none();
                if ui
                    .add_enabled(
                        ready,
                        egui::Button::new(labels.t(if recording {
                            "qa.micStop"
                        } else {
                            "qa.micLabel"
                        })),
                    )
                    .clicked()
                {
                    self.qa_outcome = None;
                    connection.send(mic, Value::Null);
                }
                if let Some(mut mode) = self.snapshot["editInstructionMode"].as_bool() {
                    if ui
                        .add_enabled(
                            ready && !recording,
                            egui::Checkbox::new(&mut mode, labels.t("qa.editInstructionMode")),
                        )
                        .changed()
                    {
                        connection.send("qa_set_edit_instruction_mode", json!({"enabled":mode}));
                    }
                }
            } else {
                self.material_actions(ui, labels, connection, available);
                ui.checkbox(&mut self.deep, labels.text("深度思考", "Deep thinking"));
            }
        });
        if send {
            self.submit(connection);
        }
    }
}

fn error_text(value: &Value) -> String {
    value["message"]
        .as_str()
        .or_else(|| value.as_str())
        .unwrap_or("common.operationFailed")
        .to_owned()
}
