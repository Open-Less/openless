use egui::{Align, Layout, RichText, ScrollArea, Sense, Stroke, TextEdit, UiBuilder, Vec2};
use serde_json::{json, Value};

const HISTORY_INVALIDATION: &[&str] = &["history"];
const ROW_HEIGHT: f32 = 82.0;
pub(crate) const PLAYBACK: &str = "recording_playback";

#[derive(Default)]
pub(crate) struct History {
    search: String,
    selected_id: Option<String>,
    filtered_indices: Vec<usize>,
    clearable_count: usize,
    filter_key: Option<(u64, String, bool, usize)>,
    search_page_request: Option<(String, u64, usize)>,
    detail_on_narrow: bool,
    detail_tab: DetailTab,
    repolish_style: String,
    repolish_session_id: Option<String>,
    repolish_request: Option<(String, String, u64)>,
    repolish_result: Option<(String, String, String)>,
    retranscription_request: Option<(String, u64)>,
    retranscription_result: Option<(String, String)>,
    copy_notice_until: f64,
    last_delete_success: u64,
    last_clear_success: u64,
    last_retranscribe_success: u64,
    last_repolish_generation_success: u64,
    last_repolish_apply_success: u64,
    success_notice: Option<&'static str>,
    success_notice_until: f64,
    next_playback_update: f64,
    seek_position: Option<u64>,
}

#[derive(Clone, Copy, Default, PartialEq, Eq)]
enum DetailTab {
    #[default]
    Final,
    Raw,
    Retranscription,
    Repolish,
}

impl History {
    pub(crate) fn show(&mut self, ui: &mut egui::Ui, view: &mut crate::View<'_>, quick_note: bool) {
        let history = view.data("history");
        let items = history
            .get("items")
            .and_then(Value::as_array)
            .map(Vec::as_slice)
            .unwrap_or_default();
        let total = history
            .get("totalCount")
            .and_then(Value::as_u64)
            .unwrap_or(items.len() as u64);
        let has_more = history
            .get("hasMore")
            .and_then(Value::as_bool)
            .unwrap_or(false);
        let revision = view.revision("history");
        let cache_key = (revision, self.search.clone(), quick_note, items.len());
        if self.filter_key.as_ref() != Some(&cache_key) {
            let query = self.search.trim().to_lowercase();
            self.filtered_indices.clear();
            self.clearable_count = 0;
            for (index, item) in items.iter().enumerate() {
                let source = item.get("source").and_then(Value::as_str).unwrap_or("");
                if source != "quick_note" {
                    self.clearable_count += 1;
                }
                if quick_note != (source == "quick_note") {
                    continue;
                }
                if query.is_empty() || record_matches(item, &query) {
                    self.filtered_indices.push(index);
                }
            }
            self.filter_key = Some(cache_key);
        }
        let search_term = self.search.trim();
        if !search_term.is_empty() && has_more && !view.loading("history") {
            let request_key = (search_term.to_owned(), revision, items.len());
            if self.search_page_request.as_ref() != Some(&request_key) {
                self.search_page_request = Some(request_key);
                view.more_history();
            }
        }
        let kicker = if quick_note {
            view.t("quickNote.kicker")
        } else {
            view.t("history.kicker")
        };
        let title = if quick_note {
            view.t("quickNote.title")
        } else {
            view.t("history.title")
        };
        let description = if quick_note {
            view.t("quickNote.desc")
        } else {
            view.t("history.desc")
        };
        let empty_hint = if quick_note {
            view.t("emptyStates.firstUse.quickNotesTitle").to_owned()
        } else {
            view.t("emptyStates.firstUse.historyTitle").to_owned()
        };
        let no_match_hint = view
            .t("history.searchNoMatch")
            .replace("{{query}}", self.search.trim());
        ui.vertical(|ui| {
            ui.horizontal_wrapped(|ui| {
                ui.vertical(|ui| {
                    ui.label(
                        RichText::new(kicker)
                            .small()
                            .strong()
                            .color(ui.visuals().weak_text_color()),
                    );
                    ui.heading(title);
                    ui.label(RichText::new(description).color(ui.visuals().weak_text_color()));
                });
                ui.with_layout(Layout::right_to_left(Align::Min), |ui| {
                    if !quick_note {
                        let clear = ui.add_enabled(
                            (self.clearable_count > 0 || has_more) && !view.busy("clear_history"),
                            egui::Button::new(view.t("common.clear")),
                        );
                        if clear.clicked() {
                            let confirm_title = view.t("history.confirmClearLocal").to_owned();
                            view.confirm(
                                confirm_title,
                                "clear_history",
                                json!({}),
                                HISTORY_INVALIDATION,
                            );
                        }
                    }
                    ui.label(
                        view.t("history.summary")
                            .replace("{{total}}", &total.to_string())
                            .replace("{{shown}}", &self.filtered_indices.len().to_string()),
                    );
                });
            });
            ui.add_space(18.0);
            let content = ui.available_size();
            let narrow = content.x < 760.0;
            if narrow && self.detail_on_narrow {
                if ui.button(view.t("history.backToList")).clicked() {
                    self.detail_on_narrow = false;
                }
                if let Some(selected_index) = self.selected_record_index(items) {
                    self.show_detail(ui, view, &items[selected_index], quick_note);
                } else {
                    ui.label(view.t("history.selectHint"));
                }
            } else if narrow {
                self.show_list(
                    ui,
                    view,
                    items,
                    has_more,
                    quick_note,
                    true,
                    &empty_hint,
                    &no_match_hint,
                );
            } else {
                let gap = 18.0;
                let list_width = (content.x * 0.32)
                    .clamp(240.0, 380.0)
                    .min(content.x - gap - 360.0);
                let detail_width = (content.x - list_width - gap).max(320.0);
                ui.horizontal(|ui| {
                    let column_height = ui.available_height();
                    ui.allocate_ui_with_layout(
                        Vec2::new(list_width, column_height),
                        Layout::top_down(Align::Min),
                        |ui| {
                            self.show_list(
                                ui,
                                view,
                                items,
                                has_more,
                                quick_note,
                                false,
                                &empty_hint,
                                &no_match_hint,
                            )
                        },
                    );
                    ui.add_space(gap);
                    ui.allocate_ui_with_layout(
                        Vec2::new(detail_width, column_height),
                        Layout::top_down(Align::Min),
                        |ui| {
                            if let Some(selected_index) = self.selected_record_index(items) {
                                self.show_detail(ui, view, &items[selected_index], quick_note);
                            } else {
                                ui.centered_and_justified(|ui| {
                                    ui.label(view.t("history.selectHint"))
                                });
                            }
                        },
                    );
                });
            }
            if ui.input(|input| input.time) < self.success_notice_until {
                if let Some(message) = self.success_notice {
                    let translated = match message {
                        "common.deleted" => view.t("common.deleted"),
                        "history.retranscribeTab" => view.t("history.retranscribeTab"),
                        _ => view.t("common.saved"),
                    };
                    ui.label(RichText::new(translated).color(ui.visuals().text_color()));
                }
            }
        });

        let delete_success = view.success("delete_history_entry");
        if delete_success > self.last_delete_success {
            self.last_delete_success = delete_success;
            self.success_notice = Some("common.deleted");
            self.success_notice_until = ui.input(|input| input.time) + 2.0;
        }
        let clear_success = view.success("clear_history");
        if clear_success > self.last_clear_success {
            self.last_clear_success = clear_success;
            self.success_notice = Some("common.deleted");
            self.success_notice_until = ui.input(|input| input.time) + 2.0;
        }
        let retranscribe_success = view.success("retranscribe_recording");
        if retranscribe_success > self.last_retranscribe_success {
            self.last_retranscribe_success = retranscribe_success;
            self.success_notice = Some("history.retranscribeTab");
            self.success_notice_until = ui.input(|input| input.time) + 2.0;
            if let Some((session_id, baseline)) = self.retranscription_request.take() {
                if retranscribe_success > baseline {
                    let response = view.data("retranscribe_recording");
                    let updated_id = response
                        .get("updatedEntry")
                        .and_then(|entry| entry.get("id"))
                        .and_then(Value::as_str);
                    if response["sessionId"].as_str() == Some(session_id.as_str())
                        && updated_id.is_none_or(|id| id == session_id)
                    {
                        if let Some(text) = response.get("text").and_then(Value::as_str) {
                            self.retranscription_result = Some((session_id, text.to_owned()));
                            ui.ctx().request_repaint();
                        }
                    }
                }
            }
        }
        let repolish_success = view.success("apply_quick_note_repolish");
        if repolish_success > self.last_repolish_apply_success {
            self.last_repolish_apply_success = repolish_success;
            self.success_notice = Some("common.saved");
            self.success_notice_until = ui.input(|input| input.time) + 2.0;
        }
        let generation_success = view.success("repolish");
        if generation_success > self.last_repolish_generation_success {
            self.last_repolish_generation_success = generation_success;
            if let Some((session_id, style_pack_id, baseline)) = self.repolish_request.take() {
                if generation_success > baseline {
                    if let Some(text) = view.data("repolish").as_str() {
                        self.repolish_result = Some((session_id, style_pack_id, text.to_owned()));
                        ui.ctx().request_repaint();
                    }
                }
            }
        }
    }

    fn selected_record_index(&mut self, items: &[Value]) -> Option<usize> {
        if let Some(index) = self.selected_id.as_ref().and_then(|selected| {
            self.filtered_indices
                .iter()
                .copied()
                .find(|index| items[*index].get("id").and_then(Value::as_str) == Some(selected))
        }) {
            return Some(index);
        }
        let index = self.filtered_indices.first().copied()?;
        self.selected_id = items[index]
            .get("id")
            .and_then(Value::as_str)
            .map(str::to_owned);
        Some(index)
    }

    fn show_list(
        &mut self,
        ui: &mut egui::Ui,
        view: &mut crate::View<'_>,
        items: &[Value],
        has_more: bool,
        quick_note: bool,
        narrow: bool,
        empty_hint: &str,
        no_match_hint: &str,
    ) {
        card_frame(ui, |ui| {
            let search_hint = view
                .t("history.searchPlaceholder")
                .replace("{{shortcut}}", "")
                .replace("()", "")
                .replace("（）", "");
            ui.add(
                TextEdit::singleline(&mut self.search)
                    .hint_text(search_hint)
                    .desired_width(f32::INFINITY),
            );
            ui.add_space(8.0);
            let row_height =
                (ui.text_style_height(&egui::TextStyle::Body) * 4.0 + 8.0).max(ROW_HEIGHT);
            ScrollArea::vertical()
                .id_salt(if quick_note {
                    "quick-note-history-list"
                } else {
                    "history-list"
                })
                .auto_shrink([false, false])
                .show_rows(ui, row_height, self.filtered_indices.len(), |ui, rows| {
                    for row in rows {
                        let item = &items[self.filtered_indices[row]];
                        let id = item.get("id").and_then(Value::as_str).unwrap_or("");
                        let selected = self.selected_id.as_deref() == Some(id);
                        let title = record_title(item, view);
                        let created = item
                            .get("createdAt")
                            .and_then(Value::as_str)
                            .map(format_history_time)
                            .unwrap_or_default();
                        let duration = item
                            .get("durationMs")
                            .and_then(Value::as_u64)
                            .map(|duration| format_duration(view, duration))
                            .unwrap_or_else(|| "—".to_owned());
                        let row_width = ui.available_width();
                        let (rect, response) = ui
                            .allocate_exact_size(Vec2::new(row_width, row_height), Sense::click());
                        let fill = if selected {
                            ui.visuals().widgets.hovered.bg_fill
                        } else {
                            ui.visuals().faint_bg_color
                        };
                        ui.painter().rect_filled(rect, 5.0, fill);
                        ui.scope_builder(
                            UiBuilder::new().max_rect(rect.shrink2(Vec2::new(8.0, 4.0))),
                            |ui| {
                                ui.with_layout(Layout::top_down(Align::Min), |ui| {
                                    ui.horizontal(|ui| {
                                        ui.label(
                                            RichText::new(created)
                                                .small()
                                                .color(ui.visuals().weak_text_color()),
                                        );
                                        ui.with_layout(
                                            Layout::right_to_left(Align::Center),
                                            |ui| {
                                                ui.label(
                                                    RichText::new(duration)
                                                        .small()
                                                        .color(ui.visuals().weak_text_color()),
                                                );
                                            },
                                        );
                                    });
                                    ui.add_space(3.0);
                                    ui.add(
                                        egui::Label::new(
                                            RichText::new(title)
                                                .size(13.0)
                                                .color(ui.visuals().text_color()),
                                        )
                                        .truncate(),
                                    );
                                    let mode =
                                        item.get("mode").and_then(Value::as_str).unwrap_or("");
                                    ui.label(RichText::new(mode_label(mode, view)).small().weak());
                                });
                            },
                        );
                        if response.clicked() {
                            self.selected_id = Some(id.to_owned());
                            self.detail_tab = DetailTab::Final;
                            if narrow {
                                self.detail_on_narrow = true;
                            }
                        }
                    }
                });
            if has_more
                && ui
                    .add_enabled(
                        !view.loading("history"),
                        egui::Button::new(view.t("nav.more")),
                    )
                    .clicked()
            {
                view.more_history();
                self.filter_key = None;
            }
            if view.loading("history") {
                ui.spinner();
            } else if self.filtered_indices.is_empty() {
                ui.label(if self.search.trim().is_empty() {
                    empty_hint
                } else {
                    no_match_hint
                });
            }
        });
    }

    fn show_detail(
        &mut self,
        ui: &mut egui::Ui,
        view: &mut crate::View<'_>,
        item: &Value,
        quick_note: bool,
    ) {
        let id = item.get("id").and_then(Value::as_str).unwrap_or("");
        let mut displayed_repolish_style = self.repolish_style.clone();
        card_frame(ui, |ui| {
            ScrollArea::vertical()
                .id_salt(("history-detail", id))
                .auto_shrink([false, false])
                .show(ui, |ui| {
            ui.horizontal_wrapped(|ui| {
                ui.label(RichText::new(item.get("createdAt").and_then(Value::as_str).map(format_history_time).unwrap_or_default()).small().weak());
                ui.label(mode_label(item.get("mode").and_then(Value::as_str).unwrap_or(""), view));
                let duration = item.get("durationMs").and_then(Value::as_u64).map(|duration| format_duration(view, duration)).unwrap_or_else(|| "—".into());
                ui.label(view.t("history.recorded").replace("{{duration}}", &duration));
            });
            if item["hasAudioRecording"] == true && item["errorCode"] != "recording" {
                self.playback(ui, view, id);
            }
            for (provider_key, model_key, duration_key, label_key) in [
                ("asrProvider", "asrModel", "asrMs", "history.stepAsr"),
                ("llmProvider", "llmModel", "polishMs", "history.stepPolish"),
            ] {
                let provider = item.get(provider_key).and_then(Value::as_str).unwrap_or("");
                let model = item.get(model_key).and_then(Value::as_str).unwrap_or("");
                if !provider.is_empty() || !model.is_empty() {
                    let duration = item.get(duration_key).and_then(Value::as_u64).map(|ms| format_duration(view, ms)).unwrap_or_default();
                    egui::Frame::group(ui.style()).fill(ui.visuals().faint_bg_color).inner_margin(8.0).corner_radius(8.0).show(ui, |ui| {
                        ui.horizontal_wrapped(|ui| {
                            ui.label(RichText::new(view.t(label_key)).small().weak().underline());
                            ui.label([provider, model].into_iter().filter(|value| !value.is_empty()).collect::<Vec<_>>().join(" · "));
                            if !duration.is_empty() {
                                ui.label(RichText::new(duration).small().weak());
                            }
                        });
                    });
                }
            }
            ui.horizontal_wrapped(|ui| {
                if ui.selectable_label(self.detail_tab == DetailTab::Final, view.t("history.stepPolish")).clicked() { self.detail_tab = DetailTab::Final; }
                if ui.selectable_label(self.detail_tab == DetailTab::Raw, view.t("history.rawLabel")).clicked() { self.detail_tab = DetailTab::Raw; }
                if ui.selectable_label(self.detail_tab == DetailTab::Retranscription, view.t("history.retranscribeTab")).clicked() { self.detail_tab = DetailTab::Retranscription; }
                if quick_note && ui.selectable_label(self.detail_tab == DetailTab::Repolish, view.t("history.repolish.title")).clicked() {
                    if self.repolish_session_id.as_deref() != Some(id) {
                        self.repolish_style = item.get("stylePackId").and_then(Value::as_str).or_else(|| view.prefs().get("activeStylePackId").and_then(Value::as_str)).unwrap_or("").to_owned();
                        self.repolish_session_id = Some(id.to_owned());
                    }
                    self.detail_tab = DetailTab::Repolish;
                }
                    });
            ui.add_space(8.0);
            egui::Frame::group(ui.style())
                .fill(ui.visuals().extreme_bg_color)
                .inner_margin(12.0)
                .corner_radius(egui::CornerRadius::same(14))
                .show(ui, |ui| match self.detail_tab {
                DetailTab::Final => {
                    let text = item.get("finalText").and_then(Value::as_str).filter(|text| !text.is_empty()).or_else(|| item.get("rawTranscript").and_then(Value::as_str)).unwrap_or("");
                    self.show_text(ui, view, &format_referenced_text(text, item.get("references"), view));
                }
                DetailTab::Raw => {
                    self.show_text(ui, view, item.get("rawTranscript").and_then(Value::as_str).unwrap_or(""));
                }
                DetailTab::Retranscription => {
                    if let Some((_session_id, text)) = self.retranscription_result.as_ref().filter(|(session_id, _)| session_id == id) {
                        self.show_text(ui, view, text);
                    } else if self.retranscription_request.as_ref().is_some_and(|(session_id, _)| session_id == id)
                        && view.busy("retranscribe_recording")
                    {
                        ui.horizontal(|ui| {
                            ui.spinner();
                            ui.label(view.t("history.retranscribing"));
                        });
                    } else {
                        let result = item.get("finalText").and_then(Value::as_str).filter(|text| !text.is_empty()).or_else(|| item.get("asrTranscript").and_then(Value::as_str)).or_else(|| item.get("rawTranscript").and_then(Value::as_str)).unwrap_or("");
                        self.show_text(ui, view, result);
                    }
                }
                DetailTab::Repolish => {
                    view.read("list_style_packs");
                    let style_packs = view.data("list_style_packs");
                    let raw_text = item.get("rawTranscript").and_then(Value::as_str).unwrap_or("");
                    let active = view.prefs().get("activeStylePackId").and_then(Value::as_str).unwrap_or("");
                    let style_exists = style_packs.as_array().is_some_and(|packs| {
                        packs.iter().any(|pack| {
                            pack.get("id").and_then(Value::as_str) == Some(self.repolish_style.as_str())
                                && pack.get("enabled").and_then(Value::as_bool) == Some(true)
                        })
                    });
                    let style_pack_id = if style_exists {
                        Some(self.repolish_style.clone())
                    } else if !active.is_empty() {
                        Some(active.to_owned())
                    } else {
                        None
                    };
                    let style_key = style_pack_id.as_deref().unwrap_or("");
                    displayed_repolish_style = style_key.to_owned();
                    let generated_text = self.repolish_result.as_ref()
                        .filter(|(session_id, pack_id, _)| session_id == id && pack_id == style_key)
                        .map(|(_, _, text)| text.clone());
                    let generating = view.busy("repolish");
                    if raw_text.trim().is_empty() {
                        ui.label(view.t("quickNote.repolishNeedsTranscript"));
                    } else if let Some(text) = generated_text.as_deref() {
                        if text.trim().is_empty() {
                            ui.label(view.t("history.repolish.empty"));
                        } else {
                            self.show_text(ui, view, text);
                        }
                    } else {
                        ui.label(view.t("history.repolish.hint"));
                    }
                    if generating {
                        ui.spinner();
                    }
                    ui.horizontal_wrapped(|ui| {
                        ui.label(view.t("history.repolish.pickStyle"));
                        let active_name = style_packs
                            .as_array()
                            .and_then(|packs| packs.iter().find(|pack| pack.get("id").and_then(Value::as_str) == Some(active)))
                            .and_then(|pack| pack.get("name").and_then(Value::as_str))
                            .unwrap_or(view.t("style.pack.current"));
                        let selected_name = style_packs
                            .as_array()
                            .and_then(|packs| packs.iter().find(|pack| pack.get("id").and_then(Value::as_str) == Some(self.repolish_style.as_str())))
                            .and_then(|pack| pack.get("name").and_then(Value::as_str))
                            .unwrap_or(active_name);
                        egui::ComboBox::from_id_salt("history-repolish-style")
                            .selected_text(selected_name)
                            .show_ui(ui, |ui| {
                                if let Some(packs) = style_packs.as_array() {
                                    for pack in packs {
                                        if pack.get("enabled").and_then(Value::as_bool) != Some(true) {
                                            continue;
                                        }
                                        let Some(pack_id) = pack.get("id").and_then(Value::as_str) else { continue };
                                        let name = pack.get("name").and_then(Value::as_str).unwrap_or(pack_id);
                                        let label = if pack_id == active {
                                            format!("{} · {}", name, view.t("style.pack.active"))
                                        } else {
                                            name.to_owned()
                                        };
                                        ui.selectable_value(&mut self.repolish_style, pack_id.to_owned(), label);
                                    }
                                }
                            });
                        if ui.add_enabled(!raw_text.trim().is_empty() && !generating, egui::Button::new(if generating { view.t("history.repolish.applying") } else { view.t("history.repolish.title") })).clicked() {
                            let baseline = view.success("repolish");
                            self.repolish_request = Some((id.to_owned(), style_key.to_owned(), baseline));
                            self.repolish_result = None;
                            view.run(
                                "repolish",
                                json!({"rawText": raw_text, "stylePackId": style_pack_id}),
                                &[],
                            );
                        }
                        let applying = view.busy("apply_quick_note_repolish");
                        if let Some(text) = generated_text {
                            if ui.add_enabled(!applying && !generating && !text.trim().is_empty(), egui::Button::new(if applying { view.t("quickNote.applying") } else { view.t("quickNote.applyResult") })).clicked() {
                                view.run(
                                    "apply_quick_note_repolish",
                                    json!({"sessionId": id, "text": text, "stylePackId": style_pack_id}),
                                    HISTORY_INVALIDATION,
                                );
                            }
                        }
                    });
                }
            });
            ui.separator();
            ui.horizontal_wrapped(|ui| {
                let copy_text = match self.detail_tab {
                    DetailTab::Raw => item.get("rawTranscript").and_then(Value::as_str).unwrap_or(""),
                    DetailTab::Retranscription => self.retranscription_result.as_ref().filter(|(session_id, _)| session_id == id).map(|(_, text)| text.as_str()).or_else(|| item.get("finalText").and_then(Value::as_str).filter(|text| !text.is_empty())).or_else(|| item.get("asrTranscript").and_then(Value::as_str)).or_else(|| item.get("rawTranscript").and_then(Value::as_str)).unwrap_or(""),
                    DetailTab::Repolish => self.repolish_result.as_ref().filter(|(session_id, style_id, _)| session_id == id && style_id.as_str() == displayed_repolish_style.as_str()).map(|(_, _, text)| text.as_str()).unwrap_or(""),
                    DetailTab::Final => item.get("finalText").and_then(Value::as_str).filter(|text| !text.is_empty()).or_else(|| item.get("rawTranscript").and_then(Value::as_str)).unwrap_or(""),
                };
                if ui.add_enabled(!copy_text.trim().is_empty(), egui::Button::new(view.t("common.copy"))).clicked() {
                    let formatted = if self.detail_tab == DetailTab::Final {
                        format_referenced_text(copy_text, item.get("references"), view)
                    } else {
                        copy_text.to_owned()
                    };
                    ui.ctx().copy_text(formatted);
                    self.copy_notice_until = ui.input(|input| input.time) + 1.5;
                    ui.ctx().request_repaint_after(std::time::Duration::from_millis(1500));
                }
                if ui.input(|input| input.time) < self.copy_notice_until {
                    ui.label(view.t("common.copied"));
                }
                let has_audio = item.get("hasAudioRecording").and_then(Value::as_bool) == Some(true);
                if has_audio {
                    if ui.add_enabled(!view.busy("export_audio_recording"), egui::Button::new(view.t("history.exportRecording"))).clicked() {
                        view.run("export_audio_recording", json!({"sessionId": id}), &[]);
                    }
                    if ui.add_enabled(!view.busy("retranscribe_recording"), egui::Button::new(view.t("history.retranscribe"))).clicked() {
                        self.detail_tab = DetailTab::Retranscription;
                        self.retranscription_request = Some((id.to_owned(), view.success("retranscribe_recording")));
                        self.retranscription_result = None;
                        view.run("retranscribe_recording", json!({"sessionId": id}), HISTORY_INVALIDATION);
                    }
                }
                if ui.add_enabled(!view.busy("delete_history_entry"), egui::Button::new(view.t("common.delete"))).clicked() {
                    let confirm_title = view.t("history.confirmDeleteLocal").to_owned();
                    view.confirm(
                        confirm_title,
                        "delete_history_entry",
                        json!({"id": id}),
                        HISTORY_INVALIDATION,
                    );
                }
            });
        });
        });
    }

    fn playback(&mut self, ui: &mut egui::Ui, view: &mut crate::View<'_>, id: &str) {
        let state = view.data(PLAYBACK);
        let active = state["sessionId"] == id && state["finished"] == false;
        let playing = active && state["playing"] == true;
        let (action, label) = if playing {
            ("pause", "history.pauseRecording")
        } else if active {
            ("resume", "history.resumeRecording")
        } else {
            ("play", "history.playRecording")
        };
        let now = ui.input(|input| input.time);
        if active {
            view.actions.playback_visible = true;
        } else {
            self.seek_position = None;
        }
        ui.horizontal_wrapped(|ui| {
            if ui
                .add_enabled(!view.busy(PLAYBACK), egui::Button::new(view.t(label)))
                .clicked()
            {
                view.run(PLAYBACK, json!({"sessionId":id,"action":action}), &[]);
                self.next_playback_update = now + 0.25;
            }
            if !active {
                return;
            }
            let duration = state["durationMs"].as_u64().unwrap_or_default();
            let mut position = self
                .seek_position
                .or_else(|| state["positionMs"].as_u64())
                .unwrap_or_default();
            let slider = ui.add(
                egui::Slider::new(&mut position, 0..=duration)
                    .show_value(false)
                    .trailing_fill(true),
            );
            if slider.changed() {
                self.seek_position = Some(position);
            }
            if !slider.dragged() && !view.busy(PLAYBACK) {
                if let Some(target) = self.seek_position.take() {
                    view.run(
                        PLAYBACK,
                        json!({"sessionId":id,"action":"seek","positionMs":target}),
                        &[],
                    );
                }
            }
            let clock = |ms: u64| format!("{}:{:02}", ms / 60_000, ms / 1000 % 60);
            ui.weak(format!("{} / {}", clock(position), clock(duration)));
        });
        if playing {
            if now >= self.next_playback_update && !view.busy(PLAYBACK) {
                view.run(PLAYBACK, json!({"sessionId":id,"action":"status"}), &[]);
                self.next_playback_update = now + 0.25;
            }
            ui.ctx()
                .request_repaint_after(std::time::Duration::from_millis(250));
        }
    }

    fn show_text(&self, ui: &mut egui::Ui, view: &crate::View<'_>, text: &str) {
        if text.is_empty() {
            ui.label(RichText::new(view.t("history.rawEmpty")).weak());
        } else {
            ui.label(text);
        }
    }
}

fn record_matches(item: &Value, query: &str) -> bool {
    if ["finalText", "rawTranscript"]
        .iter()
        .filter_map(|key| item.get(key).and_then(Value::as_str))
        .any(|value| value.to_lowercase().contains(query))
    {
        return true;
    }
    item.get("references")
        .and_then(Value::as_array)
        .is_some_and(|references| {
            references.iter().any(|reference| {
                ["text", "url", "name"]
                    .iter()
                    .filter_map(|key| reference.get(key).and_then(Value::as_str))
                    .any(|value| value.to_lowercase().contains(query))
            })
        })
}

fn format_referenced_text(
    text: &str,
    references: Option<&Value>,
    view: &crate::View<'_>,
) -> String {
    let Some(references) = references.and_then(Value::as_array) else {
        return text.to_owned();
    };
    let mut formatted = text.to_owned();
    let mut image_number = 0_u64;
    for reference in references {
        if reference.get("kind").and_then(Value::as_str) != Some("image") {
            continue;
        }
        image_number += 1;
        let Some(token) = reference.get("renderedToken").and_then(Value::as_str) else {
            continue;
        };
        let index = reference
            .get("imageIndex")
            .and_then(Value::as_u64)
            .filter(|index| *index > 0)
            .unwrap_or(image_number);
        let label = view
            .t("history.copiedImageLabel")
            .replace("{{index}}", &index.to_string());
        formatted = formatted.replace(token, &format!("[{label}]"));
    }
    formatted
}

fn record_title(item: &Value, view: &crate::View<'_>) -> String {
    if let Some(text) = item
        .get("finalText")
        .and_then(Value::as_str)
        .filter(|text| !text.trim().is_empty())
    {
        return text.lines().next().unwrap_or(text).to_owned();
    }
    if let Some(text) = item
        .get("rawTranscript")
        .and_then(Value::as_str)
        .filter(|text| !text.trim().is_empty())
    {
        return text.lines().next().unwrap_or(text).to_owned();
    }
    match item.get("errorCode").and_then(Value::as_str) {
        Some("recording") => view.t("quickNote.recording").to_owned(),
        Some("cancelled") => view.t("quickNote.cancelledTitle").to_owned(),
        Some(_) => view.t("quickNote.failedTitle").to_owned(),
        None => view.t("quickNote.emptyTitle").to_owned(),
    }
}

fn mode_label(mode: &str, view: &crate::View<'_>) -> String {
    match mode {
        "light" => view.t("style.modes.light.name").to_owned(),
        "structured" => view.t("style.modes.structured.name").to_owned(),
        "formal" => view.t("style.modes.formal.name").to_owned(),
        _ => view.t("style.modes.raw.name").to_owned(),
    }
}

fn format_duration(view: &crate::View<'_>, milliseconds: u64) -> String {
    if milliseconds == 0 {
        return "—".to_owned();
    }
    if milliseconds < 60_000 {
        let mut seconds = milliseconds / 1_000;
        let mut tenths = (milliseconds % 1_000 + 50) / 100;
        if tenths == 10 {
            seconds += 1;
            tenths = 0;
        }
        view.t("common.durationSeconds")
            .replace("{{value}}", &format!("{seconds}.{tenths}"))
    } else {
        let mut minutes = milliseconds / 60_000;
        let mut tenths = (milliseconds % 60_000 + 3_000) / 6_000;
        if tenths == 10 {
            minutes += 1;
            tenths = 0;
        }
        view.t("common.durationMinutes")
            .replace("{{value}}", &format!("{minutes}.{tenths}"))
    }
}

fn card_frame<R>(ui: &mut egui::Ui, add_contents: impl FnOnce(&mut egui::Ui) -> R) -> R {
    egui::Frame::group(ui.style())
        .fill(ui.visuals().window_fill())
        .stroke(Stroke::new(
            1.0,
            ui.visuals().widgets.noninteractive.bg_stroke.color,
        ))
        .inner_margin(12.0)
        .corner_radius(egui::CornerRadius::same(18))
        .show(ui, add_contents)
        .inner
}

fn format_history_time(timestamp: &str) -> String {
    let Some(time) = timestamp.split_once('T').map(|(_, time)| time) else {
        return timestamp.to_owned();
    };
    let Some(clock) = time.get(..5) else {
        return timestamp.to_owned();
    };
    let Some((hour, minute)) = clock.split_once(':') else {
        return timestamp.to_owned();
    };
    let Ok(hour) = hour.parse::<u32>() else {
        return timestamp.to_owned();
    };
    let Ok(minute) = minute.parse::<u32>() else {
        return timestamp.to_owned();
    };
    if hour > 23 || minute > 59 {
        return timestamp.to_owned();
    }
    let display_hour = match hour % 12 {
        0 => 12,
        value => value,
    };
    format!(
        "{display_hour:02}:{minute:02} {}",
        if hour < 12 { "AM" } else { "PM" }
    )
}
