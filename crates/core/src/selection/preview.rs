//! Selection preview ownership, revision input and recovery after a failed write.
use crate::domains::{
    SelectionPhase, SelectionPolishRequest, SelectionRevision, SelectionSnapshot,
};
use crate::{
    BackendError, BackendErrorCode, InsertOutcome, OpenLessBackend, PolishMode, SessionId,
};

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum PreviewChange {
    Keep,
    Release,
    Dismiss,
    Open(SessionId),
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum SelectionResult {
    Copied,
    PasteSent,
    Replaced,
    OriginalInHistory,
}

impl SelectionSnapshot {
    pub fn preview_change(&self, current: Option<SessionId>) -> PreviewChange {
        use SelectionPhase::*;
        if let Some(id) = current {
            let same = self.session_id == Some(id);
            match self.phase {
                Preview | Applying if same => return PreviewChange::Keep,
                Completed | Failed | Cancelled if !same => return PreviewChange::Keep,
                Idle | Completed | Failed | Cancelled if same => return PreviewChange::Release,
                _ => {}
            }
        }
        match (self.phase, self.session_id) {
            (Preview, Some(id)) => PreviewChange::Open(id),
            _ => PreviewChange::Dismiss,
        }
    }

    pub fn selection_result(&self) -> SelectionResult {
        match self.insert_outcome {
            Some(InsertOutcome::CopiedFallback) => SelectionResult::Copied,
            Some(InsertOutcome::PasteSent) => SelectionResult::PasteSent,
            _ if self
                .source_text
                .as_ref()
                .is_some_and(|text| text.chars().nth(4000).is_some()) =>
            {
                SelectionResult::OriginalInHistory
            }
            _ => SelectionResult::Replaced,
        }
    }

    fn owns_preview(&self, id: SessionId) -> bool {
        self.session_id == Some(id) && self.phase == SelectionPhase::Preview
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum MissingInput {
    Instruction,
    Text,
}

/// The edited text stays byte-for-byte intact, including leading and trailing spaces.
pub struct PreviewText(String);

impl PreviewText {
    pub fn parse(text: &str) -> Option<Self> {
        (!text.trim().is_empty()).then(|| Self(text.to_owned()))
    }
}

pub struct RevisionInput {
    text: PreviewText,
    instruction: String,
}

impl RevisionInput {
    pub fn has_instruction(instruction: &str) -> bool {
        !instruction.trim().is_empty()
    }

    pub fn parse(text: &str, instruction: &str) -> Result<Self, MissingInput> {
        let instruction = instruction.trim();
        if instruction.is_empty() {
            return Err(MissingInput::Instruction);
        }
        Ok(Self {
            text: PreviewText::parse(text).ok_or(MissingInput::Text)?,
            instruction: instruction.to_owned(),
        })
    }
}

pub struct ConfirmationFailure {
    pub error: Box<BackendError>,
    pub retry_text: Option<String>,
}

fn checked_revision(revision: SelectionRevision) -> Result<SelectionRevision, BackendError> {
    if revision.text.trim().is_empty() {
        return Err(BackendError::new(
            BackendErrorCode::Provider,
            "selection revision returned empty text",
        ));
    }
    Ok(revision)
}

impl OpenLessBackend {
    pub async fn polish_current_selection(&self) -> Result<(), BackendError> {
        match self
            .services()
            .selection
            .begin_polish(SelectionPolishRequest {
                selected_text: None,
                mode: PolishMode::Raw,
                instruction: None,
            })
            .await
        {
            Ok(_) => Ok(()),
            Err(error) if error.code == BackendErrorCode::Busy => Ok(()),
            Err(error) => Err(error),
        }
    }

    pub async fn cancel_current_preview(&self, id: SessionId) {
        let api = &self.services().selection;
        if api
            .snapshot()
            .await
            .is_ok_and(|state| state.owns_preview(id))
        {
            let _ = api.cancel(Some(id)).await;
        }
    }

    pub async fn revise_selection_preview(
        &self,
        id: SessionId,
        input: RevisionInput,
    ) -> Result<SelectionRevision, BackendError> {
        let revision = self
            .services()
            .selection
            .revise_preview(id, input.text.0, input.instruction)
            .await?;
        checked_revision(revision)
    }

    pub fn step_selection_preview(
        &self,
        id: SessionId,
        redo: bool,
    ) -> Result<SelectionRevision, BackendError> {
        checked_revision(self.services().selection.move_preview(id, redo)?)
    }

    pub async fn confirm_selection_preview(
        &self,
        id: SessionId,
        text: PreviewText,
    ) -> Result<(), ConfirmationFailure> {
        let api = &self.services().selection;
        if let Err(error) = api.confirm(id, Some(text.0.clone())).await {
            let retry_text = api
                .snapshot()
                .await
                .is_ok_and(|state| state.owns_preview(id))
                .then_some(text.0);
            return Err(ConfirmationFailure {
                error: Box::new(error),
                retry_text,
            });
        }
        Ok(())
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum SelectionFailure {
    InvalidEditPlan,
    NoSelection,
    OutcomeUnknown,
    AccessibilityRequired,
    SecureInputBlocked,
    SelectionTooLong,
    TargetUnavailable,
    TargetChanged,
    PreviewUnavailable,
    CannotRevert,
    EmptyInstruction,
    EmptyOutput,
    OriginalUnavailable,
    ResultInHistory,
    EmptyTranscript,
    InputTooLarge,
    Persistence,
    Busy,
    VaultLocked,
    PermissionDenied,
    Unsupported,
    Cancelled,
    Platform,
    InvalidArgument,
    InvalidState,
    Provider,
    RequestFailed,
}

impl SelectionFailure {
    /// Stable diagnostics never include selections, model output or raw provider errors.
    pub fn code(self) -> &'static str {
        use SelectionFailure::*;
        match self {
            InvalidEditPlan => "invalid_edit_plan",
            NoSelection => "no_selection",
            OutcomeUnknown => "outcome_unknown",
            AccessibilityRequired => "accessibility_required",
            SecureInputBlocked => "secure_input_blocked",
            SelectionTooLong => "selection_too_long",
            TargetUnavailable => "target_unavailable",
            TargetChanged => "target_changed",
            PreviewUnavailable => "preview_unavailable",
            CannotRevert => "cannot_revert",
            EmptyInstruction => "empty_instruction",
            EmptyOutput => "empty_output",
            OriginalUnavailable => "original_unavailable",
            ResultInHistory => "result_in_history",
            EmptyTranscript => "empty_transcript",
            InputTooLarge => "input_too_large",
            Persistence => "persistence",
            Busy => "busy",
            VaultLocked => "vault_locked",
            PermissionDenied => "permission_denied",
            Unsupported => "unsupported",
            Cancelled => "cancelled",
            Platform => "platform",
            InvalidArgument => "invalid_argument",
            InvalidState => "invalid_state",
            Provider => "provider",
            RequestFailed => "request_failed",
        }
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct SelectionIssue {
    pub failure: SelectionFailure,
    pub cancelled: bool,
}

pub fn is_silent_cancel(error: &BackendError) -> bool {
    error.code == BackendErrorCode::Cancelled
        && matches!(
            error.message.as_str(),
            "selection session is no longer active"
                | "selection session cancelled"
                | "selection capture revoked"
                | "selection capture expired"
        )
}

impl BackendError {
    pub fn selection_issue(&self) -> SelectionIssue {
        use SelectionFailure::*;
        let msg = self.message.as_str();
        let failure = match msg {
            _ if msg.contains("---model_output---") || msg.contains("invalid EditPlan") => {
                InvalidEditPlan
            }
            "selectionPolishNoSelection"
            | "selected text must not be empty"
            | "no selection is available for editing"
            | "askSelectionRequired" => NoSelection,
            "selectionPolishWriteUnconfirmed" => OutcomeUnknown,
            "selectionPolishAccessibilityRequired" => AccessibilityRequired,
            "selectionPolishSecureInputBlocked" => SecureInputBlocked,
            "selectionPolishSelectionTooLong" => SelectionTooLong,
            "selectionPolishTargetUnavailable" => TargetUnavailable,
            "selectionPolishTargetChanged"
            | "selectionPolishSelectionChanged"
            | "selection_edit_target_changed"
            | "selection edit target belongs to a stale Selection Voice session"
            | "selection voice preview owner is stale"
            | "selection voice session is stale"
            | "selection session is stale"
            | "selection session is no longer active" => TargetChanged,
            "selection preview is not awaiting confirmation"
            | "selection source is unavailable"
            | "selection voice preview is unavailable"
            | "qa_edit_preview_unavailable"
            | "QA preview was closed" => PreviewUnavailable,
            "selection voice preview cannot be reverted"
            | "selection session is not revertible" => CannotRevert,
            "selection voice instruction must not be empty"
            | "voice edit instruction must not be empty" => EmptyInstruction,
            "selection voice model returned empty text"
            | "selection revision returned empty text"
            | "LLM provider returned empty polish output"
            | "Omni provider returned empty polish output"
            | "voice edit plan produced an empty preview"
            | "translation produced empty text"
            | "compose produced empty text"
            | "preview text must not be empty"
            | "llmReasoningNoText" => EmptyOutput,
            "selectionOriginalCopyFailed" | "selectionOriginalUnavailable" => OriginalUnavailable,
            "selectionResultInHistory" => ResultInHistory,
            "transcription provider returned an empty transcript" => EmptyTranscript,
            _ if self.is_target_unavailable() => TargetUnavailable,
            _ if msg == "selectionInputTooLarge"
                || msg.contains("llmResponseIncomplete")
                || msg.contains("context_length")
                || msg.contains("maximum context")
                || msg.contains("413")
                || self.http_status() == Some(413)
                || self.provider_reason() == Some("context_too_large") =>
            {
                InputTooLarge
            }
            _ => match self.code {
                BackendErrorCode::OutcomeUnknown => OutcomeUnknown,
                BackendErrorCode::Persistence => Persistence,
                BackendErrorCode::Busy => Busy,
                BackendErrorCode::VaultLocked => VaultLocked,
                BackendErrorCode::PermissionDenied => PermissionDenied,
                BackendErrorCode::Unsupported => Unsupported,
                BackendErrorCode::Cancelled => Cancelled,
                BackendErrorCode::Platform => Platform,
                BackendErrorCode::InvalidArgument => InvalidArgument,
                BackendErrorCode::InvalidState => InvalidState,
                BackendErrorCode::Provider
                    if self.provider_reason().is_some() || self.http_status().is_some() =>
                {
                    Provider
                }
                BackendErrorCode::Provider | BackendErrorCode::Internal => RequestFailed,
            },
        };
        let cancelled = match failure {
            NoSelection | TargetChanged | EmptyInstruction | EmptyTranscript | Cancelled
            | InvalidArgument => true,
            AccessibilityRequired
            | SecureInputBlocked
            | SelectionTooLong
            | TargetUnavailable
            | OriginalUnavailable
            | ResultInHistory => matches!(
                self.code,
                BackendErrorCode::Cancelled | BackendErrorCode::InvalidArgument
            ),
            _ => false,
        };
        SelectionIssue { failure, cancelled }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn preview_ownership_rejects_stale_completions_and_protects_active_edits() {
        let id = SessionId::new();
        let other = SessionId::new();
        let mut state = SelectionSnapshot {
            phase: SelectionPhase::Preview,
            session_id: Some(id),
            ..Default::default()
        };
        assert!(state.owns_preview(id));
        assert!(!state.owns_preview(other));
        assert_eq!(state.preview_change(Some(id)), PreviewChange::Keep);
        assert_eq!(state.preview_change(Some(other)), PreviewChange::Open(id));
        state.phase = SelectionPhase::Applying;
        assert!(!state.owns_preview(id));
        assert_eq!(state.preview_change(Some(id)), PreviewChange::Keep);
        assert_eq!(state.preview_change(Some(other)), PreviewChange::Dismiss);
        for phase in [
            SelectionPhase::Completed,
            SelectionPhase::Failed,
            SelectionPhase::Cancelled,
        ] {
            state.phase = phase;
            assert_eq!(state.preview_change(Some(other)), PreviewChange::Keep);
            assert_eq!(state.preview_change(Some(id)), PreviewChange::Release);
            assert!(!state.owns_preview(id));
        }
    }

    #[test]
    fn revision_requires_instruction_before_text_and_keeps_edit_whitespace() {
        assert!(matches!(
            RevisionInput::parse(" ", " \t"),
            Err(MissingInput::Instruction)
        ));
        assert!(matches!(
            RevisionInput::parse(" ", "revise"),
            Err(MissingInput::Text)
        ));
        let input = RevisionInput::parse("  original\n", " revise ").unwrap();
        assert_eq!(input.instruction, "revise");
        assert_eq!(input.text.0, "  original\n");
        assert!(checked_revision(SelectionRevision {
            text: "  ".to_owned(),
            can_undo: true,
            can_redo: false
        })
        .is_err());
    }

    #[test]
    fn recovery_uses_character_count_and_preserves_delivery_outcome() {
        let mut state = SelectionSnapshot {
            phase: SelectionPhase::Completed,
            source_text: Some("字".repeat(4000)),
            ..Default::default()
        };
        assert_eq!(state.selection_result(), SelectionResult::Replaced);
        state.source_text = Some("字".repeat(4001));
        assert_eq!(state.selection_result(), SelectionResult::OriginalInHistory);
        state.insert_outcome = Some(InsertOutcome::CopiedFallback);
        assert_eq!(state.selection_result(), SelectionResult::Copied);
        state.insert_outcome = Some(InsertOutcome::PasteSent);
        assert_eq!(state.selection_result(), SelectionResult::PasteSent);
    }

    #[test]
    fn explicit_recovery_and_model_errors_take_precedence_over_generic_provider_metadata() {
        let history = BackendError::new(BackendErrorCode::InvalidState, "selectionResultInHistory")
            .target_unavailable();
        assert_eq!(
            history.selection_issue().failure,
            SelectionFailure::ResultInHistory
        );
        let oversized =
            BackendError::new(BackendErrorCode::Provider, "unavailable").with_http_status(413);
        assert_eq!(
            oversized.selection_issue().failure,
            SelectionFailure::InputTooLarge
        );
        let private = BackendError::new(
            BackendErrorCode::Provider,
            "invalid EditPlan\n---model_output---",
        )
        .with_http_status(413);
        assert_eq!(
            private.selection_issue().failure,
            SelectionFailure::InvalidEditPlan
        );
        assert!(!private.selection_issue().cancelled);
        let stale = BackendError::new(
            BackendErrorCode::Cancelled,
            "selection session is no longer active",
        );
        assert!(stale.selection_issue().cancelled);
        assert!(is_silent_cancel(&stale));
    }

    #[tokio::test]
    async fn confirmation_restores_edited_text_only_for_the_same_live_preview() {
        use crate::domains::SelectionApi;
        use futures_util::future::BoxFuture;
        use std::sync::Arc;

        struct FailingWrite(SelectionSnapshot);

        impl SelectionApi for FailingWrite {
            fn snapshot(&self) -> BoxFuture<'static, Result<SelectionSnapshot, BackendError>> {
                let snapshot = self.0.clone();
                Box::pin(async move { Ok(snapshot) })
            }
            fn begin_polish(
                &self,
                _: SelectionPolishRequest,
            ) -> BoxFuture<'static, Result<SessionId, BackendError>> {
                unreachable!()
            }
            fn confirm(
                &self,
                _: SessionId,
                text: Option<String>,
            ) -> BoxFuture<'static, Result<(), BackendError>> {
                assert_eq!(text.as_deref(), Some("  manual edit\n"));
                Box::pin(async { Err(BackendError::new(BackendErrorCode::Platform, "failed")) })
            }
            fn cancel(&self, _: Option<SessionId>) -> BoxFuture<'static, Result<(), BackendError>> {
                unreachable!()
            }
            fn revert(&self, _: SessionId) -> BoxFuture<'static, Result<(), BackendError>> {
                unreachable!()
            }
        }
        let id = SessionId::new();
        for (session, phase, restore) in [
            (id, SelectionPhase::Preview, true),
            (SessionId::new(), SelectionPhase::Preview, false),
            (id, SelectionPhase::Failed, false),
        ] {
            let dir = crate::testing::TestDataDir::new("preview-failure");
            let mut deps = crate::BackendDependencies::unsupported();
            deps.services.selection = Arc::new(FailingWrite(SelectionSnapshot {
                session_id: Some(session),
                phase,
                preview_text: Some("older".to_owned()),
                ..Default::default()
            }));
            let core = OpenLessBackend::new(
                crate::BackendConfig {
                    data_dir: dir.path().to_owned(),
                    ..Default::default()
                },
                deps,
            )
            .unwrap();
            let text = PreviewText::parse("  manual edit\n").unwrap();
            let failure = core.confirm_selection_preview(id, text).await.unwrap_err();
            assert_eq!(failure.error.code, BackendErrorCode::Platform);
            assert_eq!(
                failure.retry_text.as_deref(),
                restore.then_some("  manual edit\n")
            );
        }
    }
}
