use openless_dictation_contract::{EditReceipt, TargetReceipt};
use openless_values::{LanguageTag, LocationId, OperationId, Revision, SessionId};

pub struct Attachment {
    pub media_type: String,
    pub contents: Vec<u8>,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct SearchHit {
    pub title: String,
    pub excerpt: String,
    pub source: String,
}

pub enum Prompt {
    Text(String),
    Voice(SessionId),
}

pub enum SelectionTask {
    Rewrite(Prompt),
    Polish,
    Translate(LanguageTag),
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Change {
    Unchanged(String),
    Inserted(String),
    Removed(String),
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct SelectionPreview {
    pub target: TargetReceipt,
    pub revision: Revision,
    pub changes: Vec<Change>,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Turn {
    pub question: String,
    pub answer: String,
    pub sources: Vec<SearchHit>,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Action {
    CodingAgent {
        instruction: String,
        workspace: LocationId,
    },
    Computer {
        server: String,
        tool: String,
        arguments: Vec<(String, String)>,
    },
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Risk {
    ReadOnly,
    ModifiesState,
    Destructive,
    Blocked,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct ActionProposal {
    pub operation: OperationId,
    pub action: Action,
    pub risk: Risk,
}

pub enum Authorization {
    Policy,
    UserConfirmed,
}

pub struct AuthorizedAction {
    pub proposal: ActionProposal,
    pub authorization: Authorization,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum ServerHealth {
    Ready,
    Unreachable,
    AuthenticationRequired,
    ToolUnavailable,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum AssistError {
    AttachmentUnavailable,
    AttachmentTooLarge,
    SearchUnavailable,
    UnhealthyServer,
    Unauthorized,
    ExecutionFailed,
    Cancelled,
}

pub enum AssistCommand {
    Preview(SelectionTask),
    Apply {
        session: SessionId,
        revision: Revision,
    },
    Restore {
        session: SessionId,
        edit: EditReceipt,
    },
    Ask {
        conversation: Option<SessionId>,
        prompt: Prompt,
        attachments: Vec<LocationId>,
        allow_web_fallback: bool,
    },
    Propose(Action),
    Confirm(OperationId),
    Reject(OperationId),
    Cancel(SessionId),
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub enum AssistState {
    Idle,
    Working(SessionId),
    Reviewing {
        session: SessionId,
        preview: SelectionPreview,
    },
    Applied {
        session: SessionId,
        edit: EditReceipt,
    },
    Conversation {
        session: SessionId,
        turns: Vec<Turn>,
    },
    AwaitingApproval(ActionProposal),
    ActionCompleted {
        operation: OperationId,
        output: String,
    },
}
