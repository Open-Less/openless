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
    }
}

fn message(ui: &mut Ui, labels: &Labels, user: bool, text: &str) {
    if text.is_empty() {
        return;
    }
    ui.horizontal(|ui| {
        ui.strong(if user {
            labels.text("你", "You")
        } else {
            "OpenLess"
        });
        copy(ui, labels, text);
    });
    if user {
        ui.add(egui::Label::new(text).selectable(true).wrap());
        return;
    }
    for (index, section) in text.split("```").enumerate() {
        if index % 2 == 1 {
            let code = section
                .split_once('\n')
                .map_or(section, |(_, body)| body)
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
            for paragraph in section.trim().split("\n\n") {
                let heading = paragraph.trim_start_matches('#');
                let rich = if heading.len() < paragraph.len() && heading.starts_with(' ') {
                    RichText::new(heading.trim_start()).strong()
                } else {
                    RichText::new(paragraph)
                };
                ui.add(egui::Label::new(rich).selectable(true).wrap());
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

fn activity(ui: &mut Ui, labels: &Labels, turn: &Value) {
    if turn["status"] != "completed" {
        ui.horizontal_wrapped(|ui| {
            if !matches!(turn["status"].as_str(), Some("cancelled" | "failed")) {
                ui.spinner();
            }
            ui.weak(status(labels, &turn["status"]));
            if turn["deepThinking"] == true {
                ui.weak(labels.text("深度思考", "Deep thinking"));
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
            let hint = match activity["kind"].as_str() {
                Some("searching_web") => labels.t("qa.activity.searchingWeb").to_owned(),
                Some("reading_web") => labels.t("qa.activity.readingWeb").to_owned(),
                Some("using_tool") => labels.t("qa.activity.usingTool").replace(
                    "{{tool}}",
                    activity["toolName"]
                        .as_str()
                        .unwrap_or(labels.t("qa.activity.tool")),
                ),
                _ => status(labels, &self.snapshot["phase"]).to_owned(),
            };
            ui.weak(hint);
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
                    for item in messages {
                        if let Some(selection) = item["selectionText"].as_str() {
                            ui.weak(format!("{} {selection}", labels.t("qa.selectionPreview")));
                        }
                        message(
                            ui,
                            labels,
                            item["role"] == "user",
                            item["content"].as_str().unwrap_or_default(),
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
                        ui.push_id(turn["turnId"].as_str(), |ui| {
                            message(
                                ui,
                                labels,
                                true,
                                turn["userMessage"]["text"].as_str().unwrap_or_default(),
                            );
                            for item in rows(&turn["attachments"]) {
                                ui.weak(item["displayName"].as_str().unwrap_or_default());
                            }
                            message(
                                ui,
                                labels,
                                false,
                                turn["assistantMessage"]["text"]
                                    .as_str()
                                    .unwrap_or_default(),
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
        if output.state.clamped_offset().y + output.inner_rect.height() + 8.0
            < output.content_size.y
        {
            let rect = egui::Rect::from_min_size(
                output.inner_rect.right_bottom() - vec2(36.0, 30.0),
                vec2(28.0, 26.0),
            );
            if ui
                .put(rect, egui::Button::new("↓"))
                .on_hover_text(labels.t("qa.jumpToLatest"))
                .clicked()
            {
                self.jump = true;
                ui.ctx().request_repaint();
            }
        }
    }
}
