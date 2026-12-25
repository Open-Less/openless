//! Content Library commands: History, Activity, Vocabulary, Corrections,
//! Style Packs, Style Market, and Translation Targets.

use std::collections::BTreeSet;
use std::path::PathBuf;

use base64::Engine as _;
use openless_core::auxiliary::RepolishRequest;
use openless_core::domains::MarketplaceQuery;
use openless_core::errors::{BackendError, BackendErrorCode};
use openless_core::shared_types::LEARNED_VOCAB_NOTE;
use openless_core::style_packs::{StylePack, StylePackKind};
use openless_core::types::PolishMode;
use openless_core::OpenLessBackend;
use serde_json::{json, Value};
use uuid::Uuid;

use crate::voice::read_staged_pcm_bytes;

const MAX_VOCABULARY_PHRASE_CHARS: usize = 64;

fn recording_path_for(backend: &OpenLessBackend, entry: &openless_core::DictationSession) -> Option<PathBuf> {
    openless_core::recording_retention::locate_history_recording(backend.data_dir(), entry).ok()
}

fn delete_archived_history(backend: &OpenLessBackend, id: Option<&str>) -> Result<bool, BackendError> {
    use openless_core::recording_retention::{delete_history_with_recordings, HistoryDeleteError};
    match delete_history_with_recordings(backend, id) {
        Ok(()) => Ok(true),
        Err(HistoryDeleteError::EntryUnavailable) => Ok(false),
        Err(HistoryDeleteError::Storage(error)) => Err(error),
        Err(HistoryDeleteError::ActiveRecording) => Err(BackendError::new(
            BackendErrorCode::InvalidState,
            "stop the active recording before deleting it",
        )),
    }
}

fn date_prefix(iso: &str) -> &str {
    iso.get(0..10).unwrap_or(iso)
}

#[derive(Clone, Copy)]
enum HistoryDateBound<'a> {
    Timestamp(chrono::DateTime<chrono::Utc>),
    DayPrefix(&'a str),
}

fn parse_date_bound(raw: &str) -> HistoryDateBound<'_> {
    if let Ok(dt) = chrono::DateTime::parse_from_rfc3339(raw) {
        HistoryDateBound::Timestamp(dt.with_timezone(&chrono::Utc))
    } else {
        HistoryDateBound::DayPrefix(date_prefix(raw))
    }
}

fn parse_entry_timestamp(raw: &str) -> Option<chrono::DateTime<chrono::Utc>> {
    chrono::DateTime::parse_from_rfc3339(raw)
        .ok()
        .map(|dt| dt.with_timezone(&chrono::Utc))
}

fn validate_date_bounds(
    from: Option<HistoryDateBound<'_>>,
    to: Option<HistoryDateBound<'_>>,
    to_exclusive: Option<HistoryDateBound<'_>>,
) -> Result<(), BackendError> {
    if let (Some(from), Some(to_ex)) = (from, to_exclusive) {
        let inverted = match (from, to_ex) {
            (HistoryDateBound::Timestamp(f), HistoryDateBound::Timestamp(t)) => f >= t,
            (HistoryDateBound::DayPrefix(f), HistoryDateBound::DayPrefix(t)) => f >= t,
            _ => false,
        };
        if inverted {
            return Err(BackendError::new(
                BackendErrorCode::InvalidArgument,
                "fromDate must be earlier than toDateExclusive",
            ));
        }
    }
    if let (Some(from), Some(to)) = (from, to) {
        let inverted = match (from, to) {
            (HistoryDateBound::Timestamp(f), HistoryDateBound::Timestamp(t)) => f > t,
            (HistoryDateBound::DayPrefix(f), HistoryDateBound::DayPrefix(t)) => f > t,
            _ => false,
        };
        if inverted {
            return Err(BackendError::new(
                BackendErrorCode::InvalidArgument,
                "fromDate must not be later than toDate",
            ));
        }
    }
    Ok(())
}

pub fn list_history(backend: &OpenLessBackend, args: Value) -> Result<Value, BackendError> {
    let limit = args["limit"].as_u64().unwrap_or(100).min(500) as usize;
    let offset = args["offset"].as_u64().unwrap_or(0) as usize;
    let query = args["query"]
        .as_str()
        .map(str::trim)
        .filter(|s| !s.is_empty())
        .map(|s| s.to_lowercase());
    let from_date = args["fromDate"]
        .as_str()
        .map(str::trim)
        .filter(|s| !s.is_empty())
        .map(parse_date_bound);
    let to_date_exclusive = args["toDateExclusive"]
        .as_str()
        .map(str::trim)
        .filter(|s| !s.is_empty())
        .map(parse_date_bound);
    let to_date = args["toDate"]
        .as_str()
        .map(str::trim)
        .filter(|s| !s.is_empty())
        .map(parse_date_bound);

    validate_date_bounds(from_date, to_date, to_date_exclusive)?;

    let mut entries = backend.list_history()?;
    entries.retain(|entry| {
        if let Some(q) = &query {
            let matches = entry.final_text.to_lowercase().contains(q)
                || entry.raw_transcript.to_lowercase().contains(q)
                || entry
                    .style_pack_id
                    .as_deref()
                    .is_some_and(|s| s.to_lowercase().contains(q))
                || entry
                    .app_name
                    .as_deref()
                    .is_some_and(|s| s.to_lowercase().contains(q));
            if !matches {
                return false;
            }
        }
        let day = date_prefix(&entry.created_at);
        let entry_ts = parse_entry_timestamp(&entry.created_at);
        if let Some(from) = from_date {
            let passes = match from {
                HistoryDateBound::Timestamp(from_ts) => entry_ts.is_some_and(|ts| ts >= from_ts),
                HistoryDateBound::DayPrefix(from_day) => day >= from_day,
            };
            if !passes {
                return false;
            }
        }
        if let Some(to_ex) = to_date_exclusive {
            let passes = match to_ex {
                HistoryDateBound::Timestamp(to_ts) => entry_ts.is_some_and(|ts| ts < to_ts),
                HistoryDateBound::DayPrefix(to_day) => day < to_day,
            };
            if !passes {
                return false;
            }
        } else if let Some(to) = to_date {
            let passes = match to {
                HistoryDateBound::Timestamp(to_ts) => entry_ts.is_some_and(|ts| ts <= to_ts),
                HistoryDateBound::DayPrefix(to_day) => day <= to_day,
            };
            if !passes {
                return false;
            }
        }
        true
    });

    let total = entries.len();
    let items: Vec<_> = entries
        .into_iter()
        .skip(offset)
        .take(limit)
        .map(|mut entry| {
            let has_audio = recording_path_for(backend, &entry).is_some();
            entry.has_audio_recording = Some(has_audio);
            entry
        })
        .collect();

    Ok(json!({
        "items": items,
        "total": total,
        "limit": limit,
        "offset": offset,
    }))
}

pub fn get_history_detail(backend: &OpenLessBackend, args: Value) -> Result<Value, BackendError> {
    let id = args["id"]
        .as_str()
        .filter(|s| !s.trim().is_empty())
        .ok_or_else(|| BackendError::new(BackendErrorCode::InvalidArgument, "id is required"))?;
    let mut entry = backend
        .list_history()?
        .into_iter()
        .find(|item| item.id == id)
        .ok_or_else(|| {
            BackendError::new(BackendErrorCode::InvalidArgument, "history entry not found")
        })?;
    let audio_path = recording_path_for(backend, &entry);
    entry.has_audio_recording = Some(audio_path.is_some());
    Ok(json!({
        "entry": entry,
        "audioPath": audio_path.map(|p| p.to_string_lossy().into_owned()),
    }))
}

pub fn get_history_audio_path(
    backend: &OpenLessBackend,
    args: Value,
) -> Result<Value, BackendError> {
    let id = args["id"]
        .as_str()
        .filter(|s| !s.trim().is_empty())
        .ok_or_else(|| BackendError::new(BackendErrorCode::InvalidArgument, "id is required"))?;
    let path = backend.list_history()?.into_iter()
        .find(|item| item.id == id)
        .and_then(|entry| recording_path_for(backend, &entry));
    Ok(json!({
        "id": id,
        "available": path.is_some(),
        "path": path.map(|p| p.to_string_lossy().into_owned()),
    }))
}

pub async fn retranscribe_history(
    backend: &OpenLessBackend,
    args: Value,
) -> Result<Value, BackendError> {
    let id = args["id"]
        .as_str()
        .filter(|s| !s.trim().is_empty())
        .ok_or_else(|| BackendError::new(BackendErrorCode::InvalidArgument, "id is required"))?;
    let mut entry = backend
        .list_history()?
        .into_iter()
        .find(|item| item.id == id)
        .ok_or_else(|| {
            BackendError::new(BackendErrorCode::InvalidArgument, "history entry not found")
        })?;
    let audio_path = recording_path_for(backend, &entry).ok_or_else(|| {
        BackendError::new(
            BackendErrorCode::InvalidState,
            "audio recording is not available for this history entry",
        )
    })?;
    let pcm = read_staged_pcm_bytes(audio_path).await?;
    let retranscribed = backend
        .services()
        .auxiliary
        .retranscribe_pcm(pcm)
        .await
        .map_err(|failure| failure.into_error())?;

    let updated = if entry.can_apply_retranscription() {
        backend.apply_history_retranscription(
            id,
            retranscribed.text,
            retranscribed.source_text,
            retranscribed.channel,
            &retranscribed.asr,
            retranscribed.duration_ms,
        )?
    } else {
        entry.raw_transcript = retranscribed.text.clone();
        entry.final_text = retranscribed.text;
        entry.error_code = None;
        entry.asr_provider = Some(retranscribed.asr.provider);
        entry.asr_model = retranscribed.asr.model;
        entry.asr_ms = Some(retranscribed.duration_ms);
        backend.update_history_entry(entry.clone())?;
        entry
    };
    Ok(json!({ "entry": updated }))
}

pub async fn repolish_history(
    backend: &OpenLessBackend,
    args: Value,
) -> Result<Value, BackendError> {
    let id = args["id"]
        .as_str()
        .filter(|s| !s.trim().is_empty())
        .ok_or_else(|| BackendError::new(BackendErrorCode::InvalidArgument, "id is required"))?;
    let style_pack_id = args["stylePackId"]
        .as_str()
        .or_else(|| args["stylePackID"].as_str())
        .filter(|s| !s.trim().is_empty())
        .map(str::to_owned);
    let mut entry = backend
        .list_history()?
        .into_iter()
        .find(|item| item.id == id)
        .ok_or_else(|| {
            BackendError::new(BackendErrorCode::InvalidArgument, "history entry not found")
        })?;
    let source_text = if !entry.raw_transcript.trim().is_empty() {
        entry.raw_transcript.clone()
    } else {
        entry.final_text.clone()
    };
    if source_text.trim().is_empty() {
        return Err(BackendError::new(
            BackendErrorCode::InvalidState,
            "history entry has no transcript to repolish",
        ));
    }
    let polished = backend
        .services()
        .auxiliary
        .repolish(RepolishRequest {
            raw_text: source_text,
            style_pack_id: style_pack_id.clone(),
            front_app: entry.app_name.clone(),
        })
        .await?;
    entry.final_text = polished;
    entry.error_code = None;
    if let Some(pack_id) = style_pack_id {
        entry.style_pack_id = Some(pack_id);
    }
    backend.update_history_entry(entry.clone())?;
    Ok(json!({ "entry": entry }))
}

pub fn delete_history(backend: &OpenLessBackend, args: Value) -> Result<Value, BackendError> {
    let ids = extract_string_ids(&args)?;
    let mut deleted = 0usize;
    for id in ids {
        if delete_archived_history(backend, Some(&id))? {
            deleted += 1;
        }
    }
    Ok(json!({ "deleted": deleted }))
}

pub fn clear_history(backend: &OpenLessBackend) -> Result<Value, BackendError> {
    delete_archived_history(backend, None)?;
    Ok(json!({ "cleared": true }))
}

pub fn get_activity_stats(backend: &OpenLessBackend) -> Result<Value, BackendError> {
    let days = backend.list_activity()?;
    let total_count: u64 = days.iter().map(|d| u64::from(d.count)).sum();
    let total_chars: u64 = days.iter().map(|d| d.chars).sum();
    let total_duration_ms: u64 = days.iter().map(|d| d.duration_ms).sum();

    // Conservative typing speed baseline (~45 chars/min = 0.75 chars/sec) vs voice duration.
    let estimated_typing_secs = (total_chars as f64 / 0.75).round() as u64;
    let voice_secs = total_duration_ms / 1_000;
    let saved_seconds = estimated_typing_secs.saturating_sub(voice_secs);

    let history_count = backend.list_history().map(|h| h.len()).unwrap_or(0);
    let vocabulary_count = backend.list_vocabulary().map(|v| v.len()).unwrap_or(0);

    Ok(json!({
        "totalCount": total_count,
        "totalChars": total_chars,
        "totalDurationMs": total_duration_ms,
        "savedSeconds": saved_seconds,
        "historyCount": history_count,
        "vocabularyCount": vocabulary_count,
        "days": days,
    }))
}

pub fn list_vocabulary(backend: &OpenLessBackend, args: Value) -> Result<Value, BackendError> {
    let limit = args["limit"].as_u64().unwrap_or(500).min(2000) as usize;
    let offset = args["offset"].as_u64().unwrap_or(0) as usize;
    let query = args["query"]
        .as_str()
        .map(str::trim)
        .filter(|s| !s.is_empty())
        .map(|s| s.to_lowercase());
    let source = args["source"]
        .as_str()
        .map(str::trim)
        .filter(|s| !s.is_empty())
        .map(|s| s.to_lowercase());

    let mut entries = backend.list_vocabulary()?;
    entries.retain(|entry| {
        if let Some(q) = &query {
            if !entry.phrase.to_lowercase().contains(q) {
                return false;
            }
        }
        if let Some(src) = &source {
            let is_learned = entry.note.as_deref() == Some(LEARNED_VOCAB_NOTE);
            match src.as_str() {
                "learned" if !is_learned => return false,
                "manual" if is_learned => return false,
                _ => {}
            }
        }
        true
    });

    let total = entries.len();
    let items: Vec<_> = entries.into_iter().skip(offset).take(limit).collect();
    Ok(json!({
        "items": items,
        "total": total,
        "limit": limit,
        "offset": offset,
    }))
}

pub fn save_vocabulary(backend: &OpenLessBackend, args: Value) -> Result<Value, BackendError> {
    let phrase = args["phrase"]
        .as_str()
        .map(str::trim)
        .ok_or_else(|| {
            BackendError::new(BackendErrorCode::InvalidArgument, "phrase is required")
        })?;
    if phrase.is_empty()
        || phrase.chars().count() > MAX_VOCABULARY_PHRASE_CHARS
        || phrase.chars().any(char::is_control)
    {
        return Err(BackendError::new(
            BackendErrorCode::InvalidArgument,
            "phrase must be 1..=64 printable characters",
        ));
    }

    let id = args["id"]
        .as_str()
        .map(str::trim)
        .filter(|s| !s.is_empty());
    let normalized = phrase.to_lowercase();

    // Case-insensitive deduplication across existing dictionary entries.
    let existing = backend.list_vocabulary()?;
    if existing.iter().any(|entry| {
        entry.phrase.trim().to_lowercase() == normalized && Some(entry.id.as_str()) != id
    }) {
        let mut err = BackendError::new(
            BackendErrorCode::InvalidArgument,
            "duplicate_vocabulary: phrase already exists",
        );
        err.details = Some(json!({ "reason": "duplicate_vocabulary" }));
        return Err(err);
    }

    if let Some(existing_id) = id {
        backend.update_vocabulary_phrase(existing_id, phrase.to_owned())?;
        let entry = backend
            .list_vocabulary()?
            .into_iter()
            .find(|e| e.id == existing_id)
            .ok_or_else(|| {
                BackendError::new(
                    BackendErrorCode::InvalidArgument,
                    "vocabulary entry not found",
                )
            })?;
        return Ok(json!({ "entry": entry }));
    }

    let note = match args["source"].as_str().map(str::trim) {
        Some("learned") => Some(LEARNED_VOCAB_NOTE.to_owned()),
        _ => args["note"]
            .as_str()
            .map(str::trim)
            .filter(|s| !s.is_empty())
            .map(str::to_owned),
    };
    let entry = backend.add_vocabulary(phrase.to_owned(), note)?;
    Ok(json!({ "entry": entry }))
}

pub fn set_vocabulary_enabled(
    backend: &OpenLessBackend,
    args: Value,
) -> Result<Value, BackendError> {
    let id = args["id"]
        .as_str()
        .filter(|s| !s.trim().is_empty())
        .ok_or_else(|| BackendError::new(BackendErrorCode::InvalidArgument, "id is required"))?;
    let enabled = args["enabled"].as_bool().ok_or_else(|| {
        BackendError::new(BackendErrorCode::InvalidArgument, "enabled is required")
    })?;
    backend.set_vocabulary_enabled(id, enabled)?;
    Ok(json!({ "id": id, "enabled": enabled }))
}

pub fn delete_vocabulary(backend: &OpenLessBackend, args: Value) -> Result<Value, BackendError> {
    let ids = extract_string_ids(&args)?;
    let mut deleted = 0usize;
    for id in ids {
        backend.remove_vocabulary(&id)?;
        deleted += 1;
    }
    Ok(json!({ "deleted": deleted }))
}

pub fn clear_vocabulary(backend: &OpenLessBackend) -> Result<Value, BackendError> {
    let entries = backend.list_vocabulary()?;
    for entry in entries {
        backend.remove_vocabulary(&entry.id)?;
    }
    Ok(json!({ "cleared": true }))
}

pub fn export_keyboard_vocabulary_snapshot(
    backend: &OpenLessBackend,
) -> Result<Value, BackendError> {
    let mut seen = BTreeSet::new();
    let mut phrases = Vec::new();
    for phrase in backend.enabled_vocabulary_phrases() {
        let trimmed = phrase.trim();
        if trimmed.is_empty() {
            continue;
        }
        if seen.insert(trimmed.to_lowercase()) {
            phrases.push(trimmed.to_owned());
        }
    }
    Ok(json!({
        "phrases": phrases,
        "count": phrases.len(),
        "updatedAt": chrono::Utc::now().to_rfc3339(),
    }))
}

pub fn list_vocabulary_groups(backend: &OpenLessBackend) -> Result<Value, BackendError> {
    let (active_group_id, groups) = backend.vocabulary_groups()?;
    let builtin_presets = openless_core::builtin_vocab_presets();
    Ok(json!({
        "activeGroupId": active_group_id,
        "groups": groups,
        "builtinPresets": builtin_presets,
    }))
}

pub fn set_active_vocabulary_group(
    backend: &OpenLessBackend,
    args: Value,
) -> Result<Value, BackendError> {
    let id = args["id"]
        .as_str()
        .or_else(|| args["groupId"].as_str())
        .map(str::trim)
        .filter(|s| !s.is_empty());
    backend.set_active_vocabulary_group(id)?;
    list_vocabulary_groups(backend)
}

pub fn save_vocabulary_group(
    backend: &OpenLessBackend,
    args: Value,
) -> Result<Value, BackendError> {
    let name = args["name"]
        .as_str()
        .map(str::trim)
        .filter(|s| !s.is_empty())
        .ok_or_else(|| BackendError::new(BackendErrorCode::InvalidArgument, "name is required"))?
        .to_owned();
    let phrases: Vec<String> = args["phrases"]
        .as_array()
        .map(|items| {
            items
                .iter()
                .filter_map(|v| v.as_str().map(str::trim).filter(|s| !s.is_empty()).map(str::to_owned))
                .collect()
        })
        .unwrap_or_default();
    let existing_id = args["id"]
        .as_str()
        .map(str::trim)
        .filter(|s| !s.is_empty());

    let (_, current_groups) = backend.vocabulary_groups()?;
    let (expected, id) = if let Some(target_id) = existing_id {
        let found = current_groups
            .into_iter()
            .find(|g| g.id == target_id)
            .ok_or_else(|| {
                BackendError::new(
                    BackendErrorCode::InvalidArgument,
                    "vocabulary group no longer exists",
                )
            })?;
        (Some(found), target_id.to_owned())
    } else {
        (None, format!("user-{}", uuid::Uuid::new_v4().simple()))
    };

    let draft = openless_core::types::VocabPreset { id, name, phrases };
    let saved = backend.write_vocabulary_group(expected, draft)?;
    if args["activate"].as_bool() == Some(true) {
        backend.set_active_vocabulary_group(Some(&saved.id))?;
    }
    Ok(json!({ "group": saved }))
}

pub fn delete_vocabulary_group(
    backend: &OpenLessBackend,
    args: Value,
) -> Result<Value, BackendError> {
    let id = args["id"]
        .as_str()
        .or_else(|| args["groupId"].as_str())
        .map(str::trim)
        .filter(|s| !s.is_empty())
        .ok_or_else(|| BackendError::new(BackendErrorCode::InvalidArgument, "id is required"))?;
    let (active_id, _) = backend.vocabulary_groups()?;
    if active_id.as_deref() == Some(id) {
        backend.set_active_vocabulary_group(None)?;
    }
    let mut store = backend.list_vocabulary_presets()?;
    let before = store.custom.len();
    store.custom.retain(|g| g.id != id);
    if store.custom.len() != before {
        backend.save_vocabulary_presets(&store)?;
    }
    Ok(json!({ "deleted": true }))
}

pub fn append_vocabulary_group_phrases(
    backend: &OpenLessBackend,
    args: Value,
) -> Result<Value, BackendError> {
    let group_id = args["groupId"]
        .as_str()
        .or_else(|| args["id"].as_str())
        .map(str::trim)
        .filter(|s| !s.is_empty());
    let mut phrases: Vec<String> = args["phrases"]
        .as_array()
        .map(|items| {
            items
                .iter()
                .filter_map(|v| v.as_str().map(str::trim).filter(|s| !s.is_empty()).map(str::to_owned))
                .collect()
        })
        .unwrap_or_default();
    if let Some(single) = args["phrase"]
        .as_str()
        .map(str::trim)
        .filter(|s| !s.is_empty())
    {
        phrases.push(single.to_owned());
    }
    let added = backend.append_vocabulary_phrases(group_id, phrases)?;
    Ok(json!({ "added": added }))
}

pub fn remove_vocabulary_group_phrase(
    backend: &OpenLessBackend,
    args: Value,
) -> Result<Value, BackendError> {
    let group_id = args["groupId"]
        .as_str()
        .or_else(|| args["id"].as_str())
        .map(str::trim)
        .filter(|s| !s.is_empty())
        .ok_or_else(|| BackendError::new(BackendErrorCode::InvalidArgument, "groupId is required"))?;
    let phrase = args["phrase"]
        .as_str()
        .map(str::trim)
        .filter(|s| !s.is_empty())
        .ok_or_else(|| BackendError::new(BackendErrorCode::InvalidArgument, "phrase is required"))?;
    let (_, current_groups) = backend.vocabulary_groups()?;
    let expected = current_groups
        .into_iter()
        .find(|g| g.id == group_id)
        .ok_or_else(|| {
            BackendError::new(
                BackendErrorCode::InvalidArgument,
                "vocabulary group no longer exists",
            )
        })?;
    let target = phrase.to_lowercase();
    let mut draft = expected.clone();
    draft.phrases.retain(|p| p.trim().to_lowercase() != target);
    let saved = backend.write_vocabulary_group(Some(expected), draft)?;
    Ok(json!({ "group": saved }))
}

pub fn list_corrections(backend: &OpenLessBackend) -> Result<Value, BackendError> {
    let rules = backend.list_correction_rules()?;
    Ok(json!({ "items": rules }))
}

pub fn save_correction(backend: &OpenLessBackend, args: Value) -> Result<Value, BackendError> {
    let pattern = args["pattern"]
        .as_str()
        .or_else(|| args["from"].as_str())
        .map(str::trim)
        .filter(|s| !s.is_empty())
        .ok_or_else(|| {
            BackendError::new(BackendErrorCode::InvalidArgument, "pattern is required")
        })?;
    // An explicit empty replacement removes the match. The field itself
    // remains mandatory so an incomplete edit cannot turn into a deletion.
    let replacement = args["replacement"]
        .as_str()
        .or_else(|| args["to"].as_str())
        .map(str::trim)
        .ok_or_else(|| {
            BackendError::new(BackendErrorCode::InvalidArgument, "replacement is required")
        })?;

    let id = args["id"]
        .as_str()
        .map(str::trim)
        .filter(|id| !id.is_empty());
    let is_regex = match args.get("isRegex") {
        None | Some(Value::Null) => None,
        Some(Value::Bool(value)) => Some(*value),
        Some(_) => {
            return Err(BackendError::new(
                BackendErrorCode::InvalidArgument,
                "isRegex must be a boolean",
            ));
        }
    };
    let rule = backend.save_correction_rule_with_mode(
        id,
        pattern.into(),
        replacement.into(),
        args["enabled"].as_bool(),
        is_regex,
    )?;
    Ok(json!({ "rule": rule }))
}

pub fn delete_correction(backend: &OpenLessBackend, args: Value) -> Result<Value, BackendError> {
    let ids = extract_string_ids(&args)?;
    let mut deleted = 0usize;
    for id in ids {
        backend.remove_correction_rule(&id)?;
        deleted += 1;
    }
    Ok(json!({ "deleted": deleted }))
}

pub fn list_style_packs(backend: &OpenLessBackend) -> Result<Value, BackendError> {
    let prefs = backend.get_preferences();
    let packs = backend.list_style_packs(&prefs.active_style_pack_id)?;
    Ok(json!({
        "activeStylePackId": prefs.active_style_pack_id,
        "items": packs,
    }))
}

pub fn set_active_style_pack(backend: &OpenLessBackend, args: Value) -> Result<Value, BackendError> {
    let id = args["id"]
        .as_str()
        .filter(|s| !s.trim().is_empty())
        .ok_or_else(|| BackendError::new(BackendErrorCode::InvalidArgument, "id is required"))?;
    let active = backend.activate_style_pack(id)?;
    let prefs = backend.get_preferences();
    let packs = backend.list_style_packs(&prefs.active_style_pack_id)?;
    Ok(json!({
        "stylePack": active,
        "activeStylePackId": prefs.active_style_pack_id,
        "items": packs,
    }))
}

pub fn save_style_pack(backend: &OpenLessBackend, args: Value) -> Result<Value, BackendError> {
    let existing_id = args["id"]
        .as_str()
        .map(str::trim)
        .filter(|s| !s.is_empty());

    if let Some(id) = existing_id {
        if let Ok(mut current) = backend.get_style_pack(id) {
            if let Some(name) = args["name"].as_str().map(str::trim).filter(|s| !s.is_empty()) {
                current.name = name.to_owned();
            }
            if let Some(desc) = args["description"].as_str() {
                current.description = desc.trim().to_owned();
            }
            if let Some(prompt) = args["prompt"].as_str() {
                current.prompt = prompt.to_owned();
            }
            if let Some(sel_prompt) = args["selectionPrompt"].as_str() {
                current.selection_prompt = sel_prompt.to_owned();
            }
            if let Some(ve_prompt) = args["voiceEditPrompt"].as_str() {
                current.voice_edit_prompt = ve_prompt.to_owned();
            }
            if let Some(rec) = args.get("recommendedModel") {
                current.recommended_model = rec
                    .as_str()
                    .map(str::trim)
                    .filter(|s| !s.is_empty())
                    .map(str::to_owned);
            }
            if let Some(enabled) = args["enabled"].as_bool() {
                current.enabled = enabled;
            }
            if let Some(mode) = args["baseMode"]
                .as_str()
                .and_then(|s| serde_json::from_value::<PolishMode>(json!(s)).ok())
            {
                current.base_mode = mode;
            }
            let updated = backend.update_style_pack(current)?;
            if args["activate"].as_bool() == Some(true) {
                let _ = backend.activate_style_pack(&updated.id)?;
            }
            let prefs = backend.get_preferences();
            let packs = backend.list_style_packs(&prefs.active_style_pack_id)?;
            return Ok(json!({
                "stylePack": updated,
                "activeStylePackId": prefs.active_style_pack_id,
                "items": packs,
            }));
        }
    }

    let name = args["name"]
        .as_str()
        .map(str::trim)
        .filter(|s| !s.is_empty())
        .ok_or_else(|| BackendError::new(BackendErrorCode::InvalidArgument, "name is required"))?;
    let prompt = args["prompt"].as_str().unwrap_or_default().to_owned();
    let description = args["description"]
        .as_str()
        .unwrap_or_default()
        .trim()
        .to_owned();
    let base_mode = args["baseMode"]
        .as_str()
        .and_then(|s| serde_json::from_value::<PolishMode>(json!(s)).ok())
        .unwrap_or(PolishMode::Light);
    let pack = StylePack {
        id: existing_id
            .map(str::to_owned)
            .unwrap_or_else(|| format!("custom.{}", Uuid::new_v4())),
        name: name.to_owned(),
        description,
        author: args["author"].as_str().map(str::to_owned),
        version: args["version"]
            .as_str()
            .filter(|s| !s.trim().is_empty())
            .unwrap_or("1.0.0")
            .to_owned(),
        kind: StylePackKind::Imported,
        base_mode,
        selection_prompt: args["selectionPrompt"]
            .as_str()
            .unwrap_or_default()
            .to_owned(),
        voice_edit_prompt: args["voiceEditPrompt"]
            .as_str()
            .unwrap_or_default()
            .to_owned(),
        prompt,
        examples: Vec::new(),
        tags: args["tags"]
            .as_array()
            .map(|arr| {
                arr.iter()
                    .filter_map(Value::as_str)
                    .map(str::to_owned)
                    .collect()
            })
            .unwrap_or_default(),
        icon_path: None,
        created_at: Some(chrono::Utc::now().to_rfc3339()),
        updated_at: Some(chrono::Utc::now().to_rfc3339()),
        enabled: args["enabled"].as_bool().unwrap_or(true),
        active: false,
        recommended_model: args["recommendedModel"]
            .as_str()
            .map(str::trim)
            .filter(|s| !s.is_empty())
            .map(str::to_owned),
        compatible_app_version: None,
        origin_pack_id: None,
        origin_author_login: None,
    };
    let created = backend.create_style_pack(pack)?;
    if args["activate"].as_bool() == Some(true) {
        let _ = backend.activate_style_pack(&created.id)?;
    }
    let prefs = backend.get_preferences();
    let packs = backend.list_style_packs(&prefs.active_style_pack_id)?;
    Ok(json!({
        "stylePack": created,
        "activeStylePackId": prefs.active_style_pack_id,
        "items": packs,
    }))
}

pub fn delete_style_packs(backend: &OpenLessBackend, args: Value) -> Result<Value, BackendError> {
    let ids = extract_string_ids(&args)?;
    let mut deleted = 0usize;
    for id in ids {
        backend.remove_style_pack(&id)?;
        deleted += 1;
    }
    Ok(json!({ "deleted": deleted }))
}

pub fn import_style_archive(backend: &OpenLessBackend, args: Value) -> Result<Value, BackendError> {
    let encoded = args["base64"]
        .as_str()
        .map(str::trim)
        .filter(|s| !s.is_empty())
        .ok_or_else(|| {
            BackendError::new(BackendErrorCode::InvalidArgument, "base64 is required")
        })?;
    let bytes = base64::engine::general_purpose::STANDARD
        .decode(encoded)
        .map_err(|_| {
            BackendError::new(
                BackendErrorCode::InvalidArgument,
                "invalid base64 style pack archive",
            )
        })?;
    let pack = backend.import_style_pack_bytes(&bytes)?;
    Ok(json!({ "stylePack": pack }))
}

pub fn export_style_archive(backend: &OpenLessBackend, args: Value) -> Result<Value, BackendError> {
    let id = args["id"]
        .as_str()
        .filter(|s| !s.trim().is_empty())
        .ok_or_else(|| BackendError::new(BackendErrorCode::InvalidArgument, "id is required"))?;
    let bytes = backend.export_style_pack_bytes(id)?;
    let encoded = base64::engine::general_purpose::STANDARD.encode(bytes);
    Ok(json!({ "id": id, "base64": encoded }))
}

pub async fn list_market_styles(
    backend: &OpenLessBackend,
    args: Value,
) -> Result<Value, BackendError> {
    let query = MarketplaceQuery {
        query: args["query"]
            .as_str()
            .or_else(|| args["category"].as_str())
            .map(str::trim)
            .filter(|s| !s.is_empty())
            .map(str::to_owned),
        sort: args["sort"]
            .as_str()
            .map(str::trim)
            .filter(|s| !s.is_empty())
            .map(str::to_owned),
        limit: args["limit"].as_u64().and_then(|n| u32::try_from(n).ok()),
    };
    let marketplace = &backend.services().marketplace;
    let (items_res, likes_res) = tokio::join!(marketplace.list(query), marketplace.my_likes());
    let items = items_res?;
    let liked_ids: BTreeSet<String> = likes_res.unwrap_or_default().into_iter().collect();
    let enriched: Vec<Value> = items
        .into_iter()
        .filter_map(|item| {
            let liked = liked_ids.contains(&item.id);
            let mut obj = serde_json::to_value(item).ok()?;
            if let Some(map) = obj.as_object_mut() {
                map.insert("liked".into(), json!(liked));
            }
            Some(obj)
        })
        .collect();
    Ok(json!({ "items": enriched }))
}

pub async fn list_market_likes(backend: &OpenLessBackend) -> Result<Value, BackendError> {
    let ids = backend
        .services()
        .marketplace
        .my_likes()
        .await
        .unwrap_or_default();
    Ok(json!({ "ids": ids }))
}

pub async fn get_market_style_detail(
    backend: &OpenLessBackend,
    args: Value,
) -> Result<Value, BackendError> {
    let id = args["id"]
        .as_str()
        .filter(|s| !s.trim().is_empty())
        .ok_or_else(|| BackendError::new(BackendErrorCode::InvalidArgument, "id is required"))?;
    let marketplace = &backend.services().marketplace;
    let (detail_res, likes_res) =
        tokio::join!(marketplace.detail(id.into()), marketplace.my_likes());
    let detail = detail_res?;
    let liked = likes_res
        .unwrap_or_default()
        .iter()
        .any(|liked_id| liked_id == &detail.summary.id);
    let mut detail_json = serde_json::to_value(detail).unwrap_or_else(|_| json!({}));
    if let Some(map) = detail_json.as_object_mut() {
        map.insert("liked".into(), json!(liked));
    }
    Ok(json!({ "detail": detail_json }))
}

pub async fn install_market_style(
    backend: &OpenLessBackend,
    args: Value,
) -> Result<Value, BackendError> {
    let id = args["id"]
        .as_str()
        .filter(|s| !s.trim().is_empty())
        .ok_or_else(|| BackendError::new(BackendErrorCode::InvalidArgument, "id is required"))?;
    let pack = backend.services().marketplace.install(id.into()).await?;
    Ok(json!({ "stylePack": pack }))
}

pub async fn toggle_market_like(
    backend: &OpenLessBackend,
    args: Value,
) -> Result<Value, BackendError> {
    let id = args["id"]
        .as_str()
        .filter(|s| !s.trim().is_empty())
        .ok_or_else(|| BackendError::new(BackendErrorCode::InvalidArgument, "id is required"))?;
    let result = backend
        .services()
        .marketplace
        .toggle_like(id.into())
        .await?;
    Ok(serde_json::to_value(result).unwrap_or_else(|_| json!({})))
}

pub fn list_translation_targets(backend: &OpenLessBackend) -> Result<Value, BackendError> {
    let (languages, default_language) = backend.list_translation_targets();
    let catalog: Vec<Value> = openless_core::language_catalog::catalog_entries()
        .into_iter()
        .map(|(code, native_name)| {
            json!({
                "code": code,
                "nativeName": native_name,
            })
        })
        .collect();
    Ok(json!({
        "languages": languages,
        "defaultLanguage": default_language,
        "catalog": catalog,
    }))
}

pub fn set_translation_default(
    backend: &OpenLessBackend,
    args: Value,
) -> Result<Value, BackendError> {
    let language = args["language"]
        .as_str()
        .map(str::trim)
        .filter(|s| !s.is_empty())
        .map(str::to_owned);
    backend.select_translation_target(language)?;
    list_translation_targets(backend)
}

pub fn add_translation_target(
    backend: &OpenLessBackend,
    args: Value,
) -> Result<Value, BackendError> {
    let language = args["language"]
        .as_str()
        .ok_or_else(|| {
            BackendError::new(BackendErrorCode::InvalidArgument, "language is required")
        })?;
    backend.add_translation_target(language.into())?;
    list_translation_targets(backend)
}

pub fn delete_translation_target(
    backend: &OpenLessBackend,
    args: Value,
) -> Result<Value, BackendError> {
    let language = args["language"]
        .as_str()
        .ok_or_else(|| {
            BackendError::new(BackendErrorCode::InvalidArgument, "language is required")
        })?;
    backend.delete_translation_target(language.into())?;
    list_translation_targets(backend)
}

pub fn reorder_translation_targets(
    backend: &OpenLessBackend,
    args: Value,
) -> Result<Value, BackendError> {
    let languages: Vec<String> = args["languages"]
        .as_array()
        .ok_or_else(|| {
            BackendError::new(BackendErrorCode::InvalidArgument, "languages array is required")
        })?
        .iter()
        .filter_map(Value::as_str)
        .map(str::to_owned)
        .collect();
    backend.reorder_translation_targets(languages)?;
    list_translation_targets(backend)
}

fn extract_string_ids(args: &Value) -> Result<Vec<String>, BackendError> {
    if let Some(arr) = args["ids"].as_array() {
        let ids: Vec<String> = arr
            .iter()
            .filter_map(Value::as_str)
            .map(str::trim)
            .filter(|s| !s.is_empty())
            .map(str::to_owned)
            .collect();
        if !ids.is_empty() {
            return Ok(ids);
        }
    }
    if let Some(single) = args["id"]
        .as_str()
        .map(str::trim)
        .filter(|s| !s.is_empty())
    {
        return Ok(vec![single.to_owned()]);
    }
    Err(BackendError::new(
        BackendErrorCode::InvalidArgument,
        "id or ids is required",
    ))
}

#[cfg(test)]
mod tests {
    use super::*;
    use openless_core::{BackendConfig, BackendDependencies};
    use std::path::Path;

    fn test_backend(dir: &Path) -> OpenLessBackend {
        crate::host_filesystem::install();
        let data_dir = dir.join("data");
        let cache_dir = dir.join("cache");
        std::fs::create_dir_all(&data_dir).unwrap();
        std::fs::create_dir_all(&cache_dir).unwrap();
        let profile = crate::host_profiles::HostProfiles::ios();
        OpenLessBackend::new(
            BackendConfig {
                data_dir,
                cache_dir,
                ..BackendConfig::for_profile(profile)
            },
            BackendDependencies::unsupported(),
        )
        .expect("create test backend")
    }

    #[test]
    fn correction_commands_round_trip_and_preserve_is_regex() {
        let dir = std::env::temp_dir().join(format!("openless-ios-lib-corr-{}", Uuid::new_v4()));
        std::fs::create_dir_all(&dir).unwrap();
        let backend = test_backend(&dir);

        // Create legacy literal rule without `isRegex` -> omitted in serialized JSON.
        let literal = save_correction(
            &backend,
            json!({ "pattern": "open less", "replacement": "OpenLess" }),
        )
        .unwrap()["rule"]
            .clone();
        assert!(literal.get("isRegex").is_none());

        let deletion =
            save_correction(&backend, json!({ "pattern": "filler", "replacement": "" })).unwrap();
        assert_eq!(deletion["rule"]["replacement"], "");
        assert!(save_correction(&backend, json!({ "pattern": "filler" })).is_err());

        // Create regex rule with explicit `isRegex: true`.
        let regex_rule = save_correction(
            &backend,
            json!({ "pattern": r"(\d+)\s*粒", "replacement": "$1例", "isRegex": true }),
        )
        .unwrap()["rule"]
            .clone();
        let regex_id = regex_rule["id"].as_str().unwrap().to_owned();
        assert_eq!(regex_rule["isRegex"], json!(true));

        // Edit without `isRegex` preserves `isRegex: true` and still validates regex capture refs.
        let invalid_edit = save_correction(
            &backend,
            json!({ "id": regex_id, "pattern": r"(\d+)\s*粒", "replacement": "$2例" }),
        )
        .unwrap_err();
        assert_eq!(invalid_edit.code, BackendErrorCode::InvalidArgument);
        assert_eq!(
            invalid_edit.details.as_ref().unwrap()["reason"],
            json!("capture_index_out_of_range")
        );

        let edited = save_correction(
            &backend,
            json!({ "id": regex_id, "pattern": r"(\d+)\s*粒", "replacement": "${1}例" }),
        )
        .unwrap()["rule"]
            .clone();
        assert_eq!(edited["isRegex"], json!(true));

        // Non-boolean `isRegex` fails explicitly instead of coercing to literal mode.
        let bad_flag = save_correction(
            &backend,
            json!({ "id": regex_id, "pattern": r"(\d+)\s*粒", "replacement": "$1例", "isRegex": "yes" }),
        )
        .unwrap_err();
        assert_eq!(bad_flag.code, BackendErrorCode::InvalidArgument);
        assert_eq!(bad_flag.message, "isRegex must be a boolean");

        let listed = list_corrections(&backend).unwrap()["items"]
            .as_array()
            .unwrap()
            .clone();
        let listed_regex = listed.iter().find(|r| r["id"] == regex_id).unwrap();
        assert_eq!(listed_regex["isRegex"], json!(true));

        // Explicit `isRegex: false` switches back to literal mode and omits `isRegex`.
        let switched = save_correction(
            &backend,
            json!({ "id": regex_id, "pattern": "{num}粒", "replacement": "{num}例", "isRegex": false }),
        )
        .unwrap()["rule"]
            .clone();
        assert!(switched.get("isRegex").is_none());

        let _ = std::fs::remove_dir_all(&dir);
    }
}
