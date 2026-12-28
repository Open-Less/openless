//! Persist the original selection before the model can change it.

use crate::domains::SelectionCapture;
use crate::errors::{BackendError, BackendErrorCode};
use crate::types::{DictationSession, HistoryInsertStatus, HistorySource, SessionId};
use crate::HistoryStore;

pub(super) fn original_record(
    profile: &crate::PlatformProfile,
    id: SessionId,
    capture: &SelectionCapture,
    mode: crate::types::PolishMode,
    source: HistorySource,
    created_at: String,
) -> DictationSession {
    let app = crate::shared_types::split_front_app_opt_with_profile(
        capture.source_app.as_deref(),
        profile,
    );
    DictationSession {
        id: id.to_string(),
        created_at,
        source,
        raw_transcript: capture.text.clone(),
        asr_transcript: None,
        final_text: String::new(),
        mode,
        style_pack_id: None,
        translation_active: false,
        polish_source: None,
        app_bundle_id: app.bundle_id,
        app_name: app.name,
        provider_failure: None,
        insert_status: HistoryInsertStatus::NotRequested,
        error_code: Some("selectionProcessing".into()),
        duration_ms: None,
        dictionary_entry_count: None,
        has_audio_recording: None,
        asr_provider: None,
        asr_model: None,
        llm_provider: None,
        llm_model: None,
        pipeline_mode: None,
        asr_ms: None,
        polish_ms: None,
        references: Vec::new(),
    }
}

pub(super) fn update_original_record(
    history: &HistoryStore,
    id: SessionId,
    result: Option<&str>,
    status: &str,
) -> Result<(), BackendError> {
    if let Some(mut row) = history.read_entry(&id.to_string())? {
        if let Some(result) = result {
            row.final_text = result.to_string();
        }
        row.error_code = Some(status.to_string());
        history.update_entry(row)?;
    } else {
        return Err(BackendError::new(
            BackendErrorCode::Persistence,
            "selectionOriginalUnavailable",
        ));
    }
    Ok(())
}

pub(super) fn require_original_record(
    history: &HistoryStore,
    id: SessionId,
    original: &str,
) -> Result<(), BackendError> {
    if history
        .read_entry(&id.to_string())?
        .is_some_and(|row| row.raw_transcript == original)
    {
        Ok(())
    } else {
        Err(BackendError::new(
            BackendErrorCode::Persistence,
            "selectionOriginalUnavailable",
        ))
    }
}
