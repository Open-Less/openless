#![allow(dead_code, unused_variables)]
//! Recording buffer and chunked transcription adapter for Foundry Local Whisper.
//! The Windows path performs native inference; other targets keep type-compatible stubs.

use std::fs::{self, OpenOptions};
use std::io::Write;
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicU64, Ordering};
use std::sync::Arc;

use anyhow::Context;
use anyhow::Result;
use parking_lot::Mutex;
use uuid::Uuid;

use crate::asr::RawTranscript;

use super::foundry_runtime::FoundryLocalRuntime;
use super::foundry_runtime::FoundryRouteEpoch;
use super::foundry_runtime::{FoundryFallbackNoticeCallback, FoundryPrimaryRecoveryToken};

/// Foundry Local Whisper is a Whisper-family model with a ~30s native decode window. Each SDK
/// request stays within that window and OpenLess merges the chunk texts afterwards, preventing
/// long dictations from returning only the first chunk.
const FOUNDRY_WHISPER_CHUNK_LIMIT_MS: u64 = 30_000;

#[must_use = "primary_recovery must be passed to Foundry release scheduling"]
pub(crate) struct FoundryProviderTranscription {
    pub raw: RawTranscript,
    pub used_cpu_fallback: bool,
    pub primary_recovery: Option<FoundryPrimaryRecoveryToken>,
}

pub struct FoundryLocalWhisperAsr {
    runtime: Arc<FoundryLocalRuntime>,
    route_epoch: FoundryRouteEpoch,
    model_alias: String,
    runtime_source: String,
    language_hint: Option<String>,
    buffer: Mutex<Vec<u8>>,
    cancel_generation: AtomicU64,
}

impl FoundryLocalWhisperAsr {
    pub fn new(
        runtime: Arc<FoundryLocalRuntime>,
        model_alias: String,
        runtime_source: String,
        language_hint: Option<String>,
    ) -> Self {
        let route_epoch = runtime.begin_route();
        Self {
            runtime,
            route_epoch,
            model_alias,
            runtime_source,
            language_hint: normalize_language_hint(language_hint),
            buffer: Mutex::new(Vec::new()),
            cancel_generation: AtomicU64::new(0),
        }
    }

    pub fn model_alias(&self) -> &str {
        &self.model_alias
    }

    pub fn language_hint(&self) -> Option<&str> {
        self.language_hint.as_deref()
    }

    /// Duration of the currently buffered audio (ms). The Coordinator reads it before starting
    /// transcription to compute a dynamic timeout for Foundry Local Whisper. Does not consume
    /// the buffer.
    pub fn buffer_duration_ms(&self) -> u64 {
        pcm_duration_ms(&self.buffer.lock())
    }

    /// Transcribe the current recording, syncing a minimal UI notice during Foundry's one-time
    /// GPU→CPU fallback.
    ///
    /// The return value carries the primary recovery token; every caller must pass it to the
    /// Coordinator's release scheduling, so a successful retranscription does not keep only the
    /// text and lose the model lifecycle information.
    pub(crate) async fn transcribe_with_fallback_notice(
        &self,
        audio_timeout: std::time::Duration,
        notices: FoundryFallbackNoticeCallback,
    ) -> Result<FoundryProviderTranscription> {
        let cancel_generation = self.cancel_generation.load(Ordering::SeqCst);
        let pcm = self.buffer.lock().clone();
        if pcm.is_empty() {
            return Ok(FoundryProviderTranscription {
                raw: RawTranscript {
                    text: String::new(),
                    duration_ms: 0,
                },
                used_cpu_fallback: false,
                primary_recovery: None,
            });
        }

        let result = self.transcribe_inner(&pcm, audio_timeout, notices).await;
        if self.cancel_generation.load(Ordering::SeqCst) != cancel_generation {
            anyhow::bail!("Foundry Local Whisper transcription cancelled");
        }
        if foundry_transcribe_attempt_consumes_buffer(&result) {
            self.buffer.lock().clear();
        }
        result
    }

    async fn transcribe_inner(
        &self,
        pcm: &[u8],
        audio_timeout: std::time::Duration,
        notices: FoundryFallbackNoticeCallback,
    ) -> Result<FoundryProviderTranscription> {
        let duration_ms = pcm_duration_ms(pcm);

        {
            let chunks = crate::asr::whisper::split_pcm_by_duration(
                pcm,
                Some(FOUNDRY_WHISPER_CHUNK_LIMIT_MS),
            );
            if chunks.len() > 1 {
                log::info!(
                    "[foundry-asr] splitting {:.2}s audio into {} chunks (limit={}ms)",
                    duration_ms as f64 / 1000.0,
                    chunks.len(),
                    FOUNDRY_WHISPER_CHUNK_LIMIT_MS
                );
            }

            // All temporary WAVs must outlive the single runtime call: on GPU failure the runtime
            // can then let the CPU retry the failed chunks and continue with the rest, keeping a
            // consistent execution path for the whole recording.
            let chunk_count = chunks.len();
            let owned_chunks: Vec<Vec<u8>> = chunks.into_iter().map(|c| c.to_vec()).collect();
            let wav_files = tokio::task::spawn_blocking(move || {
                owned_chunks
                    .iter()
                    .map(|chunk| TempWavFile::create(chunk))
                    .collect::<Result<Vec<_>>>()
            })
            .await
            .context("join temp WAV creation task")??;
            let audio_paths = wav_files
                .iter()
                .map(|wav_file| wav_file.path().to_path_buf())
                .collect::<Vec<_>>();
            let outcome = self
                .runtime
                .transcribe_audio_files(
                    self.route_epoch,
                    &self.model_alias,
                    &self.runtime_source,
                    self.language_hint(),
                    &audio_paths,
                    audio_timeout,
                    notices,
                )
                .await
                .with_context(|| {
                    format!(
                        "transcribe Foundry Local Whisper recording ({} chunks) with model {}",
                        chunk_count, self.model_alias
                    )
                })?;
            let texts = outcome
                .texts
                .iter()
                .map(|text| trim_transcript_text(text))
                .collect::<Vec<_>>();

            Ok(FoundryProviderTranscription {
                raw: RawTranscript {
                    text: crate::asr::whisper::join_transcript_chunks(&texts),
                    duration_ms,
                },
                used_cpu_fallback: outcome.used_cpu_fallback,
                primary_recovery: outcome.primary_recovery,
            })
        }
    }

    pub fn cancel(&self) {
        self.cancel_generation.fetch_add(1, Ordering::SeqCst);
        {
            // An old provider must not cancel a new route; the runtime also returns the exact CPU
            // lease for the current route, avoiding cross-session cancellation of the shared
            // prepare flag or wrongly unloading a new recording's temporary model.
            if let Some(cancelled_lease) =
                self.runtime.request_cancel_transcription(self.route_epoch)
            {
                let runtime = Arc::clone(&self.runtime);
                crate::executor().spawn(async move {
                    if let Err(error) = runtime
                        .release_temporary_cpu_fallback(cancelled_lease)
                        .await
                    {
                        log::warn!(
                            "[foundry-asr] cancel cleanup for temporary CPU fallback failed: {error:#}"
                        );
                    }
                });
            }
        }
        self.buffer.lock().clear();
    }
}

impl crate::recorder::AudioConsumer for FoundryLocalWhisperAsr {
    fn consume_pcm_chunk(&self, pcm: &[u8]) {
        if pcm.is_empty() {
            return;
        }
        let mut buffer = self.buffer.lock();
        let remaining = openless_core::ports::MAX_CAPTURED_PCM_BYTES.saturating_sub(buffer.len());
        let allowed = (remaining / 2) * 2;
        if allowed > 0 {
            buffer.extend_from_slice(&pcm[..pcm.len().min(allowed)]);
        }
    }
}

fn pcm_duration_ms(pcm: &[u8]) -> u64 {
    crate::asr::pcm::pcm_duration_ms(pcm)
}

fn wav_16k_mono_header(data_len: u32) -> [u8; 44] {
    let mut header = [0u8; 44];
    header[0..4].copy_from_slice(b"RIFF");
    header[4..8].copy_from_slice(&data_len.saturating_add(36).to_le_bytes());
    header[8..12].copy_from_slice(b"WAVE");
    header[12..16].copy_from_slice(b"fmt ");
    header[16..20].copy_from_slice(&16u32.to_le_bytes());
    header[20..22].copy_from_slice(&1u16.to_le_bytes());
    header[22..24].copy_from_slice(&1u16.to_le_bytes());
    header[24..28].copy_from_slice(&16_000u32.to_le_bytes());
    header[28..32].copy_from_slice(&32_000u32.to_le_bytes());
    header[32..34].copy_from_slice(&2u16.to_le_bytes());
    header[34..36].copy_from_slice(&16u16.to_le_bytes());
    header[36..40].copy_from_slice(b"data");
    header[40..44].copy_from_slice(&data_len.to_le_bytes());
    header
}

struct TempWavFile {
    path: PathBuf,
}

impl TempWavFile {
    fn create(pcm: &[u8]) -> Result<Self> {
        let dir = foundry_temp_dir();
        fs::create_dir_all(&dir).with_context(|| format!("create {}", dir.display()))?;
        let path = dir.join(format!("foundry-whisper-{}.wav", Uuid::new_v4()));
        // Stream 44-byte RIFF header + even-aligned PCM directly in chunks
        // instead of materializing intermediate Vec<i16> and whole-file WAV buffers.
        let even_len = (pcm.len() / 2) * 2;
        let data_len = u32::try_from(even_len).context("PCM chunk exceeds WAV 4 GiB limit")?;
        let header = wav_16k_mono_header(data_len);
        let mut file = OpenOptions::new()
            .write(true)
            .create_new(true)
            .open(&path)
            .with_context(|| format!("create {}", path.display()))?;

        let write_result = (|| -> std::io::Result<()> {
            file.write_all(&header)?;
            for chunk in pcm[..even_len].chunks(64 * 1024) {
                file.write_all(chunk)?;
            }
            Ok(())
        })();
        if let Err(err) = write_result {
            drop(file);
            remove_partial_temp_wav(&path);
            return Err(err).with_context(|| format!("write {}", path.display()));
        }
        if let Err(err) = file.sync_data() {
            drop(file);
            remove_partial_temp_wav(&path);
            return Err(err).with_context(|| format!("sync {}", path.display()));
        }

        Ok(Self { path })
    }

    fn path(&self) -> &Path {
        &self.path
    }
}

impl Drop for TempWavFile {
    fn drop(&mut self) {
        match fs::remove_file(&self.path) {
            Ok(()) => {}
            Err(err) if err.kind() == std::io::ErrorKind::NotFound => {}
            Err(err) => {
                log::warn!(
                    "[foundry-asr] 清理临时 WAV 失败 {}: {err}",
                    self.path.display()
                );
            }
        }
    }
}

fn remove_partial_temp_wav(path: &Path) {
    match fs::remove_file(path) {
        Ok(()) => {}
        Err(err) if err.kind() == std::io::ErrorKind::NotFound => {}
        Err(err) => {
            log::warn!(
                "[foundry-asr] 清理未完成的临时 WAV 失败 {}: {err}",
                path.display()
            );
        }
    }
}

fn foundry_temp_dir() -> PathBuf {
    std::env::temp_dir()
        .join(crate::build_identity::DIRECTORY)
        .join("foundry-local-asr")
}

fn normalize_language_hint(language_hint: Option<String>) -> Option<String> {
    language_hint
        .map(|hint| hint.trim().to_string())
        .filter(|hint| !hint.is_empty())
}

fn trim_transcript_text(text: &str) -> String {
    text.trim().to_string()
}

fn foundry_transcribe_attempt_consumes_buffer<T>(result: &Result<T>) -> bool {
    let _ = result;
    true
}
