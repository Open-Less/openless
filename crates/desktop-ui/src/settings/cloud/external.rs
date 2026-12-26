//! Desktop state and commands for a user-selected encrypted object store.
mod card;
mod configuration;
mod review;
#[cfg(test)]
mod tests;

use super::{REASONS, Status, backend_error_key, error_message};
use crate::{
    actions::Field,
    locale::Language,
    shell::{Page, Workspace},
    widgets::*,
};
use gpui::{prelude::*, *};
use gpui_component::Disableable;
use openless_core::{
    OpenLessBackend,
    cloud_sync_e2ee::{
        ExternalChoice, ExternalConflict, ExternalSyncConfig, ExternalSyncProvider,
        ExternalSyncStatus, SyncState,
    },
};
use std::{collections::BTreeMap, rc::Rc, sync::Arc};

const PROVIDERS: [ExternalSyncProvider; 4] = [
    ExternalSyncProvider::WebDav,
    ExternalSyncProvider::S3,
    ExternalSyncProvider::GitHub,
    ExternalSyncProvider::Azure,
];

const EXTERNAL_NOTIF_KEY: &str = "cloud-sync-external-attention";
const REVIEW_PAGE_SIZE: usize = 10;
const REVIEW_WIDTH: f32 = 640.;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum ExternalActiveOp {
    Configure { update_credentials: bool },
    Unlock,
    SyncNow,
    Resolve,
    SetEnabled(bool),
    Disconnect,
}

#[derive(Default)]
pub(super) struct External {
    status: Option<ExternalSyncStatus>,
    pub(super) loaded: bool,
    loading: bool,
    status_epoch: u64,
    op_seq: u64,
    pub(super) op_busy: bool,
    active_op: Option<ExternalActiveOp>,
    pause_seq: u64,
    pause_pending: bool,
    pause_commit_seq: u64,
    pause_op_error: Option<SharedString>,
    op_error: Option<SharedString>,
    selected_provider: Option<ExternalSyncProvider>,
    consent_checked: bool,
    consent_given: bool,
    remember: bool,
    review_token: Option<String>,
    review_conflicts: Vec<ExternalConflict>,
    review_choices: BTreeMap<String, ExternalChoice>,
    review_choice: Option<ExternalChoice>,
    review_checked: bool,
    review_page: usize,
    review_stale: bool,
    review_modal_id: Option<u64>,
    last_notified: Option<(Option<String>, Option<String>)>,
}

impl External {
    pub(super) fn is_configured(&self) -> bool {
        self.status.as_ref().is_some_and(|s| s.provider.is_some())
    }

    pub(super) fn is_busy(&self) -> bool {
        self.op_busy || self.pause_pending
    }

    fn is_disconnecting(&self) -> bool {
        self.op_busy && matches!(self.active_op, Some(ExternalActiveOp::Disconnect))
    }

    fn can_request_pause(&self) -> bool {
        self.status
            .as_ref()
            .is_some_and(|s| s.provider.is_some() && s.enabled)
            && !self.pause_pending
            && !self.is_disconnecting()
    }

    pub(super) fn leave(&mut self) {
        self.op_error = None;
        self.selected_provider = None;
        self.reset_dialog_flags();
    }

    fn reset_dialog_flags(&mut self) {
        self.consent_checked = false;
        self.consent_given = false;
        self.remember = false;
        self.review_token = None;
        self.review_conflicts.clear();
        self.review_choices.clear();
        self.review_choice = None;
        self.review_checked = false;
        self.review_page = 0;
        self.review_stale = false;
        self.review_modal_id = None;
    }

    fn begin_review(&mut self, token: String, conflicts: Vec<ExternalConflict>) {
        self.review_token = Some(token);
        self.review_conflicts = conflicts;
        self.review_choices.clear();
        self.review_choice = None;
        self.review_checked = false;
        self.review_page = 0;
        self.review_stale = !conflicts_list_valid(&self.review_conflicts);
        self.review_modal_id = None;
    }

    fn invalidate_review(&mut self) {
        self.review_choices.clear();
        self.review_choice = None;
        self.review_checked = false;
        self.review_page = 0;
        self.review_stale = true;
    }

    fn set_item_choice(&mut self, id: &str, side: ExternalChoice) -> bool {
        if self.review_stale || id.is_empty() || !self.review_conflicts.iter().any(|c| c.id == id) {
            return false;
        }
        self.review_choices.insert(id.to_owned(), side);
        self.review_checked = false;
        true
    }

    fn fill_all_choices(&mut self, side: ExternalChoice) -> bool {
        if self.review_stale || self.review_conflicts.is_empty() {
            return false;
        }
        if !conflicts_list_valid(&self.review_conflicts) {
            self.invalidate_review();
            return false;
        }
        self.review_choices = self
            .review_conflicts
            .iter()
            .map(|item| (item.id.clone(), side))
            .collect();
        self.review_checked = false;
        true
    }

    fn review_complete(&self) -> bool {
        if self.review_conflicts.is_empty() {
            self.review_choice.is_some()
        } else {
            validate_resolve_choices(&self.review_conflicts, &self.review_choices).is_ok()
        }
    }

    fn review_can_submit(&self) -> bool {
        !self.is_busy() && !self.review_stale && self.review_checked && self.review_complete()
    }

    fn clamped_review_page(&self) -> usize {
        let pages = self.review_conflicts.len().div_ceil(REVIEW_PAGE_SIZE);
        if pages == 0 {
            0
        } else {
            self.review_page.min(pages - 1)
        }
    }

    fn begin_poll(&mut self) -> u64 {
        self.status_epoch += 1;
        self.loading = true;
        self.status_epoch
    }

    fn accept_poll(&mut self, epoch: u64) -> bool {
        if epoch != self.status_epoch {
            return false;
        }
        self.loading = false;
        true
    }

    fn begin_op(&mut self, kind: ExternalActiveOp) -> (u64, u64) {
        self.op_seq += 1;
        self.op_busy = true;
        self.active_op = Some(kind);
        self.op_error = None;
        self.pause_op_error = None;
        (self.op_seq, self.pause_commit_seq)
    }

    /// Returns `None` if superseded by a newer op, or `Some(superseded_by_pause)`
    /// when a pause committed while this op was in flight.
    fn finish_op(&mut self, seq: u64, pause_commit_at_start: u64) -> Option<bool> {
        if seq != self.op_seq {
            return None;
        }
        self.op_busy = false;
        self.active_op = None;
        // Invalidate any status poll started before this authoritative op result arrived.
        self.status_epoch += 1;
        self.loading = false;
        Some(self.pause_commit_seq > pause_commit_at_start)
    }

    fn begin_pause(&mut self) -> u64 {
        self.pause_seq += 1;
        self.pause_pending = true;
        if !self.op_busy {
            self.op_error = None;
        }
        self.pause_op_error = None;
        // Invalidate any status poll started before pause was requested.
        self.status_epoch += 1;
        self.loading = false;
        self.pause_seq
    }

    fn finish_pause(&mut self, seq: u64, committed: bool) -> bool {
        if seq != self.pause_seq {
            return false;
        }
        self.pause_pending = false;
        if committed {
            self.pause_commit_seq += 1;
        }
        // Invalidate any status poll started before this pause result arrived.
        self.status_epoch += 1;
        self.loading = false;
        true
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum ExternalStateKind {
    NotConfigured,
    Pausing,
    Busy,
    Locked,
    Review,
    Paused,
    Error,
    Ready,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
struct ExternalActions {
    state: ExternalStateKind,
    can_sync_now: bool,
    can_pause: bool,
    can_resume: bool,
    can_update_credentials: bool,
    can_unlock: bool,
    can_review: bool,
    can_disconnect: bool,
}

fn is_official_active(status: Option<&Status>) -> bool {
    status.is_some_and(|s| s.enabled || s.sync_state == SyncState::Syncing || s.task_id.is_some())
}

fn can_configure_external(official_active: bool, external_configured: bool, busy: bool) -> bool {
    !official_active && !external_configured && !busy
}

fn external_actions(
    status: &ExternalSyncStatus,
    official_active: bool,
    op_busy: bool,
    pause_pending: bool,
    disconnect_in_flight: bool,
) -> ExternalActions {
    if status.provider.is_none() {
        return ExternalActions {
            state: ExternalStateKind::NotConfigured,
            can_sync_now: false,
            can_pause: false,
            can_resume: false,
            can_update_credentials: false,
            can_unlock: false,
            can_review: false,
            can_disconnect: false,
        };
    }
    let busy = op_busy || pause_pending || status.busy;
    let has_review = status.review.is_some();
    let has_error = status.error.is_some();
    let state = if pause_pending {
        ExternalStateKind::Pausing
    } else if busy {
        ExternalStateKind::Busy
    } else if !status.enabled {
        ExternalStateKind::Paused
    } else if status.locked {
        ExternalStateKind::Locked
    } else if has_review {
        ExternalStateKind::Review
    } else if has_error {
        ExternalStateKind::Error
    } else {
        ExternalStateKind::Ready
    };
    ExternalActions {
        state,
        can_sync_now: !busy && status.enabled && !status.locked && !has_review,
        // Core queues setEnabled(false) behind the active transfer after registering stop.
        can_pause: status.enabled && !pause_pending && !disconnect_in_flight,
        can_resume: !busy && !status.enabled && !official_active,
        can_update_credentials: !busy && !status.enabled && !official_active,
        can_unlock: !busy && status.locked,
        // Never ignore lock when a review token is present.
        can_review: !busy && !status.locked && has_review,
        can_disconnect: !busy,
    }
}

fn provider_name_key(provider: ExternalSyncProvider) -> &'static str {
    match provider {
        ExternalSyncProvider::WebDav => "desktop.extSyncProviderWebDav",
        ExternalSyncProvider::S3 => "desktop.extSyncProviderS3",
        ExternalSyncProvider::GitHub => "desktop.extSyncProviderGitHub",
        ExternalSyncProvider::Azure => "desktop.extSyncProviderAzure",
    }
}

fn provider_hint_key(provider: ExternalSyncProvider) -> &'static str {
    match provider {
        ExternalSyncProvider::WebDav => "desktop.extSyncProviderHintWebDav",
        ExternalSyncProvider::S3 => "desktop.extSyncProviderHintS3",
        ExternalSyncProvider::GitHub => "desktop.extSyncProviderHintGitHub",
        ExternalSyncProvider::Azure => "desktop.extSyncProviderHintAzure",
    }
}

fn provider_id(provider: ExternalSyncProvider) -> &'static str {
    match provider {
        ExternalSyncProvider::WebDav => "ext-sync-provider-webdav",
        ExternalSyncProvider::S3 => "ext-sync-provider-s3",
        ExternalSyncProvider::GitHub => "ext-sync-provider-github",
        ExternalSyncProvider::Azure => "ext-sync-provider-azure",
    }
}

fn conflicts_list_valid(conflicts: &[ExternalConflict]) -> bool {
    let mut seen = std::collections::BTreeSet::new();
    conflicts
        .iter()
        .all(|item| !item.id.is_empty() && seen.insert(item.id.as_str()))
}

fn review_matches(status: &ExternalSyncStatus, token: &str, snapshot: &[ExternalConflict]) -> bool {
    !status.locked
        && status.review.as_deref() == Some(token)
        && conflicts_list_valid(&status.conflicts)
        && status.conflicts == snapshot
}

fn validate_resolve_choices(
    conflicts: &[ExternalConflict],
    choices: &BTreeMap<String, ExternalChoice>,
) -> Result<(), &'static str> {
    if conflicts.is_empty() || !conflicts_list_valid(conflicts) {
        return Err("stale_review");
    }
    let expected: std::collections::BTreeSet<&str> =
        conflicts.iter().map(|item| item.id.as_str()).collect();
    if choices.keys().any(|id| !expected.contains(id.as_str())) {
        return Err("stale_review");
    }
    if expected.iter().any(|id| !choices.contains_key(*id)) {
        return Err("sync_conflict_choice_required");
    }
    Ok(())
}

fn conflict_counts(
    conflicts: &[ExternalConflict],
    choices: &BTreeMap<String, ExternalChoice>,
) -> (usize, usize, usize) {
    let mut local = 0usize;
    let mut remote = 0usize;
    for item in conflicts {
        match choices.get(&item.id) {
            Some(ExternalChoice::Local) => local += 1,
            Some(ExternalChoice::Remote) => remote += 1,
            None => {}
        }
    }
    (local + remote, local, remote)
}

/// Allowlisted category mapping — never displays raw `kind` strings.
fn conflict_category_key(kind: &str) -> &'static str {
    match kind {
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

/// Allowlisted reason mapping — never displays raw `reason` strings.
fn conflict_reason_key(reason: &str) -> &'static str {
    match reason {
        "both_modified" => "cloudSyncE2ee.conflictReasons.both_modified",
        "delete_modify" => "cloudSyncE2ee.conflictReasons.delete_modify",
        "no_common_baseline" => "cloudSyncE2ee.conflictReasons.no_common_baseline",
        _ => "cloudSyncE2ee.conflictReasons.other",
    }
}

fn format_conflict_time_in_tz(ms: Option<i64>, tz: jiff::tz::TimeZone) -> Option<String> {
    let ms = ms?;
    if ms <= 0 {
        return None;
    }
    let ts = jiff::Timestamp::from_millisecond(ms).ok()?;
    Some(
        ts.to_zoned_datetime(tz)
            .strftime("%Y-%m-%d %H:%M")
            .to_string(),
    )
}

fn conflict_time_display(
    lang: Language,
    item: &ExternalConflict,
    side: ExternalChoice,
    tz: jiff::tz::TimeZone,
) -> SharedString {
    if item.sensitive {
        return lang.t("desktop.extSyncTimeUnknown");
    }
    let raw = match side {
        ExternalChoice::Local => item.local_ms,
        ExternalChoice::Remote => item.remote_ms,
    };
    let key = match side {
        ExternalChoice::Local => "desktop.extSyncTimeLocal",
        ExternalChoice::Remote => "desktop.extSyncTimeRemote",
    };
    match format_conflict_time_in_tz(raw, tz) {
        Some(time) => lang.fmt(key, &[("time", time)]),
        None => lang.t("desktop.extSyncTimeUnknown"),
    }
}

fn state_label_key(state: ExternalStateKind) -> &'static str {
    match state {
        ExternalStateKind::NotConfigured => "desktop.extSyncStateNotConfigured",
        ExternalStateKind::Pausing => "desktop.extSyncStatePausing",
        ExternalStateKind::Busy => "desktop.extSyncStateBusy",
        ExternalStateKind::Locked => "desktop.extSyncStateLocked",
        ExternalStateKind::Review => "desktop.extSyncStateReview",
        ExternalStateKind::Paused => "desktop.extSyncStatePaused",
        ExternalStateKind::Error => "desktop.extSyncStateError",
        ExternalStateKind::Ready => "desktop.extSyncStateReady",
    }
}

/// Shared sync error mapping: reuses `assets/sync-errors.json` (`cloudSyncE2ee.errors.*`)
/// and only supplies concise `desktop.extSync*` copy for external-specific codes.
fn external_error_key(reason: &str) -> Option<&'static str> {
    if REASONS.contains_key(reason) {
        return None;
    }
    Some(match reason {
        "official_sync_enabled" | "official_sync_active" | "official_enabled" => {
            "desktop.extSyncOfficialActiveHint"
        }
        "external_sync_enabled" | "external_sync_active" | "external_configured" => {
            "desktop.extSyncOfficialBlockedHint"
        }
        "external_not_configured" | "not_configured" => "desktop.extSyncErrNotConfigured",
        "invalid_config" | "invalid_external_config" | "invalid_endpoint" => {
            "desktop.extSyncErrInvalidConfig"
        }
        "unsafe_target" | "unsafe" => "desktop.extSyncErrUnsafeTarget",
        "private_repo_required" => "desktop.extSyncErrPrivateRepo",
        "unauthorized" | "forbidden" => "desktop.extSyncErrUnauthorized",
        "not_found" => "desktop.extSyncErrNotFound",
        "stale_review" | "review_required" => "desktop.extSyncErrStaleReview",
        "invalid_sas" => "desktop.extSyncErrInvalidSas",
        _ => return None,
    })
}

pub(super) fn external_error_message(lang: Language, reason: &str) -> SharedString {
    if let Some(key) = external_error_key(reason) {
        lang.t(key)
    } else {
        error_message(lang, reason)
    }
}

enum ExternalOp {
    Configure {
        config: ExternalSyncConfig,
        password: String,
        remember: bool,
        consent: bool,
        update_credentials: bool,
    },
    Unlock {
        password: String,
        remember: bool,
    },
    SyncNow,
    Resolve {
        review: String,
        choice: ExternalChoice,
    },
    ResolveItems {
        review: String,
        choices: BTreeMap<String, ExternalChoice>,
    },
    SetEnabled(bool),
    Disconnect,
}

impl ExternalOp {
    fn active_kind(&self) -> ExternalActiveOp {
        match self {
            Self::Configure {
                update_credentials, ..
            } => ExternalActiveOp::Configure {
                update_credentials: *update_credentials,
            },
            Self::Unlock { .. } => ExternalActiveOp::Unlock,
            Self::SyncNow => ExternalActiveOp::SyncNow,
            Self::Resolve { .. } | Self::ResolveItems { .. } => ExternalActiveOp::Resolve,
            Self::SetEnabled(enabled) => ExternalActiveOp::SetEnabled(*enabled),
            Self::Disconnect => ExternalActiveOp::Disconnect,
        }
    }

    fn success_key(&self) -> &'static str {
        match self {
            Self::Configure {
                update_credentials: true,
                ..
            } => "desktop.extSyncCredentialsUpdatedToast",
            Self::Configure {
                update_credentials: false,
                ..
            } => "desktop.extSyncConfiguredToast",
            Self::Unlock { .. } => "desktop.extSyncUnlockedToast",
            Self::SyncNow => "desktop.extSyncSynced",
            Self::Resolve { .. } | Self::ResolveItems { .. } => "desktop.extSyncResolvedToast",
            Self::SetEnabled(true) => "desktop.extSyncResumedToast",
            Self::SetEnabled(false) => "desktop.extSyncPausedToast",
            Self::Disconnect => "desktop.extSyncDisconnectedToast",
        }
    }

    fn shows_progress(&self) -> bool {
        matches!(
            self,
            Self::Configure { .. }
                | Self::SyncNow
                | Self::Resolve { .. }
                | Self::ResolveItems { .. }
        )
    }
}

async fn execute_external(
    core: Arc<OpenLessBackend>,
    op: ExternalOp,
) -> anyhow::Result<ExternalSyncStatus> {
    match op {
        ExternalOp::Configure {
            config,
            password,
            remember,
            consent,
            update_credentials,
        } => {
            if !consent {
                anyhow::bail!("consent_required");
            }
            if let Ok(official) = core.cloud_sync_e2ee_status()
                && is_official_active(Some(&official))
            {
                anyhow::bail!("official_sync_enabled");
            }
            if update_credentials {
                Ok(core
                    .cloud_sync_external_update_credentials(config, password, remember, consent)
                    .await?)
            } else {
                Ok(core
                    .cloud_sync_external_configure(config, password, remember, consent)
                    .await?)
            }
        }
        ExternalOp::Unlock { password, remember } => {
            Ok(core.cloud_sync_external_unlock(password, remember).await?)
        }
        ExternalOp::SyncNow => Ok(core.cloud_sync_external_sync_now().await?),
        ExternalOp::Resolve { review, choice } => {
            let live = core.cloud_sync_external_status()?;
            anyhow::ensure!(!live.locked, "unlock_required");
            anyhow::ensure!(
                live.review.as_deref() == Some(review.as_str()),
                "stale_review"
            );
            anyhow::ensure!(live.conflicts.is_empty(), "stale_review");
            Ok(core.cloud_sync_external_resolve(review, choice).await?)
        }
        ExternalOp::ResolveItems { review, choices } => {
            let live = core.cloud_sync_external_status()?;
            anyhow::ensure!(!live.locked, "unlock_required");
            anyhow::ensure!(
                live.review.as_deref() == Some(review.as_str()),
                "stale_review"
            );
            if let Err(code) = validate_resolve_choices(&live.conflicts, &choices) {
                anyhow::bail!(code);
            }
            Ok(core
                .cloud_sync_external_resolve_items(review, choices)
                .await?)
        }
        ExternalOp::SetEnabled(enabled) => {
            if enabled
                && let Ok(official) = core.cloud_sync_e2ee_status()
                && is_official_active(Some(&official))
            {
                anyhow::bail!("official_sync_enabled");
            }
            Ok(core.cloud_sync_external_set_enabled(enabled).await?)
        }
        ExternalOp::Disconnect => Ok(core.cloud_sync_external_disconnect().await?),
    }
}

impl Workspace {
    /// Non-blocking refresh of secret-free external sync status.
    /// Guarded by a monotonic epoch so stale polls cannot overwrite newer status or op results.
    pub(super) fn refresh_external(&mut self, cx: &mut Context<Self>) {
        let core = self.desktop.core.clone();
        let epoch = self.settings.cloud.external.begin_poll();
        self.work(
            cx,
            async move {
                tokio::task::spawn_blocking(move || core.cloud_sync_external_status())
                    .await
                    .map_err(anyhow::Error::from)?
                    .map_err(anyhow::Error::from)
            },
            move |s, result, cx| {
                if !s.settings.cloud.external.accept_poll(epoch) {
                    return;
                }
                match result {
                    Ok(status) => {
                        if !s.settings.cloud.external.loaded {
                            s.settings.cloud.external.op_error = None;
                        }
                        s.apply_external_status(status, cx);
                    }
                    Err(error) => {
                        let key = backend_error_key(&error);
                        s.settings.cloud.external.op_error =
                            Some(external_error_message(s.lang, &key));
                    }
                }
            },
        );
    }

    fn apply_external_status(&mut self, status: ExternalSyncStatus, cx: &mut Context<Self>) {
        let on_cloud = self.page == Page::Settings && self.settings.section == "cloudServices";
        let attention = if status.provider.is_some() {
            if status.review.is_some() && !status.locked {
                Some((status.review.clone(), None))
            } else if status.error.is_some() {
                Some((None, status.error.clone()))
            } else {
                None
            }
        } else {
            None
        };
        if status.provider.is_some() {
            self.settings.cloud.external.selected_provider = None;
        }
        if let Some(open_token) = self.settings.cloud.external.review_token.clone()
            && !review_matches(
                &status,
                &open_token,
                &self.settings.cloud.external.review_conflicts,
            )
        {
            self.settings.cloud.external.invalidate_review();
            let review_open = self
                .settings
                .cloud
                .external
                .review_modal_id
                .is_some_and(|id| self.has_dialog() && self.modal_id() == id);
            if review_open {
                self.dialog_options(REVIEW_WIDTH, false, false);
            }
        }
        let changed_attention = self.settings.cloud.external.last_notified != attention;
        self.settings.cloud.external.last_notified = attention.clone();
        self.settings.cloud.external.loaded = true;
        self.settings.cloud.external.status = Some(status.clone());
        match attention {
            None if !self.settings.cloud.external.pause_pending => {
                self.resolve_notification(EXTERNAL_NOTIF_KEY, cx)
            }
            Some((Some(_), _))
                if !on_cloud && changed_attention && !self.settings.cloud.external.pause_pending =>
            {
                let body = if status.conflicts.is_empty() {
                    self.t("desktop.extSyncReviewBanner")
                } else {
                    self.lang
                        .count("desktop.extSyncReviewBannerCount", status.conflicts.len())
                };
                self.notify_external_attention(body, cx);
            }
            Some((None, Some(code)))
                if !on_cloud && changed_attention && !self.settings.cloud.external.pause_pending =>
            {
                let body = external_error_message(self.lang, &code);
                self.notify_external_attention(body, cx);
            }
            _ => {}
        }
    }

    fn notify_external_attention(&mut self, body: SharedString, cx: &mut Context<Self>) {
        let spec = crate::notifications::NotificationSpec::new(
            self.t("desktop.syncNeedsAttentionTitle"),
            body,
            crate::notifications::NotifKind::Sync,
        )
        .key(EXTERNAL_NOTIF_KEY)
        .decision()
        .action(crate::notifications::NotifAction::primary(
            self.t("desktop.openCloudSync"),
            Rc::new(|s, _, cx| s.open_settings("cloudServices", "", cx)),
        ));
        self.notify(spec, cx);
    }

    fn run_external_op(&mut self, op: ExternalOp, cx: &mut Context<Self>) {
        if matches!(op, ExternalOp::SetEnabled(false)) {
            if !self.settings.cloud.external.can_request_pause() {
                return;
            }
            let seq = self.settings.cloud.external.begin_pause();
            let core = self.desktop.core.clone();
            self.work(cx, execute_external(core, op), move |s, result, cx| {
                if !s.settings.cloud.external.finish_pause(seq, result.is_ok()) {
                    return;
                }
                match result {
                    Ok(status) => {
                        let preserved_error = s.settings.cloud.external.pause_op_error.take();
                        if let Some(err) = preserved_error {
                            s.settings.cloud.external.op_error = Some(err);
                        } else if !s.settings.cloud.external.op_busy {
                            s.settings.cloud.external.op_error = None;
                        }
                        s.apply_external_status(status.clone(), cx);
                        if let Some(code) = status.error.as_deref() {
                            s.toast(external_error_message(s.lang, code), true, cx);
                        } else {
                            s.toast(s.t("desktop.extSyncPausedToast"), false, cx);
                        }
                    }
                    Err(error) => {
                        let key = backend_error_key(&error);
                        let label = external_error_message(s.lang, &key);
                        if key != "cancelled" {
                            s.settings.cloud.external.op_error = Some(label.clone());
                        }
                        s.toast(label, key != "cancelled", cx);
                        if !s.settings.cloud.external.op_busy {
                            s.refresh_external(cx);
                        }
                    }
                }
            });
            cx.notify();
            return;
        }
        if self.settings.cloud.external.is_busy() {
            return;
        }
        let modal = self.has_dialog().then(|| self.modal_id());
        let done_key = op.success_key();
        let op_kind = op.active_kind();
        let is_disconnect = matches!(op, ExternalOp::Disconnect);
        let is_update_credentials = matches!(
            op,
            ExternalOp::Configure {
                update_credentials: true,
                ..
            }
        );
        let progress_id = op
            .shows_progress()
            .then(|| self.start_progress_toast(self.t("desktop.extSyncProgress"), cx));
        let (seq, pause_commit_at_start) = self.settings.cloud.external.begin_op(op_kind);
        self.dialog_busy(true);
        let core = self.desktop.core.clone();
        self.work(cx, execute_external(core, op), move |s, result, cx| {
            let Some(superseded_by_pause) =
                s.settings.cloud.external.finish_op(seq, pause_commit_at_start)
            else {
                if let Some(pid) = progress_id {
                    let _ = s.finish_progress_toast(
                        pid,
                        s.t("desktop.extSyncProgress"),
                        crate::toast::ToastTone::Done,
                        None,
                        cx,
                    );
                }
                return;
            };
            let pause_still_pending = s.settings.cloud.external.pause_pending;
            let owner = modal.is_some_and(|id| s.modal_id() == id && s.has_dialog());
            match result {
                Ok(status) => {
                    s.settings.cloud.external.reset_dialog_flags();
                    if owner {
                        s.confirmed(cx);
                    }
                    if is_disconnect && !superseded_by_pause {
                        s.settings.cloud.external.selected_provider = None;
                    }
                    if superseded_by_pause {
                        if let Some(code) = status.error.as_deref() {
                            s.settings.cloud.external.op_error =
                                Some(external_error_message(s.lang, code));
                        }
                    } else {
                        if pause_still_pending {
                            if let Some(code) = status.error.as_deref() {
                                s.settings.cloud.external.pause_op_error =
                                    Some(external_error_message(s.lang, code));
                            }
                        } else {
                            s.settings.cloud.external.op_error = None;
                        }
                        s.apply_external_status(status.clone(), cx);
                    }
                    let (msg, tone) = if status.review.is_some()
                        && !status.locked
                        && !superseded_by_pause
                        && !pause_still_pending
                    {
                        let text = if status.conflicts.is_empty() {
                            s.t("desktop.extSyncReviewBanner")
                        } else {
                            s.lang
                                .count("desktop.extSyncReviewBannerCount", status.conflicts.len())
                        };
                        (text, crate::toast::ToastTone::Done)
                    } else if let Some(code) = status.error.as_deref() {
                        (
                            external_error_message(s.lang, code),
                            crate::toast::ToastTone::Error,
                        )
                    } else {
                        (s.t(done_key), crate::toast::ToastTone::Done)
                    };
                    let morphed = progress_id.is_some_and(|pid| {
                        s.finish_progress_toast(pid, msg.clone(), tone, None, cx)
                    });
                    if !morphed {
                        s.toast(msg, matches!(tone, crate::toast::ToastTone::Error), cx);
                    }
                }
                Err(error) => {
                    let key = backend_error_key(&error);
                    let label = if is_update_credentials && key == "external_target_mismatch" {
                        s.t("desktop.extSyncErrTargetMismatch")
                    } else {
                        external_error_message(s.lang, &key)
                    };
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
                    if pause_still_pending && key != "cancelled" {
                        s.settings.cloud.external.pause_op_error = Some(label.clone());
                    }
                    if owner && key != "cancelled" {
                        s.problem(label, cx);
                    } else if key == "cancelled" {
                        if owner {
                            s.confirmed(cx);
                        }
                        if progress_id.is_none() {
                            s.toast(label, false, cx);
                        }
                    } else {
                        if owner {
                            s.confirmed(cx);
                        }
                        s.settings.cloud.external.op_error = Some(label.clone());
                        if progress_id.is_none() {
                            s.toast(label, true, cx);
                        }
                    }
                    if !superseded_by_pause
                        && !pause_still_pending
                        && matches!(
                            key.as_str(),
                            "stale_review"
                                | "unlock_required"
                                | "official_sync_enabled"
                                | "external_sync_enabled"
                                | "external_not_configured"
                        )
                    {
                        if s.settings.cloud.external.review_token.is_some() {
                            s.settings.cloud.external.invalidate_review();
                            if owner {
                                s.dialog_options(REVIEW_WIDTH, false, false);
                            }
                        }
                        s.refresh_external(cx);
                    }
                }
            }
        });
        cx.notify();
    }

    fn open_external_pause(&mut self, w: &mut Window, cx: &mut Context<Self>) {
        if !self.settings.cloud.external.can_request_pause() {
            return;
        }
        let desc_key = if self.settings.cloud.external.is_busy()
            || self
                .settings
                .cloud
                .external
                .status
                .as_ref()
                .is_some_and(|st| st.busy)
        {
            "desktop.extSyncPauseWhileBusyDesc"
        } else {
            "desktop.extSyncPauseDesc"
        };
        self.dialog(
            crate::actions::DialogSpec::new(
                self.t("desktop.extSyncPauseTitle"),
                self.t(desc_key),
                self.t("desktop.extSyncPause"),
            ),
            w,
            cx,
            |s, _, _, cx| {
                s.confirmed(cx);
                s.run_external_op(ExternalOp::SetEnabled(false), cx);
            },
        );
        self.dialog_dismiss_label(self.t("common.cancel"));
        self.dialog_options(480., false, true);
    }

    fn open_external_disconnect(&mut self, w: &mut Window, cx: &mut Context<Self>) {
        if self.settings.cloud.external.is_busy() {
            return;
        }
        self.destructive(
            self.t("desktop.extSyncDisconnectTitle"),
            self.t("desktop.extSyncDisconnectDesc"),
            self.t("desktop.extSyncDisconnect"),
            w,
            cx,
            |s, _, cx| s.run_external_op(ExternalOp::Disconnect, cx),
        );
    }
}
