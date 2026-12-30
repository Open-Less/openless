pub(super) use openless_core::local_store::recovery::actions::{
    active_quarantine, can_accept_quarantined_local, can_inspect_active_quarantine,
    can_quarantine_local_recovery, can_retry_local_recovery, has_local_recovery_issue,
};
use openless_core::local_store::{CandidateImageMatch, LocalRecoveryKind};

pub(super) fn recovery_kind_key(kind: &LocalRecoveryKind) -> &'static str {
    match kind {
        LocalRecoveryKind::Healthy => "localRecovery.kinds.healthy",
        LocalRecoveryKind::SyncMetadataDirty => "localRecovery.kinds.metadataDirty",
        LocalRecoveryKind::PendingRestore => "localRecovery.kinds.pendingRestore",
        LocalRecoveryKind::Quarantined => "localRecovery.kinds.quarantined",
        LocalRecoveryKind::IdentityUnavailable => "localRecovery.kinds.identityUnavailable",
    }
}

pub(super) fn quarantine_reason_key(reason: &str) -> &'static str {
    match reason {
        "device_identity_fault" => "localRecovery.reasons.deviceIdentityFault",
        "gate_metadata_fault" => "localRecovery.reasons.gateMetadataFault",
        "uncertain_interrupted_restore" => "localRecovery.reasons.uncertainInterruptedRestore",
        "interrupted_restore_unready" => "localRecovery.reasons.interruptedRestoreUnready",
        "sync_metadata_dirty" => "localRecovery.reasons.syncMetadataDirty",
        _ => "localRecovery.reasons.unknown",
    }
}

pub(super) fn candidate_match_key(local_match: CandidateImageMatch) -> &'static str {
    match local_match {
        CandidateImageMatch::MatchesBefore => "localRecovery.match.before",
        CandidateImageMatch::MatchesAfter => "localRecovery.match.after",
        CandidateImageMatch::MatchesBoth => "localRecovery.match.both",
        CandidateImageMatch::Diverged => "localRecovery.match.diverged",
        CandidateImageMatch::LocalUnreadable => "localRecovery.match.unreadable",
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn recovery_reason_allowlists_fail_closed() {
        assert_eq!(
            quarantine_reason_key("uncertain_interrupted_restore"),
            "localRecovery.reasons.uncertainInterruptedRestore"
        );
        assert_eq!(
            quarantine_reason_key("unexpected_raw_detail"),
            "localRecovery.reasons.unknown"
        );
        assert_eq!(
            candidate_match_key(CandidateImageMatch::Diverged),
            "localRecovery.match.diverged"
        );
    }
}
