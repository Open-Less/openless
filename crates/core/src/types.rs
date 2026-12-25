use serde::{Deserialize, Serialize};
use uuid::Uuid;

/// Opaque identifier for one dictation session.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Serialize, Deserialize)]
#[serde(transparent)]
pub struct SessionId(Uuid);

impl SessionId {
    pub fn new() -> Self {
        Self(Uuid::new_v4())
    }

    pub const fn from_uuid(value: Uuid) -> Self {
        Self(value)
    }

    pub const fn as_uuid(self) -> Uuid {
        self.0
    }
}

impl Default for SessionId {
    fn default() -> Self {
        Self::new()
    }
}

fn default_true() -> bool {
    true
}

#[derive(Debug, Clone, Copy, Serialize, Deserialize, PartialEq, Eq, Default)]
#[serde(rename_all = "lowercase")]
pub enum PolishMode {
    Raw,
    #[default]
    Light,
    Structured,
    Formal,
}

impl PolishMode {
    pub fn display_name(&self) -> &'static str {
        match self {
            Self::Raw => "原文",
            Self::Light => "轻度润色",
            Self::Structured => "清晰结构",
            Self::Formal => "正式表达",
        }
    }
}

#[derive(Debug, Clone, Copy, Serialize, Deserialize, PartialEq, Eq, Default)]
#[serde(rename_all = "snake_case")]
pub enum HistorySource {
    #[default]
    Voice,
    Qa,
    QuickNote,
    SelectionPolish,
    SelectionVoiceEdit,
    VoiceEdit,
}

#[derive(Debug, Clone, Copy, Serialize, Deserialize, PartialEq, Eq)]
#[serde(rename_all = "camelCase")]
pub enum HistoryInsertStatus {
    Inserted,
    PasteSent,
    CopiedFallback,
    Failed,
    NotRequested,
}

#[derive(Debug, Clone, Copy, Serialize, Deserialize, PartialEq, Eq)]
#[serde(rename_all = "camelCase")]
pub enum HistoryReferenceKind {
    Text,
    Link,
    Image,
    File,
    Directory,
}

#[derive(Debug, Clone, Serialize, Deserialize, PartialEq, Eq)]
#[serde(rename_all = "camelCase")]
pub struct HistoryReference {
    pub sequence: u32,
    pub kind: HistoryReferenceKind,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub image_index: Option<u32>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub name: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub text: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub url: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub stored_file: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub rendered_token: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub size_bytes: Option<u64>,
}

#[derive(Debug, Clone, Serialize, Deserialize, PartialEq, Eq)]
#[serde(rename_all = "camelCase")]
pub struct DictationSession {
    pub id: String,
    pub created_at: String,
    #[serde(default)]
    pub source: HistorySource,
    pub raw_transcript: String,
    #[serde(default)]
    pub asr_transcript: Option<String>,
    pub final_text: String,
    pub mode: PolishMode,
    #[serde(default)]
    pub style_pack_id: Option<String>,
    #[serde(default)]
    pub translation_active: bool,
    #[serde(default)]
    pub polish_source: Option<String>,
    pub app_bundle_id: Option<String>,
    pub app_name: Option<String>,
    pub insert_status: HistoryInsertStatus,
    pub error_code: Option<String>,
    pub duration_ms: Option<u64>,
    pub dictionary_entry_count: Option<u32>,
    #[serde(default)]
    pub has_audio_recording: Option<bool>,
    #[serde(default)]
    pub asr_provider: Option<String>,
    #[serde(default)]
    pub asr_model: Option<String>,
    #[serde(default)]
    pub llm_provider: Option<String>,
    #[serde(default)]
    pub llm_model: Option<String>,
    #[serde(default)]
    pub pipeline_mode: Option<String>,
    #[serde(default)]
    pub asr_ms: Option<u64>,
    #[serde(default)]
    pub polish_ms: Option<u64>,
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub references: Vec<HistoryReference>,
}

impl DictationSession {
    pub fn can_apply_retranscription(&self) -> bool {
        self.source == HistorySource::QuickNote
            || matches!(
                self.error_code.as_deref(),
                Some("recording" | "recordingFailed" | "transcribeFailed" | "emptyTranscript")
            )
            || (self.error_code.as_deref() == Some("polishFailed")
                && self.raw_transcript.trim().is_empty()
                && self.final_text.trim().is_empty()
                && self.asr_transcript.as_deref().is_none_or(|text| text.trim().is_empty()))
    }
}

/// Origin of a deterministic correction rule.
#[derive(Debug, Clone, Copy, Serialize, Deserialize, PartialEq, Eq, Default)]
#[serde(rename_all = "camelCase")]
pub enum RuleSource {
    #[default]
    Manual,
    Learned,
}

/// One deterministic text correction shared by dictation and selection flows.
#[derive(Debug, Clone, Serialize, Deserialize, PartialEq, Eq)]
#[serde(rename_all = "camelCase")]
pub struct CorrectionRule {
    pub id: String,
    pub pattern: String,
    pub replacement: String,
    #[serde(default = "default_true")]
    pub enabled: bool,
    #[serde(default)]
    pub created_at: String,
    #[serde(default)]
    pub source: RuleSource,
    #[serde(default, skip_serializing_if = "std::ops::Not::not")]
    pub is_regex: bool,
}

#[derive(Debug, Clone, Serialize, Deserialize, PartialEq, Eq)]
#[serde(rename_all = "camelCase")]
pub struct DictionaryEntry {
    pub id: String,
    pub phrase: String,
    #[serde(default, alias = "notes")]
    pub note: Option<String>,
    #[serde(default = "default_true")]
    pub enabled: bool,
    #[serde(default, alias = "hitCount")]
    pub hits: u64,
    #[serde(default)]
    pub created_at: String,
}

#[derive(Debug, Clone, Serialize, Deserialize, PartialEq, Eq)]
#[serde(rename_all = "camelCase")]
pub struct VocabPreset {
    pub id: String,
    pub name: String,
    pub phrases: Vec<String>,
}

#[derive(Debug, Clone, Serialize, Deserialize, Default, PartialEq, Eq)]
#[serde(default, rename_all = "camelCase")]
pub struct VocabPresetStore {
    pub custom: Vec<VocabPreset>,
    pub overrides: Vec<VocabPreset>,
    pub disabled_builtin_preset_ids: Vec<String>,
}

#[derive(Debug, Clone, Copy, Serialize, Deserialize, PartialEq, Eq, Default)]
#[serde(rename_all = "camelCase")]
pub enum SelectionVoiceIntentMode {
    #[default]
    Prompt,
    Auto,
    Manual,
    Heuristic,
}

#[derive(Debug, Clone, Copy, Serialize, Deserialize, PartialEq, Eq, Default)]
#[serde(rename_all = "camelCase")]
pub enum SelectionVoiceManualIntent {
    #[default]
    Question,
    Edit,
    Compose,
}

impl std::fmt::Display for SessionId {
    fn fmt(&self, formatter: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        self.0.fmt(formatter)
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub enum DictationPhase {
    Idle,
    Starting,
    Recording,
    Transcribing,
    Polishing,
    Inserting,
    Completed,
    Cancelled,
    Failed,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct DictationStateSnapshot {
    pub phase: DictationPhase,
    pub session_id: Option<SessionId>,
    pub elapsed_ms: u64,
    pub level: f32,
    pub message: Option<String>,
    #[serde(default)]
    pub translation_active: bool,
    #[serde(default)]
    pub recording_ready: bool,
    #[serde(default)]
    pub skip_auto_style: bool,
    #[serde(default)]
    pub style_pack_id: Option<String>,
    #[serde(default)]
    pub style_pack_name: Option<String>,
}

impl Default for DictationStateSnapshot {
    fn default() -> Self {
        Self {
            phase: DictationPhase::Idle,
            session_id: None,
            elapsed_ms: 0,
            level: 0.0,
            message: None,
            translation_active: false,
            recording_ready: false,
            skip_auto_style: false,
            style_pack_id: None,
            style_pack_name: None,
        }
    }
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct DictationResult {
    pub session_id: SessionId,
    pub raw_text: String,
    pub polished_text: String,
    /// ASR completed, but the requested post-processing did not. A client may offer
    /// the original transcript or retry without acquiring the microphone again.
    #[serde(default)]
    pub polish_failed: bool,
    #[serde(default)]
    pub polish_source: Option<String>,
    #[serde(default)]
    pub duration_ms: u64,
    pub inserted: InsertStatus,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub enum InsertStatus {
    Inserted,
    PasteSent,
    CopiedFallback,
    NotRequested,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct TranscriptDelta {
    pub text: String,
    pub offset: u64,
    pub is_final: bool,
}

#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct TranscriptAccumulator {
    text: String,
    // The wire protocol counts Unicode scalar values, independent of UTF-8 bytes.
    chars: usize,
}

impl TranscriptAccumulator {
    pub(crate) fn from_text(text: String) -> Self {
        Self { chars: text.chars().count(), text }
    }

    pub fn text(&self) -> &str {
        &self.text
    }

    pub fn char_len(&self) -> usize {
        self.chars
    }

    pub fn apply(&mut self, delta: &TranscriptDelta) -> Result<(), crate::errors::BackendError> {
        let offset = usize::try_from(delta.offset).map_err(|_| {
            crate::errors::BackendError::new(
                crate::errors::BackendErrorCode::InvalidArgument,
                "transcript offset exceeds this platform's address space",
            )
        })?;
        if offset > self.chars {
            return Err(crate::errors::BackendError::new(
                crate::errors::BackendErrorCode::InvalidArgument,
                "transcript delta starts after the current text",
            ));
        }
        // Appends never walk the prefix. Revisions typically touch only
        // the last words, so locate their boundary from the nearer end.
        if offset < self.chars {
            let removed = self.chars - offset;
            let byte = if offset == 0 || self.text.len() == self.chars {
                offset
            } else if removed <= offset {
                self.text.char_indices().nth_back(removed - 1).unwrap().0
            } else {
                self.text.char_indices().nth(offset).unwrap().0
            };
            self.text.truncate(byte);
        }
        self.text.push_str(&delta.text);
        self.chars = offset + delta.text.chars().count();
        Ok(())
    }
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct PolishDelta {
    pub text: String,
    pub offset: u64,
    pub is_final: bool,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct InsertFallbackPayload {
    pub reason: String,
    pub copied_text: Option<String>,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct PreferencesChange {
    pub revision: u64,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct DownloadProgress {
    pub resource_id: String,
    pub completed_bytes: u64,
    pub total_bytes: Option<u64>,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct PermissionSnapshot {
    pub microphone: PermissionState,
    pub accessibility: PermissionState,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum PermissionState {
    Unknown,
    Granted,
    Denied,
    Restricted,
    NoDevice,
    Unsupported,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct NotificationPayload {
    pub level: NotificationLevel,
    pub message: String,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum NotificationLevel {
    Info,
    Success,
    Warning,
    Error,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct HistoryChange {
    pub revision: u64,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct VocabularyChange {
    pub revision: u64,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct StylePackChange {
    pub revision: u64,
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::shared_types::PlatformCapabilities;

    #[test]
    fn transcript_accumulator_applies_unicode_replace_from_offsets() {
        let mut transcript = TranscriptAccumulator::default();
        transcript
            .apply(&TranscriptDelta {
                text: "你".into(),
                offset: 0,
                is_final: false,
            })
            .unwrap();
        transcript
            .apply(&TranscriptDelta {
                text: "你好🙂".into(),
                offset: 0,
                is_final: true,
            })
            .unwrap();
        assert_eq!(transcript.text(), "你好🙂");
        transcript
            .apply(&TranscriptDelta {
                text: "们".into(),
                offset: 1,
                is_final: true,
            })
            .unwrap();
        assert_eq!(transcript.text(), "你们");
        assert!(transcript
            .apply(&TranscriptDelta {
                text: "gap".into(),
                offset: 3,
                is_final: false,
            })
            .is_err());
        assert_eq!(transcript.text(), "你们");
        assert_eq!(transcript.char_len(), 2);
    }

    #[test]
    fn host_dto_serialization_names_and_units_are_stable() {
        let session = SessionId::new();
        let snapshot = DictationStateSnapshot {
            phase: DictationPhase::Transcribing,
            session_id: Some(session),
            elapsed_ms: 1500,
            level: 0.5,
            message: None,
            translation_active: true,
            recording_ready: true,
            ..Default::default()
        };
        let value = serde_json::to_value(snapshot).unwrap();
        assert_eq!(value["phase"], "transcribing");
        assert_eq!(value["elapsedMs"], 1500);
        assert_eq!(value["translationActive"], true);
        assert_eq!(value["level"], 0.5);
        assert!(value.get("sessionId").is_some());
        assert!(value.get("elapsed_ms").is_none());

        let result = serde_json::to_value(DictationResult {
            session_id: session,
            raw_text: "raw".to_string(),
            polished_text: "polished".to_string(),
            polish_failed: false,
            polish_source: None,
            duration_ms: 1200,
            inserted: InsertStatus::CopiedFallback,
        })
        .unwrap();
        assert_eq!(result["inserted"], "copiedFallback");
        assert_eq!(result["rawText"], "raw");
        assert_eq!(result["polishedText"], "polished");
        assert_eq!(result["durationMs"], 1200);
    }

    #[test]
    fn dictation_result_accepts_the_pre_v1_json_fixture() {
        let session = SessionId::new();
        let fixture = serde_json::json!({
            "sessionId": session,
            "rawText": "raw",
            "polishedText": "polished",
            "inserted": "inserted"
        });

        let result: DictationResult = serde_json::from_value(fixture).unwrap();

        assert_eq!(result.session_id, session);
        assert_eq!(result.polish_source, None);
        assert_eq!(result.duration_ms, 0);
    }

    #[test]
    fn capability_dto_uses_host_facing_camel_case_fields() {
        let value = serde_json::to_value(PlatformCapabilities {
            platform: "linux".to_string(),
            supports_desktop_hotkey: true,
            supports_tray: false,
            supports_overlay: false,
            supports_ime_input: true,
            supports_local_asr: true,
            supports_local_qwen3_mlx: false,
            supports_in_app_dictation: false,
            supports_auto_update: false,
            supports_voice_edit: false,
        })
        .unwrap();
        assert_eq!(value["supportsDesktopHotkey"], true);
        assert_eq!(value["supportsImeInput"], true);
        assert!(value.get("supports_desktop_hotkey").is_none());
    }
}
