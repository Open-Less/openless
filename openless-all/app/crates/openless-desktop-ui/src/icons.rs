use egui::{Color32, Pos2, Rect, Response, Sense, Ui, Vec2};
use std::sync::OnceLock;

pub(crate) fn paint(ui: &Ui, name: &str, center: Pos2, size: f32, color: Color32) {
    rotated(ui, name, center, size, color, 0.0);
}

pub(crate) fn rotated(ui: &Ui, name: &str, center: Pos2, size: f32, color: Color32, angle: f32) {
    let rect = Rect::from_center_size(center, Vec2::splat(size));
    if !ui.is_rect_visible(rect) {
        return;
    }
    static GLYPHS: OnceLock<serde_json::Value> = OnceLock::new();
    let glyphs = GLYPHS.get_or_init(|| {
        let mut data: serde_json::Value =
            serde_json::from_str(include_str!("../icons.json")).expect("desktop icons");
        data["icons"].take()
    });
    let Some(svg) = glyphs[name].as_str() else {
        debug_assert!(false, "unknown desktop icon {name}");
        return;
    };
    if let Some(texture) = openless_capsule::icons::svg_texture(ui.ctx(), name, svg, size) {
        egui::Image::from_texture(&texture)
            .tint(color)
            .rotate(angle, Vec2::splat(0.5))
            .paint_at(ui, rect);
    }
}

pub(crate) fn icon(ui: &mut Ui, name: &str, size: f32, color: Color32) -> Response {
    let (rect, response) = ui.allocate_exact_size(Vec2::splat(size), Sense::hover());
    paint(ui, name, rect.center(), size, color);
    response
}
