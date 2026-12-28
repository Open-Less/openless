//! Same-machine Core baseline: real persistence and pipeline, fixed PCM + in-process
//! ASR/polisher/inserter. No microphone, network, OS hotkeys, or live editor.
use futures_util::future::BoxFuture;
use openless_core::testing::{
    FixtureAudioRecorder, FixtureTextInserter, FixtureTextPolisher, FixtureTranscriptionEngine,
};
use openless_core::{
    ActiveRecording, AudioConsumer, AudioRecorder, BackendError, DictationContext, HostAction,
    HostActions, RecordingProgressSink, SessionId,
};
use openless_core::{
    BackendConfig, BackendDependencies, InMemoryCredentialStore, InsertOutcome, OpenLessBackend,
    PipelineDictationEngine,
};
use std::{
    path::Path,
    sync::{Arc, Mutex},
    time::Instant,
};

type Stamp = Arc<Mutex<Option<Instant>>>;
#[derive(Default)]
struct Host {
    show: Stamp,
    hide: Stamp,
}
impl HostActions for Host {
    fn request(&self, action: HostAction) -> Result<(), BackendError> {
        match action {
            HostAction::ShowDictationFeedback => {
                self.show.lock().unwrap().get_or_insert_with(Instant::now);
            }
            HostAction::HideDictationFeedback => {
                self.hide.lock().unwrap().get_or_insert_with(Instant::now);
            }
            _ => {}
        }
        Ok(())
    }
}
struct FirstPcm(Stamp, Arc<dyn AudioConsumer>);
impl AudioConsumer for FirstPcm {
    fn consume_pcm_chunk(&self, pcm: &[u8]) {
        self.0.lock().unwrap().get_or_insert_with(Instant::now);
        self.1.consume_pcm_chunk(pcm);
    }
}
struct Recorder(FixtureAudioRecorder, Stamp);
impl AudioRecorder for Recorder {
    fn start(
        &self,
        id: SessionId,
        ctx: Arc<DictationContext>,
        consumer: Arc<dyn AudioConsumer>,
        progress: Arc<dyn RecordingProgressSink>,
    ) -> BoxFuture<'static, Result<Box<dyn ActiveRecording>, BackendError>> {
        self.0.start(
            id,
            ctx,
            Arc::new(FirstPcm(self.1.clone(), consumer)),
            progress,
        )
    }
}

async fn run(dir: &Path) -> Result<(), Box<dyn std::error::Error>> {
    let asr = FixtureTranscriptionEngine::successful("fixture", 250);
    let pcm = [128i16, -128]
        .repeat(2000)
        .iter()
        .flat_map(|v| v.to_le_bytes())
        .collect::<Vec<_>>();
    let host = Arc::new(Host::default());
    let first_pcm = Stamp::default();
    let backend = OpenLessBackend::new(
        BackendConfig {
            data_dir: dir.into(),
            ..Default::default()
        },
        BackendDependencies {
            host_actions: host.clone(),
            dictation_engine: Arc::new(PipelineDictationEngine::new(
                Arc::new(Recorder(
                    FixtureAudioRecorder::new(vec![pcm.clone()], vec![(250, 0.2)]),
                    first_pcm.clone(),
                )),
                Arc::new(asr.clone()),
                Arc::new(FixtureTextPolisher::successful("fixture")),
            )),
            text_inserter: Arc::new(FixtureTextInserter::with_outcome(InsertOutcome::Inserted)),
            credential_store: Arc::new(InMemoryCredentialStore::default()),
            ..BackendDependencies::unsupported()
        },
    )?;
    backend.start().await?;
    let (mut show_ms, mut pcm_ms, mut hide_ms) = (vec![], vec![], vec![]);
    let mut start_ms = Vec::new();
    let mut stop_ms = Vec::new();
    for i in 0..101 {
        let t = Instant::now();
        let id = backend.start_dictation().await?;
        let start = t.elapsed();
        let show = host
            .show
            .lock()
            .unwrap()
            .take()
            .expect("missing show request")
            - t;
        let first = first_pcm.lock().unwrap().take().expect("missing first PCM") - t;
        let t = Instant::now();
        let result = backend.stop_dictation_session(id).await?;
        let stop = t.elapsed();
        let hide = host
            .hide
            .lock()
            .unwrap()
            .take()
            .expect("missing hide request")
            - t;
        assert_eq!(result.raw_text, "fixture");
        assert_eq!(result.inserted, InsertOutcome::Inserted.into_status());
        if i > 0 {
            show_ms.push(show.as_secs_f64() * 1000.);
            pcm_ms.push(first.as_secs_f64() * 1000.);
            hide_ms.push(hide.as_secs_f64() * 1000.);
            start_ms.push(start.as_secs_f64() * 1000.);
            stop_ms.push(stop.as_secs_f64() * 1000.);
        }
    }
    let received = asr.pcm();
    assert_eq!(received.len(), pcm.len() * 101);
    assert!(received
        .chunks_exact(pcm.len())
        .eq(std::iter::repeat_n(pcm.as_slice(), 101)));
    backend.shutdown().await?;
    for (stage, mut samples) in [
        ("core_to_show_request", show_ms),
        ("core_to_fixture_first_pcm", pcm_ms),
        ("stop_to_hide_request", hide_ms),
        ("core_start_return", start_ms),
        ("core_stop_return", stop_ms),
    ] {
        samples.sort_by(f64::total_cmp);
        println!(
            "{stage}: n=100 p50={:.2} p95={:.2} max={:.2} ms",
            samples[49], samples[94], samples[99]
        );
    }
    Ok(())
}

/// Fixed input and process-local warmup make the per-delta and finalization
/// costs comparable without depending on a service, editor, or audio device.
fn text_latency() {
    use openless_core::shared_types::ChineseScriptPreference as Script;
    use openless_core::streaming_insert::apply_chinese_script_preference;
    use openless_core::prompts::{selection_response_body, selection_user_prompt};
    use std::hint::black_box;

    let prompt = "請檢查 src/main.rs 的輸入與輸出，保留 foo_bar。\n修復錯誤後執行測試。";
    let deltas: Vec<String> = prompt.chars().map(|c| c.to_string()).collect();
    fn measure(label: &str, mut work: impl FnMut()) {
        work();
        let mut micros = Vec::new();
        for _ in 0..21 {
            let begin = Instant::now();
            work();
            micros.push(begin.elapsed().as_secs_f64() * 1e6);
        }
        micros.sort_by(f64::total_cmp);
        println!("{label} n=21 p50={:.2} p95={:.2} us", micros[10], micros[19]);
    }
    measure("finish_plain", || {
        assert_eq!(selection_response_body(black_box(prompt)), prompt);
    });
    let echo = selection_user_prompt(prompt);
    measure("finish_echo", || {
        assert_eq!(selection_response_body(black_box(&echo)), prompt);
    });
    let simplified: String = deltas.iter().map(|delta| {
        apply_chinese_script_preference(delta, Script::Simplified)
    }).collect();
    assert_eq!(simplified, "请检查 src/main.rs 的输入与输出，保留 foo_bar。\n修复错误后执行测试。");
    measure("convert_traditional_text", || {
        let text = apply_chinese_script_preference(black_box(&simplified), Script::Traditional);
        assert_eq!(text, prompt);
    });
    measure("convert_simplified_deltas", || {
        for fragment in &deltas {
            black_box(apply_chinese_script_preference(black_box(fragment), Script::Simplified));
        }
    });
}

#[tokio::main(flavor = "current_thread")]
async fn main() -> Result<(), Box<dyn std::error::Error>> {
    if std::env::args().nth(1).as_deref() == Some("--text") {
        text_latency();
        return Ok(());
    }
    let dir = std::env::temp_dir().join(format!("openless-latency-{}", uuid::Uuid::new_v4()));
    std::fs::create_dir(&dir)?;
    let result = run(&dir).await;
    std::fs::remove_dir_all(dir)?;
    result
}
