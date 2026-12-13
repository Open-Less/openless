//! Loopback control & observation server for `--features qa-harness` runs.
//!
//! Only compiled when `--features qa-harness` is enabled and only started when
//! `OPENLESS_QA_HARNESS=1` is present in the environment. Never compiled into
//! production release binaries.

use std::collections::HashMap;
use std::sync::{Arc, OnceLock};
use std::time::Duration;

use axum::{
    body::Bytes,
    extract::State,
    http::{header, HeaderMap, StatusCode},
    response::{IntoResponse, Response},
    routing::{get, post},
    Router,
};
use parking_lot::Mutex;
use serde::Deserialize;
use serde_json::{json, Value};
use tauri::{AppHandle, Manager};
use tokio::net::TcpListener;
use tokio::sync::oneshot;
use uuid::Uuid;

fn pending_evals() -> &'static Mutex<HashMap<String, oneshot::Sender<Value>>> {
    static PENDING: OnceLock<Mutex<HashMap<String, oneshot::Sender<Value>>>> = OnceLock::new();
    PENDING.get_or_init(|| Mutex::new(HashMap::new()))
}

/// Native Tauri IPC callback invoked by `handle_webview_eval` so eval results return
/// directly over Tauri IPC without hitting WebView CSP/CORS restrictions.
#[tauri::command]
pub fn qa_harness_eval_reply(id: String, payload: String) {
    if let Some(tx) = pending_evals().lock().remove(&id) {
        let parsed: Value = serde_json::from_str(&payload).unwrap_or_else(|err| {
            json!({ "ok": false, "error": format!("invalid eval callback json: {err}") })
        });
        let _ = tx.send(parsed);
    }
}

#[derive(Clone)]
struct ServerState {
    app: AppHandle,
    core: Arc<openless_core::OpenLessBackend>,
    token: String,
    platform: &'static str,
}

#[derive(Deserialize)]
#[serde(rename_all = "camelCase")]
struct EvalRequest {
    window: Option<String>,
    script: String,
    timeout_ms: Option<u64>,
}

#[derive(Deserialize)]
#[serde(rename_all = "camelCase")]
struct WindowActionRequest {
    window: Option<String>,
}

fn json_response(status: StatusCode, value: Value) -> Response {
    let body = serde_json::to_vec(&value).unwrap_or_else(|_| b"{}".to_vec());
    (
        status,
        [
            (header::CONTENT_TYPE, "application/json"),
            (header::CACHE_CONTROL, "no-store"),
        ],
        body,
    )
        .into_response()
}

fn authorized(headers: &HeaderMap, expected: &str) -> bool {
    let Some(raw) = headers.get("x-openless-token").and_then(|v| v.to_str().ok()) else {
        return false;
    };
    raw.len() == expected.len()
        && raw
            .bytes()
            .zip(expected.bytes())
            .fold(0u8, |diff, (a, b)| diff | (a ^ b))
            == 0
}

async fn handle_state(State(state): State<ServerState>, headers: HeaderMap) -> Response {
    if !authorized(&headers, &state.token) {
        return json_response(StatusCode::UNAUTHORIZED, json!({ "ok": false, "error": "unauthorized" }));
    }
    let windows: Vec<Value> = state
        .app
        .webview_windows()
        .into_iter()
        .map(|(label, win)| {
            let visible = win.is_visible().unwrap_or(false);
            let focused = win.is_focused().unwrap_or(false);
            let size = win.inner_size().ok().map(|s| json!({ "width": s.width, "height": s.height }));
            json!({
                "label": label,
                "visible": visible,
                "focused": focused,
                "innerSize": size,
            })
        })
        .collect();
    let qa = openless_core::qa_harness::global();
    let snapshot = qa.snapshot_json(
        &state.core,
        json!({
            "platform": state.platform,
            "windows": windows,
            "voiceEditPid": crate::native::panels::pid(&state.app, crate::native::panels::Panel::VoiceEdit),
            "fallbackPid": crate::native::panels::pid(&state.app, crate::native::panels::Panel::InsertFallback),
        }),
    );
    json_response(StatusCode::OK, json!({ "ok": true, "value": snapshot }))
}

#[derive(Deserialize)]
#[serde(rename_all = "camelCase")]
struct HotkeyInput {
    press_id: u64,
    pressed: bool,
}

async fn handle_hotkey(
    State(state): State<ServerState>,
    headers: HeaderMap,
    body: Bytes,
) -> Response {
    use openless_core::DictationHotkeyEdge;

    if !authorized(&headers, &state.token) {
        return json_response(StatusCode::UNAUTHORIZED, json!({"ok":false, "error":"unauthorized"}));
    }
    if state.platform == "macos" && serde_json::from_slice::<Value>(&body).ok().as_ref() == Some(&json!({"capture":"Fn"})) {
        use tauri::Emitter;
        let result = state.app.emit("fn-shortcut-pressed", ());
        return json_response(StatusCode::OK, json!({"ok": result.is_ok(), "value": "Fn"}));
    }
    let Ok(HotkeyInput { press_id, pressed }) = serde_json::from_slice(&body) else {
        return json_response(StatusCode::BAD_REQUEST, json!({"ok":false, "error":"invalid hotkey edge"}));
    };
    let at = std::time::Instant::now();
    let edge = if pressed {
        DictationHotkeyEdge::Pressed { press_id, at }
    } else {
        DictationHotkeyEdge::Released { press_id, at }
    };
    match state.core.dispatch_dictation_hotkey_edge(edge).await {
        Ok(_) => json_response(StatusCode::OK, json!({"ok":true,"value":{"pressId":press_id}})),
        Err(error) => json_response(StatusCode::BAD_REQUEST, json!({"ok":false,"error":error.message})),
    }
}

async fn handle_inject_audio(
    State(state): State<ServerState>,
    headers: HeaderMap,
    body: Bytes,
) -> Response {
    if !authorized(&headers, &state.token) {
        return json_response(StatusCode::UNAUTHORIZED, json!({ "ok": false, "error": "unauthorized" }));
    }
    let req: openless_core::qa_harness::QaAudioInjectRequest = match serde_json::from_slice(&body) {
        Ok(req) => req,
        Err(err) => {
            return json_response(
                StatusCode::BAD_REQUEST,
                json!({ "ok": false, "error": format!("invalid json: {err}") }),
            );
        }
    };
    match openless_core::qa_harness::global().enqueue_audio(req) {
        Ok(value) => json_response(StatusCode::OK, json!({ "ok": true, "value": value })),
        Err(err) => json_response(StatusCode::BAD_REQUEST, json!({ "ok": false, "error": err })),
    }
}

async fn handle_inject_fault(
    State(state): State<ServerState>,
    headers: HeaderMap,
    body: Bytes,
) -> Response {
    if !authorized(&headers, &state.token) {
        return json_response(StatusCode::UNAUTHORIZED, json!({ "ok": false, "error": "unauthorized" }));
    }
    let cfg: openless_core::qa_harness::QaFaultConfig = match serde_json::from_slice(&body) {
        Ok(cfg) => cfg,
        Err(err) => {
            return json_response(
                StatusCode::BAD_REQUEST,
                json!({ "ok": false, "error": format!("invalid json: {err}") }),
            );
        }
    };
    let applied = openless_core::qa_harness::global().set_faults(cfg);
    json_response(StatusCode::OK, json!({ "ok": true, "value": applied }))
}

async fn handle_reset(State(state): State<ServerState>, headers: HeaderMap) -> Response {
    if !authorized(&headers, &state.token) {
        return json_response(StatusCode::UNAUTHORIZED, json!({ "ok": false, "error": "unauthorized" }));
    }
    openless_core::qa_harness::global().reset();
    json_response(StatusCode::OK, json!({ "ok": true, "value": { "reset": true } }))
}

async fn handle_show_window(
    State(state): State<ServerState>,
    headers: HeaderMap,
    body: Bytes,
) -> Response {
    if !authorized(&headers, &state.token) {
        return json_response(StatusCode::UNAUTHORIZED, json!({ "ok": false, "error": "unauthorized" }));
    }
    let req: WindowActionRequest = serde_json::from_slice(&body).unwrap_or(WindowActionRequest { window: None });
    let label = req.window.as_deref().unwrap_or("main");
    if label == "main" {
        crate::hooks::hooks().show_main_window(&state.app);
        return json_response(StatusCode::OK, json!({ "ok": true, "value": { "window": label } }));
    }
    if let Some(win) = state.app.get_webview_window(label) {
        let _ = win.show();
        return json_response(StatusCode::OK, json!({ "ok": true, "value": { "window": label } }));
    }
    json_response(
        StatusCode::NOT_FOUND,
        json!({ "ok": false, "error": format!("window not found: {label}") }),
    )
}

async fn handle_webview_eval(
    State(state): State<ServerState>,
    headers: HeaderMap,
    body: Bytes,
) -> Response {
    if !authorized(&headers, &state.token) {
        return json_response(StatusCode::UNAUTHORIZED, json!({ "ok": false, "error": "unauthorized" }));
    }
    let req: EvalRequest = match serde_json::from_slice(&body) {
        Ok(req) => req,
        Err(err) => {
            return json_response(
                StatusCode::BAD_REQUEST,
                json!({ "ok": false, "error": format!("invalid json: {err}") }),
            );
        }
    };
    let label = req.window.as_deref().unwrap_or("main");
    let Some(win) = state.app.get_webview_window(label) else {
        return json_response(
            StatusCode::NOT_FOUND,
            json!({ "ok": false, "error": format!("window not found: {label}") }),
        );
    };

    let req_id = format!("{}{}", Uuid::new_v4().simple(), Uuid::new_v4().simple());
    let (tx, rx) = oneshot::channel::<Value>();
    pending_evals().lock().insert(req_id.clone(), tx);

    let req_id_js = serde_json::to_string(&req_id).unwrap_or_else(|_| "\"\"".into());
    let wrapped = format!(
        r#"(async () => {{
  const __id = {req_id_js};
  const __send = (payload) => {{
    const api = window.__TAURI_INTERNALS__;
    if (api && typeof api.invoke === 'function') {{
      return api.invoke('qa_harness_eval_reply', {{ id: __id, payload: JSON.stringify(payload) }}).catch(() => {{}});
    }}
    return Promise.resolve();
  }};
  try {{
    const __result = await (async () => {{
{script}
    }})();
    await __send({{ ok: true, value: __result === undefined ? null : __result }});
  }} catch (__err) {{
    const __msg = __err && __err.stack ? String(__err.stack) : String(__err);
    await __send({{ ok: false, error: __msg }});
  }}
}})();"#,
        script = req.script
    );

    if let Err(err) = win.eval(&wrapped) {
        pending_evals().lock().remove(&req_id);
        return json_response(
            StatusCode::INTERNAL_SERVER_ERROR,
            json!({ "ok": false, "error": format!("webview eval failed: {err}") }),
        );
    }

    let timeout = Duration::from_millis(req.timeout_ms.unwrap_or(15_000).clamp(500, 60_000));
    match tokio::time::timeout(timeout, rx).await {
        Ok(Ok(payload)) => json_response(StatusCode::OK, payload),
        Ok(Err(_)) => json_response(
            StatusCode::INTERNAL_SERVER_ERROR,
            json!({ "ok": false, "error": "eval channel dropped" }),
        ),
        Err(_) => {
            pending_evals().lock().remove(&req_id);
            json_response(
                StatusCode::GATEWAY_TIMEOUT,
                json!({ "ok": false, "error": format!("webview eval timed out after {}ms", timeout.as_millis()) }),
            )
        }
    }
}

async fn handle_shutdown(State(state): State<ServerState>, headers: HeaderMap) -> Response {
    if !authorized(&headers, &state.token) {
        return json_response(StatusCode::UNAUTHORIZED, json!({ "ok": false, "error": "unauthorized" }));
    }
    let app = state.app.clone();
    tauri::async_runtime::spawn(async move {
        tokio::time::sleep(Duration::from_millis(80)).await;
        app.exit(0);
    });
    json_response(StatusCode::OK, json!({ "ok": true, "value": { "shutdown": true } }))
}

pub fn start(
    app: AppHandle,
    core: Arc<openless_core::OpenLessBackend>,
    platform: &'static str,
) {
    if !openless_core::qa_harness::is_enabled() {
        return;
    }
    let data_dir = openless_tauri_shared::persistence::data_dir()
        .unwrap_or_else(|_| std::env::temp_dir().join("openless-qa-harness"));
    openless_core::qa_harness::global().set_data_dir(data_dir.clone());

    let token = format!("{}{}", Uuid::new_v4().simple(), Uuid::new_v4().simple());
    tauri::async_runtime::spawn(async move {
        let listener = match TcpListener::bind("127.0.0.1:0").await {
            Ok(listener) => listener,
            Err(err) => {
                log::error!("[qa-harness] failed to bind loopback listener: {err}");
                return;
            }
        };
        let port = match listener.local_addr() {
            Ok(addr) => addr.port(),
            Err(err) => {
                log::error!("[qa-harness] failed to inspect local addr: {err}");
                return;
            }
        };

        let ready_payload = json!({
            "port": port,
            "token": token,
            "pid": std::process::id(),
            "platform": platform,
            "dataDir": data_dir.to_string_lossy(),
        });
        let ready_path = data_dir.join("qa-ready.json");
        if let Ok(bytes) = serde_json::to_vec_pretty(&ready_payload) {
            let _ = openless_tauri_shared::persistence::atomic_write(&ready_path, &bytes);
        }
        println!("OPENLESS_QA_READY={port} {token}");
        log::info!("[qa-harness] ready on 127.0.0.1:{port} ({platform})");

        let state = ServerState {
            app,
            core,
            token,
            platform,
        };
        let router = Router::new()
            .route("/qa/state", get(handle_state))
            .route("/qa/inject/audio", post(handle_inject_audio))
            .route("/qa/inject/hotkey", post(handle_hotkey))
            .route("/qa/inject/fault", post(handle_inject_fault))
            .route("/qa/reset", post(handle_reset))
            .route("/qa/show_window", post(handle_show_window))
            .route("/qa/webview/eval", post(handle_webview_eval))
            .route("/qa/shutdown", post(handle_shutdown))
            .with_state(state);

        if let Err(err) = axum::serve(listener, router).await {
            log::error!("[qa-harness] server terminated with error: {err}");
        }
    });
}
