use super::*;

use std::sync::atomic::{AtomicUsize, Ordering};
use std::sync::OnceLock;

use openless_core::credentials::{
    ChannelKind, ChannelMutation, ChannelMutationResult, CredentialKey, CredentialNamespace,
    CredentialStore, SecretValue,
};
use openless_core::ports::PolishOutput;
use openless_core::{
    BackendConfig, BackendDependencies, BackendRepositories, DictationEngineRouter,
    PipelineDictationEngine,
};

use crate::credentials::MemoryVaultStorage;

#[test]
fn native_speech_routing_depends_only_on_protocol() {
    assert_eq!(
        native_provider_wire_name("apple-speech"),
        Some(APPLE_SPEECH_CHANNEL_ID)
    );
    assert_eq!(native_provider_wire_name("volcengine"), None);
    assert_eq!(
        native_provider_wire_name(IOS_SENSEVOICE_PROVIDER_TYPE),
        Some(IOS_SENSEVOICE_CHANNEL_ID)
    );
}

fn temp_dir(label: &str) -> PathBuf {
    let dir = std::env::temp_dir().join(format!(
        "openless-ios-voice-{label}-{}",
        Uuid::new_v4()
    ));
    std::fs::create_dir_all(&dir).unwrap();
    dir
}

struct EventCollector {
    events: Mutex<Vec<Value>>,
    notify: tokio::sync::Notify,
}

impl EventCollector {
    fn new() -> Self {
        Self {
            events: Mutex::new(Vec::new()),
            notify: tokio::sync::Notify::new(),
        }
    }

    fn push(&self, value: Value) {
        self.events.lock().unwrap().push(value);
        self.notify.notify_waiters();
    }

    fn snapshot(&self) -> Vec<Value> {
        self.events.lock().unwrap().clone()
    }
}

fn collector_registry() -> &'static Mutex<HashMap<u64, Arc<EventCollector>>> {
    static REGISTRY: OnceLock<Mutex<HashMap<u64, Arc<EventCollector>>>> = OnceLock::new();
    REGISTRY.get_or_init(|| Mutex::new(HashMap::new()))
}

static NEXT_COLLECTOR_ID: AtomicU64 = AtomicU64::new(1);

extern "C" fn collect_event(context: u64, ptr: *const u8, len: usize) {
    let bytes = unsafe { std::slice::from_raw_parts(ptr, len) };
    let Ok(val) = serde_json::from_slice::<Value>(bytes) else {
        return;
    };
    let collector = collector_registry().lock().unwrap().get(&context).cloned();
    if let Some(collector) = collector {
        collector.push(val);
    }
}

extern "C" fn noop_pcm(_ctx: u64, _session: *const c_char, _pcm: *const u8, _len: usize) {}

struct BrokerFixture {
    context_id: u64,
    broker: Arc<NativeBroker>,
    collector: Arc<EventCollector>,
}

impl BrokerFixture {
    fn new() -> Self {
        let context_id = NEXT_COLLECTOR_ID.fetch_add(1, Ordering::AcqRel);
        let collector = Arc::new(EventCollector::new());
        collector_registry()
            .lock()
            .unwrap()
            .insert(context_id, Arc::clone(&collector));
        let broker = Arc::new(NativeBroker::new(NativeCallbacks {
            event: Some(collect_event),
            audio: Some(noop_pcm),
            context: context_id,
        }));
        Self {
            context_id,
            broker,
            collector,
        }
    }
}

impl Drop for BrokerFixture {
    fn drop(&mut self) {
        self.broker.close();
        collector_registry().lock().unwrap().remove(&self.context_id);
    }
}

struct ScriptedTranscriptionEngine {
    starts: AtomicUsize,
    finish_mode: Mutex<FinishMode>,
}

enum FinishMode {
    Immediate(Result<String, BackendError>),
    BlockFirstUntilCancelled {
        first_entered: Arc<tokio::sync::Notify>,
        first_cancelled: Arc<tokio::sync::Notify>,
        subsequent_text: String,
    },
}

impl ScriptedTranscriptionEngine {
    fn immediate(result: Result<String, BackendError>) -> Self {
        Self {
            starts: AtomicUsize::new(0),
            finish_mode: Mutex::new(FinishMode::Immediate(result)),
        }
    }

    fn blocking_first(
        first_entered: Arc<tokio::sync::Notify>,
        first_cancelled: Arc<tokio::sync::Notify>,
        subsequent_text: impl Into<String>,
    ) -> Self {
        Self {
            starts: AtomicUsize::new(0),
            finish_mode: Mutex::new(FinishMode::BlockFirstUntilCancelled {
                first_entered,
                first_cancelled,
                subsequent_text: subsequent_text.into(),
            }),
        }
    }

    fn start_count(&self) -> usize {
        self.starts.load(Ordering::Acquire)
    }
}

struct ScriptedTranscriptionSession {
    cancel_notify: Arc<tokio::sync::Notify>,
    cancelled: Arc<AtomicBool>,
    behavior: SessionBehavior,
}

enum SessionBehavior {
    Immediate(Result<String, BackendError>),
    BlockUntilCancelled {
        entered: Arc<tokio::sync::Notify>,
        cancelled_out: Arc<tokio::sync::Notify>,
    },
}

impl AudioConsumer for ScriptedTranscriptionSession {
    fn consume_pcm_chunk(&self, _pcm: &[u8]) {}
}

impl TranscriptionSession for ScriptedTranscriptionSession {
    fn finish(&self) -> BoxFuture<'static, Result<TranscriptOutput, BackendError>> {
        match &self.behavior {
            SessionBehavior::Immediate(res) => {
                let res = res.clone();
                Box::pin(async move {
                    res.map(|text| TranscriptOutput {
                        text,
                        duration_ms: 500,
                    })
                })
            }
            SessionBehavior::BlockUntilCancelled { entered, .. } => {
                let entered = Arc::clone(entered);
                let cancel_notify = Arc::clone(&self.cancel_notify);
                let cancelled = Arc::clone(&self.cancelled);
                Box::pin(async move {
                    let notified = cancel_notify.notified();
                    tokio::pin!(notified);
                    notified.as_mut().enable();
                    entered.notify_waiters();
                    if !cancelled.load(Ordering::Acquire) {
                        notified.await;
                    }
                    Err(BackendError::new(
                        BackendErrorCode::Cancelled,
                        "scripted finish cancelled",
                    ))
                })
            }
        }
    }

    fn cancel(&self) -> BoxFuture<'static, Result<(), BackendError>> {
        self.cancelled.store(true, Ordering::Release);
        self.cancel_notify.notify_waiters();
        if let SessionBehavior::BlockUntilCancelled { cancelled_out, .. } = &self.behavior {
            cancelled_out.notify_one();
        }
        Box::pin(async { Ok(()) })
    }
}

impl TranscriptionEngine for ScriptedTranscriptionEngine {
    fn start(
        &self,
        _session_id: SessionId,
        _context: Arc<DictationContext>,
        _partials: Arc<dyn TextStreamSink>,
    ) -> BoxFuture<'static, Result<Arc<dyn TranscriptionSession>, BackendError>> {
        let index = self.starts.fetch_add(1, Ordering::AcqRel);
        let behavior = match &*self.finish_mode.lock().unwrap() {
            FinishMode::Immediate(res) => SessionBehavior::Immediate(res.clone()),
            FinishMode::BlockFirstUntilCancelled {
                first_entered,
                first_cancelled,
                subsequent_text,
            } => {
                if index == 0 {
                    SessionBehavior::BlockUntilCancelled {
                        entered: Arc::clone(first_entered),
                        cancelled_out: Arc::clone(first_cancelled),
                    }
                } else {
                    SessionBehavior::Immediate(Ok(subsequent_text.clone()))
                }
            }
        };
        Box::pin(async move {
            Ok(Arc::new(ScriptedTranscriptionSession {
                cancel_notify: Arc::new(tokio::sync::Notify::new()),
                cancelled: Arc::new(AtomicBool::new(false)),
                behavior,
            }) as Arc<dyn TranscriptionSession>)
        })
    }
}

struct BlockingPolisher {
    calls: AtomicUsize,
    entered: Arc<tokio::sync::Notify>,
    cancelled_ids: Mutex<Vec<SessionId>>,
    active: Mutex<HashMap<SessionId, Arc<tokio::sync::Notify>>>,
    block_first: AtomicBool,
}

impl BlockingPolisher {
    fn new(block_first: bool) -> Self {
        Self {
            calls: AtomicUsize::new(0),
            entered: Arc::new(tokio::sync::Notify::new()),
            cancelled_ids: Mutex::new(Vec::new()),
            active: Mutex::new(HashMap::new()),
            block_first: AtomicBool::new(block_first),
        }
    }

    fn call_count(&self) -> usize {
        self.calls.load(Ordering::Acquire)
    }

    fn cancelled_ids(&self) -> Vec<SessionId> {
        self.cancelled_ids.lock().unwrap().clone()
    }
}

impl TextPolisher for BlockingPolisher {
    fn polish(
        &self,
        session_id: SessionId,
        _context: Arc<DictationContext>,
        raw_text: String,
        _partials: Arc<dyn TextStreamSink>,
    ) -> BoxFuture<'static, Result<PolishOutput, BackendError>> {
        self.calls.fetch_add(1, Ordering::AcqRel);
        if self.block_first.swap(false, Ordering::AcqRel) {
            let cancel_notify = Arc::new(tokio::sync::Notify::new());
            self.active
                .lock()
                .unwrap()
                .insert(session_id, Arc::clone(&cancel_notify));
            let entered = Arc::clone(&self.entered);
            Box::pin(async move {
                let notified = cancel_notify.notified();
                tokio::pin!(notified);
                notified.as_mut().enable();
                entered.notify_waiters();
                notified.await;
                Err(BackendError::new(
                    BackendErrorCode::Cancelled,
                    "mock polisher cancelled",
                ))
            })
        } else {
            Box::pin(async move { Ok(PolishOutput::text(format!("Polished: {raw_text}"))) })
        }
    }

    fn cancel(&self, session_id: SessionId) -> BoxFuture<'static, Result<(), BackendError>> {
        self.cancelled_ids.lock().unwrap().push(session_id);
        if let Some(notify) = self.active.lock().unwrap().remove(&session_id) {
            notify.notify_waiters();
        }
        Box::pin(async { Ok(()) })
    }
}

async fn make_voice_controller(
    root: &std::path::Path,
    transcription: Arc<dyn TranscriptionEngine>,
    traditional_polisher: Arc<dyn TextPolisher>,
    configure_llm: bool,
) -> (Arc<VoiceController>, BrokerFixture) {
    crate::host_filesystem::install();
    crate::host_profiles::platform_policy::install();

    let data_dir = root.join("data");
    let cache_dir = root.join("cache");
    std::fs::create_dir_all(&data_dir).unwrap();
    std::fs::create_dir_all(&cache_dir).unwrap();

    let storage = Arc::new(MemoryVaultStorage::default());
    let credentials = Arc::new(IosCredentialStore::with_storage(storage, None).unwrap());
    let created_llm_id = if configure_llm {
        let created = credentials
            .mutate_channel(ChannelMutation::Create {
                kind: ChannelKind::Llm,
                provider_type: "openai".into(),
                name: "OpenAI".into(),
            })
            .await
            .unwrap();
        let id = match created {
            ChannelMutationResult::Created(id) => id,
            other => panic!("unexpected channel mutation result: {other:?}"),
        };
        credentials
            .write(
                CredentialKey::new(CredentialNamespace::Llm, Some(id.clone()), "ark.api_key")
                    .unwrap(),
                SecretValue::new("sk-test-12345"),
            )
            .await
            .unwrap();
        credentials
            .write(
                CredentialKey::new(CredentialNamespace::Llm, Some(id.clone()), "ark.model_id")
                    .unwrap(),
                SecretValue::new("gpt-4o-mini"),
            )
            .await
            .unwrap();
        Some(id)
    } else {
        None
    };

    let fixture = BrokerFixture::new();
    let sessions = Arc::new(SessionRegistry::default());
    let recorder: Arc<dyn AudioRecorder> = Arc::new(IosAudioRecorder::new(
        data_dir.join("recordings"),
        Arc::clone(&fixture.broker),
        Arc::clone(&sessions),
    ));

    let profile = crate::host_profiles::HostProfiles::ios();
    let config = BackendConfig {
        data_dir,
        cache_dir,
        ..BackendConfig::for_profile(profile)
    };
    let repositories =
        BackendRepositories::open_with_profile(&config.data_dir, &config.platform_profile).unwrap();
    let mut deps = BackendDependencies::unsupported();
    deps.credential_store = credentials.clone();
    let traditional = Arc::new(PipelineDictationEngine::new(
        recorder,
        transcription,
        Arc::clone(&traditional_polisher),
    ));
    deps.dictation_engine = Arc::new(DictationEngineRouter::new(traditional));
    let backend = Arc::new(OpenLessBackend::new_with_repositories(config, deps, repositories).unwrap());
    backend.start().await.unwrap();
    if let Some(llm_id) = created_llm_id {
        backend
            .set_active_provider(ProviderSlot::Llm, llm_id)
            .await
            .unwrap();
    }

    let aux_polisher = Arc::new(SharedAuxiliaryTextPolisher::new(
        credentials.clone(),
        traditional_polisher,
    ));
    let controller = VoiceController::new(
        backend,
        credentials,
        Arc::clone(&fixture.broker),
        sessions,
        aux_polisher,
    );
    (Arc::new(controller), fixture)
}

// A fast keyboard result can precede the SQLite commit. Closing the host
// must drain it before the fixture releases its profile and removes files.
async fn close_voice_controller(
    root: PathBuf,
    controller: Arc<VoiceController>,
    fixture: BrokerFixture,
    last_transcript: Option<&str>,
) {
    controller.backend.shutdown().await.unwrap();
    if let Some(expected) = last_transcript {
        let rows = controller.backend.list_history().unwrap();
        assert_eq!(
            rows.first().map(|row| row.final_text.as_str()),
            Some(expected)
        );
    }
    drop((controller, fixture));
    std::fs::remove_dir_all(root).unwrap();
}

#[test]
fn native_transcribe_finish_timeout_scales_for_long_audio_and_matches_core_rules() {
    assert_eq!(
        native_transcribe_finish_timeout(APPLE_SPEECH_CHANNEL_ID, 1_000),
        Duration::from_secs(30)
    );
    assert_eq!(
        native_transcribe_finish_timeout(IOS_SENSEVOICE_CHANNEL_ID, 1_000),
        Duration::from_secs(30)
    );
    // 5-minute clip must exceed the old 30s hard limit for both engines.
    assert_eq!(
        native_transcribe_finish_timeout(APPLE_SPEECH_CHANNEL_ID, 5 * 60 * 1_000),
        provider_rules::native_transcribe_timeout(APPLE_SPEECH_PROVIDER_TYPE, 5 * 60 * 1_000)
    );
    assert_eq!(
        native_transcribe_finish_timeout(IOS_SENSEVOICE_CHANNEL_ID, 5 * 60 * 1_000),
        provider_rules::native_transcribe_timeout(IOS_SENSEVOICE_PROVIDER_TYPE, 5 * 60 * 1_000)
    );
    // 30-minute clip scales linearly with Core's canonical local ASR budget.
    let thirty_min_ms = 30 * 60 * 1_000;
    let apple_30m = native_transcribe_finish_timeout(APPLE_SPEECH_CHANNEL_ID, thirty_min_ms);
    let sensevoice_30m = native_transcribe_finish_timeout(IOS_SENSEVOICE_CHANNEL_ID, thirty_min_ms);
    assert_eq!(apple_30m, Duration::from_secs(1_090));
    assert_eq!(sensevoice_30m, Duration::from_secs(1_820));
}

#[tokio::test]
async fn native_broker_request_with_timeout_honors_custom_deadline_and_cleans_pending_on_drop() {
    let fixture = BrokerFixture::new();
    let err = fixture
        .broker
        .request_with_timeout(
            "nativeTranscribeFinish",
            json!({ "session": "s-timeout" }),
            Duration::from_millis(30),
        )
        .await
        .unwrap_err();
    assert_eq!(err.code, BackendErrorCode::Platform);
    assert!(err.message.contains("timed out"));
    assert!(fixture.broker.pending.lock().unwrap().is_empty());

    let broker = Arc::clone(&fixture.broker);
    let pending_task = tokio::spawn(async move {
        let _ = broker
            .request_with_timeout(
                "nativeTranscribeFinish",
                json!({ "session": "s-drop" }),
                Duration::from_secs(60),
            )
            .await;
    });
    tokio::time::timeout(Duration::from_secs(1), async {
        loop {
            if !fixture.broker.pending.lock().unwrap().is_empty() {
                break;
            }
            tokio::task::yield_now().await;
        }
    })
    .await
    .unwrap();
    pending_task.abort();
    let _ = pending_task.await;
    assert!(
        fixture.broker.pending.lock().unwrap().is_empty(),
        "dropping a pending request must clean up its broker entry"
    );
}

#[tokio::test]
async fn native_transcription_finish_sends_scaled_timeout_and_wakes_immediately_on_cancel() {
    let fixture = BrokerFixture::new();
    let session = NativeTranscriptionSession {
        broker: Arc::clone(&fixture.broker),
        session_label: "sess-long-30m".into(),
        session_cstr: CString::new("sess-long-30m").unwrap(),
        provider: IOS_SENSEVOICE_CHANNEL_ID,
        bytes_sent: AtomicU64::new(30 * 60 * 32_000),
        cancelled: Arc::new(AtomicBool::new(false)),
        cancel_notify: Arc::new(tokio::sync::Notify::new()),
        forward_lock: Mutex::new(()),
    };

    let finish_fut = session.finish();
    let collector = Arc::clone(&fixture.collector);
    let handle = tokio::spawn(finish_fut);

    let finish_event = tokio::time::timeout(Duration::from_secs(2), async move {
        loop {
            if let Some(ev) = collector
                .snapshot()
                .into_iter()
                .find(|v| v["event"] == "nativeTranscribeFinish")
            {
                return ev;
            }
            collector.notify.notified().await;
        }
    })
    .await
    .unwrap();
    assert_eq!(finish_event["payload"]["durationMs"], 1_800_000);
    assert_eq!(finish_event["payload"]["timeoutMs"], 1_820_000);

    // Cancelling must abort the 1820s finish wait immediately and emit cancel event.
    session.cancel().await.unwrap();
    let err = tokio::time::timeout(Duration::from_secs(1), handle)
        .await
        .expect("finish must wake immediately on cancel")
        .unwrap()
        .unwrap_err();
    assert_eq!(err.code, BackendErrorCode::Cancelled);
    assert!(fixture
        .collector
        .snapshot()
        .iter()
        .any(|v| v["event"] == "nativeTranscribeCancel"
            && v["payload"]["session"] == "sess-long-30m"));
}

#[test]
fn session_registry_bounded_cancel_ring_evicts_oldest_and_blocks_cancelled_bind() {
    let registry = SessionRegistry::with_cancel_capacity(2);
    let _ = registry.cancel_client_session("s1", None);
    let _ = registry.cancel_client_session("s2", None);
    assert!(registry.is_cancelled("s1"));
    assert!(registry.is_cancelled("s2"));
    assert!(!registry.bind_if_not_cancelled("s1".into(), SessionId::new(), true));

    let _ = registry.cancel_client_session("s3", None);
    assert!(!registry.is_cancelled("s1"), "oldest entry must be evicted");
    assert!(registry.is_cancelled("s2"));
    assert!(registry.is_cancelled("s3"));
}

#[tokio::test]
async fn staged_audio_cancelled_before_begin_session_never_starts_or_blocks_next_session() {
    let root = temp_dir("staged-pre-cancel");
    let transcription = Arc::new(ScriptedTranscriptionEngine::immediate(Ok("next ok".into())));
    let polisher = Arc::new(BlockingPolisher::new(false));
    let (controller, fixture) =
        make_voice_controller(&root, transcription.clone(), polisher, false).await;

    let pcm_path = root.join("clip.pcm");
    std::fs::write(&pcm_path, vec![0x10u8; 16_000]).unwrap();

    // Cancel arrives BEFORE processStagedAudio ever starts or enters begin_session.
    controller
        .cancel_dictation(json!({ "session": "sess-cancelled-early" }))
        .await
        .unwrap();

    let err = controller
        .process_staged_audio(json!({
            "session": "sess-cancelled-early",
            "audioPath": pcm_path.to_string_lossy(),
            "mode": "dictation",
            "stylePackId": "builtin.raw"
        }))
        .await
        .unwrap_err();
    assert_eq!(err.code, BackendErrorCode::Cancelled);
    assert_eq!(
        transcription.start_count(),
        0,
        "pre-cancelled staged audio must never start transcription"
    );
    assert!(controller.backend.list_history().unwrap().is_empty());

    // The very next session must succeed unimpeded.
    let next = controller
        .process_staged_audio(json!({
            "session": "sess-next-ok",
            "audioPath": pcm_path.to_string_lossy(),
            "mode": "dictation",
            "stylePackId": "builtin.raw"
        }))
        .await
        .unwrap();
    assert_eq!(next["finalText"], "next ok");
    assert_eq!(transcription.start_count(), 1);

    close_voice_controller(root, controller, fixture, Some("next ok")).await;
}

#[tokio::test]
async fn staged_audio_cancel_during_async_finish_does_not_lock_and_allows_next_session() {
    let root = temp_dir("staged-cancel-finish");
    let first_entered = Arc::new(tokio::sync::Notify::new());
    let first_cancelled = Arc::new(tokio::sync::Notify::new());
    let transcription = Arc::new(ScriptedTranscriptionEngine::blocking_first(
        Arc::clone(&first_entered),
        Arc::clone(&first_cancelled),
        "second session wins",
    ));
    let polisher = Arc::new(BlockingPolisher::new(false));
    let (controller, fixture) =
        make_voice_controller(&root, transcription.clone(), polisher, false).await;

    let pcm_path = root.join("clip.pcm");
    std::fs::write(&pcm_path, vec![0x10u8; 16_000]).unwrap();

    let slow_ctrl = Arc::clone(&controller);
    let slow_path = pcm_path.clone();
    let slow_task = tokio::spawn(async move {
        slow_ctrl
            .process_staged_audio(json!({
                "session": "sess-slow-1",
                "audioPath": slow_path.to_string_lossy(),
                "mode": "dictation",
                "stylePackId": "builtin.raw"
            }))
            .await
    });

    tokio::time::timeout(Duration::from_secs(2), first_entered.notified())
        .await
        .expect("first staged finish should enter");

    // Cancel must not block on the async finish lock.
    tokio::time::timeout(
        Duration::from_secs(2),
        controller.cancel_dictation(json!({ "session": "sess-slow-1" })),
    )
    .await
    .expect("cancel_dictation must not block on async finish")
    .unwrap();
    tokio::time::timeout(Duration::from_secs(2), first_cancelled.notified())
        .await
        .expect("Core transcription session should receive cancel");

    let slow_err = tokio::time::timeout(Duration::from_secs(2), slow_task)
        .await
        .unwrap()
        .unwrap()
        .unwrap_err();
    assert_eq!(slow_err.code, BackendErrorCode::Cancelled);
    assert!(
        !fixture
            .collector
            .snapshot()
            .iter()
            .any(|v| v["event"] == "dictationFinished"
                && v["payload"]["session"] == "sess-slow-1"),
        "cancelled session must not emit dictationFinished"
    );

    // Next session runs cleanly right after cancellation.
    let next = controller
        .process_staged_audio(json!({
            "session": "sess-next-2",
            "audioPath": pcm_path.to_string_lossy(),
            "mode": "dictation",
            "stylePackId": "builtin.raw"
        }))
        .await
        .unwrap();
    assert_eq!(next["finalText"], "second session wins");

    close_voice_controller(root, controller, fixture, Some("second session wins")).await;
}

#[tokio::test]
async fn polish_text_with_session_is_cancellable_and_isolated_per_session() {
    let root = temp_dir("retry-polish-cancel");
    let transcription = Arc::new(ScriptedTranscriptionEngine::immediate(Ok("unused".into())));
    let polisher = Arc::new(BlockingPolisher::new(true));
    let (controller, fixture) =
        make_voice_controller(&root, transcription, polisher.clone(), true).await;

    // 1. Cancel before polishText arrives rejects immediately without calling polisher.
    controller
        .cancel_dictation(json!({ "session": "retry-pre-cancelled" }))
        .await
        .unwrap();
    let pre_err = controller
        .polish_text(json!({
            "session": "retry-pre-cancelled",
            "text": "git status",
            "mode": "dictation",
            "stylePackId": "builtin.light",
            "recordHistory": false,
            "skipCorrections": true,
            "requirePolish": true
        }))
        .await
        .unwrap_err();
    assert_eq!(pre_err.code, BackendErrorCode::Cancelled);
    assert_eq!(polisher.call_count(), 0);

    // 2. Cancel while polishText is in flight cancels the exact polisher SessionId.
    let live_ctrl = Arc::clone(&controller);
    let live_task = tokio::spawn(async move {
        live_ctrl
            .polish_text(json!({
                "session": "retry-live-1",
                "text": "git status",
                "mode": "dictation",
                "stylePackId": "builtin.light",
                "recordHistory": false,
                "skipCorrections": true,
                "requirePolish": true
            }))
            .await
    });
    tokio::time::timeout(Duration::from_secs(2), polisher.entered.notified())
        .await
        .expect("blocking polisher should be entered");

    // A second independent retry session succeeds concurrently and is not affected.
    let next = controller
        .polish_text(json!({
            "session": "retry-live-2",
            "text": "cargo check",
            "mode": "dictation",
            "stylePackId": "builtin.light",
            "recordHistory": false,
            "skipCorrections": true,
            "requirePolish": true
        }))
        .await
        .unwrap();
    assert_eq!(next["finalText"], "Polished: cargo check");
    assert_eq!(next["polishApplied"], true);

    controller
        .cancel_dictation(json!({ "session": "retry-live-1" }))
        .await
        .unwrap();
    let live_err = tokio::time::timeout(Duration::from_secs(2), live_task)
        .await
        .unwrap()
        .unwrap()
        .unwrap_err();
    assert_eq!(live_err.code, BackendErrorCode::Cancelled);
    assert!(
        !polisher.cancelled_ids().is_empty(),
        "polisher.cancel(session_id) must be invoked for the cancelled retry session"
    );

    close_voice_controller(root, controller, fixture, None).await;
}

#[tokio::test]
async fn staged_audio_failure_marks_audio_archived_only_when_core_persisted_wav_and_history() {
    let root = temp_dir("staged-audio-archived-flag");
    let transcription = Arc::new(ScriptedTranscriptionEngine::immediate(Err(
        BackendError::new(BackendErrorCode::Provider, "offline"),
    )));
    let polisher = Arc::new(BlockingPolisher::new(false));
    let (controller, fixture) = make_voice_controller(&root, transcription, polisher, false).await;

    let pcm_path = root.join("clip.pcm");
    std::fs::write(&pcm_path, vec![0x22u8; 16_000]).unwrap();

    // 1. Pre-begin_session failure (unconfigured translation) must NOT claim audioArchived.
    let pre_err = controller
        .process_staged_audio(json!({
            "session": "sess-pre-fail",
            "audioPath": pcm_path.to_string_lossy(),
            "mode": "translation",
            "targetLanguage": "English"
        }))
        .await
        .unwrap_err();
    assert_eq!(pre_err.code, BackendErrorCode::InvalidState);
    assert!(
        pre_err
            .details
            .as_ref()
            .and_then(|d| d.get("audioArchived"))
            .is_none(),
        "pre-begin failure must not report audioArchived"
    );

    // 2. Post-archive transcription failure archives WAV + history and marks audio_archived.
    let post_err = controller
        .process_staged_audio(json!({
            "session": "sess-post-fail",
            "audioPath": pcm_path.to_string_lossy(),
            "mode": "dictation",
            "stylePackId": "builtin.raw"
        }))
        .await
        .unwrap_err();
    assert_eq!(post_err.code, BackendErrorCode::Provider);
    let details = post_err
        .details
        .as_ref()
        .expect("archived failure must carry details");
    assert_eq!(details["audioArchived"], true);
    assert_eq!(details["reason"], "audio_archived");
    let history_id = details["historyId"].as_str().unwrap();
    assert!(
        controller
            .backend
            .data_dir()
            .join("recordings")
            .join(format!("{history_id}.wav"))
            .is_file(),
        "Core must have flushed the failed recording WAV on disk"
    );
    assert!(controller
        .backend
        .list_history()
        .unwrap()
        .iter()
        .any(|item| item.id == history_id && item.has_audio_recording == Some(true)));

    // Verify emit_response carries wire code `audio_archived` and `audioArchived: true`.
    fixture.broker.emit_response("req-post-fail", Err(post_err));
    let response = fixture
        .collector
        .snapshot()
        .into_iter()
        .find(|v| v["kind"] == "response" && v["id"] == "req-post-fail")
        .unwrap();
    assert_eq!(response["ok"], false);
    assert_eq!(response["code"], "audio_archived");
    assert_eq!(response["audioArchived"], true);

    close_voice_controller(root, controller, fixture, None).await;
}
