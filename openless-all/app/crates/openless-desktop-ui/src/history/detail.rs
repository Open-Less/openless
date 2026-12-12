use super::presentation::{
    clock, field, format_duration, format_referenced_text, original, style_label,
};
use super::{History, Tab, HISTORY_INVALIDATION, PLAYBACK};
use crate::{icons, ui as design, View};
use egui::{vec2, Align, Align2, FontId, Layout, Rect, RichText, Sense, Ui, Vec2};
use serde_json::{json, Value};

impl History {
    pub(super) fn detail(&mut self, ui: &mut Ui, view: &mut View<'_>, item: &Value, notes: bool) {
        let id = field(item, "id");
        let style = style_label(item, view);
        let (_, header) = ui.allocate_space(vec2(ui.available_width(), 35.0));
        let action =
            Rect::from_center_size(header.right_center() - vec2(18.0, 0.0), Vec2::splat(35.0));
        let menu = ui.interact(action, ui.scope_id().with(("actions", id)), Sense::click());
        menu.widget_info(|| {
            egui::WidgetInfo::labeled(egui::Role::Button, true, view.t("history.actionMenu"))
        });
        let fill = if menu.hovered() {
            ui.visuals().widgets.active.weak_bg_fill
        } else {
            ui.visuals().widgets.hovered.weak_bg_fill
        };
        ui.painter().circle_filled(action.center(), 17.5, fill);
        icons::paint(
            ui,
            "line-more-horizontal",
            action.center(),
            16.0,
            design::secondary(ui),
        );
        egui::Popup::menu(&menu).show(|ui| self.actions(ui, view, item, notes));
        menu.on_hover_text(view.t("history.actionMenu"));
        let muted = ui.visuals().weak_text_color();
        let time = ui.painter().text(
            header.left_center(),
            Align2::LEFT_CENTER,
            clock(item, view),
            FontId::monospace(13.0),
            muted,
        );
        let duration = format_duration(view, item["durationMs"].as_u64().unwrap_or_default());
        let recorded = view
            .t("history.recorded")
            .replace("{{duration}}", &duration);
        let space = (action.left() - time.right() - 26.0).max(0.0);
        let width = ui
            .painter()
            .layout_no_wrap(style.clone(), design::medium(10.5), muted)
            .size()
            .x
            + 16.0;
        let pill = Rect::from_min_size(
            time.right_center() + vec2(10.0, -12.0),
            vec2(width.min(space * 0.55), 24.0),
        );
        ui.painter()
            .rect_filled(pill, 12, ui.visuals().faint_bg_color);
        design::line(
            ui,
            pill.shrink2(vec2(8.0, 0.0)),
            &style,
            design::medium(10.5),
            muted,
        );
        let remaining = Rect::from_min_max(
            pill.right_top() + vec2(10.0, 0.0),
            action.left_bottom() - vec2(5.0, 5.0),
        );
        design::line(
            ui,
            remaining,
            &recorded,
            FontId::proportional(12.0),
            design::dim(ui),
        );
        if self.player_open {
            self.playback(ui, view, id);
        }
        pipeline(ui, view, item);
        let (_, content) = ui.allocate_space(ui.available_size().max(Vec2::ZERO));
        if content.height() < 40.0 {
            return;
        }
        ui.painter()
            .rect_filled(content, 14, ui.visuals().panel_fill);
        let mut body = design::child(ui, content.shrink2(vec2(12.0, 10.0)), ("body", id));
        let ui = &mut body;
        let transcript = view.data("retranscribe_recording");
        let transcribed = transcript["sessionId"] == id
            && transcript["updatedEntry"]["id"]
                .as_str()
                .is_none_or(|updated| updated == id);
        let pending = self.retranscribing && view.busy("retranscribe_recording");
        if self.tab == Tab::Retranscription && !pending && !transcribed {
            self.tab = Tab::Final;
        }
        let summary = if original(item) || item["source"] == "voice_edit" {
            style
        } else {
            format!("{} · {style}", view.t("history.stepPolish"))
        };
        design::segments(ui, |ui| {
            for (tab, label, visible) in [
                (
                    Tab::Repolish,
                    view.t("history.repolish.title"),
                    self.repolish_open,
                ),
                (Tab::Final, summary.as_str(), true),
                (
                    Tab::Raw,
                    view.t("history.rawLabel"),
                    !field(item, "rawTranscript").is_empty(),
                ),
                (
                    Tab::Retranscription,
                    view.t("history.retranscribeTab"),
                    transcribed || pending,
                ),
            ] {
                if visible
                    && ui
                        .selectable_label(self.tab == tab, RichText::new(label).size(12.0))
                        .clicked()
                {
                    self.tab = tab;
                    self.copied = None;
                }
            }
        });
        ui.add_space(6.0);
        let available = ui.available_height();
        let height = (available - 38.0).max(1.0);
        let mut text = String::new();
        egui::ScrollArea::vertical()
            .id_salt(("text", id, self.tab))
            .max_height(height)
            .auto_shrink([false, false])
            .show(ui, |ui| {
                let raw = field(item, "rawTranscript");
                text = match self.tab {
                    Tab::Raw => raw.to_owned(),
                    Tab::Final => {
                        let output = field(item, "finalText");
                        format_referenced_text(
                            if output.is_empty() { raw } else { output },
                            item.get("references"),
                            view,
                        )
                    }
                    Tab::Retranscription if pending => {
                        ui.spinner();
                        ui.weak(view.t("history.retranscribing"));
                        return;
                    }
                    Tab::Retranscription => field(transcript, "text").to_owned(),
                    Tab::Repolish => self.repolish(ui, view, item, notes),
                };
                if text.is_empty() {
                    if self.tab != Tab::Repolish {
                        ui.weak(view.t("history.rawEmpty"));
                    }
                } else {
                    ui.add(
                        egui::Label::new(
                            RichText::new(&text)
                                .size(13.0)
                                .line_height(Some(21.0))
                                .color(design::secondary(ui)),
                        )
                        .wrap()
                        .selectable(true),
                    );
                }
                if !item["errorCode"].is_null() && self.tab == Tab::Final {
                    ui.weak(view.t(if item["hasAudioRecording"] == true {
                        "history.audioRetranscribeHint"
                    } else {
                        "history.audioUnavailableHint"
                    }));
                }
                if self.tab == Tab::Raw {
                    for reference in item["references"].as_array().into_iter().flatten() {
                        let value = ["text", "name", "url"]
                            .iter()
                            .map(|key| field(reference, key))
                            .find(|value| !value.is_empty())
                            .unwrap_or_default();
                        if !value.is_empty() {
                            ui.separator();
                            ui.weak(view.t("history.copiedContent"));
                            ui.add(egui::Label::new(value).wrap().selectable(true));
                        }
                    }
                }
            });
        ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
            let now = ui.input(|input| input.time);
            let copied = self
                .copied
                .is_some_and(|(tab, until)| tab == self.tab && now < until);
            let icon = if copied {
                "line-clipboard-check"
            } else {
                "line-copy"
            };
            let label = if copied {
                "common.copied"
            } else if self.tab == Tab::Raw && original(item) {
                "history.copyOriginal"
            } else {
                "common.copy"
            };
            if design::icon_button(ui, icon, view.t(label), 30.0, !text.trim().is_empty()).clicked()
            {
                ui.ctx().copy_text(text);
                self.copied = Some((self.tab, now + 1.5));
                ui.ctx().request_repaint_after_secs(1.5);
            }
        });
    }

    fn actions(&mut self, ui: &mut Ui, view: &mut View<'_>, item: &Value, notes: bool) {
        let id = field(item, "id");
        let args = json!({"sessionId":id});
        if item["hasAudioRecording"] == true && item["errorCode"] != "recording" {
            if ui
                .add_enabled(
                    !view.busy(PLAYBACK),
                    egui::Button::new(view.t("history.playRecording")),
                )
                .clicked()
            {
                self.player_open = true;
                view.run(PLAYBACK, json!({"sessionId":id,"action":"play"}), &[]);
                ui.close();
            }
            if ui
                .add_enabled(
                    !view.busy("export_audio_recording"),
                    egui::Button::new(view.t("history.exportRecording")),
                )
                .clicked()
            {
                view.run("export_audio_recording", args.clone(), &[]);
                ui.close();
            }
            if ui
                .add_enabled(
                    !view.busy("retranscribe_recording"),
                    egui::Button::new(view.t("history.retranscribe")),
                )
                .clicked()
            {
                self.tab = Tab::Retranscription;
                self.retranscribing = true;
                view.run("retranscribe_recording", args, HISTORY_INVALIDATION);
                ui.close();
            }
            ui.separator();
        }
        let polish =
            item["errorCode"] != "qaSession" && (notes || !field(item, "rawTranscript").is_empty());
        if ui
            .add_enabled(polish, egui::Button::new(view.t("history.repolish.title")))
            .clicked()
        {
            self.tab = Tab::Repolish;
            self.repolish_open = true;
            ui.close();
        }
        if notes && item["hasAudioRecording"] == true {
            let folder = field(view.prefs(), "quickNoteExportDirectory");
            ui.label(view.t(if folder.is_empty() {
                "history.saveDirectory"
            } else {
                "history.changeSaveDirectory"
            }));
            let draft = self
                .export_directory
                .get_or_insert_with(|| folder.to_owned());
            ui.text_edit_singleline(draft);
            if ui
                .add_enabled(
                    draft != folder && !view.busy("update_setting_fields"),
                    egui::Button::new(view.t("style.pack.save")),
                )
                .clicked()
            {
                view.edit("/quickNoteExportDirectory", Value::String(draft.clone()));
                self.export_directory = None;
                ui.close();
            }
            if !folder.is_empty() && ui.button(view.t("history.resetSaveDirectory")).clicked() {
                self.export_directory = None;
                view.edit("/quickNoteExportDirectory", Value::String(String::new()));
                ui.close();
            }
        }
        if ui
            .add_enabled(
                !view.busy("delete_history_entry"),
                egui::Button::new(
                    RichText::new(view.t("common.delete")).color(ui.visuals().error_fg_color),
                ),
            )
            .clicked()
        {
            view.confirm(
                view.t("history.confirmDeleteLocal").to_owned(),
                "delete_history_entry",
                json!({"id":id}),
                HISTORY_INVALIDATION,
            );
            ui.close();
        }
    }

    fn repolish(&mut self, ui: &mut Ui, view: &mut View<'_>, item: &Value, notes: bool) -> String {
        let packs = view
            .data("list_style_packs")
            .as_array()
            .map(Vec::as_slice)
            .unwrap_or_default();
        let enabled = |pack: &&Value| pack["enabled"] == true;
        if !packs
            .iter()
            .filter(enabled)
            .any(|pack| pack["id"] == self.repolish_style)
        {
            let active = field(view.prefs(), "activeStylePackId");
            self.repolish_style = packs
                .iter()
                .filter(enabled)
                .find(|pack| pack["id"] == active)
                .or_else(|| packs.iter().find(enabled))
                .map(|pack| field(pack, "id").to_owned())
                .unwrap_or_default();
        }
        let id = field(item, "id");
        let raw = field(item, "rawTranscript");
        let generating = view.busy("repolish");
        let selected = packs
            .iter()
            .find(|pack| pack["id"] == self.repolish_style)
            .map(|pack| crate::styles::pack_name(pack, view))
            .unwrap_or_else(|| view.t("style.pack.current").to_owned());
        ui.horizontal_wrapped(|ui| {
            egui::ComboBox::from_id_salt("choose-style")
                .selected_text(selected)
                .show_ui(ui, |ui| {
                    for pack in packs.iter().filter(enabled) {
                        ui.selectable_value(
                            &mut self.repolish_style,
                            field(pack, "id").to_owned(),
                            crate::styles::pack_name(pack, view),
                        );
                    }
                });
            if ui
                .add_enabled(
                    !generating && !raw.trim().is_empty() && !self.repolish_style.is_empty(),
                    egui::Button::new(view.t("history.repolish.title")),
                )
                .clicked()
            {
                view.run(
                    "repolish",
                    json!({"sessionId":id,"rawText":raw,"stylePackId":self.repolish_style}),
                    &[],
                );
                ui.ctx().request_repaint();
            }
        });
        if view.busy("repolish") {
            ui.spinner();
            return String::new();
        }
        let result = view.data("repolish");
        if result["sessionId"] != id || result["stylePackId"] != self.repolish_style {
            ui.weak(view.t(if raw.trim().is_empty() {
                "quickNote.repolishNeedsTranscript"
            } else {
                "history.repolish.hint"
            }));
            return String::new();
        }
        let text = field(result, "text");
        if text.trim().is_empty() {
            ui.weak(view.t("history.repolish.empty"));
        } else if notes
            && ui
                .add_enabled(
                    !view.busy("apply_quick_note_repolish"),
                    egui::Button::new(view.t("quickNote.applyResult")),
                )
                .clicked()
        {
            view.run(
                "apply_quick_note_repolish",
                json!({"sessionId":id,"stylePackId":self.repolish_style,"text":text}),
                HISTORY_INVALIDATION,
            );
        }
        text.to_owned()
    }
}

fn pipeline(ui: &mut Ui, view: &View<'_>, item: &Value) {
    let steps = [
        ("asrProvider", "asrModel", "asrMs", "history.stepAsr"),
        ("llmProvider", "llmModel", "polishMs", "history.stepPolish"),
    ];
    let visible: Vec<_> = steps
        .into_iter()
        .filter(|&(provider, model, elapsed, _)| {
            !field(item, provider).is_empty()
                || !field(item, model).is_empty()
                || item[elapsed].is_number()
        })
        .collect();
    if visible.is_empty() {
        return;
    }
    let columns = if ui.available_width() < 460.0 {
        1
    } else {
        visible.len()
    };
    for group in visible.chunks(columns) {
        ui.columns(columns, |panels| {
            for (ui, &(provider, model, elapsed, key)) in panels.iter_mut().zip(group) {
                let (area, hover) =
                    ui.allocate_exact_size(vec2(ui.available_width(), 32.0), Sense::hover());
                ui.painter().rect_filled(area, 11, ui.visuals().panel_fill);
                let color = design::dim(ui);
                let label = ui.painter().text(
                    area.left_center() + vec2(10.0, 0.0),
                    Align2::LEFT_CENTER,
                    view.t(key),
                    FontId::proportional(11.0),
                    color,
                );
                let mut rect = area;
                rect.min.x = label.right() + 8.0;
                rect.max.x -= 10.0;
                if let Some(milliseconds) = item[elapsed].as_u64() {
                    let value = if milliseconds < 1000 {
                        view.t("common.durationMillis")
                            .replace("{{value}}", &milliseconds.to_string())
                    } else {
                        format_duration(view, milliseconds)
                    };
                    let duration = ui.painter().text(
                        rect.right_center(),
                        Align2::RIGHT_CENTER,
                        value,
                        FontId::proportional(11.0),
                        color,
                    );
                    rect.max.x = duration.left() - 6.0;
                }
                let text = [field(item, provider), field(item, model)]
                    .into_iter()
                    .filter(|value| !value.is_empty())
                    .collect::<Vec<_>>()
                    .join(" · ");
                if design::line(
                    ui,
                    rect,
                    &text,
                    FontId::monospace(11.0),
                    design::secondary(ui),
                ) {
                    hover.on_hover_text(text);
                }
            }
        });
    }
}
