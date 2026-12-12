use crate::{Page, View};
use egui::{RichText, Stroke, Vec2};
use serde_json::Value;

pub(crate) struct Overview {
    period_days: usize,
    metric: usize,
    activity_cache: Option<ActivityCache>,
    copied_record: Option<(String, f64)>,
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

    fn card_frame<R>(
        ui: &mut egui::Ui,
        add_contents: impl FnOnce(&mut egui::Ui) -> R,
    ) -> egui::InnerResponse<R> {
        egui::Frame::group(ui.style())
            .fill(ui.visuals().window_fill())
            .stroke(Stroke::new(
                1.0,
                ui.visuals().widgets.noninteractive.bg_stroke.color,
            ))
            .inner_margin(16.0)
            .corner_radius(egui::CornerRadius::same(22))
            .show(ui, |ui| {
                ui.with_layout(egui::Layout::top_down(egui::Align::Min), |ui| {
                    ui.set_width(ui.available_width());
                    ui.spacing_mut().item_spacing.y = 6.0;
                    add_contents(ui)
                })
                .inner
            })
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
    ) -> f32 {
        Self::card_frame(ui, |ui| {
            let content_top = ui.next_widget_position().y;
            let content_height = (panel_height - 34.0).max(220.0);
            ui.set_min_height(content_height);
            ui.horizontal_wrapped(|ui| {
                egui::Frame::group(ui.style())
                    .inner_margin(3.0)
                    .corner_radius(10)
                    .show(ui, |ui| {
                        ui.horizontal_wrapped(|ui| {
                            for (days, key) in [
                                (7, "overview.period.last7Days"),
                                (30, "overview.period.last30Days"),
                            ] {
                                if ui
                                    .selectable_label(
                                        self.period_days == days,
                                        RichText::new(Self::text(view, key)).size(13.0),
                                    )
                                    .clicked()
                                {
                                    self.period_days = days;
                                }
                            }
                        });
                    });
                egui::Frame::group(ui.style())
                    .inner_margin(3.0)
                    .corner_radius(10)
                    .show(ui, |ui| {
                        ui.horizontal_wrapped(|ui| {
                            for (index, key) in [
                                "overview.metricName.count",
                                "overview.metricName.chars",
                                "overview.metricName.duration",
                            ]
                            .into_iter()
                            .enumerate()
                            {
                                if ui
                                    .selectable_label(
                                        self.metric == index,
                                        RichText::new(Self::text(view, key)).size(13.0),
                                    )
                                    .clicked()
                                {
                                    self.metric = index;
                                }
                            }
                        });
                    });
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
            ui.label(
                RichText::new(Self::period_value(view, total, self.metric))
                    .size(28.0)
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
            let desired_width = ui.available_width().max(1.0);
            let column_width = desired_width / bars.len().max(1) as f32;
            let bar_width = (column_width * 0.84).max(1.0);
            let chart_height =
                (content_height - (ui.next_widget_position().y - content_top)).max(100.0);
            let (rect, _) = ui
                .allocate_exact_size(Vec2::new(desired_width, chart_height), egui::Sense::hover());
            let painter = ui.painter_at(rect);
            let baseline = rect.bottom() - 24.0;
            let chart_top = rect.top() + 24.0;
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
                    ui.visuals().selection.bg_fill
                } else {
                    ui.visuals().weak_text_color().gamma_multiply(0.75)
                };
                painter.rect_filled(bar, 3.0, color);
                if self.period_days == 7 && total > 0 {
                    painter.text(
                        egui::pos2(left + bar_width / 2.0, bar.top() - 6.0),
                        egui::Align2::CENTER_BOTTOM,
                        Self::period_value(view, *value, self.metric),
                        egui::FontId::proportional(12.0),
                        color,
                    );
                }
                let hover_rect = egui::Rect::from_min_max(
                    egui::pos2(left - gap / 2.0, chart_top),
                    egui::pos2(left + bar_width + gap / 2.0, baseline),
                );
                ui.interact(
                    hover_rect,
                    ui.id().with(("activity_day", date)),
                    egui::Sense::hover(),
                )
                .on_hover_text(format!(
                    "{date} · {}",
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
                        date.get(5..).unwrap_or(date).to_owned()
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
            if ui.available_width() >= 760.0 {
                let summary_width = 140.0;
                let grid_width = ui.available_width() - summary_width - 24.0;
                ui.horizontal_top(|ui| {
                    ui.spacing_mut().item_spacing.x = 24.0;
                    ui.allocate_ui_with_layout(
                        Vec2::new(grid_width, 0.0),
                        egui::Layout::top_down(egui::Align::Min),
                        |ui| {
                            Self::year_grid(ui, view, activity);
                            ui.add_space(12.0);
                            Self::applications(ui, view, year);
                        },
                    );
                    ui.allocate_ui_with_layout(
                        Vec2::new(summary_width, 0.0),
                        egui::Layout::top_down(egui::Align::Min),
                        |ui| Self::year_summary(ui, view, activity, false),
                    );
                });
            } else {
                Self::year_grid(ui, view, activity);
                ui.add_space(10.0);
                Self::year_summary(ui, view, activity, true);
                ui.add_space(10.0);
                Self::applications(ui, view, year);
            }
        });
    }

    fn year_grid(ui: &mut egui::Ui, view: &View<'_>, activity: &ActivityCache) {
        let heading = Self::translated(
            view,
            "overview.activityCount",
            "{{count}}",
            &Self::number(activity.year_total),
        );
        ui.label(
            RichText::new(format!("{heading} · {}", activity.year))
                .size(16.0)
                .strong(),
        );
        ui.add_space(10.0);
        egui::ScrollArea::horizontal()
            .id_salt("overview_year_grid")
            .auto_shrink([false, true])
            .show(ui, |ui| {
                let start_weekday = weekday(activity.year, 1, 1) as usize;
                let columns = (start_weekday + days_in_year(activity.year)).div_ceil(7);
                let stride = (ui.available_width() / columns as f32).clamp(8.0, 20.0);
                let side = stride - 2.0;
                let (bounds, response) = ui.allocate_exact_size(
                    Vec2::new(stride * columns as f32, stride * 7.0 + 22.0),
                    egui::Sense::hover(),
                );
                if !ui.is_rect_visible(bounds) {
                    return;
                }
                let origin = bounds.min + egui::vec2(0.0, 22.0);
                let accent = ui.visuals().selection.bg_fill;
                let neutral = ui.visuals().widgets.noninteractive.bg_fill;
                let palette = [
                    neutral,
                    accent.gamma_multiply(0.3),
                    accent.gamma_multiply(0.52),
                    accent.gamma_multiply(0.76),
                    accent,
                ];
                let mut ordinal = 0;
                for month in 1..=12 {
                    let column = (start_weekday + ordinal) / 7;
                    ui.painter().text(
                        bounds.min + egui::vec2(column as f32 * stride, 6.0),
                        egui::Align2::LEFT_CENTER,
                        month.to_string(),
                        egui::FontId::proportional(12.0),
                        ui.visuals().weak_text_color(),
                    );
                    ordinal += days_in_month(activity.year, month) as usize;
                }
                let pointer = response.hover_pos();
                let mut hovered = None;
                for (day, &count) in activity.year_counts.iter().enumerate() {
                    let index = day + start_weekday;
                    let position =
                        origin + egui::vec2((index / 7) as f32, (index % 7) as f32) * stride;
                    let cell = egui::Rect::from_min_size(position, Vec2::splat(side));
                    let level = (count.saturating_mul(4))
                        .div_ceil(activity.year_peak.max(1))
                        .min(4) as usize;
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
            });
    }

    fn year_summary(ui: &mut egui::Ui, view: &View<'_>, activity: &ActivityCache, compact: bool) {
        ui.label(
            RichText::new(Self::text(view, "overview.activityYearTitle"))
                .size(16.0)
                .strong(),
        );
        ui.add_space(8.0);
        let statistics = [
            (
                "overview.activityActiveDays",
                Self::number(activity.year_active),
            ),
            ("overview.activityPeakDay", Self::number(activity.year_peak)),
            (
                "overview.activityDailyAverage",
                format!(
                    "{:.1}",
                    activity.year_total as f64 / days_in_year(activity.year) as f64
                ),
            ),
        ];
        if compact {
            let columns = if ui.available_width() >= 360.0 { 3 } else { 1 };
            for group in statistics.chunks(columns) {
                ui.columns(columns, |panels| {
                    for (panel, (label, value)) in panels.iter_mut().zip(group) {
                        panel.label(RichText::new(value).size(24.0).strong());
                        panel.add(
                            egui::Label::new(
                                RichText::new(Self::text(view, label)).size(13.0).weak(),
                            )
                            .wrap(),
                        );
                    }
                });
            }
        } else {
            for (label, value) in statistics {
                ui.label(RichText::new(value).size(25.0).strong());
                ui.add(
                    egui::Label::new(RichText::new(Self::text(view, label)).size(13.0).weak())
                        .wrap(),
                );
                ui.add_space(16.0);
            }
        }
    }

    fn applications(ui: &mut egui::Ui, view: &mut View<'_>, year: i32) {
        view.query(
            "get_activity_apps",
            "get_activity_apps",
            serde_json::json!({"year":year}),
        );
        let mut applications = view
            .data("get_activity_apps")
            .as_array()
            .into_iter()
            .flatten()
            .filter_map(|entry| Some((entry[0].as_str()?, entry[1].as_u64()?)))
            .collect::<Vec<_>>();
        applications.sort_by(|left, right| right.1.cmp(&left.1));
        let expansion_id = ui.id().with("overview_applications");
        let mut expanded = ui
            .ctx()
            .data_mut(|data| data.get_temp::<bool>(expansion_id).unwrap_or(false));
        egui::Frame::new()
            .fill(ui.visuals().faint_bg_color)
            .inner_margin(10.0)
            .corner_radius(10)
            .show(ui, |ui| {
                ui.set_width(ui.available_width());
                ui.horizontal_wrapped(|ui| {
                    let toggle = ui.add(
                        egui::Button::new("")
                            .min_size(Vec2::splat(24.0))
                            .frame(false),
                    );
                    crate::icons::paint(
                        ui,
                        if expanded { "chevDown" } else { "chevRight" },
                        toggle.rect.center(),
                        16.0,
                        ui.visuals().weak_text_color(),
                    );
                    if toggle
                        .on_hover_text(Self::text(
                            view,
                            if expanded {
                                "overview.activityAppsHide"
                            } else {
                                "overview.activityAppsShow"
                            },
                        ))
                        .clicked()
                    {
                        expanded = !expanded;
                        ui.ctx()
                            .data_mut(|data| data.insert_temp(expansion_id, expanded));
                    }
                    ui.label(
                        RichText::new(Self::text(view, "overview.activityAppsLabel")).size(14.0),
                    );
                });
                if !expanded && !applications.is_empty() {
                    let preview = applications
                        .iter()
                        .take(3)
                        .map(|(name, _)| *name)
                        .collect::<Vec<_>>()
                        .join(" · ");
                    ui.add(egui::Label::new(RichText::new(&preview).size(12.0).weak()).truncate())
                        .on_hover_text(preview);
                }
                if applications.is_empty() {
                    ui.label(
                        RichText::new(Self::text(
                            view,
                            if view.loading("get_activity_apps") {
                                "common.loading"
                            } else if view.data("get_activity_apps").is_array() {
                                "overview.metricNoData"
                            } else {
                                "overview.activityAppsError"
                            },
                        ))
                        .size(13.0)
                        .weak(),
                    );
                }
                if expanded {
                    for (name, count) in applications.into_iter().take(5) {
                        ui.horizontal(|ui| {
                            ui.add(egui::Label::new(RichText::new(name).size(14.0)).truncate())
                                .on_hover_text(name);
                            ui.with_layout(
                                egui::Layout::right_to_left(egui::Align::Center),
                                |ui| {
                                    ui.label(RichText::new(Self::number(count)).size(13.0).weak());
                                },
                            );
                        });
                    }
                }
            });
    }

    fn service_status(ui: &mut egui::Ui, view: &mut View<'_>) {
        let credentials = view.data("get_credentials");
        if !credentials.is_object() {
            if view.loading("get_credentials") {
                ui.label(RichText::new(Self::text(view, "overview.statusLoading")).size(13.0).weak());
            } else if ui.button(Self::text(view, "emptyStates.tryAgain")).on_hover_text(Self::text(view, "overview.credentialsLoadError")).clicked() {
                view.actions.invalidate.push("get_credentials");
                ui.ctx().request_repaint();
            }
            return;
        }
        let multimodal = Self::field(credentials, "pipelineMode", "pipeline_mode")
            .and_then(Value::as_str) == Some("multimodal");
        let providers = if multimodal {
            vec![("sparkle", "overview.omniKind", "overview.serviceHint.omni", "omniConfigured", "omni_configured", "omniConfigured")]
        } else {
            vec![
                ("mic", "overview.asrKind", "overview.serviceHint.asr", "asrConfigured", "asr_configured", "volcengineConfigured"),
                ("text", "overview.llmKind", "overview.serviceHint.llm", "llmConfigured", "llm_configured", "arkConfigured"),
            ]
        };
        for (icon, label, hint, camel, snake, fallback) in providers {
            let configured = Self::field(credentials, camel, snake).or_else(|| credentials.get(fallback)).and_then(Value::as_bool).unwrap_or(false);
            let color = if configured {
                if ui.visuals().dark_mode { egui::Color32::from_rgb(74, 222, 128) } else { egui::Color32::from_rgb(22, 163, 74) }
            } else { ui.visuals().warn_fg_color };
            let response = ui.add(egui::Button::new("").min_size(Vec2::splat(28.0)).frame(false));
            crate::icons::paint(ui, icon, response.rect.center(), 16.0, color);
            ui.painter().circle_filled(response.rect.center() + egui::vec2(8.0, -8.0), 3.0, color);
            let tooltip = format!("{} · {}\n{}", Self::text(view, label), Self::text(view, if configured { "overview.statusConfigured" } else { "overview.statusNotConfigured" }), Self::text(view, hint));
            if response.on_hover_text(tooltip).clicked() {
                view.actions.service = Some(match icon { "mic" => 0, "text" => 1, _ => 2 });
                view.navigate(Page::Settings);
            }
        }
    }

    fn recent(&mut self, ui: &mut egui::Ui, view: &mut View<'_>, panel_height: f32) {
        let history = view.data("history");
        let items = history.get("items").and_then(Value::as_array);
        let loading = view.loading("history");
        Self::card_frame(ui, |ui| {
            let content_height = (panel_height - 34.0).max(140.0);
            let content_top = ui.next_widget_position().y;
            ui.set_min_height(content_height);
            ui.horizontal_wrapped(|ui| {
                ui.label(
                    RichText::new(Self::text(view, "overview.recentTitle"))
                        .size(14.0)
                        .strong(),
                );
                ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                    if ui
                        .add(
                            egui::Button::new(
                                RichText::new(Self::text(view, "overview.recentAll")).size(13.0),
                            )
                            .frame(false),
                        )
                        .clicked()
                    {
                        view.navigate(Page::History);
                    }
                });
            });
            ui.add_space(8.0);
            if loading && items.is_none() {
                ui.label(Self::text(view, "common.loading"));
                return;
            }
            let Some(items) = items else {
                ui.label(Self::text(view, "overview.recentLoadFailed"));
                return;
            };
            if items.is_empty() {
                ui.add_space(20.0);
                ui.add(
                    egui::Label::new(
                        RichText::new(Self::text(view, "emptyStates.firstUse.recentTitle"))
                            .size(14.0)
                            .weak(),
                    )
                    .wrap(),
                );
                return;
            }
            let modes = ["raw", "light", "structured", "formal"];
            egui::ScrollArea::vertical()
                .id_salt("overview_recent")
                .auto_shrink([false, false])
                .max_height(
                    (content_height - (ui.next_widget_position().y - content_top)).max(80.0),
                )
                .show_rows(ui, 74.0, items.len(), |ui, visible_rows| {
                    for index in visible_rows {
                        let item = &items[index];
                        let timestamp = Self::field(item, "createdAt", "created_at")
                            .and_then(Value::as_str)
                            .unwrap_or("");
                        let time = timestamp.get(11..16).unwrap_or(timestamp);
                        let text = Self::field(item, "finalText", "final_text")
                            .and_then(Value::as_str)
                            .unwrap_or("");
                        let copy_text = if text.trim().is_empty() {
                            Self::field(item, "rawTranscript", "raw_transcript")
                                .and_then(Value::as_str)
                                .unwrap_or(text)
                        } else {
                            text
                        };
                        let duration = Self::field(item, "durationMs", "duration_ms")
                            .and_then(Value::as_u64)
                            .map(|value| Self::duration(view, value))
                            .unwrap_or_else(|| "—".to_owned());
                        let mode = Self::field(item, "mode", "mode")
                            .and_then(Value::as_str)
                            .and_then(|mode| modes.iter().find(|candidate| **candidate == mode))
                            .copied()
                            .unwrap_or("raw");
                        let record_id = item
                            .get("id")
                            .and_then(Value::as_str)
                            .map(str::to_owned)
                            .unwrap_or_else(|| format!("{timestamp}:{index}"));
                        let row_width = ui.available_width();
                        ui.allocate_ui_with_layout(
                            Vec2::new(row_width, 74.0),
                            egui::Layout::top_down(egui::Align::Min),
                            |ui| {
                                ui.set_min_height(74.0);
                                ui.horizontal_top(|ui| {
                                    let metadata_width =
                                        if row_width >= 400.0 { 76.0 } else { 64.0 };
                                    let trailing_width = 66.0;
                                    let preview_width = (row_width
                                        - metadata_width
                                        - trailing_width
                                        - ui.spacing().item_spacing.x * 2.0)
                                        .max(24.0);
                                    ui.allocate_ui_with_layout(
                                        Vec2::new(metadata_width, 0.0),
                                        egui::Layout::top_down(egui::Align::Min),
                                        |ui| {
                                            ui.label(RichText::new(time).size(13.0).weak());
                                            let mode_label = Self::text(
                                                view,
                                                match mode {
                                                    "raw" => "style.modes.raw.name",
                                                    "light" => "style.modes.light.name",
                                                    "structured" => "style.modes.structured.name",
                                                    _ => "style.modes.formal.name",
                                                },
                                            );
                                            egui::Frame::new()
                                                .fill(ui.visuals().faint_bg_color)
                                                .inner_margin(4.0)
                                                .corner_radius(8)
                                                .show(ui, |ui| {
                                                    ui.set_max_width(
                                                        (metadata_width - 8.0).max(1.0),
                                                    );
                                                    ui.add(
                                                        egui::Label::new(
                                                            RichText::new(&mode_label).size(12.0),
                                                        )
                                                        .truncate(),
                                                    )
                                                    .on_hover_text(mode_label);
                                                });
                                        },
                                    );
                                    ui.allocate_ui_with_layout(
                                        Vec2::new(preview_width, 0.0),
                                        egui::Layout::top_down(egui::Align::Min),
                                        |ui| {
                                            ui.set_width(preview_width);
                                            let mut preview = egui::text::LayoutJob::simple(
                                                copy_text
                                                    .lines()
                                                    .next()
                                                    .unwrap_or(copy_text)
                                                    .to_owned(),
                                                egui::FontId::proportional(14.0),
                                                ui.visuals().text_color(),
                                                preview_width,
                                            );
                                            preview.wrap.max_rows = 2;
                                            preview.wrap.break_anywhere = true;
                                            ui.add(egui::Label::new(preview))
                                                .on_hover_text(copy_text);
                                        },
                                    );
                                    ui.allocate_ui_with_layout(
                                        Vec2::new(trailing_width, 0.0),
                                        egui::Layout::top_down(egui::Align::Max),
                                        |ui| {
                                            ui.set_width(trailing_width);
                                            ui.add(
                                                egui::Label::new(
                                                    RichText::new(duration).size(12.0).weak(),
                                                )
                                                .truncate(),
                                            );
                                            let copied = self.copied_record.as_ref().is_some_and(
                                                |(identifier, until)| {
                                                    identifier == &record_id
                                                        && ui.ctx().time() < *until
                                                },
                                            );
                                            let response = ui.add_enabled(
                                                !copy_text.trim().is_empty(),
                                                egui::Button::new("")
                                                    .min_size(Vec2::splat(26.0))
                                                    .frame(false),
                                            );
                                            crate::icons::paint(
                                                ui,
                                                if copied { "line-clipboard-check" } else { "line-copy" },
                                                response.rect.center(),
                                                15.0,
                                                ui.visuals().weak_text_color(),
                                            );
                                            if response
                                                .on_hover_text(Self::text(
                                                    view,
                                                    if copied {
                                                        "common.copied"
                                                    } else {
                                                        "common.copy"
                                                    },
                                                ))
                                                .clicked()
                                            {
                                                ui.ctx().copy_text(copy_text.to_owned());
                                                self.copied_record =
                                                    Some((record_id, ui.ctx().time() + 1.8));
                                                ui.ctx().request_repaint_after(
                                                    std::time::Duration::from_millis(1800),
                                                );
                                            }
                                        },
                                    );
                                });
                                ui.separator();
                            },
                        );
                    }
                });
        });
    }
}

impl Overview {
    pub(crate) fn show(&mut self, ui: &mut egui::Ui, view: &mut View<'_>) {
        if ui.input_mut(|input| input.consume_key(egui::Modifiers::COMMAND, egui::Key::R)) {
            view.actions.invalidate.extend(["history", "get_activity_stats", "get_activity_apps", "get_credentials"]);
            ui.ctx().request_repaint();
        }
        view.read("get_credentials");
        view.read("get_activity_stats");
        view.more_history();
        let today = view.data("today").as_str().unwrap_or("");
        let activity_data = view.data("get_activity_stats");
        if let Some((year, _, _)) = parse_date(today) {
            self.update_activity_cache(activity_data, year, view.revision("get_activity_stats"));
        } else {
            self.activity_cache = None;
        }
        let panel_height = (ui.available_height() * 0.44).clamp(280.0, 340.0);
        egui::ScrollArea::vertical()
            .auto_shrink([false, false])
            .show(ui, |ui| {
                ui.set_min_width(ui.available_width());
                ui.spacing_mut().item_spacing = Vec2::new(12.0, 8.0);
                ui.horizontal_wrapped(|ui| {
                    ui.heading(Self::text(view, "overview.title"));
                    ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| Self::service_status(ui, view));
                });
                ui.add_space(8.0);
                let history = view.data("history");
                let history_items = history.get("items").and_then(Value::as_array);
                let history_ready = history_items.is_some() && history.get("nextCursor").and_then(Value::as_str).is_none();
                let history_status = if view.loading("history") {
                    Self::text(view, "common.loading")
                } else {
                    Self::text(view, "overview.historyLoadError")
                };
                let daily = history_items.into_iter().flatten().filter(|item| {
                    Self::field(item, "createdAt", "created_at").and_then(Value::as_str)
                        .and_then(|timestamp| timestamp.get(..10)).is_some_and(|date| date >= today)
                }).fold((0_u64, 0_u64, 0_u64), |(segments, characters, duration), item| {
                    let text = Self::field(item, "finalText", "final_text").and_then(Value::as_str).unwrap_or("");
                    let milliseconds = Self::field(item, "durationMs", "duration_ms").and_then(Value::as_u64).unwrap_or(0);
                    (segments + 1, characters + text.chars().count() as u64, duration + milliseconds)
                });
                let total_count = history
                    .get("totalCount")
                    .and_then(Value::as_u64)
                    .or_else(|| history.get("total_count").and_then(Value::as_u64))
                    .unwrap_or_else(|| history_items.map_or(0, |items| items.len() as u64));
                let metrics = [
                    (
                        "overview.metricChars",
                        if history_ready {
                            Self::number(daily.1)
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
                        if history_ready { String::new() } else { history_status.clone() },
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
                let columns = if ui.available_width() >= 800.0 {
                    4
                } else if ui.available_width() >= 380.0 {
                    2
                } else {
                    1
                };
                for (row_index, group) in metrics.chunks(columns).enumerate() {
                    ui.columns(columns, |panels| {
                        for (column_index, (panel, (label, value, hint))) in
                            panels.iter_mut().zip(group).enumerate()
                        {
                            Self::card_frame(panel, |ui| {
                                ui.set_min_height(76.0);
                                ui.horizontal(|ui| {
                                    let color = ui.visuals().weak_text_color();
                                    let icon = ["hash", "mic", "clock", "bolt"]
                                        [row_index * columns + column_index];
                                    crate::icons::icon(ui, icon, 14.0, color);
                                    ui.add(
                                        egui::Label::new(
                                            RichText::new(Self::text(view, label))
                                                .size(13.0)
                                                .weak(),
                                        )
                                        .wrap(),
                                    );
                                });
                                ui.label(RichText::new(value).size(25.0).strong());
                                ui.add(
                                    egui::Label::new(
                                        RichText::new(if hint.is_empty() { " " } else { hint })
                                            .size(13.0)
                                            .weak(),
                                    )
                                    .wrap(),
                                );
                            });
                        }
                    });
                    if row_index + 1 < metrics.len().div_ceil(columns) {
                        ui.add_space(4.0);
                    }
                }
                ui.add_space(8.0);
                let content_width = ui.available_width();
                let wide_layout = content_width >= 780.0;
                if wide_layout {
                    let gap = ui.spacing().item_spacing.x;
                    let left_width = (content_width - gap) * 5.0 / 12.0;
                    let right_width = content_width - gap - left_width;
                    ui.horizontal_top(|row| {
                        let chart_height = row
                            .allocate_ui_with_layout(
                                Vec2::new(left_width, 0.0),
                                egui::Layout::top_down(egui::Align::Min),
                                |panel| self.activity_chart(panel, view, today, panel_height),
                            )
                            .inner;
                        row.allocate_ui_with_layout(
                            Vec2::new(right_width, 0.0),
                            egui::Layout::top_down(egui::Align::Min),
                            |panel| self.recent(panel, view, chart_height),
                        );
                    });
                } else {
                    self.activity_chart(ui, view, today, panel_height);
                    ui.add_space(8.0);
                    self.recent(ui, view, 250.0);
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
