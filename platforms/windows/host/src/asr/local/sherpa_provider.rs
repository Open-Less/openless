#![allow(dead_code, unused_imports, unused_variables)]

use std::path::PathBuf;
use std::sync::atomic::{AtomicBool, AtomicU64, Ordering};
use std::sync::Arc;
use std::time::{Duration, Instant};

use anyhow::Result;
use openless_sherpa_engine::worker::ONLINE_CANCEL_GRACE;
use parking_lot::Mutex;
use tokio::sync::{mpsc, oneshot, Notify};
use tokio::task::JoinHandle;

use crate::asr::RawTranscript;

use super::sherpa_runtime::{SherpaOnlineSession, SherpaOnnxRuntime, SherpaTokenEmission};

const ONLINE_QUEUE_CAPACITY: usize = 1024;
const ONLINE_COALESCE_MAX_BYTES: usize = 64 * 1024;

pub struct SherpaOnnxAsr {
    runtime: Arc<SherpaOnnxRuntime>,
    model_alias: String,
    model_dir: PathBuf,
    language_hint: Option<String>,
    mode: SherpaProviderMode,
    cancel_generation: AtomicU64,
    cancel_notify: Arc<Notify>,
}

enum SherpaProviderMode {
    Offline { buffer: Mutex<Vec<u8>> },
    Online { worker: Mutex<Option<OnlineWorker>> },
}

struct OnlineWorker {
    tx: Mutex<Option<mpsc::Sender<OnlineWorkerMessage>>>,
    finish_tx: Mutex<Option<oneshot::Sender<Duration>>>,
    result_rx: Mutex<Option<oneshot::Receiver<Result<String>>>>,
    task: Mutex<Option<JoinHandle<()>>>,
    audio_bytes: AtomicU64,
    overflow: Arc<AtomicBool>,
    cancelled: Arc<AtomicBool>,
    cancel_notify: Arc<Notify>,
}

enum OnlineWorkerMessage {
    Pcm(Vec<u8>),
    FlushSegment,
}

pub type SherpaTokenHandler =
    Arc<dyn Fn(super::sherpa_runtime::SherpaTokenEmission) + Send + Sync + 'static>;

async fn wait_cancelled(cancelled: &AtomicBool, notify: &Notify) {
    loop {
        let notified = notify.notified();
        tokio::pin!(notified);
        notified.as_mut().enable();
        if cancelled.load(Ordering::Acquire) {
            return;
        }
        notified.await;
    }
}

async fn wait_generation_changed(generation: &AtomicU64, expected: u64, notify: &Notify) {
    loop {
        let notified = notify.notified();
        tokio::pin!(notified);
        notified.as_mut().enable();
        if generation.load(Ordering::SeqCst) != expected {
            return;
        }
        notified.await;
    }
}

async fn run_online_cancellable<T>(
    cancelled: &AtomicBool,
    cancel_notify: &Notify,
    fut: impl std::future::Future<Output = Result<T>>,
) -> Result<T> {
    if cancelled.load(Ordering::Acquire) {
        anyhow::bail!("sherpa-onnx streaming cancelled");
    }
    tokio::pin!(fut);
    tokio::select! {
        biased;
        res = &mut fut => res,
        _ = wait_cancelled(cancelled, cancel_notify) => {
            // Brief grace window lets a normal fast chunk finish and close only
            // its own session_id without disrupting sibling online sessions
            // (e.g. voice-activation listeners). If C++ is hung, the future is
            // dropped after ONLINE_CANCEL_GRACE and LocalAsrSupervisor kills
            // the worker process immediately.
            let _ = tokio::time::timeout(ONLINE_CANCEL_GRACE, &mut fut).await;
            anyhow::bail!("sherpa-onnx streaming cancelled");
        }
    }
}

impl SherpaOnnxAsr {
    pub fn new(
        runtime: Arc<SherpaOnnxRuntime>,
        model_alias: String,
        model_dir: PathBuf,
        language_hint: Option<String>,
    ) -> Self {
        Self {
            runtime,
            model_alias,
            model_dir,
            language_hint: normalize_language_hint(language_hint),
            mode: SherpaProviderMode::Offline {
                buffer: Mutex::new(Vec::new()),
            },
            cancel_generation: AtomicU64::new(0),
            cancel_notify: Arc::new(Notify::new()),
        }
    }

    pub async fn new_for_model(
        runtime: Arc<SherpaOnnxRuntime>,
        model_alias: String,
        model_dir: PathBuf,
        language_hint: Option<String>,
        token_handler: Option<SherpaTokenHandler>,
    ) -> Result<Self> {
        let target = openless_core::LocalAsrTarget::parse(
            openless_core::LocalAsrRuntime::SherpaOnnx,
            model_alias.clone(),
        )
        .map_err(|error| anyhow::anyhow!(error.to_string()))?;
        if target.sherpa_execution_mode() == Some(openless_core::LocalAsrExecutionMode::Online) {
            let session = runtime
                .create_online_session(&model_alias, &model_dir)
                .await?;
            Ok(Self {
                runtime,
                model_alias,
                model_dir,
                language_hint: normalize_language_hint(language_hint),
                mode: SherpaProviderMode::Online {
                    worker: Mutex::new(Some(OnlineWorker::spawn(session, token_handler))),
                },
                cancel_generation: AtomicU64::new(0),
                cancel_notify: Arc::new(Notify::new()),
            })
        } else {
            Ok(Self::new(runtime, model_alias, model_dir, language_hint))
        }
    }

    #[allow(dead_code)]
    pub fn model_alias(&self) -> &str {
        &self.model_alias
    }

    #[allow(dead_code)]
    pub fn language_hint(&self) -> Option<&str> {
        self.language_hint.as_deref()
    }

    pub fn buffer_duration_ms(&self) -> u64 {
        match &self.mode {
            SherpaProviderMode::Offline { buffer } => pcm_duration_ms(&buffer.lock()),
            SherpaProviderMode::Online { worker } => worker
                .lock()
                .as_ref()
                .map(|worker| pcm_duration_ms_from_bytes(worker.audio_bytes.load(Ordering::SeqCst)))
                .unwrap_or(0),
        }
    }

    pub async fn transcribe(&self, audio_timeout: Duration) -> Result<RawTranscript> {
        match &self.mode {
            SherpaProviderMode::Offline { buffer } => {
                self.transcribe_offline(buffer, audio_timeout).await
            }
            SherpaProviderMode::Online { worker } => {
                self.transcribe_online(worker, audio_timeout).await
            }
        }
    }

    async fn transcribe_offline(
        &self,
        buffer: &Mutex<Vec<u8>>,
        audio_timeout: Duration,
    ) -> Result<RawTranscript> {
        let cancel_generation = self.cancel_generation.load(Ordering::SeqCst);
        let pcm = buffer.lock().clone();
        if pcm.is_empty() {
            return Ok(RawTranscript {
                text: String::new(),
                duration_ms: 0,
            });
        }

        let duration_ms = pcm_duration_ms(&pcm);
        let outcome = tokio::select! {
            biased;
            _ = wait_generation_changed(&self.cancel_generation, cancel_generation, &self.cancel_notify) => {
                None
            }
            result = self.runtime.transcribe_pcm(
                &self.model_alias,
                &self.model_dir,
                &pcm,
                self.language_hint(),
                audio_timeout,
            ) => Some(result),
        };

        let Some(result) = outcome else {
            anyhow::bail!("sherpa-onnx transcription cancelled");
        };

        if self.cancel_generation.load(Ordering::SeqCst) != cancel_generation {
            anyhow::bail!("sherpa-onnx transcription cancelled");
        }

        buffer.lock().clear();

        let text = result?;
        Ok(RawTranscript {
            text: trim_transcript_text(&text),
            duration_ms,
        })
    }

    async fn transcribe_online(
        &self,
        worker_slot: &Mutex<Option<OnlineWorker>>,
        audio_timeout: Duration,
    ) -> Result<RawTranscript> {
        let cancel_generation = self.cancel_generation.load(Ordering::SeqCst);
        let Some(worker) = worker_slot.lock().take() else {
            return Ok(RawTranscript {
                text: String::new(),
                duration_ms: 0,
            });
        };
        let duration_ms = pcm_duration_ms_from_bytes(worker.audio_bytes.load(Ordering::SeqCst));
        let started = Instant::now();
        let outcome = tokio::select! {
            biased;
            _ = wait_generation_changed(&self.cancel_generation, cancel_generation, &self.cancel_notify) => {
                None
            }
            result = worker.finish(audio_timeout) => Some(result),
        };
        let elapsed_ms = started.elapsed().as_millis().min(u128::from(u64::MAX)) as u64;
        let Some(result) = outcome else {
            self.runtime.record_streaming_result(
                &self.model_alias,
                duration_ms,
                elapsed_ms,
                Some("sherpa-onnx streaming transcription cancelled".into()),
            );
            anyhow::bail!("sherpa-onnx streaming transcription cancelled");
        };
        if self.cancel_generation.load(Ordering::SeqCst) != cancel_generation {
            self.runtime.record_streaming_result(
                &self.model_alias,
                duration_ms,
                elapsed_ms,
                Some("sherpa-onnx streaming transcription cancelled".into()),
            );
            anyhow::bail!("sherpa-onnx streaming transcription cancelled");
        }
        match &result {
            Ok(_) => self.runtime.record_streaming_result(
                &self.model_alias,
                duration_ms,
                elapsed_ms,
                None,
            ),
            Err(error) => self.runtime.record_streaming_result(
                &self.model_alias,
                duration_ms,
                elapsed_ms,
                Some(format!("{error:#}")),
            ),
        }
        let text = result?;
        Ok(RawTranscript {
            text: trim_transcript_text(&text),
            duration_ms,
        })
    }

    pub fn cancel(&self) {
        self.cancel_generation.fetch_add(1, Ordering::SeqCst);
        self.cancel_notify.notify_waiters();
        match &self.mode {
            SherpaProviderMode::Offline { buffer } => buffer.lock().clear(),
            SherpaProviderMode::Online { worker } => {
                if let Some(worker) = worker.lock().take() {
                    worker.cancel();
                }
            }
        }
    }
}

impl crate::recorder::AudioConsumer for SherpaOnnxAsr {
    fn consume_pcm_chunk(&self, pcm: &[u8]) {
        match &self.mode {
            SherpaProviderMode::Offline { buffer } => buffer.lock().extend_from_slice(pcm),
            SherpaProviderMode::Online { worker } => {
                if let Some(worker) = worker.lock().as_ref() {
                    worker.send_pcm(pcm);
                }
            }
        }
    }

    fn finish_segment(&self) {
        if let SherpaProviderMode::Online { worker } = &self.mode {
            if let Some(worker) = worker.lock().as_ref() {
                worker.flush_segment();
            }
        }
    }
}

fn pcm_duration_ms(pcm: &[u8]) -> u64 {
    crate::asr::pcm::pcm_duration_ms(pcm)
}

fn pcm_duration_ms_from_bytes(bytes: u64) -> u64 {
    crate::asr::pcm::pcm_duration_ms_from_bytes(bytes)
}

fn trim_transcript_text(text: &str) -> String {
    text.trim().to_string()
}

fn normalize_language_hint(raw: Option<String>) -> Option<String> {
    raw.map(|s| s.trim().to_lowercase())
        .filter(|s| !s.is_empty())
}

impl Drop for OnlineWorker {
    fn drop(&mut self) {
        self.cancelled.store(true, Ordering::SeqCst);
        self.cancel_notify.notify_waiters();
        self.tx.lock().take();
        self.finish_tx.lock().take();
    }
}

impl OnlineWorker {
    fn spawn(mut session: SherpaOnlineSession, token_handler: Option<SherpaTokenHandler>) -> Self {
        let (tx, mut rx) = mpsc::channel::<OnlineWorkerMessage>(ONLINE_QUEUE_CAPACITY);
        let (finish_tx, mut finish_rx) = oneshot::channel::<Duration>();
        let (result_tx, result_rx) = oneshot::channel::<Result<String>>();
        let overflow = Arc::new(AtomicBool::new(false));
        let worker_overflow = Arc::clone(&overflow);
        let cancelled = Arc::new(AtomicBool::new(false));
        let worker_cancelled = Arc::clone(&cancelled);
        let cancel_notify = Arc::new(Notify::new());
        let worker_cancel_notify = Arc::clone(&cancel_notify);

        let task = tokio::spawn(async move {
            let emit_cancelled = Arc::clone(&worker_cancelled);
            let emit = move |emission: &SherpaTokenEmission| {
                if emission.text.is_empty() || emit_cancelled.load(Ordering::SeqCst) {
                    return;
                }
                if let Some(handler) = token_handler.as_ref() {
                    handler(emission.clone());
                }
            };
            let mut pending: Option<OnlineWorkerMessage> = None;
            let result = loop {
                if worker_cancelled.load(Ordering::Acquire) {
                    break Err(anyhow::anyhow!("sherpa-onnx streaming cancelled"));
                }
                if worker_overflow.load(Ordering::Acquire) {
                    break Err(anyhow::anyhow!(
                        "sherpa-onnx streaming fell behind microphone capture"
                    ));
                }
                let next = if let Some(message) = pending.take() {
                    Some(message)
                } else {
                    tokio::select! {
                        biased;
                        _ = wait_cancelled(&worker_cancelled, &worker_cancel_notify) => {
                            break Err(anyhow::anyhow!("sherpa-onnx streaming cancelled"));
                        }
                        message = rx.recv() => message,
                    }
                };
                match next {
                    Some(OnlineWorkerMessage::Pcm(mut pcm)) => {
                        while pcm.len() < ONLINE_COALESCE_MAX_BYTES {
                            match rx.try_recv() {
                                Ok(OnlineWorkerMessage::Pcm(more)) => pcm.extend_from_slice(&more),
                                Ok(other) => {
                                    pending = Some(other);
                                    break;
                                }
                                Err(_) => break,
                            }
                        }
                        if worker_overflow.load(Ordering::Acquire) {
                            break Err(anyhow::anyhow!(
                                "sherpa-onnx streaming fell behind microphone capture"
                            ));
                        }
                        if let Err(error) = run_online_cancellable(
                            &worker_cancelled,
                            &worker_cancel_notify,
                            session.accept_pcm_chunk(&pcm, &emit),
                        )
                        .await
                        {
                            break Err(error);
                        }
                        if worker_cancelled.load(Ordering::Acquire) {
                            break Err(anyhow::anyhow!("sherpa-onnx streaming cancelled"));
                        }
                    }
                    Some(OnlineWorkerMessage::FlushSegment) => {
                        if let Err(error) = run_online_cancellable(
                            &worker_cancelled,
                            &worker_cancel_notify,
                            session.flush_segment(&emit),
                        )
                        .await
                        {
                            break Err(error);
                        }
                    }
                    None => {
                        if worker_cancelled.load(Ordering::Acquire) {
                            break Err(anyhow::anyhow!("sherpa-onnx streaming cancelled"));
                        }
                        let Ok(timeout) = finish_rx.try_recv() else {
                            break Err(anyhow::anyhow!("sherpa-onnx streaming cancelled"));
                        };
                        break run_online_cancellable(
                            &worker_cancelled,
                            &worker_cancel_notify,
                            session.finish(timeout, &emit),
                        )
                        .await;
                    }
                }
            };
            session.close().await;
            let _ = result_tx.send(result);
        });

        Self {
            tx: Mutex::new(Some(tx)),
            finish_tx: Mutex::new(Some(finish_tx)),
            result_rx: Mutex::new(Some(result_rx)),
            task: Mutex::new(Some(task)),
            audio_bytes: AtomicU64::new(0),
            overflow,
            cancelled,
            cancel_notify,
        }
    }

    fn send_pcm(&self, pcm: &[u8]) {
        if pcm.is_empty() || self.cancelled.load(Ordering::SeqCst) {
            return;
        }
        self.audio_bytes
            .fetch_add(pcm.len() as u64, Ordering::SeqCst);
        let guard = self.tx.lock();
        let Some(tx) = guard.as_ref() else {
            return;
        };
        match tx.try_send(OnlineWorkerMessage::Pcm(pcm.to_vec())) {
            Ok(()) => {}
            Err(mpsc::error::TrySendError::Full(_)) => {
                self.overflow.store(true, Ordering::Release);
                log::warn!("[sherpa-asr] online worker queue full; dropping PCM");
            }
            Err(mpsc::error::TrySendError::Closed(_)) => {
                log::warn!("[sherpa-asr] online worker is not accepting PCM");
            }
        }
    }

    fn flush_segment(&self) {
        if self.cancelled.load(Ordering::SeqCst) {
            return;
        }
        let guard = self.tx.lock();
        let Some(tx) = guard.as_ref() else {
            return;
        };
        if tx.try_send(OnlineWorkerMessage::FlushSegment).is_err() {
            log::warn!("[sherpa-asr] online worker is not accepting segment flush");
        }
    }

    async fn finish(self, audio_timeout: Duration) -> Result<String> {
        struct AbortOnDrop(Option<JoinHandle<()>>);
        impl Drop for AbortOnDrop {
            fn drop(&mut self) {
                if let Some(task) = self.0.take() {
                    task.abort();
                }
            }
        }
        if let Some(finish_tx) = self.finish_tx.lock().take() {
            let _ = finish_tx.send(audio_timeout);
        }
        self.tx.lock().take();
        let result_rx = self
            .result_rx
            .lock()
            .take()
            .ok_or_else(|| anyhow::anyhow!("sherpa-onnx streaming result already taken"))?;
        let mut abort_guard = AbortOnDrop(self.task.lock().take());
        let result = match tokio::time::timeout(audio_timeout, result_rx).await {
            Ok(Ok(result)) => result,
            Ok(Err(error)) => {
                anyhow::bail!("sherpa-onnx streaming worker closed: {error}");
            }
            Err(_) => {
                self.cancelled.store(true, Ordering::SeqCst);
                self.cancel_notify.notify_waiters();
                if let Some(task) = abort_guard.0.take() {
                    task.abort();
                }
                anyhow::bail!("sherpa-onnx streaming transcribe timeout");
            }
        };
        if let Some(task) = abort_guard.0.take() {
            let _ = task.await;
        }
        result
    }

    fn cancel(self) {
        #[cfg(feature = "issue-1266-diagnostics")]
        crate::issue1266_debug::legacy("cancel", "entered");
        self.cancelled.store(true, Ordering::SeqCst);
        self.cancel_notify.notify_waiters();
        self.tx.lock().take();
        self.finish_tx.lock().take();
        // Never block the caller with a synchronous thread join: the async task
        // observes cancellation immediately and closes or kills the worker
        // within ONLINE_CANCEL_GRACE.
        let _ = self.task.lock().take();
        #[cfg(feature = "issue-1266-diagnostics")]
        crate::issue1266_debug::legacy("cancel", "returned");
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::recorder::AudioConsumer;

    fn make_provider() -> SherpaOnnxAsr {
        SherpaOnnxAsr::new(
            Arc::new(SherpaOnnxRuntime::new()),
            "sense-voice-small-zh".into(),
            PathBuf::from("unused"),
            Some("  ZH  ".into()),
        )
    }

    #[test]
    fn normalize_language_hint_trims_and_lowercases() {
        let provider = make_provider();
        assert_eq!(provider.language_hint(), Some("zh"));
    }

    #[test]
    fn empty_language_hint_normalizes_to_none() {
        let provider = SherpaOnnxAsr::new(
            Arc::new(SherpaOnnxRuntime::new()),
            "paraformer-zh".into(),
            PathBuf::from("unused"),
            Some("   ".into()),
        );
        assert!(provider.language_hint().is_none());
    }

    #[test]
    fn consume_pcm_chunk_extends_buffer() {
        let provider = make_provider();
        provider.consume_pcm_chunk(&[1, 2, 3, 4]);
        provider.consume_pcm_chunk(&[5, 6]);
        match &provider.mode {
            SherpaProviderMode::Offline { buffer } => assert_eq!(buffer.lock().len(), 6),
            SherpaProviderMode::Online { .. } => panic!("expected offline provider"),
        }
    }

    #[test]
    fn offline_buffer_duration_reports_16k_pcm_duration_without_consuming() {
        let provider = make_provider();
        provider.consume_pcm_chunk(&vec![0u8; 32_000]);

        assert_eq!(provider.buffer_duration_ms(), 1000);
        match &provider.mode {
            SherpaProviderMode::Offline { buffer } => assert_eq!(buffer.lock().len(), 32_000),
            SherpaProviderMode::Online { .. } => panic!("expected offline provider"),
        }
    }

    #[tokio::test]
    async fn empty_buffer_transcribe_returns_empty_transcript() {
        let provider = make_provider();
        let result = provider.transcribe(Duration::from_secs(5)).await.unwrap();
        assert!(result.text.is_empty());
        assert_eq!(result.duration_ms, 0);
    }

    #[tokio::test]
    async fn transcribe_clears_buffer_on_runtime_error() {
        let provider = SherpaOnnxAsr::new(
            Arc::new(SherpaOnnxRuntime::new()),
            "unknown-sherpa-model".into(),
            PathBuf::from("unused"),
            None,
        );
        provider.consume_pcm_chunk(&vec![0u8; 32_000]);
        let result = provider.transcribe(Duration::from_secs(5)).await;
        assert!(result.is_err());
        match &provider.mode {
            SherpaProviderMode::Offline { buffer } => assert!(buffer.lock().is_empty()),
            SherpaProviderMode::Online { .. } => panic!("expected offline provider"),
        }
    }

    #[test]
    fn cancel_clears_buffer_and_bumps_generation() {
        let runtime = Arc::new(SherpaOnnxRuntime::new());
        let provider = SherpaOnnxAsr::new(
            Arc::clone(&runtime),
            "sense-voice-small-zh".into(),
            PathBuf::from("unused"),
            Some("  ZH  ".into()),
        );
        provider.consume_pcm_chunk(&[1, 2, 3, 4]);
        let before = provider.cancel_generation.load(Ordering::SeqCst);
        provider.cancel();
        let after = provider.cancel_generation.load(Ordering::SeqCst);
        assert!(after > before);
        assert!(!runtime.cancel_prepare_requested_for_tests());
        match &provider.mode {
            SherpaProviderMode::Offline { buffer } => assert!(buffer.lock().is_empty()),
            SherpaProviderMode::Online { .. } => panic!("expected offline provider"),
        }
    }

    #[tokio::test]
    async fn cancel_wakes_generation_waiters_without_blocking() {
        let provider = Arc::new(make_provider());
        let generation = provider.cancel_generation.load(Ordering::SeqCst);
        let waiter_provider = Arc::clone(&provider);
        let waiter = tokio::spawn(async move {
            wait_generation_changed(
                &waiter_provider.cancel_generation,
                generation,
                &waiter_provider.cancel_notify,
            )
            .await;
        });
        tokio::task::yield_now().await;
        provider.cancel();
        tokio::time::timeout(Duration::from_secs(1), waiter)
            .await
            .unwrap()
            .unwrap();
    }
}
