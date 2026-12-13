use super::{controls::card, Settings};
use crate::View;
use egui::{Key, Modifiers, Ui};
use serde_json::{json, Value};

fn primary(key: Key) -> &'static str {
    match key {
        egui::Key::ArrowUp => "ArrowUp",
        egui::Key::ArrowDown => "ArrowDown",
        egui::Key::ArrowLeft => "ArrowLeft",
        egui::Key::ArrowRight => "ArrowRight",
        egui::Key::Minus => "-",
        egui::Key::Quote => "'",
        egui::Key::Colon => ":",
        egui::Key::Comma => ",",
        egui::Key::Period => ".",
        egui::Key::Plus => "+",
        egui::Key::Equals => "=",
        egui::Key::Semicolon => ";",
        egui::Key::Backslash => "\\",
        egui::Key::Slash => "/",
        egui::Key::Pipe => "|",
        egui::Key::Questionmark => "?",
        egui::Key::OpenBracket => "[",
        egui::Key::CloseBracket => "]",
        egui::Key::OpenCurlyBracket => "{",
        egui::Key::CloseCurlyBracket => "}",
        egui::Key::Backtick => "`",
        other => other.name(),
    }
}

const DICTATION: &str = "set_dictation_hotkey";
const PACKS: &str = "set_style_pack_hotkeys";
const REFRESH: &[&str] = &["get_settings_snapshot", "get_hotkey_status"];

#[derive(Default)]
pub(super) struct Shortcuts {
    query: String,
    category: usize,
    status: usize,
    pack: String,
    held: Vec<&'static str>,
    released: bool,
    right: [bool; 4],
    invalid: Option<egui::Id>,
}

fn tags(modifiers: Modifiers) -> Vec<&'static str> {
    let mut tags = Vec::new();
    if modifiers.mac_cmd {
        tags.push("cmd");
    }
    if modifiers.ctrl {
        tags.push("ctrl");
    }
    if modifiers.alt {
        tags.push("alt");
    }
    if modifiers.shift {
        tags.push("shift");
    }
    tags
}

fn binding_name(binding: &Value) -> String {
    binding["modifiers"]
        .as_array()
        .into_iter()
        .flatten()
        .filter_map(Value::as_str)
        .chain(binding["primary"].as_str())
        .filter(|name| *name != "ModifierChord" && !name.is_empty())
        .collect::<Vec<_>>()
        .join(" + ")
}

fn default_binding(command: &str) -> Option<Value> {
    let mac = cfg!(target_os = "macos");
    let primary = match command {
        DICTATION => {
            if mac {
                "Fn"
            } else {
                "RightControl"
            }
        }
        "set_selection_polish_hotkey" => "RightAlt",
        "set_translation_hotkey" => "Shift",
        "set_open_app_hotkey" => "O",
        "set_switch_style_hotkey" => "S",
        _ => return None,
    };
    let modifiers = if matches!(primary, "O" | "S") {
        vec![if mac { "cmd" } else { "ctrl" }, "shift"]
    } else {
        Vec::new()
    };
    Some(json!({"primary":primary, "modifiers":modifiers}))
}

impl Shortcuts {
    fn matches(&self, group: usize, label: &str, keys: &str) -> bool {
        (self.category == 0 || self.category == group)
            && (self.status == 0 || (self.status == 1) != keys.is_empty())
            && format!("{label} {keys}")
                .to_lowercase()
                .contains(&self.query.trim().to_lowercase())
    }

    // egui reports only modifier classes. Ask for the physical side instead of guessing it.
    fn modifier_binding(&mut self, ui: &mut Ui, view: &View<'_>) -> Option<Value> {
        let mut primary = String::new();
        let mut modifiers = Vec::new();
        for (index, tag) in self.held.iter().enumerate() {
            let key = match *tag {
                "ctrl" => "Control",
                "cmd" => "Command",
                "alt" if cfg!(target_os = "macos") => "Option",
                "alt" => "Alt",
                _ => "Shift",
            };
            ui.horizontal_wrapped(|ui| {
                ui.selectable_value(&mut self.right[index], false, format!("L · {key}"));
                ui.selectable_value(&mut self.right[index], true, format!("R · {key}"));
            });
            let side = if self.right[index] { "Right" } else { "Left" };
            primary = format!("{side}{key}");
            modifiers.push(format!("{tag}-{}", side.to_lowercase()));
        }
        if ui.button(view.t("style.pack.save")).clicked() {
            if modifiers.len() == 1 {
                return Some(json!({"primary":primary,"modifiers":[]}));
            }
            return Some(json!({"primary":"ModifierChord","modifiers":modifiers}));
        }
        None
    }
}

impl Settings {
    fn recorder(
        &mut self,
        ui: &mut Ui,
        view: &View<'_>,
        command: &'static str,
        binding: &Value,
    ) -> Option<Value> {
        let id = ui.make_persistent_id("shortcut-recording");
        let recording = self.capture == Some(id);
        self.capture_visible |= recording;
        let listener = &view.store.shortcut;
        let enabled = !view.busy(command) && !view.loading("get_settings_snapshot");
        let display = binding_name(binding);
        let mut result = None;
        ui.horizontal_wrapped(|ui| {
            if display.is_empty() {
                ui.weak(view.t("uiRefinement.unassigned"));
            } else {
                ui.monospace(display.as_str());
            }
            let button = ui.add_enabled(
                enabled && (self.capture.is_none() || recording),
                egui::Button::new(view.t(if recording {
                    "settings.recording.comboRecordHint"
                } else {
                    "settings.recording.comboRecordBtn"
                })),
            );
            if !recording && button.clicked() {
                self.capture = Some(id);
                self.capture_visible = true;
                self.shortcuts.held.clear();
                self.shortcuts.released = false;
                self.shortcuts.right = [false; 4];
                self.shortcuts.invalid = None;
                listener.fn_pressed();
                button.request_focus();
            }
            if recording {
                ui.memory_mut(|memory| {
                    memory.set_focus_lock_filter(
                        button.id,
                        egui::EventFilter {
                            tab: true,
                            horizontal_arrows: true,
                            vertical_arrows: true,
                            escape: true,
                        },
                    );
                });
                if !listener.ready() {
                    ui.spinner();
                }
                if ui.button(view.t("common.cancel")).clicked() {
                    self.capture = None;
                }
            } else if self.capture.is_none() && enabled {
                if !display.is_empty()
                    && ui
                        .small_button(view.t(if command == PACKS {
                            "settings.shortcuts.stylePackRemove"
                        } else {
                            "settings.shortcuts.disable"
                        }))
                        .clicked()
                {
                    result = Some(Value::Null);
                }
                if let Some(default) = default_binding(command) {
                    if &default != binding
                        && ui
                            .small_button(view.t("settings.recording.comboResetBtn"))
                            .clicked()
                    {
                        result = Some(default);
                    }
                }
            }
        });
        if self.shortcuts.invalid == Some(id) {
            ui.weak(view.t("settings.shortcuts.skipAutoStyleComboRequired"));
        }
        if !recording || self.capture != Some(id) {
            return result;
        }
        if ui.input_mut(|input| input.consume_key(Modifiers::NONE, Key::Escape)) || !enabled {
            self.capture = None;
            return None;
        }
        if !listener.ready() {
            return None;
        }
        if listener.fn_pressed() {
            result = Some(json!({"primary":"Fn", "modifiers":[]}));
        }
        let events = ui.input(|input| input.events.clone());
        for event in events {
            if result.is_some() {
                break;
            }
            match event {
                egui::Event::Key {
                    key,
                    physical_key,
                    pressed: true,
                    repeat: false,
                    modifiers,
                    ..
                } => {
                    ui.input_mut(|input| {
                        input.consume_key(modifiers, key);
                    });
                    if key == Key::Escape {
                        self.capture = None;
                        return None;
                    }
                    result = Some(
                        json!({"primary":primary(physical_key.unwrap_or(key)), "modifiers":tags(modifiers)}),
                    );
                }
                egui::Event::PointerButton {
                    button,
                    pressed: true,
                    modifiers,
                    ..
                } if cfg!(windows) && command == DICTATION => {
                    let primary = match button {
                        egui::PointerButton::Extra1 => "Mouse4",
                        egui::PointerButton::Extra2 => "Mouse5",
                        _ => continue,
                    };
                    result = Some(json!({"primary":primary,"modifiers":tags(modifiers)}));
                }
                _ => {}
            }
        }
        if result.is_none() {
            let held = tags(ui.input(|input| input.modifiers));
            if !held.is_empty()
                && (self.shortcuts.released || held.len() >= self.shortcuts.held.len())
            {
                self.shortcuts.held = held;
                self.shortcuts.released = false;
            } else if held.is_empty() && !self.shortcuts.held.is_empty() {
                self.shortcuts.released = true;
                if cfg!(windows) && command == "set_skip_auto_style_hotkey" {
                    self.shortcuts.invalid = Some(id);
                    self.capture = None;
                    return None;
                }
                if command == "set_translation_hotkey" && self.shortcuts.held == ["shift"] {
                    result = Some(json!({"primary":"Shift", "modifiers":[]}));
                } else if self.shortcuts.held.len() == 1 || command == DICTATION {
                    result = self.shortcuts.modifier_binding(ui, view);
                }
            }
        }
        if let Some(binding) = result.as_ref() {
            self.capture = None;
            if cfg!(windows)
                && command == "set_skip_auto_style_hotkey"
                && binding["modifiers"].as_array().is_none_or(Vec::is_empty)
            {
                self.shortcuts.invalid = Some(id);
                return None;
            }
        }
        result
    }

    pub(crate) fn dictation_shortcut(&mut self, ui: &mut Ui, view: &mut View<'_>) {
        if view.data("get_platform_capabilities")["supportsDesktopHotkey"] == false {
            return;
        }
        let current = &view.prefs()["dictationHotkey"];
        ui.label(view.t("settings.recording.hotkeyLabel"));
        if let Some(binding) = self.recorder(ui, view, DICTATION, current) {
            view.run(DICTATION, json!({"binding":binding}), REFRESH);
        }
    }

    pub(super) fn shortcuts(&mut self, ui: &mut Ui, view: &mut View<'_>) {
        view.read("list_style_packs");
        card(ui, view.t("settings.shortcuts.title"), |ui| {
            ui.add_enabled_ui(!self.capturing(), |ui| {
                ui.add(
                    egui::TextEdit::singleline(&mut self.shortcuts.query)
                        .hint_text(view.t("uiRefinement.shortcutsSearch"))
                        .desired_width(f32::INFINITY),
                );
                ui.horizontal_wrapped(|ui| {
                    ui.label(view.t("uiRefinement.category"));
                    for (index, label) in [
                        "uiRefinement.all",
                        "uiRefinement.recording",
                        "uiRefinement.styles",
                        "uiRefinement.system",
                    ]
                    .into_iter()
                    .enumerate()
                    {
                        ui.selectable_value(&mut self.shortcuts.category, index, view.t(label));
                    }
                });
                ui.horizontal_wrapped(|ui| {
                    ui.label(view.t("uiRefinement.status"));
                    for (index, label) in [
                        "uiRefinement.all",
                        "uiRefinement.assigned",
                        "uiRefinement.unassigned",
                    ]
                    .into_iter()
                    .enumerate()
                    {
                        ui.selectable_value(&mut self.shortcuts.status, index, view.t(label));
                    }
                });
            });
            ui.weak(view.t("uiRefinement.shortcutHint"));
            let mut count = 0;
            let mut total = 0;
            for (field, label, command, group) in [
                (
                    "dictationHotkey",
                    "settings.shortcuts.startStop",
                    DICTATION,
                    1,
                ),
                (
                    "translationHotkey",
                    "translation.title",
                    "set_translation_hotkey",
                    1,
                ),
                (
                    "skipAutoStyleHotkey",
                    "settings.shortcuts.skipAutoStyle",
                    "set_skip_auto_style_hotkey",
                    1,
                ),
                (
                    "quickNoteHotkey",
                    "settings.shortcuts.quickNote",
                    "set_quick_note_hotkey",
                    1,
                ),
                (
                    "selectionPolishHotkey",
                    "settings.shortcuts.agentPolish",
                    "set_selection_polish_hotkey",
                    1,
                ),
                (
                    "switchStyleHotkey",
                    "settings.shortcuts.switchStyle",
                    "set_switch_style_hotkey",
                    2,
                ),
                (
                    "openAppHotkey",
                    "settings.shortcuts.openApp",
                    "set_open_app_hotkey",
                    3,
                ),
            ] {
                if field == "skipAutoStyleHotkey" && !cfg!(any(windows, target_os = "macos")) {
                    continue;
                }
                total += 1;
                let binding = &view.prefs()[field];
                if !self
                    .shortcuts
                    .matches(group, view.t(label), &binding_name(binding))
                {
                    continue;
                }
                count += 1;
                ui.push_id(field, |ui| {
                    ui.separator();
                    ui.strong(view.t(label));
                    if let Some(next) = self.recorder(ui, view, command, binding) {
                        view.run(command, json!({"binding":next}), REFRESH);
                    }
                    if field == "skipAutoStyleHotkey" {
                        self.toggle(
                            ui,
                            view,
                            "/skipAutoStylePickerEnabled",
                            "settings.shortcuts.skipAutoStylePicker",
                            None,
                        );
                    }
                });
            }
            for (label, key) in [
                ("settings.shortcuts.cancel", "Esc"),
                (
                    "settings.shortcuts.confirm",
                    view.t("settings.shortcuts.confirmHint"),
                ),
            ] {
                if !cfg!(target_os = "macos") && key != "Esc" {
                    continue;
                }
                total += 1;
                if self.shortcuts.matches(3, view.t(label), key) {
                    count += 1;
                    ui.separator();
                    ui.horizontal_wrapped(|ui| {
                        ui.label(view.t(label));
                        ui.weak(key);
                    });
                }
            }
            if matches!(self.shortcuts.category, 0 | 2) {
                count += self.pack_shortcuts(ui, view);
            }
            total += view.prefs()["stylePackHotkeys"]
                .as_array()
                .map_or(0, Vec::len);
            if count > 0 && count <= total {
                ui.weak(format!("{count} / {total}"));
            }
            if count == 0
                && (!self.shortcuts.query.is_empty()
                    || self.shortcuts.category != 0
                    || self.shortcuts.status != 0)
            {
                ui.weak(view.t("uiRefinement.noResults"));
                if ui.button(view.t("emptyStates.clearFilters")).clicked() {
                    self.shortcuts = Shortcuts::default();
                }
            }
        });
    }

    fn pack_shortcuts(&mut self, ui: &mut Ui, view: &mut View<'_>) -> usize {
        let packs = view
            .data("list_style_packs")
            .as_array()
            .map(Vec::as_slice)
            .unwrap_or_default();
        let entries = view.prefs()["stylePackHotkeys"]
            .as_array()
            .map(Vec::as_slice)
            .unwrap_or_default();
        let assigned = |id: &str| entries.iter().any(|entry| entry["packId"] == id);
        let name = |id: &str| {
            packs
                .iter()
                .find(|pack| pack["id"] == id)
                .and_then(|pack| pack["name"].as_str())
                .unwrap_or(id)
                .to_owned()
        };
        if assigned(&self.shortcuts.pack) {
            self.shortcuts.pack.clear();
        }
        let mut count = 0;
        ui.separator();
        ui.strong(view.t("settings.shortcuts.stylePackTitle"));
        if self.shortcuts.query.trim().is_empty() && self.shortcuts.status != 1 {
            ui.add_enabled_ui(!self.capturing() && !view.busy(PACKS), |ui| {
                egui::ComboBox::from_id_salt("add-shortcut-pack")
                    .selected_text(if self.shortcuts.pack.is_empty() {
                        view.t("settings.shortcuts.stylePackAdd").to_owned()
                    } else {
                        name(&self.shortcuts.pack)
                    })
                    .show_ui(ui, |ui| {
                        ui.selectable_value(
                            &mut self.shortcuts.pack,
                            String::new(),
                            view.t("common.cancel"),
                        );
                        for pack in packs {
                            if let Some(id) = pack["id"].as_str().filter(|id| !assigned(id)) {
                                ui.selectable_value(
                                    &mut self.shortcuts.pack,
                                    id.to_owned(),
                                    name(id),
                                );
                            }
                        }
                    });
            });
        }
        let adding = !self.shortcuts.pack.is_empty()
            && self.shortcuts.query.trim().is_empty()
            && self.shortcuts.status != 1;
        for index in 0..entries.len() + usize::from(adding) {
            let entry = entries.get(index);
            let id = entry
                .and_then(|value| value["packId"].as_str())
                .unwrap_or(&self.shortcuts.pack)
                .to_owned();
            let binding = entry.map_or(&Value::Null, |value| &value["binding"]);
            let label = name(&id);
            if !self.shortcuts.matches(2, &label, &binding_name(binding)) {
                continue;
            }
            if entry.is_some() {
                count += 1;
            }
            ui.push_id((PACKS, &id), |ui| {
                if entry.is_some() {
                    ui.add_enabled_ui(
                        !self.capturing()
                            && !view.busy(PACKS)
                            && !view.loading("get_settings_snapshot"),
                        |ui| {
                            egui::ComboBox::from_id_salt("assigned-pack")
                                .selected_text(label.as_str())
                                .show_ui(ui, |ui| {
                                    for pack in packs {
                                        let Some(candidate) = pack["id"].as_str() else {
                                            continue;
                                        };
                                        if candidate != id && assigned(candidate) {
                                            continue;
                                        }
                                        if ui
                                            .selectable_label(candidate == id, name(candidate))
                                            .clicked()
                                            && candidate != id
                                        {
                                            let mut hotkeys = entries.to_vec();
                                            hotkeys[index]["packId"] = json!(candidate);
                                            view.run(PACKS, json!({"hotkeys":hotkeys}), REFRESH);
                                        }
                                    }
                                });
                        },
                    );
                } else {
                    ui.label(label.as_str());
                }
                if let Some(binding) = self.recorder(ui, view, PACKS, binding) {
                    let mut hotkeys = entries.to_vec();
                    if binding.is_null() {
                        hotkeys.remove(index);
                    } else if entry.is_some() {
                        hotkeys[index]["binding"] = binding;
                    } else {
                        hotkeys.push(json!({"packId":id,"binding":binding}));
                    }
                    view.run(PACKS, json!({"hotkeys":hotkeys}), REFRESH);
                }
            });
        }
        count
    }
}
