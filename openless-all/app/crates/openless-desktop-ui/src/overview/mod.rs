mod activity;
mod chart;
mod heatmap;
mod ranking;
mod recent;
mod status;

pub(crate) use openless_desktop_bridge::calendar::{
    date_string, days_in_month, days_in_year, ordinal_date, parse_date, shift_date, weekday,
};
use activity::ActivityCache;
use crate::{ui as design, Page, View};
use egui::{RichText, Vec2};
use heatmap::{grid_scale, STRIDE};
use serde_json::Value;

// --ol-ink-4 is shared by both themes on the overview dashboard.
const MUTED: egui::Color32 = egui::Color32::from_rgb(113, 113, 122);

pub(crate) struct Overview {
    period_days: usize,
    metric: usize,
    activity_cache: Option<ActivityCache>,
    copied_record: Option<(String, f64)>,
    ranking: ranking::Ranking,
}

impl Default for Overview {
    fn default() -> Self {
        Self {
            period_days: 7,
            metric: 0,
            activity_cache: None,
            copied_record: None,
            ranking: ranking::Ranking::default(),
        }
    }
}

impl Overview {
    pub(crate) fn show(&mut self, ui: &mut egui::Ui, view: &mut View<'_>) {
        if ui.input_mut(|input| input.consume_key(egui::Modifiers::COMMAND, egui::Key::R)) {
            view.actions.invalidate.extend([
                "history",
                "get_activity_stats",
                "get_activity_apps",
                "get_credentials",
            ]);
            ui.ctx().request_repaint();
        }
        view.read("get_credentials");
        view.read("get_activity_stats");
        let today = view.data("today").as_str().unwrap_or("");
        let activity_data = view.data("get_activity_stats");
        if let Some((year, _, _)) = parse_date(today) {
            self.update_activity_cache(activity_data, year, view.revision("get_activity_stats"));
        } else {
            self.activity_cache = None;
        }
        let heatmap = view.prefs()["showOverviewActivityHeatmap"] != false;
        let compact = ui.available_height() < 600.0
            || (ui.available_width() < 956.0 && ui.available_height() <= 740.0);
        let metric_height = if compact { 78.0 } else { 110.0 };
        let vertical_year = ui.available_height() >= 600.0 && ui.available_width() >= 956.0;
        // The seven cell rows and the gap under the month labels scale together.
        // Keep the heading, month text and ranking controls at their normal size.
        let grid_width = ui.available_width() - if vertical_year { 216.0 } else { 32.0 };
        let grid_height = 12.0 + 7.0 * STRIDE * grid_scale(grid_width);
        let year_height = if vertical_year {
            16.0 + 21.0 + 16.0 + grid_height + 30.0 + 52.0 + 12.0
        } else {
            let heading = if ui.available_width() <= 480.0 {
                18.0 + 12.0 + 70.0
            } else {
                38.0
            };
            12.0 + heading + 8.0 + grid_height + 8.0 + 44.0 + 12.0
        };
        let bottom = ui.next_widget_position().y + ui.available_height();
        let panel_bg = ui.visuals().panel_fill;
        let overview_scroll = egui::ScrollArea::vertical()
            .id_salt("overview-scroll")
            .auto_shrink([false, false])
            .show(ui, |ui| {
                ui.set_min_width(ui.available_width());
                ui.spacing_mut().item_spacing = Vec2::new(16.0, 8.0);
                ui.horizontal_wrapped(|ui| {
                    ui.heading(Self::text(view, "overview.title"));
                    ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                        Self::service_status(ui, view)
                    });
                });
                ui.add_space(4.0);
                let history = view.data("history");
                let history_items = history.get("items").and_then(Value::as_array);
                let reaches_today = history_items
                    .and_then(|items| items.last())
                    .and_then(|item| item["createdAt"].as_str())
                    .and_then(|stamp| stamp.get(..10))
                    .is_some_and(|date| date >= today);
                let history_ready =
                    history_items.is_some() && (!reaches_today || history["hasMore"] != true);
                if reaches_today && !history_ready {
                    view.more_history();
                }
                let history_status = if view.loading("history") {
                    Self::text(view, "common.loading")
                } else {
                    Self::text(view, "overview.historyLoadError")
                };
                let daily = history_items
                    .into_iter()
                    .flatten()
                    .filter(|item| {
                        Self::field(item, "createdAt", "created_at")
                            .and_then(Value::as_str)
                            .and_then(|timestamp| timestamp.get(..10))
                            .is_some_and(|date| date >= today)
                    })
                    .fold(
                        (0_u64, 0_u64, 0_u64),
                        |(segments, characters, duration), item| {
                            let text = Self::field(item, "finalText", "final_text")
                                .and_then(Value::as_str)
                                .unwrap_or("");
                            let milliseconds = Self::field(item, "durationMs", "duration_ms")
                                .and_then(Value::as_u64)
                                .unwrap_or(0);
                            (
                                segments + 1,
                                characters + text.chars().count() as u64,
                                duration + milliseconds,
                            )
                        },
                    );
                let total_count = history
                    .get("totalCount")
                    .and_then(Value::as_u64)
                    .or_else(|| history.get("total_count").and_then(Value::as_u64))
                    .unwrap_or_else(|| history_items.map_or(0, |items| items.len() as u64));
                let metrics = [
                    (
                        "overview.metricChars",
                        if history_ready {
                            Self::number(view, daily.1)
                        } else {
                            "—".to_owned()
                        },
                        if history_ready {
                            Self::translated(
                                view,
                                "overview.metricSegments",
                                "{{count}}",
                                &daily.0.to_string(),
                            )
                        } else {
                            history_status.clone()
                        },
                    ),
                    (
                        "overview.metricDuration",
                        if history_ready {
                            Self::duration(view, daily.2)
                        } else {
                            "—".to_owned()
                        },
                        if history_ready {
                            String::new()
                        } else {
                            history_status.clone()
                        },
                    ),
                    (
                        "overview.metricAvg",
                        if !history_ready || daily.0 == 0 {
                            "—".to_owned()
                        } else {
                            Self::duration(view, daily.2 / daily.0)
                        },
                        if !history_ready {
                            history_status.clone()
                        } else if daily.0 == 0 {
                            Self::text(view, "overview.metricNoData")
                        } else {
                            Self::text(view, "overview.metricAvgTrend")
                        },
                    ),
                    (
                        "overview.metricTotal",
                        if history_items.is_some() || history.get("totalCount").is_some() {
                            Self::number(view, total_count)
                        } else {
                            "—".to_owned()
                        },
                        if history_items.is_some() || history.get("totalCount").is_some() {
                            Self::text(view, "overview.metricTotalTrend")
                        } else {
                            history_status
                        },
                    ),
                ];
                let columns = if ui.available_width() >= 600.0 { 4 } else { 2 };
                let gap = 16.0;
                let width = (ui.available_width() - gap * (columns - 1) as f32) / columns as f32;
                for (row_index, group) in metrics.chunks(columns).enumerate() {
                    let (_, row) =
                        ui.allocate_space(egui::vec2(ui.available_width(), metric_height));
                    for (column, (label, value, hint)) in group.iter().enumerate() {
                        let area = egui::Rect::from_min_size(
                            row.min + egui::vec2(column as f32 * (width + gap), 0.0),
                            egui::vec2(width, metric_height),
                        );
                        ui.painter()
                            .rect_filled(area, 28, ui.visuals().window_fill());
                        let inset = if compact { 12.0 } else { 16.0 };
                        let inner = area.shrink2(egui::vec2(inset, 0.0));
                        let top = if compact { 16.0 } else { 25.0 };
                        let icon = ["hash", "mic", "clock", "bolt"][row_index * columns + column];
                        let muted = ui.visuals().weak_text_color();
                        crate::icons::paint(
                            ui,
                            icon,
                            inner.min + egui::vec2(6.5, top),
                            13.0,
                            muted,
                        );
                        let mut name = egui::Rect::from_min_size(
                            inner.min + egui::vec2(19.0, top - 10.0),
                            egui::vec2(inner.width() - 19.0, 20.0),
                        );
                        let clipped = design::line(
                            ui,
                            name,
                            view.t(label),
                            egui::FontId::proportional(13.0),
                            muted,
                        );
                        name = egui::Rect::from_center_size(
                            inner.center() + egui::vec2(0.0, 1.0),
                            egui::vec2(inner.width(), 30.0),
                        );
                        let clipped_value = design::line(
                            ui,
                            name,
                            value,
                            design::semibold(22.0),
                            ui.visuals().text_color(),
                        );
                        let bottom = egui::Rect::from_center_size(
                            inner.center_bottom() - egui::vec2(0.0, top),
                            egui::vec2(inner.width(), 20.0),
                        );
                        let clipped_hint = design::line(
                            ui,
                            bottom,
                            hint,
                            egui::FontId::proportional(if compact { 11.0 } else { 12.0 }),
                            MUTED,
                        );
                        if clipped || clipped_value || clipped_hint {
                            ui.interact(area, ui.scope_id().with(label), egui::Sense::hover())
                                .on_hover_text(format!("{}\n{value}\n{hint}", view.t(label)));
                        }
                    }
                }
                let reserved = if heatmap {
                    year_height + ui.spacing().item_spacing.y
                } else {
                    0.0
                };
                let panel_height = (bottom - ui.next_widget_position().y - reserved - 2.0)
                    .max(if compact { 178.0 } else { 230.0 });
                let content_width = ui.available_width();
                let wide_layout = content_width >= 600.0;
                if wide_layout {
                    let gap = ui.spacing().item_spacing.x;
                    let span = if compact { 7.0 } else { 5.0 };
                    let left_width = (content_width + gap) * span / 12.0 - gap;
                    let right_width = content_width - gap - left_width;
                    ui.horizontal_top(|row| {
                        let chart_height = row
                            .allocate_ui_with_layout(
                                Vec2::new(left_width, 0.0),
                                egui::Layout::top_down(egui::Align::Min),
                                |panel| {
                                    self.activity_chart(panel, view, today, panel_height, compact)
                                },
                            )
                            .inner;
                        row.allocate_ui_with_layout(
                            Vec2::new(right_width, 0.0),
                            egui::Layout::top_down(egui::Align::Min),
                            |panel| self.recent(panel, view, chart_height),
                        );
                    });
                } else {
                    self.activity_chart(ui, view, today, panel_height, compact);
                    ui.add_space(8.0);
                    self.recent(ui, view, 250.0);
                }
                if heatmap {
                    self.heatmap(ui, view, today, vertical_year, year_height);
                }
            });
        design::scroll_fade_masks(ui, &overview_scroll, panel_bg, 22.0);
    }
}

fn retry(ui: &mut egui::Ui, view: &mut View<'_>, key: &'static str) {
    if !view.loading(key) && ui.button(view.t("emptyStates.tryAgain")).clicked() {
        view.actions.invalidate.push(key);
        ui.ctx().request_repaint();
    }
}

pub(crate) fn decimal(value: f64, locale: &str) -> String {
    let value = format!("{value:.1}");
    if matches!(locale, "es" | "fr" | "de") {
        value.replace('.', ",")
    } else {
        value
    }
}

pub(crate) fn local_date(date: &str, locale: &str, full: bool) -> String {
    let Some((year, month, day)) = parse_date(date) else {
        return date.to_owned();
    };
    let day_first = matches!(locale, "es" | "fr" | "de");
    let separator = if matches!(locale, "de" | "ko") {
        "."
    } else {
        "/"
    };
    let short = if day_first {
        format!("{day:02}{separator}{month:02}")
    } else {
        format!("{month:02}{separator}{day:02}")
    };
    if !full {
        short
    } else if day_first || locale == "en" {
        format!("{short}{separator}{year}")
    } else {
        format!("{year}{separator}{short}")
    }
}

pub(crate) fn shortcut_hint(ui: &mut egui::Ui, view: &mut View<'_>, notes: bool) {
    let binding = &view.prefs()[if notes {
        "quickNoteHotkey"
    } else {
        "dictationHotkey"
    }];
    let keys = binding["modifiers"]
        .as_array()
        .into_iter()
        .flatten()
        .filter_map(Value::as_str)
        .chain(binding["primary"].as_str())
        .filter(|key| !key.is_empty() && *key != "ModifierChord")
        .collect::<Vec<_>>()
        .join(" + ");
    if !keys.is_empty() {
        let name = view.t(if notes {
            "settings.shortcuts.quickNote"
        } else {
            "settings.shortcuts.startStop"
        });
        ui.label(format!("{name} · {keys}"));
    }
    if ui
        .button(view.t("shell.footer.settings"))
        .on_hover_text(view.t("modal.sections.shortcuts"))
        .clicked()
    {
        view.navigate(Page::Settings);
    }
}
