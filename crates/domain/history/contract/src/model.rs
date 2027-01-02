use std::{collections::BTreeMap, time::Duration};

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, serde::Serialize, serde::Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum RecordSource {
    #[default]
    #[serde(rename = "voice", alias = "dictation")]
    Dictation,
    Qa,
    QuickNote,
    SelectionPolish,
    SelectionVoiceEdit,
    VoiceEdit,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, serde::Serialize, serde::Deserialize)]
pub enum DeliveryStatus {
    Inserted,
    Copied,
    Failed,
    Unknown,
}
#[derive(
    Clone, Copy, Debug, PartialEq, Eq, Ord, PartialOrd, serde::Serialize, serde::Deserialize,
)]
pub enum UsageRole {
    Asr,
    LanguageModel,
    Omni,
    Tts,
}

#[derive(
    Clone,
    Copy,
    Debug,
    Default,
    PartialEq,
    Eq,
    Ord,
    PartialOrd,
    serde::Serialize,
    serde::Deserialize,
)]
pub enum UsagePurpose {
    Recognition,
    Polish,
    Translation,
    Ask,
    Selection,
    Speech,
    QuickNote,
    VoiceEdit,
    CloudNote,
    #[default]
    Other,
}

use openless_values::{
    AudioFrame, BoxStream, ChannelId, OperationId, PageRequest, RecordId, RecordingId, Revision,
    StyleId, WallTimestamp,
};

#[derive(Clone, Default, Debug, PartialEq, Eq, serde::Serialize, serde::Deserialize)]
#[serde(default, rename_all = "camelCase")]
pub struct PipelineStage {
    pub provider: Option<String>,
    pub service: Option<String>,
    pub model: Option<String>,
    pub latency_ms: Option<u64>,
}

/// Capture-time facts. Channel or style edits cannot relabel earlier records.
#[derive(Clone, Default, Debug, PartialEq, Eq, serde::Serialize, serde::Deserialize)]
#[serde(default, rename_all = "camelCase")]
pub struct RecordPipeline {
    /// An unrecognized legacy source cannot inherit dictation deletion rules.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub original_source: Option<String>,
    pub recognition: PipelineStage,
    pub polish: PipelineStage,
    pub mode: Option<String>,
    pub error_code: Option<String>,
    pub style_mode: Option<String>,
    pub style_name: Option<String>,
    pub translation_active: bool,
    pub app_bundle_id: Option<String>,
    pub asr_transcript: Option<String>,
    pub polish_source: Option<String>,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct DictationRecord {
    pub pipeline: Box<RecordPipeline>,
    pub delivery: Option<DeliveryStatus>,
    pub source: RecordSource,
    pub application: Option<String>,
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
    pub source: Option<RecordSource>,
    pub text: Option<String>,
    pub time: Option<TimeRange>,
    pub channel: Option<ChannelId>,
    pub page: PageRequest,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, serde::Serialize, serde::Deserialize)]
#[serde(rename_all = "camelCase")]
pub enum CacheInputAccounting {
    Inclusive,
    ExcludesCache,
}

/// Immutable labels at call time. Absent accounting cannot prove a hit rate.
#[derive(Clone, Debug, Default, PartialEq, Eq, serde::Serialize, serde::Deserialize)]
#[serde(default, rename_all = "camelCase")]
pub struct UsageProvenance {
    pub channel: Option<String>,
    pub protocol: Option<String>,
    pub input_accounting: Option<CacheInputAccounting>,
}

impl UsageProvenance {
    /// Model labels come from configuration and imported records. Endpoints,
    /// credentials and paths are never identifiers in a report.
    pub fn identifier(raw: &str) -> Option<String> {
        let s = raw.trim();
        if s.is_empty()
            || s.len() > 160
            || s.contains("://")
            || s.starts_with(['/', '.'])
            || !s
                .chars()
                .all(|c| c.is_alphanumeric() || " ._-/+:·".contains(c))
        {
            return None;
        }
        let lower = s.to_ascii_lowercase();
        if lower.contains("authorization")
            || lower.contains("password")
            || lower.split([' ', '/', ':', '·']).any(|word| {
                [
                    "bearer",
                    "sk-",
                    "github_pat_",
                    "ghp_",
                    "gho_",
                    "xoxb-",
                    "akia",
                    "eyj",
                ]
                .iter()
                .any(|prefix| word.starts_with(prefix))
            })
        {
            return None;
        }
        Some(s.to_owned())
    }
    pub fn normalized(channel: &str) -> Self {
        Self {
            channel: Self::identifier(channel),
            protocol: None,
            input_accounting: Some(CacheInputAccounting::Inclusive),
        }
    }
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct UsageEntry {
    pub provenance: UsageProvenance,
    pub role: Option<UsageRole>,
    pub speech_chars: Option<u64>,
    pub purpose: UsagePurpose,
    pub cached_input_tokens: Option<u64>,
    pub cache_write_tokens: Option<u64>,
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
    ClearUsage,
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
    PreviewMaterial {
        record: RecordId,
        expected_revision: Revision,
        sequence: u32,
    },
    RemoveMaterial {
        record: RecordId,
        expected_revision: Revision,
        sequence: u32,
    },
    DeleteBatch(Vec<(RecordId, Revision)>),
    DeleteAll {
        source: Option<RecordSource>,
    },
    ClearUsage,
    PlayFrom {
        recording: RecordingId,
        position_ms: u64,
    },
    Export(RecordingId),
    Preview {
        record: RecordId,
        expected_revision: Revision,
        mode: ReprocessMode,
        style: Option<StyleId>,
    },
    ApplyPreview(OperationId),
    DiscardPreview(OperationId),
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

#[derive(Clone, Default, Debug, PartialEq, Eq)]
pub struct Usage {
    pub input_reported_calls: u64,
    pub output_reported_calls: u64,
    pub cache_eligible_calls: u64,
    pub cache_read_calls: u64,
    pub cache_write_calls: u64,
    pub cache_sample_calls: u64,
    pub speech_chars: Option<u64>,
    /// Only calls reporting cache accounting contribute to the hit rate.
    pub cache_sample_input: u64,
    pub cache_sample_hits: u64,
    pub cached_input_tokens: Option<u64>,
    pub cache_write_tokens: Option<u64>,
    pub requests: u64,
    pub input_tokens: u64,
    pub output_tokens: u64,
    pub input_audio: Duration,
    pub output_audio: Duration,
}
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Report {
    pub by_model: BTreeMap<String, Usage>,
    pub by_purpose: BTreeMap<UsagePurpose, Usage>,
    pub by_role: BTreeMap<UsageRole, Usage>,
    pub service_roles: BTreeMap<String, BTreeMap<UsageRole, Usage>>,
    pub activity: ActivityBucket,
    pub applications: BTreeMap<String, ActivityBucket>,
    pub providers: BTreeMap<String, Usage>,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum CacheStatus {
    NoEligible,
    Unreported,
    WriteOnly,
    Uncomparable,
    ZeroHits,
    Partial,
    WithWrites,
}

impl Report {
    /// Language and multimodal calls are the only cache-eligible sources.
    pub fn cache_total(&self) -> Usage {
        let mut total = Usage::default();
        for role in [UsageRole::LanguageModel, UsageRole::Omni] {
            if let Some(group) = self.by_role.get(&role) {
                total.merge(group)
            }
        }
        total
    }
}

impl Usage {
    fn merge(&mut self, other: &Self) {
        fn combine(a: Option<u64>, b: Option<u64>) -> Option<u64> {
            match (a, b) {
                (Some(a), Some(b)) => Some(a.saturating_add(b)),
                _ => a.or(b),
            }
        }
        self.speech_chars = combine(self.speech_chars, other.speech_chars);
        self.cached_input_tokens = combine(self.cached_input_tokens, other.cached_input_tokens);
        self.cache_write_tokens = combine(self.cache_write_tokens, other.cache_write_tokens);
        self.input_reported_calls = self
            .input_reported_calls
            .saturating_add(other.input_reported_calls);
        self.output_reported_calls = self
            .output_reported_calls
            .saturating_add(other.output_reported_calls);
        self.cache_eligible_calls = self
            .cache_eligible_calls
            .saturating_add(other.cache_eligible_calls);
        self.cache_read_calls = self.cache_read_calls.saturating_add(other.cache_read_calls);
        self.cache_write_calls = self
            .cache_write_calls
            .saturating_add(other.cache_write_calls);
        self.cache_sample_calls = self
            .cache_sample_calls
            .saturating_add(other.cache_sample_calls);
        self.cache_sample_input = self
            .cache_sample_input
            .saturating_add(other.cache_sample_input);
        self.cache_sample_hits = self
            .cache_sample_hits
            .saturating_add(other.cache_sample_hits);
        self.requests = self.requests.saturating_add(other.requests);
        self.input_tokens = self.input_tokens.saturating_add(other.input_tokens);
        self.output_tokens = self.output_tokens.saturating_add(other.output_tokens);
        self.input_audio = self.input_audio.saturating_add(other.input_audio);
        self.output_audio = self.output_audio.saturating_add(other.output_audio);
    }
    pub fn cache_status(&self) -> Vec<CacheStatus> {
        use CacheStatus::*;
        let writes = self.cache_write_tokens.unwrap_or_default() > 0;
        if self.cache_eligible_calls == 0 {
            return vec![NoEligible];
        }
        if self.cache_sample_calls == 0 {
            return vec![if self.cache_read_calls == 0 && writes {
                WriteOnly
            } else if self.cache_read_calls > 0 || self.cache_write_calls > 0 {
                Uncomparable
            } else {
                Unreported
            }];
        }
        let mut tags = vec![];
        if self.cache_sample_hits == 0 {
            tags.push(ZeroHits)
        }
        if writes {
            tags.push(WithWrites)
        }
        if self.cache_sample_calls < self.cache_eligible_calls {
            tags.push(Partial)
        }
        tags
    }
    pub fn cache_hit_percent(&self) -> Option<f64> {
        (self.cache_sample_input > 0)
            .then(|| self.cache_sample_hits as f64 * 100.0 / self.cache_sample_input as f64)
    }
}

/// Device-local summary only. Raw content is never part of the record or replica.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct HistoryMaterial {
    pub sequence: u32,
    pub kind: openless_dictation_contract::MaterialKind,
    pub available: bool,
}

pub struct RetainedMaterial {
    pub sequence: u32,
    pub kind: openless_dictation_contract::MaterialKind,
    pub image: Option<Vec<u8>>,
}
