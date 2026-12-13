use crate::Page;
use openless_desktop_bridge::{Message, Request};
use serde_json::{json, Map, Value};
use std::collections::HashMap;
use std::sync::mpsc::{SyncSender, TrySendError};

type Key = &'static str;

#[derive(Default)]
struct Entry {
    command: Key,
    args: Value,
    data: Value,
    revision: u64,
    pending: Option<u64>,
    stale: bool,
    failed: bool,
}

pub(crate) struct Mutation {
    command: Key,
    args: Value,
    invalidate: &'static [Key],
}

pub(crate) struct Confirmation {
    pub(crate) title: String,
    pub(crate) disclosure: Option<(String, String)>,
    pub(crate) acknowledged: bool,
    pub(crate) mutation: Mutation,
}

impl Mutation {
    pub(crate) fn open_ask() -> Self {
        Self {
            command: "ask_window_open",
            args: Value::Null,
            invalidate: &[],
        }
    }
}

enum Pending {
    Read {
        key: Key,
        append: bool,
    },
    Write {
        command: Key,
        invalidate: &'static [Key],
        session: Option<String>,
        style: Option<String>,
    },
}

#[derive(Default)]
pub(crate) struct Store {
    pub(crate) shortcut: crate::shortcut::Capture,
    entries: HashMap<Key, Entry>,
    pending: HashMap<u64, Pending>,
    success: HashMap<Key, u64>,
    pending_edits: Map<String, Value>,
    next_id: u64,
    pub(crate) error: Option<String>,
}

#[derive(Default)]
pub(crate) struct Actions {
    queries: Vec<(Key, Key, Value, bool)>,
    writes: Vec<Mutation>,
    edits: Map<String, Value>,
    pub(crate) navigate: Option<Page>,
    pub(crate) service: Option<usize>,
    pub(crate) confirm: Option<Confirmation>,
    pub(crate) sign_in: bool,
    pub(crate) playback_visible: bool,
    pub(crate) invalidate: Vec<Key>,
}

pub(crate) struct View<'a> {
    pub(crate) store: &'a Store,
    pub(crate) strings: &'a Value,
    pub(crate) locale: &'a str,
    pub(crate) actions: &'a mut Actions,
}

impl<'a> View<'a> {
    pub(crate) fn localized(&self, key: &str) -> Option<&'a str> {
        self.strings[key].as_str()
    }

    pub(crate) fn t(&self, key: Key) -> &'a str {
        self.localized(key).unwrap_or(key)
    }

    pub(crate) fn data(&self, key: &str) -> &'a Value {
        self.store.data(key)
    }

    pub(crate) fn prefs(&self) -> &'a Value {
        &self.data("get_settings_snapshot")["preferences"]
    }

    pub(crate) fn read(&mut self, command: Key) {
        self.query(command, command, Value::Null);
    }

    pub(crate) fn query(&mut self, key: Key, command: Key, args: Value) {
        if let Some(entry) = self.store.entries.get(key) {
            if entry.command == command
                && entry.args == args
                && (!entry.stale || entry.pending.is_some())
            {
                return;
            }
        }
        if !self.actions.queries.iter().any(|query| query.0 == key) {
            self.actions.queries.push((key, command, args, false));
        }
    }

    pub(crate) fn more_history(&mut self) {
        let Some(cursor) = self.data("history")["nextCursor"].as_str() else {
            return;
        };
        if !self.loading("history") && !self.store.entries["history"].failed {
            self.actions
                .queries
                .push(("history", "history", json!({"beforeId":cursor}), true));
        }
    }

    pub(crate) fn revision(&self, key: &str) -> u64 {
        self.store.revision(key)
    }

    pub(crate) fn loading(&self, key: &str) -> bool {
        self.store
            .entries
            .get(key)
            .is_some_and(|entry| entry.pending.is_some())
            || self.actions.queries.iter().any(|query| query.0 == key)
    }

    pub(crate) fn settled(&self, key: &str) -> bool {
        self.store.entries.get(key).is_some_and(|entry| {
            !entry.stale && entry.pending.is_none() && (entry.revision > 0 || entry.failed)
        })
    }

    pub(crate) fn busy(&self, command: &str) -> bool {
        self.store.busy(command)
            || self
                .actions
                .writes
                .iter()
                .any(|write| write.command == command)
    }

    pub(crate) fn success(&self, command: &str) -> u64 {
        self.store.success.get(command).copied().unwrap_or(0)
    }

    pub(crate) fn run(&mut self, command: Key, args: Value, invalidate: &'static [Key]) {
        if !self.busy(command) {
            self.actions.writes.push(Mutation {
                command,
                args,
                invalidate,
            });
        }
    }

    pub(crate) fn confirm(
        &mut self,
        title: String,
        command: Key,
        args: Value,
        invalidate: &'static [Key],
    ) {
        self.actions.confirm = Some(Confirmation {
            title,
            disclosure: None,
            acknowledged: false,
            mutation: Mutation {
                command,
                args,
                invalidate,
            },
        });
    }

    pub(crate) fn require_acknowledgment(&mut self, details: String, label: String) {
        if let Some(confirmation) = self.actions.confirm.as_mut() {
            confirmation.disclosure = Some((details, label));
        }
    }

    pub(crate) fn edit(&mut self, key: Key, value: Value) {
        let pointer = if key.starts_with('/') {
            key.to_owned()
        } else {
            format!("/{key}")
        };
        self.actions.edits.insert(pointer, value);
    }

    pub(crate) fn navigate(&mut self, page: Page) {
        self.actions.navigate = Some(page);
    }
}

impl Store {
    pub(crate) fn with_settings(settings: Value) -> Self {
        let mut store = Self::default();
        if settings["preferences"].is_object() && settings["revision"].is_u64() {
            let command = "get_settings_snapshot";
            store.entries.insert(
                command,
                Entry {
                    command,
                    data: settings,
                    revision: 1,
                    ..Default::default()
                },
            );
        }
        store
    }

    pub(crate) fn revision(&self, key: &str) -> u64 {
        self.entries.get(key).map_or(0, |entry| entry.revision)
    }

    pub(crate) fn data(&self, key: &str) -> &Value {
        self.entries
            .get(key)
            .map_or(&Value::Null, |entry| &entry.data)
    }

    fn busy(&self, command: &str) -> bool {
        self.pending.values().any(
            |pending| matches!(pending, Pending::Write { command: name, .. } if *name == command),
        )
    }

    pub(crate) fn invalidate(&mut self, key: &str) {
        for (name, entry) in &mut self.entries {
            if *name != "today" && (key == "*" || *name == key || entry.command == key) {
                entry.stale = true;
                entry.failed = false;
            }
        }
    }

    pub(crate) fn can_retry(&self) -> bool {
        self.entries.values().any(|entry| entry.failed)
    }

    pub(crate) fn retry(&mut self) {
        for entry in self.entries.values_mut().filter(|entry| entry.failed) {
            entry.failed = false;
            entry.stale = true;
        }
        self.error = None;
    }

    pub(crate) fn set_today(&mut self, today: String) {
        if self.data("today").as_str().is_some_and(|day| day != today) {
            self.invalidate("get_activity_stats");
            self.invalidate("usage_history");
            self.invalidate("get_service_usage");
        }
        self.entries.entry("today").or_default().data = Value::String(today);
    }

    fn send(
        &mut self,
        sender: &SyncSender<Request>,
        command: Key,
        args: Value,
        pending: Pending,
    ) -> Option<u64> {
        self.next_id += 1;
        let id = self.next_id;
        let request = Request {
            id,
            command: command.into(),
            args,
        };
        match sender.try_send(request) {
            Ok(()) => {}
            Err(TrySendError::Full(mut request)) if command == "update_setting_fields" => {
                // Nothing reached the host. Merge these fields with any newer edits
                // on the next frame, without replaying an acknowledged mutation.
                if let Value::Object(edits) = request.args["edits"].take() {
                    self.pending_edits.extend(edits);
                }
                return None;
            }
            Err(_) => {
                self.error = Some("Desktop connection unavailable".into());
                return None;
            }
        }
        self.pending.insert(id, pending);
        Some(id)
    }

    pub(crate) fn needs_settings_retry(&self) -> bool {
        !self.pending_edits.is_empty() && !self.busy("update_setting_fields")
    }

    pub(crate) fn write(&mut self, sender: &SyncSender<Request>, mutation: Mutation) {
        let Mutation {
            command,
            args,
            invalidate,
        } = mutation;
        if !self.busy(command) {
            let session = args["sessionId"].as_str().map(str::to_owned);
            let style = args["stylePackId"].as_str().map(str::to_owned);
            if matches!(
                command,
                "repolish" | "retranscribe_recording" | "ask_window_open"
            ) {
                self.entries.remove(command);
            }
            self.send(
                sender,
                command,
                args,
                Pending::Write {
                    command,
                    invalidate,
                    session,
                    style,
                },
            );
        }
    }

    pub(crate) fn submit(&mut self, sender: &SyncSender<Request>, actions: Actions) {
        for (key, command, args, append) in actions.queries {
            let Some(id) = self.send(sender, command, args.clone(), Pending::Read { key, append })
            else {
                continue;
            };
            let entry = self.entries.entry(key).or_default();
            if !append {
                if entry.command != command || entry.args != args {
                    entry.data = Value::Null;
                    entry.revision += 1;
                }
                entry.args = args;
                entry.command = command;
            }
            entry.pending = Some(id);
            entry.stale = false;
            entry.failed = false;
        }
        for mutation in actions.writes {
            self.write(sender, mutation);
        }
        let playback = self.data(crate::history::PLAYBACK);
        if !actions.playback_visible && playback["finished"] == false {
            let args = json!({"sessionId":playback["sessionId"],"action":"stop"});
            self.write(
                sender,
                Mutation {
                    command: crate::history::PLAYBACK,
                    args,
                    invalidate: &[],
                },
            );
        }
        for key in actions.invalidate {
            self.invalidate(key);
        }
        self.pending_edits.extend(actions.edits);
        if self.needs_settings_retry() {
            let edits = std::mem::take(&mut self.pending_edits);
            self.write(
                sender,
                Mutation {
                    command: "update_setting_fields",
                    args: json!({"edits":edits}),
                    invalidate: &["get_settings_snapshot"],
                },
            );
        }
    }

    pub(crate) fn receive(&mut self, message: Message) {
        if matches!(message, Message::FnPressed { .. })
            || matches!(&message, Message::Reply { id, .. } if *id & (1_u64 << 63) != 0)
        {
            if let Some(error) = self.shortcut.receive(&message) {
                self.error = Some(error);
            }
            return;
        }
        let (id, result) = match message {
            Message::Invalidate(keys) => {
                for key in keys {
                    self.invalidate(&key);
                }
                return;
            }
            Message::Reply { id, result } => (id, result),
            _ => return,
        };
        let Some(pending) = self.pending.remove(&id) else {
            return;
        };
        match pending {
            Pending::Read { key, append } => {
                let Some(entry) = self
                    .entries
                    .get_mut(key)
                    .filter(|entry| entry.pending == Some(id))
                else {
                    return;
                };
                entry.pending = None;
                // The host invalidated this query during the read. Its next visible
                // frame will request one replacement regardless of the event count.
                if entry.stale {
                    return;
                }
                match result {
                    Ok(mut data) => {
                        if append {
                            if let (Some(rows), Some(next)) = (
                                entry.data["items"].as_array_mut(),
                                data["items"].as_array_mut(),
                            ) {
                                rows.append(next);
                                std::mem::swap(rows, next);
                            }
                        }
                        entry.data = data;
                        entry.revision += 1;
                    }
                    Err(error) => {
                        entry.failed = true;
                        if !append {
                            entry.data = Value::Null;
                            entry.revision += 1;
                        }
                        self.error = Some(display_error(entry.command, error));
                    }
                }
            }
            Pending::Write {
                command,
                invalidate,
                session,
                style,
            } => match result {
                Ok(mut data) => {
                    *self.success.entry(command).or_default() += 1;
                    for key in invalidate {
                        self.invalidate(key);
                    }
                    if matches!(
                        command,
                        "repolish"
                            | "retranscribe_recording"
                            | crate::history::PLAYBACK
                            | "begin_history_learning"
                            | "submit_history_learning"
                            | "accept_history_learning"
                            | "pick_quick_note_directory"
                            | "create_style_pack_from_template"
                            | "create_channel"
                    ) || command.starts_with("cloud_sync_e2ee_")
                    {
                        if command == "repolish" {
                            data = json!({"sessionId":session, "stylePackId":style, "text":data});
                        } else if command == "retranscribe_recording" && data.is_object() {
                            data["sessionId"] = Value::from(session);
                        }
                        let entry = self.entries.entry(command).or_default();
                        entry.data = data;
                        entry.revision += 1;
                    } else if command == "update_setting_fields" && data["preferences"].is_object()
                    {
                        let entry = self.entries.entry("get_settings_snapshot").or_default();
                        if data["revision"].as_u64() >= entry.data["revision"].as_u64() {
                            entry.pending = None;
                            entry.data = data;
                            entry.revision += 1;
                            entry.stale = false;
                        }
                    }
                }
                Err(error) => {
                    if command == "ask_window_open" {
                        self.entries.entry(command).or_default().data = Value::String(error);
                        return;
                    }
                    if command == crate::history::PLAYBACK {
                        self.entries.remove(command);
                    }
                    self.error = Some(display_error(command, error));
                }
            },
        }
    }
}

fn display_error(command: &str, error: String) -> String {
    if command.starts_with("cloud_sync_e2ee_") {
        crate::cloud::sync_error_key(&error).to_owned()
    } else {
        error
    }
}
