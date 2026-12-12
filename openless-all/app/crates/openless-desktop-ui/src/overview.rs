use crate::{Page, View};
use egui::{RichText, Stroke, Vec2};
use serde_json::Value;

pub(crate) struct Overview {
    period_days: usize,
    metric: usize,
    activity_cache: Option<ActivityCache>,
}

struct ActivityCache {
    revision: u64,
    days: std::collections::BTreeMap<String, (u64, u64, u64)>,
    year: i32,
    year_dates: Vec<String>,
    year_counts: Vec<u64>,
    year_total: u64,
    year_peak: u64,
    year_active: u64,
}

impl Default for Overview {
    fn default() -> Self {
        Self {
            period_days: 7,
            metric: 0,
            activity_cache: None,
        }
    }
}

impl Overview {
    fn text(view: &View<'_>, key: &'static str) -> String {
        view.t(key).to_owned()
    }

    fn translated(view: &View<'_>, key: &'static str, name: &str, value: &str) -> String {
        view.t(key).replace(name, value)
    }

    fn number(value: u64) -> String {
        let digits = value.to_string();
        let mut output = String::with_capacity(digits.len() + digits.len() / 3);
        for (index, character) in digits.chars().enumerate() {
            if index > 0 && (digits.len() - index) % 3 == 0 {
                output.push(',');
            }
            output.push(character);
        }
        output
    }

    fn duration(view: &View<'_>, milliseconds: u64) -> String {
        if milliseconds == 0 {
            return "—".to_owned();
        }
        let seconds = milliseconds / 1000;
        if seconds < 60 {
            return Self::translated(
                view,
                "common.durationSeconds",
                "{{value}}",
                &format!("{}.{:01}", seconds, milliseconds % 1000 / 100),
            );
        }
        format!("{}:{:02}", seconds / 60, seconds % 60)
    }

    fn period_value(view: &View<'_>, value: u64, metric: usize) -> String {
        if metric != 2 {
            return Self::number(value);
        }
        if value == 0 {
            return "0".to_owned();
        }
        let seconds = value.saturating_add(500) / 1000;
        if seconds < 60 {
            return Self::translated(
                view,
                "common.durationSeconds",
                "{{value}}",
                &Self::number(seconds),
            );
        }
        let minutes = seconds / 60;
        if minutes < 60 {
            return Self::translated(
                view,
                "overview.period.minutes",
                "{{value}}",
                &Self::number(minutes),
            );
        }
        let hours = minutes / 60;
        let remaining_minutes = minutes % 60;
        view.t("overview.period.hoursMinutes")
            .replace("{{hours}}", &Self::number(hours))
            .replace("{{minutes}}", &Self::number(remaining_minutes))
    }

    fn card_frame<R>(ui: &mut egui::Ui, add_contents: impl FnOnce(&mut egui::Ui) -> R) -> R {
        egui::Frame::group(ui.style())
            .fill(ui.visuals().window_fill())
            .stroke(Stroke::new(
                1.0,
                ui.visuals().widgets.noninteractive.bg_stroke.color,
            ))
            .inner_margin(12.0)
            .corner_radius(egui::CornerRadius::same(22))
            .show(ui, add_contents)
            .inner
    }

    fn field<'a>(value: &'a Value, camel: &str, snake: &str) -> Option<&'a Value> {
        value.get(camel).or_else(|| value.get(snake))
    }

    fn activity_values(&self, date: &str) -> (u64, u64, u64) {
        self.activity_cache
            .as_ref()
            .and_then(|cache| cache.days.get(date).copied())
            .unwrap_or((0, 0, 0))
    }

    fn update_activity_cache(&mut self, source: &Value, year: i32, revision: u64) {
        if self
            .activity_cache
            .as_ref()
            .is_some_and(|cache| cache.revision == revision && cache.year == year)
        {
            return;
        }
        let Some(entries) = source.as_array() else {
            self.activity_cache = None;
            return;
        };
        let mut days = std::collections::BTreeMap::new();
        for entry in entries {
            let Some(date) = Self::field(entry, "date", "date").and_then(Value::as_str) else {
                continue;
            };
            days.insert(
                date.to_owned(),
                (
                    Self::field(entry, "count", "count")
                        .and_then(Value::as_u64)
                        .unwrap_or(0),
                    Self::field(entry, "chars", "chars")
                        .and_then(Value::as_u64)
                        .unwrap_or(0),
                    Self::field(entry, "durationMs", "duration_ms")
                        .and_then(Value::as_u64)
                        .unwrap_or(0),
                ),
            );
        }
        let year_dates = (0..days_in_year(year))
            .filter_map(|index| ordinal_date(year, index))
            .map(date_string)
            .collect::<Vec<_>>();
        let year_counts = year_dates
            .iter()
            .map(|date| days.get(date).map_or(0, |values| values.0))
            .collect::<Vec<_>>();
        let year_total = year_counts.iter().sum();
        let year_peak = year_counts.iter().copied().max().unwrap_or(0);
        let year_active = year_counts.iter().filter(|count| **count > 0).count() as u64;
        self.activity_cache = Some(ActivityCache {
            revision,
            days,
            year,
            year_dates,
            year_counts,
            year_total,
            year_peak,
            year_active,
        });
    }

    fn activity_chart(&mut self, ui: &mut egui::Ui, view: &mut View<'_>, today: &str) {
        Self::card_frame(ui, |ui| {
            ui.horizontal_wrapped(|ui| {
                for (days, key) in [
                    (7, "overview.period.last7Days"),
                    (30, "overview.period.last30Days"),
                ] {
                    if ui
                        .selectable_label(self.period_days == days, Self::text(view, key))
                        .clicked()
                    {
                        self.period_days = days;
                    }
                }
                ui.separator();
                for (index, key) in [
                    "overview.metricName.count",
                    "overview.metricName.chars",
                    "overview.metricName.duration",
                ]
                .into_iter()
                .enumerate()
                {
                    if ui
                        .selectable_label(self.metric == index, Self::text(view, key))
                        .clicked()
                    {
                        self.metric = index;
                    }
                }
            });

            if self.activity_cache.is_none() {
                let message = if view.loading("get_activity_stats") {
                    Self::text(view, "common.loading")
                } else {
                    Self::text(view, "overview.activityLoadError")
                };
                ui.label(message);
                return;
            }
            let mut bars = Vec::with_capacity(self.period_days);
            let Some((year, month, day)) = parse_date(today) else {
                ui.label(Self::text(view, "overview.activityLoadError"));
                return;
            };
            for offset in (0..self.period_days).rev() {
                let Some(date) = shift_date(year, month, day, -(offset as i32)) else {
                    continue;
                };
                let key = date_string(date);
                let (count, chars, duration) = self.activity_values(&key);
                let value = match self.metric {
                    0 => count,
                    1 => chars,
                    _ => duration,
                };
                bars.push((key, value));
            }
            let total = bars.iter().map(|(_, value)| value).sum::<u64>();
            let tallest = bars
                .iter()
                .map(|(_, value)| *value)
                .max()
                .unwrap_or(0)
                .max(1);
            let average = total as f64 / self.period_days as f64;
            ui.horizontal(|ui| {
                ui.label(
                    RichText::new(Self::period_value(view, total, self.metric))
                        .size(24.0)
                        .strong(),
                );
                let average_label = Self::period_value(view, average.round() as u64, self.metric);
                ui.label(
                    RichText::new(Self::translated(
                        view,
                        "overview.period.dailyAverage",
                        "{{value}}",
                        &average_label,
                    ))
                    .weak(),
                );
            });
            let desired_width = ui.available_width().max(1.0);
            let bar_width = (desired_width / bars.len().max(1) as f32 * 0.58).clamp(1.0, 18.0);
            let chart_height = if desired_width >= 500.0 { 250.0 } else { 190.0 };
            let (rect, _) = ui.allocate_exact_size(
                Vec2::new(desired_width, chart_height + 22.0),
                egui::Sense::hover(),
            );
            let painter = ui.painter_at(rect);
            let baseline = rect.bottom() - 18.0;
            let chart_top = rect.top() + 4.0;
            painter.line_segment(
                [
                    egui::pos2(rect.left(), baseline),
                    egui::pos2(rect.right(), baseline),
                ],
                Stroke::new(1.0, ui.visuals().widgets.noninteractive.bg_stroke.color),
            );
            let gap = (rect.width() - bar_width * bars.len() as f32) / bars.len().max(1) as f32;
            for (index, (date, value)) in bars.iter().enumerate() {
                let height = (baseline - chart_top) * (*value as f32 / tallest as f32);
                let left = rect.left() + index as f32 * (bar_width + gap) + gap / 2.0;
                let bar = egui::Rect::from_min_max(
                    egui::pos2(left, baseline - height),
                    egui::pos2(left + bar_width, baseline),
                );
                painter.rect_filled(bar, 3.0, ui.visuals().selection.bg_fill);
                if index == 0 || index + 1 == bars.len() || index % 7 == 0 {
                    painter.text(
                        egui::pos2(left + bar_width / 2.0, rect.bottom() - 7.0),
                        egui::Align2::CENTER_CENTER,
                        date.get(5..).unwrap_or(date),
                        egui::FontId::proportional(9.0),
                        ui.visuals().weak_text_color(),
                    );
                }
            }
        });
    }

    fn heatmap(&self, ui: &mut egui::Ui, view: &mut View<'_>, today: &str) {
        let Some((year, _, _)) = parse_date(today) else {
            return;
        };
        let Some(activity) = self.activity_cache.as_ref() else {
            ui.label(if view.loading("get_activity_stats") {
                Self::text(view, "common.loading")
            } else {
                Self::text(view, "overview.activityLoadError")
            });
            return;
        };
        Self::card_frame(ui, |ui| {
            ui.horizontal_wrapped(|ui| {
                let heading = Self::translated(
                    view,
                    "overview.activityCount",
                    "{{count}}",
                    &Self::number(activity.year_total),
                );
                ui.label(RichText::new(format!("{heading} · {year}")).strong());
                ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                    for (label, value) in [
                        (
                            "overview.activityDailyAverage",
                            format!(
                                "{:.1}",
                                activity.year_total as f64 / days_in_year(year) as f64
                            ),
                        ),
                        ("overview.activityPeakDay", Self::number(activity.year_peak)),
                        (
                            "overview.activityActiveDays",
                            Self::number(activity.year_active),
                        ),
                    ] {
                        ui.vertical(|ui| {
                            ui.label(RichText::new(value).strong());
                            ui.label(RichText::new(Self::text(view, label)).small().weak());
                        });
                    }
                    ui.label(Self::text(view, "overview.activityYearTitle"));
                });
            });
            let start_weekday = weekday(year, 1, 1) as usize;
            let total_cells = start_weekday + days_in_year(year);
            let columns = total_cells.div_ceil(7);
            let width = ui.available_width();
            let stride = (width / columns as f32).clamp(3.0, 14.0);
            let side = (stride - 2.0).max(1.0);
            let (bounds, response) =
                ui.allocate_exact_size(Vec2::new(width, stride * 7.0), egui::Sense::hover());
            if ui.is_rect_visible(bounds) {
                let origin = bounds.min + egui::vec2((width - stride * columns as f32) * 0.5, 0.0);
                let accent = ui.visuals().selection.bg_fill;
                let palette = [
                    ui.visuals().faint_bg_color,
                    accent.gamma_multiply(0.3),
                    accent.gamma_multiply(0.52),
                    accent.gamma_multiply(0.76),
                    accent,
                ];
                let pointer = response.hover_pos();
                let mut hovered = None;
                for (day, &count) in activity.year_counts.iter().enumerate() {
                    let index = day + start_weekday;
                    let position =
                        origin + egui::vec2((index / 7) as f32, (index % 7) as f32) * stride;
                    let cell = egui::Rect::from_min_size(position, Vec2::splat(side));
                    let level = (count * 4).div_ceil(activity.year_peak.max(1)).min(4) as usize;
                    ui.painter().rect_filled(cell, 2.0, palette[level]);
                    if pointer.is_some_and(|point| cell.contains(point)) {
                        hovered = Some((day, count));
                    }
                }
                if let Some((day, count)) = hovered {
                    let label = Self::translated(
                        view,
                        "overview.activityCount",
                        "{{count}}",
                        &Self::number(count),
                    );
                    response.on_hover_text(format!("{} · {label}", activity.year_dates[day]));
                }
            }
            egui::CollapsingHeader::new(view.t("overview.activityAppsLabel")).show(ui, |ui| {
                view.query(
                    "get_activity_apps",
                    "get_activity_apps",
                    serde_json::json!({"year":year}),
                );
                for app in view
                    .data("get_activity_apps")
                    .as_array()
                    .into_iter()
                    .flatten()
                    .take(5)
                {
                    if let (Some(name), Some(count)) = (app[0].as_str(), app[1].as_u64()) {
                        ui.horizontal_wrapped(|ui| {
                            ui.label(name);
                            ui.weak(Self::number(count));
                        });
                    }
                }
            });
        });
    }

    fn recent(&self, ui: &mut egui::Ui, view: &mut View<'_>, wide: bool) {
        let history = view.data("history");
        let items = history.get("items").and_then(Value::as_array);
        let loading = view.loading("history");
        Self::card_frame(ui, |ui| {
            ui.horizontal(|ui| {
                ui.label(RichText::new(Self::text(view, "overview.recentTitle")).strong());
                if ui.button(Self::text(view, "overview.recentAll")).clicked() {
                    view.navigate(Page::History);
                }
            });
            if loading && items.is_none() {
                ui.label(Self::text(view, "common.loading"));
                return;
            }
            let Some(items) = items else {
                ui.label(Self::text(view, "overview.recentLoadFailed"));
                return;
            };
            if items.is_empty() {
                ui.label(Self::text(view, "overview.recentEmptyHint"));
                return;
            }
            let modes = ["raw", "light", "structured", "formal"];
            egui::ScrollArea::vertical()
                .max_height(if wide { 340.0 } else { 280.0 })
                .show_rows(ui, 76.0, items.len(), |ui, visible_rows| {
                    for index in visible_rows {
                        let item = &items[index];
                        let timestamp = Self::field(item, "createdAt", "created_at")
                            .and_then(Value::as_str)
                            .unwrap_or("");
                        let time = timestamp.get(11..16).unwrap_or(timestamp);
                        let text = Self::field(item, "finalText", "final_text")
                            .and_then(Value::as_str)
                            .unwrap_or("");
                        let duration = Self::field(item, "durationMs", "duration_ms")
                            .and_then(Value::as_u64)
                            .map(|value| Self::duration(view, value))
                            .unwrap_or_else(|| "—".to_owned());
                        let mode = Self::field(item, "mode", "mode")
                            .and_then(Value::as_str)
                            .and_then(|mode| modes.iter().find(|candidate| **candidate == mode))
                            .copied()
                            .unwrap_or("raw");
                        ui.horizontal_top(|ui| {
                            ui.vertical(|ui| {
                                ui.label(RichText::new(time).small().weak());
                                ui.label(
                                    RichText::new(Self::text(
                                        view,
                                        match mode {
                                            "raw" => "style.modes.raw.name",
                                            "light" => "style.modes.light.name",
                                            "structured" => "style.modes.structured.name",
                                            _ => "style.modes.formal.name",
                                        },
                                    ))
                                    .small(),
                                );
                            });
                            ui.add_space(8.0);
                            ui.add(
                                egui::Label::new(text.lines().next().unwrap_or(text)).truncate(),
                            );
                            ui.with_layout(egui::Layout::right_to_left(egui::Align::Min), |ui| {
                                ui.label(RichText::new(duration).small().weak());
                            });
                        });
                        ui.separator();
                    }
                });
            if wide {
                ui.set_min_height(340.0);
            }
        });
    }
}

impl Overview {
    pub(crate) fn show(&mut self, ui: &mut egui::Ui, view: &mut View<'_>) {
        view.read("get_activity_stats");
        let today = view.data("today").as_str().unwrap_or("");
        let activity_data = view.data("get_activity_stats");
        if let Some((year, _, _)) = parse_date(today) {
            self.update_activity_cache(activity_data, year, view.revision("get_activity_stats"));
        } else {
            self.activity_cache = None;
        }
        egui::ScrollArea::vertical()
            .auto_shrink([false, false])
            .show(ui, |ui| {
                ui.set_min_width(ui.available_width());
                ui.heading(Self::text(view, "overview.title"));
                ui.add_space(8.0);
                let activity_ready = activity_data.is_array();
                let activity_status = if view.loading("get_activity_stats") {
                    Self::text(view, "common.loading")
                } else {
                    Self::text(view, "overview.activityLoadError")
                };
                let daily = self.activity_values(today);
                let history = view.data("history");
                let history_items = history.get("items").and_then(Value::as_array);
                let history_status = if view.loading("history") {
                    Self::text(view, "common.loading")
                } else {
                    Self::text(view, "overview.historyLoadError")
                };
                let total_count = history
                    .get("totalCount")
                    .and_then(Value::as_u64)
                    .or_else(|| history.get("total_count").and_then(Value::as_u64))
                    .unwrap_or_else(|| history_items.map_or(0, |items| items.len() as u64));
                let metrics = [
                    (
                        "overview.metricChars",
                        if activity_ready {
                            Self::number(daily.1)
                        } else {
                            "—".to_owned()
                        },
                        if activity_ready {
                            Self::translated(
                                view,
                                "overview.metricSegments",
                                "{{count}}",
                                &daily.0.to_string(),
                            )
                        } else {
                            activity_status.clone()
                        },
                    ),
                    (
                        "overview.metricDuration",
                        if activity_ready {
                            Self::duration(view, daily.2)
                        } else {
                            "—".to_owned()
                        },
                        String::new(),
                    ),
                    (
                        "overview.metricAvg",
                        if !activity_ready || daily.0 == 0 {
                            "—".to_owned()
                        } else {
                            Self::duration(view, daily.2 / daily.0)
                        },
                        if !activity_ready {
                            activity_status.clone()
                        } else if daily.0 == 0 {
                            Self::text(view, "overview.metricNoData")
                        } else {
                            Self::text(view, "overview.metricAvgTrend")
                        },
                    ),
                    (
                        "overview.metricTotal",
                        if history_items.is_some() || history.get("totalCount").is_some() {
                            Self::number(total_count)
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
                let columns = if ui.available_width() >= 760.0 {
                    4
                } else if ui.available_width() >= 380.0 {
                    2
                } else {
                    1
                };
                let grid_width = ui.available_width();
                let card_content_width = ((grid_width - 8.0 * (columns - 1) as f32)
                    / columns as f32
                    - 2.0 * (12.0 + 1.0))
                    .max(0.0);
                egui::Grid::new("overview_metrics")
                    .num_columns(columns)
                    .min_col_width(card_content_width + 26.0)
                    .max_col_width(card_content_width + 26.0)
                    .spacing(Vec2::new(8.0, 8.0))
                    .show(ui, |ui| {
                        for (index, (label, value, hint)) in metrics.into_iter().enumerate() {
                            Self::card_frame(ui, |ui| {
                                ui.set_width(card_content_width);
                                ui.label(RichText::new(Self::text(view, label)).small().weak());
                                ui.add_space(5.0);
                                ui.label(RichText::new(value).size(21.0).strong());
                                ui.label(RichText::new(hint).small().weak());
                            });
                            if (index + 1) % columns == 0 {
                                ui.end_row();
                            }
                        }
                    });
                ui.add_space(8.0);
                let content_width = ui.available_width();
                let wide_layout = content_width >= 780.0;
                if wide_layout {
                    let gap = ui.spacing().item_spacing.x;
                    let left_width = (content_width - gap) * 7.0 / 12.0;
                    let right_width = content_width - gap - left_width;
                    ui.horizontal(|row| {
                        row.allocate_ui_with_layout(
                            Vec2::new(left_width, 0.0),
                            egui::Layout::top_down(egui::Align::Min),
                            |panel| self.activity_chart(panel, view, today),
                        );
                        row.allocate_ui_with_layout(
                            Vec2::new(right_width, 0.0),
                            egui::Layout::top_down(egui::Align::Min),
                            |panel| self.recent(panel, view, true),
                        );
                    });
                } else {
                    self.activity_chart(ui, view, today);
                    ui.add_space(8.0);
                    self.recent(ui, view, false);
                }
                ui.add_space(8.0);
                if view.prefs()["showOverviewActivityHeatmap"] != false {
                    self.heatmap(ui, view, today);
                }
            });
    }
}

fn parse_date(date: &str) -> Option<(i32, u32, u32)> {
    let mut parts = date.split('-');
    Some((
        parts.next()?.parse().ok()?,
        parts.next()?.parse().ok()?,
        parts.next()?.parse().ok()?,
    ))
}

fn date_string((year, month, day): (i32, u32, u32)) -> String {
    format!("{year:04}-{month:02}-{day:02}")
}

fn is_leap(year: i32) -> bool {
    year % 4 == 0 && (year % 100 != 0 || year % 400 == 0)
}

fn days_in_year(year: i32) -> usize {
    if is_leap(year) {
        366
    } else {
        365
    }
}

fn days_in_month(year: i32, month: u32) -> u32 {
    match month {
        2 if is_leap(year) => 29,
        2 => 28,
        4 | 6 | 9 | 11 => 30,
        _ => 31,
    }
}

fn shift_date(mut year: i32, mut month: u32, mut day: u32, offset: i32) -> Option<(i32, u32, u32)> {
    for _ in 0..offset.unsigned_abs() {
        if offset < 0 {
            if day > 1 {
                day -= 1;
            } else if month > 1 {
                month -= 1;
                day = days_in_month(year, month);
            } else {
                year -= 1;
                month = 12;
                day = 31;
            }
        } else if day < days_in_month(year, month) {
            day += 1;
        } else if month < 12 {
            month += 1;
            day = 1;
        } else {
            year += 1;
            month = 1;
            day = 1;
        }
    }
    Some((year, month, day))
}

fn weekday(year: i32, month: u32, day: u32) -> u32 {
    let offsets = [0, 3, 2, 5, 0, 3, 5, 1, 4, 6, 2, 4];
    let adjusted_year = if month < 3 { year - 1 } else { year };
    (adjusted_year + adjusted_year / 4 - adjusted_year / 100
        + adjusted_year / 400
        + offsets[(month - 1) as usize]
        + day as i32) as u32
        % 7
}

fn ordinal_date(year: i32, ordinal: usize) -> Option<(i32, u32, u32)> {
    let mut remaining = ordinal;
    for month in 1..=12 {
        let length = days_in_month(year, month) as usize;
        if remaining < length {
            return Some((year, month, remaining as u32 + 1));
        }
        remaining -= length;
    }
    None
}
