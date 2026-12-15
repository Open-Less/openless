use super::*;

const YEAR_COLUMNS: usize = 53;
const CELL: f32 = 11.0;
const CELL_GAP: f32 = 3.0;
pub(super) const STRIDE: f32 = CELL + CELL_GAP;
const GRID_WIDTH: f32 = YEAR_COLUMNS as f32 * STRIDE - CELL_GAP;

pub(super) fn grid_scale(width: f32) -> f32 {
    ((width - 1.0) / GRID_WIDTH).clamp(0.44, 1.0)
}

impl Overview {
    pub(super) fn heatmap(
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
                        ui.painter().rect_stroke(
                            cell.expand(1.0),
                            3.5,
                            egui::Stroke::new(1.2, ui.visuals().text_color().gamma_multiply(0.7)),
                            egui::StrokeKind::Outside,
                        );
                        hovered = day
                            .filter(|day| *day < activity.year_dates.len())
                            .map(|day| (day, count));
                    }
                }
                if let (Some(pos), Some((day, count))) = (pointer, hovered) {
                    let label = Self::translated(
                        view,
                        "overview.activityCount",
                        "{{count}}",
                        &Self::number(view, count),
                    );
                    crate::motion::cursor_tip(
                        ui,
                        ui.scope_id().with("overview-heatmap-tip"),
                        pos,
                        &local_date(&activity.year_dates[day], view.locale, true),
                        Some(&label),
                    );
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
}
