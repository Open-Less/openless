use crate::{icons, ui as design, View};
use egui::{vec2, Align2, FontId, Rect, RichText, ScrollArea, Sense, TextEdit, Ui};
use serde_json::{json, Value};
use std::collections::BTreeSet;

mod batch;
mod corrections;

const WORDS: &[&str] = &["list_vocab", "list_vocab_groups"];
const RULES: &[&str] = &["list_correction_rules"];
const SUGGESTIONS: &[&str] = &[
    "list_vocab",
    "list_pending_corrections",
    "list_correction_rules",
];

#[derive(Default)]
pub(crate) struct Vocabulary {
    search: String,
    search_open: bool,
    filter: usize,
    visible: Vec<usize>,
    filtered: Option<(u64, String, usize)>,
    editor: Option<Editor>,
    group: Option<Group>,
    active_group: Option<String>,
    selection: Option<BTreeSet<String>>,
    anchor: Option<String>,
    press: Option<(String, egui::Pos2, f64)>,
    import: Option<batch::Import>,
    removal: Option<batch::Removal>,
    rule: corrections::Draft,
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
    templates: BTreeSet<String>,
    focus: bool,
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
        ui.horizontal_top(|ui| {
            let header_w = (ui.available_width() - 48.0).max(160.0);
            ui.allocate_ui_with_layout(
                vec2(header_w, 0.0),
                egui::Layout::top_down(egui::Align::Min),
                |ui| {
                    ui.label(
                        RichText::new(view.t("vocab.kicker"))
                            .small()
                            .strong()
                            .weak(),
                    );
                    ui.heading(view.t("vocab.title"));
                    ui.weak(view.t("vocab.desc"));
                },
            );
            ui.with_layout(egui::Layout::right_to_left(egui::Align::Min), |ui| {
                let more = design::round_button(
                    ui,
                    "line-more-horizontal",
                    view.t("vocabGroups.import"),
                    false,
                );
                crate::ui::overflow_menu(ui, &more).show(|ui| {
                    ui.set_min_width(168.0);
                    ui.spacing_mut().item_spacing.y = 2.0;
                    let action = |name: &'static str, label: &str| {
                        let icon = egui::Atom::paint(vec2(16.0, 16.0), move |ui, args| {
                            icons::paint(ui, name, args.rect.center(), 16.0, design::secondary(ui));
                        });
                        egui::Button::new((
                            icon,
                            RichText::new(label.to_owned()).font(design::medium(13.0)),
                        ))
                        .gap(10.0)
                        .min_size(vec2(168.0, 34.0))
                        .frame(false)
                    };
                    if ui
                        .add(action("line-import", view.t("vocabGroups.import")))
                        .clicked()
                    {
                        self.import = Some(batch::Import::default());
                        ui.close();
                    }
                    if ui
                        .add(action("line-plus", view.t("vocabGroups.create")))
                        .clicked()
                    {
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
            });
        });
        ui.add_space(14.0);
        if !groups.is_array() {
            if view.loading("list_vocab_groups") {
                ui.spinner();
            } else if ui.button(view.t("vocabGroups.reload")).clicked() {
                view.actions.invalidate.push("list_vocab_groups");
            }
            return;
        }
        if ui.input(|input| {
            !input.focused || !input.pointer.primary_down() || input.pointer.primary_pressed()
        }) {
            self.press = None;
        }
        if self.active_group.as_deref() != selected {
            self.change_group();
            self.active_group = selected.map(str::to_owned);
        }
        if let Some(removal) = &mut self.removal {
            if removal.show(ui, view) {
                if removal.complete() {
                    self.selection = None;
                    self.anchor = None;
                }
                self.removal = None;
            }
        }
        self.toolbar(ui, view, selected, list, active);
        if let Some(group) = &mut self.group {
            let title = view.t(if group.expected.is_null() {
                "vocabGroups.create"
            } else {
                "vocabGroups.edit"
            });
            if design::dialog(ui, "vocab-group", title, 440.0, |ui| group.show(ui, view))
                && !view.busy("write_vocab_group")
            {
                self.group = None;
            }
        }
        if let Some(editor) = &mut self.editor {
            let title = view.t(if editor.target.is_some() {
                "vocab.editTitle"
            } else {
                "vocab.newWordTitle"
            });
            if design::dialog(ui, "vocab-entry", title, 480.0, |ui| {
                editor.show(ui, view, selected)
            }) && !editor.submitted.is_some_and(|(cmd, _)| view.busy(cmd))
            {
                self.editor = None;
            }
        }
        if active.is_none() {
            view.read("list_vocab");
            if let Some(suggestions) = view.data("list_pending_corrections").as_array() {
                for suggestion in suggestions {
                    ui.horizontal_wrapped(|ui| {
                        ui.label(view.t("vocabCard.title"));
                        if let Some(pattern) = suggestion["pattern"]
                            .as_str()
                            .filter(|value| !value.is_empty())
                        {
                            ui.weak(format!("{pattern} →"));
                        }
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
            } else if ui.button(view.t("common.retry")).clicked() {
                view.actions.invalidate.push(key);
            }
            return;
        };
        let filter = if active.is_some() { 3 } else { self.filter };
        self.update_filter(view.revision(key), filter, items);
        self.batch_controls(ui, view, items, active, key);
        if items.is_empty() {
            let space = ((ui.available_height() - 210.0) * 0.34).clamp(12.0, 96.0);
            ui.add_space(space);
            ui.vertical_centered(|ui| {
                if ui.available_height() > 160.0 {
                    paint_empty_vocab_grid(ui);
                    ui.add_space(16.0);
                }
                ui.label(
                    RichText::new(view.t("emptyStates.firstUse.vocabTitle"))
                        .font(design::semibold(14.5)),
                );
                ui.add_space(4.0);
                ui.label(
                    RichText::new(view.t("emptyStates.firstUse.vocabDesc"))
                        .size(12.5)
                        .weak(),
                );
                ui.add_space(14.0);
                let add = view.t("emptyStates.firstUse.vocabAdd");
                let import = view.t("vocabGroups.import");
                let add_label = format!("+ {add}");
                let width = text_width(ui, &add_label)
                    + text_width(ui, import)
                    + 54.0
                    + ui.spacing().item_spacing.x;
                ui.allocate_ui_with_layout(
                    vec2(width.min(ui.available_width()), 36.0),
                    egui::Layout::left_to_right(egui::Align::Center).with_main_wrap(true),
                    |ui| {
                        ui.spacing_mut().item_spacing.x = 12.0;
                        if design::primary_pill_button(ui, &add_label, true).clicked() {
                            self.editor = Some(Editor::new(None, ""));
                            ui.ctx().request_repaint();
                        }
                        if ui
                            .add(
                                egui::Button::new(
                                    RichText::new(import)
                                        .font(design::medium(13.0))
                                        .color(design::secondary(ui)),
                                )
                                .frame(false),
                            )
                            .clicked()
                        {
                            self.import = Some(batch::Import::default());
                            ui.ctx().request_repaint();
                        }
                    },
                );
            });
            return;
        }
        if self.visible.is_empty() {
            ui.weak(view.t("vocab.searchEmpty"));
        }
        let columns = ((ui.available_width() + 10.0) / 196.0)
            .floor()
            .clamp(1.0, 8.0) as usize;
        ui.spacing_mut().item_spacing = vec2(10.0, 10.0);
        let panel_bg = ui.visuals().panel_fill;
        let words_scroll = ScrollArea::vertical()
            .id_salt(("words", selected))
            .show_rows(
                ui,
                38.0,
                self.visible.len().div_ceil(columns),
                |ui, range| {
                    for row in range {
                        let (_, bounds) = ui.allocate_space(vec2(ui.available_width(), 38.0));
                        let width = (bounds.width() + 10.0) / columns as f32 - 10.0;
                        for column in 0..columns {
                            let Some(&index) = self.visible.get(row * columns + column) else {
                                break;
                            };
                            let rect = Rect::from_min_size(
                                bounds.min + vec2(column as f32 * (width + 10.0), 0.0),
                                vec2(width, 38.0),
                            );
                            let mut card = design::child(ui, rect, ("word", selected, index));
                            self.word_card(&mut card, view, active, items, index);
                        }
                    }
                },
            );
        design::scroll_fade_masks(ui, &words_scroll, panel_bg, 20.0);
    }

    fn toolbar(
        &mut self,
        ui: &mut Ui,
        view: &mut View<'_>,
        selected: Option<&str>,
        list: &[Value],
        active: Option<&Value>,
    ) {
        let keyboard = ui.memory(|memory| memory.allows_interaction(ui.layer_id()))
            && ui.input_mut(|input| input.consume_key(egui::Modifiers::COMMAND, egui::Key::K));
        self.search_open |= keyboard;
        let width = ui.available_width();
        let space = ui.spacing().item_spacing.x;
        let search_width = (width - 36.0 - space).clamp(90.0, 208.0);
        let left = if self.search_open { search_width } else { 36.0 } + space + 36.0;
        let filters: [(&str, Option<&str>); 3] = [
            ("vocab.filter.all", None),
            ("vocab.filter.auto", Some("sparkle")),
            ("vocab.filter.manual", Some("line-pencil")),
        ];
        let measure = |label: &str| text_width(ui, label) + 20.0;
        let controls = if active.is_some() {
            text_width(ui, view.t("vocabGroups.edit"))
                + text_width(ui, view.t("vocabGroups.delete"))
                + 4.0 * ui.spacing().button_padding.x
                + space
                + 4.0
        } else {
            filters
                .iter()
                .map(|(key, icon)| measure(view.t(key)) + if icon.is_some() { 18.0 } else { 0.0 })
                .sum::<f32>()
                + 14.0
        };
        let group_width = list
            .iter()
            .filter_map(|group| group["name"].as_str())
            .map(measure)
            .sum::<f32>()
            + measure(view.t("vocabGroups.default"))
            + 39.0;
        let compact = !list.is_empty() && left + group_width + controls + 2.0 * space > width;
        let group_width = if compact {
            (width * 0.28).clamp(130.0, 190.0)
        } else {
            group_width
        };
        let gap = width - left - group_width - controls - 2.0 * space - 3.0;
        ui.horizontal_wrapped(|ui| {
            if self.search_open {
                let response = ui
                    .allocate_ui_with_layout(
                        vec2(search_width, 36.0),
                        egui::Layout::top_down(egui::Align::Min),
                        |ui| {
                            design::search(
                                ui,
                                &mut self.search,
                                view.t("vocab.searchPlaceholder"),
                                view.t("modal.clearSearch"),
                                keyboard,
                            )
                        },
                    )
                    .inner;
                if response.lost_focus() && self.search.is_empty() {
                    self.search_open = false;
                }
            } else if design::round_button(ui, "search", view.t("vocab.searchPlaceholder"), false)
                .clicked()
            {
                self.search_open = true;
                ui.ctx().request_repaint();
            }
            if design::round_button(ui, "line-plus", view.t("vocab.newWord"), true).clicked() {
                self.editor = Some(Editor::new(None, ""));
            }
            if gap > 0.0 {
                ui.add_space(gap);
            }
            let mut next = None;
            let mut choices = |ui: &mut Ui| {
                let mut choose = |selected, label: &str| {
                    if compact {
                        ui.selectable_label(selected, label)
                    } else {
                        design::segment(ui, selected, label)
                    }
                };
                for group in list {
                    let Some(id) = group["id"].as_str() else {
                        continue;
                    };
                    if choose(Some(id) == selected, group["name"].as_str().unwrap_or(id)).clicked()
                        && Some(id) != selected
                    {
                        next = Some(json!(id));
                    }
                }
                if choose(active.is_none(), view.t("vocabGroups.default")).clicked()
                    && selected.is_some()
                {
                    next = Some(Value::Null);
                }
            };
            // Allocate each segmented control as a unit. The wrapped parent may
            // move it to the next line, but individual choices stay together.
            ui.allocate_ui_with_layout(
                vec2(group_width, 36.0),
                egui::Layout::top_down(egui::Align::Min),
                |ui| {
                    design::segments(ui, |ui| {
                        if design::icon_button(ui, "plus", view.t("vocabGroups.create"), 25.0, true)
                            .clicked()
                        {
                            self.group = Some(Group {
                                expected: Value::Null,
                                id: format!("user-{}", uuid::Uuid::new_v4()),
                                name: String::new(),
                                phrases: String::new(),
                                submitted: None,
                            });
                        }
                        if compact {
                            let label = active
                                .and_then(|entry| entry["name"].as_str())
                                .unwrap_or(view.t("vocabGroups.default"));
                            egui::ComboBox::from_id_salt("vocab-group-list")
                                .width(group_width - 40.0)
                                .truncate()
                                .selected_text(label)
                                .show_ui(ui, choices);
                        } else {
                            choices(ui);
                        }
                    });
                },
            );
            if let Some(id) = next {
                view.run("set_active_vocab_group", json!({"id":id}), WORDS);
                self.change_group();
            }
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
                    let name = group["name"].as_str().unwrap_or_default();
                    view.confirm(
                        view.t("vocabGroups.deleteConfirm")
                            .replace("{{name}}", name),
                        "delete_vocab_group",
                        json!({"expected":group}),
                        WORDS,
                    );
                }
            } else {
                if controls <= width {
                    ui.allocate_ui_with_layout(
                        vec2(controls, 36.0),
                        egui::Layout::top_down(egui::Align::Min),
                        |ui| {
                            design::segments(ui, |ui| {
                                for (index, (key, icon)) in filters.iter().enumerate() {
                                    if design::segment_with_icon(
                                        ui,
                                        self.filter == index,
                                        *icon,
                                        view.t(key),
                                    )
                                    .clicked()
                                    {
                                        self.filter = index;
                                    }
                                }
                            });
                        },
                    );
                } else {
                    egui::ComboBox::from_id_salt("vocab-filter")
                        .width(width.min(220.0))
                        .truncate()
                        .selected_text(view.t(filters[self.filter].0))
                        .show_ui(ui, |ui| {
                            for (index, (key, _)) in filters.iter().enumerate() {
                                ui.selectable_value(&mut self.filter, index, view.t(key));
                            }
                        });
                }
            }
        });
        ui.add_space(6.0);
    }

    fn word_card(
        &mut self,
        ui: &mut Ui,
        view: &mut View<'_>,
        group: Option<&Value>,
        items: &[Value],
        index: usize,
    ) {
        let entry = &items[index];
        let area = ui.max_rect();
        let phrase = word(entry);
        let enabled = entry["enabled"].as_bool().unwrap_or(true);
        let action =
            Rect::from_center_size(area.right_center() - vec2(19.0, 0.0), vec2(30.0, 30.0));
        let id = ui.scope_id();
        let mut body = area;
        if self.selection.is_some() {
            self.selection_card(ui, view, items, index);
            return;
        }
        body.max.x = action.left();
        let editable = group.is_none();
        let response = ui.interact(body, id.with("toggle"), Sense::click());
        let toggle = view.t(if enabled {
            "vocab.tipDisabled"
        } else {
            "vocab.tipEnabled"
        });
        response.widget_info(|| {
            egui::WidgetInfo::selected(egui::Role::CheckBox, editable, enabled, phrase)
        });
        if response.is_pointer_button_down_on() {
            let (pressed, position, now) = ui.input(|input| {
                (
                    input.pointer.primary_pressed(),
                    input.pointer.interact_pos(),
                    input.time,
                )
            });
            let entry_id = batch::key(entry);
            if let Some(position) = position {
                if pressed {
                    self.press = Some((entry_id.to_owned(), position, now));
                }
                if let Some((key, origin, start)) = &self.press {
                    if key != entry_id
                        || origin.distance(position) > 8.0
                        || !body.contains(position)
                    {
                        self.press = None;
                    } else if now - *start >= 0.5 {
                        self.press = None;
                        self.select_word(items, index, false);
                        ui.ctx().request_repaint();
                    } else {
                        ui.ctx()
                            .request_repaint_after(std::time::Duration::from_millis(500));
                    }
                }
            }
        }
        response.context_menu(|ui| {
            if ui.button(view.t("vocab.selecting")).clicked() {
                self.select_word(items, index, false);
                ui.close();
            }
            if editable && ui.button(view.t("vocab.edit")).clicked() {
                self.editor = Some(Editor::new(entry["id"].as_str(), phrase));
                ui.close();
            }
            if ui.button(view.t("vocab.removeAria")).clicked() {
                remove_word(view, group, entry, index);
                ui.close();
            }
        });
        if editable && response.clicked() {
            view.run(
                "set_vocab_enabled",
                json!({"id":entry["id"],"enabled":!enabled}),
                WORDS,
            );
        }
        if response.hovered() || response.has_focus() {
            ui.painter()
                .rect_filled(area, 13, ui.visuals().faint_bg_color);
        }
        ui.painter().rect_stroke(
            area,
            13,
            ui.visuals().window_stroke,
            egui::StrokeKind::Inside,
        );
        let muted = design::dim(ui);
        let ink = if enabled {
            ui.visuals().text_color()
        } else {
            muted
        };
        let learned = entry["note"] == "从手改中自动收集";
        icons::paint(
            ui,
            if learned { "sparkle" } else { "feather" },
            area.left_center() + vec2(15.0, 0.0),
            13.0,
            muted,
        );
        let mut bounds = body;
        bounds.min.x += 28.0;
        if let Some(count) = entry["hits"]
            .as_u64()
            .or_else(|| entry["hitCount"].as_u64())
        {
            let counter = ui.painter().text(
                body.right_center() - vec2(4.0, 0.0),
                Align2::RIGHT_CENTER,
                count.to_string(),
                FontId::monospace(11.0),
                muted,
            );
            bounds.max.x = counter.left() - 5.0;
        }
        let clipped = design::line(ui, bounds, phrase, FontId::monospace(13.0), ink);
        if clipped || editable {
            response.on_hover_text(if clipped { phrase } else { toggle });
        }
        let edit = ui.interact(action, id.with("word-action"), Sense::click());
        let label = view.t(if editable {
            "vocab.edit"
        } else {
            "vocab.removeAria"
        });
        edit.widget_info(|| egui::WidgetInfo::labeled(egui::Role::Button, true, label));
        design::hover(ui, &edit, false, 8);
        icons::paint(
            ui,
            if editable {
                "line-pencil"
            } else {
                "line-trash"
            },
            action.center(),
            14.0,
            design::secondary(ui),
        );
        #[cfg(feature = "desktop-qa")]
        crate::qa::button(ui.ctx(), label, &edit);
        if edit.on_hover_text(label).clicked() {
            if group.is_some() {
                remove_word(view, group, entry, index);
            } else {
                self.editor = Some(Editor::new(entry["id"].as_str(), phrase));
            }
        }
    }

    fn change_group(&mut self) {
        self.group = None;
        self.editor = None;
        self.selection = None;
        self.anchor = None;
        self.import = None;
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
        if let Some(selected) = &mut self.selection {
            let current: BTreeSet<_> = entries.iter().map(batch::key).collect();
            selected.retain(|key| current.contains(key.as_str()));
        }
        self.filtered = Some((revision, self.search.clone(), filter));
    }
}

fn text_width(ui: &Ui, text: &str) -> f32 {
    ui.painter()
        .layout_no_wrap(
            text.to_owned(),
            design::medium(14.0),
            ui.visuals().text_color(),
        )
        .size()
        .x
        .ceil()
}

fn remove_word(view: &mut View<'_>, group: Option<&Value>, entry: &Value, index: usize) {
    let title = view
        .t("vocab.deleteWord")
        .replace("{{phrase}}", word(entry));
    if let Some(group) = group {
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
        view.confirm(title, "remove_vocab", json!({"id":entry["id"]}), WORDS);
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
        if self.submitted.is_some() && view.busy("write_vocab_group") {
            ui.spinner();
            return false;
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
    fn new(target: Option<&str>, phrase: &str) -> Self {
        Self {
            target: target.map(str::to_owned),
            phrase: phrase.to_owned(),
            submitted: None,
            templates: BTreeSet::new(),
            focus: true,
        }
    }

    fn show(&mut self, ui: &mut Ui, view: &mut View<'_>, group: Option<&str>) -> bool {
        if self
            .submitted
            .is_some_and(|(command, before)| view.success(command) > before)
        {
            return true;
        }
        if self
            .submitted
            .is_some_and(|(command, _)| view.busy(command))
        {
            ui.spinner();
            return false;
        }
        let adding = self.target.is_none();
        if adding {
            ui.weak(view.t("vocab.newWordDesc"));
        }
        let response = ui.add(
            TextEdit::singleline(&mut self.phrase)
                .desired_width(f32::INFINITY)
                .hint_text(view.t("vocab.newWordInputPlaceholder")),
        );
        if std::mem::take(&mut self.focus) {
            response.request_focus();
        }
        let enter = response.lost_focus() && ui.input(|input| input.key_pressed(egui::Key::Enter));
        let mut phrases = Vec::new();
        if !self.phrase.trim().is_empty() {
            phrases.push(self.phrase.trim().to_owned());
        }
        if adding {
            view.read("list_vocab_presets");
            let store = view.data("list_vocab_presets");
            let builtin = presets();
            ui.label(RichText::new(view.t("vocab.newWordTemplates")).font(design::medium(13.0)));
            ui.horizontal_wrapped(|ui| {
                for preset in builtin
                    .iter()
                    .chain(store["custom"].as_array().into_iter().flatten())
                {
                    let Some(id) = preset["id"].as_str() else {
                        continue;
                    };
                    if store["disabledBuiltinPresetIds"]
                        .as_array()
                        .is_some_and(|names| names.contains(&preset["id"]))
                    {
                        continue;
                    }
                    let preset = store["overrides"]
                        .as_array()
                        .into_iter()
                        .flatten()
                        .find(|item| item["id"] == id)
                        .unwrap_or(preset);
                    let entries = preset["phrases"]
                        .as_array()
                        .map(Vec::as_slice)
                        .unwrap_or_default();
                    let selected = self.templates.contains(id);
                    let label = format!(
                        "{} · {}",
                        preset["name"].as_str().unwrap_or(id),
                        entries.len()
                    );
                    if ui.selectable_label(selected, label).clicked() && !self.templates.remove(id)
                    {
                        self.templates.insert(id.into());
                    }
                    if self.templates.contains(id) {
                        phrases.extend(entries.iter().filter_map(Value::as_str).map(str::to_owned));
                    }
                }
            });
        }
        let command = if adding {
            "append_vocab_phrases"
        } else {
            "update_vocab"
        };
        let existing = group
            .and_then(|id| {
                view.data("list_vocab_groups")[1]
                    .as_array()?
                    .iter()
                    .find(|group| group["id"] == id)
            })
            .map(|group| &group["phrases"])
            .unwrap_or_else(|| view.data("list_vocab"));
        let mut known: BTreeSet<_> = existing
            .as_array()
            .into_iter()
            .flatten()
            .filter(|item| self.target.is_none() || item["id"].as_str() != self.target.as_deref())
            .map(|item| word(item).trim().to_lowercase())
            .collect();
        let offered = phrases.len();
        phrases.retain(|phrase| known.insert(phrase.trim().to_lowercase()));
        if offered != phrases.len() {
            ui.weak(
                view.t("vocabGroups.importSummary")
                    .replace("{{added}}", &phrases.len().to_string())
                    .replace("{{skipped}}", &(offered - phrases.len()).to_string()),
            );
        }
        let ready = !phrases.is_empty() && existing.is_array() && !view.busy(command);
        let mut dismiss = false;
        ui.horizontal_wrapped(|ui| {
            if let Some(id) = &self.target {
                if ui
                    .button(
                        RichText::new(view.t("vocab.removeAria"))
                            .color(ui.visuals().error_fg_color),
                    )
                    .clicked()
                {
                    view.confirm(
                        view.t("vocab.deleteWord")
                            .replace("{{phrase}}", &self.phrase),
                        "remove_vocab",
                        json!({"id":id}),
                        WORDS,
                    );
                    dismiss = true;
                }
            }
            let save = view.t(if self.templates.is_empty() {
                "vocab.editSave"
            } else {
                "vocab.newWordAddSelected"
            });
            if (ui.add_enabled(ready, egui::Button::new(save)).clicked() || enter) && ready {
                let args = if let Some(id) = &self.target {
                    json!({"id":id,"phrase":self.phrase.trim()})
                } else {
                    json!({"groupId":group,"phrases":phrases})
                };
                self.submitted = Some((command, view.success(command)));
                view.run(command, args, WORDS);
            }
            dismiss |= ui.button(view.t("common.cancel")).clicked();
        });
        dismiss
    }
}

fn presets() -> &'static [Value] {
    static PRESETS: std::sync::OnceLock<Vec<Value>> = std::sync::OnceLock::new();
    PRESETS.get_or_init(|| {
        serde_json::from_str(include_str!("../../../assets/vocab-presets.json"))
            .expect("vocabulary templates")
    })
}

/// 2x2 mini-card grid illustration with a dashed blue "+" tile matching web-vocabulary.png.
fn paint_empty_vocab_grid(ui: &mut Ui) {
    let tile = vec2(44.0, 28.0);
    let gap = 8.0;
    let total = vec2(tile.x * 2.0 + gap, tile.y * 2.0 + gap);
    let (rect, _) = ui.allocate_exact_size(total, Sense::hover());
    let dark = ui.visuals().dark_mode;
    let card_fill = if dark {
        egui::Color32::from_rgb(35, 36, 40)
    } else {
        egui::Color32::from_rgb(244, 244, 246)
    };
    let card_stroke = egui::Stroke::new(0.7, ui.visuals().window_stroke.color);
    let bar_1 = if dark {
        egui::Color32::from_rgb(66, 68, 76)
    } else {
        egui::Color32::from_rgb(209, 213, 219)
    };
    let bar_2 = bar_1.gamma_multiply(0.65);
    let accent = ui.visuals().hyperlink_color;

    for row in 0..2 {
        for col in 0..2 {
            let min = rect.min + vec2(col as f32 * (tile.x + gap), row as f32 * (tile.y + gap));
            let cell = Rect::from_min_size(min, tile);
            if row == 1 && col == 1 {
                // Dashed blue "+" tile
                let fill = if dark {
                    egui::Color32::from_rgb(30, 39, 54)
                } else {
                    egui::Color32::from_rgb(239, 244, 255)
                };
                ui.painter().rect_filled(cell, 8, fill);
                let dash_stroke = egui::Stroke::new(1.1, accent.gamma_multiply(0.75));
                let r = cell.shrink(0.5);
                let dash = 4.0;
                let step = 7.0;
                let mut x = r.left() + 6.0;
                while x < r.right() - 6.0 {
                    let end = (x + dash).min(r.right() - 6.0);
                    ui.painter().hline(x..=end, r.top(), dash_stroke);
                    ui.painter().hline(x..=end, r.bottom(), dash_stroke);
                    x += step;
                }
                let mut y = r.top() + 5.0;
                while y < r.bottom() - 5.0 {
                    let end = (y + dash).min(r.bottom() - 5.0);
                    ui.painter().vline(r.left(), y..=end, dash_stroke);
                    ui.painter().vline(r.right(), y..=end, dash_stroke);
                    y += step;
                }
                icons::paint(ui, "line-plus", cell.center(), 13.0, accent);
            } else {
                ui.painter().rect_filled(cell, 8, card_fill);
                ui.painter()
                    .rect_stroke(cell, 8, card_stroke, egui::StrokeKind::Inside);
                let b1 = Rect::from_min_size(cell.min + vec2(8.0, 9.0), vec2(22.0, 3.0));
                let b2 = Rect::from_min_size(cell.min + vec2(8.0, 16.0), vec2(14.0, 2.5));
                ui.painter().rect_filled(b1, 2, bar_1);
                ui.painter().rect_filled(b2, 2, bar_2);
            }
        }
    }
}
