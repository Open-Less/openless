use crate::DictationSession;

#[derive(serde::Serialize)]
#[serde(rename_all = "camelCase")]
pub struct HistoryRetranscriptionResult {
    pub text: String,
    pub updated_entry: Option<DictationSession>,
}

/// Thresholds identifying captures whose speech was heavily zero-gated or
/// attenuated upstream (for example by OS Voice Isolation / noise gates)
/// before entering the OpenLess pipeline. Matches 16-bit signed PCM (`i16`).
const GATED_PEAK_THRESHOLD: u16 = 96;
const GATED_RMS_THRESHOLD: f64 = 8.0;
const SUPPRESSED_PEAK_THRESHOLD: u16 = 800;
const SUPPRESSED_RMS_THRESHOLD: f64 = 60.0;
const MIN_ATTENUATED_BOOST_SAMPLES: u64 = 4_000;
const MIN_ATTENUATED_BOOST_PEAK: u16 = 120;
const MAX_ATTENUATED_BOOST_PEAK: u16 = 6_000;
const ATTENUATED_MAX_RMS: f64 = 250.0;
const ATTENUATED_TARGET_PEAK: f64 = 16_384.0;
const ATTENUATED_MAX_GAIN: f64 = 24.0;

#[derive(Debug, Clone, Copy)]
struct PcmSignalStats {
    total_samples: u64,
    nonzero_samples: u64,
    peak_abs: u16,
    rms: f64,
}

impl PcmSignalStats {
    fn is_all_zeros(self) -> bool {
        self.total_samples == 0 || self.nonzero_samples == 0
    }

    fn is_upstream_gated(self) -> bool {
        self.is_all_zeros()
            || (self.peak_abs <= GATED_PEAK_THRESHOLD && self.rms <= GATED_RMS_THRESHOLD)
            || (self.nonzero_samples.saturating_mul(4) < self.total_samples
                && self.peak_abs < SUPPRESSED_PEAK_THRESHOLD
                && self.rms < SUPPRESSED_RMS_THRESHOLD)
    }

    /// Computes bounded linear pre-gain for non-trivial long recordings whose
    /// peak amplitude was heavily attenuated before archiving.
    fn attenuated_speech_gain(self) -> Option<f64> {
        if self.total_samples < MIN_ATTENUATED_BOOST_SAMPLES
            || self.rms >= ATTENUATED_MAX_RMS
            || self.peak_abs < MIN_ATTENUATED_BOOST_PEAK
            || self.peak_abs >= MAX_ATTENUATED_BOOST_PEAK
            || self.nonzero_samples.saturating_mul(20) < self.total_samples
        {
            return None;
        }
        let gain = (ATTENUATED_TARGET_PEAK / f64::from(self.peak_abs)).min(ATTENUATED_MAX_GAIN);
        (gain > 1.25).then_some(gain)
    }
}

fn load_retranscription_entry(
    core: &crate::OpenLessBackend,
    session_id: &str,
) -> Result<DictationSession, String> {
    let entry = core
        .read_history_entry(session_id)
        .map_err(|_| "historyRetranscribeStorage".to_string())?
        .ok_or_else(|| "historyRetranscribeMissing".to_string())?;
    let snapshot = core.snapshot();
    if snapshot
        .dictation
        .session_id
        .into_iter()
        .chain(
            snapshot
                .processing_dictations
                .iter()
                .filter_map(|job| job.session_id),
        )
        .any(|active| active.to_string() == session_id)
    {
        return Err("historyRetranscribeActive".into());
    }
    if entry.has_audio_recording != Some(true) {
        return Err("historyRetranscribeMissing".into());
    }
    Ok(entry)
}

/// Retranscribe one archived history recording using Core's authoritative recording path policy.
pub async fn retranscribe_recording(
    core: &crate::OpenLessBackend,
    session_id: String,
) -> Result<HistoryRetranscriptionResult, String> {
    let entry = load_retranscription_entry(core, &session_id)?;
    let data_dir = core.data_dir().to_path_buf();
    let (entry, archive, signal_stats) = tokio::task::spawn_blocking(move || {
        let path = crate::recording_retention::locate_history_recording(&data_dir, &entry)
            .map_err(|error| match error {
                crate::recording_retention::RecordingArchiveError::Io(io_err)
                    if io_err.kind() == std::io::ErrorKind::PermissionDenied =>
                {
                    "historyRetranscribePermission".to_string()
                }
                crate::recording_retention::RecordingArchiveError::Io(_) => {
                    "historyRetranscribeStorage".to_string()
                }
                _ => "historyRetranscribeMissing".to_string(),
            })?;
        let archive = HistoryWavArchive::open(&path)?;
        let stats = archive.signal_stats()?;
        Ok::<_, String>((entry, archive, stats))
    })
    .await
    .map_err(|_| "historyRetranscribeStorage".to_string())??;
    finish_retranscription_with_archive(core, session_id, entry, archive, signal_stats).await
}

async fn finish_retranscription_with_archive(
    core: &crate::OpenLessBackend,
    session_id: String,
    entry: DictationSession,
    mut archive: HistoryWavArchive,
    signal_stats: PcmSignalStats,
) -> Result<HistoryRetranscriptionResult, String> {
    let pcm_bytes = archive.len;
    if signal_stats.is_all_zeros() {
        log::info!(
            "[history] retranscribe id={} bytes={} result=capture_all_zeros total={}",
            session_id,
            pcm_bytes,
            signal_stats.total_samples
        );
        return Err("historyRetranscribeCaptureFiltered".into());
    }
    if let Some(gain) = signal_stats.attenuated_speech_gain() {
        log::info!(
            "[history] retranscribe id={} applying bounded pre-gain={:.2}x (peak_abs={} rms={:.2} nonzero={}/{})",
            session_id,
            gain,
            signal_stats.peak_abs,
            signal_stats.rms,
            signal_stats.nonzero_samples,
            signal_stats.total_samples
        );
        archive.pcm_gain = Some(gain);
    }

    let retranscribe_started = std::time::Instant::now();
    let retranscription = core
        .services()
        .auxiliary
        .retranscribe_archive(crate::auxiliary::RetranscriptionRequest {
            archive: std::sync::Arc::new(archive),
            pipeline_mode: entry.pipeline_mode.clone(),
            style_pack_id: entry.style_pack_id.clone(),
            omni_provider_id: entry.llm_provider.clone(),
            translation_active: entry.translation_active,
            front_app: entry.app_name.clone(),
        })
        .await
        .map_err(|failure| {
            // Only bounded categories leave this command; provider bodies may contain secrets.
            let reason = retranscription_error_reason(&failure.error);
            log::warn!(
                "[history] retranscribe id={} bytes={} failed reason={} code={:?}",
                session_id,
                pcm_bytes,
                reason,
                failure.error.code
            );
            reason.to_string()
        })?;
    let crate::auxiliary::RetranscriptionResult {
        text,
        source_text,
        channel,
        asr: asr_call_label,
        ..
    } = retranscription;
    if text.trim().is_empty() {
        if signal_stats.is_upstream_gated() {
            log::info!(
                "[history] retranscribe id={} bytes={} result=capture_filtered peak_abs={} rms={:.2} nonzero={}/{}",
                session_id,
                pcm_bytes,
                signal_stats.peak_abs,
                signal_stats.rms,
                signal_stats.nonzero_samples,
                signal_stats.total_samples
            );
            return Err("historyRetranscribeCaptureFiltered".into());
        }
        log::info!(
            "[history] retranscribe id={} bytes={} result=empty_transcript peak_abs={} rms={:.2}",
            session_id,
            pcm_bytes,
            signal_stats.peak_abs,
            signal_stats.rms
        );
        return Err("historyRetranscribeNoSpeech".into());
    }
    let retranscribe_ms = retranscribe_started.elapsed().as_millis() as u64;

    let updated_entry = if entry.can_apply_retranscription() {
        Some(
            core.apply_history_retranscription(
                &session_id,
                text.clone(),
                source_text,
                channel,
                &asr_call_label,
                retranscribe_ms,
            )
            .map_err(|_| "historyRetranscribeStorage".to_string())?,
        )
    } else {
        None
    };
    Ok(HistoryRetranscriptionResult {
        text,
        updated_entry,
    })
}

fn retranscription_error_reason(error: &crate::BackendError) -> &'static str {
    use crate::BackendErrorCode;
    match error.code {
        BackendErrorCode::Cancelled => "user cancelled",
        BackendErrorCode::PermissionDenied => "historyRetranscribePermission",
        BackendErrorCode::Busy => "historyRetranscribeBusy",
        BackendErrorCode::Unsupported => "historyRetranscribeUnsupported",
        BackendErrorCode::InvalidArgument => "historyRetranscribeConfiguration",
        BackendErrorCode::Persistence => "historyRetranscribeStorage",
        _ => "historyRetranscribeProvider",
    }
}

// Hold the file open for the entire request; reads stay bounded to one ASR segment.
struct HistoryWavArchive {
    file: std::sync::Arc<std::sync::Mutex<crate::fs_ops::File>>,
    offset: u64,
    len: u64,
    pcm_gain: Option<f64>,
}

impl HistoryWavArchive {
    fn open(path: &std::path::Path) -> Result<Self, String> {
        use std::io::{Read, Seek, SeekFrom};
        let link_meta = crate::fs_ops::symlink_metadata(path).map_err(|error| {
            match error.kind() {
                std::io::ErrorKind::NotFound => "historyRetranscribeMissing",
                std::io::ErrorKind::PermissionDenied => "historyRetranscribePermission",
                _ => "historyRetranscribeStorage",
            }
            .to_string()
        })?;
        if !link_meta.is_file() {
            return Err("historyRetranscribeMissing".to_string());
        }
        let mut file = crate::fs_ops::open_file(path).map_err(|error| {
            match error.kind() {
                std::io::ErrorKind::NotFound => "historyRetranscribeMissing",
                std::io::ErrorKind::PermissionDenied => "historyRetranscribePermission",
                _ => "historyRetranscribeStorage",
            }
            .to_string()
        })?;
        let invalid = || "historyRetranscribeInvalidAudio".to_string();
        let file_meta = file.metadata().map_err(|_| invalid())?;
        if !file_meta.is_file() {
            return Err(invalid());
        }
        let size = file_meta.len();
        let mut riff = [0; 12];
        file.read_exact(&mut riff).map_err(|_| invalid())?;
        if &riff[..4] != b"RIFF"
            || &riff[8..] != b"WAVE"
            || u64::from(u32::from_le_bytes(riff[4..8].try_into().unwrap())) + 8 != size
        {
            return Err(invalid());
        }
        let mut position = 12u64;
        let mut format_ok = false;
        let mut data = None;
        while position < size {
            file.seek(SeekFrom::Start(position))
                .map_err(|_| invalid())?;
            let mut header = [0; 8];
            file.read_exact(&mut header).map_err(|_| invalid())?;
            let len = u64::from(u32::from_le_bytes(header[4..].try_into().unwrap()));
            let end = position + 8 + len;
            if end > size {
                return Err(invalid());
            }
            match &header[..4] {
                b"fmt " => {
                    if len < 16 {
                        return Err(invalid());
                    }
                    let mut fmt = [0; 16];
                    file.read_exact(&mut fmt).map_err(|_| invalid())?;
                    format_ok = fmt[..2] == 1u16.to_le_bytes()
                        && fmt[2..4] == 1u16.to_le_bytes()
                        && fmt[4..8] == 16_000u32.to_le_bytes()
                        && fmt[8..12] == 32_000u32.to_le_bytes()
                        && fmt[12..14] == 2u16.to_le_bytes()
                        && fmt[14..16] == 16u16.to_le_bytes();
                    if !format_ok {
                        return Err(invalid());
                    }
                }
                b"data" => {
                    if data.is_some() || len == 0 || !len.is_multiple_of(2) {
                        return Err(invalid());
                    }
                    data = Some((position + 8, len));
                }
                _ => {}
            }
            position = end + len % 2;
        }
        if !format_ok || position != size {
            return Err(invalid());
        }
        let (offset, len) = data.ok_or_else(invalid)?;
        Ok(Self {
            file: std::sync::Arc::new(std::sync::Mutex::new(file)),
            offset,
            len,
            pcm_gain: None,
        })
    }

    /// Streams the canonical 16-bit PCM payload in bounded 64 KiB chunks to measure
    /// peak amplitude and RMS without buffering large archives in memory.
    fn signal_stats(&self) -> Result<PcmSignalStats, String> {
        use std::io::{Read, Seek, SeekFrom};
        const CHUNK_BYTES: usize = 64 * 1024;
        let mut file = self
            .file
            .lock()
            .map_err(|_| "historyRetranscribeStorage".to_string())?;
        file.seek(SeekFrom::Start(self.offset))
            .map_err(|_| "historyRetranscribeStorage".to_string())?;

        let mut remaining = self.len;
        let mut buf = vec![0u8; CHUNK_BYTES.min(self.len as usize)];
        let mut total_samples = 0u64;
        let mut nonzero_samples = 0u64;
        let mut peak_abs = 0u16;
        let mut sum_sq = 0.0f64;

        while remaining > 0 {
            let to_read = (remaining as usize).min(buf.len()) & !1;
            if to_read == 0 {
                break;
            }
            file.read_exact(&mut buf[..to_read])
                .map_err(|_| "historyRetranscribeStorage".to_string())?;
            for pair in buf[..to_read].as_chunks::<2>().0 {
                let sample = i16::from_le_bytes(*pair);
                total_samples += 1;
                if sample != 0 {
                    nonzero_samples += 1;
                }
                peak_abs = peak_abs.max(sample.unsigned_abs());
                let v = f64::from(sample);
                sum_sq += v * v;
            }
            remaining -= to_read as u64;
        }

        let rms = if total_samples > 0 {
            (sum_sq / total_samples as f64).sqrt()
        } else {
            0.0
        };
        Ok(PcmSignalStats {
            total_samples,
            nonzero_samples,
            peak_abs,
            rms,
        })
    }
}

impl crate::RecordingArchive for HistoryWavArchive {
    fn is_available(&self) -> bool {
        true
    }
    fn pcm_byte_len(
        &self,
    ) -> futures_util::future::BoxFuture<'static, Result<u64, crate::BackendError>> {
        let len = self.len;
        Box::pin(async move { Ok(len) })
    }
    fn read_pcm(
        &self,
    ) -> futures_util::future::BoxFuture<'static, Result<Vec<u8>, crate::BackendError>> {
        let Ok(len) = usize::try_from(self.len) else {
            return Box::pin(async {
                Err(crate::BackendError::new(
                    crate::BackendErrorCode::Persistence,
                    "recording archive exceeds addressable size",
                ))
            });
        };
        self.read_pcm_range(0, len)
    }
    fn read_pcm_range(
        &self,
        offset: u64,
        len: usize,
    ) -> futures_util::future::BoxFuture<'static, Result<Vec<u8>, crate::BackendError>> {
        let file = self.file.clone();
        let pcm_gain = self.pcm_gain;
        let start = (offset.is_multiple_of(2)
            && len.is_multiple_of(2)
            && offset <= self.len
            && len as u64 <= self.len - offset)
            .then(|| self.offset.checked_add(offset))
            .flatten();
        Box::pin(async move {
            let read = tokio::task::spawn_blocking(move || -> std::io::Result<Vec<u8>> {
                use std::io::{Read, Seek, SeekFrom};
                let start =
                    start.ok_or_else(|| std::io::Error::other("PCM range out of bounds"))?;
                let mut file = file
                    .lock()
                    .map_err(|_| std::io::Error::other("archive lock poisoned"))?;
                file.seek(SeekFrom::Start(start))?;
                let mut pcm = vec![0; len];
                file.read_exact(&mut pcm)?;
                if let Some(gain) = pcm_gain {
                    for pair in pcm.as_chunks_mut::<2>().0 {
                        let sample = i16::from_le_bytes(*pair);
                        let scaled = (f64::from(sample) * gain)
                            .round()
                            .clamp(f64::from(i16::MIN), f64::from(i16::MAX))
                            as i16;
                        *pair = scaled.to_le_bytes();
                    }
                }
                Ok(pcm)
            })
            .await;
            read.map_err(|error| {
                crate::BackendError::new(crate::BackendErrorCode::Persistence, error.to_string())
            })?
            .map_err(|error| {
                crate::BackendError::new(crate::BackendErrorCode::Persistence, error.to_string())
            })
        })
    }
    fn discard(&self) -> futures_util::future::BoxFuture<'static, Result<(), crate::BackendError>> {
        Box::pin(async { Ok(()) })
    }
}

#[cfg(test)]
mod archive_tests {
    use super::*;
    use crate::RecordingArchive;
    use std::io::{Seek, SeekFrom, Write};

    #[tokio::test]
    async fn sparse_long_archive_reads_only_requested_tail_and_rejects_short_reads() {
        let path = std::env::temp_dir().join(format!(
            "openless-history-range-{}.wav",
            uuid::Uuid::new_v4()
        ));
        let pcm_len = 31 * 60 * 32_000u32;
        let mut header = crate::audio::encode_dictation_wav(&[0, 0]).unwrap();
        header.truncate(44);
        header[4..8].copy_from_slice(&(36 + pcm_len).to_le_bytes());
        header[40..44].copy_from_slice(&pcm_len.to_le_bytes());
        let mut file = crate::fs_ops::create_file(&path).unwrap();
        file.write_all(&header).unwrap();
        file.set_len(44 + u64::from(pcm_len)).unwrap();
        file.seek(SeekFrom::End(-4)).unwrap();
        file.write_all(&[1, 2, 3, 4]).unwrap();
        let archive = HistoryWavArchive::open(&path).unwrap();
        assert_eq!(archive.pcm_byte_len().await.unwrap(), u64::from(pcm_len));
        assert_eq!(
            archive
                .read_pcm_range(u64::from(pcm_len) - 4, 4)
                .await
                .unwrap(),
            [1, 2, 3, 4]
        );
        assert!(archive
            .read_pcm_range(u64::from(pcm_len) - 2, 4)
            .await
            .is_err());
        assert!(archive.read_pcm_range(1, 2).await.is_err());
        assert!(archive.read_pcm_range(0, 3).await.is_err());
        assert!(archive.read_pcm_range(u64::MAX - 1, 2).await.is_err());
        file.set_len(44).unwrap();
        assert!(archive
            .read_pcm_range(u64::from(pcm_len) - 4, 4)
            .await
            .is_err());
        drop(archive);
        drop(file);
        crate::fs_ops::remove_file(path).unwrap();
    }

    #[derive(Default)]
    struct TestHostActions;

    impl crate::ports::HostActions for TestHostActions {
        fn request(&self, _action: crate::HostAction) -> Result<(), crate::BackendError> {
            Ok(())
        }
    }

    #[tokio::test]
    async fn retranscribe_recording_replays_translation_active_and_persists_polish_source() {
        use crate::credentials::{
            CredentialKey, CredentialNamespace, CredentialStore, InMemoryCredentialStore,
            ProviderSlot, SecretValue, OMNI_API_KEY_ACCOUNT, OMNI_ENDPOINT_ACCOUNT,
            OMNI_MODEL_ACCOUNT,
        };
        use crate::prompt_compose::{POLISH_TRANSLATE_SRC_MARKER, POLISH_TRANSLATE_TGT_MARKER};
        let reply = format!(
            "{POLISH_TRANSLATE_SRC_MARKER}\n你好，世界。\n{POLISH_TRANSLATE_TGT_MARKER}\nHello, world."
        );
        let (endpoint, server) = crate::testing::spawn_omni_stream_server(vec![reply]).await;

        let credentials = std::sync::Arc::new(InMemoryCredentialStore::default());
        for (provider, account, value) in [
            ("openai", OMNI_API_KEY_ACCOUNT, "openai-secret"),
            ("openai", OMNI_ENDPOINT_ACCOUNT, endpoint.as_str()),
            ("openai", OMNI_MODEL_ACCOUNT, "gpt-audio-test"),
            ("gemini", OMNI_API_KEY_ACCOUNT, "gemini-secret"),
            ("gemini", OMNI_MODEL_ACCOUNT, "gemini-omni-test"),
        ] {
            credentials
                .write(
                    CredentialKey::new(CredentialNamespace::Omni, Some(provider.into()), account)
                        .unwrap(),
                    SecretValue::new(value),
                )
                .await
                .unwrap();
        }
        credentials
            .set_active_provider(ProviderSlot::Omni, "gemini".into())
            .await
            .unwrap();

        let data_dir = std::env::temp_dir().join(format!(
            "openless-retranscribe-translation-{}",
            uuid::Uuid::new_v4().simple()
        ));
        let mut services = crate::domains::BackendServices::unsupported();
        services.configure_auxiliary_runtime(
            std::sync::Arc::new(crate::testing::FixtureTextPolisher::successful("unused")),
            std::sync::Arc::new(crate::testing::FixtureTranscriptionEngine::successful(
                "unused", 0,
            )),
        );
        let backend = crate::OpenLessBackend::new(
            crate::BackendConfig {
                data_dir: data_dir.clone(),
                ..crate::BackendConfig::default()
            },
            crate::BackendDependencies {
                host_actions: std::sync::Arc::new(TestHostActions),
                text_inserter: std::sync::Arc::new(
                    crate::testing::FixtureTextInserter::with_outcome(
                        crate::ports::InsertOutcome::Inserted,
                    ),
                ),
                dictation_engine: std::sync::Arc::new(
                    crate::testing::FixtureDictationEngine::successful("unused", "unused"),
                ),
                task_spawner: std::sync::Arc::new(crate::TokioTaskSpawner),
                credential_store: credentials,
                services,
                local_asr_runtime: None,
                voice_activation_runtime: None,
                github_identity: Default::default(),
                mobile_product_whitelist: false,
                marketplace_config: None,
                selection_runtime: None,
                selection_polisher: None,
                qa_runtime: None,
            },
        )
        .unwrap();

        let mut prefs = backend.get_preferences();
        prefs.translation_target_language = "English".into();
        prefs.working_languages = vec!["zh".into()];
        backend
            .update_settings(
                prefs,
                crate::SettingsUpdateOptions::STRICT,
                &crate::settings::NoopSettingsRuntime,
            )
            .unwrap();

        let session_id = "omni-translation-session".to_string();
        let entry = DictationSession {
            id: session_id.clone(),
            created_at: crate::timestamps::now_utc_text(),
            source: crate::types::HistorySource::Voice,
            raw_transcript: String::new(),
            asr_transcript: None,
            final_text: String::new(),
            mode: crate::types::PolishMode::Light,
            style_pack_id: Some("deleted-style-pack".into()),
            translation_active: true,
            polish_source: None,
            app_bundle_id: None,
            app_name: Some("Notes".into()),
            provider_failure: None,
            insert_status: crate::types::HistoryInsertStatus::Failed,
            error_code: Some("transcribeFailed".into()),
            duration_ms: Some(1200),
            dictionary_entry_count: None,
            has_audio_recording: Some(true),
            asr_provider: None,
            asr_model: None,
            llm_provider: Some("openai".into()),
            llm_model: Some("gpt-audio-test".into()),
            pipeline_mode: Some("multimodal".into()),
            asr_ms: None,
            polish_ms: None,
            references: Vec::new(),
        };
        backend.append_history(entry, 30, Some(20)).unwrap();

        let wav_path = data_dir
            .join("recordings")
            .join(format!("{session_id}.wav"));
        crate::fs_ops::create_dir_all(wav_path.parent().unwrap()).unwrap();
        let mut pcm = Vec::new();
        for _ in 0..8000 {
            pcm.extend_from_slice(&12_000i16.to_le_bytes());
        }
        let wav = crate::audio::encode_dictation_wav(&pcm).unwrap();
        crate::fs_ops::write(&wav_path, &wav).unwrap();

        let result = retranscribe_recording(&backend, session_id.clone())
            .await
            .unwrap();

        let request_body = server.await.unwrap().pop().unwrap();
        assert_eq!(result.text, "Hello, world.");
        let updated = result.updated_entry.expect("updated history entry");
        assert_eq!(updated.final_text, "Hello, world.");
        assert_eq!(updated.raw_transcript, "你好，世界。");
        assert_eq!(updated.polish_source.as_deref(), Some("你好，世界。"));
        assert_eq!(updated.llm_provider.as_deref(), Some("openai"));
        assert_eq!(updated.llm_model.as_deref(), Some("gpt-audio-test"));
        assert!(
            request_body.to_string().contains("[[OPENLESS_TRANSLATION]]"),
            "omni translation prompt must be used when entry.translation_active is true: {request_body}"
        );
        let _ = crate::fs_ops::remove_dir_all(&data_dir);
    }

    #[tokio::test]
    async fn retranscribe_recording_locates_quick_note_and_rejects_symlink_archive() {
        let root = std::env::temp_dir().join(format!(
            "openless-retranscribe-authoritative-{}",
            uuid::Uuid::new_v4().simple()
        ));
        let data_dir = root.join("data");
        let transcription = std::sync::Arc::new(
            crate::testing::FixtureTranscriptionEngine::successful("quick note recovered", 120),
        );
        let polisher =
            std::sync::Arc::new(crate::testing::FixtureTextPolisher::successful("unused"));
        let mut deps = crate::BackendDependencies::unsupported();
        deps.credential_store = std::sync::Arc::new(crate::InMemoryCredentialStore::default());
        deps.services
            .configure_auxiliary_runtime(polisher, transcription.clone());
        let backend = crate::OpenLessBackend::new(
            crate::BackendConfig {
                data_dir: data_dir.clone(),
                ..crate::BackendConfig::default()
            },
            deps,
        )
        .unwrap();

        let quick_id = uuid::Uuid::new_v4().to_string();
        let entry = DictationSession {
            id: quick_id.clone(),
            created_at: crate::timestamps::now_utc_text(),
            source: crate::types::HistorySource::QuickNote,
            raw_transcript: String::new(),
            asr_transcript: None,
            final_text: String::new(),
            mode: crate::types::PolishMode::Light,
            style_pack_id: None,
            translation_active: false,
            polish_source: None,
            app_bundle_id: None,
            app_name: None,
            provider_failure: None,
            insert_status: crate::types::HistoryInsertStatus::NotRequested,
            error_code: Some("transcribeFailed".into()),
            duration_ms: Some(500),
            dictionary_entry_count: None,
            has_audio_recording: Some(true),
            asr_provider: None,
            asr_model: None,
            llm_provider: None,
            llm_model: None,
            pipeline_mode: Some("traditional".into()),
            asr_ms: None,
            polish_ms: None,
            references: Vec::new(),
        };
        backend.append_history(entry, 30, Some(20)).unwrap();

        let quick_wav = data_dir
            .join("quick-notes")
            .join("recordings")
            .join(format!("{quick_id}.wav"));
        crate::fs_ops::create_dir_all(quick_wav.parent().unwrap()).unwrap();
        let mut pcm = Vec::with_capacity(8000 * 2);
        for _ in 0..8000 {
            pcm.extend_from_slice(&12_000i16.to_le_bytes());
        }
        let wav = crate::audio::encode_dictation_wav(&pcm).unwrap();
        crate::fs_ops::write(&quick_wav, &wav).unwrap();

        let result = retranscribe_recording(&backend, quick_id).await.unwrap();
        assert_eq!(result.text, "quick note recovered");
        assert!(result.updated_entry.is_some());
        let pcm_len_after_quick = transcription.pcm().len();
        assert_eq!(pcm_len_after_quick, pcm.len());

        if crate::fs_ops::test_adapter::supports_symlinks() {
            let link_id = uuid::Uuid::new_v4().to_string();
            let linked_entry = DictationSession {
                id: link_id.clone(),
                created_at: crate::timestamps::now_utc_text(),
                source: crate::types::HistorySource::Voice,
                raw_transcript: String::new(),
                asr_transcript: None,
                final_text: String::new(),
                mode: crate::types::PolishMode::Light,
                style_pack_id: None,
                translation_active: false,
                polish_source: None,
                app_bundle_id: None,
                app_name: None,
                provider_failure: None,
                insert_status: crate::types::HistoryInsertStatus::Failed,
                error_code: Some("transcribeFailed".into()),
                duration_ms: Some(500),
                dictionary_entry_count: None,
                has_audio_recording: Some(true),
                asr_provider: None,
                asr_model: None,
                llm_provider: None,
                llm_model: None,
                pipeline_mode: Some("traditional".into()),
                asr_ms: None,
                polish_ms: None,
                references: Vec::new(),
            };
            backend.append_history(linked_entry, 30, Some(20)).unwrap();

            let outside = root.join("outside.wav");
            crate::fs_ops::write(&outside, &wav).unwrap();
            let recordings_dir = data_dir.join("recordings");
            crate::fs_ops::create_dir_all(&recordings_dir).unwrap();
            crate::fs_ops::test_adapter::symlink(
                &outside,
                recordings_dir.join(format!("{link_id}.wav")),
            )
            .unwrap();

            let result = retranscribe_recording(&backend, link_id).await;
            assert_eq!(result.err().as_deref(), Some("historyRetranscribeMissing"));
            assert_eq!(transcription.pcm().len(), pcm_len_after_quick);
        }

        let _ = crate::fs_ops::remove_dir_all(&root);
    }
}
