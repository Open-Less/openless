use crate::host::receive;
use crate::{Message, Panel, VERSION};
use serde_json::Value;
use std::collections::{HashMap, VecDeque};
use std::io;
use std::path::PathBuf;
use std::process::Stdio;
use std::sync::{Arc, Mutex};
use std::time::Duration;
use tokio::process::{Child, Command};
use tokio::runtime::Handle;
use tokio::sync::mpsc;

async fn send(output: &mut tokio::process::ChildStdin, message: Message) -> io::Result<()> {
    tokio::time::timeout(Duration::from_secs(15), crate::host::send(output, message))
        .await
        .map_err(|_| io::Error::new(io::ErrorKind::TimedOut, "panel stopped reading"))?
}

type Dispatch = dyn Fn(Panel, u64, &str, &Value) -> Result<Value, String> + Send + Sync;

// One ordered mailbox per child. The bounded channel is only a wake-up signal:
// a full signal slot means the reader will already inspect the pending queue.
type Queue = Arc<Mutex<VecDeque<Message>>>;
struct Live {
    pid: u32,
    generation: u64,
    queue: Queue,
    wake: mpsc::Sender<()>,
}

struct Inbox {
    queue: Queue,
    wake: mpsc::Receiver<()>,
}

impl Inbox {
    async fn recv(&mut self) -> Option<Message> {
        while !self.wake.is_closed() {
            if let Some(item) = self
                .queue
                .lock()
                .unwrap_or_else(|e| e.into_inner())
                .pop_front()
            {
                return Some(item);
            }
            self.wake.recv().await?;
        }
        None
    }
}

impl Live {
    fn enqueue(&self, mut message: Message) -> Result<(), Message> {
        let mut queue = self.queue.lock().unwrap_or_else(|e| e.into_inner());
        if self.wake.is_closed() {
            return Err(message);
        }
        if let Message::PanelEvent { name, payload } = &mut message {
            // Once behind, recover Ask from its authoritative snapshot. Do not
            // reorder activation, speech, or reference revocation around it.
            if name == "ask:event" && queue.len() >= 32 {
                if matches!(queue.back(), Some(Message::PanelEvent {name, ..}) if name == "refresh")
                {
                    return Ok(());
                }
                *name = "refresh".into();
                *payload = Value::Null;
            } else if let Some(Message::PanelEvent {
                name: last,
                payload: previous,
            }) = queue.back_mut()
            {
                if last == name {
                    let replace = match name.as_str() {
                        "capsule:state" => {
                            previous["sessionId"] == payload["sessionId"]
                                && previous["state"] == payload["state"]
                                && previous["sequence"].as_u64() <= payload["sequence"].as_u64()
                                && (!previous["transcript"].is_string()
                                    || payload["transcript"].is_string())
                        }
                        "dictation:transcript" => previous["sessionId"] == payload["sessionId"],
                        "refresh" | "vocab:suggested" | "dictation:jobs" | "prefs:changed" => true,
                        _ => false,
                    };
                    if replace {
                        *previous = payload.take();
                        return Ok(());
                    }
                }
            }
        }
        queue.push_back(message);
        match self.wake.try_send(()) {
            Ok(()) | Err(mpsc::error::TrySendError::Full(())) => Ok(()),
            Err(mpsc::error::TrySendError::Closed(())) => {
                Err(queue.pop_back().expect("just queued"))
            }
        }
    }
}

#[derive(Default)]
struct Windows {
    locale: Option<String>,
    live: HashMap<Panel, Live>,
    // Kept until cleanup completes so a delayed callback cannot claim a replacement.
    owners: HashMap<Panel, u64>,
    next: u64,
    reconnect: HashMap<Panel, Arc<Mutex<()>>>,
}

#[derive(Clone)]
pub struct Panels {
    runtime: Handle,
    executable: PathBuf,
    locale: String,
    dispatch: Arc<Dispatch>,
    windows: Arc<Mutex<Windows>>,
    serialize_disconnect: bool,
}

impl Panels {
    pub fn new(
        runtime: Handle,
        executable: PathBuf,
        locale: String,
        dispatch: impl Fn(Panel, &str, &Value) -> Result<Value, String> + Send + Sync + 'static,
    ) -> Self {
        let mut panels =
            Self::new_scoped(runtime, executable, locale, move |panel, _, name, args| {
                dispatch(panel, name, args)
            });
        panels.serialize_disconnect = true;
        panels
    }

    pub fn new_scoped(
        runtime: Handle,
        executable: PathBuf,
        locale: String,
        dispatch: impl Fn(Panel, u64, &str, &Value) -> Result<Value, String> + Send + Sync + 'static,
    ) -> Self {
        Self {
            runtime,
            executable,
            locale,
            dispatch: Arc::new(dispatch),
            windows: Arc::default(),
            serialize_disconnect: false,
        }
    }

    fn registry(&self) -> std::sync::MutexGuard<'_, Windows> {
        self.windows
            .lock()
            .unwrap_or_else(|error| error.into_inner())
    }

    pub fn pid(&self, panel: Panel) -> Option<u32> {
        self.registry()
            .live
            .get(&panel)
            .filter(|live| !live.wake.is_closed())
            .map(|live| live.pid)
    }

    pub fn owns(&self, panel: Panel, generation: u64) -> bool {
        self.registry().owners.get(&panel) == Some(&generation)
    }

    pub fn generation(&self, panel: Panel) -> Option<u64> {
        self.registry()
            .live
            .get(&panel)
            .filter(|live| !live.wake.is_closed())
            .map(|live| live.generation)
    }

    pub fn hide(&self, panel: Panel) -> bool {
        let mut windows = self.registry();
        windows.live.remove(&panel);
        windows.owners.remove(&panel).is_some()
    }

    pub fn stop(&self) {
        let mut windows = self.registry();
        windows.live.clear();
        windows.owners.clear();
    }

    pub fn event(&self, panel: Panel, name: &str, payload: Value) -> bool {
        self.registry().live.get(&panel).is_some_and(|live| {
            live.enqueue(Message::PanelEvent {
                name: name.to_owned(),
                payload,
            })
            .is_ok()
        })
    }

    pub fn update_interface(&self, locale: Option<&str>, theme: Option<&str>) {
        let mut windows = self.registry();
        if let Some(locale) = locale {
            windows.locale = Some(locale.to_owned());
        }
        for window in windows.live.values() {
            let _ = window.enqueue(Message::PanelEvent {
                name: "interface:changed".into(),
                payload: serde_json::json!({"locale":locale, "theme":theme}),
            });
        }
    }

    fn reconnect_guard(&self, panel: Panel) -> Option<Arc<Mutex<()>>> {
        self.serialize_disconnect
            .then(|| self.registry().reconnect.entry(panel).or_default().clone())
    }

    pub fn show(&self, panel: Panel, theme: String, payload: Value) -> io::Result<u32> {
        self.show_scoped(panel, theme, payload).map(|(pid, _)| pid)
    }

    /// Return both identities under the same lock, even for a reused helper.
    pub fn show_scoped(
        &self,
        panel: Panel,
        theme: String,
        payload: Value,
    ) -> io::Result<(u32, u64)> {
        let gate = self.reconnect_guard(panel);
        let _guard = gate
            .as_ref()
            .map(|gate| gate.lock().unwrap_or_else(|e| e.into_inner()));
        let mut windows = self.registry();
        let mut initial = Message::OpenPanel {
            version: VERSION,
            panel,
            locale: windows.locale.as_ref().unwrap_or(&self.locale).clone(),
            theme,
            payload,
        };
        if let Some(live) = windows.live.get(&panel) {
            match live.enqueue(initial) {
                Ok(()) => return Ok((live.pid, live.generation)),
                Err(message) => initial = message,
            }
        }
        let _runtime = self.runtime.enter();
        let mut command = Command::new(&self.executable);
        #[cfg(windows)]
        command.creation_flags(0x08000000);
        let child = command
            .arg(if panel.passive() {
                "--overlay"
            } else {
                "--desktop"
            })
            .env_remove("OPENLESS_QT_NATIVE_TOKEN")
            .env_remove("OPENLESS_HOST_TOKEN")
            .stdin(Stdio::piped())
            .stdout(Stdio::piped())
            .kill_on_drop(true)
            .spawn()?;
        let pid = child
            .id()
            .ok_or_else(|| io::Error::other("panel exited before startup"))?;
        let (wake, receiver) = mpsc::channel(1);
        let queue = Queue::default();
        windows.next += 1;
        let generation = windows.next;
        windows.owners.insert(panel, generation);
        windows.live.insert(
            panel,
            Live {
                pid,
                generation,
                queue: queue.clone(),
                wake,
            },
        );
        let helper = crate::host::track_helper(pid);
        let owner = self.clone();
        self.runtime.spawn(async move {
            let inbox = Inbox {
                queue,
                wake: receiver,
            };
            let result = owner.serve(child, panel, generation, initial, inbox).await;
            drop(helper);
            {
                let mut windows = owner.registry();
                if windows.owners.get(&panel) != Some(&generation) {
                    return;
                }
                windows.live.remove(&panel);
            }
            if let Err(error) = result {
                log::warn!("native {panel:?} exited: {error}");
            }
            tokio::task::spawn_blocking(move || {
                // Legacy callbacks inspect the current session. Serialize replacement of
                // that panel only, and never hold the registry across host calls.
                let gate = owner.reconnect_guard(panel);
                let _guard = gate
                    .as_ref()
                    .map(|gate| gate.lock().unwrap_or_else(|e| e.into_inner()));
                if !owner.owns(panel, generation) {
                    return;
                }
                let _ =
                    (owner.dispatch)(panel, generation, "panel_disconnected", &Value::from(pid));
                let mut windows = owner.registry();
                if windows.owners.get(&panel) == Some(&generation) {
                    windows.owners.remove(&panel);
                }
            });
        });
        Ok((pid, generation))
    }

    async fn serve(
        &self,
        mut child: Child,
        panel: Panel,
        generation: u64,
        initial: Message,
        mut messages: Inbox,
    ) -> io::Result<()> {
        let mut input = child
            .stdout
            .take()
            .ok_or_else(|| io::Error::other("missing panel output"))?;
        let mut output = child
            .stdin
            .take()
            .ok_or_else(|| io::Error::other("missing panel input"))?;
        send(&mut output, initial).await?;
        let mut jobs = tokio::task::JoinSet::new();
        let deadline = tokio::time::sleep(Duration::from_secs(15));
        tokio::pin!(deadline);
        let mut ready = false;
        loop {
            let request = receive(&mut input);
            tokio::pin!(request);
            let request = loop {
                tokio::select! {
                    _ = &mut deadline, if !ready => return Err(io::Error::other("panel startup timed out")),
                    signal = messages.recv() => match signal {
                        Some(event) => send(&mut output, event).await?,
                        None => {
                            drop(output);
                            let _ = tokio::time::timeout(Duration::from_secs(2), child.wait()).await;
                            return Ok(());
                        }
                    },
                    result = jobs.join_next(), if !jobs.is_empty() => {
                        if let Some(reply) = result {
                            send(&mut output, reply.map_err(io::Error::other)?).await?;
                        }
                    }
                    result = &mut request, if jobs.len() < 6 => break result?,
                }
            };
            if request.id == 0 && request.command == "frame_ready" && request.args == VERSION {
                ready = true;
                continue;
            }
            if self.generation(panel) != Some(generation) {
                return Ok(());
            }
            let owner = self.clone();
            jobs.spawn_blocking(move || {
                let result = if !allowed(panel, &request.command)
                    || owner.generation(panel) != Some(generation)
                {
                    Err("Invalid panel request".into())
                } else {
                    (owner.dispatch)(panel, generation, &request.command, &request.args)
                };
                Message::Reply {
                    id: request.id,
                    result,
                }
            });
        }
    }
}

fn allowed(panel: Panel, name: &str) -> bool {
    match panel {
        Panel::Ask => matches!(
            name,
            "ask_current"
                | "ask_new_conversation"
                | "ask_snapshot"
                | "ask_submit"
                | "ask_cancel"
                | "ask_set_turn_reference"
                | "ask_revoke_turn_reference"
                | "ask_add_attachment"
                | "ask_add_dropped_image"
                | "ask_remove_attachment"
                | "ask_get_attachment_preview"
                | "ask_open_source"
                | "ask_sync_editor"
                | "ask_ack_voice"
                | "ask_window_hide"
                | "ask_focused"
                | "ask_expand_chat"
        ),
        Panel::VoiceEdit => matches!(
            name,
            "get_voice_edit_state"
                | "start_voice_edit_session"
                | "finalize_voice_edit_dictation"
                | "start_voice_edit_instruction"
                | "finalize_voice_edit_instruction"
                | "commit_voice_edit_session"
                | "cancel_voice_edit_session"
                | "voice_edit_window_close"
                | "capture_voice_edit_field"
                | "revert_voice_edit"
                | "get_linux_text_access_status"
        ),
        Panel::SelectionIntent => matches!(
            name,
            "get_selection_voice_intent_prompt"
                | "confirm_selection_voice_intent_prompt"
                | "cancel_selection_voice_intent_prompt"
        ),
        Panel::Vocabulary => matches!(
            name,
            "accept_pending_correction" | "reject_pending_correction" | "dismiss_vocab_suggestions"
        ),
        Panel::InsertFallback => matches!(
            name,
            "dismiss_insert_fallback_card" | "copy_insert_fallback"
        ),
        Panel::QuickAnswer => matches!(
            name,
            "qa_get_snapshot"
                | "qa_window_dismiss"
                | "qa_cancel_turn"
                | "qa_stop_recording"
                | "qa_toggle_recording"
                | "qa_submit_text"
                | "qa_set_edit_instruction_mode"
                | "get_selection_voice_preview"
                | "confirm_selection_voice_preview"
                | "revert_selection_voice_preview"
        ),
        Panel::Capsule => matches!(
            name,
            "stop_dictation"
                | "cancel_dictation"
                | "get_capsule_snapshot"
                | "set_capsule_transcript_visible"
        ),
    }
}
