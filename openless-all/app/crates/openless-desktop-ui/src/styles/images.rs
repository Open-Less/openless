use super::*;
use base64::Engine;
use std::collections::HashMap;

const ICON: &str = "styles.pack.icon";
const PICK: &str = "pick_style_pack_icon";
const SET: &str = "set_style_pack_icon";
pub(super) const APPS: &str = "get_input_app_icons";

#[derive(Default)]
pub(super) struct Images {
    packs: HashMap<String, Option<egui::TextureHandle>>,
    revision: u64,
    reading: Option<(String, u64)>,
    picking: Option<(String, u64)>,
    invalid: Option<String>,
    apps: HashMap<String, egui::TextureHandle>,
    apps_revision: u64,
}

fn texture(ui: &egui::Ui, data: &Value) -> Option<egui::TextureHandle> {
    let encoded = data.as_str()?.strip_prefix("data:image/png;base64,")?;
    if encoded.len() > 1024 * 1024 {
        return None;
    }
    let png = base64::engine::general_purpose::STANDARD
        .decode(encoded)
        .ok()?;
    for offset in [16, 20] {
        let dimension = u32::from_be_bytes(png.get(offset..offset + 4)?.try_into().ok()?);
        if !(1..=1024).contains(&dimension) {
            return None;
        }
    }
    let icon = eframe::icon_data::from_png_bytes(&png).ok()?;
    let size = [icon.width as usize, icon.height as usize];
    Some(ui.ctx().load_texture(
        "style-icon",
        egui::ColorImage::from_rgba_unmultiplied(size, &icon.rgba),
        egui::TextureOptions::LINEAR,
    ))
}

impl Images {
    pub(super) fn sync(&mut self, ui: &egui::Ui, view: &mut crate::View<'_>) {
        if !view.loading(PICK) {
            if let Some((id, before)) = self.picking.take() {
                let source = view.data(PICK);
                if view.settled(PICK) && view.revision(PICK) > before && !source.is_null() {
                    if let Some(png) = source
                        .as_str()
                        .and_then(openless_capsule::icons::style_icon_png)
                    {
                        view.run(SET, json!({"id":id, "png":png}), &[PACKS]);
                    } else {
                        self.invalid = Some(id);
                    }
                }
            }
        }
        if view.loading(PACKS) {
            return;
        }
        if self.revision != view.revision(PACKS) {
            self.revision = view.revision(PACKS);
            self.packs.clear();
            self.reading = None;
        }
        if view.loading(ICON) {
            return;
        }
        if let Some((id, before)) = self.reading.take() {
            if view.revision(ICON) > before && view.settled(ICON) {
                self.packs.insert(id, texture(ui, view.data(ICON)));
            }
        }
        // The store uses static keys. Only one pack owns the read slot at a time.
        if let Some(pack) = array(view.data(PACKS)).iter().find(|pack| {
            !text(pack, "iconPath").is_empty() && !self.packs.contains_key(text(pack, "id"))
        }) {
            let id = text(pack, "id");
            self.reading = Some((id.to_owned(), view.revision(ICON)));
            view.query(
                ICON,
                "read_style_pack_icon",
                json!({"id":id,"revision":self.revision}),
            );
        }
    }

    pub(super) fn pack(&mut self, ui: &mut egui::Ui, view: &mut crate::View<'_>, pack: &Value) {
        let id = text(pack, "id");
        let hint = interpolate(
            view.t("style.pack.uploadIcon"),
            &[("name", &pack_name(pack, view))],
        );
        let ready = self.picking.is_none() && !view.busy(SET) && !view.loading(PACKS);
        ui.add_enabled_ui(ready, |ui| {
            let (rect, response) =
                ui.allocate_exact_size(egui::Vec2::splat(32.0), egui::Sense::click());
            crate::ui::hover(ui, &response, false, 8);
            if let Some(Some(icon)) = self.packs.get(id) {
                egui::Image::from_texture(icon).paint_at(ui, rect.shrink(3.0));
            } else {
                let icon = match text(pack, "baseMode") {
                    "structured" => "layout",
                    "formal" => "doc",
                    _ => "feather",
                };
                ui.painter()
                    .circle_filled(rect.center(), 16.0, ui.visuals().faint_bg_color);
                crate::icons::paint(ui, icon, rect.center(), 18.0, crate::ui::secondary(ui));
            }
            response.widget_info(|| egui::WidgetInfo::labeled(egui::Role::Button, true, &hint));
            if response.on_hover_text(&hint).clicked() {
                self.invalid = None;
                self.picking = Some((id.to_owned(), view.revision(PICK)));
                view.query(
                    PICK,
                    PICK,
                    json!({"request":uuid::Uuid::new_v4().to_string()}),
                );
            }
            if !text(pack, "iconPath").is_empty()
                && ui.small_button(view.t("style.pack.resetIcon")).clicked()
            {
                self.invalid = None;
                view.run(SET, json!({"id":id,"png":null}), &[PACKS]);
            }
        });
        if self.invalid.as_deref() == Some(id) {
            ui.colored_label(
                ui.visuals().error_fg_color,
                view.t("style.pack.iconInvalid"),
            );
        }
    }

    pub(super) fn app(&mut self, ui: &mut egui::Ui, view: &crate::View<'_>, id: &str) {
        if view.loading(APPS) {
            return;
        }
        if self.apps_revision != view.revision(APPS) {
            self.apps_revision = view.revision(APPS);
            self.apps.clear();
        }
        if !self.apps.contains_key(id) {
            if let Some(icon) = texture(ui, &view.data(APPS)[id]) {
                self.apps.insert(id.into(), icon);
            }
        }
        if let Some(icon) = self.apps.get(id) {
            ui.add(egui::Image::from_texture(icon).fit_to_exact_size(egui::Vec2::splat(22.0)));
        }
    }
}
