use super::*;
use std::time::Duration;
use tokio::sync::Notify;

#[derive(Default)]
struct Stages {
    opening: AtomicBool,
    release_device: Notify,
    fail_open: AtomicBool,
    preparing: Notify,
    preparations: AtomicUsize,
    release_config: Notify,
    connections: AtomicUsize,
    connected: Notify,
    disconnected: AtomicUsize,
    audio: Mutex<Vec<u8>>,
}

struct Recorder(Arc<Stages>);

impl AudioRecorder for Recorder {
    fn start(
        &self,
        _: SessionId,
        _: Arc<DictationContext>,
        consumer: Arc<dyn AudioConsumer>,
        _: Arc<dyn RecordingProgressSink>,
    ) -> BoxFuture<'static, Result<Box<dyn ActiveRecording>, BackendError>> {
        let stages = self.0.clone();
        Box::pin(async move {
            stages.opening.store(true, Ordering::Release);
            stages.release_device.notified().await;
            if stages.fail_open.load(Ordering::Acquire) {
                return Err(BackendError::new(
                    BackendErrorCode::Platform,
                    "device failed",
                ));
            }
            consumer.consume_pcm_chunk(&[1, 2, 3, 4]);
            Ok(Box::new(Recorder(stages)) as Box<dyn ActiveRecording>)
        })
    }
}

impl ActiveRecording for Recorder {
    fn stop(self: Box<Self>) -> BoxFuture<'static, Result<(), BackendError>> {
        Box::pin(async { Ok(()) })
    }
}

impl PendingAudioCapture for Recorder {
    fn commit(
        self: Box<Self>,
        id: SessionId,
        context: Arc<DictationContext>,
        consumer: Arc<dyn AudioConsumer>,
        progress: Arc<dyn RecordingProgressSink>,
    ) -> BoxFuture<'static, Result<Box<dyn ActiveRecording>, BackendError>> {
        self.start(id, context, consumer, progress)
    }
    fn discard(self: Box<Self>) -> BoxFuture<'static, Result<(), BackendError>> {
        Box::pin(async { Ok(()) })
    }
}

struct Cloud(Arc<Stages>);

impl TranscriptionEngine for Cloud {
    fn prepare(
        self: Arc<Self>,
        _: SessionId,
        _: Arc<DictationContext>,
    ) -> BoxFuture<'static, Result<Arc<dyn PreparedTranscription>, BackendError>> {
        Box::pin(async move {
            self.0.preparations.fetch_add(1, Ordering::SeqCst);
            self.0.preparing.notify_one();
            self.0.release_config.notified().await;
            Ok(self as Arc<dyn PreparedTranscription>)
        })
    }

    fn start(
        &self,
        _: SessionId,
        _: Arc<DictationContext>,
        _: Arc<dyn TextStreamSink>,
    ) -> BoxFuture<'static, Result<Arc<dyn TranscriptionSession>, BackendError>> {
        panic!("the first credential snapshot must be reused")
    }
}

impl PreparedTranscription for Cloud {
    fn start(
        &self,
        _: Arc<dyn TextStreamSink>,
    ) -> BoxFuture<'static, Result<Arc<dyn TranscriptionSession>, BackendError>> {
        let stages = self.0.clone();
        Box::pin(async move {
            stages.connections.fetch_add(1, Ordering::SeqCst);
            stages.connected.notify_one();
            Ok(stages as Arc<dyn TranscriptionSession>)
        })
    }
}

impl AudioConsumer for Stages {
    fn consume_pcm_chunk(&self, bytes: &[u8]) {
        self.audio.lock().unwrap().extend_from_slice(bytes);
    }
}

impl TranscriptionSession for Stages {
    fn finish(&self) -> BoxFuture<'static, Result<TranscriptOutput, BackendError>> {
        unreachable!()
    }

    fn cancel(&self) -> BoxFuture<'static, Result<(), BackendError>> {
        self.disconnected.fetch_add(1, Ordering::SeqCst);
        Box::pin(async { Ok(()) })
    }
}

fn fixture(stages: &Arc<Stages>) -> PipelineDictationEngine {
    PipelineDictationEngine::new(
        Arc::new(Recorder(stages.clone())),
        Arc::new(Cloud(stages.clone())),
        noop_polisher(),
    )
    .with_async_startup_spawner(Arc::new(crate::TokioTaskSpawner))
}

fn cloud_context() -> DictationContext {
    let mut ctx = (*raw_dictation_context()).clone();
    ctx.asr.provider_type = crate::SHARED_CLOUD_ASR_PROVIDER_TYPES[0].into();
    ctx.recording.transcribe_after_stop = false;
    ctx
}

#[tokio::test]
async fn cold_open_overlaps_only_configuration_and_a_failed_device_never_connects() {
    for fail in [false, true] {
        let stages = Arc::new(Stages::default());
        let engine = fixture(&stages);
        let id = SessionId::new();
        let starting = tokio::spawn(engine.start(
            id,
            Arc::new(cloud_context()),
            Arc::new(RecordingProgress::default()),
        ));
        tokio::time::timeout(Duration::from_secs(2), stages.preparing.notified())
            .await
            .unwrap();
        assert!(stages.opening.load(Ordering::Acquire));
        assert_eq!(stages.connections.load(Ordering::Acquire), 0);
        stages.fail_open.store(fail, Ordering::Release);
        if fail {
            stages.release_config.notify_one();
            tokio::task::yield_now().await;
        }
        stages.release_device.notify_one();
        let result = tokio::time::timeout(Duration::from_secs(2), starting)
            .await
            .unwrap()
            .unwrap();
        if fail {
            assert_eq!(result.unwrap_err().message, "device failed");
            assert_eq!(stages.connections.load(Ordering::Acquire), 0);
        } else {
            result.unwrap();
            assert_eq!(stages.connections.load(Ordering::Acquire), 0);
            stages.release_config.notify_one();
            tokio::time::timeout(Duration::from_secs(2), stages.connected.notified())
                .await
                .unwrap();
            assert_eq!(*stages.audio.lock().unwrap(), [1, 2, 3, 4]);
            engine.cancel(id).await.unwrap();
            assert_eq!(stages.disconnected.load(Ordering::Acquire), 1);
        }
        assert_eq!(stages.preparations.load(Ordering::Acquire), 1);
    }
}

#[tokio::test]
async fn an_armed_microphone_connects_while_promoting_and_failed_promotion_closes_once() {
    for fail in [false, true] {
        let stages = Arc::new(Stages::default());
        let engine = fixture(&stages);
        let id = SessionId::new();
        let mut ctx = cloud_context();
        ctx.recording.capture_generation = Some(42);
        ctx.recording.low_latency = true;
        ctx.recording.feedback = crate::CaptureFeedback::microphone(false, false);
        let starting = tokio::spawn(engine.start_with_audio_capture(
            id,
            Arc::new(ctx),
            Arc::new(RecordingProgress::default()),
            Box::new(Recorder(stages.clone())),
        ));
        stages.release_config.notify_one();
        tokio::time::timeout(Duration::from_secs(2), stages.connected.notified())
            .await
            .unwrap();
        assert!(stages.opening.load(Ordering::Acquire));
        assert!(stages.audio.lock().unwrap().is_empty());
        stages.fail_open.store(fail, Ordering::Release);
        stages.release_device.notify_one();
        let result = tokio::time::timeout(Duration::from_secs(2), starting)
            .await
            .unwrap()
            .unwrap();
        if fail {
            assert_eq!(result.unwrap_err().message, "device failed");
            assert!(stages.audio.lock().unwrap().is_empty());
        } else {
            result.unwrap();
            assert_eq!(*stages.audio.lock().unwrap(), [1, 2, 3, 4]);
            engine.cancel(id).await.unwrap();
        }
        assert_eq!(stages.preparations.load(Ordering::Acquire), 1);
        assert_eq!(stages.connections.load(Ordering::Acquire), 1);
        assert_eq!(stages.disconnected.load(Ordering::Acquire), 1);
    }
}
