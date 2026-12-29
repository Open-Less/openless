//! Manual, reproducible dispatch benchmark. No desktop, hardware, credentials,
//! or external services are involved. All delays are controlled test inputs.
use super::*;
use crate::ports::{
    ActiveRecording, AudioConsumer, AudioRecorder, PreparedTranscription, RecordingProgressSink,
    TextStreamSink, TranscriptOutput, TranscriptionEngine, TranscriptionSession,
};
use std::time::{Duration, Instant};
use tokio::sync::Notify;

#[derive(Default)]
struct Probe {
    events: Mutex<Vec<(&'static str, Instant)>>,
    ready: Notify,
}

impl Probe {
    fn mark(&self, label: &'static str) {
        self.events.lock().unwrap().push((label, Instant::now()));
    }
}

impl HostActions for Probe {
    fn nonactivating_dictation_feedback(&self) -> bool {
        true
    }

    fn request(&self, action: HostAction) -> Result<(), BackendError> {
        if action == HostAction::ShowDictationFeedback {
            self.mark("feedback");
        }
        Ok(())
    }
}

impl TextInserter for Probe {
    fn capture_target_for_session(&self, _: SessionId) -> Option<crate::ports::CapturedTextTarget> {
        std::thread::sleep(Duration::from_millis(30));
        self.mark("target");
        None
    }

    fn begin(
        &self,
        id: SessionId,
        ctx: Arc<DictationContext>,
    ) -> BoxFuture<'static, Result<Arc<dyn TextInsertionSession>, BackendError>> {
        FakeInserter.begin(id, ctx)
    }
}

struct Microphone(Arc<Probe>);
impl ActiveRecording for Microphone {
    fn stop(self: Box<Self>) -> BoxFuture<'static, Result<(), BackendError>> {
        boxed(async { Ok(()) })
    }
}

impl AudioRecorder for Microphone {
    fn start(
        &self,
        _: SessionId,
        _: Arc<DictationContext>,
        consumer: Arc<dyn AudioConsumer>,
        progress: Arc<dyn RecordingProgressSink>,
    ) -> BoxFuture<'static, Result<Box<dyn ActiveRecording>, BackendError>> {
        let probe = self.0.clone();
        boxed(async move {
            probe.mark("open");
            tokio::time::sleep(Duration::from_millis(40)).await;
            consumer.consume_pcm_chunk(&[0, 1].repeat(1600));
            progress.publish_level(0, 0.0)?;
            probe.mark("pcm");
            Ok(Box::new(Self(probe)) as Box<dyn ActiveRecording>)
        })
    }
}

impl TranscriptionEngine for Probe {
    fn prepare(
        self: Arc<Self>,
        _: SessionId,
        _: Arc<DictationContext>,
    ) -> BoxFuture<'static, Result<Arc<dyn PreparedTranscription>, BackendError>> {
        boxed(async move {
            self.mark("prepare");
            tokio::time::sleep(Duration::from_millis(25)).await;
            Ok(Arc::new(Connection(self)) as Arc<dyn PreparedTranscription>)
        })
    }

    fn start(
        &self,
        _: SessionId,
        _: Arc<DictationContext>,
        _: Arc<dyn TextStreamSink>,
    ) -> BoxFuture<'static, Result<Arc<dyn TranscriptionSession>, BackendError>> {
        panic!("the prepared session must be reused")
    }
}

struct Connection(Arc<Probe>);

impl PreparedTranscription for Connection {
    fn start(
        &self,
        _: Arc<dyn TextStreamSink>,
    ) -> BoxFuture<'static, Result<Arc<dyn TranscriptionSession>, BackendError>> {
        let probe = self.0.clone();
        boxed(async move {
            probe.mark("connect");
            let server = tokio::net::TcpListener::bind("127.0.0.1:0").await.unwrap();
            let url = format!("ws://{}", server.local_addr().unwrap());
            let (server, client) = tokio::join!(
                async {
                    let (socket, _) = server.accept().await.unwrap();
                    tokio::time::sleep(Duration::from_millis(50)).await;
                    tokio_tungstenite::accept_async(socket).await.unwrap()
                },
                tokio_tungstenite::connect_async(url),
            );
            drop(server);
            drop(client.unwrap());
            probe.mark("connected");
            Ok(probe as Arc<dyn TranscriptionSession>)
        })
    }
}

impl AudioConsumer for Probe {
    fn consume_pcm_chunk(&self, pcm: &[u8]) {
        assert_eq!(pcm, [0, 1].repeat(1600));
        self.mark("asr_pcm");
        self.ready.notify_one();
    }
}

impl TranscriptionSession for Probe {
    fn finish(&self) -> BoxFuture<'static, Result<TranscriptOutput, BackendError>> {
        unreachable!()
    }
    fn cancel(&self) -> BoxFuture<'static, Result<(), BackendError>> {
        boxed(async { Ok(()) })
    }
}

#[tokio::test]
#[ignore = "manual timings with a simulated device and loopback WebSocket"]
async fn profile_hotkey_to_asr() {
    let mut times = std::collections::BTreeMap::<&str, Vec<u128>>::new();
    for _ in 0..11 {
        let (mut test, _) = backend();
        let probe = Arc::new(Probe::default());
        test.backend.deps.host_actions = probe.clone();
        test.backend.deps.text_inserter = probe.clone();
        test.backend.deps.dictation_engine = Arc::new(
            crate::PipelineDictationEngine::new(
                Arc::new(Microphone(probe.clone())),
                probe.clone(),
                Arc::new(crate::testing::FixtureTextPolisher::successful("unused")),
            )
            .with_async_startup_spawner(Arc::new(TokioTaskSpawner)),
        );
        let core = Arc::new(test.backend);
        let mut prefs = core.get_preferences();
        prefs.hotkey.mode = crate::HotkeyMode::Hold;
        prefs.dictation_hotkey = crate::shared_types::ShortcutBinding {
            primary: "F11".into(),
            modifiers: vec!["ctrl".into()],
        };
        prefs.low_latency_dictation_enabled = false;
        prefs.audio_cue_on_record = false;
        prefs.mute_during_recording = false;
        core.set_preferences(prefs).unwrap();
        core.start().await.unwrap();
        let at = Instant::now();
        let task = core.submit_dictation_hotkey_edge(
            DictationHotkeyEdge::Pressed { press_id: 1, at },
            Default::default(),
        );
        probe.mark("receiver_return");
        let CliDispatchOutcome::DictationStarted(id) = task.await.unwrap() else {
            panic!("test key did not start")
        };
        probe.mark("recording");
        tokio::time::timeout(Duration::from_secs(3), probe.ready.notified())
            .await
            .unwrap();
        core.cancel_dictation(Some(id)).await.unwrap();
        for &(label, timestamp) in probe.events.lock().unwrap().iter() {
            times
                .entry(label)
                .or_default()
                .push(timestamp.duration_since(at).as_micros());
        }
    }
    for (label, mut samples) in times {
        samples.sort_unstable();
        assert_eq!(samples.len(), 11, "exactly one {label} per press");
        println!(
            "startup stage={label} n=11 median_us={} p90_us={}",
            samples[5], samples[9]
        );
    }
}

#[tokio::test]
async fn nonactivating_feedback_is_requested_once_before_foreground_capture() {
    let (mut test, _) = backend();
    let probe = Arc::new(Probe::default());
    test.backend.deps.host_actions = probe.clone();
    test.backend.deps.text_inserter = probe.clone();
    let core = Arc::new(test.backend);
    let mut prefs = core.get_preferences();
    prefs.hotkey.mode = crate::HotkeyMode::Hold;
    prefs.dictation_hotkey = crate::shared_types::ShortcutBinding {
        primary: "F11".into(),
        modifiers: vec!["ctrl".into()],
    };
    core.set_preferences(prefs).unwrap();
    core.start().await.unwrap();
    let starting = core.submit_dictation_hotkey_edge(
        DictationHotkeyEdge::Pressed {
            press_id: 55,
            at: Instant::now(),
        },
        Default::default(),
    );
    assert!(
        probe.events.lock().unwrap().is_empty(),
        "the native edge receiver must yield before host I/O"
    );
    let CliDispatchOutcome::DictationStarted(id) = starting.await.unwrap() else {
        panic!("test key did not start")
    };
    let events: Vec<_> = probe
        .events
        .lock()
        .unwrap()
        .iter()
        .map(|pair| pair.0)
        .collect();
    assert_eq!(events, ["feedback", "target"]);
    core.cancel_dictation(Some(id)).await.unwrap();
}
