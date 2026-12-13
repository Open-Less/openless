use super::*;
use openless_capsule::{
    pill::DefaultCapsule, renderer::CapsuleAction, CapsuleLabels, CapsulePopupState,
};

pub(super) struct Card {
    panel: Panel,
    data: Value,
    positioned: Option<egui::Vec2>,
    created: Instant,
    copied: Option<Instant>,
    copy_failed: bool,
    capsule: DefaultCapsule,
    jobs: Value,
    transcript: String,
    transcript_enabled: bool,
    font_size: f32,
    visible: Option<bool>,
    dismissed: bool,
    hovered: bool,
    retry_at: Instant,
}

impl Card {
    pub(super) fn new(panel: Panel, data: Value) -> Self {
        let transcript = data["transcript"].as_str().unwrap_or_default().to_owned();
        let jobs = data["processing"].clone();
        let transcript_enabled = data["capsuleTranscriptEnabled"] != false;
        let font_size = data["capsuleTranscriptFontSize"].as_f64().unwrap_or(15.0) as f32;
        Self {
            panel,
            data,
            positioned: None,
            created: Instant::now(),
            copied: None,
            copy_failed: false,
            capsule: DefaultCapsule::default(),
            jobs,
            transcript,
            transcript_enabled,
            font_size,
            visible: None,
            dismissed: false,
            hovered: false,
            retry_at: Instant::now(),
        }
    }

    pub(super) fn event(&mut self, connection: &mut Connection, name: &str, payload: Value) {
        if name == "refresh" {
            connection.refresh = true;
            return;
        }
        match self.panel {
            Panel::Capsule => match name {
                "dictation:jobs" => self.jobs = payload,
                "prefs:changed" => {
                    self.transcript_enabled = payload["capsuleTranscriptEnabled"] != false;
                    self.font_size = payload["capsuleTranscriptFontSize"]
                        .as_f64()
                        .unwrap_or(15.0) as f32;
                }
                "backend:event" | "dictation:transcript" => {
                    if payload["sessionId"].is_null()
                        || payload["sessionId"] == self.data["sessionId"]
                    {
                        connection.refresh = true;
                    }
                }
                "capsule:state" => {
                    if let (Some(previous), Some(next)) =
                        (self.data["sequence"].as_u64(), payload["sequence"].as_u64())
                    {
                        if next < previous && self.data["sessionId"] == payload["sessionId"] {
                            return;
                        }
                    }
                    if self.data["sessionId"] != payload["sessionId"]
                        || payload["transcript"].is_string()
                    {
                        connection
                            .pending
                            .retain(|_, (name, _)| *name != "get_capsule_snapshot");
                        self.transcript.clear();
                        connection.refresh = !payload["transcript"].is_string();
                    }
                    self.update_capsule(payload);
                }
                _ => {}
            },
            Panel::InsertFallback
                if name == "insert:fallback" || payload["presentationId"].is_number() =>
            {
                if payload.is_null() {
                    self.dismissed = true;
                } else if payload["presentationId"].as_u64() < self.data["presentationId"].as_u64()
                {
                    return;
                } else if payload["presentationId"] != self.data["presentationId"] {
                    connection.pending.clear();
                    connection.error = None;
                    *self = Self::new(self.panel, payload);
                } else {
                    self.data = payload;
                }
            }
            Panel::Vocabulary if name == "vocab:suggested" || payload.is_array() => {
                self.dismissed = false;
                self.data = payload;
            }
            _ => {}
        }
    }

    fn update_capsule(&mut self, payload: Value) {
        if let Some(text) = payload["transcript"].as_str() {
            self.transcript = text.to_owned();
        }
        if matches!(
            payload["state"].as_str(),
            Some("idle" | "cancelled" | "error" | "done")
        ) {
            self.transcript.clear();
        }
        if payload["processing"].is_array() {
            self.jobs = payload["processing"].clone();
        }
        self.data = payload;
    }

    pub(super) fn failed(&mut self, command: &str, args: &Value, connection: &mut Connection) {
        self.retry_at = Instant::now() + Duration::from_secs(1);
        match command {
            "copy_insert_fallback" => {
                self.copied = None;
                self.copy_failed = true;
            }
            "accept_pending_correction"
                if connection.error.as_deref() == Some("learningSourceExpired") =>
            {
                connection.error = None;
                connection.send("reject_pending_correction", args.clone());
            }
            "dismiss_insert_fallback_card" | "dismiss_vocab_suggestions" => {
                self.dismissed = false;
                self.created = Instant::now();
            }
            "set_capsule_transcript_visible" => self.visible = None,
            "get_capsule_snapshot" => connection.refresh = true,
            _ => {}
        }
    }

    pub(super) fn reply(&mut self, command: &str, args: Value, data: Value) {
        match command {
            "get_capsule_snapshot" if data.is_object() => {
                if self.data["sessionId"].is_null() || self.data["sessionId"] == data["sessionId"] {
                    if let Some(text) = data["transcript"].as_str().filter(|_| {
                        !matches!(
                            self.data["state"].as_str(),
                            Some("idle" | "cancelled" | "error" | "done")
                        )
                    }) {
                        self.transcript = text.to_owned();
                    }
                    if self.data["sessionId"].is_null()
                        || (data["sequence"].is_number()
                            && self.data["sequence"].is_number()
                            && data["sequence"].as_u64() > self.data["sequence"].as_u64())
                    {
                        self.update_capsule(data);
                    }
                }
            }
            "copy_insert_fallback" => {
                self.copied = Some(Instant::now());
                self.copy_failed = false;
            }
            "accept_pending_correction" | "reject_pending_correction" => {
                if let Some(rows) = self.data.as_array_mut() {
                    rows.retain(|row| row["id"] != args["id"]);
                }
            }
            _ => {}
        }
    }

    pub(super) fn show(
        &mut self,
        ui: &mut Ui,
        labels: &Labels,
        connection: &mut Connection,
        dismiss: bool,
    ) {
        if self.dismissed {
            return;
        }
        if self.retry_at > Instant::now() {
            ui.ctx()
                .request_repaint_after(self.retry_at.saturating_duration_since(Instant::now()));
        }
        let width = ui.available_width();
        let mut target = size(self.panel, &self.data);
        if self.panel == Panel::InsertFallback {
            let text = self.data["text"].as_str().unwrap_or_default();
            let body = ui.painter().layout(
                text.to_owned(),
                egui::FontId::proportional(14.0),
                ui.visuals().text_color(),
                (width - 10.0).max(1.0),
            );
            target.y = (body.size().y + 85.0).clamp(108.0, 252.0);
        }
        if connection.error.is_some() && self.panel != Panel::Capsule {
            target.y += 32.0;
        }
        if self.positioned != Some(target) {
            if let Some(monitor) = ui.input(|input| input.viewport().monitor_size) {
                let left = if self.panel == Panel::Capsule {
                    (monitor.x - target.x) * 0.5
                } else {
                    monitor.x - target.x - 24.0
                };
                let bottom = if cfg!(target_os = "macos") {
                    72.0
                } else {
                    48.0
                };
                ui.ctx()
                    .send_viewport_cmd(ViewportCommand::InnerSize(target));
                ui.ctx()
                    .send_viewport_cmd(ViewportCommand::OuterPosition(egui::pos2(
                        left.max(0.0),
                        (monitor.y - target.y - bottom).max(0.0),
                    )));
                self.positioned = Some(target);
            }
        }
        match self.panel {
            Panel::Vocabulary => self.suggestions(ui, labels, connection, dismiss),
            Panel::InsertFallback => self.fallback(ui, labels, connection, dismiss),
            Panel::Capsule => self.capsule(ui, labels, connection, dismiss),
            _ => {}
        }
    }

    fn fallback(
        &mut self,
        ui: &mut Ui,
        labels: &Labels,
        connection: &mut Connection,
        dismiss: bool,
    ) {
        let args = json!({"presentationId":self.data["presentationId"]});
        let hovered = ui.input(|i| i.pointer.hover_pos().is_some());
        if self.hovered && !hovered {
            self.created = Instant::now();
        }
        self.hovered = hovered;
        let remaining = Duration::from_secs(20).saturating_sub(self.created.elapsed());
        if dismiss || (!hovered && remaining.is_zero() && !connection.busy("copy_insert_fallback"))
        {
            self.dismissed = connection.send("dismiss_insert_fallback_card", args);
            return;
        }
        if !hovered && !remaining.is_zero() {
            ui.ctx().request_repaint_after(remaining);
        }
        egui::ScrollArea::vertical()
            .max_height((ui.available_height() - 40.0).max(16.0))
            .auto_shrink([false, false])
            .show(ui, |ui| {
                ui.add(
                    egui::Label::new(self.data["text"].as_str().unwrap_or_default())
                        .wrap()
                        .selectable(true),
                );
            });
        ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
            if design::icon_button(ui, "x", labels.t("insertFallbackCard.dismiss"), 28.0, true)
                .clicked()
            {
                self.dismissed = connection.send("dismiss_insert_fallback_card", args.clone());
            }
            let copied = self
                .copied
                .is_some_and(|started| started.elapsed() < Duration::from_millis(1600));
            let label = if copied {
                ui.ctx().request_repaint_after(
                    Duration::from_millis(1600).saturating_sub(self.copied.unwrap().elapsed()),
                );
                "insertFallbackCard.copied"
            } else if self.copy_failed {
                "insertFallbackCard.copyFailed"
            } else {
                "insertFallbackCard.copy"
            };
            if ui
                .add_enabled(
                    !connection.busy("copy_insert_fallback"),
                    egui::Button::new(labels.t(label)),
                )
                .clicked()
            {
                connection.error = None;
                connection.send("copy_insert_fallback", args);
            }
        });
    }

    fn suggestions(
        &mut self,
        ui: &mut Ui,
        labels: &Labels,
        connection: &mut Connection,
        dismiss: bool,
    ) {
        let rows = self.data.as_array().map(Vec::as_slice).unwrap_or_default();
        if dismiss || rows.is_empty() {
            if self.retry_at <= Instant::now() {
                self.dismissed = connection.send(
                    "dismiss_vocab_suggestions",
                    json!({"ids":rows.iter().map(|row| &row["id"]).collect::<Vec<_>>()}),
                );
            }
            return;
        }
        let observed = rows.iter().all(|entry| !entry["observationId"].is_null());
        ui.strong(labels.t(if observed {
            "historyLearning.observed"
        } else {
            "vocabCard.title"
        }));
        let now = std::time::SystemTime::now()
            .duration_since(std::time::UNIX_EPOCH)
            .unwrap_or_default()
            .as_millis() as u64;
        egui::ScrollArea::vertical().show(ui, |ui| {
            for row in rows {
                if let Some(expiry) = row["expiresAtMs"].as_u64() {
                    if now >= expiry {
                        if self.retry_at <= Instant::now() && connection.pending.is_empty() {
                            connection.send("reject_pending_correction", json!({"id":row["id"]}));
                        }
                        continue;
                    }
                    ui.ctx()
                        .request_repaint_after(Duration::from_millis(expiry - now));
                }
                let text = format!(
                    "{} → {}",
                    row["pattern"].as_str().unwrap_or_default(),
                    row["replacement"].as_str().unwrap_or_default()
                );
                ui.horizontal(|ui| {
                    let (rect, label) = ui.allocate_exact_size(
                        vec2((ui.available_width() - 76.0).max(40.0), 28.0),
                        Sense::hover(),
                    );
                    design::line(
                        ui,
                        rect,
                        &text,
                        egui::FontId::monospace(13.0),
                        ui.visuals().text_color(),
                    );
                    label.on_hover_text(text);
                    let enabled = connection.pending.is_empty();
                    for (icon, key, command) in [
                        ("check", "vocabCard.accept", "accept_pending_correction"),
                        ("x", "vocabCard.reject", "reject_pending_correction"),
                    ] {
                        if design::icon_button(ui, icon, labels.t(key), 28.0, enabled).clicked() {
                            connection.send(command, json!({"id":row["id"]}));
                        }
                    }
                });
            }
        });
    }

    fn capsule(
        &mut self,
        ui: &mut Ui,
        labels: &Labels,
        connection: &mut Connection,
        dismiss: bool,
    ) {
        if connection.refresh
            && self.retry_at <= Instant::now()
            && !connection.busy("get_capsule_snapshot")
        {
            connection.refresh = !connection.send("get_capsule_snapshot", Value::Null);
        }
        let data = &self.data;
        let session_id = data["sessionId"].as_str().unwrap_or_default();
        let phase = data["state"].as_str().unwrap_or("idle");
        let active = matches!(
            phase,
            "recording" | "transcribing" | "polishing" | "inserting"
        );
        let visible = active && self.transcript_enabled && !self.transcript.trim().is_empty();
        if self.visible != Some(visible)
            && self.retry_at <= Instant::now()
            && connection.send("set_capsule_transcript_visible", json!({"visible":visible}))
        {
            self.visible = Some(visible);
        }
        if phase == "idle" {
            return;
        }
        let jobs = rows(&self.jobs)
            .iter()
            .filter(|job| job["sessionId"].is_string() && job["sessionId"] != session_id);
        let background = jobs.clone().next();
        let warming = phase == "recording" && data["warming"] == true;
        let state = CapsulePopupState {
            phase: phase.into(),
            text: data["message"].as_str().unwrap_or_default().into(),
            audio_level: data["level"]
                .as_f64()
                .filter(|_| !warming)
                .map(|level| level as f32),
            translation_active: data["translation"] == true,
            translation_target: data["translationTarget"].as_str().map(str::to_owned),
            style: data["capsuleStyle"].as_str().unwrap_or("classic").into(),
            warming,
            operating: data["operating"] == true,
            inserted_chars: data["insertedChars"].as_u64().map(|n| n as u32),
            skip_auto_style: data["skipAutoStyle"] == true,
            style_pack_id: data["stylePackId"].as_str().map(str::to_owned),
            style_pack_name: data["stylePackName"].as_str().map(str::to_owned),
            qa: data["qa"] == true,
            selection_polish: data["selectionPolish"] == true,
            reference_count: data["referenceCount"].as_u64().unwrap_or(0) as u32,
            reference_notice: data["referenceNotice"].as_str().map(str::to_owned),
            reference_notice_id: data["referenceNoticeId"].as_str().map(str::to_owned),
            reference_notice_expires_at_ms: data["referenceNoticeExpiresAtMs"].as_u64(),
        };
        let frame = openless_capsule::Frame {
            session_id: session_id.into(),
            sequence: data["sequence"].as_u64().unwrap_or(0),
            state,
            transcript: self.transcript.clone(),
            show_transcript: visible,
            transcript_font_size: self.font_size.clamp(11.0, 24.0),
            processing_count: jobs.count(),
            processing_translation: background.is_some_and(|job| job["translationActive"] == true),
            processing_session_id: background
                .and_then(|job| job["sessionId"].as_str())
                .map(str::to_owned),
            labels: CapsuleLabels::for_locale(labels.locale),
            theme: Default::default(),
            leaving: data["leaving"] == true,
            bounds: None,
            interactive: active && !session_id.is_empty() && data["interactive"] != false,
        };
        let action = if frame.state.style == "siri" {
            if visible {
                let bounds = egui::Rect::from_min_size(egui::pos2(12.0, 4.0), vec2(436.0, 40.0));
                ui.painter()
                    .rect_filled(bounds, 12, egui::Color32::from_black_alpha(205));
                design::line(
                    ui,
                    bounds.shrink(8.0),
                    &frame.transcript,
                    egui::FontId::proportional(frame.transcript_font_size),
                    egui::Color32::WHITE,
                );
            }
            openless_capsule::renderer::dictation_capsule(ui, &frame.state, &frame.labels)
        } else {
            self.capsule.show(
                ui,
                &frame,
                ui.visuals().dark_mode,
                ui.style().animation_time == 0.0,
            )
        };
        if !frame.interactive || frame.leaving {
            return;
        }
        let (command, target) = match action {
            CapsuleAction::Cancel => ("cancel_dictation", session_id),
            CapsuleAction::CancelProcessing => {
                let Some(id) = frame.processing_session_id.as_deref() else {
                    return;
                };
                ("cancel_dictation", id)
            }
            CapsuleAction::Confirm if phase == "recording" => ("stop_dictation", session_id),
            CapsuleAction::None if dismiss => ("cancel_dictation", session_id),
            _ => return,
        };
        connection.send(command, json!({"sessionId":target}));
    }
}
