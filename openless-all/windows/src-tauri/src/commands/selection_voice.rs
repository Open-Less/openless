use super::*;
use crate::coordinator_state::SessionId;

#[derive(Debug, Clone, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct SelectionVoiceIntentPromptPayload {
    pub instruction: String,
    pub source_text: String,
}

#[derive(Debug, Clone, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct SelectionVoicePreviewPayload {
    pub text: String,
    pub source_text: String,
    pub summary: Option<String>,
}

pub(crate) async fn native_selection_intent(
    app: &tauri::AppHandle,
    command: &str,
    args: &serde_json::Value,
) -> Result<serde_json::Value, String> {
    use openless_desktop_tauri::native::panels::{self, Panel};
    use tauri::Manager;

    let core: CoreState<'_> = app.state();
    let service = &core.services().selection_voice;
    let snapshot = service.snapshot().await.map_err(selection_voice_error)?;
    if command == "get_selection_voice_intent_prompt" {
        return serde_json::to_value(snapshot.intent_prompt).map_err(|error| error.to_string());
    }
    let Some(prompt) = snapshot.intent_prompt else {
        panels::hide(app, Panel::SelectionIntent);
        return Ok(serde_json::Value::Null);
    };
    let id = prompt.session_id;
    if command != "selection_voice_disconnected" && args["sessionId"] != serde_json::json!(id) {
        return Err("selectionVoiceIntentPromptUnavailable".into());
    }
    match command {
        "confirm_selection_voice_intent_prompt" => {
            let intent = args["intent"].as_str().filter(|intent| matches!(*intent, "edit" | "compose"))
                .ok_or("selectionVoiceInvalidIntent")?;
            let disposition = service.confirm_intent(id, intent.to_owned()).await.map_err(selection_voice_error)?;
            let coord: CoordinatorState<'_> = app.state();
            coord.continue_confirmed_selection_voice_intent(id, disposition).await?;
        }
        "cancel_selection_voice_intent_prompt" | "selection_voice_disconnected" => {
            service.cancel(Some(id)).await.map_err(selection_voice_error)?;
        }
        _ => return Err("selectionVoiceInvalidIntent".into()),
    }
    if service.snapshot().await.map_err(selection_voice_error)?.intent_prompt.is_none() {
        panels::hide(app, Panel::SelectionIntent);
    }
    Ok(serde_json::Value::Null)
}

fn selection_voice_error(error: openless_core::BackendError) -> String {
    use openless_core::BackendErrorCode;

    match error.code {
        BackendErrorCode::Busy => "selectionVoiceBusy".to_string(),
        BackendErrorCode::Cancelled => "selectionVoicePreviewUnavailable".to_string(),
        BackendErrorCode::InvalidArgument if error.message.contains("intent") => error
            .message
            .rsplit_once(':')
            .map(|(_, intent)| format!("selectionVoiceInvalidIntent:{}", intent.trim()))
            .unwrap_or_else(|| "selectionVoiceInvalidIntent".to_string()),
        BackendErrorCode::InvalidState if error.message.contains("intent prompt") => {
            "selectionVoiceIntentPromptUnavailable".to_string()
        }
        BackendErrorCode::InvalidState if error.message.contains("preview") => {
            "selectionVoicePreviewUnavailable".to_string()
        }
        _ => error.message,
    }
}

async fn qa_preview_owner(
    core: &openless_core::OpenLessBackend,
    qa_session_id: SessionId,
) -> Result<openless_core::SessionId, String> {
    let snapshot = core
        .services()
        .qa
        .snapshot()
        .await
        .map_err(|error| error.message)?;
    if snapshot.session_id.map(openless_core::SessionId::as_uuid) != Some(qa_session_id) {
        return Err("selectionVoicePreviewUnavailable".to_string());
    }
    snapshot
        .conversation_id
        .ok_or_else(|| "selectionVoicePreviewUnavailable".to_string())
}

#[tauri::command]
pub async fn get_selection_voice_intent_prompt(
    core: CoreState<'_>,
) -> Result<Option<SelectionVoiceIntentPromptPayload>, String> {
    let snapshot = core
        .services()
        .selection_voice
        .snapshot()
        .await
        .map_err(selection_voice_error)?;
    Ok(snapshot
        .intent_prompt
        .map(|prompt| SelectionVoiceIntentPromptPayload {
            instruction: prompt.instruction,
            source_text: prompt.source_text,
        }))
}

#[tauri::command]
pub async fn confirm_selection_voice_intent_prompt(
    core: CoreState<'_>,
    coord: CoordinatorState<'_>,
    intent: String,
) -> Result<(), String> {
    if !matches!(intent.as_str(), "edit" | "compose") {
        return Err("selectionVoiceInvalidIntent".into());
    }
    let session_id = core
        .services()
        .selection_voice
        .snapshot()
        .await
        .map_err(selection_voice_error)?
        .intent_prompt
        .map(|prompt| prompt.session_id)
        .ok_or_else(|| "selectionVoiceIntentPromptUnavailable".to_string())?;
    let disposition = core
        .services()
        .selection_voice
        .confirm_intent(session_id, intent)
        .await
        .map_err(selection_voice_error)?;
    coord
        .continue_confirmed_selection_voice_intent(session_id, disposition)
        .await
}

#[tauri::command]
pub async fn cancel_selection_voice_intent_prompt(core: CoreState<'_>) -> Result<(), String> {
    let Some(session_id) = core
        .services()
        .selection_voice
        .snapshot()
        .await
        .map_err(selection_voice_error)?
        .session_id
    else {
        // Without the generation captured at that moment there is nothing to
        // cancel; a late target-less request must not clear the session the
        // user just started after its await resolves.
        return Ok(());
    };
    core.services()
        .selection_voice
        .cancel(Some(session_id))
        .await
        .map_err(selection_voice_error)
}

#[tauri::command]
pub async fn get_selection_voice_preview(
    core: CoreState<'_>,
    qa_session_id: SessionId,
) -> Result<Option<SelectionVoicePreviewPayload>, String> {
    let owner_session_id = qa_preview_owner(&core, qa_session_id).await?;
    let preview = core
        .services()
        .selection_voice
        .preview(Some(owner_session_id))
        .await
        .map_err(selection_voice_error)?;
    Ok(preview.map(|preview| SelectionVoicePreviewPayload {
        text: preview.text,
        source_text: preview.source_text,
        summary: preview.summary,
    }))
}

#[tauri::command]
pub async fn confirm_selection_voice_preview(
    core: CoreState<'_>,
    coord: CoordinatorState<'_>,
    text: String,
    qa_session_id: SessionId,
) -> Result<openless_core::SelectionVoiceApplyOutcome, String> {
    let qa_turn = openless_core::SessionId::from_uuid(qa_session_id);
    let ticket = core
        .services()
        .qa
        .begin_edit_preview_apply(qa_turn, text)
        .await
        .map_err(selection_voice_error)?;
    let outcome = match coord.apply_selection_voice_preview_ticket(&ticket) {
        Ok(outcome) => outcome,
        Err(error) => {
            let _ = core
                .services()
                .selection_voice
                .finish_preview_apply(
                    ticket.ticket_id,
                    openless_core::SelectionVoiceApplyOutcome::Failed,
                )
                .await;
            return Err(error);
        }
    };
    core.services()
        .selection_voice
        .finish_preview_apply(ticket.ticket_id, outcome)
        .await
        .map_err(selection_voice_error)?;
    coord.finish_selection_voice_preview_host(ticket.session_id);
    if let Err(error) = core.services().qa.dismiss_session(qa_turn).await {
        // Native delivery has already finished. A reopened panel belongs to
        // another turn and cannot revoke this Inserted/PasteSent/copy receipt.
        if error.code != openless_core::BackendErrorCode::Cancelled {
            return Err(error.message);
        }
    }
    Ok(outcome)
}

#[tauri::command]
pub async fn revert_selection_voice_preview(
    core: CoreState<'_>,
    qa_session_id: SessionId,
) -> Result<(), String> {
    core.services()
        .qa
        .revert_edit_preview(openless_core::SessionId::from_uuid(qa_session_id))
        .await
        .map_err(|error| {
            if error.code == openless_core::BackendErrorCode::InvalidState {
                "selectionVoiceRevertUnavailable".to_string()
            } else {
                selection_voice_error(error)
            }
        })
}

#[cfg(test)]
mod tests {
    use super::{SelectionVoiceIntentPromptPayload, SelectionVoicePreviewPayload};

    #[test]
    fn preview_payload_wire_fixture_is_stable() {
        let payload = SelectionVoicePreviewPayload {
            text: "preview".into(),
            source_text: "source".into(),
            summary: Some("summary".into()),
        };
        assert_eq!(
            serde_json::to_value(payload).unwrap(),
            serde_json::json!({
                "text": "preview",
                "sourceText": "source",
                "summary": "summary"
            })
        );
    }

    #[test]
    fn intent_prompt_payload_wire_fixture_is_stable() {
        let payload = SelectionVoiceIntentPromptPayload {
            instruction: "instruction".into(),
            source_text: "source".into(),
        };
        assert_eq!(
            serde_json::to_value(payload).unwrap(),
            serde_json::json!({
                "instruction": "instruction",
                "sourceText": "source"
            })
        );
    }
}
