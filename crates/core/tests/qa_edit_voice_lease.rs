use std::collections::VecDeque;
use std::sync::{Arc, Mutex};

use futures_util::future::BoxFuture;
use openless_core::testing::{
    FixtureAudioRecorder, FixtureSelectionRuntime, FixtureTextInserter, FixtureTextPolisher,
    FixtureTranscriptionEngine,
};
use openless_core::{
    BackendConfig, BackendDependencies, BackendError, BackendErrorCode, DictationContext,
    InsertOutcome, OpenLessBackend, PipelineDictationEngine, PolishOutput, QaInput, QaPhase,
    QaProgress, QaProgressSink, QaRuntimeAdapter, QaTurnRequest, QaTurnResult,
    RecordingControlAction, RecordingControlSink, SelectionCapture,
    SelectionVoiceInstructionRequest, SelectionVoiceIntentMode, SelectionVoiceManualIntent,
    SelectionVoicePhase, SelectionVoicePreviewUpdate, SessionId, TextPolisher, TextStreamSink,
};

struct QaPlatform;

fn input(text: String) -> QaInput {
    QaInput {
        text,
        selection_text: Some("original selection".into()),
        selection_source_app: Some("Fixture Editor".into()),
    }
}

impl QaRuntimeAdapter for QaPlatform {
    fn prepare_text(
        &self,
        _session_id: SessionId,
        text: String,
    ) -> BoxFuture<'static, Result<QaInput, BackendError>> {
        Box::pin(async move { Ok(input(text)) })
    }

    fn prepare_selection_edit(
        &self,
        _session_id: SessionId,
        _selection_voice_session_id: SessionId,
        capture: SelectionCapture,
        instruction: String,
    ) -> BoxFuture<'static, Result<QaInput, BackendError>> {
        assert_eq!(capture.text, "original selection");
        Box::pin(async move {
            Ok(QaInput {
                text: instruction,
                selection_text: Some(capture.text),
                selection_source_app: capture.source_app,
            })
        })
    }

    fn start_recording(
        &self,
        session_id: SessionId,
        progress: Arc<dyn QaProgressSink>,
    ) -> BoxFuture<'static, Result<(), BackendError>> {
        Box::pin(async move {
            progress.publish(
                session_id,
                QaProgress::SelectionCaptured(input(String::new()).selection_text),
            )
        })
    }

    fn finish_recording(
        &self,
        _session_id: SessionId,
    ) -> BoxFuture<'static, Result<QaInput, BackendError>> {
        Box::pin(async { Ok(input("shorten it".into())) })
    }

    fn answer(
        &self,
        _request: QaTurnRequest,
        _progress: Arc<dyn QaProgressSink>,
    ) -> BoxFuture<'static, Result<QaTurnResult, BackendError>> {
        panic!("edit instructions must use the shared Selection Voice workflow")
    }

    fn bind_selection_voice_target(
        &self,
        _qa_session_id: SessionId,
        _selection_voice_session_id: SessionId,
    ) -> Result<(), BackendError> {
        Ok(())
    }

    fn cancel(&self, _session_id: SessionId) -> BoxFuture<'static, Result<(), BackendError>> {
        Box::pin(async { Ok(()) })
    }
}

struct ScriptedEditPolisher {
    outputs: Mutex<VecDeque<String>>,
    prompts: Mutex<Vec<String>>,
}

impl ScriptedEditPolisher {
    fn new(outputs: impl IntoIterator<Item = impl Into<String>>) -> Arc<Self> {
        Arc::new(Self {
            outputs: Mutex::new(
                outputs
                    .into_iter()
                    .map(|text| {
                        format!(
                            "<edit_plan><full_rewrite><text>{}</text></full_rewrite></edit_plan>",
                            text.into()
                        )
                    })
                    .collect(),
            ),
            prompts: Mutex::new(Vec::new()),
        })
    }

    fn prompts(&self) -> Vec<String> {
        self.prompts.lock().unwrap().clone()
    }
}

impl TextPolisher for ScriptedEditPolisher {
    fn polish(
        &self,
        _session_id: SessionId,
        _context: Arc<DictationContext>,
        raw_text: String,
        _partials: Arc<dyn TextStreamSink>,
    ) -> BoxFuture<'static, Result<PolishOutput, BackendError>> {
        self.prompts.lock().unwrap().push(raw_text);
        let output = self
            .outputs
            .lock()
            .unwrap()
            .pop_front()
            .expect("scripted edit polisher output exhausted");
        Box::pin(async move { Ok(PolishOutput::text(output)) })
    }

    fn cancel(&self, _session_id: SessionId) -> BoxFuture<'static, Result<(), BackendError>> {
        Box::pin(async { Ok(()) })
    }
}

fn backend_with_polisher(polisher: Arc<dyn TextPolisher>) -> (OpenLessBackend, std::path::PathBuf) {
    openless_adapters_storage::filesystem::install();
    let data_dir =
        std::env::temp_dir().join(format!("openless-qa-edit-lease-{}", SessionId::new()));
    let mut dependencies = BackendDependencies::unsupported();
    dependencies.qa_runtime = Some(Arc::new(QaPlatform));
    dependencies.selection_polisher = Some(polisher);
    dependencies.selection_runtime = Some(Arc::new(FixtureSelectionRuntime::successful(
        SelectionCapture {
            text: "original selection".into(),
            source_app: None,
        },
        InsertOutcome::Inserted,
    )));
    dependencies.dictation_engine = Arc::new(PipelineDictationEngine::new(
        Arc::new(FixtureAudioRecorder::default()),
        Arc::new(FixtureTranscriptionEngine::successful("shorten it", 100)),
        Arc::new(FixtureTextPolisher::successful("dictation text")),
    ));
    dependencies.text_inserter =
        Arc::new(FixtureTextInserter::with_outcome(InsertOutcome::Inserted));
    let backend = OpenLessBackend::new(
        BackendConfig {
            data_dir: data_dir.clone(),
            ..BackendConfig::default()
        },
        dependencies,
    )
    .unwrap();
    (backend, data_dir)
}

fn backend() -> (OpenLessBackend, std::path::PathBuf) {
    backend_with_polisher(Arc::new(FixtureTextPolisher::successful(
        "<edit_plan><full_rewrite><text>short</text></full_rewrite></edit_plan>",
    )))
}

#[tokio::test]
async fn first_qa_voice_edit_generates_a_preview_without_claiming_another_microphone() {
    let (backend, data_dir) = backend();
    let qa = &backend.services().qa;
    qa.set_edit_instruction_mode(true).await.unwrap();
    qa.toggle_recording().await.unwrap();
    let turn = qa.snapshot().await.unwrap().session_id.unwrap();
    qa.stop_recording(turn).await.unwrap();

    let snapshot = qa.snapshot().await.unwrap();
    assert_eq!(snapshot.phase, QaPhase::Completed);
    assert!(snapshot.edit_apply_available);
    assert_eq!(snapshot.messages.last().unwrap().content, "short");
    assert_eq!(
        backend
            .services()
            .selection_voice
            .snapshot()
            .await
            .unwrap()
            .phase,
        SelectionVoicePhase::Preview
    );
    qa.dismiss().await.unwrap();
    std::fs::remove_dir_all(data_dir).unwrap();
}

#[tokio::test]
async fn text_edit_preview_accepts_a_voice_follow_up() {
    let polisher = ScriptedEditPolisher::new(["short", "shorter"]);
    let (backend, data_dir) = backend_with_polisher(polisher.clone());
    backend.start().await.unwrap();
    let qa = &backend.services().qa;
    let voice = &backend.services().selection_voice;
    qa.set_edit_instruction_mode(true).await.unwrap();
    qa.submit_text("shorten it".into()).await.unwrap();
    let previous = qa.snapshot().await.unwrap();
    assert!(previous.edit_apply_available);
    assert!(!previous.edit_revert_available);
    let initial_preview = voice
        .preview(previous.conversation_id)
        .await
        .unwrap()
        .unwrap();
    assert_eq!(initial_preview.source_text, "original selection");
    assert_eq!(initial_preview.text, "short");
    assert!(!initial_preview.can_revert);

    qa.toggle_recording().await.unwrap();
    let recording = qa.snapshot().await.unwrap();
    assert_ne!(recording.session_id, previous.session_id);
    assert_eq!(recording.conversation_id, previous.conversation_id);
    assert!(recording.selection_preview.is_none());
    assert_eq!(
        backend.start_dictation().await.unwrap_err().code,
        BackendErrorCode::Busy
    );
    qa.stop_recording(recording.session_id.unwrap())
        .await
        .unwrap();
    let completed = qa.snapshot().await.unwrap();
    assert_eq!(completed.phase, QaPhase::Completed);
    assert_eq!(completed.messages.len(), 4);
    assert_eq!(completed.messages.last().unwrap().content, "shorter");
    assert!(completed.edit_apply_available);
    assert!(completed.edit_revert_available);
    let updated_preview = voice
        .preview(completed.conversation_id)
        .await
        .unwrap()
        .unwrap();
    assert_eq!(updated_preview.session_id, initial_preview.session_id);
    assert_eq!(updated_preview.source_text, "original selection");
    assert_eq!(updated_preview.text, "shorter");
    assert!(updated_preview.can_revert);

    let prompts = polisher.prompts();
    assert_eq!(prompts.len(), 2);
    assert!(prompts[1].contains("<draft>\nshort\n</draft>"));
    assert!(!prompts[1].contains("original selection"));

    qa.revert_edit_preview(completed.session_id.unwrap())
        .await
        .unwrap();
    let reverted = qa.snapshot().await.unwrap();
    assert_eq!(reverted.phase, QaPhase::Completed);
    assert_eq!(reverted.messages.last().unwrap().content, "short");
    assert!(reverted.edit_apply_available);
    assert!(!reverted.edit_revert_available);
    let reverted_preview = voice
        .preview(reverted.conversation_id)
        .await
        .unwrap()
        .unwrap();
    assert_eq!(reverted_preview.session_id, initial_preview.session_id);
    assert_eq!(reverted_preview.source_text, "original selection");
    assert_eq!(reverted_preview.text, "short");
    assert!(!reverted_preview.can_revert);

    qa.dismiss().await.unwrap();
    backend.shutdown().await.unwrap();
    std::fs::remove_dir_all(data_dir).unwrap();
}

#[tokio::test]
async fn identical_voice_follow_up_does_not_create_a_noop_revert_step() {
    let polisher = ScriptedEditPolisher::new(["short", "short"]);
    let (backend, data_dir) = backend_with_polisher(polisher);
    backend.start().await.unwrap();
    let qa = &backend.services().qa;
    let voice = &backend.services().selection_voice;
    qa.set_edit_instruction_mode(true).await.unwrap();
    qa.submit_text("shorten it".into()).await.unwrap();
    let previous = qa.snapshot().await.unwrap();
    let initial_preview = voice
        .preview(previous.conversation_id)
        .await
        .unwrap()
        .unwrap();

    qa.toggle_recording().await.unwrap();
    let recording = qa.snapshot().await.unwrap();
    qa.stop_recording(recording.session_id.unwrap())
        .await
        .unwrap();
    let completed = qa.snapshot().await.unwrap();
    assert_eq!(completed.phase, QaPhase::Completed);
    assert_eq!(completed.messages.len(), 4);
    assert_eq!(completed.messages.last().unwrap().content, "short");
    assert!(completed.edit_apply_available);
    assert!(!completed.edit_revert_available);
    let unchanged_preview = voice
        .preview(completed.conversation_id)
        .await
        .unwrap()
        .unwrap();
    assert_eq!(unchanged_preview.session_id, initial_preview.session_id);
    assert_eq!(unchanged_preview.source_text, "original selection");
    assert_eq!(unchanged_preview.text, "short");
    assert!(!unchanged_preview.can_revert);
    assert_eq!(
        qa.revert_edit_preview(completed.session_id.unwrap())
            .await
            .unwrap_err()
            .code,
        BackendErrorCode::InvalidState
    );

    let dictation = backend.start_dictation().await.unwrap();
    backend.cancel_dictation(Some(dictation)).await.unwrap();
    qa.dismiss().await.unwrap();
    backend.shutdown().await.unwrap();
    std::fs::remove_dir_all(data_dir).unwrap();
}

#[tokio::test]
async fn voice_edit_preview_accepts_text_follow_up_revert_and_cancel() {
    let polisher = ScriptedEditPolisher::new(["voice v1", "text v2", "text v3"]);
    let (backend, data_dir) = backend_with_polisher(polisher.clone());
    backend.start().await.unwrap();
    let qa = &backend.services().qa;
    let voice = &backend.services().selection_voice;
    qa.set_edit_instruction_mode(true).await.unwrap();

    qa.toggle_recording().await.unwrap();
    let first_recording = qa.snapshot().await.unwrap().session_id.unwrap();
    qa.stop_recording(first_recording).await.unwrap();
    let first = qa.snapshot().await.unwrap();
    assert_eq!(first.phase, QaPhase::Completed);
    assert_eq!(first.messages.last().unwrap().content, "voice v1");
    assert!(first.edit_apply_available);
    assert!(!first.edit_revert_available);
    let initial_preview = voice.preview(first.conversation_id).await.unwrap().unwrap();
    assert_eq!(initial_preview.source_text, "original selection");
    assert_eq!(initial_preview.text, "voice v1");
    assert!(!initial_preview.can_revert);

    qa.submit_text("tighten further".into()).await.unwrap();
    let second = qa.snapshot().await.unwrap();
    assert_ne!(second.session_id, first.session_id);
    assert_eq!(second.conversation_id, first.conversation_id);
    assert_eq!(second.messages.len(), 4);
    assert_eq!(second.messages.last().unwrap().content, "text v2");
    assert!(second.edit_apply_available);
    assert!(second.edit_revert_available);
    let second_preview = voice
        .preview(second.conversation_id)
        .await
        .unwrap()
        .unwrap();
    assert_eq!(second_preview.session_id, initial_preview.session_id);
    assert_eq!(second_preview.source_text, "original selection");
    assert_eq!(second_preview.text, "text v2");
    assert!(second_preview.can_revert);

    // Start a voice follow-up and cancel during Recording: the bound preview stays
    // intact, recaptured selection never leaks, and the mic lease is released.
    qa.toggle_recording().await.unwrap();
    let recording = qa.snapshot().await.unwrap();
    assert_eq!(recording.phase, QaPhase::Recording);
    assert_eq!(recording.conversation_id, first.conversation_id);
    assert!(recording.selection_preview.is_none());
    assert_eq!(
        backend.start_dictation().await.unwrap_err().code,
        BackendErrorCode::Busy
    );
    qa.cancel(recording.session_id).await.unwrap();
    let cancelled = qa.snapshot().await.unwrap();
    assert_eq!(cancelled.phase, QaPhase::Cancelled);
    assert!(cancelled.selection_preview.is_none());
    assert_eq!(cancelled.messages.len(), 4);
    assert_eq!(cancelled.messages.last().unwrap().content, "text v2");
    assert!(cancelled.edit_apply_available);
    assert!(cancelled.edit_revert_available);
    let kept_preview = voice
        .preview(cancelled.conversation_id)
        .await
        .unwrap()
        .unwrap();
    assert_eq!(kept_preview.session_id, initial_preview.session_id);
    assert_eq!(kept_preview.source_text, "original selection");
    assert_eq!(kept_preview.text, "text v2");
    assert!(kept_preview.can_revert);
    let dictation = backend.start_dictation().await.unwrap();
    backend.cancel_dictation(Some(dictation)).await.unwrap();

    // Revert from the cancelled turn token, then fork via a text follow-up.
    qa.revert_edit_preview(cancelled.session_id.unwrap())
        .await
        .unwrap();
    let reverted = qa.snapshot().await.unwrap();
    assert_eq!(reverted.phase, QaPhase::Completed);
    assert_eq!(reverted.messages.last().unwrap().content, "voice v1");
    assert!(reverted.edit_apply_available);
    assert!(!reverted.edit_revert_available);

    qa.submit_text("rewrite again".into()).await.unwrap();
    let forked = qa.snapshot().await.unwrap();
    assert_eq!(forked.phase, QaPhase::Completed);
    assert_eq!(forked.messages.last().unwrap().content, "text v3");
    assert!(forked.edit_apply_available);
    assert!(forked.edit_revert_available);
    let forked_preview = voice
        .preview(forked.conversation_id)
        .await
        .unwrap()
        .unwrap();
    assert_eq!(forked_preview.session_id, initial_preview.session_id);
    assert_eq!(forked_preview.source_text, "original selection");
    assert_eq!(forked_preview.text, "text v3");
    assert!(forked_preview.can_revert);

    let prompts = polisher.prompts();
    assert_eq!(prompts.len(), 3);
    assert!(prompts[1].contains("<draft>\nvoice v1\n</draft>"));
    assert!(!prompts[1].contains("original selection"));
    assert!(prompts[2].contains("<draft>\nvoice v1\n</draft>"));
    assert!(!prompts[2].contains("text v2"));
    assert!(!prompts[2].contains("original selection"));

    qa.dismiss().await.unwrap();
    backend.shutdown().await.unwrap();
    std::fs::remove_dir_all(data_dir).unwrap();
}

#[tokio::test]
async fn text_edit_preview_does_not_reserve_or_release_the_dictation_microphone() {
    let (backend, data_dir) = backend();
    backend.start().await.unwrap();
    let qa = &backend.services().qa;
    qa.set_edit_instruction_mode(true).await.unwrap();
    qa.submit_text("shorten it".into()).await.unwrap();

    let dictation = backend.start_dictation().await.unwrap();
    qa.dismiss().await.unwrap();
    assert_eq!(backend.snapshot().dictation.session_id, Some(dictation));
    assert_eq!(
        backend.start_dictation().await.unwrap_err().code,
        BackendErrorCode::Busy
    );
    backend.cancel_dictation(Some(dictation)).await.unwrap();
    backend.shutdown().await.unwrap();
    std::fs::remove_dir_all(data_dir).unwrap();
}

struct RecordingControl;

#[tokio::test]
async fn live_selection_voice_phases_still_reserve_the_microphone() {
    let (backend, data_dir) = backend();
    backend.start().await.unwrap();
    let voice = &backend.services().selection_voice;
    let session_id = voice
        .begin(SelectionCapture {
            text: "original selection".into(),
            source_app: None,
        })
        .await
        .unwrap();
    assert_eq!(
        backend.start_dictation().await.unwrap_err().code,
        BackendErrorCode::Busy
    );
    voice.mark_processing(session_id).await.unwrap();
    assert_eq!(
        backend.start_dictation().await.unwrap_err().code,
        BackendErrorCode::Busy
    );
    voice
        .resolve_instruction(SelectionVoiceInstructionRequest {
            session_id,
            raw: "shorten it".into(),
            polished: "shorten it".into(),
            intent_mode: SelectionVoiceIntentMode::Prompt,
            manual_intent: SelectionVoiceManualIntent::Edit,
            question_keywords: Vec::new(),
            auto_classification: None,
        })
        .await
        .unwrap();
    assert_eq!(
        voice.snapshot().await.unwrap().phase,
        SelectionVoicePhase::AwaitingIntent
    );
    assert_eq!(
        backend.start_dictation().await.unwrap_err().code,
        BackendErrorCode::Busy
    );
    voice.cancel(Some(session_id)).await.unwrap();
    let dictation = backend.start_dictation().await.unwrap();
    backend.cancel_dictation(Some(dictation)).await.unwrap();
    backend.shutdown().await.unwrap();
    std::fs::remove_dir_all(data_dir).unwrap();
}

impl RecordingControlSink for RecordingControl {
    fn request(
        &self,
        _session_id: SessionId,
        _action: RecordingControlAction,
    ) -> Result<(), BackendError> {
        Ok(())
    }
}

#[tokio::test]
async fn selection_voice_preview_waits_for_its_native_capture_hold_before_new_recording() {
    let (backend, data_dir) = backend();
    backend.start().await.unwrap();
    let voice = &backend.services().selection_voice;
    let session_id = voice
        .begin(SelectionCapture {
            text: "original selection".into(),
            source_app: None,
        })
        .await
        .unwrap();
    let capture = backend
        .start_selection_voice_capture(session_id, Arc::new(RecordingControl))
        .await
        .unwrap();
    assert_eq!(
        backend.start_dictation().await.unwrap_err().code,
        BackendErrorCode::Busy
    );
    voice.mark_processing(session_id).await.unwrap();
    assert_eq!(
        backend.start_dictation().await.unwrap_err().code,
        BackendErrorCode::Busy
    );
    voice
        .set_preview(SelectionVoicePreviewUpdate {
            session_id,
            owner_session_id: None,
            text: "short".into(),
            summary: None,
        })
        .await
        .unwrap();
    assert_eq!(
        backend.start_dictation().await.unwrap_err().code,
        BackendErrorCode::Busy
    );
    capture.cancel().await.unwrap();
    let dictation = backend.start_dictation().await.unwrap();
    voice.cancel(Some(session_id)).await.unwrap();
    assert_eq!(backend.snapshot().dictation.session_id, Some(dictation));
    backend.cancel_dictation(Some(dictation)).await.unwrap();
    backend.shutdown().await.unwrap();
    std::fs::remove_dir_all(data_dir).unwrap();
}
