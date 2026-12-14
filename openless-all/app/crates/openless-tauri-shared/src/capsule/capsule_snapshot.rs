//! Replay state for the native transcript rail, independent of Tauri window handles.

use openless_core::{
    BackendEvent, BackendEventKind, CapsulePayload, CapsuleState, DictationPhase,
    LessComputerEvent, LessComputerEventKind, SelectionVoicePhase,
};

#[derive(Clone, Debug, Default)]
pub struct CapsuleSnapshotState {
    pub payload: Option<CapsulePayload>,
    pub payload_revision: u64,
    pub pending_payload_revision: Option<u64>,
    // QA and Less Computer claim the transcript only after their existing
    // business ownership checks actually present the matching capsule frame.
    pending_session_id: Option<String>,
    pub session_id: Option<String>,
    pub sequence: u64,
    pub revision: u64,
    pub text: String,
}

fn can_commit_capsule_payload(
    current_revision: u64,
    pending_revision: Option<u64>,
    captured_revision: u64,
) -> bool {
    captured_revision == current_revision
        && pending_revision.is_none_or(|pending| pending == current_revision)
}

fn payload_matches_backend_event(payload: &CapsulePayload, event: &BackendEventKind) -> bool {
    match event {
        BackendEventKind::DictationStateChanged(dictation) => {
            let expected = match dictation.phase {
                DictationPhase::Idle => CapsuleState::Idle,
                DictationPhase::Starting | DictationPhase::Recording => CapsuleState::Recording,
                DictationPhase::Transcribing => CapsuleState::Transcribing,
                DictationPhase::Polishing | DictationPhase::Inserting => CapsuleState::Polishing,
                DictationPhase::Completed => CapsuleState::Done,
                DictationPhase::Cancelled => CapsuleState::Cancelled,
                DictationPhase::Failed => CapsuleState::Error,
            };
            payload.state == expected
        }
        BackendEventKind::DictationCompleted(_) => payload.state == CapsuleState::Done,
        BackendEventKind::BackendStopping => payload.state == CapsuleState::Idle,
        BackendEventKind::SelectionVoiceLevel(_) => payload.state == CapsuleState::Recording,
        BackendEventKind::SelectionVoiceStateChanged(selection) => {
            let expected = match selection.phase {
                SelectionVoicePhase::Idle
                | SelectionVoicePhase::Completed
                | SelectionVoicePhase::Cancelled
                | SelectionVoicePhase::Failed => CapsuleState::Idle,
                SelectionVoicePhase::Recording => CapsuleState::Recording,
                SelectionVoicePhase::Processing
                | SelectionVoicePhase::AwaitingIntent
                | SelectionVoicePhase::Preview
                | SelectionVoicePhase::Applying => CapsuleState::Polishing,
            };
            payload.state == expected
        }
        // QA projections do not own the transcript session. They still use
        // the same revision path, but their detailed phase is resolved by
        // the async QA snapshot before presentation.
        BackendEventKind::QaLevel(_) | BackendEventKind::QaState(_) => true,
        _ => false,
    }
}

impl CapsuleSnapshotState {
    pub fn claim_ask(&mut self, session_id: &str) -> u64 {
        if self.session_id.as_deref() != Some(session_id) {
            self.session_id = Some(session_id.to_owned());
            self.text.clear();
            self.revision = self.revision.saturating_add(1);
        }
        self.pending_session_id = None;
        self.pending_payload_revision = None;
        self.revision
    }

    pub fn commit_capsule_payload(
        &mut self,
        payload: &CapsulePayload,
        captured_revision: u64,
    ) -> bool {
        let snapshot = self;
        let current_revision = snapshot.revision;
        if !can_commit_capsule_payload(
            current_revision,
            snapshot.pending_payload_revision,
            captured_revision,
        ) {
            return false;
        }
        let mut committed = payload.clone();
        if snapshot.pending_session_id.is_some()
            && committed.session_id != snapshot.pending_session_id
        {
            return false;
        }
        if let Some(session_id) = snapshot
            .pending_session_id
            .as_ref()
            .or(snapshot.session_id.as_ref())
        {
            if committed
                .session_id
                .as_ref()
                .is_some_and(|payload_session| payload_session != session_id)
            {
                return false;
            }
            committed.session_id = Some(session_id.clone());
        }
        if snapshot.session_id != committed.session_id {
            snapshot.text.clear();
            snapshot.session_id = committed.session_id.clone();
        }
        snapshot.payload = Some(committed);
        snapshot.payload_revision = current_revision;
        snapshot.pending_payload_revision = None;
        snapshot.pending_session_id = None;
        true
    }

    // Expire the committed presentation, not the newest backend event. A
    // pending projection can belong to another session and need not ever
    // present a capsule; leave its revision, owner and transcript intact.
    pub fn expire_terminal_capsule(&mut self) -> Option<CapsulePayload> {
        let displayed = self.payload.as_mut()?;
        if !matches!(
            displayed.state,
            CapsuleState::Done | CapsuleState::Error | CapsuleState::Cancelled
        ) {
            return None;
        }
        *displayed = CapsulePayload {
            reference_count: 0,
            reference_notice: None,
            session_id: displayed.session_id.clone(),
            state: CapsuleState::Idle,
            level: 0.0,
            elapsed_ms: 0,
            message: None,
            inserted_chars: None,
            translation: false,
            skip_auto_style: false,
            style_pack_id: None,
            style_pack_name: None,
            operating: false,
            warming: false,
            selection_polish: false,
            qa: false,
            capsule_style: displayed.capsule_style,
            capsule_sensitivity: displayed.capsule_sensitivity,
        };
        Some(displayed.clone())
    }

    pub fn record_backend_event(&mut self, event: &BackendEvent) {
        let snapshot = self;
        if event.sequence <= snapshot.sequence {
            return;
        }
        let event_session = event.session_id.map(|session| session.to_string());
        if let BackendEventKind::DictationJobsChanged(jobs) = &event.kind {
            // A job list containing the event owner is the device-release edge.
            // Removal of another job cannot retarget a displayed recording.
            let submitted = jobs.iter().any(|job| job.session_id == event.session_id);
            let settled_display = event_session == snapshot.session_id
                && snapshot.payload.as_ref().is_none_or(|payload| payload.state != CapsuleState::Recording);
            if submitted || settled_display {
                if let Some(id) = jobs.first().and_then(|job| job.session_id) {
                    let id = Some(id.to_string());
                    if id != snapshot.session_id { snapshot.text.clear(); }
                    snapshot.session_id = id.clone();
                    snapshot.pending_session_id = id;
                    snapshot.revision = event.sequence;
                    snapshot.pending_payload_revision = Some(event.sequence);
                }
            }
            snapshot.sequence = event.sequence;
            return;
        }
        if snapshot.session_id.is_some() && event_session.is_some() && event_session != snapshot.session_id
            && (matches!(&event.kind,
                BackendEventKind::DictationCompleted(_) | BackendEventKind::TranscriptDelta(_) | BackendEventKind::PolishDelta(_))
                || matches!(&event.kind, BackendEventKind::DictationStateChanged(state)
                    if !matches!(state.phase, DictationPhase::Starting | DictationPhase::Recording)))
        {
            snapshot.sequence = event.sequence;
            return;
        }
        let pending_session_id = match &event.kind {
            BackendEventKind::QaLevel(_)
            | BackendEventKind::QaState(_)
            | BackendEventKind::LessComputerEvent(LessComputerEvent {
                kind: LessComputerEventKind::VoiceState { .. },
                ..
            }) => event_session.clone(),
            _ => None,
        };
        // The result receipt already projects Done. The subsequent Completed
        // snapshot has no window projection and must not leave replay pending.
        let payload_projection_pending = matches!(
            &event.kind,
            BackendEventKind::DictationStateChanged(state) if state.phase != DictationPhase::Completed
        ) || matches!(
            &event.kind,
            BackendEventKind::TranscriptDelta(_)
                | BackendEventKind::DictationCompleted(_)
                | BackendEventKind::QaLevel(_)
                | BackendEventKind::QaState(_)
                | BackendEventKind::SelectionVoiceLevel(_)
                | BackendEventKind::SelectionVoiceStateChanged(_)
                | BackendEventKind::BackendStopping
                | BackendEventKind::LessComputerEvent(LessComputerEvent {
                    kind: LessComputerEventKind::VoiceState { .. },
                    ..
                })
        );
        match &event.kind {
            BackendEventKind::DictationStateChanged(dictation)
                if dictation.phase == DictationPhase::Starting =>
            {
                let session_id = dictation
                    .session_id
                    .map(|session| session.to_string())
                    .or(event_session.clone());
                if session_id.is_some() && snapshot.session_id != session_id {
                    snapshot.session_id = session_id;
                    snapshot.text.clear();
                } else if snapshot.session_id.is_none() {
                    snapshot.session_id = session_id;
                }
            }
            BackendEventKind::DictationStateChanged(dictation)
                if dictation.phase == DictationPhase::Recording =>
            {
                let session_id = dictation
                    .session_id
                    .map(|session| session.to_string())
                    .or(event_session.clone());
                if session_id.is_some() && snapshot.session_id != session_id {
                    snapshot.session_id = session_id;
                    snapshot.text.clear();
                } else if snapshot.session_id.is_none() {
                    snapshot.session_id = session_id;
                }
            }
            BackendEventKind::SelectionVoiceStateChanged(selection)
                if selection.phase == SelectionVoicePhase::Recording =>
            {
                let session_id = selection
                    .session_id
                    .map(|session| session.to_string())
                    .or(event_session.clone());
                if session_id.is_some() && snapshot.session_id != session_id {
                    snapshot.session_id = session_id;
                    snapshot.text.clear();
                } else if snapshot.session_id.is_none() {
                    snapshot.session_id = session_id;
                }
            }
            BackendEventKind::SelectionVoiceStateChanged(selection) => {
                let session_id = selection
                    .session_id
                    .map(|session| session.to_string())
                    .or(event_session.clone());
                if session_id.is_some() && snapshot.session_id != session_id {
                    snapshot.session_id = session_id;
                    snapshot.text.clear();
                }
            }
            BackendEventKind::TranscriptDelta(delta)
                if event_session.is_none() || snapshot.session_id == event_session =>
            {
                let offset = usize::try_from(delta.offset).ok();
                if let Some(offset) = offset {
                    let mut chars: Vec<char> = snapshot.text.chars().collect();
                    if offset <= chars.len() {
                        chars.truncate(offset);
                        chars.extend(delta.text.chars());
                        snapshot.text = chars.into_iter().collect();
                        if event_session.is_some() {
                            snapshot.session_id = event_session.clone();
                        }
                    }
                }
            }
            _ => {}
        }
        snapshot.sequence = event.sequence;
        if payload_projection_pending {
            snapshot.revision = event.sequence;
            // Only an actual precommit carrying this exact event revision is
            // coherent. In particular, an old Recording payload must not be
            // promoted when the next Recording event is just a PCM update.
            if snapshot.payload_revision == event.sequence
                && snapshot
                    .payload
                    .as_ref()
                    .is_some_and(|payload| payload_matches_backend_event(payload, &event.kind))
            {
                snapshot.pending_payload_revision = None;
                snapshot.pending_session_id = None;
            } else {
                snapshot.pending_payload_revision = Some(event.sequence);
                snapshot.pending_session_id = pending_session_id;
            }
        } else if snapshot.pending_payload_revision.is_none() {
            // Unrelated events keep the committed payload but advance both
            // watermarks, matching the frontend's global event revision.
            snapshot.revision = event.sequence;
            snapshot.payload_revision = event.sequence;
        }
    }
}

#[cfg(test)]
mod tests {
    use super::can_commit_capsule_payload;
    #[test]
    fn capsule_payload_commit_requires_the_current_pending_revision() {
        assert!(can_commit_capsule_payload(7, None, 7));
        assert!(can_commit_capsule_payload(7, Some(7), 7));
        assert!(!can_commit_capsule_payload(7, Some(6), 7));
        assert!(!can_commit_capsule_payload(7, Some(7), 6));
        assert!(!can_commit_capsule_payload(7, None, 8));
    }
}
