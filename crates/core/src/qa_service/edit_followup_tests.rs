use std::sync::atomic::{AtomicBool, AtomicUsize, Ordering};
use std::sync::{Arc, Mutex};

use futures_util::future::BoxFuture;

use crate::domains::{
    QaApi, QaInput, QaPhase, QaProgressSink, QaRuntimeAdapter, QaTurnRequest, QaTurnResult,
    SelectionCapture, SelectionVoiceApi, SelectionVoiceEditAction, SelectionVoiceEditPreviewResult,
    SelectionVoiceEditRequest, SelectionVoiceInstructionRequest, SelectionVoicePreview,
    SelectionVoicePreviewUpdate, SelectionVoiceSnapshot,
};
use crate::errors::{BackendError, BackendErrorCode};
use crate::events::BackendEventPublisher;
use crate::ports::InsertOutcome;
use crate::testing::{FixtureSelectionRuntime, FixtureTextInserter};
use crate::types::{SelectionVoiceIntentMode, SelectionVoiceManualIntent, SessionId};
use std::time::Duration;
use crate::{
    BackendConfig, BackendDependencies, DictationContext, OpenLessBackend, PolishOutput,
    TextPolisher, TextStreamSink,
};

#[derive(Default)]
struct RecordingQaRuntime {
    host_selection: Mutex<Option<SelectionCapture>>,
    recorded_text: Mutex<String>,
    prepare_text_calls: AtomicUsize,
    prepare_selection_edit_calls: Mutex<Vec<(SessionId, SelectionCapture, String)>>,
    bound_targets: Mutex<Vec<(SessionId, SessionId)>>,
    fail_bind_target: Mutex<Option<BackendError>>,
    block_prepare: AtomicBool,
    prepare_entered: Arc<tokio::sync::Notify>,
    prepare_release: Arc<tokio::sync::Notify>,
    cancel_count: AtomicUsize,
}

impl QaRuntimeAdapter for RecordingQaRuntime {
    fn prepare_text(
        &self,
        _session_id: SessionId,
        text: String,
    ) -> BoxFuture<'static, Result<QaInput, BackendError>> {
        self.prepare_text_calls.fetch_add(1, Ordering::SeqCst);
        let capture = self.host_selection.lock().unwrap().clone();
        let block = self.block_prepare.load(Ordering::SeqCst);
        let entered = Arc::clone(&self.prepare_entered);
        let release = Arc::clone(&self.prepare_release);
        Box::pin(async move {
            if block {
                entered.notify_one();
                release.notified().await;
            }
            Ok(QaInput {
                text,
                selection_text: capture.as_ref().map(|c| c.text.clone()),
                selection_source_app: capture.and_then(|c| c.source_app),
            })
        })
    }

    fn prepare_captured_text(
        &self,
        _session_id: SessionId,
        input: QaInput,
    ) -> BoxFuture<'static, Result<QaInput, BackendError>> {
        Box::pin(async move { Ok(input) })
    }

    fn prepare_selection_edit(
        &self,
        _session_id: SessionId,
        selection_voice_session_id: SessionId,
        capture: SelectionCapture,
        instruction: String,
    ) -> BoxFuture<'static, Result<QaInput, BackendError>> {
        self.prepare_selection_edit_calls.lock().unwrap().push((
            selection_voice_session_id,
            capture.clone(),
            instruction.clone(),
        ));
        let block = self.block_prepare.load(Ordering::SeqCst);
        let entered = Arc::clone(&self.prepare_entered);
        let release = Arc::clone(&self.prepare_release);
        Box::pin(async move {
            if block {
                entered.notify_one();
                release.notified().await;
            }
            Ok(QaInput {
                text: instruction,
                selection_text: Some(capture.text),
                selection_source_app: capture.source_app,
            })
        })
    }

    fn start_recording(
        &self,
        _session_id: SessionId,
        _progress: Arc<dyn QaProgressSink>,
    ) -> BoxFuture<'static, Result<(), BackendError>> {
        Box::pin(async { Ok(()) })
    }

    fn finish_recording(
        &self,
        _session_id: SessionId,
    ) -> BoxFuture<'static, Result<QaInput, BackendError>> {
        let text = self.recorded_text.lock().unwrap().clone();
        let capture = self.host_selection.lock().unwrap().clone();
        Box::pin(async move {
            Ok(QaInput {
                text,
                selection_text: capture.as_ref().map(|c| c.text.clone()),
                selection_source_app: capture.and_then(|c| c.source_app),
            })
        })
    }

    fn answer(
        &self,
        _request: QaTurnRequest,
        _progress: Arc<dyn QaProgressSink>,
    ) -> BoxFuture<'static, Result<QaTurnResult, BackendError>> {
        panic!("edit turns must never call QaRuntimeAdapter::answer")
    }

    fn bind_selection_voice_target(
        &self,
        qa_session_id: SessionId,
        selection_voice_session_id: SessionId,
    ) -> Result<(), BackendError> {
        if let Some(error) = self.fail_bind_target.lock().unwrap().take() {
            return Err(error);
        }
        self.bound_targets
            .lock()
            .unwrap()
            .push((qa_session_id, selection_voice_session_id));
        Ok(())
    }

    fn cancel(&self, _session_id: SessionId) -> BoxFuture<'static, Result<(), BackendError>> {
        self.cancel_count.fetch_add(1, Ordering::SeqCst);
        Box::pin(async { Ok(()) })
    }
}

struct ScriptedPolisher {
    prompts: Mutex<Vec<String>>,
    seen_sessions: Mutex<Vec<SessionId>>,
    cancelled_sessions: Mutex<Vec<SessionId>>,
    active_sessions: Arc<Mutex<std::collections::HashSet<SessionId>>>,
    outputs: Mutex<std::collections::VecDeque<Result<String, BackendError>>>,
    block_next: AtomicBool,
    entered: Arc<tokio::sync::Notify>,
    release: Arc<tokio::sync::Notify>,
}

impl Default for ScriptedPolisher {
    fn default() -> Self {
        Self {
            prompts: Mutex::new(Vec::new()),
            seen_sessions: Mutex::new(Vec::new()),
            cancelled_sessions: Mutex::new(Vec::new()),
            active_sessions: Arc::new(Mutex::new(std::collections::HashSet::new())),
            outputs: Mutex::new(std::collections::VecDeque::new()),
            block_next: AtomicBool::new(false),
            entered: Arc::new(tokio::sync::Notify::new()),
            release: Arc::new(tokio::sync::Notify::new()),
        }
    }
}

struct ActivePolisherSession {
    active_sessions: Arc<Mutex<std::collections::HashSet<SessionId>>>,
    session_id: SessionId,
}

impl Drop for ActivePolisherSession {
    fn drop(&mut self) {
        self.active_sessions
            .lock()
            .unwrap()
            .remove(&self.session_id);
    }
}

impl ScriptedPolisher {
    fn push_rewrite(&self, text: &str) {
        self.outputs.lock().unwrap().push_back(Ok(format!(
            "<edit_plan><full_rewrite><text>{text}</text></full_rewrite></edit_plan>"
        )));
    }

    fn push_err(&self, error: BackendError) {
        self.outputs.lock().unwrap().push_back(Err(error));
    }
}

impl TextPolisher for ScriptedPolisher {
    fn polish(
        &self,
        session_id: SessionId,
        _context: Arc<DictationContext>,
        input: String,
        _stream: Arc<dyn TextStreamSink>,
    ) -> BoxFuture<'static, Result<PolishOutput, BackendError>> {
        if !self.active_sessions.lock().unwrap().insert(session_id) {
            return Box::pin(async {
                Err(BackendError::new(
                    BackendErrorCode::Busy,
                    "polish request already exists for this session",
                ))
            });
        }
        self.seen_sessions.lock().unwrap().push(session_id);
        self.prompts.lock().unwrap().push(input);
        let result = self
            .outputs
            .lock()
            .unwrap()
            .pop_front()
            .expect("missing scripted polisher output");
        let block = self.block_next.swap(false, Ordering::SeqCst);
        let entered = Arc::clone(&self.entered);
        let release = Arc::clone(&self.release);
        let active_guard = ActivePolisherSession {
            active_sessions: Arc::clone(&self.active_sessions),
            session_id,
        };
        Box::pin(async move {
            let _active_guard = active_guard;
            if block {
                entered.notify_one();
                release.notified().await;
            }
            result.map(PolishOutput::text)
        })
    }

    fn cancel(&self, session_id: SessionId) -> BoxFuture<'static, Result<(), BackendError>> {
        self.cancelled_sessions.lock().unwrap().push(session_id);
        Box::pin(async { Ok(()) })
    }
}

fn backend(
    runtime: Arc<RecordingQaRuntime>,
    polisher: Arc<ScriptedPolisher>,
) -> (Arc<OpenLessBackend>, std::path::PathBuf) {
    openless_adapters_storage::filesystem::install();
    let data_dir = std::env::temp_dir().join(format!("openless-qa-1474-{}", SessionId::new()));
    let mut deps = BackendDependencies::unsupported();
    deps.qa_runtime = Some(runtime);
    deps.selection_polisher = Some(polisher);
    deps.selection_runtime = Some(Arc::new(FixtureSelectionRuntime::successful(
        SelectionCapture {
            text: "原文中文段落".into(),
            source_app: Some("EditorA".into()),
        },
        InsertOutcome::Inserted,
    )));
    deps.text_inserter = Arc::new(FixtureTextInserter::with_outcome(InsertOutcome::Inserted));
    let backend = OpenLessBackend::new(
        BackendConfig {
            data_dir: data_dir.clone(),
            ..Default::default()
        },
        deps,
    )
    .unwrap();
    (Arc::new(backend), data_dir)
}

const WAIT_LIMIT: Duration = Duration::from_secs(5);

async fn wait_notified(notify: &tokio::sync::Notify, label: &str) {
    tokio::time::timeout(WAIT_LIMIT, notify.notified())
        .await
        .unwrap_or_else(|_| panic!("timed out waiting for {label}"));
}

async fn begin_resolved_edit(
    voice: &Arc<dyn SelectionVoiceApi>,
    capture: &SelectionCapture,
    instruction: &str,
) -> SessionId {
    let sel_id = voice.begin(capture.clone()).await.unwrap();
    voice.mark_processing(sel_id).await.unwrap();
    voice
        .resolve_instruction(SelectionVoiceInstructionRequest {
            session_id: sel_id,
            raw: instruction.into(),
            polished: instruction.into(),
            intent_mode: SelectionVoiceIntentMode::Manual,
            manual_intent: SelectionVoiceManualIntent::Edit,
            question_keywords: Vec::new(),
            auto_classification: None,
        })
        .await
        .unwrap();
    sel_id
}

async fn start_translated_preview(
    backend: &OpenLessBackend,
    polisher: &ScriptedPolisher,
) -> (SessionId, SessionId) {
    let qa = &backend.services().qa;
    let voice = &backend.services().selection_voice;
    let capture = SelectionCapture {
        text: "原文中文段落".into(),
        source_app: Some("EditorA".into()),
    };
    let sel_id = begin_resolved_edit(voice, &capture, "翻译成英文").await;
    // Translation instructions take the plain-text translation path in SelectionVoiceService.
    polisher
        .outputs
        .lock()
        .unwrap()
        .push_back(Ok("This is the translated English draft.".into()));
    qa.set_edit_instruction_mode(true).await.unwrap();
    qa.show().await.unwrap();
    qa.submit_selection_edit(sel_id, capture, "翻译成英文".into())
        .await
        .unwrap();
    let conversation_id = qa.snapshot().await.unwrap().conversation_id.unwrap();
    (sel_id, conversation_id)
}

#[tokio::test]
async fn followup_edits_latest_draft_without_recapturing_host_selection() {
    let runtime = Arc::new(RecordingQaRuntime::default());
    let polisher = Arc::new(ScriptedPolisher::default());
    let (backend, data_dir) = backend(runtime.clone(), polisher.clone());
    let (sel_id, conversation_id) = start_translated_preview(&backend, &polisher).await;

    // Simulate focus change / lost or replaced selection in another app.
    *runtime.host_selection.lock().unwrap() = Some(SelectionCapture {
        text: "DIFFERENT_APP_TEXT".into(),
        source_app: Some("OtherAppB".into()),
    });
    polisher.push_rewrite("Short English draft.");

    backend
        .services()
        .qa
        .submit_text("再精简一些".into())
        .await
        .unwrap();

    assert_eq!(runtime.prepare_text_calls.load(Ordering::SeqCst), 0);
    {
        let prepared = runtime.prepare_selection_edit_calls.lock().unwrap();
        assert_eq!(prepared.len(), 2);
        assert_eq!(prepared[1].0, sel_id);
        assert_eq!(prepared[1].1.text, "原文中文段落");
        assert_eq!(prepared[1].1.source_app.as_deref(), Some("EditorA"));
    }

    {
        let prompts = polisher.prompts.lock().unwrap();
        assert_eq!(prompts.len(), 2);
        assert!(prompts[1].contains("This is the translated English draft."));
        assert!(!prompts[1].contains("原文中文段落"));
        assert!(!prompts[1].contains("DIFFERENT_APP_TEXT"));
    }

    let snap = backend.services().qa.snapshot().await.unwrap();
    assert_eq!(snap.phase, QaPhase::Completed);
    assert_eq!(snap.conversation_id, Some(conversation_id));
    assert_eq!(
        snap.messages.last().unwrap().content,
        "Short English draft."
    );
    assert!(snap.edit_apply_available);
    assert!(snap.edit_revert_available);

    let preview = backend
        .services()
        .selection_voice
        .preview(Some(conversation_id))
        .await
        .unwrap()
        .unwrap();
    assert_eq!(preview.session_id, sel_id);
    assert_eq!(preview.source_text, "原文中文段落");
    assert_eq!(preview.source_app.as_deref(), Some("EditorA"));
    assert_eq!(preview.text, "Short English draft.");
    let _ = std::fs::remove_dir_all(data_dir);
}

#[tokio::test]
async fn failed_followup_preserves_existing_preview_and_target_for_retry() {
    let runtime = Arc::new(RecordingQaRuntime::default());
    let polisher = Arc::new(ScriptedPolisher::default());
    let (backend, data_dir) = backend(runtime.clone(), polisher.clone());
    let (sel_id, conversation_id) = start_translated_preview(&backend, &polisher).await;

    polisher.push_err(BackendError::new(
        BackendErrorCode::Provider,
        "Authorization: Bearer sk-secret-123",
    ));
    let err = backend
        .services()
        .qa
        .submit_text("再精简一些".into())
        .await
        .unwrap_err();
    assert_eq!(err.message, "QA request failed");
    assert!(!err.message.contains("sk-secret-123"));

    let preview_after_fail = backend
        .services()
        .selection_voice
        .preview(Some(conversation_id))
        .await
        .unwrap()
        .expect("failed follow-up must keep the valid preview alive");
    assert_eq!(preview_after_fail.session_id, sel_id);
    assert_eq!(
        preview_after_fail.text,
        "This is the translated English draft."
    );
    assert_eq!(preview_after_fail.source_app.as_deref(), Some("EditorA"));

    // Host selection is now completely gone.
    *runtime.host_selection.lock().unwrap() = None;
    polisher.push_rewrite("Short retry draft.");
    backend
        .services()
        .qa
        .submit_text("再精简一些".into())
        .await
        .unwrap();

    assert_eq!(runtime.prepare_text_calls.load(Ordering::SeqCst), 0);
    {
        let prompts = polisher.prompts.lock().unwrap();
        assert_eq!(prompts.len(), 3);
        assert!(prompts[2].contains("This is the translated English draft."));
        assert!(!prompts[2].contains("原文中文段落"));
    }

    let snap = backend.services().qa.snapshot().await.unwrap();
    assert_eq!(snap.phase, QaPhase::Completed);
    assert_eq!(snap.messages.last().unwrap().content, "Short retry draft.");
    assert!(snap.edit_apply_available);
    assert!(snap.edit_revert_available);
    let _ = std::fs::remove_dir_all(data_dir);
}

#[tokio::test]
async fn closed_preview_refuses_host_recapture_and_reports_actionable_error() {
    let runtime = Arc::new(RecordingQaRuntime::default());
    let polisher = Arc::new(ScriptedPolisher::default());
    let (backend, data_dir) = backend(runtime.clone(), polisher.clone());
    let (sel_id, conversation_id) = start_translated_preview(&backend, &polisher).await;

    backend
        .services()
        .selection_voice
        .cancel(Some(sel_id))
        .await
        .unwrap();
    *runtime.host_selection.lock().unwrap() = Some(SelectionCapture {
        text: "UNRELATED_HOST_SELECTION".into(),
        source_app: Some("NewApp".into()),
    });

    let err = backend
        .services()
        .qa
        .submit_text("再精简一些".into())
        .await
        .unwrap_err();
    assert_eq!(err.code, BackendErrorCode::InvalidState);
    assert_ne!(err.message, "QA request failed");
    assert!(err.message.to_ascii_lowercase().contains("preview"));
    let failed_snap = backend.services().qa.snapshot().await.unwrap();
    assert_eq!(failed_snap.phase, QaPhase::Failed);
    assert!(!failed_snap.edit_apply_available);
    assert!(!failed_snap.edit_revert_available);
    let failed_turn = failed_snap.session_id.unwrap();
    assert_eq!(
        backend
            .services()
            .qa
            .begin_edit_preview_apply(failed_turn, "UNRELATED".into())
            .await
            .unwrap_err()
            .code,
        BackendErrorCode::Cancelled
    );
    assert_eq!(
        backend
            .services()
            .qa
            .revert_edit_preview(failed_turn)
            .await
            .unwrap_err()
            .code,
        BackendErrorCode::Cancelled
    );
    assert_eq!(runtime.prepare_text_calls.load(Ordering::SeqCst), 0);
    assert!(backend
        .services()
        .selection_voice
        .preview(Some(conversation_id))
        .await
        .unwrap()
        .is_none());
    assert_eq!(polisher.prompts.lock().unwrap().len(), 1);
    let _ = std::fs::remove_dir_all(data_dir);
}

#[tokio::test]
async fn captured_followup_after_preview_closes_cannot_create_new_session() {
    let runtime = Arc::new(RecordingQaRuntime::default());
    let polisher = Arc::new(ScriptedPolisher::default());
    let (backend, data_dir) = backend(runtime.clone(), polisher.clone());
    let (sel_id, conversation_id) = start_translated_preview(&backend, &polisher).await;

    backend
        .services()
        .selection_voice
        .cancel(Some(sel_id))
        .await
        .unwrap();

    let err = backend
        .services()
        .qa
        .submit_captured_text(QaInput {
            text: "再精简一些".into(),
            selection_text: Some("UNRELATED_HOST_SELECTION".into()),
            selection_source_app: Some("NewApp".into()),
        })
        .await
        .unwrap_err();
    assert_eq!(err.code, BackendErrorCode::InvalidState);
    assert_ne!(err.message, "QA request failed");
    assert!(backend
        .services()
        .selection_voice
        .preview(Some(conversation_id))
        .await
        .unwrap()
        .is_none());
    assert_eq!(polisher.prompts.lock().unwrap().len(), 1);
    let _ = std::fs::remove_dir_all(data_dir);
}

#[tokio::test]
async fn switching_selection_voice_session_rejects_live_conflict_and_isolates_new_session() {
    let runtime = Arc::new(RecordingQaRuntime::default());
    let polisher = Arc::new(ScriptedPolisher::default());
    let (backend, data_dir) = backend(runtime.clone(), polisher.clone());
    let (sel1, conv1) = start_translated_preview(&backend, &polisher).await;

    // While P1 is live, a submission claiming P2 must be rejected without touching P1.
    let err = backend
        .services()
        .qa
        .submit_selection_edit(
            SessionId::new(),
            SelectionCapture {
                text: "other selection".into(),
                source_app: Some("OtherApp".into()),
            },
            "translate".into(),
        )
        .await
        .unwrap_err();
    assert_eq!(err.code, BackendErrorCode::Cancelled);
    assert_eq!(
        backend
            .services()
            .selection_voice
            .preview(Some(conv1))
            .await
            .unwrap()
            .unwrap()
            .session_id,
        sel1
    );

    // Once P1 ends and P2 legitimately begins, P2 gets a fresh conversation and message log.
    backend
        .services()
        .selection_voice
        .cancel(Some(sel1))
        .await
        .unwrap();
    let capture2 = SelectionCapture {
        text: "second selection".into(),
        source_app: Some("EditorB".into()),
    };
    let sel2 = begin_resolved_edit(&backend.services().selection_voice, &capture2, "rewrite").await;
    polisher.push_rewrite("Second result.");
    backend
        .services()
        .qa
        .submit_selection_edit(sel2, capture2, "rewrite".into())
        .await
        .unwrap();

    let snap2 = backend.services().qa.snapshot().await.unwrap();
    assert_ne!(snap2.conversation_id, Some(conv1));
    assert_eq!(snap2.messages.len(), 2);
    assert_eq!(snap2.messages.last().unwrap().content, "Second result.");
    let _ = std::fs::remove_dir_all(data_dir);
}

#[tokio::test]
async fn revert_then_followup_edits_reverted_version_not_latest_or_source() {
    let runtime = Arc::new(RecordingQaRuntime::default());
    let polisher = Arc::new(ScriptedPolisher::default());
    let (backend, data_dir) = backend(runtime.clone(), polisher.clone());
    let (_sel_id, _conv_id) = start_translated_preview(&backend, &polisher).await;

    polisher.push_rewrite("V2 concise.");
    backend
        .services()
        .qa
        .submit_text("再精简一些".into())
        .await
        .unwrap();
    let v2_turn = backend
        .services()
        .qa
        .snapshot()
        .await
        .unwrap()
        .session_id
        .unwrap();

    backend
        .services()
        .qa
        .revert_edit_preview(v2_turn)
        .await
        .unwrap();

    polisher.push_rewrite("V3 formal.");
    backend
        .services()
        .qa
        .submit_text("更正式一些".into())
        .await
        .unwrap();

    {
        let prompts = polisher.prompts.lock().unwrap();
        assert_eq!(prompts.len(), 3);
        assert!(prompts[2].contains("This is the translated English draft."));
        assert!(!prompts[2].contains("V2 concise."));
        assert!(!prompts[2].contains("原文中文段落"));
    }
    assert_eq!(
        backend
            .services()
            .qa
            .snapshot()
            .await
            .unwrap()
            .messages
            .last()
            .unwrap()
            .content,
        "V3 formal."
    );
    let _ = std::fs::remove_dir_all(data_dir);
}

#[tokio::test]
async fn empty_voice_followup_restores_edit_apply_and_revert_flags() {
    let runtime = Arc::new(RecordingQaRuntime::default());
    let polisher = Arc::new(ScriptedPolisher::default());
    let (backend, data_dir) = backend(runtime.clone(), polisher.clone());
    start_translated_preview(&backend, &polisher).await;

    polisher.push_rewrite("V2 concise.");
    backend
        .services()
        .qa
        .submit_text("再精简一些".into())
        .await
        .unwrap();

    *runtime.recorded_text.lock().unwrap() = "   ".into();
    backend.services().qa.toggle_recording().await.unwrap();
    let rec_id = backend
        .services()
        .qa
        .snapshot()
        .await
        .unwrap()
        .session_id
        .unwrap();
    backend.services().qa.stop_recording(rec_id).await.unwrap();

    let snap = backend.services().qa.snapshot().await.unwrap();
    assert_eq!(snap.phase, QaPhase::Completed);
    assert!(snap.edit_apply_available);
    assert!(snap.edit_revert_available);
    let _ = std::fs::remove_dir_all(data_dir);
}

#[tokio::test]
async fn invalid_edit_plan_never_leaks_raw_model_output_or_secrets() {
    let runtime = Arc::new(RecordingQaRuntime::default());
    let polisher = Arc::new(ScriptedPolisher::default());
    let (backend, data_dir) = backend(runtime.clone(), polisher.clone());
    start_translated_preview(&backend, &polisher).await;

    polisher
        .outputs
        .lock()
        .unwrap()
        .push_back(Ok("not json SENSITIVE_DRAFT_TOKEN sk-live-secret".into()));
    let err = backend
        .services()
        .qa
        .submit_text("再精简一些".into())
        .await
        .unwrap_err();
    assert_ne!(err.message, "QA request failed");
    assert!(!err.message.contains("SENSITIVE_DRAFT_TOKEN"));
    assert!(!err.message.contains("sk-live-secret"));
    assert!(!err.message.contains("---model_output---"));

    let snap = backend.services().qa.snapshot().await.unwrap();
    let last_error = snap.last_error.unwrap();
    assert!(!last_error.contains("SENSITIVE_DRAFT_TOKEN"));
    assert!(!last_error.contains("sk-live-secret"));
    assert!(!last_error.contains("---model_output---"));

    let replay = serde_json::to_string(&backend.replay_events_after(0)).unwrap();
    assert!(!replay.contains("SENSITIVE_DRAFT_TOKEN"));
    assert!(!replay.contains("sk-live-secret"));
    assert!(!replay.contains("---model_output---"));
    let _ = std::fs::remove_dir_all(data_dir);
}

#[tokio::test]
async fn late_response_after_dismiss_and_reopen_never_binds_or_overwrites() {
    let runtime = Arc::new(RecordingQaRuntime::default());
    let polisher = Arc::new(ScriptedPolisher::default());
    let (backend, data_dir) = backend(runtime.clone(), polisher.clone());
    let qa = Arc::clone(&backend.services().qa);
    let voice = Arc::clone(&backend.services().selection_voice);

    let cap1 = SelectionCapture {
        text: "first selection".into(),
        source_app: Some("Editor1".into()),
    };
    let sel1 = begin_resolved_edit(&voice, &cap1, "translate").await;
    qa.set_edit_instruction_mode(true).await.unwrap();
    polisher.block_next.store(true, Ordering::SeqCst);
    polisher.push_rewrite("late first result");

    let first = tokio::spawn({
        let qa = Arc::clone(&qa);
        async move {
            qa.submit_selection_edit(sel1, cap1, "translate".into())
                .await
        }
    });
    wait_notified(&polisher.entered, "first polisher call").await;

    qa.dismiss().await.unwrap();
    // Dismiss cannot see an in-flight Processing session via preview(), so end sel1
    // before opening the second selection edit while first's model call finishes late.
    voice.cancel(Some(sel1)).await.unwrap();

    let cap2 = SelectionCapture {
        text: "second selection".into(),
        source_app: Some("Editor2".into()),
    };
    let sel2 = begin_resolved_edit(&voice, &cap2, "translate").await;
    qa.set_edit_instruction_mode(true).await.unwrap();
    polisher.push_rewrite("fresh second result");
    qa.submit_selection_edit(sel2, cap2, "translate".into())
        .await
        .unwrap();
    let second_snap = qa.snapshot().await.unwrap();

    polisher.release.notify_one();
    assert_eq!(
        tokio::time::timeout(WAIT_LIMIT, first)
            .await
            .expect("late first turn must complete")
            .unwrap()
            .unwrap_err()
            .code,
        BackendErrorCode::Cancelled
    );

    assert_eq!(qa.snapshot().await.unwrap(), second_snap);
    {
        let bound = runtime.bound_targets.lock().unwrap();
        assert_eq!(bound.len(), 1);
        assert_eq!(bound[0].1, sel2);
    }
    assert_eq!(
        voice
            .preview(second_snap.conversation_id)
            .await
            .unwrap()
            .unwrap()
            .session_id,
        sel2
    );
    let _ = std::fs::remove_dir_all(data_dir);
}

#[tokio::test]
async fn cancel_during_followup_keeps_existing_preview_intact() {
    let runtime = Arc::new(RecordingQaRuntime::default());
    let polisher = Arc::new(ScriptedPolisher::default());
    let (backend, data_dir) = backend(runtime.clone(), polisher.clone());
    let (sel_id, conv_id) = start_translated_preview(&backend, &polisher).await;

    runtime.block_prepare.store(true, Ordering::SeqCst);
    let qa = Arc::clone(&backend.services().qa);
    let followup = tokio::spawn(async move { qa.submit_text("slow follow-up".into()).await });
    wait_notified(&runtime.prepare_entered, "prepare_selection_edit").await;

    let turn_id = backend
        .services()
        .qa
        .snapshot()
        .await
        .unwrap()
        .session_id
        .unwrap();
    backend.services().qa.cancel(Some(turn_id)).await.unwrap();
    runtime.block_prepare.store(false, Ordering::SeqCst);
    runtime.prepare_release.notify_one();
    assert_eq!(
        tokio::time::timeout(WAIT_LIMIT, followup)
            .await
            .expect("cancelled follow-up must return")
            .unwrap()
            .unwrap_err()
            .code,
        BackendErrorCode::Cancelled
    );

    let preview = backend
        .services()
        .selection_voice
        .preview(Some(conv_id))
        .await
        .unwrap()
        .unwrap();
    assert_eq!(preview.session_id, sel_id);
    assert_eq!(preview.text, "This is the translated English draft.");

    polisher.push_rewrite("Retried after cancel.");
    backend
        .services()
        .qa
        .submit_text("再精简一些".into())
        .await
        .unwrap();
    assert_eq!(
        backend
            .services()
            .qa
            .snapshot()
            .await
            .unwrap()
            .messages
            .last()
            .unwrap()
            .content,
        "Retried after cancel."
    );
    let _ = std::fs::remove_dir_all(data_dir);
}

#[tokio::test]
async fn failed_followup_keeps_apply_and_revert_available_for_current_turn_only() {
    let runtime = Arc::new(RecordingQaRuntime::default());
    let polisher = Arc::new(ScriptedPolisher::default());
    let (backend, data_dir) = backend(runtime.clone(), polisher.clone());
    let (sel_id, conv_id) = start_translated_preview(&backend, &polisher).await;

    polisher.push_rewrite("V2 concise.");
    backend
        .services()
        .qa
        .submit_text("再精简一些".into())
        .await
        .unwrap();
    let v2_turn = backend
        .services()
        .qa
        .snapshot()
        .await
        .unwrap()
        .session_id
        .unwrap();

    polisher.push_err(BackendError::new(
        BackendErrorCode::Provider,
        "Authorization: Bearer sk-secret-456",
    ));
    let err = backend
        .services()
        .qa
        .submit_text("再改语气".into())
        .await
        .unwrap_err();
    assert_eq!(err.message, "QA request failed");

    let failed = backend.services().qa.snapshot().await.unwrap();
    let failed_turn = failed.session_id.unwrap();
    assert_ne!(failed_turn, v2_turn);
    assert_eq!(failed.phase, QaPhase::Failed);
    assert!(failed.edit_apply_available);
    assert!(failed.edit_revert_available);
    assert_eq!(failed.last_error.as_deref(), Some("QA request failed"));
    let last_error_event = backend
        .replay_events_after(0)
        .events
        .into_iter()
        .rev()
        .find_map(|event| match event.kind {
            crate::events::BackendEventKind::QaState(state)
                if state.kind == crate::events::QaStateKind::Error =>
            {
                Some(state)
            }
            _ => None,
        })
        .expect("must emit error state event");
    assert_eq!(last_error_event.edit_apply_available, Some(true));
    assert_eq!(last_error_event.edit_revert_available, Some(true));

    // Stale turn token from V2 must remain rejected.
    assert_eq!(
        backend
            .services()
            .qa
            .revert_edit_preview(v2_turn)
            .await
            .unwrap_err()
            .code,
        BackendErrorCode::Cancelled
    );
    assert_eq!(
        backend
            .services()
            .qa
            .begin_edit_preview_apply(v2_turn, "V2 concise.".into())
            .await
            .unwrap_err()
            .code,
        BackendErrorCode::Cancelled
    );

    // Reverting from the failed turn restores Completed with V1 and clears last_error.
    backend
        .services()
        .qa
        .revert_edit_preview(failed_turn)
        .await
        .unwrap();
    let reverted = backend.services().qa.snapshot().await.unwrap();
    assert_eq!(reverted.phase, QaPhase::Completed);
    assert!(reverted.last_error.is_none());
    assert!(reverted.edit_apply_available);
    assert!(!reverted.edit_revert_available);
    assert_eq!(
        reverted.messages.last().unwrap().content,
        "This is the translated English draft."
    );

    // A second failed turn still allows applying directly without rewriting preview.
    polisher.push_err(BackendError::new(
        BackendErrorCode::Provider,
        "transient outage",
    ));
    backend
        .services()
        .qa
        .submit_text("再精简".into())
        .await
        .unwrap_err();
    let failed_apply = backend.services().qa.snapshot().await.unwrap();
    assert_eq!(failed_apply.phase, QaPhase::Failed);
    assert!(failed_apply.edit_apply_available);
    assert!(!failed_apply.edit_revert_available);
    let ticket = backend
        .services()
        .qa
        .begin_edit_preview_apply(
            failed_apply.session_id.unwrap(),
            "This is the translated English draft.".into(),
        )
        .await
        .unwrap();
    assert_eq!(ticket.session_id, sel_id);
    assert_eq!(ticket.owner_session_id, Some(conv_id));
    assert_eq!(ticket.source_text, "原文中文段落");
    assert_eq!(ticket.source_app.as_deref(), Some("EditorA"));
    assert_eq!(
        ticket.replacement_text,
        "This is the translated English draft."
    );
    assert_eq!(runtime.prepare_text_calls.load(Ordering::SeqCst), 0);
    let _ = std::fs::remove_dir_all(data_dir);
}

#[tokio::test]
async fn cancelled_inflight_followup_pops_pending_user_and_restores_apply_and_revert() {
    let runtime = Arc::new(RecordingQaRuntime::default());
    let polisher = Arc::new(ScriptedPolisher::default());
    let (backend, data_dir) = backend(runtime.clone(), polisher.clone());
    let (sel_id, conv_id) = start_translated_preview(&backend, &polisher).await;

    polisher.push_rewrite("V2 concise.");
    backend
        .services()
        .qa
        .submit_text("再精简一些".into())
        .await
        .unwrap();
    let v2_turn = backend
        .services()
        .qa
        .snapshot()
        .await
        .unwrap()
        .session_id
        .unwrap();

    // Block inside polisher so the follow-up user message is already appended.
    polisher.block_next.store(true, Ordering::SeqCst);
    polisher.push_err(BackendError::new(BackendErrorCode::Cancelled, "cancelled"));
    let qa = Arc::clone(&backend.services().qa);
    let followup = tokio::spawn(async move { qa.submit_text("待取消指令".into()).await });
    wait_notified(&polisher.entered, "blocked follow-up polisher call").await;

    let cancelled_turn = backend
        .services()
        .qa
        .snapshot()
        .await
        .unwrap()
        .session_id
        .unwrap();
    backend
        .services()
        .qa
        .cancel(Some(cancelled_turn))
        .await
        .unwrap();
    polisher.release.notify_one();
    assert_eq!(
        tokio::time::timeout(WAIT_LIMIT, followup)
            .await
            .expect("cancelled follow-up must exit")
            .unwrap()
            .unwrap_err()
            .code,
        BackendErrorCode::Cancelled
    );

    let snap = backend.services().qa.snapshot().await.unwrap();
    assert_eq!(snap.phase, QaPhase::Cancelled);
    assert!(snap.edit_apply_available);
    assert!(snap.edit_revert_available);
    assert_eq!(snap.messages.last().unwrap().role, "assistant");
    assert_eq!(snap.messages.last().unwrap().content, "V2 concise.");
    let cancelled_event = backend
        .replay_events_after(0)
        .events
        .into_iter()
        .rev()
        .find_map(|event| match event.kind {
            crate::events::BackendEventKind::QaState(state)
                if state.kind == crate::events::QaStateKind::Cancelled =>
            {
                Some(state)
            }
            _ => None,
        })
        .expect("must emit cancelled state event");
    assert_eq!(cancelled_event.edit_apply_available, Some(true));
    assert_eq!(cancelled_event.edit_revert_available, Some(true));

    assert_eq!(
        backend
            .services()
            .qa
            .revert_edit_preview(v2_turn)
            .await
            .unwrap_err()
            .code,
        BackendErrorCode::Cancelled
    );
    backend
        .services()
        .qa
        .revert_edit_preview(cancelled_turn)
        .await
        .unwrap();
    let ticket = backend
        .services()
        .qa
        .begin_edit_preview_apply(
            cancelled_turn,
            "This is the translated English draft.".into(),
        )
        .await
        .unwrap();
    assert_eq!(ticket.session_id, sel_id);
    assert_eq!(ticket.owner_session_id, Some(conv_id));
    let _ = std::fs::remove_dir_all(data_dir);
}

#[tokio::test]
async fn cancel_during_model_await_blocks_late_pollution_cancels_polisher_and_allows_immediate_retry(
) {
    let runtime = Arc::new(RecordingQaRuntime::default());
    let polisher = Arc::new(ScriptedPolisher::default());
    let (backend, data_dir) = backend(runtime.clone(), polisher.clone());
    let (sel_id, conv_id) = start_translated_preview(&backend, &polisher).await;

    polisher.push_rewrite("V2 concise.");
    backend
        .services()
        .qa
        .submit_text("再精简一些".into())
        .await
        .unwrap();

    // Block truly inside polisher.polish().await with a SUCCESSFUL late rewrite queued.
    polisher.block_next.store(true, Ordering::SeqCst);
    polisher.push_rewrite("LATE POLLUTED RESULT");
    let qa = Arc::clone(&backend.services().qa);
    let followup = tokio::spawn(async move { qa.submit_text("慢速后续指令".into()).await });
    wait_notified(&polisher.entered, "model await for follow-up").await;

    let cancelled_request_id = *polisher
        .seen_sessions
        .lock()
        .unwrap()
        .last()
        .expect("polisher must have seen the follow-up request");
    let cancelled_turn = backend
        .services()
        .qa
        .snapshot()
        .await
        .unwrap()
        .session_id
        .unwrap();

    // Non-clear cancel must cancel the preview's polisher request without dropping the preview.
    backend
        .services()
        .qa
        .cancel(Some(cancelled_turn))
        .await
        .unwrap();
    // Must exit with Cancelled immediately without waiting for the blocked model response.
    assert_eq!(
        tokio::time::timeout(WAIT_LIMIT, followup)
            .await
            .expect("cancelled follow-up must return promptly")
            .unwrap()
            .unwrap_err()
            .code,
        BackendErrorCode::Cancelled
    );
    polisher.release.notify_one();

    assert!(
        polisher
            .cancelled_sessions
            .lock()
            .unwrap()
            .contains(&cancelled_request_id),
        "non-clear QA cancel must forward polisher.cancel for the in-flight preview edit"
    );
    let preview = backend
        .services()
        .selection_voice
        .preview(Some(conv_id))
        .await
        .unwrap()
        .expect("non-clear cancel must never drop the live preview");
    assert_eq!(preview.session_id, sel_id);
    assert_eq!(preview.text, "V2 concise.");
    assert!(preview.can_revert);

    let cancelled_snap = backend.services().qa.snapshot().await.unwrap();
    assert_eq!(cancelled_snap.phase, QaPhase::Cancelled);
    assert!(cancelled_snap.edit_apply_available);
    assert!(cancelled_snap.edit_revert_available);
    assert_eq!(
        cancelled_snap.messages.last().unwrap().content,
        "V2 concise."
    );

    // Immediate retry must succeed without Busy, edit V2 (never late pollution), and use a fresh request id.
    polisher.push_rewrite("Retried V3.");
    backend
        .services()
        .qa
        .submit_text("立即重试".into())
        .await
        .unwrap();
    let retry_request_id = *polisher.seen_sessions.lock().unwrap().last().unwrap();
    assert_ne!(retry_request_id, cancelled_request_id);
    let last_prompt = polisher.prompts.lock().unwrap().last().unwrap().clone();
    assert!(last_prompt.contains("V2 concise."));
    assert!(!last_prompt.contains("LATE POLLUTED RESULT"));

    // Verify revision stack contains ONLY [V1, V2, Retried V3] (no polluted entry).
    let retry_turn = backend
        .services()
        .qa
        .snapshot()
        .await
        .unwrap()
        .session_id
        .unwrap();
    backend
        .services()
        .qa
        .revert_edit_preview(retry_turn)
        .await
        .unwrap();
    assert_eq!(
        backend
            .services()
            .selection_voice
            .preview(Some(conv_id))
            .await
            .unwrap()
            .unwrap()
            .text,
        "V2 concise."
    );
    backend
        .services()
        .qa
        .revert_edit_preview(retry_turn)
        .await
        .unwrap();
    let at_v1 = backend
        .services()
        .selection_voice
        .preview(Some(conv_id))
        .await
        .unwrap()
        .unwrap();
    assert_eq!(at_v1.text, "This is the translated English draft.");
    assert!(!at_v1.can_revert);

    let _ = std::fs::remove_dir_all(data_dir);
}

#[tokio::test]
async fn multi_step_qa_revert_tracks_can_revert_from_v3_to_v2_to_v1() {
    let runtime = Arc::new(RecordingQaRuntime::default());
    let polisher = Arc::new(ScriptedPolisher::default());
    let (backend, data_dir) = backend(runtime.clone(), polisher.clone());
    let (_sel_id, conv_id) = start_translated_preview(&backend, &polisher).await;

    polisher.push_rewrite("V2 concise.");
    backend
        .services()
        .qa
        .submit_text("再精简一些".into())
        .await
        .unwrap();

    polisher.push_rewrite("V3 polished.");
    backend
        .services()
        .qa
        .submit_text("更正式一些".into())
        .await
        .unwrap();

    let v3_snap = backend.services().qa.snapshot().await.unwrap();
    let v3_turn = v3_snap.session_id.unwrap();
    assert!(v3_snap.edit_apply_available);
    assert!(v3_snap.edit_revert_available);

    // V3 -> V2: V1 is still below V2, so edit_revert_available must stay true.
    backend
        .services()
        .qa
        .revert_edit_preview(v3_turn)
        .await
        .unwrap();
    let v2_snap = backend.services().qa.snapshot().await.unwrap();
    assert_eq!(v2_snap.phase, QaPhase::Completed);
    assert_eq!(v2_snap.messages.last().unwrap().content, "V2 concise.");
    assert!(v2_snap.edit_apply_available);
    assert!(v2_snap.edit_revert_available);
    let v2_preview = backend
        .services()
        .selection_voice
        .preview(Some(conv_id))
        .await
        .unwrap()
        .unwrap();
    assert_eq!(v2_preview.text, "V2 concise.");
    assert!(v2_preview.can_revert);
    let v2_event = backend
        .replay_events_after(0)
        .events
        .into_iter()
        .rev()
        .find_map(|event| match event.kind {
            crate::events::BackendEventKind::QaState(state)
                if state.kind == crate::events::QaStateKind::Answer =>
            {
                Some(state)
            }
            _ => None,
        })
        .expect("revert to V2 must emit answer state event");
    assert_eq!(v2_event.edit_revert_available, Some(true));

    // V2 -> V1: root reached, so edit_revert_available must become false.
    backend
        .services()
        .qa
        .revert_edit_preview(v3_turn)
        .await
        .unwrap();
    let v1_snap = backend.services().qa.snapshot().await.unwrap();
    assert_eq!(v1_snap.phase, QaPhase::Completed);
    assert_eq!(
        v1_snap.messages.last().unwrap().content,
        "This is the translated English draft."
    );
    assert!(v1_snap.edit_apply_available);
    assert!(!v1_snap.edit_revert_available);
    let v1_preview = backend
        .services()
        .selection_voice
        .preview(Some(conv_id))
        .await
        .unwrap()
        .unwrap();
    assert_eq!(v1_preview.text, "This is the translated English draft.");
    assert!(!v1_preview.can_revert);
    let v1_event = backend
        .replay_events_after(0)
        .events
        .into_iter()
        .rev()
        .find_map(|event| match event.kind {
            crate::events::BackendEventKind::QaState(state)
                if state.kind == crate::events::QaStateKind::Answer =>
            {
                Some(state)
            }
            _ => None,
        })
        .expect("revert to V1 must emit answer state event");
    assert_eq!(v1_event.edit_revert_available, Some(false));

    assert_eq!(
        backend
            .services()
            .qa
            .revert_edit_preview(v3_turn)
            .await
            .unwrap_err()
            .code,
        BackendErrorCode::InvalidState
    );

    let _ = std::fs::remove_dir_all(data_dir);
}

#[tokio::test]
async fn bind_failure_on_first_turn_reports_target_binding_error_and_clears_new_preview() {
    let runtime = Arc::new(RecordingQaRuntime::default());
    let polisher = Arc::new(ScriptedPolisher::default());
    let (backend, data_dir) = backend(runtime.clone(), polisher.clone());
    let voice = &backend.services().selection_voice;
    let qa = &backend.services().qa;

    let capture = SelectionCapture {
        text: "source text".into(),
        source_app: Some("EditorA".into()),
    };
    let sel_id = begin_resolved_edit(voice, &capture, "translate").await;
    *runtime.fail_bind_target.lock().unwrap() = Some(BackendError::new(
        BackendErrorCode::InvalidState,
        "No selection was bound before opening Ask",
    ));
    polisher.push_rewrite("unused draft");
    qa.set_edit_instruction_mode(true).await.unwrap();

    let err = qa
        .submit_selection_edit(sel_id, capture, "translate".into())
        .await
        .unwrap_err();
    assert_eq!(err.code, BackendErrorCode::InvalidState);
    assert_ne!(err.message, "QA request failed");
    assert!(err.message.to_ascii_lowercase().contains("target"));
    let conv_id = qa.snapshot().await.unwrap().conversation_id;
    assert!(voice.preview(conv_id).await.unwrap().is_none());
    let _ = std::fs::remove_dir_all(data_dir);
}

#[tokio::test]
async fn toctou_edit_preview_cannot_recreate_or_bind_a_new_selection_session() {
    struct VanishingVoice {
        owner: SessionId,
        expected: SessionId,
        stray: SessionId,
        cancelled: Mutex<Vec<SessionId>>,
        seen_capture_texts: Mutex<Vec<String>>,
        simulate_stray: bool,
    }

    impl SelectionVoiceApi for VanishingVoice {
        fn cancel(
            &self,
            session_id: Option<SessionId>,
        ) -> BoxFuture<'static, Result<(), BackendError>> {
            if let Some(id) = session_id {
                self.cancelled.lock().unwrap().push(id);
            }
            Box::pin(async { Ok(()) })
        }
        fn snapshot(&self) -> BoxFuture<'static, Result<SelectionVoiceSnapshot, BackendError>> {
            Box::pin(async { Ok(SelectionVoiceSnapshot::default()) })
        }
        fn begin(
            &self,
            _c: SelectionCapture,
        ) -> BoxFuture<'static, Result<SessionId, BackendError>> {
            unimplemented!()
        }
        fn mark_processing(&self, _id: SessionId) -> BoxFuture<'static, Result<(), BackendError>> {
            unimplemented!()
        }
        fn process_transcript(
            &self,
            _id: SessionId,
            _t: String,
        ) -> BoxFuture<'static, Result<crate::domains::SelectionVoiceDisposition, BackendError>>
        {
            unimplemented!()
        }
        fn resolve_instruction(
            &self,
            _r: crate::domains::SelectionVoiceInstructionRequest,
        ) -> BoxFuture<'static, Result<crate::domains::SelectionVoiceDisposition, BackendError>>
        {
            unimplemented!()
        }
        fn confirm_intent(
            &self,
            _id: SessionId,
            _i: String,
        ) -> BoxFuture<'static, Result<crate::domains::SelectionVoiceDisposition, BackendError>>
        {
            unimplemented!()
        }
        fn prepare_edit(
            &self,
            _id: SessionId,
            _o: Option<SessionId>,
        ) -> BoxFuture<'static, Result<SelectionVoiceEditAction, BackendError>> {
            unimplemented!()
        }
        fn edit_preview(
            &self,
            request: SelectionVoiceEditRequest,
        ) -> BoxFuture<'static, Result<SelectionVoiceEditPreviewResult, BackendError>> {
            self.seen_capture_texts
                .lock()
                .unwrap()
                .push(request.capture.text.clone());
            let owner = self.owner;
            let stray = self.stray;
            let simulate_stray = self.simulate_stray;
            Box::pin(async move {
                if !simulate_stray && request.capture.text.trim().is_empty() {
                    return Err(BackendError::new(
                        BackendErrorCode::InvalidArgument,
                        "selected text must not be empty",
                    ));
                }
                Ok(SelectionVoiceEditPreviewResult {
                    preview: SelectionVoicePreview {
                        session_id: stray,
                        owner_session_id: Some(owner),
                        source_text: "stray".into(),
                        text: "stray draft".into(),
                        summary: None,
                        source_app: Some("StrayApp".into()),
                        can_revert: false,
                    },
                    replaced_existing: false,
                })
            })
        }
        fn set_preview(
            &self,
            _u: SelectionVoicePreviewUpdate,
        ) -> BoxFuture<'static, Result<(), BackendError>> {
            unimplemented!()
        }
        fn replace_preview(
            &self,
            _o: Option<SessionId>,
            _t: String,
            _s: Option<String>,
        ) -> BoxFuture<'static, Result<(), BackendError>> {
            unimplemented!()
        }
        fn preview(
            &self,
            owner: Option<SessionId>,
        ) -> BoxFuture<'static, Result<Option<SelectionVoicePreview>, BackendError>> {
            let expected = self.expected;
            let matched = owner == Some(self.owner);
            Box::pin(async move {
                Ok(matched.then(|| SelectionVoicePreview {
                    session_id: expected,
                    owner_session_id: owner,
                    source_text: "original".into(),
                    text: "translated v1".into(),
                    summary: None,
                    source_app: Some("EditorA".into()),
                    can_revert: false,
                }))
            })
        }
        fn revert_preview(
            &self,
            _o: Option<SessionId>,
        ) -> Result<SelectionVoicePreview, BackendError> {
            unimplemented!()
        }
        fn begin_preview_apply(
            &self,
            _o: Option<SessionId>,
            _t: String,
        ) -> Result<crate::domains::SelectionVoiceApplyTicket, BackendError> {
            unimplemented!()
        }
        fn finish_preview_apply(
            &self,
            _t: SessionId,
            _o: crate::domains::SelectionVoiceApplyOutcome,
        ) -> BoxFuture<'static, Result<(), BackendError>> {
            unimplemented!()
        }
        fn complete(&self, _id: SessionId) -> BoxFuture<'static, Result<(), BackendError>> {
            unimplemented!()
        }
    }

    for simulate_stray in [false, true] {
        let runtime = Arc::new(RecordingQaRuntime::default());
        let owner = SessionId::new();
        let expected = SessionId::new();
        let stray = SessionId::new();
        let voice = Arc::new(VanishingVoice {
            owner,
            expected,
            stray,
            cancelled: Mutex::new(Vec::new()),
            seen_capture_texts: Mutex::new(Vec::new()),
            simulate_stray,
        });
        let qa = crate::qa_service::QaService::new(
            runtime.clone(),
            Arc::new(crate::ports::NoopHostActions),
        );
        qa.bind_event_publisher(BackendEventPublisher::new(Arc::new(
            crate::events::EventBus::new(32),
        )));
        let qa = crate::qa_service::QaService {
            selection_voice: Some(voice.clone()),
            ..qa
        };
        {
            let mut state = qa.state.lock().unwrap();
            state.snapshot.conversation_id = Some(owner);
            state.snapshot.edit_instruction_mode = true;
            state.snapshot.edit_apply_available = true;
        }
        let err = qa.submit_text("再精简一些".into()).await.unwrap_err();
        assert_eq!(
            voice.seen_capture_texts.lock().unwrap().as_slice(),
            &[""],
            "follow-up edit_preview must omit capture.text so a vanished preview cannot recreate a session"
        );
        assert!(runtime.bound_targets.lock().unwrap().is_empty());
        if simulate_stray {
            assert_eq!(err.code, BackendErrorCode::Cancelled);
            assert_eq!(voice.cancelled.lock().unwrap().as_slice(), &[stray]);
        } else {
            assert_eq!(err.code, BackendErrorCode::InvalidState);
            assert!(err.message.to_ascii_lowercase().contains("preview"));
        }
    }
}
