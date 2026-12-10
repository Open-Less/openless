//! Loopback control & observation server for `--features qa-harness` runs.
//!
//! Only compiled when `--features qa-harness` is enabled and only started when
//! `OPENLESS_QA_HARNESS=1` is present in the environment. Never compiled into
//! production release binaries.

use std::collections::HashMap;
use std::sync::Arc;
use std::time::Duration;

use axum::{
    body::Bytes,
    extract::{Path, State},
    http::{header, HeaderMap, StatusCode},
    response::{IntoResponse, Response},
    routing::{get, options, post},
    Router,
};
use parking_lot::Mutex;
use serde::Deserialize;
use serde_json::{json, Value};
use tauri::{AppHandle, Manager};
use tokio::net::TcpListener;
use tokio::sync::oneshot;
use uuid::Uuid;

#[derive(Clone)]
struct ServerState {
    app: AppHandle,
    core: Arc<openless_core::OpenLessBackend>,
    token: String,
    port: u16,
    platform: &'static str,
    pending_evals: Arc<Mutex<HashMap<String, oneshot::Sender<Value>>>>,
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
            (header::ACCESS_CONTROL_ALLOW_ORIGIN, "*"),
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
        }),
    );
    json_response(StatusCode::OK, json!({ "ok": true, "value": snapshot }))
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
        crate::show_main_window(&state.app);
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
    state.pending_evals.lock().insert(req_id.clone(), tx);

    let callback_url = format!("http://127.0.0.1:{}/qa/webview/callback/{req_id}", state.port);
    let callback_url_js = serde_json::to_string(&callback_url).unwrap_or_else(|_| "\"\"".into());
    // Wrap caller script in an async IIFE and deliver result as a CORS-simple text/plain POST.
    let wrapped = format!(
        r#"(async () => {{
  const __url = {callback_url_js};
  const __send = (payload) => fetch(__url, {{ method: 'POST', body: JSON.stringify(payload) }}).catch(() => {{}});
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
        state.pending_evals.lock().remove(&req_id);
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
            state.pending_evals.lock().remove(&req_id);
            json_response(
                StatusCode::GATEWAY_TIMEOUT,
                json!({ "ok": false, "error": format!("webview eval timed out after {}ms", timeout.as_millis()) }),
            )
        }
    }
}

async fn handle_webview_callback_options() -> Response {
    (
        StatusCode::NO_CONTENT,
        [
            (header::ACCESS_CONTROL_ALLOW_ORIGIN, "*"),
            (header::ACCESS_CONTROL_ALLOW_METHODS, "POST, OPTIONS"),
            (header::ACCESS_CONTROL_ALLOW_HEADERS, "content-type, x-openless-token"),
        ],
    )
        .into_response()
}

async fn handle_webview_callback(
    State(state): State<ServerState>,
    Path(req_id): Path<String>,
    body: Bytes,
) -> Response {
    let sender = state.pending_evals.lock().remove(&req_id);
    let Some(tx) = sender else {
        return json_response(StatusCode::NOT_FOUND, json!({ "ok": false, "error": "unknown eval id" }));
    };
    let payload: Value = serde_json::from_slice(&body)
        .unwrap_or_else(|err| json!({ "ok": false, "error": format!("invalid callback json: {err}") }));
    let _ = tx.send(payload);
    json_response(StatusCode::OK, json!({ "ok": true }))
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

pub(crate) fn start(
    app: AppHandle,
    core: Arc<openless_core::OpenLessBackend>,
    platform: &'static str,
) {
    if !openless_core::qa_harness::is_enabled() {
        return;
    }
    let data_dir = crate::persistence::data_dir()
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
            let _ = crate::persistence::atomic_write(&ready_path, &bytes);
        }
        println!("OPENLESS_QA_READY={port} {token}");
        log::info!("[qa-harness] ready on 127.0.0.1:{port} ({platform})");

        let state = ServerState {
            app,
            core,
            token,
            port,
            platform,
            pending_evals: Arc::new(Mutex::new(HashMap::new())),
        };
        let router = Router::new()
            .route("/qa/state", get(handle_state))
            .route("/qa/inject/audio", post(handle_inject_audio))
            .route("/qa/inject/fault", post(handle_inject_fault))
            .route("/qa/reset", post(handle_reset))
            .route("/qa/show_window", post(handle_show_window))
            .route("/qa/webview/eval", post(handle_webview_eval))
            .route(
                "/qa/webview/callback/:id",
                options(handle_webview_callback_options).post(handle_webview_callback),
            )
            .route("/qa/shutdown", post(handle_shutdown))
            .with_state(state);

        if let Err(err) = axum::serve(listener, router).await {
            log::error!("[qa-harness] server terminated with error: {err}");
        }
    });
}
