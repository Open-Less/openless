use super::{LocalRecoveryKind, LocalRecoveryReport, QuarantineRecord};
pub fn has_local_recovery_issue(report: &LocalRecoveryReport) -> bool {
    report.kind != LocalRecoveryKind::Healthy
        || report.sync_fenced
        || report.active_restore_in_progress
}

pub fn can_retry_local_recovery(report: &LocalRecoveryReport) -> bool {
    report.can_retry_recovery && !report.active_restore_in_progress
}

pub fn can_quarantine_local_recovery(report: &LocalRecoveryReport) -> bool {
    report.can_quarantine && !report.active_restore_in_progress
}

pub fn can_accept_quarantined_local(report: &LocalRecoveryReport) -> bool {
    report.can_accept_quarantined_local
        && report.active_quarantine.is_some()
        && !report.active_restore_in_progress
}

pub fn active_quarantine(report: &LocalRecoveryReport) -> Option<&QuarantineRecord> {
    report.active_quarantine.as_ref()
}

pub fn can_inspect_active_quarantine(report: &LocalRecoveryReport) -> bool {
    !report.active_restore_in_progress
        && active_quarantine(report).is_some_and(|record| record.can_inspect_journal)
}

pub enum RecoveryAction {
    Retry,
    Quarantine,
    AcceptLocal(String),
}

impl RecoveryAction {
    pub async fn execute(
        self,
        core: &crate::OpenLessBackend,
    ) -> Result<LocalRecoveryReport, crate::BackendError> {
        match self {
            Self::Retry => core.retry_local_sync_recovery().await,
            Self::Quarantine => core.quarantine_local_sync_recovery().await,
            Self::AcceptLocal(quarantine_id) => {
                core.accept_quarantined_local_state(&quarantine_id).await
            }
        }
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
        q.active_quarantine.as_mut().unwrap().can_inspect_journal = false;
        assert!(!can_inspect_active_quarantine(&q));
    }
}
