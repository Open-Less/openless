use crate::domains::{
    QaPhase, QaSnapshot, SelectionCapture, SelectionVoiceEditPreviewResult, SelectionVoicePreview,
};
use crate::errors::{BackendError, BackendErrorCode};
use crate::types::SessionId;

/// Authoritative link between a QA edit conversation and the Selection Voice
/// session owning its live preview and native target.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(super) struct BoundEditPreview {
    pub conversation_id: SessionId,
    pub selection_voice_session_id: SessionId,
}

impl BoundEditPreview {
    pub(super) fn expected_session_for(self, conversation_id: SessionId) -> Option<SessionId> {
        (self.conversation_id == conversation_id).then_some(self.selection_voice_session_id)
    }
}

pub(super) fn has_bound_preview(
    snapshot: &QaSnapshot,
    active_edit_preview: Option<BoundEditPreview>,
) -> bool {
    snapshot.conversation_id.is_some_and(|cid| {
        active_edit_preview.is_some_and(|bound| bound.expected_session_for(cid).is_some())
    })
}

/// Gate Apply/Revert on the active generation token.
///
/// A `Completed` turn remains valid for existing callers; after a failed or
/// cancelled follow-up turn, the current generation token may also act on its
/// still-live bound preview so the user can apply or revert without retrying.
/// Stale tokens from earlier turns are always rejected with `Cancelled`.
pub(super) fn ensure_edit_actionable_phase(
    snapshot: &QaSnapshot,
    active_edit_preview: Option<BoundEditPreview>,
    session_id: SessionId,
) -> Result<(), BackendError> {
    if snapshot.session_id != Some(session_id) {
        return Err(BackendError::new(
            BackendErrorCode::Cancelled,
            "QA session is no longer active",
        ));
    }
    if snapshot.phase == QaPhase::Completed {
        return Ok(());
    }
    if matches!(snapshot.phase, QaPhase::Failed | QaPhase::Cancelled)
        && snapshot.edit_instruction_mode
        && snapshot.edit_apply_available
        && has_bound_preview(snapshot, active_edit_preview)
    {
        return Ok(());
    }
    Err(BackendError::new(
        BackendErrorCode::Cancelled,
        "QA session is no longer active",
    ))
}

pub(super) fn preview_unavailable_error() -> BackendError {
    BackendError::new(
        BackendErrorCode::InvalidState,
        "qa_edit_preview_unavailable",
    )
}

pub(super) fn target_changed_error() -> BackendError {
    BackendError::new(BackendErrorCode::Cancelled, "selection_edit_target_changed")
}

pub(super) fn no_selection_error() -> BackendError {
    BackendError::new(
        BackendErrorCode::InvalidArgument,
        "no selection is available for editing",
    )
}

pub(super) fn selection_editing_unavailable_error() -> BackendError {
    BackendError::new(
        BackendErrorCode::Unsupported,
        "selection voice editing is unavailable",
    )
}

pub(super) fn validate_existing_preview(
    preview: SelectionVoicePreview,
    conversation_id: SessionId,
    expected_preview_session: Option<SessionId>,
) -> Result<SelectionVoicePreview, BackendError> {
    if preview.owner_session_id != Some(conversation_id) {
        return Err(target_changed_error());
    }
    if let Some(expected) = expected_preview_session {
        if preview.session_id != expected {
            return Err(target_changed_error());
        }
    }
    Ok(preview)
}

/// Build the `SelectionCapture` passed to `SelectionVoiceApi::edit_preview`.
///
/// When revising an existing preview, omit `capture.text` so
/// `SelectionVoiceService::edit_preview` cannot fall through to creating a new
/// session (history row, clipboard protection, or model call) if the preview
/// closes concurrently between lookup and execution.
pub(super) fn edit_preview_capture(
    existing_preview: Option<&SelectionVoicePreview>,
    source_capture: SelectionCapture,
) -> SelectionCapture {
    match existing_preview {
        Some(preview) => SelectionCapture {
            text: String::new(),
            source_app: preview.source_app.clone(),
        },
        None => source_capture,
    }
}

pub(super) struct PreviewMismatch {
    pub(super) stray: Option<SessionId>,
}

/// Validate the result returned by `SelectionVoiceApi::edit_preview`.
///
/// On mismatch, returns an optional stray session ID that was newly created
/// and must be cancelled without touching any pre-existing preview.
pub(super) fn verify_edit_preview_result(
    result: &SelectionVoiceEditPreviewResult,
    conversation_id: SessionId,
    expected_existing: Option<SessionId>,
) -> Result<(), PreviewMismatch> {
    if let Some(expected) = expected_existing {
        if !result.replaced_existing || result.preview.session_id != expected {
            let stray =
                (result.preview.session_id != expected).then_some(result.preview.session_id);
            return Err(PreviewMismatch { stray });
        }
    }
    if result.preview.owner_session_id != Some(conversation_id) {
        let stray = (!result.replaced_existing).then_some(result.preview.session_id);
        return Err(PreviewMismatch { stray });
    }
    Ok(())
}

pub(super) fn is_vanished_preview_error(revising_existing: bool, error: &BackendError) -> bool {
    revising_existing
        && error.code == BackendErrorCode::InvalidArgument
        && error.message == "selected text must not be empty"
}
