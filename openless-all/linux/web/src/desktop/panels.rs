use super::Desktop;
use crate::{events, Host};
use openless_core::{
    BackendEvent, BackendEventKind, EventRecvError, OpenLessBackend, QaPhase, QaStateKind,
    SelectionPhase, SelectionVoicePhase, SelectionVoiceSnapshot,
};
use openless_desktop_bridge::Panel;
use serde_json::{json, Value};
use std::sync::Arc;
use std::time::Duration;
use tokio::sync::broadcast::error::RecvError;
use tokio::time::Instant;

pub(super) fn listen(
    host: Arc<Host>,
    core: Arc<OpenLessBackend>,
    runtime: &tokio::runtime::Handle,
) {
    let mut backend = core.subscribe();
    let mut local = host.host_events.subscribe();
    runtime.spawn(async move {
        let Some(desktop) = host.desktop.get() else { return; };
        let mut listener = Listener {
            host: &host,
            core: &core,
            desktop,
            capsule: None,
            hide_at: None,
        };
        while desktop.active() && !host.shutdown.is_requested() {
            let deadline = listener.hide_at;
            tokio::select! {
                _ = desktop.stop_events.notified() => break,
                _ = tokio::time::sleep_until(deadline.unwrap_or_else(Instant::now)), if deadline.is_some() => {
                    listener.hide_capsule();
                }
                event = backend.recv() => match event {
                    Ok(event) => listener.backend(event),
                    Err(EventRecvError::Closed) => break,
                    Err(_) => listener.resync().await,
                },
                event = local.recv() => match event {
                    Ok((name, payload)) => listener.local(&name, &payload),
                    Err(RecvError::Closed) => break,
                    Err(RecvError::Lagged(_)) => listener.resync().await,
                },
            }
        }
        desktop.panels.stop();
    });
}

#[derive(Clone, Copy, PartialEq)]
enum Source {
    Dictation,
    Selection,
    Voice,
    Ask,
}

struct Listener<'a> {
    host: &'a Host,
    core: &'a OpenLessBackend,
    desktop: &'a Desktop,
    capsule: Option<(Source, Value)>,
    hide_at: Option<Instant>,
}

impl Listener<'_> {
    fn blocked(&self) -> bool {
        !self.desktop.active()
            || self.host.shutdown.is_requested()
            || openless_linux_host::session_lifecycle::capture_blocked()
    }

    // OpenPanel reactivates interactive windows and resets the voice editor. Only
    // explicit invocations should do that. In-flight changes use PanelEvent.
    fn present(&self, panel: Panel, event: &str, payload: Value) {
        if self.blocked() {
            return;
        }
        let windows = &self.desktop.panels;
        if windows.pid(panel).is_some() && windows.event(panel, event, payload.clone()) {
            return;
        }
        let theme = json!(self.core.get_preferences().theme_mode);
        if let Err(error) = windows.show(panel, theme.as_str().unwrap_or("system").into(), payload)
        {
            log::warn!("[linux-desktop] cannot open {panel:?}: {error}");
            super::fallback(self.host);
        } else if self.blocked() {
            windows.hide(panel);
        }
    }

    fn qa(&self, visible: bool) {
        if visible {
            self.present(Panel::QuickAnswer, "refresh", Value::Null);
        } else {
            self.desktop.panels.hide(Panel::QuickAnswer);
        }
    }

    fn hide_capsule(&mut self) {
        self.capsule = None;
        self.hide_at = None;
        self.desktop.panels.hide(Panel::Capsule);
        *self.host.capsule_transcript_visible.lock().unwrap() = false;
    }

    fn frame(&mut self, source: Source, mut payload: Value) {
        if self.blocked() {
            return;
        }
        let phase = payload["state"].as_str().unwrap_or("idle");
        let active = matches!(
            phase,
            "recording" | "transcribing" | "polishing" | "inserting"
        );
        if !active {
            let Some((previous, last)) = &self.capsule else {
                return;
            };
            if *previous != source
                || (payload["sessionId"].is_string() && last["sessionId"] != payload["sessionId"])
            {
                return;
            }
            if source == Source::Dictation {
                self.hide_capsule();
                return;
            }
            if phase == "idle" {
                if self.hide_at.is_none() {
                    self.hide_capsule();
                }
                return;
            }
            self.hide_at = Some(Instant::now() + Duration::from_millis(2500));
        } else {
            self.hide_at = None;
        }
        let prefs = self.core.get_preferences();
        if !prefs.show_capsule {
            self.hide_capsule();
            return;
        }
        payload["capsuleStyle"] = json!(prefs.capsule_style);
        if payload["translation"] == true {
            payload["translationTarget"] = json!(prefs.translation_target_language);
        }
        if self.desktop.panels.pid(Panel::Capsule).is_none() {
            payload["processing"] = json!(self.core.snapshot().processing_dictations);
            payload["capsuleTranscriptEnabled"] = json!(prefs.capsule_transcript_enabled);
            payload["capsuleTranscriptFontSize"] = json!(prefs.capsule_transcript_font_size);
        }
        self.capsule = Some((source, payload.clone()));
        self.present(Panel::Capsule, "capsule:state", payload);
    }

    fn dictation(&mut self, state: &openless_core::DictationStateSnapshot, sequence: u64) {
        let mut data = events::capsule_payload(state, self.core.get_preferences().capsule_style);
        data["sequence"] = json!(sequence);
        self.frame(Source::Dictation, data);
    }

    fn selection_voice(&mut self, state: &SelectionVoiceSnapshot) {
        use SelectionVoicePhase::*;
        let prompt = state
            .intent_prompt
            .as_ref()
            .filter(|_| state.phase == AwaitingIntent);
        let id = prompt.map(|prompt| prompt.session_id);
        let previous = std::mem::replace(&mut *self.desktop.intent.lock().unwrap(), id);
        if id.is_none() {
            self.desktop.panels.hide(Panel::SelectionIntent);
        } else if previous != id || self.desktop.panels.pid(Panel::SelectionIntent).is_none() {
            self.present(
                Panel::SelectionIntent,
                "selection-voice-intent:shown",
                Value::Null,
            );
        }
        let phase = match state.phase {
            Recording => "recording",
            Processing => "transcribing",
            Applying => "polishing",
            Completed => "done",
            Failed => "error",
            Cancelled => "cancelled",
            Idle | AwaitingIntent | Preview => "idle",
        };
        self.frame(
            Source::Voice,
            json!({"sessionId":state.session_id,"state":phase,"selectionPolish":true}),
        );
    }

    fn suggestions(&self, items: Value) {
        if items.as_array().is_some_and(|items| !items.is_empty()) {
            self.present(Panel::Vocabulary, "vocab:suggested", items);
        } else {
            self.desktop.panels.hide(Panel::Vocabulary);
        }
    }

    fn backend(&mut self, event: BackendEvent) {
        if self.blocked() {
            return;
        }
        let windows = &self.desktop.panels;
        match event.kind {
            BackendEventKind::DictationStateChanged(state) => {
                self.dictation(&state, event.sequence)
            }
            BackendEventKind::DictationJobsChanged(jobs) => {
                windows.event(Panel::Capsule, "dictation:jobs", json!(jobs));
            }
            BackendEventKind::TranscriptDelta(_) => {
                windows.event(
                    Panel::Capsule,
                    "dictation:transcript",
                    json!({"sessionId":event.session_id}),
                );
            }
            BackendEventKind::PreferencesChanged(_) => {
                let prefs = self.core.get_preferences();
                let theme = json!(prefs.theme_mode);
                windows.update_interface(None, theme.as_str());
                if !prefs.show_capsule {
                    self.hide_capsule();
                } else {
                    windows.event(
                        Panel::Capsule,
                        "prefs:changed",
                        json!({
                            "capsuleTranscriptEnabled":prefs.capsule_transcript_enabled,
                            "capsuleTranscriptFontSize":prefs.capsule_transcript_font_size
                        }),
                    );
                }
            }
            BackendEventKind::QaState(state) => {
                self.qa(state.panel_open == Some(true) || state.kind != QaStateKind::Idle);
            }
            BackendEventKind::SelectionVoiceStateChanged(state) => self.selection_voice(&state),
            BackendEventKind::SelectionVoiceLevel(level) => {
                if let Some((Source::Voice, data)) = &self.capsule {
                    if data["sessionId"] == level.session_id && data["state"] == "recording" {
                        let mut frame = data.clone();
                        frame["level"] = json!(level.level);
                        frame["elapsedMs"] = json!(level.elapsed_ms);
                        self.frame(Source::Voice, frame);
                    }
                }
            }
            BackendEventKind::SelectionStateChanged(state) => {
                use SelectionPhase::*;
                let phase = match state.phase {
                    Capturing | Applying => "polishing",
                    Completed => "done",
                    Failed => "error",
                    Cancelled => "cancelled",
                    Preview | Idle => "idle",
                };
                self.frame(
                    Source::Selection,
                    json!({"sessionId":state.session_id,"state":phase,"selectionPolish":true}),
                );
            }
            BackendEventKind::VocabularySuggestionsChanged(items) => self.suggestions(json!(items)),
            _ => {}
        }
    }

    fn local(&mut self, name: &str, raw: &str) {
        let windows = &self.desktop.panels;
        if name == "system:session-state" {
            if serde_json::from_str::<Value>(raw).unwrap_or_default()["blocked"] == true {
                self.desktop.suspend();
                self.hide_capsule();
            }
            return;
        }
        if self.blocked() {
            return;
        }
        match name {
            "ask:show" => self.present(Panel::Ask, "refresh", Value::Null),
            "ask:hide" => {
                windows.hide(Panel::Ask);
            }
            "ask:event" | "ask:window" | "ask:voice" => {
                if let Ok(data) = serde_json::from_str(raw) {
                    windows.event(Panel::Ask, name, data);
                }
            }
            "capsule:state" => {
                if let Ok(data) = serde_json::from_str(raw) {
                    self.frame(Source::Ask, data);
                }
            }
            "voice-edit:show" => self.present(Panel::VoiceEdit, "refresh", Value::Null),
            "voice-edit:hide" => {
                windows.hide(Panel::VoiceEdit);
            }
            "voice-edit:state" => {
                windows.event(Panel::VoiceEdit, "refresh", Value::Null);
            }
            "host:action" => {
                match serde_json::from_str::<Value>(raw).unwrap_or_default()["action"].as_str() {
                    Some("showQa") => self.qa(true),
                    Some("hideQa") => self.qa(false),
                    _ => {}
                }
            }
            _ => {}
        }
    }

    async fn resync(&mut self) {
        if self.blocked() {
            self.desktop.suspend();
            self.hide_capsule();
            return;
        }
        if self
            .host
            .ask
            .as_ref()
            .is_some_and(|ask| ask.desktop.visible())
        {
            self.present(Panel::Ask, "refresh", Value::Null);
        } else {
            self.desktop.panels.hide(Panel::Ask);
        }
        if let Some(snapshot) = self.host.voice_edit.snapshot().await {
            if !crate::voice_edit::terminal(snapshot.phase) {
                self.present(Panel::VoiceEdit, "refresh", Value::Null);
            }
        }
        if let Ok(qa) = self.core.services().qa.snapshot().await {
            self.qa(qa.panel_open
                || matches!(
                    qa.phase,
                    QaPhase::Recording | QaPhase::Thinking | QaPhase::AwaitingApproval
                ));
        }
        if let Ok(state) = self.core.services().selection_voice.snapshot().await {
            self.selection_voice(&state);
        }
        if let Some(frame) = self.host.ask.as_ref().and_then(|ask| ask.desktop.capsule()) {
            self.frame(Source::Ask, frame);
        } else {
            if matches!(self.capsule, Some((Source::Ask, _))) {
                self.hide_capsule();
            }
            let sequence = self.core.replay_events_after(0).latest_sequence;
            self.dictation(&self.core.snapshot().dictation, sequence);
        }
        self.suggestions(json!(self.core.pending_corrections()));
        for panel in [Panel::VoiceEdit, Panel::Capsule] {
            self.desktop.panels.event(panel, "refresh", Value::Null);
        }
    }
}

// Only the private child pipe can report native focus or a panel exit. Web
// commands still use the Qt token and the existing authenticated HTTP path.
pub(super) fn dispatch(
    host: &Host,
    panel: Panel,
    command: &str,
    args: &Value,
) -> Result<Value, String> {
    let desktop = host.desktop.get().ok_or("Desktop unavailable")?;
    let windows = &desktop.panels;
    if !desktop.active() || host.shutdown.is_requested() {
        return Err("Desktop host stopped".into());
    }
    let core = host.backend.as_ref().ok_or("Backend unavailable")?;
    let runtime = host.runtime.as_ref().ok_or("Runtime unavailable")?;
    let invoke = |name: &str, args: &Value| {
        crate::dispatch_control(host, name, args).map_err(|error| error.to_string())
    };
    if command == "panel_disconnected" {
        if windows.pid(panel).is_some() {
            return Ok(Value::Null);
        }
        match panel {
            Panel::Ask => return invoke("ask_window_hide", &Value::Null),
            Panel::VoiceEdit => runtime.block_on(host.voice_edit.revoke(core)),
            Panel::SelectionIntent => {
                let id = desktop.intent.lock().unwrap().take();
                if let Some(id) = id {
                    let _ = runtime.block_on(core.services().selection_voice.cancel(Some(id)));
                }
            }
            Panel::QuickAnswer => return invoke("qa_window_dismiss", &Value::Null),
            Panel::Capsule => *host.capsule_transcript_visible.lock().unwrap() = false,
            _ => {}
        }
        return Ok(Value::Null);
    }
    if openless_linux_host::session_lifecycle::capture_blocked() {
        return Err("Login session is suspended".into());
    }
    let pid = windows.pid(panel).ok_or("Panel closed")?;
    match (panel, command) {
        (Panel::Ask, "ask_focused") => {
            let ask = host.ask.as_ref().ok_or("Ask unavailable")?;
            let sequence = args["sequence"].as_u64().ok_or("Missing focus sequence")?;
            let focused = args["focused"].as_bool().ok_or("Missing focus state")?;
            ask.desktop.panel_focus(pid, sequence, focused);
            Ok(ask.desktop.status())
        }
        (Panel::SelectionIntent, _) => {
            let id =
                (*desktop.intent.lock().unwrap()).ok_or("selectionVoiceIntentPromptUnavailable")?;
            let mut request = json!({"expectedSessionId":id});
            if command == "confirm_selection_voice_intent_prompt" {
                request["intent"] = args["intent"].clone();
            }
            let result = invoke(command, &request)?;
            if command != "get_selection_voice_intent_prompt" {
                let mut active = desktop.intent.lock().unwrap();
                if *active == Some(id) {
                    *active = None;
                    windows.hide(Panel::SelectionIntent);
                }
            }
            Ok(result)
        }
        (Panel::Vocabulary, "dismiss_vocab_suggestions") => {
            let ids = args["ids"].as_array().ok_or("Missing suggestion IDs")?;
            for id in ids.iter().filter_map(Value::as_str) {
                core.reject_pending_correction(id);
            }
            Ok(Value::Null)
        }
        (Panel::Capsule, "stop_dictation" | "cancel_dictation") => {
            let id = crate::parse_session_arg(args, "sessionId")?;
            let cancel = command == "cancel_dictation";
            // Ask owns its own capture and tracks recently closed session IDs.
            if host.ask.as_ref().is_some_and(|ask| {
                ask.desktop.capsule_action(Some(&id.to_string()), cancel)
            }) {
                return Ok(Value::Null);
            }
            let services = core.services();
            let voice = runtime.block_on(services.selection_voice.snapshot());
            if let Some(voice) = voice.as_ref().ok().filter(|v| v.session_id == Some(id)) {
                if cancel {
                    runtime
                        .block_on(services.selection_voice.cancel(Some(id)))
                        .map_err(|error| error.to_string())?;
                    return Ok(Value::Null);
                }
                if voice.phase != SelectionVoicePhase::Recording {
                    return Err("Selection voice is no longer recording".into());
                }
                // Linux owns selection audio through QA. A preview's conversation
                // or a different turn cannot authorize finishing that recording.
                let qa = runtime
                    .block_on(services.qa.snapshot())
                    .map_err(|error| error.to_string())?;
                if qa.phase != QaPhase::Recording || qa.session_id != Some(id) {
                    return Err("No matching selection voice recording".into());
                }
                runtime
                    .block_on(services.qa.stop_recording(id))
                    .map_err(|error| error.to_string())?;
                return Ok(Value::Null);
            }
            let selection = runtime.block_on(services.selection.snapshot());
            if selection.as_ref().is_ok_and(|s| s.session_id == Some(id)) {
                if !cancel {
                    return Err("Selection polish has no recording to stop".into());
                }
                runtime
                    .block_on(services.selection.cancel(Some(id)))
                    .map_err(|error| error.to_string())?;
                return Ok(Value::Null);
            }
            // A background dictation can still be cancelled by ID. Only the
            // current recording may be confirmed, even after a delayed click.
            if !cancel && core.snapshot().dictation.session_id != Some(id) {
                if let Some(error) = voice.err().or_else(|| selection.err()) {
                    return Err(error.to_string());
                }
                return Err("Recording session is no longer active".into());
            }
            invoke(command, args)
        }
        (Panel::QuickAnswer, "qa_window_dismiss") => {
            let result = invoke(command, args)?;
            if windows.pid(panel) == Some(pid) {
                windows.hide(panel);
            }
            Ok(result)
        }
        _ => invoke(command, args),
    }
}
