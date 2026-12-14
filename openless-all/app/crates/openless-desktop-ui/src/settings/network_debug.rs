use serde_json::{json, Value};

use super::{
    controls::{card, row},
    Settings,
};

impl Settings {
    pub(super) fn network(&mut self, ui: &mut egui::Ui, view: &mut crate::View<'_>) {
        card(ui, view.t("settings.network.title"), |ui| {
            self.toggle(
                ui,
                view,
                "/useSystemProxy",
                "settings.network.useSystemProxyLabel",
                Some("settings.network.useSystemProxyDesc"),
            );
        });
    }

    pub(super) fn debug(&mut self, ui: &mut egui::Ui, view: &mut crate::View<'_>) {
        card(ui, view.t("settings.debug.title"), |ui| {
            self.toggle(
                ui,
                view,
                "/recordAudioForDebug",
                "settings.recording.recordAudioForDebugLabel",
                Some("settings.recording.recordAudioForDebugDesc"),
            );
            if view.prefs()["recordAudioForDebug"] == true {
                self.toggle(
                    ui,
                    view,
                    "/debugArchiveProcessed",
                    "settings.recording.debugArchiveProcessedLabel",
                    Some("settings.recording.debugArchiveProcessedDesc"),
                );
                self.toggle(
                    ui,
                    view,
                    "/debugArchiveRaw",
                    "settings.recording.debugArchiveRawLabel",
                    Some("settings.recording.debugArchiveRawDesc"),
                );
            }
            self.number(
                ui,
                view,
                "/audioRecordingMaxEntries",
                "settings.recording.audioRecordingMaxEntriesLabel",
                1.0,
                200.0,
                true,
            );
            ui.add_space(6.0);
            self.hotword_inspector(ui, view);
            if cfg!(any(target_os = "macos", windows)) {
                self.cursor_probe(ui, view);
                self.error_log_export(ui, view);
            }
        });
    }

    fn cursor_probe(&mut self, ui: &mut egui::Ui, view: &mut crate::View<'_>) {
        const KEY: &str = "settings.debug.cursor_probe";
        let now = ui.ctx().input(|i| i.time);
        let loading = view.loading(KEY);
        if !loading {
            self.probe_deadline = None;
        } else if self.probe_deadline.is_some() {
            ui.ctx()
                .request_repaint_after(std::time::Duration::from_millis(250));
        }
        let remaining = self
            .probe_deadline
            .map(|until| (until - now).ceil().max(1.0) as u64);
        let btn_label = if let Some(secs) = remaining {
            view.t("settings.debug.cursorProbeCountdown")
                .replace("{{n}}", &secs.to_string())
        } else {
            view.t("settings.debug.cursorProbeBtn").to_owned()
        };
        row(
            ui,
            view.t("settings.debug.cursorProbeLabel"),
            Some(view.t("settings.debug.cursorProbeDesc")),
            |ui| {
                if ui
                    .add_enabled(!loading, egui::Button::new(btn_label).corner_radius(10))
                    .clicked()
                {
                    self.probe_attempt += 1;
                    self.probe_deadline = Some(now + 5.0);
                    view.query(
                        KEY,
                        "debug_read_cursor_context",
                        json!({"delayMs": 5000, "attempt": self.probe_attempt}),
                    );
                    view.actions.invalidate.push(KEY);
                }
                if self.probe_attempt > 0 && !loading && view.data(KEY).is_object() {
                    let result = view.data(KEY);
                    ui.add_space(6.0);
                    egui::Frame::new()
                        .fill(ui.visuals().faint_bg_color)
                        .stroke(ui.visuals().window_stroke)
                        .corner_radius(10)
                        .inner_margin(10)
                        .show(ui, |ui| {
                            ui.set_max_width(420.0);
                            let status = result["status"].as_str().unwrap_or("unknown");
                            let reason = result["reason"].as_str().unwrap_or_default();
                            let elapsed = result["elapsedMs"].as_u64().unwrap_or(0);
                            let header = if reason.is_empty() {
                                format!("{status} · {elapsed}ms")
                            } else {
                                format!("{status} — {reason} · {elapsed}ms")
                            };
                            ui.monospace(header);
                            let app = result["appName"].as_str().unwrap_or("?");
                            let bundle = result["bundleId"].as_str().unwrap_or("?");
                            ui.small(format!("{app} ({bundle})"));
                            if let Some(text) = result["window"]["text"].as_str() {
                                let cursor = result["window"]["cursor"].as_u64().unwrap_or(0) as usize;
                                let split = text
                                    .char_indices()
                                    .nth(cursor)
                                    .map(|(i, _)| i)
                                    .unwrap_or(text.len());
                                let marker = format!("⟦{}⟧", view.t("settings.debug.cursorLabel"));
                                ui.add_space(4.0);
                                ui.monospace(format!("{}{marker}{}", &text[..split], &text[split..]));
                            }
                        });
                }
            },
        );
    }

    fn error_log_export(&mut self, ui: &mut egui::Ui, view: &mut crate::View<'_>) {
        let busy = view.busy("export_error_log");
        let btn_label = view.t(if busy {
            "modal.about.exporting"
        } else {
            "modal.about.exportErrorLogBtn"
        });
        row(
            ui,
            view.t("modal.about.exportErrorLog"),
            Some(view.t("modal.about.exportErrorLogDesc")),
            |ui| {
                if ui
                    .add_enabled(!busy, egui::Button::new(btn_label).corner_radius(10))
                    .clicked()
                {
                    view.run("export_error_log", json!({}), &[]);
                }
            },
        );
    }

    fn hotword_inspector(&mut self, ui: &mut egui::Ui, view: &mut crate::View<'_>) {
        let now = ui.ctx().input(|i| i.time);
        if let (Some(id), Some(started)) = (self.hotword_capture_id.clone(), self.hotword_started) {
            if now - started >= 300.0 {
                view.run(
                    "debug_asr_hotwords",
                    json!({ "action": "stop", "captureId": id }),
                    &[],
                );
                self.hotword_capture_id = None;
                self.hotword_started = None;
            } else if now - self.hotword_last_poll >= 2.0 && !view.busy("debug_asr_hotwords") {
                self.hotword_last_poll = now;
                view.query(
                    "settings_debug_hotwords",
                    "debug_asr_hotwords",
                    json!({ "action": "read", "captureId": id }),
                );
                view.actions.invalidate.push("settings_debug_hotwords");
            }
            ui.ctx()
                .request_repaint_after(std::time::Duration::from_secs(2));
        }

        let active = self.hotword_capture_id.is_some();
        let label = view.t(if active {
            "settings.debug.hotwordStop"
        } else {
            "settings.debug.hotwordStart"
        });
        row(
            ui,
            view.t("settings.debug.hotwordLabel"),
            Some(view.t("settings.debug.hotwordDesc")),
            |ui| {
                if ui.button(label).clicked() {
                    if let Some(id) = self.hotword_capture_id.take() {
                        self.hotword_started = None;
                        view.run(
                            "debug_asr_hotwords",
                            json!({ "action": "stop", "captureId": id }),
                            &[],
                        );
                    } else {
                        let id = uuid::Uuid::new_v4().simple().to_string();
                        self.hotword_capture_id = Some(id.clone());
                        self.hotword_started = Some(now);
                        self.hotword_last_poll = now;
                        view.query(
                            "settings_debug_hotwords",
                            "debug_asr_hotwords",
                            json!({ "action": "start", "captureId": id }),
                        );
                        view.actions.invalidate.push("settings_debug_hotwords");
                    }
                }
            },
        );

        if active {
            let data = view.data("settings_debug_hotwords");
            let rows = data.as_array();
            match rows {
                Some(entries) if !entries.is_empty() => {
                    for entry in entries {
                        let id = entry["id"].as_str().unwrap_or_default();
                        let provider = entry["provider"].as_str().unwrap_or_default();
                        let candidates = entry["candidates"].as_u64().unwrap_or(0);
                        let header = format!(
                            "{provider} · {}",
                            view.t("settings.debug.hotwordCandidates")
                                .replace("{{n}}", &candidates.to_string())
                        );
                        egui::CollapsingHeader::new(header)
                            .id_salt(("hotword-row", id))
                            .show(ui, |ui| {
                                let fields = entry["fields"].as_array();
                                match fields {
                                    Some(list) if !list.is_empty() => {
                                        for field in list {
                                            let name = field["name"].as_str().unwrap_or_default();
                                            let count = field["count"].as_u64().unwrap_or(0);
                                            let words: Vec<&str> = field["words"]
                                                .as_array()
                                                .into_iter()
                                                .flatten()
                                                .filter_map(Value::as_str)
                                                .collect();
                                            let mut joined = words.join(" · ");
                                            if count > words.len() as u64 {
                                                joined.push_str(" …");
                                            }
                                            ui.monospace(format!("{name} · {count}"));
                                            ui.small(joined);
                                        }
                                    }
                                    _ => {
                                        ui.small(view.t("settings.debug.hotwordNone"));
                                    }
                                }
                            });
                    }
                }
                _ => {
                    ui.small(view.t("settings.debug.hotwordWait"));
                }
            }
        }
    }
}
