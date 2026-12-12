use crate::{required, Host};
use openless_core::{DictationSession, HistorySource, SessionId};
use serde_json::{json, Value};
use std::io::Read;
use std::path::PathBuf;

fn recording_path(host: &Host, args: &Value) -> Result<(DictationSession, PathBuf), String> {
    let id: SessionId = serde_json::from_value(json!(required(args, "sessionId")?))
        .map_err(|_| "invalid session id")?;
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
    let path = host
        .backend
        .config()
        .data_dir
        .join("recordings")
        .join(format!("{id}.wav"));
    Ok((entry, path))
}

fn validate_wav(wav: &[u8], size: usize) -> Result<(), String> {
    if wav.len() < 44
        || !(45..=64 * 1024 * 1024).contains(&size)
        || &wav[..4] != b"RIFF"
        || &wav[8..12] != b"WAVE"
        || &wav[12..16] != b"fmt "
        || wav[16..20] != 16u32.to_le_bytes()
        || wav[20..22] != 1u16.to_le_bytes()
        || wav[22..24] != 1u16.to_le_bytes()
        || wav[24..28] != 16000u32.to_le_bytes()
        || wav[28..32] != 32000u32.to_le_bytes()
        || wav[32..34] != 2u16.to_le_bytes()
        || wav[34..36] != 16u16.to_le_bytes()
        || &wav[36..40] != b"data"
        || !(size - 44).is_multiple_of(2)
        || u32::from_le_bytes(wav[4..8].try_into().unwrap()) as usize != size - 8
        || u32::from_le_bytes(wav[40..44].try_into().unwrap()) as usize != size - 44
    {
        return Err("recording is corrupt or not 16 kHz mono PCM".into());
    }
    Ok(())
}

pub fn remove_audio(host: &Host, id: &str) -> Result<(), String> {
    let Ok(session) = serde_json::from_value::<SessionId>(json!(id)) else {
        return Ok(());
    };
    if host.backend.snapshot().dictation.session_id == Some(session) {
        return Err("stop the active recording before deleting it".into());
    }
    let path = host
        .backend
        .config()
        .data_dir
        .join("recordings")
        .join(format!("{session}.wav"));
    match std::fs::remove_file(path) {
        Ok(()) => Ok(()),
        Err(e) if e.kind() == std::io::ErrorKind::NotFound => Ok(()),
        Err(e) => Err(e.to_string()),
    }
}

/// Older Harmony builds copied recordings to the parent of the host cache.
/// Only remove names those builds could have produced, including orphaned IDs.
pub fn purge_legacy_playback(host: &Host) -> Result<(), String> {
    let cache = &host.backend.config().cache_dir;
    let Some(parent) = cache.parent().filter(|_| cache.ends_with("openless")) else {
        return Ok(());
    };
    let entries = match std::fs::read_dir(parent) {
        Ok(entries) => entries,
        Err(e) if e.kind() == std::io::ErrorKind::NotFound => return Ok(()),
        Err(e) => return Err(e.to_string()),
    };
    let mut failed = false;
    for entry in entries {
        let Ok(entry) = entry else {
            failed = true;
            continue;
        };
        let name = entry.file_name();
        let id = name
            .to_str()
            .and_then(|s| s.strip_prefix("rec-"))
            .and_then(|s| s.strip_suffix(".wav"));
        if id.is_some_and(|s| serde_json::from_value::<SessionId>(json!(s)).is_ok()) {
            match std::fs::remove_file(entry.path()) {
                Ok(()) => (),
                Err(e) if e.kind() == std::io::ErrorKind::NotFound => (),
                Err(_) => failed = true,
            }
        }
    }
    if failed {
        Err("无法清理旧版播放缓存".into())
    } else {
        Ok(())
    }
}

pub fn read(host: &Host, args: &Value) -> Result<Value, String> {
    let (_, path) = recording_path(host, args)?;
    let mut file = std::fs::File::open(&path).map_err(|_| "recording not found")?;
    let size = file.metadata().map_err(|e| e.to_string())?.len() as usize;
    let mut header = [0; 44];
    file.read_exact(&mut header)
        .map_err(|_| "invalid recording header")?;
    validate_wav(&header, size)?;
    Ok(json!({"path": path, "size": size}))
}

pub fn retranscribe(host: &Host, args: &Value) -> Result<Value, String> {
    let (entry, path) = recording_path(host, args)?;
    let file = std::fs::File::open(path).map_err(|_| "recording not found")?;
    let mut wav = Vec::new();
    file.take(64 * 1024 * 1024 + 1)
        .read_to_end(&mut wav)
        .map_err(|e| e.to_string())?;
    validate_wav(&wav, wav.len())?;
    if entry.pipeline_mode.as_deref() == Some("multimodal")
        && entry.source != HistorySource::QuickNote
    {
        return Err("multimodal history does not support retranscription".into());
    }
    let started = std::time::Instant::now();
    let result = host
        .runtime
        .block_on(
            host.backend
                .services()
                .auxiliary
                .retranscribe_pcm(wav[44..].to_vec()),
        )
        .map_err(openless_core::RetranscriptionFailure::into_message)?;
    if result.text.trim().is_empty() {
        return Err("重新转录仍未识别到语音".into());
    }
    let updated = if matches!(
        entry.error_code.as_deref(),
        Some("transcribeFailed" | "emptyTranscript" | "recording")
    ) || entry.source == HistorySource::QuickNote
    {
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
    Ok(json!({"text":result.text,"updatedEntry":updated}))
}
