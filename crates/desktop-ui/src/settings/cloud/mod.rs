mod disclosure;
mod review;
mod surface;

use crate::{
    actions::Field,
    locale::Language,
    shell::{Page, Workspace},
    widgets::*,
};
use gpui::{prelude::*, *};
use openless_core::{BackendEventKind as Event, OpenLessBackend, cloud_sync_e2ee::*};
use std::{
    collections::BTreeMap,
    sync::{Arc, LazyLock},
};

static REASONS: LazyLock<BTreeMap<String, String>> = LazyLock::new(|| {
    serde_json::from_str(include_str!("../../../assets/sync-errors.json"))
        .expect("sync catalog")
});
fn error_message(lang: Language, reason: &str) -> SharedString {
    let key = REASONS.get(reason).map_or("unknown", String::as_str);
    lang.t(&format!("cloudSyncE2ee.errors.{key}"))
}
type Status = EncryptedSyncStatus;

#[derive(Default)]
pub(super) struct Cloud {
    prompt: disclosure::Prompt,
    epoch: u64,
    marketplace: Option<bool>,
    market_loading: bool,
    busy: bool,
    working: Option<String>,
    next: Option<Pending>,
    checked: bool,
    remember: bool,
    error: Option<SharedString>,
    review: Option<review::Review>,
}

#[derive(Clone, Copy, PartialEq, Eq)]
enum Intent {
    Enable,
    Unlock,
    Restore,
}
struct Pending {
    scope: Scope,
    sheet: Sheet,
}
enum Sheet {
    Create(String),
    Unlock(Intent),
    Review(Box<RestorePreview>, bool),
    Password,
}
#[derive(Clone, PartialEq, Eq)]
struct Scope {
    origin: String,
    account: Option<String>,
    vault: Option<String>,
}
impl Scope {
    fn new(status: &Status) -> Self {
        Self {
            origin: status.service_origin.clone(),
            account: status.account.as_ref().map(|v| v.github_id.clone()),
            vault: status.vault_id.clone(),
        }
    }
    fn consent(self) -> ConsentScope {
        ConsentScope {
            service_origin: self.origin,
            account_id: self.account,
            vault_id: self.vault,
        }
    }
    fn check(&self, core: &OpenLessBackend) -> anyhow::Result<Status> {
        let current = core.cloud_sync_e2ee_status()?;
        anyhow::ensure!(Self::new(&current) == *self, "account_changed");
        Ok(current)
    }
}
enum Operation {
    Prepare(Intent),
    Create {
        revision: String,
        password: String,
        confirmation: String,
        remember: bool,
    },
    Unlock {
        password: String,
        remember: bool,
        intent: Intent,
    },
    Change {
        current: String,
        password: String,
        confirmation: String,
        remember: bool,
    },
    Lock,
    Sync,
    Disable,
    Logout,
    Remove {
        vault: String,
        revision: String,
    },
    Apply {
        preview: String,
        mode: RestoreMode,
        choices: Vec<SyncConflictChoice>,
        enable: bool,
    },
    Server {
        origin: Option<String>,
        token: String,
    },
}
async fn preview(core: &OpenLessBackend, status: &Status, enable: bool) -> anyhow::Result<Pending> {
    let revision = status
        .remote_revision
        .clone()
        .ok_or_else(|| anyhow::anyhow!("stale_preview"))?;
    let view = core.cloud_sync_e2ee_preview_restore(revision).await?;
    let current = Scope::new(status).check(core)?;
    anyhow::ensure!(review::matches(&current, &view), "stale_preview");
    Ok(Pending {
        scope: Scope::new(status),
        sheet: Sheet::Review(Box::new(view), enable),
    })
}
async fn prepare(
    core: &OpenLessBackend,
    scope: Scope,
    intent: Intent,
) -> anyhow::Result<Option<Pending>> {
    let setup = core
        .cloud_sync_e2ee_prepare_enable(CONSENT_VERSION.into(), Some(scope.consent()))
        .await?;
    let status = setup.status;
    let scope = Scope::new(&status);
    match setup.next_step {
        EnableStep::Create => {
            anyhow::ensure!(
                intent == Intent::Enable && status.has_cloud_snapshot == Some(false),
                "invalid_response"
            );
            let revision = status
                .remote_revision
                .ok_or_else(|| anyhow::anyhow!("invalid_response"))?;
            Ok(Some(Pending {
                scope,
                sheet: Sheet::Create(revision),
            }))
        }
        EnableStep::Unlock => Ok(Some(Pending {
            scope,
            sheet: Sheet::Unlock(intent),
        })),
        EnableStep::RestoreReview => Ok(Some(
            preview(core, &status, intent == Intent::Enable).await?,
        )),
        EnableStep::Ready if intent == Intent::Restore => {
            Ok(Some(preview(core, &status, false).await?))
        }
        EnableStep::Ready => {
            if intent == Intent::Enable && !status.enabled {
                Scope::new(&status).check(core)?;
                core.cloud_sync_e2ee_set_enabled(true).await?;
            }
            Ok(None)
        }
    }
}
async fn execute(
    core: Arc<OpenLessBackend>,
    op: Operation,
    scope: Scope,
) -> anyhow::Result<Option<Pending>> {
    scope.check(&core)?;
    let status = match op {
        Operation::Prepare(intent) => return prepare(&core, scope, intent).await,
        Operation::Create {
            revision,
            password,
            confirmation,
            remember,
        } => {
            core.cloud_sync_e2ee_create(
                password,
                confirmation,
                remember,
                CONSENT_VERSION.into(),
                revision,
            )
            .await?
        }
        Operation::Unlock {
            password,
            remember,
            intent,
        } => {
            let status = core.cloud_sync_e2ee_unlock(password, remember).await?;
            return prepare(&core, Scope::new(&status), intent).await;
        }
        Operation::Change {
            current,
            password,
            confirmation,
            remember,
        } => {
            core.cloud_sync_e2ee_change_password(current, password, confirmation, remember)
                .await?
        }
        Operation::Lock => core.cloud_sync_e2ee_lock().await?,
        Operation::Sync => core.cloud_sync_e2ee_sync_now().await?,
        Operation::Disable => core.cloud_sync_e2ee_set_enabled(false).await?,
        Operation::Logout => core.cloud_sync_e2ee_sign_out().await?,
        Operation::Remove { vault, revision } => {
            core.cloud_sync_e2ee_delete_remote(vault, revision, true)
                .await?
        }
        Operation::Apply {
            preview,
            mode,
            choices,
            enable,
        } => {
            let next = core
                .cloud_sync_e2ee_apply_restore(preview, mode, choices)
                .await?;
            if enable && !next.enabled {
                Scope::new(&next).check(&core)?;
                core.cloud_sync_e2ee_set_enabled(true).await?
            } else {
                next
            }
        }
        Operation::Server { origin, token } => {
            let custom = origin.is_some();
            let status = core.cloud_sync_e2ee_configure_server(origin, token).await?;
            if custom {
                core.cloud_sync_e2ee_sign_in_with_token().await?
            } else {
                status
            }
        }
    };
    if status.sync_state == SyncState::Conflict {
        return Ok(Some(preview(&core, &status, false).await?));
    }
    if let Some(error) = status.last_error {
        anyhow::bail!(error.code)
    }
    Ok(None)
}
impl Cloud {
    pub(super) fn leave(&mut self) {
        self.next = None;
        self.review = None;
        self.error = None;
    }
}
impl Workspace {
    pub(super) fn cloud_on_focus(&mut self, cx: &mut Context<Self>) {
        if self.setup_open() || self.settings.cloud.busy || self.settings.cloud.market_loading {
            return;
        }
        self.refresh_cloud(cx);
        let core = self.desktop.core.clone();
        let Ok(status) = core.cloud_sync_e2ee_status() else { return };
        // Metadata inspection is only supported for an existing, older consent.
        // The explicit enable action below still owns consent renewal and all writes.
        if status.consent_version.as_deref().is_none_or(|v| v == CONSENT_VERSION)
            || status.task_id.is_some() || status.account.is_none() {
            return;
        }
        let scope = Scope::new(&status);
        let epoch = self.settings.cloud.epoch;
        self.work(
            cx,
            async move {
                scope.check(&core)?;
                core.cloud_sync_e2ee_refresh_backup_metadata().await?;
                Ok(())
            },
            move |s, _, cx| {
                if epoch == s.settings.cloud.epoch { cx.notify(); }
            },
        );
    }

    pub fn refresh_cloud(&mut self, cx: &mut Context<Self>) {
        let service = self.desktop.core.services().marketplace.clone();
        let state = &mut self.settings.cloud;
        state.epoch += 1;
        state.market_loading = true;
        let epoch = state.epoch;
        cx.notify();
        self.work(
            cx,
            async move { Ok(service.auth_status().await?.signed_in) },
            move |s, result, _| {
                if epoch == s.settings.cloud.epoch {
                    s.settings.cloud.market_loading = false;
                    s.settings.cloud.marketplace = result.ok()
                }
            },
        );
    }
    pub fn sync_event(&mut self, event: &Event, cx: &mut Context<Self>) {
        if matches!(
            event,
            Event::CredentialsChanged(_)
                | Event::PreferencesChanged(_)
                | Event::CloudSyncStateChanged(_)
                | Event::CloudSyncRestoreCompleted(_)
        ) {
            self.schedule_cloud_prompt(cx);
        }
        match event {
            Event::CloudSyncStateChanged(e) => {
                if let Ok(status) = self.desktop.core.cloud_sync_e2ee_status() {
                    let scope = Scope::new(&status);
                    if e.service_origin != scope.origin
                        || e.account_id != scope.account
                        || e.vault_id != scope.vault
                    {
                        return;
                    }
                    self.settings.cloud.working = status.task_id;
                    let on_cloud =
                        self.page == Page::Settings && self.settings.section == "cloudServices";
                    match status.sync_state {
                        SyncState::Ready | SyncState::Disabled | SyncState::Syncing => {
                            self.resolve_notification("cloud-sync-attention", cx);
                        }
                        SyncState::Conflict if !on_cloud => {
                            self.notify_sync_attention(
                                self.t("desktop.syncConflictBody"),
                                cx,
                            );
                        }
                        SyncState::UnlockRequired if !on_cloud => {
                            self.notify_sync_attention(
                                self.t("desktop.syncUnlockRequiredBody"),
                                cx,
                            );
                        }
                        SyncState::Failed | SyncState::OutcomeUnknown | SyncState::RecoveryRequired
                            if !on_cloud =>
                        {
                            let body = status
                                .last_error
                                .as_ref()
                                .map(|err| error_message(self.lang, &err.code))
                                .unwrap_or_else(|| self.t("desktop.syncFailedBody"));
                            self.notify_sync_attention(body, cx);
                        }
                        _ => {}
                    }
                    if self.page == Page::Settings {
                        cx.notify()
                    }
                }
            }
            Event::CloudSyncConflictDetected(e) => {
                if self.page == Page::Settings && self.settings.section == "cloudServices" {
                    if !self.has_dialog()
                        && !self.settings.cloud.busy
                        && let Ok(status) = self.desktop.core.cloud_sync_e2ee_status()
                        && status.service_origin == e.service_origin
                        && status.vault_id.as_deref() == Some(&e.vault_id)
                        && status
                            .account
                            .as_ref()
                            .is_some_and(|a| a.github_id == e.account_id)
                        && review::matches(&status, &e.preview)
                    {
                        self.settings.cloud.next = Some(Pending {
                            scope: Scope::new(&status),
                            sheet: Sheet::Review(Box::new(e.preview.clone()), false),
                        });
                        cx.notify()
                    }
                } else {
                    self.notify_sync_attention(self.t("desktop.syncConflictBody"), cx);
                }
            }
            Event::CloudSyncRestoreCompleted(_) => {
                self.refresh_tray_devices(cx);
                self.refresh_channels(cx);
                if matches!(self.page, Page::Vocab | Page::Corrections) {
                    self.refresh_vocabulary(cx)
                }
            }
            _ => {}
        }
    }
    fn cloud_operation(&mut self, op: Operation, scope: Scope, cx: &mut Context<Self>) {
        if self.settings.cloud.busy {
            return;
        }
        let modal = self.has_dialog().then(|| self.modal_id());
        self.dialog_busy(true);
        self.settings.cloud.busy = true;
        self.settings.cloud.error = None;
        let core = self.desktop.core.clone();
        let apply = matches!(op, Operation::Apply { .. });
        let sync_op = matches!(op, Operation::Sync);
        let logout = matches!(op, Operation::Logout);
        let progress_id = (sync_op || apply)
            .then(|| self.start_progress_toast(self.t("desktop.syncingProgress"), cx));
        self.work(cx, execute(core, op, scope), move |s, result, cx| {
            s.settings.cloud.busy = false;
            s.settings.cloud.working = s
                .desktop
                .core
                .cloud_sync_e2ee_status()
                .ok()
                .and_then(|status| status.task_id);
            let owner = modal.is_some_and(|id| s.modal_id() == id && s.has_dialog());
            match result {
                Ok(next) => {
                    if owner {
                        s.confirmed(cx)
                    }
                    s.settings.cloud.review = None;
                    s.resolve_notification("cloud-sync-attention", cx);
                    if next.is_none() {
                        if apply {
                            s.reload(cx)
                        }
                        if logout {
                            s.edit("/marketplaceDevLogin", "", cx)
                        }
                        if s.settings.cloud.working.is_none() {
                            let done_msg = s.t(if apply {
                                "cloudSyncE2ee.restored"
                            } else if sync_op {
                                "cloudSyncE2ee.synced"
                            } else {
                                "cloudSyncE2ee.done"
                            });
                            let on_cloud = s.page == Page::Settings
                                && s.settings.section == "cloudServices";
                            let morphed = progress_id.is_some_and(|pid| {
                                s.finish_progress_toast(
                                    pid,
                                    done_msg.clone(),
                                    crate::toast::ToastTone::Done,
                                    None,
                                    cx,
                                )
                            });
                            if !morphed {
                                if on_cloud {
                                    s.toast(done_msg, false, cx);
                                } else {
                                    let spec = crate::notifications::NotificationSpec::new(
                                        done_msg,
                                        SharedString::default(),
                                        crate::notifications::NotifKind::Sync,
                                    );
                                    s.notify(spec, cx);
                                }
                            }
                        }
                    } else if let Some(pid) = progress_id {
                        let _ = s.finish_progress_toast(
                            pid,
                            s.t("cloudSyncE2ee.done"),
                            crate::toast::ToastTone::Done,
                            None,
                            cx,
                        );
                    }
                    if next.is_some() && owner && s.page != Page::Settings {
                        s.open_settings("cloudServices", "", cx);
                    }
                    if s.page == Page::Settings && s.settings.section == "cloudServices" {
                        s.settings.cloud.next = next;
                    }
                    s.refresh_cloud(cx);
                }
                Err(error) => {
                    let key =
                        if let Some(reason) = error.downcast_ref::<openless_core::BackendError>() {
                            reason
                                .details
                                .as_ref()
                                .and_then(|v| v["reason"].as_str())
                                .unwrap_or(&reason.message)
                                .to_owned()
                        } else {
                            error.to_string()
                        };
                    let label = error_message(s.lang, &key);
                    if let Some(pid) = progress_id {
                        let _ = s.finish_progress_toast(
                            pid,
                            label.clone(),
                            if key == "cancelled" {
                                crate::toast::ToastTone::Done
                            } else {
                                crate::toast::ToastTone::Error
                            },
                            None,
                            cx,
                        );
                    }
                    if owner {
                        s.problem(label, cx)
                    } else if key == "cancelled" {
                        if progress_id.is_none() {
                            s.toast(label, false, cx)
                        }
                    } else {
                        let on_cloud = s.page == Page::Settings
                            && matches!(
                                s.settings.section,
                                "cloudServices" | "advanced"
                            );
                        s.settings.cloud.error = Some(label.clone());
                        if !on_cloud {
                            s.notify_sync_attention(label, cx);
                        }
                    }
                }
            }
        });
        cx.notify()
    }

    fn notify_sync_attention(&mut self, body: SharedString, cx: &mut Context<Self>) {
        let spec = crate::notifications::NotificationSpec::new(
            self.t("desktop.syncNeedsAttentionTitle"),
            body,
            crate::notifications::NotifKind::Sync,
        )
        .key("cloud-sync-attention")
        .decision()
        .action(crate::notifications::NotifAction::primary(
            self.t("desktop.openCloudSync"),
            std::rc::Rc::new(|s, _, cx| s.open_settings("cloudServices", "", cx)),
        ));
        self.notify(spec, cx);
    }
    fn cancel_sync(&mut self, cx: &mut Context<Self>) {
        if let Ok(snapshot) = self.desktop.core.cloud_sync_e2ee_status()
            && let Some(id) = snapshot.task_id
        {
            match self.desktop.core.cloud_sync_e2ee_cancel(id) {
                Ok(_) => self.toast(self.t("cloudSyncE2ee.cancelRequested"), false, cx),
                Err(e) => self.toast(error_message(self.lang, &e.message), true, cx),
            }
        }
    }
    fn open_sync_step(&mut self, intent: Intent, w: &mut Window, cx: &mut Context<Self>) {
        let Ok(status) = self.desktop.core.cloud_sync_e2ee_status() else {
            return;
        };
        let scope = Scope::new(&status);
        if status.consent_version.as_deref() == Some(CONSENT_VERSION) {
            self.cloud_operation(Operation::Prepare(intent), scope, cx);
            return;
        }
        self.sync_disclosure(intent, scope, status.enabled, w, cx)
    }
    fn review_check(&self, key: &'static str, cx: &Context<Self>) -> Stateful<Div> {
        let p = self.p;
        row()
            .id("acknowledge")
            .p(dp(12.))
            .gap(dp(12.))
            .rounded(radius::inner(radius::DIALOG, 20.))
            .cursor_pointer()
            .hover(move |d| d.bg(p.card))
            .child(p.check(self.settings.cloud.checked))
            .child(paragraph(self.t(key), 13., p.text).flex_1())
            .on_press(self.click(cx, move |s, _, cx| {
                if s.settings.cloud.busy {
                    return;
                }
                s.settings.cloud.checked = !s.settings.cloud.checked;
                if key == "cloudSyncE2ee.restoreCheck" {
                    s.refresh_review(cx)
                } else {
                    s.dialog_options(
                        580.,
                        key == "cloudSyncE2ee.deleteCheck",
                        s.settings.cloud.checked,
                    )
                }
                cx.notify()
            }))
    }
}
