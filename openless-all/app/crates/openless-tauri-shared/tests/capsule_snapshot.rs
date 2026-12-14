use openless_core::{BackendEvent, BackendEventKind, CapsulePayload, CapsuleState, DictationPhase};
use openless_tauri_shared::capsule::capsule_snapshot::*;
use openless_core::{
    CapsuleStyle, DictationStateSnapshot, LessComputerEvent, LessComputerEventKind,
    LessComputerVoicePhase, QaRecordingLevel, QaStateEvent, QaStateKind, SessionId,
};

fn payload(session_id: SessionId, state: CapsuleState) -> CapsulePayload {
    CapsulePayload {
        reference_count: 0,
        reference_notice: None,
        session_id: Some(session_id.to_string()),
        state,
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
        capsule_style: CapsuleStyle::Classic,
        capsule_sensitivity: 1.0,
        selection_polish: false,
        qa: false,
    }
}

#[test]
fn job_projection_cannot_replace_recording_but_can_advance_after_device_release() {
    let a = SessionId::new();
    let b = SessionId::new();
    let job = |id| DictationStateSnapshot { session_id: Some(id), phase: DictationPhase::Transcribing, ..Default::default() };
    let mut state = CapsuleSnapshotState::default();
    state.record_backend_event(&BackendEvent { sequence: 1, session_id: Some(b),
        kind: BackendEventKind::DictationStateChanged(DictationStateSnapshot {
            session_id: Some(b), phase: DictationPhase::Starting, ..Default::default() }) });
    assert!(state.commit_capsule_payload(&payload(b, CapsuleState::Recording), 1));
    state.record_backend_event(&BackendEvent { sequence: 2, session_id: Some(a),
        kind: BackendEventKind::DictationStateChanged(job(a)) });
    assert_eq!(state.session_id, Some(b.to_string()));
    assert_eq!(state.pending_payload_revision, None);
    state.record_backend_event(&BackendEvent { sequence: 3, session_id: Some(a),
        kind: BackendEventKind::DictationJobsChanged(vec![]) });
    assert_eq!(state.session_id, Some(b.to_string()));
    state.record_backend_event(&BackendEvent { sequence: 4, session_id: Some(b),
        kind: BackendEventKind::DictationJobsChanged(vec![job(a), job(b)]) });
    assert_eq!(state.session_id, Some(a.to_string()));
    assert!(state.commit_capsule_payload(&payload(a, CapsuleState::Transcribing), 4));
    state.record_backend_event(&BackendEvent { sequence: 5, session_id: Some(a),
        kind: BackendEventKind::DictationJobsChanged(vec![job(b)]) });
    assert_eq!(state.session_id, Some(b.to_string()));
    assert!(state.commit_capsule_payload(&payload(b, CapsuleState::Transcribing), 5));
}

fn completed_dictation() -> (CapsuleSnapshotState, SessionId) {
    let mut snapshot = CapsuleSnapshotState::default();
    let session_id = SessionId::new();
    for (sequence, phase, state) in [
        (1, DictationPhase::Starting, CapsuleState::Recording),
        (2, DictationPhase::Idle, CapsuleState::Idle),
    ] {
        snapshot.record_backend_event(&BackendEvent {
            sequence,
            session_id: Some(session_id),
            kind: BackendEventKind::DictationStateChanged(DictationStateSnapshot {
                phase,
                session_id: (phase != DictationPhase::Idle).then_some(session_id),
                ..Default::default()
            }),
        });
        assert!(snapshot.commit_capsule_payload(&payload(session_id, state), sequence));
    }
    snapshot.text = "previous transcript".into();
    (snapshot, session_id)
}

#[test]
fn qa_and_less_computer_can_take_over_after_dictation() {
    let next = SessionId::new();
    for kind in [
        BackendEventKind::QaState(QaStateEvent::simple(QaStateKind::Recording)),
        BackendEventKind::QaLevel(QaRecordingLevel {
            session_id: next.to_string(),
            level: 0.2,
        }),
        BackendEventKind::LessComputerEvent(LessComputerEvent {
            seq: None,
            kind: LessComputerEventKind::VoiceState {
                session_id: next,
                phase: LessComputerVoicePhase::Recording,
                level: 0.2,
                elapsed_ms: 1,
                mode: Default::default(),
                transcript: String::new(),
                outcome: None,
            },
        }),
    ] {
        let (mut snapshot, previous) = completed_dictation();
        snapshot.record_backend_event(&BackendEvent {
            sequence: 3,
            session_id: Some(next),
            kind,
        });
        // Merely observing another domain's event must not claim the rail:
        // forward_legacy_event can still reject a superseded/background owner.
        assert_eq!(snapshot.session_id, Some(previous.to_string()));
        assert_eq!(snapshot.text, "previous transcript");
        let mut anonymous = payload(next, CapsuleState::Idle);
        anonymous.session_id = None;
        assert!(!snapshot.commit_capsule_payload(&anonymous, 3));
        assert!(
            !snapshot.commit_capsule_payload(&payload(previous, CapsuleState::Recording), 3)
        );
        assert!(snapshot.commit_capsule_payload(&payload(next, CapsuleState::Recording), 3));
        assert_eq!(snapshot.session_id, Some(next.to_string()));
        assert!(snapshot.text.is_empty());
        assert_eq!(snapshot.payload_revision, snapshot.revision);
        assert!(snapshot.pending_payload_revision.is_none());
        assert!(
            !snapshot.commit_capsule_payload(&payload(previous, CapsuleState::Recording), 3)
        );
        assert!(!snapshot.commit_capsule_payload(&payload(next, CapsuleState::Idle), 2));
    }
}

#[test]
fn capsule_completion_snapshot_does_not_block_replay_or_expiry() {
    let (mut snapshot, completed) = completed_dictation();
    assert!(snapshot.commit_capsule_payload(&payload(completed, CapsuleState::Done), 2));
    snapshot.record_backend_event(&BackendEvent {
        sequence: 3,
        session_id: Some(completed),
        kind: BackendEventKind::DictationStateChanged(DictationStateSnapshot {
            phase: DictationPhase::Completed,
            session_id: Some(completed),
            ..Default::default()
        }),
    });
    assert_eq!(snapshot.pending_payload_revision, None);
    assert_eq!(snapshot.payload_revision, 3);
    assert_eq!(
        snapshot.expire_terminal_capsule().unwrap().state,
        CapsuleState::Idle
    );
    assert_eq!(snapshot.payload_revision, snapshot.revision);
}

#[test]
fn capsule_expiry_does_not_consume_a_pending_successor_projection() {
    let (mut snapshot, completed) = completed_dictation();
    let mut receipt = payload(completed, CapsuleState::Done);
    receipt.message = Some("已输入".into());
    assert!(snapshot.commit_capsule_payload(&receipt, 2));

    let successor = SessionId::new();
    snapshot.record_backend_event(&BackendEvent {
        sequence: 3,
        session_id: Some(successor),
        kind: BackendEventKind::QaLevel(QaRecordingLevel {
            session_id: successor.to_string(),
            level: 0.2,
        }),
    });

    let mut ordinary_idle = payload(completed, CapsuleState::Idle);
    ordinary_idle.session_id = None;
    assert!(!snapshot.commit_capsule_payload(&ordinary_idle, 3));
    let idle = snapshot.expire_terminal_capsule().unwrap();
    assert_eq!(idle.state, CapsuleState::Idle);
    assert_eq!(idle.session_id, receipt.session_id);
    assert!(idle.message.is_none());
    assert_eq!(snapshot.payload.as_ref().unwrap().state, CapsuleState::Idle);
    assert_eq!(snapshot.pending_payload_revision, Some(3));
    assert_eq!(snapshot.payload_revision, 2);
    // Committing the pending successor below verifies that expiry retained its ownership.
    assert!(snapshot.commit_capsule_payload(&payload(successor, CapsuleState::Recording), 3));
    assert!(snapshot.expire_terminal_capsule().is_none());
}

#[test]
fn unrelated_events_keep_the_committed_replay_frame_coherent() {
    let mut state = CapsuleSnapshotState::default();
    state.sequence = 1;
    state.revision = 1;
    state.payload_revision = 1;
    state.text = "已有原文".into();
    state.record_backend_event(&BackendEvent {
        sequence: 2,
        session_id: None,
        kind: BackendEventKind::BackendStarted,
    });
    assert_eq!(state.sequence, 2);
    assert_eq!(
        state.revision, state.payload_revision,
        "ready replay must not reject an unrelated event as a torn frame"
    );
    assert_eq!(state.revision, 2);
    assert_eq!(state.text, "已有原文");
}

#[test]
fn unrelated_events_do_not_commit_a_pending_payload() {
    let mut state = CapsuleSnapshotState::default();
    state.sequence = 1;
    state.revision = 1;
    state.pending_payload_revision = Some(1);
    state.record_backend_event(&BackendEvent {
        sequence: 2,
        session_id: None,
        kind: BackendEventKind::BackendStarted,
    });
    assert_eq!(state.pending_payload_revision, Some(1));
    assert_eq!(state.revision, 1);
    assert_eq!(state.payload_revision, 0);
}
