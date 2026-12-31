use std::io::{BufRead, Read, Write};
use std::os::unix::net::UnixStream;
use std::sync::atomic::AtomicUsize;
use std::path::{Path, PathBuf};
use std::process::{Command, Stdio};
use std::sync::Arc;
use std::time::{Duration, Instant};

use serde_json::{json, Value};

mod terminal_capture;
pub(super) mod transport;

/// Explicit `OPENLESS_CTL_SOCKET` overrides only when non-empty and absolute;
/// otherwise the control socket shares the resolved runtime directory with
/// the instance socket so both always live side by side.
pub fn ctl_socket_path() -> PathBuf {
    if let Ok(explicit) = std::env::var("OPENLESS_CTL_SOCKET") {
        if Path::new(&explicit).is_absolute() {
            return PathBuf::from(explicit);
        }
    }
    crate::paths::LinuxPaths::current()
        .map(|paths| paths.runtime_dir.join("openless-ctl.sock"))
        .unwrap_or_else(|_| {
            crate::paths::fallback_runtime_dir(
                std::env::var("TMPDIR").ok().as_deref(),
                unsafe { libc::geteuid() },
            )
            .join("openless-ctl.sock")
        })
}

pub(crate) fn spawn_server(host: Arc<crate::Host>) -> Option<Arc<transport::SocketLease>> {
    let path = ctl_socket_path();
    let (listener, lease) = match transport::bind(&path) {
        Ok(bound) => bound,
        Err(error) => {
            eprintln!(
                "[linux] control socket unavailable ({}): {error}",
                path.display()
            );
            return None;
        }
    };
    println!("[linux] control socket ready: {}", path.display());
    let listener_lease = lease.clone();
    let thread = std::thread::Builder::new()
        .name("openless-ctl".into())
        .spawn(move || {
            let clients = Arc::new(AtomicUsize::new(0));
            for stream in listener.incoming().flatten() {
                if transport::same_user(&stream).is_err() {
                    continue;
                }
                let Some(permit) = transport::ClientPermit::acquire(&clients) else {
                    continue;
                };
                let host = Arc::clone(&host);
                let lease = listener_lease.clone();
                let _ = std::thread::Builder::new()
                    .name("openless-ctl-client".into())
                    .spawn(move || {
                        let _permit = permit;
                        handle_client(stream, host, lease);
                    });
            }
        });
    match thread {
        Ok(_) => Some(lease),
        Err(error) => {
            eprintln!("[linux] control listener failed to start: {error}");
            None
        }
    }
}

pub(super) fn write_json_line(stream: &mut UnixStream, value: &Value) -> std::io::Result<()> {
    let mut bytes = serde_json::to_vec(value).unwrap_or_else(|_| b"{\"ok\":false}".to_vec());
    bytes.push(b'\n');
    stream.write_all(&bytes)?;
    stream.flush()
}

pub(super) fn handle_client(
    mut stream: UnixStream,
    host: Arc<crate::Host>,
    _lease: Arc<transport::SocketLease>,
) {
    if stream
        .set_write_timeout(Some(Duration::from_secs(120)))
        .is_err()
    {
        return;
    }
    let line = match transport::read_request(&mut stream, Duration::from_secs(10)) {
        Ok(line) => line,
        Err(error) => {
            let _ = write_json_line(
                &mut stream,
                &json!({ "ok": false, "error": error.to_string() }),
            );
            return;
        }
    };
    let request = match serde_json::from_str::<Value>(line.trim()) {
        Ok(request) => request,
        Err(error) => {
            let _ = write_json_line(
                &mut stream,
                &json!({ "ok": false, "error": format!("invalid json: {error}") }),
            );
            return;
        }
    };
    let cmd = request
        .get("cmd")
        .and_then(Value::as_str)
        .unwrap_or_default();
    if cmd == "shutdown" {
        let _ = write_json_line(&mut stream, &json!({ "ok": true, "stopping": true }));
        host.shutdown.request();
        return;
    }
    if host.shutdown.is_requested() {
        let _ = write_json_line(
            &mut stream,
            &json!({"ok":false,"error":"Backend is shutting down"}),
        );
        return;
    }
    if cmd == "events" {
        if let Err(error) = crate::recording_events::serve(&mut stream, &host) {
            log::debug!("control event subscriber closed: {error}");
        }
        return;
    }
    if cmd == "tty_dictate" {
        let response = terminal_capture::run(&mut stream, &host, &request);
        let _ = write_json_line(&mut stream, &response);
        return;
    }
    if cmd == "ask_stream" {
        handle_ask_stream(&mut stream, &host, &request);
        return;
    }
    let response = handle_request(&host, &request);
    let _ = write_json_line(&mut stream, &response);
}

fn handle_ask_stream(stream: &mut UnixStream, host: &crate::Host, request: &Value) {
    let Some(backend) = host.backend.as_ref() else {
        let _ = write_json_line(
            stream,
            &json!({ "ok": false, "error": "backend unavailable" }),
        );
        return;
    };
    let Some(runtime) = host.runtime.as_ref() else {
        let _ = write_json_line(
            stream,
            &json!({ "ok": false, "error": "runtime unavailable" }),
        );
        return;
    };
    let mut subscription = backend.subscribe();
    let voice = request
        .get("voice")
        .and_then(Value::as_bool)
        .unwrap_or(false);
    if voice {
        if let Err(error) = runtime.block_on(backend.services().qa.toggle_recording()) {
            let _ = write_json_line(stream, &json!({ "ok": false, "error": error.to_string() }));
            return;
        }
    } else {
        let question = request
            .get("question")
            .and_then(Value::as_str)
            .map(str::trim)
            .unwrap_or_default();
        if question.is_empty() {
            let _ = write_json_line(
                stream,
                &json!({ "ok": false, "error": "question is empty" }),
            );
            return;
        }
        if let Err(error) =
            runtime.block_on(backend.services().qa.submit_text(question.to_string()))
        {
            let _ = write_json_line(stream, &json!({ "ok": false, "error": error.to_string() }));
            return;
        }
    }

    let deadline = Instant::now() + Duration::from_secs(120);
    let mut streamed = String::new();
    while Instant::now() < deadline {
        match runtime.block_on(async {
            tokio::time::timeout(Duration::from_millis(250), subscription.recv()).await
        }) {
            Ok(Ok(event)) => {
                if let openless_core::BackendEventKind::QaState(qa) = event.kind {
                    use openless_core::QaStateKind;
                    match qa.kind {
                        QaStateKind::AnswerDelta => {
                            if let Some(chunk) = qa.chunk.filter(|c| !c.is_empty()) {
                                streamed.push_str(&chunk);
                                if write_json_line(stream, &json!({ "delta": chunk })).is_err() {
                                    return;
                                }
                            }
                        }
                        QaStateKind::Answer => {
                            let answer = qa
                                .messages
                                .as_deref()
                                .and_then(|msgs| {
                                    msgs.iter()
                                        .rev()
                                        .find(|m| m.role == "assistant")
                                        .map(|m| m.content.clone())
                                })
                                .filter(|text| !text.is_empty())
                                .unwrap_or_else(|| streamed.clone());
                            let _ = write_json_line(
                                stream,
                                &json!({ "ok": true, "answer": answer, "streamed": !streamed.is_empty() }),
                            );
                            return;
                        }
                        QaStateKind::Error => {
                            let msg = qa.error.unwrap_or_else(|| "QA failed".into());
                            let _ = write_json_line(stream, &json!({ "ok": false, "error": msg }));
                            return;
                        }
                        QaStateKind::Cancelled => {
                            let _ = write_json_line(
                                stream,
                                &json!({ "ok": false, "error": "QA cancelled" }),
                            );
                            return;
                        }
                        _ => {}
                    }
                }
            }
            Ok(Err(
                openless_core::EventRecvError::Lagged(_) | openless_core::EventRecvError::Empty,
            )) => continue,
            Ok(Err(openless_core::EventRecvError::Closed)) => break,
            Err(_) => continue,
        }
    }
    let _ = write_json_line(stream, &json!({ "ok": false, "error": "QA timed out" }));
}

fn session_kind(headless: bool) -> &'static str {
    if headless {
        openless_linux_host::LinuxDesktopSession::Headless.as_str()
    } else {
        openless_linux_host::LinuxDesktopSession::detect().as_str()
    }
}

pub(super) fn runtime_status(host: &crate::Host) -> Result<Value, String> {
    let status = handle_request(host, &json!({ "cmd": "status" }));
    if status["ok"] == true {
        Ok(status)
    } else {
        Err(status["error"]
            .as_str()
            .unwrap_or("Linux runtime is unavailable")
            .to_owned())
    }
}

pub(super) fn dispatch_launch_intent(
    host: &crate::Host,
    intent: openless_core::CliIntent,
) -> Value {
    if host.shutdown.is_requested() {
        return json!({"ok": false, "error": "Backend is shutting down"});
    }
    let Some(backend) = host.backend.as_ref() else {
        return json!({ "ok": false, "error": "backend unavailable" });
    };
    let Some(runtime) = host.runtime.as_ref() else {
        return json!({ "ok": false, "error": "runtime unavailable" });
    };
    if matches!(
        intent,
        openless_core::CliIntent::ToggleDictation | openless_core::CliIntent::ToggleQa
    ) {
        crate::hotkeys::stop_monitor(&host.mic_monitor);
    }
    match runtime.block_on(backend.dispatch_cli_intent(intent)) {
        Ok(outcome) => json!({ "ok": true, "outcome": outcome }),
        Err(error) => crate::control_error(error),
    }
}

pub(super) fn handle_request(host: &crate::Host, request: &Value) -> Value {
    if host.shutdown.is_requested() {
        return json!({"ok":false,"error":"Backend is shutting down"});
    }
    let cmd = request
        .get("cmd")
        .and_then(Value::as_str)
        .unwrap_or_default();
    let Some(backend) = host.backend.as_ref() else {
        return json!({ "ok": false, "error": "backend unavailable" });
    };
    let Some(runtime) = host.runtime.as_ref() else {
        return json!({ "ok": false, "error": "runtime unavailable" });
    };
    match cmd {
        "desktop_launch" => {
            let Ok(intent) =
                serde_json::from_value::<openless_core::LaunchIntent>(request["intent"].clone())
            else {
                return json!({"ok":false,"error":"Invalid launcher command"});
            };
            if host.headless {
                return match intent {
                    openless_core::LaunchIntent::ShowMain => json!({
                        "ok": false,
                        "error": "Running OpenLess instance is headless and cannot show the main window"
                    }),
                    openless_core::LaunchIntent::Cli { intent } => {
                        dispatch_launch_intent(host, intent)
                    }
                };
            }
            let event = match intent {
                openless_core::LaunchIntent::ShowMain => {
                    crate::DesktopEvent::Action(openless_core::HostAction::ShowMain)
                }
                openless_core::LaunchIntent::Cli { intent } => crate::DesktopEvent::Command(intent),
            };
            if host.host_events.try_send(event).is_ok() {
                json!({"ok": true})
            } else {
                json!({"ok": false, "error": "Desktop event queue is unavailable"})
            }
        }
        "config_call" => {
            let Some(command) = request.get("command").and_then(Value::as_str) else {
                return json!({"ok": false, "error": "configuration command is missing"});
            };
            let arguments = request
                .get("arguments")
                .cloned()
                .unwrap_or_else(|| json!({}));
            if !arguments.is_object() {
                return json!({"ok": false, "error": "arguments must be an object"});
            }
            match crate::dispatch_control(host, command, &arguments) {
                Ok(value) => json!({"ok": true, "result": value}),
                Err(error) => crate::control_error(error),
            }
        }
        "config_get" => match crate::dispatch(host, "get_settings_snapshot", &json!({})) {
            Ok(value) => json!({"ok": true, "result": value}),
            Err(error) => json!({"ok": false, "error": error}),
        },
        "config_set" => {
            let Some(edits) = request.get("edits").filter(|value| value.is_object()) else {
                return json!({"ok": false, "error": "edits must be a JSON object"});
            };
            match crate::dispatch(host, "update_setting_fields", &json!({"edits": edits})) {
                Ok(value) => json!({"ok": true, "result": value}),
                Err(error) => json!({"ok": false, "error": error}),
            }
        }
        "ping" => {
            json!({
                "ok": true,
                "version": openless_linux_host::update_check::app_version(),
                "session": session_kind(host.headless),
                "headless": host.headless,
                "socket": ctl_socket_path().display().to_string(),
            })
        }
        "status" => {
            let snap = backend.snapshot();
            let prefs = backend.get_preferences();
            let wayland = std::env::var("WAYLAND_DISPLAY").ok();
            let x11 = std::env::var("DISPLAY").ok();
            let platform = host.platform_state();
            let fcitx5 = platform.plugin()["loaded"] == true;
            let (keyring, _) = openless_linux_host::linux_access::probe_session();
            let clipboard = openless_linux_host::clipboard_candidates(
                wayland.as_deref(),
                x11.as_deref(),
                fcitx5,
            );
            let clipboard_status: Vec<Value> = clipboard.iter().map(|backend| json!({
                "backend": backend.as_str(),
                "toolPresent": *backend == openless_linux_host::ClipboardBackend::Fcitx5 || openless_linux_host::clipboard_tool_present(*backend),
            })).collect();
            let clipboard: Vec<&str> = clipboard
                .into_iter()
                .map(openless_linux_host::ClipboardBackend::as_str)
                .collect();
            let (capabilities, hotkey_diagnostics) = platform.capabilities_with_hotkeys();
            let permissions = platform.permissions();
            let tray_ready = !host.headless && host.tray_active.load(std::sync::atomic::Ordering::Acquire);
            let ibus = if host.headless { Value::Null } else { openless_linux_host::ibus::status() };
            let remote_desktop = if host.headless { Value::Null } else { openless_linux_host::remote_desktop::status() };
            json!({
                "ok": true,
                "version": openless_linux_host::update_check::app_version(),
                "session": session_kind(host.headless),
                "headless": host.headless,
                "presentation": {"tray": tray_ready, "gui": !host.headless},
                "capabilities": capabilities,
                "permissions": {
                    "microphone": crate::permission_status(permissions.microphone),
                    "accessibility": crate::permission_status(permissions.accessibility),
                },
                "hotkeyStatus": hotkey_diagnostics["effective"],
                "hotkeys": hotkey_diagnostics,
                "credentials": match runtime.block_on(backend.get_credentials_status()) {
                    Ok(status) => json!({"available": true, "status": status}),
                    Err(error) => json!({"available": false, "errorCode": format!("{:?}", error.code)}),
                },
                "sessionBusAvailable": std::env::var("DBUS_SESSION_BUS_ADDRESS")
                    .is_ok_and(|val| !val.trim().is_empty()),
                "dictationPhase": format!("{:?}", snap.dictation.phase),
                "activeSessionId": snap.dictation.session_id.map(|id| id.to_string()),
                "activeStylePackId": prefs.active_style_pack_id,
                "microphoneDevice": if prefs.microphone_device_name.is_empty() { Value::Null } else { json!(prefs.microphone_device_name) },
                "keyring": format!("{keyring:?}"),
                "socket": ctl_socket_path().display().to_string(),
                "adapters": {
                    "fcitx5": fcitx5,
                    "fcitx5Hotkeys": hotkey_diagnostics["fcitx5"]["active"],
                    "ibus": ibus["registered"] == true,
                    "ibusSelected": ibus["selected"] == true,
                    "globalShortcutsPortal": hotkey_diagnostics["globalShortcuts"]["active"],
                    "remoteDesktop": remote_desktop["enabled"] == true,
                    "x11Hotkeys": hotkey_diagnostics["x11"]["active"],
                    "atspiTextAccess": !host.headless && host.text_access.status()["enabled"] == true,
                    "tray": tray_ready,
                    "clipboardFallback": clipboard,
                    "clipboardBackendStatus": clipboard_status,
                }
            })
        }
        "toggle" => {
            let snap = backend.snapshot().dictation;
            let active = matches!(
                snap.phase,
                openless_core::DictationPhase::Starting | openless_core::DictationPhase::Recording
            );
            let result = if active {
                runtime
                    .block_on(backend.stop_dictation())
                    .map(|result| json!({ "ok": true, "action": "stopped", "text": preferred_text(&result) }))
            } else {
                crate::hotkeys::stop_monitor(&host.mic_monitor);
                runtime
                    .block_on(backend.start_dictation())
                    .map(|session| json!({ "ok": true, "action": "started", "sessionId": session.to_string() }))
            };
            match result {
                Ok(value) => value,
                Err(error) => crate::control_error(error),
            }
        }
        "start" => {
            crate::hotkeys::stop_monitor(&host.mic_monitor);
            match runtime.block_on(backend.start_dictation()) {
                Ok(session) => json!({ "ok": true, "sessionId": session.to_string() }),
                Err(error) => json!({ "ok": false, "error": error.to_string() }),
            }
        }
        "stop" => match runtime.block_on(backend.stop_dictation()) {
            Ok(result) => json!({
                "ok": true,
                "text": preferred_text(&result),
                "rawText": result.raw_text,
                "polishedText": result.polished_text,
            }),
            Err(error) => crate::control_error(error),
        },
        "cancel" => {
            let session = request
                .get("sessionId")
                .and_then(Value::as_str)
                .and_then(|value| uuid::Uuid::parse_str(value).ok())
                .map(openless_core::SessionId::from_uuid);
            match runtime.block_on(backend.cancel_dictation(session)) {
                Ok(()) => json!({ "ok": true }),
                Err(error) => json!({ "ok": false, "error": error.to_string() }),
            }
        }
        "dictate_start" => {
            crate::hotkeys::stop_monitor(&host.mic_monitor);
            let translate = request
                .get("translate")
                .and_then(Value::as_bool)
                .unwrap_or(false);
            let note = request
                .get("note")
                .and_then(Value::as_bool)
                .unwrap_or(false);
            let options = openless_core::DictationStartOptions {
                insert_text: false,
                translation_requested: translate,
                output_target: if note {
                    openless_core::DictationOutputTarget::QuickNote
                } else {
                    openless_core::DictationOutputTarget::Undecided
                },
                ..Default::default()
            };
            match runtime.block_on(backend.start_dictation_with_options(options)) {
                Ok(session) => json!({ "ok": true, "sessionId": session.to_string() }),
                Err(error) => json!({ "ok": false, "error": error.to_string() }),
            }
        }
        "dictate_finish" => {
            let Some(session_str) = request.get("sessionId").and_then(Value::as_str) else {
                return json!({ "ok": false, "error": "missing sessionId" });
            };
            let Ok(session) =
                uuid::Uuid::parse_str(session_str).map(openless_core::SessionId::from_uuid)
            else {
                return json!({ "ok": false, "error": "invalid sessionId" });
            };
            let copy = request
                .get("copy")
                .and_then(Value::as_bool)
                .unwrap_or(false);
            match runtime.block_on(backend.stop_dictation_session(session)) {
                Ok(result) => {
                    let text = preferred_text(&result);
                    let copied_via = if copy && !text.is_empty() {
                        match openless_linux_host::copy_to_system_clipboard(&text) {
                            Ok(backend) => Some(backend.as_str()),
                            Err(error)
                                if error.code
                                    == openless_core::BackendErrorCode::OutcomeUnknown =>
                            {
                                let mut reply = crate::control_error(error);
                                reply["text"] = json!(text);
                                return reply;
                            }
                            Err(_) => None,
                        }
                    } else {
                        None
                    };
                    json!({
                        "ok": true,
                        "text": text,
                        "rawText": result.raw_text,
                        "polishedText": result.polished_text,
                        "copiedVia": copied_via,
                    })
                }
                Err(error) => crate::control_error(error),
            }
        }
        "qa_start_voice" => {
            crate::hotkeys::stop_monitor(&host.mic_monitor);
            match runtime.block_on(backend.services().qa.toggle_recording()) {
                Ok(()) => json!({ "ok": true }),
                Err(error) => json!({ "ok": false, "error": error.to_string() }),
            }
        }
        "qa_cancel" => match runtime.block_on(backend.services().qa.cancel(None)) {
            Ok(()) => json!({ "ok": true }),
            Err(error) => json!({ "ok": false, "error": error.to_string() }),
        },
        "styles" => {
            let active = backend.get_preferences().active_style_pack_id;
            match backend.list_style_packs(&active) {
                Ok(packs) => {
                    let items: Vec<Value> = packs
                        .into_iter()
                        .map(|pack| {
                            json!({
                                "id": pack.id,
                                "name": pack.name,
                                "active": pack.id == active,
                                "enabled": pack.enabled,
                            })
                        })
                        .collect();
                    json!({ "ok": true, "activeStylePackId": active, "styles": items })
                }
                Err(error) => json!({ "ok": false, "error": error.to_string() }),
            }
        }
        "set_style" => {
            let Some(id) = request
                .get("id")
                .and_then(Value::as_str)
                .filter(|s| !s.is_empty())
            else {
                return json!({ "ok": false, "error": "missing style pack id" });
            };
            match backend.activate_style_pack(id) {
                Ok(pack) => json!({ "ok": true, "id": pack.id, "name": pack.name }),
                Err(error) => json!({ "ok": false, "error": error.to_string() }),
            }
        }
        "mics" => {
            let selected = backend.get_preferences().microphone_device_name;
            match runtime.block_on(backend.services().platform.microphone_devices()) {
                Ok(devices) => {
                    let items: Vec<Value> = devices
                        .into_iter()
                        .map(|device| {
                            json!({
                                "id": device.id,
                                "name": device.name,
                                "isDefault": device.is_default,
                                "selected": !selected.is_empty() && selected == device.name,
                            })
                        })
                        .collect();
                    let selected_val = if selected.is_empty() {
                        Value::Null
                    } else {
                        json!(selected)
                    };
                    json!({ "ok": true, "selected": selected_val, "microphones": items })
                }
                Err(error) => json!({ "ok": false, "error": error.to_string() }),
            }
        }
        "set_mic" => {
            let name = request
                .get("name")
                .and_then(Value::as_str)
                .map(str::trim)
                .filter(|value| !value.is_empty() && !value.eq_ignore_ascii_case("default"))
                .unwrap_or_default()
                .to_string();
            match backend.select_microphone_device(name.clone()) {
                Ok(_) => {
                    let selected_val = if name.is_empty() {
                        Value::Null
                    } else {
                        json!(name)
                    };
                    json!({ "ok": true, "selected": selected_val })
                }
                Err(error) => json!({ "ok": false, "error": error.to_string() }),
            }
        }
        "history" => {
            let limit = request
                .get("limit")
                .and_then(Value::as_u64)
                .unwrap_or(10)
                .clamp(1, 100) as usize;
            match backend.list_history() {
                Ok(entries) => {
                    let items: Vec<Value> = entries
                        .into_iter()
                        .take(limit)
                        .filter_map(|entry| serde_json::to_value(entry).ok())
                        .collect();
                    json!({ "ok": true, "entries": items })
                }
                Err(error) => json!({ "ok": false, "error": error.to_string() }),
            }
        }
        _ => json!({ "ok": false, "error": format!("unknown control command: {cmd}") }),
    }
}

fn preferred_text(result: &openless_core::DictationResult) -> String {
    if result.polished_text.trim().is_empty() {
        result.raw_text.clone()
    } else {
        result.polished_text.clone()
    }
}

fn connect_ctl() -> Result<UnixStream, String> {
    let path = ctl_socket_path();
    let stream = UnixStream::connect(&path).map_err(|error| {
        format!(
            "Cannot connect to OpenLess control socket ({}): {error}. Start OpenLess (or `openless ctl daemon start` / `openless --headless`) first.",
            path.display()
        )
    })?;
    transport::same_user(&stream)
        .map_err(|_| "Control socket peer is not the current user".to_string())?;
    Ok(stream)
}

pub(super) fn forward_launch(args: &[String]) -> Result<(), String> {
    use openless_core::{parse_cli_intent, LaunchIntent};
    let cli_intent = parse_cli_intent(args);
    if cli_intent.is_none() && args.iter().skip(1).any(|arg| arg == "--minimized") {
        return Ok(());
    }
    let intent = cli_intent.map_or(LaunchIntent::ShowMain, |intent| {
        LaunchIntent::Cli { intent }
    });
    let end = Instant::now() + Duration::from_secs(3);
    let mut stream = loop {
        match connect_ctl() {
            Ok(stream) => break stream,
            Err(_) if Instant::now() < end => std::thread::sleep(Duration::from_millis(60)),
            Err(err) => return Err(err),
        }
    };
    let budget = match intent {
        LaunchIntent::ShowMain => Duration::from_secs(3),
        LaunchIntent::Cli { .. } => Duration::from_secs(120),
    };
    stream
        .set_write_timeout(Some(Duration::from_secs(1)))
        .map_err(|e| e.to_string())?;
    write_json_line(
        &mut stream,
        &json!({"cmd":"desktop_launch", "intent":intent}),
    )
    .map_err(|e| e.to_string())?;
    let reply = transport::read_response(&mut stream, budget).map_err(|e| e.to_string())?;
    let parsed = serde_json::from_str::<Value>(&reply)
        .map_err(|error| format!("Invalid reply from running OpenLess instance: {error}"))?;
    if parsed["ok"] == true {
        Ok(())
    } else {
        Err(parsed["error"]
            .as_str()
            .filter(|message| !message.is_empty())
            .unwrap_or("The running OpenLess instance could not accept the desktop command")
            .to_owned())
    }
}

fn send_ctl(request: Value) -> Result<Value, String> {
    let mut stream = connect_ctl()?;
    stream
        .set_write_timeout(Some(Duration::from_secs(10)))
        .map_err(|error| error.to_string())?;
    let budget = if request["cmd"] == "ping" || request["cmd"] == "status" {
        Duration::from_secs(3)
    } else if request["cmd"] == "tty_dictate" {
        Duration::from_secs(31 * 60)
    } else {
        Duration::from_secs(120)
    };
    write_json_line(&mut stream, &request).map_err(|error| error.to_string())?;
    let line = transport::read_response(&mut stream, budget).map_err(|error| error.to_string())?;
    if line.trim().is_empty() {
        return Err("Empty response from OpenLess backend".into());
    }
    serde_json::from_str::<Value>(line.trim()).map_err(|error| format!("Invalid reply: {error}"))
}

fn start_headless_daemon() -> Result<(), String> {
    if send_ctl(json!({ "cmd": "ping" })).is_ok() {
        return Ok(());
    }
    let exe = std::env::current_exe().map_err(|error| format!("resolve executable: {error}"))?;
    Command::new(exe)
        .arg("--headless")
        .stdin(Stdio::null())
        .stdout(Stdio::null())
        .stderr(Stdio::null())
        .spawn()
        .map_err(|error| format!("failed to spawn headless daemon: {error}"))?;
    let deadline = Instant::now() + Duration::from_secs(12);
    while Instant::now() < deadline {
        if send_ctl(json!({ "cmd": "ping" })).is_ok() {
            return Ok(());
        }
        std::thread::sleep(Duration::from_millis(120));
    }
    Err("Timed out waiting for OpenLess headless daemon to become ready".into())
}

struct TermiosGuard {
    fd: i32,
    original: libc::termios,
}

impl Drop for TermiosGuard {
    fn drop(&mut self) {
        unsafe {
            libc::tcsetattr(self.fd, libc::TCSANOW, &self.original);
        }
    }
}

fn wait_for_terminal_finish() -> bool {
    if let Ok(mut tty) = std::fs::OpenOptions::new()
        .read(true)
        .write(true)
        .open("/dev/tty")
    {
        use std::os::unix::io::AsRawFd;
        let fd = tty.as_raw_fd();
        let mut original = unsafe { std::mem::zeroed::<libc::termios>() };
        if unsafe { libc::tcgetattr(fd, &mut original) } == 0 {
            let mut raw = original;
            raw.c_lflag &= !(libc::ICANON | libc::ECHO | libc::ISIG);
            raw.c_cc[libc::VMIN] = 1;
            raw.c_cc[libc::VTIME] = 0;
            if unsafe { libc::tcsetattr(fd, libc::TCSANOW, &raw) } == 0 {
                let _guard = TermiosGuard { fd, original };
                let mut byte = [0u8; 1];
                loop {
                    match tty.read(&mut byte) {
                        Ok(0) => return false,
                        Ok(_) => match byte[0] {
                            b'\r' | b'\n' | b' ' => return true,
                            0x1b | 0x03 | 0x04 | b'q' | b'Q' => return false,
                            _ => continue,
                        },
                        Err(_) => return false,
                    }
                }
            }
        }
    }
    let mut line = String::new();
    match std::io::stdin().lock().take(256).read_line(&mut line) {
        Ok(n) if n > 0 && line.ends_with('\n') => !matches!(line.trim(), "q" | "Q" | "cancel"),
        _ => false,
    }
}

pub fn init_snippet(shell: &str, key: Option<&str>) -> Result<String, String> {
    if let Some(binding) = key {
        let valid = !binding.is_empty()
            && binding.len() <= 64
            && binding.chars().all(|character| {
                character.is_ascii_alphanumeric()
                    || match shell {
                        "tmux" => matches!(character, '-' | '_' | '+'),
                        "nvim" => matches!(character, '<' | '>' | '-' | '_' | '+' | '[' | ']'),
                        "bash" | "zsh" => "\\^[];:_-+@,.<>".contains(character),
                        "fish" => "\\[]:_-+@,.".contains(character),
                        _ => false,
                    }
            });
        if !valid {
            return Err("Invalid binding: use a supported key notation, not shell code, quoting, whitespace or control characters".into());
        }
        if shell == "systemd" {
            return Err("--key does not apply to a systemd service".into());
        }
    }
    match shell {
        "zsh" => {
            let binding = key.unwrap_or("^[v");
            Ok(format!(
                "# OpenLess Zsh terminal dictation widget (default Alt+V)\n\
                 # Add to ~/.zshrc: eval \"$(openless ctl init zsh)\"\n\
                 _openless_dictate_widget() {{\n\
                 \x20 local text\n\
                 \x20 text=\"$(openless ctl dictate --tty --auto-start)\" || {{ zle reset-prompt; return 1; }}\n\
                 \x20 if [[ -n \"$text\" ]]; then\n\
                 \x20   LBUFFER+=\"$text\"\n\
                 \x20 fi\n\
                 \x20 zle reset-prompt\n\
                 }}\n\
                 zle -N _openless_dictate_widget\n\
                 bindkey '{binding}' _openless_dictate_widget\n"
            ))
        }
        "bash" => {
            let binding = key.unwrap_or("\\ev");
            Ok(format!(
                "# OpenLess Bash terminal dictation binding (default Alt+V)\n\
                 # Add to ~/.bashrc: eval \"$(openless ctl init bash)\"\n\
                 _openless_dictate_readline() {{\n\
                 \x20 local text\n\
                 \x20 text=\"$(openless ctl dictate --tty --auto-start)\" || return 1\n\
                 \x20 # Bash 5+ exposes character offsets; older Bash exposes byte offsets.\n\
                 \x20 if (( BASH_VERSINFO[0] < 5 )); then local LC_ALL=C; fi\n\
                 \x20 if [[ -n \"$text\" ]]; then\n\
                 \x20   READLINE_LINE=\"${{READLINE_LINE:0:$READLINE_POINT}}${{text}}${{READLINE_LINE:$READLINE_POINT}}\"\n\
                 \x20   READLINE_POINT=$((READLINE_POINT + ${{#text}}))\n\
                 \x20 fi\n\
                 }}\n\
                 bind -x '\"{binding}\": _openless_dictate_readline'\n"
            ))
        }
        "fish" => {
            let binding = key.unwrap_or("\\ev");
            Ok(format!(
                "# OpenLess Fish terminal dictation binding (default Alt+V)\n\
                 # Add to ~/.config/fish/config.fish: openless ctl init fish | source\n\
                 function _openless_dictate\n\
                 \x20 set -l text (openless ctl dictate --tty --auto-start | string collect)\n\
                 \x20 if test $status -eq 0 -a -n \"$text\"\n\
                 \x20   commandline -i -- \"$text\"\n\
                 \x20 end\n\
                 \x20 commandline -f repaint\n\
                 end\n\
                 bind {binding} _openless_dictate\n"
            ))
        }
        "tmux" => {
            let binding = key.unwrap_or("v");
            Ok(format!(
                "# OpenLess tmux recording (Prefix + {binding}); no popup or automatic paste\n\
                 # Result is saved in openless-<pane-id>; use paste-buffer explicitly after reviewing the target\n\
                 bind-key {binding} run-shell -b \"text=\\$(openless ctl dictate --tty --auto-start) && [ -n \\\"\\$text\\\" ] && printf '%s' \\\"\\$text\\\" | tmux load-buffer -b openless-#{{pane_id}} -\"\n"
            ))
        }
        "nvim" => {
            let binding = key.unwrap_or("<M-v>");
            Ok(format!(
                "-- OpenLess Neovim voice dictation shortcut (default Alt+V)\n\
                 -- Save to ~/.config/nvim/plugin/openless.lua\n\
                 vim.keymap.set({{ 'n', 'i' }}, '{binding}', function()\n\
                 \x20 local text = vim.fn.system('openless ctl dictate --tty --auto-start')\n\
                 \x20 if vim.v.shell_error == 0 and text ~= '' then\n\
                 \x20   vim.api.nvim_put(vim.split(text, '\\n', {{ plain = true }}), 'c', true, true)\n\
                 \x20 end\n\
                 end, {{ desc = 'OpenLess voice dictation' }})\n"
            ))
        }
        "systemd" => Ok(
            "# Save to ~/.config/systemd/user/openless-headless.service\n\
             # Enable: systemctl --user enable --now openless-headless.service\n\
             [Unit]\n\
             Description=OpenLess Headless Voice Dictation Daemon\n\
             After=pipewire.service pulseaudio.service\n\
             \n\
             [Service]\n\
             Type=simple\n\
             ExecStart=/usr/bin/openless --headless\n\
             Restart=on-failure\n\
             RestartSec=2\n\
             \n\
             [Install]\n\
             WantedBy=default.target\n"
                .to_string(),
        ),
        _ => Err(format!(
            "Unsupported target '{shell}'. Choose one of: zsh, bash, fish, tmux, nvim, systemd"
        )),
    }
}

fn print_human_status(reply: &Value) {
    let version = reply["version"].as_str().unwrap_or("unknown");
    let session = reply["session"].as_str().unwrap_or("unknown");
    let phase = reply["dictationPhase"].as_str().unwrap_or("Unknown");
    let style = reply["activeStylePackId"].as_str().unwrap_or("default");
    let mic = reply["microphoneDevice"]
        .as_str()
        .unwrap_or("system default");
    let keyring = reply["keyring"].as_str().unwrap_or("Unknown");
    let sock = reply["socket"].as_str().unwrap_or("");
    let adapters = &reply["adapters"];
    let clip: Vec<&str> = adapters["clipboardBackendStatus"]
        .as_array()
        .map(|arr| {
            arr.iter()
                .filter(|item| item["toolPresent"] == true)
                .filter_map(|item| item["backend"].as_str())
                .collect()
        })
        .unwrap_or_else(|| vec!["unknown: older backend"]);
    println!("OpenLess {version} ({session})");
    println!("  Dictation : {phase}");
    println!("  Style     : {style}");
    println!("  Microphone: {mic}");
    if let Some(permissions) = reply.get("permissions").filter(|value| value.is_object()) {
        println!(
            "  Permission: microphone={} accessibility={}",
            permissions["microphone"].as_str().unwrap_or("unknown"),
            permissions["accessibility"].as_str().unwrap_or("unknown")
        );
    }
    if let Some(hotkey) = reply.get("hotkeyStatus").filter(|value| value.is_object()) {
        let adapter = hotkey["adapter"].as_str().unwrap_or("unknown");
        let state = hotkey["state"].as_str().unwrap_or("unknown");
        if let Some(err) = hotkey["lastError"]["message"].as_str() {
            println!("  Hotkeys   : {adapter} ({state}: {err})");
        } else {
            println!("  Hotkeys   : {adapter} ({state})");
        }
    }
    println!("  Keyring   : {keyring}");
    println!("  Socket    : {sock}");
    println!(
        "  Adapters  : fcitx5={} portal={} x11={} atspi={} clipboardTools=[{}] (presence only)",
        adapters["fcitx5"].as_bool().unwrap_or(false),
        adapters["globalShortcutsPortal"].as_bool().unwrap_or(false),
        adapters["x11Hotkeys"].as_bool().unwrap_or(false),
        adapters["atspiTextAccess"].as_bool().unwrap_or(false),
        clip.join(",")
    );
}

fn stream_cli_events() -> std::io::Result<()> {
    let mut stream = UnixStream::connect(ctl_socket_path())?;
    transport::same_user(&stream)?;
    stream.set_write_timeout(Some(Duration::from_secs(2)))?;
    write_json_line(&mut stream, &json!({"cmd": "events"}))?;
    copy_event_lines(stream, &mut std::io::stdout().lock())
}

fn copy_event_lines(stream: impl Read, out: &mut impl Write) -> std::io::Result<()> {
    let mut reader = std::io::BufReader::new(stream);
    loop {
        let mut line = String::new();
        let count = reader.by_ref().take(16 * 1024).read_line(&mut line)?;
        if count == 0 {
            return Ok(());
        }
        if !line.ends_with('\n') {
            return Err(std::io::Error::new(
                std::io::ErrorKind::InvalidData,
                "Incomplete or oversized event",
            ));
        }
        let value: Value = serde_json::from_str(&line)?;
        if value["schema_version"] != 1 || !value["event"].is_string() {
            return Err(std::io::Error::new(
                std::io::ErrorKind::InvalidData,
                "Invalid event response",
            ));
        }
        out.write_all(line.as_bytes())?;
        out.flush()?;
    }
}

pub fn run_cli(args: &[String]) -> i32 {
    let sub = args.first().map(String::as_str).unwrap_or("help");
    match sub {
        "events" => {
            if args.len() != 2 || args[1] != "--json" {
                eprintln!("Usage: openless ctl events --json");
                return 2;
            }
            match stream_cli_events() {
                Ok(()) => 0,
                Err(error) if error.kind() == std::io::ErrorKind::BrokenPipe => 0,
                Err(error) => {
                    eprintln!("Event stream failed: {error}");
                    1
                }
            }
        }
        "tui" => {
            eprintln!("Built-in terminal recording UI is not provided; use openless ctl events --json with an external hook.");
            2
        }
        "wallet" => {
            let command = match args.get(1).map(String::as_str) {
                Some("status") if args.len() == 2 => "keyring_state",
                Some("unlock") if args.len() == 2 => "unlock_keyring",
                _ => {
                    eprintln!("Usage: openless ctl wallet status|unlock (unlock explicitly permits a system dialog)");
                    return 2;
                }
            };
            if command == "unlock_keyring" {
                eprintln!("Requesting Wallet unlock explicitly; a system dialog may appear. No automatic cloud fallback or migration will occur.");
            }
            match send_ctl(json!({"cmd": "config_call", "command": command, "arguments": {}})) {
                Ok(reply) if reply["ok"] == true => {
                    println!("{}", reply["result"]);
                    if command == "unlock_keyring" {
                        eprintln!("Wallet is available again. No credentials were migrated automatically.");
                    } else if reply["result"]["keyring"] == "Ready" {
                        eprintln!("Wallet is available for credential operations.");
                    } else {
                        eprintln!("Wallet is unavailable or locked. Use 'openless ctl wallet unlock' to request unlock explicitly. Without a Secret Service, local credentials require systemd-creds host-key encryption or systemd LoadCredentialEncrypted=; there is no password, environment-key or plaintext fallback.");
                    }
                    0
                }
                Ok(reply) => {
                    eprintln!(
                        "{}",
                        reply["error"].as_str().unwrap_or("Wallet unavailable")
                    );
                    1
                }
                Err(error) => {
                    eprintln!("{error}");
                    1
                }
            }
        }
        "config" => {
            let request = match args.get(1).map(String::as_str) {
                Some("get") if args.len() == 2 => json!({"cmd": "config_get"}),
                Some("set") | Some("call")
                    if (args.len() == 2 && args[1] == "set")
                        || (args.len() == 3 && args[1] == "call") =>
                {
                    let mut bytes = Vec::new();
                    if std::io::stdin()
                        .take(48 * 1024 + 1)
                        .read_to_end(&mut bytes)
                        .is_err()
                        || bytes.len() > 48 * 1024
                    {
                        eprintln!("Configuration input exceeds 48 KiB or could not be read");
                        return 2;
                    }
                    let edits: Value = match serde_json::from_slice::<Value>(&bytes) {
                        Ok(value) if value.is_object() => value,
                        _ => {
                            eprintln!("Expected a JSON object of preference edits on stdin");
                            return 2;
                        }
                    };
                    if args[1] == "call" {
                        let Some(command) = args.get(2) else {
                            eprintln!("Missing configuration API command");
                            return 2;
                        };
                        json!({"cmd": "config_call", "command": command, "arguments": edits})
                    } else {
                        json!({"cmd": "config_set", "edits": edits})
                    }
                }
                _ => {
                    eprintln!("Usage: openless ctl config get | config set < edits.json | config call COMMAND < arguments.json");
                    return 2;
                }
            };
            match send_ctl(request) {
                Ok(reply) if reply["ok"] == true => {
                    println!(
                        "{}",
                        serde_json::to_string_pretty(&reply["result"]).unwrap_or_default()
                    );
                    0
                }
                Ok(reply) => {
                    eprintln!(
                        "{}",
                        reply["error"].as_str().unwrap_or("Configuration failed")
                    );
                    1
                }
                Err(error) => {
                    eprintln!("{error}");
                    1
                }
            }
        }
        "help" | "--help" | "-h" => {
            println!(
                "OpenLess CLI control (terminal / headless / WM shortcuts)\n\
                 Usage:\n\
                 \x20 openless ctl daemon <start|stop|status>  Manage background headless daemon\n\
                 \x20 openless ctl status [--json]             Show backend, keyring and adapter status\n\
                 \x20 openless ctl events --json               Stream privacy-safe recording hooks (NDJSON)\n\
                 \x20 openless ctl config get|set|call         Preferences/config APIs; set/call read JSON stdin\n\
                 \x20 openless ctl wallet status|unlock        Passive status or explicit system unlock request\n\
                 \x20 openless ctl dictate [options]           Record & print text to stdout\n\
                 \x20     --tty | --manual | --no-cues | --raw | --translate | --note | --copy | --json | --auto-start\n\
                 \x20 openless ctl toggle|start|stop|cancel    Trigger desktop/headless dictation\n\
                 \x20 openless ctl styles [--json]             List output style packs\n\
                 \x20 openless ctl style <pack-id>             Switch active output style pack\n\
                 \x20 openless ctl mics [--json]               List available microphones\n\
                 \x20 openless ctl mic <name|default>          Select preferred microphone\n\
                 \x20 openless ctl history [--limit N] [--json] Show recent dictation history\n\
                 \x20 openless ctl init <zsh|bash|fish|tmux|nvim|systemd> [--key <bind>]\n\
                 \x20 openless ctl quit                        Stop running backend cleanly"
            );
            0
        }
        "init" => {
            let Some(shell) = args.get(1).map(String::as_str) else {
                eprintln!(
                    "Usage: openless ctl init <zsh|bash|fish|tmux|nvim|systemd> [--key <binding>]"
                );
                return 2;
            };
            let mut key: Option<&str> = None;
            let mut idx = 2;
            while idx < args.len() {
                if args[idx] == "--key" {
                    if let Some(value) = args.get(idx + 1) {
                        key = Some(value.as_str());
                        idx += 2;
                        continue;
                    }
                    eprintln!("--key requires a binding argument");
                    return 2;
                }
                if let Some(value) = args[idx].strip_prefix("--key=") {
                    key = Some(value);
                    idx += 1;
                    continue;
                }
                eprintln!("Unknown option for init: {}", args[idx]);
                return 2;
            }
            match init_snippet(shell, key) {
                Ok(snippet) => {
                    print!("{snippet}");
                    0
                }
                Err(error) => {
                    eprintln!("{error}");
                    2
                }
            }
        }
        "daemon" => {
            let action = args.get(1).map(String::as_str).unwrap_or("status");
            match action {
                "start" => match start_headless_daemon() {
                    Ok(()) => {
                        if let Ok(status) = send_ctl(json!({ "cmd": "status" })) {
                            print_human_status(&status);
                        }
                        0
                    }
                    Err(error) => {
                        eprintln!("{error}");
                        1
                    }
                },
                "stop" => {
                    match send_ctl(json!({ "cmd": "shutdown" })) {
                        Ok(reply) if reply["ok"] == true => {
                            println!("OpenLess shutdown requested; cleanup completion is not yet confirmed.");
                            0
                        }
                        Ok(reply) => {
                            eprintln!("{}", reply["error"].as_str().unwrap_or("stop failed"));
                            1
                        }
                        Err(error) => {
                            eprintln!("{error}");
                            1
                        }
                    }
                }
                "status" => run_cli(&["status".to_string()]),
                other => {
                    eprintln!("Unknown daemon action: {other} (choose start, stop, or status)");
                    2
                }
            }
        }
        "quit" => run_cli(&["daemon".to_string(), "stop".to_string()]),
        "status" | "ping" => {
            let as_json = args.iter().skip(1).any(|arg| arg == "--json");
            match send_ctl(json!({ "cmd": "status" })) {
                Ok(reply) if reply["ok"] == true => {
                    if as_json {
                        println!(
                            "{}",
                            serde_json::to_string_pretty(&reply)
                                .unwrap_or_else(|_| reply.to_string())
                        );
                    } else {
                        print_human_status(&reply);
                    }
                    0
                }
                Ok(reply) => {
                    eprintln!("{}", reply["error"].as_str().unwrap_or("status failed"));
                    1
                }
                Err(error) => {
                    eprintln!("{error}");
                    1
                }
            }
        }
        "styles" => {
            let as_json = args.iter().skip(1).any(|arg| arg == "--json");
            match send_ctl(json!({ "cmd": "styles" })) {
                Ok(reply) if reply["ok"] == true => {
                    if as_json {
                        println!(
                            "{}",
                            serde_json::to_string_pretty(&reply)
                                .unwrap_or_else(|_| reply.to_string())
                        );
                    } else if let Some(items) = reply["styles"].as_array() {
                        for item in items {
                            let mark = if item["active"].as_bool().unwrap_or(false) {
                                "*"
                            } else {
                                " "
                            };
                            let id = item["id"].as_str().unwrap_or("");
                            let name = item["name"].as_str().unwrap_or("");
                            println!("{mark} {id}\t{name}");
                        }
                    }
                    0
                }
                Ok(reply) => {
                    eprintln!(
                        "{}",
                        reply["error"].as_str().unwrap_or("failed to list styles")
                    );
                    1
                }
                Err(error) => {
                    eprintln!("{error}");
                    1
                }
            }
        }
        "style" => {
            let Some(id) = args.get(1) else {
                eprintln!("Usage: openless ctl style <pack-id>");
                return 2;
            };
            match send_ctl(json!({ "cmd": "set_style", "id": id })) {
                Ok(reply) if reply["ok"] == true => {
                    println!(
                        "Active style: {} ({})",
                        reply["name"].as_str().unwrap_or(""),
                        reply["id"].as_str().unwrap_or(id)
                    );
                    0
                }
                Ok(reply) => {
                    eprintln!(
                        "{}",
                        reply["error"].as_str().unwrap_or("failed to switch style")
                    );
                    1
                }
                Err(error) => {
                    eprintln!("{error}");
                    1
                }
            }
        }
        "mics" => {
            let as_json = args.iter().skip(1).any(|arg| arg == "--json");
            match send_ctl(json!({ "cmd": "mics" })) {
                Ok(reply) if reply["ok"] == true => {
                    if as_json {
                        println!(
                            "{}",
                            serde_json::to_string_pretty(&reply)
                                .unwrap_or_else(|_| reply.to_string())
                        );
                    } else if let Some(items) = reply["microphones"].as_array() {
                        for item in items {
                            let mark = if item["selected"].as_bool().unwrap_or(false) {
                                "*"
                            } else if item["isDefault"].as_bool().unwrap_or(false) {
                                "d"
                            } else {
                                " "
                            };
                            println!("{mark} {}", item["name"].as_str().unwrap_or(""));
                        }
                    }
                    0
                }
                Ok(reply) => {
                    eprintln!(
                        "{}",
                        reply["error"]
                            .as_str()
                            .unwrap_or("failed to list microphones")
                    );
                    1
                }
                Err(error) => {
                    eprintln!("{error}");
                    1
                }
            }
        }
        "mic" => {
            let Some(name) = args.get(1).map(|_| args[1..].join(" ")) else {
                eprintln!("Usage: openless ctl mic <device-name|default>");
                return 2;
            };
            match send_ctl(json!({ "cmd": "set_mic", "name": name })) {
                Ok(reply) if reply["ok"] == true => {
                    println!(
                        "Microphone: {}",
                        reply["selected"].as_str().unwrap_or("system default")
                    );
                    0
                }
                Ok(reply) => {
                    eprintln!(
                        "{}",
                        reply["error"]
                            .as_str()
                            .unwrap_or("failed to select microphone")
                    );
                    1
                }
                Err(error) => {
                    eprintln!("{error}");
                    1
                }
            }
        }
        "history" => {
            let mut as_json = false;
            let mut limit: u64 = 10;
            let mut idx = 1;
            while idx < args.len() {
                if args[idx] == "--json" {
                    as_json = true;
                    idx += 1;
                } else if args[idx] == "--limit" {
                    let Some(val) = args.get(idx + 1).and_then(|s| s.parse::<u64>().ok()) else {
                        eprintln!("--limit requires a positive integer");
                        return 2;
                    };
                    limit = val;
                    idx += 2;
                } else if let Some(val) = args[idx].strip_prefix("--limit=") {
                    let Ok(parsed) = val.parse::<u64>() else {
                        eprintln!("--limit requires a positive integer");
                        return 2;
                    };
                    limit = parsed;
                    idx += 1;
                } else {
                    eprintln!("Unknown option for history: {}", args[idx]);
                    return 2;
                }
            }
            match send_ctl(json!({ "cmd": "history", "limit": limit })) {
                Ok(reply) if reply["ok"] == true => {
                    if as_json {
                        println!(
                            "{}",
                            serde_json::to_string_pretty(&reply)
                                .unwrap_or_else(|_| reply.to_string())
                        );
                    } else if let Some(entries) = reply["entries"].as_array() {
                        for (i, entry) in entries.iter().enumerate() {
                            let text = history_entry_text(entry);
                            println!("{:>2}. {}", i + 1, text.replace('\n', " "));
                        }
                    }
                    0
                }
                Ok(reply) => {
                    eprintln!(
                        "{}",
                        reply["error"].as_str().unwrap_or("failed to read history")
                    );
                    1
                }
                Err(error) => {
                    eprintln!("{error}");
                    1
                }
            }
        }
        "toggle" | "start" | "stop" | "cancel" => match send_ctl(json!({ "cmd": sub })) {
            Ok(reply) if reply["ok"] == true => {
                if let Some(text) = reply.get("text").and_then(Value::as_str) {
                    if !text.is_empty() {
                        println!("{text}");
                    }
                }
                0
            }
            Ok(reply) => {
                eprintln!("{}", reply["error"].as_str().unwrap_or("command failed"));
                1
            }
            Err(error) => {
                eprintln!("{error}");
                1
            }
        },
        "ask" | "compose" => {
            eprintln!("CLI currently supports voice dictation only. Chat is not a CLI feature; the dedicated help-me-write entry is deferred.");
            2
        }
        "dictate" => {
            let mut terminal = unsafe { libc::isatty(libc::STDIN_FILENO) } == 1
                && std::env::var_os("DISPLAY").is_none()
                && std::env::var_os("WAYLAND_DISPLAY").is_none();
            let mut cues = true;
            let mut raw = false;
            let mut translate = false;
            let mut note = false;
            let mut copy = false;
            let mut as_json = false;
            let mut auto_start = false;
            for arg in &args[1..] {
                match arg.as_str() {
                    "--tty" => terminal = true,
                    "--manual" => terminal = false,
                    "--no-cues" => cues = false,
                    "--raw" => raw = true,
                    "--translate" => translate = true,
                    "--note" => note = true,
                    "--copy" => copy = true,
                    "--json" => as_json = true,
                    "--auto-start" => auto_start = true,
                    other => {
                        eprintln!("Unknown option for dictate: {other}");
                        return 2;
                    }
                }
            }
            if auto_start {
                if let Err(error) = start_headless_daemon() {
                    if !terminal {
                        eprintln!("{error}");
                    }
                    return 1;
                }
            }
            if terminal {
                let reply = match send_ctl(
                    json!({"cmd": "tty_dictate", "translate": translate, "note": note, "cues": cues}),
                ) {
                    Ok(reply) => reply,
                    Err(_) => return 1,
                };
                if reply["ok"] != true {
                    if as_json {
                        println!("{reply}");
                    }
                    return if reply["cancelled"] == true { 130 } else { 1 };
                }
                if copy
                    && !matches!(send_ctl(json!({"cmd":"config_call", "command":"copy_text_to_clipboard", "arguments":{"text":reply["text"]}})), Ok(value) if value["ok"] == true)
                {
                    return 1;
                }
                if as_json {
                    println!("{reply}");
                } else {
                    print!(
                        "{}",
                        if raw {
                            reply["rawText"].as_str().unwrap_or("")
                        } else {
                            reply["text"].as_str().unwrap_or("")
                        }
                    );
                }
                return 0;
            }
            let started = match send_ctl(json!({
                "cmd": "dictate_start",
                "translate": translate,
                "note": note,
            })) {
                Ok(reply) if reply["ok"] == true => reply,
                Ok(reply) => {
                    eprintln!(
                        "{}",
                        reply["error"]
                            .as_str()
                            .unwrap_or("failed to start dictation")
                    );
                    return 1;
                }
                Err(error) => {
                    eprintln!("{error}");
                    return 1;
                }
            };
            let Some(session_id) = started.get("sessionId").and_then(Value::as_str) else {
                eprintln!("Backend did not return a sessionId");
                return 1;
            };
            let should_finish = wait_for_terminal_finish();
            if !should_finish {
                let _ = send_ctl(json!({ "cmd": "cancel", "sessionId": session_id }));
                return 130;
            }
            let reply =
                send_ctl(json!({ "cmd": "dictate_finish", "sessionId": session_id, "copy": copy }));
            match reply {
                Ok(value) if value["ok"] == true => {
                    if as_json {
                        println!(
                            "{}",
                            serde_json::to_string_pretty(&value)
                                .unwrap_or_else(|_| value.to_string())
                        );
                    } else {
                        let key = if raw { "rawText" } else { "text" };
                        if let Some(text) = value.get(key).and_then(Value::as_str) {
                            print!("{text}");
                            let _ = std::io::stdout().flush();
                        }
                    }
                    0
                }
                Ok(value) => {
                    eprintln!("{}", value["error"].as_str().unwrap_or("dictation failed"));
                    1
                }
                Err(error) => {
                    eprintln!("{error}");
                    1
                }
            }
        }
        other => {
            eprintln!("Unknown ctl subcommand: {other} (run `openless ctl help`)");
            2
        }
    }
}

fn history_entry_text(entry: &Value) -> &str {
    for key in [
        "finalText",
        "final_text",
        "rawTranscript",
        "raw_transcript",
        "asrTranscript",
        "asr_transcript",
        "polishedText",
        "rawText",
        "text",
    ] {
        if let Some(value) = entry.get(key).and_then(Value::as_str) {
            if !value.trim().is_empty() {
                return value;
            }
        }
    }
    ""
}

#[cfg(test)]
mod tests {
    #[test]
    fn recording_indicators_are_external_event_consumers_not_a_builtin_tui() {
        assert_eq!(super::run_cli(&["tui".into()]), 2);
        assert_eq!(super::run_cli(&["events".into()]), 2);
    }
    #[test]
    fn event_cli_preserves_ndjson_and_flushes_every_line() {
        #[derive(Default)]
        struct Output {
            bytes: Vec<u8>,
            flushes: usize,
        }
        impl std::io::Write for Output {
            fn write(&mut self, bytes: &[u8]) -> std::io::Result<usize> {
                self.bytes.extend_from_slice(bytes);
                Ok(bytes.len())
            }
            fn flush(&mut self) -> std::io::Result<()> {
                self.flushes += 1;
                Ok(())
            }
        }
        let input = b"{\"schema_version\":1,\"event\":\"snapshot\"}\n{\"schema_version\":1,\"event\":\"recording\"}\n";
        let mut output = Output::default();
        super::copy_event_lines(&input[..], &mut output).unwrap();
        assert_eq!(output.bytes, input);
        assert_eq!(output.flushes, 2);
        assert!(super::copy_event_lines(&b"{}\n"[..], &mut output).is_err());
        assert!(super::copy_event_lines(
            &b"{\"schema_version\":1,\"event\":\"idle\"}"[..],
            &mut output
        )
        .is_err());
        assert_eq!(super::run_cli(&["events".into()]), 2);
    }

    use super::*;

    #[test]
    fn history_entry_text_reads_dictation_session_fields() {
        assert_eq!(
            history_entry_text(&json!({ "finalText": "最终文本", "rawTranscript": "原文" })),
            "最终文本"
        );
        assert_eq!(
            history_entry_text(&json!({ "final_text": "", "raw_transcript": "原始转写" })),
            "原始转写"
        );
        assert_eq!(history_entry_text(&json!({})), "");
    }

    #[test]
    fn bash_widget_preserves_unicode_cursor_and_never_executes_dictated_text() {
        let quote = |value: &str| format!("'{}'", value.replace('\'', "'\\''"));
        let marker = std::env::temp_dir().join(format!(
            "openless-shell-must-not-execute-{}",
            uuid::Uuid::new_v4()
        ));
        for text in [
            "中文🙂".to_owned(),
            "第一行\n第二行".to_owned(),
            format!("$(touch {})", marker.display()),
        ] {
            let script = format!(
                r#"
                bind() {{ :; }}
                openless() {{ printf '%s' {}; }}
                {}
                READLINE_LINE='前后'
                if (( BASH_VERSINFO[0] < 5 )); then READLINE_POINT=3; else READLINE_POINT=1; fi
                _openless_dictate_readline
                printf '%s\0%s\0%s' "$READLINE_LINE" "$READLINE_POINT" "$LC_ALL"
            "#,
                quote(&text),
                init_snippet("bash", None).unwrap()
            );
            let output = Command::new("bash")
                .args(["--noprofile", "--norc", "-c", &script])
                .env("LC_ALL", "C.UTF-8")
                .output()
                .unwrap();
            assert!(
                output.status.success(),
                "{}",
                String::from_utf8_lossy(&output.stderr)
            );
            assert!(output.stderr.is_empty());
            let fields: Vec<_> = output.stdout.split(|byte| *byte == 0).collect();
            assert_eq!(fields[0], format!("前{text}后").as_bytes());
            let version = Command::new("bash")
                .args([
                    "--noprofile",
                    "--norc",
                    "-c",
                    "printf '%s' \"${BASH_VERSINFO[0]}\"",
                ])
                .output()
                .unwrap();
            let expected_point = if String::from_utf8_lossy(&version.stdout)
                .trim()
                .parse::<u32>()
                .unwrap()
                < 5
            {
                3 + text.len()
            } else {
                1 + text.chars().count()
            };
            assert_eq!(fields[1], expected_point.to_string().as_bytes());
            assert_eq!(
                fields[2], b"C.UTF-8",
                "widget must restore the caller's locale"
            );
        }
        assert!(
            !marker.exists(),
            "dictated shell syntax must remain literal text"
        );
    }

    #[test]
    fn failed_dictation_does_not_modify_bash_input() {
        let script = format!(
            r#"
            bind() {{ :; }}
            openless() {{ printf 'partial result'; return 1; }}
            {}
            READLINE_LINE='不要改动'; READLINE_POINT=3
            _openless_dictate_readline
            result=$?
            printf '%s\0%s\0%s' "$READLINE_LINE" "$READLINE_POINT" "$result"
        "#,
            init_snippet("bash", None).unwrap()
        );
        let output = Command::new("bash")
            .args(["--noprofile", "--norc", "-c", &script])
            .output()
            .unwrap();
        assert!(output.status.success());
        assert!(output.stderr.is_empty());
        assert_eq!(
            output.stdout,
            ["不要改动".as_bytes(), b"\0", b"3", b"\0", b"1"].concat()
        );
    }

    #[test]
    fn generated_bindings_reject_shell_and_lua_injection() {
        for shell in ["bash", "zsh", "fish", "tmux", "nvim"] {
            for key in [
                "",
                "'",
                "\"",
                "$(touch /tmp/not-allowed)",
                "`id`",
                "v\nexit",
                "v\0",
                "v exit",
            ] {
                assert!(
                    init_snippet(shell, Some(key)).is_err(),
                    "{shell} accepted {key:?}"
                );
            }
        }
        assert!(init_snippet("tmux", Some("v;kill-server")).is_err());
        assert!(init_snippet("fish", Some("x;exit")).is_err());
        assert!(init_snippet("fish", Some("x>file")).is_err());
        assert!(init_snippet("fish", Some("x^file")).is_err());
        assert!(init_snippet("bash", Some("\\e[1;5A")).is_ok());
        assert!(init_snippet("nvim", Some("<C-v>")).is_ok());
        assert!(init_snippet("tmux", Some("C-v")).is_ok());
        assert!(init_snippet("systemd", Some("v")).is_err());
    }

    #[test]
    fn init_snippets_cover_shells_editors_tmux_and_systemd() {
        assert!(init_snippet("zsh", None)
            .unwrap()
            .contains("LBUFFER+=\"$text\""));
        assert!(init_snippet("zsh", Some("^G"))
            .unwrap()
            .contains("bindkey '^G'"));
        assert!(init_snippet("bash", None)
            .unwrap()
            .contains("READLINE_LINE"));
        assert!(init_snippet("fish", None)
            .unwrap()
            .contains("commandline -i"));
        assert!(init_snippet("tmux", None)
            .unwrap()
            .contains("tmux load-buffer"));
        assert!(init_snippet("nvim", None).unwrap().contains("nvim_put"));
        assert!(init_snippet("systemd", None)
            .unwrap()
            .contains("ExecStart=/usr/bin/openless --headless"));
        assert!(init_snippet("unknown", None).is_err());
    }
}
