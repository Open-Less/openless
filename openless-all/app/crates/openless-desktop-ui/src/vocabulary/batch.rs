use super::*;
use std::collections::HashSet;

pub(super) fn key(entry: &Value) -> &str {
    entry
        .as_str()
        .or_else(|| entry["id"].as_str())
        .unwrap_or_default()
}

fn count(view: &View<'_>, label: &'static str, n: usize) -> String {
    view.t(label).replace("{{count}}", &n.to_string())
}

impl Vocabulary {
    pub(super) fn batch_controls(
        &mut self,
        ui: &mut Ui,
        view: &mut View<'_>,
        items: &[Value],
        group: Option<&Value>,
        source: &'static str,
    ) {
        if !items.is_empty() || self.selection.is_some() {
            ui.horizontal_wrapped(|ui| {
                let selecting = self.selection.is_some();
                if ui
                    .selectable_label(
                        selecting,
                        view.t(if selecting {
                            "vocab.doneSelecting"
                        } else {
                            "vocab.selecting"
                        }),
                    )
                    .clicked()
                {
                    self.selection = (!selecting).then(BTreeSet::new);
                    self.anchor = None;
                }
                if let Some(selected) = &mut self.selection {
                    if ui.button(view.t("vocab.selectAllVisible")).clicked() {
                        selected.extend(self.visible.iter().map(|&i| key(&items[i]).to_owned()));
                    }
                    ui.weak(count(view, "vocab.selectedCount", selected.len()));
                    let label = count(view, "vocab.deleteSelected", selected.len());
                    if ui
                        .add_enabled(!selected.is_empty(), egui::Button::new(&label))
                        .clicked()
                    {
                        if let Some(group) = group {
                            let mut draft = group.clone();
                            if let Some(phrases) = draft["phrases"].as_array_mut() {
                                phrases.retain(|item| !selected.contains(key(item)));
                                view.confirm(
                                    label,
                                    "write_vocab_group",
                                    json!({"expected":group,"draft":draft}),
                                    WORDS,
                                );
                            }
                        } else {
                            self.removal = Some(Removal::new(
                                label,
                                selected.iter().cloned().collect(),
                                false,
                            ));
                        }
                    }
                } else {
                    if ui.button(view.t("vocabGroups.import")).clicked() {
                        self.import = Some(Import::default());
                    }
                    if self.filter == 1
                        && group.is_none()
                        && ui.button(view.t("vocab.removeAllLearned")).clicked()
                    {
                        let ids: Vec<_> = items
                            .iter()
                            .filter(|item| item["note"] == "从手改中自动收集")
                            .map(|entry| key(entry).to_owned())
                            .collect();
                        if !ids.is_empty() {
                            self.removal = Some(Removal::new(
                                count(view, "vocab.deleteLearned", ids.len()),
                                ids,
                                false,
                            ));
                        }
                    }
                }
            });
        }
        if let Some(import) = &mut self.import {
            let name = group
                .and_then(|g| g["name"].as_str())
                .unwrap_or(view.t("vocabGroups.default"));
            let title = view.t("vocabGroups.importTarget").replace("{{name}}", name);
            let close = design::dialog(ui, "vocab-import", &title, 490.0, |ui| {
                import.show(ui, view, items, group, source)
            });
            if close && !view.busy("append_vocab_phrases") {
                self.import = None;
            }
        }
    }

    pub(super) fn select_word(&mut self, items: &[Value], index: usize, shift: bool) {
        let selected = self.selection.get_or_insert_with(BTreeSet::new);
        let id = key(&items[index]);
        if shift {
            let anchor = self
                .visible
                .iter()
                .position(|&i| Some(key(&items[i])) == self.anchor.as_deref());
            let end = self.visible.iter().position(|&i| i == index);
            if let (Some(a), Some(b)) = (anchor, end) {
                selected.extend(
                    self.visible[a.min(b)..=a.max(b)]
                        .iter()
                        .map(|&i| key(&items[i]).to_owned()),
                );
                return;
            }
        }
        self.anchor = Some(id.to_owned());
        if !selected.remove(id) {
            selected.insert(id.to_owned());
        }
    }

    pub(super) fn selection_card(
        &mut self,
        ui: &mut Ui,
        view: &View<'_>,
        items: &[Value],
        index: usize,
    ) {
        let entry = &items[index];
        let checked = self
            .selection
            .as_ref()
            .is_some_and(|ids| ids.contains(key(entry)));
        let phrase = word(entry);
        let response = ui.put(
            ui.max_rect(),
            egui::Button::new(phrase).selected(checked).truncate(),
        );
        if response
            .on_hover_text(view.t("vocab.selectWord").replace("{{phrase}}", phrase))
            .clicked()
        {
            self.select_word(items, index, ui.input(|input| input.modifiers.shift));
        }
    }
}

pub(super) struct Removal {
    title: String,
    ids: Vec<String>,
    rules: bool,
    pending: Option<u64>,
    failed: bool,
}

impl Removal {
    pub(super) fn new(title: String, ids: Vec<String>, rules: bool) -> Self {
        Self {
            title,
            ids,
            rules,
            pending: None,
            failed: false,
        }
    }

    pub(super) fn complete(&self) -> bool {
        self.ids.is_empty()
    }

    pub(super) fn show(&mut self, ui: &mut Ui, view: &mut View<'_>) -> bool {
        let (command, refresh, error) = if self.rules {
            (
                "remove_correction_rule",
                RULES,
                "vocab.corrections.deleteIncomplete",
            )
        } else {
            ("remove_vocab", WORDS, "vocab.deleteIncomplete")
        };
        if let Some(before) = self.pending {
            if !view.busy(command) {
                self.pending = None;
                if view.success(command) > before {
                    self.ids.pop();
                    if self.ids.is_empty() {
                        view.actions.invalidate.extend_from_slice(refresh);
                        return true;
                    }
                    self.pending = Some(view.success(command));
                    view.run(command, json!({"id":self.ids.last()}), &[]);
                } else {
                    self.failed = true;
                    view.actions.invalidate.extend_from_slice(refresh);
                }
            }
        }
        let close = design::dialog(ui, "vocab-remove-batch", &self.title, 420.0, |ui| {
            if !self.rules {
                ui.label(view.t("vocab.deleteScope"));
            }
            if self.pending.is_some() {
                ui.spinner();
                ui.label(format!("{} · {}", view.t("common.loading"), self.ids.len()));
                return false;
            }
            if self.failed {
                ui.colored_label(
                    ui.visuals().error_fg_color,
                    count(view, error, self.ids.len()),
                );
            }
            ui.horizontal_wrapped(|ui| {
                let label = view.t(if self.failed {
                    "common.retry"
                } else {
                    "common.delete"
                });
                if ui
                    .add_enabled(!view.busy(command), egui::Button::new(label))
                    .clicked()
                {
                    self.pending = Some(view.success(command));
                    view.run(command, json!({"id":self.ids.last()}), &[]);
                }
                ui.button(view.t("common.cancel")).clicked()
            })
            .inner
        });
        close && self.pending.is_none()
    }
}

const FILE: &str = "vocabulary.import.file";

#[derive(Default)]
pub(super) struct Import {
    mode: usize,
    paste: String,
    json: String,
    file: Option<u64>,
    sheet: usize,
    column: usize,
    columns: usize,
    skip_header: bool,
    stamp: Option<(usize, usize, usize, bool, u64, u64)>,
    phrases: Vec<String>,
    skipped: usize,
    invalid: bool,
    submitted: Option<u64>,
}

impl Import {
    fn show(
        &mut self,
        ui: &mut Ui,
        view: &mut View<'_>,
        items: &[Value],
        group: Option<&Value>,
        source: &'static str,
    ) -> bool {
        const APPEND: &str = "append_vocab_phrases";
        if self
            .submitted
            .is_some_and(|before| view.success(APPEND) > before)
        {
            return true;
        }
        if view.busy(APPEND) {
            ui.spinner();
            return false;
        }
        ui.horizontal_wrapped(|ui| {
            ui.selectable_value(&mut self.mode, 0, view.t("vocabGroups.paste"));
            ui.selectable_value(&mut self.mode, 1, "JSON");
            ui.selectable_value(&mut self.mode, 2, "CSV / XLSX");
        });
        let mut rows = &[][..];
        if self.mode == 2 {
            if ui
                .add_enabled(
                    !view.loading(FILE),
                    egui::Button::new(view.t("vocabGroups.file")),
                )
                .clicked()
            {
                self.file = Some(view.revision(FILE));
                self.sheet = 0;
                self.column = 0;
                self.stamp = None;
                view.query(
                    FILE,
                    "pick_vocab_file",
                    json!({"request":uuid::Uuid::new_v4().to_string()}),
                );
            }
            if view.loading(FILE) {
                ui.spinner();
            } else if self.file.is_some_and(|before| view.revision(FILE) > before) {
                if let Some(sheets) = view.data(FILE).as_array() {
                    ui.horizontal_wrapped(|ui| {
                        ui.label(view.t("vocabGroups.sheet"));
                        for (index, sheet) in sheets.iter().enumerate() {
                            if ui
                                .selectable_value(
                                    &mut self.sheet,
                                    index,
                                    sheet["name"].as_str().unwrap_or_default(),
                                )
                                .changed()
                            {
                                self.column = 0;
                                self.stamp = None;
                            }
                        }
                    });
                    rows = sheets
                        .get(self.sheet)
                        .and_then(|sheet| sheet["rows"].as_array())
                        .map(Vec::as_slice)
                        .unwrap_or_default();
                    if self
                        .stamp
                        .is_none_or(|stamp| stamp.5 != view.revision(FILE))
                    {
                        self.column = 0;
                        self.columns = rows
                            .iter()
                            .filter_map(Value::as_array)
                            .map(Vec::len)
                            .max()
                            .unwrap_or(0);
                    }
                    let label = |index: usize| {
                        view.t("vocabGroups.columnNumber")
                            .replace("{{number}}", &(index + 1).to_string())
                    };
                    egui::ComboBox::from_label(view.t("vocabGroups.column"))
                        .selected_text(label(self.column))
                        .show_ui(ui, |ui| {
                            for index in 0..self.columns {
                                ui.selectable_value(&mut self.column, index, label(index));
                            }
                        });
                    ui.checkbox(&mut self.skip_header, view.t("vocabGroups.skipHeader"));
                } else if !view.data(FILE).is_null() {
                    ui.weak(view.t("vocabGroups.invalidFile"));
                }
            }
        } else {
            let (buffer, hint) = if self.mode == 0 {
                (&mut self.paste, "vocabGroups.lines")
            } else {
                (&mut self.json, "vocabGroups.json")
            };
            if ui
                .add(
                    TextEdit::multiline(buffer)
                        .hint_text(view.t(hint))
                        .desired_width(f32::INFINITY)
                        .desired_rows(6),
                )
                .changed()
            {
                self.stamp = None;
            }
        }
        let stamp = (
            self.mode,
            self.sheet,
            self.column,
            self.skip_header,
            view.revision(source),
            view.revision(FILE),
        );
        if self.stamp != Some(stamp) {
            self.stamp = Some(stamp);
            self.preview(items, rows);
        }
        if self.invalid {
            ui.colored_label(
                ui.visuals().error_fg_color,
                view.t(if self.mode == 0 {
                    "vocabGroups.invalidPaste"
                } else {
                    "vocabGroups.invalidJson"
                }),
            );
        } else {
            ui.label(
                view.t("vocabGroups.importSummary")
                    .replace("{{added}}", &self.phrases.len().to_string())
                    .replace("{{skipped}}", &self.skipped.to_string()),
            );
            ui.weak(self.phrases[..self.phrases.len().min(5)].join(" · "));
        }
        ui.horizontal_wrapped(|ui| {
            let ready = !self.phrases.is_empty() && !view.loading(source) && !view.loading(FILE);
            if ui
                .add_enabled(
                    ready,
                    egui::Button::new(view.t("vocabGroups.confirmImport")),
                )
                .clicked()
            {
                self.submitted = Some(view.success(APPEND));
                view.run(
                    APPEND,
                    json!({"groupId":group.map(|g| &g["id"]), "phrases":self.phrases}),
                    WORDS,
                );
            }
            ui.button(view.t("common.cancel")).clicked()
        })
        .inner
    }

    fn preview(&mut self, items: &[Value], rows: &[Value]) {
        self.phrases.clear();
        self.skipped = 0;
        self.invalid = false;
        let mut known: HashSet<_> = items
            .iter()
            .map(|entry| word(entry).trim().to_lowercase())
            .collect();
        let mut add = |value: &str| {
            let phrase = value.trim();
            if phrase.is_empty()
                || phrase.contains(['\r', '\n'])
                || !known.insert(phrase.to_lowercase())
            {
                self.skipped += 1;
            } else {
                self.phrases.push(phrase.to_owned());
            }
        };
        match self.mode {
            0 if self.paste.contains('\t') => self.invalid = true,
            0 if !self.paste.is_empty() => self
                .paste
                .replace("\r\n", "\n")
                .split(['\r', '\n'])
                .for_each(add),
            1 if !self.json.trim().is_empty() => {
                match serde_json::from_str::<Vec<String>>(&self.json) {
                    Ok(words) => words.iter().for_each(|word| add(word)),
                    Err(_) => self.invalid = true,
                }
            }
            2 => {
                for row in rows.iter().skip(usize::from(self.skip_header)) {
                    add(row[self.column].as_str().unwrap_or_default());
                }
            }
            _ => {}
        }
    }
}
