use super::presentation::{
    clock, field, format_duration, format_referenced_text, original, style_label,
};
use super::{learning::Learning, History, Tab, HISTORY_INVALIDATION, PICK_DIRECTORY, PLAYBACK};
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
        if ui.available_height() > 200.0 {
            ui.add_space(4.0);
        }
        pipeline(ui, view, item);
        if ui.available_height() > 160.0 {
            ui.add_space(4.0);
        }
        let (_, content) = ui.allocate_space(ui.available_size().max(Vec2::ZERO));
        if content.height() < 40.0 {
            return;
        }
        ui.painter()
            .rect_filled(content, 14, ui.visuals().panel_fill);
        let mut body = design::child(ui, content.shrink2(vec2(12.0, 9.0)), ("body", id));
        let ui = &mut body;
        let transcript = view.data("retranscribe_recording");
        let transcribed = transcript["sessionId"] == id
            && transcript["updatedEntry"]["id"]
                .as_str()
                .is_none_or(|updated| updated == id);
        let pending = self.retranscribing && view.busy("retranscribe_recording");
        if self.tab == Tab::Retranscription && !self.retranscribing && !transcribed {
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
                    !field(item, "rawTranscript").is_empty()
                        || item["references"]
                            .as_array()
                            .is_some_and(|refs| !refs.is_empty()),
                ),
                (
                    Tab::Retranscription,
                    view.t("history.retranscribeTab"),
                    transcribed || self.retranscribing,
                ),
            ] {
                if !visible {
                    continue;
                }
                let button = design::segment(ui, self.tab == tab, label);
                #[cfg(feature = "desktop-qa")]
                crate::qa::button(ui.ctx(), label, &button);
                if button.clicked() {
                    self.tab = tab;
                    self.copied = None;
                }
            }
        });
        let divider = ui.next_widget_position().y + 2.0;
        ui.painter()
            .hline(content.x_range(), divider, ui.visuals().window_stroke);
        ui.add_space(if ui.available_height() > 125.0 {
            16.0
        } else {
            6.0
        });
        let available = ui.available_height();
        let height = if self.tab == Tab::Repolish {
            available
        } else {
            (available - 38.0).max(1.0)
        };
        let mut text = String::new();
        let card_bg = ui.visuals().window_fill();
        let detail_scroll = egui::ScrollArea::vertical()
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
                        ui.horizontal(|ui| {
                            ui.spacing_mut().item_spacing.x = 8.0;
                            crate::agent_loader::paint_loader(
                                ui,
                                ui.scope_id().with(("retranscribe", id)),
                                crate::agent_loader::AgentState::Working,
                                19.0,
                                card_bg,
                            );
                            crate::agent_loader::status_shimmer_label(
                                ui,
                                view.t("history.retranscribing"),
                                true,
                            );
                        });
                        return;
                    }
                    Tab::Retranscription if !transcribed => {
                        ui.weak(view.t("common.operationFailed"));
                        self.transcribe_button(ui, view, item);
                        return;
                    }
                    Tab::Retranscription => field(transcript, "text").to_owned(),
                    Tab::Repolish => return self.repolish(ui, view, item, notes),
                };
                if text.is_empty() {
                    if self.tab == Tab::Final && !item["errorCode"].is_null() {
                        let message = match field(item, "errorCode") {
                            "recording" => "quickNote.recording",
                            "cancelled" => "quickNote.cancelledTitle",
                            "recordingFailed" => "history.failedStatus.recordingFailed",
                            "emptyTranscript" => "history.failedStatus.emptyTranscript",
                            "transcribeFailed" => "history.failedStatus.transcribeFailed",
                            "polishFailed" => "history.failedStatus.polishFailed",
                            "insertFailed" | "insertTargetChanged" | "insertOutcomeUnknown" => {
                                "history.failedStatus.insertFailed"
                            }
                            _ => "history.rawEmpty",
                        };
                        ui.strong(view.t(message));
                        self.transcribe_button(ui, view, item);
                    } else if notes && self.tab == Tab::Final {
                        ui.weak(view.t("quickNote.noTranscript"));
                        self.transcribe_button(ui, view, item);
                    } else {
                        ui.weak(view.t("history.rawEmpty"));
                    }
                } else {
                    ui.add(
                        egui::Label::new(
                            RichText::new(&text)
                                .size(13.5)
                                .line_height(Some(22.0))
                                .color(ui.visuals().text_color()),
                        )
                        .wrap()
                        .selectable(true),
                    );
                }
                if !matches!(
                    item["errorCode"].as_str(),
                    None | Some("recording" | "qaSession")
                ) && self.tab == Tab::Final
                {
                    ui.weak(view.t(if item["hasAudioRecording"] == true {
                        "history.audioRetranscribeHint"
                    } else {
                        "history.audioUnavailableHint"
                    }));
                }
                if matches!(self.tab, Tab::Raw | Tab::Final) {
                    self.materials.show(ui, view, item, notes);
                }
            });
        design::scroll_fade_masks(ui, &detail_scroll, card_bg, 20.0);
        if self.tab == Tab::Repolish {
            return;
        }
        ui.painter().hline(
            content.x_range(),
            ui.next_widget_position().y - 6.0,
            ui.visuals().window_stroke,
        );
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
                crate::motion::push_toast(
                    ui.ctx(),
                    view.t("common.copied"),
                    crate::motion::ToastTone::Success,
                );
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
                view.run("export_audio_recording", args, &[]);
                ui.close();
            }
            if self.transcribe_button(ui, view, item) {
                ui.close();
            }
            ui.separator();
        }
        if !notes
            && Learning::eligible(item, view)
            && ui
                .add_enabled(
                    !view.busy("cancel_history_learning"),
                    egui::Button::new(view.t("historyLearning.title")),
                )
                .clicked()
        {
            self.learning = Some(Learning::open(view, id));
            ui.close();
        }
        let polish = item["errorCode"] != "qaSession"
            && (notes || !field(item, "rawTranscript").trim().is_empty());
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
            let label = if folder.is_empty() {
                "history.saveDirectory"
            } else {
                "history.changeSaveDirectory"
            };
            let ready = !self.picking_directory && !view.busy("update_setting_fields");
            if ui
                .add_enabled(ready, egui::Button::new(view.t(label)))
                .on_hover_text(folder)
                .clicked()
            {
                self.picking_directory = true;
                view.query(PICK_DIRECTORY, PICK_DIRECTORY, json!({}));
                ui.close();
            }
            if !folder.is_empty()
                && ui
                    .add_enabled(
                        ready,
                        egui::Button::new(view.t("history.resetSaveDirectory")),
                    )
                    .clicked()
            {
                view.edit("quickNoteExportDirectory", Value::String(String::new()));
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

    fn repolish(&mut self, ui: &mut Ui, view: &mut View<'_>, item: &Value, notes: bool) {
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
                self.repolish_before = Some(view.success("repolish"));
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
        } else if let Some(previous) = self.repolish_before.take() {
            let result = view.data("repolish");
            if view.success("repolish") > previous && result["sessionId"] == id {
                let style = field(result, "stylePackId");
                self.results.retain(|(pack, _)| pack != style);
                self.results
                    .insert(0, (style.to_owned(), field(result, "text").to_owned()));
                self.copied = None;
            }
        }
        if raw.trim().is_empty() {
            ui.weak(view.t("quickNote.repolishNeedsTranscript"));
            self.transcribe_button(ui, view, item);
        } else if self.repolish_style.is_empty() && !view.loading("list_style_packs") {
            ui.weak(view.t("history.repolish.noPacks"));
            if ui.button(view.t("emptyStates.tryAgain")).clicked() {
                view.actions.invalidate.push("list_style_packs");
                ui.ctx().request_repaint();
            }
        } else if self.results.is_empty() && !generating {
            ui.weak(view.t("history.repolish.hint"));
        }
        if !self.results.is_empty() && ui.small_button(view.t("history.repolish.clear")).clicked() {
            self.results.clear();
        }
        for (style, text) in &self.results {
            ui.separator();
            let name = packs
                .iter()
                .find(|pack| pack["id"] == style.as_str())
                .map(|pack| crate::styles::pack_name(pack, view))
                .unwrap_or_else(|| style.clone());
            ui.strong(
                view.t("history.repolish.resultTitle")
                    .replace("{{name}}", &name),
            );
            if text.trim().is_empty() {
                ui.weak(view.t("history.repolish.empty"));
                continue;
            }
            ui.add(egui::Label::new(text.as_str()).wrap().selectable(true));
            ui.horizontal_wrapped(|ui| {
                if ui.small_button(view.t("common.copy")).clicked() {
                    ui.ctx().copy_text(text.clone());
                    self.notice = Some(("common.copied", ui.ctx().time() + 1.5));
                    ui.ctx().request_repaint_after_secs(1.5);
                }
                if notes
                    && ui
                        .add_enabled(
                            !view.busy("apply_quick_note_repolish"),
                            egui::Button::new(view.t("quickNote.applyResult")),
                        )
                        .clicked()
                {
                    self.applying = Some(view.success("apply_quick_note_repolish"));
                    view.run(
                        "apply_quick_note_repolish",
                        json!({"sessionId":id,"stylePackId":style,"text":text}),
                        HISTORY_INVALIDATION,
                    );
                }
            });
        }
    }

    fn transcribe_button(&mut self, ui: &mut Ui, view: &mut View<'_>, item: &Value) -> bool {
        if item["hasAudioRecording"] == true
            && item["errorCode"] != "recording"
            && ui
                .add_enabled(
                    !view.busy("retranscribe_recording"),
                    egui::Button::new(view.t("history.retranscribe")),
                )
                .clicked()
        {
            self.tab = Tab::Retranscription;
            self.retranscribing = true;
            view.run(
                "retranscribe_recording",
                json!({"sessionId":item["id"]}),
                HISTORY_INVALIDATION,
            );
            return true;
        }
        false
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
                        FontId::monospace(11.0),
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
