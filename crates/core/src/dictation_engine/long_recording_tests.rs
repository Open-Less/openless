//! Whole-pipeline tests use synthetic PCM without waiting for wall-clock audio.
use super::*;
use crate::ports::{PolishOutput, TranscriptOutput};
use std::sync::atomic::AtomicUsize;

struct Archive {
    pcm: Arc<Vec<u8>>,
    discarded: Arc<AtomicBool>,
}

impl RecordingArchive for Archive {
    fn pcm_byte_len(&self) -> BoxFuture<'static, Result<u64, BackendError>> {
        let len = self.pcm.len() as u64;
        Box::pin(async move { Ok(len) })
    }
    fn is_available(&self) -> bool {
        !self.discarded.load(Ordering::Acquire)
    }
    fn read_pcm(&self) -> BoxFuture<'static, Result<Vec<u8>, BackendError>> {
        let pcm = Arc::clone(&self.pcm);
        Box::pin(async move { Ok((*pcm).clone()) })
    }
    fn read_pcm_range(
        &self,
        offset: u64,
        len: usize,
    ) -> BoxFuture<'static, Result<Vec<u8>, BackendError>> {
        let pcm = Arc::clone(&self.pcm);
        Box::pin(async move {
            let start = usize::try_from(offset).unwrap_or(usize::MAX).min(pcm.len());
            let end = start.saturating_add(len).min(pcm.len());
            Ok(pcm[start..end].to_vec())
        })
    }
    fn discard(&self) -> BoxFuture<'static, Result<(), BackendError>> {
        self.discarded.store(true, Ordering::Release);
        Box::pin(async { Ok(()) })
    }
}

struct Recording(Arc<Archive>);
impl ActiveRecording for Recording {
    fn archive(&self) -> Option<Arc<dyn RecordingArchive>> {
        Some(self.0.clone())
    }
    fn stop(self: Box<Self>) -> BoxFuture<'static, Result<(), BackendError>> {
        Box::pin(async { Ok(()) })
    }
}

struct Recorder(Arc<Archive>);
impl AudioRecorder for Recorder {
    fn start(
        &self,
        _: SessionId,
        _: Arc<DictationContext>,
        consumer: Arc<dyn AudioConsumer>,
        _: Arc<dyn RecordingProgressSink>,
    ) -> BoxFuture<'static, Result<Box<dyn ActiveRecording>, BackendError>> {
        let archive = Arc::clone(&self.0);
        Box::pin(async move {
            for chunk in archive.pcm.chunks(64 * 1024) {
                consumer.consume_pcm_chunk(chunk);
            }
            Ok(Box::new(Recording(archive)) as Box<dyn ActiveRecording>)
        })
    }
}

struct Asr {
    first: Result<String, BackendError>,
    received: Arc<Mutex<Vec<Vec<u8>>>>,
    calls: AtomicUsize,
}
struct AsrSession {
    result: Result<String, BackendError>,
    received: Arc<Mutex<Vec<Vec<u8>>>>,
    index: usize,
}
impl AudioConsumer for AsrSession {
    fn consume_pcm_chunk(&self, pcm: &[u8]) {
        self.received.lock().unwrap()[self.index].extend_from_slice(pcm);
    }
}
impl TranscriptionSession for AsrSession {
    fn finish(&self) -> BoxFuture<'static, Result<TranscriptOutput, BackendError>> {
        let result = self.result.clone();
        let duration_ms = crate::long_recording::duration_ms(
            self.received.lock().unwrap()[self.index].len() as u64,
        );
        Box::pin(async move { result.map(|text| TranscriptOutput { text, duration_ms }) })
    }
    fn cancel(&self) -> BoxFuture<'static, Result<(), BackendError>> {
        Box::pin(async { Ok(()) })
    }
}
impl TranscriptionEngine for Asr {
    fn start(
        &self,
        _: SessionId,
        _: Arc<DictationContext>,
        _: Arc<dyn TextStreamSink>,
    ) -> BoxFuture<'static, Result<Arc<dyn TranscriptionSession>, BackendError>> {
        let index = self.calls.fetch_add(1, Ordering::AcqRel);
        self.received.lock().unwrap().push(Vec::new());
        let result = if index == 0 {
            self.first.clone()
        } else {
            Ok(format!("segment-{index}"))
        };
        let session = AsrSession {
            result,
            received: Arc::clone(&self.received),
            index,
        };
        Box::pin(async move { Ok(Arc::new(session) as Arc<dyn TranscriptionSession>) })
    }
}

#[derive(Default)]
struct Polisher {
    inputs: Mutex<Vec<String>>,
    fail_once: AtomicBool,
    fail_always: bool,
}
impl TextPolisher for Polisher {
    fn polish(
        &self,
        _: SessionId,
        context: Arc<DictationContext>,
        input: String,
        partials: Arc<dyn TextStreamSink>,
    ) -> BoxFuture<'static, Result<PolishOutput, BackendError>> {
        assert!(!context.polish.llm_thinking_enabled);
        self.inputs.lock().unwrap().push(input.clone());
        let failed = self.fail_once.swap(false, Ordering::AcqRel) || self.fail_always;
        Box::pin(async move {
            partials.publish(TextStreamChunk {
                text: "UNVERIFIED_PARTIAL".into(),
                offset: 0,
            })?;
            if failed {
                Err(BackendError::new(
                    BackendErrorCode::Provider,
                    "llmResponseIncomplete",
                ))
            } else {
                Ok(PolishOutput::text(input))
            }
        })
    }
    fn cancel(&self, _: SessionId) -> BoxFuture<'static, Result<(), BackendError>> {
        Box::pin(async { Ok(()) })
    }
}

#[derive(Default)]
struct Progress(Mutex<Vec<EngineProgress>>, bool);
impl EngineProgressSink for Progress {
    fn publish(&self, _: SessionId, progress: EngineProgress) -> Result<(), BackendError> {
        if self.1 && matches!(progress, EngineProgress::TranscriptDelta(ref delta) if delta.is_final) {
            return Err(BackendError::new(BackendErrorCode::Persistence, "checkpoint unavailable"));
        }
        self.0.lock().unwrap().push(progress);
        Ok(())
    }
}

fn audio(seconds: usize) -> Arc<Vec<u8>> {
    let mut pcm = vec![1; seconds * crate::DICTATION_SAMPLE_RATE as usize * 2];
    pcm[..4].copy_from_slice(&[1, 0, 2, 0]);
    let len = pcm.len();
    pcm[len - 4..].copy_from_slice(&[8, 0, 9, 0]);
    Arc::new(pcm)
}

async fn run(
    pcm: Arc<Vec<u8>>,
    first: Result<String, BackendError>,
    polisher: Arc<dyn TextPolisher>,
    raw: bool,
) -> (
    Result<EngineResult, EngineFailure>,
    Arc<Archive>,
    Arc<Asr>,
    Arc<Progress>,
) {
    run_with_progress(pcm, first, polisher, raw, Arc::new(Progress::default())).await
}

async fn run_with_progress(
    pcm: Arc<Vec<u8>>, first: Result<String, BackendError>, polisher: Arc<dyn TextPolisher>,
    raw: bool, progress: Arc<Progress>,
) -> (Result<EngineResult, EngineFailure>, Arc<Archive>, Arc<Asr>, Arc<Progress>) {
    let archive = Arc::new(Archive {
        pcm,
        discarded: Arc::new(AtomicBool::new(false)),
    });
    let asr = Arc::new(Asr {
        first,
        received: Default::default(),
        calls: AtomicUsize::new(0),
    });
    let engine =
        PipelineDictationEngine::new(Arc::new(Recorder(archive.clone())), asr.clone(), polisher);
    let mut context = DictationContext::default();
    context.recording.archive_successful_recording = false;
    context.recording.transcribe_after_stop = true;
    context.asr_fallback = None;
    context.asr.provider_id = "fixture-asr".into();
    context.asr.provider_type = "fixture-asr".into();
    context.polish.polish_skip_max_chars = 0;
    context.polish.llm_thinking_enabled = true;
    context.llm.provider_id = "long-http-fixture".into();
    context.llm.provider_type = "custom".into();
    context.llm.model = Some("fixture-model".into());
    if raw {
        context.polish.mode = crate::PolishMode::Raw;
        context.polish.style_system_prompt =
            crate::style_packs::default_style_system_prompt_for_mode(crate::PolishMode::Raw);
    }
    let id = SessionId::new();
    engine
        .start(id, Arc::new(context), progress.clone())
        .await
        .unwrap();
    let result = engine.finish(id, progress.clone()).await;
    (result, archive, asr, progress)
}

#[tokio::test]
async fn failed_final_checkpoint_skips_polish_and_keeps_recovery_material() {
    let polisher = Arc::new(Polisher::default());
    let progress = Arc::new(Progress(Mutex::default(), true));
    let (result, archive, _, _) = run_with_progress(
        audio(301), Ok("recoverable".into()), polisher.clone(), false, progress,
    ).await;
    let failure = result.unwrap_err();
    assert_eq!(failure.error.code, BackendErrorCode::Persistence);
    assert_eq!(failure.raw_text.as_deref(), Some("recoverable"));
    assert_eq!(failure.has_audio_recording, Some(true));
    assert!(archive.is_available());
    assert!(polisher.inputs.lock().unwrap().is_empty());
}

#[tokio::test]
async fn long_recording_thirty_one_minutes_keeps_audio_and_retries_only_llm() {
    let raw = format!("{}尾部必须保留", "中文长录音。\n".repeat(3_000));
    let polisher = Arc::new(Polisher {
        fail_once: AtomicBool::new(true),
        ..Default::default()
    });
    let (result, archive, asr, progress) =
        run(audio(31 * 60), Ok(raw.clone()), polisher.clone(), false).await;
    let result = result.unwrap();
    assert_eq!(result.duration_ms, 31 * 60 * 1_000);
    assert_eq!(result.raw_text, raw);
    assert!(result.polished_text.ends_with("尾部必须保留"));
    assert!(!result.polish_failed);
    assert_eq!(result.has_audio_recording, Some(true));
    assert!(!archive.discarded.load(Ordering::Acquire));
    assert_eq!(asr.calls.load(Ordering::Acquire), 1);
    let inputs = polisher.inputs.lock().unwrap();
    assert_eq!(inputs[0], inputs[1]);
    assert_eq!(inputs[1..].concat(), raw);
    assert!(inputs.iter().all(|text| text.chars().count() <= 4_000));
    let events = progress.0.lock().unwrap();
    assert!(!events
        .iter()
        .any(|event| matches!(event, EngineProgress::PolishDelta(delta) if !delta.is_final)));
    assert_eq!(events.iter().filter(|event| matches!(event, EngineProgress::PolishDelta(delta) if delta.is_final && delta.text.ends_with("尾部必须保留"))).count(), 1);
}

#[tokio::test]
async fn long_recording_asr_disconnect_replays_every_minute_from_start_through_tail() {
    let pcm = audio(31 * 60 + 1);
    let (result, archive, asr, _) = run(
        pcm.clone(),
        Err(BackendError::new(
            BackendErrorCode::Provider,
            "stream disconnected",
        )),
        Arc::new(Polisher::default()),
        false,
    )
    .await;
    let result = result.unwrap();
    let received = asr.received.lock().unwrap();
    assert_eq!(received.len(), 33);
    assert_eq!(received[1..].concat(), *pcm);
    assert!(received[1..]
        .iter()
        .all(|chunk| chunk.len() <= crate::long_recording::RECOVERY_CHUNK_BYTES));
    assert!(result.raw_text.starts_with("segment-1\n"));
    assert!(result.polished_text.ends_with("segment-32"));
    assert!(!archive.discarded.load(Ordering::Acquire));
}

#[tokio::test]
async fn long_recording_failed_llm_retains_whole_raw_text_and_original_audio() {
    let raw = format!("{}last-detail", "original detail. ".repeat(1_500));
    let polisher = Arc::new(Polisher {
        fail_always: true,
        ..Default::default()
    });
    let (result, archive, asr, _) = run(audio(301), Ok(raw.clone()), polisher.clone(), false).await;
    let result = result.unwrap();
    assert!(result.polish_failed);
    assert_eq!(result.raw_text, raw);
    assert_eq!(result.polished_text, raw);
    assert_eq!(asr.calls.load(Ordering::Acquire), 1);
    assert_eq!(polisher.inputs.lock().unwrap().len(), 2);
    assert!(!archive.discarded.load(Ordering::Acquire));
}

#[tokio::test]
async fn long_recording_threshold_keeps_normal_audio_policy_through_exactly_five_minutes() {
    for (seconds, retained) in [(300, false), (301, true)] {
        let (result, archive, asr, _) = run(
            audio(seconds),
            Ok("unchanged raw".into()),
            Arc::new(Polisher::default()),
            true,
        )
        .await;
        let result = result.unwrap();
        assert_eq!(result.polished_text, "unchanged raw");
        assert_eq!(archive.is_available(), retained);
        assert_eq!(asr.calls.load(Ordering::Acquire), 1);
    }
}

#[tokio::test]
async fn long_recording_real_http_truncation_is_retried_without_typing_partial_output() {
    use crate::{
        CredentialKey, CredentialNamespace, CredentialStore, InMemoryCredentialStore, SecretValue,
    };
    use tokio::{
        io::{AsyncReadExt, AsyncWriteExt},
        net::TcpListener,
    };
    let listener = TcpListener::bind("127.0.0.1:0").await.unwrap();
    let endpoint = format!("http://{}/v1", listener.local_addr().unwrap());
    let requests = Arc::new(Mutex::new(Vec::<String>::new()));
    let seen = requests.clone();
    let server = tokio::spawn(async move {
        loop {
            let (mut socket, _) = listener.accept().await.unwrap();
            let mut request = Vec::new();
            let mut buffer = [0; 8192];
            let (body_at, length) = loop {
                let count = socket.read(&mut buffer).await.unwrap();
                if count == 0 {
                    return;
                }
                request.extend_from_slice(&buffer[..count]);
                if let Some(end) = request.windows(4).position(|window| window == b"\r\n\r\n") {
                    let header = std::str::from_utf8(&request[..end]).unwrap();
                    let length = header
                        .lines()
                        .find_map(|line| {
                            line.split_once(':')
                                .filter(|(name, _)| name.eq_ignore_ascii_case("content-length"))
                                .map(|(_, value)| value.trim().parse::<usize>().unwrap())
                        })
                        .unwrap();
                    break (end + 4, length);
                }
            };
            while request.len() < body_at + length {
                let count = socket.read(&mut buffer).await.unwrap();
                assert_ne!(count, 0);
                request.extend_from_slice(&buffer[..count]);
            }
            let request: serde_json::Value =
                serde_json::from_slice(&request[body_at..body_at + length]).unwrap();
            let prompt = request["messages"].as_array().unwrap().last().unwrap()["content"]
                .as_str()
                .unwrap();
            assert!(!prompt.contains("…[truncated]"));
            let input = prompt
                .split_once("<speech>\n")
                .unwrap()
                .1
                .split_once("\n</speech>")
                .unwrap()
                .0
                .to_string();
            let first = {
                let mut seen = seen.lock().unwrap();
                let first = seen.is_empty();
                seen.push(input.clone());
                first
            };
            let content = if first {
                "UNVERIFIED_HALF"
            } else {
                input.as_str()
            };
            let delta =
                serde_json::json!({"choices":[{"delta":{"content":content},"finish_reason":null}]});
            let terminal = serde_json::json!({"choices":[{"delta":{},"finish_reason":if first {"length"} else {"stop"}}]});
            let body = format!("data: {delta}\n\ndata: {terminal}\n\ndata: [DONE]\n\n");
            let response = format!("HTTP/1.1 200 OK\r\nContent-Type: text/event-stream\r\nContent-Length: {}\r\nConnection: close\r\n\r\n{body}", body.len());
            let _ = socket.write_all(response.as_bytes()).await;
        }
    });
    let credentials = Arc::new(InMemoryCredentialStore::default());
    for (account, value) in [
        (
            crate::credentials::LLM_API_KEY_ACCOUNT,
            "fixture-key".to_string(),
        ),
        (crate::credentials::LLM_ENDPOINT_ACCOUNT, endpoint),
    ] {
        credentials
            .write(
                CredentialKey::new(
                    CredentialNamespace::Llm,
                    Some("long-http-fixture".into()),
                    account,
                )
                .unwrap(),
                SecretValue::new(value),
            )
            .await
            .unwrap();
    }
    let raw = format!("{}FINAL_COMPLETE_DETAIL", "全文内容。\n".repeat(3_000));
    let polisher = Arc::new(crate::SharedCloudTextPolisher::new(credentials));
    let (result, archive, asr, progress) = run(audio(301), Ok(raw.clone()), polisher, false).await;
    server.abort();
    let result = result.unwrap();
    assert!(!result.polish_failed);
    assert!(result.polished_text.ends_with("FINAL_COMPLETE_DETAIL"));
    assert!(!result.polished_text.contains("UNVERIFIED_HALF"));
    assert_eq!(asr.calls.load(Ordering::Acquire), 1);
    assert!(archive.is_available());
    let requests = requests.lock().unwrap();
    assert_eq!(requests[0], requests[1]);
    assert_eq!(requests[1..].concat(), raw);
    assert!(!progress
        .0
        .lock()
        .unwrap()
        .iter()
        .any(|event| matches!(event, EngineProgress::PolishDelta(delta) if !delta.is_final)));
}

/// Routes each start by provider type: the primary fails once and then
/// answers, the backup always returns an empty transcript.
struct RoutedLongAsr {
    primary: &'static str,
    primary_calls: AtomicUsize,
    started: Mutex<Vec<String>>,
}
struct FixedSession(Result<String, BackendError>);
impl AudioConsumer for FixedSession {
    fn consume_pcm_chunk(&self, _: &[u8]) {}
}
impl TranscriptionSession for FixedSession {
    fn finish(&self) -> BoxFuture<'static, Result<TranscriptOutput, BackendError>> {
        let result = self.0.clone();
        Box::pin(async move { result.map(|text| TranscriptOutput { text, duration_ms: 60_000 }) })
    }
    fn cancel(&self) -> BoxFuture<'static, Result<(), BackendError>> {
        Box::pin(async { Ok(()) })
    }
}
impl TranscriptionEngine for RoutedLongAsr {
    fn start(
        &self,
        _: SessionId,
        context: Arc<DictationContext>,
        _: Arc<dyn TextStreamSink>,
    ) -> BoxFuture<'static, Result<Arc<dyn TranscriptionSession>, BackendError>> {
        let provider = context.asr.provider_type.clone();
        self.started.lock().unwrap().push(provider.clone());
        let result = if provider == self.primary {
            match self.primary_calls.fetch_add(1, Ordering::AcqRel) {
                0 => Err(BackendError::new(BackendErrorCode::Provider, "quota exhausted")),
                index => Ok(format!("primary-{index}")),
            }
        } else {
            Ok(String::new())
        };
        Box::pin(async move { Ok(Arc::new(FixedSession(result)) as Arc<dyn TranscriptionSession>) })
    }
}

struct OfflinePolisher;
impl TextPolisher for OfflinePolisher {
    fn polish(
        &self,
        _: SessionId,
        _: Arc<DictationContext>,
        _: String,
        _: Arc<dyn TextStreamSink>,
    ) -> BoxFuture<'static, Result<PolishOutput, BackendError>> {
        Box::pin(async {
            let mut offline = BackendError::new(BackendErrorCode::Provider, "offline");
            offline.retryable = true;
            Err(offline)
        })
    }
    fn cancel(&self, _: SessionId) -> BoxFuture<'static, Result<(), BackendError>> {
        Box::pin(async { Ok(()) })
    }
}

#[tokio::test]
async fn long_recording_primary_recovery_after_an_empty_backup_is_classified_as_primary() {
    for (primary, backup, polish_failed) in [
        ("whisper", "sherpa-onnx-local", true),
        ("sherpa-onnx-local", "whisper", false),
    ] {
        let archive = Arc::new(Archive {
            pcm: audio(301),
            discarded: Arc::new(AtomicBool::new(false)),
        });
        let asr = Arc::new(RoutedLongAsr {
            primary,
            primary_calls: AtomicUsize::new(0),
            started: Mutex::default(),
        });
        let engine = PipelineDictationEngine::new(
            Arc::new(Recorder(archive.clone())),
            asr.clone(),
            Arc::new(OfflinePolisher),
        );
        let mut context = DictationContext::default();
        context.recording.archive_successful_recording = false;
        context.recording.transcribe_after_stop = true;
        context.asr_fallback = None;
        context.asr = crate::ProviderInvocation::new(primary, primary);
        context.failover = crate::channel_failover::Plan::for_test(
            vec![crate::ProviderInvocation::new(backup, backup)],
            vec![],
        );
        context.polish.polish_skip_max_chars = 0;
        assert!(context.can_retry_asr(), "{primary} must have its backup");
        let progress = Arc::new(Progress::default());
        let id = SessionId::new();
        engine.start(id, Arc::new(context), progress.clone()).await.unwrap();
        let result = engine.finish(id, progress).await.unwrap();
        let started = asr.started.lock().unwrap();
        assert!(started.iter().any(|provider| provider == backup), "{started:?}");
        assert!(result.raw_text.contains("primary-"), "{}", result.raw_text);
        // The recovered primary, not the empty backup, decides whether an
        // offline polish failure is reported.
        assert_eq!(result.polish_failed, polish_failed, "{primary} -> {backup}");
    }
}

struct SequenceAsr {
    outcomes: Mutex<std::collections::VecDeque<Result<String, BackendError>>>,
    received: Arc<Mutex<Vec<Vec<u8>>>>,
    cancels: Arc<AtomicUsize>,
    started_notify: Option<Arc<tokio::sync::Notify>>,
    release_first: Option<Arc<tokio::sync::Notify>>,
}
struct SequenceAsrSession {
    index: usize,
    outcome: Result<String, BackendError>,
    received: Arc<Mutex<Vec<Vec<u8>>>>,
    cancels: Arc<AtomicUsize>,
    release: Option<Arc<tokio::sync::Notify>>,
}
impl AudioConsumer for SequenceAsrSession {
    fn consume_pcm_chunk(&self, pcm: &[u8]) {
        self.received.lock().unwrap()[self.index].extend_from_slice(pcm);
    }
}
impl TranscriptionSession for SequenceAsrSession {
    fn asr_call_label(&self) -> Option<crate::AsrCallLabel> {
        Some(crate::AsrCallLabel::new(
            "volcengine",
            Some("bigmodel".into()),
        ))
    }
    fn finish(&self) -> BoxFuture<'static, Result<TranscriptOutput, BackendError>> {
        let outcome = self.outcome.clone();
        let duration_ms = crate::long_recording::duration_ms(
            self.received.lock().unwrap()[self.index].len() as u64,
        );
        let release = self.release.clone();
        Box::pin(async move {
            if let Some(release) = release {
                release.notified().await;
            }
            outcome.map(|text| TranscriptOutput { text, duration_ms })
        })
    }
    fn cancel(&self) -> BoxFuture<'static, Result<(), BackendError>> {
        self.cancels.fetch_add(1, Ordering::AcqRel);
        if let Some(release) = &self.release {
            release.notify_waiters();
        }
        Box::pin(async { Ok(()) })
    }
}
impl TranscriptionEngine for SequenceAsr {
    fn start(
        &self,
        _: SessionId,
        _: Arc<DictationContext>,
        _: Arc<dyn TextStreamSink>,
    ) -> BoxFuture<'static, Result<Arc<dyn TranscriptionSession>, BackendError>> {
        let mut received = self.received.lock().unwrap();
        let index = received.len();
        received.push(Vec::new());
        drop(received);
        let outcome = self
            .outcomes
            .lock()
            .unwrap()
            .pop_front()
            .unwrap_or_else(|| Ok(format!("chunk-{index}")));
        let release = (index == 0).then(|| self.release_first.clone()).flatten();
        if let Some(notify) = &self.started_notify {
            notify.notify_waiters();
        }
        let received_for_session = Arc::clone(&self.received);
        let cancels_for_session = Arc::clone(&self.cancels);
        Box::pin(async move {
            Ok(Arc::new(SequenceAsrSession {
                index,
                outcome,
                received: received_for_session,
                cancels: cancels_for_session,
                release,
            }) as Arc<dyn TranscriptionSession>)
        })
    }
}

fn volcengine_context(stable: bool) -> DictationContext {
    let mut context = DictationContext::default();
    context.recording.archive_successful_recording = false;
    context.recording.archive_processed = true;
    context.recording.transcribe_after_stop = stable;
    context.asr_fallback = None;
    context.asr = crate::ProviderInvocation::new("volc-id", "volcengine");
    context.polish.polish_skip_max_chars = 0;
    context.llm.provider_id = "llm-id".into();
    context.llm.provider_type = "custom".into();
    context.llm.model = Some("fixture-model".into());
    context
}

fn pcm_bytes(len: usize) -> Arc<Vec<u8>> {
    let mut pcm = vec![1u8; len];
    pcm[..4].copy_from_slice(&[3, 0, 4, 0]);
    pcm[len - 4..].copy_from_slice(&[7, 0, 8, 0]);
    Arc::new(pcm)
}

#[tokio::test]
async fn volcengine_stable_mode_two_minute_recording_chunks_and_retries_only_failed_chunk() {
    let pcm = pcm_bytes(4_047_872); // ~126.5s matching Issue #1439 repro
    let archive = Arc::new(Archive {
        pcm: pcm.clone(),
        discarded: Arc::new(AtomicBool::new(false)),
    });
    let received = Arc::new(Mutex::new(Vec::new()));
    let cancels = Arc::new(AtomicUsize::new(0));
    let timeout_45000081 = BackendError::new(
        BackendErrorCode::Provider,
        "ASR provider failed: Volcengine ASR error 45000081",
    )
    .retryable(true);
    let asr = Arc::new(SequenceAsr {
        outcomes: Mutex::new(std::collections::VecDeque::from([
            Ok("part-1".into()),
            Err(timeout_45000081),
            Ok("part-2".into()),
            Ok("part-3".into()),
        ])),
        received: received.clone(),
        cancels: cancels.clone(),
        started_notify: None,
        release_first: None,
    });
    let polisher = Arc::new(Polisher::default());
    let engine =
        PipelineDictationEngine::new(Arc::new(Recorder(archive.clone())), asr, polisher.clone())
            .without_replay_pacing();
    let progress = Arc::new(Progress::default());
    let id = SessionId::new();
    engine
        .start(id, Arc::new(volcengine_context(true)), progress.clone())
        .await
        .unwrap();
    let result = engine.finish(id, progress).await.unwrap();

    assert_eq!(result.raw_text, "part-1\npart-2\npart-3");
    assert_eq!(
        polisher.inputs.lock().unwrap().as_slice(),
        &["part-1\npart-2\npart-3"]
    );
    let chunks = received.lock().unwrap();
    assert_eq!(
        chunks.len(),
        4,
        "chunk 1, failed chunk 2, retried chunk 2, chunk 3"
    );
    assert_eq!(chunks[0].len(), crate::long_recording::RECOVERY_CHUNK_BYTES);
    assert_eq!(chunks[1].len(), crate::long_recording::RECOVERY_CHUNK_BYTES);
    assert_eq!(chunks[2], chunks[1]);
    assert_eq!(
        chunks[3].len(),
        pcm.len() - 2 * crate::long_recording::RECOVERY_CHUNK_BYTES
    );
    assert_eq!(
        [
            chunks[0].as_slice(),
            chunks[2].as_slice(),
            chunks[3].as_slice()
        ]
        .concat(),
        *pcm
    );
}

#[tokio::test]
async fn volcengine_stable_mode_empty_two_minute_recording_skips_polish_and_duplicate_replay() {
    let pcm = pcm_bytes(4_047_872);
    let archive = Arc::new(Archive {
        pcm,
        discarded: Arc::new(AtomicBool::new(false)),
    });
    let received = Arc::new(Mutex::new(Vec::new()));
    let asr = Arc::new(SequenceAsr {
        outcomes: Mutex::new(std::collections::VecDeque::from([
            Ok(String::new()),
            Ok(String::new()),
            Ok(String::new()),
        ])),
        received: received.clone(),
        cancels: Arc::new(AtomicUsize::new(0)),
        started_notify: None,
        release_first: None,
    });
    let polisher = Arc::new(Polisher::default());
    let engine =
        PipelineDictationEngine::new(Arc::new(Recorder(archive.clone())), asr, polisher.clone())
            .without_replay_pacing();
    let progress = Arc::new(Progress::default());
    let id = SessionId::new();
    engine
        .start(id, Arc::new(volcengine_context(true)), progress.clone())
        .await
        .unwrap();
    let result = engine.finish(id, progress).await.unwrap();

    assert_eq!(result.raw_text, "");
    assert_eq!(result.polished_text, "");
    assert!(polisher.inputs.lock().unwrap().is_empty());
    assert_eq!(received.lock().unwrap().len(), 3);
    assert!(
        archive.is_available(),
        "empty transcript keeps archive for recovery"
    );
}

#[tokio::test]
async fn volcengine_two_minute_normal_mode_45000081_retries_in_sixty_second_chunks() {
    let pcm = pcm_bytes(4_047_872);
    let archive = Arc::new(Archive {
        pcm: pcm.clone(),
        discarded: Arc::new(AtomicBool::new(false)),
    });
    let received = Arc::new(Mutex::new(Vec::new()));
    let timeout_45000081 = BackendError::new(
        BackendErrorCode::Provider,
        "ASR provider failed: Volcengine ASR error 45000081",
    )
    .retryable(true);
    let asr = Arc::new(SequenceAsr {
        outcomes: Mutex::new(std::collections::VecDeque::from([
            Err(timeout_45000081),
            Ok("seg-1".into()),
            Ok("seg-2".into()),
            Ok("seg-3".into()),
        ])),
        received: received.clone(),
        cancels: Arc::new(AtomicUsize::new(0)),
        started_notify: None,
        release_first: None,
    });
    let engine = PipelineDictationEngine::new(
        Arc::new(Recorder(archive)),
        asr,
        Arc::new(Polisher::default()),
    )
    .without_replay_pacing();
    let progress = Arc::new(Progress::default());
    let id = SessionId::new();
    engine
        .start(id, Arc::new(volcengine_context(false)), progress.clone())
        .await
        .unwrap();
    let result = engine.finish(id, progress).await.unwrap();

    assert_eq!(result.raw_text, "seg-1\nseg-2\nseg-3");
    let chunks = received.lock().unwrap();
    assert_eq!(chunks.len(), 4);
    assert_eq!(chunks[0].len(), pcm.len());
    assert_eq!(chunks[1..].concat(), *pcm);
    assert!(chunks[1..]
        .iter()
        .all(|chunk| chunk.len() <= crate::long_recording::RECOVERY_CHUNK_BYTES));
}

#[tokio::test]
async fn volcengine_stable_mode_cancel_during_chunked_replay_stops_without_starting_next_chunk() {
    let pcm = pcm_bytes(4_047_872);
    let archive = Arc::new(Archive {
        pcm,
        discarded: Arc::new(AtomicBool::new(false)),
    });
    let received = Arc::new(Mutex::new(Vec::new()));
    let cancels = Arc::new(AtomicUsize::new(0));
    let started_notify = Arc::new(tokio::sync::Notify::new());
    let release_first = Arc::new(tokio::sync::Notify::new());
    let asr = Arc::new(SequenceAsr {
        outcomes: Mutex::new(std::collections::VecDeque::from([
            Ok("first-chunk".into()),
            Ok("second-chunk".into()),
        ])),
        received: received.clone(),
        cancels: cancels.clone(),
        started_notify: Some(started_notify.clone()),
        release_first: Some(release_first),
    });
    let engine = Arc::new(
        PipelineDictationEngine::new(
            Arc::new(Recorder(archive)),
            asr,
            Arc::new(Polisher::default()),
        )
        .without_replay_pacing(),
    );
    let progress = Arc::new(Progress::default());
    let id = SessionId::new();
    engine
        .start(id, Arc::new(volcengine_context(true)), progress.clone())
        .await
        .unwrap();
    let engine_for_finish = Arc::clone(&engine);
    let progress_for_finish = Arc::clone(&progress);
    let finishing =
        tokio::spawn(async move { engine_for_finish.finish(id, progress_for_finish).await });
    tokio::time::timeout(std::time::Duration::from_secs(2), started_notify.notified())
        .await
        .unwrap();
    engine.cancel(id).await.unwrap();
    let failure = finishing.await.unwrap().unwrap_err();
    assert_eq!(failure.error.code, BackendErrorCode::Cancelled);
    assert_eq!(received.lock().unwrap().len(), 1);
    assert!(cancels.load(Ordering::Acquire) >= 1);
}

#[tokio::test]
async fn volcengine_sixty_seconds_plus_one_sample_rebalances_instead_of_sending_two_byte_tail() {
    let total = crate::long_recording::RECOVERY_CHUNK_BYTES + 2;
    let pcm = pcm_bytes(total);
    let archive = Arc::new(Archive {
        pcm: pcm.clone(),
        discarded: Arc::new(AtomicBool::new(false)),
    });
    let received = Arc::new(Mutex::new(Vec::new()));
    let asr = Arc::new(SequenceAsr {
        outcomes: Mutex::new(std::collections::VecDeque::from([
            Ok("half-1".into()),
            Ok("half-2".into()),
        ])),
        received: received.clone(),
        cancels: Arc::new(AtomicUsize::new(0)),
        started_notify: None,
        release_first: None,
    });
    let engine = PipelineDictationEngine::new(
        Arc::new(Recorder(archive)),
        asr,
        Arc::new(Polisher::default()),
    )
    .without_replay_pacing();
    let progress = Arc::new(Progress::default());
    let id = SessionId::new();
    engine
        .start(id, Arc::new(volcengine_context(true)), progress.clone())
        .await
        .unwrap();
    let result = engine.finish(id, progress).await.unwrap();

    assert_eq!(result.raw_text, "half-1\nhalf-2");
    let chunks = received.lock().unwrap();
    assert_eq!(chunks.len(), 2);
    assert_eq!(chunks[0].len(), 960_002);
    assert_eq!(chunks[1].len(), 960_000);
    assert_eq!(chunks.concat(), *pcm);
}

#[derive(Default)]
struct TrackedArchive {
    pcm: Vec<u8>,
    available: AtomicBool,
    write_error: Option<String>,
    unsupported_len: bool,
    discards: AtomicUsize,
    promotes: AtomicUsize,
    demotes: AtomicUsize,
}

impl TrackedArchive {
    fn new(pcm: Vec<u8>, write_error: Option<String>, unsupported_len: bool) -> Arc<Self> {
        Arc::new(Self {
            pcm,
            available: AtomicBool::new(true),
            write_error,
            unsupported_len,
            discards: AtomicUsize::new(0),
            promotes: AtomicUsize::new(0),
            demotes: AtomicUsize::new(0),
        })
    }
}

impl RecordingArchive for TrackedArchive {
    fn is_available(&self) -> bool {
        self.available.load(Ordering::Acquire)
    }

    fn pcm_byte_len(&self) -> BoxFuture<'static, Result<u64, BackendError>> {
        if self.unsupported_len {
            Box::pin(async {
                Err(BackendError::new(
                    BackendErrorCode::Unsupported,
                    "pcm length unavailable",
                ))
            })
        } else {
            let len = self.pcm.len() as u64;
            Box::pin(async move { Ok(len) })
        }
    }

    fn promote_to_quick_note(&self) -> BoxFuture<'static, Result<(), BackendError>> {
        self.promotes.fetch_add(1, Ordering::AcqRel);
        Box::pin(async { Ok(()) })
    }

    fn demote_to_ordinary_recording(&self) -> BoxFuture<'static, Result<(), BackendError>> {
        self.demotes.fetch_add(1, Ordering::AcqRel);
        Box::pin(async { Ok(()) })
    }

    fn write_error(&self) -> Option<String> {
        self.write_error.clone()
    }

    fn discard(&self) -> BoxFuture<'static, Result<(), BackendError>> {
        self.discards.fetch_add(1, Ordering::AcqRel);
        self.available.store(false, Ordering::Release);
        Box::pin(async { Ok(()) })
    }
}

struct TrackedRecording(Arc<TrackedArchive>);
impl ActiveRecording for TrackedRecording {
    fn archive(&self) -> Option<Arc<dyn RecordingArchive>> {
        Some(self.0.clone())
    }
    fn stop(self: Box<Self>) -> BoxFuture<'static, Result<(), BackendError>> {
        Box::pin(async { Ok(()) })
    }
}

struct TrackedRecorder(Arc<TrackedArchive>);
impl AudioRecorder for TrackedRecorder {
    fn start(
        &self,
        _: SessionId,
        _: Arc<DictationContext>,
        consumer: Arc<dyn AudioConsumer>,
        _: Arc<dyn RecordingProgressSink>,
    ) -> BoxFuture<'static, Result<Box<dyn ActiveRecording>, BackendError>> {
        let archive = Arc::clone(&self.0);
        Box::pin(async move {
            if !archive.pcm.is_empty() {
                consumer.consume_pcm_chunk(&archive.pcm);
            }
            Ok(Box::new(TrackedRecording(archive)) as Box<dyn ActiveRecording>)
        })
    }
}

#[tokio::test]
async fn zero_frame_archive_is_discarded_without_promote_or_demote_across_targets() {
    for (target, archive_successful) in [
        (DictationOutputTarget::ForegroundApp, false),
        (DictationOutputTarget::ForegroundApp, true),
        (DictationOutputTarget::QuickNote, false),
    ] {
        let archive = TrackedArchive::new(Vec::new(), None, false);
        let asr = Arc::new(Asr {
            first: Ok("unused".into()),
            received: Default::default(),
            calls: AtomicUsize::new(0),
        });
        let engine = PipelineDictationEngine::new(
            Arc::new(TrackedRecorder(archive.clone())),
            asr.clone(),
            Arc::new(Polisher::default()),
        );
        let mut context = DictationContext {
            output_target: target,
            ..Default::default()
        };
        context.recording.archive_successful_recording = archive_successful;
        // Record-then-upload must reject an empty capture before starting any ASR session.
        // Live streaming can open a provider before the first callback arrives.
        context.recording.transcribe_after_stop = true;
        let progress = Arc::new(Progress::default());
        let id = SessionId::new();
        engine
            .start(id, Arc::new(context), progress.clone())
            .await
            .unwrap();
        let failure = engine.finish(id, progress).await.unwrap_err();
        assert_eq!(failure.error.code, BackendErrorCode::InvalidArgument);
        assert_eq!(failure.has_audio_recording, Some(false), "{target:?}");
        assert_eq!(archive.promotes.load(Ordering::Acquire), 0, "{target:?}");
        assert_eq!(archive.demotes.load(Ordering::Acquire), 0, "{target:?}");
        assert_eq!(archive.discards.load(Ordering::Acquire), 1, "{target:?}");
        assert!(!archive.is_available(), "{target:?}");
        assert_eq!(asr.calls.load(Ordering::Acquire), 0, "{target:?}");
    }
}

#[tokio::test]
async fn cancelled_quick_note_discards_zero_frame_archive_and_keeps_valid_one() {
    for (pcm, expected_discards) in [(Vec::new(), 1usize), ([1, 0].repeat(1_600), 0)] {
        let archive = TrackedArchive::new(pcm, None, false);
        let engine = PipelineDictationEngine::new(
            Arc::new(TrackedRecorder(archive.clone())),
            Arc::new(Asr {
                first: Ok("unused".into()),
                received: Default::default(),
                calls: AtomicUsize::new(0),
            }),
            Arc::new(Polisher::default()),
        );
        let mut context = DictationContext {
            output_target: DictationOutputTarget::QuickNote,
            ..Default::default()
        };
        context.recording.transcribe_after_stop = true;
        let id = SessionId::new();
        engine
            .start(id, Arc::new(context), Arc::new(Progress::default()))
            .await
            .unwrap();
        engine.cancel(id).await.unwrap();
        assert_eq!(archive.discards.load(Ordering::Acquire), expected_discards);
        assert_eq!(archive.is_available(), expected_discards == 0);
    }
}

#[tokio::test]
async fn write_error_archive_is_not_promoted_or_marked_recoverable_and_unknown_length_is_preserved()
{
    // Write error: neither promoted nor demoted, not discarded, marked non-recoverable.
    let write_err = TrackedArchive::new([1, 0].repeat(1_600), Some("disk full".into()), false);
    let engine = PipelineDictationEngine::new(
        Arc::new(TrackedRecorder(write_err.clone())),
        Arc::new(Asr {
            first: Err(BackendError::new(BackendErrorCode::Provider, "asr failed")),
            received: Default::default(),
            calls: AtomicUsize::new(0),
        }),
        Arc::new(Polisher::default()),
    );
    let context = DictationContext {
        output_target: DictationOutputTarget::QuickNote,
        ..Default::default()
    };
    let progress = Arc::new(Progress::default());
    let id = SessionId::new();
    engine
        .start(id, Arc::new(context), progress.clone())
        .await
        .unwrap();
    let failure = engine.finish(id, progress).await.unwrap_err();
    assert_eq!(failure.has_audio_recording, Some(false));
    assert_eq!(write_err.promotes.load(Ordering::Acquire), 0);
    assert_eq!(write_err.demotes.load(Ordering::Acquire), 0);
    assert_eq!(write_err.discards.load(Ordering::Acquire), 0);

    // Unknown length backend (pcm_byte_len returns Unsupported): never discarded, stays recoverable.
    let unknown = TrackedArchive::new([1, 0].repeat(1_600), None, true);
    let engine = PipelineDictationEngine::new(
        Arc::new(TrackedRecorder(unknown.clone())),
        Arc::new(Asr {
            first: Err(BackendError::new(BackendErrorCode::Provider, "asr failed")),
            received: Default::default(),
            calls: AtomicUsize::new(0),
        }),
        Arc::new(Polisher::default()),
    );
    let progress = Arc::new(Progress::default());
    let id = SessionId::new();
    engine
        .start(id, Arc::new(DictationContext::default()), progress.clone())
        .await
        .unwrap();
    let failure = engine.finish(id, progress).await.unwrap_err();
    assert_eq!(failure.has_audio_recording, Some(true));
    assert_eq!(unknown.discards.load(Ordering::Acquire), 0);
    assert_eq!(unknown.demotes.load(Ordering::Acquire), 1);
    assert!(unknown.is_available());
}
