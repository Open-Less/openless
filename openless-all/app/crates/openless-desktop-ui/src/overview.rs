use crate::{ui as design, Page, View};
use egui::{RichText, Vec2};
use serde_json::Value;

mod ranking;

// --ol-ink-4 is shared by both themes on the overview dashboard.
const MUTED: egui::Color32 = egui::Color32::from_rgb(113, 113, 122);
const YEAR_COLUMNS: usize = 53;
const CELL: f32 = 11.0;
const CELL_GAP: f32 = 3.0;
const STRIDE: f32 = CELL + CELL_GAP;
const GRID_WIDTH: f32 = YEAR_COLUMNS as f32 * STRIDE - CELL_GAP;

fn grid_scale(width: f32) -> f32 {
    ((width - 1.0) / GRID_WIDTH).clamp(0.44, 1.0)
}

pub(crate) struct Overview {
    period_days: usize,
    metric: usize,
    activity_cache: Option<ActivityCache>,
    copied_record: Option<(String, f64)>,
    ranking: ranking::Ranking,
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
            copied_record: None,
            ranking: ranking::Ranking::default(),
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

    fn number(view: &View<'_>, value: u64) -> String {
        let digits = value.to_string();
        let mut output = String::with_capacity(digits.len() + digits.len() / 3);
        for (index, character) in digits.chars().enumerate() {
            if index > 0 && (digits.len() - index) % 3 == 0 {
                output.push(match view.locale {
                    "fr" => '\u{202f}',
                    "es" | "de" => '.',
                    _ => ',',
                });
            }
            output.push(character);
        }
        output
    }

    fn duration(view: &View<'_>, milliseconds: u64) -> String {
        if milliseconds < 60_000 {
            return crate::history::presentation::format_duration(view, milliseconds);
        }
        format!("{}:{:02}", milliseconds / 60_000, milliseconds / 1000 % 60)
    }

    fn period_value(view: &View<'_>, value: u64, metric: usize) -> String {
        if metric != 2 {
            return Self::number(view, value);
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
                &Self::number(view, seconds),
            );
        }
        let minutes = seconds / 60;
        if minutes < 60 {
            return Self::translated(
                view,
                "overview.period.minutes",
                "{{value}}",
                &Self::number(view, minutes),
            );
        }
        let hours = minutes / 60;
        let remaining_minutes = minutes % 60;
        view.t("overview.period.hoursMinutes")
            .replace("{{hours}}", &Self::number(view, hours))
            .replace("{{minutes}}", &Self::number(view, remaining_minutes))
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

    fn activity_chart(
        &mut self,
        ui: &mut egui::Ui,
        view: &mut View<'_>,
        today: &str,
        panel_height: f32,
        compact: bool,
    ) -> f32 {
        let padding = if compact { 8 } else { 16 };
        design::panel(ui)
            .inner_margin(padding)
            .corner_radius(28)
            .show(ui, |ui| {
                ui.set_width(ui.available_width());
                ui.spacing_mut().item_spacing.y = if compact { 4.0 } else { 12.0 };
                let content_top = ui.next_widget_position().y;
                let content_height = panel_height - padding as f32 * 2.0;
                ui.set_min_height(content_height);
                let period = [
                    (7, "overview.period.last7Days"),
                    (30, "overview.period.last30Days"),
                ];
                let metric = [
                    (0, "overview.metricName.count"),
                    (1, "overview.metricName.chars"),
                    (2, "overview.metricName.duration"),
                ];
                // Each segment has 8 points of horizontal padding on both sides.
                // Four-point gaps and the frame insets add one more gap than options.
                let group_width = |keys: &[(usize, &'static str)]| {
                    keys.iter()
                        .map(|(_, key)| {
                            ui.painter()
                                .layout_no_wrap(
                                    view.t(key).to_owned(),
                                    design::medium(12.0),
                                    ui.visuals().text_color(),
                                )
                                .size()
                                .x
                                + 16.0
                        })
                        .sum::<f32>()
                        + 4.0 * (keys.len() + 1) as f32
                };
                let gap = ui.available_width() - group_width(&period) - group_width(&metric);
                let group =
                    |ui: &mut egui::Ui, current: &mut usize, choices: &[(usize, &'static str)]| {
                        design::segments(ui, |ui| {
                            for &(value, key) in choices {
                                if design::segment(ui, *current == value, view.t(key)).clicked() {
                                    *current = value;
                                }
                            }
                        });
                    };
                let minimum_gap = if compact { 4.0 } else { 8.0 };
                if gap >= minimum_gap {
                    ui.horizontal_top(|ui| {
                        // Leave room for the shared buttons to snap to physical pixels.
                        ui.spacing_mut().item_spacing.x = (gap - 1.0).max(minimum_gap);
                        group(ui, &mut self.period_days, &period);
                        group(ui, &mut self.metric, &metric);
                    });
                } else {
                    group(ui, &mut self.period_days, &period);
                    group(ui, &mut self.metric, &metric);
                }

                if self.activity_cache.is_none() {
                    let message = if view.loading("get_activity_stats") {
                        Self::text(view, "common.loading")
                    } else {
                        Self::text(view, "overview.activityLoadError")
                    };
                    ui.label(message);
                    retry(ui, view, "get_activity_stats");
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
                let average_label = Self::period_value(view, average.round() as u64, self.metric);
                let sum = Self::period_value(view, total, self.metric);
                let average = Self::translated(
                    view,
                    "overview.period.dailyAverage",
                    "{{value}}",
                    &average_label,
                );
                let size = if compact { 22.0 } else { 26.0 };
                let sum_font = design::semibold(size);
                let average_font = egui::FontId::proportional(12.0);
                let ink = ui.visuals().text_color();
                let sum_width = ui
                    .painter()
                    .layout_no_wrap(sum.clone(), sum_font.clone(), ink)
                    .size()
                    .x;
                let average_width = ui
                    .painter()
                    .layout_no_wrap(average.clone(), average_font.clone(), MUTED)
                    .size()
                    .x;
                let desired_width = ui.available_width().max(1.0);
                let inline = compact && sum_width + 10.0 + average_width <= desired_width;
                let line_height = size * 1.1;
                let summary_height = if inline {
                    line_height
                } else {
                    line_height + 5.0 + 18.0
                };
                let (_, summary) = ui.allocate_space(egui::vec2(desired_width, summary_height));
                let sum_rect =
                    egui::Rect::from_min_size(summary.min, egui::vec2(desired_width, line_height));
                let average_rect = if inline {
                    egui::Rect::from_min_size(
                        summary.min + egui::vec2(sum_width + 10.0, line_height - 18.0),
                        egui::vec2(desired_width - sum_width - 10.0, 18.0),
                    )
                } else {
                    egui::Rect::from_min_size(
                        summary.left_bottom() - egui::vec2(0.0, 18.0),
                        egui::vec2(desired_width, 18.0),
                    )
                };
                let clipped = design::line(ui, sum_rect, &sum, sum_font, ink);
                if design::line(ui, average_rect, &average, average_font, MUTED) || clipped {
                    ui.interact(
                        summary,
                        ui.scope_id().with("period-summary"),
                        egui::Sense::hover(),
                    )
                    .on_hover_text(format!("{sum} · {average}"));
                }
                let dense = self.period_days > 7;
                let gap = if dense { 2.0 } else { 4.0 };
                let bar_width = ((desired_width + gap) / bars.len().max(1) as f32 - gap).max(1.0);
                let chart_height =
                    (content_height - (ui.next_widget_position().y - content_top)).max(80.0);
                let (rect, _) = ui.allocate_exact_size(
                    Vec2::new(desired_width, chart_height),
                    egui::Sense::hover(),
                );
                let painter = ui.painter_at(rect);
                let baseline = rect.bottom() - if compact { 18.5 } else { 22.5 };
                let chart_top = rect.top() + if dense { 0.0 } else { 18.0 };
                if total == 0 {
                    painter.text(
                        egui::pos2(rect.center().x, (chart_top + baseline) * 0.5),
                        egui::Align2::CENTER_CENTER,
                        Self::text(view, "overview.metricNoData"),
                        egui::FontId::proportional(14.0),
                        ui.visuals().weak_text_color(),
                    );
                }
                for (index, (date, value)) in bars.iter().enumerate() {
                    let height =
                        ((baseline - chart_top) * (*value as f32 / tallest as f32)).max(2.0);
                    let left = rect.left() + index as f32 * (bar_width + gap);
                    let bar = egui::Rect::from_min_max(
                        egui::pos2(left, baseline - height),
                        egui::pos2(left + bar_width, baseline),
                    );
                    let today = index + 1 == bars.len();
                    let color = if today {
                        ui.visuals().hyperlink_color
                    } else {
                        MUTED
                    };
                    let opacity = if *value == 0 {
                        0.15
                    } else if today {
                        1.0
                    } else {
                        0.85
                    };
                    painter.rect_filled(
                        bar,
                        if dense { 2.0 } else { 4.0 },
                        color.gamma_multiply(opacity),
                    );
                    if !dense {
                        let label = Self::period_value(view, *value, self.metric);
                        let font = if today {
                            design::semibold(9.5)
                        } else {
                            egui::FontId::proportional(9.5)
                        };
                        let mut layout =
                            egui::text::LayoutJob::simple_singleline(label, font, color);
                        layout.wrap.max_width = bar_width;
                        layout.wrap.max_rows = 1;
                        layout.wrap.break_anywhere = true;
                        let galley = painter.layout_job(layout);
                        let center = egui::pos2(bar.center().x, rect.top() + 7.0);
                        painter.galley(center - galley.size() / 2.0, galley, color);
                    }
                    let hover_rect = egui::Rect::from_min_max(
                        egui::pos2(left.max(rect.left()), rect.top()),
                        egui::pos2(bar.right().min(rect.right()), baseline),
                    );
                    ui.interact(
                        hover_rect,
                        ui.scope_id().with(("activity_day", date)),
                        egui::Sense::hover(),
                    )
                    .on_hover_text(format!(
                        "{} · {}",
                        local_date(date, view.locale, true),
                        Self::period_value(view, *value, self.metric)
                    ));
                    if self.period_days == 7
                        || index == 0
                        || index + 1 == bars.len()
                        || index == bars.len().saturating_sub(1) / 2
                    {
                        let label = if self.period_days == 7 {
                            let names = [
                                "overview.weekDays.0",
                                "overview.weekDays.1",
                                "overview.weekDays.2",
                                "overview.weekDays.3",
                                "overview.weekDays.4",
                                "overview.weekDays.5",
                                "overview.weekDays.6",
                            ];
                            parse_date(date)
                                .map(|(year, month, day)| {
                                    Self::text(view, names[weekday(year, month, day) as usize])
                                })
                                .unwrap_or_else(|| date.clone())
                        } else {
                            local_date(date, view.locale, false)
                        };
                        let (x, align) = if !dense {
                            (bar.center().x, egui::Align2::CENTER_CENTER)
                        } else if index == 0 {
                            (rect.left(), egui::Align2::LEFT_CENTER)
                        } else if today {
                            (rect.right(), egui::Align2::RIGHT_CENTER)
                        } else {
                            (rect.center().x, egui::Align2::CENTER_CENTER)
                        };
                        painter.text(
                            egui::pos2(x, rect.bottom() - 7.0),
                            align,
                            label,
                            egui::FontId::proportional(10.0),
                            MUTED,
                        );
                    }
                }
            })
            .response
            .rect
            .height()
    }

    fn heatmap(
        &mut self,
        ui: &mut egui::Ui,
        view: &mut View<'_>,
        today: &str,
        vertical: bool,
        height: f32,
    ) {
        let Some((year, _, _)) = parse_date(today) else {
            return;
        };
        let Some(activity) = self.activity_cache.as_ref() else {
            ui.label(if view.loading("get_activity_stats") {
                Self::text(view, "common.loading")
            } else {
                Self::text(view, "overview.activityLoadError")
            });
            retry(ui, view, "get_activity_stats");
            return;
        };
        let width = ui.available_width();
        let stacked = width <= 480.0;
        self.ranking.refresh(ui, view, year);
        let extra = self.ranking.extra_height();
        let (_, area) = ui.allocate_space(egui::vec2(width, height + extra));
        ui.painter()
            .rect_filled(area, 28, ui.visuals().window_fill());
        ui.painter().rect_stroke(
            area,
            28,
            ui.visuals().window_stroke,
            egui::StrokeKind::Inside,
        );
        let mut grid = area.shrink(16.0);
        if !vertical {
            grid.min.y = area.top() + 12.0;
        }
        let mut heading = grid;
        let mut summary = grid;
        let mut ranking = area.shrink(12.0);
        ranking.min.y = ranking.bottom() - extra - if vertical { 52.0 } else { 44.0 };
        if vertical {
            grid.max.x = area.right() - 200.0;
            ranking.max.x = grid.right() + 4.0;
            summary.min.x = grid.right() + 16.0;
            summary.max.y -= extra;
            heading.max.x = grid.right();
            heading.set_height(21.0);
            grid.min.y = heading.bottom() + 16.0;
        } else if stacked {
            heading.set_height(18.0);
            summary.min.y = heading.bottom() + 12.0;
            summary.set_height(70.0);
            grid.min.y = summary.bottom() + 8.0;
        } else {
            heading.set_height(38.0);
            let summary_width = if view.locale.starts_with("zh") {
                201.0
            } else {
                300.0
            };
            summary.min.x = grid.right() - (grid.width() * 0.6).min(summary_width);
            summary.set_height(38.0);
            heading.max.x = summary.left() - 12.0;
            grid.min.y = heading.bottom() + 8.0;
        }
        grid.max.y = ranking.top() - if vertical { 30.0 } else { 8.0 };
        let total = Self::translated(
            view,
            "overview.activityCount",
            "{{count}}",
            &activity.year_total.to_string(),
        );
        let text = format!("{total} · {}", activity.year);
        if design::line(
            ui,
            heading,
            &text,
            design::medium(if vertical { 16.0 } else { 14.0 }),
            ui.visuals().text_color(),
        ) {
            ui.interact(
                heading,
                ui.scope_id().with("year-heading"),
                egui::Sense::hover(),
            )
            .on_hover_text(text);
        }
        Self::year_grid(&mut design::child(ui, grid, "year-grid"), view, activity);
        self.ranking.show(
            &mut design::child(ui, ranking, "app-ranking"),
            view,
            vertical,
        );
        Self::year_summary(
            &mut design::child(ui, summary, "year-summary"),
            view,
            activity,
            !vertical,
            stacked,
        );
    }

    fn year_grid(ui: &mut egui::Ui, view: &View<'_>, activity: &ActivityCache) {
        let start_weekday = weekday(activity.year, 1, 1) as usize;
        let weeks = (start_weekday + activity.year_dates.len()).div_ceil(7);
        // GitHubActivity keeps at most 53 weeks, aligned on Sundays. The
        // final partial week has no trailing horizontal or vertical gap.
        let columns = weeks.min(YEAR_COLUMNS);
        let skipped = weeks - columns;
        let fit = grid_scale(ui.available_width());
        let stride = STRIDE * fit;
        let side = CELL * fit;
        let month_height = 12.0 + CELL_GAP * fit;
        let grid_width = GRID_WIDTH * fit;
        let width = ui.available_width().max(grid_width);
        egui::ScrollArea::horizontal()
            .id_salt("overview_year_grid")
            .auto_shrink([false, true])
            .show(ui, |ui| {
                let (bounds, response) = ui.allocate_exact_size(
                    Vec2::new(width, 12.0 + 7.0 * stride),
                    egui::Sense::hover(),
                );
                if !ui.is_rect_visible(bounds) {
                    return;
                }
                let offset = (width - grid_width) / 2.0;
                let origin = bounds.min + egui::vec2(offset, month_height);
                let accent = if ui.visuals().dark_mode {
                    egui::Color32::from_rgb(59, 130, 246)
                } else {
                    ui.visuals().hyperlink_color
                };
                let neutral = ui
                    .visuals()
                    .window_fill()
                    .lerp_to_gamma(ui.visuals().text_color(), 0.08);
                let palette = [
                    neutral,
                    neutral.lerp_to_gamma(accent, 0.30),
                    neutral.lerp_to_gamma(accent, 0.52),
                    neutral.lerp_to_gamma(accent, 0.76),
                    accent,
                ];
                let mut ordinal = start_weekday;
                for month in 1..=12 {
                    let first = ordinal.div_ceil(7).saturating_sub(skipped);
                    ordinal += days_in_month(activity.year, month) as usize;
                    let next = ordinal.div_ceil(7).saturating_sub(skipped).min(columns);
                    if next.saturating_sub(first) < 3 {
                        continue;
                    }
                    let label = egui::Rect::from_min_size(
                        bounds.min + egui::vec2(offset + first as f32 * stride, 0.0),
                        egui::vec2((next - first) as f32 * stride - 2.0, 12.0),
                    );
                    let month_name = view.localized(&format!("months.{month}")).unwrap_or("");
                    design::line(
                        ui,
                        label,
                        month_name,
                        egui::FontId::proportional(10.0),
                        MUTED,
                    );
                }
                let pointer = response.hover_pos();
                let mut hovered = None;
                for index in 0..columns * 7 {
                    let day = (index + skipped * 7).checked_sub(start_weekday);
                    let count = day
                        .and_then(|day| activity.year_counts.get(day).copied())
                        .unwrap_or(0);
                    let position =
                        origin + egui::vec2((index / 7) as f32, (index % 7) as f32) * stride;
                    let cell = egui::Rect::from_min_size(position, Vec2::splat(side));
                    let level = (count.saturating_mul(4))
                        .div_ceil(activity.year_peak.max(1))
                        .min(4) as usize;
                    ui.painter().rect_filled(cell, 3.0, palette[level]);
                    if pointer.is_some_and(|point| cell.contains(point)) {
                        hovered = day
                            .filter(|day| *day < activity.year_dates.len())
                            .map(|day| (day, count));
                    }
                }
                if let Some((day, count)) = hovered {
                    let label = Self::translated(
                        view,
                        "overview.activityCount",
                        "{{count}}",
                        &Self::number(view, count),
                    );
                    response.on_hover_text(format!(
                        "{} · {label}",
                        local_date(&activity.year_dates[day], view.locale, true)
                    ));
                }
            });
    }

    fn year_summary(
        ui: &mut egui::Ui,
        view: &View<'_>,
        activity: &ActivityCache,
        compact: bool,
        stacked: bool,
    ) {
        let mut bounds = ui.max_rect();
        let statistics = [
            (
                "overview.activityActiveDays",
                Self::number(view, activity.year_active),
            ),
            (
                "overview.activityPeakDay",
                Self::number(view, activity.year_peak),
            ),
            (
                "overview.activityDailyAverage",
                decimal(
                    activity.year_total as f64 / days_in_year(activity.year) as f64,
                    view.locale,
                ),
            ),
        ];
        let ink = ui.visuals().text_color();
        let year = view.t("overview.activityYearTitle");
        let gap = if stacked { 8.0 } else { 14.0 };
        if stacked {
            ui.painter()
                .hline(bounds.x_range(), bounds.top(), ui.visuals().window_stroke);
            bounds.min.y += 8.0;
            let title = egui::Rect::from_min_size(bounds.min, egui::vec2(bounds.width(), 16.0));
            design::line(ui, title, year, design::medium(12.0), ink);
            bounds.min.y = title.bottom() + 8.0;
        } else {
            ui.painter()
                .vline(bounds.left(), bounds.y_range(), ui.visuals().window_stroke);
            bounds.min.x += if compact { 12.0 } else { 18.0 };
            let font = design::medium(if compact { 12.0 } else { 16.0 });
            let title_width = if compact {
                ui.painter()
                    .layout_no_wrap(year.to_owned(), font.clone(), ink)
                    .size()
                    .x
                    .min(bounds.width() * 0.25)
            } else {
                bounds.width()
            };
            let title = egui::Rect::from_min_size(
                bounds.min,
                egui::vec2(title_width, if compact { 38.0 } else { 22.0 }),
            );
            if design::line(ui, title, year, font, ink) {
                ui.interact(
                    title,
                    ui.scope_id().with("year-label"),
                    egui::Sense::hover(),
                )
                .on_hover_text(year);
            }
            if compact {
                bounds.min.x = title.right() + 12.0;
            }
        }
        let column = if compact {
            (bounds.width() - 2.0 * gap) / 3.0
        } else {
            bounds.width()
        };
        let first_width = if compact && !stacked && view.locale.starts_with("zh") {
            44.0_f32.min((bounds.width() - 2.0 * gap - 36.0) / 2.0)
        } else {
            column
        };
        for (index, (key, value)) in statistics.into_iter().enumerate() {
            let left = if compact {
                index as f32 * (first_width + gap)
            } else {
                0.0
            };
            let width = if index == 2 {
                bounds.width() - left
            } else {
                first_width
            };
            let top = if compact {
                0.0
            } else {
                34.0 + index as f32 * (bounds.height() - 81.0) / 2.0
            };
            let title = egui::Rect::from_min_size(
                bounds.min + egui::vec2(left, top),
                egui::vec2(width, if compact { 22.0 } else { 27.0 }),
            );
            let label = egui::Rect::from_min_size(
                title.left_bottom() + egui::vec2(0.0, 2.0),
                egui::vec2(width, if compact { 14.0 } else { 18.0 }),
            );
            design::line(
                ui,
                title,
                &value,
                design::semibold(if compact { 18.0 } else { 22.0 }),
                ink,
            );
            if design::line(
                ui,
                label,
                view.t(key),
                egui::FontId::proportional(if compact { 11.0 } else { 13.0 }),
                ui.visuals().weak_text_color(),
            ) {
                ui.interact(label, ui.scope_id().with(key), egui::Sense::hover())
                    .on_hover_text(view.t(key));
            }
        }
    }

    fn service_status(ui: &mut egui::Ui, view: &mut View<'_>) {
        let credentials = view.data("get_credentials");
        if !credentials.is_object() {
            if view.loading("get_credentials") {
                ui.label(
                    RichText::new(Self::text(view, "overview.statusLoading"))
                        .size(13.0)
                        .weak(),
                );
            } else if ui
                .button(Self::text(view, "emptyStates.tryAgain"))
                .on_hover_text(Self::text(view, "overview.credentialsLoadError"))
                .clicked()
            {
                view.actions.invalidate.push("get_credentials");
                ui.ctx().request_repaint();
            }
            return;
        }
        let multimodal = Self::field(credentials, "pipelineMode", "pipeline_mode")
            .and_then(Value::as_str)
            == Some("multimodal");
        let providers = if multimodal {
            vec![(
                "sparkle",
                "overview.omniKind",
                "overview.serviceHint.omni",
                "omniConfigured",
                "omni_configured",
                "omniConfigured",
            )]
        } else {
            vec![
                (
                    "mic",
                    "overview.asrKind",
                    "overview.serviceHint.asr",
                    "asrConfigured",
                    "asr_configured",
                    "volcengineConfigured",
                ),
                (
                    "text",
                    "overview.llmKind",
                    "overview.serviceHint.llm",
                    "llmConfigured",
                    "llm_configured",
                    "arkConfigured",
                ),
            ]
        };
        for (icon, label, hint, camel, snake, fallback) in providers.into_iter().rev() {
            let configured = Self::field(credentials, camel, snake)
                .or_else(|| credentials.get(fallback))
                .and_then(Value::as_bool)
                .unwrap_or(false);
            let color = if configured {
                if ui.visuals().dark_mode {
                    egui::Color32::from_rgb(74, 222, 128)
                } else {
                    egui::Color32::from_rgb(22, 163, 74)
                }
            } else {
                ui.visuals().warn_fg_color
            };
            let response = ui.add(
                egui::Button::new("")
                    .min_size(Vec2::splat(28.0))
                    .frame(false),
            );
            crate::icons::paint(ui, icon, response.rect.center(), 16.0, color);
            ui.painter()
                .circle_filled(response.rect.center() + egui::vec2(8.0, -8.0), 3.0, color);
            let tooltip = format!(
                "{} · {}\n{}",
                Self::text(view, label),
                Self::text(
                    view,
                    if configured {
                        "overview.statusConfigured"
                    } else {
                        "overview.statusNotConfigured"
                    }
                ),
                Self::text(view, hint)
            );
            if response.on_hover_text(tooltip).clicked() {
                view.actions.service = Some(match icon {
                    "mic" => 0,
                    "text" => 1,
                    _ => 2,
                });
                view.navigate(Page::Settings);
            }
        }
    }

    fn recent(&mut self, ui: &mut egui::Ui, view: &mut View<'_>, panel_height: f32) {
        let history = view.data("history");
        let items = history["items"]
            .as_array()
            .map(Vec::as_slice)
            .unwrap_or_default();
        let (_, area) = ui.allocate_space(Vec2::new(ui.available_width(), panel_height));
        ui.painter()
            .rect_filled(area, 28, ui.visuals().window_fill());
        let mut panel = design::child(ui, area, "recent");
        let ui = &mut panel;
        ui.spacing_mut().item_spacing.y = 0.0;
        let (_, header) = ui.allocate_space(egui::vec2(ui.available_width(), 50.5));
        let header = header.shrink2(egui::vec2(16.0, 12.0));
        let all = view.t("overview.recentAll");
        let ink = design::secondary(ui);
        let button_width = (ui
            .painter()
            .layout_no_wrap(all.to_owned(), design::medium(12.5), ink)
            .size()
            .x
            + 24.0)
            .min(header.width() * 0.56);
        let action = egui::Rect::from_min_size(
            header.right_top() - egui::vec2(button_width, 0.0),
            egui::vec2(button_width, header.height()),
        );
        let mut title = header;
        title.max.x = action.left() - 4.0;
        let label = view.t("overview.recentTitle");
        if design::line(ui, title, label, design::semibold(13.0), ink) {
            ui.interact(
                title,
                ui.scope_id().with("recent-title"),
                egui::Sense::hover(),
            )
            .on_hover_text(label);
        }
        let response = ui.interact(
            action,
            ui.scope_id().with("recent-all"),
            egui::Sense::click(),
        );
        response.widget_info(|| egui::WidgetInfo::labeled(egui::Role::Button, true, all));
        design::hover(ui, &response, false, 12);
        design::line(
            ui,
            action.shrink2(egui::vec2(12.0, 0.0)),
            all,
            design::medium(12.5),
            ink,
        );
        if response.on_hover_text(all).clicked() {
            view.navigate(Page::History);
        }
        ui.painter().hline(
            area.x_range(),
            header.bottom() + 12.0,
            ui.visuals().window_stroke,
        );
        if items.is_empty() {
            ui.vertical_centered(|ui| {
                ui.add_space((ui.available_height() / 2.0 - 36.0).max(0.0));
                ui.weak(view.t(if view.loading("history") {
                    "common.loading"
                } else if history.is_object() {
                    "emptyStates.firstUse.recentTitle"
                } else {
                    "overview.recentLoadFailed"
                }));
                if history.is_object() && !view.loading("history") {
                    shortcut_hint(ui, view, false);
                } else {
                    retry(ui, view, "history");
                }
            });
            return;
        }
        let row_height = 74.0;
        egui::ScrollArea::vertical()
            .id_salt("overview-recent")
            .auto_shrink([false, false])
            .show_rows(ui, row_height, items.len(), |ui, rows| {
                if rows.end == items.len() {
                    view.more_history();
                }
                for index in rows {
                    let item = &items[index];
                    let (_, row) = ui.allocate_space(Vec2::new(ui.available_width(), row_height));
                    if index > 0 {
                        ui.painter()
                            .hline(row.x_range(), row.top(), ui.visuals().window_stroke);
                    }
                    let row = row.shrink2(egui::vec2(16.0, 12.0));
                    let stamp = crate::history::presentation::clock(item, view);
                    let mode = crate::history::presentation::mode_label(
                        item["mode"].as_str().unwrap_or_default(),
                        view,
                    );
                    let mono = egui::FontId::monospace(12.5);
                    let muted = ui.visuals().weak_text_color();
                    let time_width = ui
                        .painter()
                        .layout_no_wrap(stamp.clone(), mono.clone(), muted)
                        .size()
                        .x;
                    let badge_font = design::medium(10.0);
                    let badge_width = ui
                        .painter()
                        .layout_no_wrap(mode.clone(), badge_font.clone(), ink)
                        .size()
                        .x
                        + 16.0;
                    let meta_width = time_width
                        .max(badge_width)
                        .max(60.0)
                        .min(row.width() * 0.36);
                    let time = egui::Rect::from_min_size(row.min, egui::vec2(meta_width, 18.5));
                    let badge = egui::Rect::from_min_size(
                        time.left_bottom() + egui::vec2(0.0, 4.0),
                        egui::vec2(badge_width.min(meta_width), 23.0),
                    );
                    ui.painter()
                        .rect_filled(badge, 12, ui.visuals().widgets.inactive.weak_bg_fill);
                    let clipped = design::line(ui, time, &stamp, mono, muted);
                    if design::line(
                        ui,
                        badge.shrink2(egui::vec2(8.0, 0.0)),
                        &mode,
                        badge_font,
                        ink,
                    ) || clipped
                    {
                        ui.interact(
                            time.union(badge),
                            ui.scope_id().with(("meta", index)),
                            egui::Sense::hover(),
                        )
                        .on_hover_text(format!("{stamp} · {mode}"));
                    }
                    let value =
                        Self::duration(view, item["durationMs"].as_u64().unwrap_or_default());
                    let duration = ui.painter().text(
                        row.right_top() + egui::vec2(0.0, 9.0),
                        egui::Align2::RIGHT_CENTER,
                        value,
                        egui::FontId::monospace(12.0),
                        MUTED,
                    );
                    let output = item["finalText"].as_str().unwrap_or_default();
                    let text = if output.trim().is_empty() {
                        item["rawTranscript"].as_str().unwrap_or_default()
                    } else {
                        output
                    };
                    // RecentRow previews only the first line. Copy still uses the full text.
                    let first_line = output.lines().next().unwrap_or_default();
                    let start = row.min + egui::vec2(meta_width + 12.0, 0.0);
                    let end = row.right() - duration.width().max(26.0) - 12.0;
                    if end > start.x {
                        let mut preview = egui::text::LayoutJob::simple(
                            first_line.to_owned(),
                            egui::FontId::proportional(14.0),
                            ink,
                            end - start.x,
                        );
                        preview.wrap.max_rows = 2;
                        for section in &mut preview.sections {
                            section.format.line_height = Some(14.0 * 1.55);
                        }
                        let galley = ui.painter().layout_job(preview);
                        let clip = egui::Rect::from_min_max(start, egui::pos2(end, row.bottom()));
                        ui.painter_at(clip).galley(start, galley, ink);
                    }
                    let id = item["id"].as_str().unwrap_or_default();
                    let copied = self
                        .copied_record
                        .as_ref()
                        .is_some_and(|(session, end)| session == id && ui.ctx().time() < *end);
                    let button = egui::Rect::from_min_size(
                        egui::pos2(row.right() - 26.0, row.top() + 24.0),
                        Vec2::splat(26.0),
                    );
                    let mut child = design::child(ui, button, id);
                    let icon = if copied {
                        "line-clipboard-check"
                    } else {
                        "line-copy"
                    };
                    let label = view.t(if copied {
                        "common.copied"
                    } else {
                        "common.copy"
                    });
                    if design::icon_button(&mut child, icon, label, 26.0, !text.trim().is_empty())
                        .clicked()
                    {
                        ui.ctx().copy_text(text.to_owned());
                        self.copied_record = Some((id.to_owned(), ui.ctx().time() + 1.5));
                        ui.ctx().request_repaint_after_secs(1.5);
                    }
                }
            });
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
        egui::ScrollArea::vertical()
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
    }
}

pub(crate) fn parse_date(date: &str) -> Option<(i32, u32, u32)> {
    let mut parts = date.split('-');
    Some((
        parts.next()?.parse().ok()?,
        parts.next()?.parse().ok()?,
        parts.next()?.parse().ok()?,
    ))
}

pub(crate) fn date_string((year, month, day): (i32, u32, u32)) -> String {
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

pub(crate) fn days_in_month(year: i32, month: u32) -> u32 {
    match month {
        2 if is_leap(year) => 29,
        2 => 28,
        4 | 6 | 9 | 11 => 30,
        _ => 31,
    }
}

pub(crate) fn shift_date(
    mut year: i32,
    mut month: u32,
    mut day: u32,
    offset: i32,
) -> Option<(i32, u32, u32)> {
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
