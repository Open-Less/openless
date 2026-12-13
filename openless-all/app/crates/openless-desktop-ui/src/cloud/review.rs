use super::*;

impl Cloud {
    pub(super) fn show_restore_review(
        &mut self,
        ui: &mut Ui,
        view: &mut crate::View<'_>,
        preview: &Value,
        status: &Value,
    ) {
        let preview_id = preview
            .get("previewId")
            .and_then(Value::as_str)
            .unwrap_or_default();
        if !preview_matches(preview, status)
            || self.restore_preview_id.as_deref() != Some(preview_id)
            || self.bound.as_ref() != Some(&snapshot(status))
        {
            self.reset_flow();
            self.notice = Some("cloudSyncE2ee.errors.changed");
            ui.ctx().request_repaint();
            return;
        }
        let conflicts = preview["conflicts"]
            .as_array()
            .map(Vec::as_slice)
            .unwrap_or_default();
        let mut ids = std::collections::BTreeSet::new();
        let valid_ids = conflicts.iter().all(|item| {
            item["id"]
                .as_str()
                .is_some_and(|id| !id.trim().is_empty() && ids.insert(id))
        });
        if !valid_ids {
            self.reset_flow();
            self.notice = Some("cloudSyncE2ee.errors.invalidData");
            ui.ctx().request_repaint();
            return;
        }
        crate::ui::panel(ui).show(ui, |ui| {
            self.review_body(ui, view, status, preview, conflicts, preview_id)
        });
    }

    fn review_body(
        &mut self,
        ui: &mut Ui,
        view: &mut View<'_>,
        status: &Value,
        preview: &Value,
        conflicts: &[Value],
        preview_id: &str,
    ) {
        ui.set_width(ui.available_width());
        ui.strong(view.t("cloudSyncE2ee.restoreTitle"));
        ui.label(view.t("cloudSyncE2ee.restoreDescription"));
        let counts = preview.get("counts").and_then(Value::as_object);
        if let Some(counts) = counts {
            for (kind, count) in counts {
                if count.as_u64().unwrap_or_default() == 0 {
                    continue;
                }
                let key = category_key(kind);
                ui.label(format!("{}: {}", view.t(key), count.as_u64().unwrap_or(0)));
            }
        }
        for (label, platform, time) in [
            (
                "cloudSyncE2ee.conflictLocal",
                "localDeviceOs",
                "localUpdatedAt",
            ),
            (
                "cloudSyncE2ee.conflictCloud",
                "remoteDeviceOs",
                "remoteUpdatedAt",
            ),
        ] {
            let meta = [platform, time]
                .into_iter()
                .filter_map(|key| preview[key].as_str())
                .filter(|value| !value.is_empty())
                .collect::<Vec<_>>()
                .join(" · ");
            if !meta.is_empty() {
                ui.weak(format!("{} · {meta}", view.t(label)));
            }
        }
        ui.label(view.t("cloudSyncE2ee.restoreMode"));
        for (value, key) in [
            ("merge", "merge"),
            ("replace", "replace"),
            ("keep_local", "keepLocal"),
        ] {
            if ui
                .radio_value(
                    &mut self.restore_mode,
                    value.to_owned(),
                    view.t(cloud_restore_mode_key(key)),
                )
                .changed()
            {
                self.restore_read = false;
            }
            if self.restore_mode == value {
                ui.weak(view.t(cloud_restore_mode_hint_key(key)));
            }
        }
        let cross_platform = preview
            .get("localDeviceOs")
            .and_then(Value::as_str)
            .zip(preview.get("remoteDeviceOs").and_then(Value::as_str))
            .is_some_and(|(local, remote)| local != remote);
        if cross_platform {
            ui.label(view.t("cloudSyncE2ee.platformKeysPreserved"));
        } else {
            let device_count = preview
                .get("deviceSettingsToReview")
                .and_then(Value::as_array)
                .map_or(0, Vec::len);
            if device_count > 0 {
                ui.label(
                    view.t("cloudSyncE2ee.deviceReview")
                        .replace("{{count}}", &device_count.to_string()),
                );
            }
        }
        if self.restore_mode == "merge" && !conflicts.is_empty() {
            const PAGE_SIZE: usize = 20;
            let pages = conflicts.len().div_ceil(PAGE_SIZE);
            self.review_page = self.review_page.min(pages - 1);
            let selected = self
                .restore_choices
                .iter()
                .filter(|(_, side)| matches!(side.as_str(), "cloud" | "local"))
                .count();
            ui.label(
                view.t("cloudSyncE2ee.conflictProgress")
                    .replace("{{selected}}", &selected.to_string())
                    .replace("{{total}}", &conflicts.len().to_string()),
            );
            for (index, conflict) in conflicts
                .iter()
                .enumerate()
                .skip(self.review_page * PAGE_SIZE)
                .take(PAGE_SIZE)
            {
                let id = conflict
                    .get("id")
                    .and_then(Value::as_str)
                    .unwrap_or_default();
                if id.is_empty() {
                    continue;
                }
                let kind = conflict
                    .get("kind")
                    .and_then(Value::as_str)
                    .unwrap_or("other");
                let reason = conflict
                    .get("reason")
                    .and_then(Value::as_str)
                    .unwrap_or("other");
                ui.separator();
                ui.strong(
                    view.t("cloudSyncE2ee.conflictItem")
                        .replace("{{index}}", &(index + 1).to_string())
                        .replace("{{category}}", view.t(category_key(kind))),
                );
                ui.label(view.t(conflict_reason_key(reason)));
                if let Some(label) = conflict.get("localLabel").and_then(Value::as_str) {
                    ui.label(format!(
                        "{}: {label}",
                        view.t("cloudSyncE2ee.conflictLocal")
                    ));
                }
                if let Some(label) = conflict.get("cloudLabel").and_then(Value::as_str) {
                    ui.label(format!(
                        "{}: {label}",
                        view.t("cloudSyncE2ee.conflictCloud")
                    ));
                }
                let choice = self.restore_choices.entry(id.to_owned()).or_default();
                ui.horizontal_wrapped(|ui| {
                    if ui
                        .radio_value(
                            choice,
                            "local".to_owned(),
                            view.t("cloudSyncE2ee.conflictLocal"),
                        )
                        .changed()
                    {
                        self.restore_read = false;
                    }
                    if ui
                        .radio_value(
                            choice,
                            "cloud".to_owned(),
                            view.t("cloudSyncE2ee.conflictCloud"),
                        )
                        .changed()
                    {
                        self.restore_read = false;
                    }
                });
            }
            if pages > 1 {
                ui.horizontal_wrapped(|ui| {
                    if ui
                        .add_enabled(
                            self.review_page > 0,
                            egui::Button::new(view.t("cloudSyncE2ee.previous")),
                        )
                        .clicked()
                    {
                        self.review_page -= 1;
                    }
                    ui.label(format!("{} / {pages}", self.review_page + 1));
                    if ui
                        .add_enabled(
                            self.review_page + 1 < pages,
                            egui::Button::new(view.t("cloudSyncE2ee.next")),
                        )
                        .clicked()
                    {
                        self.review_page += 1;
                    }
                });
            }
        }
        let mut choices = Vec::new();
        if self.restore_mode == "merge" {
            for item in conflicts {
                let id = item["id"].as_str().unwrap_or_default();
                if let Some(side) = self
                    .restore_choices
                    .get(id)
                    .filter(|side| matches!(side.as_str(), "cloud" | "local"))
                {
                    choices.push(json!({"id":id,"side":side}));
                }
            }
        }
        let complete = match self.restore_mode.as_str() {
            "merge" => choices.len() == conflicts.len(),
            "replace" | "keep_local" => true,
            _ => false,
        };
        if !complete {
            self.restore_read = false;
        }
        if status["enabled"] == false {
            ui.strong(view.t("cloudSyncE2ee.enable"));
            ui.label(view.t("cloudSyncE2ee.consentDescription"));
            if ui
                .checkbox(
                    &mut self.protocol_read,
                    view.t("cloudSyncE2ee.consentCheck"),
                )
                .changed()
            {
                self.restore_read = false;
            }
        }
        let complete = complete && (status["enabled"] == true || self.protocol_read);
        ui.add_enabled_ui(complete, |ui| {
            ui.checkbox(&mut self.restore_read, view.t("cloudSyncE2ee.restoreCheck"));
        });
        if !self.restore_read {
            self.confirm_restore = false;
        }
        if self.confirm_restore {
            let mode = match self.restore_mode.as_str() {
                "replace" => "replace",
                "keep_local" => "keepLocal",
                _ => "merge",
            };
            ui.strong(view.t(cloud_restore_mode_key(mode)));
            ui.label(view.t(cloud_restore_mode_hint_key(mode)));
            ui.monospace(format!(
                "{} · {}",
                status["account"]["githubId"].as_str().unwrap_or_default(),
                status["remoteRevision"].as_str().unwrap_or_default()
            ));
            if ui
                .button(view.t("cloudSyncE2ee.confirmAndContinue"))
                .clicked()
            {
                let args = json!({
                    "previewId":preview_id,
                    "mode":self.restore_mode,
                    "conflictChoices":choices,
                    "observedRevision":status["remoteRevision"],
                    "localGeneration":status["localGeneration"],
                    "consentVersion":CONSENT_VERSION
                });
                self.submit(view, status, APPLY, args);
                self.confirm_restore = false;
                self.restore_read = false;
            }
        } else if ui
            .add_enabled(
                complete && self.restore_read,
                egui::Button::new(view.t("cloudSyncE2ee.applyRestore")),
            )
            .clicked()
        {
            self.confirm_restore = true;
        }
        if ui.button(view.t("common.cancel")).clicked() {
            self.reset_flow();
        }
    }
}
