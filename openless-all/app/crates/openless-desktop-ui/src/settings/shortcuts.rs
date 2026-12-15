use super::Settings;
use crate::{icons, ui as design, View};
use egui::{vec2, Align, Button, Key, Layout, Modifiers, RichText, Ui};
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
    #[cfg(target_os = "linux")]
    pending_binding: Option<Value>,
    right: [bool; 4],
    invalid: Option<egui::Id>,
}

fn tags(modifiers: Modifiers) -> Vec<&'static str> {
    let mut tags = Vec::new();
    if modifiers.mac_cmd {
        tags.push(if cfg!(target_os = "macos") {
            "cmd"
        } else {
            "super"
        });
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

pub(crate) fn keycap(binding: &Value, view: &View<'_>) -> String {
    let mac = cfg!(target_os = "macos");
    let label = |key: &str| match key {
        "cmd" | "Command" if mac => "⌘".to_owned(),
        "ctrl" | "Control" if mac => "⌃".to_owned(),
        "alt" | "Option" if mac => "⌥".to_owned(),
        "shift" | "Shift" if mac => "⇧".to_owned(),
        "LeftOption" | "alt-left" if mac => {
            view.t("hotkey.triggers.leftOption").replace("Option", "⌥")
        }
        "RightOption" | "alt-right" if mac => {
            view.t("hotkey.triggers.rightOption").replace("Option", "⌥")
        }
        "LeftCommand" | "cmd-left" if mac => view
            .t("hotkey.triggers.leftCommand")
            .replace("Command", "⌘"),
        "RightCommand" | "cmd-right" if mac => view
            .t("hotkey.triggers.rightCommand")
            .replace("Command", "⌘"),
        "LeftControl" | "ctrl-left" => view.t("hotkey.triggers.leftControl").to_owned(),
        "RightControl" | "ctrl-right" => view.t("hotkey.triggers.rightControl").to_owned(),
        "LeftOption" | "LeftAlt" | "alt-left" => view
            .t("hotkey.triggers.leftOption")
            .replace("Option", "Alt"),
        "RightAlt" | "RightOption" | "alt-right" => view.t("hotkey.triggers.rightAlt").to_owned(),
        "LeftShift" | "shift-left" => view.t("hotkey.triggers.leftShift").to_owned(),
        "RightShift" | "shift-right" => view.t("hotkey.triggers.rightShift").to_owned(),
        "ctrl" => "Ctrl".to_owned(),
        "alt" => "Alt".to_owned(),
        "shift" => "Shift".to_owned(),
        "super" if cfg!(windows) => "Win".to_owned(),
        value => value.to_owned(),
    };
    binding["modifiers"]
        .as_array()
        .into_iter()
        .flatten()
        .filter_map(Value::as_str)
        .chain(binding["primary"].as_str())
        .filter(|key| !key.is_empty() && *key != "ModifierChord")
        .map(label)
        .collect::<Vec<_>>()
        .join(if mac { "" } else { "+" })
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
        let display = keycap(binding, view);
        let mut result = None;
        ui.horizontal_wrapped(|ui| {
            ui.spacing_mut().item_spacing.x = 9.0;
            let can_record = enabled && (self.capture.is_none() || recording);
            let button = if recording {
                ui.button(view.t("settings.recording.comboRecordHint"))
            } else if display.is_empty() {
                design::icon_button(
                    ui,
                    "plus",
                    view.t("settings.recording.comboRecordBtn"),
                    28.0,
                    can_record,
                )
            } else {
                let hint = view.t("settings.recording.comboRecordBtn");
                let key = Button::new(RichText::new(&display).font(design::medium(12.0)))
                    .fill(ui.visuals().panel_fill)
                    .stroke(egui::Stroke::new(1.0, ui.visuals().window_stroke.color))
                    .corner_radius(7);
                let response = ui.add_enabled(can_record, key).on_hover_text(hint);
                #[cfg(feature = "desktop-qa")]
                crate::qa::button(ui.ctx(), hint, &response);
                response
            };
            #[cfg(feature = "desktop-qa")]
            if command == DICTATION && recording && listener.ready() {
                crate::qa::button(ui.ctx(), "dictation-key-ready", &button);
            }
            if !recording && button.clicked() {
                self.capture = Some(id);
                self.capture_visible = true;
                self.shortcuts.held.clear();
                self.shortcuts.released = false;
                #[cfg(target_os = "linux")]
                {
                    self.shortcuts.pending_binding = None;
                }
                self.shortcuts.right = [false; 4];
                self.shortcuts.invalid = None;
                listener.fn_pressed();
                button.request_focus();
                ui.ctx().request_repaint();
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
            } else {
                if let Some(default) = default_binding(command) {
                    if design::icon_button(
                        ui,
                        "refresh",
                        view.t("settings.recording.comboResetBtn"),
                        26.0,
                        can_record,
                    )
                    .clicked()
                    {
                        result = Some(default);
                    }
                }
                let remove = if command == PACKS {
                    "settings.shortcuts.stylePackRemove"
                } else {
                    "settings.shortcuts.disable"
                };
                if design::icon_button(
                    ui,
                    "x",
                    view.t(remove),
                    26.0,
                    can_record && !display.is_empty(),
                )
                .clicked()
                {
                    result = Some(Value::Null);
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
        #[cfg(target_os = "linux")]
        {
            // Keep the native capture lease through key-up. Reinstalling a grab
            // on key-down can deliver the release to the newly bound action.
            if let Some(binding) = result.take() {
                self.shortcuts.pending_binding = Some(binding);
            }
            if self.shortcuts.pending_binding.is_some() {
                if ui.input(|input| !input.keys_down.is_empty() || input.modifiers.any()) {
                    return None;
                }
                result = self.shortcuts.pending_binding.take();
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
        if !cfg!(target_os = "linux")
            && view.data("get_platform_capabilities")["supportsDesktopHotkey"] == false
        {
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
        let mut count = 0;
        let mut total = 0;
        let width = ui.available_width();
        let mut counter = ui.min_rect().min;
        ui.add_enabled_ui(!self.capturing(), |ui| {
            ui.horizontal(|ui| {
                ui.allocate_ui_with_layout(
                    vec2((width - 72.0).max(120.0), 36.0),
                    Layout::top_down(Align::Min),
                    |ui| {
                        design::search(
                            ui,
                            &mut self.shortcuts.query,
                            view.t("uiRefinement.shortcutsSearch"),
                            view.t("modal.clearSearch"),
                            false,
                        );
                    },
                );
                counter = ui.next_widget_position() + vec2(4.0, 0.0);
            });
            ui.add_space(5.0);
            ui.horizontal_wrapped(|ui| {
                design::segments(ui, |ui| {
                    for (index, key) in [
                        "uiRefinement.all",
                        "uiRefinement.recording",
                        "uiRefinement.styles",
                        "uiRefinement.system",
                    ]
                    .iter()
                    .enumerate()
                    {
                        if design::segment(ui, self.shortcuts.category == index, view.t(key))
                            .clicked()
                        {
                            self.shortcuts.category = index;
                        }
                    }
                });
                let statuses = [
                    "uiRefinement.all",
                    "uiRefinement.assigned",
                    "uiRefinement.unassigned",
                ];
                egui::ComboBox::from_id_salt("shortcut-status")
                    .selected_text(format!(
                        "{} · {}",
                        view.t("uiRefinement.status"),
                        view.t(statuses[self.shortcuts.status])
                    ))
                    .show_ui(ui, |ui| {
                        for (index, key) in statuses.iter().enumerate() {
                            ui.selectable_value(&mut self.shortcuts.status, index, view.t(key));
                        }
                    });
            });
        });
        ui.add_space(6.0);
        ui.label(
            RichText::new(view.t("uiRefinement.shortcutHint"))
                .size(12.0)
                .weak(),
        );
        design::panel(ui)
            .inner_margin(egui::Margin::symmetric(16, 10))
            .show(ui, |ui| {
                ui.set_width(ui.available_width());
                ui.spacing_mut().item_spacing.y = 4.0;
                for (field, label, command, group) in [
                    (
                        "dictationHotkey",
                        "settings.shortcuts.startStop",
                        DICTATION,
                        1,
                    ),
                    #[cfg(target_os = "linux")]
                    ("qaHotkey", "nav.selectionAsk", "set_qa_hotkey", 1),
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
                        "settings.selectionWorkspace.polishHotkey",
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
                    if field == "skipAutoStyleHotkey"
                        && !cfg!(any(windows, target_os = "macos", target_os = "linux"))
                    {
                        continue;
                    }
                    total += 1;
                    let binding = &view.prefs()[field];
                    let title = view.t(label);
                    let mut searchable = format!("{} {}", title, keycap(binding, view));
                    if field == "skipAutoStyleHotkey" && !cfg!(target_os = "linux") {
                        searchable.push_str(view.t("settings.shortcuts.skipAutoStylePicker"));
                    }
                    if binding["primary"].as_str().unwrap_or_default().is_empty() {
                        searchable.push_str(view.t("uiRefinement.unassigned"));
                    }
                    if !self
                        .shortcuts
                        .matches(group, &searchable, &binding_name(binding))
                    {
                        continue;
                    }
                    count += 1;
                    ui.push_id(field, |ui| {
                        if count > 1 {
                            ui.separator();
                        }
                        let width = ui.available_width();
                        let key_width = ui
                            .painter()
                            .layout_no_wrap(
                                keycap(binding, view),
                                design::medium(12.0),
                                ui.visuals().text_color(),
                            )
                            .size()
                            .x;
                        let reset = default_binding(command).is_some();
                        let controls_width =
                            (key_width + 26.0).max(28.0) + 36.0 + if reset { 35.0 } else { 0.0 };
                        let controls_width = if self.capturing() {
                            controls_width.max(224.0)
                        } else {
                            controls_width
                        };
                        let single_line = width - controls_width > 184.0;
                        let row = if single_line {
                            Layout::left_to_right(Align::Center)
                        } else {
                            Layout::top_down(Align::Min)
                        };
                        ui.allocate_ui_with_layout(vec2(width, 46.0), row, |ui| {
                            let label_width = width - controls_width - ui.spacing().item_spacing.x;
                            ui.vertical(|ui| {
                                if single_line {
                                    ui.set_width(label_width);
                                }
                                ui.horizontal(|ui| {
                                    icons::icon(
                                        ui,
                                        match field {
                                            "dictationHotkey" => "mic",
                                            "translationHotkey" => "translate",
                                            "skipAutoStyleHotkey" => "feather",
                                            "quickNoteHotkey" => "pencil",
                                            "selectionPolishHotkey" => "sparkle",
                                            "switchStyleHotkey" => "style",
                                            "openAppHotkey" => "layout",
                                            _ => "keyboard",
                                        },
                                        16.0,
                                        ui.visuals().hyperlink_color,
                                    );
                                    ui.label(RichText::new(title).font(design::medium(13.5)));
                                });
                                if field == "dictationHotkey" {
                                    let suffix = match view.prefs()["hotkey"]["mode"].as_str() {
                                        Some("hold") => "hotkey.modeHoldSuffix",
                                        Some("auto") => "hotkey.modeAutoSuffix",
                                        Some("doubleClick") => "hotkey.modeDoubleClickSuffix",
                                        _ => "hotkey.modeToggleSuffix",
                                    };
                                    ui.horizontal(|ui| {
                                        ui.add_space(24.0);
                                        ui.label(RichText::new(view.t(suffix)).size(12.0).weak());
                                    });
                                }
                            });
                            ui.vertical_centered(|ui| {
                                if let Some(next) = self.recorder(ui, view, command, binding) {
                                    view.run(command, json!({"binding":next}), REFRESH);
                                }
                            });
                        });
                        if field == "skipAutoStyleHotkey" && !cfg!(target_os = "linux") {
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
        ui.painter().text(
            counter,
            egui::Align2::LEFT_CENTER,
            format!("{count} / {total}"),
            egui::FontId::proportional(12.0),
            ui.visuals().weak_text_color(),
        );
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
