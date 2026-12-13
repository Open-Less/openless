//! The platform owns the frozen target. Only an explicit commit may write it.
use crate::{Message, locale::Catalog};
use async_channel::Sender;
use gpui::{
    App, Bounds, Context, IntoElement, Render, TitlebarOptions, Window, WindowBounds, WindowHandle,
    WindowOptions, div, prelude::*, px, rgb, size,
};
use openless_core::{OpenLessBackend, SessionId, VoiceEditPhase as Phase, VoiceEditSnapshot};
use std::sync::{Arc, OnceLock};

#[cfg(target_os = "linux")]
type LinuxEditor = (
    Arc<openless_linux_control::native_control::VoiceEdit>,
    Arc<openless_linux_host::TextAccess>,
);

#[cfg(target_os = "linux")]
static LINUX: OnceLock<LinuxEditor> = OnceLock::new();

#[cfg(target_os = "linux")]
pub fn bind_linux(editor: LinuxEditor) {
    let _ = LINUX.set(editor);
}

#[derive(Clone, Copy)]
enum Request {
    Start,
    Recording(SessionId, bool),
    Action(SessionId, &'static str),
}

static COMMANDS: OnceLock<Sender<Request>> = OnceLock::new();

fn request(command: Request) {
    if let Some(commands) = COMMANDS.get() {
        let _ = commands.try_send(command);
    }
}

pub fn start() {
    request(Request::Start);
}

pub fn recording_action(id: SessionId, cancel: bool) {
    request(Request::Recording(id, cancel));
}

struct Editor {
    backend: Arc<OpenLessBackend>,
    #[cfg(not(target_os = "linux"))]
    host: openless_gpui_native::voice_edit::Editor,
}

impl Editor {
    async fn snapshot(&self) -> Option<VoiceEditSnapshot> {
        #[cfg(target_os = "linux")]
        {
            LINUX.get()?.0.snapshot().await
        }
        #[cfg(not(target_os = "linux"))]
        {
            self.host.snapshot().await
        }
    }

    async fn execute(&self, command: Request) -> Result<VoiceEditSnapshot, String> {
        #[cfg(target_os = "linux")]
        let (host, access) = LINUX.get().ok_or("voiceEditTargetUnavailable")?;
        let (id, name) = match command {
            Request::Start => {
                if let Some(snapshot) = self.snapshot().await
                    && !matches!(snapshot.phase, Phase::Cancelled | Phase::Completed)
                {
                    return Ok(snapshot);
                }
                #[cfg(target_os = "linux")]
                return host
                    .start_full_field(&self.backend, access.clone(), true)
                    .await;
                #[cfg(not(target_os = "linux"))]
                return self.host.start().await;
            }
            Request::Recording(recording, cancel) => {
                let snapshot = self.snapshot().await.ok_or("voiceEditSessionUnavailable")?;
                if self.backend.snapshot().dictation.session_id != Some(recording) {
                    return Err("voiceEditSessionChanged".into());
                }
                let name = if cancel {
                    "cancel_voice_edit_session"
                } else if snapshot.phase == Phase::Editing {
                    "finalize_voice_edit_instruction"
                } else {
                    "finalize_voice_edit_dictation"
                };
                (snapshot.session_id, name)
            }
            Request::Action(id, name) => (id, name),
        };
        #[cfg(target_os = "linux")]
        return host
            .action(&self.backend, name, &id.to_string())
            .await
            .map_err(|e| e.to_string());
        #[cfg(not(target_os = "linux"))]
        return self.host.action(name, id).await;
    }
}

pub fn listen(
    backend: Arc<OpenLessBackend>,
    notices: Sender<Message>,
    locale: String,
    main: gpui::AnyWindowHandle,
    cx: &mut App,
) {
    let (send, receive) = async_channel::unbounded();
    if COMMANDS.set(send).is_err() {
        return;
    }
    let editor = Arc::new(Editor {
        #[cfg(not(target_os = "linux"))]
        host: openless_gpui_native::voice_edit::Editor::new(backend.clone()),
        backend,
    });
    cx.spawn(async move |cx| {
        let mut panel: Option<WindowHandle<Panel>> = None;
        while let Ok(command) = receive.recv().await {
            if matches!(command, Request::Start)
                && !editor.backend.get_preferences().voice_edit_enabled
            {
                let catalog = Catalog::new(&locale);
                let Ok(answer) = main.update(cx, |_, window, cx| {
                    cx.activate(true);
                    window.activate_window();
                    window.prompt(
                        gpui::PromptLevel::Info,
                        &catalog.text("voiceEdit.title"),
                        Some(&format!(
                            "{}\n{}",
                            catalog.text("voiceEdit.description"),
                            catalog.text("voiceEdit.targetHint")
                        )),
                        &[
                            catalog.text("settings.shortcuts.enable").as_str(),
                            catalog.text("common.cancel").as_str(),
                        ],
                        cx,
                    )
                }) else {
                    continue;
                };
                if matches!(answer.await, Ok(0)) {
                    // Enabling must not capture the settings window as the editor. The next
                    // tray invocation captures the field the user has since focused.
                    let core = editor.backend.clone();
                    let notify = notices.clone();
                    tokio::task::spawn_blocking(move || {
                        let (mut prefs, revision) = core.settings_snapshot();
                        prefs.voice_edit_enabled = true;
                        let options =
                            openless_core::SettingsUpdateOptions::STRICT.at_revision(revision);
                        if let Err(error) = core.update_settings(
                            prefs,
                            options,
                            &openless_core::settings::NoopSettingsRuntime,
                        ) {
                            let _ = notify.try_send(Message::Failure(error.to_string()));
                        }
                    });
                }
                continue;
            }
            let task = editor.clone();
            let result = tokio::spawn(async move { task.execute(command).await })
                .await
                .map_err(|e| e.to_string())
                .and_then(|outcome| outcome);
            let (snapshot, error) = match result {
                Ok(snapshot) => (snapshot, None),
                Err(error) => {
                    let catalog = Catalog::new(&locale);
                    let key = format!("voiceEdit.errors.{error}");
                    let message = catalog.text(&key);
                    let message = if message == key { error } else { message };
                    let Some(snapshot) = editor.snapshot().await else {
                        let _ = notices.try_send(Message::Failure(message));
                        continue;
                    };
                    (snapshot, Some(message))
                }
            };
            let closed = matches!(snapshot.phase, Phase::Cancelled | Phase::Completed);
            if let Some(handle) = panel.take() {
                let updated = handle.update(cx, |view, window, cx| {
                    if closed {
                        window.remove_window();
                    } else {
                        view.snapshot = snapshot.clone();
                        view.error = error.clone();
                        view.busy = false;
                        if matches!(command, Request::Start) {
                            window.activate_window();
                        }
                        cx.notify();
                    }
                });
                if updated.is_ok() && !closed {
                    panel = Some(handle);
                    continue;
                }
            }
            if closed {
                if let Some(error) = error {
                    let _ = notices.try_send(Message::Failure(error));
                }
                continue;
            }
            let catalog = Catalog::new(&locale);
            let id = snapshot.session_id;
            let options = WindowOptions {
                window_bounds: cx
                    .update(|cx| {
                        WindowBounds::Windowed(Bounds::centered(None, size(px(560.), px(400.)), cx))
                    })
                    .ok(),
                titlebar: Some(TitlebarOptions {
                    title: Some(catalog.text("voiceEdit.title").into()),
                    ..Default::default()
                }),
                app_id: Some(env!("OPENLESS_APP_ID").into()),
                ..Default::default()
            };
            match cx.open_window(options, move |window, cx| {
                window.on_window_should_close(cx, move |_, _| {
                    request(Request::Action(id, "cancel_voice_edit_session"));
                    false
                });
                cx.new(|_| Panel {
                    snapshot,
                    catalog,
                    error,
                    busy: false,
                })
            }) {
                Ok(handle) => panel = Some(handle),
                Err(error) => {
                    let _ = editor
                        .execute(Request::Action(id, "cancel_voice_edit_session"))
                        .await;
                    let _ = notices.try_send(Message::Failure(error.to_string()));
                }
            }
        }
    })
    .detach();
}

struct Panel {
    snapshot: VoiceEditSnapshot,
    catalog: Catalog,
    error: Option<String>,
    busy: bool,
}

impl Render for Panel {
    fn render(&mut self, _: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let id = self.snapshot.session_id;
        let mut actions = vec![("common.cancel", "cancel_voice_edit_session")];
        let status = match self.snapshot.phase {
            Phase::Dictating => {
                actions.push(("voiceEdit.finishDraft", "finalize_voice_edit_dictation"));
                "voiceEdit.phase.dictating"
            }
            Phase::Editing => {
                actions.push((
                    "voiceEdit.finishInstruction",
                    "finalize_voice_edit_instruction",
                ));
                "voiceEdit.phase.editing"
            }
            Phase::DraftReady | Phase::Preview => {
                actions.push(("voiceEdit.nextInstruction", "start_voice_edit_instruction"));
                actions.push(("voiceEdit.commit", "commit_voice_edit"));
                "voiceEdit.preview"
            }
            _ => "voiceEdit.title",
        };
        let mut controls = div().flex().flex_wrap().gap_2();
        for (label, action) in actions {
            controls = controls.child(
                div()
                    .id(action)
                    .rounded_lg()
                    .px_3()
                    .py_2()
                    .cursor_pointer()
                    .bg(rgb(if action == "commit_voice_edit" {
                        0x3578ef
                    } else {
                        0xeaf0fa
                    }))
                    .text_color(rgb(if action == "commit_voice_edit" {
                        0xffffff
                    } else {
                        0x23334a
                    }))
                    .child(self.catalog.text(label))
                    .on_click(cx.listener(move |view, _, _, cx| {
                        if !view.busy || action == "cancel_voice_edit_session" {
                            view.busy = true;
                            request(Request::Action(id, action));
                            cx.notify();
                        }
                    })),
            );
        }
        let draft = self
            .snapshot
            .context
            .as_ref()
            .map(|context| {
                if context.preview.is_empty() {
                    context.draft.clone()
                } else {
                    context.preview.clone()
                }
            })
            .unwrap_or_default();
        div()
            .size_full()
            .flex()
            .flex_col()
            .p_5()
            .gap_3()
            .bg(rgb(0xf7f9fc))
            .text_color(rgb(0x1b2535))
            .text_size(px(14.))
            .child(self.catalog.text(status))
            .child(
                div()
                    .id("voice-edit-preview")
                    .flex_1()
                    .min_h_0()
                    .overflow_y_scroll()
                    .rounded_lg()
                    .p_3()
                    .bg(rgb(0xffffff))
                    .child(draft),
            )
            .when_some(self.error.clone(), |view, error| {
                view.child(div().text_color(rgb(0xc33636)).child(error))
            })
            .child(controls.opacity(if self.busy { 0.5 } else { 1. }))
    }
}
