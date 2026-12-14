use crate::{required, Host};
use openless_core::history_retranscription::{
    find_recording_file, read_recording_data_url, remove_recording_files, validate_session_uuid,
};
use openless_core::{DictationSession, HistorySource};
use serde_json::{json, Value};

const MAX_HARMONY_RECORDING_BYTES: u64 = 64 * 1024 * 1024;

fn recording_entry_and_path(
    host: &Host,
    args: &Value,
) -> Result<(DictationSession, std::path::PathBuf), String> {
    let raw_id = required(args, "sessionId")?;
    let id = validate_session_uuid(raw_id).map_err(|_| "invalid session id".to_string())?;
    let entry = host
        .backend
        .list_history()
        .map_err(|e| e.to_string())?
        .into_iter()
        .find(|entry| entry.id == id.to_string())
        .ok_or("history entry not found")?;
    if host.backend.snapshot().dictation.session_id == Some(id) {
        return Err("recording is still active; stop it first".into());
    }
    if entry.has_audio_recording != Some(true) {
        return Err("history entry has no archived recording".into());
    }
    let path = find_recording_file(&host.backend.config().data_dir, &entry.id)
        .map_err(|e| e.to_string())?
        .ok_or_else(|| "recording not found".to_string())?;
    Ok((entry, path))
}

pub fn remove_audio(host: &Host, id: &str) -> Result<(), String> {
    let session = validate_session_uuid(id).map_err(|_| "invalid session id".to_string())?;
    if host.backend.snapshot().dictation.session_id == Some(session) {
        return Err("stop the active recording before deleting it".into());
    }
    remove_recording_files(&host.backend.config().data_dir, id).map_err(|e| e.to_string())
}

pub fn read(host: &Host, args: &Value) -> Result<Value, String> {
    let (_, path) = recording_entry_and_path(host, args)?;
    let url = read_recording_data_url(&path, Some(MAX_HARMONY_RECORDING_BYTES))
        .map_err(|e| e.to_string())?;
    Ok(json!(url))
}

pub fn retranscribe(host: &Host, args: &Value) -> Result<Value, String> {
    let (entry, path) = recording_entry_and_path(host, args)?;
    if entry.pipeline_mode.as_deref() == Some("multimodal")
        && entry.source != HistorySource::QuickNote
    {
        return Err("multimodal history does not support retranscription".into());
    }
    let metadata = std::fs::symlink_metadata(&path).map_err(|_| "recording not found")?;
    if metadata.len() <= 44 || metadata.len() > MAX_HARMONY_RECORDING_BYTES {
        return Err("recording is empty or too large".into());
    }
    let wav = std::fs::read(&path).map_err(|e| e.to_string())?;
    let pcm = openless_core::audio::decode_dictation_wav(&wav)
        .ok()
        .filter(|pcm| !pcm.is_empty())
        .ok_or("recording is corrupt or not 16 kHz mono PCM")?
        .to_vec();
    let started = std::time::Instant::now();
    let result = host
        .runtime
        .block_on(host.backend.services().auxiliary.retranscribe_pcm(pcm))
        .map_err(openless_core::RetranscriptionFailure::into_message)?;
    if result.text.trim().is_empty() {
        return Err("重新转录仍未识别到语音".into());
    }
    let updated = if entry.can_apply_retranscription() {
        Some(
            host.backend
                .apply_history_retranscription(
                    &entry.id,
                    result.text.clone(),
                    result.source_text.clone(),
                    result.channel,
                    &result.asr,
                    started.elapsed().as_millis() as u64,
                )
                .map_err(|e| e.to_string())?,
        )
    } else {
        None
    };
    Ok(json!({ "text": result.text, "updatedEntry": updated }))
}
