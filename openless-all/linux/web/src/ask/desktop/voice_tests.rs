//! Hardware/network-free tests through the actual Core Ask capture lifecycle.
use super::*;
use openless_core::ports::*;
use std::sync::atomic::{AtomicUsize, Ordering};
struct Engine {
    entered: Arc<tokio::sync::Notify>,
    startup: Arc<tokio::sync::Semaphore>,
    stopped: Arc<AtomicUsize>,
    finished: Arc<AtomicUsize>,
    stop_notice: Arc<tokio::sync::Notify>,
}
impl Engine {
    fn new() -> Arc<Self> {
        Arc::new(Self {
            entered: Arc::default(),
            startup: Arc::new(tokio::sync::Semaphore::new(0)),
            stopped: Arc::default(),
            finished: Arc::default(),
            stop_notice: Arc::default(),
        })
    }
}
struct Recorder {
    stopped: Arc<AtomicUsize>,
    notice: Arc<tokio::sync::Notify>,
}
impl ActiveRecording for Recorder {
    fn stop(self: Box<Self>) -> BoxFuture<'static, Result<(), BackendError>> {
        Box::pin(async move {
            self.stopped.fetch_add(1, Ordering::AcqRel);
            self.notice.notify_one();
            Ok(())
        })
    }
}
struct Transcript(Arc<AtomicUsize>);
impl AudioConsumer for Transcript {
    fn consume_pcm_chunk(&self, _pcm: &[u8]) {}
}
impl TranscriptionSession for Transcript {
    fn finish(&self) -> BoxFuture<'static, Result<TranscriptOutput, BackendError>> {
        self.0.fetch_add(1, Ordering::AcqRel);
        Box::pin(async {
            Ok(TranscriptOutput {
                text: "spoken draft".into(),
                duration_ms: 120,
            })
        })
    }
    fn cancel(&self) -> BoxFuture<'static, Result<(), BackendError>> {
        Box::pin(async { Ok(()) })
    }
}
impl DictationEngine for Engine {
    fn start(
        &self,
        id: SessionId,
        context: Arc<openless_core::DictationContext>,
        progress: Arc<dyn EngineProgressSink>,
    ) -> BoxFuture<'static, Result<(), BackendError>> {
        openless_core::config::UnsupportedDictationEngine.start(id, context, progress)
    }
    fn finish(
        &self,
        id: SessionId,
        progress: Arc<dyn EngineProgressSink>,
    ) -> BoxFuture<'static, Result<EngineResult, EngineFailure>> {
        openless_core::config::UnsupportedDictationEngine.finish(id, progress)
    }
    fn cancel(&self, _id: SessionId) -> BoxFuture<'static, Result<(), BackendError>> {
        Box::pin(async { Ok(()) })
    }
    fn start_voice_capture(
        &self,
        _id: SessionId,
        context: Arc<openless_core::DictationContext>,
        _partials: Arc<dyn TextStreamSink>,
        _progress: Arc<dyn RecordingProgressSink>,
        _cancel: openless_core::coding_agent::CancellationToken,
    ) -> BoxFuture<'static, Result<VoiceCapture, BackendError>> {
        assert!(!context.recording.archive_enabled);
        assert!(!context.recording.archive_raw && !context.recording.archive_processed);
        assert!(context.polish.prior_turns.is_empty());
        let entered = self.entered.clone();
        // A delayed native start returns a real Core capture only after the
        // test explicitly releases it. No microphone or cloud model is used.
        let gate = self.startup.clone();
        let stopped = self.stopped.clone();
        let notice = self.stop_notice.clone();
        let finished = self.finished.clone();
        Box::pin(async move {
            entered.notify_one();
            gate.acquire_owned().await.unwrap().forget();
            Ok(VoiceCapture {
                recording: Box::new(Recorder { stopped, notice }),
                transcription: Arc::new(Transcript(finished)),
            })
        })
    }
}
#[test]
fn real_capture_retains_early_stop_and_delivers_only_after_core_finalization() {
    let engine = Engine::new();
    let (_directory, runtime, desktop) = super::tests::desktop_with_engine(Some(engine.clone()));
    let mut events = desktop.subscribe();
    desktop.start(Some(71));
    runtime.block_on(async {
        tokio::time::timeout(Duration::from_secs(3), engine.entered.notified())
            .await
            .unwrap();
        desktop.stop();
        engine.startup.add_permits(1);
        let delivery = tokio::time::timeout(Duration::from_secs(3), async {
            loop {
                let (name, packet) = events.recv().await.unwrap();
                let packet: Value = serde_json::from_str(&packet).unwrap();
                if name == "ask:voice" && packet["type"] == "transcribed" {
                    break packet;
                }
                if name == "ask:voice" && packet["type"] == "failed" {
                    panic!("Ask capture failed: {packet}");
                }
            }
        })
        .await
        .unwrap();
        let id: SessionId = serde_json::from_value(delivery["recordingId"].clone()).unwrap();
        assert_eq!(delivery["text"], "spoken draft");
        assert!(desktop.acknowledge(id));
        assert!(!desktop.acknowledge(id));
        assert_eq!(engine.stopped.load(Ordering::Acquire), 1);
        assert_eq!(engine.finished.load(Ordering::Acquire), 1);
        assert!(desktop.backend.snapshot().dictation.session_id.is_none());
    });
}
#[test]
fn native_thread_hide_after_start_stops_capture_inside_the_owned_runtime() {
    let engine = Engine::new();
    let (_directory, runtime, desktop) = super::tests::desktop_with_engine(Some(engine.clone()));
    let mut events = desktop.subscribe();
    engine.startup.add_permits(1);
    desktop.start(None);
    runtime.block_on(async {
        tokio::time::timeout(Duration::from_secs(3), async {
            loop {
                let (name, packet) = events.recv().await.unwrap();
                let packet: Value = serde_json::from_str(&packet).unwrap();
                if name == "capsule:state"
                    && packet["state"] == "recording"
                    && packet["warming"] == false
                {
                    break;
                }
            }
        })
        .await
        .unwrap();
    });
    // Deliberately outside runtime.enter()/block_on(), like HTTP dispatch.
    desktop.hide();
    runtime.block_on(async {
        tokio::time::timeout(Duration::from_secs(3), engine.stop_notice.notified())
            .await
            .unwrap();
    });
    assert_eq!(engine.stopped.load(Ordering::Acquire), 1);
    assert_eq!(engine.finished.load(Ordering::Acquire), 0);
    assert!(desktop.state.lock().unwrap().delivery.is_none());
}

#[test]
fn hiding_during_native_start_drains_the_late_handle_without_transcribing() {
    let engine = Engine::new();
    let (_directory, runtime, desktop) = super::tests::desktop_with_engine(Some(engine.clone()));
    desktop.start(None);
    runtime.block_on(async {
        tokio::time::timeout(Duration::from_secs(3), engine.entered.notified())
            .await
            .unwrap();
        desktop.hide();
        engine.startup.add_permits(1);
        tokio::time::timeout(Duration::from_secs(3), engine.stop_notice.notified())
            .await
            .unwrap();
        assert_eq!(engine.stopped.load(Ordering::Acquire), 1);
        assert_eq!(engine.finished.load(Ordering::Acquire), 0);
        assert!(desktop.state.lock().unwrap().delivery.is_none());
    });
}
