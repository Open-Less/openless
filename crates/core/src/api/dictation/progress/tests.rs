use super::*;
use crate::api::tests::*;

#[tokio::test]
async fn late_engine_progress_is_rejected_after_session_cancellation() {
    let (backend, _) = backend();
    backend.start().await.unwrap();
    let session = backend.start_dictation().await.unwrap();
    let progress = backend.engine_progress_sink();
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
