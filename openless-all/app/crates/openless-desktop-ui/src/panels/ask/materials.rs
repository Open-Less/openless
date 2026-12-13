use super::*;
use base64::{engine::general_purpose::STANDARD, Engine};

#[derive(Default)]
pub(super) struct Materials {
    editor: Option<String>,
    manual: Option<String>,
    preview: Option<Preview>,
    preview_reference: bool,
    focus_editor: bool,
    pub(super) invalidated: bool,
}

enum Preview {
    Image(egui::TextureHandle),
    Text(String),
}

impl Materials {
    pub(super) fn changing(&self, connection: &Connection) -> bool {
        connection.busy("ask_set_turn_reference")
            || connection.busy("ask_revoke_turn_reference")
            || connection.busy("ask_new_conversation")
    }

    pub(super) fn busy(&self, connection: &Connection) -> bool {
        self.changing(connection)
            || connection.busy("ask_add_attachment")
            || connection.busy("ask_add_dropped_image")
            || connection.busy("ask_remove_attachment")
            || connection.busy("ask_get_attachment_preview")
    }

    pub(super) fn open(&self) -> bool {
        self.editor.is_some() || self.preview.is_some()
    }

    pub(super) fn has_content(&self, snapshot: &Value) -> bool {
        !rows(&snapshot["attachments"]).is_empty() || snapshot["turnReference"].is_object()
    }

    pub(super) fn dismiss(&mut self, connection: &mut Connection) -> bool {
        if !self.open() && !connection.busy("ask_get_attachment_preview") && !self.preview_reference
        {
            return false;
        }
        if self.changing(connection) {
            return true;
        }
        connection
            .pending
            .retain(|_, (command, _)| *command != "ask_get_attachment_preview");
        self.editor = None;
        self.preview = None;
        self.preview_reference = false;
        true
    }

    pub(super) fn validate(&mut self, snapshot: &Value, connection: &mut Connection) {
        let reference = &snapshot["turnReference"];
        if reference["source"] != "userProvided" {
            self.manual = None;
        }
        if self.preview_reference {
            self.preview = reference["text"]
                .as_str()
                .or(self.manual.as_deref())
                .map(|text| Preview::Text(text.to_owned()));
            if self.preview.is_none() {
                self.preview_reference = false;
                connection.error = Some("askReferenceUnavailable".into());
            }
        }
    }
}

fn image(context: &Context, data: &Value) -> Option<Preview> {
    let bytes = STANDARD.decode(data["dataBase64"].as_str()?).ok()?;
    let icon = eframe::icon_data::from_png_bytes(&bytes).ok()?;
    let size = [icon.width as usize, icon.height as usize];
    let pixels = egui::ColorImage::from_rgba_unmultiplied(size, &icon.rgba);
    Some(Preview::Image(context.load_texture(
        "ask-preview",
        pixels,
        egui::TextureOptions::LINEAR,
    )))
}

// Keep encoded requests below the 16 MiB bridge frame. The native picker can ingest
// larger originals directly through Core's image pipeline without base64 transport.
fn dropped(file: &egui::DroppedFileHandle) -> Option<(String, String)> {
    const MAX: usize = 8 * 1024 * 1024;
    let path = file.path();
    if path
        .metadata()
        .is_ok_and(|meta| !meta.is_file() || meta.len() > MAX as u64)
    {
        return None;
    }
    let bytes = file.bytes().ok()?;
    if bytes.len() > MAX {
        return None;
    }
    let ext = if bytes.starts_with(b"\x89PNG\r\n\x1a\n") {
        "png"
    } else if bytes.starts_with(&[0xff, 0xd8, 0xff]) {
        "jpg"
    } else {
        return None;
    };
    let name = path
        .file_name()
        .map(|name| name.to_string_lossy().into_owned())
        .unwrap_or_else(|| format!("image.{ext}"));
    Some((name, STANDARD.encode(bytes)))
}

impl Ask {
    pub(super) fn reference_used(&self) -> bool {
        let reference = &self.snapshot["turnReference"];
        self.materials.invalidated
            || reference.is_object()
                && (reference["active"] == true
                    || self.snapshot["submission"].is_object()
                    || !rows(&self.snapshot["turns"]).is_empty())
    }

    pub(super) fn material_reply(
        &mut self,
        context: &Context,
        connection: &mut Connection,
        command: &str,
        args: Value,
        data: Value,
    ) {
        match command {
            "ask_get_attachment_preview" => {
                self.materials.preview = match data["kind"].as_str() {
                    Some("image") => image(context, &data),
                    Some("selection") => data["text"]
                        .as_str()
                        .map(|text| Preview::Text(text.to_owned())),
                    _ => None,
                };
                if self.materials.preview.is_none() {
                    connection.error = Some("common.operationFailed".into());
                }
            }
            "ask_revoke_turn_reference" => {
                self.change_session(connection, None);
                self.read_current = true;
                connection.send("ask_new_conversation", Value::Null);
            }
            "ask_set_turn_reference" | "ask_new_conversation" => {
                let draft = std::mem::take(&mut self.composer.text);
                self.change_session(
                    connection,
                    data["conversationId"].as_str().map(str::to_owned),
                );
                if command == "ask_set_turn_reference" {
                    self.materials.manual = args["text"].as_str().map(str::to_owned);
                    self.materials.editor = None;
                    self.composer.replace(draft);
                }
                self.read_current = true;
                connection.refresh = true;
            }
            _ => {}
        }
    }

    pub(super) fn material_actions(
        &mut self,
        ui: &mut Ui,
        labels: &Labels,
        connection: &mut Connection,
        available: bool,
    ) {
        let files = ui.input(|input| input.raw.dropped_files.clone());
        let args = json!({"conversationId":self.conversation});
        if available && !files.is_empty() {
            if let Some((name, bytes)) = (files.len() == 1).then(|| dropped(&files[0])).flatten() {
                connection.send("ask_add_dropped_image", json!({"conversationId":self.conversation,"displayName":name,"dataBase64":bytes}));
            } else {
                connection.error = Some(
                    labels
                        .text(
                            "请拖入一张 PNG 或 JPEG，大图请用添加附件。",
                            "Drop one PNG or JPEG. Use Attach for larger images.",
                        )
                        .into(),
                );
            }
        }
        if ui
            .add_enabled(
                available,
                egui::Button::new(labels.text("附件", "Attach file")),
            )
            .clicked()
        {
            connection.send("ask_add_attachment", args);
        }
        if self.materials.invalidated {
            if ui
                .add_enabled(
                    !self.materials.changing(connection),
                    egui::Button::new(labels.t("askTurnReference.fresh")),
                )
                .clicked()
            {
                connection.send("ask_new_conversation", Value::Null);
            }
        } else if self.snapshot["turnReference"].is_null() {
            if ui
                .add_enabled(
                    available,
                    egui::Button::new(labels.t("askTurnReference.add")),
                )
                .clicked()
            {
                self.materials.editor = Some(String::new());
                self.materials.focus_editor = true;
                ui.ctx().request_repaint();
            }
        } else if self.reference_used()
            && ui
                .add_enabled(
                    !self.materials.busy(connection) && !self.working(),
                    egui::Button::new(labels.t("askTurnReference.fresh")),
                )
                .clicked()
        {
            connection.send(
                "ask_revoke_turn_reference",
                json!({"conversationId":self.conversation}),
            );
        }
        if self.materials.busy(connection) {
            ui.spinner();
        }
    }

    pub(super) fn material_list(
        &mut self,
        ui: &mut Ui,
        labels: &Labels,
        connection: &mut Connection,
    ) {
        let enabled =
            self.connected && !self.materials.busy(connection) && !connection.busy("ask_submit");
        let reference = &self.snapshot["turnReference"];
        if reference.is_object() {
            ui.horizontal_wrapped(|ui| {
                let source = if reference["source"] == "userProvided" {
                    "askTurnReference.userProvided"
                } else {
                    "askTurnReference.originalInputAccessibility"
                };
                if ui
                    .add_enabled(enabled, egui::Button::new(labels.t(source)))
                    .clicked()
                {
                    self.materials.preview_reference = true;
                    connection
                        .pending
                        .retain(|_, (name, _)| *name != "ask_snapshot");
                    connection.refresh = true;
                    ui.ctx().request_repaint();
                }
                if ui
                    .add_enabled(
                        enabled,
                        egui::Button::new(labels.t("askTurnReference.remove")),
                    )
                    .clicked()
                {
                    connection.send(
                        "ask_revoke_turn_reference",
                        json!({"conversationId":self.conversation}),
                    );
                }
            });
        }
        for item in rows(&self.snapshot["attachments"]) {
            let args =
                json!({"conversationId":self.conversation,"attachmentId":item["attachmentId"]});
            ui.horizontal_wrapped(|ui| {
                if ui
                    .add_enabled(enabled, egui::Button::new("×"))
                    .on_hover_text(labels.t("common.delete"))
                    .clicked()
                {
                    connection.send("ask_remove_attachment", args.clone());
                }
                let name = item["displayName"].as_str().unwrap_or_default();
                if item["preview"].is_object() && item["state"] == "ready" {
                    if ui
                        .add_enabled(enabled, egui::Button::new(name).wrap())
                        .clicked()
                    {
                        connection.send("ask_get_attachment_preview", args);
                    }
                } else {
                    ui.label(name);
                }
                if let Some(pages) = item["pageCount"].as_u64() {
                    ui.weak(format!("PDF · {pages}"));
                }
                if let Some(app) = item["sourceApp"].as_str() {
                    ui.weak(app);
                }
                if item["state"] == "processing" {
                    ui.spinner();
                }
                if item["state"] == "error" {
                    ui.colored_label(
                        ui.visuals().error_fg_color,
                        labels.error(&error_text(&item["error"])),
                    );
                }
            });
            if let Some(text) = item["preview"]["text"].as_str() {
                ui.add(egui::Label::new(text).truncate())
                    .on_hover_text(text);
            }
        }
    }

    pub(super) fn show_material(
        &mut self,
        ui: &mut Ui,
        labels: &Labels,
        connection: &mut Connection,
    ) {
        let busy = self.materials.changing(connection);
        let height = (ui.available_height() - 56.0).max(44.0);
        egui::ScrollArea::vertical()
            .id_salt("material")
            .max_height(height)
            .auto_shrink([false, false])
            .show(ui, |ui| {
                if let Some(text) = &mut self.materials.editor {
                    ui.label(labels.t("askTurnReference.text"));
                    let response = ui.add(
                        egui::TextEdit::multiline(text)
                            .id(ui.make_persistent_id(("reference", &self.conversation)))
                            .interactive(!busy)
                            .desired_width(ui.available_width())
                            .desired_rows(3),
                    );
                    if std::mem::take(&mut self.materials.focus_editor) {
                        response.request_focus();
                    }
                    if text.chars().count() > 4000 {
                        ui.colored_label(
                            ui.visuals().error_fg_color,
                            labels.t("askTurnReference.askReferenceLimit"),
                        );
                    }
                } else if let Some(preview) = &self.materials.preview {
                    match preview {
                        Preview::Text(text) => {
                            ui.add(egui::Label::new(text.as_str()).wrap().selectable(true));
                        }
                        Preview::Image(texture) => {
                            let size = texture.size_vec2();
                            let scale = (ui.available_width() / size.x).min(1.0);
                            ui.image((texture.id(), size * scale));
                        }
                    }
                }
            });
        ui.horizontal_wrapped(|ui| {
            if ui
                .add_enabled(!busy, egui::Button::new(labels.t("common.close")))
                .clicked()
            {
                self.materials.dismiss(connection);
                self.composer.activate();
            }
            if let Some(text) = &self.materials.editor {
                let valid = !busy && !text.trim().is_empty() && text.chars().count() <= 4000;
                let key = if self.snapshot["submission"].is_object()
                    || !rows(&self.snapshot["turns"]).is_empty()
                    || self.materials.has_content(&self.snapshot)
                {
                    "askTurnReference.startWithReference"
                } else {
                    "askTurnReference.attach"
                };
                if ui
                    .add_enabled(valid, egui::Button::new(labels.t(key)).wrap())
                    .clicked()
                {
                    connection.send(
                        "ask_set_turn_reference",
                        json!({"conversationId":self.conversation,"text":text}),
                    );
                }
            }
        });
    }
}
