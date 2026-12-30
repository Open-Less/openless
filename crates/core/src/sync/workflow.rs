//! User-initiated sync operations. The service remains the only owner of the binding.
use super::{
    error, CreatedVault, PairingRequest, ProbeState, Scopes, SyncConflict, SyncMode, SyncScope,
    SyncState, SyncStatus, Versions,
};
use crate::{BackendError, OpenLessBackend, SecretValue};
use std::time::Duration;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum ConnectionState {
    Configure,
    Manage,
    RetryDisconnect,
}

impl ConnectionState {
    pub fn from_status(status: &SyncStatus) -> Self {
        // Core persists this warning before deleting secrets. After a restart
        // the error may be absent or describe the remote session instead.
        if status.warning_code.as_deref() == Some("cleanup_pending") {
            Self::RetryDisconnect
        } else if status.mode == SyncMode::Disabled {
            Self::Configure
        } else {
            Self::Manage
        }
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum SetupStage {
    Method,
    Vault,
    SaveKey,
    Manage,
    Blocked,
    Cleanup,
}

impl SyncStatus {
    pub fn setup_stage(&self, awaiting_key: bool) -> SetupStage {
        if awaiting_key {
            return SetupStage::SaveKey;
        }
        match ConnectionState::from_status(self) {
            ConnectionState::RetryDisconnect => SetupStage::Cleanup,
            _ if matches!(
                self.state,
                SyncState::Locked | SyncState::NeedsRecovery | SyncState::Revoked
            ) =>
            {
                SetupStage::Blocked
            }
            ConnectionState::Configure => SetupStage::Method,
            ConnectionState::Manage if self.remote_pin.is_none() => SetupStage::Vault,
            ConnectionState::Manage => SetupStage::Manage,
        }
    }

    pub fn needs_official_login(&self) -> bool {
        self.mode == SyncMode::OfficialWebDav
            && self.error_code.as_deref() == Some("sign_in_required")
    }
}

pub const SYNC_DELAY: Duration = Duration::from_millis(900);
pub const RETRY_DELAY: Duration = Duration::from_secs(30);

pub fn retryable_failure(reason: &str) -> bool {
    matches!(
        reason,
        "busy"
            | "runtime_busy"
            | "sync_documents_source_changed"
            | "transport_failed"
            | "rate_limited"
    )
}

pub fn can_sync(status: &SyncStatus) -> bool {
    status.mode != SyncMode::Disabled
        && status.device_id.is_some()
        && status.remote_pin.is_some()
        && matches!(
            status.state,
            SyncState::Ready | SyncState::Conflict | SyncState::Error
        )
}

pub fn attention_cleared(status: &SyncStatus) -> bool {
    matches!(status.state, SyncState::Ready | SyncState::Unconfigured)
        && status.conflict_count == 0
        && status.error_code.is_none()
        && !matches!(
            status.warning_code.as_deref(),
            Some("cleanup_pending" | "session_revocation_unconfirmed")
        )
}

fn full_fingerprint(value: &str) -> bool {
    value.len() == 43
        && value
            .bytes()
            .all(|byte| byte.is_ascii_alphanumeric() || matches!(byte, b'-' | b'_'))
}

pub fn safe_conflict(item: &SyncConflict) -> bool {
    item.scope != SyncScope::Credentials
        || (item
            .conflict_id
            .strip_prefix("credentials:")
            .is_some_and(full_fingerprint)
            && item
                .reviewed_versions
                .iter()
                .flatten()
                .all(|text| full_fingerprint(text)))
}

/// Only kept while reconnecting. Never persist a phrase in settings or UI snapshots.
pub struct PendingRecovery {
    pub mode: SyncMode,
    phrase: SecretValue,
    receipt: Option<String>,
    pass: Option<SecretValue>,
}

impl PendingRecovery {
    pub fn resume(
        pending: &mut Option<Self>,
        status: &SyncStatus,
        awaiting_key: bool,
    ) -> Option<Command> {
        if status.setup_stage(awaiting_key) != SetupStage::Vault
            || status.device_id.is_some()
            || pending.as_ref()?.mode != status.mode
        {
            return None;
        }
        let request = pending.take()?;
        Some(Command::Recover(
            request.phrase.into_exposed(),
            request.receipt,
            request.pass.map(SecretValue::into_exposed),
        ))
    }
}

#[derive(Debug, PartialEq, Eq)]
pub enum InputError {
    MissingField,
    InvalidWebDav,
    InvalidPassphrase,
    InvalidPhrase,
    VerificationRequired,
}

#[derive(Clone, Copy)]
pub enum Form {
    Custom,
    Create,
    Pair,
    Enroll,
    Approve,
    Recover,
    Unlock,
    Change,
}

fn optional(value: String) -> Option<String> {
    (!value.is_empty()).then_some(value)
}

fn passphrase(value: String) -> Result<Option<String>, InputError> {
    if !value.is_empty() && !(12..=512).contains(&value.len()) {
        return Err(InputError::InvalidPassphrase);
    }
    Ok(optional(value))
}

impl Form {
    pub fn command(self, values: Vec<String>) -> Result<Command, InputError> {
        let mut values = values.into_iter();
        let mut next = || values.next().ok_or(InputError::MissingField);
        Ok(match self {
            Self::Custom => Command::Probe(
                WebDav::new(next()?, next()?, next()?).ok_or(InputError::InvalidWebDav)?,
            ),
            Self::Create => Command::Create(passphrase(next()?)?),
            Self::Pair => Command::Pair(next()?, next()?),
            Self::Enroll => Command::Enroll(next()?, passphrase(next()?)?),
            Self::Approve => {
                let request = next()?;
                let fingerprint = next()?;
                if !full_fingerprint(&fingerprint) || request.is_empty() {
                    return Err(InputError::VerificationRequired);
                }
                Command::Approve(request, fingerprint)
            }
            Self::Recover => {
                let phrase = next()?;
                if phrase.trim().is_empty() {
                    return Err(InputError::InvalidPhrase);
                }
                Command::Recover(phrase, optional(next()?), passphrase(next()?)?)
            }
            Self::Unlock => Command::Unlock(next()?),
            Self::Change => Command::Change(optional(next()?), passphrase(next()?)?),
        })
    }
}

pub struct WebDav {
    pub url: String,
    username: String,
    password: SecretValue,
}

impl WebDav {
    pub fn new(url: String, username: String, password: String) -> Option<Self> {
        let url = url.trim();
        let parsed = url::Url::parse(url).ok()?;
        (parsed.scheme() == "https"
            && parsed.has_host()
            && parsed.username().is_empty()
            && parsed.password().is_none()
            && parsed.query().is_none()
            && parsed.fragment().is_none()
            && !password.is_empty())
        .then(|| Self {
            url: url.into(),
            username,
            password: SecretValue::new(password),
        })
    }
}

pub enum Command {
    Official,
    Probe(WebDav),
    Connect(WebDav),
    Create(Option<String>),
    Pair(String, String),
    Approve(String, String),
    Receipt(String),
    Enroll(String, Option<String>),
    Recover(String, Option<String>, Option<String>),
    Unlock(String),
    Lock,
    Change(Option<String>, Option<String>),
    Devices,
    Revoke(String),
    Rotate,
    Scopes(Scopes),
    Conflicts,
    Resolve(String, Versions, Option<String>),
    Disconnect,
    Restart(Box<SyncStatus>, Option<PendingRecovery>),
    Sync,
}

pub enum Outcome {
    Tested(WebDav),
    Connected(Option<String>),
    Restart(Option<PendingRecovery>),
    Created(CreatedVault),
    Request(PairingRequest),
    Receipt(String),
    Devices(Vec<String>),
    Conflicts(Vec<SyncConflict>),
    Clear,
    Updated,
}

fn same_binding(expected: &SyncStatus, current: &SyncStatus) -> bool {
    current.state != SyncState::Syncing
        && expected.mode == current.mode
        && expected.vault_address == current.vault_address
        && expected.device_id == current.device_id
}

impl Command {
    pub fn official(signed_in: Option<bool>) -> Option<Self> {
        (signed_in == Some(true)).then_some(Self::Official)
    }

    pub fn revoke(current: Option<&str>, target: &str, devices: &[String]) -> Option<Self> {
        (current.is_some_and(|id| id != target) && devices.iter().any(|id| id == target))
            .then(|| Self::Revoke(target.to_owned()))
    }

    pub fn for_binding(self, binding: Option<&SyncStatus>) -> Self {
        match (self, binding) {
            (Self::Recover(phrase, receipt, pass), Some(expected)) => {
                let request = PendingRecovery {
                    mode: expected.mode,
                    phrase: SecretValue::new(phrase),
                    receipt,
                    pass: pass.map(SecretValue::new),
                };
                Self::Restart(Box::new(expected.clone()), Some(request))
            }
            (command, _) => command,
        }
    }

    pub fn follow_up(&self) -> FollowUp {
        let joining = matches!(self, Self::Enroll(..) | Self::Recover(..));
        let schedule_sync = joining || matches!(self, Self::Unlock(_) | Self::Official);
        FollowUp {
            joined: joining,
            schedule_sync,
            refresh_devices: schedule_sync
                || matches!(
                    self,
                    Self::Sync
                        | Self::Revoke(_)
                        | Self::Approve(..)
                        | Self::Rotate
                        | Self::Scopes(_)
                        | Self::Resolve(..)
                ),
        }
    }

    pub fn blocked_by_cleanup(&self, status: &SyncStatus) -> bool {
        ConnectionState::from_status(status) == ConnectionState::RetryDisconnect
            && !matches!(self, Self::Disconnect)
    }

    pub fn resolve(item: &SyncConflict, choice: Option<String>) -> Option<Self> {
        item.reviewed_versions.contains(&choice).then(|| {
            Self::Resolve(
                item.conflict_id.clone(),
                item.reviewed_versions.clone(),
                choice,
            )
        })
    }

    pub fn scope(mut scopes: Scopes, scope: SyncScope, enabled: bool) -> Self {
        if enabled {
            scopes.insert(scope);
        } else {
            scopes.remove(&scope);
        }
        scopes.insert(SyncScope::Core);
        Self::Scopes(scopes)
    }

    pub async fn run(self, core: &OpenLessBackend) -> Result<Outcome, BackendError> {
        // A stale dialog may outlive an interrupted disconnect.
        if core
            .sync_status()
            .is_ok_and(|status| self.blocked_by_cleanup(&status))
        {
            return Err(error("cleanup_pending"));
        }
        let defaults = [SyncScope::Core].into();
        let outcome = match self {
            Self::Official => {
                let status = core.sync_status()?;
                let scopes = if status.mode == SyncMode::OfficialWebDav {
                    status.scopes
                } else {
                    defaults
                };
                core.sync_configure_official(scopes).await?;
                Outcome::Connected(None)
            }
            Self::Probe(login) => {
                let result = core
                    .sync_probe_webdav(
                        login.url.clone(),
                        login.username.clone(),
                        login.password.expose_secret().into(),
                    )
                    .await?;
                if result != ProbeState::Passed {
                    return Err(error("probe_failed"));
                }
                Outcome::Tested(login)
            }
            Self::Connect(login) => {
                // Keep only the origin for the advanced view. Paths may include secrets.
                let origin = url::Url::parse(&login.url)
                    .ok()
                    .map(|u| u.origin().ascii_serialization());
                core.sync_configure_custom_webdav(
                    login.url,
                    login.username,
                    login.password.into_exposed(),
                    defaults,
                )
                .await?;
                Outcome::Connected(origin)
            }
            Self::Create(pass) => Outcome::Created(core.sync_create_vault(pass).await?),
            Self::Pair(address, pin) => {
                Outcome::Request(core.sync_pairing_request(address, pin).await?)
            }
            Self::Approve(request, fingerprint) => {
                Outcome::Receipt(core.sync_approve_device(request, fingerprint).await?)
            }
            Self::Receipt(id) => Outcome::Receipt(core.sync_device_receipt(id).await?),
            Self::Enroll(receipt, pass) => {
                core.sync_enroll_device(receipt, pass).await?;
                Outcome::Clear
            }
            Self::Recover(phrase, receipt, pass) => {
                core.sync_recover_with_phrase(phrase, receipt, pass).await?;
                Outcome::Clear
            }
            Self::Unlock(pass) => {
                core.sync_unlock(pass).await?;
                Outcome::Updated
            }
            Self::Lock => {
                core.sync_lock().await?;
                Outcome::Clear
            }
            Self::Change(old, new) => {
                core.sync_change_local_passphrase(old, new).await?;
                Outcome::Updated
            }
            Self::Devices => Outcome::Devices(core.sync_list_devices().await?),
            Self::Revoke(id) => {
                core.sync_revoke_device(id).await?;
                Outcome::Clear
            }
            Self::Rotate => {
                core.sync_rotate_keys().await?;
                Outcome::Clear
            }
            Self::Scopes(scopes) => {
                let status = core.sync_set_scopes(scopes).await?;
                if status.remote_pin.is_some() {
                    core.sync_now().await?;
                }
                Outcome::Conflicts(Vec::new())
            }
            Self::Conflicts => Outcome::Conflicts(core.sync_list_conflicts().await?),
            Self::Resolve(id, versions, choice) => {
                let status = core.sync_resolve_conflict(id, versions, choice).await?;
                if status.conflict_count == 0 {
                    Outcome::Conflicts(vec![])
                } else {
                    Outcome::Conflicts(core.sync_list_conflicts().await?)
                }
            }
            Self::Disconnect => {
                core.sync_disconnect(true).await?;
                Outcome::Clear
            }
            Self::Restart(expected, recovery) => {
                let status = core.sync_status()?;
                if !same_binding(&expected, &status) {
                    return Err(error("stale_binding"));
                }
                if let Some(plan) = &recovery {
                    status
                        .check_recovery_key(plan.phrase.expose_secret(), plan.receipt.as_deref())?;
                }
                core.sync_disconnect(true).await?;
                Outcome::Restart(recovery)
            }
            Self::Sync => {
                core.sync_now().await?;
                Outcome::Updated
            }
        };
        Ok(outcome)
    }
}

pub struct FollowUp {
    pub joined: bool,
    pub schedule_sync: bool,
    pub refresh_devices: bool,
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn reset_confirmation_cannot_target_another_vault_or_an_active_write() {
        let expected = SyncStatus {
            mode: SyncMode::OfficialWebDav,
            state: SyncState::Locked,
            vault_address: Some("original".into()),
            device_id: Some("here".into()),
            ..Default::default()
        };
        assert!(same_binding(&expected, &expected));
        for different in [
            SyncStatus {
                mode: SyncMode::CustomWebDav,
                ..expected.clone()
            },
            SyncStatus {
                vault_address: Some("replacement".into()),
                ..expected.clone()
            },
            SyncStatus {
                device_id: Some("elsewhere".into()),
                ..expected.clone()
            },
            SyncStatus {
                state: SyncState::Syncing,
                ..expected.clone()
            },
        ] {
            assert!(!same_binding(&expected, &different));
        }
    }

    #[test]
    fn verified_endpoint_retains_the_supplied_login_and_rejects_embedded_credentials() {
        for invalid in [
            "http://dav.example/",
            "https://user:pass@dav.example/",
            "https://dav.example/?token=x",
        ] {
            assert!(WebDav::new(invalid.into(), String::new(), "token".into()).is_none());
        }
        let login = WebDav::new(
            "https://dav.example/".into(),
            "user".into(),
            " pass ".into(),
        )
        .unwrap();
        assert_eq!(login.username, "user");
        assert_eq!(login.password.expose_secret(), " pass ");
    }

    #[test]
    fn recovery_stays_bound_and_is_consumed_only_once() {
        let mut status = SyncStatus {
            mode: SyncMode::CustomWebDav,
            ..Default::default()
        };
        let command = Form::Recover
            .command(vec!["phrase".into(), "".into(), "a".repeat(12)])
            .unwrap();
        let Command::Restart(_, mut pending) = command.for_binding(Some(&status)) else {
            panic!()
        };
        status.mode = SyncMode::OfficialWebDav;
        assert!(PendingRecovery::resume(&mut pending, &status, false).is_none());
        status.mode = SyncMode::CustomWebDav;
        status.device_id = Some("bound".into());
        assert!(PendingRecovery::resume(&mut pending, &status, false).is_none());
        status.device_id = None;
        assert!(PendingRecovery::resume(&mut pending, &status, true).is_none());
        assert!(
            matches!(PendingRecovery::resume(&mut pending,&status,false), Some(Command::Recover(key,None,Some(pass))) if key == "phrase" && pass == "a".repeat(12))
        );
        assert!(pending.is_none());
    }

    fn submit<const N: usize>(form: Form, values: [&str; N]) -> Command {
        form.command(values.map(str::to_owned).into()).unwrap()
    }

    #[test]
    fn sync_attention_survives_navigation_transient_states_and_partial_resolution() {
        let mut status = SyncStatus::default();
        assert!(attention_cleared(&status));
        for state in [SyncState::Ready, SyncState::Unconfigured] {
            status.state = state;
            status.conflict_count = 1;
            assert!(!attention_cleared(&status));
            status.conflict_count = 0;
            status.error_code = Some("transport_failed".into());
            assert!(!attention_cleared(&status));
            status.error_code = None;
            for warning in ["cleanup_pending", "session_revocation_unconfirmed"] {
                status.warning_code = Some(warning.into());
                assert!(!attention_cleared(&status));
            }
            status.warning_code = None;
            assert!(attention_cleared(&status));
        }
        for state in [
            SyncState::Conflict,
            SyncState::Syncing,
            SyncState::Locked,
            SyncState::Error,
            SyncState::NeedsRecovery,
            SyncState::Revoked,
        ] {
            status.state = state;
            assert!(!attention_cleared(&status));
        }
    }

    #[test]
    fn optional_scopes_are_independent_and_core_cannot_be_removed() {
        let scopes = SyncStatus::default().scopes;
        assert_eq!(scopes, [SyncScope::Core].into());
        let Command::Scopes(scopes) = Command::scope(scopes, SyncScope::Credentials, true) else {
            panic!()
        };
        assert_eq!(scopes, [SyncScope::Core, SyncScope::Credentials].into());
        let Command::Scopes(scopes) = Command::scope(scopes, SyncScope::History, true) else {
            panic!()
        };
        let Command::Scopes(scopes) = Command::scope(scopes, SyncScope::Credentials, false) else {
            panic!()
        };
        let Command::Scopes(scopes) = Command::scope(scopes, SyncScope::Core, false) else {
            panic!()
        };
        assert_eq!(scopes, [SyncScope::Core, SyncScope::History].into());
    }

    #[test]
    fn conflict_submission_includes_exact_reviewed_set_and_explicit_deletion() {
        let mut item = SyncConflict {
            conflict_id: "credentials:opaque".into(),
            scope: SyncScope::Credentials,
            reviewed_versions: [
                Some("fingerprint-1".into()),
                Some("fingerprint-2".into()),
                None,
            ]
            .into(),
        };
        for choice in &item.reviewed_versions {
            let Some(Command::Resolve(id, versions, selected)) =
                Command::resolve(&item, choice.clone())
            else {
                panic!()
            };
            assert_eq!(id, item.conflict_id);
            assert_eq!(versions, item.reviewed_versions);
            assert_eq!(&selected, choice);
        }
        assert!(Command::resolve(&item, Some("unreviewed".into())).is_none());
        item.reviewed_versions.remove(&None);
        assert!(Command::resolve(&item, None).is_none());
    }

    #[test]
    fn locked_or_incomplete_vault_never_runs_automatically() {
        let mut status = SyncStatus {
            mode: SyncMode::OfficialWebDav,
            device_id: Some("id".into()),
            ..Default::default()
        };
        assert!(!can_sync(&status));
        status.remote_pin = Some("{}".into());
        for state in [
            SyncState::Locked,
            SyncState::NeedsRecovery,
            SyncState::Revoked,
            SyncState::Syncing,
        ] {
            status.state = state;
            assert!(!can_sync(&status));
        }
        status.state = SyncState::Ready;
        assert!(can_sync(&status));
        assert!(matches!(submit(Form::Unlock,[""]),Command::Unlock(p) if p.is_empty()));
        assert!(matches!(
            submit(Form::Change, ["current", ""]),
            Command::Change(Some(_), None)
        ));
    }

    #[test]
    fn malformed_credential_candidates_never_reach_the_review_surface() {
        let mut item = SyncConflict {
            conflict_id: format!("credentials:{}", "a".repeat(43)),
            scope: SyncScope::Credentials,
            reviewed_versions: [Some("a".repeat(43)), None].into(),
        };
        assert!(safe_conflict(&item));
        item.reviewed_versions
            .insert(Some("synthetic-plaintext".into()));
        assert!(!safe_conflict(&item));
        assert!(Form::Approve
            .command(vec!["{}".into(), "truncated".into()])
            .is_err());
    }

    #[test]
    fn interrupted_disconnect_replaces_setup_until_cleanup_finishes() {
        let mut status = SyncStatus {
            mode: SyncMode::Disabled,
            warning_code: Some("cleanup_pending".into()),
            ..Default::default()
        };
        let login =
            || WebDav::new("https://dav.example/".into(), String::new(), "token".into()).unwrap();
        let setup = [
            Command::Official,
            Command::Probe(login()),
            Command::Connect(login()),
        ];
        for (state, error) in [
            (SyncState::Error, Some("cleanup_pending")),
            (SyncState::Error, Some("local_storage_unavailable")),
            (SyncState::Unconfigured, None),
            (
                SyncState::Unconfigured,
                Some("session_revocation_unconfirmed"),
            ),
        ] {
            status.state = state;
            status.error_code = error.map(str::to_owned);
            assert_eq!(
                ConnectionState::from_status(&status),
                ConnectionState::RetryDisconnect
            );
            assert!(!Command::Disconnect.blocked_by_cleanup(&status));
            assert!(setup
                .iter()
                .all(|command| command.blocked_by_cleanup(&status)));
        }

        for warning in [None, Some("session_revocation_unconfirmed")] {
            let cleared = SyncStatus {
                warning_code: warning.map(str::to_owned),
                ..Default::default()
            };
            assert_eq!(
                ConnectionState::from_status(&cleared),
                ConnectionState::Configure
            );
            assert!(setup
                .iter()
                .all(|command| !command.blocked_by_cleanup(&cleared)));
        }
    }
}
