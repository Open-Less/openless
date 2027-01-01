//! Decisions based on a saved record. Selection, scrolling and translated labels belong to the caller.
use crate::{
    DictationSession, HistoryInsertStatus, HistorySource, RepolishRequest, StylePack,
    UserPreferences,
};
use std::collections::HashSet;

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum HistoryIssue {
    PasteUnconfirmed,
    LlmNotConfigured,
    PolishFailed { has_fallback: bool },
    TranscribeFailed,
    RecordingFailed,
    EmptyTranscript,
    TargetChanged,
    AccessRequired,
    ClipboardProtected,
    InsertFailed,
    Cancelled,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum HistoryResult {
    Original,
    Edited,
    Polished,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum HistoryScope {
    All,
    QuickNotes,
}

pub struct HistoryMatches {
    pub indexes: Vec<usize>,
    pub can_clear: bool,
}

pub fn search(records: &[DictationSession], query: &str, scope: HistoryScope) -> HistoryMatches {
    let query = query.trim().to_lowercase();
    let contains = |text: &str| text.to_lowercase().contains(&query);
    let indexes = records
        .iter()
        .enumerate()
        .filter(|(_, r)| {
            (scope == HistoryScope::All || r.source == HistorySource::QuickNote)
                && (query.is_empty()
                    || contains(&r.raw_transcript)
                    || r.asr_transcript.as_deref().is_some_and(contains)
                    || contains(&r.final_text)
                    || r.references
                        .iter()
                        .flat_map(|r| [&r.text, &r.url, &r.name])
                        .flatten()
                        .any(|text| contains(text)))
        })
        .map(|(i, _)| i)
        .collect();
    HistoryMatches {
        indexes,
        can_clear: records.iter().any(|r| r.source != HistorySource::QuickNote),
    }
}

pub fn selected_originals<'a>(
    records: &'a [DictationSession],
    visible: &'a [usize],
    selected: &'a HashSet<String>,
) -> impl Iterator<Item = &'a str> {
    visible
        .iter()
        .filter_map(|&i| records.get(i))
        .filter(|record| selected.contains(&record.id))
        .map(original_transcript)
        .filter(|text| !text.is_empty())
}

pub fn original_transcript(record: &DictationSession) -> &str {
    if !record.raw_transcript.trim().is_empty() {
        &record.raw_transcript
    } else {
        record
            .asr_transcript
            .as_deref()
            .filter(|text| !text.trim().is_empty())
            .unwrap_or_default()
    }
}

pub fn source_available(record: &DictationSession) -> bool {
    matches!(
        record.source,
        HistorySource::Voice
            | HistorySource::VoiceEdit
            | HistorySource::SelectionPolish
            | HistorySource::SelectionVoiceEdit
    ) && !original_transcript(record).is_empty()
}

pub fn is_raw_only_entry(record: &DictationSession) -> bool {
    let original = original_transcript(record);
    original.is_empty() || record.final_text.trim().is_empty() || record.final_text == original
}

impl DictationSession {
    pub fn has_stored_materials(&self) -> bool {
        self.references
            .iter()
            .any(|item| item.stored_file.is_some())
    }

    pub fn result_kind(&self) -> HistoryResult {
        let raw_pack = self.style_pack_id.as_deref() == Some("builtin.raw");
        if is_raw_only_entry(self)
            && (!original_transcript(self).is_empty()
                || raw_pack
                || self.final_text.trim().is_empty())
        {
            HistoryResult::Original
        } else if raw_pack
            || matches!(
                self.source,
                HistorySource::SelectionPolish
                    | HistorySource::SelectionVoiceEdit
                    | HistorySource::VoiceEdit
            )
        {
            HistoryResult::Edited
        } else {
            HistoryResult::Polished
        }
    }

    pub fn issues(&self) -> impl Iterator<Item = HistoryIssue> {
        use HistoryIssue::*;
        let sent = self.insert_status == HistoryInsertStatus::PasteSent;
        // Old records stored an unconfirmed write as Failed plus a reason.
        let issue = match self.error_code.as_deref() {
            Some("insertOutcomeUnknown" | "selectionPolishWriteUnconfirmed") => {
                Some(PasteUnconfirmed)
            }
            Some("llmNotConfigured") => Some(LlmNotConfigured),
            Some("polishFailed") => Some(PolishFailed {
                has_fallback: !self.final_text.trim().is_empty(),
            }),
            Some("transcribeFailed") => Some(TranscribeFailed),
            Some("recordingFailed") => Some(RecordingFailed),
            Some("emptyTranscript") => Some(EmptyTranscript),
            Some("insertTargetChanged") => Some(TargetChanged),
            Some("insertAccessRequired") => Some(AccessRequired),
            Some("insertClipboardProtected") => Some(ClipboardProtected),
            Some("insertFailed") => Some(InsertFailed),
            Some("cancelled") => Some(Cancelled),
            _ => None,
        };
        let pending = sent && matches!(issue, None | Some(PolishFailed { .. } | LlmNotConfigured));
        pending.then_some(PasteUnconfirmed).into_iter().chain(issue)
    }

    pub(crate) fn is_learning_candidate(&self) -> bool {
        self.source == HistorySource::Voice
            && self.error_code.is_none()
            && !self.translation_active
            && self.polish_source.as_deref() != Some("translation")
            && !self.final_text.trim().is_empty()
    }

    pub fn offers_learning(&self, prefs: &UserPreferences) -> bool {
        self.is_learning_candidate()
            && (prefs.expression_learning_enabled || prefs.vocabulary_learning_enabled)
    }

    pub fn prepare_repolish<'a>(
        &self,
        pack: &str,
        styles: &'a [StylePack],
    ) -> Option<(RepolishRequest, Option<&'a StylePack>)> {
        let original = original_transcript(self);
        if original.is_empty() {
            return None;
        }
        let style = if pack.is_empty() {
            None
        } else {
            Some(
                styles
                    .iter()
                    .find(|style| style.enabled && style.id == pack)?,
            )
        };
        Some((
            RepolishRequest {
                raw_text: original.to_owned(),
                style_pack_id: style.map(|style| style.id.clone()),
                front_app: self.app_name.clone(),
            },
            style,
        ))
    }
}

#[derive(Debug, thiserror::Error)]
pub enum RepolishError {
    #[error("history repolish timed out")]
    Timeout,
    #[error(transparent)]
    Provider(#[from] crate::BackendError),
}

pub fn preferred_style<'a>(
    original: Option<&str>,
    active: &str,
    styles: &'a [StylePack],
) -> Option<&'a StylePack> {
    let enabled = || styles.iter().filter(|style| style.enabled);
    enabled()
        .find(|style| Some(style.id.as_str()) == original)
        .or_else(|| enabled().find(|style| style.id == active))
        .or_else(|| enabled().next())
}

#[derive(Clone, Copy, PartialEq, Eq)]
pub enum RepolishAvailability {
    Unavailable,
    MissingTranscript,
    Available,
}

impl DictationSession {
    pub fn repolish_availability(&self, scope: HistoryScope) -> RepolishAvailability {
        if self.error_code.as_deref() == Some("qaSession") {
            RepolishAvailability::Unavailable
        } else if scope != HistoryScope::QuickNotes && original_transcript(self).is_empty() {
            RepolishAvailability::MissingTranscript
        } else {
            RepolishAvailability::Available
        }
    }

    pub fn confirmed_delivery(&self) -> Option<HistoryInsertStatus> {
        if self.source != HistorySource::Voice
            || self.final_text.trim().is_empty()
            || self.issues().next().is_some()
        {
            return None;
        }
        match self.insert_status {
            HistoryInsertStatus::Inserted | HistoryInsertStatus::CopiedFallback => {
                Some(self.insert_status)
            }
            _ => None,
        }
    }
}
