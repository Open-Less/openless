use super::presentation::{field, ordinal};
use crate::{ui as design, View};
use base64::{engine::general_purpose::STANDARD, Engine};
use egui::{TextureHandle, Ui};
use serde_json::{json, Value};
use std::collections::HashMap;

const READ: &str = "read_history_reference_image";
const NOTE_IMAGE: &str = "quick-note-image";
const DELETE: &str = "delete_history_reference_image";

#[derive(Default)]
pub(super) struct Materials {
    images: HashMap<String, Option<TextureHandle>>,
    pending: Option<String>,
    preview: Option<(String, TextureHandle)>,
    revision: u64,
    copied: Option<(u64, f64)>,
}

impl Materials {
    pub fn show(&mut self, ui: &mut Ui, view: &mut View<'_>, item: &Value, notes: bool) {
        let slot = if notes { NOTE_IMAGE } else { READ };
        let Some(references) = item["references"]
            .as_array()
            .filter(|refs| !refs.is_empty())
        else {
            return;
        };
        let id = field(item, "id");
        if self.revision != view.success(DELETE) {
            *self = Self {
                revision: view.success(DELETE),
                ..Self::default()
            };
        }
        if !view.loading(slot) {
            if let Some(file) = self.pending.take() {
                if view.settled(slot) {
                    let image = view.data(slot).as_str().and_then(|url| decode(ui, url));
                    self.images.insert(file, image);
                }
            }
        }
        ui.separator();
        ui.weak(view.t("history.copiedContent"));
        let mut number = 0;
        for reference in references {
            let sequence = reference["sequence"].as_u64().unwrap_or_default();
            if reference["kind"] != "image" {
                let value = ["text", "url", "name", "renderedToken"]
                    .iter()
                    .map(|key| field(reference, key))
                    .find(|v| !v.is_empty())
                    .unwrap_or_default();
                ui.add(egui::Label::new(value).wrap().selectable(true));
                if matches!(reference["kind"].as_str(), Some("link" | "text")) && !value.is_empty()
                {
                    let copied = self
                        .copied
                        .is_some_and(|(n, until)| n == sequence && ui.ctx().time() < until);
                    if ui
                        .small_button(view.t(if copied {
                            "common.copied"
                        } else {
                            "common.copy"
                        }))
                        .clicked()
                    {
                        ui.ctx().copy_text(value.to_owned());
                        self.copied = Some((sequence, ui.ctx().time() + 1.5));
                        ui.ctx().request_repaint_after_secs(1.5);
                    }
                }
                continue;
            }
            number += 1;
            let index = reference["imageIndex"]
                .as_u64()
                .filter(|i| *i > 0)
                .unwrap_or(number);
            let label = view
                .t("history.copiedImageLabel")
                .replace("{{index}}", &ordinal(index, view.locale));
            let file = field(reference, "storedFile");
            if file.is_empty() {
                ui.weak(label);
                continue;
            }
            if !self.images.contains_key(file)
                && self.pending.is_none()
                && !view.loading(slot)
                && !view.busy(DELETE)
            {
                view.query(slot, READ, json!({"sessionId":id,"fileName":file}));
                self.pending = Some(file.to_owned());
                ui.ctx().request_repaint();
            }
            match self.images.get(file) {
                Some(Some(texture)) => {
                    let size = texture.size_vec2();
                    let scale = (ui.available_width() / size.x).min(110.0 / size.y).min(1.0);
                    let thumb =
                        egui::Image::new((texture.id(), size * scale)).sense(egui::Sense::click());
                    if ui
                        .add(thumb)
                        .on_hover_text(
                            view.t("history.previewCopiedImage")
                                .replace("{{label}}", &label),
                        )
                        .clicked()
                    {
                        self.preview = Some((label.clone(), texture.clone()));
                    }
                }
                None => {
                    ui.spinner();
                }
                Some(None) => {}
            }
            ui.horizontal_wrapped(|ui| {
                ui.weak(label.as_str());
                if ui
                    .add_enabled(
                        !view.busy(DELETE),
                        egui::Button::new(view.t("history.deleteCopiedImage")),
                    )
                    .clicked()
                {
                    view.confirm(
                        view.t("history.confirmDeleteCopiedImage")
                            .replace("{{label}}", &label),
                        DELETE,
                        json!({"sessionId":id,"sequence":sequence}),
                        &["history", READ],
                    );
                }
            });
        }
        if let Some((label, texture)) = &self.preview {
            if design::dialog(ui, "history-image", label, 760.0, |ui| {
                let size = texture.size_vec2();
                let scale = (ui.available_width() / size.x)
                    .min((ui.ctx().content_rect().height() - 200.0).max(80.0) / size.y)
                    .min(1.0);
                ui.image((texture.id(), size * scale));
                ui.button(view.t("common.close")).clicked()
            }) {
                self.preview = None;
            }
        }
    }
}

fn decode(ui: &Ui, url: &str) -> Option<TextureHandle> {
    let (_, encoded) = url.split_once(";base64,")?;
    let bytes = STANDARD.decode(encoded).ok()?;
    let image = eframe::icon_data::from_png_bytes(&bytes).ok()?;
    let size = [image.width as usize, image.height as usize];
    if size.contains(&0) {
        return None;
    }
    Some(ui.ctx().load_texture(
        "history-image",
        egui::ColorImage::from_rgba_unmultiplied(size, &image.rgba),
        egui::TextureOptions::LINEAR,
    ))
}
