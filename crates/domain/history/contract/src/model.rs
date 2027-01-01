use std::time::Duration;

use openless_values::{
    AudioFrame, BoxStream, ChannelId, OperationId, PageRequest, RecordId, RecordingId, Revision,
    StyleId, WallTimestamp,
};

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct DictationRecord {
    pub id: RecordId,
    pub revision: Revision,
    pub captured_at: WallTimestamp,
    pub duration: Duration,
    pub original_text: String,
    pub final_text: String,
    pub word_count: u64,
    pub style: Option<StyleId>,
    pub recognition_channel: Option<ChannelId>,
    pub polish_channel: Option<ChannelId>,
    pub recording: Option<RecordingId>,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct TimeRange {
    pub start_inclusive: WallTimestamp,
    pub end_exclusive: WallTimestamp,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct HistoryQuery {
    pub text: Option<String>,
    pub time: Option<TimeRange>,
    pub channel: Option<ChannelId>,
    pub page: PageRequest,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct UsageEntry {
    pub occurred_at: WallTimestamp,
    pub channel: ChannelId,
    pub service: String,
    pub model: Option<String>,
    pub record: Option<RecordId>,
    pub input_tokens: Option<u64>,
    pub output_tokens: Option<u64>,
    pub input_audio: Option<Duration>,
    pub output_audio: Option<Duration>,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct UsageQuery {
    pub time: Option<TimeRange>,
    pub channel: Option<ChannelId>,
    pub page: PageRequest,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct ActivityBucket {
    /// Caller-provided wall-clock bounds for the local day, including DST transitions.
    pub time: TimeRange,
    pub dictation_count: u64,
    pub word_count: u64,
    pub duration: Duration,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum RecordingRetention {
    Disabled,
    KeepFor(Duration),
    KeepIndefinitely,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct HistoryState {
    pub retention: RecordingRetention,
    pub retention_revision: Revision,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct HistoryCommit {
    pub operation: OperationId,
    pub change: HistoryChange,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub enum HistoryChange {
    Capture {
        record: DictationRecord,
        usage: Vec<UsageEntry>,
    },
    Reprocess {
        expected_revision: Revision,
        record: DictationRecord,
        usage: Vec<UsageEntry>,
    },
    RecordUsage(Vec<UsageEntry>),
    Delete {
        record: RecordId,
        expected_revision: Revision,
    },
    DetachRecording {
        record: RecordId,
        expected_revision: Revision,
        recording: RecordingId,
    },
    SetRetention {
        expected_revision: Revision,
        retention: RecordingRetention,
    },
    AcknowledgeRecordingRemoval(RecordingId),
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub enum ReprocessMode {
    Retranscribe { channel: ChannelId },
    Repolish { channel: ChannelId },
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub enum HistoryCommand {
    Delete {
        record: RecordId,
        expected_revision: Revision,
    },
    Play(RecordingId),
    StopPlayback(OperationId),
    Reprocess {
        record: RecordId,
        expected_revision: Revision,
        mode: ReprocessMode,
    },
    SetRetention {
        expected_revision: Revision,
        retention: RecordingRetention,
    },
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum HistoryError {
    Conflict { current: Revision },
    NotFound,
    InvalidChange,
    Unavailable,
}

pub struct RecordingWrite {
    pub id: RecordingId,
    pub audio: BoxStream<'static, Result<AudioFrame, RecordingError>>,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum RecordingError {
    NotFound,
    Conflict,
    UnsupportedFormat,
    Interrupted,
    Unavailable,
}
