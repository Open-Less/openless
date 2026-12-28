use crate::errors::{BackendError, BackendErrorCode};

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(super) enum QaFailureStage {
    Recording,
    PreviewLookup,
    Prepare,
    EditExecution,
    TargetBinding,
    Answer,
}

impl QaFailureStage {
    fn as_str(self) -> &'static str {
        match self {
            Self::Recording => "recording",
            Self::PreviewLookup => "preview_lookup",
            Self::Prepare => "prepare",
            Self::EditExecution => "edit_execution",
            Self::TargetBinding => "target_binding",
            Self::Answer => "answer",
        }
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(super) enum QaErrorCategory {
    MissingSelection,
    SelectionUnavailable,
    PreviewUnavailable,
    CannotRevert,
    TargetUnbound,
    TargetChanged,
    TargetUnavailable,
    InvalidEditPlan,
    EmptyOutput,
    TranslationUnchanged,
    AttachmentsUnsupported,
    EmptyInstruction,
    ClarificationRequired,
    InputTooLarge,
    VoiceUnavailable,
    SelectionEditUnsupported,
    DeepThinkingUnsupported,
    ImageUnsupported,
    IntentToolUnsupported,
    ProtocolUnsupported,
    Busy,
    VaultLocked,
    Persistence,
    OutcomeUnknown,
    AccessibilityRequired,
    SecureInputBlocked,
    PermissionDenied,
    Unsupported,
    Cancelled,
    Platform,
    TargetBindingFailed,
    PrepareFailed,
    InvalidArgument,
    InvalidState,
    RequestFailed,
}

impl QaErrorCategory {
    fn as_str(self) -> &'static str {
        match self {
            Self::MissingSelection => "missing_selection",
            Self::SelectionUnavailable => "selection_unavailable",
            Self::PreviewUnavailable => "preview_unavailable",
            Self::CannotRevert => "cannot_revert",
            Self::TargetUnbound => "target_unbound",
            Self::TargetChanged => "target_changed",
            Self::TargetUnavailable => "target_unavailable",
            Self::InvalidEditPlan => "invalid_edit_plan",
            Self::EmptyOutput => "empty_output",
            Self::TranslationUnchanged => "translation_unchanged",
            Self::AttachmentsUnsupported => "attachments_unsupported",
            Self::EmptyInstruction => "empty_instruction",
            Self::ClarificationRequired => "clarification_required",
            Self::InputTooLarge => "input_too_large",
            Self::VoiceUnavailable => "voice_unavailable",
            Self::SelectionEditUnsupported => "selection_edit_unsupported",
            Self::DeepThinkingUnsupported => "deep_thinking_unsupported",
            Self::ImageUnsupported => "image_unsupported",
            Self::IntentToolUnsupported => "intent_tool_unsupported",
            Self::ProtocolUnsupported => "protocol_unsupported",
            Self::Busy => "busy",
            Self::VaultLocked => "vault_locked",
            Self::Persistence => "persistence",
            Self::OutcomeUnknown => "outcome_unknown",
            Self::AccessibilityRequired => "accessibility_required",
            Self::SecureInputBlocked => "secure_input_blocked",
            Self::PermissionDenied => "permission_denied",
            Self::Unsupported => "unsupported",
            Self::Cancelled => "cancelled",
            Self::Platform => "platform",
            Self::TargetBindingFailed => "target_binding_failed",
            Self::PrepareFailed => "prepare_failed",
            Self::InvalidArgument => "invalid_argument",
            Self::InvalidState => "invalid_state",
            Self::RequestFailed => "request_failed",
        }
    }
}

/// Classify a QA or selection-edit failure into a privacy-safe category and
/// actionable static message. Never echoes raw provider text, model output,
/// credentials, selected text, or user instructions.
pub(super) fn classify_qa_error(
    stage: QaFailureStage,
    error: &BackendError,
) -> (QaErrorCategory, &'static str) {
    let message = error.message.as_str();

    if message.contains("---model_output---") || message.contains("invalid EditPlan") {
        return (
            QaErrorCategory::InvalidEditPlan,
            "Could not parse the model's edit plan. Try rephrasing your instruction or retry.",
        );
    }

    if error.is_target_unavailable() {
        return (
            QaErrorCategory::TargetUnavailable,
            "The original edit target is unavailable. Select text again and retry.",
        );
    }

    match message {
        "no selection is available for editing"
        | "selected text must not be empty"
        | "selectionPolishNoSelection"
        | "askSelectionRequired" => (
            QaErrorCategory::MissingSelection,
            "No selected text is available to edit. Select text and try again.",
        ),
        "askSelectionUnavailable" => (
            QaErrorCategory::SelectionUnavailable,
            "Could not read the current selection. Select text in the source app and try again.",
        ),
        "QA preview was closed"
        | "qa_edit_preview_unavailable"
        | "selection voice preview is unavailable" => (
            QaErrorCategory::PreviewUnavailable,
            "The previous edit preview is no longer available. Select text again to start a new edit.",
        ),
        "selection voice preview cannot be reverted" => (
            QaErrorCategory::CannotRevert,
            "No previous draft is available to revert to.",
        ),
        "No selection was bound before opening Ask" => (
            QaErrorCategory::TargetUnbound,
            "No original selection target is bound for this edit. Select text and reopen selection edit.",
        ),
        "selection edit target belongs to a stale Selection Voice session"
        | "selection_edit_target_changed"
        | "selection voice preview owner is stale"
        | "selection voice session is stale"
        | "selection voice capture changed before edit preview"
        | "qa_context_changed"
        | "askSessionChanged"
        | "askVoiceTargetChanged" => (
            QaErrorCategory::TargetChanged,
            "The edit target changed or expired. Select text again to start a new edit.",
        ),
        "selection voice model returned empty text"
        | "translation produced empty text"
        | "voice edit plan produced an empty preview"
        | "askEmptyAnswer"
        | "askEmptyModelOutput" => (
            QaErrorCategory::EmptyOutput,
            "The model returned an empty result. Try rephrasing your instruction or retry.",
        ),
        msg if msg.starts_with("translation unchanged for target=") => (
            QaErrorCategory::TranslationUnchanged,
            "The translation matched the input text. Check the target language or rephrase your instruction.",
        ),
        "Edit instructions cannot contain attachments" => (
            QaErrorCategory::AttachmentsUnsupported,
            "Attachments are not supported for edit instructions. Remove attachments and retry.",
        ),
        "selection voice instruction must not be empty" => (
            QaErrorCategory::EmptyInstruction,
            "Enter an edit instruction and try again.",
        ),
        "askIntentClarificationRequired" => (
            QaErrorCategory::ClarificationRequired,
            "The edit request is ambiguous. Clarify what to change and try again.",
        ),
        "askContextLimit"
        | "askOutputTooLarge"
        | "selectionInputTooLarge"
        | "askImageLimit"
        | "askReferenceLimit" => (
            QaErrorCategory::InputTooLarge,
            "The input is too large for the current model. Shorten the text or instruction and retry.",
        ),
        super::VOICE_QUESTIONS_UNAVAILABLE => (
            QaErrorCategory::VoiceUnavailable,
            "Voice questions are unavailable in this build. Type your instruction instead.",
        ),
        "selection voice editing is unavailable"
        | "selection voice model runtime is not configured"
        | "QA selection edit is unavailable" => (
            QaErrorCategory::SelectionEditUnsupported,
            "Selection editing is unavailable in this configuration.",
        ),
        "askDeepThinkingUnsupported" => (
            QaErrorCategory::DeepThinkingUnsupported,
            "Deep thinking is not supported by the selected model.",
        ),
        "askImageUnsupported" => (
            QaErrorCategory::ImageUnsupported,
            "Image attachments are not supported by the selected model.",
        ),
        "askIntentToolUnsupported" => (
            QaErrorCategory::IntentToolUnsupported,
            "Intent routing is not supported by the selected model.",
        ),
        "askModelProtocolUnsupported" => (
            QaErrorCategory::ProtocolUnsupported,
            "The selected model does not support this request protocol.",
        ),
        "selectionPolishAccessibilityRequired" => (
            QaErrorCategory::AccessibilityRequired,
            "Accessibility permission is required to read and replace selections. Grant it in System Settings and retry.",
        ),
        "selectionPolishSecureInputBlocked" => (
            QaErrorCategory::SecureInputBlocked,
            "Secure input or a password field is active; selection editing is blocked for privacy.",
        ),
        _ => match error.code {
            BackendErrorCode::PermissionDenied => {
                (QaErrorCategory::PermissionDenied, "QA permission denied")
            }
            BackendErrorCode::Unsupported => (
                QaErrorCategory::Unsupported,
                "QA is unsupported by this host",
            ),
            BackendErrorCode::Cancelled => {
                (QaErrorCategory::Cancelled, "QA request was cancelled")
            }
            BackendErrorCode::Busy => (
                QaErrorCategory::Busy,
                "Another request is already in progress. Wait for it to finish or cancel it and try again.",
            ),
            BackendErrorCode::VaultLocked => (
                QaErrorCategory::VaultLocked,
                "Credentials are locked. Unlock your vault or sign in again and retry.",
            ),
            BackendErrorCode::Persistence => (
                QaErrorCategory::Persistence,
                "Could not save session data locally. Check storage access and retry.",
            ),
            BackendErrorCode::OutcomeUnknown => (
                QaErrorCategory::OutcomeUnknown,
                "The edit result may already have been written. Check the target field before retrying.",
            ),
            BackendErrorCode::Platform if stage == QaFailureStage::TargetBinding => (
                QaErrorCategory::TargetBindingFailed,
                "Could not bind the edit target. Select text again to start a new edit.",
            ),
            BackendErrorCode::Platform if stage == QaFailureStage::Prepare => (
                QaErrorCategory::PrepareFailed,
                "Could not prepare the QA context. Check permissions and try again.",
            ),
            BackendErrorCode::Platform => (
                QaErrorCategory::Platform,
                "A host operation failed. Check permissions and app focus, then try again.",
            ),
            BackendErrorCode::InvalidArgument => (
                QaErrorCategory::InvalidArgument,
                "The QA request was invalid. Check your input and try again.",
            ),
            BackendErrorCode::InvalidState if stage == QaFailureStage::TargetBinding => (
                QaErrorCategory::TargetBindingFailed,
                "Could not bind the edit target. Select text again to start a new edit.",
            ),
            BackendErrorCode::InvalidState if stage == QaFailureStage::Prepare => (
                QaErrorCategory::PrepareFailed,
                "Could not prepare the QA context. Check permissions and try again.",
            ),
            BackendErrorCode::InvalidState => (
                QaErrorCategory::InvalidState,
                "The QA session state is no longer valid. Start a new session and try again.",
            ),
            BackendErrorCode::Provider | BackendErrorCode::Internal => {
                (QaErrorCategory::RequestFailed, "QA request failed")
            }
        },
    }
}

pub(super) fn public_qa_backend_error(stage: QaFailureStage, error: &BackendError) -> BackendError {
    let (category, message) = classify_qa_error(stage, error);
    log_qa_failure(stage, category, error);
    BackendError::new(error.code, message).retryable(error.retryable)
}

pub(super) fn log_qa_failure(
    stage: QaFailureStage,
    category: QaErrorCategory,
    error: &BackendError,
) {
    log::warn!(
        "QA request failed (stage={}, category={}, code={:?}, retryable={})",
        stage.as_str(),
        category.as_str(),
        error.code,
        error.retryable
    );
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn classifies_edit_and_qa_failures_without_leaking_private_content() {
        let secret_plan = BackendError::new(
            BackendErrorCode::Provider,
            "invalid EditPlan: bad xml\n\n---model_output---\nPRIVATE_DRAFT sk-live-999\n---end_model_output---",
        );
        let (cat, msg) = classify_qa_error(QaFailureStage::EditExecution, &secret_plan);
        assert_eq!(cat, QaErrorCategory::InvalidEditPlan);
        assert!(!msg.contains("PRIVATE_DRAFT"));
        assert!(!msg.contains("sk-live-999"));
        assert!(!msg.contains("---model_output---"));

        let cases = [
            (
                QaFailureStage::EditExecution,
                BackendError::new(
                    BackendErrorCode::InvalidArgument,
                    "no selection is available for editing",
                ),
                QaErrorCategory::MissingSelection,
            ),
            (
                QaFailureStage::PreviewLookup,
                BackendError::new(
                    BackendErrorCode::InvalidState,
                    "qa_edit_preview_unavailable",
                ),
                QaErrorCategory::PreviewUnavailable,
            ),
            (
                QaFailureStage::TargetBinding,
                BackendError::new(
                    BackendErrorCode::InvalidState,
                    "No selection was bound before opening Ask",
                ),
                QaErrorCategory::TargetUnbound,
            ),
            (
                QaFailureStage::TargetBinding,
                BackendError::new(BackendErrorCode::Cancelled, "selection_edit_target_changed"),
                QaErrorCategory::TargetChanged,
            ),
            (
                QaFailureStage::EditExecution,
                BackendError::new(
                    BackendErrorCode::Provider,
                    "translation unchanged for target=secret-lang",
                ),
                QaErrorCategory::TranslationUnchanged,
            ),
            (
                QaFailureStage::EditExecution,
                BackendError::new(
                    BackendErrorCode::Provider,
                    "selection voice model returned empty text",
                ),
                QaErrorCategory::EmptyOutput,
            ),
            (
                QaFailureStage::Answer,
                BackendError::new(BackendErrorCode::InvalidState, "askSelectionUnavailable"),
                QaErrorCategory::SelectionUnavailable,
            ),
            (
                QaFailureStage::EditExecution,
                BackendError::new(BackendErrorCode::Busy, "QA session is busy"),
                QaErrorCategory::Busy,
            ),
            (
                QaFailureStage::EditExecution,
                BackendError::new(BackendErrorCode::VaultLocked, "locked"),
                QaErrorCategory::VaultLocked,
            ),
            (
                QaFailureStage::EditExecution,
                BackendError::new(BackendErrorCode::Persistence, "sqlite err"),
                QaErrorCategory::Persistence,
            ),
            (
                QaFailureStage::EditExecution,
                BackendError::new(BackendErrorCode::OutcomeUnknown, "unknown write"),
                QaErrorCategory::OutcomeUnknown,
            ),
            (
                QaFailureStage::Prepare,
                BackendError::new(BackendErrorCode::Platform, "ax failure").target_unavailable(),
                QaErrorCategory::TargetUnavailable,
            ),
            (
                QaFailureStage::TargetBinding,
                BackendError::new(BackendErrorCode::InvalidState, "binding broke"),
                QaErrorCategory::TargetBindingFailed,
            ),
            (
                QaFailureStage::Prepare,
                BackendError::new(BackendErrorCode::Platform, "prepare broke"),
                QaErrorCategory::PrepareFailed,
            ),
        ];

        for (stage, error, expected) in cases {
            let (category, message) = classify_qa_error(stage, &error);
            assert_eq!(category, expected);
            assert_ne!(message, "QA request failed");
            assert!(!message.contains("secret-lang"));
            assert!(!message.contains("sqlite err"));
        }

        let secret_provider = BackendError::new(
            BackendErrorCode::Provider,
            "Authorization: Bearer secret-token",
        );
        assert_eq!(
            classify_qa_error(QaFailureStage::Answer, &secret_provider).1,
            "QA request failed"
        );
        let redacted = public_qa_backend_error(
            QaFailureStage::Answer,
            &BackendError::new(BackendErrorCode::InvalidState, "boom").target_unavailable(),
        );
        assert!(redacted.details.is_none());
    }
}
