use std::collections::VecDeque;
use std::sync::{Arc, Mutex};

use futures_util::future::BoxFuture;
use openless_core::testing::FixtureSelectionRuntime;
use openless_core::{
    BackendConfig, BackendDependencies, BackendError, BackendErrorCode, BackendEventKind,
    BackendRepositories, DictationContext, InsertOutcome, OpenLessBackend, PolishOutput,
    SelectionCapture, SelectionPolishOutputMode, SelectionVoiceApplyOutcome,
    SelectionVoiceEditAction, SelectionVoiceEditRequest, SelectionVoiceHotkeyAction,
    SelectionVoiceHotkeyEdge, SelectionVoiceInstructionRequest, SelectionVoiceIntent,
    SelectionVoiceIntentMode, SelectionVoiceManualIntent, SelectionVoicePhase,
    SelectionVoicePreviewUpdate, SelectionVoiceRoute, SelectionVoiceSnapshot, SessionId,
    TextPolisher, TextStreamSink, UserPreferences, VoiceEditPlanRequest,
};

#[derive(Debug, Clone, PartialEq, Eq)]
struct ModelCall {
    input: String,
    system_prompt: String,
    translation_active: bool,
    translation_target: String,
}

#[derive(Clone)]
struct ScriptedPolisher {
    responses: Arc<Mutex<VecDeque<Result<PolishOutput, BackendError>>>>,
    calls: Arc<Mutex<Vec<ModelCall>>>,
}

impl ScriptedPolisher {
    fn successful(responses: impl IntoIterator<Item = impl Into<String>>) -> Self {
        Self {
            responses: Arc::new(Mutex::new(
                responses
                    .into_iter()
                    .map(|text| Ok(PolishOutput::text(text)))
                    .collect(),
            )),
            calls: Arc::new(Mutex::new(Vec::new())),
        }
    }

    fn calls(&self) -> Vec<ModelCall> {
        self.calls.lock().expect("model call lock poisoned").clone()
    }
}

impl TextPolisher for ScriptedPolisher {
    fn polish(
        &self,
        _session_id: SessionId,
        context: Arc<DictationContext>,
        raw_text: String,
        _partials: Arc<dyn TextStreamSink>,
    ) -> BoxFuture<'static, Result<PolishOutput, BackendError>> {
        self.calls
            .lock()
            .expect("model call lock poisoned")
            .push(ModelCall {
                input: raw_text,
                system_prompt: context.polish.style_system_prompt.clone(),
                translation_active: context.polish.translation_active,
                translation_target: context.polish.translation_target_language.clone(),
            });
        let response = self
            .responses
            .lock()
            .expect("model response lock poisoned")
            .pop_front()
            .expect("scripted model response exhausted");
        Box::pin(async move { response })
    }

    fn cancel(&self, _session_id: SessionId) -> BoxFuture<'static, Result<(), BackendError>> {
        Box::pin(async { Ok(()) })
    }
}

fn backend() -> (OpenLessBackend, std::path::PathBuf) {
    openless_adapters_storage::filesystem::install();
    let data_dir = std::env::temp_dir().join(format!(
        "openless-selection-voice-contract-{}",
        uuid::Uuid::new_v4().simple()
    ));
    let mut dependencies = BackendDependencies::unsupported();
    dependencies.selection_runtime = Some(Arc::new(FixtureSelectionRuntime::successful(
        SelectionCapture {
            text: "fixture".into(),
            source_app: None,
        },
        InsertOutcome::Inserted,
    )));
    dependencies.selection_polisher = Some(Arc::new(
        openless_core::testing::FixtureTextPolisher::successful("unused"),
    ));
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

fn backend_with_model(
    preferences: UserPreferences,
    polisher: Arc<ScriptedPolisher>,
) -> (OpenLessBackend, std::path::PathBuf) {
    openless_adapters_storage::filesystem::install();
    let data_dir = std::env::temp_dir().join(format!(
        "openless-selection-voice-workflow-contract-{}",
        uuid::Uuid::new_v4().simple()
    ));
    let repositories =
        BackendRepositories::open(&data_dir, &openless_core::PlatformProfile::portable()).unwrap();
    repositories.preferences.set(preferences).unwrap();
    let capture = SelectionCapture {
        text: "fixture selection".to_string(),
        source_app: Some("Fixture Editor".to_string()),
    };
    let mut dependencies = BackendDependencies::unsupported();
    dependencies.selection_runtime = Some(Arc::new(FixtureSelectionRuntime::successful(
        capture,
        InsertOutcome::Inserted,
    )));
    dependencies.selection_polisher = Some(polisher);
    let backend = OpenLessBackend::new_with_repositories(
        BackendConfig {
            data_dir: data_dir.clone(),
            ..BackendConfig::default()
        },
        dependencies,
        repositories,
    )
    .unwrap();
    (backend, data_dir)
}

#[tokio::test]
async fn transcript_correction_polish_and_auto_classification_are_core_owned() {
    let preferences = UserPreferences {
        selection_voice_intent_mode: SelectionVoiceIntentMode::Auto,
        ..UserPreferences::default()
    };
    let polisher = Arc::new(ScriptedPolisher::successful([
        "polished question?",
        "<intent>question</intent>",
    ]));
    let (backend, data_dir) = backend_with_model(preferences, Arc::clone(&polisher));
    backend
        .add_correction_rule("牵引".to_string(), "迁移".to_string())
        .unwrap();
    let voice = &backend.services().selection_voice;
    let session_id = voice
        .begin(SelectionCapture {
            text: "source".to_string(),
            source_app: None,
        })
        .await
        .unwrap();
    voice.mark_processing(session_id).await.unwrap();

    let disposition = voice
        .process_transcript(session_id, "把牵引改成什么？".to_string())
        .await
        .unwrap();

    assert_eq!(disposition.intent(), Some(SelectionVoiceIntent::Question));
    let snapshot = voice.snapshot().await.unwrap();
    assert_eq!(
        snapshot.instruction_raw.as_deref(),
        Some("把迁移改成什么？")
    );
    assert_eq!(
        snapshot.instruction_polished.as_deref(),
        Some("polished question?")
    );
    let calls = polisher.calls();
    assert_eq!(calls.len(), 2);
    assert_eq!(calls[0].input, "把迁移改成什么？");
    assert!(calls[0].system_prompt.contains("指令润色"));
    assert_eq!(calls[1].input, "polished question?");
    assert!(calls[1].system_prompt.contains("意图分类"));

    let _ = std::fs::remove_dir_all(data_dir);
}

#[tokio::test]
async fn direct_edit_plan_generation_and_application_are_core_owned() {
    let preferences = UserPreferences {
        selection_voice_intent_mode: SelectionVoiceIntentMode::Manual,
        selection_voice_manual_intent: SelectionVoiceManualIntent::Edit,
        selection_polish_output_mode: SelectionPolishOutputMode::DirectReplace,
        ..UserPreferences::default()
    };
    let polisher = Arc::new(ScriptedPolisher::successful([
        "replace beta with gamma",
        "<edit_plan><summary>rename</summary><literal_replace><find>beta</find><replace>gamma</replace></literal_replace></edit_plan>",
    ]));
    let (backend, data_dir) = backend_with_model(preferences, Arc::clone(&polisher));
    let voice = &backend.services().selection_voice;
    let session_id = voice
        .begin(SelectionCapture {
            text: "alpha beta".to_string(),
            source_app: None,
        })
        .await
        .unwrap();
    voice.mark_processing(session_id).await.unwrap();
    let disposition = voice
        .process_transcript(session_id, "replace beta".to_string())
        .await
        .unwrap();
    assert_eq!(disposition.intent(), Some(SelectionVoiceIntent::Edit));

    let route = voice.route_disposition(disposition).await.unwrap();
    let SelectionVoiceRoute::ReadyToApply { preview } = route else {
        panic!("direct-replace mode must return a ready preview");
    };
    assert_eq!(preview.text, "alpha gamma");
    assert_eq!(preview.summary.as_deref(), Some("rename"));
    let calls = polisher.calls();
    assert_eq!(calls.len(), 2);
    assert!(calls[1].system_prompt.contains("语音编辑"));
    assert!(calls[1].input.contains("<draft>\nalpha beta\n</draft>"));

    let _ = std::fs::remove_dir_all(data_dir);
}

#[tokio::test]
async fn hold_toggle_auto_and_busy_hotkey_decisions_are_core_owned() {
    let (backend, data_dir) = backend();
    let voice = &backend.services().selection_voice;
    let mut preferences = backend.get_preferences();
    preferences.selection_voice_enabled = true;

    preferences.hotkey.mode = openless_core::HotkeyMode::Hold;
    backend
        .repositories()
        .preferences
        .set(preferences.clone())
        .unwrap();
    let pressed = std::time::Instant::now();
    assert_eq!(
        voice
            .dispatch_hotkey_edge(SelectionVoiceHotkeyEdge::Pressed { at: pressed })
            .unwrap(),
        SelectionVoiceHotkeyAction::Start
    );
    let session_id = voice
        .begin(SelectionCapture {
            text: "selection".to_string(),
            source_app: None,
        })
        .await
        .unwrap();
    assert_eq!(
        voice
            .dispatch_hotkey_edge(SelectionVoiceHotkeyEdge::Released {
                at: pressed + std::time::Duration::from_millis(20),
            })
            .unwrap(),
        SelectionVoiceHotkeyAction::Finish
    );
    voice.cancel(Some(session_id)).await.unwrap();

    preferences.hotkey.mode = openless_core::HotkeyMode::Auto;
    backend
        .repositories()
        .preferences
        .set(preferences.clone())
        .unwrap();
    let pressed = std::time::Instant::now();
    assert_eq!(
        voice
            .dispatch_hotkey_edge(SelectionVoiceHotkeyEdge::Pressed { at: pressed })
            .unwrap(),
        SelectionVoiceHotkeyAction::Start
    );
    let session_id = voice
        .begin(SelectionCapture {
            text: "selection".to_string(),
            source_app: None,
        })
        .await
        .unwrap();
    assert_eq!(
        voice
            .dispatch_hotkey_edge(SelectionVoiceHotkeyEdge::Released {
                at: pressed + std::time::Duration::from_millis(349),
            })
            .unwrap(),
        SelectionVoiceHotkeyAction::Noop
    );
    assert_eq!(
        voice
            .dispatch_hotkey_edge(SelectionVoiceHotkeyEdge::Pressed {
                at: pressed + std::time::Duration::from_millis(500),
            })
            .unwrap(),
        SelectionVoiceHotkeyAction::Finish
    );
    voice.mark_processing(session_id).await.unwrap();
    assert_eq!(
        voice
            .dispatch_hotkey_edge(SelectionVoiceHotkeyEdge::Pressed {
                at: pressed + std::time::Duration::from_secs(1),
            })
            .unwrap(),
        SelectionVoiceHotkeyAction::Noop
    );
    voice.cancel(Some(session_id)).await.unwrap();

    preferences.hotkey.mode = openless_core::HotkeyMode::Toggle;
    backend.repositories().preferences.set(preferences).unwrap();
    assert_eq!(
        voice
            .dispatch_hotkey_edge(SelectionVoiceHotkeyEdge::Pressed {
                at: std::time::Instant::now(),
            })
            .unwrap(),
        SelectionVoiceHotkeyAction::Start
    );

    let _ = std::fs::remove_dir_all(data_dir);
}

#[tokio::test]
async fn recording_fault_fails_only_the_current_selection_voice_session_and_releases_busy() {
    let (backend, data_dir) = backend();
    let voice = &backend.services().selection_voice;
    let session_id = voice
        .begin(SelectionCapture {
            text: "selection".to_string(),
            source_app: None,
        })
        .await
        .unwrap();

    voice
        .recording_fault(
            session_id,
            BackendError::new(BackendErrorCode::Platform, "microphone disconnected"),
        )
        .await
        .unwrap();
    assert_eq!(
        voice.snapshot().await.unwrap().phase,
        SelectionVoicePhase::Failed
    );
    assert_eq!(
        voice
            .recording_fault(
                session_id,
                BackendError::new(BackendErrorCode::Platform, "late fault"),
            )
            .await
            .unwrap_err()
            .code,
        BackendErrorCode::InvalidState
    );
    voice
        .begin(SelectionCapture {
            text: "next selection".to_string(),
            source_app: None,
        })
        .await
        .unwrap();

    let _ = std::fs::remove_dir_all(data_dir);
}

#[tokio::test]
async fn voice_edit_preserves_full_drafts_for_preview_translation_and_context() {
    let cap = openless_core::prompts::MAX_XML_ENVELOPE_CHARS;
    for length in [cap - 1, cap, cap + 1] {
        for translation in [false, true] {
            for with_context in [false, true] {
                let instruction = if translation {
                    "翻译成英文"
                } else {
                    "润色全文"
                };
                let response = if translation {
                    "translated text"
                } else {
                    "<edit_plan><full_rewrite><text>rewritten text</text></full_rewrite></edit_plan>"
                };
                let polisher = Arc::new(ScriptedPolisher::successful([response]));
                let (backend, data_dir) =
                    backend_with_model(UserPreferences::default(), Arc::clone(&polisher));
                let voice = &backend.services().selection_voice;
                let draft = "字".repeat(length);
                let result = if with_context {
                    voice
                        .voice_edit_plan(VoiceEditPlanRequest {
                            session_id: SessionId::new(),
                            field_context: "surrounding editor text".to_string(),
                            draft,
                            instruction_raw: instruction.to_string(),
                            instruction_polished: instruction.to_string(),
                        })
                        .await
                        .map(|result| result.preview)
                } else {
                    voice
                        .edit_preview(SelectionVoiceEditRequest {
                            owner_session_id: SessionId::new(),
                            capture: SelectionCapture {
                                text: draft,
                                source_app: Some("Fixture Editor".to_string()),
                            },
                            instruction: instruction.to_string(),
                        })
                        .await
                        .map(|result| result.preview.text)
                };
                {
                    assert_eq!(
                        result.unwrap(),
                        if translation {
                            "translated text"
                        } else {
                            "rewritten text"
                        }
                    );
                    let calls = polisher.calls();
                    assert_eq!(calls.len(), 1);
                    assert_eq!(calls[0].translation_active, translation);
                    assert!(!calls[0].input.contains("[truncated]"));
                    if with_context && !translation {
                        assert!(calls[0].input.contains("surrounding editor text"));
                    }
                }
                let _ = std::fs::remove_dir_all(data_dir);
            }
        }
    }
}

#[tokio::test]
async fn translation_edit_uses_the_core_translation_path_and_target() {
    let preferences = UserPreferences {
        selection_voice_intent_mode: SelectionVoiceIntentMode::Manual,
        selection_voice_manual_intent: SelectionVoiceManualIntent::Edit,
        ..UserPreferences::default()
    };
    let polisher = Arc::new(ScriptedPolisher::successful([
        "翻译成英文",
        "## Translation\nHello world",
    ]));
    let (backend, data_dir) = backend_with_model(preferences, Arc::clone(&polisher));
    let voice = &backend.services().selection_voice;
    let session_id = voice
        .begin(SelectionCapture {
            text: "你好世界".to_string(),
            source_app: None,
        })
        .await
        .unwrap();
    voice.mark_processing(session_id).await.unwrap();
    voice
        .process_transcript(session_id, "翻译成英文".to_string())
        .await
        .unwrap();

    let action = voice.prepare_edit(session_id, None).await.unwrap();
    let SelectionVoiceEditAction::ReadyToApply { preview } = action else {
        panic!("translation in direct mode must return a ready preview");
    };
    assert_eq!(preview.text, "Hello world");
    assert_eq!(preview.summary.as_deref(), Some("翻译为English"));
    let calls = polisher.calls();
    assert!(calls[1].translation_active);
    assert_eq!(calls[1].translation_target, "English");
    assert_eq!(calls[1].input, "你好世界");

    let _ = std::fs::remove_dir_all(data_dir);
}

#[tokio::test]
async fn preview_mode_and_qa_preview_revision_are_core_owned() {
    let preferences = UserPreferences {
        selection_voice_intent_mode: SelectionVoiceIntentMode::Manual,
        selection_voice_manual_intent: SelectionVoiceManualIntent::Edit,
        selection_polish_output_mode: SelectionPolishOutputMode::PreviewConfirm,
        ..UserPreferences::default()
    };
    let polisher = Arc::new(ScriptedPolisher::successful([
        "rewrite this",
        "<edit_plan><full_rewrite><text>first preview</text></full_rewrite></edit_plan>",
        "<edit_plan><summary>second pass</summary><full_rewrite><text>second preview</text></full_rewrite></edit_plan>",
    ]));
    let (backend, data_dir) = backend_with_model(preferences, Arc::clone(&polisher));
    let voice = &backend.services().selection_voice;
    let capture = SelectionCapture {
        text: "source".to_string(),
        source_app: None,
    };
    let session_id = voice.begin(capture.clone()).await.unwrap();
    voice.mark_processing(session_id).await.unwrap();
    voice
        .process_transcript(session_id, "rewrite".to_string())
        .await
        .unwrap();

    let action = voice.prepare_edit(session_id, None).await.unwrap();
    assert!(matches!(
        action,
        SelectionVoiceEditAction::OpenConversation { .. }
    ));
    assert_eq!(polisher.calls().len(), 1);
    let owner_session_id = SessionId::new();
    let first = voice
        .edit_preview(SelectionVoiceEditRequest {
            owner_session_id,
            capture: capture.clone(),
            instruction: "first".to_string(),
        })
        .await
        .unwrap();
    assert!(!first.replaced_existing);
    assert_eq!(first.preview.text, "first preview");
    let second = voice
        .edit_preview(SelectionVoiceEditRequest {
            owner_session_id,
            capture,
            instruction: "second".to_string(),
        })
        .await
        .unwrap();
    assert!(second.replaced_existing);
    assert_eq!(second.preview.text, "second preview");
    assert!(second.preview.can_revert);
    assert_eq!(second.preview.summary.as_deref(), Some("second pass"));

    let _ = std::fs::remove_dir_all(data_dir);
}

#[tokio::test]
async fn intent_prompt_is_core_owned_and_invalid_confirmation_is_non_destructive() {
    let (backend, data_dir) = backend();
    let voice = &backend.services().selection_voice;
    let session_id = voice
        .begin(SelectionCapture {
            text: "source".to_string(),
            source_app: Some("Fixture Editor".to_string()),
        })
        .await
        .unwrap();
    voice.mark_processing(session_id).await.unwrap();

    let disposition = voice
        .resolve_instruction(SelectionVoiceInstructionRequest {
            session_id,
            raw: "raw instruction".to_string(),
            polished: "polished instruction".to_string(),
            intent_mode: SelectionVoiceIntentMode::Prompt,
            manual_intent: SelectionVoiceManualIntent::Question,
            question_keywords: Vec::new(),
            auto_classification: None,
        })
        .await
        .unwrap();
    assert!(disposition.is_awaiting_intent());

    let error = voice
        .confirm_intent(session_id, "unknown".to_string())
        .await
        .expect_err("invalid intent must be rejected");
    assert_eq!(error.code, BackendErrorCode::InvalidArgument);
    assert_eq!(
        voice.snapshot().await.unwrap().phase,
        SelectionVoicePhase::AwaitingIntent
    );

    let disposition = voice
        .confirm_intent(session_id, "edit".to_string())
        .await
        .unwrap();
    assert_eq!(disposition.intent(), Some(SelectionVoiceIntent::Edit));
    assert_eq!(
        voice.snapshot().await.unwrap().phase,
        SelectionVoicePhase::Processing
    );

    let _ = std::fs::remove_dir_all(data_dir);
}

#[tokio::test]
async fn preview_apply_consumes_state_only_after_the_host_confirms_success() {
    let (backend, data_dir) = backend();
    backend
        .add_correction_rule("{num}粒".to_string(), "{num}例".to_string())
        .unwrap();
    let voice = &backend.services().selection_voice;
    let session_id = voice.begin_at_focus().await.unwrap();
    assert_eq!(
        voice.begin_at_focus().await.unwrap_err().code,
        BackendErrorCode::Busy
    );
    voice.mark_processing(session_id).await.unwrap();
    voice
        .set_preview(SelectionVoicePreviewUpdate {
            session_id,
            owner_session_id: Some(session_id),
            text: "preview".to_string(),
            summary: Some("summary".to_string()),
        })
        .await
        .unwrap();

    let ticket = voice
        .begin_preview_apply(Some(session_id), "edited 1粒".to_string())
        .unwrap();
    assert_eq!(ticket.replacement_text, "edited 1例");
    voice
        .finish_preview_apply(ticket.ticket_id, SelectionVoiceApplyOutcome::Failed)
        .await
        .unwrap();
    let retained = voice.preview(Some(session_id)).await.unwrap().unwrap();
    assert_eq!(retained.text, "preview");
    assert!(!retained.can_revert);
    assert_eq!(backend.list_history().unwrap().len(), 1);

    let ticket = voice
        .begin_preview_apply(Some(session_id), "edited 1粒".to_string())
        .unwrap();
    assert_eq!(ticket.session_id, session_id);
    assert_eq!(
        voice.apply_at_focus(ticket.ticket_id).await.unwrap(),
        SelectionVoiceApplyOutcome::Inserted,
    );
    assert_eq!(
        voice
            .apply_at_focus(ticket.ticket_id)
            .await
            .unwrap_err()
            .code,
        BackendErrorCode::Cancelled,
    );
    assert!(voice.preview(Some(session_id)).await.unwrap().is_none());
    assert_eq!(
        voice.snapshot().await.unwrap().phase,
        SelectionVoicePhase::Completed
    );
    let history = backend.list_history().unwrap();
    assert_eq!(history.len(), 1);
    assert_eq!(history[0].final_text, "edited 1例");
    assert_eq!(
        history[0].source,
        openless_core::HistorySource::SelectionVoiceEdit
    );

    let _ = std::fs::remove_dir_all(data_dir);
}

#[tokio::test]
async fn paste_sent_completes_direct_and_qa_previews_once_without_claiming_insertion() {
    let paste_sent: SelectionVoiceApplyOutcome = serde_json::from_str("\"paste_sent\"")
        .expect("Windows paste dispatch must be represented in the shared result contract");
    for qa_preview in [false, true] {
        let (backend, data_dir) = backend();
        let voice = &backend.services().selection_voice;
        let session_id = voice
            .begin(SelectionCapture {
                text: "source".into(),
                source_app: None,
            })
            .await
            .unwrap();
        let owner = qa_preview.then(SessionId::new);
        voice.mark_processing(session_id).await.unwrap();
        voice
            .set_preview(SelectionVoicePreviewUpdate {
                session_id,
                owner_session_id: owner,
                text: "preview".into(),
                summary: None,
            })
            .await
            .unwrap();

        let failed = voice
            .begin_preview_apply(owner, "replacement".into())
            .unwrap();
        voice
            .finish_preview_apply(failed.ticket_id, SelectionVoiceApplyOutcome::Failed)
            .await
            .unwrap();
        assert!(voice.preview(owner).await.unwrap().is_some());
        assert_eq!(backend.list_history().unwrap().len(), 1);

        let ticket = voice
            .begin_preview_apply(owner, "replacement".into())
            .unwrap();
        assert!(voice
            .begin_preview_apply(owner, "duplicate".into())
            .is_err());
        voice
            .finish_preview_apply(ticket.ticket_id, paste_sent)
            .await
            .unwrap();
        let snapshot = voice.snapshot().await.unwrap();
        assert_eq!(snapshot.phase, SelectionVoicePhase::Completed);
        assert_eq!(
            serde_json::to_value(snapshot).unwrap()["applyOutcome"],
            "paste_sent"
        );
        assert!(voice.preview(owner).await.unwrap().is_none());
        assert!(voice
            .finish_preview_apply(ticket.ticket_id, paste_sent)
            .await
            .is_err());
        assert!(voice
            .begin_preview_apply(owner, "duplicate".into())
            .is_err());
        let history = backend.list_history().unwrap();
        assert_eq!(history.len(), 1);
        assert_eq!(history[0].final_text, "replacement");
        assert_eq!(
            history[0].insert_status,
            openless_core::HistoryInsertStatus::PasteSent
        );
        assert_eq!(
            history[0].source,
            openless_core::HistorySource::SelectionVoiceEdit
        );
        drop(backend);
        std::fs::remove_dir_all(data_dir).unwrap();
    }
}

#[tokio::test]
async fn stale_preview_requests_preserve_the_current_owner_and_revert_is_single_step() {
    let (backend, data_dir) = backend();
    let voice = &backend.services().selection_voice;
    let session_id = voice
        .begin(SelectionCapture {
            text: "source".to_string(),
            source_app: None,
        })
        .await
        .unwrap();
    voice.mark_processing(session_id).await.unwrap();
    voice
        .set_preview(SelectionVoicePreviewUpdate {
            session_id,
            owner_session_id: Some(session_id),
            text: "first".to_string(),
            summary: None,
        })
        .await
        .unwrap();
    voice
        .replace_preview(Some(session_id), "second".to_string(), None)
        .await
        .unwrap();

    let stale = openless_core::SessionId::new();
    let error = voice
        .revert_preview(Some(stale))
        .expect_err("stale owner must not mutate the current preview");
    assert_eq!(error.code, BackendErrorCode::Cancelled);
    assert_eq!(
        voice.preview(Some(session_id)).await.unwrap().unwrap().text,
        "second"
    );

    let preview = voice.revert_preview(Some(session_id)).unwrap();
    assert_eq!(preview.text, "first");
    assert!(!preview.can_revert);
    assert_eq!(
        voice
            .revert_preview(Some(session_id))
            .expect_err("only the immediately previous preview can be restored")
            .code,
        BackendErrorCode::InvalidState
    );

    let _ = std::fs::remove_dir_all(data_dir);
}

#[tokio::test]
async fn shutdown_cancels_an_active_selection_voice_session() {
    let (backend, data_dir) = backend();
    backend.start().await.unwrap();
    let voice = &backend.services().selection_voice;
    let session_id = voice
        .begin(SelectionCapture {
            text: "source".to_string(),
            source_app: None,
        })
        .await
        .unwrap();

    backend.shutdown().await.unwrap();

    let snapshot = voice.snapshot().await.unwrap();
    assert_eq!(snapshot.session_id, Some(session_id));
    assert_eq!(snapshot.phase, SelectionVoicePhase::Cancelled);
    let _ = std::fs::remove_dir_all(data_dir);
}

#[tokio::test]
async fn selection_voice_publishes_typed_lifecycle_events() {
    let (backend, data_dir) = backend();
    let mut events = backend.subscribe();
    let voice = &backend.services().selection_voice;
    let session_id = voice
        .begin(SelectionCapture {
            text: "source".to_string(),
            source_app: None,
        })
        .await
        .unwrap();
    voice.mark_processing(session_id).await.unwrap();
    voice
        .resolve_instruction(SelectionVoiceInstructionRequest {
            session_id,
            raw: "edit".to_string(),
            polished: "edit".to_string(),
            intent_mode: SelectionVoiceIntentMode::Prompt,
            manual_intent: SelectionVoiceManualIntent::Edit,
            question_keywords: Vec::new(),
            auto_classification: None,
        })
        .await
        .unwrap();
    voice
        .confirm_intent(session_id, "edit".to_string())
        .await
        .unwrap();

    let mut phases = Vec::new();
    while let Ok(event) = events.try_recv() {
        if let BackendEventKind::SelectionVoiceStateChanged(snapshot) = event.kind {
            phases.push(snapshot.phase);
        }
    }
    assert_eq!(
        phases,
        vec![
            SelectionVoicePhase::Recording,
            SelectionVoicePhase::Processing,
            SelectionVoicePhase::AwaitingIntent,
            SelectionVoicePhase::Processing,
        ]
    );
    let _ = std::fs::remove_dir_all(data_dir);
}

#[tokio::test]
async fn auto_intent_uses_the_host_provider_result_but_falls_back_inside_core() {
    let (backend, data_dir) = backend();
    let voice = &backend.services().selection_voice;
    let session_id = voice
        .begin(SelectionCapture {
            text: "source".to_string(),
            source_app: None,
        })
        .await
        .unwrap();
    voice.mark_processing(session_id).await.unwrap();

    let disposition = voice
        .resolve_instruction(SelectionVoiceInstructionRequest {
            session_id,
            raw: "summarize".to_string(),
            polished: "summarize".to_string(),
            intent_mode: SelectionVoiceIntentMode::Auto,
            manual_intent: SelectionVoiceManualIntent::Question,
            question_keywords: Vec::new(),
            auto_classification: Some(r#"{"intent":"question"}"#.to_string()),
        })
        .await
        .unwrap();
    assert_eq!(disposition.intent(), Some(SelectionVoiceIntent::Question));
    voice.complete(session_id).await.unwrap();

    let fallback_session = voice
        .begin(SelectionCapture {
            text: "source".to_string(),
            source_app: None,
        })
        .await
        .unwrap();
    voice.mark_processing(fallback_session).await.unwrap();
    let disposition = voice
        .resolve_instruction(SelectionVoiceInstructionRequest {
            session_id: fallback_session,
            raw: "summarize".to_string(),
            polished: "summarize".to_string(),
            intent_mode: SelectionVoiceIntentMode::Auto,
            manual_intent: SelectionVoiceManualIntent::Question,
            question_keywords: Vec::new(),
            auto_classification: Some("not a classification".to_string()),
        })
        .await
        .unwrap();
    assert_eq!(disposition.intent(), Some(SelectionVoiceIntent::Edit));

    let _ = std::fs::remove_dir_all(data_dir);
}

#[tokio::test]
async fn completing_a_question_is_terminal_and_stale_completion_is_rejected() {
    let (backend, data_dir) = backend();
    let voice = &backend.services().selection_voice;
    let session_id = voice
        .begin(SelectionCapture {
            text: "source".to_string(),
            source_app: None,
        })
        .await
        .unwrap();
    voice.mark_processing(session_id).await.unwrap();
    voice.complete(session_id).await.unwrap();
    assert_eq!(
        voice.snapshot().await.unwrap().phase,
        SelectionVoicePhase::Completed
    );
    assert_eq!(
        voice
            .complete(openless_core::SessionId::new())
            .await
            .expect_err("stale completion must not finish the current session")
            .code,
        BackendErrorCode::Cancelled
    );

    let _ = std::fs::remove_dir_all(data_dir);
}

#[test]
fn selection_voice_snapshot_apply_outcome_wire_fixture_is_stable() {
    let session_id = openless_core::SessionId::from_uuid(uuid::Uuid::nil());
    let snapshot = SelectionVoiceSnapshot {
        phase: SelectionVoicePhase::Completed,
        session_id: Some(session_id),
        source_text: Some("source".to_string()),
        instruction_raw: None,
        instruction_polished: None,
        intent_prompt: None,
        preview: None,
        apply_outcome: Some(SelectionVoiceApplyOutcome::CopiedFallback),
    };

    assert_eq!(
        serde_json::to_value(snapshot).unwrap(),
        serde_json::json!({
            "phase": "completed",
            "sessionId": "00000000-0000-0000-0000-000000000000",
            "sourceText": "source",
            "applyOutcome": "copied_fallback"
        })
    );
}

#[test]
fn selection_voice_instruction_auto_classification_wire_fixture_is_stable() {
    let request = SelectionVoiceInstructionRequest {
        session_id: openless_core::SessionId::from_uuid(uuid::Uuid::nil()),
        raw: "raw".to_string(),
        polished: "polished".to_string(),
        intent_mode: SelectionVoiceIntentMode::Auto,
        manual_intent: SelectionVoiceManualIntent::Question,
        question_keywords: vec!["why".to_string()],
        auto_classification: Some(r#"{"intent":"edit"}"#.to_string()),
    };

    assert_eq!(
        serde_json::to_value(request).unwrap(),
        serde_json::json!({
            "sessionId": "00000000-0000-0000-0000-000000000000",
            "raw": "raw",
            "polished": "polished",
            "intentMode": "auto",
            "manualIntent": "question",
            "questionKeywords": ["why"],
            "autoClassification": "{\"intent\":\"edit\"}"
        })
    );
}

#[tokio::test]
async fn begin_session_allows_empty_selection_text() {
    let (backend, data_dir) = backend();
    let voice = &backend.services().selection_voice;
    let session_id = voice
        .begin(SelectionCapture {
            text: String::new(),
            source_app: Some("Notepad".to_string()),
        })
        .await
        .expect("empty selection must be allowed for compose/qa");
    let snapshot = voice.snapshot().await.unwrap();
    assert_eq!(snapshot.session_id, Some(session_id));
    assert_eq!(snapshot.source_text.as_deref(), Some(""));
    voice.cancel(Some(session_id)).await.unwrap();
    let _ = std::fs::remove_dir_all(data_dir);
}

#[tokio::test]
async fn empty_selection_help_me_write_routes_to_compose() {
    let (backend, data_dir) = backend();
    let voice = &backend.services().selection_voice;
    let session_id = voice
        .begin(SelectionCapture {
            text: String::new(),
            source_app: None,
        })
        .await
        .unwrap();
    voice.mark_processing(session_id).await.unwrap();
    let disposition = voice
        .resolve_instruction(SelectionVoiceInstructionRequest {
            session_id,
            raw: "帮我写一封短邮件".to_string(),
            polished: "帮我写一封短邮件".to_string(),
            intent_mode: SelectionVoiceIntentMode::Heuristic,
            manual_intent: SelectionVoiceManualIntent::Question,
            question_keywords: Vec::new(),
            auto_classification: None,
        })
        .await
        .unwrap();
    assert_eq!(disposition.intent(), Some(SelectionVoiceIntent::Compose));
    voice.cancel(Some(session_id)).await.unwrap();
    let _ = std::fs::remove_dir_all(data_dir);
}

#[tokio::test]
async fn empty_selection_question_stays_question() {
    let (backend, data_dir) = backend();
    let voice = &backend.services().selection_voice;
    let session_id = voice
        .begin(SelectionCapture {
            text: String::new(),
            source_app: None,
        })
        .await
        .unwrap();
    voice.mark_processing(session_id).await.unwrap();
    let disposition = voice
        .resolve_instruction(SelectionVoiceInstructionRequest {
            session_id,
            raw: "今天是什么日子？".to_string(),
            polished: "今天是什么日子？".to_string(),
            intent_mode: SelectionVoiceIntentMode::Heuristic,
            manual_intent: SelectionVoiceManualIntent::Edit,
            question_keywords: Vec::new(),
            auto_classification: None,
        })
        .await
        .unwrap();
    assert_eq!(disposition.intent(), Some(SelectionVoiceIntent::Question));
    voice.cancel(Some(session_id)).await.unwrap();
    let _ = std::fs::remove_dir_all(data_dir);
}

#[tokio::test]
async fn confirm_intent_accepts_compose() {
    let preferences = UserPreferences {
        selection_voice_intent_mode: SelectionVoiceIntentMode::Prompt,
        selection_polish_output_mode: SelectionPolishOutputMode::DirectReplace,
        ..UserPreferences::default()
    };
    let polisher = Arc::new(ScriptedPolisher::successful([
        "Write a short note.",
        "Hello — this is the drafted note.",
    ]));
    let (backend, data_dir) = backend_with_model(preferences, Arc::clone(&polisher));
    let voice = &backend.services().selection_voice;
    let session_id = voice
        .begin(SelectionCapture {
            text: String::new(),
            source_app: None,
        })
        .await
        .unwrap();
    voice.mark_processing(session_id).await.unwrap();
    let awaiting = voice
        .process_transcript(session_id, "写一条短消息".to_string())
        .await
        .unwrap();
    assert!(awaiting.is_awaiting_intent());

    let disposition = voice
        .confirm_intent(session_id, "compose".to_string())
        .await
        .unwrap();
    assert_eq!(disposition.intent(), Some(SelectionVoiceIntent::Compose));

    let route = voice.route_disposition(disposition).await.unwrap();
    let SelectionVoiceRoute::ReadyToApply { preview } = route else {
        panic!("compose must return ReadyToApply with generated draft");
    };
    assert_eq!(preview.source_text, "");
    assert_eq!(preview.text, "Hello — this is the drafted note.");
    let calls = polisher.calls();
    assert!(
        calls
            .iter()
            .any(|call| call.system_prompt.contains("帮我写")
                || call.system_prompt.contains("Help me write")),
        "compose must use the compose system prompt, got: {:?}",
        calls.iter().map(|c| &c.system_prompt).collect::<Vec<_>>()
    );

    let _ = std::fs::remove_dir_all(data_dir);
}

#[tokio::test]
async fn empty_selection_edit_intent_coerces_to_compose() {
    let preferences = UserPreferences {
        selection_voice_intent_mode: SelectionVoiceIntentMode::Manual,
        selection_voice_manual_intent: SelectionVoiceManualIntent::Edit,
        selection_polish_output_mode: SelectionPolishOutputMode::DirectReplace,
        ..UserPreferences::default()
    };
    let polisher = Arc::new(ScriptedPolisher::successful([
        "Drafted from coerced edit intent.",
    ]));
    let (backend, data_dir) = backend_with_model(preferences, Arc::clone(&polisher));
    let voice = &backend.services().selection_voice;
    let session_id = voice
        .begin(SelectionCapture {
            text: String::new(),
            source_app: None,
        })
        .await
        .unwrap();
    voice.mark_processing(session_id).await.unwrap();

    let disposition = voice
        .resolve_instruction(SelectionVoiceInstructionRequest {
            session_id,
            raw: "改正式一点".to_string(),
            polished: "改正式一点".to_string(),
            intent_mode: SelectionVoiceIntentMode::Manual,
            manual_intent: SelectionVoiceManualIntent::Edit,
            question_keywords: Vec::new(),
            auto_classification: None,
        })
        .await
        .unwrap();
    assert_eq!(
        disposition.intent(),
        Some(SelectionVoiceIntent::Compose),
        "empty selection + Edit must coerce to Compose"
    );

    let route = voice.route_disposition(disposition).await.unwrap();
    let SelectionVoiceRoute::ReadyToApply { preview } = route else {
        panic!("coerced compose must ReadyToApply, got {route:?}");
    };
    assert_eq!(preview.text, "Drafted from coerced edit intent.");

    let preferences = UserPreferences {
        selection_voice_intent_mode: SelectionVoiceIntentMode::Prompt,
        selection_polish_output_mode: SelectionPolishOutputMode::DirectReplace,
        ..UserPreferences::default()
    };
    let polisher = Arc::new(ScriptedPolisher::successful([
        "写一条消息",
        "Picker-coerced draft.",
    ]));
    let (backend, data_dir2) = backend_with_model(preferences, Arc::clone(&polisher));
    let voice = &backend.services().selection_voice;
    let session_id = voice
        .begin(SelectionCapture {
            text: String::new(),
            source_app: None,
        })
        .await
        .unwrap();
    voice.mark_processing(session_id).await.unwrap();
    let awaiting = voice
        .process_transcript(session_id, "写一条消息".to_string())
        .await
        .unwrap();
    assert!(awaiting.is_awaiting_intent());
    let disposition = voice
        .confirm_intent(session_id, "edit".to_string())
        .await
        .unwrap();
    assert_eq!(disposition.intent(), Some(SelectionVoiceIntent::Compose));
    let route = voice.route_disposition(disposition).await.unwrap();
    assert!(matches!(route, SelectionVoiceRoute::ReadyToApply { .. }));

    let _ = std::fs::remove_dir_all(data_dir);
    let _ = std::fs::remove_dir_all(data_dir2);
}

#[tokio::test]
async fn non_empty_selection_keeps_edit_and_question_routes() {
    let (backend, data_dir) = backend();
    let voice = &backend.services().selection_voice;

    let edit_session = voice
        .begin(SelectionCapture {
            text: "hello world".to_string(),
            source_app: None,
        })
        .await
        .unwrap();
    voice.mark_processing(edit_session).await.unwrap();
    let edit = voice
        .resolve_instruction(SelectionVoiceInstructionRequest {
            session_id: edit_session,
            raw: "翻译成英文".to_string(),
            polished: "翻译成英文".to_string(),
            intent_mode: SelectionVoiceIntentMode::Heuristic,
            manual_intent: SelectionVoiceManualIntent::Question,
            question_keywords: Vec::new(),
            auto_classification: None,
        })
        .await
        .unwrap();
    assert_eq!(edit.intent(), Some(SelectionVoiceIntent::Edit));
    voice.cancel(Some(edit_session)).await.unwrap();

    let question_session = voice
        .begin(SelectionCapture {
            text: "hello world".to_string(),
            source_app: None,
        })
        .await
        .unwrap();
    voice.mark_processing(question_session).await.unwrap();
    let question = voice
        .resolve_instruction(SelectionVoiceInstructionRequest {
            session_id: question_session,
            raw: "什么意思".to_string(),
            polished: "什么意思".to_string(),
            intent_mode: SelectionVoiceIntentMode::Heuristic,
            manual_intent: SelectionVoiceManualIntent::Edit,
            question_keywords: Vec::new(),
            auto_classification: None,
        })
        .await
        .unwrap();
    assert_eq!(question.intent(), Some(SelectionVoiceIntent::Question));
    voice.cancel(Some(question_session)).await.unwrap();

    let _ = std::fs::remove_dir_all(data_dir);
}

#[tokio::test]
async fn strong_compose_cue_wins_even_when_phrased_as_question() {
    let (backend, data_dir) = backend();
    let voice = &backend.services().selection_voice;
    let session_id = voice
        .begin(SelectionCapture {
            text: String::new(),
            source_app: None,
        })
        .await
        .unwrap();
    voice.mark_processing(session_id).await.unwrap();
    let disposition = voice
        .resolve_instruction(SelectionVoiceInstructionRequest {
            session_id,
            raw: "能帮我写一封邮件吗？".to_string(),
            polished: "能帮我写一封邮件吗？".to_string(),
            intent_mode: SelectionVoiceIntentMode::Heuristic,
            manual_intent: SelectionVoiceManualIntent::Question,
            question_keywords: Vec::new(),
            auto_classification: None,
        })
        .await
        .unwrap();
    assert_eq!(disposition.intent(), Some(SelectionVoiceIntent::Compose));
    voice.cancel(Some(session_id)).await.unwrap();
    let _ = std::fs::remove_dir_all(data_dir);
}

#[tokio::test]
async fn preview_revert_supports_multi_step_history_and_fork_truncation() {
    let (backend, data_dir) = backend();
    let voice = &backend.services().selection_voice;
    let session_id = voice
        .begin(SelectionCapture {
            text: "source".to_string(),
            source_app: None,
        })
        .await
        .unwrap();
    voice.mark_processing(session_id).await.unwrap();
    let owner = Some(session_id);
    voice
        .set_preview(SelectionVoicePreviewUpdate {
            session_id,
            owner_session_id: owner,
            text: "V1".to_string(),
            summary: Some("s1".to_string()),
        })
        .await
        .unwrap();
    voice
        .replace_preview(owner, "V2".to_string(), Some("s2".to_string()))
        .await
        .unwrap();
    voice
        .replace_preview(owner, "V3".to_string(), Some("s3".to_string()))
        .await
        .unwrap();

    // Multi-step revert walks V3 -> V2 -> V1.
    let v2 = voice.revert_preview(owner).unwrap();
    assert_eq!(v2.text, "V2");
    assert!(v2.can_revert);
    assert!(v2.summary.is_none());

    // Fork from V2 drops V3 and allows reverting back through V2 to V1.
    voice
        .replace_preview(owner, "V4".to_string(), Some("s4".to_string()))
        .await
        .unwrap();
    let back_to_v2 = voice.revert_preview(owner).unwrap();
    assert_eq!(back_to_v2.text, "V2");
    assert!(back_to_v2.can_revert);

    let back_to_v1 = voice.revert_preview(owner).unwrap();
    assert_eq!(back_to_v1.text, "V1");
    assert!(!back_to_v1.can_revert);

    assert_eq!(
        voice.revert_preview(owner).unwrap_err().code,
        BackendErrorCode::InvalidState
    );

    let _ = std::fs::remove_dir_all(data_dir);
}

#[tokio::test]
async fn cancel_preview_edit_blocks_late_model_output_enforces_busy_and_allows_retry() {
    struct BlockingEditPolisher {
        active: Arc<Mutex<std::collections::HashSet<SessionId>>>,
        seen: Mutex<Vec<SessionId>>,
        cancelled: Mutex<Vec<SessionId>>,
        outcomes: Mutex<VecDeque<(bool, Result<PolishOutput, BackendError>)>>,
        entered: Arc<tokio::sync::Notify>,
        release: Arc<tokio::sync::Notify>,
    }

    struct ActiveGuard {
        active: Arc<Mutex<std::collections::HashSet<SessionId>>>,
        id: SessionId,
    }

    impl Drop for ActiveGuard {
        fn drop(&mut self) {
            self.active.lock().unwrap().remove(&self.id);
        }
    }

    impl TextPolisher for BlockingEditPolisher {
        fn polish(
            &self,
            session_id: SessionId,
            _context: Arc<DictationContext>,
            _raw_text: String,
            _partials: Arc<dyn TextStreamSink>,
        ) -> BoxFuture<'static, Result<PolishOutput, BackendError>> {
            if !self.active.lock().unwrap().insert(session_id) {
                return Box::pin(async {
                    Err(BackendError::new(
                        BackendErrorCode::Busy,
                        "polish request already exists for this session",
                    ))
                });
            }
            self.seen.lock().unwrap().push(session_id);
            let (block, result) = self
                .outcomes
                .lock()
                .unwrap()
                .pop_front()
                .expect("missing scripted polisher outcome");
            let entered = Arc::clone(&self.entered);
            let release = Arc::clone(&self.release);
            let guard = ActiveGuard {
                active: Arc::clone(&self.active),
                id: session_id,
            };
            Box::pin(async move {
                let _guard = guard;
                if block {
                    entered.notify_one();
                    release.notified().await;
                }
                result
            })
        }

        fn cancel(&self, session_id: SessionId) -> BoxFuture<'static, Result<(), BackendError>> {
            self.cancelled.lock().unwrap().push(session_id);
            Box::pin(async { Ok(()) })
        }
    }

    openless_adapters_storage::filesystem::install();
    let data_dir = std::env::temp_dir().join(format!(
        "openless-selection-voice-cancel-edit-{}",
        uuid::Uuid::new_v4().simple()
    ));
    let polisher = Arc::new(BlockingEditPolisher {
        active: Arc::new(Mutex::new(std::collections::HashSet::new())),
        seen: Mutex::new(Vec::new()),
        cancelled: Mutex::new(Vec::new()),
        outcomes: Mutex::new(VecDeque::from([
            (true, Ok(PolishOutput::text("cancelled first answer"))),
            (
                false,
                Ok(PolishOutput::text(
                    "<edit_plan><full_rewrite><text>V1</text></full_rewrite></edit_plan>",
                )),
            ),
            (
                true,
                Ok(PolishOutput::text(
                    "<edit_plan><full_rewrite><text>LATE POLLUTION</text></full_rewrite></edit_plan>",
                )),
            ),
            (
                false,
                Ok(PolishOutput::text(
                    "<edit_plan><full_rewrite><text>V2 clean</text></full_rewrite></edit_plan>",
                )),
            ),
        ])),
        entered: Arc::new(tokio::sync::Notify::new()),
        release: Arc::new(tokio::sync::Notify::new()),
    });
    let mut deps = BackendDependencies::unsupported();
    deps.selection_runtime = Some(Arc::new(FixtureSelectionRuntime::successful(
        SelectionCapture {
            text: "source".into(),
            source_app: Some("Editor".into()),
        },
        InsertOutcome::Inserted,
    )));
    deps.selection_polisher = Some(polisher.clone());
    let backend = OpenLessBackend::new(
        BackendConfig {
            data_dir: data_dir.clone(),
            ..BackendConfig::default()
        },
        deps,
    )
    .unwrap();

    let voice = Arc::clone(&backend.services().selection_voice);
    let owner = SessionId::new();
    let initial = || SelectionVoiceEditRequest {
        owner_session_id: owner,
        capture: SelectionCapture {
            text: "source".into(),
            source_app: Some("Editor".into()),
        },
        instruction: "first".into(),
    };
    // The first request has no preview yet. Cancellation must be bound to
    // this conversation and interrupt the model even if it never replies.
    let pending = tokio::spawn(voice.edit_preview(initial()));
    tokio::time::timeout(
        std::time::Duration::from_secs(2),
        polisher.entered.notified(),
    )
    .await
    .unwrap();
    let initial_id = polisher.seen.lock().unwrap()[0];
    voice
        .cancel_preview_edit(Some(SessionId::new()))
        .await
        .unwrap();
    assert!(polisher.cancelled.lock().unwrap().is_empty());
    voice.cancel_preview_edit(Some(owner)).await.unwrap();
    assert_eq!(
        tokio::time::timeout(std::time::Duration::from_secs(2), pending)
            .await
            .expect("first edit must stop without a provider reply")
            .unwrap()
            .unwrap_err()
            .code,
        BackendErrorCode::Cancelled
    );
    assert_eq!(polisher.cancelled.lock().unwrap().as_slice(), &[initial_id]);
    assert!(polisher.active.lock().unwrap().is_empty());
    assert!(voice.preview(Some(owner)).await.unwrap().is_none());

    let first = voice.edit_preview(initial()).await.unwrap();
    assert_eq!(first.preview.text, "V1");
    assert!(!first.preview.can_revert);

    let inflight = tokio::spawn({
        let voice = Arc::clone(&voice);
        async move {
            voice
                .edit_preview(SelectionVoiceEditRequest {
                    owner_session_id: owner,
                    capture: SelectionCapture {
                        text: String::new(),
                        source_app: Some("Editor".into()),
                    },
                    instruction: "slow follow-up".into(),
                })
                .await
        }
    });
    tokio::time::timeout(
        std::time::Duration::from_secs(5),
        polisher.entered.notified(),
    )
    .await
    .unwrap();

    // Concurrent edit/replace/revert/apply while edit is in-flight must reject with Busy.
    assert_eq!(
        voice
            .edit_preview(SelectionVoiceEditRequest {
                owner_session_id: owner,
                capture: SelectionCapture {
                    text: String::new(),
                    source_app: Some("Editor".into()),
                },
                instruction: "duplicate".into(),
            })
            .await
            .unwrap_err()
            .code,
        BackendErrorCode::Busy
    );
    assert_eq!(
        voice
            .replace_preview(Some(owner), "manual".into(), None)
            .await
            .unwrap_err()
            .code,
        BackendErrorCode::Busy
    );
    assert_eq!(
        voice.revert_preview(Some(owner)).unwrap_err().code,
        BackendErrorCode::Busy
    );
    assert_eq!(
        voice
            .begin_preview_apply(Some(owner), "V1".into())
            .unwrap_err()
            .code,
        BackendErrorCode::Busy
    );

    let cancelled_req = *polisher.seen.lock().unwrap().last().unwrap();
    voice.cancel_preview_edit(Some(owner)).await.unwrap();
    assert_eq!(
        tokio::time::timeout(std::time::Duration::from_secs(5), inflight)
            .await
            .unwrap()
            .unwrap()
            .unwrap_err()
            .code,
        BackendErrorCode::Cancelled
    );
    polisher.release.notify_one();
    assert_eq!(
        polisher.cancelled.lock().unwrap().as_slice(),
        &[initial_id, cancelled_req]
    );

    // Preview survives intact without late pollution.
    let kept = voice.preview(Some(owner)).await.unwrap().unwrap();
    assert_eq!(kept.session_id, first.preview.session_id);
    assert_eq!(kept.text, "V1");
    assert!(!kept.can_revert);

    // Immediate retry succeeds without Busy and builds cleanly on V1.
    let retried = voice
        .edit_preview(SelectionVoiceEditRequest {
            owner_session_id: owner,
            capture: SelectionCapture {
                text: String::new(),
                source_app: Some("Editor".into()),
            },
            instruction: "retry".into(),
        })
        .await
        .unwrap();
    assert!(retried.replaced_existing);
    assert_eq!(retried.preview.text, "V2 clean");
    assert!(retried.preview.can_revert);
    let reverted = voice.revert_preview(Some(owner)).unwrap();
    assert_eq!(reverted.text, "V1");
    assert!(!reverted.can_revert);

    let _ = std::fs::remove_dir_all(data_dir);
}
