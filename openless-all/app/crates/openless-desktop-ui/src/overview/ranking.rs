use crate::{icons, ui as design, View};
use base64::{engine::general_purpose::STANDARD, Engine};
use egui::{vec2, Align2, ColorImage, FontId, Rect, Sense, TextureHandle, Ui, Vec2};
use serde_json::json;

#[derive(Default)]
pub(super) struct Ranking {
    revision: (i32, u64, u64),
    rows: Vec<(String, u64, Option<TextureHandle>)>,
    expanded: bool,
}

const APPS: &str = "get_activity_apps";
const ICONS: &str = "get_activity_app_icons";

impl Ranking {
    pub(super) fn extra_height(&self) -> f32 {
        if self.expanded {
            34.0 * self.rows.len() as f32 + 8.0
        } else {
            0.0
        }
    }

    pub(super) fn refresh(&mut self, ui: &Ui, view: &mut View<'_>, year: i32) {
        view.query(APPS, APPS, json!({"year":year}));
        let rows = view
            .data(APPS)
            .as_array()
            .map(Vec::as_slice)
            .unwrap_or_default();
        if !rows.is_empty() && !cfg!(target_os = "linux") {
            view.query(ICONS, ICONS, json!({"year":year}));
        }
        let revision = (year, view.revision(APPS), view.revision(ICONS));
        if self.revision == revision {
            return;
        }
        self.revision = revision;
        self.rows.clear();
        self.rows.extend(
            rows.iter()
                .filter_map(|row| Some((row[0].as_str()?.to_owned(), row[1].as_u64()?, None))),
        );
        self.rows.sort_by_key(|row| std::cmp::Reverse(row.1));
        self.rows.truncate(5);
        if self.rows.is_empty() {
            self.expanded = false;
        }
        for (name, _, texture) in &mut self.rows {
            *texture = view.data(ICONS)[name.as_str()]
                .as_str()
                .and_then(|url| load(ui, url));
        }
    }

    pub(super) fn show(&mut self, ui: &mut Ui, view: &View<'_>, vertical: bool) {
        let header_height = if vertical { 52.0 } else { 44.0 };
        let height = header_height + self.extra_height();
        let (_, area) = ui.allocate_space(vec2(ui.available_width(), height));
        let surface = if ui.visuals().dark_mode {
            egui::Color32::from_rgb(31, 31, 34)
        } else {
            ui.visuals().panel_fill
        };
        ui.painter().rect_filled(area, 18, surface);
        ui.painter().rect_stroke(
            area,
            18,
            ui.visuals().window_stroke,
            egui::StrokeKind::Inside,
        );
        let mut header = area;
        header.set_height(header_height);
        if self.rows.is_empty() {
            let key = if view.loading(APPS) {
                "common.loading"
            } else if view.data(APPS).is_array() {
                "overview.activityAppsLabel"
            } else {
                "overview.activityAppsError"
            };
            design::line(
                ui,
                header.shrink2(vec2(16.0, 0.0)),
                view.t(key),
                FontId::proportional(14.0),
                ui.visuals().text_color(),
            );
            return;
        }
        let button = ui.interact(header, ui.scope_id().with("apps"), Sense::click());
        let label = view.t(if self.expanded {
            "overview.activityAppsHide"
        } else {
            "overview.activityAppsShow"
        });
        button.widget_info(|| {
            egui::WidgetInfo::selected(egui::Role::Button, true, self.expanded, label)
        });
        if button.clicked() {
            self.expanded = !self.expanded;
            ui.ctx().request_repaint();
        }
        let ink = design::secondary(ui);
        let muted = ui.visuals().weak_text_color();
        let center = header.right_center() - vec2(28.0, 0.0);
        ui.painter()
            .circle_stroke(center, 11.0, egui::Stroke::new(1.5, design::dim(ui)));
        let angle =
            ui.ctx().animate_bool(button.id.with("turn"), self.expanded) * std::f32::consts::PI;
        icons::rotated(ui, "chevDown", center, 15.0, muted, angle);
        let mut title = header.shrink2(vec2(16.0, 0.0));
        title.max.x = center.x - 22.0;
        if !self.expanded {
            for (_, _, texture) in self.rows.iter().take(3).rev() {
                if let Some(texture) = texture {
                    let rect = Rect::from_center_size(
                        egui::pos2(title.max.x - 11.0, center.y),
                        Vec2::splat(23.0),
                    );
                    egui::Image::from_texture(texture).paint_at(ui, rect);
                    title.max.x -= 20.0;
                }
            }
        }
        design::line(
            ui,
            title,
            view.t("overview.activityAppsLabel"),
            FontId::proportional(14.0),
            ui.visuals().text_color(),
        );
        if self.expanded {
            for (index, (name, count, icon)) in self.rows.iter().enumerate() {
                let point = header.left_bottom() + vec2(26.0, 17.0 + index as f32 * 34.0);
                if let Some(texture) = icon {
                    egui::Image::from_texture(texture)
                        .paint_at(ui, Rect::from_center_size(point, Vec2::splat(24.0)));
                } else {
                    ui.painter().text(
                        point,
                        Align2::CENTER_CENTER,
                        index + 1,
                        FontId::monospace(12.0),
                        muted,
                    );
                }
                let counter = ui.painter().text(
                    egui::pos2(area.right() - 20.0, point.y),
                    Align2::RIGHT_CENTER,
                    super::Overview::number(view, *count),
                    design::medium(13.0),
                    muted,
                );
                let rect = Rect::from_min_size(
                    point + vec2(22.0, -13.0),
                    vec2(counter.left() - point.x - 32.0, 26.0),
                );
                design::line(ui, rect, name, FontId::proportional(13.0), ink);
            }
        }
    }
}

fn load(ui: &Ui, url: &str) -> Option<TextureHandle> {
    let encoded = url.strip_prefix("data:image/png;base64,")?;
    if encoded.len() > 1_048_576 {
        return None;
    }
    let bytes = STANDARD.decode(encoded).ok()?;
    let icon = eframe::icon_data::from_png_bytes(&bytes).ok()?;
    let size = [icon.width as usize, icon.height as usize];
    Some(ui.ctx().load_texture(
        "activity-icon",
        ColorImage::from_rgba_unmultiplied(size, &icon.rgba),
        egui::TextureOptions::LINEAR,
    ))
}
