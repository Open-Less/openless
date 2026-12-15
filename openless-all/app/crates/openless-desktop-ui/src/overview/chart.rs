use super::*;

impl Overview {
    pub(super) fn activity_chart(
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
                    if view.loading("get_activity_stats") {
                        let sk_h = (content_height - 54.0).max(80.0);
                        let (sk_rect, _) = ui.allocate_exact_size(
                            Vec2::new(ui.available_width(), sk_h),
                            egui::Sense::hover(),
                        );
                        let count = 7usize;
                        let gap = 6.0;
                        let bw = ((sk_rect.width() - gap * (count - 1) as f32) / count as f32).max(4.0);
                        let heights = [0.35_f32, 0.55, 0.85, 0.65, 0.72, 0.48, 0.40];
                        for i in 0..count {
                            let h = (sk_rect.height() - 16.0) * heights[i];
                            let x = sk_rect.left() + i as f32 * (bw + gap);
                            let r = egui::Rect::from_min_max(
                                egui::pos2(x, sk_rect.bottom() - 8.0 - h),
                                egui::pos2(x + bw, sk_rect.bottom() - 8.0),
                            );
                            design::skeleton_rect(ui, r, 5.0);
                        }
                        return;
                    }
                    ui.label(Self::text(view, "overview.activityLoadError"));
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
                let mut hovered_tip: Option<(egui::Pos2, String, String)> = None;
                for (index, (date, value)) in bars.iter().enumerate() {
                    let height =
                        ((baseline - chart_top) * (*value as f32 / tallest as f32)).max(2.0);
                    let left = rect.left() + index as f32 * (bar_width + gap);
                    let bar = egui::Rect::from_min_max(
                        egui::pos2(left, baseline - height),
                        egui::pos2(left + bar_width, baseline),
                    );
                    let hover_rect = egui::Rect::from_min_max(
                        egui::pos2(left.max(rect.left()), rect.top()),
                        egui::pos2(bar.right().min(rect.right()), baseline),
                    );
                    let bar_resp = ui.interact(
                        hover_rect,
                        ui.scope_id().with(("activity_day", date)),
                        egui::Sense::hover(),
                    );
                    let hover_t = crate::motion::spring_bool(
                        ui,
                        bar_resp.id.with("bar-hover"),
                        bar_resp.hovered(),
                        crate::motion::DURATION_HOVER,
                        crate::motion::ease_out,
                    );
                    let today = index + 1 == bars.len();
                    let base_color = if today {
                        ui.visuals().hyperlink_color
                    } else {
                        MUTED
                    };
                    let opacity = if *value == 0 {
                        0.15 + 0.18 * hover_t
                    } else if today {
                        1.0
                    } else {
                        0.82 + 0.18 * hover_t
                    };
                    let bar_color = if hover_t > 0.01 && !today && *value > 0 {
                        base_color.lerp_to_gamma(ui.visuals().hyperlink_color, hover_t * 0.45)
                    } else {
                        base_color
                    };
                    let lifted_bar = egui::Rect::from_min_max(
                        egui::pos2(bar.left(), (bar.top() - 1.5 * hover_t).max(chart_top)),
                        bar.max,
                    );
                    painter.rect_filled(
                        lifted_bar,
                        if dense { 2.0 } else { 4.0 },
                        bar_color.gamma_multiply(opacity),
                    );
                    if !dense {
                        let label = Self::period_value(view, *value, self.metric);
                        let font = if today {
                            design::semibold(9.5)
                        } else {
                            egui::FontId::proportional(9.5)
                        };
                        let mut layout =
                            egui::text::LayoutJob::simple_singleline(label, font, bar_color);
                        layout.wrap.max_width = bar_width;
                        layout.wrap.max_rows = 1;
                        layout.wrap.break_anywhere = true;
                        let galley = painter.layout_job(layout);
                        let center = egui::pos2(bar.center().x, rect.top() + 7.0);
                        painter.galley(center - galley.size() / 2.0, galley, bar_color);
                    }
                    if let Some(pos) = bar_resp.hover_pos() {
                        hovered_tip = Some((
                            pos,
                            local_date(date, view.locale, true),
                            Self::period_value(view, *value, self.metric),
                        ));
                    }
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
                if let Some((pos, date_str, val_str)) = hovered_tip {
                    crate::motion::cursor_tip(
                        ui,
                        ui.scope_id().with("overview-chart-tip"),
                        pos,
                        &date_str,
                        Some(&val_str),
                    );
                }
            })
            .response
            .rect
            .height()
    }
}
