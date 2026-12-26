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

#[derive(Default)]
pub(super) struct External {
    status: Option<ExternalSyncStatus>,
    pub(super) loaded: bool,
    loading: bool,
    status_epoch: u64,
    op_seq: u64,
    pub(super) op_busy: bool,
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
        if self.review_stale
            || id.is_empty()
            || !self.review_conflicts.iter().any(|c| c.id == id)
        {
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
        !self.op_busy && !self.review_stale && self.review_checked && self.review_complete()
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

    fn begin_op(&mut self) -> u64 {
        self.op_seq += 1;
        self.op_busy = true;
        self.op_error = None;
        self.op_seq
    }

    fn finish_op(&mut self, seq: u64) -> bool {
        if seq != self.op_seq {
            return false;
        }
        self.op_busy = false;
        // Invalidate any status poll started before this authoritative op result arrived.
        self.status_epoch += 1;
        self.loading = false;
        true
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum ExternalStateKind {
    NotConfigured,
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
    can_unlock: bool,
    can_review: bool,
    can_disconnect: bool,
}

fn is_official_active(status: Option<&Status>) -> bool {
    status.is_some_and(|s| {
        s.enabled || s.sync_state == SyncState::Syncing || s.task_id.is_some()
    })
}

fn can_configure_external(
    official_active: bool,
    external_configured: bool,
    op_busy: bool,
) -> bool {
    !official_active && !external_configured && !op_busy
}

fn external_actions(
    status: &ExternalSyncStatus,
    official_active: bool,
    op_busy: bool,
) -> ExternalActions {
    if status.provider.is_none() {
        return ExternalActions {
            state: ExternalStateKind::NotConfigured,
            can_sync_now: false,
            can_pause: false,
            can_resume: false,
            can_unlock: false,
            can_review: false,
            can_disconnect: false,
        };
    }
    let busy = op_busy || status.busy;
    let has_review = status.review.is_some();
    let has_error = status.error.is_some();
    let state = if busy {
        ExternalStateKind::Busy
    } else if status.locked {
        ExternalStateKind::Locked
    } else if has_review {
        ExternalStateKind::Review
    } else if !status.enabled {
        ExternalStateKind::Paused
    } else if has_error {
        ExternalStateKind::Error
    } else {
        ExternalStateKind::Ready
    };
    ExternalActions {
        state,
        can_sync_now: !busy && status.enabled && !status.locked && !has_review,
        can_pause: !busy && status.enabled,
        can_resume: !busy && !status.enabled && !official_active,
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

fn review_matches(
    status: &ExternalSyncStatus,
    token: &str,
    snapshot: &[ExternalConflict],
) -> bool {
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
    Some(ts.to_zoned_datetime(tz).strftime("%Y-%m-%d %H:%M").to_string())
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

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum ValidationError {
    Url,
    Username,
    Secret,
    AccessKey,
    Region,
    SessionToken,
    GitHubPath,
    Branch,
    AzureSas,
    PasswordEmpty,
    PasswordMismatch,
}

impl ValidationError {
    fn message(self, lang: Language) -> SharedString {
        match self {
            Self::Url => lang.t("desktop.extSyncValUrl"),
            Self::Username => lang.t("desktop.extSyncValUsername"),
            Self::Secret => lang.t("desktop.extSyncValSecret"),
            Self::AccessKey => lang.t("desktop.extSyncValAccessKey"),
            Self::Region => lang.t("desktop.extSyncValRegion"),
            Self::SessionToken => lang.t("desktop.extSyncValSessionToken"),
            Self::GitHubPath => lang.t("desktop.extSyncValGitHubPath"),
            Self::Branch => lang.t("desktop.extSyncValBranch"),
            Self::AzureSas => lang.t("desktop.extSyncValAzureSas"),
            Self::PasswordEmpty => lang.t("cloudSyncE2ee.passwordPolicy"),
            Self::PasswordMismatch => error_message(lang, "password_confirmation_mismatch"),
        }
    }
}

fn validate_https_file_url(endpoint: &str) -> bool {
    if endpoint.is_empty()
        || endpoint.len() > 8192
        || endpoint.contains(['\\', '?', '#'])
        || endpoint.chars().any(char::is_control)
        || endpoint.trim() != endpoint
    {
        return false;
    }
    let Some((_, raw)) = endpoint.split_once("://") else {
        return false;
    };
    let Some((authority, path)) = raw.split_once('/') else {
        return false;
    };
    if authority.is_empty()
        || authority.contains('@')
        || path.split('/').any(|part| {
            matches!(
                part.to_ascii_lowercase().as_str(),
                "." | ".." | "%2e" | "%2e." | ".%2e" | "%2e%2e"
            )
        })
    {
        return false;
    }
    let Ok(url) = url::Url::parse(endpoint) else {
        return false;
    };
    url.scheme() == "https"
        && url.has_host()
        && url.username().is_empty()
        && url.password().is_none()
        && url.query().is_none()
        && url.fragment().is_none()
        && !url.path().ends_with('/')
}

fn validate_github_target(endpoint: &str, branch: &str) -> Result<(), ValidationError> {
    if endpoint.is_empty()
        || endpoint.len() > 8192
        || endpoint.contains(['\\', '?', '#'])
        || endpoint.chars().any(char::is_control)
        || endpoint.contains("://")
    {
        return Err(ValidationError::GitHubPath);
    }
    let mut parts = endpoint.split('/');
    let Some(owner) = parts.next() else {
        return Err(ValidationError::GitHubPath);
    };
    let Some(repo) = parts.next() else {
        return Err(ValidationError::GitHubPath);
    };
    let path: Vec<_> = parts.collect();
    if [owner, repo].iter().any(|s| {
        s.is_empty()
            || matches!(*s, "." | "..")
            || !s
                .bytes()
                .all(|b| b.is_ascii_alphanumeric() || b"_-.".contains(&b))
    }) || path.is_empty()
        || path.iter().any(|p| matches!(*p, "" | "." | ".."))
    {
        return Err(ValidationError::GitHubPath);
    }
    if branch.is_empty()
        || branch.starts_with('-')
        || branch.ends_with('.')
        || branch.contains("..")
        || branch.contains("@{")
        || branch.contains(['~', '^', ':', '?', '*', '[', '\\'])
        || branch.chars().any(|c| c.is_control() || c == ' ')
        || branch
            .split('/')
            .any(|s| s.is_empty() || s.starts_with('.') || s.ends_with(".lock"))
    {
        return Err(ValidationError::Branch);
    }
    Ok(())
}

fn validate_azure_sas(secret: &str) -> bool {
    let sas = secret.strip_prefix('?').unwrap_or(secret);
    !sas.is_empty()
        && sas.is_ascii()
        && !sas.contains('#')
        && !sas.bytes().any(|b| b <= 32 || b == 127)
        && sas.split('&').any(|s| s.starts_with("sig=") && s.len() > 4)
        && sas.split('&').all(|s| {
            matches!(
                s.split('=').next(),
                Some(
                    "sv" | "ss"
                        | "srt"
                        | "sp"
                        | "st"
                        | "se"
                        | "sip"
                        | "spr"
                        | "sig"
                        | "sr"
                        | "si"
                        | "skoid"
                        | "sktid"
                        | "skt"
                        | "ske"
                        | "sks"
                        | "skv"
                        | "saoid"
                        | "suoid"
                        | "scid"
                        | "ses"
                )
            )
        })
}

fn validate_passwords(password: &str, confirmation: &str) -> Result<(), ValidationError> {
    if password.is_empty() || confirmation.is_empty() {
        return Err(ValidationError::PasswordEmpty);
    }
    if password != confirmation {
        return Err(ValidationError::PasswordMismatch);
    }
    Ok(())
}

fn build_external_config(
    provider: ExternalSyncProvider,
    values: &[String],
) -> Result<(ExternalSyncConfig, String), ValidationError> {
    let field = |index: usize| values.get(index).map(String::as_str).unwrap_or("");
    let (config, pw_idx) = match provider {
        ExternalSyncProvider::WebDav => {
            let endpoint = field(0).trim();
            let username = field(1).trim();
            let secret = field(2);
            if !validate_https_file_url(endpoint) {
                return Err(ValidationError::Url);
            }
            if username.is_empty() || username.contains(':') {
                return Err(ValidationError::Username);
            }
            if secret.trim().is_empty() {
                return Err(ValidationError::Secret);
            }
            (
                ExternalSyncConfig {
                    provider,
                    endpoint: endpoint.to_owned(),
                    username: username.to_owned(),
                    secret: secret.to_owned(),
                    region: String::new(),
                    branch: String::new(),
                    session_token: String::new(),
                },
                3,
            )
        }
        ExternalSyncProvider::S3 => {
            let endpoint = field(0).trim();
            let username = field(1).trim();
            let secret = field(2).trim();
            let region = field(3).trim();
            let session_token = field(4).trim();
            if !validate_https_file_url(endpoint) {
                return Err(ValidationError::Url);
            }
            if username.is_empty()
                || !username
                    .bytes()
                    .all(|b| b.is_ascii_alphanumeric() || b"-_.".contains(&b))
            {
                return Err(ValidationError::AccessKey);
            }
            if secret.is_empty() {
                return Err(ValidationError::Secret);
            }
            if !region
                .bytes()
                .all(|b| b.is_ascii_alphanumeric() || b == b'-')
            {
                return Err(ValidationError::Region);
            }
            if !session_token.bytes().all(|b| b.is_ascii_graphic()) {
                return Err(ValidationError::SessionToken);
            }
            (
                ExternalSyncConfig {
                    provider,
                    endpoint: endpoint.to_owned(),
                    username: username.to_owned(),
                    secret: secret.to_owned(),
                    region: region.to_owned(),
                    branch: String::new(),
                    session_token: session_token.to_owned(),
                },
                5,
            )
        }
        ExternalSyncProvider::GitHub => {
            let endpoint = field(0).trim();
            let branch = field(1).trim();
            let secret = field(2).trim();
            validate_github_target(endpoint, branch)?;
            if secret.is_empty() {
                return Err(ValidationError::Secret);
            }
            (
                ExternalSyncConfig {
                    provider,
                    endpoint: endpoint.to_owned(),
                    username: String::new(),
                    secret: secret.to_owned(),
                    region: String::new(),
                    branch: branch.to_owned(),
                    session_token: String::new(),
                },
                3,
            )
        }
        ExternalSyncProvider::Azure => {
            let endpoint = field(0).trim();
            let secret = field(1).trim();
            if !validate_https_file_url(endpoint) {
                return Err(ValidationError::Url);
            }
            if !validate_azure_sas(secret) {
                return Err(ValidationError::AzureSas);
            }
            (
                ExternalSyncConfig {
                    provider,
                    endpoint: endpoint.to_owned(),
                    username: String::new(),
                    secret: secret.to_owned(),
                    region: String::new(),
                    branch: String::new(),
                    session_token: String::new(),
                },
                2,
            )
        }
    };
    let password = field(pw_idx);
    let confirmation = field(pw_idx + 1);
    validate_passwords(password, confirmation)?;
    Ok((config, password.to_owned()))
}

fn provider_fields(lang: Language, provider: ExternalSyncProvider) -> Vec<Field> {
    let mut fields = match provider {
        ExternalSyncProvider::WebDav => vec![
            Field::new(lang.t("desktop.extSyncFieldWebDavUrl"), ""),
            Field::new(lang.t("desktop.extSyncFieldUsername"), ""),
            Field::new(lang.t("desktop.extSyncFieldAppPassword"), "").secret(),
        ],
        ExternalSyncProvider::S3 => vec![
            Field::new(lang.t("desktop.extSyncFieldS3Url"), ""),
            Field::new(lang.t("desktop.extSyncFieldAccessKeyId"), ""),
            Field::new(lang.t("desktop.extSyncFieldSecretKey"), "").secret(),
            Field::new(lang.t("desktop.extSyncFieldRegion"), ""),
            Field::new(lang.t("desktop.extSyncFieldSessionToken"), "").secret(),
        ],
        ExternalSyncProvider::GitHub => vec![
            Field::new(lang.t("desktop.extSyncFieldGitHubRepoPath"), ""),
            Field::new(lang.t("desktop.extSyncFieldBranch"), ""),
            Field::new(lang.t("desktop.extSyncFieldGitHubPat"), "").secret(),
        ],
        ExternalSyncProvider::Azure => vec![
            Field::new(lang.t("desktop.extSyncFieldAzureUrl"), ""),
            Field::new(lang.t("desktop.extSyncFieldAzureSas"), "").secret(),
        ],
    };
    fields.push(Field::new(lang.t("desktop.extSyncPassword"), "").secret());
    fields.push(Field::new(lang.t("desktop.extSyncConfirmPassword"), "").secret());
    fields
}

enum ExternalOp {
    Configure {
        config: ExternalSyncConfig,
        password: String,
        remember: bool,
        consent: bool,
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
    fn success_key(&self) -> &'static str {
        match self {
            Self::Configure { .. } => "desktop.extSyncConfiguredToast",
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
        } => {
            if !consent {
                anyhow::bail!("consent_required");
            }
            if let Ok(official) = core.cloud_sync_e2ee_status()
                && is_official_active(Some(&official))
            {
                anyhow::bail!("official_sync_enabled");
            }
            Ok(core
                .cloud_sync_external_configure(config, password, remember, consent)
                .await?)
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
            None => self.resolve_notification(EXTERNAL_NOTIF_KEY, cx),
            Some((Some(_), _)) if !on_cloud && changed_attention => {
                let body = if status.conflicts.is_empty() {
                    self.t("desktop.extSyncReviewBanner")
                } else {
                    self.lang
                        .count("desktop.extSyncReviewBannerCount", status.conflicts.len())
                };
                self.notify_external_attention(body, cx);
            }
            Some((None, Some(code))) if !on_cloud && changed_attention => {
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
        if self.settings.cloud.external.op_busy {
            return;
        }
        let modal = self.has_dialog().then(|| self.modal_id());
        let done_key = op.success_key();
        let is_disconnect = matches!(op, ExternalOp::Disconnect);
        let progress_id = op
            .shows_progress()
            .then(|| self.start_progress_toast(self.t("desktop.extSyncProgress"), cx));
        let seq = self.settings.cloud.external.begin_op();
        self.dialog_busy(true);
        let core = self.desktop.core.clone();
        self.work(cx, execute_external(core, op), move |s, result, cx| {
            if !s.settings.cloud.external.finish_op(seq) {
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
            }
            let owner = modal.is_some_and(|id| s.modal_id() == id && s.has_dialog());
            match result {
                Ok(status) => {
                    s.settings.cloud.external.reset_dialog_flags();
                    if owner {
                        s.confirmed(cx);
                    }
                    if is_disconnect {
                        s.settings.cloud.external.selected_provider = None;
                    }
                    s.settings.cloud.external.op_error = None;
                    s.apply_external_status(status.clone(), cx);
                    let (msg, tone) = if status.review.is_some() && !status.locked {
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
                    let label = external_error_message(s.lang, &key);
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
                        s.settings.cloud.external.op_error = Some(label);
                    }
                    if matches!(
                        key.as_str(),
                        "stale_review"
                            | "unlock_required"
                            | "official_sync_enabled"
                            | "external_sync_enabled"
                            | "external_not_configured"
                    ) {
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

    fn open_external_consent(
        &mut self,
        provider: ExternalSyncProvider,
        w: &mut Window,
        cx: &mut Context<Self>,
    ) {
        if !self.settings.cloud.external.loaded
            || self.settings.cloud.external.op_busy
            || self.settings.cloud.external.is_configured()
        {
            return;
        }
        if self
            .desktop
            .core
            .cloud_sync_e2ee_status()
            .ok()
            .is_some_and(|s| is_official_active(Some(&s)))
        {
            self.toast(self.t("desktop.extSyncOfficialActiveHint"), true, cx);
            return;
        }
        self.settings.cloud.external.reset_dialog_flags();
        let title = self.lang.fmt(
            "desktop.extSyncConsentTitle",
            &[("provider", self.t(provider_name_key(provider)).to_string())],
        );
        self.dialog(
            crate::actions::DialogSpec::new(
                title,
                self.t(provider_hint_key(provider)),
                self.t("desktop.extSyncConsentContinue"),
            ),
            w,
            cx,
            move |s, _, w, cx| {
                if !s.settings.cloud.external.consent_checked {
                    return;
                }
                s.settings.cloud.external.consent_given = true;
                s.open_external_configure_form(provider, w, cx);
            },
        );
        self.dialog_content(|s, cx| {
            let p = s.p;
            let checked = s.settings.cloud.external.consent_checked;
            let section = |title_key: &'static str, body_key: &'static str| {
                col()
                    .gap(dp(4.))
                    .flex_shrink_0()
                    .child(
                        paragraph(s.t(title_key), 13.5, p.ink)
                            .font_weight(FontWeight::SEMIBOLD),
                    )
                    .child(
                        paragraph(s.t(body_key), 12.5, p.secondary)
                            .max_w(Palette::prose_max_w(12.5, 44.)),
                    )
            };
            col()
                .gap(dp(12.))
                .flex_shrink_0()
                .child(section(
                    "desktop.extSyncConsentScopeTitle",
                    "desktop.extSyncConsentScopeBody",
                ))
                .child(section(
                    "desktop.extSyncConsentPasswordTitle",
                    "desktop.extSyncConsentPasswordBody",
                ))
                .child(section(
                    "desktop.extSyncConsentSafetyTitle",
                    "desktop.extSyncConsentSafetyBody",
                ))
                .child(
                    row()
                        .id("ext-sync-consent-check")
                        .p(dp(12.))
                        .gap(dp(12.))
                        .rounded(radius::inner(radius::DIALOG, 20.))
                        .cursor_pointer()
                        .hover(move |d| d.bg(p.card))
                        .active(move |d| d.bg(p.active))
                        .child(p.check(checked))
                        .child(paragraph(s.t("desktop.extSyncConsentCheck"), 13., p.text).flex_1())
                        .on_press(s.click(cx, |s, _, cx| {
                            if s.settings.cloud.external.op_busy {
                                return;
                            }
                            s.settings.cloud.external.consent_checked =
                                !s.settings.cloud.external.consent_checked;
                            s.dialog_options(
                                560.,
                                false,
                                s.settings.cloud.external.consent_checked,
                            );
                            cx.notify();
                        })),
                )
        });
        self.dialog_dismiss_label(self.t("common.cancel"));
        self.dialog_options(560., false, false);
    }

    fn open_external_configure_form(
        &mut self,
        provider: ExternalSyncProvider,
        w: &mut Window,
        cx: &mut Context<Self>,
    ) {
        if !self.settings.cloud.external.consent_given {
            return;
        }
        // Local remember-key option always defaults to OFF for external targets.
        self.settings.cloud.external.remember = false;
        let title = self.lang.fmt(
            "desktop.extSyncConfigTitle",
            &[("provider", self.t(provider_name_key(provider)).to_string())],
        );
        let hint = self.t(provider_hint_key(provider));
        let fields = provider_fields(self.lang, provider);
        self.dialog(
            crate::actions::DialogSpec::new(
                title,
                hint,
                self.t("desktop.extSyncConfigSubmit"),
            )
            .fields(fields),
            w,
            cx,
            move |s, values, _, cx| {
                if !s.settings.cloud.external.consent_given {
                    return s.problem(error_message(s.lang, "consent_required"), cx);
                }
                let (config, password) = match build_external_config(provider, &values) {
                    Ok(pair) => pair,
                    Err(err) => return s.problem(err.message(s.lang), cx),
                };
                let remember = s.settings.cloud.external.remember;
                let consent = s.settings.cloud.external.consent_given;
                // Consume one-shot consent immediately upon launch so it cannot carry over.
                s.settings.cloud.external.consent_given = false;
                s.settings.cloud.external.consent_checked = false;
                s.run_external_op(
                    ExternalOp::Configure {
                        config,
                        password,
                        remember,
                        consent,
                    },
                    cx,
                );
            },
        );
        self.dialog_content(move |s, cx| {
            let p = s.p;
            let checked = s.settings.cloud.external.remember;
            col()
                .gap(dp(10.))
                .flex_shrink_0()
                .when(provider == ExternalSyncProvider::GitHub, |d| {
                    d.child(paragraph(
                        s.t("desktop.extSyncNoMarketplaceOauthHint"),
                        12.,
                        p.secondary,
                    ))
                })
                .when(provider == ExternalSyncProvider::S3, |d| {
                    d.child(paragraph(
                        s.t("desktop.extSyncRegionDefaultHint"),
                        12.,
                        p.secondary,
                    ))
                })
                .child(paragraph(
                    s.t("cloudSyncE2ee.passwordPolicy"),
                    12.,
                    p.muted,
                ))
                .child(
                    s.setting(
                        "desktop.extSyncRememberKey",
                        "",
                        s.switch_control(
                            "ext-sync-remember",
                            s.t("desktop.extSyncRememberKey"),
                            checked,
                            cx,
                            |s, value, _, cx| {
                                s.settings.cloud.external.remember = value;
                                cx.notify();
                            },
                        )
                        .disabled(s.settings.cloud.external.op_busy),
                    ),
                )
                .child(paragraph(
                    s.t("desktop.extSyncRememberKeyHint"),
                    12.,
                    p.muted,
                ))
        });
        self.dialog_dismiss_label(self.t("common.cancel"));
        self.dialog_options(520., false, true);
    }

    fn open_external_unlock(&mut self, w: &mut Window, cx: &mut Context<Self>) {
        if self.settings.cloud.external.op_busy {
            return;
        }
        // Always default remember-key to OFF on unlock.
        self.settings.cloud.external.remember = false;
        self.dialog(
            crate::actions::DialogSpec::new(
                self.t("desktop.extSyncUnlockTitle"),
                self.t("desktop.extSyncUnlockDesc"),
                self.t("desktop.extSyncUnlock"),
            )
            .fields(vec![
                Field::new(self.t("desktop.extSyncPassword"), "").secret(),
            ]),
            w,
            cx,
            |s, values, _, cx| {
                let Some(password) = values.into_iter().next() else {
                    return s.problem(s.t("cloudSyncE2ee.passwordPolicy"), cx);
                };
                if password.is_empty() {
                    return s.problem(s.t("cloudSyncE2ee.passwordPolicy"), cx);
                }
                let remember = s.settings.cloud.external.remember;
                s.run_external_op(ExternalOp::Unlock { password, remember }, cx);
            },
        );
        self.dialog_content(|s, cx| {
            let p = s.p;
            let checked = s.settings.cloud.external.remember;
            col()
                .gap(dp(6.))
                .flex_shrink_0()
                .child(
                    s.setting(
                        "desktop.extSyncRememberKey",
                        "",
                        s.switch_control(
                            "ext-sync-remember",
                            s.t("desktop.extSyncRememberKey"),
                            checked,
                            cx,
                            |s, value, _, cx| {
                                s.settings.cloud.external.remember = value;
                                cx.notify();
                            },
                        )
                        .disabled(s.settings.cloud.external.op_busy),
                    ),
                )
                .child(paragraph(
                    s.t("desktop.extSyncRememberKeyHint"),
                    12.,
                    p.muted,
                ))
        });
        self.dialog_dismiss_label(self.t("common.cancel"));
        self.dialog_options(500., false, true);
    }

    fn open_external_review(
        &mut self,
        review_token: String,
        conflicts: Vec<ExternalConflict>,
        w: &mut Window,
        cx: &mut Context<Self>,
    ) {
        if self.settings.cloud.external.op_busy {
            return;
        }
        let has_conflicts = !conflicts.is_empty();
        self.settings
            .cloud
            .external
            .begin_review(review_token.clone(), conflicts.clone());
        let submit_token = review_token.clone();
        let submit_conflicts = conflicts.clone();
        let desc_key = if has_conflicts {
            "desktop.extSyncReviewItemsDesc"
        } else {
            "desktop.extSyncReviewNoConflictsDesc"
        };
        self.dialog(
            crate::actions::DialogSpec::new(
                self.t("desktop.extSyncReviewTitle"),
                self.t(desc_key),
                self.t("desktop.extSyncReviewApply"),
            ),
            w,
            cx,
            move |s, _, _, cx| {
                let live_ok = !s.settings.cloud.external.review_stale
                    && s.settings
                        .cloud
                        .external
                        .status
                        .as_ref()
                        .is_some_and(|st| {
                            review_matches(st, &submit_token, &submit_conflicts)
                        });
                if !live_ok {
                    s.settings.cloud.external.invalidate_review();
                    s.problem(s.t("desktop.extSyncErrStaleReview"), cx);
                    s.dialog_options(REVIEW_WIDTH, false, false);
                    return;
                }
                if !s.settings.cloud.external.review_checked {
                    return;
                }
                if submit_conflicts.is_empty() {
                    let Some(choice) = s.settings.cloud.external.review_choice else {
                        return;
                    };
                    s.run_external_op(
                        ExternalOp::Resolve {
                            review: submit_token.clone(),
                            choice,
                        },
                        cx,
                    );
                } else {
                    let choices = s.settings.cloud.external.review_choices.clone();
                    if let Err(code) = validate_resolve_choices(&submit_conflicts, &choices) {
                        if code == "stale_review" {
                            s.settings.cloud.external.invalidate_review();
                        }
                        s.problem(external_error_message(s.lang, code), cx);
                        s.dialog_options(REVIEW_WIDTH, false, false);
                        return;
                    }
                    s.run_external_op(
                        ExternalOp::ResolveItems {
                            review: submit_token.clone(),
                            choices,
                        },
                        cx,
                    );
                }
            },
        );
        self.settings.cloud.external.review_modal_id = Some(self.modal_id());
        self.dialog_content(move |s, cx| {
            let p = s.p;
            let ext = &s.settings.cloud.external;
            let checked = ext.review_checked;
            let disabled = ext.op_busy;
            let stale = ext.review_stale
                || !ext
                    .status
                    .as_ref()
                    .is_some_and(|st| review_matches(st, &review_token, &conflicts));
            let interactive = !disabled && !stale;
            let mut body = col().gap(dp(10.)).flex_shrink_0();

            if conflicts.is_empty() {
                let selected_choice = ext.review_choice;
                let option_row = |id: &'static str,
                                  choice: ExternalChoice,
                                  title_key: &'static str,
                                  desc_key: &'static str| {
                    let active = selected_choice == Some(choice);
                    row()
                        .id(id)
                        .p(dp(12.))
                        .gap(dp(10.))
                        .items_start()
                        .rounded(radius::inner(radius::DIALOG, 20.))
                        .bg(if active { p.subtle } else { p.card })
                        .when_else(
                            interactive,
                            |d| {
                                d.cursor_pointer()
                                    .hover(move |d| d.bg(if active { p.subtle } else { p.hover }))
                                    .active(move |d| d.bg(p.pressed_bg()))
                                    .on_press(s.click(cx, move |s, _, cx| {
                                        if s.settings.cloud.external.op_busy
                                            || s.settings.cloud.external.review_stale
                                        {
                                            return;
                                        }
                                        s.settings.cloud.external.review_choice = Some(choice);
                                        s.settings.cloud.external.review_checked = false;
                                        let allowed = s.settings.cloud.external.review_can_submit();
                                        s.dialog_options(REVIEW_WIDTH, false, allowed);
                                        cx.notify();
                                    }))
                            },
                            |d| d.cursor_default().opacity(0.45),
                        )
                        .child(div().mt(dp(2.)).flex_shrink_0().child(p.check(active)))
                        .child(
                            col()
                                .flex_1()
                                .min_w_0()
                                .gap(dp(2.))
                                .child(
                                    paragraph(s.t(title_key), 13.5, p.ink)
                                        .font_weight(FontWeight::MEDIUM),
                                )
                                .child(paragraph(s.t(desc_key), 12., p.secondary)),
                        )
                };
                body = body
                    .child(option_row(
                        "ext-sync-choice-local",
                        ExternalChoice::Local,
                        "desktop.extSyncChoiceLocal",
                        "desktop.extSyncChoiceLocalDesc",
                    ))
                    .child(option_row(
                        "ext-sync-choice-remote",
                        ExternalChoice::Remote,
                        "desktop.extSyncChoiceRemote",
                        "desktop.extSyncChoiceRemoteDesc",
                    ));
            } else {
                let total = conflicts.len();
                let (selected_count, local_count, remote_count) =
                    conflict_counts(&conflicts, &ext.review_choices);
                let all_selected = selected_count == total && !stale && ext.review_complete();
                let summary = s.lang.fmt(
                    "desktop.extSyncSelectionSummary",
                    &[
                        ("selected", selected_count.to_string()),
                        ("total", total.to_string()),
                        ("local", local_count.to_string()),
                        ("remote", remote_count.to_string()),
                    ],
                );
                let hint_text = s.t(if all_selected {
                    "desktop.extSyncAllSelectedHint"
                } else {
                    "desktop.extSyncRemainingHint"
                });
                let bulk_button =
                    |id: &'static str, side: ExternalChoice, label_key: &'static str| {
                        row()
                            .id(id)
                            .flex_1()
                            .min_w_0()
                            .min_h(dp(34.))
                            .px(dp(10.))
                            .py(dp(6.))
                            .justify_center()
                            .rounded(radius::md())
                            .bg(p.surface)
                            .when_else(
                                interactive,
                                |d| {
                                    d.cursor_pointer()
                                        .hover(move |d| d.bg(p.hover))
                                        .active(move |d| d.bg(p.pressed_bg()))
                                        .on_press(s.click(cx, move |s, _, cx| {
                                            if s.settings.cloud.external.op_busy {
                                                return;
                                            }
                                            if s.settings.cloud.external.fill_all_choices(side) {
                                                let allowed =
                                                    s.settings.cloud.external.review_can_submit();
                                                s.dialog_options(REVIEW_WIDTH, false, allowed);
                                            } else {
                                                s.dialog_options(REVIEW_WIDTH, false, false);
                                            }
                                            cx.notify();
                                        }))
                                },
                                |d| d.cursor_default().opacity(0.45),
                            )
                            .child(paragraph(s.t(label_key), 12.5, p.text).text_center())
                    };
                body = body
                    .child(
                        col()
                            .gap(dp(4.))
                            .flex_shrink_0()
                            .child(p.tabular(paragraph(summary, 13., p.ink).font_weight(FontWeight::MEDIUM)).min_h(dp(20.)))
                            .child(
                                paragraph(
                                    hint_text,
                                    12.,
                                    if all_selected { p.secondary } else { p.muted },
                                )
                                .min_h(dp(18.)),
                            ),
                    )
                    .child(
                        row()
                            .gap(dp(8.))
                            .child(bulk_button(
                                "ext-sync-fill-local",
                                ExternalChoice::Local,
                                "desktop.extSyncFillAllLocal",
                            ))
                            .child(bulk_button(
                                "ext-sync-fill-remote",
                                ExternalChoice::Remote,
                                "desktop.extSyncFillAllRemote",
                            )),
                    );

                let page = ext.clamped_review_page();
                let tz = jiff::tz::TimeZone::system();
                for (index, item) in conflicts
                    .iter()
                    .enumerate()
                    .skip(page * REVIEW_PAGE_SIZE)
                    .take(REVIEW_PAGE_SIZE)
                {
                    let category = s.t(conflict_category_key(&item.kind));
                    let item_title = s.lang.fmt(
                        "cloudSyncE2ee.conflictItem",
                        &[
                            ("index", (index + 1).to_string()),
                            ("category", category.to_string()),
                        ],
                    );
                    let reason_text = s.t(conflict_reason_key(&item.reason));
                    let chosen = ext.review_choices.get(&item.id).copied();
                    let local_time =
                        conflict_time_display(s.lang, item, ExternalChoice::Local, tz.clone());
                    let remote_time =
                        conflict_time_display(s.lang, item, ExternalChoice::Remote, tz.clone());
                    let side_button =
                        |prefix: &'static str, side: ExternalChoice, label_key: &'static str| {
                            let active = chosen == Some(side);
                            let item_id = item.id.clone();
                            row()
                                .id((prefix, index))
                                .flex_1()
                                .min_w_0()
                                .min_h(dp(34.))
                                .px(dp(10.))
                                .py(dp(6.))
                                .gap(dp(8.))
                                .rounded(radius::inner(radius::CARD, 20.))
                                .bg(if active { p.subtle } else { p.bg })
                                .border_1()
                                .border_color(if active { p.accent() } else { p.line })
                                .when_else(
                                    interactive,
                                    |d| {
                                        d.cursor_pointer()
                                            .hover(move |d| {
                                                d.bg(if active { p.subtle } else { p.hover })
                                            })
                                            .active(move |d| d.bg(p.pressed_bg()))
                                            .on_press(s.click(cx, move |s, _, cx| {
                                                if s.settings.cloud.external.op_busy {
                                                    return;
                                                }
                                                let _ = s
                                                    .settings
                                                    .cloud
                                                    .external
                                                    .set_item_choice(&item_id, side);
                                                let allowed =
                                                    s.settings.cloud.external.review_can_submit();
                                                s.dialog_options(REVIEW_WIDTH, false, allowed);
                                                cx.notify();
                                            }))
                                    },
                                    |d| d.cursor_default().opacity(0.45),
                                )
                                .child(p.check(active))
                                .child(paragraph(s.t(label_key), 12.5, p.text).flex_1())
                        };

                    let meta_block = if item.sensitive {
                        col()
                            .gap(dp(3.))
                            .child(paragraph(s.t("desktop.extSyncTimeUnknown"), 12., p.muted))
                            .child(paragraph(s.t("desktop.extSyncSensitiveRisk"), 12., p.red))
                    } else {
                        col()
                            .gap(dp(2.))
                            .child(p.tabular(paragraph(local_time, 12., p.muted)))
                            .child(p.tabular(paragraph(remote_time, 12., p.muted)))
                    };

                    body = body.child(
                        col()
                            .p(dp(12.))
                            .gap(dp(8.))
                            .rounded(radius::inner(radius::DIALOG, 20.))
                            .bg(p.surface)
                            .child(
                                row()
                                    .justify_between()
                                    .gap(dp(8.))
                                    .items_start()
                                    .child(
                                        paragraph(item_title, 13., p.ink)
                                            .font_weight(FontWeight::SEMIBOLD)
                                            .flex_1()
                                            .min_w_0(),
                                    )
                                    .when(item.sensitive, |d| {
                                        d.child(
                                            p.badge(s.t("desktop.extSyncSensitiveBadge"))
                                                .bg(p.red.opacity(0.10))
                                                .text_color(p.red),
                                        )
                                    }),
                            )
                            .child(paragraph(reason_text, 12., p.secondary))
                            .child(meta_block)
                            .child(
                                row()
                                    .gap(dp(8.))
                                    .child(side_button(
                                        "ext-sync-item-local",
                                        ExternalChoice::Local,
                                        "desktop.extSyncChoiceShortLocal",
                                    ))
                                    .child(side_button(
                                        "ext-sync-item-remote",
                                        ExternalChoice::Remote,
                                        "desktop.extSyncChoiceShortRemote",
                                    )),
                            ),
                    );
                }

                if total > REVIEW_PAGE_SIZE {
                    let pages = total.div_ceil(REVIEW_PAGE_SIZE);
                    let page_btn = |id: &'static str, target: usize, enabled: bool| {
                        p.button(id, s.t(id)).min_w(dp(96.)).when_else(
                            enabled && interactive,
                            |d| {
                                d.on_press(s.click(cx, move |s, _, cx| {
                                    s.settings.cloud.external.review_page = target;
                                    cx.notify();
                                }))
                            },
                            |d| d.opacity(0.35).cursor_default(),
                        )
                    };
                    body = body.child(
                        row()
                            .gap(dp(10.))
                            .justify_center()
                            .child(page_btn(
                                "cloudSyncE2ee.previous",
                                page.saturating_sub(1),
                                page > 0,
                            ))
                            .child(
                                p.numeric(format!("{} / {pages}", page + 1), 13., p.text)
                                    .min_w(dp(56.))
                                    .justify_center()
                                    .flex_shrink_0(),
                            )
                            .child(page_btn(
                                "cloudSyncE2ee.next",
                                (page + 1).min(pages.saturating_sub(1)),
                                page + 1 < pages,
                            )),
                    );
                }
            }

            let check_key = if conflicts.is_empty() {
                "desktop.extSyncReviewNoConflictsCheck"
            } else {
                "desktop.extSyncReviewItemsCheck"
            };
            body.child(crate::motion::Disclosure {
                id: "ext-sync-review-stale".into(),
                body: stale.then(|| {
                    div()
                        .w_full()
                        .px(dp(12.))
                        .py(dp(8.))
                        .rounded(radius::inner(radius::DIALOG, 20.))
                        .bg(p.red.opacity(0.08))
                        .child(paragraph(
                            s.t("desktop.extSyncReviewStaleHint"),
                            12.5,
                            p.red,
                        ))
                }),
            })
            .child(
                row()
                    .id("ext-sync-review-check")
                    .p(dp(12.))
                    .gap(dp(12.))
                    .rounded(radius::inner(radius::DIALOG, 20.))
                    .when_else(
                        interactive,
                        |d| {
                            d.cursor_pointer()
                                .hover(move |d| d.bg(p.card))
                                .active(move |d| d.bg(p.pressed_bg()))
                                .on_press(s.click(cx, |s, _, cx| {
                                    if s.settings.cloud.external.op_busy
                                        || s.settings.cloud.external.review_stale
                                    {
                                        return;
                                    }
                                    s.settings.cloud.external.review_checked =
                                        !s.settings.cloud.external.review_checked;
                                    let allowed = s.settings.cloud.external.review_can_submit();
                                    s.dialog_options(REVIEW_WIDTH, false, allowed);
                                    cx.notify();
                                }))
                        },
                        |d| d.cursor_default().opacity(0.45),
                    )
                    .child(p.check(checked))
                    .child(paragraph(s.t(check_key), 13., p.text).flex_1()),
            )
        });
        self.dialog_dismiss_label(self.t("common.cancel"));
        self.dialog_options(REVIEW_WIDTH, false, false);
    }

    fn open_external_pause(&mut self, w: &mut Window, cx: &mut Context<Self>) {
        if self.settings.cloud.external.op_busy {
            return;
        }
        self.dialog(
            crate::actions::DialogSpec::new(
                self.t("desktop.extSyncPauseTitle"),
                self.t("desktop.extSyncPauseDesc"),
                self.t("desktop.extSyncPause"),
            ),
            w,
            cx,
            |s, _, _, cx| s.run_external_op(ExternalOp::SetEnabled(false), cx),
        );
        self.dialog_dismiss_label(self.t("common.cancel"));
        self.dialog_options(480., false, true);
    }

    fn open_external_disconnect(&mut self, w: &mut Window, cx: &mut Context<Self>) {
        if self.settings.cloud.external.op_busy {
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

    pub(super) fn external_sync_card(
        &self,
        official_status: Option<&Status>,
        cx: &Context<Self>,
    ) -> Div {
        let p = self.p;
        let ext = &self.settings.cloud.external;
        let official_active = is_official_active(official_status);
        let default_status = ExternalSyncStatus::default();
        let status = ext.status.as_ref().unwrap_or(&default_status);
        let configured = status.provider.is_some();
        let actions = external_actions(status, official_active, ext.op_busy);
        let busy = ext.op_busy || status.busy;

        let header = row()
            .items_start()
            .gap(dp(12.))
            .child(
                div()
                    .size(dp(40.))
                    .flex_shrink_0()
                    .flex()
                    .items_center()
                    .justify_center()
                    .rounded(radius::inner(radius::CARD, 16.))
                    .bg(p.surface)
                    .child(icon("shield", 20., p.secondary)),
            )
            .child(
                col()
                    .flex_1()
                    .min_w_0()
                    .gap(dp(4.))
                    .child(
                        label(self.t("desktop.extSyncTitle"), 15., p.ink)
                            .font_weight(FontWeight::SEMIBOLD),
                    )
                    .child(paragraph(self.t("desktop.extSyncDesc"), 12.5, p.muted)),
            );

        let last_sync_line = status.last_success.clone().map(|stamp| {
            let time = openless_core::timestamps::local_timestamp(&stamp)
                .map(|dt| dt.strftime("%Y-%m-%d %H:%M").to_string())
                .unwrap_or(stamp);
            p.tabular(paragraph(
                self.lang.fmt("cloudSyncE2ee.lastSync", &[("time", time)]),
                12.,
                p.muted,
            ))
        });

        let status_box = col()
            .p(dp(12.))
            .rounded(radius::inner(radius::CARD, 16.))
            .bg(p.surface)
            .child(
                row()
                    .justify_between()
                    .flex_wrap()
                    .gap(dp(8.))
                    .child(
                        label(self.t(state_label_key(actions.state)), 13.5, p.ink)
                            .font_weight(FontWeight::SEMIBOLD),
                    )
                    .when_some(status.provider, |d, provider| {
                        d.child(
                            row()
                                .gap(dp(6.))
                                .flex_wrap()
                                .child(p.badge(self.t(provider_name_key(provider))))
                                .child(self.status_badge(
                                    "ext-sync-lock-status",
                                    self.t(if status.locked {
                                        "cloudSyncE2ee.keyLocked"
                                    } else {
                                        "cloudSyncE2ee.keyUnlocked"
                                    }),
                                    !status.locked,
                                ))
                                .child(p.badge(self.t(if status.remembered {
                                    "desktop.extSyncKeyRemembered"
                                } else {
                                    "desktop.extSyncKeySessionOnly"
                                }))),
                        )
                    }),
            )
            .child(crate::motion::Disclosure {
                id: "ext-sync-last-success".into(),
                body: (configured && last_sync_line.is_some()).then(|| {
                    div()
                        .pt(dp(10.))
                        .min_h(dp(29.))
                        .flex_shrink_0()
                        .children(last_sync_line)
                }),
            })
            .child(crate::motion::Disclosure {
                id: "ext-sync-busy".into(),
                body: busy.then(|| {
                    row()
                        .pt(dp(10.))
                        .min_h(dp(29.))
                        .gap(dp(8.))
                        .child(label(self.t("desktop.extSyncBusy"), 12.5, p.blue))
                }),
            });

        let mut card = self.group_card("").gap(dp(14.)).child(header);

        if !ext.loaded && ext.loading {
            card = card.child(crate::skeleton::settings_rows_sized(
                "ext-sync-skel",
                p,
                1,
                49.,
                0.,
                0.,
            ));
        } else if let Some(provider) = status.provider {
            card = card.child(status_box);

            let review_token = status.review.clone();
            let review_conflicts = status.conflicts.clone();
            let review_notice = review_token.as_ref().map(|_| {
                let message = if status.locked {
                    self.t("desktop.extSyncReviewLockedHint")
                } else if status.conflicts.is_empty() {
                    self.t("desktop.extSyncReviewBanner")
                } else {
                    self.lang
                        .count("desktop.extSyncReviewBannerCount", status.conflicts.len())
                };
                div()
                    .w_full()
                    .px(dp(12.))
                    .py(dp(10.))
                    .rounded(radius::inner(radius::CARD, 16.))
                    .bg(p.subtle)
                    .child(paragraph(message, 12.5, p.ink))
            });
            card = card.child(crate::motion::Disclosure {
                id: "ext-sync-review-notice".into(),
                body: review_notice,
            });

            let mut controls = row().flex_wrap().gap(dp(8.));
            if let Some(token) = review_token {
                let review_btn = if status.locked {
                    p.button("ext-sync-review", self.t("desktop.extSyncReviewAction"))
                } else {
                    p.primary("ext-sync-review", self.t("desktop.extSyncReviewAction"))
                };
                controls = controls.child(review_btn.when_else(
                    actions.can_review,
                    |d| {
                        d.on_press(self.click(cx, move |s, w, cx| {
                            s.open_external_review(token.clone(), review_conflicts.clone(), w, cx)
                        }))
                    },
                    |d| d.cursor_default().opacity(0.45),
                ));
            }
            if status.locked {
                controls = controls.child(
                    p.primary("ext-sync-unlock", self.t("desktop.extSyncUnlock"))
                        .when_else(
                            actions.can_unlock,
                            |d| {
                                d.on_press(self.click(cx, |s, w, cx| s.open_external_unlock(w, cx)))
                            },
                            |d| d.cursor_default().opacity(0.45),
                        ),
                );
            }
            controls = controls.child(
                p.morph(
                    "ext-sync-sync-now-state",
                    p.control("ext-sync-sync-now")
                        .bg(p.surface)
                        .rounded(radius::md())
                        .when_else(
                            actions.can_sync_now,
                            |d| {
                                d.on_press(self.click(cx, |s, _, cx| {
                                    s.run_external_op(ExternalOp::SyncNow, cx)
                                }))
                            },
                            |d| d.cursor_default().opacity(0.45),
                        ),
                    self.t("desktop.extSyncSyncNow"),
                    p.text,
                )
                .leading("refresh", 14., p.secondary)
                .pad_x(12.)
                .height(33.)
                .min_w(104.)
                .busy(busy),
            );
            if status.enabled {
                controls = controls.child(
                    p.button("ext-sync-pause", self.t("desktop.extSyncPause"))
                        .child(icon("pause", 13., p.secondary))
                        .when_else(
                            actions.can_pause,
                            |d| d.on_press(self.click(cx, |s, w, cx| s.open_external_pause(w, cx))),
                            |d| d.cursor_default().opacity(0.45),
                        ),
                );
            } else {
                controls = controls.child(
                    p.button("ext-sync-resume", self.t("desktop.extSyncResume"))
                        .child(icon("play", 13., p.secondary))
                        .when_else(
                            actions.can_resume,
                            |d| {
                                d.on_press(self.click(cx, |s, _, cx| {
                                    s.run_external_op(ExternalOp::SetEnabled(true), cx)
                                }))
                            },
                            |d| d.cursor_default().opacity(0.45),
                        ),
                );
            }
            controls = controls.child(
                p.button("ext-sync-disconnect", self.t("desktop.extSyncDisconnect"))
                    .text_color(p.red)
                    .child(icon("link", 13., p.red))
                    .when_else(
                        actions.can_disconnect,
                        |d| {
                            d.on_press(
                                self.click(cx, |s, w, cx| s.open_external_disconnect(w, cx)),
                            )
                        },
                        |d| d.cursor_default().opacity(0.45),
                    ),
            );
            card = card
                .child(controls)
                .child(paragraph(
                    self.t(provider_hint_key(provider)),
                    12.,
                    p.muted,
                ))
                .child(paragraph(
                    self.t("desktop.extSyncConfiguredNote"),
                    12.,
                    p.muted,
                ));
        } else {
            card = card.child(status_box);
            let allow_setup =
                ext.loaded && can_configure_external(official_active, configured, ext.op_busy);
            let selected = ext.selected_provider;
            let segs = p.segments();
            let mut picker = segs.equal_track().w_full();
            for provider in PROVIDERS {
                let is_sel = selected == Some(provider);
                picker = picker.child(
                    segs.equal_item(
                        provider_id(provider),
                        self.t(provider_name_key(provider)),
                        is_sel,
                    )
                    .when_else(
                        allow_setup,
                        |d| {
                            d.on_press(self.click(cx, move |s, _, cx| {
                                s.settings.cloud.external.selected_provider = Some(provider);
                                s.settings.cloud.external.op_error = None;
                                cx.notify();
                            }))
                        },
                        |d| d.cursor_default().opacity(0.45),
                    ),
                );
            }
            let summary_text = selected
                .map(|prov| self.t(provider_hint_key(prov)))
                .unwrap_or_else(|| self.t("desktop.extSyncSelectTargetPrompt"));
            let can_open = allow_setup && selected.is_some();
            card = card
                .child(crate::motion::Disclosure {
                    id: "ext-sync-official-active".into(),
                    body: official_active.then(|| {
                        div()
                            .w_full()
                            .px(dp(12.))
                            .py(dp(10.))
                            .rounded(radius::inner(radius::CARD, 16.))
                            .bg(p.surface)
                            .child(paragraph(
                                self.t("desktop.extSyncOfficialActiveHint"),
                                12.5,
                                p.secondary,
                            ))
                    }),
                })
                .child(picker)
                .child(
                    row()
                        .justify_between()
                        .flex_wrap()
                        .gap(dp(12.))
                        .child(
                            div()
                                .flex_1()
                                .min_w_0()
                                .min_h(dp(20.))
                                .child(paragraph(summary_text, 12., p.muted)),
                        )
                        .child(
                            p.primary("ext-sync-setup", self.t("desktop.extSyncSetupAction"))
                                .min_w(dp(92.))
                                .when_else(
                                    can_open,
                                    |d| {
                                        if let Some(target) = selected.filter(|_| allow_setup) {
                                            d.on_press(self.click(cx, move |s, w, cx| {
                                                s.open_external_consent(target, w, cx)
                                            }))
                                        } else {
                                            d.cursor_default().opacity(0.45)
                                        }
                                    },
                                    |d| d.cursor_default().opacity(0.45),
                                ),
                        ),
                );
        }

        // Always reserve 1 line height so errors in narrow windows do not jump layout (#028).
        let active_error = status
            .error
            .as_deref()
            .map(|code| external_error_message(self.lang, code))
            .or_else(|| ext.op_error.clone());
        let retry_load = !ext.loaded && ext.op_error.is_some();
        card.child(crate::motion::Disclosure {
            id: "ext-sync-error".into(),
            body: Some(
                div()
                    .w_full()
                    .min_h(dp(21.))
                    .flex_shrink_0()
                    .when_some(active_error, |d, message| {
                        d.child(
                            row()
                                .justify_between()
                                .flex_wrap()
                                .gap(dp(8.))
                                .px(dp(12.))
                                .py(dp(10.))
                                .rounded(radius::inner(radius::CARD, 16.))
                                .bg(p.red.opacity(0.08))
                                .child(paragraph(message, 12.5, p.red).flex_1())
                                .when(retry_load, |r| {
                                    r.child(
                                        p.button(
                                            "ext-sync-retry-load",
                                            self.t("desktop.extSyncRetryLoad"),
                                        )
                                        .when_else(
                                            !ext.loading,
                                            |b| {
                                                b.on_press(self.click(cx, |s, _, cx| {
                                                    s.refresh_external(cx)
                                                }))
                                            },
                                            |b| b.cursor_default().opacity(0.45),
                                        ),
                                    )
                                }),
                        )
                    }),
            ),
        })
    }
}

#[cfg(test)]
mod tests {
    use super::{
        BTreeMap, External, ExternalChoice, ExternalConflict, ExternalStateKind,
        ExternalSyncProvider, ExternalSyncStatus, Language, REVIEW_PAGE_SIZE, Status, SyncState,
        ValidationError, build_external_config, can_configure_external, conflict_category_key,
        conflict_counts, conflict_reason_key, conflict_time_display, external_actions,
        external_error_key, format_conflict_time_in_tz, is_official_active, review_matches,
        validate_passwords, validate_resolve_choices,
    };
    use openless_core::cloud_sync_e2ee::{AuthState, DEFAULT_SYNC_SERVICE_ORIGIN, KeyState};

    fn official_status() -> Status {
        Status {
            sequence: "0".into(),
            enabled: false,
            auth_state: AuthState::SignedOut,
            key_state: KeyState::Locked,
            sync_state: SyncState::Disabled,
            account: None,
            vault_id: None,
            key_id: None,
            local_generation: "0".into(),
            last_synced_local_generation: None,
            remote_revision: None,
            last_successful_sync_at: None,
            pending_operation_id: None,
            last_error: None,
            recovery_required: false,
            has_cloud_snapshot: None,
            task_id: None,
            service_origin: DEFAULT_SYNC_SERVICE_ORIGIN.into(),
            consent_version: None,
            backup_retention_days: None,
            key_remembered: false,
        }
    }

    fn s(values: &[&str]) -> Vec<String> {
        values.iter().map(|v| (*v).to_owned()).collect()
    }

    #[test]
    fn provider_and_choice_serde_match_contract() {
        assert_eq!(
            serde_json::to_string(&ExternalSyncProvider::WebDav).unwrap(),
            "\"web_dav\""
        );
        assert_eq!(
            serde_json::to_string(&ExternalSyncProvider::S3).unwrap(),
            "\"s3\""
        );
        assert_eq!(
            serde_json::to_string(&ExternalSyncProvider::GitHub).unwrap(),
            "\"git_hub\""
        );
        assert_eq!(
            serde_json::to_string(&ExternalSyncProvider::Azure).unwrap(),
            "\"azure\""
        );
        assert_eq!(
            serde_json::to_string(&ExternalChoice::Local).unwrap(),
            "\"local\""
        );
        assert_eq!(
            serde_json::to_string(&ExternalChoice::Remote).unwrap(),
            "\"remote\""
        );
    }

    #[test]
    fn webdav_validation_and_unused_fields() {
        let (cfg, pw) = build_external_config(
            ExternalSyncProvider::WebDav,
            &s(&[
                " https://dav.example.com/openless/vault.bin ",
                " alice ",
                "app-pass",
                "SyncPass1234",
                "SyncPass1234",
            ]),
        )
        .unwrap();
        assert_eq!(cfg.provider, ExternalSyncProvider::WebDav);
        assert_eq!(cfg.endpoint, "https://dav.example.com/openless/vault.bin");
        assert_eq!(cfg.username, "alice");
        assert_eq!(cfg.secret, "app-pass");
        assert_eq!(cfg.region, "");
        assert_eq!(cfg.branch, "");
        assert_eq!(cfg.session_token, "");
        assert_eq!(pw, "SyncPass1234");

        for bad_url in [
            "http://dav.example.com/vault.bin",
            "https://user:pass@dav.example.com/vault.bin",
            "https://dav.example.com/vault.bin?token=1",
            "https://dav.example.com/vault.bin#frag",
            "https://dav.example.com/folder/",
            "https://dav.example.com/../vault.bin",
            "https://dav.example.com/%2e%2e/vault.bin",
            "https://dav.example.com",
        ] {
            assert_eq!(
                build_external_config(
                    ExternalSyncProvider::WebDav,
                    &s(&[bad_url, "alice", "app-pass", "SyncPass1234", "SyncPass1234"])
                )
                .err(),
                Some(ValidationError::Url),
                "url={bad_url}"
            );
        }
        assert_eq!(
            build_external_config(
                ExternalSyncProvider::WebDav,
                &s(&[
                    "https://dav.example.com/v.bin",
                    "alice:bob",
                    "app-pass",
                    "SyncPass1234",
                    "SyncPass1234"
                ])
            )
            .err(),
            Some(ValidationError::Username)
        );
        assert_eq!(
            build_external_config(
                ExternalSyncProvider::WebDav,
                &s(&[
                    "https://dav.example.com/v.bin",
                    "alice",
                    "   ",
                    "SyncPass1234",
                    "SyncPass1234"
                ])
            )
            .err(),
            Some(ValidationError::Secret)
        );
    }

    #[test]
    fn s3_validation_allows_optional_region_and_session_token() {
        let (cfg, _) = build_external_config(
            ExternalSyncProvider::S3,
            &s(&[
                "https://bucket.s3.example.com/path/vault.bin",
                "AKIA_TEST.1",
                "secret-key",
                "",
                "",
                "SyncPass1234",
                "SyncPass1234",
            ]),
        )
        .unwrap();
        assert_eq!(cfg.provider, ExternalSyncProvider::S3);
        assert_eq!(cfg.region, "");
        assert_eq!(cfg.session_token, "");
        assert_eq!(cfg.branch, "");

        assert_eq!(
            build_external_config(
                ExternalSyncProvider::S3,
                &s(&[
                    "https://bucket.s3.example.com/vault.bin",
                    "bad key!",
                    "secret-key",
                    "us-east-1",
                    "",
                    "SyncPass1234",
                    "SyncPass1234",
                ])
            )
            .err(),
            Some(ValidationError::AccessKey)
        );
        assert_eq!(
            build_external_config(
                ExternalSyncProvider::S3,
                &s(&[
                    "https://bucket.s3.example.com/vault.bin",
                    "AKIA",
                    "secret-key",
                    "us_east_1",
                    "",
                    "SyncPass1234",
                    "SyncPass1234",
                ])
            )
            .err(),
            Some(ValidationError::Region)
        );
        assert_eq!(
            build_external_config(
                ExternalSyncProvider::S3,
                &s(&[
                    "https://bucket.s3.example.com/vault.bin",
                    "AKIA",
                    "secret-key",
                    "us-east-1",
                    "bad token",
                    "SyncPass1234",
                    "SyncPass1234",
                ])
            )
            .err(),
            Some(ValidationError::SessionToken)
        );
    }

    #[test]
    fn github_validation_matches_repo_path_and_branch_rules() {
        let (cfg, _) = build_external_config(
            ExternalSyncProvider::GitHub,
            &s(&[
                "owner/private-repo/sync/vault.openless",
                "feature/sync",
                "ghp_example_pat",
                "SyncPass1234",
                "SyncPass1234",
            ]),
        )
        .unwrap();
        assert_eq!(cfg.provider, ExternalSyncProvider::GitHub);
        assert_eq!(cfg.endpoint, "owner/private-repo/sync/vault.openless");
        assert_eq!(cfg.branch, "feature/sync");
        assert_eq!(cfg.username, "");
        assert_eq!(cfg.region, "");
        assert_eq!(cfg.session_token, "");

        for bad_path in [
            "https://github.com/owner/repo/vault",
            "owner/repo",
            "owner/../vault",
            "owner/repo/",
            "owner/repo/./vault",
        ] {
            assert_eq!(
                build_external_config(
                    ExternalSyncProvider::GitHub,
                    &s(&[bad_path, "main", "pat", "SyncPass1234", "SyncPass1234"])
                )
                .err(),
                Some(ValidationError::GitHubPath),
                "path={bad_path}"
            );
        }
        for bad_branch in ["", "-main", "a..b", "a@{1}", "main.lock", "bad branch"] {
            assert_eq!(
                build_external_config(
                    ExternalSyncProvider::GitHub,
                    &s(&["owner/repo/vault", bad_branch, "pat", "SyncPass1234", "SyncPass1234"])
                )
                .err(),
                Some(ValidationError::Branch),
                "branch={bad_branch}"
            );
        }
    }

    #[test]
    fn azure_validation_requires_clean_url_and_separate_sas() {
        let (cfg, _) = build_external_config(
            ExternalSyncProvider::Azure,
            &s(&[
                "https://acct.blob.core.windows.net/container/vault.bin",
                "?sv=2023-11-03&sp=rw&sig=abc123",
                "SyncPass1234",
                "SyncPass1234",
            ]),
        )
        .unwrap();
        assert_eq!(cfg.provider, ExternalSyncProvider::Azure);
        assert_eq!(cfg.username, "");
        assert_eq!(cfg.region, "");
        assert_eq!(cfg.branch, "");
        assert_eq!(cfg.session_token, "");

        assert_eq!(
            build_external_config(
                ExternalSyncProvider::Azure,
                &s(&[
                    "https://acct.blob.core.windows.net/c/v.bin?sig=1",
                    "sv=2023-11-03&sig=abc",
                    "SyncPass1234",
                    "SyncPass1234",
                ])
            )
            .err(),
            Some(ValidationError::Url)
        );
        for bad_sas in [
            "sv=2023-11-03&sp=r",
            "sv=2023-11-03&unknown=1&sig=abc",
            "sv=2023-11-03&sig=abc#frag",
            "sv=2023-11-03&sig=ab c",
        ] {
            assert_eq!(
                build_external_config(
                    ExternalSyncProvider::Azure,
                    &s(&[
                        "https://acct.blob.core.windows.net/c/v.bin",
                        bad_sas,
                        "SyncPass1234",
                        "SyncPass1234",
                    ])
                )
                .err(),
                Some(ValidationError::AzureSas),
                "sas={bad_sas}"
            );
        }
    }

    #[test]
    fn password_confirmation_is_required_and_not_trimmed() {
        assert_eq!(
            validate_passwords("", "SyncPass1234"),
            Err(ValidationError::PasswordEmpty)
        );
        assert_eq!(
            validate_passwords("SyncPass1234", ""),
            Err(ValidationError::PasswordEmpty)
        );
        assert_eq!(
            validate_passwords("SyncPass1234", "SyncPass1234 "),
            Err(ValidationError::PasswordMismatch)
        );
        let (_, pw) = build_external_config(
            ExternalSyncProvider::Azure,
            &s(&[
                "https://acct.blob.core.windows.net/c/v.bin",
                "sv=2023-11-03&sig=abc",
                " SyncPass1234 ",
                " SyncPass1234 ",
            ]),
        )
        .unwrap();
        assert_eq!(pw, " SyncPass1234 ");
    }

    #[test]
    fn mutual_exclusion_and_action_matrix_respect_lock_and_review() {
        let mut official = official_status();
        assert!(!is_official_active(Some(&official)));
        assert!(can_configure_external(false, false, false));

        official.enabled = true;
        assert!(is_official_active(Some(&official)));
        assert!(!can_configure_external(true, false, false));

        official.enabled = false;
        official.sync_state = SyncState::Syncing;
        assert!(is_official_active(Some(&official)));

        official.sync_state = SyncState::Disabled;
        official.task_id = Some("t-1".into());
        assert!(is_official_active(Some(&official)));

        assert!(!can_configure_external(false, true, false));
        assert!(!can_configure_external(false, false, true));

        let locked_review = ExternalSyncStatus {
            provider: Some(ExternalSyncProvider::GitHub),
            enabled: true,
            busy: false,
            locked: true,
            remembered: false,
            last_success: None,
            error: None,
            review: Some("rev-token".into()),
            revision: Some("1".into()),
            conflicts: Vec::new(),
        };
        let a = external_actions(&locked_review, false, false);
        assert_eq!(a.state, ExternalStateKind::Locked);
        assert!(a.can_unlock);
        assert!(!a.can_review);
        assert!(!a.can_sync_now);
        assert!(a.can_pause);
        assert!(a.can_disconnect);

        let mut unlocked_review = locked_review.clone();
        unlocked_review.locked = false;
        let a = external_actions(&unlocked_review, false, false);
        assert_eq!(a.state, ExternalStateKind::Review);
        assert!(a.can_review);
        assert!(!a.can_sync_now);
        assert!(a.can_pause);
        assert!(a.can_disconnect);

        let paused = ExternalSyncStatus {
            provider: Some(ExternalSyncProvider::WebDav),
            enabled: false,
            busy: false,
            locked: false,
            remembered: false,
            last_success: None,
            error: None,
            review: None,
            revision: None,
            conflicts: Vec::new(),
        };
        assert!(external_actions(&paused, false, false).can_resume);
        assert!(!external_actions(&paused, true, false).can_resume);
        assert!(!external_actions(&paused, false, false).can_sync_now);
    }

    #[test]
    fn defaults_and_stale_callback_guards_fail_closed() {
        let mut ext = External::default();
        assert_eq!(ext.selected_provider, None);
        assert!(!ext.remember);
        assert!(!ext.consent_checked);
        assert!(!ext.consent_given);
        assert_eq!(ext.review_choice, None);
        assert!(!ext.review_checked);

        let poll1 = ext.begin_poll();
        let poll2 = ext.begin_poll();
        assert!(!ext.accept_poll(poll1));
        assert!(ext.accept_poll(poll2));

        let poll3 = ext.begin_poll();
        let op1 = ext.begin_op();
        let op2 = ext.begin_op();
        assert!(!ext.finish_op(op1));
        assert!(ext.finish_op(op2));
        // Poll started before op finished is discarded.
        assert!(!ext.accept_poll(poll3));

        ext.remember = true;
        ext.consent_checked = true;
        ext.consent_given = true;
        ext.review_choice = Some(ExternalChoice::Local);
        ext.review_checked = true;
        ext.leave();
        assert!(!ext.remember);
        assert!(!ext.consent_checked);
        assert!(!ext.consent_given);
        assert_eq!(ext.review_choice, None);
        assert!(!ext.review_checked);
        assert_eq!(ext.selected_provider, None);
    }

    #[test]
    fn error_mapping_reuses_shared_reasons_and_handles_external_codes() {
        assert_eq!(external_error_key("password_confirmation_mismatch"), None);
        assert_eq!(external_error_key("secure_storage_denied"), None);
        assert_eq!(external_error_key("consent_required"), None);
        assert_eq!(external_error_key("unknown_raw_detail"), None);
        assert_eq!(
            external_error_key("official_sync_enabled"),
            Some("desktop.extSyncOfficialActiveHint")
        );
        assert_eq!(
            external_error_key("private_repo_required"),
            Some("desktop.extSyncErrPrivateRepo")
        );
        assert_eq!(
            external_error_key("stale_review"),
            Some("desktop.extSyncErrStaleReview")
        );
    }

    fn conflict(id: &str, kind: &str, reason: &str, sensitive: bool) -> ExternalConflict {
        ExternalConflict {
            id: id.into(),
            kind: kind.into(),
            reason: reason.into(),
            sensitive,
            local_ms: Some(1_709_164_800_000),
            remote_ms: Some(1_709_251_200_000),
        }
    }

    #[test]
    fn per_item_conflict_mixed_bulk_fill_pagination_and_incomplete_guard() {
        let items: Vec<ExternalConflict> = (0..12)
            .map(|i| {
                conflict(
                    &format!("opaque-id-{i}"),
                    if i % 2 == 0 {
                        "dictionary"
                    } else {
                        "provider_credentials"
                    },
                    if i % 3 == 0 {
                        "both_modified"
                    } else if i % 3 == 1 {
                        "delete_modify"
                    } else {
                        "no_common_baseline"
                    },
                    i % 2 == 1,
                )
            })
            .collect();

        let mut ext = External::default();
        ext.begin_review("tok-1".into(), items.clone());
        assert!(!ext.review_complete());
        assert!(!ext.review_can_submit());
        assert_eq!(conflict_counts(&items, &ext.review_choices), (0, 0, 0));

        // Partial selection blocks submit.
        assert!(ext.set_item_choice("opaque-id-0", ExternalChoice::Local));
        ext.review_checked = true;
        assert!(!ext.review_complete());
        assert!(!ext.review_can_submit());
        assert_eq!(
            validate_resolve_choices(&items, &ext.review_choices),
            Err("sync_conflict_choice_required")
        );

        // Bulk fill populates all pages and clears confirmation checkbox.
        assert!(ext.fill_all_choices(ExternalChoice::Remote));
        assert!(!ext.review_checked);
        assert!(ext.review_complete());
        assert!(!ext.review_can_submit());
        assert_eq!(conflict_counts(&items, &ext.review_choices), (12, 0, 12));

        // Single-item override across pages produces mixed choices and resets checkbox.
        ext.review_checked = true;
        ext.review_page = 99;
        assert_eq!(ext.clamped_review_page(), (12usize).div_ceil(REVIEW_PAGE_SIZE) - 1);
        assert!(ext.set_item_choice("opaque-id-11", ExternalChoice::Local));
        assert!(!ext.review_checked);
        assert_eq!(conflict_counts(&items, &ext.review_choices), (12, 1, 11));
        assert_eq!(validate_resolve_choices(&items, &ext.review_choices), Ok(()));
        ext.review_checked = true;
        assert!(ext.review_can_submit());

        // Unknown choice IDs are rejected as stale.
        assert!(!ext.set_item_choice("unknown-id", ExternalChoice::Local));
        let mut tampered = BTreeMap::new();
        tampered.insert("unknown-id".into(), ExternalChoice::Local);
        assert_eq!(
            validate_resolve_choices(&items, &tampered),
            Err("stale_review")
        );
    }

    #[test]
    fn stale_review_clears_choices_and_no_conflict_mode_stays_separate() {
        let items = vec![
            conflict("opaque-a", "dictionary", "both_modified", false),
            conflict("opaque-b", "history", "delete_modify", true),
        ];
        let mut ext = External::default();
        ext.begin_review("tok-live".into(), items.clone());
        assert!(ext.fill_all_choices(ExternalChoice::Local));
        ext.review_checked = true;
        ext.review_page = 1;

        let live = ExternalSyncStatus {
            provider: Some(ExternalSyncProvider::S3),
            enabled: true,
            busy: false,
            locked: false,
            remembered: false,
            last_success: None,
            error: None,
            review: Some("tok-live".into()),
            revision: Some("rev-1".into()),
            conflicts: items.clone(),
        };
        assert!(review_matches(&live, "tok-live", &items));

        let mut locked = live.clone();
        locked.locked = true;
        assert!(!review_matches(&locked, "tok-live", &items));

        let mut token_changed = live.clone();
        token_changed.review = Some("tok-new".into());
        assert!(!review_matches(&token_changed, "tok-live", &items));

        let mut conflict_changed = live;
        conflict_changed.conflicts.pop();
        assert!(!review_matches(&conflict_changed, "tok-live", &items));

        ext.invalidate_review();
        assert!(ext.review_stale);
        assert!(ext.review_choices.is_empty());
        assert_eq!(ext.review_choice, None);
        assert!(!ext.review_checked);
        assert_eq!(ext.review_page, 0);
        assert!(!ext.review_can_submit());

        // No-conflict initial confirmation mode rejects resolve-items and requires explicit side + check.
        assert_eq!(validate_resolve_choices(&[], &BTreeMap::new()), Err("stale_review"));
        ext.begin_review("tok-empty".into(), Vec::new());
        assert!(!ext.review_complete());
        assert!(!ext.review_can_submit());
        ext.review_choice = Some(ExternalChoice::Remote);
        assert!(ext.review_complete());
        assert!(!ext.review_can_submit());
        ext.review_checked = true;
        assert!(ext.review_can_submit());

        // Duplicate or empty conflict IDs fail closed immediately.
        ext.begin_review(
            "tok-dup".into(),
            vec![
                conflict("same", "dictionary", "both_modified", false),
                conflict("same", "dictionary", "both_modified", false),
            ],
        );
        assert!(ext.review_stale);
        assert!(!ext.review_can_submit());
    }

    #[test]
    fn sensitive_redaction_allowlists_and_timestamp_boundaries() {
        let lang = Language::new("en");
        let sensitive = conflict("secret-opaque-id-999", "provider_credentials", "unknown_raw", true);
        assert_eq!(
            conflict_category_key("provider_credentials"),
            "cloudSyncE2ee.categories.provider_credentials"
        );
        assert_eq!(
            conflict_category_key("raw_unlisted_kind"),
            "cloudSyncE2ee.categories.other"
        );
        assert_eq!(
            conflict_reason_key("both_modified"),
            "cloudSyncE2ee.conflictReasons.both_modified"
        );
        assert_eq!(
            conflict_reason_key("delete_modify"),
            "cloudSyncE2ee.conflictReasons.delete_modify"
        );
        assert_eq!(
            conflict_reason_key("no_common_baseline"),
            "cloudSyncE2ee.conflictReasons.no_common_baseline"
        );
        assert_eq!(
            conflict_reason_key("secret_reason_detail"),
            "cloudSyncE2ee.conflictReasons.other"
        );

        let utc = jiff::tz::TimeZone::UTC;
        let sens_local = conflict_time_display(lang, &sensitive, ExternalChoice::Local, utc.clone());
        let sens_remote = conflict_time_display(lang, &sensitive, ExternalChoice::Remote, utc.clone());
        assert_eq!(sens_local, lang.t("desktop.extSyncTimeUnknown"));
        assert_eq!(sens_remote, lang.t("desktop.extSyncTimeUnknown"));
        assert!(!sens_local.contains("2024"));
        assert!(!sens_local.contains("secret-opaque-id-999"));

        // Leap day, cross-day in local timezone, DST transition, and invalid epochs.
        let leap_ms = jiff::Timestamp::from_millisecond(1_709_164_800_000)
            .unwrap()
            .as_millisecond();
        assert_eq!(
            format_conflict_time_in_tz(Some(leap_ms), utc.clone()),
            Some("2024-02-29 00:00".into())
        );
        let tokyo = jiff::tz::TimeZone::get("Asia/Tokyo").unwrap();
        assert_eq!(
            format_conflict_time_in_tz(Some(leap_ms - 60_000), tokyo),
            Some("2024-02-29 08:59".into())
        );
        let ny = jiff::tz::TimeZone::get("America/New_York").unwrap();
        // 2024-03-10T06:59:00Z -> 01:59 EST; +2 min -> 03:01 EDT.
        let pre_dst = "2024-03-10T06:59:00Z".parse::<jiff::Timestamp>().unwrap().as_millisecond();
        assert_eq!(
            format_conflict_time_in_tz(Some(pre_dst), ny.clone()),
            Some("2024-03-10 01:59".into())
        );
        assert_eq!(
            format_conflict_time_in_tz(Some(pre_dst + 120_000), ny),
            Some("2024-03-10 03:01".into())
        );
        for invalid in [None, Some(0), Some(-1), Some(i64::MIN), Some(i64::MAX)] {
            assert_eq!(format_conflict_time_in_tz(invalid, utc.clone()), None);
        }

        // Verify camelCase JSON contract matches Lead's Core schema.
        let json = r#"{"id":"opaque-1","kind":"style_packs","reason":"delete_modify","sensitive":true,"localMs":1709164800000,"remoteMs":null}"#;
        let decoded: ExternalConflict = serde_json::from_str(json).unwrap();
        assert_eq!(decoded.id, "opaque-1");
        assert_eq!(decoded.kind, "style_packs");
        assert_eq!(decoded.reason, "delete_modify");
        assert!(decoded.sensitive);
        assert_eq!(decoded.local_ms, Some(1_709_164_800_000));
        assert_eq!(decoded.remote_ms, None);

        // Verify all new extSync keys exist in every desktop locale.
        for (code, _) in crate::locale::LANGUAGES {
            let l = Language::new(code);
            for key in [
                "desktop.extSyncReviewBannerCount",
                "desktop.extSyncReviewItemsDesc",
                "desktop.extSyncReviewNoConflictsDesc",
                "desktop.extSyncFillAllLocal",
                "desktop.extSyncFillAllRemote",
                "desktop.extSyncSelectionSummary",
                "desktop.extSyncRemainingHint",
                "desktop.extSyncAllSelectedHint",
                "desktop.extSyncTimeLocal",
                "desktop.extSyncTimeRemote",
                "desktop.extSyncTimeUnknown",
                "desktop.extSyncSensitiveBadge",
                "desktop.extSyncSensitiveRisk",
                "desktop.extSyncChoiceShortLocal",
                "desktop.extSyncChoiceShortRemote",
                "desktop.extSyncReviewItemsCheck",
                "desktop.extSyncReviewNoConflictsCheck",
                "desktop.extSyncErrChoicesRequired",
                "desktop.extSyncReviewStaleHint",
            ] {
                assert!(l.find(key).is_some(), "missing {key} for {code}");
            }
        }
    }
}
