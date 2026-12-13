use crate::host::{receive, send};
use crate::{Message, Panel, VERSION};
use serde_json::Value;
use std::collections::HashMap;
use std::io;
use std::path::PathBuf;
use std::process::Stdio;
use std::sync::{Arc, Mutex};
use std::time::Duration;
use tokio::process::{Child, Command};
use tokio::runtime::Handle;
use tokio::sync::mpsc;

type Dispatch = dyn Fn(Panel, &str, &Value) -> Result<Value, String> + Send + Sync;

struct Live {
    pid: u32,
    messages: mpsc::Sender<Message>,
}

#[derive(Clone)]
pub struct Panels {
    runtime: Handle,
    executable: PathBuf,
    locale: String,
    dispatch: Arc<Dispatch>,
    windows: Arc<Mutex<HashMap<Panel, Live>>>,
}

impl Panels {
    pub fn new(
        runtime: Handle,
        executable: PathBuf,
        locale: String,
        dispatch: impl Fn(Panel, &str, &Value) -> Result<Value, String> + Send + Sync + 'static,
    ) -> Self {
        Self {
            runtime,
            executable,
            locale,
            dispatch: Arc::new(dispatch),
            windows: Arc::default(),
        }
    }

    pub fn pid(&self, panel: Panel) -> Option<u32> {
        self.windows.lock().ok()?.get(&panel).map(|live| live.pid)
    }

    pub fn hide(&self, panel: Panel) -> bool {
        self.windows
            .lock()
            .unwrap_or_else(|error| error.into_inner())
            .remove(&panel)
            .is_some()
    }

    pub fn stop(&self) {
        self.windows
            .lock()
            .unwrap_or_else(|error| error.into_inner())
            .clear();
    }

    pub fn event(&self, panel: Panel, name: &str, payload: Value) -> bool {
        let windows = self
            .windows
            .lock()
            .unwrap_or_else(|error| error.into_inner());
        let Some(live) = windows.get(&panel) else {
            return false;
        };
        let event = Message::PanelEvent {
            name: name.to_owned(),
            payload,
        };
        match live.messages.try_send(event) {
            Ok(()) => true,
            Err(mpsc::error::TrySendError::Full(event)) => {
                if !matches!(name, "refresh" | "ask:event" | "capsule:state") {
                    let sender = live.messages.clone();
                    self.runtime.spawn(async move {
                        let _ = sender.send(event).await;
                    });
                }
                true
            }
            Err(mpsc::error::TrySendError::Closed(_)) => false,
        }
    }

    pub fn show(&self, panel: Panel, theme: String, payload: Value) -> io::Result<u32> {
        let mut windows = self
            .windows
            .lock()
            .unwrap_or_else(|error| error.into_inner());
        let mut initial = Message::OpenPanel {
            version: VERSION,
            panel,
            locale: self.locale.clone(),
            theme,
            payload,
        };
        if let Some(live) = windows.get(&panel) {
            match live.messages.try_send(initial) {
                Ok(()) => return Ok(live.pid),
                Err(mpsc::error::TrySendError::Full(message)) => {
                    let sender = live.messages.clone();
                    self.runtime.spawn(async move {
                        let _ = sender.send(message).await;
                    });
                    return Ok(live.pid);
                }
                Err(mpsc::error::TrySendError::Closed(message)) => initial = message,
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
        let (sender, receiver) = mpsc::channel(32);
        windows.insert(
            panel,
            Live {
                pid,
                messages: sender,
            },
        );
        let owner = self.clone();
        self.runtime.spawn(async move {
            let result = owner.serve(child, panel, pid, initial, receiver).await;
            let removed = {
                let mut live = owner
                    .windows
                    .lock()
                    .unwrap_or_else(|error| error.into_inner());
                if live.get(&panel).is_some_and(|entry| entry.pid == pid) {
                    live.remove(&panel);
                    true
                } else {
                    false
                }
            };
            if removed {
                if let Err(error) = result {
                    log::warn!("native {panel:?} exited: {error}");
                }
                tokio::task::spawn_blocking(move || {
                    let _ = (owner.dispatch)(panel, "panel_disconnected", &Value::from(pid));
                });
            }
        });
        Ok(pid)
    }

    async fn serve(
        &self,
        mut child: Child,
        panel: Panel,
        pid: u32,
        initial: Message,
        mut messages: mpsc::Receiver<Message>,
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
            if self.pid(panel) != Some(pid) {
                return Ok(());
            }
            let owner = self.clone();
            jobs.spawn_blocking(move || {
                let result = if !allowed(panel, &request.command) || owner.pid(panel) != Some(pid) {
                    Err("Invalid panel request".into())
                } else {
                    (owner.dispatch)(panel, &request.command, &request.args)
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
