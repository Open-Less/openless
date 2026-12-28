#![allow(dead_code, unused_imports, unused_variables)]

use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::Arc;
use std::time::{Duration, Instant};

use anyhow::{Context, Result};
use openless_core::{LocalAsrExecutionMode, LocalAsrRuntime, LocalAsrTarget};
use openless_sherpa_engine::worker::{
    append_segment, finish_online_segment_input, offline_pcm_chunks, pcm_s16le_to_f32,
    LoadedModelSpec, OnlineStreamMode, SherpaWorkerClient, TokenEmission, WorkerProgress,
    LOAD_TIMEOUT, ONLINE_ACCEPT_TIMEOUT, ONLINE_CLOSE_TIMEOUT, ONLINE_FLUSH_TIMEOUT,
    ONLINE_OPEN_TIMEOUT, ONLINE_OPTION_TIMEOUT, WINDOWS_ONLINE_TAIL_SAMPLES,
};
use parking_lot::Mutex;
use tokio::sync::{watch, Mutex as AsyncMutex};

use crate::asr::local::sherpa::{
    SherpaPreparePhase, SherpaPrepareProgressPayload, SherpaRuntimeStatus, PROVIDER_ID,
};

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct SherpaTokenEmission {
    pub text: String,
    pub is_delta: bool,
    pub is_new_segment: bool,
}

impl From<TokenEmission> for SherpaTokenEmission {
    fn from(emission: TokenEmission) -> Self {
        Self {
            text: emission.text,
            is_delta: emission.is_delta,
            is_new_segment: emission.is_new_segment,
        }
    }
}

#[derive(Clone)]
struct LoadedModelRecord {
    alias: String,
    model_dir: PathBuf,
}

#[derive(Default)]
struct RuntimeState {
    offline_loaded: Option<LoadedModelRecord>,
    online_loaded: Option<LoadedModelRecord>,
    active_online_sessions: usize,
    online_release_when_idle: bool,
    diagnostics: RuntimeDiagnostics,
}

#[derive(Clone, Default)]
struct RuntimeDiagnostics {
    last_prepare_ms: Option<u64>,
    last_transcribe_ms: Option<u64>,
    last_audio_ms: Option<u64>,
    last_error: Option<String>,
}

pub struct SherpaOnnxRuntime {
    lifecycle: AsyncMutex<()>,
    cancel_prepare: AtomicBool,
    cancel_prepare_tx: watch::Sender<u64>,
    /// Separate worker processes keep offline batch dictation isolated from
    /// concurrent online streaming / voice-activation (`wake_asr` / `finish_asr`).
    offline: SherpaWorkerClient,
    online: SherpaWorkerClient,
    state: Arc<Mutex<RuntimeState>>,
}

impl Default for SherpaOnnxRuntime {
    fn default() -> Self {
        Self::new()
    }
}

impl SherpaOnnxRuntime {
    pub fn new() -> Self {
        let (cancel_prepare_tx, _) = watch::channel(0u64);
        #[cfg(not(test))]
        let new_client = SherpaWorkerClient::new;
        #[cfg(test)]
        let new_client = || {
            SherpaWorkerClient::from_supervisor(
                openless_asr_supervisor::LocalAsrSupervisor::for_desktop_test("sherpa"),
            )
        };
        Self {
            lifecycle: AsyncMutex::new(()),
            cancel_prepare: AtomicBool::new(false),
            cancel_prepare_tx,
            offline: new_client(),
            online: new_client(),
            state: Arc::new(Mutex::new(RuntimeState::default())),
        }
    }

    #[allow(dead_code)]
    pub fn is_available(&self) -> bool {
        true
    }

    fn reconcile_workers(&self, state: &mut RuntimeState) {
        if !self.offline.is_running() && state.offline_loaded.is_some() {
            state.offline_loaded = None;
        }
        if !self.online.is_running() && state.online_loaded.is_some() {
            state.online_loaded = None;
        }
    }

    pub async fn status_snapshot(&self, active_model: &str) -> SherpaRuntimeStatus {
        let mut state = self.state.lock();
        self.reconcile_workers(&mut state);
        let offline_running = self.offline.is_running();
        let online_running = self.online.is_running();
        let loaded_model_id = reported_loaded_model_id(&state, active_model)
            .or_else(|| self.offline.loaded_model_id())
            .or_else(|| self.online.loaded_model_id());
        let runtime_ready = loaded_model_id.is_some() || offline_running || online_running;
        let diagnostics = state.diagnostics.clone();
        SherpaRuntimeStatus {
            provider_id: PROVIDER_ID.into(),
            available: self.is_available(),
            runtime_ready,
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
        let _lifecycle = self.lifecycle.lock().await;
        self.ensure_loaded_with_progress_locked(alias, model_dir, progress)
            .await
    }

    async fn ensure_loaded_with_progress_locked<F>(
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
        self.cancel_prepare.store(false, Ordering::SeqCst);
        let mut cancel_rx = self.cancel_prepare_tx.subscribe();
        let target = sherpa_target(alias)?;
        let mode = target
            .sherpa_execution_mode()
            .with_context(|| format!("unknown sherpa-onnx execution mode: {alias}"))?;
        let family = target
            .sherpa_family()
            .context("Unknown Sherpa model family")?;

        if let Some(loaded_alias) = self.cached_loaded_alias(alias, &dir, mode) {
            if mode == LocalAsrExecutionMode::Online {
                self.state.lock().online_release_when_idle = false;
            }
            progress(SherpaPrepareProgressPayload::new(
                SherpaPreparePhase::Finished,
                alias,
                "Sherpa-Onnx model already loaded",
                Some(100.0),
                None,
            ));
            return Ok(loaded_alias);
        }

        anyhow::ensure!(
            dir.is_dir(),
            "Sherpa model directory does not exist: {}",
            dir.display()
        );
        self.check_prepare_cancelled()?;
        let data_dir = crate::persistence::data_dir()?;
        ensure_sherpa_runtime_files(&data_dir, &mut cancel_rx).await?;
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

        let client = match mode {
            LocalAsrExecutionMode::Offline => &self.offline,
            LocalAsrExecutionMode::Online => {
                self.state.lock().online_release_when_idle = false;
                &self.online
            }
        };
        let spec = LoadedModelSpec {
            data_dir,
            model_id: alias.to_string(),
            family,
            model_dir: dir.clone(),
        };
        let load_result = tokio::select! {
            biased;
            _ = cancel_rx.changed() => {
                let mut state = self.state.lock();
                self.reconcile_workers(&mut state);
                anyhow::bail!("sherpa-onnx prepare cancelled");
            }
            result = client.load(spec, LOAD_TIMEOUT) => result,
        };
        if let Err(error) = load_result {
            if error.is_process_failure() || !client.is_running() {
                let mut state = self.state.lock();
                match mode {
                    LocalAsrExecutionMode::Offline => state.offline_loaded = None,
                    LocalAsrExecutionMode::Online => state.online_loaded = None,
                }
            }
            return Err(error.into());
        }
        if let Err(cancelled) = self.check_prepare_cancelled() {
            let mut state = self.state.lock();
            match mode {
                LocalAsrExecutionMode::Offline => {
                    state.offline_loaded = None;
                    self.offline.stop();
                }
                LocalAsrExecutionMode::Online => {
                    if state.active_online_sessions == 0 {
                        state.online_loaded = None;
                        self.online.stop();
                    }
                }
            }
            return Err(cancelled);
        }

        progress(SherpaPrepareProgressPayload::new(
            SherpaPreparePhase::Load,
            alias,
            "Load Sherpa-Onnx model",
            Some(100.0),
            None,
        ));
        {
            let mut state = self.state.lock();
            let record = LoadedModelRecord {
                alias: alias.to_string(),
                model_dir: dir,
            };
            match mode {
                LocalAsrExecutionMode::Offline => state.offline_loaded = Some(record),
                LocalAsrExecutionMode::Online => state.online_loaded = Some(record),
            }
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

    #[allow(dead_code)]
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
        if target.sherpa_execution_mode() != Some(LocalAsrExecutionMode::Offline) {
            anyhow::bail!("sherpa-onnx model {alias} is online-only; use streaming API");
        }
        anyhow::ensure!(
            pcm.len().is_multiple_of(2),
            "PCM buffer length is not aligned to i16 samples"
        );
        let audio_ms = pcm_duration_ms(pcm);
        let pcm_chunks = sherpa_offline_chunks(&target, pcm);
        let chunk_count = pcm_chunks.len();
        let loaded_alias = self.ensure_loaded(alias, model_dir).await?;
        let started = Instant::now();
        let deadline = started + audio_timeout;
        log::info!(
            "[sherpa-asr] worker decode begin model={} chunks={}",
            loaded_alias,
            chunk_count
        );

        let result: Result<String> = async {
            let mut texts = Vec::with_capacity(chunk_count);
            for (chunk_index, chunk) in pcm_chunks.into_iter().enumerate() {
                let remaining = deadline.saturating_duration_since(Instant::now());
                if remaining.is_zero() {
                    self.offline.stop();
                    self.state.lock().offline_loaded = None;
                    anyhow::bail!("sherpa-onnx transcribe timeout");
                }
                let chunk_number = chunk_index + 1;
                let chunk_audio_ms = pcm_duration_ms(chunk);
                log::info!(
                    "[sherpa-asr] worker decode chunk model={} chunk={}/{} audio_ms={}",
                    loaded_alias,
                    chunk_number,
                    chunk_count,
                    chunk_audio_ms
                );
                let text = self
                    .offline
                    .offline_decode(&loaded_alias, chunk, language_hint, &[], remaining)
                    .await
                    .map_err(|error| {
                        if error.is_process_failure() {
                            self.state.lock().offline_loaded = None;
                        }
                        anyhow::Error::from(error)
                    })?;
                texts.push(text);
            }
            Ok(openless_core::asr::whisper::join_transcript_chunks(&texts))
        }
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

    pub async fn create_online_session(
        &self,
        alias: &str,
        model_dir: &Path,
    ) -> Result<SherpaOnlineSession> {
        if sherpa_target(alias)?.sherpa_execution_mode() != Some(LocalAsrExecutionMode::Online) {
            anyhow::bail!("sherpa-onnx model {alias} is not an online streaming model");
        }
        let _lifecycle = self.lifecycle.lock().await;
        let loaded_alias = self
            .ensure_loaded_with_progress_locked(alias, model_dir.to_path_buf(), |_| {})
            .await?;
        let session_id = self
            .online
            .online_open(
                &loaded_alias,
                OnlineStreamMode::Incremental,
                WINDOWS_ONLINE_TAIL_SAMPLES,
                &[],
                ONLINE_OPEN_TIMEOUT,
            )
            .await
            .map_err(|error| {
                if error.is_process_failure() || !self.online.is_running() {
                    self.state.lock().online_loaded = None;
                }
                anyhow::Error::from(error)
            })?;
        {
            let mut state = self.state.lock();
            state.online_release_when_idle = false;
            state.active_online_sessions += 1;
        }
        Ok(SherpaOnlineSession {
            alias: loaded_alias,
            online: self.online.clone(),
            session_id,
            runtime_state: Arc::clone(&self.state),
            final_text: String::new(),
            closed: false,
            worker_failed: false,
        })
    }

    pub fn request_cancel_prepare(&self) {
        self.cancel_prepare.store(true, Ordering::SeqCst);
        self.cancel_prepare_tx
            .send_modify(|epoch| *epoch = epoch.wrapping_add(1));
    }

    #[cfg(test)]
    pub(crate) fn cancel_prepare_requested_for_tests(&self) -> bool {
        self.cancel_prepare.load(Ordering::SeqCst)
    }

    /// Explicit full unload of Sherpa runtime (both offline and online workers).
    /// Active online sessions (e.g. voice activation) are allowed to finish and
    /// the online worker is stopped immediately once the last session closes.
    pub async fn release_now(&self) -> Result<()> {
        let _lifecycle = self.lifecycle.lock().await;
        self.release_offline_locked();
        self.release_online_locked(true);
        Ok(())
    }

    /// Mode-scoped unload used by model verification (`test_model`) and callers
    /// that must not disturb the other worker or active voice-activation sessions.
    pub async fn release_mode_now(&self, mode: LocalAsrExecutionMode) -> Result<()> {
        let _lifecycle = self.lifecycle.lock().await;
        self.release_mode_ttl_locked(mode);
        Ok(())
    }

    /// Mode-scoped TTL release: releases only the offline worker for offline
    /// dictation, or releases the online worker only when idle (never arms
    /// deferred teardown against active voice-activation sessions).
    pub(crate) async fn release_mode_if_generation(
        &self,
        mode: LocalAsrExecutionMode,
        generation: &std::sync::atomic::AtomicU64,
        expected: u64,
    ) -> Result<bool> {
        let _lifecycle = self.lifecycle.lock().await;
        if generation.load(Ordering::Acquire) != expected {
            return Ok(false);
        }
        self.release_mode_ttl_locked(mode);
        Ok(true)
    }

    pub(crate) async fn release_if_generation(
        &self,
        generation: &std::sync::atomic::AtomicU64,
        expected: u64,
    ) -> Result<bool> {
        let _lifecycle = self.lifecycle.lock().await;
        if generation.load(Ordering::Acquire) != expected {
            return Ok(false);
        }
        self.release_offline_locked();
        self.release_online_locked(false);
        Ok(true)
    }

    fn release_mode_ttl_locked(&self, mode: LocalAsrExecutionMode) {
        match mode {
            LocalAsrExecutionMode::Offline => self.release_offline_locked(),
            LocalAsrExecutionMode::Online => self.release_online_locked(false),
        }
    }

    fn release_offline_locked(&self) {
        let mut state = self.state.lock();
        state.offline_loaded = None;
        self.offline.stop();
    }

    fn release_online_locked(&self, defer_if_busy: bool) {
        let mut state = self.state.lock();
        if state.active_online_sessions == 0 {
            state.online_release_when_idle = false;
            state.online_loaded = None;
            self.online.stop();
        } else if defer_if_busy {
            // Preserve active online sessions (e.g. voice-activation wake/finish
            // listeners) during explicit unload; reclaim the online worker as
            // soon as the last online session closes while keeping `online_loaded`
            // reported so library removal stays blocked until the worker stops.
            state.online_release_when_idle = true;
        }
    }

    fn cached_loaded_alias(
        &self,
        alias: &str,
        model_dir: &Path,
        mode: LocalAsrExecutionMode,
    ) -> Option<String> {
        let mut state = self.state.lock();
        self.reconcile_workers(&mut state);
        let record = match mode {
            LocalAsrExecutionMode::Offline => state.offline_loaded.as_ref(),
            LocalAsrExecutionMode::Online => state.online_loaded.as_ref(),
        }?;
        (record.alias == alias && record.model_dir == model_dir).then(|| alias.to_string())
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

async fn ensure_sherpa_runtime_files(
    data_dir: &Path,
    cancel_rx: &mut watch::Receiver<u64>,
) -> Result<()> {
    tokio::select! {
        biased;
        _ = cancel_rx.changed() => {
            anyhow::bail!("sherpa-onnx prepare cancelled");
        }
        result = openless_sherpa_engine::ensure_installed(data_dir.to_path_buf(), true) => result,
    }
}

fn reported_loaded_model_id(state: &RuntimeState, active_model: &str) -> Option<String> {
    state
        .offline_loaded
        .as_ref()
        .filter(|loaded| loaded.alias == active_model)
        .or_else(|| {
            state
                .online_loaded
                .as_ref()
                .filter(|loaded| loaded.alias == active_model)
        })
        .or(state.offline_loaded.as_ref())
        .or(state.online_loaded.as_ref())
        .map(|loaded| loaded.alias.clone())
}

fn sherpa_target(alias: &str) -> Result<LocalAsrTarget> {
    LocalAsrTarget::parse(LocalAsrRuntime::SherpaOnnx, alias)
        .map_err(|error| anyhow::anyhow!(error.to_string()))
}

fn pcm_duration_ms(pcm: &[u8]) -> u64 {
    crate::asr::pcm::pcm_duration_ms(pcm)
}

fn sherpa_offline_chunks<'a>(target: &LocalAsrTarget, pcm: &'a [u8]) -> Vec<&'a [u8]> {
    offline_pcm_chunks(target, pcm)
}

pub struct SherpaOnlineSession {
    alias: String,
    online: SherpaWorkerClient,
    session_id: u64,
    runtime_state: Arc<Mutex<RuntimeState>>,
    final_text: String,
    closed: bool,
    worker_failed: bool,
}

fn release_online_session_slot(
    runtime_state: &Mutex<RuntimeState>,
    online: &SherpaWorkerClient,
) {
    let mut state = runtime_state.lock();
    state.active_online_sessions = state.active_online_sessions.saturating_sub(1);
    if state.active_online_sessions == 0 && state.online_release_when_idle {
        state.online_release_when_idle = false;
        state.online_loaded = None;
        online.stop();
    } else if !online.is_running() {
        state.online_loaded = None;
    }
}

impl Drop for SherpaOnlineSession {
    fn drop(&mut self) {
        if self.closed {
            return;
        }
        self.closed = true;
        if !self.worker_failed && self.online.is_running() {
            if let Ok(handle) = tokio::runtime::Handle::try_current() {
                let online = self.online.clone();
                let session_id = self.session_id;
                let runtime_state = Arc::clone(&self.runtime_state);
                handle.spawn(async move {
                    let _ = online.online_close(session_id, ONLINE_CLOSE_TIMEOUT).await;
                    release_online_session_slot(&runtime_state, &online);
                });
                return;
            }
        }
        release_online_session_slot(&self.runtime_state, &self.online);
    }
}

impl SherpaOnlineSession {
    pub fn alias(&self) -> &str {
        &self.alias
    }

    pub fn final_text(&self) -> String {
        self.final_text.clone()
    }

    pub async fn accept_pcm_chunk<F>(&mut self, pcm: &[u8], on_token: &F) -> Result<()>
    where
        F: Fn(&SherpaTokenEmission) + Send + Sync,
    {
        if pcm.is_empty() {
            return Ok(());
        }
        anyhow::ensure!(!self.closed, "sherpa-onnx online session already closed");
        anyhow::ensure!(
            pcm.len().is_multiple_of(2),
            "PCM buffer length is not aligned to i16 samples"
        );
        let result = self
            .online
            .online_accept(self.session_id, pcm, ONLINE_ACCEPT_TIMEOUT, |event| {
                if let WorkerProgress::Token(emission) = event {
                    on_token(&emission.into());
                }
            })
            .await;
        match result {
            Ok((final_text, _endpoint)) => {
                self.final_text = final_text;
                Ok(())
            }
            Err(error) => {
                if error.is_process_failure() || !self.online.is_running() {
                    self.worker_failed = true;
                    self.runtime_state.lock().online_loaded = None;
                }
                Err(error.into())
            }
        }
    }

    pub async fn flush_segment<F>(&mut self, on_token: &F) -> Result<()>
    where
        F: Fn(&SherpaTokenEmission) + Send + Sync,
    {
        anyhow::ensure!(!self.closed, "sherpa-onnx online session already closed");
        let result = self
            .online
            .online_flush_segment(self.session_id, ONLINE_FLUSH_TIMEOUT, |event| {
                if let WorkerProgress::Token(emission) = event {
                    on_token(&emission.into());
                }
            })
            .await;
        match result {
            Ok(final_text) => {
                self.final_text = final_text;
                Ok(())
            }
            Err(error) => {
                if error.is_process_failure() || !self.online.is_running() {
                    self.worker_failed = true;
                    self.runtime_state.lock().online_loaded = None;
                }
                Err(error.into())
            }
        }
    }

    pub async fn finish<F>(&mut self, audio_timeout: Duration, on_token: &F) -> Result<String>
    where
        F: Fn(&SherpaTokenEmission) + Send + Sync,
    {
        anyhow::ensure!(!self.closed, "sherpa-onnx online session already closed");
        let result = self
            .online
            .online_finish(self.session_id, audio_timeout, |event| {
                if let WorkerProgress::Token(emission) = event {
                    on_token(&emission.into());
                }
            })
            .await;
        self.closed = true;
        match result {
            Ok(text) => {
                self.final_text = text.clone();
                release_online_session_slot(&self.runtime_state, &self.online);
                Ok(text)
            }
            Err(error) => {
                if error.is_process_failure() || !self.online.is_running() {
                    self.worker_failed = true;
                    self.runtime_state.lock().online_loaded = None;
                }
                release_online_session_slot(&self.runtime_state, &self.online);
                Err(error.into())
            }
        }
    }

    pub async fn close(&mut self) {
        if self.closed {
            return;
        }
        self.closed = true;
        if !self.worker_failed && self.online.is_running() {
            let _ = self
                .online
                .online_close(self.session_id, ONLINE_CLOSE_TIMEOUT)
                .await;
        }
        release_online_session_slot(&self.runtime_state, &self.online);
    }

    #[cfg(test)]
    pub async fn set_option(&mut self, key: &str, value: &str) -> Result<()> {
        self.online
            .online_set_option(self.session_id, key, value, ONLINE_OPTION_TIMEOUT)
            .await
            .map_err(Into::into)
    }

    #[cfg(test)]
    pub async fn has_option(&mut self, key: &str) -> Result<bool> {
        self.online
            .online_has_option(self.session_id, key, ONLINE_OPTION_TIMEOUT)
            .await
            .map_err(Into::into)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[tokio::test]
    async fn release_generation_is_rechecked_after_waiting_for_native_lifecycle() {
        let runtime = SherpaOnnxRuntime::new();
        let generation = std::sync::atomic::AtomicU64::new(1);
        let guard = runtime.lifecycle.lock().await;
        let release = runtime.release_if_generation(&generation, 1);
        tokio::pin!(release);
        assert!(tokio::time::timeout(Duration::from_millis(1), &mut release)
            .await
            .is_err());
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
        let runtime = SherpaOnnxRuntime::new();
        let status = runtime.status_snapshot("sense-voice-small-zh").await;

        assert_eq!(status.provider_id, PROVIDER_ID);
        assert_eq!(status.available, cfg!(local_asr_sherpa));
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
    async fn ensure_loaded_rejects_unknown_alias() {
        let runtime = SherpaOnnxRuntime::new();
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
        let runtime = SherpaOnnxRuntime::new();
        runtime.record_prepare_result(12, None);
        runtime.record_transcribe_result(1_250, 34, Some("decode failed".into()));

        let status = runtime.status_snapshot("paraformer-zh").await;

        assert_eq!(status.last_prepare_ms, Some(12));
        assert_eq!(status.last_audio_ms, Some(1_250));
        assert_eq!(status.last_transcribe_ms, Some(34));
        assert_eq!(status.error.as_deref(), Some("decode failed"));
        assert_eq!(status.last_error.as_deref(), Some("decode failed"));
    }

    #[tokio::test]
    async fn status_snapshot_clears_stale_models_when_workers_are_not_running() {
        let runtime = SherpaOnnxRuntime::new();
        {
            let mut state = runtime.state.lock();
            state.offline_loaded = Some(LoadedModelRecord {
                alias: "sense-voice-small-zh".into(),
                model_dir: PathBuf::from("unused"),
            });
            state.online_loaded = Some(LoadedModelRecord {
                alias: "zipformer-bilingual-zh-en-streaming".into(),
                model_dir: PathBuf::from("unused"),
            });
        }
        let status = runtime.status_snapshot("sense-voice-small-zh").await;
        assert!(!status.runtime_ready);
        assert_eq!(status.loaded_model_id, None);
        assert!(runtime.state.lock().offline_loaded.is_none());
        assert!(runtime.state.lock().online_loaded.is_none());
    }

    #[test]
    fn request_cancel_prepare_marks_runtime_cancelled_and_notifies_waiters() {
        let runtime = SherpaOnnxRuntime::new();
        let cancel_rx = runtime.cancel_prepare_tx.subscribe();
        assert!(!runtime.cancel_prepare_requested_for_tests());
        runtime.request_cancel_prepare();
        assert!(runtime.cancel_prepare_requested_for_tests());
        assert!(cancel_rx.has_changed().unwrap());
    }

    #[tokio::test]
    async fn release_now_clears_loaded_model() {
        let runtime = SherpaOnnxRuntime::new();
        runtime.release_now().await.unwrap();

        let status = runtime.status_snapshot("paraformer-zh").await;
        assert!(!status.runtime_ready);
        assert_eq!(status.loaded_model_id, None);
        assert!(runtime.state.lock().offline_loaded.is_none());
        assert!(runtime.state.lock().online_loaded.is_none());
    }

    #[tokio::test]
    async fn release_defers_online_worker_stop_until_active_online_sessions_finish() {
        let runtime = SherpaOnnxRuntime::new();
        {
            let mut state = runtime.state.lock();
            state.active_online_sessions = 1;
            state.offline_loaded = Some(LoadedModelRecord {
                alias: "sense-voice-small-zh".into(),
                model_dir: PathBuf::from("offline"),
            });
            state.online_loaded = Some(LoadedModelRecord {
                alias: "zipformer-bilingual-zh-en-streaming".into(),
                model_dir: PathBuf::from("online"),
            });
        }
        runtime.release_now().await.unwrap();
        {
            let state = runtime.state.lock();
            assert!(state.offline_loaded.is_none());
            assert!(state.online_release_when_idle);
            assert_eq!(
                state.online_loaded.as_ref().map(|r| r.alias.as_str()),
                Some("zipformer-bilingual-zh-en-streaming"),
                "online_loaded must stay recorded until the active online session stops the worker"
            );
        }

        release_online_session_slot(&runtime.state, &runtime.online);
        let state = runtime.state.lock();
        assert_eq!(state.active_online_sessions, 0);
        assert!(!state.online_release_when_idle);
        assert!(state.online_loaded.is_none());
    }

    #[tokio::test]
    async fn mode_scoped_release_isolates_offline_and_online_workers() {
        let runtime = SherpaOnnxRuntime::new();
        {
            let mut state = runtime.state.lock();
            state.offline_loaded = Some(LoadedModelRecord {
                alias: "sense-voice-small-zh".into(),
                model_dir: PathBuf::from("offline"),
            });
            state.online_loaded = Some(LoadedModelRecord {
                alias: "zipformer-bilingual-zh-en-streaming".into(),
                model_dir: PathBuf::from("online"),
            });
        }

        // Offline TTL / test_model release must never touch online (even during a
        // wake/finish handoff gap where active_online_sessions is temporarily 0).
        let gen = std::sync::atomic::AtomicU64::new(1);
        assert!(runtime
            .release_mode_if_generation(LocalAsrExecutionMode::Offline, &gen, 1)
            .await
            .unwrap());
        {
            let state = runtime.state.lock();
            assert!(state.offline_loaded.is_none());
            assert_eq!(
                state.online_loaded.as_ref().map(|r| r.alias.as_str()),
                Some("zipformer-bilingual-zh-en-streaming")
            );
            assert!(!state.online_release_when_idle);
        }

        // Online TTL / test_model release leaves offline intact and does not arm
        // deferred teardown while voice activation holds an active online session.
        {
            let mut state = runtime.state.lock();
            state.offline_loaded = Some(LoadedModelRecord {
                alias: "sense-voice-small-zh".into(),
                model_dir: PathBuf::from("offline"),
            });
            state.active_online_sessions = 1;
        }
        runtime
            .release_mode_now(LocalAsrExecutionMode::Online)
            .await
            .unwrap();
        {
            let state = runtime.state.lock();
            assert_eq!(
                state.offline_loaded.as_ref().map(|r| r.alias.as_str()),
                Some("sense-voice-small-zh")
            );
            assert_eq!(
                state.online_loaded.as_ref().map(|r| r.alias.as_str()),
                Some("zipformer-bilingual-zh-en-streaming")
            );
            assert!(!state.online_release_when_idle);
        }

        // Once online is idle, online TTL release clears online without touching offline.
        runtime.state.lock().active_online_sessions = 0;
        runtime
            .release_mode_now(LocalAsrExecutionMode::Online)
            .await
            .unwrap();
        let state = runtime.state.lock();
        assert_eq!(
            state.offline_loaded.as_ref().map(|r| r.alias.as_str()),
            Some("sense-voice-small-zh")
        );
        assert!(state.online_loaded.is_none());
    }

    #[test]
    fn reported_loaded_model_id_reflects_any_loaded_worker_while_preferring_active() {
        let mut state = RuntimeState::default();
        assert_eq!(reported_loaded_model_id(&state, "sense-voice-small-zh"), None);

        state.online_loaded = Some(LoadedModelRecord {
            alias: "zipformer-bilingual-zh-en-streaming".into(),
            model_dir: PathBuf::from("online"),
        });
        assert_eq!(
            reported_loaded_model_id(&state, "sense-voice-small-zh").as_deref(),
            Some("zipformer-bilingual-zh-en-streaming")
        );

        state.offline_loaded = Some(LoadedModelRecord {
            alias: "sense-voice-small-zh".into(),
            model_dir: PathBuf::from("offline"),
        });
        assert_eq!(
            reported_loaded_model_id(&state, "sense-voice-small-zh").as_deref(),
            Some("sense-voice-small-zh")
        );
        assert_eq!(
            reported_loaded_model_id(&state, "zipformer-bilingual-zh-en-streaming").as_deref(),
            Some("zipformer-bilingual-zh-en-streaming")
        );
        assert_eq!(
            reported_loaded_model_id(&state, "paraformer-zh").as_deref(),
            Some("sense-voice-small-zh")
        );
    }

    #[tokio::test]
    async fn transcribe_pcm_returns_empty_for_empty_input() {
        let runtime = SherpaOnnxRuntime::new();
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
        let runtime = SherpaOnnxRuntime::new();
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
        let runtime = SherpaOnnxRuntime::new();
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
            WINDOWS_ONLINE_TAIL_SAMPLES,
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
                WINDOWS_ONLINE_TAIL_SAMPLES,
                |tail| samples.set(samples.get() + tail.len()),
                || boundaries.set(boundaries.get() + 1),
            );
        }
        assert_eq!(samples.get(), 21_120);
        assert_eq!(boundaries.get(), 2);
    }

    #[tokio::test]
    #[ignore = "requires explicit OPENLESS_SHERPA_TEST_MODEL_DIR and OPENLESS_SHERPA_TEST_WAV; never downloads"]
    async fn voice_activation_decodes_a_second_segment_after_eof() {
        openless_sherpa_engine::ensure_installed(crate::persistence::data_dir().unwrap(), false)
            .await
            .unwrap();
        let model_dir = std::env::var_os("OPENLESS_SHERPA_TEST_MODEL_DIR")
            .expect("explicit Zipformer test model directory");
        let wav_path = std::env::var_os("OPENLESS_SHERPA_TEST_WAV")
            .expect("explicit 16 kHz mono speech fixture");
        let wav = std::fs::read(wav_path).unwrap();
        let pcm = openless_core::audio::decode_dictation_wav(&wav).unwrap();
        assert!(!pcm.is_empty());
        let runtime = SherpaOnnxRuntime::new();
        let mut session = runtime
            .create_online_session("zipformer-bilingual-zh-en-streaming", Path::new(&model_dir))
            .await
            .unwrap();
        session
            .set_option("openless-test-segment", "first")
            .await
            .unwrap();
        for chunk in pcm.chunks(640) {
            session.accept_pcm_chunk(chunk, &|_| {}).await.unwrap();
        }
        session.flush_segment(&|_| {}).await.unwrap();
        let first = session.final_text();
        assert!(
            !first.is_empty(),
            "the fixture must contain recognizable speech"
        );
        assert!(
            !session.has_option("openless-test-segment").await.unwrap(),
            "EOF must replace the feature stream"
        );
        for chunk in pcm.chunks(640) {
            session.accept_pcm_chunk(chunk, &|_| {}).await.unwrap();
        }
        let result = session
            .finish(Duration::from_secs(30), &|_| {})
            .await
            .unwrap();
        assert_eq!(result, format!("{first} {first}"));
    }

    #[test]
    fn append_segment_inserts_space_between_segments() {
        let mut text = String::new();
        append_segment(&mut text, "你好");
        append_segment(&mut text, "world");
        assert_eq!(text, "你好 world");
    }
}
