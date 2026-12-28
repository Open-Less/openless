use openless_core::local_store::{
    CandidateImageMatch, LocalRecoveryKind, LocalRecoveryReport, QuarantineRecord,
};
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
    fn local_recovery_guards_block_during_active_restore() {
        let healthy = base_recovery_report(LocalRecoveryKind::Healthy);
        assert!(!has_local_recovery_issue(&healthy));
        let mut pending = base_recovery_report(LocalRecoveryKind::PendingRestore);
        pending.sync_fenced = true;
        pending.pending_journal_ready = true;
        pending.can_retry_recovery = true;
        pending.can_quarantine = true;
        assert!(has_local_recovery_issue(&pending));
        assert!(can_retry_local_recovery(&pending));
        assert!(can_quarantine_local_recovery(&pending));
        assert!(!can_accept_quarantined_local(&pending));

        let mut restoring = pending.clone();
        restoring.active_restore_in_progress = true;
        assert!(!can_retry_local_recovery(&restoring));
        assert!(!can_quarantine_local_recovery(&restoring));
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

        q.active_quarantine.as_mut().unwrap().can_inspect_journal = false;
        assert!(!can_inspect_active_quarantine(&q));
    }
}
