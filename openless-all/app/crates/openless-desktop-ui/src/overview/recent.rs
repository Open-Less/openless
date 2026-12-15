use super::*;

impl Overview {
    pub(super) fn recent(&mut self, ui: &mut egui::Ui, view: &mut View<'_>, panel_height: f32) {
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
            if view.loading("history") {
                egui::Frame::new()
                    .inner_margin(egui::Margin::symmetric(12, 8))
                    .show(ui, |ui| {
                        design::skeleton_rows(ui, 3, 66.0, 12.0);
                    });
                return;
            }
            ui.vertical_centered(|ui| {
                ui.add_space((ui.available_height() / 2.0 - 36.0).max(0.0));
                ui.weak(view.t(if history.is_object() {
                    "emptyStates.firstUse.recentTitle"
                } else {
                    "overview.recentLoadFailed"
                }));
                if history.is_object() {
                    shortcut_hint(ui, view, false);
                } else {
                    retry(ui, view, "history");
                }
            });
            return;
        }
        let row_height = 74.0;
        let card_bg = ui.visuals().window_fill();
        let recent_scroll = egui::ScrollArea::vertical()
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
                        crate::motion::push_toast(
                            ui.ctx(),
                            view.t("common.copied"),
                            crate::motion::ToastTone::Success,
                        );
                        ui.ctx().request_repaint_after_secs(1.5);
                    }
                }
            });
        design::scroll_fade_masks_rounded(ui, &recent_scroll, card_bg, 20.0, 28.0);
    }
}
