//! Standalone Ask owns voice input independently of dictation. Native focus,
//! editor revision, physical presses and result acknowledgements are fenced.
use super::*;
use openless_core::{
    api::ask_voice_capture::{Capture, Progress, Reservation},
    shared_types::HotkeyMode,
    DictationHotkeyEdge, SessionId,
};
use std::{
    collections::HashSet,
    time::{Duration, Instant},
};
#[path = "../../../../app/crates/openless-tauri-shared/src/ask_window/voice_types.rs"]
mod voice_types;
use voice_types::{Delivery, Editor, Target};
#[cfg(test)]
mod tests;
#[cfg(test)]
mod voice_tests;

const FOCUS_LEASE: Duration = Duration::from_secs(2);
#[derive(Default)]
struct State {
    visible: bool,
    focused: bool,
    native_sequence: u64,
    panel_sequence: Option<(u32, u64)>,
    heartbeat: Option<Instant>,
    conversation: Option<Uuid>,
    epoch: u64,
    request: u64,
    invocation: u64,
    editor: Option<Target>,
    autostart: Option<Instant>,
    recording: Option<Recording>,
    delivery: Option<Delivery>,
    routed: HashSet<u64>,
    recent: std::collections::VecDeque<SessionId>,
    native: Option<Arc<dyn openless_linux_host::ask_target::AskNativeTarget>>,
    capsule: Option<Value>,
}
struct Recording {
    reservation: Arc<Reservation>,
    capture: Option<Arc<Capture>>,
    finishing: bool,
    finish_started: bool,
    target: Target,
    press: Option<u64>,
    started: Instant,
    last_meter: u64,
}
impl State {
    fn focused(&self) -> bool {
        self.visible && self.focused && self.heartbeat.is_some_and(|at| at.elapsed() < FOCUS_LEASE)
    }
    fn current(&self, target: &Target) -> bool {
        self.focused()
            && self
                .editor
                .as_ref()
                .is_some_and(|editor| target.matches(editor))
    }
    fn invalidate(&mut self) -> Option<Recording> {
        self.epoch += 1;
        self.invocation += 1;
        self.editor = None;
        self.autostart = None;
        self.delivery = None;
        self.native = None;
        self.recording.take()
    }
    fn sync(&mut self, epoch: u64, request: u64, editor: Editor) -> Option<bool> {
        if !self.focused()
            || self.epoch != epoch
            || self.request != request
            || self.conversation.map(|id| id.to_string()).as_deref()
                != Some(&editor.conversation_id)
            || editor.mount_id.is_empty()
            || editor.mount_id.len() > 128
            || editor.editor_id.is_empty()
            || editor.editor_id.len() > 128
            || editor.selection_start > editor.selection_end
            || self.editor.as_ref().is_some_and(|previous| {
                editor.mount_id != previous.editor.mount_id
                    || editor.editor_id != previous.editor.editor_id
                    || editor.revision < previous.editor.revision
                    || (editor.revision == previous.editor.revision && editor != previous.editor)
            })
        {
            return None;
        }
        let auto = self.autostart.is_some_and(|until| until > Instant::now()) && editor.editable;
        if auto || self.autostart.is_some_and(|until| until <= Instant::now()) {
            self.autostart = None;
        }
        self.editor = Some(Target {
            focus_epoch: epoch,
            editor,
        });
        Some(auto)
    }
}

pub(crate) struct Desktop {
    state: Mutex<State>,
    backend: Arc<OpenLessBackend>,
    runtime: tokio::runtime::Handle,
    events: tokio::sync::broadcast::Sender<(String, String)>,
}
impl Desktop {
    pub fn new(backend: Arc<OpenLessBackend>, runtime: tokio::runtime::Handle) -> Arc<Self> {
        let desktop = Arc::new(Self {
            state: Mutex::new(State::default()),
            backend,
            runtime: runtime.clone(),
            events: tokio::sync::broadcast::channel(64).0,
        });
        let weak = Arc::downgrade(&desktop);
        runtime.spawn(async move {
            let mut interval = tokio::time::interval(Duration::from_millis(100));
            loop {
                interval.tick().await;
                let Some(desktop) = weak.upgrade() else {
                    break;
                };
                desktop.revalidate();
            }
        });
        desktop
    }
    pub fn subscribe(&self) -> tokio::sync::broadcast::Receiver<(String, String)> {
        self.events.subscribe()
    }
    fn emit(&self, name: &str, value: Value) {
        let _ = self.events.send((name.into(), value.to_string()));
    }
    fn focus_packet(state: &State, kind: &str) -> Value {
        json!({"type":kind,"conversationId":state.conversation,"focusEpoch":state.epoch,"focusRequest":state.request})
    }
    pub fn status(&self) -> Value {
        Self::focus_packet(&self.state.lock().unwrap(), "activated")
    }
    pub fn show(
        &self,
        id: Uuid,
        auto: bool,
        target: Option<Arc<dyn openless_linux_host::ask_target::AskNativeTarget>>,
    ) {
        let mut state = self.state.lock().unwrap();
        let old = state.invalidate();
        state.visible = true;
        state.conversation = Some(id);
        state.request += 1;
        state.native = target;
        state.autostart = auto.then(|| Instant::now() + Duration::from_secs(3));
        self.emit("ask:show", json!({}));
        self.emit("ask:window", Self::focus_packet(&state, "activated"));
        drop(state);
        self.dispose(old);
    }
    pub fn session(&self, id: Option<Uuid>) {
        let mut state = self.state.lock().unwrap();
        let old = state.invalidate();
        state.conversation = id;
        state.request += 1;
        self.emit("ask:window", Self::focus_packet(&state, "sessionChanged"));
        drop(state);
        self.dispose(old);
    }
    pub fn hide(&self) {
        let mut state = self.state.lock().unwrap();
        state.visible = false;
        state.focused = false;
        let old = state.invalidate();
        self.emit("ask:hide", json!({}));
        self.emit("ask:window", json!({"type":"hidden"}));
        drop(state);
        self.dispose(old);
    }
    pub fn visible(&self) -> bool {
        self.state.lock().unwrap().visible
    }
    pub fn is_focused(&self) -> bool {
        self.state.lock().unwrap().focused()
    }
    /// A sequenced native Qt focus/heartbeat report, not a renderer DOM focus
    /// claim. Out-of-order HTTP replies cannot resurrect a blurred editor.
    pub fn native_focus(&self, sequence: u64, focused: bool) -> bool {
        self.report_focus(None, sequence, focused)
    }
    pub fn panel_focus(&self, pid: u32, sequence: u64, focused: bool) -> bool {
        self.report_focus(Some(pid), sequence, focused)
    }
    fn report_focus(&self, pid: Option<u32>, sequence: u64, focused: bool) -> bool {
        let mut state = self.state.lock().unwrap();
        if let Some(pid) = pid {
            if state.panel_sequence.is_some_and(|(owner, last)| owner == pid && sequence <= last) {
                return false;
            }
            state.panel_sequence = Some((pid, sequence));
        } else {
            if sequence <= state.native_sequence { return false; }
            state.native_sequence = sequence;
        }
        state.heartbeat = Some(Instant::now());
        let focused = focused && state.visible;
        let changed = state.focused != focused;
        state.focused = focused;
        let old = if changed && !focused {
            state.invalidate()
        } else {
            None
        };
        if changed && focused && pid.is_none() {
            self.emit("ask:window", Self::focus_packet(&state, "activated"));
        }
        drop(state);
        self.dispose(old);
        true
    }
    pub fn sync_editor(self: &Arc<Self>, epoch: u64, request: u64, editor: Editor) -> bool {
        let result = self.state.lock().unwrap().sync(epoch, request, editor);
        self.revalidate();
        if result == Some(true) {
            self.start(None);
        }
        result.is_some()
    }
    pub fn acknowledge(&self, id: SessionId) -> bool {
        let mut state = self.state.lock().unwrap();
        if !state
            .delivery
            .as_ref()
            .is_some_and(|delivery| delivery.recording_id == id)
        {
            return false;
        }
        let delivery = state.delivery.take().unwrap();
        state.current(&delivery.target)
            && !delivery.text.trim().is_empty()
            && !openless_linux_host::session_lifecycle::capture_blocked()
    }
    pub fn preparation(
        self: &Arc<Self>,
    ) -> (ask::ExternalSelection, Option<Arc<dyn ask::AskWriter>>) {
        let state = self.state.lock().unwrap();
        let Some(target) = state
            .native
            .clone()
            .filter(|target| state.focused() && target.available())
        else {
            return (ask::ExternalSelection::Unavailable, None);
        };
        let selection = target
            .selection()
            .map(ask::ExternalSelection::Selected)
            .unwrap_or(ask::ExternalSelection::None);
        let invocation = state.invocation;
        let weak = Arc::downgrade(self);
        let current = Arc::new(move || {
            weak.upgrade().is_some_and(|desktop| {
                let state = desktop.state.lock().unwrap();
                state.focused() && state.invocation == invocation
            })
        });
        (
            selection,
            Some(Arc::new(
                openless_linux_host::ask_target::LinuxAskWriter::new(target, current),
            )),
        )
    }
    pub fn revalidate(&self) {
        let mut state = self.state.lock().unwrap();
        // Expired focus reports revoke the entire invocation, not just an
        // active recording; a delayed native write cannot survive a host crash.
        let expired = state.focused && !state.focused();
        let old = if expired || openless_linux_host::session_lifecycle::capture_blocked() {
            state.focused = false;
            state.invalidate()
        } else if state
            .recording
            .as_ref()
            .is_some_and(|recording| !state.current(&recording.target))
        {
            state.recording.take()
        } else {
            None
        };
        if state
            .delivery
            .as_ref()
            .is_some_and(|delivery| !state.current(&delivery.target))
        {
            state.delivery = None;
        }
        drop(state);
        self.dispose(old);
    }
    fn notify_voice(&self, kind: &str, id: SessionId, target: &Target, text: Option<&str>) {
        let mut packet = json!({"type":kind,"recordingId":id,"conversationId":target.editor.conversation_id,
            "focusEpoch":target.focus_epoch,"mountId":target.editor.mount_id,"editorId":target.editor.editor_id,
            "revision":target.editor.revision,"selectionStart":target.editor.selection_start,"selectionEnd":target.editor.selection_end});
        if let Some(text) = text {
            packet[if kind == "failed" { "stage" } else { "text" }] = json!(text);
        }
        self.emit("ask:voice", packet);
    }
    fn frame(
        &self,
        state: &mut State,
        id: SessionId,
        phase: &str,
        level: f32,
        elapsed: u64,
        warming: bool,
    ) {
        let payload = json!({"sessionId":id,"state":phase,"level":level,"elapsedMs":elapsed,"warming":warming,
            "capsuleStyle":self.backend.get_preferences().capsule_style,"referenceCount":0,"translation":false,"qa":false});
        state.capsule = Some(payload.clone());
        self.emit("capsule:state", payload);
        self.emit(
            "ask:voice-state",
            json!({"active":matches!(phase,"recording"|"transcribing")}),
        );
    }
    fn cancel_capture(&self, capture: Arc<Capture>) {
        // Capture::cancel itself schedules owned cleanup. Construct it inside
        // our runtime, even when invoked by an HTTP/native audio thread.
        self.runtime.spawn(async move {
            let _ = capture.cancel().await;
        });
    }
    fn dispose(&self, old: Option<Recording>) {
        if let Some(old) = old {
            let id = old.reservation.id();
            old.reservation.cancel();
            self.notify_voice("cancelled", id, &old.target, None);
            {
                let mut state = self.state.lock().unwrap();
                if state.recording.is_none() {
                    self.frame(&mut state, id, "cancelled", 0.0, 0, false);
                }
            }
            if let Some(capture) = old.capture {
                self.cancel_capture(capture);
            }
        }
    }
    pub fn cancel(&self) {
        let mut state = self.state.lock().unwrap();
        state.autostart = None;
        state.delivery = None;
        let old = state.recording.take();
        drop(state);
        self.dispose(old);
    }
    pub fn capsule(&self) -> Option<Value> {
        let state = self.state.lock().unwrap();
        state.recording.as_ref().and(state.capsule.clone())
    }
    pub fn capsule_action(self: &Arc<Self>, id: Option<&str>, cancel: bool) -> bool {
        let state = self.state.lock().unwrap();
        let recognized = match id {
            Some(id) => state.recent.iter().any(|recent| recent.to_string() == id),
            None => state.recording.is_some(),
        };
        let active = state.recording.as_ref().is_some_and(|recording| {
            id.is_none_or(|id| recording.reservation.id().to_string() == id)
        });
        drop(state);
        if recognized && active {
            if cancel {
                self.cancel();
            } else {
                self.stop();
            }
        }
        recognized
    }
    pub fn toggle(self: &Arc<Self>) {
        if self.state.lock().unwrap().recording.is_some() {
            self.stop();
        } else {
            // Explicit retry supersedes an unacknowledged result after a lost
            // connection; a late acknowledgement cannot insert the old text.
            self.cancel();
            self.start(None);
        }
    }
    pub fn route_edge(self: &Arc<Self>, edge: DictationHotkeyEdge, mode: HotkeyMode) -> bool {
        let mut state = self.state.lock().unwrap();
        match edge {
            DictationHotkeyEdge::Pressed { press_id, .. } => {
                if !state.focused() {
                    return false;
                }
                if state.routed.len() >= 256 || !state.routed.insert(press_id) {
                    return true;
                }
                let recording = state.recording.is_some();
                drop(state);
                if recording {
                    if mode != HotkeyMode::Hold {
                        self.stop();
                    }
                } else {
                    self.cancel();
                    self.start(Some(press_id));
                }
            }
            DictationHotkeyEdge::Released { press_id, at } => {
                if !state.routed.remove(&press_id) {
                    return false;
                }
                let stop = state.recording.as_ref().is_some_and(|recording| {
                    recording.press == Some(press_id)
                        && (mode == HotkeyMode::Hold
                            || (mode == HotkeyMode::Auto
                                && at.saturating_duration_since(recording.started)
                                    >= Duration::from_millis(350)))
                });
                drop(state);
                if stop {
                    self.stop();
                }
            }
            DictationHotkeyEdge::Combined { press_id, .. } => {
                if !state.routed.contains(&press_id) {
                    return false;
                }
                let cancel = state
                    .recording
                    .as_ref()
                    .is_some_and(|recording| recording.press == Some(press_id));
                drop(state);
                if cancel {
                    self.cancel();
                }
            }
        }
        true
    }
    pub fn start(self: &Arc<Self>, press: Option<u64>) -> bool {
        let mut state = self.state.lock().unwrap();
        if openless_linux_host::session_lifecycle::capture_blocked()
            || state.recording.is_some()
            || state.delivery.is_some()
        {
            return false;
        }
        let Some(target) = state.editor.clone().filter(|target| state.current(target)) else {
            return false;
        };
        let id = SessionId::new();
        let reservation = match self.backend.reserve_ask_voice(id) {
            Ok(reservation) => Arc::new(reservation),
            Err(_) => {
                self.notify_voice("failed", id, &target, Some("start"));
                self.emit("ask:window",json!({"type":"notice","error":{"code":"voice_unavailable","message":"Could not start voice input."}}));
                return false;
            }
        };
        state.recent.push_back(id);
        if state.recent.len() > 8 {
            state.recent.pop_front();
        }
        state.recording = Some(Recording {
            reservation: reservation.clone(),
            capture: None,
            finishing: false,
            finish_started: false,
            target: target.clone(),
            press,
            started: Instant::now(),
            last_meter: 0,
        });
        self.notify_voice("started", id, &target, None);
        self.frame(&mut state, id, "recording", 0.0, 0, true);
        drop(state);
        let desktop = self.clone();
        let notify = Arc::downgrade(self);
        self.runtime.spawn(async move {
            let progress = Arc::new(move |progress| {
                if let Some(desktop) = notify.upgrade() {
                    desktop.progress(id, progress);
                }
            });
            let result = desktop
                .backend
                .start_ask_voice(&reservation, progress)
                .await;
            desktop.started(id, result);
        });
        true
    }
    fn started(self: &Arc<Self>, id: SessionId, result: Result<Capture, BackendError>) {
        match result {
            Err(error) => self.finished(id, Err(error)),
            Ok(capture) => {
                let capture = Arc::new(capture);
                let mut state = self.state.lock().unwrap();
                if let Some(recording) = state
                    .recording
                    .as_mut()
                    .filter(|recording| recording.reservation.id() == id)
                {
                    recording.capture = Some(capture);
                    let finishing = recording.finishing;
                    if !finishing {
                        self.frame(&mut state, id, "recording", 0.0, 0, false);
                    }
                    drop(state);
                    self.revalidate();
                    if finishing {
                        self.stop();
                    }
                } else {
                    drop(state);
                    self.cancel_capture(capture);
                }
            }
        }
    }
    pub fn stop(self: &Arc<Self>) {
        let mut state = self.state.lock().unwrap();
        let Some(recording) = state.recording.as_mut() else {
            return;
        };
        recording.finishing = true;
        let id = recording.reservation.id();
        let capture = if !recording.finish_started {
            recording.capture.clone()
        } else {
            None
        };
        if capture.is_some() {
            recording.finish_started = true;
        }
        self.frame(&mut state, id, "transcribing", 0.0, 0, false);
        drop(state);
        if let Some(capture) = capture {
            let desktop = self.clone();
            self.runtime.spawn(async move {
                let result = capture.finish().await;
                desktop.finished(id, result);
            });
        }
    }
    fn progress(self: &Arc<Self>, id: SessionId, progress: Progress) {
        let mut state = self.state.lock().unwrap();
        if !state
            .recording
            .as_ref()
            .is_some_and(|recording| recording.reservation.id() == id)
        {
            return;
        }
        match progress {
            Progress::Stop => {
                drop(state);
                self.stop();
            }
            Progress::NoSpeech => {
                drop(state);
                self.cancel();
            }
            Progress::Fatal(error) => {
                drop(state);
                self.finished(id, Err(error));
            }
            Progress::Level { elapsed_ms, level } => {
                let recording = state.recording.as_mut().unwrap();
                if elapsed_ms < recording.last_meter.saturating_add(45) {
                    return;
                }
                recording.last_meter = elapsed_ms;
                if state
                    .recording
                    .as_ref()
                    .is_some_and(|recording| !recording.finishing)
                {
                    self.frame(&mut state, id, "recording", level, elapsed_ms, false);
                }
            }
        }
    }
    fn finished(&self, id: SessionId, result: Result<String, BackendError>) {
        let mut state = self.state.lock().unwrap();
        if !state
            .recording
            .as_ref()
            .is_some_and(|recording| recording.reservation.id() == id)
        {
            return;
        }
        let recording = state.recording.take().unwrap();
        let current = state.current(&recording.target)
            && !recording.reservation.is_cancelled()
            && !openless_linux_host::session_lifecycle::capture_blocked();
        let failed = result.is_err();
        let phase = match result {
            Ok(text) if current && !text.trim().is_empty() => {
                self.notify_voice("transcribed", id, &recording.target, Some(&text));
                state.delivery = Some(Delivery {
                    recording_id: id,
                    target: recording.target.clone(),
                    text,
                });
                "done"
            }
            Err(error) if current && error.code != BackendErrorCode::Cancelled => {
                self.notify_voice("failed", id, &recording.target, Some("processing"));
                "error"
            }
            _ => {
                self.notify_voice("cancelled", id, &recording.target, None);
                "cancelled"
            }
        };
        recording.reservation.cancel();
        self.frame(&mut state, id, phase, 0.0, 0, false);
        drop(state);
        if failed {
            if let Some(capture) = recording.capture {
                self.cancel_capture(capture);
            }
        }
    }
}

pub(super) fn parse_editor(args: &Value) -> Result<Editor, BackendError> {
    arg(args, "editor")
}
