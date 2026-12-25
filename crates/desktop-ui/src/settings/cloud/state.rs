use super::{Intent, Status};
use openless_core::{
    cloud_sync_e2ee::{
        AuthState, CONSENT_VERSION, DEFAULT_SYNC_SERVICE_ORIGIN, KeyState, SyncState,
    },
    cloud_sync_e2ee_store::{
        CandidateImageMatch, LocalRecoveryKind, LocalRecoveryReport, QuarantineRecord,
    },
};

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(super) enum AuthTarget {
    Github,
    CustomServer,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(super) enum AuthAccess {
    SessionSignedIn,
    GithubCredentialAvailable,
    CustomTokenConfigured,
    CheckingHostCredential,
    HostCredentialUnavailable,
    ReauthRequired { host_credential_available: bool },
    SignedOut,
    OriginMismatch,
}

impl AuthAccess {
    pub(super) fn is_session_signed_in(self) -> bool {
        self == Self::SessionSignedIn
    }

    pub(super) fn can_toggle(self) -> bool {
        matches!(
            self,
            Self::SessionSignedIn | Self::GithubCredentialAvailable | Self::CustomTokenConfigured
        )
    }
}

pub(super) struct AccessInput<'a> {
    pub(super) status: &'a Status,
    pub(super) custom_server_origin: Option<&'a str>,
    pub(super) marketplace_signed_in: Option<bool>,
    pub(super) market_loading: bool,
    pub(super) signed_out_custom_origin: Option<&'a str>,
}

pub(super) fn normalized_origin(raw: Option<&str>) -> Option<&str> {
    raw.map(str::trim)
        .filter(|value| !value.is_empty())
        .map(|value| value.trim_end_matches('/'))
}

pub(super) fn same_origin(left: &str, right: &str) -> bool {
    left.trim().trim_end_matches('/') == right.trim().trim_end_matches('/')
}

pub(super) fn resolve_access(input: AccessInput<'_>) -> (AuthTarget, AuthAccess) {
    let target = match normalized_origin(input.custom_server_origin) {
        Some(custom) => {
            if !same_origin(&input.status.service_origin, custom) {
                return (AuthTarget::CustomServer, AuthAccess::OriginMismatch);
            }
            AuthTarget::CustomServer
        }
        None => AuthTarget::Github,
    };

    let host_credential_available =
        target == AuthTarget::Github && input.marketplace_signed_in == Some(true);

    let access = match input.status.auth_state {
        AuthState::SignedIn => {
            if input.status.account.is_none() {
                AuthAccess::ReauthRequired {
                    host_credential_available,
                }
            } else if target == AuthTarget::Github && input.marketplace_signed_in == Some(false) {
                AuthAccess::SignedOut
            } else {
                AuthAccess::SessionSignedIn
            }
        }
        AuthState::Expired => AuthAccess::ReauthRequired {
            host_credential_available,
        },
        AuthState::SignedOut => match target {
            AuthTarget::CustomServer => {
                if input
                    .signed_out_custom_origin
                    .is_some_and(|origin| same_origin(origin, &input.status.service_origin))
                {
                    AuthAccess::SignedOut
                } else {
                    AuthAccess::CustomTokenConfigured
                }
            }
            AuthTarget::Github => match input.marketplace_signed_in {
                Some(true) => AuthAccess::GithubCredentialAvailable,
                Some(false) => AuthAccess::SignedOut,
                None if input.market_loading => AuthAccess::CheckingHostCredential,
                None => AuthAccess::HostCredentialUnavailable,
            },
        },
    };
    (target, access)
}

pub(super) fn status_state_key(
    status: &Status,
    access: AuthAccess,
    consent_current: bool,
) -> &'static str {
    if matches!(
        access,
        AuthAccess::GithubCredentialAvailable | AuthAccess::CustomTokenConfigured
    ) {
        if status.recovery_required || status.sync_state == SyncState::RecoveryRequired {
            return "cloudSyncE2ee.states.recovery_required";
        }
        return match status.sync_state {
            SyncState::Syncing => "cloudSyncE2ee.states.syncing",
            SyncState::Failed => "cloudSyncE2ee.states.failed",
            SyncState::OutcomeUnknown => "cloudSyncE2ee.states.outcome_unknown",
            _ if status.enabled && consent_current && status.key_state != KeyState::Unlocked => {
                "cloudSyncE2ee.states.unlock_required"
            }
            _ => "cloudSyncE2ee.states.disabled",
        };
    }

    match status.sync_state {
        SyncState::Disabled => "cloudSyncE2ee.states.disabled",
        SyncState::SignInRequired => "cloudSyncE2ee.states.sign_in_required",
        SyncState::UnlockRequired => "cloudSyncE2ee.states.unlock_required",
        SyncState::Ready => "cloudSyncE2ee.states.ready",
        SyncState::Pending => "cloudSyncE2ee.states.pending",
        SyncState::Syncing => "cloudSyncE2ee.states.syncing",
        SyncState::Conflict => "cloudSyncE2ee.states.conflict",
        SyncState::Failed => "cloudSyncE2ee.states.failed",
        SyncState::OutcomeUnknown => "cloudSyncE2ee.states.outcome_unknown",
        SyncState::RecoveryRequired => "cloudSyncE2ee.states.recovery_required",
    }
}

pub(super) fn can_offer_unlock(status: &Status, consent_current: bool) -> bool {
    status.key_state != KeyState::Unlocked
        && (status.has_cloud_snapshot == Some(true)
            || (status.has_cloud_snapshot.is_none() && status.enabled && consent_current))
}

pub(super) fn needs_disclosure(
    status: &Status,
    intent: Intent,
    unverified_custom_origin: Option<&str>,
) -> bool {
    if status.consent_version.as_deref() != Some(CONSENT_VERSION) {
        return true;
    }
    if unverified_custom_origin
        .is_some_and(|origin| same_origin(origin, &status.service_origin))
    {
        return true;
    }
    intent == Intent::Enable
        && status.auth_state == AuthState::Expired
        && status
            .last_error
            .as_ref()
            .is_some_and(|error| error.code == "account_changed")
}

pub(super) fn should_clear_marketplace_login_on_logout(
    custom_server_origin: Option<&str>,
    scope_origin: &str,
) -> bool {
    normalized_origin(custom_server_origin).is_none()
        && same_origin(scope_origin, DEFAULT_SYNC_SERVICE_ORIGIN)
}

pub(super) fn has_local_recovery_issue(report: &LocalRecoveryReport) -> bool {
    report.kind != LocalRecoveryKind::Healthy
        || report.sync_fenced
        || report.active_restore_in_progress
}

pub(super) fn can_retry_local_recovery(report: &LocalRecoveryReport) -> bool {
    report.can_retry_recovery && !report.active_restore_in_progress
}

pub(super) fn can_quarantine_local_recovery(report: &LocalRecoveryReport) -> bool {
    report.can_quarantine && !report.active_restore_in_progress
}

pub(super) fn can_accept_quarantined_local(report: &LocalRecoveryReport) -> bool {
    report.can_accept_quarantined_local
        && report.active_quarantine.is_some()
        && !report.active_restore_in_progress
}

pub(super) fn active_quarantine(report: &LocalRecoveryReport) -> Option<&QuarantineRecord> {
    report.active_quarantine.as_ref()
}

pub(super) fn can_inspect_active_quarantine(report: &LocalRecoveryReport) -> bool {
    !report.active_restore_in_progress
        && active_quarantine(report).is_some_and(|record| record.can_inspect_journal)
}

/// Shows the separate remote-cache reset action ONLY when Core reports ordinary remote
/// cache recovery with NO pending local restore transaction, dirty metadata, or fence.
pub(super) fn can_reset_remote_cache(
    report: Option<&LocalRecoveryReport>,
    status: Option<&Status>,
) -> bool {
    let Some(report) = report else {
        return false;
    };
    let Some(status) = status else {
        return false;
    };
    !has_local_recovery_issue(report)
        && (status.recovery_required || status.sync_state == SyncState::RecoveryRequired)
}

pub(super) fn recovery_kind_key(kind: &LocalRecoveryKind) -> &'static str {
    match kind {
        LocalRecoveryKind::Healthy => "cloudSyncE2ee.localRecovery.kinds.healthy",
        LocalRecoveryKind::SyncMetadataDirty => "cloudSyncE2ee.localRecovery.kinds.metadataDirty",
        LocalRecoveryKind::PendingRestore => "cloudSyncE2ee.localRecovery.kinds.pendingRestore",
        LocalRecoveryKind::Quarantined => "cloudSyncE2ee.localRecovery.kinds.quarantined",
        LocalRecoveryKind::IdentityUnavailable => {
            "cloudSyncE2ee.localRecovery.kinds.identityUnavailable"
        }
    }
}

pub(super) fn quarantine_reason_key(reason: &str) -> &'static str {
    match reason {
        "device_identity_fault" => "cloudSyncE2ee.localRecovery.reasons.deviceIdentityFault",
        "gate_metadata_fault" => "cloudSyncE2ee.localRecovery.reasons.gateMetadataFault",
        "uncertain_interrupted_restore" => {
            "cloudSyncE2ee.localRecovery.reasons.uncertainInterruptedRestore"
        }
        "interrupted_restore_unready" => {
            "cloudSyncE2ee.localRecovery.reasons.interruptedRestoreUnready"
        }
        "sync_metadata_dirty" => "cloudSyncE2ee.localRecovery.reasons.syncMetadataDirty",
        _ => "cloudSyncE2ee.localRecovery.reasons.unknown",
    }
}

pub(super) fn candidate_match_key(local_match: CandidateImageMatch) -> &'static str {
    match local_match {
        CandidateImageMatch::MatchesBefore => "cloudSyncE2ee.localRecovery.match.before",
        CandidateImageMatch::MatchesAfter => "cloudSyncE2ee.localRecovery.match.after",
        CandidateImageMatch::MatchesBoth => "cloudSyncE2ee.localRecovery.match.both",
        CandidateImageMatch::Diverged => "cloudSyncE2ee.localRecovery.match.diverged",
        CandidateImageMatch::LocalUnreadable => "cloudSyncE2ee.localRecovery.match.unreadable",
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use openless_core::cloud_sync_e2ee::{SyncAccount, SyncFailure};

    fn status(origin: &str) -> Status {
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
            service_origin: origin.into(),
            consent_version: None,
            backup_retention_days: None,
            key_remembered: false,
        }
    }

    fn account() -> SyncAccount {
        SyncAccount {
            github_id: "42".into(),
            login: "octocat".into(),
        }
    }

    #[test]
    fn github_signed_out_distinguishes_host_credential_states() {
        let s = status(DEFAULT_SYNC_SERVICE_ORIGIN);
        let (target, available) = resolve_access(AccessInput {
            status: &s,
            custom_server_origin: None,
            marketplace_signed_in: Some(true),
            market_loading: false,
            signed_out_custom_origin: None,
        });
        assert_eq!(target, AuthTarget::Github);
        assert_eq!(available, AuthAccess::GithubCredentialAvailable);
        assert!(available.can_toggle());
        assert!(!available.is_session_signed_in());

        let (_, signed_out) = resolve_access(AccessInput {
            status: &s,
            custom_server_origin: None,
            marketplace_signed_in: Some(false),
            market_loading: false,
            signed_out_custom_origin: None,
        });
        assert_eq!(signed_out, AuthAccess::SignedOut);
        assert!(!signed_out.can_toggle());

        let (_, checking) = resolve_access(AccessInput {
            status: &s,
            custom_server_origin: None,
            marketplace_signed_in: None,
            market_loading: true,
            signed_out_custom_origin: None,
        });
        assert_eq!(checking, AuthAccess::CheckingHostCredential);
        assert!(!checking.can_toggle());

        let (_, unavailable) = resolve_access(AccessInput {
            status: &s,
            custom_server_origin: None,
            marketplace_signed_in: None,
            market_loading: false,
            signed_out_custom_origin: None,
        });
        assert_eq!(unavailable, AuthAccess::HostCredentialUnavailable);
        assert!(!unavailable.can_toggle());
    }

    #[test]
    fn signed_in_fails_closed_when_host_signed_out_or_account_missing() {
        let mut s = status(DEFAULT_SYNC_SERVICE_ORIGIN);
        s.auth_state = AuthState::SignedIn;
        s.account = Some(account());

        let (_, lost_host) = resolve_access(AccessInput {
            status: &s,
            custom_server_origin: None,
            marketplace_signed_in: Some(false),
            market_loading: false,
            signed_out_custom_origin: None,
        });
        assert_eq!(lost_host, AuthAccess::SignedOut);
        assert!(!lost_host.is_session_signed_in());

        let mut missing_account = s.clone();
        missing_account.account = None;
        let (_, reauth) = resolve_access(AccessInput {
            status: &missing_account,
            custom_server_origin: None,
            marketplace_signed_in: Some(true),
            market_loading: false,
            signed_out_custom_origin: None,
        });
        assert_eq!(
            reauth,
            AuthAccess::ReauthRequired {
                host_credential_available: true
            }
        );
        assert!(!reauth.is_session_signed_in());

        let mut custom = status("https://sync.example");
        custom.auth_state = AuthState::SignedIn;
        custom.account = Some(account());
        let (target, custom_signed_in) = resolve_access(AccessInput {
            status: &custom,
            custom_server_origin: Some("https://sync.example/"),
            marketplace_signed_in: Some(false),
            market_loading: false,
            signed_out_custom_origin: None,
        });
        assert_eq!(target, AuthTarget::CustomServer);
        assert_eq!(custom_signed_in, AuthAccess::SessionSignedIn);
    }

    #[test]
    fn custom_server_tries_saved_token_unless_signed_out_or_mismatched() {
        let s = status("https://a.example");
        let (target, restart) = resolve_access(AccessInput {
            status: &s,
            custom_server_origin: Some("https://a.example"),
            marketplace_signed_in: Some(false),
            market_loading: false,
            signed_out_custom_origin: None,
        });
        assert_eq!(target, AuthTarget::CustomServer);
        assert_eq!(restart, AuthAccess::CustomTokenConfigured);
        assert!(restart.can_toggle());
        assert!(!restart.is_session_signed_in());

        let (_, signed_out) = resolve_access(AccessInput {
            status: &s,
            custom_server_origin: Some("https://a.example"),
            marketplace_signed_in: Some(true),
            market_loading: false,
            signed_out_custom_origin: Some("https://a.example/"),
        });
        assert_eq!(signed_out, AuthAccess::SignedOut);
        assert!(!signed_out.can_toggle());

        let other = status("https://b.example");
        let (_, switched) = resolve_access(AccessInput {
            status: &other,
            custom_server_origin: Some("https://b.example"),
            marketplace_signed_in: Some(false),
            market_loading: false,
            signed_out_custom_origin: Some("https://a.example"),
        });
        assert_eq!(switched, AuthAccess::CustomTokenConfigured);

        let mut stale_signed_in = status("https://a.example");
        stale_signed_in.auth_state = AuthState::SignedIn;
        stale_signed_in.account = Some(account());
        let (_, mismatch) = resolve_access(AccessInput {
            status: &stale_signed_in,
            custom_server_origin: Some("https://b.example"),
            marketplace_signed_in: Some(true),
            market_loading: false,
            signed_out_custom_origin: None,
        });
        assert_eq!(mismatch, AuthAccess::OriginMismatch);
        assert!(!mismatch.can_toggle());
        assert!(!mismatch.is_session_signed_in());
    }

    #[test]
    fn expired_never_reports_connected_or_leaks_github_to_custom_server() {
        let mut github = status(DEFAULT_SYNC_SERVICE_ORIGIN);
        github.auth_state = AuthState::Expired;
        github.consent_version = Some(CONSENT_VERSION.into());
        github.last_error = Some(SyncFailure {
            code: "account_changed".into(),
            retry_after_seconds: None,
        });
        let (_, access) = resolve_access(AccessInput {
            status: &github,
            custom_server_origin: None,
            marketplace_signed_in: Some(true),
            market_loading: false,
            signed_out_custom_origin: None,
        });
        assert_eq!(
            access,
            AuthAccess::ReauthRequired {
                host_credential_available: true
            }
        );
        assert!(!access.can_toggle());
        assert!(needs_disclosure(&github, Intent::Enable, None));

        let mut custom = status("https://sync.example");
        custom.auth_state = AuthState::Expired;
        let (_, custom_access) = resolve_access(AccessInput {
            status: &custom,
            custom_server_origin: Some("https://sync.example"),
            marketplace_signed_in: Some(true),
            market_loading: false,
            signed_out_custom_origin: None,
        });
        assert_eq!(
            custom_access,
            AuthAccess::ReauthRequired {
                host_credential_available: false
            }
        );
        assert!(!custom_access.can_toggle());
    }

    #[test]
    fn restart_unlock_and_first_enable_disclosure_and_logout_boundaries() {
        let mut first_enable = status(DEFAULT_SYNC_SERVICE_ORIGIN);
        assert_eq!(
            status_state_key(&first_enable, AuthAccess::GithubCredentialAvailable, false),
            "cloudSyncE2ee.states.disabled"
        );
        assert!(!can_offer_unlock(&first_enable, false));
        assert!(needs_disclosure(&first_enable, Intent::Enable, None));

        first_enable.enabled = true;
        first_enable.consent_version = Some(CONSENT_VERSION.into());
        first_enable.sync_state = SyncState::SignInRequired;
        assert_eq!(
            status_state_key(&first_enable, AuthAccess::GithubCredentialAvailable, true),
            "cloudSyncE2ee.states.unlock_required"
        );
        assert!(can_offer_unlock(&first_enable, true));
        assert!(!needs_disclosure(&first_enable, Intent::Unlock, None));

        first_enable.has_cloud_snapshot = Some(false);
        assert!(!can_offer_unlock(&first_enable, true));

        let mut custom = status("https://sync.example");
        custom.consent_version = Some(CONSENT_VERSION.into());
        assert!(needs_disclosure(
            &custom,
            Intent::Enable,
            Some("https://sync.example/")
        ));

        assert!(should_clear_marketplace_login_on_logout(
            None,
            DEFAULT_SYNC_SERVICE_ORIGIN
        ));
        assert!(!should_clear_marketplace_login_on_logout(
            Some("https://sync.example"),
            "https://sync.example"
        ));
        assert!(!should_clear_marketplace_login_on_logout(
            None,
            "https://sync.example"
        ));
    }

    fn base_recovery_report(kind: LocalRecoveryKind) -> LocalRecoveryReport {
        LocalRecoveryReport {
            kind,
            sync_fenced: false,
            active_restore_in_progress: false,
            local_runtime_available: true,
            local_editing_available: true,
            pending_operation_id: None,
            pending_scope_id: None,
            pending_journal_ready: false,
            can_retry_recovery: false,
            can_quarantine: false,
            can_accept_quarantined_local: false,
            active_quarantine: None,
        }
    }

    #[test]
    fn local_recovery_guards_separate_pending_local_and_remote_cache_reset() {
        let healthy = base_recovery_report(LocalRecoveryKind::Healthy);
        let mut remote_corrupt = status(DEFAULT_SYNC_SERVICE_ORIGIN);
        remote_corrupt.recovery_required = true;
        remote_corrupt.sync_state = SyncState::RecoveryRequired;

        assert!(!has_local_recovery_issue(&healthy));
        assert!(can_reset_remote_cache(
            Some(&healthy),
            Some(&remote_corrupt)
        ));
        assert!(!can_reset_remote_cache(None, Some(&remote_corrupt)));

        let mut pending = base_recovery_report(LocalRecoveryKind::PendingRestore);
        pending.sync_fenced = true;
        pending.pending_journal_ready = true;
        pending.can_retry_recovery = true;
        pending.can_quarantine = true;
        assert!(has_local_recovery_issue(&pending));
        assert!(can_retry_local_recovery(&pending));
        assert!(can_quarantine_local_recovery(&pending));
        assert!(!can_accept_quarantined_local(&pending));
        assert!(!can_reset_remote_cache(
            Some(&pending),
            Some(&remote_corrupt)
        ));

        let mut restoring = pending.clone();
        restoring.active_restore_in_progress = true;
        assert!(!can_retry_local_recovery(&restoring));
        assert!(!can_quarantine_local_recovery(&restoring));
        assert!(!can_reset_remote_cache(
            Some(&restoring),
            Some(&remote_corrupt)
        ));
    }

    #[test]
    fn quarantined_recovery_inspection_and_allowlists_fail_closed() {
        let mut q = base_recovery_report(LocalRecoveryKind::Quarantined);
        q.sync_fenced = true;
        q.can_accept_quarantined_local = true;
        q.active_quarantine = Some(QuarantineRecord {
            quarantine_id: "q-1".into(),
            created_at: "2026-12-25T10:00:00Z".into(),
            reason: "uncertain_interrupted_restore".into(),
            previous_operation_id: Some("secret-op".into()),
            previous_scope_id: Some("secret-scope".into()),
            preserved_journal: true,
            can_inspect_journal: true,
            preserved_local_snapshot: true,
            preserved_protected_cache: false,
        });
        assert!(has_local_recovery_issue(&q));
        assert!(can_accept_quarantined_local(&q));
        assert!(can_inspect_active_quarantine(&q));
        assert!(!can_reset_remote_cache(Some(&q), None));
        assert_eq!(
            quarantine_reason_key("uncertain_interrupted_restore"),
            "cloudSyncE2ee.localRecovery.reasons.uncertainInterruptedRestore"
        );
        assert_eq!(
            quarantine_reason_key("unexpected_raw_detail"),
            "cloudSyncE2ee.localRecovery.reasons.unknown"
        );
        assert_eq!(
            candidate_match_key(CandidateImageMatch::Diverged),
            "cloudSyncE2ee.localRecovery.match.diverged"
        );

        q.active_quarantine.as_mut().unwrap().can_inspect_journal = false;
        assert!(!can_inspect_active_quarantine(&q));
    }
}
