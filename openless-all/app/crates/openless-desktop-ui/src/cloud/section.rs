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
        ui.heading(view.t("cloudSyncE2ee.title"));
        ui.weak(view.t("cloudSyncE2ee.description"));
        ui.strong(view.t(sync_state_key(
            status["syncState"].as_str().unwrap_or_default(),
        )));
        if let Some(login) = status["account"]["login"].as_str().or_else(|| {
            view.prefs()["marketplaceDevLogin"]
                .as_str()
                .filter(|login| identity_available && !custom && !login.is_empty())
        }) {
            ui.label(format!("{} · @{login}", view.t("cloudSyncE2ee.account")));
        }
        ui.weak(status["serviceOrigin"].as_str().unwrap_or_default());
        ui.label(view.t(if status["keyState"] == "unlocked" {
            "cloudSyncE2ee.keyUnlocked"
        } else {
            "cloudSyncE2ee.keyLocked"
        }));
        ui.label(view.t(match status["hasCloudSnapshot"].as_bool() {
            Some(true) => "cloudSyncE2ee.hasSnapshot",
            Some(false) => "cloudSyncE2ee.noSnapshot",
            None => "cloudSyncE2ee.snapshotUnknown",
        }));
        if let Some(time) = status["lastSuccessfulSyncAt"].as_str() {
            ui.label(view.t("cloudSyncE2ee.lastSync").replace("{{time}}", time));
        }
        if let Some(code) = status["lastError"]["code"].as_str() {
            ui.colored_label(ui.visuals().error_fg_color, view.t(sync_error_key(code)));
        }
        if let Some(key) = self.notice {
            ui.strong(view.t(key));
        }
        if working {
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
            let preview = view.data(PREVIEW);
            self.show_restore_review(ui, view, preview, status);
            return;
        }
        if let Some(step) = self.setup_step.clone() {
            self.show_step(ui, view, status, &step, now, identity_available);
            return;
        }
        let consent = status["consentVersion"] == CONSENT_VERSION;
        let enabled = status["enabled"] == true;
        if enabled && !consent {
            ui.strong(entry::updated_notice(view.locale));
        }
        ui.horizontal_wrapped(|ui| {
            if ui.button(view.t("cloudSyncE2ee.refresh")).clicked() {
                view.actions.invalidate.extend(INVALIDATE_STATUS);
                ui.ctx().request_repaint();
            }
            if !identity_available {
                if custom {
                    if stable(status)
                        && ui
                            .button(view.t("cloudSyncE2ee.customServerToken"))
                            .clicked()
                    {
                        view.run(
                            "cloud_sync_e2ee_sign_in_with_token",
                            checked(status, json!({})),
                            INVALIDATE_STATUS,
                        );
                    }
                } else if !view.loading("marketplace_auth_status")
                    && ui.button(view.t("cloudSyncE2ee.signIn")).clicked()
                {
                    view.actions.sign_in = true;
                }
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
        ui.weak(view.t("cloudSyncE2ee.passwordWarning"));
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
