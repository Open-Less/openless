use super::*;
use crate::api::tests::*;

#[tokio::test]
async fn late_engine_progress_is_rejected_after_session_cancellation() {
    let (backend, _) = backend();
    backend.start().await.unwrap();
    let session = backend.start_dictation().await.unwrap();
    let progress = BackendEngineProgress {
        events: Arc::clone(&backend.events),
        state: Arc::clone(&backend.state),
        phase_changed: Arc::clone(&backend.phase_changed),
        text_insertions: Arc::clone(&backend.text_insertions),
        raw_transcripts: Mutex::new(HashMap::new()),
        history: Arc::clone(&backend.history),
        history_revision: Arc::clone(&backend.history_revision),
        clock: Arc::clone(&backend.clock),
        preferences: Arc::clone(&backend.preferences),
        text_inserter: Arc::clone(&backend.deps.text_inserter),
    };
    backend.cancel_dictation(Some(session)).await.unwrap();

    let error = progress
        .publish(
            session,
            EngineProgress::TranscriptDelta(crate::types::TranscriptDelta {
                text: "late".to_string(),
                offset: 0,
                is_final: false,
            }),
        )
        .unwrap_err();
    assert_eq!(error.code, BackendErrorCode::Cancelled);
}
