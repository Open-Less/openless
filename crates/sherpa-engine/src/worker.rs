//! Process-isolated Sherpa-ONNX protocol, worker loop, and shared supervisor client.
//!
//! All blocking Sherpa-ONNX / ONNX Runtime C ABI calls execute inside the child
//! worker process launched via `openless_asr_supervisor`. `stdout` inside the
//! worker is reserved strictly for the supervisor framing protocol.

pub mod client;

use anyhow::{bail, ensure, Context, Result};
use openless_asr_supervisor::serve;
use openless_asr_supervisor::MAX_PCM_BYTES;
use openless_core::{LocalAsrTarget, SherpaModelFamily};
use serde::{Deserialize, Serialize};
#[cfg(any(target_os = "windows", target_os = "linux"))]
use std::collections::HashMap;
use std::path::{Path, PathBuf};
#[cfg(any(target_os = "windows", target_os = "linux"))]
use std::sync::Arc;
use std::time::Duration;

pub use client::{ClientError, LoadedModelSpec, SherpaWorkerClient};

/// Conservative single-request offline PCM cap kept well below [`MAX_PCM_BYTES`].
pub const MAX_OFFLINE_IPC_PCM_BYTES: usize = 120 * 1024 * 1024;
/// Fallback split duration (60 minutes = 115.2 MB @ 16 kHz mono s16le) when a
/// non-Qwen3 recording exceeds [`MAX_OFFLINE_IPC_PCM_BYTES`].
const MAX_OFFLINE_IPC_CHUNK_MS: u64 = 3_600_000;
/// Qwen3-ASR offline chunk duration limit in milliseconds (30 seconds).
pub const QWEN3_ASR_CHUNK_LIMIT_MS: u64 = 30_000;

/// Silent trailing context appended before online EOF on Linux (0.5 s @ 16 kHz).
pub const LINUX_ONLINE_TAIL_SAMPLES: usize = 8_000;
/// Silent trailing context appended before online EOF on Windows (0.66 s @ 16 kHz).
pub const WINDOWS_ONLINE_TAIL_SAMPLES: usize = 16_000 * 66 / 100;

/// Default timeouts for worker IPC operations.
pub const LOAD_TIMEOUT: Duration = Duration::from_secs(120);
pub const ONLINE_OPEN_TIMEOUT: Duration = Duration::from_secs(15);
pub const ONLINE_ACCEPT_TIMEOUT: Duration = Duration::from_secs(30);
pub const ONLINE_FLUSH_TIMEOUT: Duration = Duration::from_secs(30);
pub const ONLINE_CLOSE_TIMEOUT: Duration = Duration::from_secs(5);
pub const ONLINE_OPTION_TIMEOUT: Duration = Duration::from_secs(5);
/// Grace window given to an in-flight online chunk on cancel so a normal fast
/// decode can finish and release only its own `session_id` without killing
/// sibling sessions, while a permanently wedged C++ call is killed promptly.
pub const ONLINE_CANCEL_GRACE: Duration = Duration::from_millis(500);

#[cfg(any(target_os = "windows", target_os = "linux"))]
const MAX_ONLINE_SESSIONS: usize = 16;
#[cfg(any(target_os = "windows", target_os = "linux"))]
const MAX_ONLINE_TAIL_SAMPLES: usize = 16_000 * 5;

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum OnlineStreamMode {
    /// Emits incremental [`TokenEmission`] progress updates (Windows dictation & voice activation).
    Incremental,
    /// Emits cumulative joined transcript updates (Linux streaming dictation).
    Cumulative,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct TokenEmission {
    pub text: String,
    pub is_delta: bool,
    pub is_new_segment: bool,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(tag = "kind", rename_all = "snake_case")]
pub enum WorkerProgress {
    Token(TokenEmission),
    Cumulative { text: String },
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(tag = "op", rename_all = "snake_case")]
pub enum WorkerRequest {
    /// Verify & load the Sherpa runtime from `data_dir` and instantiate the
    /// recognizer from `model_dir` (idempotent when already loaded with the
    /// same model id, family, and directory).
    Load {
        data_dir: PathBuf,
        model_id: String,
        family: SherpaModelFamily,
        model_dir: PathBuf,
    },
    /// Drop the loaded recognizer and all open online sessions inside the worker.
    Unload,
    /// Decode one s16le 16 kHz mono PCM payload (passed in the binary frame).
    OfflineDecode {
        model_id: String,
        #[serde(default)]
        language_hint: Option<String>,
        #[serde(default)]
        options: Vec<(String, String)>,
    },
    /// One-shot decode of a complete s16le 16 kHz mono PCM payload using the
    /// loaded online recognizer (used by Linux verification / batch decode).
    OnlineDecodeOneshot {
        model_id: String,
        #[serde(default)]
        tail_samples: Option<usize>,
    },
    /// Open an isolated stateful online stream session identified by `session_id`.
    OnlineOpen {
        model_id: String,
        mode: OnlineStreamMode,
        tail_samples: usize,
        #[serde(default)]
        options: Vec<(String, String)>,
    },
    /// Feed a s16le 16 kHz mono PCM chunk (binary frame) into `session_id`.
    OnlineAccept { session_id: u64 },
    /// Pad trailing silence, mark EOF, drain, commit text, and replace the
    /// underlying online feature stream so subsequent speech starts cleanly.
    OnlineFlushSegment { session_id: u64 },
    /// Pad trailing silence, mark EOF, drain, remove `session_id`, and return
    /// the final accumulated transcript.
    OnlineFinish { session_id: u64 },
    /// Release `session_id` without finalizing (idempotent if already closed).
    OnlineClose { session_id: u64 },
    /// Set an option key/value on an active online stream.
    OnlineSetOption {
        session_id: u64,
        key: String,
        value: String,
    },
    /// Query whether an option key exists on an active online stream.
    OnlineHasOption { session_id: u64, key: String },
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(tag = "kind", rename_all = "snake_case")]
pub enum WorkerReply {
    Loaded { model_id: String, reused: bool },
    Unloaded,
    Transcript { text: String },
    OnlineOpened { session_id: u64 },
    OnlineUpdated { final_text: String, endpoint: bool },
    OnlineClosed,
    OptionSet,
    OptionValue { present: bool },
}

/// Entry point dispatched by the host binary when launched as the `"sherpa"`
/// local ASR worker process.
pub fn run_worker() -> i32 {
    let mut engine = WorkerEngine::new();
    serve::<WorkerRequest, WorkerReply>(move |request, pcm, progress| {
        engine.handle(request, pcm, &|event| progress.send(event))
    })
}

/// Splits canonical 16 kHz mono s16le PCM into offline decode chunks respecting
/// Qwen3's 30 s window and the worker binary frame limit.
pub fn offline_pcm_chunks<'a>(target: &LocalAsrTarget, pcm: &'a [u8]) -> Vec<&'a [u8]> {
    if target.sherpa_family() == Some(SherpaModelFamily::Qwen3Asr) {
        return openless_core::asr::whisper::split_pcm_by_duration(
            pcm,
            Some(QWEN3_ASR_CHUNK_LIMIT_MS),
        );
    }
    if pcm.len() > MAX_OFFLINE_IPC_PCM_BYTES {
        return openless_core::asr::whisper::split_pcm_by_duration(
            pcm,
            Some(MAX_OFFLINE_IPC_CHUNK_MS),
        );
    }
    vec![pcm]
}

/// Converts 16 kHz mono signed 16-bit little-endian PCM bytes into normalized
/// `f32` samples in `[-1.0, 1.0)`.
pub fn pcm_s16le_to_f32(pcm: &[u8]) -> Result<Vec<f32>> {
    ensure!(
        pcm.len().is_multiple_of(2),
        "PCM buffer length is not aligned to i16 samples"
    );
    Ok(pcm
        .as_chunks::<2>()
        .0
        .iter()
        .map(|&bytes| i16::from_le_bytes(bytes) as f32 / 32768.0)
        .collect())
}

/// Feeds bounded trailing silence followed by `input_finished` to terminate an
/// online streaming utterance segment.
pub fn finish_online_segment_input(
    tail_samples: usize,
    accept_tail: impl FnOnce(&[f32]),
    input_finished: impl FnOnce(),
) {
    static TAIL: [f32; WINDOWS_ONLINE_TAIL_SAMPLES] = [0.0; WINDOWS_ONLINE_TAIL_SAMPLES];
    if tail_samples > 0 {
        if tail_samples <= TAIL.len() {
            accept_tail(&TAIL[..tail_samples]);
        } else {
            let owned = vec![0.0; tail_samples];
            accept_tail(&owned);
        }
    }
    input_finished();
}

/// Appends a non-empty segment separated by a single space when needed.
pub fn append_segment(text: &mut String, segment: &str) {
    let segment = segment.trim();
    if segment.is_empty() {
        return;
    }
    if !text.is_empty() && !text.ends_with(char::is_whitespace) {
        text.push(' ');
    }
    text.push_str(segment);
}

#[cfg(any(test, target_os = "windows", target_os = "linux"))]
#[derive(Default)]
struct IncrementalAccumulator {
    committed_text: String,
    last_partial_text: String,
    last_emitted_text: String,
    pending_new_segment: bool,
}

#[cfg(any(test, target_os = "windows", target_os = "linux"))]
impl IncrementalAccumulator {
    fn observe(
        &mut self,
        raw_text: &str,
        is_endpoint: bool,
        allow_endpoint_reset: bool,
    ) -> (Option<TokenEmission>, bool) {
        let text = raw_text.trim();
        if text.is_empty() {
            return (None, false);
        }
        let emission = self.compute_delta(text);
        self.last_partial_text = text.to_string();
        if allow_endpoint_reset && is_endpoint {
            append_segment(&mut self.committed_text, text);
            self.last_partial_text.clear();
            self.last_emitted_text.clear();
            self.pending_new_segment = true;
            return (emission, true);
        }
        (emission, false)
    }

    fn compute_delta(&mut self, text: &str) -> Option<TokenEmission> {
        if text == self.last_emitted_text {
            return None;
        }
        let is_new_segment = self.pending_new_segment;
        let emission = if let Some(delta) = text.strip_prefix(&self.last_emitted_text) {
            (!delta.is_empty()).then(|| TokenEmission {
                text: delta.to_string(),
                is_delta: true,
                is_new_segment,
            })
        } else {
            Some(TokenEmission {
                text: text.to_string(),
                is_delta: false,
                is_new_segment,
            })
        };
        self.pending_new_segment = false;
        self.last_emitted_text = text.to_string();
        emission
    }

    fn commit_flushed_segment(&mut self) -> String {
        if !self.last_partial_text.is_empty() {
            append_segment(&mut self.committed_text, &self.last_partial_text);
        }
        self.last_partial_text.clear();
        self.last_emitted_text.clear();
        self.pending_new_segment = true;
        self.final_text()
    }

    fn final_text(&self) -> String {
        let mut text = self.committed_text.clone();
        if !self.last_partial_text.is_empty() {
            append_segment(&mut text, &self.last_partial_text);
        }
        text.trim().to_string()
    }
}

#[cfg(any(test, target_os = "windows", target_os = "linux"))]
#[derive(Default)]
struct CumulativeAccumulator {
    segments: Vec<String>,
    last_emitted: String,
}

#[cfg(any(test, target_os = "windows", target_os = "linux"))]
impl CumulativeAccumulator {
    fn observe(&mut self, latest: String, endpoint: bool) -> (String, bool) {
        let text = if endpoint {
            self.segments.push(latest);
            openless_core::asr::whisper::join_transcript_chunks(&self.segments)
        } else {
            self.segments.push(latest);
            let joined = openless_core::asr::whisper::join_transcript_chunks(&self.segments);
            self.segments.pop();
            joined
        };
        let changed = text != self.last_emitted;
        if changed {
            self.last_emitted = text.clone();
        }
        (text, changed)
    }

    fn finish(&mut self, latest: String) -> String {
        self.segments.push(latest);
        openless_core::asr::whisper::join_transcript_chunks(&self.segments)
    }
}

struct LoadedRecognizer {
    model_id: String,
    family: SherpaModelFamily,
    model_dir: PathBuf,
    kind: RecognizerKind,
}

enum RecognizerKind {
    Offline(crate::native::OfflineRecognizer),
    #[cfg(any(target_os = "windows", target_os = "linux"))]
    Online(Arc<crate::native::OnlineRecognizer>),
}

#[cfg(any(target_os = "windows", target_os = "linux"))]
enum OnlineAccumulator {
    Incremental(IncrementalAccumulator),
    Cumulative(CumulativeAccumulator),
}

#[cfg(any(target_os = "windows", target_os = "linux"))]
struct WorkerOnlineSession {
    recognizer: Arc<crate::native::OnlineRecognizer>,
    stream: crate::native::OnlineStream,
    tail_samples: usize,
    accumulator: OnlineAccumulator,
}

#[cfg(any(target_os = "windows", target_os = "linux"))]
impl WorkerOnlineSession {
    fn new(
        recognizer: Arc<crate::native::OnlineRecognizer>,
        mode: OnlineStreamMode,
        tail_samples: usize,
        options: &[(String, String)],
    ) -> Result<Self> {
        let stream = recognizer.create_stream()?;
        for (key, value) in options {
            stream.set_option(key, value);
        }
        let accumulator = match mode {
            OnlineStreamMode::Incremental => {
                OnlineAccumulator::Incremental(IncrementalAccumulator::default())
            }
            OnlineStreamMode::Cumulative => {
                OnlineAccumulator::Cumulative(CumulativeAccumulator::default())
            }
        };
        Ok(Self {
            recognizer,
            stream,
            tail_samples: tail_samples.min(MAX_ONLINE_TAIL_SAMPLES),
            accumulator,
        })
    }

    fn current_text(&self) -> String {
        match &self.accumulator {
            OnlineAccumulator::Incremental(acc) => acc.final_text(),
            OnlineAccumulator::Cumulative(acc) => acc.last_emitted.clone(),
        }
    }

    fn accept(
        &mut self,
        pcm: &[u8],
        emit: &dyn Fn(&WorkerProgress) -> Result<()>,
    ) -> Result<(String, bool)> {
        if pcm.is_empty() {
            return Ok((self.current_text(), false));
        }
        let samples = pcm_s16le_to_f32(pcm)?;
        self.stream.accept_waveform(16_000, &samples);
        match &mut self.accumulator {
            OnlineAccumulator::Incremental(acc) => {
                let mut endpoint_hit = false;
                while self.recognizer.is_ready(&self.stream) {
                    self.recognizer.decode(&self.stream);
                    if let Some(result) = self.recognizer.get_result(&self.stream) {
                        let is_ep = self.recognizer.is_endpoint(&self.stream);
                        let (emission, reset) = acc.observe(&result.text, is_ep, true);
                        if let Some(emission) = emission {
                            emit(&WorkerProgress::Token(emission))?;
                        }
                        if reset {
                            endpoint_hit = true;
                            self.recognizer.reset(&self.stream);
                        }
                    }
                }
                Ok((acc.final_text(), endpoint_hit))
            }
            OnlineAccumulator::Cumulative(acc) => {
                while self.recognizer.is_ready(&self.stream) {
                    self.recognizer.decode(&self.stream);
                }
                let latest = self
                    .recognizer
                    .get_result(&self.stream)
                    .map(|r| r.text)
                    .unwrap_or_default();
                let endpoint = self.recognizer.is_endpoint(&self.stream);
                let (text, changed) = acc.observe(latest, endpoint);
                if endpoint {
                    self.recognizer.reset(&self.stream);
                }
                if changed {
                    emit(&WorkerProgress::Cumulative { text: text.clone() })?;
                }
                Ok((text, endpoint))
            }
        }
    }

    fn flush_segment(&mut self, emit: &dyn Fn(&WorkerProgress) -> Result<()>) -> Result<String> {
        finish_online_segment_input(
            self.tail_samples,
            |tail| self.stream.accept_waveform(16_000, tail),
            || self.stream.input_finished(),
        );
        let text = match &mut self.accumulator {
            OnlineAccumulator::Incremental(acc) => {
                while self.recognizer.is_ready(&self.stream) {
                    self.recognizer.decode(&self.stream);
                    if let Some(result) = self.recognizer.get_result(&self.stream) {
                        let (emission, _) = acc.observe(&result.text, false, false);
                        if let Some(emission) = emission {
                            emit(&WorkerProgress::Token(emission))?;
                        }
                    }
                }
                if let Some(result) = self.recognizer.get_result(&self.stream) {
                    let (emission, _) = acc.observe(&result.text, false, false);
                    if let Some(emission) = emission {
                        emit(&WorkerProgress::Token(emission))?;
                    }
                }
                acc.commit_flushed_segment()
            }
            OnlineAccumulator::Cumulative(acc) => {
                while self.recognizer.is_ready(&self.stream) {
                    self.recognizer.decode(&self.stream);
                }
                let latest = self
                    .recognizer
                    .get_result(&self.stream)
                    .map(|r| r.text)
                    .unwrap_or_default();
                let (text, changed) = acc.observe(latest, true);
                if changed {
                    emit(&WorkerProgress::Cumulative { text: text.clone() })?;
                }
                text
            }
        };
        self.stream = self.recognizer.create_stream()?;
        Ok(text)
    }

    fn finish(mut self, emit: &dyn Fn(&WorkerProgress) -> Result<()>) -> Result<String> {
        finish_online_segment_input(
            self.tail_samples,
            |tail| self.stream.accept_waveform(16_000, tail),
            || self.stream.input_finished(),
        );
        match &mut self.accumulator {
            OnlineAccumulator::Incremental(acc) => {
                while self.recognizer.is_ready(&self.stream) {
                    self.recognizer.decode(&self.stream);
                    if let Some(result) = self.recognizer.get_result(&self.stream) {
                        let is_ep = self.recognizer.is_endpoint(&self.stream);
                        let (emission, reset) = acc.observe(&result.text, is_ep, true);
                        if let Some(emission) = emission {
                            emit(&WorkerProgress::Token(emission))?;
                        }
                        if reset {
                            self.recognizer.reset(&self.stream);
                        }
                    }
                }
                if let Some(result) = self.recognizer.get_result(&self.stream) {
                    let (emission, _) = acc.observe(&result.text, false, false);
                    if let Some(emission) = emission {
                        emit(&WorkerProgress::Token(emission))?;
                    }
                }
                Ok(acc.final_text())
            }
            OnlineAccumulator::Cumulative(acc) => {
                while self.recognizer.is_ready(&self.stream) {
                    self.recognizer.decode(&self.stream);
                }
                let latest = self
                    .recognizer
                    .get_result(&self.stream)
                    .map(|r| r.text)
                    .unwrap_or_default();
                Ok(acc.finish(latest))
            }
        }
    }
}

struct WorkerEngine {
    loaded_data_dir: Option<PathBuf>,
    loaded: Option<LoadedRecognizer>,
    #[cfg(any(target_os = "windows", target_os = "linux"))]
    online_sessions: HashMap<u64, WorkerOnlineSession>,
    #[cfg(any(target_os = "windows", target_os = "linux"))]
    next_session_id: u64,
}

impl WorkerEngine {
    fn new() -> Self {
        Self {
            loaded_data_dir: None,
            loaded: None,
            #[cfg(any(target_os = "windows", target_os = "linux"))]
            online_sessions: HashMap::new(),
            #[cfg(any(target_os = "windows", target_os = "linux"))]
            next_session_id: 1,
        }
    }

    fn ensure_runtime_loaded(&mut self, data_dir: &Path) -> Result<()> {
        if self.loaded_data_dir.as_deref() == Some(data_dir) && crate::native::loaded() {
            return Ok(());
        }
        crate::load_installed(data_dir)?;
        self.loaded_data_dir = Some(data_dir.to_path_buf());
        Ok(())
    }

    fn clear_loaded(&mut self) {
        #[cfg(any(target_os = "windows", target_os = "linux"))]
        self.online_sessions.clear();
        self.loaded = None;
    }

    fn handle(
        &mut self,
        request: WorkerRequest,
        pcm: Vec<u8>,
        emit: &dyn Fn(&WorkerProgress) -> Result<()>,
    ) -> Result<WorkerReply> {
        ensure!(
            pcm.len() <= MAX_PCM_BYTES,
            "PCM payload exceeds 128 MiB worker limit ({} bytes)",
            pcm.len()
        );
        match request {
            WorkerRequest::Load {
                data_dir,
                model_id,
                family,
                model_dir,
            } => {
                self.ensure_runtime_loaded(&data_dir)?;
                if let Some(loaded) = &self.loaded {
                    if loaded.model_id == model_id
                        && loaded.family == family
                        && loaded.model_dir == model_dir
                    {
                        return Ok(WorkerReply::Loaded {
                            model_id,
                            reused: true,
                        });
                    }
                }
                // Drop any previously loaded recognizer before allocating the next one
                // so peak RSS never holds two ONNX models simultaneously.
                self.clear_loaded();
                let kind = match family {
                    SherpaModelFamily::Zipformer => {
                        #[cfg(any(target_os = "windows", target_os = "linux"))]
                        {
                            RecognizerKind::Online(Arc::new(
                                crate::native::OnlineRecognizer::create(&model_dir)?,
                            ))
                        }
                        #[cfg(not(any(target_os = "windows", target_os = "linux")))]
                        {
                            bail!(
                                "Online Sherpa recognition is only supported on Linux and Windows"
                            );
                        }
                    }
                    offline_family => RecognizerKind::Offline(
                        crate::native::OfflineRecognizer::create(offline_family, &model_dir)?,
                    ),
                };
                self.loaded = Some(LoadedRecognizer {
                    model_id: model_id.clone(),
                    family,
                    model_dir,
                    kind,
                });
                Ok(WorkerReply::Loaded {
                    model_id,
                    reused: false,
                })
            }
            WorkerRequest::Unload => {
                self.clear_loaded();
                Ok(WorkerReply::Unloaded)
            }
            WorkerRequest::OfflineDecode {
                model_id,
                language_hint,
                options,
            } => {
                if pcm.is_empty() {
                    return Ok(WorkerReply::Transcript {
                        text: String::new(),
                    });
                }
                let samples = pcm_s16le_to_f32(&pcm)?;
                let loaded = self
                    .loaded
                    .as_ref()
                    .context("Sherpa offline model is not loaded")?;
                ensure!(
                    loaded.model_id == model_id,
                    "Sherpa offline model mismatch: expected {model_id}, loaded {}",
                    loaded.model_id
                );
                #[allow(clippy::infallible_destructuring_match)]
                let recognizer = match &loaded.kind {
                    RecognizerKind::Offline(recognizer) => recognizer,
                    #[cfg(any(target_os = "windows", target_os = "linux"))]
                    RecognizerKind::Online(_) => {
                        bail!("Sherpa model {model_id} is online-only; use streaming API");
                    }
                };
                let stream = recognizer.create_stream()?;
                #[cfg(any(target_os = "windows", target_os = "linux"))]
                {
                    if let Some(language) = language_hint
                        .as_deref()
                        .map(str::trim)
                        .filter(|s| !s.is_empty())
                    {
                        if stream.has_option("language") {
                            stream.set_option("language", language);
                        }
                    }
                    for (key, value) in &options {
                        stream.set_option(key, value);
                    }
                }
                #[cfg(not(any(target_os = "windows", target_os = "linux")))]
                let _ = (&language_hint, &options);
                stream.accept_waveform(16_000, &samples);
                recognizer.decode(&stream);
                let result = stream
                    .get_result()
                    .context("Sherpa returned no transcript")?;
                Ok(WorkerReply::Transcript { text: result.text })
            }
            WorkerRequest::OnlineDecodeOneshot {
                model_id,
                tail_samples,
            } => {
                #[cfg(any(target_os = "windows", target_os = "linux"))]
                {
                    if pcm.is_empty() {
                        return Ok(WorkerReply::Transcript {
                            text: String::new(),
                        });
                    }
                    let samples = pcm_s16le_to_f32(&pcm)?;
                    let loaded = self
                        .loaded
                        .as_ref()
                        .context("Sherpa online model is not loaded")?;
                    ensure!(
                        loaded.model_id == model_id,
                        "Sherpa online model mismatch: expected {model_id}, loaded {}",
                        loaded.model_id
                    );
                    let RecognizerKind::Online(recognizer) = &loaded.kind else {
                        bail!("Sherpa model {model_id} is not an online streaming model");
                    };
                    let stream = recognizer.create_stream()?;
                    stream.accept_waveform(16_000, &samples);
                    let tail = tail_samples
                        .unwrap_or(LINUX_ONLINE_TAIL_SAMPLES)
                        .min(MAX_ONLINE_TAIL_SAMPLES);
                    finish_online_segment_input(
                        tail,
                        |silence| stream.accept_waveform(16_000, silence),
                        || stream.input_finished(),
                    );
                    while recognizer.is_ready(&stream) {
                        recognizer.decode(&stream);
                    }
                    let result = recognizer
                        .get_result(&stream)
                        .context("Sherpa returned no transcript")?;
                    Ok(WorkerReply::Transcript { text: result.text })
                }
                #[cfg(not(any(target_os = "windows", target_os = "linux")))]
                {
                    let _ = (model_id, tail_samples, emit);
                    bail!("Online Sherpa recognition is only supported on Linux and Windows");
                }
            }
            WorkerRequest::OnlineOpen {
                model_id,
                mode,
                tail_samples,
                options,
            } => {
                #[cfg(any(target_os = "windows", target_os = "linux"))]
                {
                    ensure!(
                        self.online_sessions.len() < MAX_ONLINE_SESSIONS,
                        "Too many concurrent Sherpa online sessions"
                    );
                    let loaded = self
                        .loaded
                        .as_ref()
                        .context("Sherpa online model is not loaded")?;
                    ensure!(
                        loaded.model_id == model_id,
                        "Sherpa online model mismatch: expected {model_id}, loaded {}",
                        loaded.model_id
                    );
                    let RecognizerKind::Online(recognizer) = &loaded.kind else {
                        bail!("Sherpa model {model_id} is not an online streaming model");
                    };
                    let session = WorkerOnlineSession::new(
                        Arc::clone(recognizer),
                        mode,
                        tail_samples,
                        &options,
                    )?;
                    let session_id = self.next_session_id;
                    self.next_session_id = self.next_session_id.wrapping_add(1).max(1);
                    self.online_sessions.insert(session_id, session);
                    Ok(WorkerReply::OnlineOpened { session_id })
                }
                #[cfg(not(any(target_os = "windows", target_os = "linux")))]
                {
                    let _ = (model_id, mode, tail_samples, options);
                    bail!("Online Sherpa recognition is only supported on Linux and Windows");
                }
            }
            WorkerRequest::OnlineAccept { session_id } => {
                #[cfg(any(target_os = "windows", target_os = "linux"))]
                {
                    let session = self
                        .online_sessions
                        .get_mut(&session_id)
                        .with_context(|| format!("Unknown Sherpa online session {session_id}"))?;
                    let (final_text, endpoint) = session.accept(&pcm, emit)?;
                    Ok(WorkerReply::OnlineUpdated {
                        final_text,
                        endpoint,
                    })
                }
                #[cfg(not(any(target_os = "windows", target_os = "linux")))]
                {
                    let _ = (session_id, emit);
                    bail!("Online Sherpa recognition is only supported on Linux and Windows");
                }
            }
            WorkerRequest::OnlineFlushSegment { session_id } => {
                #[cfg(any(target_os = "windows", target_os = "linux"))]
                {
                    let session = self
                        .online_sessions
                        .get_mut(&session_id)
                        .with_context(|| format!("Unknown Sherpa online session {session_id}"))?;
                    let final_text = session.flush_segment(emit)?;
                    Ok(WorkerReply::OnlineUpdated {
                        final_text,
                        endpoint: true,
                    })
                }
                #[cfg(not(any(target_os = "windows", target_os = "linux")))]
                {
                    let _ = (session_id, emit);
                    bail!("Online Sherpa recognition is only supported on Linux and Windows");
                }
            }
            WorkerRequest::OnlineFinish { session_id } => {
                #[cfg(any(target_os = "windows", target_os = "linux"))]
                {
                    let session = self
                        .online_sessions
                        .remove(&session_id)
                        .with_context(|| format!("Unknown Sherpa online session {session_id}"))?;
                    let text = session.finish(emit)?;
                    Ok(WorkerReply::Transcript { text })
                }
                #[cfg(not(any(target_os = "windows", target_os = "linux")))]
                {
                    let _ = (session_id, emit);
                    bail!("Online Sherpa recognition is only supported on Linux and Windows");
                }
            }
            WorkerRequest::OnlineClose { session_id } => {
                #[cfg(any(target_os = "windows", target_os = "linux"))]
                {
                    self.online_sessions.remove(&session_id);
                    Ok(WorkerReply::OnlineClosed)
                }
                #[cfg(not(any(target_os = "windows", target_os = "linux")))]
                {
                    let _ = session_id;
                    Ok(WorkerReply::OnlineClosed)
                }
            }
            WorkerRequest::OnlineSetOption {
                session_id,
                key,
                value,
            } => {
                #[cfg(any(target_os = "windows", target_os = "linux"))]
                {
                    let session = self
                        .online_sessions
                        .get(&session_id)
                        .with_context(|| format!("Unknown Sherpa online session {session_id}"))?;
                    session.stream.set_option(&key, &value);
                    Ok(WorkerReply::OptionSet)
                }
                #[cfg(not(any(target_os = "windows", target_os = "linux")))]
                {
                    let _ = (session_id, key, value);
                    bail!("Online Sherpa recognition is only supported on Linux and Windows");
                }
            }
            WorkerRequest::OnlineHasOption { session_id, key } => {
                #[cfg(any(target_os = "windows", target_os = "linux"))]
                {
                    let session = self
                        .online_sessions
                        .get(&session_id)
                        .with_context(|| format!("Unknown Sherpa online session {session_id}"))?;
                    Ok(WorkerReply::OptionValue {
                        present: session.stream.has_option(&key),
                    })
                }
                #[cfg(not(any(target_os = "windows", target_os = "linux")))]
                {
                    let _ = (session_id, key);
                    bail!("Online Sherpa recognition is only supported on Linux and Windows");
                }
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use openless_core::LocalAsrRuntime;

    #[test]
    fn protocol_messages_round_trip_through_json() {
        let requests = [
            WorkerRequest::Load {
                data_dir: PathBuf::from("/tmp/data"),
                model_id: "sense-voice-small-zh".into(),
                family: SherpaModelFamily::SenseVoice,
                model_dir: PathBuf::from("/tmp/models/sense-voice-small-zh"),
            },
            WorkerRequest::Unload,
            WorkerRequest::OfflineDecode {
                model_id: "sense-voice-small-zh".into(),
                language_hint: Some("zh".into()),
                options: vec![("hotwords".into(), "OpenLess".into())],
            },
            WorkerRequest::OnlineDecodeOneshot {
                model_id: "zipformer-bilingual-zh-en-streaming".into(),
                tail_samples: Some(LINUX_ONLINE_TAIL_SAMPLES),
            },
            WorkerRequest::OnlineOpen {
                model_id: "zipformer-bilingual-zh-en-streaming".into(),
                mode: OnlineStreamMode::Incremental,
                tail_samples: WINDOWS_ONLINE_TAIL_SAMPLES,
                options: Vec::new(),
            },
            WorkerRequest::OnlineAccept { session_id: 7 },
            WorkerRequest::OnlineFlushSegment { session_id: 7 },
            WorkerRequest::OnlineFinish { session_id: 7 },
            WorkerRequest::OnlineClose { session_id: 7 },
            WorkerRequest::OnlineSetOption {
                session_id: 7,
                key: "openless-test-segment".into(),
                value: "first".into(),
            },
            WorkerRequest::OnlineHasOption {
                session_id: 7,
                key: "openless-test-segment".into(),
            },
        ];
        for request in requests {
            let encoded = serde_json::to_vec(&request).unwrap();
            let decoded: WorkerRequest = serde_json::from_slice(&encoded).unwrap();
            assert_eq!(decoded, request);
        }

        let replies = [
            WorkerReply::Loaded {
                model_id: "paraformer-zh".into(),
                reused: true,
            },
            WorkerReply::Unloaded,
            WorkerReply::Transcript {
                text: "hello".into(),
            },
            WorkerReply::OnlineOpened { session_id: 3 },
            WorkerReply::OnlineUpdated {
                final_text: "hello world".into(),
                endpoint: true,
            },
            WorkerReply::OnlineClosed,
            WorkerReply::OptionSet,
            WorkerReply::OptionValue { present: true },
        ];
        for reply in replies {
            let encoded = serde_json::to_vec(&reply).unwrap();
            let decoded: WorkerReply = serde_json::from_slice(&encoded).unwrap();
            assert_eq!(decoded, reply);
        }

        let progress = WorkerProgress::Token(TokenEmission {
            text: "你好".into(),
            is_delta: true,
            is_new_segment: false,
        });
        let value = serde_json::to_value(&progress).unwrap();
        let decoded: WorkerProgress = serde_json::from_value(value).unwrap();
        assert_eq!(decoded, progress);
    }

    #[test]
    fn offline_chunking_splits_qwen3_at_30s_and_keeps_regular_models_under_limit() {
        let qwen =
            LocalAsrTarget::parse(LocalAsrRuntime::SherpaOnnx, "qwen3-asr-0.6b-int8").unwrap();
        let pcm_65s = vec![0u8; 32_000 * 65];
        let qwen_chunks = offline_pcm_chunks(&qwen, &pcm_65s);
        assert_eq!(qwen_chunks.len(), 3);
        assert_eq!(qwen_chunks[0].len(), 32_000 * 30);
        assert_eq!(qwen_chunks[1].len(), 32_000 * 30);
        assert_eq!(qwen_chunks[2].len(), 32_000 * 5);

        let sense =
            LocalAsrTarget::parse(LocalAsrRuntime::SherpaOnnx, "sense-voice-small-zh").unwrap();
        assert_eq!(
            offline_pcm_chunks(&sense, &pcm_65s),
            vec![pcm_65s.as_slice()]
        );
    }

    #[test]
    fn incremental_accumulator_tracks_deltas_revisions_endpoints_and_flushes() {
        let mut acc = IncrementalAccumulator::default();
        let (e1, reset1) = acc.observe("hello", false, true);
        assert!(!reset1);
        assert_eq!(
            e1,
            Some(TokenEmission {
                text: "hello".into(),
                is_delta: true,
                is_new_segment: false,
            })
        );
        let (e2, reset2) = acc.observe("hello world", true, true);
        assert!(reset2);
        assert_eq!(
            e2,
            Some(TokenEmission {
                text: " world".into(),
                is_delta: true,
                is_new_segment: false,
            })
        );
        let (e3, reset3) = acc.observe("next", false, true);
        assert!(!reset3);
        assert_eq!(
            e3,
            Some(TokenEmission {
                text: "next".into(),
                is_delta: true,
                is_new_segment: true,
            })
        );
        // Non-prefix revision replaces the current segment text.
        let (e4, _) = acc.observe("neat", false, true);
        assert_eq!(
            e4,
            Some(TokenEmission {
                text: "neat".into(),
                is_delta: false,
                is_new_segment: false,
            })
        );
        assert_eq!(acc.commit_flushed_segment(), "hello world neat");
        let (e5, _) = acc.observe("again", false, true);
        assert_eq!(
            e5,
            Some(TokenEmission {
                text: "again".into(),
                is_delta: true,
                is_new_segment: true,
            })
        );
        assert_eq!(acc.final_text(), "hello world neat again");
    }

    #[test]
    fn cumulative_accumulator_joins_segments_across_endpoints() {
        let mut acc = CumulativeAccumulator::default();
        assert_eq!(acc.observe("你好".into(), false), ("你好".into(), true));
        assert_eq!(acc.observe("你好".into(), false), ("你好".into(), false));
        assert_eq!(
            acc.observe("你好世界".into(), true),
            ("你好世界".into(), true)
        );
        assert_eq!(
            acc.observe("test".into(), false),
            ("你好世界 test".into(), true)
        );
        assert_eq!(acc.finish("test ok".into()), "你好世界 test ok");
    }

    #[test]
    fn pcm_conversion_validates_alignment() {
        let samples = pcm_s16le_to_f32(&[0, 0, 0xff, 0x7f, 0x00, 0x80]).unwrap();
        assert_eq!(samples.len(), 3);
        assert_eq!(samples[0], 0.0);
        assert!(samples[1] > 0.99);
        assert_eq!(samples[2], -1.0);
        assert!(pcm_s16le_to_f32(&[0]).is_err());
    }

    #[test]
    fn worker_engine_validates_unloaded_state_and_idempotent_close() {
        let mut engine = WorkerEngine::new();
        let noop = |_: &WorkerProgress| Ok(());
        assert_eq!(
            engine
                .handle(WorkerRequest::Unload, Vec::new(), &noop)
                .unwrap(),
            WorkerReply::Unloaded
        );
        assert_eq!(
            engine
                .handle(
                    WorkerRequest::OnlineClose { session_id: 99 },
                    Vec::new(),
                    &noop
                )
                .unwrap(),
            WorkerReply::OnlineClosed
        );
        assert!(engine
            .handle(
                WorkerRequest::OfflineDecode {
                    model_id: "sense-voice-small-zh".into(),
                    language_hint: None,
                    options: Vec::new(),
                },
                vec![0, 0],
                &noop,
            )
            .is_err());
        assert!(engine
            .handle(
                WorkerRequest::OfflineDecode {
                    model_id: "sense-voice-small-zh".into(),
                    language_hint: None,
                    options: Vec::new(),
                },
                vec![0],
                &noop,
            )
            .is_err());
        assert!(engine
            .handle(
                WorkerRequest::OnlineAccept { session_id: 42 },
                vec![0, 0],
                &noop
            )
            .is_err());
    }
}
