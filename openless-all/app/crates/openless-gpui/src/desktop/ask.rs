use async_channel::Sender;
use gpui::{Context, Div, PathPromptOptions, Window, div, prelude::*};
use gpui_component::text::TextView;
use openless_core::{
    BackendError, BackendErrorCode, OpenLessBackend, SessionId,
    ask::{
        self, AskCancellation, AskContext, AskOptions, AskSubmit, AskTurnKey, StandaloneQaService,
    },
    ask_attachment::AttachmentRegistry,
    assistant_api::{AssistantContextProvider, AssistantContextQuery, AssistantContextResult},
};
use std::{
    io::Read,
    path::PathBuf,
    pin::Pin,
    sync::{
        Arc,
        atomic::{AtomicBool, Ordering},
    },
};
use uuid::Uuid;

use super::components::EmptyStateKind;
use super::{Desktop, Message};
use crate::attachments;

struct AppContext;
type Response<'a, T> = Pin<Box<dyn Future<Output = Result<T, BackendError>> + Send + 'a>>;

impl ask::ContextProvider for AppContext {
    fn context(&self, _: AskTurnKey, cancel: AskCancellation) -> Response<'_, AskContext> {
        Box::pin(async move {
            if cancel.is_cancelled() {
                return Err(BackendError::new(
                    BackendErrorCode::Cancelled,
                    "askCancelled",
                ));
            }
            let context = openless_core::ask_context::TurnContext::build(
                chrono::Local::now().fixed_offset(),
                Default::default(),
                None,
            );
            Ok(AskContext {
                static_version: context.instructions_version.to_string(),
                static_instructions: context.static_instructions.into(),
                facts: context
                    .dynamic
                    .facts
                    .into_iter()
                    .map(|fact| ask::AskContextFact {
                        name: "local_time".into(),
                        value: serde_json::to_value(fact.value).unwrap_or_default(),
                        source: "device_clock".into(),
                        as_of: fact.as_of,
                    })
                    .collect(),
                missing: context
                    .dynamic
                    .unavailable
                    .into_iter()
                    .map(|fact| {
                        let fact = serde_json::to_value(fact).unwrap_or_default();
                        ask::AskMissingFact {
                            name: fact["kind"].as_str().unwrap_or("context").into(),
                            reason: fact["reason"].as_str().unwrap_or("unknown").into(),
                        }
                    })
                    .collect(),
            })
        })
    }
}

impl AssistantContextProvider for AppContext {
    fn read(
        &self,
        _: AskTurnKey,
        query: AssistantContextQuery,
        _: AskCancellation,
    ) -> Response<'_, AssistantContextResult> {
        Box::pin(async move {
            Ok(match query {
                AssistantContextQuery::CurrentTime => {
                    let now = chrono::Local::now().to_rfc3339();
                    AssistantContextResult::Available {
                        data: serde_json::json!({"localTime": now}),
                        source: "device_clock".into(),
                        as_of: now,
                    }
                }
                _ => AssistantContextResult::Denied,
            })
        })
    }
}

pub(super) struct Conversation {
    id: Uuid,
    service: StandaloneQaService,
    registry: Arc<AttachmentRegistry>,
    watcher: tokio::task::JoinHandle<()>,
    pub voice: Option<SessionId>,
    current_voice: Arc<AtomicBool>,
}

impl Conversation {
    pub fn new(backend: &OpenLessBackend, sender: Sender<Message>) -> Self {
        let registry = Arc::new(AttachmentRegistry::default());
        let service = backend.create_standalone_ask(
            Arc::new(AppContext),
            Arc::new(AppContext),
            Arc::new(attachments::AttachmentPort(registry.clone())),
        );
        let id = service.open();
        registry.open_conversation(&id.to_string());
        let mut events = service.subscribe();
        let watcher = tokio::spawn(async move {
            use tokio::sync::broadcast::error::RecvError;
            loop {
                match events.recv().await {
                    Err(RecvError::Closed) => break,
                    Ok(event) if event.conversation_id != id => continue,
                    _ => {}
                }
                if sender.send(Message::AskChanged).await.is_err() {
                    break;
                }
                tokio::time::sleep(std::time::Duration::from_millis(16)).await;
                while events.try_recv().is_ok() {}
                if sender.send(Message::AskChanged).await.is_err() {
                    break;
                }
            }
        });
        Self {
            id,
            service,
            registry,
            watcher,
            voice: None,
            current_voice: Default::default(),
        }
    }

    pub fn cancel_voice(&mut self, backend: &Arc<OpenLessBackend>) {
        self.current_voice.store(false, Ordering::Release);
        if let Some(id) = self.voice.take() {
            let backend = backend.clone();
            tokio::spawn(async move {
                let _ = backend.cancel_dictation(Some(id)).await;
            });
        }
    }
}

impl Drop for Conversation {
    fn drop(&mut self) {
        self.watcher.abort();
        self.service.end_all();
    }
}

async fn attach(
    service: &StandaloneQaService,
    registry: &AttachmentRegistry,
    id: Uuid,
    path: PathBuf,
) -> anyhow::Result<()> {
    let name = path
        .file_name()
        .and_then(|s| s.to_str())
        .ok_or_else(|| anyhow::anyhow!("Invalid file name"))?
        .to_owned();
    let kind = attachments::kind(&name).map_err(attachments::attachment_error)?;
    let bytes = tokio::task::spawn_blocking(move || -> anyhow::Result<Vec<u8>> {
        let file = std::fs::File::open(path)?;
        let info = file.metadata()?;
        anyhow::ensure!(
            info.is_file() && info.len() <= kind.max_bytes() as u64,
            "Invalid attachment size"
        );
        let mut bytes = Vec::new();
        file.take(kind.max_bytes() as u64 + 1)
            .read_to_end(&mut bytes)?;
        anyhow::ensure!(bytes.len() <= kind.max_bytes(), "Invalid attachment size");
        Ok(bytes)
    })
    .await??;
    let scope = registry
        .scope(&id.to_string())
        .map_err(attachments::attachment_error)?;
    let pending = scope
        .begin_file(name, kind)
        .map_err(attachments::attachment_error)?;
    service.publish_attachment(id, attachments::metadata(pending.metadata())?, true)?;
    let _slot = pending
        .processing_slot()
        .await
        .map_err(attachments::attachment_error)?;
    let mut cancel = pending.cancellation();
    let result = tokio::select! {
        _ = cancel.changed() => return Ok(()),
        result = attachments::prepare(kind, bytes) => result,
    };
    if let Some(item) = pending.finish(result) {
        service.publish_attachment(id, attachments::metadata(&item)?, false)?;
    }
    Ok(())
}

// Mirrors the product hold in the shared Ask API and both native hosts.
pub(super) const AVAILABLE: bool = false;

impl Desktop {
    pub(super) fn open_ask_panel(&mut self, cx: &mut Context<Self>) {
        if !AVAILABLE {
            self.notice = Some(self.t("common.comingSoon"));
            return;
        }
        use gpui::{
            AppContext, Bounds, TitlebarOptions, WindowBounds, WindowKind, WindowOptions, px, size,
        };
        use gpui_component::Root;
        if let Some(handle) = self.ask_panel {
            if handle
                .update(cx, |_, window, _| window.activate_window())
                .is_ok()
            {
                return;
            }
        }
        let bounds = Bounds::centered(None, size(px(540.), px(490.)), cx);
        let options = WindowOptions {
            kind: WindowKind::Floating,
            titlebar: Some(TitlebarOptions {
                title: Some(self.t("qa.title").into()),
                ..Default::default()
            }),
            window_min_size: Some(size(px(390.), px(320.))),
            window_bounds: Some(WindowBounds::Windowed(bounds)),
            ..Default::default()
        };
        let backend = self.backend.clone();
        let mut prefs = self.settings.clone();
        prefs.onboarding_completed = true;
        let (sender, receiver) = async_channel::bounded(64);
        let panel = cx.open_window(options, move |window, cx| {
            let view = cx.new(|cx| {
                let mut view = Self::new(backend, prefs, sender, receiver, window, cx);
                view.detached = true;
                view.navigate(super::Page::Ask, window, cx);
                view.input.update(cx, |field, cx| field.focus(window, cx));
                cx.on_release(|view, _| {
                    if let Some(ask) = view.ask.as_mut() {
                        ask.cancel_voice(&view.backend);
                    }
                })
                .detach();
                view
            });
            cx.new(|cx| Root::new(view, window, cx))
        });
        match panel {
            Ok(handle) => self.ask_panel = Some(handle),
            Err(error) => self.notice = Some(error.to_string()),
        }
    }

    pub(super) fn submit_ask(&mut self, text: String, cx: &mut Context<Self>) {
        if !AVAILABLE {
            return;
        }
        let Some(chat) = self.ask.as_ref() else {
            return;
        };
        let service = chat.service.clone();
        let conversation_id = chat.id;
        self.clear_on_success = Some((self.page, text.clone(), String::new()));
        self.perform(cx, async move {
            let state = service.snapshot(conversation_id)?;
            service
                .submit(AskSubmit {
                    conversation_id,
                    client_request_id: Uuid::new_v4().to_string(),
                    text,
                    attachment_ids: state
                        .attachments
                        .iter()
                        .map(|item| item.attachment_id)
                        .collect(),
                    options: AskOptions {
                        deep_thinking: false,
                    },
                })
                .await?;
            Ok(())
        });
    }

    fn voice_input(&mut self, cx: &mut Context<Self>) {
        let Some(chat) = self.ask.as_mut() else {
            return;
        };
        let backend = self.backend.clone();
        let sender = self.sender.clone();
        if let Some(id) = chat.voice {
            self.perform(cx, async move {
                let result = backend.stop_dictation_session(id).await;
                let text = result
                    .as_ref()
                    .map(|result| result.polished_text.clone())
                    .unwrap_or_default();
                let _ = sender.send(Message::AskVoice(id, text)).await;
                result.map(|_| ()).map_err(Into::into)
            });
        } else if !self.pending {
            let id = SessionId::new();
            chat.voice = Some(id);
            chat.current_voice = Arc::new(AtomicBool::new(true));
            let current = chat.current_voice.clone();
            self.perform(cx, async move {
                if let Err(error) = backend
                    .start_dictation_for_ask_composer(id, || current.load(Ordering::Acquire))
                    .await
                {
                    let _ = sender.send(Message::AskVoice(id, String::new())).await;
                    return Err(error.into());
                }
                Ok(())
            });
        }
    }

    pub(super) fn ask_page(&self, window: &mut Window, cx: &mut Context<Self>) -> Div {
        if !AVAILABLE {
            return self.card().child(self.empty_state_page(
                "selectionAsk",
                EmptyStateKind::Neutral,
                self.t("nav.selectionAsk"),
                Some(self.t("common.comingSoon").into()),
                None,
            ));
        }
        let Some(chat) = self.ask.as_ref() else {
            return div();
        };
        let state = match chat.service.snapshot(chat.id) {
            Ok(state) => state,
            Err(error) => return div().child(error.to_string()),
        };
        let mut panel = div()
            .flex()
            .flex_col()
            .gap_3()
            .max_w(gpui::px(self.reading_width()))
            .when_some(self.font_family("body"), |body, family| {
                body.font_family(family)
            });
        if state.messages.is_empty() {
            panel = panel.child(
                div()
                    .p_6()
                    .child(self.t("qa.emptyTitle"))
                    .child(self.label(self.t("qa.emptyDesc"))),
            );
        }
        for message in state.messages {
            let content = message.text;
            let id = gpui::SharedString::from(message.message_id.to_string());
            let bubble = if message.role == "user" {
                self.card().bg(self.colors.muted).child(content.clone())
            } else {
                self.card()
                    .child(TextView::markdown(id.clone(), content.clone(), window, cx))
            };
            panel = panel.child(
                bubble.child(
                    self.button(
                        (id, 1usize),
                        self.t("common.copy"),
                        cx,
                        move |view, _, cx| view.copy(content.clone(), cx),
                    )
                    .justify_end(),
                ),
            );
        }
        if let Some(error) = state.turns.last().and_then(|turn| turn.error.as_ref()) {
            panel = panel.child(self.label(error.message.clone()));
        }
        for (i, file) in state.attachments.into_iter().enumerate() {
            panel = panel.child(self.row().child(file.display_name).child(self.button(
                ("remove-file", i),
                "×",
                cx,
                move |view, _, cx| {
                    if let Some(chat) = &view.ask {
                        if let Ok(scope) = chat.registry.scope(&chat.id.to_string()) {
                            scope.remove(&file.attachment_id.to_string());
                            let _ = chat
                                .service
                                .publish_attachment_removed(chat.id, file.attachment_id);
                        }
                    }
                    cx.notify();
                },
            )));
        }
        let mut controls = self
            .row()
            .child(self.button("attach", "+", cx, |view, _, cx| {
                let Some(chat) = view.ask.as_ref() else {
                    return;
                };
                let service = chat.service.clone();
                let id = chat.id;
                let registry = chat.registry.clone();
                let paths = cx.prompt_for_paths(PathPromptOptions {
                    files: true,
                    directories: false,
                    multiple: true,
                    prompt: None,
                });
                view.perform(cx, async move {
                    if let Some(paths) = paths.await?? {
                        for path in paths {
                            attach(&service, &registry, id, path).await?;
                        }
                    }
                    Ok(())
                });
            }))
            .child(self.button(
                "voice",
                self.t(if chat.voice.is_some() {
                    "qa.micStop"
                } else {
                    "qa.micLabel"
                }),
                cx,
                |view, _, cx| view.voice_input(cx),
            ));
        if !self.detached {
            controls = controls.child(self.button(
                "ask-panel",
                self.t("voiceEdit.openPanel"),
                cx,
                |view, _, cx| view.open_ask_panel(cx),
            ));
        }
        if let Some(turn_id) = state.current_turn_id {
            controls =
                controls.child(
                    self.button("stop", self.t("qa.stop"), cx, move |view, _, cx| {
                        if let Some(chat) = &view.ask {
                            if let Err(error) = chat.service.cancel(AskTurnKey {
                                conversation_id: chat.id,
                                turn_id,
                            }) {
                                view.notice = Some(error.to_string());
                            }
                        }
                        cx.notify();
                    }),
                );
        }
        panel
            .child(self.form("qa.composerSend", cx))
            .child(controls)
    }
}
