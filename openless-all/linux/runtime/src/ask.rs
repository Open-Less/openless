mod attachments;
use openless_ask_host::entry_settings;
#[cfg(test)]
mod tests;
use openless_ask_host::wire;

use openless_ask_host::{
    access::Change,
    context::{DesktopContext, ReadPermissions as Permissions},
    native::NativeAsk,
};
use openless_core::{
    ask::{self, AskTurnKey, StandaloneQaService},
    BackendError, BackendErrorCode, OpenLessBackend,
};
use serde_json::{json, Value};
use std::sync::{Arc, Mutex};
use uuid::Uuid;

struct AskInput;

impl openless_ask_host::native::ExternalInput for AskInput {
    fn capture(
        &self,
        context: Arc<openless_ask_host::context::DesktopContext>,
        owner: uuid::Uuid,
    ) -> Option<std::pin::Pin<Box<dyn std::future::Future<Output = ()> + Send>>> {
        use openless_core::ask_context::{AppMetadata, DesktopAppScope, DesktopApps};
        if !context.app_metadata_allowed() {
            return None;
        }
        Some(Box::pin(async move {
            let _ = tokio::task::spawn_blocking(move || {
                let captured = context.capture_before_activation(uuid::Uuid::new_v4(), || {
                    let front = openless_linux_host::detect_active_input_app()?;
                    let apps = openless_linux_host::window_inventory().map(|list| {
                        DesktopApps::new(
                            DesktopAppScope::VisibleOrMinimizedWindowOwners,
                            list.into_iter()
                                .filter(|app| !app.app_id.to_lowercase().contains("openless"))
                                .filter_map(|app| AppMetadata::new(&app.app_id, Some(&app.app_id))),
                        )
                    });
                    if openless_linux_host::detect_active_input_app()?.id != front.id {
                        return None;
                    }
                    Some((AppMetadata::new(&front.name, Some(&front.id)), apps))
                });
                if let Some(captured) = captured {
                    context.record_invocation(owner, captured);
                }
            })
            .await;
        }))
    }
}

pub(super) struct AskHost {
    service: StandaloneQaService,
    registry: Arc<openless_core::ask_attachment::AttachmentRegistry>,
    context: Arc<DesktopContext>,
    pub(super) gui: Arc<NativeAsk>,
    gate: Mutex<()>,
    fence: ask::AskSessionFence,
    backend: Arc<OpenLessBackend>,

    revoking: std::sync::atomic::AtomicUsize,
}
impl AskHost {
    pub fn new(backend: Arc<OpenLessBackend>) -> Self {
        let gui = NativeAsk::bind_input(&backend, Some(Arc::new(AskInput)), None);
        let context = gui.context();
        let registry = Arc::new(openless_core::ask_attachment::AttachmentRegistry::default());
        Self {
            gui,
            service: backend.create_standalone_ask(
                context.clone(),
                context.clone(),
                Arc::new(openless_ask_host::attachments::AttachmentPort(
                    registry.clone(),
                )),
            ),
            registry,
            context,
            gate: Mutex::new(()),
            fence: Default::default(),
            revoking: std::sync::atomic::AtomicUsize::new(0),

            backend,
        }
    }
    pub fn revoke_fast(&self) {
        self.revoking
            .fetch_add(1, std::sync::atomic::Ordering::AcqRel);
        self.fence.revoke();

        self.service.cancel_active_turns();
    }
    pub fn finish_revoke(&self) {
        self.revoke();
        self.revoking
            .fetch_sub(1, std::sync::atomic::Ordering::AcqRel);
    }
    pub fn revoke(&self) {
        let _gate = self.gate.lock().unwrap();
        self.clear();
    }
    fn clear(&self) {
        self.fence.revoke();
        self.service.cancel_active_turns();
        if let Some(id) = self.service.current() {
            self.context.close_conversation(id);
        }
        self.service.end_all();
        self.registry.clear();
    }
    fn open(&self, fresh: bool) -> Result<Uuid, BackendError> {
        self.backend.ensure_runtime_ready()?;
        let _gate = self.gate.lock().unwrap();
        if self.revoking.load(std::sync::atomic::Ordering::Acquire) != 0 {
            return Err(error(
                BackendErrorCode::Busy,
                "Ask lifecycle cleanup is pending",
            ));
        }
        if fresh
            && self.backend.get_preferences().qa_save_history
            && !self.service.current_is_transient()
        {
            self.fence.revoke();
            self.service.cancel_active_turns();
            if let Some(id) = self.service.current() {
                self.context.close_conversation(id);
            }
            let id = self.service.new_conversation();
            self.context.open_conversation(id);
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
        self.context.open_conversation(id);
        self.registry.open_conversation(&id.to_string());
        Ok(id)
    }
    fn require(&self, id: Uuid) -> Result<(), BackendError> {
        self.backend.ensure_runtime_ready()?;
        if self.revoking.load(std::sync::atomic::Ordering::Acquire) != 0 {
            return Err(error(
                BackendErrorCode::Busy,
                "Ask lifecycle cleanup is pending",
            ));
        }
        if self.service.current() == Some(id) {
            Ok(())
        } else {
            Err(error(
                BackendErrorCode::InvalidState,
                "askConversationUnavailable",
            ))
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
        if self.revoking.load(std::sync::atomic::Ordering::Acquire) != 0 {
            return Err(error(
                BackendErrorCode::Busy,
                "Ask lifecycle cleanup is pending",
            ));
        }
        let runtime = host
            .runtime
            .as_ref()
            .ok_or_else(|| error(BackendErrorCode::InvalidState, "Runtime unavailable"))?;
        match command {
            "ask_window_open" => {
                self.open(false)?;
                if !host.headless {
                    runtime.block_on(self.backend.services().qa.show())?;
                }
                Ok(Value::Null)
            }
            "ask_current" => {
                let mut status = json!({});
                status["conversationId"] = json!(self.service.current());
                status["themeMode"] = json!(self.backend.get_preferences().theme_mode);
                status["platform"] = json!("linux");
                Ok(status)
            }
            "ask_new_conversation" => {
                let id = self.open(true)?;

                Ok(json!({"conversationId":id}))
            }
            "ask_get_context_permission" => Ok(json!(self.gui.access().apps)),
            "ask_get_read_permissions" => Ok(json!(self.gui.access().read)),
            "ask_set_context_permission" | "ask_set_read_permissions" => {
                let change = if command == "ask_set_context_permission" {
                    Change::Apps(arg(args, "allowed")?)
                } else {
                    let read: Permissions = arg(args, "permissions")?;
                    if read.browser_tab || read.browser_selection {
                        return Err(error(
                            BackendErrorCode::Unsupported,
                            "Linux browser context capture is unavailable",
                        ));
                    }
                    Change::Read(read)
                };
                let _gate = self.gate.lock().unwrap();
                self.fence.revoke();
                self.service.cancel_active_turns();
                runtime.block_on(self.gui.update_access(&self.backend, change))?;
                let _ = host.host_events.try_send(crate::DesktopEvent::Refresh);
                if command == "ask_set_context_permission" {
                    Ok(Value::Null)
                } else {
                    Ok(json!(self.gui.access().read))
                }
            }
            "ask_get_entry_settings" => self
                .gui
                .settings()
                .read()
                .map(|value| json!(value))
                .map_err(|_| error(BackendErrorCode::Persistence, "askEntrySettingsUnavailable")),
            "ask_set_entry_settings" => self
                .gui
                .settings()
                .write(arg(args, "settings")?)
                .map(|value| json!(value))
                .map_err(|_| error(BackendErrorCode::Persistence, "askEntrySettingsUnavailable")),
            "ask_window_hide" => {
                if !self.backend.get_preferences().qa_save_history
                    || self.service.current_is_transient()
                {
                    self.revoke();
                }
                if !host.headless {
                    runtime.block_on(self.backend.services().qa.dismiss())?;
                }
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
                        value["turnReference"] = self
                            .context
                            .reference_snapshot(id)
                            .map(|mut reference| {
                                if let Some(fields) = reference.as_object_mut() {
                                    fields.remove("text");
                                }
                                reference
                            })
                            .unwrap_or(Value::Null);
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
                            if !self.context.reference_submission_allowed(id) {
                                return Err(error(
                                    BackendErrorCode::InvalidState,
                                    "askReferenceNewConversationRequired",
                                ));
                            }
                            let reference = self.context.submission_guard(id);
                            let transient = self.service.current_is_transient();
                            let backend = self.backend.clone();
                            self.fence.issue().requiring(move || {
                                reference()
                                    && (transient || backend.get_preferences().qa_save_history)
                            })
                        };
                        let settings = self.gui.settings().read().map_err(|_| {
                            error(BackendErrorCode::Persistence, "askEntrySettingsUnavailable")
                        })?;
                        let preparation = ask::AskPreparation {
                            selection: ask::ExternalSelection::Unavailable,
                            writer: None,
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

                        self.context.open_conversation(next);
                        self.context.set_manual_reference(next, text);
                        Ok(
                            json!({"conversationId":next,"source":"userProvided","characters":characters,"temporary":true}),
                        )
                    }
                    "ask_revoke_turn_reference" => {
                        let _gate = self.gate.lock().unwrap();
                        self.require(id)?;
                        if self.context.has_reference_scope(id) {
                            self.clear();
                        }
                        Ok(Value::Null)
                    }
                    "ask_expand_chat" => {
                        self.service.snapshot(id)?;
                        runtime.block_on(self.backend.services().qa.show())?;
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
                        self.backend
                            .request_host_action(openless_core::HostAction::OpenExternalUrl(url))?;
                        Ok(Value::Null)
                    }
                    _ => self.attachment_command(runtime, command, id, args),
                }
            }
        }
    }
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
pub(super) fn pdf_worker() -> i32 {
    attachments::pdf_worker()
}
