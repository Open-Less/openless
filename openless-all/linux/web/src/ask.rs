//! Standalone Ask bindings for the Linux HTTP/Qt host. Uses the same Core
//! service and public wire encoder as Tauri; never falls back to legacy QA.
mod attachments;
mod desktop;
#[path = "../../../app/crates/openless-tauri-shared/src/ask_window/entry_settings.rs"]
mod entry_settings;
#[cfg(test)]
mod tests;
#[path = "../../../app/crates/openless-tauri-shared/src/ask_window/wire.rs"]
mod wire;

use futures_util::future::BoxFuture;
use openless_core::assistant_api::{
    AssistantContextProvider, AssistantContextQuery, AssistantContextResult,
};
use openless_core::{
    ask::{self, AskTurnKey, StandaloneQaService},
    BackendError, BackendErrorCode, OpenLessBackend,
};
use serde::{Deserialize, Serialize};
use serde_json::{json, Value};
use std::{
    path::PathBuf,
    sync::{Arc, Mutex},
};
use uuid::Uuid;

#[derive(Debug, Clone, Copy, Default, Serialize, Deserialize, PartialEq, Eq)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
struct Permissions {
    browser_tab: bool,
    browser_selection: bool,
    voice_history: bool,
}
#[derive(Default)]
struct ContextState {
    allowed: bool,
    permissions: Permissions,
    reference: Option<(Uuid, String)>,
}
struct Context {
    state: Mutex<ContextState>,
}
impl Context {
    fn reference(&self, id: Uuid) -> Option<String> {
        self.state
            .lock()
            .unwrap()
            .reference
            .as_ref()
            .filter(|(current, _)| *current == id)
            .map(|(_, text)| text.clone())
    }
}
impl openless_core::ask_context::ContextProvider for Context {
    fn context_for_turn(&self, _: Uuid) -> openless_core::ask_context::TurnContext {
        // A GUI click is not an external invocation. Do not pass the Ask window
        // itself off as the user's foreground application.
        openless_core::ask_context::TurnContext::build(
            chrono::Local::now().fixed_offset(),
            Default::default(),
            None,
        )
    }
}
impl ask::ContextProvider for Context {
    fn has_turn_reference(&self, turn: AskTurnKey) -> bool {
        self.reference(turn.conversation_id).is_some()
    }
    fn context(
        &self,
        turn: AskTurnKey,
        cancel: ask::AskCancellation,
    ) -> BoxFuture<'_, Result<ask::AskContext, BackendError>> {
        Box::pin(async move {
            if cancel.is_cancelled() {
                return Err(error(BackendErrorCode::Cancelled, "askCancelled"));
            }
            let context = openless_core::ask_context::ContextProvider::context_for_turn(
                self,
                turn.conversation_id,
            );
            Ok(ask::AskContext {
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
impl AssistantContextProvider for Context {
    fn turn_reference(
        &self,
        key: AskTurnKey,
        _: ask::AskCancellation,
    ) -> BoxFuture<'_, Result<Option<AssistantContextResult>, BackendError>> {
        let reference = self.reference(key.conversation_id);
        Box::pin(async move {
            Ok(reference.map(|text| AssistantContextResult::Available {
                data: json!({"text":text}),
                source: "userProvided".into(),
                as_of: chrono::Utc::now().to_rfc3339(),
            }))
        })
    }
    fn read(
        &self,
        _: AskTurnKey,
        query: AssistantContextQuery,
        cancel: ask::AskCancellation,
    ) -> BoxFuture<'_, Result<AssistantContextResult, BackendError>> {
        Box::pin(async move {
            if cancel.is_cancelled() {
                return Err(error(BackendErrorCode::Cancelled, "askCancelled"));
            }
            let state = self.state.lock().unwrap();
            Ok(match query {
                AssistantContextQuery::CurrentTime => AssistantContextResult::Available {
                    data: json!({"iso8601":chrono::Local::now().to_rfc3339()}),
                    source: "deviceClock".into(),
                    as_of: chrono::Utc::now().to_rfc3339(),
                },
                AssistantContextQuery::System => AssistantContextResult::Available {
                    data: json!({"platform":"linux"}),
                    source: "host".into(),
                    as_of: chrono::Utc::now().to_rfc3339(),
                },
                AssistantContextQuery::ForegroundApp if state.allowed => {
                    AssistantContextResult::Unavailable {
                        reason: "noExternalInvocation".into(),
                    }
                }
                _ => AssistantContextResult::Denied,
            })
        })
    }
}

pub(super) struct AskHost {
    service: StandaloneQaService,
    registry: Arc<openless_core::ask_attachment::AttachmentRegistry>,
    context: Arc<Context>,
    gate: Mutex<()>,
    fence: ask::AskSessionFence,
    settings: entry_settings::AskEntrySettingsStore,
    permission_path: PathBuf,
    backend: Arc<OpenLessBackend>,
    pub(super) desktop: Arc<desktop::Desktop>,
    text_access: Arc<openless_linux_host::TextAccess>,
    revoking: std::sync::atomic::AtomicUsize,
}
impl AskHost {
    pub fn new(
        backend: Arc<OpenLessBackend>,
        directory: PathBuf,
        text_access: Arc<openless_linux_host::TextAccess>,
        runtime: tokio::runtime::Handle,
    ) -> Self {
        let registry = Arc::new(openless_core::ask_attachment::AttachmentRegistry::default());
        let permission_path = directory.join("ask-app-context.json");
        let allowed = std::fs::read(&permission_path)
            .ok()
            .and_then(|bytes| serde_json::from_slice(&bytes).ok())
            .unwrap_or(false);
        let context = Arc::new(Context {
            state: Mutex::new(ContextState {
                allowed,
                ..Default::default()
            }),
        });
        Self {
            service: backend.create_standalone_ask(
                context.clone(),
                context.clone(),
                Arc::new(attachments::AttachmentPort(registry.clone())),
            ),
            registry,
            context,
            gate: Mutex::new(()),
            fence: Default::default(),
            settings: entry_settings::AskEntrySettingsStore::load(Some(
                directory.join(entry_settings::AskEntrySettingsStore::FILE_NAME),
            )),
            permission_path,
            revoking: std::sync::atomic::AtomicUsize::new(0),
            desktop: desktop::Desktop::new(backend.clone(), runtime),
            text_access,
            backend,
        }
    }
    pub fn subscribe(&self) -> tokio::sync::broadcast::Receiver<Arc<ask::AskEvent>> {
        self.service.subscribe()
    }
    pub fn revoke_fast(&self) {
        self.revoking.fetch_add(1,std::sync::atomic::Ordering::AcqRel);
        self.fence.revoke();
        self.desktop.session(None);
        self.service.cancel_active_turns();
    }
    pub fn finish_revoke(&self){self.revoke();self.revoking.fetch_sub(1,std::sync::atomic::Ordering::AcqRel);}
    pub fn revoke(&self) {
        let _gate = self.gate.lock().unwrap();
        self.clear();
    }
    fn clear(&self) {
        self.desktop.session(None);
        self.fence.revoke();
        self.service.cancel_active_turns();
        self.service.end_all();
        self.registry.clear();
        self.context.state.lock().unwrap().reference = None;
    }
    fn open(&self, fresh: bool) -> Result<Uuid, BackendError> {
        self.backend.ensure_runtime_ready()?;
        let _gate = self.gate.lock().unwrap();
        if self.revoking.load(std::sync::atomic::Ordering::Acquire)!=0{return Err(error(BackendErrorCode::Busy,"Ask lifecycle cleanup is pending"));}
        if fresh
            && self.backend.get_preferences().qa_save_history
            && !self.service.current_is_transient()
        {
            // Keep already-claimed native operations observable just as Tauri
            // does. Revocation prevents new effects, not their final receipts.
            self.fence.revoke();
            self.service.cancel_active_turns();
            self.context.state.lock().unwrap().reference = None;
            let id = self.service.new_conversation();
            self.registry.open_conversation(&id.to_string());
            return Ok(id);
        }
        if fresh {
            self.clear();
        }
        let id = if let Some(id) = self.service.current() {
            id
        } else if self.backend.get_preferences().qa_save_history {
            self.service.open()
        } else {
            self.service.open_transient()
        };
        self.registry.open_conversation(&id.to_string());
        Ok(id)
    }
    fn require(&self, id: Uuid) -> Result<(), BackendError> {
        self.backend.ensure_runtime_ready()?;
        if self.revoking.load(std::sync::atomic::Ordering::Acquire)!=0{return Err(error(BackendErrorCode::Busy,"Ask lifecycle cleanup is pending"));}
        if self.service.current() == Some(id) {
            Ok(())
        } else {
            Err(error(
                BackendErrorCode::InvalidState,
                "askConversationUnavailable",
            ))
        }
    }
    pub fn show(self: &Arc<Self>, auto: bool, capture: bool) -> Result<(), BackendError> {
        if self.revoking.load(std::sync::atomic::Ordering::Acquire)!=0{return Err(error(BackendErrorCode::Busy,"Ask lifecycle cleanup is pending"));}
        let id = self.open(false)?;
        let _gate = self.gate.lock().unwrap();
        self.require(id)?;
        if openless_linux_host::session_lifecycle::capture_blocked() {
            return Err(error(BackendErrorCode::Cancelled, "askSessionChanged"));
        }
        let target = capture
            .then(|| openless_linux_host::ask_target::capture_ask_target(&self.text_access))
            .flatten();
        self.desktop.show(id, auto, target);
        Ok(())
    }
    pub fn hotkey(self: &Arc<Self>) {
        if self.desktop.is_focused() {
            self.desktop.toggle();
        } else {
            let auto = self
                .settings
                .read()
                .map(|settings| settings.auto_voice_on_open)
                .unwrap_or(false);
            if let Err(error) = self.show(auto, true) {
                log::warn!("[ask] hotkey rejected: {:?}", error.code);
            }
        }
    }
    pub fn command(
        self: &Arc<Self>,
        host: &crate::Host,
        command: &str,
        args: &Value,
    ) -> Result<Value, BackendError> {
        if openless_linux_host::session_lifecycle::capture_blocked() {
            return Err(error(BackendErrorCode::InvalidState, "askSessionChanged"));
        }
        if self.revoking.load(std::sync::atomic::Ordering::Acquire)!=0{return Err(error(BackendErrorCode::Busy,"Ask lifecycle cleanup is pending"));}
        let runtime = host
            .runtime
            .as_ref()
            .ok_or_else(|| error(BackendErrorCode::InvalidState, "Runtime unavailable"))?;
        match command {
            "ask_window_open" => {
                self.show(false, false)?;
                Ok(Value::Null)
            }
            "ask_current" => {
                let mut status = self.desktop.status();
                status["conversationId"] = json!(self.service.current());
                status["themeMode"] = json!(self.backend.get_preferences().theme_mode);
                status["platform"] = json!("linux");
                Ok(status)
            }
            "ask_new_conversation" => {
                let id = self.open(true)?;
                self.desktop.session(Some(id));
                Ok(json!({"conversationId":id}))
            }
            "ask_native_focus" => {
                let supplied: String = arg(args, "nativeToken")?;
                if !std::env::var("OPENLESS_QT_NATIVE_TOKEN")
                    .ok()
                    .filter(|token| !token.is_empty())
                    .is_some_and(|token| token == supplied)
                {
                    return Err(error(
                        BackendErrorCode::PermissionDenied,
                        "Native Ask focus report required",
                    ));
                }
                Ok(json!(self.desktop.native_focus(
                    arg(args, "sequence")?,
                    arg(args, "focused")?
                )))
            }
            "ask_sync_editor" => {
                let editor = desktop::parse_editor(args)?;
                if self.service.current().map(|id| id.to_string()).as_deref()
                    != Some(&editor.conversation_id)
                {
                    return Ok(json!(false));
                }
                Ok(json!(self.desktop.sync_editor(
                    arg(args, "focusEpoch")?,
                    arg(args, "focusRequest")?,
                    editor
                )))
            }
            "ask_ack_voice" => Ok(json!(self.desktop.acknowledge(arg(args, "recordingId")?))),
            "ask_voice_start" => Ok(json!(self.desktop.start(None))),
            "ask_voice_stop" => {
                self.desktop.stop();
                Ok(Value::Null)
            }
            "ask_voice_cancel" => {
                self.desktop.cancel();
                Ok(Value::Null)
            }
            "ask_get_context_permission" => Ok(json!(self.context.state.lock().unwrap().allowed)),
            "ask_set_context_permission" => {
                let allowed: bool = arg(args, "allowed")?;
                let _gate = self.gate.lock().unwrap();
                if !allowed {
                    self.fence.revoke();
                    self.service.cancel_active_turns();
                    self.context.state.lock().unwrap().allowed = false;
                }
                atomic_write(&self.permission_path, &json!(allowed))?;
                self.context.state.lock().unwrap().allowed = allowed;
                Ok(Value::Null)
            }
            "ask_get_read_permissions" => Ok(json!(self.context.state.lock().unwrap().permissions)),
            "ask_set_read_permissions" => {
                let permissions: Permissions = arg(args, "permissions")?;
                // These providers need invocation-bound browser/history leases;
                // never report a successful grant for an unimplemented reader.
                if permissions != Permissions::default() {
                    return Err(error(
                        BackendErrorCode::Unsupported,
                        "Linux browser/voice-history context capture is unavailable",
                    ));
                }
                self.fence.revoke();
                self.service.cancel_active_turns();
                self.context.state.lock().unwrap().permissions = permissions;
                Ok(json!(permissions))
            }
            "ask_get_entry_settings" => {
                self.settings.read().map(|value| json!(value)).map_err(|_| {
                    error(BackendErrorCode::Persistence, "askEntrySettingsUnavailable")
                })
            }
            "ask_set_entry_settings" => self
                .settings
                .write(arg(args, "settings")?)
                .map(|value| json!(value))
                .map_err(|_| error(BackendErrorCode::Persistence, "askEntrySettingsUnavailable")),
            "ask_window_hide" => {
                if !self.backend.get_preferences().qa_save_history
                    || self.service.current_is_transient()
                {
                    self.revoke();
                }
                self.desktop.hide();
                Ok(Value::Null)
            }
            _ => {
                let id: Uuid = if command == "ask_submit" {
                    arg(&args["request"], "conversationId")?
                } else {
                    arg(args, "conversationId")?
                };
                self.require(id)?;
                match command {
                    "ask_end_conversation" => {
                        let _gate = self.gate.lock().unwrap();
                        self.require(id)?;
                        self.clear();
                        Ok(Value::Null)
                    }
                    "ask_snapshot" => {
                        let mut value = wire::snapshot(self.service.snapshot(id)?);
                        value["turnReference"] = self.context.reference(id).map(|text| json!({"source":"userProvided","characters":text.chars().count(),"temporary":true})).unwrap_or(Value::Null);
                        Ok(value)
                    }
                    "ask_events" => {
                        let replay = self.service.events(id, arg(args, "afterSequence")?)?;
                        Ok(
                            json!({"events":replay.events.iter().map(wire::event).collect::<Vec<_>>(),"latestSequence":replay.latest_sequence,"truncated":replay.truncated}),
                        )
                    }
                    "ask_submit" => {
                        let request: ask::AskSubmit = arg(args, "request")?;
                        let permit = {
                            let _gate = self.gate.lock().unwrap();
                            self.require(id)?;
                            let transient = self.service.current_is_transient();
                            let backend = self.backend.clone();
                            self.fence.issue().requiring(move || {
                                transient || backend.get_preferences().qa_save_history
                            })
                        };
                        let settings = self.settings.read().map_err(|_| {
                            error(BackendErrorCode::Persistence, "askEntrySettingsUnavailable")
                        })?;
                        let (selection, writer) = if self.context.reference(id).is_none() {
                            self.desktop.preparation()
                        } else {
                            (ask::ExternalSelection::Unavailable, None)
                        };
                        let preparation = ask::AskPreparation {
                            selection,
                            writer,
                            intent_mode: match settings.intent_mode {
                                entry_settings::AskEntryIntentMode::SemanticHybrid => {
                                    ask::AskIntentMode::SemanticHybrid
                                }
                                entry_settings::AskEntryIntentMode::SeparateModel => {
                                    ask::AskIntentMode::SeparateModel
                                }
                                entry_settings::AskEntryIntentMode::MainModelTool => {
                                    ask::AskIntentMode::MainModelTool
                                }
                            },
                            ..Default::default()
                        };
                        let turn = runtime.block_on(self.service.submit_prepared_guarded(
                            request,
                            || async { Ok(preparation) },
                            || {
                                !host.shutdown.is_requested()
                                    && !openless_linux_host::session_lifecycle::capture_blocked()
                            },
                            permit,
                        ))?;
                        Ok(json!({"turnId":turn}))
                    }
                    "ask_cancel" => {
                        self.service.cancel(AskTurnKey {
                            conversation_id: id,
                            turn_id: arg(args, "turnId")?,
                        })?;
                        Ok(Value::Null)
                    }
                    "ask_set_turn_reference" => {
                        let text: String = arg(args, "text")?;
                        if text.trim().is_empty() {
                            return Err(error(
                                BackendErrorCode::InvalidArgument,
                                "askReferenceEmpty",
                            ));
                        }
                        if !openless_core::browser_scene::valid_reference_text(&text) {
                            return Err(error(
                                BackendErrorCode::InvalidArgument,
                                "askReferenceLimit",
                            ));
                        }
                        let _gate = self.gate.lock().unwrap();
                        self.require(id)?;
                        self.clear();
                        let next = self.service.open_transient();
                        self.registry.open_conversation(&next.to_string());
                        let characters = text.chars().count();
                        self.desktop.session(Some(next));
                        self.context.state.lock().unwrap().reference = Some((next, text));
                        Ok(
                            json!({"conversationId":next,"source":"userProvided","characters":characters,"temporary":true}),
                        )
                    }
                    "ask_revoke_turn_reference" => {
                        let _gate = self.gate.lock().unwrap();
                        self.require(id)?;
                        if self.context.reference(id).is_some() {
                            self.clear();
                        }
                        Ok(Value::Null)
                    }
                    "ask_expand_chat" => {
                        self.service.snapshot(id)?;
                        let _ = host.host_events.send(("ask:expand".into(), "{}".into()));
                        Ok(Value::Null)
                    }
                    "ask_open_source" => {
                        let url = self.service.source_url(
                            AskTurnKey {
                                conversation_id: id,
                                turn_id: arg(args, "turnId")?,
                            },
                            &arg::<String>(args, "sourceId")?,
                        )?;
                        let _ = host.host_events.send((
                            "host:action".into(),
                            json!({"action":"openUrl","url":url}).to_string(),
                        ));
                        Ok(Value::Null)
                    }
                    _ => self.attachment_command(runtime, command, id, args),
                }
            }
        }
    }
}
fn atomic_write(path: &std::path::Path, value: &Value) -> Result<(), BackendError> {
    use std::io::Write;
    let save = || -> std::io::Result<()> {
        let mut file = tempfile::NamedTempFile::new_in(path.parent().unwrap())?;
        file.write_all(&serde_json::to_vec(value)?)?;
        file.as_file().sync_all()?;
        file.persist(path).map_err(|error| error.error)?;
        Ok(())
    };
    save().map_err(|_| {
        error(
            BackendErrorCode::Persistence,
            "Could not save Ask permissions",
        )
    })
}
fn arg<T: serde::de::DeserializeOwned>(args: &Value, name: &str) -> Result<T, BackendError> {
    serde_json::from_value(args.get(name).cloned().unwrap_or(Value::Null))
        .map_err(|_| error(BackendErrorCode::InvalidArgument, "Invalid Ask argument"))
}
fn error(code: BackendErrorCode, message: &str) -> BackendError {
    BackendError::new(code, message)
}

pub(super) fn dispatch(
    host: &crate::Host,
    command: &str,
    args: &Value,
) -> Option<Result<Value, BackendError>> {
    if !command.starts_with("ask_") {
        return None;
    }
    Some(
        host.ask
            .as_ref()
            .ok_or_else(|| error(BackendErrorCode::InvalidState, "Backend unavailable"))
            .and_then(|ask| ask.command(host, command, args)),
    )
}
pub(super) fn public_event(event: &ask::AskEvent) -> Value {
    wire::event(event)
}
pub(super) fn public_error(error: BackendError) -> Value {
    wire::error(error)
}
pub(super) fn pdf_worker() -> i32 {
    attachments::pdf_worker()
}
