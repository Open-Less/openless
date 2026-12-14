use super::*;

impl Cloud {
    pub(super) fn show_sync(&mut self, ui: &mut Ui, view: &mut View<'_>) {
        view.read(STATUS);
        view.read("get_settings_snapshot");
        let status = view.data(STATUS);
        let now = ui.ctx().time();
        if self.has_sensitive() {
            if now - self.secret_edited_at > 60.0 {
                self.wipe_passwords();
            }
            ui.ctx().request_repaint_after_secs(1.0);
        }
        if !view.settled("get_settings_snapshot") || !view.settled(STATUS) {
            ui.spinner();
            return;
        }
        self.reconcile(view, status);
        if !valid_status(status) || !server_matches(view, status) {
            ui.weak(view.t("cloudSyncE2ee.errors.changed"));
            if ui.button(view.t("common.retry")).clicked() {
                view.actions
                    .invalidate
                    .extend([STATUS, "get_settings_snapshot"]);
                ui.ctx().request_repaint();
            }
            return;
        }
        let custom = view.prefs()["syncCustomServerOrigin"]
            .as_str()
            .is_some_and(|s| !s.trim().is_empty());
        if !custom {
            view.read("marketplace_auth_status");
        }
        let signed_in =
            status["authState"] == "signed_in" && status["syncState"] != "sign_in_required";
        let identity_available = signed_in
            || (!custom
                && view.settled("marketplace_auth_status")
                && view.data("marketplace_auth_status")["signedIn"] == true
                && status["authState"] != "expired"
                && status["syncState"] != "sign_in_required");
        let working = (!custom && view.loading("marketplace_auth_status"))
            || busy(view)
            || status["syncState"] == "syncing"
            || !status["taskId"].is_null();
        let consent = status["consentVersion"] == CONSENT_VERSION;
        let enabled = status["enabled"] == true;
        let card = |ui: &Ui| {
            egui::Frame::new()
                .fill(ui.visuals().window_fill())
                .stroke(egui::Stroke::new(0.6, ui.visuals().window_stroke.color))
                .corner_radius(18)
                .inner_margin(egui::Margin::symmetric(16, 14))
        };

        ui.add_space(16.0);
        // Header row: cloud icon tile + title + description (matching web-cloudServices.png)
        ui.horizontal(|ui| {
            ui.spacing_mut().item_spacing.x = 12.0;
            crate::ui::icon_tile(ui, "cloud", false);
            ui.vertical(|ui| {
                ui.spacing_mut().item_spacing.y = 3.0;
                ui.label(
                    egui::RichText::new(view.t("cloudSyncE2ee.title"))
                        .font(crate::ui::semibold(15.5)),
                );
                ui.label(
                    egui::RichText::new(view.t("cloudSyncE2ee.description"))
                        .size(12.5)
                        .weak(),
                );
            });
        });

        ui.add_space(14.0);
        // "启用加密同步" toggle row
        let can_toggle = !working && identity_available && stable(status);
        let mut switch_on = enabled;
        ui.horizontal(|ui| {
            ui.label(
                egui::RichText::new(view.t("cloudSyncE2ee.enable"))
                    .font(crate::ui::semibold(13.5)),
            );
            ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                let toggled = ui
                    .add_enabled_ui(can_toggle, |ui| {
                        crate::ui::inline_switch(
                            ui,
                            view.t("cloudSyncE2ee.enable"),
                            &mut switch_on,
                            false,
                        )
                    })
                    .inner;
                if toggled {
                    if switch_on {
                        self.begin(view, status, Intent::Enable);
                    } else {
                        self.setup_step = Some("disable".into());
                    }
                }
            });
        });

        ui.add_space(12.0);
        // Signed-out prompt card (1:1 with web-cloudServices.png)
        if !identity_available && !working {
            card(ui).show(ui, |ui| {
                ui.set_width(ui.available_width());
                ui.horizontal(|ui| {
                    ui.spacing_mut().item_spacing.x = 12.0;
                    crate::ui::icon_tile(ui, "shield", false);
                    ui.label(
                        egui::RichText::new(
                            view.t("emptyStates.noAccess.cloudSyncSignedOutTitle"),
                        )
                        .font(crate::ui::medium(13.5)),
                    );
                    ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                        if custom {
                            if stable(status)
                                && ui
                                    .add(
                                        egui::Button::new(
                                            egui::RichText::new(
                                                view.t("cloudSyncE2ee.customServerToken"),
                                            )
                                            .font(crate::ui::medium(13.0)),
                                        )
                                        .frame(false),
                                    )
                                    .clicked()
                            {
                                view.run(
                                    "cloud_sync_e2ee_sign_in_with_token",
                                    checked(status, json!({})),
                                    INVALIDATE_STATUS,
                                );
                            }
                        } else if !view.loading("marketplace_auth_status")
                            && ui
                                .add(
                                    egui::Button::new(
                                        egui::RichText::new(
                                            view.t("emptyStates.noAccess.cloudSyncSignIn"),
                                        )
                                        .font(crate::ui::medium(13.0))
                                        .color(crate::ui::secondary(ui)),
                                    )
                                    .frame(false),
                                )
                                .clicked()
                        {
                            view.actions.sign_in = true;
                        }
                    });
                });
            });
            ui.add_space(12.0);
        }

        // Step & status summary card (1:1 with web-cloudServices.png)
        let (step_title, step_detail) = if enabled && status["keyState"] == "unlocked" && consent {
            ("cloudSyncE2ee.stepDoneTitle", "cloudSyncE2ee.stepDoneDetail")
        } else if enabled && status["keyState"] == "locked" {
            if status["hasCloudSnapshot"] == true {
                (
                    "cloudSyncE2ee.stepUnlockTitle",
                    "cloudSyncE2ee.stepUnlockDetail",
                )
            } else {
                (
                    "cloudSyncE2ee.stepPasswordTitle",
                    "cloudSyncE2ee.stepPasswordDetail",
                )
            }
        } else if !enabled && status["hasCloudSnapshot"] == true {
            (
                "cloudSyncE2ee.stepClosedTitle",
                "cloudSyncE2ee.stepClosedDetail",
            )
        } else {
            (
                "cloudSyncE2ee.stepEnableTitle",
                "cloudSyncE2ee.stepEnableDetail",
            )
        };
        card(ui).show(ui, |ui| {
            ui.set_width(ui.available_width());
            ui.spacing_mut().item_spacing.y = 6.0;
            ui.horizontal(|ui| {
                ui.label(egui::RichText::new(view.t(step_title)).font(crate::ui::semibold(13.5)));
                if signed_in {
                    ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                        crate::ui::pill_badge(
                            ui,
                            view.t(sync_state_key(
                                status["syncState"].as_str().unwrap_or_default(),
                            )),
                            if status["syncState"] == "ready" {
                                crate::ui::BadgeTone::Success
                            } else if matches!(
                                status["syncState"].as_str(),
                                Some("failed" | "conflict" | "recovery_required")
                            ) {
                                crate::ui::BadgeTone::Danger
                            } else {
                                crate::ui::BadgeTone::Neutral
                            },
                        );
                    });
                }
            });
            ui.label(egui::RichText::new(view.t(step_detail)).size(12.5).weak());
            if let Some(login) = status["account"]["login"].as_str().or_else(|| {
                view.prefs()["marketplaceDevLogin"]
                    .as_str()
                    .filter(|login| identity_available && !custom && !login.is_empty())
            }) {
                ui.label(
                    egui::RichText::new(format!("{} · @{login}", view.t("cloudSyncE2ee.account")))
                        .size(12.5),
                );
            }
            ui.add_space(2.0);
            ui.label(
                egui::RichText::new(view.t(if status["keyState"] == "unlocked" {
                    "cloudSyncE2ee.keyUnlocked"
                } else {
                    "cloudSyncE2ee.keyLocked"
                }))
                .size(13.0),
            );
            ui.label(
                egui::RichText::new(view.t(match status["hasCloudSnapshot"].as_bool() {
                    Some(true) => "cloudSyncE2ee.hasSnapshot",
                    Some(false) => "cloudSyncE2ee.noSnapshot",
                    None => "cloudSyncE2ee.snapshotUnknown",
                }))
                .size(12.5)
                .weak(),
            );
            if let Some(time) = status["lastSuccessfulSyncAt"].as_str() {
                ui.label(
                    egui::RichText::new(
                        view.t("cloudSyncE2ee.lastSync").replace("{{time}}", time),
                    )
                    .size(12.0)
                    .weak(),
                );
            }
            if let Some(code) = status["lastError"]["code"].as_str() {
                ui.colored_label(ui.visuals().error_fg_color, view.t(sync_error_key(code)));
            }
            if let Some(key) = self.notice {
                ui.strong(view.t(key));
            }
        });

        if working {
            ui.add_space(10.0);
            ui.horizontal_wrapped(|ui| {
                ui.spinner();
                ui.label(view.t("cloudSyncE2ee.working"));
                if let Some(task) = status["taskId"].as_str().filter(|s| !s.is_empty()) {
                    if !view.busy("cloud_sync_e2ee_cancel")
                        && ui.button(view.t("cloudSyncE2ee.cancelSync")).clicked()
                    {
                        self.reset_flow();
                        view.run(
                            "cloud_sync_e2ee_cancel",
                            checked(status, json!({"taskId":task})),
                            INVALIDATE_STATUS,
                        );
                    }
                }
            });
            return;
        }
        if self.restore_preview_id.is_some() {
            ui.add_space(10.0);
            let preview = view.data(PREVIEW);
            self.show_restore_review(ui, view, preview, status);
            return;
        }
        if let Some(step) = self.setup_step.clone() {
            ui.add_space(10.0);
            self.show_step(ui, view, status, &step, now, identity_available);
            return;
        }
        if enabled && !consent {
            ui.add_space(8.0);
            ui.strong(entry::updated_notice(view.locale));
        }
        if identity_available {
            ui.add_space(10.0);
            ui.horizontal_wrapped(|ui| {
                if ui.button(view.t("cloudSyncE2ee.refresh")).clicked() {
                    view.actions.invalidate.extend(INVALIDATE_STATUS);
                    ui.ctx().request_repaint();
                }
                if signed_in && ui.button(view.t("cloudSyncE2ee.signOut")).clicked() {
                    self.setup_step = Some("sign_out".into());
                }
                if signed_in
                    && !consent
                    && status["consentVersion"].is_string()
                    && stable(status)
                    && ui.button(view.t("cloudSyncE2ee.refreshBackup")).clicked()
                {
                    view.run(
                        REFRESH_BACKUP,
                        checked(status, json!({})),
                        INVALIDATE_STATUS,
                    );
                }
            });
        }
        if identity_available && stable(status) {
            ui.horizontal_wrapped(|ui| {
                if (!enabled || !consent)
                    && ui
                        .button(view.t(if enabled {
                            "cloudSyncE2ee.protocolTitle"
                        } else {
                            "cloudSyncE2ee.enable"
                        }))
                        .clicked()
                {
                    self.begin(view, status, Intent::Enable);
                }
                if status["hasCloudSnapshot"] == true {
                    if status["keyState"] == "locked"
                        && ui.button(view.t("cloudSyncE2ee.unlock")).clicked()
                    {
                        self.begin(view, status, Intent::Unlock);
                    }
                    if ui.button(view.t("cloudSyncE2ee.restore")).clicked() {
                        self.begin(view, status, Intent::Restore);
                    }
                }
            });
        }
        ui.horizontal_wrapped(|ui| {
            if signed_in
                && consent
                && status["keyState"] == "unlocked"
                && status["recoveryRequired"] == false
            {
                let pending = !status["pendingOperationId"].is_null()
                    || status["syncState"] == "outcome_unknown";
                let action = if pending {
                    "cloudSyncE2ee.checkPending"
                } else {
                    "cloudSyncE2ee.syncNow"
                };
                if (enabled || pending) && ui.button(view.t(action)).clicked() {
                    view.run(
                        "cloud_sync_e2ee_sync_now",
                        checked(status, json!({})),
                        INVALIDATE_STATUS,
                    );
                }
                if ui.button(view.t("cloudSyncE2ee.lock")).clicked() {
                    view.run(
                        "cloud_sync_e2ee_lock",
                        checked(status, json!({})),
                        INVALIDATE_STATUS,
                    );
                }
                if restorable(status) && ui.button(view.t("cloudSyncE2ee.changePassword")).clicked()
                {
                    self.setup_step = Some("password".into());
                }
            }
            if enabled && ui.button(view.t("cloudSyncE2ee.confirmDisable")).clicked() {
                self.setup_step = Some("disable".into());
            }
            let deletable = signed_in
                && stable(status)
                && status["hasCloudSnapshot"] == true
                && status["vaultId"].is_string()
                && status["remoteRevision"].is_string();
            if deletable && ui.button(view.t("cloudSyncE2ee.delete")).clicked() {
                let mut details = view.t("cloudSyncE2ee.deleteDescription").to_owned();
                if let Some(days) = status["backupRetentionDays"].as_u64() {
                    details.push('\n');
                    details.push_str(
                        &view
                            .t("cloudSyncE2ee.backupRetention")
                            .replace("{{days}}", &days.to_string()),
                    );
                }
                let request = json!({
                    "expectedOrigin":status["serviceOrigin"],
                    "expectedAccountId":status["account"]["githubId"],
                    "expectedVaultId":status["vaultId"],
                    "observedRevision":status["remoteRevision"]
                });
                view.confirm(
                    view.t("cloudSyncE2ee.deleteTitle").into(),
                    "cloud_sync_e2ee_delete_remote",
                    checked(status, request),
                    INVALIDATE_STATUS,
                );
                view.require_acknowledgment(details, view.t("cloudSyncE2ee.deleteCheck").into());
            }
        });
        if identity_available {
            ui.add_space(8.0);
            ui.weak(view.t("cloudSyncE2ee.passwordWarning"));
        }
    }

    fn begin(&mut self, view: &mut View<'_>, status: &Value, intent: Intent) {
        self.intent = intent;
        self.notice = None;
        if status["consentVersion"] != CONSENT_VERSION {
            self.protocol_read = false;
            self.setup_step = Some("terms".into());
        } else if intent == Intent::Restore && restorable(status) {
            self.submit(
                view,
                status,
                PREVIEW,
                json!({"observedRevision":status["remoteRevision"]}),
            );
        } else {
            self.prepare(view, status);
        }
    }

    fn prepare(&mut self, view: &mut View<'_>, status: &Value) {
        self.submit(
            view,
            status,
            PREPARE,
            json!({"expectedScope":identity(status),"consentVersion":CONSENT_VERSION}),
        );
    }

    fn show_step(
        &mut self,
        ui: &mut Ui,
        view: &mut View<'_>,
        status: &Value,
        step: &str,
        now: f64,
        identified: bool,
    ) {
        if ui.button(view.t("common.cancel")).clicked() {
            self.reset_flow();
            return;
        }
        if step == "disable" && status["enabled"] == true {
            ui.strong(view.t("cloudSyncE2ee.disableTitle"));
            ui.label(view.t("cloudSyncE2ee.disableDescription"));
            if ui.button(view.t("cloudSyncE2ee.confirmDisable")).clicked() {
                view.run(
                    ENABLE,
                    checked(status, json!({"enabled":false})),
                    INVALIDATE_STATUS,
                );
                self.reset_flow();
            }
            return;
        }
        if step == "sign_out" && status["authState"] == "signed_in" {
            ui.strong(view.t("cloudSyncE2ee.signOut"));
            if ui
                .button(view.t("cloudSyncE2ee.confirmAndContinue"))
                .clicked()
            {
                view.run(
                    "cloud_sync_e2ee_sign_out",
                    checked(status, json!({})),
                    INVALIDATE_STATUS,
                );
                self.reset_flow();
            }
            return;
        }
        if !identified || !stable(status) {
            ui.weak(view.t("cloudSyncE2ee.errors.accountChanged"));
            return;
        }
        match step {
            "terms" => {
                let updated = status["enabled"] == true || status["consentVersion"].is_string();
                entry::terms(ui, view.locale, updated, &mut self.protocol_read);
                if ui
                    .add_enabled(
                        self.protocol_read,
                        egui::Button::new(view.t("cloudSyncE2ee.protocolConfirm")),
                    )
                    .clicked()
                {
                    self.prepare(view, status);
                }
            }
            "preview" if restorable(status) => {
                ui.label(view.t("cloudSyncE2ee.restoreDescription"));
                if ui.button(view.t("cloudSyncE2ee.restore")).clicked() {
                    self.submit(
                        view,
                        status,
                        PREVIEW,
                        json!({"observedRevision":status["remoteRevision"]}),
                    );
                }
            }
            "enable"
                if self.intent == Intent::Enable
                    && restorable(status)
                    && status["enabled"] == false =>
            {
                ui.label(view.t("cloudSyncE2ee.stepClosedDetail"));
                if ui.button(view.t("cloudSyncE2ee.enable")).clicked() {
                    self.submit(view, status, ENABLE, json!({"enabled":true}));
                }
            }
            "create" | "unlock" | "password" if authenticated(status) => {
                self.password_panel(ui, view, status, step, now)
            }
            _ => {
                ui.weak(view.t("cloudSyncE2ee.errors.changed"));
            }
        }
    }

    fn password_panel(
        &mut self,
        ui: &mut Ui,
        view: &mut View<'_>,
        status: &Value,
        step: &str,
        now: f64,
    ) {
        let creating = step == "create";
        let changing = step == "password";
        let valid = match step {
            "create" => self.intent == Intent::Enable && status["hasCloudSnapshot"] == false,
            "unlock" => status["keyState"] == "locked" && status["hasCloudSnapshot"] == true,
            "password" => restorable(status),
            _ => false,
        };
        if !valid {
            ui.weak(view.t("cloudSyncE2ee.errors.changed"));
            return;
        }
        ui.strong(view.t(if creating {
            "cloudSyncE2ee.createTitle"
        } else if changing {
            "cloudSyncE2ee.passwordTitle"
        } else {
            "cloudSyncE2ee.unlockTitle"
        }));
        if creating {
            ui.label(view.t("cloudSyncE2ee.setSyncPasswordDescription"));
        }
        if creating || changing {
            ui.label(view.t("cloudSyncE2ee.passwordPolicy"));
        }
        if changing {
            secret_field(
                ui,
                view,
                &mut self.current_password,
                "cloud-current-password",
                "cloudSyncE2ee.currentPassword",
                now,
                &mut self.secret_edited_at,
            );
        }
        secret_field(
            ui,
            view,
            &mut self.new_password,
            "cloud-password",
            if changing {
                "cloudSyncE2ee.newPassword"
            } else {
                "cloudSyncE2ee.password"
            },
            now,
            &mut self.secret_edited_at,
        );
        if creating || changing {
            secret_field(
                ui,
                view,
                &mut self.password_confirmation,
                "cloud-password-confirmation",
                "cloudSyncE2ee.confirmPassword",
                now,
                &mut self.secret_edited_at,
            );
        }
        ui.checkbox(&mut self.remember_key, view.t("cloudSyncE2ee.rememberKey"));
        let complete = (!changing || !self.current_password.is_empty())
            && !self.new_password.is_empty()
            && (!(creating || changing) || self.password_confirmation == self.new_password);
        let label = if creating {
            "cloudSyncE2ee.create"
        } else if changing {
            "cloudSyncE2ee.confirmAndContinue"
        } else {
            "cloudSyncE2ee.unlock"
        };
        if ui
            .add_enabled(complete, egui::Button::new(view.t(label)))
            .clicked()
        {
            let (command, args) = match step {
                "create" => (
                    CREATE,
                    json!({"password":self.new_password,"passwordConfirmation":self.password_confirmation,"rememberKey":self.remember_key,"consentVersion":CONSENT_VERSION,"observedRevision":status["remoteRevision"]}),
                ),
                "password" => (
                    PASSWORD,
                    json!({"currentPassword":self.current_password,"newPassword":self.new_password,"confirmation":self.password_confirmation,"rememberKey":self.remember_key}),
                ),
                _ => (
                    UNLOCK,
                    json!({"password":self.new_password,"rememberKey":self.remember_key}),
                ),
            };
            self.submit(view, status, command, args);
            self.wipe_passwords();
        }
    }
}
