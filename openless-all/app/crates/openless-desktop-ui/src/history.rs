mod detail;
mod learning;
mod list;
mod materials;
mod playback;
pub(crate) mod presentation;

use crate::{icons, ui as design, View};
use egui::{vec2, FontId, Key, Modifiers, Rect, Sense, Ui, Vec2};
use presentation::{field, original, record_matches};
use serde_json::{json, Value};
use std::collections::HashSet;

pub(crate) const PLAYBACK: &str = "recording_playback";
const HISTORY_INVALIDATION: &[&str] = &["history", "usage_history"];
const PICK_DIRECTORY: &str = "pick_quick_note_directory";

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Hash)]
enum Tab {
    #[default]
    Final,
    Raw,
    Retranscription,
    Repolish,
}

#[derive(Default)]
pub(crate) struct History {
    search: String,
    query: String,
    search_at: f64,
    learning: Option<learning::Learning>,
    materials: materials::Materials,
    filter_key: Option<(u64, String)>,
    indices: Vec<usize>,
    selected: String,
    originals: Option<HashSet<String>>,
    can_select: bool,
    can_clear: bool,
    narrow_list_requested: bool,
    tab: Tab,
    repolish_style: String,
    picking_directory: bool,
    results: Vec<(String, String)>,
    repolish_before: Option<u64>,
    applying: Option<u64>,
    repolish_open: bool,
    retranscribing: bool,
    player_open: bool,
    next_playback_update: f64,
    seek_position: Option<u64>,
    copied: Option<(Tab, f64)>,
    notice: Option<(&'static str, f64)>,
    last_delete: u64,
    last_clear: u64,
}

impl History {
    pub(crate) fn show(&mut self, ui: &mut Ui, view: &mut View<'_>, notes: bool) {
        view.read("list_style_packs");
        if self
            .learning
            .as_mut()
            .is_some_and(|dialog| dialog.show(ui, view))
        {
            self.learning = None;
        }
        if self.picking_directory && !view.loading(PICK_DIRECTORY) {
            self.picking_directory = false;
            if view.settled(PICK_DIRECTORY) {
                if let Some(path) = view
                    .data(PICK_DIRECTORY)
                    .as_str()
                    .filter(|path| !path.trim().is_empty())
                {
                    view.edit("quickNoteExportDirectory", Value::String(path.to_owned()));
                }
            }
            view.actions.invalidate.push(PICK_DIRECTORY);
        }
        let now = ui.ctx().time();
        if self.query != self.search {
            if now >= self.search_at {
                self.query.clone_from(&self.search);
            } else {
                ui.ctx()
                    .request_repaint_after(std::time::Duration::from_secs_f64(
                        self.search_at - now,
                    ));
            }
        }
        let history = view.data("history");
        let items = history["items"]
            .as_array()
            .map(Vec::as_slice)
            .unwrap_or_default();
        let has_more = history["hasMore"] == true;
        let narrow = ui.available_width() < 690.0;
        let focus = ui.memory(|memory| memory.allows_interaction(ui.layer_id()))
            && ui.input_mut(|input| input.consume_key(Modifiers::COMMAND, Key::K));
        self.filter(items, view.revision("history"), notes);
        if !narrow {
            self.narrow_list_requested = false;
        } else if focus {
            self.narrow_list_requested = true;
        }
        let detail_on_narrow = narrow && !self.narrow_list_requested && !self.indices.is_empty();
        if has_more && (notes || !self.query.trim().is_empty() || self.originals.is_some()) {
            view.more_history();
        }
        if !view.busy("apply_quick_note_repolish") {
            if let Some(before) = self.applying.take() {
                if view.success("apply_quick_note_repolish") > before {
                    self.tab = Tab::Final;
                    self.notify(ui, "common.saved");
                    crate::motion::push_toast(
                        ui.ctx(),
                        view.t("common.saved"),
                        crate::motion::ToastTone::Success,
                    );
                }
            }
        }
        let deletion =
            view.success("delete_history_entry") + view.success("delete_history_reference_image");
        let clear = view.success("clear_history");
        if deletion > self.last_delete || clear > self.last_clear {
            self.last_delete = deletion;
            self.last_clear = clear;
            self.notify(ui, "common.deleted");
            crate::motion::push_toast(
                ui.ctx(),
                view.t("common.deleted"),
                crate::motion::ToastTone::Info,
            );
        }
        ui.spacing_mut().item_spacing.y = 0.0;
        self.header(ui, view, notes, has_more);
        ui.add_space(if narrow { 16.0 } else { 24.0 });
        let (_, area) = ui.allocate_space(ui.available_size().max(Vec2::ZERO));
        if area.height() < 40.0 {
            return;
        }
        let mut detail = area;
        if !detail_on_narrow {
            let mut list = area;
            if !narrow {
                list.set_width((area.width() - 32.0) / 3.0);
                detail.min.x = list.right() + 16.0;
            }
            let mut left = card(ui, list, 12.0, "list");
            self.list(&mut left, view, items, notes, focus, narrow);
            if narrow {
                return;
            }
        }
        let mut right = card(ui, detail, 16.0, "detail");
        if narrow {
            let label = view.t("history.backToList");
            let (area, back) = right.allocate_exact_size(
                egui::vec2(right.available_width(), 30.0),
                egui::Sense::click(),
            );
            back.widget_info(|| egui::WidgetInfo::labeled(egui::Role::Button, true, label));
            design::hover(&right, &back, false, 8);
            let color = right.visuals().weak_text_color();
            icons::paint(
                &right,
                "chevLeft",
                area.left_center() + egui::vec2(11.0, 0.0),
                16.0,
                color,
            );
            right.painter().text(
                area.left_center() + egui::vec2(24.0, 0.0),
                egui::Align2::LEFT_CENTER,
                label,
                design::medium(13.0),
                color,
            );
            if back.clicked() {
                self.narrow_list_requested = true;
                ui.ctx().request_repaint();
                return;
            }
            right.add_space(8.0);
        }
        if let Some(item) = self
            .indices
            .iter()
            .map(|&index| &items[index])
            .find(|item| field(item, "id") == self.selected)
        {
            self.detail(&mut right, view, item, notes);
        } else {
            right.centered_and_justified(|ui| ui.weak(view.t("history.selectHint")));
        }
    }

    fn filter(&mut self, items: &[Value], revision: u64, notes: bool) {
        if self
            .filter_key
            .as_ref()
            .is_some_and(|(seen, query)| *seen == revision && query == &self.query)
        {
            return;
        }
        self.filter_key = Some((revision, self.query.clone()));
        let query = self.query.trim().to_lowercase();
        self.indices.clear();
        self.can_clear = false;
        self.can_select = false;
        let mut selected_visible = false;
        for (index, item) in items.iter().enumerate() {
            let note = item["source"] == "quick_note";
            self.can_clear |= !note;
            if (notes && !note) || (!query.is_empty() && !record_matches(item, &query)) {
                continue;
            }
            self.indices.push(index);
            self.can_select |= !notes && original(item);
            selected_visible |= item["id"] == self.selected;
        }
        if let Some(selected) = &mut self.originals {
            let valid: HashSet<_> = self
                .indices
                .iter()
                .map(|&index| &items[index])
                .filter(|item| original(item))
                .map(|item| field(item, "id"))
                .collect();
            selected.retain(|id| valid.contains(id.as_str()));
        }
        if !selected_visible {
            if let Some(&first) = self.indices.first() {
                self.select(&items[first]);
            } else {
                self.selected.clear();
                self.results.clear();
                self.materials = materials::Materials::default();
            }
        }
    }

    fn select(&mut self, item: &Value) {
        if self.selected != field(item, "id") {
            self.results.clear();
            self.repolish_before = None;
            self.applying = None;
            self.materials = materials::Materials::default();
        }
        self.selected = field(item, "id").to_owned();
        self.tab = if original(item) && field(item, "finalText").is_empty() {
            Tab::Raw
        } else {
            Tab::Final
        };
        self.player_open = false;
        self.seek_position = None;
        self.copied = None;
        self.repolish_open = false;
        self.retranscribing = false;
        self.repolish_style = field(item, "stylePackId").to_owned();
    }

    fn header(&self, ui: &mut Ui, view: &mut View<'_>, notes: bool, more: bool) {
        let (kicker, title, description) = if notes {
            ("quickNote.kicker", "quickNote.title", "quickNote.desc")
        } else {
            ("history.kicker", "history.title", "history.desc")
        };
        let (_, rect) = ui.allocate_space(vec2(ui.available_width(), 85.0));
        let mut title_area = rect;
        if !notes {
            let text = view.t("common.clear");
            let ink = design::secondary(ui);
            let width = ui
                .painter()
                .layout_no_wrap(text.to_owned(), design::medium(12.0), ink)
                .size()
                .x
                + 42.0;
            let button =
                Rect::from_min_size(rect.right_top() - vec2(width, 0.0), vec2(width, 28.0));
            let enabled = (self.can_clear || more) && !view.busy("clear_history");
            let response = ui.interact(
                button,
                ui.scope_id().with("clear"),
                if enabled {
                    Sense::click()
                } else {
                    Sense::hover()
                },
            );
            response.widget_info(|| egui::WidgetInfo::labeled(egui::Role::Button, enabled, text));
            design::hover(ui, &response, false, 8);
            let color = if enabled { ink } else { design::dim(ui) };
            icons::paint(
                ui,
                "trash",
                button.left_center() + vec2(16.0, 0.0),
                13.0,
                color,
            );
            ui.painter().text(
                button.left_center() + vec2(27.0, 0.0),
                egui::Align2::LEFT_CENTER,
                text,
                design::medium(12.0),
                color,
            );
            if enabled && response.clicked() {
                view.confirm(
                    view.t("history.confirmClearLocal").to_owned(),
                    "clear_history",
                    json!({}),
                    HISTORY_INVALIDATION,
                );
            }
            title_area.max.x = button.left() - 8.0;
        }
        for (key, offset, height, font, color) in [
            (kicker, 0.0, 16.0, design::medium(11.0), design::dim(ui)),
            (
                title,
                21.0,
                35.0,
                design::semibold(25.0),
                ui.visuals().text_color(),
            ),
            (
                description,
                64.0,
                21.0,
                FontId::proportional(13.0),
                ui.visuals().weak_text_color(),
            ),
        ] {
            let bounds = Rect::from_min_size(
                rect.min + vec2(0.0, offset),
                vec2(title_area.width(), height),
            );
            let text = if key == description {
                self.notice
                    .filter(|(_, expiry)| *expiry > ui.input(|input| input.time))
                    .map_or(key, |(text, _)| text)
            } else {
                key
            };
            design::line(ui, bounds, view.t(text), font, color);
        }
    }

    fn notify(&mut self, ui: &Ui, key: &'static str) {
        self.notice = Some((key, ui.input(|input| input.time) + 1.6));
        ui.ctx().request_repaint();
        ui.ctx().request_repaint_after_secs(1.6);
    }
}

fn card(ui: &mut Ui, rect: Rect, inset: f32, name: &str) -> Ui {
    ui.painter()
        .rect_filled(rect, 23, ui.visuals().window_fill());
    let mut card = design::child(ui, rect.shrink(inset), name);
    card.spacing_mut().item_spacing = vec2(8.0, 8.0);
    card
}
