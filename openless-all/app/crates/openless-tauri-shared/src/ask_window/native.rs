//! Compiled inside each platform's ask_window module. The bridge owns the child,
//! while Desktop retains ownership of the invocation, external target and recorder.
use super::{capture, chat, Desktop, Placement, LABEL};
use openless_desktop_tauri::native::panels::{self, Panel};
use parking_lot::Mutex;
use serde_json::{json, Value};
use std::sync::{
    atomic::{AtomicU32, Ordering},
    Arc,
};
use tauri::{AppHandle, Emitter, EventTarget, Manager};

// The platform focus observers run outside Tauri, including inside OS callbacks.
// Keep these reads lock-free. Serialize publication with the helper's first request.
static PID: AtomicU32 = AtomicU32::new(0);
struct Presentation {
    sequence: u64,
    generation: u64,
    composer: Option<[f64; 4]>,
    chat: Option<[f64; 4]>,
}
static PRESENTATION: Mutex<Presentation> = Mutex::new(Presentation {
    sequence: 0,
    generation: 0,
    composer: None,
    chat: None,
});

pub(super) fn active() -> bool {
    PID.load(Ordering::Acquire) != 0
}

pub(super) fn own_process(pid: u32) -> bool {
    pid == std::process::id() || (pid != 0 && PID.load(Ordering::Acquire) == pid)
}

pub(super) fn is_panel(pid: u32) -> bool {
    pid != 0 && PID.load(Ordering::Acquire) == pid
}

pub(super) fn stop(app: &AppHandle) {
    let _guard = PRESENTATION.lock();
    if PID.swap(0, Ordering::AcqRel) != 0 {
        panels::hide(app, Panel::Ask);
    }
}

pub(super) fn owner(app: &AppHandle) -> Option<u32> {
    let _guard = PRESENTATION.lock();
    panels::pid(app, Panel::Ask).filter(|pid| is_panel(*pid))
}

pub(super) fn emit(app: &AppHandle, name: &str, payload: Value) {
    if active() {
        panels::event(app, Panel::Ask, name, payload);
    } else {
        let _ = app.emit_to(EventTarget::webview_window(LABEL), name, payload);
    }
}

impl Desktop {
    pub(super) async fn present_panel(
        self: &Arc<Self>,
        placement: Option<Placement>,
        foreground: Option<u32>,
        generation: u64,
        chord: Option<bool>,
    ) -> Result<bool, String> {
        if !crate::build_identity::ask_anything_available() {
            return Err(super::UNAVAILABLE.into());
        }
        // Keep an already-created fallback on its original transport for its lifetime.
        if self.app.get_webview_window(LABEL).is_some() {
            return Ok(false);
        }
        let desktop = self.clone();
        let (tx, rx) = tokio::sync::oneshot::channel();
        self.app
            .run_on_main_thread(move || {
                let mut state = PRESENTATION.lock();
                if !desktop.valid_open(generation, foreground, placement.as_ref()) {
                    let _ = tx.send(true);
                    return;
                }
                let place = placement
                    .or_else(|| desktop.placement.lock().clone())
                    .unwrap_or_default();
                let expanded = desktop.expanded.load(Ordering::Acquire);
                state.composer = place.panel_bounds(false);
                state.chat = place.panel_bounds(true);
                state.generation = generation;
                let bounds = if expanded { state.chat } else { state.composer };
                let payload = json!({"generation":generation,"expanded":expanded,"bounds":bounds});
                if !panels::show(&desktop.app, Panel::Ask, payload) {
                    PID.store(0, Ordering::Release);
                    if desktop.focused.load(Ordering::Acquire) {
                        desktop.mark_unfocused();
                    }
                    let _ = tx.send(false);
                    return;
                }
                let Some(pid) = panels::pid(&desktop.app, Panel::Ask) else {
                    PID.store(0, Ordering::Release);
                    desktop.mark_unfocused();
                    let _ = tx.send(false);
                    return;
                };
                if PID.swap(pid, Ordering::AcqRel) != pid {
                    state.sequence = 0;
                    desktop.mark_unfocused();
                }
                *desktop.placement.lock() = Some(place);
                desktop
                    .composer
                    .lock()
                    .request_focus(chord, desktop.voice.owner().is_some());
                desktop.notify_frontend("ask-window:shown");
                #[cfg(target_os = "macos")]
                if chord.is_some() {
                    desktop.backend.retain_dictation_warmth();
                }
                let _ = tx.send(true);
            })
            .map_err(|error| error.to_string())?;
        rx.await.map_err(|error| error.to_string())
    }

    pub(super) fn panel_focus(
        &self,
        pid: u32,
        sequence: u64,
        focused: bool,
    ) -> Result<Value, String> {
        let mut state = PRESENTATION.lock();
        if !is_panel(pid) || panels::pid(&self.app, Panel::Ask) != Some(pid) {
            return Ok(json!(false));
        }
        if sequence <= state.sequence {
            return Ok(json!(false));
        }
        state.sequence = sequence;
        let foreground = capture::foreground();
        if let Some(front) = foreground.filter(|front| focused && front.pid == pid) {
            #[cfg(target_os = "windows")]
            self.native_window.store(front.window, Ordering::Release);
            #[cfg(target_os = "macos")]
            let _ = front;
            self.focused.store(true, Ordering::Release);
        } else if self.focused.load(Ordering::Acquire) {
            self.mark_unfocused();
        }
        let (epoch, request) = self.composer_focus();
        Ok(json!({"focusEpoch":epoch,"focusRequest":request}))
    }

    pub(super) fn panel_layout(&self) -> Value {
        let state = PRESENTATION.lock();
        let expanded = self.expanded.load(Ordering::Acquire);
        let bounds = if expanded { state.chat } else { state.composer };
        json!({"generation":state.generation,"bounds":bounds,"expanded":expanded})
    }

    pub(super) fn expand_panel(&self, pid: u32, conversation: uuid::Uuid) -> Result<Value, String> {
        let state = PRESENTATION.lock();
        if !is_panel(pid)
            || panels::pid(&self.app, Panel::Ask) != Some(pid)
            || self.opening()
            || self.current_conversation.lock().as_deref()
                != Some(conversation.to_string().as_str())
        {
            return Err("Ask is no longer shown for this request.".into());
        }
        self.expanded.store(true, Ordering::Release);
        Ok(json!({"generation":state.generation,"bounds":state.chat,"expanded":true}))
    }

    pub(super) fn hide_panel(&self, pid: u32) -> Result<(), String> {
        let _guard = PRESENTATION.lock();
        if !is_panel(pid) || panels::pid(&self.app, Panel::Ask) != Some(pid) {
            return Err("Ask panel is no longer active".into());
        }
        PID.store(0, Ordering::Release);
        self.end_presentation();
        panels::hide(&self.app, Panel::Ask);
        Ok(())
    }

    pub(super) fn panel_disconnected(&self, pid: u32) {
        let _guard = PRESENTATION.lock();
        if !is_panel(pid) || panels::pid(&self.app, Panel::Ask).is_some() {
            return;
        }
        PID.store(0, Ordering::Release);
        if self.opening() {
            self.mark_unfocused();
        } else {
            self.end_presentation();
        }
    }

    pub(super) fn hide_current(&self) -> Result<(), String> {
        if let Some(pid) = owner(&self.app) {
            return self.hide_panel(pid);
        }
        if let Some(window) = self.app.get_webview_window(LABEL) {
            return self.hide(&window);
        }
        self.end_presentation();
        Ok(())
    }

    fn end_presentation(&self) {
        self.invocation_epoch.fetch_add(1, Ordering::AcqRel);
        self.pending_open.store(0, Ordering::Release);
        self.external_target_epoch.store(0, Ordering::Release);
        self.ports.revoke_requests();
        if self
            .app
            .try_state::<Arc<chat::AskHost>>()
            .is_some_and(|host| host.clear_on_hide())
        {
            self.set_conversation(None);
        }
        self.expanded.store(false, Ordering::Release);
        self.mark_unfocused();
    }

    pub(super) fn hide_webview(&self, window: &tauri::WebviewWindow) -> Result<(), String> {
        if window.label() != LABEL || active() {
            return Err("Not the active Ask window.".into());
        }
        self.end_presentation();
        window.hide().map_err(|error| error.to_string())?;
        emit(&self.app, "ask:window", json!({"type":"hidden"}));
        Ok(())
    }
}
