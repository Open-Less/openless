//! Shared Sherpa-ONNX local ASR runtime (offline batch + online streaming).

use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicBool, AtomicU64, Ordering};
use std::sync::Arc;
use std::time::{Duration, Instant};

use anyhow::{Context, Result};
use parking_lot::Mutex;
use tokio::sync::Mutex as AsyncMutex;

use super::blocking_decode::run_serialized_decode;
use super::{
    SherpaNativeBackend, SherpaOfflineRecognizer, SherpaOnlineRecognizer, SherpaOnlineStream,
    SherpaPreparePhase, SherpaPrepareProgressPayload, SherpaRuntimeStatus, PROVIDER_ID,
};

const QWEN3_ASR_CHUNK_LIMIT_MS: u64 = 30_000;

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct SherpaTokenEmission {
    pub text: String,
    pub is_delta: bool,
    pub is_new_segment: bool,
}

struct LoadedOfflineModel<Off> {
    alias: String,
    recognizer: Arc<Off>,
    decode_gate: Arc<tokio::sync::Semaphore>,
}

impl<Off> Clone for LoadedOfflineModel<Off> {
    fn clone(&self) -> Self {
        Self {
            alias: self.alias.clone(),
            recognizer: Arc::clone(&self.recognizer),
            decode_gate: Arc::clone(&self.decode_gate),
        }
    }
}

/// Each segment owns its stream, while native calls on the shared recognizer
/// are serialized. Do not hold this executor for an entire session: a later
/// live segment may start before an earlier buffered segment enters `finish()`.
struct LoadedOnlineModel<On> {
    execution: Arc<Mutex<()>>,
    alias: String,
    recognizer: Arc<On>,
}

impl<On> Clone for LoadedOnlineModel<On> {
    fn clone(&self) -> Self {
        Self {
            execution: Arc::clone(&self.execution),
            alias: self.alias.clone(),
            recognizer: Arc::clone(&self.recognizer),
        }
    }
}

struct RuntimeState<Off, On> {
    offline_loaded: Option<LoadedOfflineModel<Off>>,
    online_loaded: Option<LoadedOnlineModel<On>>,
    diagnostics: RuntimeDiagnostics,
}

impl<Off, On> Default for RuntimeState<Off, On> {
    fn default() -> Self {
        Self {
            offline_loaded: None,
            online_loaded: None,
            diagnostics: RuntimeDiagnostics::default(),
        }
    }
}

#[derive(Clone, Default)]
struct RuntimeDiagnostics {
    last_prepare_ms: Option<u64>,
    last_transcribe_ms: Option<u64>,
    last_audio_ms: Option<u64>,
    last_error: Option<String>,
}

/// Cross-session singleton. The lifecycle is serialized by an `AsyncMutex` so `ensure_loaded` /
/// `release` never run concurrently.
pub struct SherpaOnnxRuntime<B: SherpaNativeBackend> {
    backend: Arc<B>,
    lifecycle: AsyncMutex<()>,
    cancel_prepare: AtomicBool,
    state: Mutex<RuntimeState<B::Offline, B::Online>>,
}

impl<B: SherpaNativeBackend + Default> Default for SherpaOnnxRuntime<B> {
    fn default() -> Self {
        Self::new()
    }
}

impl<B: SherpaNativeBackend + Default> SherpaOnnxRuntime<B> {
    pub fn new() -> Self {
        Self::with_backend(B::default())
    }
}

impl<B: SherpaNativeBackend> SherpaOnnxRuntime<B> {
    pub fn with_backend(backend: B) -> Self {
        Self {
            backend: Arc::new(backend),
            lifecycle: AsyncMutex::new(()),
            cancel_prepare: AtomicBool::new(false),
            state: Mutex::new(RuntimeState::default()),
        }
    }

    pub fn is_available(&self) -> bool {
        self.backend.is_available()
    }

    pub async fn status_snapshot(&self, active_model: &str) -> SherpaRuntimeStatus {
        let state = self.state.lock();
        let loaded_model_id = active_loaded_model_id(&state, active_model);
        let diagnostics = state.diagnostics.clone();
        SherpaRuntimeStatus {
            provider_id: PROVIDER_ID.into(),
            available: self.is_available(),
            runtime_ready: loaded_model_id.is_some(),
            active_model: active_model.to_string(),
            loaded_model_id,
            error: diagnostics.last_error.clone(),
            last_prepare_ms: diagnostics.last_prepare_ms,
            last_transcribe_ms: diagnostics.last_transcribe_ms,
            last_audio_ms: diagnostics.last_audio_ms,
            last_error: diagnostics.last_error,
        }
    }

    pub async fn ensure_loaded(&self, alias: &str, model_dir: &Path) -> Result<String> {
        self.ensure_loaded_with_progress(alias, model_dir.to_path_buf(), |_| {})
            .await
    }

    pub async fn ensure_loaded_with_progress<F>(
        &self,
        alias: &str,
        model_dir: PathBuf,
        progress: F,
    ) -> Result<String>
    where
        F: Fn(SherpaPrepareProgressPayload) + Send + Sync + 'static,
    {
        let started = Instant::now();
        let result = self
            .ensure_loaded_with_progress_inner(alias, model_dir, progress)
            .await;
        let elapsed_ms = started.elapsed().as_millis().min(u128::from(u64::MAX)) as u64;
        match &result {
            Ok(loaded_alias) => {
                log::info!(
                    "[sherpa-asr] prepare finished model={} elapsed_ms={}",
                    loaded_alias,
                    elapsed_ms
                );
                self.record_prepare_result(elapsed_ms, None);
            }
            Err(error) => {
                let message = format!("{error:#}");
                log::warn!(
                    "[sherpa-asr] prepare failed model={} elapsed_ms={} error={}",
                    alias,
                    elapsed_ms,
                    message
                );
                self.record_prepare_result(elapsed_ms, Some(message));
            }
        }
        result
    }

    async fn ensure_loaded_with_progress_inner<F>(
        &self,
        alias: &str,
        dir: PathBuf,
        progress: F,
    ) -> Result<String>
    where
        F: Fn(SherpaPrepareProgressPayload) + Send + Sync + 'static,
    {
        let _lifecycle = self.lifecycle.lock().await;
        self.cancel_prepare.store(false, Ordering::SeqCst);
        validate_alias(alias)?;
        if let Some(loaded_alias) = self.cached_loaded_alias(alias) {
            progress(SherpaPrepareProgressPayload::new(
                SherpaPreparePhase::Finished,
                alias,
                "Sherpa-Onnx model already loaded",
                Some(100.0),
                None,
            ));
            return Ok(loaded_alias);
        }
        self.check_prepare_cancelled()?;
        self.backend.prepare_engine().await?;
        self.check_prepare_cancelled()?;
        progress(SherpaPrepareProgressPayload::new(
            SherpaPreparePhase::Model,
            alias,
            "Sherpa-Onnx local model files",
            Some(100.0),
            None,
        ));
        self.check_prepare_cancelled()?;
        progress(SherpaPrepareProgressPayload::new(
            SherpaPreparePhase::Load,
            alias,
            "Load Sherpa-Onnx model",
            Some(0.0),
            None,
        ));
        let loaded = load_model(Arc::clone(&self.backend), alias, &dir).await?;
        self.check_prepare_cancelled()?;
        progress(SherpaPrepareProgressPayload::new(
            SherpaPreparePhase::Load,
            alias,
            "Load Sherpa-Onnx model",
            Some(100.0),
            None,
        ));
        match loaded {
            LoadedModel::Offline(loaded) => self.state.lock().offline_loaded = Some(loaded),
            LoadedModel::Online(loaded) => self.state.lock().online_loaded = Some(loaded),
        }
        progress(SherpaPrepareProgressPayload::new(
            SherpaPreparePhase::Finished,
            alias,
            "Sherpa-Onnx model ready",
            Some(100.0),
            None,
        ));
        Ok(alias.to_string())
    }

    pub async fn transcribe_pcm(
        &self,
        alias: &str,
        model_dir: &Path,
        pcm: &[u8],
        language_hint: Option<&str>,
        audio_timeout: Duration,
    ) -> Result<String> {
        if pcm.is_empty() {
            return Ok(String::new());
        }
        let target = sherpa_target(alias)?;
        if target.sherpa_execution_mode() != Some(crate::LocalAsrExecutionMode::Offline) {
            anyhow::bail!("sherpa-onnx model {alias} is online-only; use streaming API");
        }
        let audio_ms = pcm_duration_ms(pcm);
        let pcm_chunks = sherpa_offline_chunks(&target, pcm)
            .into_iter()
            .map(|chunk| chunk.to_vec())
            .collect::<Vec<_>>();
        let chunk_count = pcm_chunks.len();
        let loaded_alias = self.ensure_loaded(alias, model_dir).await?;
        let loaded = self
            .state
            .lock()
            .offline_loaded
            .clone()
            .filter(|loaded| loaded.alias == loaded_alias)
            .context("sherpa-onnx offline model not loaded")?;
        let started = Instant::now();
        let result = transcribe_loaded_model(
            loaded,
            pcm_chunks,
            language_hint.map(str::to_string),
            audio_timeout,
        )
        .await;
        let elapsed_ms = started.elapsed().as_millis().min(u128::from(u64::MAX)) as u64;
        match &result {
            Ok(text) => {
                log::info!(
                    "[sherpa-asr] transcribe finished model={} audio_ms={} chunks={} elapsed_ms={} text_chars={}",
                    alias,
                    audio_ms,
                    chunk_count,
                    elapsed_ms,
                    text.chars().count()
                );
                self.record_transcribe_result(audio_ms, elapsed_ms, None);
            }
            Err(error) => {
                let message = format!("{error:#}");
                log::warn!(
                    "[sherpa-asr] transcribe failed model={} audio_ms={} chunks={} elapsed_ms={} error={}",
                    alias,
                    audio_ms,
                    chunk_count,
                    elapsed_ms,
                    message
                );
                self.record_transcribe_result(audio_ms, elapsed_ms, Some(message));
            }
        }
        result
    }

    /// Create an independent online decoding session. The caller feeds it Recorder PCM chunks
    /// and calls `finish()` when recording stops to flush the final text.
    pub async fn create_online_session(
        &self,
        alias: &str,
        model_dir: &Path,
    ) -> Result<SherpaOnlineSession<B::Online>> {
        if sherpa_target(alias)?.sherpa_execution_mode()
            != Some(crate::LocalAsrExecutionMode::Online)
        {
            anyhow::bail!("sherpa-onnx model {alias} is not an online streaming model");
        }
        let loaded_alias = self.ensure_loaded(alias, model_dir).await?;
        let loaded = self
            .state
            .lock()
            .online_loaded
            .clone()
            .filter(|loaded| loaded.alias == loaded_alias)
            .context("sherpa-onnx online model not loaded")?;
        // A previous stream may still be draining native decode. Waiting for
        // its executor belongs on a worker, never on Core's async control lane.
        tokio::task::spawn_blocking(move || create_online_session_from_loaded(loaded))
            .await
            .context("sherpa-onnx online stream creation worker failed")?
    }

    pub fn request_cancel_prepare(&self) {
        self.cancel_prepare.store(true, Ordering::SeqCst);
    }

    #[doc(hidden)]
    pub fn cancel_prepare_requested(&self) -> bool {
        self.cancel_prepare.load(Ordering::SeqCst)
    }

    pub async fn release_now(&self) -> Result<()> {
        let _lifecycle = self.lifecycle.lock().await;
        let mut state = self.state.lock();
        state.offline_loaded = None;
        state.online_loaded = None;
        Ok(())
    }

    /// Auto teardown releases only instances still belonging to this use. The generation is
    /// re-checked inside the lifecycle lock so a timer waiting for old inference to finish can't
    /// clear a model the user just switched to or a new session just loaded.
    pub async fn release_if_generation(
        &self,
        generation: &AtomicU64,
        expected: u64,
    ) -> Result<bool> {
        let _lifecycle = self.lifecycle.lock().await;
        if generation.load(Ordering::Acquire) != expected {
            return Ok(false);
        }
        let mut state = self.state.lock();
        state.offline_loaded = None;
        state.online_loaded = None;
        Ok(true)
    }

    fn cached_loaded_alias(&self, alias: &str) -> Option<String> {
        let state = self.state.lock();
        if state
            .offline_loaded
            .as_ref()
            .filter(|loaded| loaded.alias == alias)
            .is_some()
        {
            return Some(alias.to_string());
        }
        if state
            .online_loaded
            .as_ref()
            .filter(|loaded| loaded.alias == alias)
            .is_some()
        {
            return Some(alias.to_string());
        }
        None
    }

    fn check_prepare_cancelled(&self) -> Result<()> {
        if self.cancel_prepare.load(Ordering::SeqCst) {
            anyhow::bail!("sherpa-onnx prepare cancelled");
        }
        Ok(())
    }

    fn record_prepare_result(&self, elapsed_ms: u64, error: Option<String>) {
        let mut state = self.state.lock();
        state.diagnostics.last_prepare_ms = Some(elapsed_ms);
        state.diagnostics.last_error = error;
    }

    fn record_transcribe_result(&self, audio_ms: u64, elapsed_ms: u64, error: Option<String>) {
        let mut state = self.state.lock();
        state.diagnostics.last_audio_ms = Some(audio_ms);
        state.diagnostics.last_transcribe_ms = Some(elapsed_ms);
        state.diagnostics.last_error = error;
    }

    pub fn record_streaming_result(
        &self,
        alias: &str,
        audio_ms: u64,
        elapsed_ms: u64,
        error: Option<String>,
    ) {
        match &error {
            Some(message) => log::warn!(
                "[sherpa-asr] streaming finished model={} audio_ms={} elapsed_ms={} error={}",
                alias,
                audio_ms,
                elapsed_ms,
                message
            ),
            None => log::info!(
                "[sherpa-asr] streaming finished model={} audio_ms={} elapsed_ms={}",
                alias,
                audio_ms,
                elapsed_ms
            ),
        }
        self.record_transcribe_result(audio_ms, elapsed_ms, error);
    }
}

fn active_loaded_model_id<Off, On>(
    state: &RuntimeState<Off, On>,
    active_model: &str,
) -> Option<String> {
    state
        .offline_loaded
        .as_ref()
        .filter(|loaded| loaded.alias == active_model)
        .map(|loaded| loaded.alias.clone())
        .or_else(|| {
            state
                .online_loaded
                .as_ref()
                .filter(|loaded| loaded.alias == active_model)
                .map(|loaded| loaded.alias.clone())
        })
}

fn validate_alias(alias: &str) -> Result<()> {
    sherpa_target(alias).map(|_| ())
}

fn sherpa_target(alias: &str) -> Result<crate::LocalAsrTarget> {
    crate::LocalAsrTarget::parse(crate::LocalAsrRuntime::SherpaOnnx, alias)
        .map_err(|error| anyhow::anyhow!(error.to_string()))
}

fn pcm_duration_ms(pcm: &[u8]) -> u64 {
    crate::asr::pcm::pcm_duration_ms(pcm)
}

fn sherpa_offline_chunks<'a>(target: &crate::LocalAsrTarget, pcm: &'a [u8]) -> Vec<&'a [u8]> {
    let limit = (target.sherpa_family() == Some(crate::SherpaModelFamily::Qwen3Asr))
        .then_some(QWEN3_ASR_CHUNK_LIMIT_MS);
    crate::asr::whisper::split_pcm_by_duration(pcm, limit)
}

enum LoadedModel<Off, On> {
    Offline(LoadedOfflineModel<Off>),
    Online(LoadedOnlineModel<On>),
}

async fn load_model<B: SherpaNativeBackend>(
    backend: Arc<B>,
    alias: &str,
    dir: &Path,
) -> Result<LoadedModel<B::Offline, B::Online>> {
    let alias = alias.to_string();
    let dir = dir.to_path_buf();
    tokio::task::spawn_blocking(move || {
        let target = sherpa_target(&alias)?;
        let family = target
            .sherpa_family()
            .with_context(|| format!("unknown sherpa-onnx model family: {alias}"))?;
        match target.sherpa_execution_mode() {
            Some(crate::LocalAsrExecutionMode::Offline) => {
                let recognizer = backend.create_offline(&alias, family, &dir)?;
                Ok(LoadedModel::Offline(LoadedOfflineModel {
                    alias,
                    recognizer: Arc::new(recognizer),
                    decode_gate: Arc::new(tokio::sync::Semaphore::new(1)),
                }))
            }
            Some(crate::LocalAsrExecutionMode::Online) => {
                let recognizer = backend.create_online(&alias, family, &dir)?;
                Ok(LoadedModel::Online(LoadedOnlineModel {
                    execution: Arc::new(Mutex::new(())),
                    alias,
                    recognizer: Arc::new(recognizer),
                }))
            }
            None => anyhow::bail!("unknown sherpa-onnx execution mode: {alias}"),
        }
    })
    .await
    .map_err(|e| anyhow::anyhow!("sherpa-onnx load join failed: {e:#}"))?
}

async fn transcribe_loaded_model<Off: SherpaOfflineRecognizer>(
    loaded: LoadedOfflineModel<Off>,
    pcm_chunks: Vec<Vec<u8>>,
    language_hint: Option<String>,
    audio_timeout: Duration,
) -> Result<String> {
    let model_alias = loaded.alias.clone();
    let chunk_count = pcm_chunks.len();
    let decode_model_alias = model_alias.clone();
    log::info!(
        "[sherpa-asr] native decode begin model={} chunks={}",
        model_alias,
        chunk_count
    );
    let result = run_serialized_decode(
        Arc::clone(&loaded.decode_gate),
        audio_timeout,
        move |cancelled| {
            let mut texts = Vec::with_capacity(pcm_chunks.len());
            for (chunk_index, pcm) in pcm_chunks.into_iter().enumerate() {
                if cancelled.load(Ordering::Acquire) {
                    anyhow::bail!("sherpa-onnx transcribe cancelled");
                }
                let chunk_number = chunk_index + 1;
                let chunk_audio_ms = pcm_duration_ms(&pcm);
                log::info!(
                    "[sherpa-asr] native decode chunk model={} chunk={}/{} audio_ms={} stage=chunk_begin",
                    decode_model_alias,
                    chunk_number,
                    chunk_count,
                    chunk_audio_ms
                );
                let samples = pcm_s16le_to_f32(&pcm)?;
                log::info!(
                    "[sherpa-asr] native decode chunk model={} chunk={}/{} samples={} stage=decode_begin",
                    decode_model_alias,
                    chunk_number,
                    chunk_count,
                    samples.len()
                );
                let text = loaded
                    .recognizer
                    .decode_samples(&samples, language_hint.as_deref())?;
                log::info!(
                    "[sherpa-asr] native decode chunk model={} chunk={}/{} text_chars={} stage=result_received",
                    decode_model_alias,
                    chunk_number,
                    chunk_count,
                    text.chars().count()
                );
                texts.push(text);
            }
            let text = crate::asr::whisper::join_transcript_chunks(&texts);
            log::info!(
                "[sherpa-asr] native decode complete model={} chunks={} text_chars={}",
                decode_model_alias,
                chunk_count,
                text.chars().count()
            );
            Ok(text)
        },
    )
    .await;
    match &result {
        Ok(text) => log::info!(
            "[sherpa-asr] native decode returned model={} text_chars={}",
            model_alias,
            text.chars().count()
        ),
        Err(error) => log::warn!(
            "[sherpa-asr] native decode failed model={} error={:#}",
            model_alias,
            error
        ),
    }
    result
}

pub struct SherpaOnlineSession<O: SherpaOnlineRecognizer> {
    execution: Arc<Mutex<()>>,
    alias: String,
    recognizer: Arc<O>,
    stream: Option<O::Stream>,
    committed_text: String,
    last_partial_text: String,
    last_emitted_text: String,
    pending_new_segment: bool,
}

impl<O: SherpaOnlineRecognizer> Drop for SherpaOnlineSession<O> {
    fn drop(&mut self) {
        let _execution = self.execution.lock();
        // Destroy the stream while this recognizer is still exclusively held.
        self.stream.take();
    }
}

impl<O: SherpaOnlineRecognizer> SherpaOnlineSession<O> {
    pub fn stream(&self) -> &O::Stream {
        self.stream
            .as_ref()
            .expect("online stream lives until session drop")
    }

    pub fn alias(&self) -> &str {
        &self.alias
    }

    pub fn accept_pcm_chunk<F>(&mut self, pcm: &[u8], on_token: &F) -> Result<()>
    where
        F: Fn(&SherpaTokenEmission),
    {
        if pcm.is_empty() {
            return Ok(());
        }
        let execution = Arc::clone(&self.execution);
        let _execution = execution.lock();
        let samples = pcm_s16le_to_f32(pcm)?;
        self.accept_samples(&samples, on_token)
    }

    pub fn finish<F>(&mut self, on_token: &F) -> Result<String>
    where
        F: Fn(&SherpaTokenEmission),
    {
        let execution = Arc::clone(&self.execution);
        let _execution = execution.lock();
        self.finish_inner(on_token)
    }

    /// Flush the current VAD segment while keeping this online session alive for
    /// the next speech segment.
    pub fn flush_segment<F>(&mut self, on_token: &F) -> Result<()>
    where
        F: Fn(&SherpaTokenEmission),
    {
        let execution = Arc::clone(&self.execution);
        let _execution = execution.lock();
        self.flush_segment_inner(on_token)
    }

    pub fn final_text(&self) -> String {
        let mut text = self.committed_text.clone();
        if !self.last_partial_text.is_empty() {
            append_segment(&mut text, &self.last_partial_text);
        }
        text.trim().to_string()
    }

    fn accept_samples<F>(&mut self, samples: &[f32], on_token: &F) -> Result<()>
    where
        F: Fn(&SherpaTokenEmission),
    {
        self.stream().accept_waveform(16_000, samples);
        self.drain_ready(on_token);
        Ok(())
    }

    fn finish_inner<F>(&mut self, on_token: &F) -> Result<String>
    where
        F: Fn(&SherpaTokenEmission),
    {
        finish_online_segment_input(
            |tail| self.stream().accept_waveform(16_000, tail),
            || self.stream().input_finished(),
        );
        self.drain_ready(on_token);
        self.capture_result(on_token, false);
        Ok(self.final_text())
    }

    fn flush_segment_inner<F>(&mut self, on_token: &F) -> Result<()>
    where
        F: Fn(&SherpaTokenEmission),
    {
        finish_online_segment_input(
            |tail| self.stream().accept_waveform(16_000, tail),
            || self.stream().input_finished(),
        );
        self.drain_ready_without_endpoint_reset(on_token);
        self.capture_result(on_token, false);
        if !self.last_partial_text.is_empty() {
            append_segment(&mut self.committed_text, &self.last_partial_text);
        }
        self.last_partial_text.clear();
        self.last_emitted_text.clear();
        self.pending_new_segment = true;
        // EOF also closes feature extraction; recognizer reset only resets decoding.
        self.stream = Some(self.recognizer.create_stream()?);
        Ok(())
    }

    fn drain_ready<F>(&mut self, on_token: &F)
    where
        F: Fn(&SherpaTokenEmission),
    {
        while self.recognizer.is_ready(self.stream()) {
            self.recognizer.decode(self.stream());
            self.capture_result(on_token, true);
        }
    }

    fn drain_ready_without_endpoint_reset<F>(&mut self, on_token: &F)
    where
        F: Fn(&SherpaTokenEmission),
    {
        while self.recognizer.is_ready(self.stream()) {
            self.recognizer.decode(self.stream());
            self.capture_result(on_token, false);
        }
    }

    fn capture_result<F>(&mut self, on_token: &F, allow_endpoint_reset: bool)
    where
        F: Fn(&SherpaTokenEmission),
    {
        let Some(raw) = self.recognizer.get_result_text(self.stream()) else {
            return;
        };
        let text = raw.trim().to_string();
        if text.is_empty() {
            return;
        }
        self.emit_delta(&text, on_token);
        self.last_partial_text = text.clone();
        if allow_endpoint_reset && self.recognizer.is_endpoint(self.stream()) {
            append_segment(&mut self.committed_text, &text);
            self.last_partial_text.clear();
            self.last_emitted_text.clear();
            self.pending_new_segment = true;
            self.recognizer.reset(self.stream());
        }
    }

    fn emit_delta<F>(&mut self, text: &str, on_token: &F)
    where
        F: Fn(&SherpaTokenEmission),
    {
        if text == self.last_emitted_text {
            return;
        }
        let is_new_segment = self.pending_new_segment;
        if let Some(delta) = text.strip_prefix(&self.last_emitted_text) {
            if !delta.is_empty() {
                on_token(&SherpaTokenEmission {
                    text: delta.to_string(),
                    is_delta: true,
                    is_new_segment,
                });
            }
        } else {
            on_token(&SherpaTokenEmission {
                text: text.to_string(),
                is_delta: false,
                is_new_segment,
            });
        }
        self.pending_new_segment = false;
        self.last_emitted_text = text.to_string();
    }
}

// Sherpa 1.13's online-decode-files.py supplies 0.66 s of zero samples before
// input_finished(): marking EOF alone does not provide the model's trailing context.
// This is bounded model input, not a wall-clock wait or continuous idle inference.
fn finish_online_segment_input(accept_tail: impl FnOnce(&[f32]), input_finished: impl FnOnce()) {
    static TAIL: [f32; 16_000 * 66 / 100] = [0.0; 16_000 * 66 / 100];
    accept_tail(&TAIL);
    input_finished();
}

fn append_segment(text: &mut String, segment: &str) {
    let segment = segment.trim();
    if segment.is_empty() {
        return;
    }
    if !text.is_empty() && !text.ends_with(char::is_whitespace) {
        text.push(' ');
    }
    text.push_str(segment);
}

fn create_online_session_from_loaded<O: SherpaOnlineRecognizer>(
    loaded: LoadedOnlineModel<O>,
) -> Result<SherpaOnlineSession<O>> {
    let _execution = loaded.execution.lock();
    let stream = loaded.recognizer.create_stream()?;
    Ok(SherpaOnlineSession {
        execution: Arc::clone(&loaded.execution),
        alias: loaded.alias,
        recognizer: loaded.recognizer,
        stream: Some(stream),
        committed_text: String::new(),
        last_partial_text: String::new(),
        last_emitted_text: String::new(),
        pending_new_segment: false,
    })
}

fn pcm_s16le_to_f32(pcm: &[u8]) -> Result<Vec<f32>> {
    if !pcm.len().is_multiple_of(2) {
        anyhow::bail!("PCM buffer length is not aligned to i16 samples");
    }
    Ok(pcm
        .as_chunks::<2>()
        .0
        .iter()
        .map(|&bytes| i16::from_le_bytes(bytes) as f32 / 32768.0)
        .collect())
}

#[cfg(test)]
pub(crate) mod test_backend {
    use super::*;
    use std::collections::HashMap;
    use std::sync::atomic::AtomicUsize;

    #[derive(Default)]
    pub(crate) struct FakeOfflineRecognizer {
        pub(crate) calls: AtomicUsize,
    }

    impl SherpaOfflineRecognizer for FakeOfflineRecognizer {
        fn decode_samples(&self, samples: &[f32], language_hint: Option<&str>) -> Result<String> {
            let idx = self.calls.fetch_add(1, Ordering::SeqCst) + 1;
            let lang = language_hint.unwrap_or("auto");
            Ok(format!("chunk-{idx}-samples-{}-lang-{lang}", samples.len()))
        }
    }

    #[derive(Default)]
    pub(crate) struct FakeOnlineStream {
        pub(crate) state: Mutex<FakeStreamState>,
    }

    #[derive(Default)]
    pub(crate) struct FakeStreamState {
        pub(crate) samples: usize,
        pub(crate) finished: bool,
        pub(crate) pending_decode: bool,
        pub(crate) text: String,
        pub(crate) options: HashMap<String, String>,
    }

    impl SherpaOnlineStream for FakeOnlineStream {
        fn accept_waveform(&self, _sample_rate: i32, samples: &[f32]) {
            let mut state = self.state.lock();
            state.samples += samples.len();
            if !samples.is_empty() && !state.finished {
                state.pending_decode = true;
            }
        }

        fn input_finished(&self) {
            let mut state = self.state.lock();
            state.finished = true;
            state.pending_decode = true;
        }

        fn has_option(&self, key: &str) -> bool {
            self.state.lock().options.contains_key(key)
        }

        fn set_option(&self, key: &str, value: &str) {
            self.state
                .lock()
                .options
                .insert(key.to_string(), value.to_string());
        }
    }

    #[derive(Default)]
    pub(crate) struct FakeOnlineRecognizer;

    impl SherpaOnlineRecognizer for FakeOnlineRecognizer {
        type Stream = FakeOnlineStream;

        fn create_stream(self: &Arc<Self>) -> Result<Self::Stream> {
            Ok(FakeOnlineStream::default())
        }

        fn is_ready(&self, stream: &Self::Stream) -> bool {
            stream.state.lock().pending_decode
        }

        fn decode(&self, stream: &Self::Stream) {
            let mut state = stream.state.lock();
            state.pending_decode = false;
            if state.samples > 0 {
                state.text = if state.finished {
                    "hello world".into()
                } else {
                    "hello".into()
                };
            }
        }

        fn get_result_text(&self, stream: &Self::Stream) -> Option<String> {
            let text = stream.state.lock().text.clone();
            (!text.is_empty()).then_some(text)
        }

        fn is_endpoint(&self, _stream: &Self::Stream) -> bool {
            false
        }

        fn reset(&self, stream: &Self::Stream) {
            stream.state.lock().text.clear();
        }
    }

    #[derive(Default)]
    pub(crate) struct FakeSherpaBackend {
        pub(crate) available: bool,
    }

    impl FakeSherpaBackend {
        pub(crate) fn available() -> Self {
            Self { available: true }
        }
    }

    impl SherpaNativeBackend for FakeSherpaBackend {
        type Offline = FakeOfflineRecognizer;
        type Online = FakeOnlineRecognizer;

        fn is_available(&self) -> bool {
            self.available
        }

        fn create_offline(
            &self,
            _alias: &str,
            _family: crate::SherpaModelFamily,
            _dir: &Path,
        ) -> Result<Self::Offline> {
            if !self.available {
                anyhow::bail!("backend unavailable");
            }
            Ok(FakeOfflineRecognizer::default())
        }

        fn create_online(
            &self,
            _alias: &str,
            _family: crate::SherpaModelFamily,
            _dir: &Path,
        ) -> Result<Self::Online> {
            if !self.available {
                anyhow::bail!("backend unavailable");
            }
            Ok(FakeOnlineRecognizer)
        }
    }
}

#[cfg(test)]
mod tests {
    use super::test_backend::*;
    use super::*;

    #[test]
    fn online_operations_share_the_cached_recognizer_executor_without_pinning_a_session() {
        let loaded = LoadedOnlineModel {
            execution: Arc::new(Mutex::new(())),
            alias: "zipformer-bilingual-zh-en-streaming".into(),
            recognizer: Arc::new(FakeOnlineRecognizer),
        };
        let mut first = create_online_session_from_loaded(loaded.clone()).unwrap();
        let second = create_online_session_from_loaded(loaded.clone()).unwrap();
        assert!(Arc::ptr_eq(&first.execution, &second.execution));
        for operation in ["pcm", "flush", "finish"] {
            let mut second = create_online_session_from_loaded(loaded.clone()).unwrap();
            let guard = first.execution.lock();
            let (entered_tx, entered_rx) = std::sync::mpsc::channel();
            let (done_tx, done_rx) = std::sync::mpsc::channel();
            let worker = std::thread::spawn(move || {
                entered_tx.send(()).unwrap();
                match operation {
                    "pcm" => second.accept_pcm_chunk(&[1, 0], &|_| {}).unwrap(),
                    "flush" => second.flush_segment(&|_| {}).unwrap(),
                    "finish" => {
                        second.finish(&|_| {}).unwrap();
                    }
                    _ => unreachable!(),
                }
                done_tx.send(()).unwrap();
            });
            entered_rx.recv_timeout(Duration::from_secs(2)).unwrap();
            assert!(
                done_rx.recv_timeout(Duration::from_millis(20)).is_err(),
                "{operation} entered a busy recognizer"
            );
            drop(guard);
            done_rx.recv_timeout(Duration::from_secs(2)).unwrap();
            worker.join().unwrap();
        }
        first.last_partial_text = "first".into();
        assert!(second.final_text().is_empty());
        assert_eq!(first.final_text(), "first");
    }

    #[tokio::test]
    async fn release_generation_is_rechecked_after_waiting_for_native_lifecycle() {
        let runtime = SherpaOnnxRuntime::with_backend(FakeSherpaBackend::available());
        let generation = AtomicU64::new(1);
        let guard = runtime.lifecycle.lock().await;
        let release = runtime.release_if_generation(&generation, 1);
        tokio::pin!(release);
        assert!(
            tokio::time::timeout(Duration::from_millis(1), &mut release)
                .await
                .is_err()
        );
        generation.store(2, Ordering::Release);
        drop(guard);
        assert!(
            !release.await.unwrap(),
            "stale cleanup must leave the newly-owned runtime intact"
        );
        assert!(runtime.release_if_generation(&generation, 2).await.unwrap());
    }

    #[tokio::test]
    async fn new_runtime_reports_offline_batch_status_shape() {
        let runtime = SherpaOnnxRuntime::with_backend(FakeSherpaBackend::available());
        let status = runtime.status_snapshot("sense-voice-small-zh").await;

        assert_eq!(status.provider_id, PROVIDER_ID);
        assert!(status.available);
        assert!(!status.runtime_ready);
        assert_eq!(status.active_model, "sense-voice-small-zh");
        assert_eq!(status.loaded_model_id, None);
        assert_eq!(status.error, None);
        assert_eq!(status.last_prepare_ms, None);
        assert_eq!(status.last_transcribe_ms, None);
        assert_eq!(status.last_audio_ms, None);
        assert_eq!(status.last_error, None);
    }

    #[tokio::test]
    async fn status_snapshot_only_marks_active_model_ready() {
        let runtime = SherpaOnnxRuntime::with_backend(FakeSherpaBackend::available());
        runtime
            .ensure_loaded("sense-voice-small-zh", Path::new("unused"))
            .await
            .unwrap();

        let active = runtime.status_snapshot("sense-voice-small-zh").await;
        let inactive = runtime.status_snapshot("paraformer-zh").await;

        assert!(active.runtime_ready);
        assert_eq!(
            active.loaded_model_id.as_deref(),
            Some("sense-voice-small-zh")
        );
        assert!(!inactive.runtime_ready);
        assert_eq!(inactive.loaded_model_id, None);
    }

    #[tokio::test]
    async fn ensure_loaded_rejects_unknown_alias() {
        let runtime = SherpaOnnxRuntime::with_backend(FakeSherpaBackend::available());
        let result = runtime
            .ensure_loaded("unknown-sherpa-model", Path::new("unused"))
            .await;
        assert!(result.is_err());
        let status = runtime.status_snapshot("sense-voice-small-zh").await;
        assert!(status.last_prepare_ms.is_some());
        assert!(status
            .last_error
            .as_deref()
            .unwrap_or_default()
            .contains("unknown-sherpa-model"));
        assert_eq!(status.error, status.last_error);
    }

    #[tokio::test]
    async fn status_snapshot_reports_runtime_diagnostics() {
        let runtime = SherpaOnnxRuntime::with_backend(FakeSherpaBackend::available());
        runtime.record_prepare_result(12, None);
        runtime.record_transcribe_result(1_250, 34, Some("decode failed".into()));

        let status = runtime.status_snapshot("paraformer-zh").await;

        assert_eq!(status.last_prepare_ms, Some(12));
        assert_eq!(status.last_audio_ms, Some(1_250));
        assert_eq!(status.last_transcribe_ms, Some(34));
        assert_eq!(status.error.as_deref(), Some("decode failed"));
        assert_eq!(status.last_error.as_deref(), Some("decode failed"));
    }

    #[test]
    fn request_cancel_prepare_marks_runtime_cancelled() {
        let runtime = SherpaOnnxRuntime::with_backend(FakeSherpaBackend::available());
        assert!(!runtime.cancel_prepare_requested());
        runtime.request_cancel_prepare();
        assert!(runtime.cancel_prepare_requested());
    }

    #[tokio::test]
    async fn release_now_clears_loaded_model() {
        let runtime = SherpaOnnxRuntime::with_backend(FakeSherpaBackend::available());
        runtime
            .ensure_loaded("sense-voice-small-zh", Path::new("unused"))
            .await
            .unwrap();
        runtime
            .ensure_loaded("zipformer-bilingual-zh-en-streaming", Path::new("unused"))
            .await
            .unwrap();
        runtime.release_now().await.unwrap();

        let status = runtime.status_snapshot("paraformer-zh").await;
        assert!(!status.runtime_ready);
        assert_eq!(status.loaded_model_id, None);
        assert!(runtime.state.lock().offline_loaded.is_none());
        assert!(runtime.state.lock().online_loaded.is_none());
    }

    #[tokio::test]
    async fn transcribe_pcm_returns_empty_for_empty_input() {
        let runtime = SherpaOnnxRuntime::with_backend(FakeSherpaBackend::available());
        let text = runtime
            .transcribe_pcm(
                "sense-voice-small-zh",
                Path::new("unused"),
                &[],
                Some("zh"),
                Duration::from_secs(5),
            )
            .await
            .unwrap();
        assert!(text.is_empty());
    }

    #[tokio::test]
    async fn transcribe_pcm_rejects_online_model_alias() {
        let runtime = SherpaOnnxRuntime::with_backend(FakeSherpaBackend::available());
        let result = runtime
            .transcribe_pcm(
                "zipformer-bilingual-zh-en-streaming",
                Path::new("unused"),
                &[0, 0],
                None,
                Duration::from_secs(5),
            )
            .await;

        assert!(result.is_err());
        assert!(format!("{:#}", result.unwrap_err()).contains("online-only"));
    }

    #[tokio::test]
    async fn online_session_flush_replaces_stream_and_accumulates_segments() {
        let runtime = SherpaOnnxRuntime::with_backend(FakeSherpaBackend::available());
        let mut session = runtime
            .create_online_session("zipformer-bilingual-zh-en-streaming", Path::new("unused"))
            .await
            .unwrap();
        session.stream().set_option("openless-test-segment", "first");
        let emissions = Mutex::new(Vec::new());
        let on_token = |emission: &SherpaTokenEmission| {
            emissions.lock().push(emission.clone());
        };
        session.accept_pcm_chunk(&[1, 0, 2, 0], &on_token).unwrap();
        session.flush_segment(&on_token).unwrap();
        assert!(!session.stream().has_option("openless-test-segment"));
        session.accept_pcm_chunk(&[1, 0, 2, 0], &on_token).unwrap();
        let final_text = session.finish(&on_token).unwrap();
        assert_eq!(final_text, "hello world hello world");
        let emissions = emissions.lock();
        assert!(emissions.iter().any(|e| e.is_new_segment));
    }

    #[test]
    fn only_qwen3_offline_audio_is_split_at_thirty_seconds() {
        let qwen = sherpa_target("qwen3-asr-0.6b-int8").unwrap();
        let thirty_seconds = vec![0; 32_000 * 30];
        assert_eq!(
            sherpa_offline_chunks(&qwen, &thirty_seconds),
            vec![thirty_seconds.as_slice()]
        );

        let pcm = vec![0; 32_000 * 65];
        let chunks = sherpa_offline_chunks(&qwen, &pcm);
        assert_eq!(chunks.len(), 3);
        assert_eq!(chunks[0].len(), 32_000 * 30);
        assert_eq!(chunks[1].len(), 32_000 * 30);
        assert_eq!(chunks[2].len(), 32_000 * 5);

        let sense_voice = sherpa_target("sense-voice-small-zh").unwrap();
        assert_eq!(
            sherpa_offline_chunks(&sense_voice, &pcm),
            vec![pcm.as_slice()]
        );
    }

    #[tokio::test]
    async fn create_online_session_rejects_offline_model_alias() {
        let runtime = SherpaOnnxRuntime::with_backend(FakeSherpaBackend::available());
        let result = runtime
            .create_online_session("sense-voice-small-zh", Path::new("unused"))
            .await;

        assert!(result.is_err());
        let error = result.err().unwrap();
        assert!(format!("{error:#}").contains("not an online streaming model"));
    }

    #[test]
    fn pcm_s16le_to_f32_converts_samples() {
        let samples = pcm_s16le_to_f32(&[0, 0, 0xff, 0x7f, 0x00, 0x80]).unwrap();
        assert_eq!(samples.len(), 3);
        assert_eq!(samples[0], 0.0);
        assert!(samples[1] > 0.99);
        assert_eq!(samples[2], -1.0);
    }

    #[test]
    fn pcm_s16le_to_f32_rejects_odd_length() {
        assert!(pcm_s16le_to_f32(&[0]).is_err());
    }

    #[test]
    fn segment_input_supplies_bounded_silent_context_before_eof() {
        let events = std::cell::RefCell::new(Vec::new());
        finish_online_segment_input(
            |tail| {
                assert_eq!(tail.len(), 10_560);
                assert!(tail.iter().all(|sample| *sample == 0.0));
                events.borrow_mut().push(("tail", tail.len()));
            },
            || events.borrow_mut().push(("finished", 0)),
        );
        assert_eq!(*events.borrow(), vec![("tail", 10_560), ("finished", 0)]);
    }

    #[test]
    fn repeated_segment_boundaries_do_not_accumulate_tail_context() {
        let samples = std::cell::Cell::new(0);
        let boundaries = std::cell::Cell::new(0);
        for _ in 0..2 {
            finish_online_segment_input(
                |tail| samples.set(samples.get() + tail.len()),
                || boundaries.set(boundaries.get() + 1),
            );
        }
        assert_eq!(samples.get(), 21_120);
        assert_eq!(boundaries.get(), 2);
    }

    #[test]
    fn append_segment_inserts_space_between_segments() {
        let mut text = String::new();
        append_segment(&mut text, "你好");
        append_segment(&mut text, "world");
        assert_eq!(text, "你好 world");
    }
}
