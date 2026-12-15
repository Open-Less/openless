use super::presentation::{clock, field, format_duration, original, record_title, style_label};
use super::History;
use crate::{icons, ui as design, View};
use egui::{vec2, Align2, FontId, Key, Modifiers, Rect, ScrollArea, Sense, Ui};
use serde_json::Value;
use std::collections::HashSet;

const HEIGHT: f32 = 98.0;

impl History {
    pub(super) fn list(
        &mut self,
        ui: &mut Ui,
        view: &mut View<'_>,
        items: &[Value],
        notes: bool,
        focus: bool,
        narrow: bool,
    ) {
        let hint = view.t("history.searchPlaceholder").replace(
            "{{shortcut}}",
            if cfg!(target_os = "macos") {
                "⌘K"
            } else {
                "Ctrl+K"
            },
        );
        let search = design::search(
            ui,
            &mut self.search,
            &hint,
            view.t("modal.clearSearch"),
            focus,
        );
        let changed = search.changed() || self.query != self.search;
        if search.changed() {
            self.search_at = ui.ctx().time() + 0.3;
            ui.ctx().request_repaint_after_secs(0.3);
        }
        if self.can_select || self.originals.is_some() {
            self.original_actions(ui, items, view);
        }
        let total = self.indices.len();
        if total == 0 {
            ui.vertical_centered(|ui| {
                ui.add_space(24.0);
                if view.loading("history") {
                    design::skeleton_rows(ui, 4, 90.0, 12.0);
                } else if !view.data("history").is_object() {
                    ui.weak(view.t("emptyStates.failed.historyTitle"));
                    if ui.button(view.t("emptyStates.tryAgain")).clicked() {
                        view.actions.invalidate.push("history");
                        ui.ctx().request_repaint();
                    }
                } else if !self.query.trim().is_empty() {
                    ui.weak(
                        view.t("history.searchNoMatch")
                            .replace("{{query}}", self.query.trim()),
                    );
                    if ui.button(view.t("emptyStates.clearSearch")).clicked() {
                        self.search.clear();
                        self.search_at = 0.0;
                        ui.ctx().request_repaint();
                    }
                } else {
                    ui.weak(view.t(if notes {
                        "emptyStates.firstUse.quickNotesTitle"
                    } else {
                        "emptyStates.firstUse.historyTitle"
                    }));
                    crate::overview::shortcut_hint(ui, view, notes);
                }
            });
            return;
        }
        let mut scroll = ScrollArea::vertical()
            .id_salt("records")
            .auto_shrink([false, false]);
        if changed {
            scroll = scroll.vertical_scroll_offset(0.0);
        }
        let keyboard = !egui::Popup::is_any_open(ui.ctx())
            && ui.memory(|memory| memory.allows_interaction(ui.layer_id()));
        if keyboard {
            let current = self
                .indices
                .iter()
                .position(|&index| items[index]["id"] == self.selected)
                .unwrap_or_default();
            let next = ui.input_mut(|input| {
                if input.consume_key(Modifiers::NONE, Key::ArrowDown) {
                    Some((current + 1).min(total - 1))
                } else if input.consume_key(Modifiers::NONE, Key::ArrowUp) {
                    Some(current.saturating_sub(1))
                } else {
                    None
                }
            });
            if let Some(next) = next {
                self.select(&items[self.indices[next]]);
                let offset = next as f32 * HEIGHT - (ui.available_height() - HEIGHT) * 0.5;
                scroll = scroll.vertical_scroll_offset(offset.max(0.0));
            }
            if narrow && ui.input_mut(|input| input.consume_key(Modifiers::NONE, Key::Enter)) {
                self.narrow_list_requested = false;
                ui.ctx().request_repaint();
            }
        }
        ui.spacing_mut().item_spacing.y = 0.0;
        let mut clicked = None;
        let card_bg = ui.visuals().window_fill();
        let scroll_out = scroll.show_rows(ui, HEIGHT, total, |ui, rows| {
            if rows.end >= total.saturating_sub(2) {
                view.more_history();
            }
            for row in rows {
                let item = &items[self.indices[row]];
                let id = field(item, "id");
                let check = self
                    .originals
                    .as_ref()
                    .filter(|_| original(item))
                    .map(|ids| ids.contains(id));
                if record(ui, view, item, self.selected == id, check) {
                    if let Some(selected) = self.originals.as_mut().filter(|_| check.is_some()) {
                        if !selected.remove(id) {
                            selected.insert(id.to_owned());
                        }
                    } else {
                        clicked = Some(item);
                    }
                }
            }
        });
        design::scroll_fade_masks(ui, &scroll_out, card_bg, 22.0);
        if let Some(item) = clicked {
            self.select(item);
            self.narrow_list_requested = false;
            ui.ctx().request_repaint();
        }
    }

    fn original_actions(&mut self, ui: &mut Ui, items: &[Value], view: &View<'_>) {
        let mut copied = false;
        ui.horizontal_wrapped(|ui| {
            let key = if self.originals.is_some() {
                "common.cancel"
            } else {
                "history.selectOriginals"
            };
            if ui
                .add(egui::Button::new(view.t(key)).frame(false))
                .clicked()
            {
                self.originals = self.originals.is_none().then(HashSet::new);
            }
            if let Some(selected) = &mut self.originals {
                let eligible = || {
                    self.indices
                        .iter()
                        .map(|&index| &items[index])
                        .filter(|item| original(item))
                };
                if ui
                    .add_enabled(
                        !view.loading("history")
                            && view.data("history")["hasMore"] != true
                            && self.query == self.search
                            && selected.len() < eligible().count(),
                        egui::Button::new(view.t("history.selectAllOriginals")).frame(false),
                    )
                    .clicked()
                {
                    *selected = eligible()
                        .map(|item| field(item, "id").to_owned())
                        .collect();
                }
                if ui
                    .add_enabled(
                        !selected.is_empty() && self.query == self.search,
                        egui::Button::new(view.t("history.copyOriginals")),
                    )
                    .clicked()
                {
                    let text = eligible()
                        .filter(|item| selected.contains(field(item, "id")))
                        .map(|item| field(item, "rawTranscript"))
                        .collect::<Vec<_>>()
                        .join("\n\n");
                    if !text.is_empty() {
                        ui.ctx().copy_text(text);
                        copied = true;
                    }
                }
            }
        });
        if copied {
            self.notify(ui, "common.copied");
            crate::motion::push_toast(
                ui.ctx(),
                view.t("common.copied"),
                crate::motion::ToastTone::Success,
            );
        }
    }
}

fn record(ui: &mut Ui, view: &View<'_>, item: &Value, active: bool, check: Option<bool>) -> bool {
    let (_, area) = ui.allocate_space(vec2(ui.available_width(), HEIGHT));
    let response = ui.interact(area, ui.scope_id().with(field(item, "id")), Sense::click());
    let title = record_title(item, view);
    response.widget_info(|| {
        egui::WidgetInfo::selected(egui::Role::Button, true, check.unwrap_or(active), &title)
    });
    design::hover(ui, &response, active, 12);
    let mut rect = area.shrink2(vec2(12.0, 9.0));
    if let Some(selected) = check {
        let center = rect.left_center() + vec2(8.0, 0.0);
        let color = ui.visuals().hyperlink_color;
        ui.painter()
            .circle_stroke(center, 7.0, egui::Stroke::new(1.0, color));
        if selected {
            icons::paint(ui, "check", center, 12.0, color);
        }
        rect.min.x += 24.0;
    }
    let muted = ui.visuals().weak_text_color();
    let ink = design::secondary(ui);
    let stamp = clock(item, view);
    let duration = format_duration(view, item["durationMs"].as_u64().unwrap_or_default());
    let bounds = ui.painter().text(
        rect.right_top(),
        Align2::RIGHT_TOP,
        duration,
        FontId::monospace(11.0),
        design::dim(ui),
    );
    let time = Rect::from_min_size(rect.min, vec2(bounds.left() - rect.left() - 4.0, 15.0));
    design::line(ui, time, &stamp, FontId::monospace(11.0), muted);
    let mut job =
        egui::text::LayoutJob::simple(title, FontId::proportional(12.0), ink, rect.width());
    job.wrap.max_rows = 2;
    for section in &mut job.sections {
        section.format.line_height = Some(17.0);
    }
    let preview = ui.painter().layout_job(job);
    let start = rect.min + vec2(0.0, 19.0);
    let origin = start + vec2(0.0, preview.size().y.min(34.0) + 4.0);
    ui.painter_at(rect).galley(start, preview, ink);
    let style = style_label(item, view);
    let width = ui
        .painter()
        .layout_no_wrap(style.clone(), design::medium(10.0), ink)
        .size()
        .x
        + 16.0;
    let pill = Rect::from_min_size(origin, vec2(rect.width().min(width), 20.0));
    ui.painter()
        .rect_filled(pill, 10, ui.visuals().widgets.hovered.weak_bg_fill);
    design::line(
        ui,
        pill.shrink2(vec2(8.0, 0.0)),
        &style,
        design::medium(10.0),
        ink,
    );
    response.clicked()
}
