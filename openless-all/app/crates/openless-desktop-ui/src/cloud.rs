use egui::{Color32, RichText, Ui};
use serde_json::{json, Value};

const CONSENT_VERSION: &str = "encrypted-full-snapshot-v2";
const STATUS: &str = "cloud_sync_e2ee_status";
const REFRESH_BACKUP: &str = "cloud_sync_e2ee_refresh_backup_metadata";
const INVALIDATE_STATUS: &[&str] = &[
    STATUS,
    REFRESH_BACKUP,
    "cloud_sync_e2ee_prepare_enable",
    "cloud_sync_e2ee_preview_restore",
];
const CLOUD_FIELDS: [&str; 6] = [
    "cloudSyncE2ee.scope.preferences",
    "cloudSyncE2ee.scope.credentials",
    "cloudSyncE2ee.scope.personal",
    "cloudSyncE2ee.scope.history",
    "cloudSyncE2ee.scope.device",
    "cloudSyncE2ee.scope.excluded",
];

pub(crate) struct Cloud {
    protocol_read: bool,
    custom_origin: String,
    origin_initialized: bool,
    custom_token: String,
    new_password: String,
    password_confirmation: String,
    current_password: String,
    remember_key: bool,
    setup_step: Option<String>,
    preparation_revision: u64,
    prepare_scope: Option<String>,
    restore_mode: String,
    restore_choices: Vec<(String, String)>,
    restore_read: bool,
    restore_scope: Option<String>,
    restore_revision: Option<String>,
    restore_preview_id: Option<String>,
    consent_scope: Option<String>,
    secret_edited_at: f64,
    secret_submission: Option<(&'static str, u64)>,
    refresh_sequence: u64,
    cleared_auth: Option<u64>,
    server_save: Option<(u64, String)>,
}

impl Default for Cloud {
    fn default() -> Self {
        Self {
            protocol_read: false,
            custom_origin: String::new(),
            origin_initialized: false,
            custom_token: String::new(),
            new_password: String::new(),
            password_confirmation: String::new(),
            current_password: String::new(),
            remember_key: false,
            setup_step: None,
            preparation_revision: 0,
            prepare_scope: None,
            restore_mode: "merge".to_owned(),
            restore_choices: Vec::new(),
            restore_read: false,
            restore_scope: None,
            restore_revision: None,
            restore_preview_id: None,
            consent_scope: None,
            secret_edited_at: 0.0,
            secret_submission: None,
            refresh_sequence: 0,
            cleared_auth: None,
            server_save: None,
        }
    }
}

impl Cloud {
    pub(crate) fn clear_sensitive(&mut self) {
        wipe(&mut self.custom_token);
        wipe(&mut self.new_password);
        wipe(&mut self.password_confirmation);
        wipe(&mut self.current_password);
        self.secret_submission = None;
        self.server_save = None;
        self.origin_initialized = false;
    }

    fn account(&mut self, ui: &mut Ui, view: &mut crate::View<'_>) {
        const AUTH: &str = "marketplace_auth_status";
        const LOGOUT: &str = "marketplace_logout";
        view.read(AUTH);
        crate::ui::panel(ui).show(ui, |ui| {
            ui.set_width(ui.available_width());
            ui.strong(view.t("settings.marketplace.title"));
            let login = view.prefs()["marketplaceDevLogin"]
                .as_str()
                .unwrap_or_default()
                .trim();
            if view.loading(AUTH) || view.busy(LOGOUT) {
                ui.spinner();
                return;
            }
            match view.data(AUTH)["signedIn"].as_bool() {
                Some(true) => {
                    ui.horizontal_wrapped(|ui| {
                        ui.label(view.t("settings.marketplace.github.signedIn"));
                        if !login.is_empty() {
                            ui.monospace(format!("@{login}"));
                        }
                        if ui
                            .button(view.t("settings.marketplace.github.signOut"))
                            .clicked()
                        {
                            view.run(
                                LOGOUT,
                                Value::Null,
                                &[
                                    AUTH,
                                    STATUS,
                                    REFRESH_BACKUP,
                                    "marketplace_my_likes",
                                    "marketplace_my_packs",
                                ],
                            );
                        }
                    });
                }
                Some(false) => {
                    if !login.is_empty()
                        && !view.busy("update_setting_fields")
                        && self.cleared_auth != Some(view.revision(AUTH))
                    {
                        self.cleared_auth = Some(view.revision(AUTH));
                        view.edit("/marketplaceDevLogin", json!(""));
                    }
                    if ui
                        .button(view.t("settings.marketplace.github.signIn"))
                        .clicked()
                    {
                        view.actions.sign_in = true;
                    }
                }
                None => {
                    if ui.button(view.t("common.retry")).clicked() {
                        view.actions.invalidate.push(AUTH);
                    }
                }
            }
        });
    }

    pub(crate) fn server(&mut self, ui: &mut Ui, view: &mut crate::View<'_>) {
        const CONFIGURE: &str = "cloud_sync_e2ee_configure_server";
        const SIGN_IN: &str = "cloud_sync_e2ee_sign_in_with_token";
        view.read(STATUS);
        let now = ui.ctx().time();
        let configured = view.prefs()["syncCustomServerOrigin"]
            .as_str()
            .unwrap_or_default();
        if !self.origin_initialized {
            self.custom_origin = configured.to_owned();
            self.origin_initialized = true;
        }
        if !view.busy(CONFIGURE) {
            if let Some((previous, origin)) = self.server_save.take() {
                if view.success(CONFIGURE) > previous {
                    self.clear_sensitive();
                    if !origin.is_empty()
                        && view.data(CONFIGURE)["serviceOrigin"]
                            .as_str()
                            .is_some_and(|active| active.trim_end_matches('/') == origin)
                    {
                        view.run(SIGN_IN, Value::Null, INVALIDATE_STATUS);
                    }
                }
            }
        }
        if !self.custom_token.is_empty() {
            if now - self.secret_edited_at > 60.0 {
                wipe(&mut self.custom_token);
            }
            ui.ctx()
                .request_repaint_after(std::time::Duration::from_secs(1));
        }
        let busy = !view.data(STATUS).is_object()
            || view.busy(CONFIGURE)
            || view.busy(SIGN_IN)
            || view.loading(STATUS)
            || view.data(STATUS)["syncState"] == "syncing";
        ui.add_enabled_ui(!busy, |ui| {
            ui.add_space(10.0);
            ui.group(|ui| {
                ui.strong(view.t("cloudSyncE2ee.customServerTitle"));
                ui.label(view.t("cloudSyncE2ee.customServerHint"));
                let origin_response = ui.add(
                    egui::TextEdit::singleline(&mut self.custom_origin)
                        .hint_text(view.t("cloudSyncE2ee.customServerOrigin")),
                );
                if origin_response.changed() {
                    self.clear_sensitive();
                    self.origin_initialized = true;
                    self.setup_step = None;
                    let token_id = ui.make_persistent_id("cloud-server-token");
                    ui.ctx()
                        .data_mut(|data| data.remove::<egui::text_edit::TextEditState>(token_id));
                }
                ui.label(view.t("cloudSyncE2ee.customServerToken"));
                let mut token_response = egui::TextEdit::singleline(&mut self.custom_token)
                    .id(ui.make_persistent_id("cloud-server-token"))
                    .password(true)
                    .char_limit(16384)
                    .hint_text(view.t("cloudSyncE2ee.customServerToken"))
                    .desired_width(f32::INFINITY)
                    .show(ui);
                token_response.state.clear_undoer();
                token_response
                    .state
                    .store(ui.ctx(), token_response.response.id);
                if token_response.response.changed() {
                    self.secret_edited_at = now;
                }
                let origin = self.custom_origin.trim().trim_end_matches('/');
                let token = self.custom_token.trim();
                let valid = if self.custom_origin.trim().is_empty() {
                    token.is_empty() && !configured.is_empty()
                } else {
                    !token.is_empty()
                        && origin.strip_prefix("https://").is_some_and(|host| {
                            !host.is_empty()
                                && !host.contains(['/', '@', '?', '#', '\\'])
                                && !host.contains(char::is_whitespace)
                        })
                };
                if ui
                    .add_enabled(
                        valid,
                        egui::Button::new(view.t("cloudSyncE2ee.customServerSave")),
                    )
                    .clicked()
                {
                    self.server_save = Some((view.success(CONFIGURE), origin.to_owned()));
                    view.run(
                        CONFIGURE,
                        json!({"origin":(!origin.is_empty()).then_some(origin),"token":token}),
                        &[STATUS, REFRESH_BACKUP, "get_settings_snapshot"],
                    );
                }
            });
        });
    }

    pub(crate) fn show(&mut self, ui: &mut egui::Ui, view: &mut crate::View<'_>) {
        self.account(ui, view);
        ui.add_space(12.0);
        view.read(STATUS);
        view.read("get_settings_snapshot");

        let now = ui.input(|input| input.time);
        if self
            .secret_submission
            .is_some_and(|(command, previous)| view.success(command) > previous)
        {
            self.setup_step = None;
            self.clear_sensitive();
            let edit_ids = [
                ui.make_persistent_id("cloud-password"),
                ui.make_persistent_id("cloud-password-confirmation"),
                ui.make_persistent_id("cloud-current-password"),
                ui.make_persistent_id("cloud-server-token"),
            ];
            ui.ctx().data_mut(|data| {
                for id in edit_ids {
                    data.remove::<egui::text_edit::TextEditState>(id);
                }
            });
        }
        if now - self.secret_edited_at > 60.0
            && (!self.custom_token.is_empty()
                || !self.new_password.is_empty()
                || !self.password_confirmation.is_empty()
                || !self.current_password.is_empty())
        {
            self.clear_sensitive();
        }

        let status = latest_status(view.data(STATUS), view.data(REFRESH_BACKUP));
        let scope = status_scope(status);
        let preferences = view.prefs();
        self.origin_initialized = false;
        self.server_save = None;
        wipe(&mut self.custom_token);
        let configured_origin = preferences
            .get("syncCustomServerOrigin")
            .and_then(Value::as_str)
            .unwrap_or_default()
            .trim();
        let server_matches = status
            .get("serviceOrigin")
            .and_then(Value::as_str)
            .is_some_and(|service_origin| {
                configured_origin.is_empty()
                    || service_origin.trim_end_matches('/')
                        == configured_origin.trim_end_matches('/')
            });
        if !server_matches {
            self.consent_scope = None;
            self.protocol_read = false;
            self.prepare_scope = None;
            self.setup_step = None;
            self.restore_scope = None;
            self.restore_revision = None;
            self.restore_preview_id = None;
            self.restore_read = false;
            self.restore_choices.clear();
        }
        let setup = view.data("cloud_sync_e2ee_prepare_enable");
        let preparation = view.revision("cloud_sync_e2ee_prepare_enable");
        let consent_scope_changed = self
            .consent_scope
            .as_deref()
            .is_some_and(|prior| Some(prior) != scope.as_deref());
        let preparation_scope_changed = self
            .prepare_scope
            .as_deref()
            .is_some_and(|prior| Some(prior) != scope.as_deref());
        if consent_scope_changed || preparation_scope_changed {
            self.consent_scope = None;
            self.protocol_read = false;
            self.prepare_scope = None;
            self.setup_step = None;
            self.clear_sensitive();
        }
        if self
            .restore_scope
            .as_deref()
            .is_some_and(|prior| Some(prior) != scope.as_deref())
        {
            self.restore_scope = None;
            self.restore_revision = None;
            self.restore_preview_id = None;
            self.restore_read = false;
            self.restore_choices.clear();
        }
        if self.setup_step.is_none()
            && preparation > self.preparation_revision
            && !view.loading("cloud_sync_e2ee_prepare_enable")
        {
            self.preparation_revision = preparation;
            let prepared_status = setup.get("status").unwrap_or(&Value::Null);
            if self.prepare_scope.as_deref() == status_scope(prepared_status).as_deref()
                && self.prepare_scope.as_deref() == scope.as_deref()
            {
                match setup.get("nextStep").and_then(Value::as_str) {
                    Some("create") | Some("unlock") => {
                        self.setup_step = setup
                            .get("nextStep")
                            .and_then(Value::as_str)
                            .map(str::to_owned);
                    }
                    Some("restore_review") => {
                        if let Some(revision) = prepared_status
                            .get("remoteRevision")
                            .and_then(Value::as_str)
                        {
                            self.restore_scope = status_scope(prepared_status);
                            self.restore_revision = Some(revision.to_owned());
                            self.restore_read = false;
                            self.restore_choices.clear();
                            view.run(
                                "cloud_sync_e2ee_preview_restore",
                                json!({"observedRevision": revision}),
                                &[],
                            );
                        }
                    }
                    Some("ready")
                        if !prepared_status
                            .get("enabled")
                            .and_then(Value::as_bool)
                            .unwrap_or(false) =>
                    {
                        view.run(
                            "cloud_sync_e2ee_set_enabled",
                            json!({"enabled": true}),
                            INVALIDATE_STATUS,
                        );
                    }
                    _ => {}
                }
            }
        }
        let preview = view.data("cloud_sync_e2ee_preview_restore");
        let preview_id = preview
            .get("previewId")
            .and_then(Value::as_str)
            .unwrap_or_default();
        if !preview_id.is_empty()
            && self.restore_scope.as_deref() == scope.as_deref()
            && self.restore_preview_id.as_deref() != Some(preview_id)
        {
            self.restore_preview_id = Some(preview_id.to_owned());
            self.restore_read = false;
            self.restore_choices.clear();
            self.restore_mode = preview
                .get("recommendedMode")
                .and_then(Value::as_str)
                .unwrap_or("merge")
                .to_owned();
        }
        let account = status.get("account");
        if configured_origin.is_empty() {
            view.read("marketplace_auth_status");
        }
        let signed_in =
            status["authState"] == "signed_in" && status["syncState"] != "sign_in_required";
        let identity_available = signed_in
            || (configured_origin.is_empty()
                && view.data("marketplace_auth_status")["signedIn"] == true
                && status["authState"] != "expired"
                && status["syncState"] != "sign_in_required");
        let unlocked = status.get("keyState").and_then(Value::as_str) == Some("unlocked");
        let enabled = status
            .get("enabled")
            .and_then(Value::as_bool)
            .unwrap_or(false);
        let recovering = status
            .get("recoveryRequired")
            .and_then(Value::as_bool)
            .unwrap_or(true);
        let busy = status.get("syncState").and_then(Value::as_str) == Some("syncing")
            || view.loading(STATUS)
            || view.busy("marketplace_logout")
            || view.busy("cloud_sync_e2ee_prepare_enable")
            || view.busy("cloud_sync_e2ee_configure_server")
            || view.busy("cloud_sync_e2ee_create")
            || view.busy("cloud_sync_e2ee_unlock")
            || view.busy("cloud_sync_e2ee_apply_restore");
        let has_snapshot = status.get("hasCloudSnapshot").and_then(Value::as_bool);

        ui.vertical(|ui| {
            ui.heading(view.t("cloudSyncE2ee.title"));
            ui.label(RichText::new(view.t("cloudSyncE2ee.description")).color(Color32::GRAY));
            ui.add_space(8.0);
            if view.loading(STATUS) {
                ui.label(view.t("cloudSyncE2ee.loading"));
            }

            let state_key = sync_state_key(status.get("syncState").and_then(Value::as_str).unwrap_or("disabled"));
            ui.strong(view.t(state_key));
            if let Some(account) = account {
                if let Some(login) = account.get("login").and_then(Value::as_str) {
                    ui.label(format!("{}: @{login}", view.t("cloudSyncE2ee.account")));
                }
            }
            ui.label(view.t(if unlocked { "cloudSyncE2ee.keyUnlocked" } else { "cloudSyncE2ee.keyLocked" }));
            ui.label(view.t(match has_snapshot {
                Some(true) => "cloudSyncE2ee.hasSnapshot",
                Some(false) => "cloudSyncE2ee.noSnapshot",
                None => "cloudSyncE2ee.snapshotUnknown",
            }));
            if let Some(last_sync) = status.get("lastSuccessfulSyncAt").and_then(Value::as_str) {
                ui.label(view.t("cloudSyncE2ee.lastSync").replace("{{time}}", last_sync));
            }
            if let Some(code) = status.get("lastError").and_then(|error| error.get("code")).and_then(Value::as_str) {
                ui.colored_label(Color32::DARK_RED, view.t(sync_error_key(code)));
            }
            ui.horizontal_wrapped(|ui| {
                if ui.add_enabled(!busy && !view.loading(REFRESH_BACKUP), egui::Button::new(view.t("cloudSyncE2ee.refresh"))).clicked() {
                    self.refresh_sequence = self.refresh_sequence.saturating_add(1);
                    view.query(REFRESH_BACKUP, REFRESH_BACKUP, json!({"request": self.refresh_sequence}));
                }
                if !identity_available && ui.add_enabled(!busy && server_matches, egui::Button::new(view.t("cloudSyncE2ee.signIn"))).clicked() {
                    if configured_origin.is_empty() {
                        view.actions.sign_in = true;
                    } else {
                        view.run("cloud_sync_e2ee_sign_in_with_token", Value::Null, INVALIDATE_STATUS);
                    }
                }
                if signed_in && ui.button(view.t("cloudSyncE2ee.signOut")).clicked() && !busy && server_matches {
                    view.confirm(view.t("cloudSyncE2ee.signOut").to_owned(), "cloud_sync_e2ee_sign_out", Value::Null, INVALIDATE_STATUS);
                }
                if let Some(task_id) = status.get("taskId").and_then(Value::as_str) {
                    if ui.button(view.t("cloudSyncE2ee.cancelSync")).clicked() {
                        view.run("cloud_sync_e2ee_cancel", json!({"taskId": task_id}), INVALIDATE_STATUS);
                    }
                }
            });

            ui.add_space(10.0);
            ui.group(|ui| {
                ui.strong(view.t("cloudSyncE2ee.protocolTitle"));
                ui.label(view.t("cloudSyncE2ee.protocolIntro"));
                for key in ["cloudSyncE2ee.protocolPasswordTitle", "cloudSyncE2ee.protocolPassword", "cloudSyncE2ee.protocolEncryptionTitle", "cloudSyncE2ee.protocolEncryption"] {
                    ui.label(view.t(key));
                }
                ui.strong(view.t("cloudSyncE2ee.protocolExcludedTitle"));
                ui.label(view.t("cloudSyncE2ee.protocolExcluded"));
                ui.strong(view.t("cloudSyncE2ee.scopeSummary"));
                for key in CLOUD_FIELDS {
                    ui.label(RichText::new(view.t(key)).small());
                }
                let protocol_changed = ui.checkbox(&mut self.protocol_read, view.t("cloudSyncE2ee.protocolCheck")).changed();
                if protocol_changed {
                    self.consent_scope = if self.protocol_read { scope.clone() } else { None };
                }
                if ui.add_enabled(self.protocol_read && self.consent_scope.as_deref() == scope.as_deref() && identity_available && !busy && !recovering && server_matches, egui::Button::new(view.t("cloudSyncE2ee.enable"))).clicked() {
                    let expected_scope = json!({
                        "serviceOrigin": status.get("serviceOrigin").and_then(Value::as_str),
                        "accountId": account.and_then(|value| value.get("githubId")).and_then(Value::as_str),
                        "vaultId": status.get("vaultId").and_then(Value::as_str)
                    });
                    self.preparation_revision = view.revision("cloud_sync_e2ee_prepare_enable");
                    self.prepare_scope = scope.clone();
                    self.setup_step = None;
                    view.run("cloud_sync_e2ee_prepare_enable", json!({"consentVersion": CONSENT_VERSION, "expectedScope": expected_scope}), &[]);
                }
            });

            if self.setup_step.as_deref() == Some("create") || self.setup_step.as_deref() == Some("unlock") {
                self.password_panel(ui, view, setup, status, busy, now);
            }
            if enabled || has_snapshot == Some(true) {
                ui.horizontal_wrapped(|ui| {
                    if ui.button(view.t(if status.get("pendingOperationId").and_then(Value::as_str).is_some() { "cloudSyncE2ee.checkPending" } else { "cloudSyncE2ee.syncNow" })).clicked() && !busy && !recovering && unlocked && signed_in && server_matches && status.get("consentVersion").and_then(Value::as_str) == Some(CONSENT_VERSION) {
                        view.run("cloud_sync_e2ee_sync_now", Value::Null, INVALIDATE_STATUS);
                    }
                    if ui.button(view.t("cloudSyncE2ee.lock")).clicked() && !busy && unlocked {
                        view.run("cloud_sync_e2ee_lock", Value::Null, INVALIDATE_STATUS);
                    }
                    if ui.button(view.t("cloudSyncE2ee.changePassword")).clicked() && !busy && unlocked && !recovering {
                        self.setup_step = Some("password".to_owned());
                    }
                    if ui.button(view.t("cloudSyncE2ee.restore")).clicked() && !busy && !recovering && signed_in && server_matches && status.get("pendingOperationId").and_then(Value::as_str).is_none() && status.get("syncState").and_then(Value::as_str) != Some("outcome_unknown") && status.get("remoteRevision").and_then(Value::as_str).is_some() {
                        self.restore_read = false;
                        self.restore_choices.clear();
                        self.restore_scope = scope.clone();
                        let revision = status.get("remoteRevision").and_then(Value::as_str).unwrap_or_default();
                        self.restore_revision = Some(revision.to_owned());
                        view.run("cloud_sync_e2ee_preview_restore", json!({"observedRevision": revision}), &[]);
                    }
                });
                if self.setup_step.as_deref() == Some("password") {
                    self.password_panel(ui, view, setup, status, busy, now);
                }
                let deletable = has_snapshot == Some(true) && signed_in && server_matches
                    && !busy && !recovering && !view.busy("cloud_sync_e2ee_delete_remote")
                    && status["pendingOperationId"].is_null() && status["syncState"] != "outcome_unknown"
                    && status["account"]["githubId"].is_string() && status["vaultId"].is_string()
                    && status["remoteRevision"].is_string();
                if ui.add_enabled(deletable, egui::Button::new(view.t("cloudSyncE2ee.delete"))).clicked() {
                    let mut details = view.t("cloudSyncE2ee.deleteDescription").to_owned();
                    if let Some(days) = status["backupRetentionDays"].as_u64() {
                        details.push('\n');
                        details.push_str(&view.t("cloudSyncE2ee.backupRetention").replace("{{days}}", &days.to_string()));
                    }
                    view.confirm(view.t("cloudSyncE2ee.deleteTitle").into(), "cloud_sync_e2ee_delete_remote", json!({
                        "expectedOrigin":status["serviceOrigin"],
                        "expectedAccountId":status["account"]["githubId"],
                        "expectedVaultId":status["vaultId"],
                        "observedRevision":status["remoteRevision"],
                        "confirmed":true
                    }), INVALIDATE_STATUS);
                    view.require_acknowledgment(details, view.t("cloudSyncE2ee.deleteCheck").into());
                }
            }
            self.show_restore_review(ui, view, preview, status, busy);
            self.show_disable(ui, view, enabled, busy);
            ui.weak(view.t("cloudSyncE2ee.passwordWarning"));
        });

        if self.has_sensitive() {
            ui.ctx()
                .request_repaint_after(std::time::Duration::from_secs(1));
        }
    }

    fn password_panel(
        &mut self,
        ui: &mut Ui,
        view: &mut crate::View<'_>,
        preparation: &Value,
        status: &Value,
        busy: bool,
        now: f64,
    ) {
        if self.setup_step.as_deref() != Some("password")
            && self.prepare_scope != status_scope(status)
        {
            return;
        }
        ui.group(|ui| {
            let creating = self.setup_step.as_deref() == Some("create");
            let changing = self.setup_step.as_deref() == Some("password");
            ui.strong(view.t(if creating { "cloudSyncE2ee.createTitle" } else if changing { "cloudSyncE2ee.passwordTitle" } else { "cloudSyncE2ee.unlockTitle" }));
            if creating {
                ui.label(view.t("cloudSyncE2ee.setSyncPasswordDescription"));
                ui.label(view.t("cloudSyncE2ee.passwordPolicy"));
            }
            if changing {
                secret_field(ui, view, &mut self.current_password, "cloud-current-password", "cloudSyncE2ee.currentPassword", now, &mut self.secret_edited_at);
                secret_field(ui, view, &mut self.new_password, "cloud-password", "cloudSyncE2ee.newPassword", now, &mut self.secret_edited_at);
            } else {
                secret_field(ui, view, &mut self.new_password, "cloud-password", "cloudSyncE2ee.password", now, &mut self.secret_edited_at);
            }
            if creating || changing {
                secret_field(ui, view, &mut self.password_confirmation, "cloud-password-confirmation", "cloudSyncE2ee.confirmPassword", now, &mut self.secret_edited_at);
            }
            ui.checkbox(&mut self.remember_key, view.t("cloudSyncE2ee.rememberKey"));
            let observed_revision = preparation.get("status").and_then(|value| value.get("remoteRevision")).and_then(Value::as_str).unwrap_or_default();
            let enabled = !busy && (!changing || !self.current_password.is_empty())
                && !self.new_password.is_empty()
                && (!creating && !changing || self.password_confirmation == self.new_password)
                && (!creating || !observed_revision.is_empty());
            if ui.add_enabled(enabled, egui::Button::new(view.t(if creating { "cloudSyncE2ee.create" } else if changing { "cloudSyncE2ee.confirmAndContinue" } else { "cloudSyncE2ee.unlock" }))).clicked() {
                let (command, args) = if creating {
                    ("cloud_sync_e2ee_create", json!({"password": self.new_password, "passwordConfirmation": self.password_confirmation, "rememberKey": self.remember_key, "consentVersion": CONSENT_VERSION, "observedRevision": observed_revision}))
                } else if changing {
                    ("cloud_sync_e2ee_change_password", json!({"currentPassword": self.current_password, "newPassword": self.new_password, "confirmation": self.password_confirmation, "rememberKey": self.remember_key}))
                } else {
                    ("cloud_sync_e2ee_unlock", json!({"password": self.new_password, "rememberKey": self.remember_key}))
                };
                self.secret_submission = Some((command, view.success(command)));
                view.run(command, args, INVALIDATE_STATUS);
                wipe(&mut self.new_password);
                wipe(&mut self.password_confirmation);
                wipe(&mut self.current_password);
            }
        });
    }

    fn show_restore_review(
        &mut self,
        ui: &mut Ui,
        view: &mut crate::View<'_>,
        preview: &Value,
        status: &Value,
        busy: bool,
    ) {
        let preview_id = preview
            .get("previewId")
            .and_then(Value::as_str)
            .unwrap_or_default();
        if preview_id.is_empty()
            || view.busy("cloud_sync_e2ee_preview_restore")
            || self.restore_scope.as_deref() != status_scope(status).as_deref()
            || self.restore_revision.as_deref()
                != preview.get("observedRevision").and_then(Value::as_str)
        {
            return;
        }
        ui.group(|ui| {
            ui.strong(view.t("cloudSyncE2ee.restoreTitle"));
            ui.label(view.t("cloudSyncE2ee.restoreDescription"));
            let counts = preview.get("counts").and_then(Value::as_object);
            if let Some(counts) = counts {
                for (kind, count) in counts {
                    let key = category_key(kind);
                    ui.label(format!("{}: {}", view.t(key), count.as_u64().unwrap_or(0)));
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
            let conflicts = preview.get("conflicts").and_then(Value::as_array);
            let unconfirmed = preview
                .get("unconfirmedOperationId")
                .and_then(Value::as_str)
                .is_some();
            if unconfirmed {
                ui.colored_label(
                    Color32::DARK_RED,
                    view.t("cloudSyncE2ee.errors.outcomeUnknown"),
                );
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
            if self.restore_mode == "merge" {
                if let Some(conflicts) = conflicts {
                    for (index, conflict) in conflicts.iter().enumerate() {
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
                        let choice_index = self
                            .restore_choices
                            .iter()
                            .position(|(choice_id, _)| choice_id == id)
                            .unwrap_or_else(|| {
                                self.restore_choices.push((id.to_owned(), String::new()));
                                self.restore_choices.len() - 1
                            });
                        ui.horizontal(|ui| {
                            if ui
                                .radio_value(
                                    &mut self.restore_choices[choice_index].1,
                                    "local".to_owned(),
                                    view.t("cloudSyncE2ee.conflictLocal"),
                                )
                                .changed()
                            {
                                self.restore_read = false;
                            }
                            if ui
                                .radio_value(
                                    &mut self.restore_choices[choice_index].1,
                                    "cloud".to_owned(),
                                    view.t("cloudSyncE2ee.conflictCloud"),
                                )
                                .changed()
                            {
                                self.restore_read = false;
                            }
                        });
                    }
                }
            }
            ui.checkbox(&mut self.restore_read, view.t("cloudSyncE2ee.restoreCheck"));
            let conflict_ids = if self.restore_mode == "merge" {
                conflicts
                    .map(|items| {
                        items
                            .iter()
                            .filter_map(|item| item.get("id").and_then(Value::as_str))
                            .collect::<Vec<_>>()
                    })
                    .unwrap_or_default()
            } else {
                Vec::new()
            };
            let complete = self.restore_mode != "merge"
                || conflict_ids.iter().all(|id| {
                    self.restore_choices.iter().any(|(choice_id, side)| {
                        choice_id == id && matches!(side.as_str(), "local" | "cloud")
                    })
                });
            let valid_scope = self.restore_scope.as_deref() == status_scope(status).as_deref()
                && self.restore_revision.as_deref()
                    == status.get("remoteRevision").and_then(Value::as_str)
                && status.get("remoteRevision").and_then(Value::as_str)
                    == preview.get("observedRevision").and_then(Value::as_str)
                && status.get("localGeneration").and_then(Value::as_str)
                    == preview.get("localGeneration").and_then(Value::as_str)
                && status
                    .get("pendingOperationId")
                    .and_then(Value::as_str)
                    .is_none()
                && status.get("syncState").and_then(Value::as_str) != Some("outcome_unknown");
            if ui
                .add_enabled(
                    self.restore_read
                        && complete
                        && valid_scope
                        && !unconfirmed
                        && !busy
                        && !status
                            .get("recoveryRequired")
                            .and_then(Value::as_bool)
                            .unwrap_or(true),
                    egui::Button::new(view.t("cloudSyncE2ee.applyRestore")),
                )
                .clicked()
            {
                let choices = conflict_ids
                    .iter()
                    .filter_map(|id| {
                        self.restore_choices
                            .iter()
                            .find(|(choice_id, _)| choice_id == id)
                            .map(|(_, side)| json!({"id": id, "side": side}))
                    })
                    .collect::<Vec<_>>();
                let mode = self.restore_mode.clone();
                let title = format!(
                    "{} · {}",
                    view.t("cloudSyncE2ee.applyRestore"),
                    view.t(cloud_restore_mode_key(match mode.as_str() {
                        "replace" => "replace",
                        "keep_local" => "keepLocal",
                        _ => "merge",
                    }))
                );
                view.confirm(
                    title,
                    "cloud_sync_e2ee_apply_restore",
                    json!({"previewId": preview_id, "mode": mode, "conflictChoices": choices}),
                    INVALIDATE_STATUS,
                );
            }
            if ui.button(view.t("common.cancel")).clicked() {
                self.restore_scope = None;
                self.restore_revision = None;
                self.restore_preview_id = None;
                self.restore_read = false;
                self.restore_choices.clear();
            }
        });
    }

    fn show_disable(&mut self, ui: &mut Ui, view: &mut crate::View<'_>, enabled: bool, busy: bool) {
        if enabled && ui.button(view.t("cloudSyncE2ee.confirmDisable")).clicked() && !busy {
            let title = format!(
                "{} {}",
                view.t("cloudSyncE2ee.disableTitle"),
                view.t("cloudSyncE2ee.disableDescription")
            );
            view.confirm(
                title,
                "cloud_sync_e2ee_set_enabled",
                json!({"enabled": false}),
                INVALIDATE_STATUS,
            );
        }
    }

    fn has_sensitive(&self) -> bool {
        !self.custom_token.is_empty()
            || !self.new_password.is_empty()
            || !self.password_confirmation.is_empty()
            || !self.current_password.is_empty()
    }
}

impl Drop for Cloud {
    fn drop(&mut self) {
        self.clear_sensitive();
    }
}

fn secret_field(
    ui: &mut Ui,
    view: &crate::View<'_>,
    value: &mut String,
    id: &'static str,
    label: &'static str,
    now: f64,
    edited_at: &mut f64,
) {
    ui.label(view.t(label));
    let mut output = egui::TextEdit::singleline(value)
        .id(ui.make_persistent_id(id))
        .password(true)
        .char_limit(256)
        .desired_width(f32::INFINITY)
        .show(ui);
    output.state.clear_undoer();
    output.state.store(ui.ctx(), output.response.id);
    if output.response.changed() {
        *edited_at = now;
    }
}

fn wipe(value: &mut String) {
    let mut bytes = std::mem::take(value).into_bytes();
    bytes.fill(0);
    std::hint::black_box(&mut bytes);
}

fn status_scope(status: &Value) -> Option<String> {
    let service_origin = status.get("serviceOrigin")?.as_str()?;
    Some(
        json!([
            service_origin,
            status
                .get("account")
                .and_then(|account| account.get("githubId"))
                .and_then(Value::as_str),
            status.get("vaultId").and_then(Value::as_str),
            status.get("remoteRevision").and_then(Value::as_str)
        ])
        .to_string(),
    )
}

fn latest_status<'a>(primary: &'a Value, refreshed: &'a Value) -> &'a Value {
    let primary_sequence = primary
        .get("sequence")
        .and_then(Value::as_str)
        .and_then(|value| value.parse::<u64>().ok());
    let refreshed_sequence = refreshed
        .get("sequence")
        .and_then(Value::as_str)
        .and_then(|value| value.parse::<u64>().ok());
    if refreshed_sequence
        .zip(primary_sequence)
        .is_some_and(|(refreshed, current)| refreshed > current)
    {
        refreshed
    } else if primary.is_object() {
        primary
    } else {
        refreshed
    }
}

fn sync_state_key(state: &str) -> &'static str {
    match state {
        "sign_in_required" => "cloudSyncE2ee.states.sign_in_required",
        "unlock_required" => "cloudSyncE2ee.states.unlock_required",
        "ready" => "cloudSyncE2ee.states.ready",
        "pending" => "cloudSyncE2ee.states.pending",
        "syncing" => "cloudSyncE2ee.states.syncing",
        "conflict" => "cloudSyncE2ee.states.conflict",
        "failed" => "cloudSyncE2ee.states.failed",
        "outcome_unknown" => "cloudSyncE2ee.states.outcome_unknown",
        "recovery_required" => "cloudSyncE2ee.states.recovery_required",
        _ => "cloudSyncE2ee.states.disabled",
    }
}

pub(crate) fn sync_error_key(code: &str) -> &'static str {
    match code {
        "sign_in_required" => "cloudSyncE2ee.errors.signIn",
        "unlock_required" | "sync_documents_locked" => "cloudSyncE2ee.errors.unlock",
        "service_unavailable" | "unsupported_protocol" | "sync_documents_unsupported" => {
            "cloudSyncE2ee.errors.unavailable"
        }
        "weak_password" => "cloudSyncE2ee.errors.weakPassword",
        "password_confirmation_mismatch" => "cloudSyncE2ee.errors.passwordMismatch",
        "invalid_password_or_ciphertext" => "cloudSyncE2ee.errors.invalidPassword",
        "secure_storage_denied" => "cloudSyncE2ee.errors.secureStorage",
        "revision_conflict" | "cloud_deleted" | "stale_preview" | "stale_task" => {
            "cloudSyncE2ee.errors.changed"
        }
        "account_changed" => "cloudSyncE2ee.errors.accountChanged",
        "busy" | "runtime_busy" => "cloudSyncE2ee.errors.busy",
        "cancelled" => "cloudSyncE2ee.errors.cancelled",
        "transport_failed" | "rate_limited" | "service_failed" => "cloudSyncE2ee.errors.network",
        "outcome_unknown" => "cloudSyncE2ee.errors.outcomeUnknown",
        "delete_pending_operation" => "cloudSyncE2ee.errors.deletePendingOperation",
        "recovery_required" | "local_storage_unavailable" | "sync_journal_unavailable" => {
            "cloudSyncE2ee.errors.recovery"
        }
        "sync_restore_rolled_back" => "cloudSyncE2ee.errors.rolledBack",
        "payload_too_large" => "cloudSyncE2ee.errors.tooLarge",
        "restore_review_required" | "consent_required" | "conflict" => {
            "cloudSyncE2ee.errors.reviewRequired"
        }
        "sync_conflict_choice_required" => "cloudSyncE2ee.errors.choicesRequired",
        "invalid_response"
        | "sync_documents_invalid"
        | "sync_documents_invalid_reference"
        | "sync_documents_duplicate_id"
        | "sync_documents_excluded_field"
        | "sync_documents_missing_tombstone" => "cloudSyncE2ee.errors.invalidData",
        "sync_documents_capture_failed" | "secure_random_unavailable" | "crypto_worker_failed" => {
            "cloudSyncE2ee.errors.localData"
        }
        _ => "cloudSyncE2ee.errors.unknown",
    }
}

fn category_key(category: &str) -> &'static str {
    match category {
        "preferences" => "cloudSyncE2ee.categories.preferences",
        "ui_preferences" => "cloudSyncE2ee.categories.ui_preferences",
        "channels" => "cloudSyncE2ee.categories.channels",
        "provider_credentials" => "cloudSyncE2ee.categories.provider_credentials",
        "dictionary" => "cloudSyncE2ee.categories.dictionary",
        "vocabulary_presets" => "cloudSyncE2ee.categories.vocabulary_presets",
        "corrections" => "cloudSyncE2ee.categories.corrections",
        "style_packs" => "cloudSyncE2ee.categories.style_packs",
        "history" => "cloudSyncE2ee.categories.history",
        "activity" => "cloudSyncE2ee.categories.activity",
        "device_profile" => "cloudSyncE2ee.categories.device_profile",
        _ => "cloudSyncE2ee.categories.other",
    }
}

fn conflict_reason_key(reason: &str) -> &'static str {
    match reason {
        "both_modified" => "cloudSyncE2ee.conflictReasons.both_modified",
        "delete_modify" => "cloudSyncE2ee.conflictReasons.delete_modify",
        "no_common_baseline" => "cloudSyncE2ee.conflictReasons.no_common_baseline",
        _ => "cloudSyncE2ee.conflictReasons.other",
    }
}

fn cloud_restore_mode_key(mode: &str) -> &'static str {
    match mode {
        "replace" => "cloudSyncE2ee.replace",
        "keepLocal" => "cloudSyncE2ee.keepLocal",
        _ => "cloudSyncE2ee.merge",
    }
}

fn cloud_restore_mode_hint_key(mode: &str) -> &'static str {
    match mode {
        "replace" => "cloudSyncE2ee.replaceWarning",
        "keepLocal" => "cloudSyncE2ee.keepLocalHint",
        _ => "cloudSyncE2ee.mergeOverwriteDirection",
    }
}
