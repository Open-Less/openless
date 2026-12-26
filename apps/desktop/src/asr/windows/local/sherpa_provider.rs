#![allow(dead_code, unused_imports, unused_variables)]

use std::path::PathBuf;
use std::sync::atomic::{AtomicBool, AtomicU64, Ordering};
use std::sync::Arc;
use std::time::{Duration, Instant};

use anyhow::Result;
use openless_sherpa_engine::worker::{ONLINE_CANCEL_GRACE, ONLINE_CLOSE_TIMEOUT};
use parking_lot::Mutex;
use tokio::sync::{mpsc, oneshot, Notify};
use tokio::task::JoinHandle;

use crate::asr::RawTranscript;

use super::sherpa_runtime::{SherpaOnlineSession, SherpaOnnxRuntime, SherpaTokenEmission};

const ONLINE_QUEUE_CAPACITY: usize = 1024;
const ONLINE_COALESCE_MAX_BYTES: usize = 64 * 1024;
const ONLINE_CANCEL_CLEANUP_LIMIT: Duration = ONLINE_CANCEL_GRACE
    .saturating_add(ONLINE_CLOSE_TIMEOUT)
    .saturating_add(Duration::from_millis(250));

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
    Offline {
        buffer: Mutex<Vec<u8>>,
    },
    Online {
        worker: Mutex<Option<OnlineWorker>>,
        cancelled: Arc<AtomicBool>,
    },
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
            let cancelled = Arc::new(AtomicBool::new(false));
            let cancel_notify = Arc::new(Notify::new());
            let worker = OnlineWorker::spawn(
                session,
                token_handler,
                Arc::clone(&cancelled),
                Arc::clone(&cancel_notify),
            );
            Ok(Self {
                runtime,
                model_alias,
                model_dir,
                language_hint: normalize_language_hint(language_hint),
                mode: SherpaProviderMode::Online {
                    worker: Mutex::new(Some(worker)),
                    cancelled,
                },
                cancel_generation: AtomicU64::new(0),
                cancel_notify,
            })
        } else {
            Ok(Self::new(runtime, model_alias, model_dir, language_hint))
        }
    }

    pub fn execution_mode(&self) -> openless_core::LocalAsrExecutionMode {
        match &self.mode {
            SherpaProviderMode::Offline { .. } => openless_core::LocalAsrExecutionMode::Offline,
            SherpaProviderMode::Online { .. } => openless_core::LocalAsrExecutionMode::Online,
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
            SherpaProviderMode::Online { worker, .. } => worker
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
            SherpaProviderMode::Online { worker, cancelled } => {
                self.transcribe_online(worker, cancelled, audio_timeout)
                    .await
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
        cancelled: &AtomicBool,
        audio_timeout: Duration,
    ) -> Result<RawTranscript> {
        let cancel_generation = self.cancel_generation.load(Ordering::SeqCst);
        if cancelled.load(Ordering::Acquire) {
            anyhow::bail!("sherpa-onnx streaming transcription cancelled");
        }
        let Some(worker) = worker_slot.lock().take() else {
            return Ok(RawTranscript {
                text: String::new(),
                duration_ms: 0,
            });
        };
        let duration_ms = pcm_duration_ms_from_bytes(worker.audio_bytes.load(Ordering::SeqCst));
        let started = Instant::now();
        let result = worker.finish(audio_timeout).await;
        let elapsed_ms = started.elapsed().as_millis().min(u128::from(u64::MAX)) as u64;
        if cancelled.load(Ordering::Acquire)
            || self.cancel_generation.load(Ordering::SeqCst) != cancel_generation
        {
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
        if let SherpaProviderMode::Online { cancelled, .. } = &self.mode {
            cancelled.store(true, Ordering::SeqCst);
        }
        self.cancel_notify.notify_waiters();
        match &self.mode {
            SherpaProviderMode::Offline { buffer } => buffer.lock().clear(),
            SherpaProviderMode::Online { worker, .. } => {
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
            SherpaProviderMode::Online { worker, .. } => {
                if let Some(worker) = worker.lock().as_ref() {
                    worker.send_pcm(pcm);
                }
            }
        }
    }

    fn finish_segment(&self) {
        if let SherpaProviderMode::Online { worker, .. } = &self.mode {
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

fn reap_cancelled_online_task(task: JoinHandle<()>, limit: Duration) {
    if task.is_finished() {
        return;
    }
    let abort_handle = task.abort_handle();
    if let Ok(handle) = tokio::runtime::Handle::try_current() {
        handle.spawn(async move {
            if tokio::time::timeout(limit, task).await.is_err() {
                abort_handle.abort();
            }
        });
    } else {
        abort_handle.abort();
    }
}

struct CancelOnlineOnDrop {
    cancelled: Arc<AtomicBool>,
    cancel_notify: Arc<Notify>,
    task: Option<JoinHandle<()>>,
    cleanup_limit: Duration,
}

impl CancelOnlineOnDrop {
    async fn finish_cancelled(&mut self) {
        self.cancelled.store(true, Ordering::SeqCst);
        self.cancel_notify.notify_waiters();
        if let Some(task) = self.task.as_mut() {
            if tokio::time::timeout(self.cleanup_limit, task)
                .await
                .is_err()
            {
                if let Some(task) = self.task.take() {
                    task.abort();
                }
                return;
            }
            self.task = None;
        }
    }
}

impl Drop for CancelOnlineOnDrop {
    fn drop(&mut self) {
        let Some(task) = self.task.take() else {
            return;
        };
        self.cancelled.store(true, Ordering::SeqCst);
        self.cancel_notify.notify_waiters();
        reap_cancelled_online_task(task, self.cleanup_limit);
    }
}

impl Drop for OnlineWorker {
    fn drop(&mut self) {
        self.tx.lock().take();
        self.finish_tx.lock().take();
        if let Some(task) = self.task.lock().take() {
            self.cancelled.store(true, Ordering::SeqCst);
            self.cancel_notify.notify_waiters();
            reap_cancelled_online_task(task, ONLINE_CANCEL_CLEANUP_LIMIT);
        }
    }
}

impl OnlineWorker {
    fn spawn(
        mut session: SherpaOnlineSession,
        token_handler: Option<SherpaTokenHandler>,
        cancelled: Arc<AtomicBool>,
        cancel_notify: Arc<Notify>,
    ) -> Self {
        let (tx, mut rx) = mpsc::channel::<OnlineWorkerMessage>(ONLINE_QUEUE_CAPACITY);
        let (finish_tx, mut finish_rx) = oneshot::channel::<Duration>();
        let (result_tx, result_rx) = oneshot::channel::<Result<String>>();
        let overflow = Arc::new(AtomicBool::new(false));
        let worker_overflow = Arc::clone(&overflow);
        let worker_cancelled = Arc::clone(&cancelled);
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
        self.finish_with_cleanup_limit(audio_timeout, ONLINE_CANCEL_CLEANUP_LIMIT)
            .await
    }

    async fn finish_with_cleanup_limit(
        self,
        audio_timeout: Duration,
        cleanup_limit: Duration,
    ) -> Result<String> {
        let mut cancel_guard = CancelOnlineOnDrop {
            cancelled: Arc::clone(&self.cancelled),
            cancel_notify: Arc::clone(&self.cancel_notify),
            task: self.task.lock().take(),
            cleanup_limit,
        };
        if self.cancelled.load(Ordering::Acquire) {
            self.finish_tx.lock().take();
            self.tx.lock().take();
            cancel_guard.finish_cancelled().await;
            anyhow::bail!("sherpa-onnx streaming transcription cancelled");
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
        let outcome = tokio::select! {
            biased;
            _ = wait_cancelled(&self.cancelled, &self.cancel_notify) => None,
            timed = tokio::time::timeout(audio_timeout, result_rx) => Some(timed),
        };
        match outcome {
            None => {
                cancel_guard.finish_cancelled().await;
                anyhow::bail!("sherpa-onnx streaming transcription cancelled");
            }
            Some(Ok(Ok(result))) => {
                if let Some(task) = cancel_guard.task.take() {
                    let _ = task.await;
                }
                result
            }
            Some(Ok(Err(error))) => {
                cancel_guard.finish_cancelled().await;
                anyhow::bail!("sherpa-onnx streaming worker closed: {error}");
            }
            Some(Err(_)) => {
                cancel_guard.finish_cancelled().await;
                anyhow::bail!("sherpa-onnx streaming transcribe timeout");
            }
        }
    }

    fn cancel(self) {
        #[cfg(feature = "issue-1266-diagnostics")]
        crate::hang_diagnostics::legacy("cancel", "entered");
        self.cancelled.store(true, Ordering::SeqCst);
        self.cancel_notify.notify_waiters();
        self.tx.lock().take();
        self.finish_tx.lock().take();
        // Never block the caller with a synchronous thread join: the async task
        // observes cancellation immediately and runs its grace + online_close
        // cleanup within ONLINE_CANCEL_CLEANUP_LIMIT.
        if let Some(task) = self.task.lock().take() {
            reap_cancelled_online_task(task, ONLINE_CANCEL_CLEANUP_LIMIT);
        }
        #[cfg(feature = "issue-1266-diagnostics")]
        crate::hang_diagnostics::legacy("cancel", "returned");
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

    #[tokio::test]
    async fn cancel_during_transcribe_online_lets_grace_and_close_finish_without_abort() {
        let runtime = Arc::new(SherpaOnnxRuntime::new());
        let cancelled = Arc::new(AtomicBool::new(false));
        let cancel_notify = Arc::new(Notify::new());
        let (tx, mut rx) = mpsc::channel::<OnlineWorkerMessage>(4);
        let (finish_tx, mut finish_rx) = oneshot::channel::<Duration>();
        let (result_tx, result_rx) = oneshot::channel::<Result<String>>();
        let in_flight_started = Arc::new(Notify::new());
        let in_flight_completed = Arc::new(AtomicBool::new(false));
        let closed = Arc::new(AtomicBool::new(false));

        let task_cancelled = Arc::clone(&cancelled);
        let task_notify = Arc::clone(&cancel_notify);
        let task_started = Arc::clone(&in_flight_started);
        let task_completed = Arc::clone(&in_flight_completed);
        let task_closed = Arc::clone(&closed);
        let task = tokio::spawn(async move {
            while rx.recv().await.is_some() {}
            let _ = finish_rx.try_recv();
            let result = run_online_cancellable(&task_cancelled, &task_notify, async {
                task_started.notify_one();
                tokio::time::sleep(Duration::from_millis(30)).await;
                task_completed.store(true, Ordering::SeqCst);
                Ok("partial".to_string())
            })
            .await;
            task_closed.store(true, Ordering::SeqCst);
            let _ = result_tx.send(result);
        });

        let provider = Arc::new(SherpaOnnxAsr {
            runtime,
            model_alias: "zipformer-bilingual-zh-en-streaming".into(),
            model_dir: PathBuf::from("unused"),
            language_hint: None,
            mode: SherpaProviderMode::Online {
                worker: Mutex::new(Some(OnlineWorker {
                    tx: Mutex::new(Some(tx)),
                    finish_tx: Mutex::new(Some(finish_tx)),
                    result_rx: Mutex::new(Some(result_rx)),
                    task: Mutex::new(Some(task)),
                    audio_bytes: AtomicU64::new(3200),
                    overflow: Arc::new(AtomicBool::new(false)),
                    cancelled: Arc::clone(&cancelled),
                    cancel_notify: Arc::clone(&cancel_notify),
                })),
                cancelled: Arc::clone(&cancelled),
            },
            cancel_generation: AtomicU64::new(0),
            cancel_notify: Arc::clone(&cancel_notify),
        });

        let provider_for_transcribe = Arc::clone(&provider);
        let transcribe_task = tokio::spawn(async move {
            provider_for_transcribe
                .transcribe(Duration::from_secs(5))
                .await
        });
        in_flight_started.notified().await;
        // OnlineWorker has already been taken from the slot by transcribe_online;
        // cancel() must still notify the task and let the fast in-flight call and
        // close finish within ONLINE_CANCEL_GRACE instead of aborting immediately.
        provider.cancel();
        let error = transcribe_task.await.unwrap().unwrap_err();
        assert!(format!("{error:#}").contains("cancelled"));
        assert!(in_flight_completed.load(Ordering::SeqCst));
        assert!(closed.load(Ordering::SeqCst));
    }

    #[tokio::test]
    async fn wedged_online_task_is_bounded_by_cleanup_limit_on_cancel() {
        let cancelled = Arc::new(AtomicBool::new(false));
        let cancel_notify = Arc::new(Notify::new());
        let (tx, _rx) = mpsc::channel::<OnlineWorkerMessage>(1);
        let (finish_tx, _finish_rx) = oneshot::channel::<Duration>();
        let (_result_tx, result_rx) = oneshot::channel::<Result<String>>();
        let dropped = Arc::new(AtomicBool::new(false));
        let task_dropped = Arc::clone(&dropped);
        let task = tokio::spawn(async move {
            struct MarkDrop(Arc<AtomicBool>);
            impl Drop for MarkDrop {
                fn drop(&mut self) {
                    self.0.store(true, Ordering::SeqCst);
                }
            }
            let _mark = MarkDrop(task_dropped);
            std::future::pending::<()>().await;
        });
        let worker = OnlineWorker {
            tx: Mutex::new(Some(tx)),
            finish_tx: Mutex::new(Some(finish_tx)),
            result_rx: Mutex::new(Some(result_rx)),
            task: Mutex::new(Some(task)),
            audio_bytes: AtomicU64::new(0),
            overflow: Arc::new(AtomicBool::new(false)),
            cancelled: Arc::clone(&cancelled),
            cancel_notify: Arc::clone(&cancel_notify),
        };
        cancelled.store(true, Ordering::SeqCst);
        cancel_notify.notify_waiters();
        let error = worker
            .finish_with_cleanup_limit(Duration::from_secs(5), Duration::from_millis(30))
            .await
            .unwrap_err();
        assert!(format!("{error:#}").contains("cancelled"));
        tokio::task::yield_now().await;
        assert!(dropped.load(Ordering::SeqCst));
    }
}
