use super::*;
use egui::text::{CCursor, CCursorRange};

pub(super) struct Composer {
    pub(super) text: String,
    mount: String,
    revision: u64,
    focus: Option<(u64, u64)>,
    focus_sequence: u64,
    focused: bool,
    heartbeat: Instant,
    autofocus: bool,
    ime: bool,
    caret: Option<usize>,
    selection: (usize, usize),
    target: Value,
    sync_needed: bool,
    sync_after: Instant,
    recording: Option<String>,
    transcript: Option<String>,
    claimed: bool,
}

impl Composer {
    pub(super) fn new() -> Self {
        Self {
            text: String::new(),
            mount: Uuid::new_v4().to_string(),
            revision: 0,
            focus: None,
            focus_sequence: 0,
            focused: false,
            heartbeat: Instant::now(),
            autofocus: true,
            ime: false,
            caret: None,
            selection: (0, 0),
            target: Value::Null,
            sync_needed: true,
            sync_after: Instant::now(),
            recording: None,
            transcript: None,
            claimed: false,
        }
    }

    pub(super) fn reset(&mut self) {
        let mut next = Self::new();
        next.focus = self.focus;
        next.focus_sequence = self.focus_sequence;
        next.focused = self.focused;
        *self = next;
    }

    pub(super) fn activate(&mut self) {
        self.autofocus = true;
        self.heartbeat = Instant::now();
        self.sync_needed = true;
    }

    pub(super) fn replace(&mut self, text: String) {
        self.caret = Some(text.chars().count());
        self.text = text;
        self.autofocus = true;
        self.invalidate();
    }

    fn invalidate(&mut self) {
        self.revision += 1;
        self.recording = None;
        self.transcript = None;
        self.claimed = false;
        self.sync_needed = true;
    }

    pub(super) fn focus_packet(&mut self, packet: &Value) {
        if let (Some(epoch), Some(request)) = (
            packet["focusEpoch"].as_u64(),
            packet["focusRequest"].as_u64(),
        ) {
            if self.focus.is_none_or(|old| old < (epoch, request)) {
                self.focus = Some((epoch, request));
                self.invalidate();
                self.autofocus = true;
            }
        }
    }

    pub(super) fn report_focus(&mut self, ui: &Ui, connection: &mut Connection) {
        let focused = ui.input(|i| i.focused);
        let changed = focused != self.focused;
        if changed {
            self.focused = focused;
            self.invalidate();
            self.autofocus = focused;
            self.ime = false;
            // Focus loss must not wait behind a heartbeat. The host orders these by sequence.
            connection
                .pending
                .retain(|_, (name, _)| *name != "ask_focused");
        }
        let now = Instant::now();
        if changed || (focused && now >= self.heartbeat && !connection.busy("ask_focused")) {
            self.focus_sequence += 1;
            connection.send(
                "ask_focused",
                json!({"focused":focused,"sequence":self.focus_sequence}),
            );
            self.heartbeat = now + Duration::from_millis(650);
        }
        if focused && !connection.busy("ask_focused") {
            ui.ctx()
                .request_repaint_after(self.heartbeat.saturating_duration_since(now));
        }
    }

    pub(super) fn composing(&self, context: &Context) -> bool {
        self.ime || context.input(|i| i.events.iter().any(|e| matches!(e, egui::Event::Ime(_))))
    }

    pub(super) fn inactive(&mut self, connection: &mut Connection, conversation: Option<&str>) {
        if let Some(id) = conversation {
            self.sync(connection, id, false);
        }
    }

    fn sync(&mut self, connection: &mut Connection, id: &str, editable: bool) {
        let Some((epoch, request)) = self.focus else {
            return;
        };
        if self.target["editable"].as_bool() != Some(editable) {
            self.invalidate();
        }
        if !self.sync_needed {
            return;
        }
        // The wire format uses DOM UTF-16 offsets. egui cursors count Unicode scalar values.
        let utf16 = |index| {
            self.text
                .chars()
                .take(index)
                .map(char::len_utf16)
                .sum::<usize>()
        };
        self.target = json!({"conversationId":id,"mountId":self.mount,"editorId":self.mount,
            "revision":self.revision,"editable":editable,
            "selectionStart":utf16(self.selection.0),"selectionEnd":utf16(self.selection.1)});
        if self.focused && Instant::now() >= self.sync_after && !connection.busy("ask_sync_editor")
        {
            self.sync_needed = !connection.send(
                "ask_sync_editor",
                json!({"focusEpoch":epoch,"focusRequest":request,"editor":self.target}),
            );
        }
    }

    pub(super) fn voice(&mut self, context: &Context, connection: &mut Connection, event: Value) {
        let Some(id) = event["recordingId"].as_str() else {
            return;
        };
        if !context.input(|i| i.focused)
            || self.target["editable"] != true
            || self.target["revision"].as_u64() != Some(self.revision)
            || self.focus.map(|focus| focus.0) != event["focusEpoch"].as_u64()
            || [
                "conversationId",
                "mountId",
                "editorId",
                "revision",
                "selectionStart",
                "selectionEnd",
            ]
            .iter()
            .any(|key| event[*key] != self.target[*key])
        {
            return;
        }
        if event["type"] == "started" {
            self.recording = Some(id.to_owned());
            self.claimed = false;
            self.transcript = None;
            return;
        }
        if self.recording.as_deref() != Some(id) {
            return;
        }
        match event["type"].as_str() {
            Some("cancelled" | "failed") => {
                if event["type"] == "failed" {
                    connection.error = Some("qa.compact.microphoneError".into());
                }
                self.invalidate();
            }
            Some("transcribed") if self.transcript.is_none() => {
                if let Some(text) = event["text"]
                    .as_str()
                    .filter(|text| !text.trim().is_empty())
                {
                    self.transcript = Some(text.to_owned());
                } else {
                    self.invalidate();
                }
            }
            _ => {}
        }
    }

    pub(super) fn reply(&mut self, command: &str, args: &Value, data: Value) {
        match command {
            "ask_focused" => self.focus_packet(&data),
            "ask_sync_editor" if data == false && args["editor"] == self.target => {
                self.failed(command)
            }
            "ask_ack_voice" if args["recordingId"].as_str() == self.recording.as_deref() => {
                if data == true {
                    self.claimed = true;
                } else {
                    self.invalidate();
                }
            }
            _ => {}
        }
    }

    pub(super) fn failed(&mut self, command: &str) {
        if command == "ask_ack_voice" {
            self.invalidate();
        }
        if command == "ask_sync_editor" {
            self.sync_needed = true;
            self.sync_after = Instant::now() + Duration::from_millis(150);
        }
    }

    pub(super) fn show(
        &mut self,
        ui: &mut Ui,
        labels: &Labels,
        connection: &mut Connection,
        conversation: Option<&str>,
        editable: bool,
    ) -> bool {
        let id = ui.make_persistent_id(("composer", &self.mount));
        if self.autofocus && editable && ui.input(|input| input.focused) {
            ui.memory_mut(|memory| memory.request_focus(id));
            self.autofocus = false;
        }
        let composing = self.composing(ui.ctx());
        let enter = editable
            && ui.memory(|memory| memory.has_focus(id))
            && !composing
            && ui.input_mut(|input| {
                !input.modifiers.shift && input.consume_key(egui::Modifiers::NONE, Key::Enter)
            });
        ui.input(|i| {
            for event in &i.events {
                if let egui::Event::Ime(ime) = event {
                    self.ime =
                        matches!(ime, egui::ImeEvent::Preedit { text, .. } if !text.is_empty());
                }
            }
        });
        let hint = if self.recording.is_some() {
            "qa.voiceInputPlaceholder"
        } else {
            "qa.composerPlaceholder"
        };
        let output = egui::ScrollArea::vertical()
            .id_salt((id, "scroll"))
            .max_height(54.0)
            .auto_shrink([false, false])
            .show(ui, |ui| {
                egui::TextEdit::multiline(&mut self.text)
                    .id(id)
                    .interactive(editable)
                    .hint_text(labels.t(hint))
                    .desired_rows(2)
                    .desired_width(ui.available_width())
                    .show(ui)
            })
            .inner;
        let mut state = output.state;
        let mut selection = self.selection;
        if let Some(range) = output.cursor_range {
            let a = range.primary.index;
            let b = range.secondary.index;
            selection = (a.min(b).into(), a.max(b).into());
        }
        if let Some(index) = self.caret.take().filter(|_| !output.response.changed()) {
            selection = (index, index);
            state
                .cursor
                .set_char_range(Some(CCursorRange::one(CCursor::new(index))));
            state.store(ui.ctx(), id);
            ui.ctx().request_repaint();
        }
        if selection != self.selection || output.response.changed() {
            self.selection = selection;
            self.invalidate();
        }
        if let Some(conversation) = conversation {
            let active = editable && self.focused && output.response.has_focus() && !composing;
            self.sync(connection, conversation, active);
            if composing && !self.ime {
                ui.ctx().request_repaint();
            }
            // Validate again after this frame's input, including a click or edit racing the ack.
            if active && self.transcript.is_some() {
                if self.claimed {
                    if let Some(text) = self.transcript.take() {
                        let offset = self
                            .text
                            .char_indices()
                            .nth(selection.1)
                            .map_or(self.text.len(), |(byte, _)| byte);
                        self.text.insert_str(offset, &text);
                        self.caret = Some(selection.1 + text.chars().count());
                        self.invalidate();
                        ui.ctx().request_repaint();
                    }
                } else if !connection.busy("ask_ack_voice") {
                    connection.send("ask_ack_voice", json!({"recordingId":self.recording}));
                }
            }
        }
        enter
    }
}
