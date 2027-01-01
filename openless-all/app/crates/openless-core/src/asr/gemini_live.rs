//! Real-time Gemini transcription, shared by Traditional and Smart dictation.

mod activity;
mod protocol;
mod session;
#[cfg(test)]
mod tests;
pub(crate) mod transport;

use std::collections::HashMap;
use std::sync::Arc;
use std::time::Duration;

use anyhow::{bail, Context, Result};
use parking_lot::Mutex;
use tokio::sync::{mpsc, oneshot, watch};

use super::gemini::TranscriptionMode;
use super::{AudioConsumer, RawTranscript};
use crate::config::TaskSpawner;
use crate::ports::TextStreamSink;

pub const MODEL: &str = "gemini-3.5-transcribe-live";
/// Drop-in successor of [`MODEL`]; same Live API setup shape.
pub const TRANSCRIBE_LIVE_1_MODEL: &str = "gemini-transcribe-live-1";
pub const MODELS: &[&str] = &[MODEL, TRANSCRIBE_LIVE_1_MODEL];

/// Whether `model` must use the Live WebSocket instead of batch Interactions.
pub fn is_live_model(model: &str) -> bool {
    MODELS.contains(&model.trim())
}
const CHUNK_BYTES: usize = 3_200;
pub(crate) const MAX_AUDIO_BYTES: usize = 32_000 * 600;
const QUEUE_FRAMES: usize = MAX_AUDIO_BYTES.div_ceil(CHUNK_BYTES);
const CONNECT_TIMEOUT: Duration = Duration::from_secs(15);
const FINISH_TIMEOUT: Duration = Duration::from_secs(15);
const WRITE_TIMEOUT: Duration = Duration::from_secs(5);

/// Per-recording credentials and structured transcription hints; never debug-log this value.
#[derive(Clone)]
pub struct GeminiLiveConfig {
    pub api_key: String,
    pub base_url: String,
    /// One of [`MODELS`]; blank falls back to [`MODEL`].
    pub model: String,
    pub languages: Vec<String>,
    pub hotwords: Vec<String>,
    pub mode: TranscriptionMode,
    pub extra_headers: HashMap<String, String>,
}

struct AudioState {
    sender: Option<mpsc::Sender<Vec<u8>>>,
    pending: Vec<u8>,
    bytes: usize,
}

/// Owns one recording. A single worker owns the socket, so cancellation drops both halves.
pub struct GeminiLiveASR {
    audio: Mutex<AudioState>,
    result: Mutex<Option<oneshot::Receiver<Result<String>>>>,
    shutdown: watch::Sender<Option<&'static str>>,
    confirmed: Arc<Mutex<String>>,
}

impl GeminiLiveASR {
    /// Finish setup before accepting audio. Dropping a pending handshake closes its socket.
    pub async fn connect(
        config: GeminiLiveConfig,
        partials: Arc<dyn TextStreamSink>,
        task_spawner: Arc<dyn TaskSpawner>,
    ) -> Result<Arc<Self>> {
        Self::connect_with_limits(config, partials, task_spawner, activity::Limits::DEFAULT).await
    }

    async fn connect_with_limits(
        config: GeminiLiveConfig,
        partials: Arc<dyn TextStreamSink>,
        task_spawner: Arc<dyn TaskSpawner>,
        limits: activity::Limits,
    ) -> Result<Arc<Self>> {
        if config.api_key.trim().is_empty() {
            bail!("Gemini Live API key is required");
        }
        let socket = tokio::time::timeout(CONNECT_TIMEOUT, session::connect(&config))
            .await
            .context("Gemini Live setup timed out")??;
        let (sender, receiver) = mpsc::channel(QUEUE_FRAMES);
        let (result_tx, result_rx) = oneshot::channel();
        let (shutdown, cancelled) = watch::channel(None);
        let confirmed = Arc::new(Mutex::new(String::new()));
        let provider = Arc::new(Self {
            audio: Mutex::new(AudioState {
                sender: Some(sender),
                pending: Vec::new(),
                bytes: 0,
            }),
            result: Mutex::new(Some(result_rx)),
            shutdown,
            confirmed: confirmed.clone(),
        });
        task_spawner.spawn(Box::pin(async move {
            let result = session::run(
                socket, config, receiver, cancelled, partials, confirmed, limits,
            )
            .await;
            let _ = result_tx.send(result);
        }));
        Ok(provider)
    }

    /// Dropping the sender after the tail ends the stream. Only original audio counts.
    pub async fn finish(&self) -> Result<RawTranscript> {
        let result = self
            .result
            .lock()
            .take()
            .context("Gemini Live session already finished")?;
        let _cleanup = CancelOnDrop(self.shutdown.clone());
        let duration_ms = {
            let mut audio = self.audio.lock();
            if let Some(sender) = audio.sender.take() {
                if !audio.pending.len().is_multiple_of(2) {
                    self.fail("Gemini Live audio ended with an incomplete PCM sample");
                } else {
                    let tail = std::mem::take(&mut audio.pending);
                    if !tail.is_empty() && sender.try_send(tail).is_err() {
                        self.fail("Gemini Live audio queue is unavailable");
                    }
                }
            }
            super::pcm::pcm_duration_ms_from_bytes(audio.bytes as u64)
        };
        let text = result
            .await
            .context("Gemini Live transcription worker stopped")??;
        Ok(RawTranscript { text, duration_ms })
    }

    /// Never include interim captions in a failed History entry.
    pub(crate) fn confirmed_text(&self) -> String {
        self.confirmed.lock().clone()
    }

    /// Cancellation is synchronous and also interrupts a blocked socket write.
    pub fn cancel(&self) {
        self.fail("Gemini Live transcription cancelled");
        let mut audio = self.audio.lock();
        audio.sender.take();
        audio.pending.clear();
    }

    fn fail(&self, reason: &'static str) {
        self.shutdown.send_if_modified(|current| {
            if current.is_some() {
                false
            } else {
                *current = Some(reason);
                true
            }
        });
    }
}

impl AudioConsumer for GeminiLiveASR {
    fn consume_pcm_chunk(&self, pcm: &[u8]) {
        let mut audio = self.audio.lock();
        let Some(sender) = audio.sender.clone() else {
            return;
        };
        if pcm.is_empty() || self.shutdown.borrow().is_some() {
            return;
        }
        if pcm.len() > MAX_AUDIO_BYTES.saturating_sub(audio.bytes) {
            self.fail("Gemini Live recordings are limited to 10 minutes");
            return;
        }
        audio.bytes += pcm.len();
        for chunk in pcm.chunks(CHUNK_BYTES) {
            audio.pending.extend_from_slice(chunk);
            if audio.pending.len() >= CHUNK_BYTES {
                let tail = audio.pending.split_off(CHUNK_BYTES);
                let frame = std::mem::replace(&mut audio.pending, tail);
                if sender.try_send(frame).is_err() {
                    self.fail(
                        "Gemini Live audio queue overflowed or disconnected; retry the recording",
                    );
                    return;
                }
            }
        }
    }
}

impl Drop for GeminiLiveASR {
    fn drop(&mut self) {
        self.fail("Gemini Live transcription cancelled");
    }
}

struct CancelOnDrop(watch::Sender<Option<&'static str>>);

impl Drop for CancelOnDrop {
    fn drop(&mut self) {
        self.0
            .send_replace(Some("Gemini Live transcription cancelled"));
    }
}
