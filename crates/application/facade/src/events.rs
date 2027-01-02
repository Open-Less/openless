use crate::{
    BoxStream, OperationError, OperationId, Revision, SequenceNo, SessionId, SubscriptionError,
    dictation::TranscriptUpdate, providers::LocalModelEvent,
};

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct EventCursor {
    pub epoch: u64,
    pub sequence: SequenceNo,
}

/// The first subscription error ends the stream. Cursors from another epoch require a snapshot.
pub type EventStream = BoxStream<'static, Result<CoreEvent, SubscriptionError>>;

#[derive(Clone)]
pub struct CoreEvent {
    pub cursor: EventCursor,
    pub revision: Revision,
    pub payload: EventPayload,
}

#[derive(Clone)]
pub enum EventPayload {
    Changed(Feature),
    OpenSettings(crate::Generation),
    OpenComputer(crate::lifecycle::HotkeyAction),
    PlaybackProgress {
        operation: OperationId,
        recording: crate::RecordingId,
        position_ms: u64,
    },
    MicrophoneLevel {
        operation: OperationId,
        per_mille: u16,
    },
    AudioLevel {
        session: SessionId,
        per_mille: u16,
    },
    Transcript(TranscriptUpdate),
    ModelProgress {
        operation: OperationId,
        update: LocalModelEvent,
    },
    OperationCompleted(OperationId),
    OperationFailed {
        operation: OperationId,
        error: OperationError,
    },
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Feature {
    Lifecycle,
    Dictation,
    Providers,
    Knowledge,
    History,
    Assist,
    Remote,
    Sync,
    Marketplace,
}
