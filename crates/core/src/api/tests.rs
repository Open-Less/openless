mod activation;
mod cancellation;
mod capture;
mod channels;
mod delivery;
mod dictation_reservation;
mod document_permission;
mod history;
mod hotkeys;
mod insertion;
mod lifecycle;
mod recording_overlap;
mod recording_permission;
mod settings;
mod startup_profile;
mod styles;
mod sync_dictation_fence;
mod terminal;
mod translation;
mod vocabulary;
mod voice;

use crate::host_profiles::HostProfileFactories as _;
pub(super) use crate::testing::TestDataDir;
use std::sync::{Arc, Mutex};

use futures_util::future::BoxFuture;

use super::*;
pub(super) use crate::config::{BackendConfig, TokioTaskSpawner};
use crate::errors::BackendError;
pub(super) use crate::ports::{
    boxed, DictationEngine, EditObservationAdapter, EditObservationSink, EngineFailure,
    EngineProgressSink, EngineResult, HostAction, HostActions, HostContextAdapter,
    HostContextCapture, InsertOutcome, InsertWriteResult, TextInserter, TextInsertionSession,
};

fn assert_send_sync<T: Send + Sync>() {}

pub(super) struct TestBackend {
    backend: OpenLessBackend,
    _data_dir: TestDataDir,
}

impl std::ops::Deref for TestBackend {
    type Target = OpenLessBackend;

    fn deref(&self) -> &Self::Target {
        &self.backend
    }
}

#[derive(Default)]
pub(super) struct FakeHost(pub(super) Mutex<Vec<HostAction>>);

impl HostActions for FakeHost {
    fn request(&self, action: HostAction) -> Result<(), BackendError> {
        self.0.lock().unwrap().push(action);
        Ok(())
    }
}

#[derive(Default)]
struct FakeHostContext(
    std::sync::atomic::AtomicUsize,
    std::sync::atomic::AtomicUsize,
);

impl HostContextAdapter for FakeHostContext {
    fn capture(
        &self,
        include_cursor: bool,
    ) -> BoxFuture<'static, Result<HostContextCapture, BackendError>> {
        self.0.fetch_add(1, Ordering::AcqRel);
        if include_cursor {
            self.1.fetch_add(1, Ordering::AcqRel);
        }
        boxed(async move {
            Ok(HostContextCapture {
                front_app: Some("Terminal (com.apple.Terminal)".into()),
                cursor_context: include_cursor.then(|| "before <OPENLESS_CURSOR> after".into()),
            })
        })
    }
}

#[derive(Default)]
struct FakeEditObservation {
    typed_texts: Mutex<Vec<String>>,
    sinks: Mutex<Vec<Arc<dyn EditObservationSink>>>,
}

impl FakeEditObservation {
    fn publish(&self, index: usize, edit: crate::host_document::EditPair) {
        let _ = self.sinks.lock().unwrap()[index].publish(edit);
    }
}

impl EditObservationAdapter for FakeEditObservation {
    fn arm(
        &self,
        typed_text: String,
        sink: Arc<dyn EditObservationSink>,
    ) -> Result<(), BackendError> {
        self.typed_texts.lock().unwrap().push(typed_text);
        self.sinks.lock().unwrap().push(sink);
        Ok(())
    }

    fn disarm(&self) {}
}

struct FakeEngine;

impl DictationEngine for FakeEngine {
    fn start(
        &self,
        _session_id: SessionId,
        _context: Arc<DictationContext>,
        _progress: Arc<dyn EngineProgressSink>,
    ) -> BoxFuture<'static, Result<(), BackendError>> {
        boxed(async { Ok(()) })
    }

    fn finish(
        &self,
        _session_id: SessionId,
        _progress: Arc<dyn EngineProgressSink>,
    ) -> BoxFuture<'static, Result<EngineResult, EngineFailure>> {
        boxed(async {
            Ok(EngineResult {
                corrections_applied: false,
                raw_text: "raw".to_string(),
                asr_transcript: None,
                polished_text: "polished".to_string(),
                polish_source: None,
                duration_ms: 1000,
                provider_failure: None,
                polish_failed: false,
                asr_ms: None,
                polish_ms: None,
                has_audio_recording: None,
                asr_call_label: None,
                llm_call_label: None,
            })
        })
    }

    fn cancel(&self, _session_id: SessionId) -> BoxFuture<'static, Result<(), BackendError>> {
        boxed(async { Ok(()) })
    }
}

struct ControlledDictationEngine {
    release_capture_on_stop: bool,
    cancel_gate: Option<(Arc<tokio::sync::Notify>, Arc<tokio::sync::Notify>)>,
}
impl DictationEngine for ControlledDictationEngine {
    fn start(
        &self,
        id: SessionId,
        ctx: Arc<DictationContext>,
        p: Arc<dyn EngineProgressSink>,
    ) -> BoxFuture<'static, Result<(), BackendError>> {
        FakeEngine.start(id, ctx, p)
    }
    fn stop_recording(&self, _: SessionId) -> BoxFuture<'static, Result<bool, BackendError>> {
        let released = self.release_capture_on_stop;
        boxed(async move { Ok(released) })
    }
    fn finish(
        &self,
        id: SessionId,
        p: Arc<dyn EngineProgressSink>,
    ) -> BoxFuture<'static, Result<EngineResult, EngineFailure>> {
        FakeEngine.finish(id, p)
    }
    fn cancel(&self, _: SessionId) -> BoxFuture<'static, Result<(), BackendError>> {
        let gate = self.cancel_gate.clone();
        boxed(async move {
            if let Some((entered, release)) = gate {
                entered.notify_one();
                release.notified().await;
            }
            Ok(())
        })
    }
}

impl ControlledDictationEngine {
    fn releasing() -> Self {
        Self {
            release_capture_on_stop: true,
            cancel_gate: None,
        }
    }
}

struct FakeInserter;

impl TextInserter for FakeInserter {
    fn begin(
        &self,
        _session_id: SessionId,
        _context: Arc<DictationContext>,
    ) -> BoxFuture<'static, Result<Arc<dyn TextInsertionSession>, BackendError>> {
        boxed(async { Ok(Arc::new(FakeInsertionSession) as Arc<dyn TextInsertionSession>) })
    }
}

struct FakeInsertionSession;

impl TextInsertionSession for FakeInsertionSession {
    fn write(&self, text: String) -> BoxFuture<'static, Result<InsertWriteResult, BackendError>> {
        boxed(async move {
            Ok(InsertWriteResult {
                written_chars: text.chars().count(),
            })
        })
    }

    fn copy(&self, _text: String) -> BoxFuture<'static, Result<(), BackendError>> {
        boxed(async { Ok(()) })
    }

    fn finish(
        &self,
        _final_text: String,
    ) -> BoxFuture<'static, Result<InsertOutcome, BackendError>> {
        boxed(async { Ok(InsertOutcome::Inserted) })
    }

    fn cancel(&self) -> BoxFuture<'static, Result<(), BackendError>> {
        boxed(async { Ok(()) })
    }
}

struct FailingEngine(std::sync::atomic::AtomicUsize);

impl DictationEngine for FailingEngine {
    fn start(
        &self,
        _session_id: SessionId,
        _context: Arc<DictationContext>,
        _progress: Arc<dyn EngineProgressSink>,
    ) -> BoxFuture<'static, Result<(), BackendError>> {
        boxed(async { Ok(()) })
    }

    fn finish(
        &self,
        _session_id: SessionId,
        _progress: Arc<dyn EngineProgressSink>,
    ) -> BoxFuture<'static, Result<EngineResult, EngineFailure>> {
        boxed(async {
            Err(EngineFailure::from(BackendError::new(
                BackendErrorCode::Provider,
                "fixture provider failure",
            )))
        })
    }

    fn cancel(&self, _session_id: SessionId) -> BoxFuture<'static, Result<(), BackendError>> {
        self.0.fetch_add(1, Ordering::AcqRel);
        boxed(async { Ok(()) })
    }
}

struct PolishMetadataFailingEngine;

impl DictationEngine for PolishMetadataFailingEngine {
    fn start(
        &self,
        _session_id: SessionId,
        _context: Arc<DictationContext>,
        _progress: Arc<dyn EngineProgressSink>,
    ) -> BoxFuture<'static, Result<(), BackendError>> {
        boxed(async { Ok(()) })
    }

    fn finish(
        &self,
        _session_id: SessionId,
        _progress: Arc<dyn EngineProgressSink>,
    ) -> BoxFuture<'static, Result<EngineResult, EngineFailure>> {
        boxed(async {
            Err(EngineFailure {
                error: BackendError::new(BackendErrorCode::Provider, "fixture omni failure"),
                stage: EngineFailureStage::Polishing,
                raw_text: Some("omni raw".to_string()),
                duration_ms: Some(900),
                asr_ms: Some(300),
                polish_ms: Some(600),
                has_audio_recording: Some(true),
                asr_call_label: None,
                llm_call_label: None,
            })
        })
    }

    fn cancel(&self, _session_id: SessionId) -> BoxFuture<'static, Result<(), BackendError>> {
        boxed(async { Ok(()) })
    }
}

struct StartFailingEngine;

impl DictationEngine for StartFailingEngine {
    fn start(
        &self,
        _session_id: SessionId,
        _context: Arc<DictationContext>,
        _progress: Arc<dyn EngineProgressSink>,
    ) -> BoxFuture<'static, Result<(), BackendError>> {
        boxed(async {
            Err(BackendError::new(
                BackendErrorCode::Platform,
                "fixture recorder start failure",
            ))
        })
    }

    fn finish(
        &self,
        _session_id: SessionId,
        _progress: Arc<dyn EngineProgressSink>,
    ) -> BoxFuture<'static, Result<EngineResult, EngineFailure>> {
        boxed(async {
            Err(EngineFailure::from(BackendError::new(
                BackendErrorCode::InvalidState,
                "fixture start never completed",
            )))
        })
    }

    fn cancel(&self, _session_id: SessionId) -> BoxFuture<'static, Result<(), BackendError>> {
        boxed(async { Ok(()) })
    }
}

struct BlockingStartEngine {
    entered: Arc<tokio::sync::Notify>,
    release: Arc<tokio::sync::Notify>,
}

impl DictationEngine for BlockingStartEngine {
    fn start(
        &self,
        _session_id: SessionId,
        _context: Arc<DictationContext>,
        _progress: Arc<dyn EngineProgressSink>,
    ) -> BoxFuture<'static, Result<(), BackendError>> {
        let entered = Arc::clone(&self.entered);
        let release = Arc::clone(&self.release);
        boxed(async move {
            entered.notify_one();
            release.notified().await;
            Ok(())
        })
    }

    fn finish(
        &self,
        _session_id: SessionId,
        _progress: Arc<dyn EngineProgressSink>,
    ) -> BoxFuture<'static, Result<EngineResult, EngineFailure>> {
        boxed(async {
            Ok(EngineResult {
                corrections_applied: false,
                raw_text: "raw".to_string(),
                asr_transcript: None,
                polished_text: "polished".to_string(),
                polish_source: None,
                duration_ms: 1000,
                provider_failure: None,
                polish_failed: false,
                asr_ms: None,
                polish_ms: None,
                has_audio_recording: None,
                asr_call_label: None,
                llm_call_label: None,
            })
        })
    }

    fn cancel(&self, _session_id: SessionId) -> BoxFuture<'static, Result<(), BackendError>> {
        boxed(async { Ok(()) })
    }
}

pub(super) fn backend() -> (TestBackend, Arc<FakeHost>) {
    backend_with_original_protection(false)
}

fn backend_with_original_protection(enabled: bool) -> (TestBackend, Arc<FakeHost>) {
    let host = Arc::new(FakeHost::default());
    let data_dir = TestDataDir::new("facade");
    let backend = OpenLessBackend::new(
        BackendConfig {
            data_dir: data_dir.path().to_path_buf(),
            ..BackendConfig::default()
        },
        BackendDependencies {
            host_actions: host.clone(),
            text_inserter: Arc::new(FakeInserter),
            dictation_engine: Arc::new(FakeEngine),
            task_spawner: Arc::new(TokioTaskSpawner),
            credential_store: Arc::new(crate::credentials::InMemoryCredentialStore::default()),
            services: crate::domains::BackendServices::unsupported(),
            local_asr_runtime: None,
            voice_activation_runtime: None,
            github_identity: Default::default(),
            mobile_product_whitelist: false,
            marketplace_config: None,
            selection_runtime: enabled.then(|| {
                Arc::new(crate::testing::FixtureSelectionRuntime::successful(
                    crate::SelectionCapture {
                        text: "fixture".into(),
                        source_app: None,
                    },
                    InsertOutcome::Inserted,
                )) as Arc<dyn crate::SelectionRuntimeAdapter>
            }),
            selection_polisher: enabled.then(|| {
                Arc::new(crate::testing::FixtureTextPolisher::successful("fixture"))
                    as Arc<dyn crate::TextPolisher>
            }),
            qa_runtime: None,
        },
    )
    .unwrap();
    (
        TestBackend {
            backend,
            _data_dir: data_dir,
        },
        host,
    )
}

#[derive(Default)]
struct LessComputerCaptureRuntime {
    request: Mutex<Option<crate::coding_agent::AgentCommand>>,
}

impl crate::coding_agent::CodingAgentProcessAdapter for LessComputerCaptureRuntime {
    fn execute(
        &self,
        request: crate::coding_agent::AgentCommand,
        output: Arc<dyn crate::coding_agent::ProcessOutputSink>,
        _cancel: crate::coding_agent::CancellationToken,
    ) -> BoxFuture<'static, Result<crate::coding_agent::ProcessExit, BackendError>> {
        *self.request.lock().unwrap() = Some(request);
        boxed(async move {
            output.write(crate::coding_agent::ProcessOutputLine {
                stream: crate::coding_agent::ProcessStream::Stdout,
                line: "完成".into(),
            });
            Ok(crate::coding_agent::ProcessExit {
                code: Some(0),
                success: true,
            })
        })
    }
}

#[derive(Default)]
struct VoiceTranscription {
    pcm: Mutex<Vec<u8>>,
    cancelled: std::sync::atomic::AtomicBool,
    starts: AtomicU64,
}

impl crate::ports::AudioConsumer for VoiceTranscription {
    fn consume_pcm_chunk(&self, pcm: &[u8]) {
        self.pcm.lock().unwrap().extend_from_slice(pcm);
    }
}

impl crate::ports::TranscriptionSession for VoiceTranscription {
    fn finish(&self) -> BoxFuture<'static, Result<crate::TranscriptOutput, BackendError>> {
        boxed(async {
            Ok(crate::TranscriptOutput {
                text: "执行语音任务".into(),
                duration_ms: 100,
            })
        })
    }

    fn cancel(&self) -> BoxFuture<'static, Result<(), BackendError>> {
        self.cancelled
            .store(true, std::sync::atomic::Ordering::Release);
        boxed(async { Ok(()) })
    }
}

struct VoiceOnlyEngine(Arc<VoiceTranscription>);

impl DictationEngine for VoiceOnlyEngine {
    fn start(
        &self,
        _session_id: SessionId,
        _context: Arc<DictationContext>,
        _progress: Arc<dyn EngineProgressSink>,
    ) -> BoxFuture<'static, Result<(), BackendError>> {
        boxed(async { Ok(()) })
    }

    fn start_transcription(
        &self,
        _session_id: SessionId,
        _context: Arc<DictationContext>,
        _partials: Arc<dyn TextStreamSink>,
    ) -> BoxFuture<'static, Result<Arc<dyn TranscriptionSession>, BackendError>> {
        self.0.starts.fetch_add(1, Ordering::AcqRel);
        let session: Arc<dyn TranscriptionSession> = self.0.clone();
        boxed(async move { Ok(session) })
    }

    fn finish(
        &self,
        _session_id: SessionId,
        _progress: Arc<dyn EngineProgressSink>,
    ) -> BoxFuture<'static, Result<EngineResult, EngineFailure>> {
        boxed(async { unreachable!("voice-only engine does not run dictation") })
    }

    fn cancel(&self, _session_id: SessionId) -> BoxFuture<'static, Result<(), BackendError>> {
        boxed(async { Ok(()) })
    }
}

struct DictationTranscription {
    text: String,
    partials: Mutex<Option<Arc<dyn TextStreamSink>>>,
    fail_start: std::sync::atomic::AtomicBool,
}

impl crate::ports::AudioConsumer for DictationTranscription {
    fn consume_pcm_chunk(&self, _pcm: &[u8]) {}
}

impl crate::ports::TranscriptionSession for DictationTranscription {
    fn finish(&self) -> BoxFuture<'static, Result<crate::TranscriptOutput, BackendError>> {
        let text = self.text.clone();
        boxed(async move {
            Ok(crate::TranscriptOutput {
                text,
                duration_ms: 100,
            })
        })
    }

    fn cancel(&self) -> BoxFuture<'static, Result<(), BackendError>> {
        boxed(async { Ok(()) })
    }
}

struct DictationOnlyEngine(Arc<DictationTranscription>);

impl DictationEngine for DictationOnlyEngine {
    fn start(
        &self,
        _session_id: SessionId,
        _context: Arc<DictationContext>,
        _progress: Arc<dyn EngineProgressSink>,
    ) -> BoxFuture<'static, Result<(), BackendError>> {
        boxed(async { Ok(()) })
    }

    fn start_transcription(
        &self,
        _session_id: SessionId,
        _context: Arc<DictationContext>,
        partials: Arc<dyn TextStreamSink>,
    ) -> BoxFuture<'static, Result<Arc<dyn TranscriptionSession>, BackendError>> {
        *self.0.partials.lock().unwrap() = Some(partials);
        let session: Arc<dyn TranscriptionSession> = self.0.clone();
        boxed(async move { Ok(session) })
    }

    fn start_voice_capture(
        &self,
        _session_id: SessionId,
        _context: Arc<DictationContext>,
        _partials: Arc<dyn TextStreamSink>,
        _progress: Arc<dyn crate::ports::RecordingProgressSink>,
        _cancel: crate::CancellationToken,
    ) -> BoxFuture<'static, Result<crate::ports::VoiceCapture, BackendError>> {
        let error = if self.0.fail_start.load(Ordering::Acquire) {
            BackendError::new(
                BackendErrorCode::PermissionDenied,
                "microphone permission denied",
            )
        } else {
            BackendError::new(BackendErrorCode::Unsupported, "use the transcription path")
        };
        boxed(async move { Err(error) })
    }

    fn finish(
        &self,
        _session_id: SessionId,
        _progress: Arc<dyn EngineProgressSink>,
    ) -> BoxFuture<'static, Result<EngineResult, EngineFailure>> {
        boxed(async { unreachable!("dictation-only engine does not run dictation") })
    }

    fn cancel(&self, _session_id: SessionId) -> BoxFuture<'static, Result<(), BackendError>> {
        boxed(async { Ok(()) })
    }
}

fn dictation_backend(
    name: &str,
    text: &str,
) -> (
    TestDataDir,
    OpenLessBackend,
    Arc<DictationTranscription>,
    Arc<LessComputerCaptureRuntime>,
) {
    let data_dir = TestDataDir::new(name);
    let transcription = Arc::new(DictationTranscription {
        text: text.into(),
        partials: Mutex::new(None),
        fail_start: std::sync::atomic::AtomicBool::new(false),
    });
    let runtime = Arc::new(LessComputerCaptureRuntime::default());
    let dependencies = BackendDependencies {
        voice_activation_runtime: None,
        host_actions: Arc::new(crate::testing::RecordingHostActions::default()),
        dictation_engine: Arc::new(DictationOnlyEngine(Arc::clone(&transcription))),
        ..BackendDependencies::unsupported()
    };
    dependencies.services.less_computer.bind_runner(Arc::new(
        crate::coding_agent::CodingAgentRunner::new(runtime.clone()),
    ));
    let backend = OpenLessBackend::new(
        BackendConfig {
            data_dir: data_dir.path().to_path_buf(),
            ..BackendConfig::default()
        },
        dependencies,
    )
    .unwrap();
    let mut preferences = backend.get_preferences();
    preferences.testing_features_enabled = true;
    preferences.coding_agent_enabled = true;
    backend.set_preferences(preferences).unwrap();
    (data_dir, backend, transcription, runtime)
}

const DICTATE: LessComputerVoiceOptions = LessComputerVoiceOptions {
    mode: crate::events::LessComputerVoiceMode::Dictate,
    publish_start_error: false,
};

fn less_computer_event_kinds(
    events: &mut crate::events::EventSubscription,
) -> Vec<crate::events::LessComputerEventKind> {
    std::iter::from_fn(|| events.try_recv().ok())
        .filter_map(|event| match event.kind {
            BackendEventKind::LessComputerEvent(event) => Some(event.kind),
            _ => None,
        })
        .collect()
}

fn last_voice_state(
    kinds: &[crate::events::LessComputerEventKind],
) -> &crate::events::LessComputerEventKind {
    kinds
        .iter()
        .rev()
        .find(|kind| {
            matches!(
                kind,
                crate::events::LessComputerEventKind::VoiceState { .. }
            )
        })
        .expect("voice state was published")
}

#[derive(Default)]
pub(super) struct FakeRecordingControl {
    pub(super) requests: Mutex<Vec<(SessionId, crate::events::RecordingControlAction)>>,
}

impl crate::ports::RecordingControlSink for FakeRecordingControl {
    fn request(
        &self,
        session_id: SessionId,
        action: crate::events::RecordingControlAction,
    ) -> Result<(), BackendError> {
        self.requests.lock().unwrap().push((session_id, action));
        Ok(())
    }
}

#[derive(Default)]
pub(super) struct FakeQaControl {
    starts: std::sync::atomic::AtomicUsize,
    pub(super) stops: std::sync::atomic::AtomicUsize,
    pub(super) cancels: std::sync::atomic::AtomicUsize,
    pub(super) faults: std::sync::atomic::AtomicUsize,
}

impl crate::domains::QaApi for FakeQaControl {
    fn start_question(&self) -> BoxFuture<'static, Result<(), BackendError>> {
        self.starts.fetch_add(1, Ordering::AcqRel);
        Box::pin(async { Ok(()) })
    }
    fn show(&self) -> BoxFuture<'static, Result<(), BackendError>> {
        Box::pin(async { Ok(()) })
    }

    fn snapshot(&self) -> BoxFuture<'static, Result<crate::domains::QaSnapshot, BackendError>> {
        Box::pin(async { Ok(crate::domains::QaSnapshot::default()) })
    }

    fn toggle_recording(&self) -> BoxFuture<'static, Result<(), BackendError>> {
        Box::pin(async { panic!("deferred recording callbacks must not toggle QA") })
    }

    fn stop_recording(
        &self,
        _session_id: SessionId,
    ) -> BoxFuture<'static, Result<(), BackendError>> {
        self.stops.fetch_add(1, Ordering::AcqRel);
        Box::pin(async { Ok(()) })
    }

    fn recording_fault(
        &self,
        _session_id: SessionId,
        _error: BackendError,
    ) -> BoxFuture<'static, Result<(), BackendError>> {
        self.faults.fetch_add(1, Ordering::AcqRel);
        Box::pin(async { Ok(()) })
    }

    fn submit_text(&self, _text: String) -> BoxFuture<'static, Result<(), BackendError>> {
        Box::pin(async { Ok(()) })
    }

    fn set_edit_instruction_mode(
        &self,
        _enabled: bool,
    ) -> BoxFuture<'static, Result<(), BackendError>> {
        Box::pin(async { Ok(()) })
    }

    fn cancel(
        &self,
        _session_id: Option<SessionId>,
    ) -> BoxFuture<'static, Result<(), BackendError>> {
        self.cancels.fetch_add(1, Ordering::AcqRel);
        Box::pin(async { Ok(()) })
    }

    fn dismiss(&self) -> BoxFuture<'static, Result<(), BackendError>> {
        Box::pin(async { Ok(()) })
    }
}

/// Dictation fixtures exercise the polish path, so they run with a configured
/// default LLM channel (`ark`). Unconfigured channels now run as Raw (issue #1032).
pub(super) fn llm_configured_credentials() -> Arc<crate::credentials::InMemoryCredentialStore> {
    Arc::new(
        crate::credentials::InMemoryCredentialStore::default().with_secret(
            CredentialKey::new(
                crate::credentials::CredentialNamespace::Llm,
                Some("ark".to_string()),
                crate::credentials::LLM_API_KEY_ACCOUNT,
            )
            .unwrap(),
            SecretValue::new("fixture-key"),
        ),
    )
}

fn backend_with_dictation_engine(
    data_dir: std::path::PathBuf,
    dictation_engine: Arc<dyn DictationEngine>,
) -> OpenLessBackend {
    backend_with_config_and_engine(
        BackendConfig {
            data_dir,
            ..BackendConfig::default()
        },
        dictation_engine,
    )
}

fn backend_with_config_and_engine(
    config: BackendConfig,
    dictation_engine: Arc<dyn DictationEngine>,
) -> OpenLessBackend {
    OpenLessBackend::new(
        config,
        BackendDependencies {
            host_actions: Arc::new(FakeHost::default()),
            text_inserter: Arc::new(crate::testing::FixtureTextInserter::with_outcome(
                InsertOutcome::Inserted,
            )),
            dictation_engine,
            task_spawner: Arc::new(TokioTaskSpawner),
            credential_store: llm_configured_credentials(),
            services: crate::domains::BackendServices::unsupported(),
            local_asr_runtime: None,
            voice_activation_runtime: None,
            github_identity: Default::default(),
            mobile_product_whitelist: false,
            marketplace_config: None,
            selection_runtime: None,
            selection_polisher: None,
            qa_runtime: None,
        },
    )
    .unwrap()
}

fn history_session(id: &str) -> DictationSession {
    DictationSession {
        id: id.to_string(),
        created_at: crate::timestamps::now_utc_text(),
        source: crate::types::HistorySource::Voice,
        raw_transcript: "raw".to_string(),
        asr_transcript: None,
        final_text: "final".to_string(),
        mode: crate::types::PolishMode::Light,
        style_pack_id: None,
        translation_active: false,
        polish_source: None,
        app_bundle_id: None,
        app_name: None,
        provider_failure: None,
        insert_status: crate::types::HistoryInsertStatus::Inserted,
        error_code: None,
        duration_ms: Some(1000),
        dictionary_entry_count: None,
        has_audio_recording: None,
        asr_provider: None,
        asr_model: None,
        llm_provider: None,
        llm_model: None,
        pipeline_mode: None,
        asr_ms: None,
        polish_ms: None,
        references: Vec::new(),
    }
}

#[derive(Default)]
struct FailingSettingsRuntime {
    restore_error: Option<BackendError>,
}

impl crate::SettingsRuntime for FailingSettingsRuntime {
    fn prepare(
        &self,
        _plan: &crate::SettingsEffectPlan,
    ) -> Result<crate::SettingsEffectReceipt, crate::SettingsEffectFailure> {
        Err(crate::SettingsEffectFailure::after_side_effect(
            BackendError::new(BackendErrorCode::Platform, "runtime apply failed"),
            crate::SettingsEffectReceipt {
                applied: vec![crate::SettingsEffectKind::ActiveAsrProvider],
            },
        ))
    }

    fn restore(
        &self,
        _plan: &crate::SettingsEffectPlan,
        _receipt: &crate::SettingsEffectReceipt,
    ) -> Result<(), BackendError> {
        self.restore_error.clone().map_or(Ok(()), Err)
    }
}

#[derive(Default)]
struct RecordingSettingsRuntime {
    actions: Mutex<Vec<&'static str>>,
    fail_commit: bool,
}

impl crate::SettingsRuntime for RecordingSettingsRuntime {
    fn prepare(
        &self,
        plan: &crate::SettingsEffectPlan,
    ) -> Result<crate::SettingsEffectReceipt, crate::SettingsEffectFailure> {
        self.actions.lock().unwrap().push("prepare");
        Ok(crate::SettingsEffectReceipt {
            applied: plan
                .active_asr_provider
                .as_ref()
                .map(|_| vec![crate::SettingsEffectKind::ActiveAsrProvider])
                .unwrap_or_default(),
        })
    }

    fn commit(
        &self,
        _plan: &crate::SettingsEffectPlan,
        receipt: &mut crate::SettingsEffectReceipt,
    ) -> Result<(), crate::SettingsEffectFailure> {
        self.actions.lock().unwrap().push("commit");
        receipt.applied.push(crate::SettingsEffectKind::Hotkeys);
        if self.fail_commit {
            Err(crate::SettingsEffectFailure::after_side_effect(
                BackendError::new(BackendErrorCode::Platform, "listener registration failed"),
                receipt.clone(),
            ))
        } else {
            Ok(())
        }
    }

    fn restore(
        &self,
        _plan: &crate::SettingsEffectPlan,
        _receipt: &crate::SettingsEffectReceipt,
    ) -> Result<(), BackendError> {
        self.actions.lock().unwrap().push("restore");
        Ok(())
    }
}

struct PersistenceOnlyCredentialStore;

impl crate::credentials::CredentialStore for PersistenceOnlyCredentialStore {
    fn status(
        &self,
        _preferences: crate::shared_types::UserPreferences,
    ) -> BoxFuture<'static, Result<CredentialsStatus, BackendError>> {
        Box::pin(async {
            Err(BackendError::new(
                BackendErrorCode::Persistence,
                "无法读取已保存的凭据：temporarily unavailable",
            ))
        })
    }

    fn read(
        &self,
        _key: crate::credentials::CredentialKey,
    ) -> BoxFuture<'static, Result<Option<crate::credentials::SecretValue>, BackendError>> {
        Box::pin(async { Ok(None) })
    }

    fn write(
        &self,
        _key: crate::credentials::CredentialKey,
        _value: crate::credentials::SecretValue,
    ) -> BoxFuture<'static, Result<(), BackendError>> {
        Box::pin(async { Ok(()) })
    }

    fn remove(
        &self,
        _key: crate::credentials::CredentialKey,
    ) -> BoxFuture<'static, Result<(), BackendError>> {
        Box::pin(async { Ok(()) })
    }
}

async fn start_voice_test_session(
    backend: &OpenLessBackend,
    timeout: Option<std::time::Duration>,
    insert_text: bool,
) -> SessionId {
    let reservation = backend
        .reserve_dictation_session(
            &DictationStartOptions {
                insert_text,
                ..Default::default()
            },
            None,
        )
        .unwrap();
    let id = reservation.session_id;
    *backend.voice_activation_session.lock().unwrap() =
        Some(crate::voice_activation::VoiceActivationSession {
            generation: crate::voice_activation::VoiceActivationGeneration(
                backend.voice_activation_generation.load(Ordering::Acquire),
            ),
            session_id: id,
            timeout,
            commands: crate::voice_activation::VoiceActivationTextPolicy {
                wake_phrase: "开始语音录入".into(),
                finish_phrase: Some("完成语音录入".into()),
            },
        });
    backend
        .start_reserved_dictation(
            reservation,
            DictationStartOptions {
                insert_text,
                ..Default::default()
            },
        )
        .await
        .unwrap()
}

async fn assert_streaming_polish_delivery(translation: bool, correction: Option<(&str, bool)>) {
    use crate::testing::{FixtureDictationEngine, FixtureInsertionAction, FixtureTextInserter};

    let data_dir = TestDataDir::new("streaming-insert");
    let (first, second) = if translation {
        ("Hello", " 🌍")
    } else {
        ("你", "好")
    };
    let output = format!("{first}{second}");
    let engine = FixtureDictationEngine::successful("raw", &output).with_polish_deltas(vec![
        crate::types::PolishDelta {
            text: first.into(),
            offset: 0,
            is_final: false,
        },
        crate::types::PolishDelta {
            text: second.into(),
            offset: first.chars().count() as u64,
            is_final: false,
        },
    ]);
    let inserter = FixtureTextInserter::with_outcome(InsertOutcome::Inserted);
    let backend = OpenLessBackend::new(
        BackendConfig {
            data_dir: data_dir.path().to_path_buf(),
            ..BackendConfig::default()
        },
        BackendDependencies {
            host_actions: Arc::new(FakeHost::default()),
            text_inserter: Arc::new(inserter.clone()),
            dictation_engine: Arc::new(engine),
            task_spawner: Arc::new(TokioTaskSpawner),
            credential_store: llm_configured_credentials(),
            services: crate::domains::BackendServices::unsupported(),
            local_asr_runtime: None,
            voice_activation_runtime: None,
            github_identity: Default::default(),
            mobile_product_whitelist: false,
            marketplace_config: None,
            selection_runtime: None,
            selection_polisher: None,
            qa_runtime: None,
        },
    )
    .unwrap();
    let mut preferences = backend.get_preferences();
    preferences.streaming_insert = true;
    preferences.streaming_insert_save_clipboard = false;
    preferences.windows_insertion_mode = crate::shared_types::WindowsInsertionMode::SendInput;
    preferences.translation_target_language = "English".into();
    preferences.working_languages = vec!["简体中文".into()];
    backend.set_preferences(preferences).unwrap();
    backend.start().await.unwrap();
    if let Some((pattern, is_regex)) = correction {
        backend
            .save_correction_rule_with_mode(
                None,
                pattern.into(),
                "修正结果".into(),
                Some(true),
                Some(is_regex),
            )
            .unwrap();
    }
    let mut events = backend.subscribe();
    let session_id = backend
        .start_dictation_with_options(DictationStartOptions {
            translation_requested: translation,
            ..DictationStartOptions::default()
        })
        .await
        .unwrap();
    assert_eq!(backend.snapshot().dictation.translation_active, translation);
    assert!(!std::iter::from_fn(|| events.try_recv().ok())
        .any(|event| matches!(event.kind, BackendEventKind::PolishDelta(_))));
    backend.stop_dictation().await.unwrap();
    let deltas: Vec<_> = std::iter::from_fn(|| events.try_recv().ok())
        .filter_map(|event| match event.kind {
            BackendEventKind::PolishDelta(delta) => Some(delta),
            _ => None,
        })
        .collect();
    assert_eq!(deltas.len(), 3);
    assert!(!deltas[0].is_final && !deltas[1].is_final);
    assert_eq!(format!("{}{}", deltas[0].text, deltas[1].text), output);
    assert!(deltas[2].is_final);
    assert_eq!(deltas[2].text, output);
    let history = backend.list_history().unwrap();
    if correction.is_some() {
        assert_eq!(history[0].final_text, "修正结果");
        assert_eq!(
            inserter.actions(),
            vec![
                FixtureInsertionAction::Prepare(session_id),
                FixtureInsertionAction::Insert {
                    session_id,
                    text: "修正结果".into()
                }
            ]
        );
        return;
    }
    assert_eq!(history[0].final_text, output);
    assert_eq!(history[0].translation_active, translation);

    assert_eq!(
        inserter.actions(),
        vec![
            FixtureInsertionAction::Prepare(session_id),
            FixtureInsertionAction::Write {
                session_id,
                text: output.clone(),
            },
            FixtureInsertionAction::Insert {
                session_id,
                text: String::new(),
            },
        ]
    );
}

async fn assert_pending_insertion_cleanup(drop_start: bool) {
    struct DelayedSession {
        restoring: Arc<tokio::sync::Semaphore>,
        restored: Arc<std::sync::atomic::AtomicUsize>,
    }
    impl TextInsertionSession for DelayedSession {
        fn write(&self, _: String) -> BoxFuture<'static, Result<InsertWriteResult, BackendError>> {
            boxed(async { unreachable!() })
        }
        fn finish(&self, _: String) -> BoxFuture<'static, Result<InsertOutcome, BackendError>> {
            boxed(async { unreachable!() })
        }
        fn copy(&self, _: String) -> BoxFuture<'static, Result<(), BackendError>> {
            boxed(async { unreachable!() })
        }
        fn cancel(&self) -> BoxFuture<'static, Result<(), BackendError>> {
            let restoring = self.restoring.clone();
            let restored = self.restored.clone();
            boxed(async move {
                restoring.acquire().await.unwrap().forget();
                restored.fetch_add(1, Ordering::AcqRel);
                Ok(())
            })
        }
    }
    struct DelayedInserter {
        preparing: Arc<tokio::sync::Semaphore>,
        session: Arc<DelayedSession>,
    }
    impl TextInserter for DelayedInserter {
        fn begin(
            &self,
            _: SessionId,
            _: Arc<DictationContext>,
        ) -> BoxFuture<'static, Result<Arc<dyn TextInsertionSession>, BackendError>> {
            let preparing = self.preparing.clone();
            let session: Arc<dyn TextInsertionSession> = self.session.clone();
            boxed(async move {
                preparing.acquire().await.unwrap().forget();
                Ok(session)
            })
        }
    }
    let preparing = Arc::new(tokio::sync::Semaphore::new(0));
    let restoring = Arc::new(tokio::sync::Semaphore::new(0));
    let restored = Arc::new(std::sync::atomic::AtomicUsize::new(0));
    let data_dir = TestDataDir::new("cancel-during-insertion-prepare");
    let backend = OpenLessBackend::new(
        BackendConfig {
            data_dir: data_dir.path().to_path_buf(),
            ..BackendConfig::default()
        },
        BackendDependencies {
            host_actions: Arc::new(FakeHost::default()),
            text_inserter: Arc::new(DelayedInserter {
                preparing: preparing.clone(),
                session: Arc::new(DelayedSession {
                    restoring: restoring.clone(),
                    restored: restored.clone(),
                }),
            }),
            dictation_engine: Arc::new(FakeEngine),
            credential_store: Arc::new(crate::credentials::InMemoryCredentialStore::default()),
            task_spawner: Arc::new(TokioTaskSpawner),
            ..BackendDependencies::unsupported()
        },
    )
    .unwrap();
    backend.start().await.unwrap();
    let mut starting = Some(Box::pin(backend.start_dictation()));
    assert!(futures_util::poll!(starting.as_mut().unwrap().as_mut()).is_pending());
    let session_id = backend.snapshot().dictation.session_id.unwrap();
    let mut cancel = std::pin::pin!(backend.cancel_dictation(Some(session_id)));
    assert!(
        futures_util::poll!(cancel.as_mut()).is_pending(),
        "cancel must still own the pending native preparation"
    );
    assert_eq!(
        backend.start_dictation().await.unwrap_err().code,
        BackendErrorCode::Busy
    );
    if drop_start {
        // Cancellation still owns the shared preparation even if the IPC
        // caller disappears; dropping its response cannot abandon TIS.
        drop(starting.take());
    }
    preparing.add_permits(1);
    // The late starter and explicit cancel both reach the same prepared
    // session. Exactly one restores it; the other must join that cleanup.
    if let Some(starting) = starting.as_mut() {
        assert!(futures_util::poll!(starting.as_mut()).is_pending());
    }
    assert!(futures_util::poll!(cancel.as_mut()).is_pending());
    assert_eq!(
        backend.start_dictation().await.unwrap_err().code,
        BackendErrorCode::Busy
    );
    restoring.add_permits(1);
    if let Some(starting) = starting {
        let (start_result, cancel_result) = tokio::join!(starting, cancel);
        assert_eq!(start_result.unwrap_err().code, BackendErrorCode::Cancelled);
        cancel_result.unwrap();
    } else {
        cancel.await.unwrap();
    }
    assert_eq!(restored.load(Ordering::Acquire), 1);
}

fn runtime_restore_backend() -> TestBackend {
    runtime_restore_backend_with_polisher(Arc::new(
        crate::testing::FixtureTextPolisher::successful("fixture"),
    ))
}

fn runtime_restore_backend_with_polisher(
    polisher: Arc<dyn crate::ports::TextPolisher>,
) -> TestBackend {
    let data_dir = TestDataDir::new("runtime-restore");
    let mut deps = BackendDependencies::unsupported();
    deps.dictation_engine = Arc::new(FakeEngine);
    deps.credential_store = Arc::new(crate::credentials::InMemoryCredentialStore::default());
    deps.selection_runtime = Some(Arc::new(
        crate::testing::FixtureSelectionRuntime::successful(
            crate::domains::SelectionCapture {
                text: "fixture".into(),
                source_app: None,
            },
            InsertOutcome::Inserted,
        ),
    ));
    deps.selection_polisher = Some(polisher);
    deps.marketplace_config = Some(
        crate::marketplace::MarketplaceConfig::new("https://market.example")
            .unwrap(),
    );
    let backend = OpenLessBackend::new(
        BackendConfig {
            data_dir: data_dir.path().into(),
            ..BackendConfig::default()
        },
        deps,
    )
    .unwrap();
    // This fixture exercises local admission only; do not start the network sync worker.
    backend.state.write().unwrap().running = true;
    TestBackend {
        backend,
        _data_dir: data_dir,
    }
}

struct RestoreCancelPolisher {
    entered: Arc<tokio::sync::Notify>,
    release: Arc<tokio::sync::Notify>,
    drained: Arc<tokio::sync::Notify>,
}
impl crate::ports::TextPolisher for RestoreCancelPolisher {
    fn polish(
        &self,
        _: SessionId,
        _: Arc<DictationContext>,
        _: String,
        _: Arc<dyn crate::ports::TextStreamSink>,
    ) -> BoxFuture<'static, Result<crate::ports::PolishOutput, BackendError>> {
        Box::pin(async { Ok(crate::ports::PolishOutput::text("fixture")) })
    }
    fn cancel(&self, _: SessionId) -> BoxFuture<'static, Result<(), BackendError>> {
        let entered = self.entered.clone();
        let release = self.release.clone();
        let drained = self.drained.clone();
        Box::pin(async move {
            entered.notify_one();
            release.notified().await;
            drained.notify_one();
            Ok(())
        })
    }
}

fn history_learning_fixture(backend: &OpenLessBackend, text: &str) -> DictationSession {
    let mut prefs = backend.get_preferences();
    prefs.vocabulary_learning_enabled = true;
    prefs.expression_learning_enabled = true;
    backend.set_preferences(prefs).unwrap();
    let entry: DictationSession = serde_json::from_value(serde_json::json!({
        "id": uuid::Uuid::new_v4().to_string(),
        "createdAt": crate::timestamps::utc_text(backend.clock.now_utc()),
        "source": "voice", "rawTranscript": text, "finalText": text,
        "mode": "light", "insertStatus": "copiedFallback"
    }))
    .unwrap();
    backend.append_history(entry.clone(), 30, None).unwrap();
    entry
}
