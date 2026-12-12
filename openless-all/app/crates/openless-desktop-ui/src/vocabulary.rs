use crate::View;
use egui::{RichText, ScrollArea, TextEdit, Ui};
use serde_json::{json, Value};

const WORDS: &[&str] = &["list_vocab", "list_vocab_groups"];
const RULES: &[&str] = &["list_correction_rules"];
const SUGGESTIONS: &[&str] = &["list_vocab", "list_pending_corrections"];

#[derive(Default)]
pub(crate) struct Vocabulary {
    search: String,
    filter: usize,
    visible: Vec<usize>,
    filtered: Option<(u64, String, usize)>,
    editor: Option<Editor>,
    group: Option<Group>,
    pattern: String,
    replacement: String,
    rule_pending: Option<u64>,
}

struct Group {
    expected: Value,
    id: String,
    name: String,
    phrases: String,
    submitted: Option<u64>,
}

struct Editor {
    target: Option<String>,
    phrase: String,
    submitted: Option<(&'static str, u64)>,
}

impl Vocabulary {
    pub(crate) fn show(&mut self, ui: &mut Ui, view: &mut View<'_>, corrections: bool) {
        if corrections {
            self.corrections(ui, view);
            return;
        }
        view.read("list_vocab_groups");
        view.read("list_pending_corrections");
        let groups = view.data("list_vocab_groups");
        let selected = groups[0].as_str();
        let list = groups[1].as_array().map(Vec::as_slice).unwrap_or_default();
        let active = list.iter().find(|group| group["id"].as_str() == selected);
        ui.label(
            RichText::new(view.t("vocab.kicker"))
                .small()
                .strong()
                .weak(),
        );
        ui.heading(view.t("vocab.title"));
        ui.weak(view.t("vocab.desc"));
        ui.add_space(14.0);
        if !groups.is_array() {
            if view.loading("list_vocab_groups") {
                ui.spinner();
            } else if ui.button(view.t("vocabGroups.reload")).clicked() {
                view.run("list_vocab_groups", Value::Null, &["list_vocab_groups"]);
            }
            return;
        }
        ui.horizontal_wrapped(|ui| {
            ui.add(
                TextEdit::singleline(&mut self.search)
                    .hint_text(view.t("vocab.searchPlaceholder"))
                    .desired_width(170.0),
            );
            if ui.button(view.t("common.add")).clicked() {
                self.editor = Some(Editor {
                    target: None,
                    phrase: String::new(),
                    submitted: None,
                });
            }
            let label = active
                .and_then(|group| group["name"].as_str())
                .unwrap_or_else(|| view.t("vocabGroups.default"));
            egui::ComboBox::from_id_salt("dictionary-group")
                .selected_text(label)
                .show_ui(ui, |ui| {
                    if ui
                        .selectable_label(active.is_none(), view.t("vocabGroups.default"))
                        .clicked()
                        && selected.is_some()
                    {
                        view.run("set_active_vocab_group", json!({"id":null}), WORDS);
                        self.change_group();
                    }
                    for group in list {
                        let Some(id) = group["id"].as_str() else {
                            continue;
                        };
                        if ui
                            .selectable_label(
                                Some(id) == selected,
                                group["name"].as_str().unwrap_or(id),
                            )
                            .clicked()
                            && Some(id) != selected
                        {
                            view.run("set_active_vocab_group", json!({"id":id}), WORDS);
                            self.change_group();
                        }
                    }
                    ui.separator();
                    if ui.button(view.t("vocabGroups.create")).clicked() {
                        self.group = Some(Group {
                            expected: Value::Null,
                            id: format!("user-{}", uuid::Uuid::new_v4()),
                            name: String::new(),
                            phrases: String::new(),
                            submitted: None,
                        });
                        ui.close();
                    }
                });
            if let Some(group) = active {
                if ui.button(view.t("vocabGroups.edit")).clicked() {
                    self.group = Some(Group {
                        expected: group.clone(),
                        id: group["id"].as_str().unwrap_or_default().into(),
                        name: group["name"].as_str().unwrap_or_default().into(),
                        phrases: group["phrases"]
                            .as_array()
                            .into_iter()
                            .flatten()
                            .filter_map(Value::as_str)
                            .collect::<Vec<_>>()
                            .join("\n"),
                        submitted: None,
                    });
                }
                if ui.button(view.t("vocabGroups.delete")).clicked() {
                    view.confirm(
                        view.t("vocabGroups.deleteConfirm")
                            .replace("{{name}}", label),
                        "delete_vocab_group",
                        json!({"expected":group}),
                        WORDS,
                    );
                }
            } else {
                for (index, key) in [
                    "vocab.filter.all",
                    "vocab.filter.auto",
                    "vocab.filter.manual",
                ]
                .into_iter()
                .enumerate()
                {
                    ui.selectable_value(&mut self.filter, index, view.t(key));
                }
            }
        });
        if let Some(group) = &mut self.group {
            if group.show(ui, view) {
                self.group = None;
            }
        }
        if let Some(editor) = &mut self.editor {
            if editor.show(ui, view, selected) {
                self.editor = None;
            }
        }
        if active.is_none() {
            view.read("list_vocab");
            if let Some(suggestions) = view.data("list_pending_corrections").as_array() {
                for suggestion in suggestions {
                    ui.horizontal_wrapped(|ui| {
                        ui.label(view.t("vocabCard.title"));
                        ui.strong(suggestion["replacement"].as_str().unwrap_or_default());
                        for (command, label) in [
                            ("accept_pending_correction", "vocabCard.accept"),
                            ("reject_pending_correction", "vocabCard.reject"),
                        ] {
                            if ui
                                .add_enabled(!view.busy(command), egui::Button::new(view.t(label)))
                                .clicked()
                            {
                                view.run(command, json!({"id":suggestion["id"]}), SUGGESTIONS);
                            }
                        }
                    });
                }
            }
        }
        let (items, key) = match active {
            Some(group) => (&group["phrases"], "list_vocab_groups"),
            None => (view.data("list_vocab"), "list_vocab"),
        };
        let Some(items) = items.as_array() else {
            if view.loading(key) {
                ui.spinner();
            }
            return;
        };
        let filter = if active.is_some() { 3 } else { self.filter };
        self.update_filter(view.revision(key), filter, items);
        if self.visible.is_empty() {
            ui.weak(view.t(if items.is_empty() {
                "vocab.empty"
            } else {
                "vocab.searchEmpty"
            }));
        }
        ScrollArea::vertical()
            .id_salt(("words", selected))
            .show_rows(ui, 38.0, self.visible.len(), |ui, range| {
                for position in range {
                    let index = self.visible[position];
                    let entry = &items[index];
                    let phrase = word(entry);
                    ui.push_id(index, |ui| {
                        ui.horizontal(|ui| {
                            ui.set_height(38.0);
                            if active.is_none() {
                                let mut enabled = entry["enabled"].as_bool().unwrap_or(true);
                                if ui
                                    .add_enabled(
                                        !view.busy("set_vocab_enabled"),
                                        egui::Checkbox::without_text(&mut enabled),
                                    )
                                    .changed()
                                {
                                    view.run(
                                        "set_vocab_enabled",
                                        json!({"id":entry["id"],"enabled":enabled}),
                                        WORDS,
                                    );
                                }
                            }
                            ui.add_sized(
                                [ui.available_width().mul_add(0.62, -30.0).max(32.0), 32.0],
                                egui::Label::new(phrase).truncate(),
                            )
                            .on_hover_text(phrase);
                            if let Some(count) = entry["hits"].as_u64() {
                                ui.weak(count.to_string());
                            }
                            if active.is_none() && ui.small_button(view.t("vocab.edit")).clicked() {
                                self.editor = Some(Editor {
                                    target: entry["id"].as_str().map(str::to_owned),
                                    phrase: phrase.into(),
                                    submitted: None,
                                });
                            }
                            if ui.small_button(view.t("vocab.removeAria")).clicked() {
                                let title =
                                    view.t("vocab.deleteWord").replace("{{phrase}}", phrase);
                                if let Some(group) = active {
                                    let mut next = group.clone();
                                    if let Some(phrases) = next["phrases"].as_array_mut() {
                                        phrases.remove(index);
                                        view.confirm(
                                            title,
                                            "write_vocab_group",
                                            json!({"expected":group,"draft":next}),
                                            WORDS,
                                        );
                                    }
                                } else {
                                    view.confirm(
                                        title,
                                        "remove_vocab",
                                        json!({"id":entry["id"]}),
                                        WORDS,
                                    );
                                }
                            }
                        });
                    });
                }
            });
    }

    fn change_group(&mut self) {
        self.group = None;
        self.editor = None;
        self.search.clear();
        self.filter = 0;
        self.filtered = None;
    }

    fn update_filter(&mut self, revision: u64, filter: usize, entries: &[Value]) {
        if self
            .filtered
            .as_ref()
            .is_some_and(|(version, query, mode)| {
                *version == revision && query == &self.search && *mode == filter
            })
        {
            return;
        }
        let query = self.search.trim().to_lowercase();
        self.visible.clear();
        for (index, entry) in entries.iter().enumerate() {
            let allowed = match filter {
                1 => entry["note"] == "从手改中自动收集",
                2 => entry["note"] != "从手改中自动收集",
                4 => entry["source"] == "learned",
                _ => true,
            };
            if allowed
                && (query.is_empty()
                    || word(entry).to_lowercase().contains(&query)
                    || entry["replacement"]
                        .as_str()
                        .is_some_and(|text| text.to_lowercase().contains(&query)))
            {
                self.visible.push(index);
            }
        }
        self.filtered = Some((revision, self.search.clone(), filter));
    }

    fn corrections(&mut self, ui: &mut Ui, view: &mut View<'_>) {
        view.read("list_correction_rules");
        ui.heading(view.t("vocab.corrections.title"));
        ui.weak(view.t("vocab.corrections.tip"));
        ui.horizontal_wrapped(|ui| {
            let width = ((ui.available_width() - 135.0) * 0.5).max(100.0);
            ui.add(
                TextEdit::singleline(&mut self.pattern)
                    .desired_width(width)
                    .hint_text(view.t("vocab.corrections.patternPlaceholder")),
            );
            ui.label("→");
            ui.add(
                TextEdit::singleline(&mut self.replacement)
                    .desired_width(width)
                    .hint_text(view.t("vocab.corrections.replacementPlaceholder")),
            );
            let can_add = !self.pattern.trim().is_empty()
                && !self.replacement.trim().is_empty()
                && !view.busy("add_correction_rule");
            if ui
                .add_enabled(can_add, egui::Button::new(view.t("common.add")))
                .clicked()
            {
                self.rule_pending = Some(view.success("add_correction_rule"));
                view.run(
                    "add_correction_rule",
                    json!({"pattern":self.pattern.trim(),"replacement":self.replacement.trim()}),
                    RULES,
                );
            }
        });
        if self
            .rule_pending
            .is_some_and(|before| view.success("add_correction_rule") > before)
        {
            self.pattern.clear();
            self.replacement.clear();
            self.rule_pending = None;
        }
        ui.horizontal_wrapped(|ui| {
            ui.add(
                TextEdit::singleline(&mut self.search).hint_text(view.t("vocab.searchPlaceholder")),
            );
            ui.selectable_value(&mut self.filter, 0, view.t("vocab.filter.all"));
            ui.selectable_value(
                &mut self.filter,
                4,
                view.t("vocab.corrections.learnedBadge"),
            );
        });
        let Some(rules) = view.data("list_correction_rules").as_array() else {
            if view.loading("list_correction_rules") {
                ui.spinner();
            }
            return;
        };
        self.update_filter(view.revision("list_correction_rules"), self.filter, rules);
        if self.visible.is_empty() {
            ui.weak(view.t("vocab.corrections.empty"));
        }
        ScrollArea::vertical().show_rows(ui, 38.0, self.visible.len(), |ui, range| {
            for position in range {
                let rule = &rules[self.visible[position]];
                let target = format!(
                    "{} → {}",
                    word(rule),
                    rule["replacement"].as_str().unwrap_or_default()
                );
                ui.horizontal(|ui| {
                    ui.set_height(38.0);
                    let mut enabled = rule["enabled"].as_bool().unwrap_or(true);
                    if ui
                        .add_enabled(
                            !view.busy("set_correction_rule_enabled"),
                            egui::Checkbox::without_text(&mut enabled),
                        )
                        .changed()
                    {
                        view.run(
                            "set_correction_rule_enabled",
                            json!({"id":rule["id"],"enabled":enabled}),
                            RULES,
                        );
                    }
                    ui.add_sized(
                        [ui.available_width() * 0.6, 32.0],
                        egui::Label::new(target.as_str()).truncate(),
                    )
                    .on_hover_text(&target);
                    if ui.small_button(view.t("common.delete")).clicked() {
                        view.confirm(
                            view.t("vocab.corrections.deleteScope")
                                .replace("{{target}}", &target),
                            "remove_correction_rule",
                            json!({"id":rule["id"]}),
                            RULES,
                        );
                    }
                });
            }
        });
    }
}

fn word(entry: &Value) -> &str {
    entry
        .as_str()
        .or_else(|| entry["phrase"].as_str())
        .or_else(|| entry["pattern"].as_str())
        .unwrap_or_default()
}

impl Group {
    fn show(&mut self, ui: &mut Ui, view: &mut View<'_>) -> bool {
        if self
            .submitted
            .is_some_and(|before| view.success("write_vocab_group") > before)
        {
            if self.expected.is_null() {
                view.run("set_active_vocab_group", json!({"id":self.id}), WORDS);
            }
            return true;
        }
        ui.add(TextEdit::singleline(&mut self.name).hint_text(view.t("vocabGroups.name")));
        ui.add(
            TextEdit::multiline(&mut self.phrases)
                .desired_width(f32::INFINITY)
                .desired_rows(4)
                .hint_text(view.t("vocabGroups.lines")),
        );
        ui.horizontal(|ui| {
            if ui.add_enabled(!self.name.trim().is_empty() && !view.busy("write_vocab_group"), egui::Button::new(view.t("vocab.editSave"))).clicked() {
                let phrases: Vec<_> = self.phrases.lines().map(str::trim).filter(|phrase| !phrase.is_empty()).collect();
                self.submitted = Some(view.success("write_vocab_group"));
                view.run("write_vocab_group", json!({"expected":self.expected,"draft":{"id":self.id,"name":self.name.trim(),"phrases":phrases}}), WORDS);
            }
            ui.button(view.t("common.cancel")).clicked()
        }).inner
    }
}

impl Editor {
    fn show(&mut self, ui: &mut Ui, view: &mut View<'_>, group: Option<&str>) -> bool {
        if self
            .submitted
            .is_some_and(|(command, before)| view.success(command) > before)
        {
            return true;
        }
        ui.horizontal_wrapped(|ui| {
            let response = ui
                .add(TextEdit::singleline(&mut self.phrase).hint_text(view.t("vocab.placeholder")));
            let enter =
                response.lost_focus() && ui.input(|input| input.key_pressed(egui::Key::Enter));
            let command = if self.target.is_some() {
                "update_vocab"
            } else {
                "append_vocab_phrases"
            };
            let ready = !self.phrase.trim().is_empty() && !view.busy(command);
            if (ui
                .add_enabled(ready, egui::Button::new(view.t("vocab.editSave")))
                .clicked()
                || enter)
                && ready
            {
                let args = if let Some(id) = &self.target {
                    json!({"id":id,"phrase":self.phrase.trim()})
                } else {
                    json!({"groupId":group,"phrases":[self.phrase.trim()]})
                };
                self.submitted = Some((command, view.success(command)));
                view.run(command, args, WORDS);
            }
            ui.button(view.t("common.cancel")).clicked()
        })
        .inner
    }
}
