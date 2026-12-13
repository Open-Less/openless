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
    preview: Option<(String, String)>,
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
            *self = Self::default();
            return;
        };
        let id = field(item, "id");
        if self.revision != view.success(DELETE) {
            *self = Self {
                revision: view.success(DELETE),
                ..Self::default()
            };
        }
        // A history refresh can remove an archive while this record stays selected.
        let referenced = |name: &str| {
            references
                .iter()
                .any(|r| r["kind"] == "image" && r["storedFile"] == name)
        };
        self.images.retain(|name, _| referenced(name));
        if self
            .preview
            .as_ref()
            .is_some_and(|(file, _)| !referenced(file))
        {
            self.preview = None;
        }
        if !view.loading(slot) {
            if let Some(file) = self.pending.take() {
                if referenced(&file) && view.settled(slot) {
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
            if file.is_empty() || sequence == 0 || sequence > u64::from(u32::MAX) {
                ui.weak(label);
                continue;
            }
            if !self.images.contains_key(file)
                && self.pending.is_none()
                && !view.loading(slot)
                && !view.busy(DELETE)
                && !view.loading("history")
            {
                // A new selection or retry must revalidate the archive, even if the
                // previous read had identical arguments. Invalidation runs after submit.
                if view.settled(slot) {
                    view.actions.invalidate.push(slot);
                } else {
                    view.query(slot, READ, json!({"sessionId":id,"fileName":file}));
                    self.pending = Some(file.to_owned());
                }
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
                        self.preview = Some((file.to_owned(), label.clone()));
                    }
                }
                None => {
                    ui.spinner();
                    continue;
                }
                Some(None) => {}
            }
            ui.horizontal_wrapped(|ui| {
                ui.weak(label.as_str());
                if self.images.get(file).is_some_and(Option::is_none)
                    && ui.small_button(view.t("emptyStates.tryAgain")).clicked()
                {
                    self.images.remove(file);
                    ui.ctx().request_repaint();
                }
                if ui
                    .add_enabled(
                        !view.busy(DELETE) && !view.loading("history"),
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
        if let Some((file, label)) = &self.preview {
            let Some(Some(texture)) = self.images.get(file) else {
                return;
            };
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
    let (mime, encoded) = url.strip_prefix("data:image/")?.split_once(";base64,")?;
    if !matches!(
        mime,
        "png" | "jpeg" | "gif" | "webp" | "bmp" | "tiff" | "heic"
    ) {
        return None;
    }
    let bytes = STANDARD.decode(encoded).ok()?;
    // A small compressed PNG can exceed the texture budget when expanded.
    if bytes.starts_with(b"\x89PNG\r\n\x1a\n") {
        let width = u32::from_be_bytes(bytes.get(16..20)?.try_into().ok()?);
        let height = u32::from_be_bytes(bytes.get(20..24)?.try_into().ok()?);
        if width == 0 || height == 0 || u64::from(width) * u64::from(height) > 40_000_000 {
            return None;
        }
    }
    let image = eframe::icon_data::from_png_bytes(&bytes).ok()?;
    let width = image.width as usize;
    let height = image.height as usize;
    if width == 0 || height == 0 || width.checked_mul(height)?.checked_mul(4)? != image.rgba.len() {
        return None;
    }
    // Keep only the resolution needed by the lightbox, including HiDPI displays.
    let edge = 2048_usize;
    let longest = width.max(height);
    let color = if longest <= edge {
        egui::ColorImage::from_rgba_unmultiplied([width, height], &image.rgba)
    } else {
        let w = (width * edge / longest).max(1);
        let h = (height * edge / longest).max(1);
        let mut pixels = Vec::with_capacity(w * h * 4);
        for y in 0..h {
            let row = (y * height / h) * width;
            for x in 0..w {
                let start = 4 * (row + x * width / w);
                pixels.extend_from_slice(&image.rgba[start..start + 4]);
            }
        }
        egui::ColorImage::from_rgba_unmultiplied([w, h], &pixels)
    };
    Some(
        ui.ctx()
            .load_texture("history-image", color, egui::TextureOptions::LINEAR),
    )
}
