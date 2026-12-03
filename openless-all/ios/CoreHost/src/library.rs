//! Product operations reuse Core repositories and auxiliary use-cases. No secrets
//! or audio bytes enter the keyboard mailbox. Lists contain bounded previews;
//! original text is fetched only for an explicitly opened record.
use super::*;
use openless_core::auxiliary::RepolishRequest;
use openless_core::types::DictationSession;
use std::fs::{self, File};
use std::io::Read;
use std::os::unix::fs::{DirBuilderExt, MetadataExt};
use std::path::Path;

const AUDIO_STAGING_DIRECTORY: &str = "voice-audio";
const MIN_STAGED_PCM_BYTES: u64 = 3_200;
const MAX_STAGED_PCM_BYTES: u64 = 30 * 60 * 32_000;

pub(super) fn prepare_audio_staging(data_dir: &Path) -> Result<(), BackendError> {
    let directory = data_dir.join(AUDIO_STAGING_DIRECTORY);
    match fs::DirBuilder::new().mode(0o700).create(&directory) {
        Ok(()) => (),
        Err(err) if err.kind() == std::io::ErrorKind::AlreadyExists => (),
        Err(_) => return Err(recordings::storage_error()),
    }
    if !fs::symlink_metadata(directory).is_ok_and(|metadata| metadata.is_dir()) {
        return Err(recordings::storage_error());
    }
    Ok(())
}

fn invalid_audio(message: &str) -> BackendError {
    error(BackendErrorCode::InvalidArgument, message)
}

fn take_staged_pcm(directory: &Path, name: &str) -> Result<(File, u64), BackendError> {
    let valid_name = name.strip_suffix(".pcm").is_some_and(|stem| {
        Uuid::parse_str(stem).is_ok_and(|id| id.to_string() == stem)
    });
    if !valid_name {
        return Err(invalid_audio("use a canonical UUID PCM staging filename"));
    }
    let path = directory.join(name);
    let before = fs::symlink_metadata(&path).map_err(|_| invalid_audio("staged audio is unavailable"))?;
    if !before.is_file() || before.nlink() != 1
        || !(MIN_STAGED_PCM_BYTES..=MAX_STAGED_PCM_BYTES).contains(&before.len())
        || before.len() % 2 != 0
    {
        return Err(invalid_audio("expected bounded 16 kHz mono 16-bit PCM in a regular file"));
    }
    let file = File::open(&path).map_err(|_| invalid_audio("staged audio is unavailable"))?;
    let opened = file.metadata().map_err(|_| invalid_audio("staged audio is unavailable"))?;
    if opened.dev() != before.dev() || opened.ino() != before.ino()
        || opened.nlink() != 1 || opened.len() != before.len()
    {
        return Err(invalid_audio("staged audio changed while opening"));
    }
    // The private file is single-use. Unlinking it before any provider request
    // prevents repeat control calls from creating duplicate history entries.
    fs::remove_file(path).map_err(|_| invalid_audio("staged audio could not be consumed"))?;
    Ok((file, opened.len()))
}

pub(super) fn history_summary(entry: &DictationSession) -> Value {
    json!({
        "id":entry.id, "createdAt":entry.created_at,
        "finalText":entry.final_text.chars().take(160).collect::<String>(),
        "rawTranscript":entry.raw_transcript.chars().take(160).collect::<String>(),
        "errorCode":entry.error_code, "durationMs":entry.duration_ms,
        "mode":entry.mode, "stylePackId":entry.style_pack_id,
        "hasAudioRecording":entry.has_audio_recording,
        "characterCount":entry.final_text.chars().count(), "isPreview":true
    })
}

impl Host {
    pub(super) async fn process_audio(
        &self,
        staged_file_name: String,
        intent: Option<voice_intent::VoiceIntent>,
    ) -> Result<Value, BackendError> {
        if intent.as_ref().is_some_and(voice_intent::VoiceIntent::is_help_write) {
            return Err(invalid_audio("staged audio supports dictation and translation"));
        }
        let options = self.intent_options(intent.as_ref(), false).await?;
        let directory = self.recordings_directory.with_file_name(AUDIO_STAGING_DIRECTORY);
        let (mut file, length) = tokio::task::spawn_blocking(move || {
            take_staged_pcm(&directory, &staged_file_name)
        }).await.map_err(|_| error(BackendErrorCode::Internal, "audio reader failed"))??;
        let session = self.backend.start_external_dictation_with_options(options).await?;
        let backend = self.backend.clone();
        let fed = tokio::task::spawn_blocking(move || {
            let mut remaining = length;
            let mut bytes = vec![0; MAX_PCM];
            while remaining != 0 {
                let count = remaining.min(MAX_PCM as u64) as usize;
                file.read_exact(&mut bytes[..count])
                    .map_err(|_| invalid_audio("staged audio became unreadable"))?;
                backend.feed_external_pcm(session, &bytes[..count])?;
                remaining -= count as u64;
            }
            Ok::<_, BackendError>(())
        }).await.unwrap_or_else(|_| Err(error(BackendErrorCode::Internal, "audio reader failed")));
        if let Err(err) = fed {
            let _ = self.backend.cancel_dictation(Some(session)).await;
            return Err(err);
        }
        let result = self.backend.stop_dictation_session(session).await?;
        Ok(json!(result))
    }

    /// Control dispatch owns control_busy; hold admission throughout the durable
    /// journal -> Core mutation -> asset reconciliation transaction. Startup can
    /// finish an interrupted unlink without reintroducing deleted history rows.
    pub(super) fn delete_history_with_recordings(&self, id: &str) -> Result<(), BackendError> {
        let _admission = self.history_maintenance_admission()?;
        let entries: Vec<_> = self.backend.list_history()?.into_iter().filter(|entry| entry.id == id).collect();
        recording_maintenance::before_history_removal(&self.recordings_directory, &entries)?;
        self.backend.delete_history(id)?;
        recording_maintenance::after_history_removal(&self.backend, &self.recordings_directory)
    }

    pub(super) fn clear_history_with_recordings(&self) -> Result<(), BackendError> {
        let _admission = self.history_maintenance_admission()?;
        recording_maintenance::before_history_removal(&self.recordings_directory, &self.backend.list_history()?)?;
        self.backend.clear_history()?;
        // Core preserves Quick Notes. Re-read Core history instead of deleting
        // every asset from the pre-clear snapshot.
        recording_maintenance::after_history_removal(&self.backend, &self.recordings_directory)
    }

    fn history_maintenance_admission(&self) -> Result<std::sync::MutexGuard<'_, Option<Admission>>, BackendError> {
        let admission = self.admission.lock().map_err(|_| recordings::storage_error())?;
        if !self.control_busy.load(Ordering::Acquire) || admission.is_some()
            || !self.broker.captures.lock().map_err(|_| recordings::storage_error())?.is_empty()
            || self.backend.snapshot().dictation.session_id.is_some() {
            return Err(error(BackendErrorCode::Busy, "recording or processing is active"));
        }
        Ok(admission)
    }

    pub(super) fn library_snapshot(&self) -> Result<Value, BackendError> {
        let history = self.backend.list_history()?;
        let preferences = self.backend.get_preferences();
        let styles: Vec<Value> = self.backend.list_style_packs(&preferences.active_style_pack_id)?
            .into_iter().filter(|pack| pack.enabled)
            .map(|pack| json!({"id":pack.id,"name":pack.name})).collect();
        Ok(json!({"history":history.iter().map(history_summary).collect::<Vec<_>>(),
            "activity":self.backend.list_activity()?, "styles":styles}))
    }

    pub(super) fn search_history(&self, query: &str) -> Result<Value, BackendError> {
        let query = query.trim().to_lowercase();
        let entries = self.backend.list_history()?;
        let matches: Vec<_> = entries.iter().filter(|entry| history_matches(entry, &query))
            .take(200).map(history_summary).collect();
        Ok(json!({"entries": matches}))
    }

    pub(super) fn history_entry(&self, id: &str) -> Result<DictationSession, BackendError> {
        self.backend.list_history()?.into_iter().find(|entry| entry.id == id)
            .ok_or_else(|| error(BackendErrorCode::InvalidArgument, "history entry not found"))
    }

    pub(super) async fn repolish_history(&self, id: &str, style_id: String) -> Result<Value, BackendError> {
        let entry = self.history_entry(id)?;
        let pack = self.backend.get_style_pack(&style_id)?;
        if !pack.enabled || entry.raw_transcript.trim().is_empty() {
            return Err(error(BackendErrorCode::InvalidArgument, "nonempty transcript and enabled style required"));
        }
        if style_id != "builtin.raw" {
            let status = self.backend.get_credentials_status().await?;
            if !self.voice_processing_configured(&status, status.pipeline_mode).await? {
                return Err(error(BackendErrorCode::InvalidState, "configure a voice processing provider before polishing history"));
            }
        }
        let text = self.backend.services().auxiliary.repolish(RepolishRequest {
            raw_text:entry.raw_transcript, style_pack_id:Some(style_id), front_app:None,
        }).await?;
        // A preview never overwrites the original record or inserts into an app.
        Ok(json!({"text":text}))
    }

    pub(super) async fn process_transcript(
        &self,
        raw_text: String,
        intent: Option<voice_intent::VoiceIntent>,
    ) -> Result<Value, BackendError> {
        let trimmed = raw_text.trim();
        if trimmed.is_empty() || raw_text.len() > 128 * 1024 {
            return Err(error(
                BackendErrorCode::InvalidArgument,
                "nonempty bounded transcript required",
            ));
        }
        let options = self.intent_options(intent.as_ref(), false).await?;
        if intent
            .as_ref()
            .is_some_and(voice_intent::VoiceIntent::is_help_write)
        {
            let prepared = self.backend.services().auxiliary.prepare_voice_compose().await?;
            let preview = prepared.compose(raw_text).await?;
            return Ok(json!({
                "text": preview.text,
                "stylePackId": options.style_pack_id,
                "mode": "helpWrite",
                "translationActive": false
            }));
        }
        let context = self
            .backend
            .capture_host_dictation_context(options.clone())
            .await?;
        if options.translation_requested {
            if !context.polish.translation_active {
                return Err(error(BackendErrorCode::InvalidState, "translation is unavailable for this session"));
            }
            let output = self
                .polisher
                .polish(
                    SessionId::new(),
                    context.clone(),
                    raw_text,
                    Arc::new(TranscriptDiscardSink),
                )
                .await?;
            return Ok(json!({
                "text": output.text,
                "stylePackId": context.polish.style_pack_id,
                "mode": context.polish.mode,
                "translationActive": context.polish.translation_active,
                "translationTargetLanguage": context.polish.translation_target_language
            }));
        }
        let text = if context.uses_llm_polisher() {
            self.backend.services().auxiliary.repolish(RepolishRequest {
                raw_text,
                style_pack_id: Some(context.polish.style_pack_id.clone()),
                front_app: None,
            }).await?
        } else {
            raw_text
        };
        Ok(json!({
            "text": text,
            "stylePackId": context.polish.style_pack_id,
            "mode": context.polish.mode,
            "translationActive": false
        }))
    }
}

struct TranscriptDiscardSink;
impl openless_core::ports::TextStreamSink for TranscriptDiscardSink {
    fn publish(&self, _chunk: openless_core::ports::TextStreamChunk) -> Result<(), BackendError> {
        Ok(())
    }
}

fn history_matches(entry: &DictationSession, query: &str) -> bool {
    query.is_empty() || [&entry.final_text, &entry.raw_transcript]
        .into_iter().chain(entry.asr_transcript.as_ref())
        .any(|text| text.to_lowercase().contains(query))
}
