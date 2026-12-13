use crate::{ui as design, Page, View};
use egui::{RichText, Vec2};
use serde_json::Value;

mod ranking;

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
            .show(ui, |ui| {
                ui.set_width(ui.available_width());
                ui.spacing_mut().item_spacing.y = if compact { 3.0 } else { 6.0 };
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
                let width = |keys: &[(usize, &'static str)]| {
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
                                + 19.0
                        })
                        .sum::<f32>()
                        + 10.0
                };
                let needed = width(&period) + width(&metric);
                let gap = ui.available_width() - needed;
                ui.horizontal_wrapped(|ui| {
                    ui.spacing_mut().item_spacing.x = gap.max(6.0);
                    for (current, choices) in [
                        (&mut self.period_days, period.as_slice()),
                        (&mut self.metric, metric.as_slice()),
                    ] {
                        design::segments(ui, |ui| {
                            for &(value, key) in choices {
                                if ui
                                    .selectable_label(
                                        *current == value,
                                        RichText::new(view.t(key)).size(12.0),
                                    )
                                    .clicked()
                                {
                                    *current = value;
                                }
                            }
                        });
                    }
                });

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
                let sum = RichText::new(Self::period_value(view, total, self.metric))
                    .font(design::semibold(if compact { 22.0 } else { 26.0 }));
                let average = RichText::new(Self::translated(
                    view,
                    "overview.period.dailyAverage",
                    "{{value}}",
                    &average_label,
                ))
                .size(12.0)
                .weak();
                if compact {
                    ui.horizontal_wrapped(|ui| {
                        ui.label(sum);
                        ui.label(average);
                    });
                } else {
                    ui.label(sum);
                    ui.label(average);
                }
                let desired_width = ui.available_width().max(1.0);
                let column_width = desired_width / bars.len().max(1) as f32;
                let bar_width =
                    (column_width - if self.period_days == 7 { 4.0 } else { 2.0 }).max(1.0);
                let chart_height =
                    (content_height - (ui.next_widget_position().y - content_top)).max(80.0);
                let (rect, _) = ui.allocate_exact_size(
                    Vec2::new(desired_width, chart_height),
                    egui::Sense::hover(),
                );
                let painter = ui.painter_at(rect);
                let baseline = rect.bottom() - if compact { 18.0 } else { 24.0 };
                let chart_top = rect.top() + if compact { 18.0 } else { 24.0 };
                let gap = (rect.width() - bar_width * bars.len() as f32) / bars.len().max(1) as f32;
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
                    let height = (baseline - chart_top) * (*value as f32 / tallest as f32);
                    let left = rect.left() + index as f32 * (bar_width + gap) + gap / 2.0;
                    let bar = egui::Rect::from_min_max(
                        egui::pos2(left, baseline - height),
                        egui::pos2(left + bar_width, baseline),
                    );
                    let color = if index + 1 == bars.len() {
                        ui.visuals().hyperlink_color
                    } else {
                        ui.visuals().weak_text_color().gamma_multiply(0.52)
                    };
                    painter.rect_filled(bar, 3.0, color);
                    if self.period_days == 7 && total > 0 {
                        painter.text(
                            egui::pos2(left + bar_width / 2.0, chart_top - 4.0),
                            egui::Align2::CENTER_BOTTOM,
                            Self::period_value(view, *value, self.metric),
                            egui::FontId::proportional(10.0),
                            color,
                        );
                    }
                    let hover_rect = egui::Rect::from_min_max(
                        egui::pos2(left - gap / 2.0, chart_top),
                        egui::pos2(left + bar_width + gap / 2.0, baseline),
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
                        || index == bars.len() / 2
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
                        painter.text(
                            egui::pos2(left + bar_width / 2.0, rect.bottom() - 7.0),
                            egui::Align2::CENTER_CENTER,
                            label,
                            egui::FontId::proportional(12.0),
                            ui.visuals().weak_text_color(),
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
        let padding = if vertical { 16.0 } else { 12.0 };
        self.ranking.refresh(ui, view, year);
        let extra = self.ranking.extra_height();
        let (_, area) = ui.allocate_space(egui::vec2(width, height + extra));
        ui.painter()
            .rect_filled(area, 23, ui.visuals().window_fill());
        let inner = area.shrink(padding);
        let mut grid = inner;
        let mut summary = inner;
        if vertical {
            grid.max.x -= 184.0;
            summary.min.x = grid.max.x + 16.0;
            summary.max.y = inner.top() + height - padding * 2.0;
        } else if width < 500.0 {
            summary.min.y = inner.bottom() - extra - 52.0;
            summary.max.y = inner.bottom() - extra;
            grid.max.y -= 60.0;
        } else {
            summary.min.x = inner.right()
                - (width * 0.48).min(if view.locale.starts_with("zh") {
                    207.0
                } else {
                    300.0
                });
            summary.max.y = inner.top() + 44.0;
        }
        let mut ranking = grid;
        ranking.min.y = grid.bottom() - if vertical { 52.0 } else { 44.0 } - extra;
        grid.max.y = ranking.top() - 4.0;
        let heading_width = if !vertical && width >= 500.0 {
            summary.left() - grid.left() - 10.0
        } else {
            grid.width()
        };
        Self::year_grid(
            &mut design::child(ui, grid, "year-grid"),
            view,
            activity,
            heading_width,
        );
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
        );
    }

    fn year_grid(ui: &mut egui::Ui, view: &View<'_>, activity: &ActivityCache, heading_width: f32) {
        let heading = Self::translated(
            view,
            "overview.activityCount",
            "{{count}}",
            &activity.year_total.to_string(),
        );
        let shared_header = heading_width < ui.available_width() - 1.0;
        let (_, heading_rect) = ui.allocate_space(egui::vec2(
            heading_width,
            if shared_header { 33.0 } else { 25.0 },
        ));
        design::line(
            ui,
            heading_rect,
            &format!("{heading} · {}", activity.year),
            design::medium(if shared_header { 14.0 } else { 16.0 }),
            ui.visuals().text_color(),
        );
        let available = ui.available_height();
        let month_height = if shared_header { 16.0 } else { 22.0 };
        let max_stride = ((available - month_height) / 7.0).clamp(6.0, 14.0);
        egui::ScrollArea::horizontal()
            .id_salt("overview_year_grid")
            .auto_shrink([false, true])
            .show(ui, |ui| {
                let start_weekday = weekday(activity.year, 1, 1) as usize;
                let columns = (start_weekday + days_in_year(activity.year)).div_ceil(7);
                let stride = (ui.available_width() / columns as f32).clamp(6.0, max_stride);
                let side = stride * 11.0 / 14.0;
                let width = ui.available_width().max(stride * columns as f32);
                let (bounds, response) = ui.allocate_exact_size(
                    Vec2::new(width, stride * 7.0 + month_height),
                    egui::Sense::hover(),
                );
                if !ui.is_rect_visible(bounds) {
                    return;
                }
                let offset = ((width - stride * columns as f32 + stride - side) / 2.0).max(0.0);
                let origin = bounds.min + egui::vec2(offset, month_height);
                let accent = egui::Color32::from_rgb(59, 130, 246);
                let neutral = if ui.visuals().dark_mode {
                    egui::Color32::from_rgb(51, 51, 54)
                } else {
                    egui::Color32::from_rgb(235, 235, 238)
                };
                let palette = [
                    neutral,
                    neutral.lerp_to_gamma(accent, 0.30),
                    neutral.lerp_to_gamma(accent, 0.52),
                    neutral.lerp_to_gamma(accent, 0.76),
                    accent,
                ];
                let mut ordinal = 0;
                for month in 1..=12 {
                    let column = (start_weekday + ordinal) / 7;
                    ui.painter().text(
                        bounds.min + egui::vec2(offset + column as f32 * stride, 8.0),
                        egui::Align2::LEFT_CENTER,
                        view.localized(&format!("months.{month}")).unwrap_or(""),
                        egui::FontId::proportional(10.0),
                        ui.visuals().weak_text_color(),
                    );
                    ordinal += days_in_month(activity.year, month) as usize;
                }
                let pointer = response.hover_pos();
                let mut hovered = None;
                for index in 0..columns * 7 {
                    let day = index.checked_sub(start_weekday);
                    let count = day
                        .and_then(|day| activity.year_counts.get(day).copied())
                        .unwrap_or(0);
                    let position =
                        origin + egui::vec2((index / 7) as f32, (index % 7) as f32) * stride;
                    let cell = egui::Rect::from_min_size(position, Vec2::splat(side));
                    let level = (count.saturating_mul(4))
                        .div_ceil(activity.year_peak.max(1))
                        .min(4) as usize;
                    ui.painter().rect_filled(cell, 2.0, palette[level]);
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

    fn year_summary(ui: &mut egui::Ui, view: &View<'_>, activity: &ActivityCache, compact: bool) {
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
        if !compact || bounds.width() >= 200.0 {
            ui.painter()
                .vline(bounds.left(), bounds.y_range(), ui.visuals().window_stroke);
            bounds.min.x += if compact { 12.0 } else { 18.0 };
        }
        if compact && bounds.width() >= 188.0 {
            let year = egui::Rect::from_min_size(
                bounds.min,
                egui::vec2(
                    if view.locale.starts_with("zh") {
                        36.0
                    } else {
                        55.0
                    },
                    38.0,
                ),
            );
            design::line(
                ui,
                year,
                view.t("overview.activityYearTitle"),
                design::medium(11.0),
                ink,
            );
            bounds.min.x = year.right();
        } else if !compact {
            let title = egui::Rect::from_min_size(bounds.min, egui::vec2(bounds.width(), 22.0));
            design::line(
                ui,
                title,
                view.t("overview.activityYearTitle"),
                design::medium(16.0),
                ink,
            );
        }
        for (index, (key, value)) in statistics.into_iter().enumerate() {
            let width = if compact {
                bounds.width() / 3.0
            } else {
                bounds.width()
            };
            let left = if compact { index as f32 * width } else { 0.0 };
            let top = if compact {
                0.0
            } else {
                34.0 + index as f32 * (bounds.height() - 81.0) / 2.0
            };
            let title = egui::Rect::from_min_size(
                bounds.min + egui::vec2(left, top),
                egui::vec2(width - 4.0, if compact { 22.0 } else { 27.0 }),
            );
            let label = egui::Rect::from_min_size(
                title.left_bottom(),
                egui::vec2(width - 4.0, if compact { 16.0 } else { 20.0 }),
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
            .rect_filled(area, 23, ui.visuals().window_fill());
        let mut panel = design::child(ui, area.shrink2(egui::vec2(16.0, 10.0)), "recent");
        let ui = &mut panel;
        ui.horizontal(|ui| {
            ui.label(RichText::new(view.t("overview.recentTitle")).font(design::medium(13.0)));
            ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                if ui
                    .add(
                        egui::Button::new(RichText::new(view.t("overview.recentAll")).size(12.0))
                            .frame(false),
                    )
                    .clicked()
                {
                    view.navigate(Page::History);
                }
            });
        });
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
        ui.spacing_mut().item_spacing.y = 0.0;
        let row_height = (ui.available_height() / 2.0).clamp(64.0, 74.0);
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
                    let muted = ui.visuals().weak_text_color();
                    let ink = design::secondary(ui);
                    let stamp = crate::history::presentation::time_of_day(item, view);
                    let origin = row.min + egui::vec2(0.0, (row_height - 44.0) / 2.0);
                    ui.painter()
                        .hline(area.x_range(), row.top(), ui.visuals().window_stroke);
                    ui.painter().text(
                        origin,
                        egui::Align2::LEFT_TOP,
                        stamp,
                        egui::FontId::monospace(12.0),
                        muted,
                    );
                    let mode = super::history::presentation::mode_label(
                        item["mode"].as_str().unwrap_or_default(),
                        view,
                    );
                    let meta_width = 72.0;
                    let badge_width = (ui
                        .painter()
                        .layout_no_wrap(mode.clone(), design::medium(10.0), ink)
                        .size()
                        .x
                        + 16.0)
                        .min(meta_width - 9.0);
                    let badge = egui::Rect::from_min_size(
                        origin + egui::vec2(0.0, 21.0),
                        egui::vec2(badge_width, 23.0),
                    );
                    ui.painter()
                        .rect_filled(badge, 11, ui.visuals().widgets.inactive.weak_bg_fill);
                    design::line(
                        ui,
                        badge.shrink2(egui::vec2(6.0, 0.0)),
                        &mode,
                        design::medium(10.0),
                        ink,
                    );
                    let value =
                        Self::duration(view, item["durationMs"].as_u64().unwrap_or_default());
                    let duration = ui.painter().text(
                        egui::pos2(row.right(), origin.y),
                        egui::Align2::RIGHT_TOP,
                        value,
                        egui::FontId::monospace(12.0),
                        design::dim(ui),
                    );
                    let text = item["finalText"]
                        .as_str()
                        .filter(|text| !text.trim().is_empty())
                        .or_else(|| item["rawTranscript"].as_str())
                        .unwrap_or_default();
                    let max_width =
                        (row.width() - meta_width - duration.width().max(50.0) - 8.0).max(12.0);
                    let mut preview = egui::text::LayoutJob::simple(
                        text.to_owned(),
                        egui::FontId::proportional(13.5),
                        ink,
                        max_width,
                    );
                    preview.wrap.max_rows = 2;
                    for section in &mut preview.sections {
                        section.format.line_height = Some(22.0);
                    }
                    let galley = ui.painter().layout_job(preview);
                    let start = egui::pos2(
                        row.left() + meta_width,
                        row.center().y - galley.size().y / 2.0,
                    );
                    ui.painter_at(row).galley(start, galley, ink);
                    let id = item["id"].as_str().unwrap_or_default();
                    let copied = self
                        .copied_record
                        .as_ref()
                        .is_some_and(|(session, end)| session == id && ui.ctx().time() < *end);
                    let button = egui::Rect::from_min_size(
                        egui::pos2(row.right() - 27.0, origin.y + 18.0),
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
        let compact = ui.available_height() < 650.0
            || (ui.available_width() < 956.0 && ui.available_height() <= 740.0);
        let metric_height = if compact { 78.0 } else { 110.0 };
        let vertical_year = ui.available_height() >= 600.0 && ui.available_width() >= 956.0;
        let year_height = if vertical_year {
            246.0
        } else if ui.available_width() < 500.0 {
            252.0
        } else {
            214.0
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
                        ui.painter().rect_filled(
                            area,
                            if compact { 18 } else { 23 },
                            ui.visuals().window_fill(),
                        );
                        let inset = if compact { 11.0 } else { 16.0 };
                        let inner = area.shrink2(egui::vec2(inset, 0.0));
                        let top = if compact { 17.0 } else { 25.0 };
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
                            egui::FontId::proportional(if compact { 12.0 } else { 13.0 }),
                            muted,
                        );
                        name = egui::Rect::from_center_size(
                            inner.center(),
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
                            design::dim(ui),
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
                let panel_height = (bottom - ui.next_widget_position().y - reserved - 1.0)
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
