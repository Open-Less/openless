use std::{
    sync::{
        atomic::{AtomicBool, Ordering},
        Arc, Weak,
    },
    time::{Duration, Instant},
};

use openless_core::{BackendErrorCode, BackendEventKind, DictationPhase, SessionId};
use parking_lot::Mutex;
use tokio::sync::mpsc;

pub(crate) use super::voice_types::{Delivery, Editor, Target};
use super::{hotkey::FnCommit, Desktop, VoiceQaUiState};

pub(super) struct Controller {
    tx: mpsc::UnboundedSender<Message>,
    rx: Mutex<Option<mpsc::UnboundedReceiver<Message>>>,
    owner: Mutex<Option<SessionId>>,
    voice_qa_owner: Mutex<Option<(u64, SessionId)>>,
}

enum Message {
    Start {
        target: Option<Target>,
        press: Option<u64>,
        request: Option<u64>,
        toggle: bool,
        fn_commit: Option<FnCommit>,
    },
    StopPress(u64),
    CancelPress(u64),
    Cancel,
    Revalidate,
    StartFailed(SessionId, BackendErrorCode),
    VoiceQaStart {
        gesture_id: u64,
    },
    VoiceQaStop {
        gesture_id: u64,
    },
    VoiceQaCancel {
        gesture_id: Option<u64>,
    },
    VoiceQaStartFailed {
        gesture_id: u64,
        id: SessionId,
        code: BackendErrorCode,
        message: String,
    },
}

struct Active {
    id: SessionId,
    target: Target,
    opening: u64,
    press: Option<u64>,
    cancelled: Arc<AtomicBool>,
    stopping: bool,
    stop_dispatched: bool,
}

struct ActiveVoiceQa {
    gesture_id: u64,
    id: SessionId,
    epoch: u64,
    cancelled: Arc<AtomicBool>,
    started_at: Instant,
    stopped_at: Option<Instant>,
    stopping: bool,
    stop_dispatched: bool,
    conversation_id: Option<uuid::Uuid>,
}

enum Completion {
    Transcribed(String),
    Failed(&'static str),
    Cancelled,
}

impl Controller {
    pub(super) fn new() -> Self {
        let (tx, rx) = mpsc::unbounded_channel();
        Self {
            tx,
            rx: Mutex::new(Some(rx)),
            owner: Mutex::new(None),
            voice_qa_owner: Mutex::new(None),
        }
    }

    pub(super) fn listen(&self, desktop: Weak<Desktop>) {
        if let Some(rx) = self.rx.lock().take() {
            tauri::async_runtime::spawn(listen(desktop, rx));
        }
    }

    pub(super) fn owner(&self) -> Option<SessionId> {
        *self.owner.lock()
    }

    pub(super) fn voice_qa_is_active(&self) -> bool {
        self.voice_qa_owner.lock().is_some()
    }

    pub(super) fn recognizes_voice_qa_recording(&self, recording_id: &str) -> bool {
        self.voice_qa_owner
            .lock()
            .is_some_and(|(_, id)| id.to_string() == recording_id)
    }

    pub(super) fn voice_qa_start(&self, gesture_id: u64) {
        let _ = self.tx.send(Message::VoiceQaStart { gesture_id });
    }

    pub(super) fn voice_qa_stop_and_submit(&self, gesture_id: u64) {
        let _ = self.tx.send(Message::VoiceQaStop { gesture_id });
    }

    pub(super) fn voice_qa_cancel(&self, gesture_id: Option<u64>) {
        let _ = self.tx.send(Message::VoiceQaCancel { gesture_id });
    }

    pub(super) fn manual(
        &self,
        target: Option<Target>,
        press: u64,
        toggle: bool,
        fn_commit: Option<FnCommit>,
    ) {
        let _ = self.tx.send(Message::Start {
            target,
            press: Some(press),
            request: None,
            toggle,
            fn_commit,
        });
    }

    pub(super) fn autostart(&self, request: u64, target: Target) {
        let _ = self.tx.send(Message::Start {
            target: Some(target),
            press: None,
            request: Some(request),
            toggle: false,
            fn_commit: None,
        });
    }

    pub(super) fn release(&self, press: u64, held: Duration, hold: bool, auto: bool) {
        if hold || (auto && held >= Duration::from_millis(350)) {
            let _ = self.tx.send(Message::StopPress(press));
        }
    }

    pub(super) fn cancel_press(&self, press: u64) {
        let _ = self.tx.send(Message::CancelPress(press));
    }

    pub(super) fn revalidate(&self) {
        let _ = self.tx.send(Message::Revalidate);
    }

    pub(super) fn cancel(&self) {
        let _ = self.tx.send(Message::Cancel);
    }

    pub(super) fn capsule_action(&self, recording_id: &str, cancel: bool) -> bool {
        let matched = self
            .voice_qa_owner
            .lock()
            .filter(|(_, id)| id.to_string() == recording_id);
        let Some((gesture_id, _)) = matched else {
            return false;
        };
        if cancel {
            super::hotkey::finish_voice_qa(Some(gesture_id));
            let _ = self.tx.send(Message::VoiceQaCancel {
                gesture_id: Some(gesture_id),
            });
        } else {
            let _ = self.tx.send(Message::VoiceQaStop { gesture_id });
        }
        true
    }
}

async fn listen(desktop: Weak<Desktop>, mut inbox: mpsc::UnboundedReceiver<Message>) {
    let mut events = match desktop.upgrade() {
        Some(desktop) => desktop.backend.subscribe(),
        None => return,
    };
    let mut active: Option<Active> = None;
    let mut voice_qa: Option<ActiveVoiceQa> = None;
    loop {
        tokio::select! {
            event = events.recv() => {
                let Some(desktop) = desktop.upgrade() else { break };
                if matches!(event, Err(openless_core::EventRecvError::Closed)) {
                    break;
                }
                let Ok(event) = event else {
                    if let Some(recording) = active.as_ref() {
                        recording.cancel(&desktop);
                        complete(&desktop, &mut active, Completion::Cancelled);
                    }
                    if let Some(recording) = voice_qa.take() {
                        recording.cancel(&desktop);
                        clear_voice_qa_owners(&desktop, recording.id);
                        super::hotkey::finish_voice_qa(Some(recording.gesture_id));
                    }
                    continue;
                };
                if let Some(recording) = voice_qa.as_mut() {
                    if event.session_id == Some(recording.id) {
                        match event.kind {
                            BackendEventKind::DictationCompleted(result) => {
                                let recording = voice_qa.take().unwrap();
                                handle_voice_qa_transcribed(&desktop, recording, &result.polished_text, &result.raw_text);
                            }
                            BackendEventKind::DictationStateChanged(state) => match state.phase {
                                DictationPhase::Starting | DictationPhase::Recording if recording.stopping => {
                                    recording.request_stop(&desktop);
                                }
                                DictationPhase::Failed => {
                                    let recording = voice_qa.take().unwrap();
                                    let reason = state.message.as_deref().unwrap_or("processing");
                                    handle_voice_qa_failed(&desktop, recording, reason);
                                }
                                DictationPhase::Cancelled => {
                                    let recording = voice_qa.take().unwrap();
                                    clear_voice_qa_owners(&desktop, recording.id);
                                    super::hotkey::finish_voice_qa(Some(recording.gesture_id));
                                    if desktop.voice_qa_epoch() == recording.epoch {
                                        desktop.set_voice_qa_ui(None);
                                    }
                                }
                                _ => {}
                            },
                            _ => {}
                        }
                        continue;
                    }
                }
                let Some(recording) = active.as_mut() else { continue };
                if event.session_id != Some(recording.id) {
                    continue;
                }
                match event.kind {
                    BackendEventKind::DictationCompleted(result) => {
                        complete(&desktop, &mut active, Completion::Transcribed(result.polished_text));
                    }
                    BackendEventKind::DictationStateChanged(state) => match state.phase {
                        DictationPhase::Starting if recording.stopping => {
                            recording.request_stop(&desktop);
                        }
                        DictationPhase::Failed => {
                            complete(&desktop, &mut active, Completion::Failed("processing"));
                        }
                        DictationPhase::Cancelled => {
                            complete(&desktop, &mut active, Completion::Cancelled);
                        }
                        _ => {}
                    },
                    _ => {}
                }
            }
            message = inbox.recv() => {
                let (Some(desktop), Some(message)) = (desktop.upgrade(), message) else { break };
                match message {
                    Message::Start { target, press, request, toggle, fn_commit } => {
                        if request.is_some_and(|request| !desktop.autostart_is_pending(request)) {
                            continue;
                        }
                        let press_is_current = move || fn_commit.is_none_or(|commit| {
                            press.is_some_and(|press| super::hotkey::fn_stroke_is_current(press, commit))
                        });
                        if !press_is_current() {
                            continue;
                        }
                        if let Some(recording) = active.as_mut() {
                            if toggle && desktop.target_is_current(&recording.target) {
                                recording.stop(&desktop);
                            }
                        } else if let Some(target) = target.filter(|target| desktop.target_is_current(target)) {
                            if desktop.current_voice_delivery().is_none() {
                                let id = SessionId::new();
                                let cancelled = Arc::new(AtomicBool::new(false));
                                *desktop.voice.owner.lock() = Some(id);
                                desktop.notify_voice("started", id, &target, None);
                                active = Some(Active {
                                    id, target: target.clone(), opening: desktop.invocation_epoch.load(Ordering::Acquire),
                                    press, cancelled: cancelled.clone(),
                                    stopping: false, stop_dispatched: false,
                                });
                                let desktop = desktop.clone();
                                tauri::async_runtime::spawn(async move {
                                    let current = AtomicBool::new(false);
                                    let result = desktop.backend.start_dictation_for_ask_composer(id, || {
                                        let owns_press = current.load(Ordering::Relaxed) || press_is_current();
                                        current.store(owns_press, Ordering::Relaxed);
                                        owns_press && !cancelled.load(Ordering::Acquire)
                                            && desktop.target_is_current(&target)
                                    }).await;
                                    if let Err(error) = result {
                                        let _ = desktop.voice.tx.send(Message::StartFailed(id, error.code));
                                    }
                                });
                            }
                        }
                        if let Some(request) = request {
                            desktop.complete_autostart(request);
                        }
                    }
                    Message::StopPress(press) => {
                        if let Some(recording) = active.as_mut().filter(|recording| recording.press == Some(press)) {
                            recording.stop(&desktop);
                        }
                    }
                    Message::CancelPress(press) => {
                        if let Some(recording) = active.as_ref().filter(|recording| recording.press == Some(press)) {
                            recording.cancel(&desktop);
                        }
                    }
                    Message::Cancel => {
                        if let Some(recording) = active.as_ref() {
                            recording.cancel(&desktop);
                        }
                    }
                    Message::Revalidate => {
                        if let Some(recording) = active.as_ref().filter(|recording| !desktop.target_is_current(&recording.target)) {
                            recording.cancel(&desktop);
                        }
                    }
                    Message::StartFailed(id, code) => {
                        if active.as_ref().is_some_and(|recording| recording.id == id) {
                            let completion = if matches!(code, BackendErrorCode::Cancelled | BackendErrorCode::Busy) {
                                Completion::Cancelled
                            } else {
                                Completion::Failed("start")
                            };
                            complete(&desktop, &mut active, completion);
                        }
                    }
                    Message::VoiceQaStart { gesture_id } => {
                        if let Some(recording) = active.as_ref() {
                            recording.cancel(&desktop);
                            complete(&desktop, &mut active, Completion::Cancelled);
                        }
                        if let Some(previous) = voice_qa.take() {
                            previous.cancel(&desktop);
                            clear_voice_qa_owners(&desktop, previous.id);
                        }
                        let epoch = desktop.bump_voice_qa_epoch();
                        desktop.ports.prepare_voice_qa_start();
                        desktop.hide_for_new_voice_qa();
                        let id = SessionId::new();
                        let cancelled = Arc::new(AtomicBool::new(false));
                        *desktop.voice.owner.lock() = Some(id);
                        *desktop.voice.voice_qa_owner.lock() = Some((gesture_id, id));
                        desktop.remember_recording(id);
                        log::info!("[voice-qa] start gesture_id={gesture_id} recording_id={id}");
                        voice_qa = Some(ActiveVoiceQa {
                            gesture_id,
                            id,
                            epoch,
                            cancelled: cancelled.clone(),
                            started_at: Instant::now(),
                            stopped_at: None,
                            stopping: false,
                            stop_dispatched: false,
                            conversation_id: None,
                        });
                        let desktop_task = desktop.clone();
                        tauri::async_runtime::spawn(async move {
                            let mut attempt = 0u8;
                            let result = loop {
                                let res = desktop_task
                                    .backend
                                    .start_dictation_for_ask_composer(id, || {
                                        !cancelled.load(Ordering::Acquire)
                                            && desktop_task.voice_qa_epoch() == epoch
                                    })
                                    .await;
                                match res {
                                    Err(ref error)
                                        if error.code == BackendErrorCode::Busy
                                            && attempt < 12
                                            && !cancelled.load(Ordering::Acquire)
                                            && desktop_task.voice_qa_epoch() == epoch =>
                                    {
                                        attempt += 1;
                                        tokio::time::sleep(Duration::from_millis(25)).await;
                                    }
                                    other => break other,
                                }
                            };
                            if let Err(error) = result {
                                let _ = desktop_task.voice.tx.send(Message::VoiceQaStartFailed {
                                    gesture_id,
                                    id,
                                    code: error.code,
                                    message: error.message,
                                });
                            }
                        });
                    }
                    Message::VoiceQaStop { gesture_id } => {
                        let Some(recording) = voice_qa.as_mut().filter(|rec| rec.gesture_id == gesture_id) else {
                            continue;
                        };
                        if recording.stopping || recording.cancelled.load(Ordering::Acquire) {
                            continue;
                        }
                        recording.stopping = true;
                        recording.stopped_at = Some(Instant::now());
                        let record_ms = recording.started_at.elapsed().as_millis();
                        log::info!(
                            "[voice-qa] stop gesture_id={gesture_id} recording_id={} record_ms={record_ms}",
                            recording.id
                        );
                        desktop.suppress_capsule_for_recording(recording.id);
                        desktop.ports.hide_voice_qa_capsule();
                        match desktop.ports.open_voice_qa_conversation() {
                            Ok(conversation_id) => {
                                recording.conversation_id = Some(conversation_id);
                                desktop.set_conversation_for_voice_qa(Some(conversation_id.to_string()));
                                desktop.set_voice_qa_ui(Some(VoiceQaUiState::recognizing(
                                    recording.id,
                                    Some(conversation_id),
                                )));
                            }
                            Err(error) => {
                                desktop.set_voice_qa_ui(Some(VoiceQaUiState::error(
                                    Some(recording.id),
                                    None,
                                    "ask-connection",
                                    error,
                                )));
                            }
                        }
                        let desktop_show = desktop.clone();
                        let epoch = recording.epoch;
                        tauri::async_runtime::spawn(async move {
                            if let Err(error) = desktop_show.show_voice_qa_window(gesture_id, epoch).await {
                                log::warn!("[voice-qa] could not show ask window: {error}");
                            }
                        });
                        if desktop.backend.snapshot().dictation.session_id == Some(recording.id) {
                            recording.request_stop(&desktop);
                        }
                    }
                    Message::VoiceQaCancel { gesture_id } => {
                        let matches_active = voice_qa.as_ref().is_some_and(|rec| {
                            gesture_id.is_none_or(|expected| rec.gesture_id == expected)
                        });
                        if matches_active {
                            let recording = voice_qa.take().unwrap();
                            log::info!(
                                "[voice-qa] cancel gesture_id={} recording_id={}",
                                recording.gesture_id,
                                recording.id
                            );
                            recording.cancel(&desktop);
                            clear_voice_qa_owners(&desktop, recording.id);
                            desktop.suppress_capsule_for_recording(recording.id);
                            desktop.bump_voice_qa_epoch();
                            desktop.ports.revoke_requests();
                            desktop.ports.hide_voice_qa_capsule();
                            desktop.set_voice_qa_ui(None);
                            super::hotkey::finish_voice_qa(Some(recording.gesture_id));
                            if gesture_id.is_some() {
                                desktop.hide_for_new_voice_qa();
                            }
                        } else if let Some(gesture_id) = gesture_id {
                            desktop.bump_voice_qa_epoch();
                            desktop.ports.revoke_requests();
                            desktop.set_voice_qa_ui(None);
                            super::hotkey::finish_voice_qa(Some(gesture_id));
                            desktop.hide_for_new_voice_qa();
                        }
                    }
                    Message::VoiceQaStartFailed { gesture_id, id, code, message } => {
                        if voice_qa.as_ref().is_some_and(|rec| rec.id == id && rec.gesture_id == gesture_id) {
                            let recording = voice_qa.take().unwrap();
                            clear_voice_qa_owners(&desktop, recording.id);
                            desktop.suppress_capsule_for_recording(recording.id);
                            if recording.cancelled.load(Ordering::Acquire)
                                || desktop.voice_qa_epoch() != recording.epoch
                                || matches!(code, BackendErrorCode::Cancelled)
                            {
                                super::hotkey::finish_voice_qa(Some(recording.gesture_id));
                                continue;
                            }
                            let error_code = classify_backend_error_code(code, &message);
                            log::warn!(
                                "[voice-qa] start failed gesture_id={} recording_id={} code={}",
                                recording.gesture_id,
                                recording.id,
                                error_code
                            );
                            desktop.ports.hide_voice_qa_capsule();
                            desktop.set_voice_qa_ui(Some(VoiceQaUiState::error(
                                Some(recording.id),
                                recording.conversation_id,
                                error_code,
                                message,
                            )));
                            let desktop_show = desktop.clone();
                            let epoch = recording.epoch;
                            tauri::async_runtime::spawn(async move {
                                let _ = desktop_show.show_voice_qa_window(gesture_id, epoch).await;
                            });
                        }
                    }
                }
            }
        }
    }
}

impl ActiveVoiceQa {
    fn request_stop(&mut self, desktop: &Desktop) {
        if self.stop_dispatched {
            return;
        }
        self.stop_dispatched = true;
        let backend = desktop.backend.clone();
        let id = self.id;
        tauri::async_runtime::spawn(async move {
            if backend.snapshot().dictation.session_id == Some(id) {
                let _ = backend.stop_dictation_session(id).await;
            }
        });
    }

    fn cancel(&self, desktop: &Desktop) {
        if self.cancelled.swap(true, Ordering::AcqRel) {
            return;
        }
        let backend = desktop.backend.clone();
        let id = self.id;
        tauri::async_runtime::spawn(async move {
            let _ = backend.cancel_dictation(Some(id)).await;
        });
    }
}

fn clear_voice_qa_owners(desktop: &Desktop, id: SessionId) {
    {
        let mut qa_owner = desktop.voice.voice_qa_owner.lock();
        if qa_owner.is_some_and(|(_, current)| current == id) {
            *qa_owner = None;
        }
    }
    let mut owner = desktop.voice.owner.lock();
    if *owner == Some(id) {
        *owner = None;
    }
}

fn handle_voice_qa_transcribed(
    desktop: &Arc<Desktop>,
    recording: ActiveVoiceQa,
    polished_text: &str,
    raw_text: &str,
) {
    clear_voice_qa_owners(desktop, recording.id);
    desktop.suppress_capsule_for_recording(recording.id);
    desktop.ports.hide_voice_qa_capsule();
    let asr_ms = recording
        .stopped_at
        .map(|stopped| stopped.elapsed().as_millis())
        .unwrap_or(0);
    if recording.cancelled.load(Ordering::Acquire) || desktop.voice_qa_epoch() != recording.epoch {
        super::hotkey::finish_voice_qa(Some(recording.gesture_id));
        return;
    }
    let Some(question) = normalize_voice_qa_transcript(polished_text, raw_text) else {
        log::info!(
            "[voice-qa] empty transcript gesture_id={} recording_id={} asr_ms={asr_ms}",
            recording.gesture_id,
            recording.id
        );
        desktop.set_voice_qa_ui(Some(VoiceQaUiState::error(
            Some(recording.id),
            recording.conversation_id,
            "empty_transcript",
            "No speech detected.",
        )));
        let desktop_show = desktop.clone();
        let gesture_id = recording.gesture_id;
        let epoch = recording.epoch;
        tauri::async_runtime::spawn(async move {
            let _ = desktop_show.show_voice_qa_window(gesture_id, epoch).await;
        });
        return;
    };
    if !desktop.claim_voice_qa_submission(recording.id) {
        log::warn!(
            "[voice-qa] duplicate submission suppressed recording_id={}",
            recording.id
        );
        return;
    }
    let conversation_id = match recording.conversation_id {
        Some(id) => id,
        None => match desktop.ports.open_voice_qa_conversation() {
            Ok(id) => {
                desktop.set_conversation_for_voice_qa(Some(id.to_string()));
                id
            }
            Err(error) => {
                desktop.set_voice_qa_ui(Some(VoiceQaUiState::error(
                    Some(recording.id),
                    None,
                    "ask-connection",
                    error,
                )));
                super::hotkey::notify_voice_qa_window_open(recording.gesture_id);
                return;
            }
        },
    };
    log::info!(
        "[voice-qa] auto-submit gesture_id={} recording_id={} conversation_id={} asr_ms={asr_ms} chars={}",
        recording.gesture_id,
        recording.id,
        conversation_id,
        question.chars().count()
    );
    desktop.set_voice_qa_ui(Some(VoiceQaUiState::submitting(
        recording.id,
        conversation_id,
    )));
    super::hotkey::notify_voice_qa_window_open(recording.gesture_id);
    let desktop_submit = desktop.clone();
    let epoch = recording.epoch;
    let recording_id = recording.id;
    tauri::async_runtime::spawn(async move {
        if desktop_submit.voice_qa_epoch() != epoch {
            return;
        }
        match desktop_submit
            .ports
            .submit_voice_qa(conversation_id, recording_id, question, epoch)
            .await
        {
            Ok(_turn_id) => {
                if desktop_submit.voice_qa_epoch() == epoch {
                    desktop_submit.set_voice_qa_ui(None);
                }
            }
            Err(error) => {
                if desktop_submit.voice_qa_epoch() == epoch
                    && error.code != BackendErrorCode::Cancelled
                {
                    let code = classify_backend_error_code(error.code, &error.message);
                    log::warn!(
                        "[voice-qa] submit failed recording_id={} conversation_id={} code={}",
                        recording_id,
                        conversation_id,
                        code
                    );
                    desktop_submit.set_voice_qa_ui(Some(VoiceQaUiState::error(
                        Some(recording_id),
                        Some(conversation_id),
                        code,
                        error.message,
                    )));
                }
            }
        }
    });
}

fn handle_voice_qa_failed(desktop: &Arc<Desktop>, recording: ActiveVoiceQa, reason: &str) {
    clear_voice_qa_owners(desktop, recording.id);
    desktop.suppress_capsule_for_recording(recording.id);
    if recording.cancelled.load(Ordering::Acquire) || desktop.voice_qa_epoch() != recording.epoch {
        super::hotkey::finish_voice_qa(Some(recording.gesture_id));
        return;
    }
    let error_code = classify_voice_qa_dictation_error(reason);
    log::warn!(
        "[voice-qa] dictation failed gesture_id={} recording_id={} code={}",
        recording.gesture_id,
        recording.id,
        error_code
    );
    desktop.ports.hide_voice_qa_capsule();
    desktop.set_voice_qa_ui(Some(VoiceQaUiState::error(
        Some(recording.id),
        recording.conversation_id,
        error_code,
        reason,
    )));
    let desktop_show = desktop.clone();
    let gesture_id = recording.gesture_id;
    let epoch = recording.epoch;
    tauri::async_runtime::spawn(async move {
        let _ = desktop_show.show_voice_qa_window(gesture_id, epoch).await;
    });
}

pub(crate) fn normalize_voice_qa_transcript(polished: &str, raw: &str) -> Option<String> {
    let trimmed = polished.trim();
    if !trimmed.is_empty() {
        return Some(trimmed.to_string());
    }
    let fallback = raw.trim();
    if !fallback.is_empty() {
        return Some(fallback.to_string());
    }
    None
}

pub(crate) fn classify_voice_qa_dictation_error(reason: &str) -> &'static str {
    let lower = reason.to_ascii_lowercase();
    if lower.contains("empty_transcript") || lower.contains("empty transcript") {
        "empty_transcript"
    } else if lower.contains("notconfigured") || lower.contains("not_configured") || lower.contains("missing") {
        "not_configured"
    } else if lower.contains("unauth") || lower.contains("401") || lower.contains("invalid api key") {
        "unauthorized"
    } else if lower.contains("429") || lower.contains("rate") {
        "rate_limited"
    } else if lower.contains("timeout") || lower.contains("timed out") {
        "timeout"
    } else if lower.contains("network") || lower.contains("connect") || lower.contains("offline") {
        "network"
    } else {
        "askAsrFailed"
    }
}

pub(crate) fn classify_backend_error_code(code: BackendErrorCode, message: &str) -> &'static str {
    let lower = message.to_ascii_lowercase();
    if lower.contains("askmodelnotconfigured") || lower.contains("not configured") {
        return "askModelNotConfigured";
    }
    if lower.contains("asksearchdisabled") {
        return "askSearchDisabled";
    }
    if lower.contains("401") || lower.contains("unauthorized") || lower.contains("invalid api key") {
        return "unauthorized";
    }
    if lower.contains("429") || lower.contains("rate limit") {
        return "rate_limited";
    }
    if lower.contains("timeout") || lower.contains("timed out") {
        return "timeout";
    }
    if lower.contains("network") || lower.contains("connection") || lower.contains("dns") {
        return "network";
    }
    if lower.contains("missing") || lower.contains("api key") {
        return "not_configured";
    }
    match code {
        BackendErrorCode::Busy => "busy",
        BackendErrorCode::PermissionDenied => "permission_denied",
        BackendErrorCode::InvalidArgument => "invalid_argument",
        BackendErrorCode::Provider => "askAsrFailed",
        _ => "ask-voice",
    }
}

impl Active {
    fn stop(&mut self, desktop: &Desktop) {
        if self.stopping || self.cancelled.load(Ordering::Acquire) {
            return;
        }
        self.stopping = true;
        if desktop.backend.snapshot().dictation.session_id == Some(self.id) {
            self.request_stop(desktop);
        }
    }

    fn request_stop(&mut self, desktop: &Desktop) {
        if self.stop_dispatched {
            return;
        }
        self.stop_dispatched = true;
        let backend = desktop.backend.clone();
        let id = self.id;
        tauri::async_runtime::spawn(async move {
            if backend.snapshot().dictation.session_id == Some(id) {
                let _ = backend.stop_dictation_session(id).await;
            }
        });
    }

    fn cancel(&self, desktop: &Desktop) {
        if self.cancelled.swap(true, Ordering::AcqRel) {
            return;
        }
        let backend = desktop.backend.clone();
        let id = self.id;
        tauri::async_runtime::spawn(async move {
            let _ = backend.cancel_dictation(Some(id)).await;
        });
    }
}

fn complete(desktop: &Desktop, active: &mut Option<Active>, completion: Completion) {
    let Some(recording) = active.take() else {
        return;
    };
    let current = !recording.cancelled.load(Ordering::Acquire)
        && recording.opening == desktop.invocation_epoch.load(Ordering::Acquire)
        && desktop.target_is_current(&recording.target);
    match completion {
        Completion::Transcribed(text) if current && !text.trim().is_empty() => {
            *desktop.voice_result.lock() = Some(Delivery {
                recording_id: recording.id,
                target: recording.target.clone(),
                text,
            });
            if let Some(delivery) = desktop.current_voice_delivery() {
                desktop.notify_voice(
                    "transcribed",
                    recording.id,
                    &recording.target,
                    Some(&delivery.text),
                );
            } else {
                desktop.voice_result.lock().take();
            }
        }
        Completion::Failed(stage) if current => {
            desktop.notify_voice("failed", recording.id, &recording.target, Some(stage));
        }
        _ => desktop.notify_voice("cancelled", recording.id, &recording.target, None),
    }
    desktop.voice.owner.lock().take();
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn voice_qa_transcript_normalization_trims_and_rejects_empty() {
        assert_eq!(
            normalize_voice_qa_transcript("  什么是 RAG？ \n", "fallback"),
            Some("什么是 RAG？".to_string())
        );
        assert_eq!(
            normalize_voice_qa_transcript("   ", "  请联网查今天的新闻  "),
            Some("请联网查今天的新闻".to_string())
        );
        assert_eq!(normalize_voice_qa_transcript("", ""), None);
        assert_eq!(normalize_voice_qa_transcript("  \t\n ", "   "), None);
    }

    #[test]
    fn voice_qa_error_classifiers_map_common_failure_categories() {
        assert_eq!(classify_voice_qa_dictation_error("empty_transcript"), "empty_transcript");
        assert_eq!(classify_voice_qa_dictation_error("NotConfigured"), "not_configured");
        assert_eq!(classify_voice_qa_dictation_error("HTTP 401 unauthorized"), "unauthorized");
        assert_eq!(classify_voice_qa_dictation_error("429 rate limited"), "rate_limited");
        assert_eq!(classify_voice_qa_dictation_error("request timed out"), "timeout");
        assert_eq!(classify_voice_qa_dictation_error("network unreachable"), "network");
        assert_eq!(classify_voice_qa_dictation_error("processing"), "askAsrFailed");

        assert_eq!(
            classify_backend_error_code(BackendErrorCode::Provider, "askModelNotConfigured"),
            "askModelNotConfigured"
        );
        assert_eq!(
            classify_backend_error_code(BackendErrorCode::Unsupported, "askSearchDisabled"),
            "askSearchDisabled"
        );
        assert_eq!(
            classify_backend_error_code(BackendErrorCode::Provider, "missing key"),
            "not_configured"
        );
    }
}
