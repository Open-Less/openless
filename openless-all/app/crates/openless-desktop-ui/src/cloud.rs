use egui::Ui;
use serde_json::{json, Value};

const CONSENT_VERSION: &str = "encrypted-full-snapshot-v2";
const STATUS: &str = "cloud_sync_e2ee_status";
const REFRESH_BACKUP: &str = "cloud_sync_e2ee_refresh_backup_metadata";
mod entry;
mod flow;
mod review;
mod section;

use crate::View;
pub(crate) use entry::{SetupPrompt, Welcome};
use flow::*;

const INVALIDATE_STATUS: &[&str] = &[STATUS, "marketplace_auth_status"];

#[derive(Default)]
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
    restore_mode: String,
    restore_choices: std::collections::BTreeMap<String, String>,
    restore_read: bool,
    restore_preview_id: Option<String>,
    review_page: usize,
    confirm_restore: bool,
    secret_edited_at: f64,
    cleared_auth: Option<u64>,
    bound: Option<Value>,
    pending: Option<Pending>,
    intent: Intent,
    notice: Option<&'static str>,
    server_status: Option<Value>,
    server_save: Option<u64>,
}

impl Cloud {
    fn wipe_passwords(&mut self) {
        wipe(&mut self.new_password);
        wipe(&mut self.password_confirmation);
        wipe(&mut self.current_password);
    }

    pub(crate) fn clear_sensitive(&mut self) {
        self.reset_flow();
        wipe(&mut self.custom_token);
        self.origin_initialized = false;
        self.server_status = None;
        self.server_save = None;
    }

    fn account(&mut self, ui: &mut Ui, view: &mut crate::View<'_>) {
        const AUTH: &str = "marketplace_auth_status";
        const LOGOUT: &str = "marketplace_logout";
        view.read(AUTH);
        ui.label(
            egui::RichText::new(view.t("settings.marketplace.title"))
                .font(crate::ui::semibold(13.5)),
        );
        ui.add_space(10.0);
        let (line_rect, _) =
            ui.allocate_exact_size(egui::vec2(ui.available_width(), 1.0), egui::Sense::hover());
        ui.painter().hline(
            line_rect.x_range(),
            line_rect.center().y,
            egui::Stroke::new(0.5, ui.visuals().window_stroke.color),
        );
        ui.add_space(12.0);
        egui::Frame::new()
            .fill(ui.visuals().window_fill())
            .stroke(egui::Stroke::new(0.6, ui.visuals().window_stroke.color))
            .corner_radius(18)
            .inner_margin(egui::Margin::symmetric(16, 14))
            .show(ui, |ui| {
                ui.set_width(ui.available_width());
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
                        ui.horizontal(|ui| {
                            ui.spacing_mut().item_spacing.x = 12.0;
                            crate::ui::icon_tile(ui, "user", true);
                            ui.vertical(|ui| {
                                ui.spacing_mut().item_spacing.y = 2.0;
                                ui.label(
                                    egui::RichText::new(view.t("settings.marketplace.github.signedIn"))
                                        .font(crate::ui::medium(13.5)),
                                );
                                if !login.is_empty() {
                                    ui.label(
                                        egui::RichText::new(format!("@{login}"))
                                            .size(12.0)
                                            .weak(),
                                    );
                                }
                            });
                            ui.with_layout(
                                egui::Layout::right_to_left(egui::Align::Center),
                                |ui| {
                                    if ui
                                        .add(
                                            egui::Button::new(
                                                view.t("settings.marketplace.github.signOut"),
                                            )
                                            .corner_radius(16),
                                        )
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
                                },
                            );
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
                        ui.horizontal(|ui| {
                            ui.spacing_mut().item_spacing.x = 12.0;
                            crate::ui::icon_tile(ui, "shield", false);
                            ui.label(
                                egui::RichText::new(view.t("emptyStates.noAccess.myPacksTitle"))
                                    .font(crate::ui::medium(13.5)),
                            );
                            ui.with_layout(
                                egui::Layout::right_to_left(egui::Align::Center),
                                |ui| {
                                    if crate::ui::primary_pill_button(
                                        ui,
                                        view.t("settings.marketplace.github.signIn"),
                                        true,
                                    )
                                    .clicked()
                                    {
                                        view.actions.sign_in = true;
                                    }
                                },
                            );
                        });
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
        view.read(STATUS);
        let now = ui.ctx().time();
        let status = view.data(STATUS);
        let configured = view.prefs()["syncCustomServerOrigin"]
            .as_str()
            .unwrap_or_default();
        if !view.busy(CONFIGURE)
            && self
                .server_save
                .take()
                .is_some_and(|previous| view.success(CONFIGURE) > previous)
        {
            self.clear_sensitive();
        }
        if !self.origin_initialized || self.server_status.as_ref() != Some(&snapshot(status)) {
            self.clear_sensitive();
            self.custom_origin = configured.to_owned();
            self.origin_initialized = true;
            self.server_status = Some(snapshot(status));
        }
        if !self.custom_token.is_empty() {
            if now - self.secret_edited_at > 60.0 {
                wipe(&mut self.custom_token);
            }
            ui.ctx()
                .request_repaint_after(std::time::Duration::from_secs(1));
        }
        let busy = busy(view)
            || !view.settled(STATUS)
            || !view.settled("get_settings_snapshot")
            || !stable(status)
            || !server_matches(view, status);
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
                    wipe(&mut self.custom_token);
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
                    self.server_save = Some(view.success(CONFIGURE));
                    view.run(
                        CONFIGURE,
                        checked(
                            status,
                            json!({"origin":(!origin.is_empty()).then_some(origin),"token":token}),
                        ),
                        &[STATUS, REFRESH_BACKUP, "get_settings_snapshot"],
                    );
                    wipe(&mut self.custom_token);
                }
            });
        });
    }

    pub(crate) fn show(&mut self, ui: &mut Ui, view: &mut View<'_>) {
        ui.add_enabled_ui(!busy(view), |ui| self.account(ui, view));
        ui.add_space(12.0);
        self.show_sync(ui, view);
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
