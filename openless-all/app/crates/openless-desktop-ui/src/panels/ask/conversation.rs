use super::*;

fn status<'a>(labels: &'a Labels, value: &'a Value) -> &'a str {
    match value.as_str().unwrap_or_default() {
        "queued" => labels.t("qa.compact.sending"),
        "thinking" => labels.t("qa.thinking"),
        "recording" => labels.t("qa.statusRecording"),
        "transcribing" => labels.t("capsule.transcribing"),
        "writing" => labels.text("正在生成…", "Writing…"),
        "compacting" => labels.text("正在整理上下文…", "Compacting context…"),
        "polishing" => labels.t("capsule.selectionPolish.polishing"),
        "running" => labels.text("进行中", "Running"),
        "completed" => labels.text("已完成", "Completed"),
        "failed" | "error" => labels.t("qa.statusError"),
        "cancelled" => labels.t("capsule.cancelled"),
        "disabled" => labels.text("联网搜索已关闭", "Web search is off"),
        "unsupported" => labels.text("模型不支持搜索", "Search unsupported"),
        "rejected" => labels.text("搜索请求被拒绝", "Search rejected"),
        "snippet_only" => labels.text("仅有未验证的摘要", "Unverified snippets only"),
        "searching" => labels.t("qa.activity.searchingWeb"),
        "reading" => labels.t("qa.activity.readingWeb"),
        "done" => labels.text("搜索完成", "Search complete"),
        "no_results" => labels.text("没有搜索结果", "No results"),
        "not_attempted" => labels.text("未打开", "Not opened"),
        "read" => labels.text("已阅读", "Read"),
        "not_relevant" => labels.text("不相关", "Not relevant"),
        "blocked" => labels.text("网页受限", "Page blocked"),
        "idle" => "",
        other => other,
    }
}

fn copy(ui: &mut Ui, labels: &Labels, text: &str) {
    if ui.small_button(labels.t("common.copy")).clicked() {
        ui.ctx().copy_text(text.to_owned());
        crate::motion::push_toast(
            ui.ctx(),
            labels.t("common.copied"),
            crate::motion::ToastTone::Success,
        );
    }
}

fn slice_chars(text: &str, count: usize) -> &str {
    match text.char_indices().nth(count) {
        Some((byte_idx, _)) => &text[..byte_idx],
        None => text,
    }
}

/// Paints prose with a gentle `vibedesign.tips` No. 030 "Soft edge" frontier tint on the last
/// few newly-revealed characters during active streaming, without changing layout or wrapping.
fn paint_prose(ui: &mut Ui, paragraph: &str, soft_edge: bool) {
    let heading = paragraph.trim_start_matches('#');
    let is_heading = heading.len() < paragraph.len() && heading.starts_with(' ');
    let content = if is_heading {
        heading.trim_start()
    } else {
        paragraph
    };
    if !soft_edge || ui.style().animation_time == 0.0 || content.is_empty() {
        let rich = if is_heading {
            RichText::new(content).strong()
        } else {
            RichText::new(content)
        };
        ui.add(egui::Label::new(rich).selectable(true).wrap());
        return;
    }

    let chars: Vec<char> = content.chars().collect();
    let frontier = 8usize.min(chars.len());
    let settled_len = chars.len() - frontier;
    let ink = ui.visuals().text_color();
    let accent = ui.visuals().hyperlink_color;
    let coral = egui::Color32::from_rgb(244, 114, 182);
    let font = if is_heading {
        design::semibold(14.0)
    } else {
        egui::FontId::proportional(14.0)
    };

    let mut job = egui::text::LayoutJob::default();
    if settled_len > 0 {
        let settled: String = chars[..settled_len].iter().collect();
        job.append(
            &settled,
            0.0,
            egui::TextFormat {
                font_id: font.clone(),
                color: ink,
                ..Default::default()
            },
        );
    }
    for (idx, ch) in chars[settled_len..].iter().enumerate() {
        let u = (idx + 1) as f32 / frontier.max(1) as f32; // 0 -> 1 toward leading edge
        let tint = if u < 0.55 {
            ink.lerp_to_gamma(accent, (u / 0.55) * 0.72)
        } else {
            accent.lerp_to_gamma(coral, ((u - 0.55) / 0.45) * 0.55)
        };
        let color = tint.gamma_multiply(1.0 - 0.35 * u * u);
        job.append(
            &ch.to_string(),
            0.0,
            egui::TextFormat {
                font_id: font.clone(),
                color,
                ..Default::default()
            },
        );
    }
    ui.add(egui::Label::new(job).selectable(true).wrap());
}

fn message(ui: &mut Ui, labels: &Labels, id: egui::Id, user: bool, text: &str, streaming: bool) {
    if text.is_empty() {
        return;
    }
    let total_chars = text.chars().count();
    let (shown_chars, active_stream) = if user {
        (total_chars, false)
    } else {
        crate::motion::stream_reveal_chars(ui, id, total_chars, streaming)
    };
    let visible = slice_chars(text, shown_chars);
    if visible.is_empty() {
        return;
    }
    ui.horizontal(|ui| {
        ui.strong(if user {
            labels.text("你", "You")
        } else {
            "OpenLess"
        });
        if !streaming {
            copy(ui, labels, text);
        }
    });
    if user {
        ui.add(egui::Label::new(visible).selectable(true).wrap());
        return;
    }
    let sections: Vec<&str> = visible.split("```").collect();
    let last_sec = sections.len().saturating_sub(1);
    for (index, section) in sections.iter().enumerate() {
        if index % 2 == 1 {
            let code = section
                .split_once('\n')
                .map_or(*section, |(_, body)| body)
                .trim_end();
            design::panel(ui).show(ui, |ui| {
                copy(ui, labels, code);
                ui.add(
                    egui::Label::new(RichText::new(code).monospace())
                        .selectable(true)
                        .wrap(),
                );
            });
        } else {
            let paragraphs: Vec<&str> = section.trim().split("\n\n").collect();
            let last_para = paragraphs.len().saturating_sub(1);
            for (p_idx, paragraph) in paragraphs.iter().enumerate() {
                if paragraph.is_empty() {
                    continue;
                }
                let is_frontier = (active_stream || streaming) && index == last_sec && p_idx == last_para;
                paint_prose(ui, paragraph, is_frontier);
            }
        }
    }
}

fn error(ui: &mut Ui, labels: &Labels, value: &Value) {
    if !value.is_null() && value["code"] != "cancelled" {
        ui.colored_label(
            ui.visuals().error_fg_color,
            labels.error(&error_text(value)),
        );
    }
}

fn map_agent_state(status_str: &str) -> crate::agent_loader::AgentState {
    match status_str {
        "thinking" | "compacting" => crate::agent_loader::AgentState::Thinking,
        "searching" | "reading" | "writing" | "polishing" | "transcribing" | "recording"
        | "running" => crate::agent_loader::AgentState::Working,
        "queued" => crate::agent_loader::AgentState::Waiting,
        "completed" | "done" => crate::agent_loader::AgentState::Done,
        "failed" | "error" | "cancelled" => crate::agent_loader::AgentState::Error,
        _ => crate::agent_loader::AgentState::Thinking,
    }
}

fn activity(ui: &mut Ui, labels: &Labels, turn: &Value) {
    let raw_status = turn["status"].as_str().unwrap_or_default();
    if raw_status != "completed" && !raw_status.is_empty() {
        let state = map_agent_state(raw_status);
        let active = !matches!(
            state,
            crate::agent_loader::AgentState::Done | crate::agent_loader::AgentState::Error
        );
        ui.horizontal_wrapped(|ui| {
            ui.spacing_mut().item_spacing.x = 7.0;
            crate::agent_loader::paint_loader(
                ui,
                ui.scope_id().with(("turn-loader", turn["turnId"].as_str())),
                state,
                19.0,
                ui.visuals().panel_fill,
            );
            crate::agent_loader::status_shimmer_label(ui, status(labels, &turn["status"]), active);
            if turn["deepThinking"] == true {
                design::pill_badge(
                    ui,
                    labels.text("深度思考", "Deep thinking"),
                    design::BadgeTone::Neutral,
                );
            }
        });
    }
    for tool in rows(&turn["tools"]) {
        let name = match tool["name"].as_str().unwrap_or_default() {
            "web_search" => labels.text("联网搜索", "Web search"),
            "calculator" => labels.text("计算", "Calculate"),
            "read_context" => labels.text("读取环境", "Read context"),
            "read_page" => labels.text("阅读网页", "Read page"),
            "github_releases" => labels.text("查询发布版本", "GitHub releases"),
            other => other,
        };
        ui.weak(format!("{name} · {}", status(labels, &tool["status"])));
        error(ui, labels, &tool["error"]);
    }
    error(ui, labels, &turn["error"]);
    error(ui, labels, &turn["searchError"]);
}

fn sources(
    ui: &mut Ui,
    labels: &Labels,
    connection: &mut Connection,
    conversation: &Value,
    turn: &Value,
    open: &mut Option<String>,
) {
    let id = turn["turnId"]
        .as_str()
        .or_else(|| turn["currentTurnId"].as_str());
    let Some(id) = id else { return };
    let items = rows(&turn["sources"]);
    let search = status(labels, &turn["searchStatus"]);
    if items.is_empty() {
        if !search.is_empty() {
            ui.weak(search);
        }
        return;
    }
    let expanded = open.as_deref() == Some(id);
    let title = format!(
        "{} · {} {}",
        search,
        items.len(),
        labels.text("个来源", "sources")
    );
    if ui.selectable_label(expanded, title).clicked() {
        *open = (!expanded).then(|| id.to_owned());
    }
    if !expanded {
        return;
    }
    for source in items {
        let url = source["url"].as_str().unwrap_or_default();
        let title = source["title"]
            .as_str()
            .filter(|title| !title.is_empty())
            .unwrap_or(url);
        ui.push_id(&source["sourceId"].as_str(), |ui| {
            if ui.link(title).on_hover_text(url).clicked() {
                connection.send("ask_open_source", json!({"conversationId":conversation,"turnId":id,"sourceId":source["sourceId"]}));
            }
            if let Some(text) = source["snippet"].as_str() { ui.label(text); }
            ui.weak(status(labels, &source["readStatus"]));
        });
    }
}

impl Ask {
    pub(super) fn qa_busy(&self, connection: &Connection) -> bool {
        connection.busy("qa_toggle_recording")
            || connection.busy("qa_stop_recording")
            || connection.busy("qa_set_edit_instruction_mode")
            || connection.busy("qa_cancel_turn")
            || connection.busy("get_selection_voice_preview")
            || connection.busy("confirm_selection_voice_preview")
            || connection.busy("revert_selection_voice_preview")
    }

    fn quick_result(&mut self, ui: &mut Ui, labels: &Labels, connection: &mut Connection) {
        let activity = &self.snapshot["activity"];
        if self.working() {
            let (agent_state, hint) = match activity["kind"].as_str() {
                Some("searching_web") => (
                    crate::agent_loader::AgentState::Working,
                    labels.t("qa.activity.searchingWeb").to_owned(),
                ),
                Some("reading_web") => (
                    crate::agent_loader::AgentState::Working,
                    labels.t("qa.activity.readingWeb").to_owned(),
                ),
                Some("using_tool") => (
                    crate::agent_loader::AgentState::Working,
                    labels.t("qa.activity.usingTool").replace(
                        "{{tool}}",
                        activity["toolName"]
                            .as_str()
                            .unwrap_or(labels.t("qa.activity.tool")),
                    ),
                ),
                _ => {
                    let phase = self.snapshot["phase"].as_str().unwrap_or("thinking");
                    (map_agent_state(phase), status(labels, &self.snapshot["phase"]).to_owned())
                }
            };
            ui.horizontal(|ui| {
                ui.spacing_mut().item_spacing.x = 7.0;
                crate::agent_loader::paint_loader(
                    ui,
                    ui.scope_id().with("quick-loader"),
                    agent_state,
                    19.0,
                    ui.visuals().panel_fill,
                );
                crate::agent_loader::status_shimmer_label(ui, &hint, true);
            });
            return;
        }
        if let Some(outcome) = self.qa_outcome.as_deref() {
            ui.label(match outcome {
                "inserted" => labels.t("voiceEdit.phase.completed"),
                "paste_sent" => labels.text("已发送粘贴操作", "Paste sent"),
                "copied_fallback" => labels.t("common.copied"),
                _ => labels.t("common.operationFailed"),
            });
            return;
        }
        let Some(id) = self.snapshot["sessionId"].as_str() else {
            return;
        };
        let ready = self.connected && !self.qa_busy(connection);
        if let Some(preview) = &mut self.qa_preview {
            if let Some(summary) = preview["summary"].as_str() {
                ui.strong(summary);
            }
            if let Some(source) = preview["sourceText"].as_str() {
                ui.weak(source);
            }
            if let Value::String(text) = &mut preview["text"] {
                ui.add(
                    egui::TextEdit::multiline(text)
                        .desired_width(ui.available_width())
                        .interactive(ready),
                );
                if ui
                    .add_enabled(
                        ready && !text.trim().is_empty(),
                        egui::Button::new(labels.t("voiceEdit.commit")),
                    )
                    .clicked()
                {
                    connection.send(
                        "confirm_selection_voice_preview",
                        json!({"qaSessionId":id,"text":text}),
                    );
                }
            }
            if ui
                .add_enabled(ready, egui::Button::new(labels.t("common.cancel")))
                .clicked()
            {
                self.qa_preview = None;
            }
        } else if self.snapshot["editApplyAvailable"] == true {
            if ui
                .add_enabled(ready, egui::Button::new(labels.t("qa.editApplyReplace")))
                .clicked()
            {
                connection.send("get_selection_voice_preview", json!({"qaSessionId":id}));
            }
        }
        // Older Linux hosts bind revert to the global polish session instead of the QA turn.
        if self.snapshot["editRevertAvailable"] == true
            && (!cfg!(target_os = "linux") || self.snapshot["qaSessionRevert"] == true)
            && ui
                .add_enabled(ready, egui::Button::new(labels.t("qa.editRevertPrevious")))
                .clicked()
        {
            connection.send("revert_selection_voice_preview", json!({"qaSessionId":id}));
        }
    }

    fn result(&mut self, ui: &mut Ui, labels: &Labels) {
        let submission = &self.snapshot["submission"];
        let delivery = match submission["delivery"].as_str() {
            Some("written") if submission["route"] == "edit" => {
                labels.text("已替换原文", "Replaced in the original editor")
            }
            Some("written") => labels.text("已写入原编辑器", "Inserted in the original editor"),
            Some("unknown") => labels.text(
                "粘贴前请检查原编辑器",
                "Check the original editor before pasting",
            ),
            Some("retained") => labels.text(
                "未能写入，结果保留在这里",
                "Could not insert. Your result is kept here.",
            ),
            Some("pending") => labels.t("voiceEdit.phase.committing"),
            _ => "",
        };
        if !delivery.is_empty() {
            ui.label(delivery);
        }
        match submission["copyStatus"].as_str() {
            Some("copied") => {
                ui.weak(labels.t("common.copied"));
            }
            Some("failed") => {
                ui.colored_label(
                    ui.visuals().error_fg_color,
                    labels.t("insertFallbackCard.copyFailed"),
                );
            }
            _ => {}
        }
        let Some(text) = submission["resultText"]
            .as_str()
            .filter(|text| !text.is_empty())
        else {
            return;
        };
        if submission["route"] == "clarify" {
            ui.label(text);
        } else {
            let id = submission["currentTurnId"].as_str().unwrap_or_default();
            if self.result_edit.0 != id || self.result_edit.1 != text {
                self.result_edit = (id.to_owned(), text.to_owned(), text.to_owned());
            }
            ui.add(
                egui::TextEdit::multiline(&mut self.result_edit.2)
                    .desired_rows(2)
                    .desired_width(ui.available_width()),
            );
            copy(ui, labels, &self.result_edit.2);
        }
    }

    pub(super) fn conversation_view(
        &mut self,
        ui: &mut Ui,
        labels: &Labels,
        connection: &mut Connection,
        height: f32,
    ) {
        let output = egui::ScrollArea::vertical()
            .id_salt(("conversation", self.conversation.as_deref()))
            .auto_shrink([false, false])
            .max_height(height)
            .stick_to_bottom(true)
            .show(ui, |ui| {
                ui.set_width(ui.available_width());
                if self.quick {
                    let messages = rows(&self.snapshot["messages"]);
                    if messages.is_empty() && !self.working() {
                        ui.weak(labels.t("qa.emptyTitle"));
                    }
                    let msg_count = messages.len();
                    for (idx, item) in messages.iter().enumerate() {
                        if let Some(selection) = item["selectionText"].as_str() {
                            ui.weak(format!("{} {selection}", labels.t("qa.selectionPreview")));
                        }
                        let is_streaming = self.working() && idx + 1 == msg_count && item["role"] != "user";
                        message(
                            ui,
                            labels,
                            ui.scope_id().with(("quick-msg", idx)),
                            item["role"] == "user",
                            item["content"].as_str().unwrap_or_default(),
                            is_streaming,
                        );
                    }
                    error(ui, labels, &self.snapshot["lastError"]);
                    self.quick_result(ui, labels, connection);
                } else {
                    let submission = &self.snapshot["submission"];
                    let history = rows(&self.snapshot["turns"]);
                    let conversation = &self.snapshot["conversationId"];
                    if history.is_empty()
                        && submission.is_null()
                        && !self.materials.has_content(&self.snapshot)
                    {
                        ui.vertical_centered(|ui| {
                            ui.add_space((height * 0.35).max(0.0));
                            ui.strong(labels.t("qa.emptyTitle"));
                        });
                    }
                    for turn in history {
                        let tid = turn["turnId"].as_str();
                        let turn_streaming = matches!(
                            turn["status"].as_str(),
                            Some("writing" | "thinking" | "running" | "searching" | "reading" | "polishing")
                        );
                        ui.push_id(tid, |ui| {
                            message(
                                ui,
                                labels,
                                ui.scope_id().with("user"),
                                true,
                                turn["userMessage"]["text"].as_str().unwrap_or_default(),
                                false,
                            );
                            for item in rows(&turn["attachments"]) {
                                ui.weak(item["displayName"].as_str().unwrap_or_default());
                            }
                            message(
                                ui,
                                labels,
                                ui.scope_id().with("assistant"),
                                false,
                                turn["assistantMessage"]["text"]
                                    .as_str()
                                    .unwrap_or_default(),
                                turn_streaming,
                            );
                            activity(ui, labels, turn);
                            sources(
                                ui,
                                labels,
                                connection,
                                conversation,
                                turn,
                                &mut self.sources,
                            );
                            ui.separator();
                        });
                    }
                    if submission.is_object() {
                        if !history
                            .iter()
                            .any(|turn| turn["turnId"] == submission["currentTurnId"])
                        {
                            activity(ui, labels, submission);
                            sources(
                                ui,
                                labels,
                                connection,
                                conversation,
                                submission,
                                &mut self.sources,
                            );
                        }
                        self.result(ui, labels);
                    }
                    self.material_list(ui, labels, connection);
                }
                if self.sent.as_ref().is_some_and(|sent| sent.turn.is_none()) {
                    ui.weak(labels.t("qa.compact.sending"));
                }
                if let Some(text) = &self.recover {
                    ui.label(text);
                    copy(ui, labels, text);
                    if ui
                        .button(labels.text("恢复草稿", "Restore draft"))
                        .clicked()
                    {
                        if let Some(text) = self.recover.take() {
                            let current = std::mem::take(&mut self.composer.text);
                            self.composer.replace(text);
                            self.recover = (!current.is_empty()).then_some(current);
                        }
                    }
                }
                if std::mem::take(&mut self.jump) {
                    ui.scroll_to_cursor(Some(egui::Align::BOTTOM));
                }
            });
        design::scroll_fade_masks(ui, &output, ui.visuals().panel_fill, 20.0);
        if output.state.clamped_offset().y + output.inner_rect.height() + 8.0
            < output.content_size.y
        {
            let rect = egui::Rect::from_min_size(
                output.inner_rect.right_bottom() - vec2(40.0, 38.0),
                vec2(30.0, 30.0),
            );
            let mut overlay = design::child(ui, rect, "ask-jump-bottom");
            if design::icon_button(&mut overlay, "chevDown", labels.t("qa.jumpToLatest"), 30.0, true)
                .clicked()
            {
                self.jump = true;
                ui.ctx().request_repaint();
            }
        }
    }
}
