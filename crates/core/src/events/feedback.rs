//! Session ownership and recovery decisions for recording event consumers.
use super::{RecordingControlAction, RecordingControlRequest};
use crate::types::InsertStatus;
use crate::{
    BackendError, DictationPhase, DictationResult, DictationStateSnapshot as State,
    InsertFallbackPayload, OpenLessBackend, SessionId,
};
use std::collections::HashSet;
use std::time::Duration;

impl State {
    pub fn is_capturing(&self) -> bool {
        matches!(
            self.phase,
            DictationPhase::Starting | DictationPhase::Recording
        )
    }

    pub fn waiting_for_audio(&self) -> bool {
        self.is_capturing() && !self.recording_ready
    }

    pub fn is_background_for(&self, owner: Option<SessionId>) -> bool {
        self.session_id.is_some() && owner.is_some() && self.session_id != owner
    }

    fn pending(&self) -> bool {
        self.session_id.is_some()
            && matches!(
                self.phase,
                DictationPhase::Transcribing
                    | DictationPhase::Polishing
                    | DictationPhase::Inserting
            )
    }
}

pub fn foreground<'a>(capture: &'a State, jobs: &'a [State]) -> Option<&'a State> {
    if capture.session_id.is_some() && (capture.is_capturing() || capture.pending()) {
        Some(capture)
    } else {
        jobs.iter().find(|job| job.pending())
    }
}

#[derive(Default)]
pub struct ProcessingJobs(Vec<State>);

pub struct ProcessingSummary {
    pub count: usize,
    pub translating: bool,
    pub session: Option<SessionId>,
}

impl ProcessingJobs {
    pub fn from_snapshot(mut states: Vec<State>) -> Self {
        states.retain(State::pending);
        Self(states)
    }

    pub fn from_event(states: &[State]) -> Self {
        Self(
            states
                .iter()
                .filter(|state| state.pending())
                .cloned()
                .collect(),
        )
    }

    pub fn is_empty(&self) -> bool {
        self.0.is_empty()
    }

    pub fn first(&self) -> Option<&State> {
        self.0.first()
    }

    pub fn active<'a>(&'a self, capture: &'a State) -> Option<&'a State> {
        foreground(capture, &self.0)
    }

    pub fn others(&self, current: Option<SessionId>) -> ProcessingSummary {
        let mut other = self.0.iter().filter(|job| job.session_id != current);
        let first = other.next();
        ProcessingSummary {
            count: usize::from(first.is_some()) + other.count(),
            translating: first.is_some_and(|job| job.translation_active),
            session: first.and_then(|job| job.session_id),
        }
    }

    /// Re-read only when a terminal event can hand ownership to another active job.
    pub fn next_after(
        &mut self,
        settled: &State,
        refresh: impl FnOnce() -> Vec<State>,
    ) -> Option<&State> {
        if !matches!(
            settled.phase,
            DictationPhase::Completed | DictationPhase::Failed | DictationPhase::Cancelled
        ) || !self
            .0
            .iter()
            .any(|job| job.session_id != settled.session_id)
        {
            return None;
        }
        self.0 = refresh();
        self.0
            .retain(|job| job.pending() && job.session_id != settled.session_id);
        self.first()
    }

    pub fn control_request(
        &self,
        active: Option<SessionId>,
        session_id: SessionId,
        action: RecordingControlAction,
    ) -> Option<RecordingControlRequest> {
        (active == Some(session_id) || self.0.iter().any(|job| job.session_id == Some(session_id)))
            .then_some(RecordingControlRequest { session_id, action })
    }
}

impl RecordingControlRequest {
    pub async fn execute(self, backend: &OpenLessBackend) -> Result<(), BackendError> {
        match self.action {
            RecordingControlAction::Cancel => backend.cancel_dictation(Some(self.session_id)).await,
            RecordingControlAction::Stop => backend
                .stop_dictation_session(self.session_id)
                .await
                .map(|_| ()),
        }
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum DictationFailure {
    EmptyTranscript,
    PermissionDenied,
    InsertFailed,
    AccessRequired,
    ClipboardProtected,
    TargetChanged,
    OutcomeUnknown,
    Other,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum FailureRecovery {
    OpenAccessibility,
    Copy(SessionId),
    None,
}

impl DictationFailure {
    pub fn classify(code: Option<&str>) -> Self {
        match code {
            Some("empty_transcript") => Self::EmptyTranscript,
            Some("PermissionDenied") => Self::PermissionDenied,
            Some("insertFailed") => Self::InsertFailed,
            Some("insertAccessRequired") => Self::AccessRequired,
            Some("insertClipboardProtected") => Self::ClipboardProtected,
            Some("insertTargetChanged" | "input_target_changed") => Self::TargetChanged,
            Some("insertOutcomeUnknown") => Self::OutcomeUnknown,
            _ => Self::Other,
        }
    }

    pub fn reportable(self) -> bool {
        self != Self::EmptyTranscript
    }

    pub fn recovery(self, id: Option<SessionId>, can_open_accessibility: bool) -> FailureRecovery {
        use DictationFailure::*;
        match (self, id) {
            (AccessRequired, _) if can_open_accessibility => FailureRecovery::OpenAccessibility,
            (
                InsertFailed | AccessRequired | ClipboardProtected | TargetChanged | OutcomeUnknown,
                Some(id),
            ) => FailureRecovery::Copy(id),
            _ => FailureRecovery::None,
        }
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Completion {
    Ignore,
    BackgroundFallback,
    OriginalFallback,
    Inserted(u32),
    PasteSent,
    Copied,
    Saved,
}

impl DictationResult {
    pub fn completion_for(&self, owner: Option<SessionId>) -> Completion {
        if Some(self.session_id) != owner {
            return if self.polish_failed {
                Completion::BackgroundFallback
            } else {
                Completion::Ignore
            };
        }
        if self.polish_failed {
            return Completion::OriginalFallback;
        }
        match self.inserted {
            InsertStatus::Inserted => {
                Completion::Inserted(self.polished_text.chars().count() as u32)
            }
            InsertStatus::PasteSent => Completion::PasteSent,
            InsertStatus::CopiedFallback => Completion::Copied,
            InsertStatus::NotRequested => Completion::Saved,
        }
    }
}

#[derive(PartialEq, Eq)]
pub enum Fallback<'a> {
    Ignore,
    ReconcileUnsaved,
    OfferCopy(&'a str),
}

impl InsertFallbackPayload {
    pub fn recovery(
        &self,
        session: Option<SessionId>,
        current: impl FnOnce() -> Option<SessionId>,
    ) -> Fallback<'_> {
        if self.reason == crate::history::UNSAVED_DICTATION {
            return if session.is_some() {
                Fallback::ReconcileUnsaved
            } else {
                Fallback::Ignore
            };
        }
        if current().is_some_and(|id| Some(id) != session) {
            return Fallback::Ignore;
        }
        self.copied_text
            .as_deref()
            .filter(|text| !text.trim().is_empty())
            .map_or(Fallback::Ignore, Fallback::OfferCopy)
    }
}

pub enum RecoveryText {
    Available(String),
    Missing,
    Expired,
}

impl OpenLessBackend {
    pub fn read_unsaved_result(&self, session: SessionId, original: bool) -> RecoveryText {
        match self.unsaved_dictation_text(session, original) {
            Some(text) => RecoveryText::Available(text),
            None if self.has_unsaved_dictation(session) => RecoveryText::Missing,
            None => RecoveryText::Expired,
        }
    }

    pub fn read_failed_dictation_text(
        &self,
        session: SessionId,
    ) -> Result<Option<String>, BackendError> {
        Ok(self
            .read_history_entry(&session.to_string())?
            .and_then(|entry| {
                let text = if entry.final_text.trim().is_empty() {
                    entry.raw_transcript
                } else {
                    entry.final_text
                };
                (!text.is_empty()).then_some(text)
            }))
    }

    pub fn resolve_pending_correction(&self, id: &str, accept: bool) -> Result<bool, BackendError> {
        if accept {
            match self.accept_pending_correction(id) {
                Err(error) if error.message == "learningSourceExpired" => {}
                result => return result.map(|saved| saved.is_some()),
            }
        }
        Ok(self.reject_pending_correction(id))
    }
}

#[derive(Debug, Default, PartialEq, Eq)]
pub struct UnsavedRecoveryPlan {
    pub to_present: Vec<(SessionId, Duration)>,
    pub to_schedule: Vec<(SessionId, Duration)>,
}

pub fn reconcile_unsaved_recovery_plan(
    live: &[(SessionId, Duration)],
    presented: &mut HashSet<SessionId>,
    existing_in_inbox: &[SessionId],
    has_timer: impl Fn(SessionId) -> bool,
    rebuild: bool,
) -> UnsavedRecoveryPlan {
    presented.retain(|id| live.iter().any(|(live_id, _)| live_id == id));

    let mut plan = UnsavedRecoveryPlan::default();
    if !rebuild {
        return plan;
    }

    for &(id, remaining) in live {
        let already_in_inbox = existing_in_inbox.contains(&id);
        let first_time = presented.insert(id);
        if first_time && !already_in_inbox {
            plan.to_present.push((id, remaining));
        }
        if !has_timer(id) {
            plan.to_schedule.push((id, remaining));
        }
    }
    plan
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn reconcile_recovery_plan_handles_drop_replay_dismiss_expiry_and_replacement() {
        let ids: Vec<SessionId> = (0..5).map(|_| SessionId::new()).collect();
        let mut presented = HashSet::new();
        let mut timers = HashSet::new();

        // Dropped event: rebuild preserves Core's remaining TTL rather than a fixed 10 minutes.
        let ttl0 = Duration::from_secs(42);
        let plan = reconcile_unsaved_recovery_plan(
            &[(ids[0], ttl0)],
            &mut presented,
            &[],
            |id| timers.contains(&id),
            true,
        );
        assert_eq!(
            plan,
            UnsavedRecoveryPlan {
                to_present: vec![(ids[0], ttl0)],
                to_schedule: vec![(ids[0], ttl0)],
            }
        );
        timers.insert(ids[0]);

        // Replay or refresh does not re-present or reset the active timer.
        let replay = reconcile_unsaved_recovery_plan(
            &[(ids[0], Duration::from_secs(12))],
            &mut presented,
            &[ids[0]],
            |id| timers.contains(&id),
            true,
        );
        assert_eq!(replay, UnsavedRecoveryPlan::default());

        // Manual close leaves the ID in `presented`, so rebuild will not resurrect it.
        let after_dismiss = reconcile_unsaved_recovery_plan(
            &[(ids[0], Duration::from_secs(10))],
            &mut presented,
            &[],
            |id| timers.contains(&id),
            true,
        );
        assert_eq!(after_dismiss, UnsavedRecoveryPlan::default());
        assert!(presented.contains(&ids[0]));

        // Already-in-inbox entry (e.g. pushed outside reconcile) is adopted without re-pushing.
        let adopted = reconcile_unsaved_recovery_plan(
            &[
                (ids[0], Duration::from_secs(10)),
                (ids[1], Duration::from_secs(90)),
            ],
            &mut presented,
            &[ids[1]],
            |id| timers.contains(&id),
            true,
        );
        assert_eq!(
            adopted,
            UnsavedRecoveryPlan {
                to_present: vec![],
                to_schedule: vec![(ids[1], Duration::from_secs(90))],
            }
        );
        timers.insert(ids[1]);

        // Prune-only mode removes expired entries from `presented` without rebuilding live ones.
        let prune_only = reconcile_unsaved_recovery_plan(
            &[
                (ids[1], Duration::from_secs(80)),
                (ids[2], Duration::from_secs(120)),
            ],
            &mut presented,
            &[ids[1]],
            |id| timers.contains(&id),
            false,
        );
        assert_eq!(prune_only, UnsavedRecoveryPlan::default());
        assert!(!presented.contains(&ids[0]));
        assert!(presented.contains(&ids[1]));
        assert!(!presented.contains(&ids[2]));

        // Fill to four entries, then replace oldest with a fifth entry.
        timers.clear();
        presented.clear();
        let initial_four = [
            (ids[0], Duration::from_secs(30)),
            (ids[1], Duration::from_secs(60)),
            (ids[2], Duration::from_secs(90)),
            (ids[3], Duration::from_secs(120)),
        ];
        let filled = reconcile_unsaved_recovery_plan(
            &initial_four,
            &mut presented,
            &[],
            |id| timers.contains(&id),
            true,
        );
        assert_eq!(filled.to_present.len(), 4);
        assert_eq!(filled.to_schedule.len(), 4);
        for (id, _) in initial_four {
            timers.insert(id);
        }

        let replaced_live = [
            (ids[1], Duration::from_secs(50)),
            (ids[2], Duration::from_secs(80)),
            (ids[3], Duration::from_secs(110)),
            (ids[4], Duration::from_secs(150)),
        ];
        timers.retain(|id| replaced_live.iter().any(|(live_id, _)| live_id == id));
        let replaced = reconcile_unsaved_recovery_plan(
            &replaced_live,
            &mut presented,
            &[ids[1], ids[2], ids[3]],
            |id| timers.contains(&id),
            true,
        );
        assert!(!presented.contains(&ids[0]));
        assert!(presented.contains(&ids[4]));
        assert_eq!(
            replaced,
            UnsavedRecoveryPlan {
                to_present: vec![(ids[4], Duration::from_secs(150))],
                to_schedule: vec![(ids[4], Duration::from_secs(150))],
            }
        );

        // Full expiry clears all tracked IDs.
        let expired = reconcile_unsaved_recovery_plan(
            &[],
            &mut presented,
            &[],
            |id| timers.contains(&id),
            false,
        );
        assert_eq!(expired, UnsavedRecoveryPlan::default());
        assert!(presented.is_empty());
    }

    #[test]
    fn empty_transcript_is_excluded_from_inbox_while_real_errors_report() {
        assert!(!DictationFailure::classify(Some("empty_transcript")).reportable());
        for code in [Some("insertFailed"), Some("Platform"), None] {
            assert!(DictationFailure::classify(code).reportable());
        }
        let id = SessionId::new();
        assert_eq!(
            DictationFailure::AccessRequired.recovery(Some(id), true),
            FailureRecovery::OpenAccessibility
        );
        assert_eq!(
            DictationFailure::AccessRequired.recovery(Some(id), false),
            FailureRecovery::Copy(id)
        );
        assert_eq!(
            DictationFailure::OutcomeUnknown.recovery(None, true),
            FailureRecovery::None
        );
        assert_eq!(
            DictationFailure::classify(Some("input_target_changed")),
            DictationFailure::TargetChanged
        );
    }

    #[test]
    fn background_polish_fallback_notifies_only_when_not_foreground_owner() {
        let owner = SessionId::new();
        let earlier = SessionId::new();
        let mut result = DictationResult {
            session_id: earlier,
            raw_text: "earlier".to_owned(),
            polished_text: "改🌙".to_owned(),
            polish_failed: true,
            provider_failure: None,
            polish_source: None,
            duration_ms: 1000,
            inserted: InsertStatus::Inserted,
        };
        assert_eq!(
            result.completion_for(Some(owner)),
            Completion::BackgroundFallback
        );
        assert_eq!(result.completion_for(None), Completion::BackgroundFallback);
        assert_eq!(
            result.completion_for(Some(earlier)),
            Completion::OriginalFallback
        );
        result.polish_failed = false;
        assert_eq!(result.completion_for(Some(owner)), Completion::Ignore);
        assert_eq!(
            result.completion_for(Some(earlier)),
            Completion::Inserted(2)
        );
        for (inserted, expected) in [
            (InsertStatus::PasteSent, Completion::PasteSent),
            (InsertStatus::CopiedFallback, Completion::Copied),
            (InsertStatus::NotRequested, Completion::Saved),
        ] {
            result.inserted = inserted;
            assert_eq!(result.completion_for(Some(earlier)), expected);
        }
    }

    #[test]
    fn a_new_capture_suppresses_older_copy_cards_but_not_unsaved_recovery() {
        let old = SessionId::new();
        let current = SessionId::new();
        let mut payload = InsertFallbackPayload {
            reason: "input_target_changed".into(),
            copied_text: Some("  output\n".into()),
        };
        assert!(matches!(
            payload.recovery(Some(old), || Some(current)),
            Fallback::Ignore
        ));
        assert!(matches!(
            payload.recovery(Some(old), || None),
            Fallback::OfferCopy("  output\n")
        ));
        assert!(matches!(
            payload.recovery(Some(current), || Some(current)),
            Fallback::OfferCopy("  output\n")
        ));
        payload.copied_text = Some("   ".into());
        assert!(matches!(
            payload.recovery(Some(current), || Some(current)),
            Fallback::Ignore
        ));
        payload.reason = crate::history::UNSAVED_DICTATION.into();
        assert!(matches!(
            payload.recovery(Some(old), || Some(current)),
            Fallback::ReconcileUnsaved
        ));
        assert!(matches!(
            payload.recovery(None, || Some(current)),
            Fallback::Ignore
        ));
    }

    #[test]
    fn active_capture_wins_and_explicit_control_targets_only_pending_sessions() {
        let capture = State {
            session_id: Some(SessionId::new()),
            phase: DictationPhase::Recording,
            ..State::default()
        };
        let a = State {
            session_id: Some(SessionId::new()),
            phase: DictationPhase::Polishing,
            ..State::default()
        };
        let b = State {
            session_id: Some(SessionId::new()),
            phase: DictationPhase::Inserting,
            translation_active: true,
            ..State::default()
        };
        let done = State {
            phase: DictationPhase::Completed,
            ..a.clone()
        };
        let mut jobs = ProcessingJobs::from_event(&[a.clone(), b.clone(), State::default()]);
        assert_eq!(jobs.active(&capture), Some(&capture));
        assert_eq!(jobs.active(&State::default()), Some(&a));
        let summary = jobs.others(a.session_id);
        assert_eq!(summary.count, 1);
        assert!(summary.translating);
        assert_eq!(summary.session, b.session_id);
        assert!(jobs
            .control_request(
                capture.session_id,
                a.session_id.unwrap(),
                RecordingControlAction::Cancel
            )
            .is_some());
        assert!(jobs
            .control_request(
                capture.session_id,
                capture.session_id.unwrap(),
                RecordingControlAction::Stop
            )
            .is_some());
        assert!(jobs
            .control_request(
                capture.session_id,
                SessionId::new(),
                RecordingControlAction::Cancel
            )
            .is_none());
        let next = jobs.next_after(&done, || vec![a.clone(), capture.clone(), b.clone()]);
        assert_eq!(next, Some(&b));
        assert_eq!(jobs.others(None).count, 1);
        assert!(jobs
            .control_request(None, a.session_id.unwrap(), RecordingControlAction::Cancel)
            .is_none());
    }

    #[test]
    fn correction_resolution_and_expired_recovery_are_idempotent() {
        let dir = crate::testing::TestDataDir::new("feedback-corrections");
        let backend = OpenLessBackend::new(
            crate::BackendConfig {
                data_dir: dir.path().to_owned(),
                ..Default::default()
            },
            crate::BackendDependencies::unsupported(),
        )
        .unwrap();
        assert!(matches!(
            backend.read_unsaved_result(SessionId::new(), false),
            RecoveryText::Expired
        ));
        let pending = backend
            .queue_pending_correction("opnles".into(), "OpenLess".into())
            .unwrap()
            .unwrap();
        assert!(backend
            .resolve_pending_correction(&pending.id, false)
            .unwrap());
        assert!(!backend
            .resolve_pending_correction(&pending.id, true)
            .unwrap());
        assert!(backend.pending_corrections().is_empty());
    }

    #[test]
    fn explicit_recovery_chooses_the_saved_result_or_the_intact_original() {
        let dir = crate::testing::TestDataDir::new("feedback-result");
        let backend = OpenLessBackend::new(
            crate::BackendConfig {
                data_dir: dir.path().to_owned(),
                ..Default::default()
            },
            crate::BackendDependencies::unsupported(),
        )
        .unwrap();
        let original = "  原始文本\n  second paragraph\n";
        for (result, expected) in [("  完整结果\n", "  完整结果\n"), ("  ", original)] {
            let id = SessionId::new();
            let record=serde_json::from_value(serde_json::json!({
                "id":id.to_string(), "createdAt":crate::timestamps::now_utc_text(),
                "rawTranscript": original, "finalText": result, "mode":"light", "insertStatus":"failed"
            })).unwrap();
            backend.append_history(record, 0, None).unwrap();
            assert_eq!(
                backend.read_failed_dictation_text(id).unwrap().as_deref(),
                Some(expected)
            );
        }
        assert_eq!(
            backend
                .read_failed_dictation_text(SessionId::new())
                .unwrap(),
            None
        );
    }
}
