use super::field;
use crate::{ui as design, View};
use egui::Ui;
use serde_json::{json, Value};
use std::time::{SystemTime, UNIX_EPOCH};

const BEGIN: &str = "begin_history_learning";
const SUBMIT: &str = "submit_history_learning";
const ACCEPT: &str = "accept_history_learning";
const CANCEL: &str = "cancel_history_learning";

pub(super) struct Learning {
    source: Option<Value>,
    corrected: String,
    vocabulary: bool,
    expression: bool,
    submitted: bool,
    result: Option<Value>,
    accepting: Option<(String, u64)>,
    saved: bool,
    closing: bool,
}

impl Learning {
    pub fn eligible(item: &Value, view: &View<'_>) -> bool {
        item["source"] == "voice"
            && item["errorCode"].is_null()
            && item["translationActive"] != true
            && item["polishSource"] != "translation"
            && !field(item, "finalText").trim().is_empty()
            && (view.prefs()["vocabularyLearningEnabled"] == true
                || view.prefs()["expressionLearningEnabled"] == true)
    }

    pub fn open(view: &mut View<'_>, id: &str) -> Self {
        view.query(BEGIN, BEGIN, json!({"historyId":id}));
        Self {
            source: None,
            corrected: String::new(),
            vocabulary: view.prefs()["vocabularyLearningEnabled"] == true,
            expression: view.prefs()["expressionLearningEnabled"] == true,
            submitted: false,
            result: None,
            accepting: None,
            saved: false,
            closing: false,
        }
    }

    pub fn show(&mut self, ui: &Ui, view: &mut View<'_>) -> bool {
        if self.source.is_none() && view.settled(BEGIN) {
            let source = view.data(BEGIN);
            self.corrected = field(source, "originalText").to_owned();
            self.source = Some(source.clone());
            view.actions.invalidate.push(BEGIN);
        }
        if self.submitted && self.result.is_none() && view.settled(SUBMIT) {
            self.result = Some(view.data(SUBMIT).clone());
            view.actions.invalidate.push(SUBMIT);
        }
        if !view.busy(ACCEPT) {
            if let Some((id, previous)) = self.accepting.take() {
                if view.success(ACCEPT) > previous {
                    self.saved = true;
                    self.dismiss(&id);
                }
            }
        }
        let close = design::dialog(
            ui,
            "history-learning",
            view.t("historyLearning.title"),
            540.0,
            |ui| {
                self.content(ui, view);
                ui.button(view.t("common.close")).clicked()
            },
        );
        self.closing |= close;
        if !self.closing || view.loading(BEGIN) || view.loading(SUBMIT) || view.busy(ACCEPT) {
            return false;
        }
        if let Some(token) = self.source.as_ref().and_then(|s| s["token"].as_str()) {
            view.run(CANCEL, json!({"token":token}), &[]);
        }
        view.actions.invalidate.extend([BEGIN, SUBMIT]);
        true
    }

    fn dismiss(&mut self, id: &str) {
        if let Some(candidates) = self
            .result
            .as_mut()
            .and_then(|r| r["candidates"].as_array_mut())
        {
            candidates.retain(|entry| entry["id"] != id);
        }
    }

    fn content(&mut self, ui: &mut Ui, view: &mut View<'_>) {
        if view.loading(BEGIN) || view.loading(SUBMIT) || self.closing {
            ui.spinner();
            return;
        }
        let Some(source) = &self.source else {
            ui.weak(view.t("historyLearning.unavailable"));
            return;
        };
        let Some(token) = source["token"].as_str() else {
            ui.weak(view.t("historyLearning.unavailable"));
            return;
        };
        if (self.vocabulary && view.prefs()["vocabularyLearningEnabled"] != true)
            || (self.expression && view.prefs()["expressionLearningEnabled"] != true)
        {
            ui.weak(view.t("historyLearning.disabled"));
            return;
        }
        let now = SystemTime::now()
            .duration_since(UNIX_EPOCH)
            .unwrap_or_default()
            .as_millis() as u64;
        let expires = source["expiresAtMs"].as_u64().unwrap_or_default();
        if now >= expires {
            ui.weak(view.t("historyLearning.expired"));
            return;
        }
        ui.ctx()
            .request_repaint_after(std::time::Duration::from_millis(expires - now));
        if let Some(result) = self.result.as_ref().filter(|r| r.is_object()) {
            if result["expressionRecorded"] == true {
                ui.label(view.t("historyLearning.expressionRecorded"));
            }
            if self.saved {
                ui.label(view.t("historyLearning.vocabularySaved"));
            }
            let candidates = result["candidates"]
                .as_array()
                .map(Vec::as_slice)
                .unwrap_or_default();
            if candidates.is_empty() && !self.saved && result["expressionRecorded"] != true {
                ui.weak(view.t("historyLearning.noLearning"));
            }
            let mut ignored = None;
            for entry in candidates {
                let id = field(entry, "id");
                ui.separator();
                ui.strong(format!(
                    "{} → {}",
                    field(entry, "pattern"),
                    field(entry, "replacement")
                ));
                ui.add_enabled_ui(!view.busy(ACCEPT), |ui| {
                    ui.horizontal_wrapped(|ui| {
                        if ui.button(view.t("historyLearning.acceptWord")).clicked() {
                            self.accepting = Some((id.to_owned(), view.success(ACCEPT)));
                            view.run(
                                ACCEPT,
                                json!({"token":token,"candidateId":id}),
                                &[
                                    "list_vocab",
                                    "list_pending_corrections",
                                    "list_correction_rules",
                                ],
                            );
                        }
                        if ui.button(view.t("historyLearning.ignoreWord")).clicked() {
                            ignored = Some(id.to_owned());
                        }
                    });
                });
            }
            if let Some(id) = ignored {
                self.dismiss(&id);
            }
            return;
        }
        if self.submitted {
            let message = match view.store.error.as_deref() {
                Some("learningNotEligible" | "learningWindowDenied" | "learningEmpty") => {
                    "historyLearning.unavailable"
                }
                Some("learningSourceExpired" | "learningPayloadConflict") => {
                    "historyLearning.sourceChanged"
                }
                Some("learningPermissionOff") => "historyLearning.disabled",
                Some("learningLimit") => "historyLearning.limit",
                _ => "common.operationFailed",
            };
            ui.weak(view.t(message));
        }
        let original = field(source, "originalText");
        ui.weak(view.t("historyLearning.original"));
        ui.label(original);
        ui.add_enabled_ui(!self.submitted, |ui| {
            ui.label(view.t("historyLearning.corrected"));
            ui.add(
                egui::TextEdit::multiline(&mut self.corrected)
                    .desired_rows(5)
                    .desired_width(f32::INFINITY),
            );
            if view.prefs()["vocabularyLearningEnabled"] == true {
                ui.checkbox(&mut self.vocabulary, view.t("historyLearning.vocabulary"));
            }
            if view.prefs()["expressionLearningEnabled"] == true {
                ui.checkbox(&mut self.expression, view.t("historyLearning.expression"));
            }
        });
        let valid = !self.corrected.trim().is_empty()
            && self.corrected != original
            && (self.vocabulary || self.expression);
        let label = if self.submitted {
            "historyLearning.retry"
        } else {
            "historyLearning.review"
        };
        if ui
            .add_enabled(valid, egui::Button::new(view.t(label)))
            .clicked()
        {
            self.submitted = true;
            self.result = None;
            let request = json!({
                "token": token,
                "correctedText": self.corrected,
                "requestVocabulary": self.vocabulary,
                "requestExpression": self.expression,
            });
            view.query(SUBMIT, SUBMIT, request);
        }
    }
}
