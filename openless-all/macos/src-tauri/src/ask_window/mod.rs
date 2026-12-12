pub(crate) mod attachment_files;
pub(crate) mod capture;
pub(crate) use openless_tauri_shared::ask_window::browser_capture;
pub(crate) use openless_tauri_shared::ask_window::browser_context;
pub(crate) mod chat;
pub(crate) use openless_tauri_shared::ask_window::context;
mod context_native;
pub(crate) use openless_tauri_shared::ask_window::entry_settings;
pub(crate) mod hotkey;
use openless_tauri_shared::ask_window::session;

mod macos_window;
pub(crate) mod target;
#[path = "voice_macos.rs"]
pub(crate) mod voice;
use openless_tauri_shared::ask_window::voice_types;
use openless_tauri_shared::ask_window::wire;

use std::{
    collections::VecDeque,
    future::Future,
    pin::Pin,
    sync::{
        atomic::{AtomicBool, AtomicU64, Ordering},
        Arc,
    },
    time::{Duration, Instant},
};

use openless_core::{BackendError, BackendErrorCode, CapsulePayload, DictationHotkeyEdge, OpenLessBackend};
use parking_lot::Mutex;
use serde::Serialize;

use tauri::{
    webview::PageLoadEvent, AppHandle, Emitter, EventTarget, Manager, WebviewUrl, WebviewWindow,
    WebviewWindowBuilder, WindowEvent,
};

use capture::{Invocation, Trigger};

pub(crate) const LABEL: &str = "ask-anything";
pub(super) const UNAVAILABLE: &str = "Ask is unavailable in this build.";
const PAGE: &str = "ask-window/index.html";
const COMPOSER_WIDTH: f64 = 640.0;
const CONVERSATION_WIDTH: f64 = 800.0;
const COMPOSER_HEIGHT: f64 = 300.0;
const CONVERSATION_HEIGHT: f64 = 920.0;
const WINDOW_GAP: f64 = 12.0;
const COMPOSER_READY_TIMEOUT: Duration = Duration::from_secs(3);
static OPEN: tokio::sync::Mutex<()> = tokio::sync::Mutex::const_new(());

pub(crate) type Task<T> = Pin<Box<dyn Future<Output = T> + Send + 'static>>;

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize)]
#[serde(rename_all = "camelCase")]
pub(crate) enum VoiceQaUiPhase {
    Idle,
    Recognizing,
    Submitting,
    Error,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
#[serde(rename_all = "camelCase")]
pub(crate) struct VoiceQaUiState {
    pub(crate) phase: VoiceQaUiPhase,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub(crate) recording_id: Option<String>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub(crate) conversation_id: Option<String>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub(crate) error_code: Option<String>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub(crate) error_message: Option<String>,
}

impl VoiceQaUiState {
    pub(crate) fn idle() -> Self {
        Self {
            phase: VoiceQaUiPhase::Idle,
            recording_id: None,
            conversation_id: None,
            error_code: None,
            error_message: None,
        }
    }

    pub(crate) fn recognizing(
        recording_id: openless_core::SessionId,
        conversation_id: Option<uuid::Uuid>,
    ) -> Self {
        Self {
            phase: VoiceQaUiPhase::Recognizing,
            recording_id: Some(recording_id.to_string()),
            conversation_id: conversation_id.map(|id| id.to_string()),
            error_code: None,
            error_message: None,
        }
    }

    pub(crate) fn submitting(
        recording_id: openless_core::SessionId,
        conversation_id: uuid::Uuid,
    ) -> Self {
        Self {
            phase: VoiceQaUiPhase::Submitting,
            recording_id: Some(recording_id.to_string()),
            conversation_id: Some(conversation_id.to_string()),
            error_code: None,
            error_message: None,
        }
    }

    pub(crate) fn error(
        recording_id: Option<openless_core::SessionId>,
        conversation_id: Option<uuid::Uuid>,
        error_code: impl Into<String>,
        error_message: impl Into<String>,
    ) -> Self {
        Self {
            phase: VoiceQaUiPhase::Error,
            recording_id: recording_id.map(|id| id.to_string()),
            conversation_id: conversation_id.map(|id| id.to_string()),
            error_code: Some(error_code.into()),
            error_message: Some(error_message.into()),
        }
    }
}

pub(crate) trait Integration: Send + Sync {
    fn prepare_open(&self, invocation: Invocation, generation: u64) -> Task<Result<(), String>>;
    fn auto_voice_on_open(&self) -> bool {
        true
    }
    fn private_session(&self) -> bool {
        false
    }
    fn revoke_requests(&self) {}
    fn prepare_voice_qa_start(&self) {}
    fn open_voice_qa_conversation(&self) -> Result<uuid::Uuid, String> {
        Err("Voice Q&A conversation host unavailable.".into())
    }
    fn submit_voice_qa(
        &self,
        _conversation_id: uuid::Uuid,
        _recording_id: openless_core::SessionId,
        _question: String,
        _epoch: u64,
    ) -> Task<Result<uuid::Uuid, BackendError>> {
        Box::pin(async {
            Err(BackendError::new(
                BackendErrorCode::Unsupported,
                "Voice Q&A submission host unavailable.",
            ))
        })
    }
    fn hide_voice_qa_capsule(&self) {}
    fn ordinary_dictation_edge(
        &self,
        edge: DictationHotkeyEdge,
        fn_commit: Option<hotkey::FnCommit>,
    ) -> Task<()>;
    fn ordinary_dictation_is_active(&self) -> bool;
    fn capsule(&self, frame: CapsulePayload);
}

pub(crate) struct Desktop {
    app: AppHandle,
    ports: Arc<dyn Integration>,
    backend: Arc<OpenLessBackend>,
    focused: AtomicBool,
    invocation_epoch: AtomicU64,
    pending_open: AtomicU64,
    external_target_epoch: AtomicU64,
    voice_qa_epoch: AtomicU64,

    current_conversation: Mutex<Option<String>>,
    expanded: AtomicBool,
    placement: Mutex<Option<Placement>>,
    composer: Mutex<ComposerFocus>,
    voice_result: Mutex<Option<voice::Delivery>>,
    voice_qa_ui: Mutex<Option<VoiceQaUiState>>,
    submitted_voice_recordings: Mutex<VecDeque<openless_core::SessionId>>,
    suppressed_capsule_recordings: Mutex<VecDeque<openless_core::SessionId>>,
    recent_recordings: Mutex<VecDeque<openless_core::SessionId>>,
    voice: voice::Controller,
}

#[derive(Default)]
struct ComposerFocus {
    epoch: u64,
    request: u64,
    auto_voice: Option<AutoVoice>,
    target: Option<voice::Target>,
}

struct AutoVoice {
    request: u64,
    queued: bool,
    expires_at: Instant,
}

impl ComposerFocus {
    fn request_focus(&mut self, chord: Option<bool>, recording: bool) {
        self.expire_autostart();
        if chord.is_some() && self.auto_voice.is_some() {
            return;
        }
        self.request += 1;
        self.auto_voice = (chord == Some(true) && !recording).then_some(AutoVoice {
            request: self.request,
            queued: false,
            expires_at: Instant::now() + COMPOSER_READY_TIMEOUT,
        });
    }

    fn acknowledge(&mut self, epoch: u64, request: u64, editor: voice::Editor) -> Option<bool> {
        self.expire_autostart();
        if self.epoch != epoch
            || self.request != request
            || self.target.as_ref().is_some_and(|previous| {
                editor.mount_id != previous.editor.mount_id
                    || editor.editor_id != previous.editor.editor_id
                    || editor.revision < previous.editor.revision
                    || (editor.revision == previous.editor.revision && editor != previous.editor)
            })
        {
            return None;
        }
        let start = self
            .auto_voice
            .as_mut()
            .filter(|pending| !pending.queued && editor.editable)
            .is_some_and(|pending| {
                pending.queued = true;
                true
            });
        self.target = Some(voice::Target {
            focus_epoch: epoch,
            editor,
        });
        Some(start)
    }

    fn invalidate(&mut self) {
        self.epoch += 1;
        self.target = None;
        self.auto_voice = None;
    }

    fn expire_autostart(&mut self) {
        if self
            .auto_voice
            .as_ref()
            .is_some_and(|pending| pending.expires_at <= Instant::now())
        {
            self.auto_voice = None;
        }
    }
}

impl Desktop {
    pub(crate) fn install(
        app: AppHandle,
        backend: Arc<OpenLessBackend>,
        ports: Arc<dyn Integration>,
    ) -> Arc<Self> {
        let desktop = Arc::new(Self {
            app,
            ports,
            backend,
            focused: AtomicBool::new(false),
            invocation_epoch: AtomicU64::new(0),
            pending_open: Default::default(),
            external_target_epoch: AtomicU64::new(0),
            voice_qa_epoch: AtomicU64::new(0),

            current_conversation: Mutex::new(None),
            expanded: AtomicBool::new(false),
            placement: Mutex::new(None),
            composer: Mutex::new(ComposerFocus::default()),
            voice_result: Mutex::new(None),
            voice_qa_ui: Mutex::new(None),
            submitted_voice_recordings: Mutex::new(VecDeque::new()),
            suppressed_capsule_recordings: Mutex::new(VecDeque::new()),
            recent_recordings: Mutex::new(VecDeque::new()),
            voice: voice::Controller::new(),
        });
        if crate::build_identity::ask_anything_available() {
            desktop.voice.listen(Arc::downgrade(&desktop));
        }

        macos_window::observe_spaces();
        // The controller also arbitrates ordinary dictation shortcuts.
        hotkey::install(Arc::downgrade(&desktop));
        desktop
    }

    pub(crate) fn set_conversation(&self, conversation_id: Option<String>) {
        {
            let mut current = self.current_conversation.lock();
            if *current == conversation_id {
                return;
            }
            *current = conversation_id.clone();
            self.revoke_target();
        }
        let (focus_epoch, focus_request) = self.composer_focus();
        let _ = self.app.emit_to(
            EventTarget::webview_window(LABEL),
            "ask:window",
            serde_json::json!({
                "type": "sessionChanged", "conversationId": conversation_id,
                "focusEpoch": focus_epoch, "focusRequest": focus_request
            }),
        );
    }

    pub(crate) fn composer_focus(&self) -> (u64, u64) {
        let composer = self.composer.lock();
        (composer.epoch, composer.request)
    }

    pub(crate) fn update_composer(
        &self,
        focus_epoch: u64,
        focus_request: u64,
        editor: voice::Editor,
    ) -> bool {
        let conversation = self.current_conversation.lock();
        if conversation.as_ref() != Some(&editor.conversation_id) || !self.is_focused() {
            return false;
        }
        let mut composer = self.composer.lock();
        let Some(start) = composer.acknowledge(focus_epoch, focus_request, editor) else {
            return false;
        };
        if start {
            self.voice
                .autostart(focus_request, composer.target.clone().unwrap());
        }
        self.voice.revalidate();
        true
    }

    fn current_voice_delivery(&self) -> Option<voice::Delivery> {
        let delivery = self.voice_result.lock().clone()?;
        self.target_is_current(&delivery.target).then_some(delivery)
    }

    pub(crate) fn acknowledge_voice_delivery(
        &self,
        recording_id: openless_core::SessionId,
    ) -> bool {
        let delivery = {
            let mut pending = self.voice_result.lock();
            if !pending
                .as_ref()
                .is_some_and(|item| item.recording_id == recording_id)
            {
                return false;
            }
            pending.take().unwrap()
        };
        self.target_is_current(&delivery.target)
    }

    pub(crate) fn owns_capsule(&self) -> bool {
        false
    }

    pub(crate) fn capsule_stop(&self, recording_id: &str) -> bool {
        self.voice.capsule_action(recording_id, false)
    }

    pub(crate) fn capsule_cancel(&self, recording_id: &str) -> bool {
        self.voice.capsule_action(recording_id, true)
    }

    pub(crate) fn recognizes_capsule(&self, recording_id: &str) -> bool {
        if self.voice.recognizes_voice_qa_recording(recording_id) {
            return true;
        }
        let Ok(uuid) = uuid::Uuid::parse_str(recording_id) else {
            return false;
        };
        let id = openless_core::SessionId::from_uuid(uuid);
        self.recent_recordings.lock().contains(&id)
    }

    pub(super) fn suppress_capsule_for_recording(&self, id: openless_core::SessionId) {
        let mut suppressed = self.suppressed_capsule_recordings.lock();
        if !suppressed.contains(&id) {
            suppressed.push_back(id);
            if suppressed.len() > 16 {
                suppressed.pop_front();
            }
        }
    }

    pub(crate) fn capsule_is_suppressed(&self, recording_id: &str) -> bool {
        let Ok(uuid) = uuid::Uuid::parse_str(recording_id) else {
            return false;
        };
        let id = openless_core::SessionId::from_uuid(uuid);
        self.suppressed_capsule_recordings.lock().contains(&id)
    }

    pub(super) fn voice_qa_epoch(&self) -> u64 {
        self.voice_qa_epoch.load(Ordering::Acquire)
    }

    pub(super) fn bump_voice_qa_epoch(&self) -> u64 {
        self.voice_qa_epoch.fetch_add(1, Ordering::AcqRel) + 1
    }

    pub(super) fn claim_voice_qa_submission(&self, id: openless_core::SessionId) -> bool {
        claim_unique_recording(&mut self.submitted_voice_recordings.lock(), id)
    }

    pub(crate) fn voice_qa_ui_state(&self) -> Option<VoiceQaUiState> {
        self.voice_qa_ui.lock().clone()
    }

    pub(super) fn set_voice_qa_ui(&self, state: Option<VoiceQaUiState>) {
        *self.voice_qa_ui.lock() = state.clone();
        let payload = state.unwrap_or_else(VoiceQaUiState::idle);
        let _ = self.app.emit_to(
            EventTarget::webview_window(LABEL),
            "ask:window",
            serde_json::json!({
                "type": "voiceQaState",
                "voiceQa": payload,
            }),
        );
    }

    pub(super) fn set_conversation_for_voice_qa(&self, conversation_id: Option<String>) {
        {
            let mut current = self.current_conversation.lock();
            if *current == conversation_id {
                return;
            }
            *current = conversation_id.clone();
            self.composer.lock().invalidate();
            self.voice_result.lock().take();
        }
        let (focus_epoch, focus_request) = self.composer_focus();
        let _ = self.app.emit_to(
            EventTarget::webview_window(LABEL),
            "ask:window",
            serde_json::json!({
                "type": "sessionChanged",
                "conversationId": conversation_id,
                "focusEpoch": focus_epoch,
                "focusRequest": focus_request,
            }),
        );
    }

    pub(super) fn hide_for_new_voice_qa(&self) {
        self.invocation_epoch.fetch_add(1, Ordering::AcqRel);
        self.pending_open.store(0, Ordering::Release);
        self.external_target_epoch.store(0, Ordering::Release);
        self.set_voice_qa_ui(None);
        let app = self.app.clone();
        let _ = self.app.run_on_main_thread(move || {
            if let Some(window) = app.get_webview_window(LABEL) {
                if window.is_visible().unwrap_or(false) {
                    let _ = window.hide();
                }
            }
        });
        self.expanded.store(false, Ordering::Release);
        self.focused.store(false, Ordering::Release);
        self.composer.lock().invalidate();
        self.voice_result.lock().take();
        let _ = self.app.emit_to(
            EventTarget::webview_window(LABEL),
            "ask:window",
            serde_json::json!({"type":"hidden"}),
        );
    }

    pub(super) async fn show_voice_qa_window(
        self: &Arc<Self>,
        gesture_id: u64,
        epoch: u64,
    ) -> Result<(), String> {
        if !crate::build_identity::ask_anything_available() {
            return Err(UNAVAILABLE.into());
        }
        let _opening = OPEN.lock().await;
        if self.voice_qa_epoch() != epoch {
            return Ok(());
        }
        self.external_target_epoch.store(0, Ordering::Release);
        self.expanded.store(false, Ordering::Release);
        let placement = Placement::at_cursor(&self.app);
        let window = ensure_window(&self.app, self)?;
        let desktop = self.clone();
        on_ui_thread(window, move |window| {
            if desktop.voice_qa_epoch() != epoch {
                return Ok(());
            }
            *desktop.placement.lock() = Some(placement.clone());
            placement.position(&window, false)?;
            desktop.composer.lock().request_focus(None, false);
            if !desktop.is_focused() {
                focus_composer(&window)?;
            }
            hotkey::notify_voice_qa_window_open(gesture_id);
            desktop.notify_frontend("ask-window:shown");
            if let Some(state) = desktop.voice_qa_ui_state() {
                let _ = desktop.app.emit_to(
                    EventTarget::webview_window(LABEL),
                    "ask:window",
                    serde_json::json!({
                        "type": "voiceQaState",
                        "voiceQa": state,
                    }),
                );
            }
            Ok(())
        })
        .await
    }

    pub(super) fn dismiss_voice_qa_window(&self) {
        self.bump_voice_qa_epoch();
        self.voice.voice_qa_cancel(None);
        self.ports.revoke_requests();
        self.ports.hide_voice_qa_capsule();
        self.set_voice_qa_ui(None);
        let app = self.app.clone();
        let _ = self.app.run_on_main_thread(move || {
            if let (Some(window), Some(desktop)) = (
                app.get_webview_window(LABEL),
                app.try_state::<Arc<Desktop>>(),
            ) {
                let _ = desktop.hide(&window);
            }
        });
    }

    fn remember_recording(&self, id: openless_core::SessionId) {
        let mut recent = self.recent_recordings.lock();
        recent.push_back(id);
        if recent.len() > 8 {
            recent.pop_front();
        }
    }

    pub(crate) fn cancel_active_voice(&self) -> bool {
        let pending = self.composer.lock().auto_voice.take().is_some();
        let delivery = self.voice_result.lock().take().is_some();
        if self.voice.owner().is_some() {
            self.voice.cancel();
            true
        } else {
            pending || delivery
        }
    }

    pub(crate) fn shutdown(&self) {
        hotkey::set_suspended(true);
        self.bump_voice_qa_epoch();
        self.voice.voice_qa_cancel(None);
        self.set_voice_qa_ui(None);
        hotkey::finish_voice_qa(None);
        self.invocation_epoch.fetch_add(1, Ordering::AcqRel);
        self.pending_open.store(0, Ordering::Release);
        self.external_target_epoch.store(0, Ordering::Release);
        self.mark_unfocused();
    }

    pub(crate) fn is_focused(&self) -> bool {
        self.is_native_target(capture::foreground().as_ref())
    }

    fn is_native_target(&self, foreground: Option<&capture::Foreground>) -> bool {
        crate::build_identity::ask_anything_available()
            && self.focused.load(Ordering::Acquire)
            && foreground.is_some_and(|foreground| {
                if foreground.pid != std::process::id() {
                    return false;
                }

                true
            })
    }

    fn target_at_press(&self) -> Option<voice::Target> {
        self.composer.lock().target.clone()
    }

    fn target_is_current(&self, target: &voice::Target) -> bool {
        self.is_focused()
            && self
                .composer
                .lock()
                .target
                .as_ref()
                .is_some_and(|current| target.matches(current))
    }

    fn autostart_is_pending(&self, request: u64) -> bool {
        let mut composer = self.composer.lock();
        composer.expire_autostart();
        composer
            .auto_voice
            .as_ref()
            .is_some_and(|pending| pending.request == request && pending.queued)
    }

    fn complete_autostart(&self, request: u64) {
        let mut composer = self.composer.lock();
        if composer
            .auto_voice
            .as_ref()
            .is_some_and(|pending| pending.request == request)
        {
            composer.auto_voice = None;
        }
    }

    fn voice_is_pending(&self) -> bool {
        let mut composer = self.composer.lock();
        composer.expire_autostart();
        composer.auto_voice.is_some() || self.voice.owner().is_some()
    }

    fn revoke_target(&self) {
        self.composer.lock().invalidate();
        self.voice_result.lock().take();
        self.voice.cancel();
    }

    fn mark_unfocused(&self) {
        self.focused.store(false, Ordering::Release);
        self.revoke_target();
    }

    fn notify_frontend(&self, event: &str) {
        let payload = match event {
            "ask-window:shown" => {
                let (focus_epoch, focus_request) = self.composer_focus();
                serde_json::json!({
                    "type": "activated", "focusEpoch": focus_epoch, "focusRequest": focus_request
                })
            }

            _ => return,
        };
        let _ = self
            .app
            .emit_to(EventTarget::webview_window(LABEL), "ask:window", payload);
    }

    pub(crate) fn hide(&self, window: &WebviewWindow) -> Result<(), String> {
        if window.label() != LABEL {
            return Err("Not an Ask window.".into());
        }
        self.bump_voice_qa_epoch();
        self.voice.voice_qa_cancel(None);
        self.set_voice_qa_ui(None);
        hotkey::finish_voice_qa(None);
        self.invocation_epoch.fetch_add(1, Ordering::AcqRel);
        self.pending_open.store(0, Ordering::Release);
        self.external_target_epoch.store(0, Ordering::Release);
        self.ports.revoke_requests();
        let hidden = window.hide().map_err(|error| error.to_string());
        if self
            .app
            .try_state::<Arc<chat::AskHost>>()
            .is_some_and(|host| host.clear_on_hide())
        {
            self.set_conversation(None);
        }
        hidden?;
        self.expanded.store(false, Ordering::Release);
        self.mark_unfocused();
        let _ = self.app.emit_to(
            EventTarget::webview_window(LABEL),
            "ask:window",
            serde_json::json!({"type":"hidden"}),
        );
        Ok(())
    }

    pub(super) fn on_voice_qa_gesture(&self, action: hotkey::VoiceQaGestureAction) {
        match action {
            hotkey::VoiceQaGestureAction::Start { gesture_id } => {
                self.voice.voice_qa_start(gesture_id);
            }
            hotkey::VoiceQaGestureAction::StopAndSubmit { gesture_id } => {
                self.voice.voice_qa_stop_and_submit(gesture_id);
            }
            hotkey::VoiceQaGestureAction::Cancel { gesture_id } => {
                self.voice.voice_qa_cancel(Some(gesture_id));
            }
            hotkey::VoiceQaGestureAction::Dismiss { .. } => {
                self.dismiss_voice_qa_window();
            }
        }
    }

    pub(crate) fn voice_qa_is_active(&self) -> bool {
        hotkey::voice_qa_is_active() || self.voice.voice_qa_is_active()
    }

    fn dismiss_composer_from_escape(self: &Arc<Self>) {
        let focus = self.composer_focus();
        self.cancel_active_voice();
        let desktop = self.clone();
        let _ = self.app.run_on_main_thread(move || {
            if desktop.composer_focus() == focus && desktop.is_focused() {
                if let Some(window) = desktop.app.get_webview_window(LABEL) {
                    let _ = desktop.hide(&window);
                }
            }
        });
    }

    fn notify_voice(
        &self,
        event: &str,
        recording_id: openless_core::SessionId,
        target: &voice::Target,
        text: Option<&str>,
    ) {
        let mut payload = serde_json::json!({
            "type": event,
            "recordingId": recording_id,
            "conversationId": target.editor.conversation_id,
            "focusEpoch": target.focus_epoch,
            "mountId": target.editor.mount_id,
            "editorId": target.editor.editor_id,
            "revision": target.editor.revision,
            "selectionStart": target.editor.selection_start,
            "selectionEnd": target.editor.selection_end
        });
        if let Some(text) = text {
            payload[if event == "failed" { "stage" } else { "text" }] = serde_json::json!(text);
        }
        let _ = self
            .app
            .emit_to(EventTarget::webview_window(LABEL), "ask:voice", payload);
    }

    fn on_window_event(self: &Arc<Self>, event: &WindowEvent) {
        match event {
            WindowEvent::Focused(true) => {
                self.focused.store(true, Ordering::Release);
                self.notify_frontend("ask-window:shown");
            }
            WindowEvent::Focused(false) | WindowEvent::Destroyed => self.mark_unfocused(),
            _ => {}
        }
    }

    pub(crate) async fn open(self: &Arc<Self>) -> Result<(), String> {
        if !crate::build_identity::ask_anything_available() {
            return Err(UNAVAILABLE.into());
        }
        let foreground = capture::foreground();
        let trigger = (!self.is_native_target(foreground.as_ref()))
            .then(|| Trigger::at_key_event(foreground));
        self.open_with(trigger, None, self.begin_open()).await
    }

    fn begin_open(&self) -> u64 {
        let generation = self.invocation_epoch.fetch_add(1, Ordering::AcqRel) + 1;
        self.pending_open.fetch_max(generation, Ordering::AcqRel);
        self.external_target_epoch.store(0, Ordering::Release);
        self.ports.revoke_requests();
        generation
    }

    pub(super) fn opening(&self) -> bool {
        self.pending_open.load(Ordering::Acquire) != 0
    }

    fn cancel_pending_open(&self) {
        let pending = self.pending_open.swap(0, Ordering::AcqRel);
        if pending != 0 {
            let _ = self.invocation_epoch.compare_exchange(
                pending,
                pending + 1,
                Ordering::AcqRel,
                Ordering::Acquire,
            );
        }
    }

    pub(crate) fn external_target_generation(&self) -> Option<u64> {
        Some(self.external_target_epoch.load(Ordering::Acquire)).filter(|epoch| *epoch != 0)
    }

    fn recover_after_write(self: &Arc<Self>, generation: u64, proof: target::FocusRecovery) {
        let desktop = self.clone();
        let _ = self.app.run_on_main_thread(move || {
            if desktop.external_target_generation() != Some(generation)
                || desktop.opening()
                || !proof.is_current()
            {
                return;
            }
            if let Some(window) = desktop
                .app
                .get_webview_window(LABEL)
                .filter(|window| window.is_visible().unwrap_or(false))
            {
                let _ = focus_composer(&window);
            }
        });
    }

    fn warm_dictation(&self) {
        let backend = self.backend.clone();
        tauri::async_runtime::spawn(async move {
            backend.warm_dictation_provider().await;
        });
    }

    async fn open_with(
        self: &Arc<Self>,
        trigger: Option<Trigger>,
        chord: Option<bool>,
        generation: u64,
    ) -> Result<(), String> {
        let _pending = PendingOpen(&self.pending_open, generation);
        if !crate::build_identity::ask_anything_available() {
            return Err(UNAVAILABLE.into());
        }
        let _opening = OPEN.lock().await;
        let is_latest = || self.invocation_epoch.load(Ordering::Acquire) == generation;
        if !is_latest() || (chord.is_some() && trigger.is_none() && !self.is_focused()) {
            return Ok(());
        }

        let placement = trigger
            .as_ref()
            .map(|trigger| Placement(trigger.screen))
            .or_else(|| {
                self.placement
                    .lock()
                    .is_none()
                    .then(|| Placement::at_cursor(&self.app))
            });
        let original_foreground = trigger
            .as_ref()
            .and_then(|trigger| trigger.foreground.as_ref().map(|app| app.pid));
        let reset = chord.is_some() || trigger.is_some() || self.ports.private_session();
        if reset {
            self.expanded.store(false, Ordering::Release);
        }
        if trigger.is_some() || reset {
            self.external_target_epoch
                .store(generation, Ordering::Release);
            let invocation = if let Some(trigger) = trigger {
                let captured_at = trigger.captured_at;
                let captured_pid = trigger.foreground.as_ref().map(|app| app.pid);
                match tokio::time::timeout(
                    Duration::from_millis(450),
                    tauri::async_runtime::spawn_blocking(move || trigger.read()),
                )
                .await
                {
                    Ok(Ok(invocation)) => invocation,
                    _ => {
                        let mut invocation = Invocation::empty(captured_at);
                        invocation.foreground_pid =
                            captured_pid.filter(|pid| *pid != std::process::id());
                        invocation
                    }
                }
            } else {
                Invocation::empty(chrono::Utc::now())
            };
            if !is_latest() {
                return Ok(());
            }
            self.ports.prepare_open(invocation, generation).await?;
        }
        if !is_latest() {
            return Ok(());
        }
        let chord = chord.map(|start| start && self.ports.auto_voice_on_open());
        let window = ensure_window(&self.app, self)?;
        let desktop = self.clone();
        on_ui_thread(window, move |window| {
            if desktop.invocation_epoch.load(Ordering::Acquire) != generation {
                return Ok(());
            }

            if placement
                .as_ref()
                .is_some_and(|place| !place.0.is_current())
            {
                desktop.external_target_epoch.store(0, Ordering::Release);
                return Ok(());
            }
            if original_foreground.is_some_and(|pid| {
                capture::foreground().map(|foreground| foreground.pid) != Some(pid)
            }) {
                desktop.external_target_epoch.store(0, Ordering::Release);
                return Ok(());
            }
            let was_visible = window.is_visible().map_err(|error| error.to_string())?;
            if let Some(placement) = placement {
                *desktop.placement.lock() = Some(placement);
            }
            if reset || !was_visible || !desktop.is_focused() {
                let placement = desktop.placement.lock().clone().unwrap_or_default();
                placement.position(&window, desktop.expanded.load(Ordering::Acquire))?;
            }
            desktop
                .composer
                .lock()
                .request_focus(chord, desktop.voice.owner().is_some());
            if !desktop.is_focused() {
                if let Err(error) = focus_composer(&window) {
                    desktop.composer.lock().auto_voice = None;
                    return Err(error);
                }
            }
            desktop.notify_frontend("ask-window:shown");
            if chord.is_some() {
                desktop.backend.retain_dictation_warmth();
            }
            Ok(())
        })
        .await
    }

    pub(crate) async fn expand_chat(
        self: &Arc<Self>,
        window: WebviewWindow,
        conversation_id: uuid::Uuid,
    ) -> Result<(), String> {
        let conversation_id = conversation_id.to_string();
        let generation = self.invocation_epoch.load(Ordering::Acquire);
        let desktop = self.clone();
        on_ui_thread(window, move |window| {
            if desktop.invocation_epoch.load(Ordering::Acquire) != generation
                || desktop.current_conversation.lock().as_ref() != Some(&conversation_id)
                || !window.is_visible().map_err(|error| error.to_string())?
            {
                return Err("Ask is no longer shown for this request.".into());
            }
            if desktop.expanded.load(Ordering::Acquire) {
                return Ok(());
            }
            desktop
                .placement
                .lock()
                .clone()
                .unwrap_or_default()
                .position(&window, true)?;
            desktop.expanded.store(true, Ordering::Release);
            Ok(())
        })
        .await
    }

    pub(crate) async fn resize_window(
        self: &Arc<Self>,
        window: WebviewWindow,
        height: f64,
    ) -> Result<(), String> {
        if !height.is_finite() {
            return Ok(());
        }
        let generation = self.invocation_epoch.load(Ordering::Acquire);
        let desktop = self.clone();
        on_ui_thread(window, move |window| {
            if desktop.invocation_epoch.load(Ordering::Acquire) != generation
                || !window.is_visible().map_err(|error| error.to_string())?
            {
                return Ok(());
            }
            let expanded = desktop.expanded.load(Ordering::Acquire);
            desktop
                .placement
                .lock()
                .clone()
                .unwrap_or_default()
                .position_with_height(&window, Some(height), expanded)?;
            Ok(())
        })
        .await
    }
}

struct PendingOpen<'a>(&'a AtomicU64, u64);

impl Drop for PendingOpen<'_> {
    fn drop(&mut self) {
        let _ = self
            .0
            .compare_exchange(self.1, 0, Ordering::AcqRel, Ordering::Acquire);
    }
}

#[derive(Clone, Default)]
struct Placement(macos_window::ScreenPoint);

impl Placement {
    fn at_cursor(_app: &AppHandle) -> Self {
        Self(macos_window::ScreenPoint::capture())
    }

    fn position(&self, window: &WebviewWindow, expanded: bool) -> Result<(), String> {
        macos_window::position(window, self.0, expanded)
    }

    fn position_with_height(
        &self,
        window: &WebviewWindow,
        target_height: Option<f64>,
        expanded: bool,
    ) -> Result<(), String> {
        macos_window::position_with_height(window, self.0, target_height, expanded)
    }
}

pub(crate) fn active_space_epoch() -> u64 {
    macos_window::space_epoch()
}

pub(crate) fn foreground_pid() -> Option<u32> {
    capture::foreground().map(|app| app.pid)
}

fn ensure_window(app: &AppHandle, desktop: &Arc<Desktop>) -> Result<WebviewWindow, String> {
    if let Some(window) = app.get_webview_window(LABEL) {
        return Ok(window);
    }
    let page_owner = Arc::downgrade(desktop);
    let window = WebviewWindowBuilder::new(app, LABEL, WebviewUrl::App(PAGE.into()))
        .title("OpenLess — Ask Anything")
        .inner_size(COMPOSER_WIDTH, COMPOSER_HEIGHT)
        .decorations(false)
        .transparent(true)
        .shadow(false)
        .resizable(false)
        .disable_drag_drop_handler()
        .center()
        .visible(false)
        .focused(false)
        .on_page_load(move |_window, payload| {
            if payload.event() == PageLoadEvent::Started {
                if let Some(desktop) = page_owner.upgrade() {
                    let has_editor = desktop.composer.lock().target.is_some();
                    if has_editor {
                        desktop.revoke_target();
                    }
                }
            }
        })
        .build()
        .map_err(|error| error.to_string())?;

    let desktop = Arc::downgrade(desktop);
    let handle = window.clone();
    window.on_window_event(move |event| {
        let desktop = desktop.upgrade();
        if let WindowEvent::CloseRequested { api, .. } = event {
            api.prevent_close();
            if let Some(desktop) = desktop.as_ref() {
                let _ = desktop.hide(&handle);
            } else {
                let _ = handle.hide();
            }
            return;
        }
        if let Some(desktop) = desktop {
            desktop.on_window_event(event);
        }
    });
    Ok(window)
}

async fn on_ui_thread(
    window: WebviewWindow,
    action: impl FnOnce(WebviewWindow) -> Result<(), String> + Send + 'static,
) -> Result<(), String> {
    let (tx, rx) = tokio::sync::oneshot::channel();
    let target = window.clone();
    window
        .run_on_main_thread(move || {
            let _ = tx.send(action(target));
        })
        .map_err(|error| error.to_string())?;
    rx.await.map_err(|error| error.to_string())?
}

fn focus_composer(window: &WebviewWindow) -> Result<(), String> {
    return macos_window::focus(window);
}

#[tauri::command]
pub async fn ask_window_open(window: WebviewWindow) -> Result<(), String> {
    if window.label() != "main" {
        return Err("Ask can only be opened from the main window or its shortcut.".into());
    }
    let desktop = window
        .try_state::<Arc<Desktop>>()
        .ok_or("Ask Desktop is not initialized")?;
    desktop.open().await
}

fn claim_unique_recording(
    submitted: &mut VecDeque<openless_core::SessionId>,
    id: openless_core::SessionId,
) -> bool {
    if submitted.contains(&id) {
        return false;
    }
    submitted.push_back(id);
    if submitted.len() > 32 {
        submitted.pop_front();
    }
    true
}

#[cfg(test)]
mod tests {
    use super::*;

    fn editor(revision: u64, editable: bool) -> voice::Editor {
        voice::Editor {
            conversation_id: "conversation".into(),
            mount_id: "mount".into(),
            editor_id: "editor".into(),
            revision,
            editable,
            selection_start: 2,
            selection_end: 2,
        }
    }

    #[test]
    fn only_a_current_editable_chord_ack_arms_the_capsule_once() {
        let mut composer = ComposerFocus::default();
        composer.request_focus(Some(true), false);
        let epoch = composer.epoch;
        let request = composer.request;
        assert_eq!(
            composer.acknowledge(epoch, request - 1, editor(1, true)),
            None
        );
        assert_eq!(
            composer.acknowledge(epoch, request, editor(1, false)),
            Some(false)
        );
        composer.request_focus(Some(false), false);
        assert_eq!(composer.request, request);
        assert_eq!(
            composer.acknowledge(epoch, request, editor(2, true)),
            Some(true)
        );
        assert_eq!(
            composer.acknowledge(epoch, request, editor(2, true)),
            Some(false)
        );
        composer.invalidate();
        assert_eq!(composer.acknowledge(epoch, request, editor(3, true)), None);
    }

    #[test]
    fn menu_disabled_setting_and_active_capsule_can_only_refocus() {
        for (chord, recording) in [(None, false), (Some(false), false), (Some(true), true)] {
            let mut composer = ComposerFocus::default();
            composer.request_focus(chord, recording);
            assert!(composer.auto_voice.is_none());
            assert_eq!(
                composer.acknowledge(composer.epoch, composer.request, editor(1, true)),
                Some(false)
            );
        }
    }

    #[test]
    fn expired_focus_ack_cannot_start_a_recording() {
        let mut composer = ComposerFocus::default();
        composer.request_focus(Some(true), false);
        composer.auto_voice.as_mut().unwrap().expires_at = Instant::now();
        assert_eq!(
            composer.acknowledge(composer.epoch, composer.request, editor(1, true)),
            Some(false)
        );
    }

    #[test]
    fn voice_qa_submission_guard_allows_each_recording_id_only_once() {
        let mut submitted = VecDeque::new();
        let first = openless_core::SessionId::new();
        let second = openless_core::SessionId::new();
        assert!(claim_unique_recording(&mut submitted, first));
        assert!(!claim_unique_recording(&mut submitted, first));
        assert!(claim_unique_recording(&mut submitted, second));
        assert!(!claim_unique_recording(&mut submitted, second));
    }

    #[test]
    fn voice_qa_ui_state_serializes_matching_frontend_camel_case_contract() {
        let rec = openless_core::SessionId::new();
        let conv = uuid::Uuid::new_v4();
        let recognizing = serde_json::to_value(VoiceQaUiState::recognizing(rec, Some(conv)))
            .expect("serialize recognizing");
        assert_eq!(recognizing["phase"], "recognizing");
        assert_eq!(recognizing["recordingId"], rec.to_string());
        assert_eq!(recognizing["conversationId"], conv.to_string());
        assert!(recognizing.get("errorCode").is_none());

        let err = serde_json::to_value(VoiceQaUiState::error(
            Some(rec),
            Some(conv),
            "empty_transcript",
            "No speech detected.",
        ))
        .expect("serialize error");
        assert_eq!(err["phase"], "error");
        assert_eq!(err["errorCode"], "empty_transcript");
        assert_eq!(err["errorMessage"], "No speech detected.");
    }
}
