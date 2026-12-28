use crate::{arg_bool, parse_session_arg, DesktopEvent, Host};
use openless_core::{
    ports::{CapsuleMenu, WindowCommand, WindowRequest, WindowState},
    CapsuleStyle, DictationPhase, DictationStateSnapshot,
};
use serde_json::{json, Value};
use std::time::{Duration, Instant};

pub fn capsule_payload(state: &DictationStateSnapshot, style: CapsuleStyle) -> Value {
    use DictationPhase::*;
    let presentation = match state.phase {
        Idle => "idle",
        Starting | Recording => "recording",
        Transcribing => "transcribing",
        Polishing | Inserting => "polishing",
        Completed => "done",
        Cancelled => "cancelled",
        Failed => "error",
    };
    let references = state
        .session_id
        .map(openless_linux_host::dictation_references::feedback)
        .unwrap_or_default();
    json!({
        "referenceCount": references.count,
        "referenceNotice": references.notice,
        "state": presentation,
        "sessionId": state.session_id.map(|id| id.to_string()),
        "level": state.level,
        "elapsedMs": state.elapsed_ms,
        "message": state.message,
        "translation": state.translation_active,
        "warming": state.phase == Starting || (state.phase == Recording && !state.recording_ready),
        "capsuleStyle": style,
    })
}

fn window(host: &Host, command: WindowCommand) -> Result<WindowState, String> {
    if host.headless {
        return match command {
            WindowCommand::Snapshot => Ok(WindowState::default()),
            _ => Err("No desktop is running".into()),
        };
    }
    let (reply, receiver) = std::sync::mpsc::sync_channel(1);
    let timeout = Duration::from_secs(2);
    host.host_events
        .try_send(DesktopEvent::Window(WindowRequest {
            command,
            reply,
            deadline: Instant::now() + timeout,
        }))
        .map_err(|_| "Desktop unavailable")?;
    receiver
        .recv_timeout(timeout)
        .map_err(|_| "Desktop did not acknowledge the request")?
}

pub(super) fn dispatch(host: &Host, command: &str, args: &Value) -> Result<Value, String> {
    let backend = host.backend.as_deref().ok_or("Backend unavailable")?;
    let session = || {
        if args.get("sessionId").is_some() {
            parse_session_arg(args, "sessionId")
        } else {
            backend
                .snapshot()
                .dictation
                .session_id
                .ok_or_else(|| "No active recording".into())
        }
    };
    match command {
        "qa_window_set_expanded" => {
            let expanded = arg_bool(args, "expanded")?;
            window(host, WindowCommand::ExpandAsk(expanded))?;
            Ok(json!({ "expanded": expanded }))
        }
        "chat_panel_focus_keyboard" => {
            window(host, WindowCommand::FocusAsk)?;
            Ok(json!({ "focused": true }))
        }
        "set_capsule_style_menu" | "set_capsule_language_menu" => {
            let kind = if command == "set_capsule_style_menu" {
                CapsuleMenu::Style
            } else {
                CapsuleMenu::Language
            };
            let open = arg_bool(args, "open")?;
            let state = window(
                host,
                WindowCommand::Menu {
                    session: session()?,
                    kind,
                    open,
                },
            )?;
            Ok(json!({ "open": state.menu == Some(kind) }))
        }
        "set_capsule_transcript_visible" => {
            let visible = arg_bool(args, "visible")?;
            window(
                host,
                WindowCommand::Transcript {
                    session: session()?,
                    visible,
                },
            )?;
            Ok(json!({ "transcriptVisible": visible }))
        }
        "dismiss_insert_fallback_card" => {
            let presentation = args
                .get("presentationId")
                .map(|v| v.as_u64().ok_or("Invalid presentation ID"))
                .transpose()?;
            window(host, WindowCommand::DismissFallback { presentation })?;
            Ok(Value::Null)
        }
        "report_insert_fallback_card_height" => {
            let (id, height) = window(host, WindowCommand::Snapshot)?
                .fallback
                .filter(|(id, _)| args["presentationId"].as_u64() == Some(*id))
                .ok_or("Insertion fallback has changed")?;
            Ok(json!({ "presentationId": id, "height": height }))
        }
        "get_capsule_auxiliary_snapshot" => {
            let state = window(host, WindowCommand::Snapshot)?;
            Ok(json!({
                "suggestions": backend.pending_corrections(),
                "fallback": state.fallback.map(|(id, height)| json!({"presentationId":id,"height":height})),
                "processing": backend.snapshot().processing_dictations,
            }))
        }
        "get_capsule_snapshot" => {
            let state = window(host, WindowCommand::Snapshot)?;
            let dictation = backend.snapshot().dictation;
            let (sequence, transcript) = dictation
                .session_id
                .and_then(|id| backend.dictation_transcript_snapshot(id))
                .unwrap_or_else(|| {
                    (
                        backend.replay_events_after(u64::MAX).latest_sequence,
                        Default::default(),
                    )
                });
            let mut payload = capsule_payload(&dictation, backend.get_preferences().capsule_style);
            let same = state.session.is_some() && state.session == dictation.session_id;
            payload["sequence"] = json!(sequence);
            payload["revision"] = json!(sequence);
            payload["payloadRevision"] = json!(sequence);
            payload["transcript"] = json!(transcript.text());
            payload["phase"] = json!(dictation.phase);
            payload["transcriptVisible"] = json!(same && state.transcript_visible);
            payload["languageMenuOpen"] = json!(same && state.menu == Some(CapsuleMenu::Language));
            payload["styleMenuOpen"] = json!(same && state.menu == Some(CapsuleMenu::Style));
            Ok(payload)
        }
        _ => Err("Unknown window operation".into()),
    }
}
