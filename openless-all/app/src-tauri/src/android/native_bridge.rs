//! JNI bridge between Kotlin overlay code and the shared Rust backend.
//!
//! Dictation lifecycle calls use [`openless_core::OpenLessBackend`] directly.
//! [`Coordinator`] adapts Android overlay/window effects and forwards QA and
//! style-pack actions to their Core-owned services; it is not another owner of
//! their business state. Kotlin only receives the existing JNI wire envelope.

use std::collections::HashSet;
use std::sync::{Arc, Mutex, OnceLock};

use base64::Engine;
use openless_core::{
    BackendError, BackendErrorCode, DictationStartOptions, DictationStopOptions, OpenLessBackend,
};

use crate::coordinator::Coordinator;
use crate::persistence::CredentialsVault;
use crate::types::{CapsulePayload, CapsuleState};

static COORDINATOR: OnceLock<Arc<Coordinator>> = OnceLock::new();
static CORE_BACKEND: OnceLock<Arc<OpenLessBackend>> = OnceLock::new();
static OVERLAY_VISIBLE: std::sync::atomic::AtomicBool = std::sync::atomic::AtomicBool::new(false);
static START_CANCEL_REQUESTS: OnceLock<Mutex<HashSet<i64>>> = OnceLock::new();
#[cfg(target_os = "android")]
static APP_HANDLE: OnceLock<tauri::AppHandle> = OnceLock::new();

#[cfg(target_os = "android")]
pub(crate) fn emit_audio_spectrum(raw: Vec<f32>, processed: Vec<f32>) {
    use tauri::Emitter;
    if let Some(app) = APP_HANDLE.get() {
        let _ = app.emit("android-audio-spectrum", serde_json::json!({"raw": raw, "processed": processed}));
    }
}

// A panic from a synchronously polled future must not cross an extern JNI
// boundary. Return an ordinary error so each caller keeps its wire envelope.
fn catch_jni_panic<T>(
    operation: &str,
    action: impl FnOnce() -> Result<T, String>,
) -> Result<T, String> {
    std::panic::catch_unwind(std::panic::AssertUnwindSafe(action)).unwrap_or_else(|_| {
        log::error!("[android-native] {operation} panicked");
        Err(format!("{operation} failed unexpectedly"))
    })
}

#[derive(serde::Serialize)]
#[serde(rename_all = "camelCase")]
struct AndroidBackendSnapshotResponse {
    contract_version: &'static str,
    ok: bool,
    payload: Option<openless_core::BackendSnapshot>,
    error: Option<&'static str>,
}

fn android_backend_snapshot_response(backend: Option<&OpenLessBackend>) -> String {
    let response = match backend {
        Some(backend) if backend.snapshot().running => AndroidBackendSnapshotResponse {
            contract_version: openless_core::BACKEND_CONTRACT_VERSION,
            ok: true,
            payload: Some(backend.snapshot()),
            error: None,
        },
        Some(backend) => AndroidBackendSnapshotResponse {
            contract_version: openless_core::BACKEND_CONTRACT_VERSION,
            ok: false,
            payload: Some(backend.snapshot()),
            error: Some("backend is not running"),
        },
        None => AndroidBackendSnapshotResponse {
            contract_version: openless_core::BACKEND_CONTRACT_VERSION,
            ok: false,
            payload: None,
            error: Some("backend unavailable"),
        },
    };
    serde_json::to_string(&response).expect("Android backend snapshot is serializable")
}

pub fn register_android_coordinator(coordinator: Arc<Coordinator>) {
    let _ = COORDINATOR.set(coordinator);
}

fn export_provider_settings_json(include_credentials: bool) -> String {
    let result = (|| -> Result<serde_json::Value, String> {
        let backend = CORE_BACKEND.get().ok_or("backend unavailable")?;
        let prefs = backend.get_preferences();
        let credentials = CredentialsVault::export_android_channels(include_credentials)
            .map_err(|e| e.to_string())?;
        let mut channels = credentials.clone();
        for slot in ["asr", "llm"] {
            if let Some(channel) = channels[slot].as_object_mut() {
                channel.remove("configuration");
            }
        }
        let selection = serde_json::json!({
            "activeAsrProvider": channels["asr"]["id"], "activeLlmProvider": channels["llm"]["id"],
            "activeStylePackId": prefs.active_style_pack_id,
            "selectionPolishStylePackId": prefs.selection_polish_style_pack_id,
            "channels": channels,
        });
        Ok(serde_json::json!({"providerSelection":selection,"credentials":credentials}))
    })();
    match result {
        Ok(payload) => serde_json::json!({"ok":true,"payload":payload}),
        Err(error) => serde_json::json!({"ok":false,"error":error}),
    }
    .to_string()
}

fn import_provider_settings_json(json: &str, selection: bool, credentials: bool) -> String {
    let mut applied = Vec::new();
    let mut errors = serde_json::Map::new();
    let result = catch_jni_panic("import provider settings", || {
        let root: serde_json::Value =
            serde_json::from_str(json).map_err(|_| "invalid settings file")?;
        let version = root["openlessSettingsExportVersion"]
            .as_u64()
            .ok_or("settings version missing")?;
        if !matches!(version, 1 | 2) {
            return Err("unsupported settings version".into());
        }
        let backend = CORE_BACKEND.get().ok_or("backend unavailable")?;
        let coord = COORDINATOR.get().ok_or("coordinator unavailable")?;
        let prefs = &root["providerSelection"];
        let channels = if version == 1 {
            CredentialsVault::legacy_android_channels(
                prefs,
                credentials.then_some(&root["credentials"]),
            )
        } else {
            Ok(if credentials {
                root["credentials"].clone()
            } else {
                prefs["channels"].clone()
            })
        }
        .map_err(|e| e.to_string())?;
        if version == 2 && !channels.is_object() {
            return Err("channel identities are missing".into());
        }
        if version == 2 && selection {
            for (slot, field) in [("asr", "activeAsrProvider"), ("llm", "activeLlmProvider")] {
                if prefs[field] != channels[slot]["id"]
                    || prefs["channels"][slot]["id"] != channels[slot]["id"]
                    || prefs["channels"][slot]["providerType"] != channels[slot]["providerType"]
                {
                    return Err("selection and credential channel identities disagree".into());
                }
            }
        }
        if !channels.is_null() {
            CredentialsVault::import_android_channels(channels.clone(), selection, credentials)
                .map_err(|e| e.to_string())?;
            tauri::async_runtime::block_on(backend.refresh_and_publish_credentials())
                .map_err(|e| e.message)?;
        }
        if credentials {
            applied.push("credentials");
        }
        if selection {
            let mut next = backend.get_preferences();
            if let Some(id) = channels["asr"]["id"].as_str() {
                next.active_asr_provider = id.into();
            }
            if let Some(id) = channels["llm"]["id"].as_str() {
                next.active_llm_provider = id.into();
            }
            let packs = backend
                .list_style_packs(&next.active_style_pack_id)
                .map_err(|e| e.message)?;
            let mut missing_style = false;
            for (key, field) in [
                ("activeStylePackId", &mut next.active_style_pack_id),
                (
                    "selectionPolishStylePackId",
                    &mut next.selection_polish_style_pack_id,
                ),
            ] {
                if let Some(id) = prefs[key].as_str() {
                    if packs.iter().any(|pack| pack.id == id) {
                        *field = id.into();
                    } else {
                        missing_style = true;
                    }
                }
            }
            crate::commands::persist_strict_settings(coord, next)?;
            if missing_style {
                errors.insert(
                    "providerSelection".into(),
                    "channel selection restored; missing style packs were kept unchanged".into(),
                );
            } else {
                applied.push("providerSelection");
            }
        }
        Ok(())
    });
    if let Err(error) = result {
        for (selected, key) in [
            (selection, "providerSelection"),
            (credentials, "credentials"),
        ] {
            if selected && !applied.contains(&key) {
                errors.insert(key.into(), error.clone().into());
            }
        }
    }
    serde_json::json!({"applied":applied,"errors":errors}).to_string()
}

fn local_bundle_error(error: impl std::fmt::Display) -> String {
    serde_json::json!({"ok": false, "error": error.to_string()}).to_string()
}

fn export_local_migration_bundle_json(
    mode: &str,
    include_credentials: bool,
    password: &str,
) -> String {
    let result = catch_jni_panic("export migration bundle", || {
        let backend = CORE_BACKEND.get().ok_or("backend unavailable")?;
        let mode = match mode {
            "share_redacted" => openless_core::local_migration_bundle::BundleMode::ShareRedacted,
            "personal_migration" => {
                openless_core::local_migration_bundle::BundleMode::PersonalMigration
            }
            _ => return Err("invalid migration bundle mode".into()),
        };
        let (credential_policy, password) = if include_credentials {
            let password = openless_core::local_migration_bundle::BundlePassword::new(password)
                .map_err(|error| error.to_string())?;
            (
                openless_core::local_migration_bundle::CredentialPolicy::PasswordEncrypted,
                Some(password),
            )
        } else {
            (
                openless_core::local_migration_bundle::CredentialPolicy::Omit,
                None,
            )
        };
        let options = openless_core::local_migration_bundle::BundleExportOptions {
            mode,
            credential_policy,
            password,
            app_version: env!("CARGO_PKG_VERSION").into(),
            portable_android_preferences: None,
        };
        let artifact =
            tauri::async_runtime::block_on(backend.export_local_migration_bundle(options))
                .map_err(|error| error.message)?;
        Ok(serde_json::json!({
            "inspection": artifact.inspection,
            "bundleBase64": base64::engine::general_purpose::STANDARD.encode(&artifact.bytes),
        }))
    });
    match result {
        Ok(payload) => serde_json::json!({"ok": true, "payload": payload}).to_string(),
        Err(error) => local_bundle_error(error),
    }
}

fn inspect_local_migration_bundle_json(bundle_base64: &str) -> String {
    let result = (|| -> Result<serde_json::Value, String> {
        let backend = CORE_BACKEND.get().ok_or("backend unavailable")?;
        let bytes = base64::engine::general_purpose::STANDARD
            .decode(bundle_base64)
            .map_err(|_| "invalid bundle encoding")?;
        let inspection = backend
            .inspect_local_migration_bundle(&bytes)
            .map_err(|error| error.message)?;
        serde_json::to_value(inspection).map_err(|_| "invalid bundle inspection".into())
    })();
    match result {
        Ok(payload) => serde_json::json!({"ok": true, "payload": payload}).to_string(),
        Err(error) => local_bundle_error(error),
    }
}

fn preview_local_migration_bundle_json(bundle_base64: &str, password: &str, mode: &str) -> String {
    let result = catch_jni_panic("preview migration bundle", || {
        let backend = CORE_BACKEND.get().ok_or("backend unavailable")?;
        let bytes = base64::engine::general_purpose::STANDARD
            .decode(bundle_base64)
            .map_err(|_| "invalid bundle encoding")?;
        let password = if password.is_empty() {
            None
        } else {
            Some(
                openless_core::local_migration_bundle::BundlePassword::new(password)
                    .map_err(|error| error.to_string())?,
            )
        };
        let mode = match mode {
            "merge" => openless_core::local_migration_bundle::RestoreMode::Merge,
            "replace" => openless_core::local_migration_bundle::RestoreMode::Replace,
            _ => return Err("invalid migration restore mode".into()),
        };
        let preview = tauri::async_runtime::block_on(
            backend.preview_local_migration_bundle(&bytes, password, mode),
        )
        .map_err(|error| error.message)?;
        serde_json::to_value(preview).map_err(|_| "invalid bundle preview".into())
    });
    match result {
        Ok(payload) => serde_json::json!({"ok": true, "payload": payload}).to_string(),
        Err(error) => local_bundle_error(error),
    }
}

fn import_local_migration_bundle_json(
    bundle_base64: &str,
    password: &str,
    mode: &str,
    choices_json: &str,
    expected_generation: &str,
    android_revision: &str,
) -> String {
    let result = catch_jni_panic("import migration bundle", || {
        let backend = CORE_BACKEND.get().ok_or("backend unavailable")?;
        let bytes = base64::engine::general_purpose::STANDARD
            .decode(bundle_base64)
            .map_err(|_| "invalid bundle encoding")?;
        let password = if password.is_empty() {
            None
        } else {
            Some(
                openless_core::local_migration_bundle::BundlePassword::new(password)
                    .map_err(|error| error.to_string())?,
            )
        };
        let restore_mode = match mode {
            "merge" => openless_core::local_migration_bundle::RestoreMode::Merge,
            "replace" => openless_core::local_migration_bundle::RestoreMode::Replace,
            _ => return Err("invalid migration restore mode".into()),
        };
        let choices: Vec<openless_core::cloud_sync_e2ee_documents::ConflictChoice> =
            serde_json::from_str(choices_json).map_err(|_| "invalid conflict choices")?;
        let expected_generation = if expected_generation.is_empty() {
            return Err("missing expected generation".into());
        } else {
            let value = expected_generation
                .parse::<u64>()
                .map_err(|_| "invalid expected generation")?;
            if value.to_string() != expected_generation {
                return Err("invalid expected generation".into());
            }
            Some(openless_core::cloud_sync_e2ee_documents::Revision::new(
                value,
            ))
        };
        let expected_android_revision =
            (!android_revision.is_empty()).then(|| android_revision.to_owned());
        let inspection = tauri::async_runtime::block_on(backend.import_local_migration_bundle(
            &bytes,
            password,
            restore_mode,
            &choices,
            expected_generation,
            expected_android_revision,
        ))
        .map_err(|error| error.message)?;
        backend.publish_local_migration_state_changed();
        tauri::async_runtime::block_on(backend.refresh_and_publish_credentials())
            .map_err(|error| error.message)?;
        serde_json::to_value(inspection).map_err(|_| "invalid bundle inspection".into())
    });
    match result {
        Ok(payload) => serde_json::json!({"ok": true, "payload": payload}).to_string(),
        Err(error) => local_bundle_error(error),
    }
}

pub fn register_android_backend(backend: Arc<OpenLessBackend>) {
    let _ = CORE_BACKEND.set(backend);
}

#[cfg(target_os = "android")]
pub fn register_android_app_handle(app: tauri::AppHandle) {
    let _ = APP_HANDLE.set(app);
}

/// Rebuilds the "main" WebviewWindow for a fresh `OpenLessBackendWarmupActivity`
/// instance created after the OS truly destroyed the previous one (not a
/// config change) — the settings-reopen black screen this fixes.
///
/// Wry's own `android_setup()` (src/android/mod.rs) only sends a
/// `CreateWebView` message for an Activity instance whose `activity_id` is
/// already a key in its `WEBVIEW_ATTRIBUTES` map — populated once, for
/// whichever Activity happened to be first. A real Activity destroy erases
/// that map entry (`main_pipe.rs`'s `OnDestroy` handler calls
/// `destroy_webview()`), and a brand new Activity instance gets its own,
/// never-seen-before `activity_id` (falls back to `hashCode()` — see
/// `WryActivity.kt`), so it never matches and `onWebViewCreate()` never
/// fires: a permanently black window, confirmed via on-device logcat.
///
/// Calling this after the new Activity's `onCreate()` mirrors exactly how
/// the very first "main" window gets built at cold app start: Tao's
/// `Window::new()` on Android (`tao::platform_impl::android`) resolves the
/// target Activity via `next_available_activity()` — the first registered
/// Activity that doesn't have a window yet — which is precisely this fresh
/// instance (its own `onActivityCreate()` already registered it with
/// `window_created: false` by the time this runs). No explicit Activity
/// reference needs to cross the JNI boundary for this call.
#[cfg(target_os = "android")]
pub fn ensure_main_webview_window() -> Result<(), String> {
    use tauri::Manager;

    let app = APP_HANDLE
        .get()
        .ok_or_else(|| "AppHandle not yet registered".to_string())?;
    // This only ever runs from a fresh OpenLessBackendWarmupActivity.onCreate()
    // (see its call site) — which Kotlin only reaches after openSettings()
    // already decided no live instance exists (openSettingsIfRunning()
    // failed). So any "main" record found here is necessarily stale: on-device
    // logs showed Tauri's own WindowManager can keep a "main" entry around
    // even after Wry's activity_id-keyed bookkeeping (WEBVIEW_ATTRIBUTES/
    // CONTEXTS/ACTIVITY_PROXY) has already been cleared for the dead Activity
    // — trusting "already exists" as "nothing to do" here left the window
    // permanently un-rebuilt for the new activity_id (silent black screen,
    // no error, nothing to catch). Always destroy-then-rebuild instead
    // (see below for why "destroy" alone isn't the whole fix).
    if let Some(stale) = app.get_webview_window("main") {
        // Both close() and destroy() are asynchronous despite their doc
        // comments' wording — confirmed by reading tauri-runtime-wry's
        // source: both just send a message through the tao event loop's
        // proxy and return immediately (`self.context.proxy.send_event(...)`),
        // they don't block on the event loop actually processing it. The
        // label is only dropped from Tauri's own AppManager registry when a
        // genuine platform WindowEvent::Destroyed later bubbles all the way
        // up (AppManager::on_window_close, private to the tauri crate — this
        // file has no other way to reach it). Firing destroy() and
        // immediately calling build() right after, as before, raced that:
        // on-device logs showed the label still present a line later. Give
        // the event loop a short bounded window to actually catch up before
        // giving up — this runs on the calling JNI thread (Android's UI
        // thread, from onCreate()), so it must stay short even though it
        // means blocking that thread briefly.
        let destroyed = stale.destroy();
        log::info!(
            "[android-native] ensure_main_webview_window: destroy() requested for stale main window ok={}",
            destroyed.is_ok()
        );
        const POLL_INTERVAL: std::time::Duration = std::time::Duration::from_millis(20);
        const POLL_ATTEMPTS: u32 = 10; // ~200ms total worst case
        let mut still_present = app.get_webview_window("main").is_some();
        let mut attempts = 0;
        while still_present && attempts < POLL_ATTEMPTS {
            std::thread::sleep(POLL_INTERVAL);
            still_present = app.get_webview_window("main").is_some();
            attempts += 1;
        }
        if still_present {
            // Most likely the same still-unexplained case where the stale
            // window's webview was itself never actually created in the
            // first place — there may be no real platform teardown for
            // destroy() to ever complete, so no amount of waiting here
            // would help. Surfaced as an error rather than silently
            // continuing into a doomed build() call; the caller's own
            // stuck-instance watchdog is what actually recovers from this.
            log::warn!(
                "[android-native] ensure_main_webview_window: main window record still present after {}ms; giving up",
                POLL_ATTEMPTS * POLL_INTERVAL.as_millis() as u32
            );
            return Err("stale main window did not clear in time".to_string());
        } else if attempts > 0 {
            log::info!(
                "[android-native] ensure_main_webview_window: stale main window cleared after {}ms",
                attempts * POLL_INTERVAL.as_millis() as u32
            );
        }
    }
    let result =
        tauri::WebviewWindowBuilder::new(app, "main", tauri::WebviewUrl::App("index.html".into()))
            .build();
    log::info!(
        "[android-native] ensure_main_webview_window: build ok={}",
        result.is_ok()
    );
    result
        .map(|_| ())
        .map_err(|error| format!("rebuild main webview window: {error}"))
}

pub fn notify_capsule_state(payload: &CapsulePayload) {
    #[cfg(target_os = "android")]
    {
        let state = capsule_state_name(payload.state);
        let message = payload.message.as_deref();
        // #region agent log
        let has_ctx = crate::android::jni::android::has_active_activity();
        log::warn!(
            "[OpenLessDbg58c22b] {{\"sessionId\":\"58c22b\",\"hypothesisId\":\"A\",\"location\":\"native_bridge::notify_capsule_state\",\"message\":\"notify attempt\",\"data\":{{\"state\":\"{state}\",\"hasCtx\":{has_ctx}}},\"timestamp\":{}}}",
            std::time::SystemTime::now()
                .duration_since(std::time::UNIX_EPOCH)
                .map(|d| d.as_millis())
                .unwrap_or(0)
        );
        // #endregion
        if let Err(error) = crate::android::jni::android::with_android_env(|env, context| {
            crate::android::jni::android::notify_overlay_bridge_with_session(
                env,
                context,
                state,
                message,
                payload.level,
                payload.session_id.as_deref(),
            )
        }) {
            log::warn!("[android-native] notify overlay bridge failed: {error}");
            // #region agent log
            log::warn!(
                "[OpenLessDbg58c22b] {{\"sessionId\":\"58c22b\",\"hypothesisId\":\"A\",\"location\":\"native_bridge::notify_capsule_state\",\"message\":\"notify failed\",\"data\":{{\"error\":\"{error}\",\"state\":\"{state}\"}},\"timestamp\":{}}}",
                std::time::SystemTime::now()
                    .duration_since(std::time::UNIX_EPOCH)
                    .map(|d| d.as_millis())
                    .unwrap_or(0)
            );
            // #endregion
        }
    }
    let _ = payload;
}

pub fn show_overlay() -> Result<(), String> {
    #[cfg(target_os = "android")]
    {
        crate::android::jni::android::with_android_env(|env, context| {
            show_overlay_with_context(env, context)
        })?;
    }
    Ok(())
}

pub fn hide_overlay() -> Result<(), String> {
    #[cfg(target_os = "android")]
    {
        crate::android::jni::android::with_android_env(|env, context| {
            hide_overlay_with_context(env, context)
        })?;
    }
    Ok(())
}

pub fn replace_overlay() -> Result<(), String> {
    #[cfg(target_os = "android")]
    {
        crate::android::jni::android::with_android_env(|env, context| {
            replace_overlay_with_context(env, context)
        })?;
    }
    Ok(())
}

pub fn refresh_overlay_layout() -> Result<(), String> {
    #[cfg(target_os = "android")]
    {
        crate::android::jni::android::with_android_env(|env, context| {
            crate::android::jni::android::start_service_action(
                env,
                context,
                "com.openless.app.OpenLessOverlayService",
                "com.openless.app.overlay.REFRESH_LAYOUT",
            )
        })?;
    }
    Ok(())
}

pub fn refresh_overlay_if_visible() -> Result<(), String> {
    if is_overlay_visible() {
        refresh_overlay_layout()
    } else {
        Ok(())
    }
}

#[cfg(target_os = "android")]
fn show_overlay_with_context(
    env: &mut jni::JNIEnv,
    context: &jni::objects::JObject,
) -> Result<(), String> {
    crate::android::jni::android::start_service_action(
        env,
        context,
        "com.openless.app.OpenLessOverlayService",
        "com.openless.app.overlay.SHOW",
    )?;
    OVERLAY_VISIBLE.store(true, std::sync::atomic::Ordering::SeqCst);
    Ok(())
}

#[cfg(target_os = "android")]
fn hide_overlay_with_context(
    env: &mut jni::JNIEnv,
    context: &jni::objects::JObject,
) -> Result<(), String> {
    crate::android::jni::android::start_service_action(
        env,
        context,
        "com.openless.app.OpenLessOverlayService",
        "com.openless.app.overlay.HIDE",
    )?;
    OVERLAY_VISIBLE.store(false, std::sync::atomic::Ordering::SeqCst);
    Ok(())
}

#[cfg(target_os = "android")]
fn replace_overlay_with_context(
    env: &mut jni::JNIEnv,
    context: &jni::objects::JObject,
) -> Result<(), String> {
    crate::android::jni::android::start_service_action(
        env,
        context,
        "com.openless.app.OpenLessOverlayService",
        "com.openless.app.overlay.REPLACE_OVERLAY",
    )?;
    OVERLAY_VISIBLE.store(true, std::sync::atomic::Ordering::SeqCst);
    Ok(())
}

pub fn is_overlay_visible() -> bool {
    OVERLAY_VISIBLE.load(std::sync::atomic::Ordering::SeqCst)
}

/// Called by the Kotlin overlay service's onDestroy() to synchronously clear
/// the OVERLAY_VISIBLE flag when the OS kills the service, keeping
/// refresh_overlay_if_visible() from sending commands to a dead service.
pub fn notify_overlay_destroyed() {
    OVERLAY_VISIBLE.store(false, std::sync::atomic::Ordering::SeqCst);
    log::info!("[android-native] overlay service destroyed — OVERLAY_VISIBLE reset");
}

fn request_start_cancel(start_generation: i64) {
    START_CANCEL_REQUESTS
        .get_or_init(|| Mutex::new(HashSet::new()))
        .lock()
        .expect("start cancel mutex poisoned")
        .insert(start_generation);
}

fn take_start_cancel(start_generation: i64) -> bool {
    START_CANCEL_REQUESTS
        .get_or_init(|| Mutex::new(HashSet::new()))
        .lock()
        .expect("start cancel mutex poisoned")
        .remove(&start_generation)
}

fn notify_overlay_start_failed(start_generation: i64, message: &str) {
    #[cfg(target_os = "android")]
    if let Err(error) = crate::android::jni::android::with_android_env(|env, context| {
        crate::android::jni::android::notify_overlay_session_start_failed(
            env,
            context,
            start_generation,
            Some(message),
        )
    }) {
        log::warn!("[android-native] overlay start failure notify failed: {error}");
    }
}

fn spawn_start_dictation(translation: bool, start_generation: i64) {
    let Some(backend) = CORE_BACKEND.get().cloned() else {
        log::warn!("[android-native] core backend unavailable");
        take_start_cancel(start_generation);
        notify_overlay_start_failed(start_generation, "语音服务未就绪");
        return;
    };
    tauri::async_runtime::spawn(async move {
        match start_core_dictation(&backend, translation).await {
            Ok(session_id) => {
                if take_start_cancel(start_generation) {
                    spawn_cancel_dictation_session_with_start_failure(
                        session_id.to_string(),
                        start_generation,
                    );
                    return;
                }
                #[cfg(target_os = "android")]
                if let Err(error) = crate::android::jni::android::with_android_env(|env, context| {
                    crate::android::jni::android::notify_overlay_session_started(
                        env,
                        context,
                        start_generation,
                        &session_id.to_string(),
                    )
                }) {
                    log::warn!("[android-native] overlay session identity notify failed: {error}");
                    spawn_cancel_dictation_session_with_start_failure(
                        session_id.to_string(),
                        start_generation,
                    );
                }
            }
            Err(error) => {
                take_start_cancel(start_generation);
                notify_overlay_start_failed(start_generation, "语音服务启动失败");
                log::warn!(
                    "[android-native] {} failed: {error}",
                    if translation {
                        "start_dictation_with_translation"
                    } else {
                        "start_dictation"
                    }
                );
            }
        }
    });
}

#[cfg(target_os = "android")]
static IME_REQUEST: std::sync::atomic::AtomicI64 = std::sync::atomic::AtomicI64::new(0);
#[cfg(target_os = "android")]
static IME_SESSION: std::sync::Mutex<Option<(i64, openless_core::SessionId)>> =
    std::sync::Mutex::new(None);

#[cfg(target_os = "android")]
#[derive(serde::Deserialize)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
struct ImeCommand {
    action: String,
    request_id: i64,
    #[serde(default)]
    session_id: Option<openless_core::SessionId>,
    #[serde(default)]
    raw: bool,
    #[serde(default)]
    quick_note: bool,
    #[serde(default)]
    cloud: bool,
    // Sent with "start" only: the editor's package and the text around the caret,
    // snapshotted by the IME when recording begins.
    #[serde(default)]
    front_app: Option<String>,
    #[serde(default)]
    cursor_before: Option<String>,
    #[serde(default)]
    cursor_after: Option<String>,
}

#[cfg(target_os = "android")]
fn notify_ime_session(value: serde_json::Value) {
    if matches!(value["kind"].as_str(), Some("completed" | "error")) {
        let mut owner = IME_SESSION.lock().unwrap();
        if owner
            .as_ref()
            .is_some_and(|(request, _)| Some(*request) == value["requestId"].as_i64())
        {
            *owner = None;
        }
    }
    let _ = crate::android::jni::android::with_android_env(|env, context| {
        crate::android::jni::android::notify_ime_session_event(env, context, &value.to_string())
    });
}

#[cfg(target_os = "android")]
fn ime_command(json: &str) -> Result<(), String> {
    use std::sync::atomic::Ordering;
    let command: ImeCommand = serde_json::from_str(json).map_err(|_| "invalid IME command")?;
    let backend = CORE_BACKEND.get().cloned().ok_or("backend unavailable")?;
    let request = command.request_id;
    match command.action.as_str() {
        "start" => {
            IME_REQUEST.store(request, Ordering::SeqCst);
            tauri::async_runtime::spawn(async move {
                if IME_REQUEST.load(Ordering::SeqCst) != request {
                    return;
                }
                if let Err(error) = ensure_core_started(&backend).await {
                    notify_ime_session(
                        serde_json::json!({"kind":"error","requestId":request,"error":format!("{:?}",error.code)}),
                    );
                    return;
                }
                // Core owns the window budget and the envelope format; Kotlin only hands
                // over the two sides of the caret. Metadata only in the log, never the text.
                let cursor_context = openless_core::host_document::window_from_split(
                    command.cursor_before.as_deref().unwrap_or_default(),
                    command.cursor_after.as_deref().unwrap_or_default(),
                    crate::host_document::DEFAULT_BUDGET_CHARS,
                )
                .map(|window| {
                    log::info!(
                        "[cursor-context] status=ok source=input_connection chars_before={} chars_after={} app={:?}",
                        window.before().chars().count(),
                        window.after().chars().count(),
                        command.front_app,
                    );
                    openless_core::prompts::cursor_context_input(window.before(), window.after())
                });
                let mut starting =
                    Box::pin(backend.start_dictation_with_options(DictationStartOptions {
                        insert_text: false,
                        output_target: if command.cloud {
                            openless_core::DictationOutputTarget::CloudNote
                        } else {
                            openless_core::DictationOutputTarget::ForegroundApp
                        },
                        front_app: command.front_app.clone(),
                        cursor_context,
                        ..Default::default()
                    }));
                // The first poll reserves the Core session before any async preparation.
                // Acknowledge that identity now so gestures can classify a Starting session.
                let initial = futures_util::poll!(&mut starting);
                let reserved = match &initial {
                    std::task::Poll::Ready(Ok(id)) => Some(*id),
                    std::task::Poll::Pending => backend.snapshot().dictation.session_id,
                    _ => None,
                };
                if let Some(id) = reserved {
                    *IME_SESSION.lock().unwrap() = Some((request, id));
                    if IME_REQUEST.load(Ordering::SeqCst) == request {
                        notify_ime_session(
                            serde_json::json!({"kind":"started","requestId":request,"sessionId":id}),
                        );
                    } else {
                        let _ = backend.cancel_dictation(Some(id)).await;
                    }
                }
                let result = match initial {
                    std::task::Poll::Ready(result) => result,
                    std::task::Poll::Pending => starting.await,
                };
                match result {
                    Ok(id) if IME_REQUEST.load(Ordering::SeqCst) != request => {
                        let _ = backend.cancel_dictation(Some(id)).await;
                    }
                    Err(error) => notify_ime_session(
                        serde_json::json!({"kind":"error","requestId":request,"error":format!("{:?}",error.code)}),
                    ),
                    _ => {}
                }
            });
        }
        "cloud" => {
            if IME_REQUEST.load(Ordering::SeqCst) != request {
                return Err("stale IME request".into());
            }
            backend
                .set_dictation_cloud_note(
                    command.session_id.ok_or("session missing")?,
                    command.cloud,
                )
                .map_err(|e| e.message)?;
        }
        "stop" => {
            let id = command.session_id.ok_or("session missing")?;
            if IME_REQUEST.load(Ordering::SeqCst) != request {
                return Err("stale IME request".into());
            }
            let cloud = backend.dictation_output_target()
                == Some(openless_core::DictationOutputTarget::CloudNote);
            tauri::async_runtime::spawn(async move {
                let result = backend
                    .stop_dictation_session_with_options(
                        Some(id),
                        DictationStopOptions {
                            raw_requested: Some(command.raw),
                            quick_note: if cloud {
                                None
                            } else {
                                Some(command.quick_note)
                            },
                            ..Default::default()
                        },
                        None,
                    )
                    .await;
                match result {
                    Ok(result) => notify_ime_session(
                        serde_json::json!({"kind":"completed","requestId":request,"sessionId":id,"cloud":cloud,"quickNote":command.quick_note,"text":result.polished_text}),
                    ),
                    Err(error) => notify_ime_session(
                        serde_json::json!({"kind":"error","requestId":request,"sessionId":id,"error":format!("{:?}",error.code)}),
                    ),
                }
            });
        }
        "cancel" => {
            let _ = IME_REQUEST.compare_exchange(request, 0, Ordering::SeqCst, Ordering::SeqCst);
            let id = command.session_id.or_else(|| {
                IME_SESSION
                    .lock()
                    .unwrap()
                    .filter(|(owner, _)| *owner == request)
                    .map(|(_, id)| id)
            });
            if let Some(id) = id {
                tauri::async_runtime::spawn(async move {
                    if let Err(error) = backend.cancel_dictation(Some(id)).await {
                        notify_ime_session(
                            serde_json::json!({"kind":"error","requestId":request,"sessionId":id,"error":format!("{:?}",error.code)}),
                        );
                    }
                });
            }
        }
        _ => return Err("unknown IME action".into()),
    }
    Ok(())
}

fn spawn_stop_dictation() {
    let Some(backend) = CORE_BACKEND.get().cloned() else {
        log::warn!("[android-native] core backend unavailable");
        return;
    };
    tauri::async_runtime::spawn(async move {
        if let Err(error) = stop_core_dictation(&backend, None, None).await {
            log::warn!("[android-native] stop_dictation failed: {error}");
        }
    });
}

fn spawn_stop_dictation_with_translation(translation: bool) {
    let Some(backend) = CORE_BACKEND.get().cloned() else {
        log::warn!("[android-native] core backend unavailable");
        return;
    };
    tauri::async_runtime::spawn(async move {
        if let Err(error) = stop_core_dictation(&backend, Some(translation), None).await {
            log::warn!("[android-native] stop_dictation_with_translation failed: {error}");
        }
    });
}

fn spawn_stop_dictation_as_quick_note() {
    let Some(backend) = CORE_BACKEND.get().cloned() else {
        log::warn!("[android-native] core backend unavailable");
        return;
    };
    tauri::async_runtime::spawn(async move {
        if let Err(error) = stop_core_dictation_as_quick_note(&backend).await {
            log::warn!("[android-native] stop_quick_note failed: {error}");
        }
    });
}

fn notify_overlay_session_error(session_id: openless_core::SessionId, message: &str) {
    #[cfg(target_os = "android")]
    if let Err(error) = crate::android::jni::android::with_android_env(|env, context| {
        crate::android::jni::android::notify_overlay_bridge_with_session(
            env,
            context,
            "error",
            Some(message),
            0.0,
            Some(&session_id.to_string()),
        )
    }) {
        log::warn!("[android-native] overlay session error notify failed: {error}");
    }
}

fn spawn_stop_dictation_session(session_id: String, translation: bool, raw: bool, quick_note: bool) {
    let Ok(session_id) = uuid::Uuid::parse_str(&session_id).map(openless_core::SessionId::from_uuid) else {
        log::warn!("[android-native] invalid session id for stop");
        return;
    };
    let Some(backend) = CORE_BACKEND.get().cloned() else {
        log::warn!("[android-native] core backend unavailable for session stop");
        notify_overlay_session_error(session_id, "语音服务不可用");
        return;
    };
    tauri::async_runtime::spawn(async move {
        if let Err(error) = stop_core_dictation_for_session(&backend, session_id, translation, raw, quick_note).await {
            notify_overlay_session_error(session_id, "语音停止失败");
            log::warn!("[android-native] session-scoped stop failed: {error}");
        }
    });
}

fn spawn_cancel_dictation_session(session_id: String) {
    spawn_cancel_dictation_session_with_generation(session_id, None);
}

fn spawn_cancel_dictation_session_with_start_failure(session_id: String, start_generation: i64) {
    spawn_cancel_dictation_session_with_generation(session_id, Some(start_generation));
}

fn spawn_cancel_dictation_session_with_generation(
    session_id: String,
    start_generation: Option<i64>,
) {
    let Ok(session_id) = uuid::Uuid::parse_str(&session_id).map(openless_core::SessionId::from_uuid) else {
        log::warn!("[android-native] invalid session id for cancel");
        if let Some(start_generation) = start_generation {
            notify_overlay_start_failed(start_generation, "语音会话身份无效");
        }
        return;
    };
    let Some(backend) = CORE_BACKEND.get().cloned() else {
        log::warn!("[android-native] core backend unavailable for session cancel");
        if let Some(start_generation) = start_generation {
            notify_overlay_start_failed(start_generation, "语音服务不可用");
        } else {
            notify_overlay_session_error(session_id, "语音服务不可用");
        }
        return;
    };
    tauri::async_runtime::spawn(async move {
        match backend.cancel_dictation(Some(session_id)).await {
            Ok(()) => {
                if let Some(start_generation) = start_generation {
                    notify_overlay_start_failed(start_generation, "语音已取消");
                }
            }
            Err(error) => {
                if let Some(start_generation) = start_generation {
                    #[cfg(target_os = "android")]
                    if let Err(notify_error) = crate::android::jni::android::with_android_env(|env, context| {
                        crate::android::jni::android::notify_overlay_session_started(
                            env,
                            context,
                            start_generation,
                            &session_id.to_string(),
                        )
                    }) {
                        log::warn!("[android-native] pending-cancel session identity notify failed: {notify_error}");
                    }
                    notify_overlay_start_failed(start_generation, "语音取消失败");
                } else {
                    notify_overlay_session_error(session_id, "语音取消失败");
                }
                log::warn!("[android-native] session-scoped cancel failed: {error}");
            }
        }
    });
}

fn spawn_cancel_dictation() {
    let Some(backend) = CORE_BACKEND.get().cloned() else {
        log::warn!("[android-native] core backend unavailable");
        return;
    };
    tauri::async_runtime::spawn(async move {
        if let Err(error) = cancel_core_dictation(&backend).await {
            log::warn!("[android-native] cancel_dictation failed: {error}");
        }
    });
}

/// Records a spoken correction as a global Dictionary entry instead of a
/// CorrectionRule — the IME's "edit result"/clipboard-correction flows used
/// to auto-generate a pattern->replacement rule from every edit; that's now
/// hand-maintained only (desktop's Corrections settings page), and these
/// flows just remember the corrected word/phrase itself, the same
/// mechanism `add_vocab` (commands/dictionary.rs) exposes to the desktop
/// Dictionary UI. `add_vocabulary_if_absent` skips silently if the phrase
/// is already known, so repeatedly correcting the same word never piles up
/// duplicate entries.
fn spawn_add_vocabulary_word(phrase: String) {
    let Some(backend) = CORE_BACKEND.get().cloned() else {
        log::warn!("[android-native] core backend unavailable");
        return;
    };
    if phrase.trim().is_empty() {
        return;
    }
    tauri::async_runtime::spawn(async move {
        if let Err(error) = backend.add_vocabulary_if_absent(phrase, None) {
            log::warn!("[android-native] add_vocabulary_if_absent failed: {error}");
        }
    });
}

/// Records a correction rule from the IME's "edit result" flow, so a
/// misrecognition the user just fixed by hand also gets fixed automatically
/// for future dictations. Uses the same CorrectionRuleStore desktop's
/// Corrections settings page writes to. Kept alongside
/// spawn_add_vocabulary_word() above rather than replaced by it — this
/// branch's own IME flows write to the Dictionary now, but upstream/beta's
/// other call sites still rely on the CorrectionRule store.
fn spawn_add_correction_rule(pattern: String, replacement: String) {
    let Some(backend) = CORE_BACKEND.get().cloned() else {
        log::warn!("[android-native] core backend unavailable");
        return;
    };
    if pattern.is_empty() || replacement.is_empty() || pattern == replacement {
        return;
    }
    tauri::async_runtime::spawn(async move {
        // Idempotent by pattern: a rule for this exact wrong text should
        // never exist twice. The clipboard swipe UI already gates "add" to
        // only fire when no rule exists yet for that text, but that is only
        // a UI-level hint — this is also reachable from the dictation "edit
        // result" flow, so the actual duplicate-prevention guarantee belongs
        // here, not in either caller.
        match backend.list_correction_rules() {
            Ok(existing) => {
                for rule in existing.into_iter().filter(|rule| rule.pattern == pattern) {
                    if let Err(error) = backend.remove_correction_rule(&rule.id) {
                        log::warn!(
                            "[android-native] remove stale correction rule before re-add failed: {error}"
                        );
                    }
                }
            }
            Err(error) => {
                log::warn!("[android-native] list_correction_rules before add failed: {error}");
            }
        }
        if let Err(error) = backend.add_correction_rule(pattern, replacement) {
            log::warn!("[android-native] add_correction_rule failed: {error}");
        }
    });
}

/// Every existing correction rule's pattern, so the clipboard swipe-left
/// gesture can show "add" vs. "remove" before the user finishes the drag.
/// Synchronous rather than spawned: list_correction_rules() is just a
/// mutex + small-file read, and the caller needs the answer to render the
/// zone label, not on some later callback.
fn correction_rule_patterns_json() -> String {
    let Some(backend) = CORE_BACKEND.get() else {
        return "[]".to_string();
    };
    match backend.list_correction_rules() {
        Ok(rules) => {
            let patterns: Vec<&str> = rules.iter().map(|rule| rule.pattern.as_str()).collect();
            serde_json::to_string(&patterns).unwrap_or_else(|_| "[]".to_string())
        }
        Err(error) => {
            log::warn!("[android-native] list_correction_rules failed: {error}");
            "[]".to_string()
        }
    }
}

/// Every existing Dictionary entry's phrase — same purpose as
/// correction_rule_patterns_json() above, for the clipboard swipe-left
/// zone's "add"/"remove" label and the row's "✎" marker, now that adding
/// from the IME writes to the Dictionary instead of a CorrectionRule.
fn vocabulary_phrases_json() -> String {
    let Some(backend) = CORE_BACKEND.get() else {
        return "[]".to_string();
    };
    match backend.list_vocabulary() {
        Ok(entries) => {
            let phrases: Vec<&str> = entries.iter().map(|entry| entry.phrase.as_str()).collect();
            serde_json::to_string(&phrases).unwrap_or_else(|_| "[]".to_string())
        }
        Err(error) => {
            log::warn!("[android-native] list_vocabulary failed: {error}");
            "[]".to_string()
        }
    }
}

/// Removes every Dictionary entry whose phrase exactly matches — the
/// clipboard swipe-left "remove" action's counterpart to
/// spawn_add_vocabulary_word() above. Idempotent: no match is a silent
/// no-op, same as remove_vocabulary(id) itself.
fn spawn_remove_vocabulary_word(phrase: String) {
    let Some(backend) = CORE_BACKEND.get().cloned() else {
        log::warn!("[android-native] core backend unavailable");
        return;
    };
    if phrase.is_empty() {
        return;
    }
    tauri::async_runtime::spawn(async move {
        let ids: Vec<String> = match backend.list_vocabulary() {
            Ok(entries) => entries
                .into_iter()
                .filter(|entry| entry.phrase == phrase)
                .map(|entry| entry.id)
                .collect(),
            Err(error) => {
                log::warn!("[android-native] list_vocabulary for remove failed: {error}");
                return;
            }
        };
        for id in ids {
            if let Err(error) = backend.remove_vocabulary(&id) {
                log::warn!("[android-native] remove_vocabulary failed: {error}");
            }
        }
    });
}

/// Removes every correction rule whose pattern exactly matches — the
/// clipboard swipe-left "remove" action. Idempotent like the underlying
/// store's remove(id): no match is a silent no-op. Kept alongside
/// spawn_remove_vocabulary_word() above for the same reason
/// spawn_add_correction_rule() is kept alongside spawn_add_vocabulary_word().
fn spawn_remove_correction_rule(pattern: String) {
    let Some(backend) = CORE_BACKEND.get().cloned() else {
        log::warn!("[android-native] core backend unavailable");
        return;
    };
    if pattern.is_empty() {
        return;
    }
    tauri::async_runtime::spawn(async move {
        let ids: Vec<String> = match backend.list_correction_rules() {
            Ok(rules) => rules
                .into_iter()
                .filter(|rule| rule.pattern == pattern)
                .map(|rule| rule.id)
                .collect(),
            Err(error) => {
                log::warn!("[android-native] list_correction_rules for remove failed: {error}");
                return;
            }
        };
        for id in ids {
            if let Err(error) = backend.remove_correction_rule(&id) {
                log::warn!("[android-native] remove_correction_rule failed: {error}");
            }
        }
    });
}

async fn ensure_core_started(backend: &OpenLessBackend) -> Result<(), BackendError> {
    if !backend.snapshot().running {
        backend.start().await?;
    }
    Ok(())
}

async fn start_core_dictation(
    backend: &OpenLessBackend,
    translation: bool,
) -> Result<openless_core::SessionId, BackendError> {
    ensure_core_started(backend).await?;
    backend
        .start_dictation_with_options(DictationStartOptions {
            translation_requested: translation,
            output_target: openless_core::DictationOutputTarget::Undecided,
            ..DictationStartOptions::default()
        })
        .await
}

async fn stop_core_dictation_for_session(
    backend: &OpenLessBackend,
    session_id: openless_core::SessionId,
    translation: bool,
    raw: bool,
    quick_note: bool,
) -> Result<openless_core::DictationResult, BackendError> {
    ensure_core_started(backend).await?;
    backend
        .stop_dictation_session_with_options(
            Some(session_id),
            DictationStopOptions {
                translation_requested: Some(translation),
                raw_requested: Some(raw),
                quick_note: Some(quick_note),
            },
            None,
        )
        .await
}

async fn stop_core_dictation(
    backend: &OpenLessBackend,
    translation: Option<bool>,
    raw: Option<bool>,
) -> Result<openless_core::DictationResult, BackendError> {
    ensure_core_started(backend).await?;
    backend
        .stop_dictation_with_options(DictationStopOptions {
            translation_requested: translation,
            raw_requested: raw,
            quick_note: Some(false),
        })
        .await
}

async fn stop_core_dictation_as_quick_note(backend: &OpenLessBackend) -> Result<(), BackendError> {
    ensure_core_started(backend).await?;
    backend
        .stop_dictation_with_options(DictationStopOptions {
            translation_requested: None,
            raw_requested: None,
            quick_note: Some(true),
        })
        .await
        .map(|_| ())
}

async fn cancel_core_dictation(backend: &OpenLessBackend) -> Result<(), BackendError> {
    match backend.cancel_dictation(None).await {
        Err(error) if error.code == BackendErrorCode::InvalidState => Ok(()),
        result => result,
    }
}

fn spawn_switch_style_pack() {
    let Some(coordinator) = COORDINATOR.get().cloned() else {
        log::warn!("[android-native] coordinator unavailable");
        return;
    };
    coordinator.switch_to_previous_style_pack();
}

fn spawn_finalize_voice_edit_from_overlay() {
    let Some(coordinator) = COORDINATOR.get().cloned() else {
        return;
    };
    tauri::async_runtime::spawn(async move {
        if let Err(error) = coordinator.finalize_voice_edit_from_overlay().await {
            log::warn!("[android-native] finalize voice edit failed: {error}");
            // A failed capture leaves the original recording available for retry/cancel.
            let recording = CORE_BACKEND.get().is_some_and(|backend| {
                matches!(
                    backend.snapshot().dictation.phase,
                    openless_core::DictationPhase::Starting
                        | openless_core::DictationPhase::Recording
                )
            });
            #[cfg(target_os = "android")]
            let _ = crate::android::jni::android::with_android_env(|env, context| {
                crate::android::jni::android::notify_overlay_bridge(
                    env,
                    context,
                    if recording { "recording" } else { "error" },
                    recording.then_some("无法启动语音编辑，请确认已启用该功能并聚焦外部输入框"),
                    0.0,
                )?;
                crate::android::jni::android::show_overlay_toast(
                    env,
                    context,
                    "无法启动语音编辑，请确认已启用该功能并聚焦外部输入框",
                )
            });
            let _ = recording;
        }
    });
}

fn capsule_state_name(state: CapsuleState) -> &'static str {
    match state {
        CapsuleState::Idle => "idle",
        CapsuleState::Recording => "recording",
        CapsuleState::Transcribing => "transcribing",
        CapsuleState::Polishing => "polishing",
        CapsuleState::Done => "done",
        CapsuleState::Cancelled => "cancelled",
        CapsuleState::Error => "error",
    }
}

#[cfg(target_os = "android")]
mod jni_exports {
    use super::*;
    use jni::objects::{JClass, JObject, JString};
    use jni::sys::{jboolean, jlong, jstring, JNIEnv};
    use jni::JNIEnv as JniEnv;

    #[no_mangle]
    pub extern "system" fn Java_com_openless_app_OpenLessNative_nativePendingVocabularySuggestions(
        env: JniEnv,
        _: JClass,
    ) -> jstring {
        let pending = CORE_BACKEND
            .get()
            .map(|b| b.pending_corrections())
            .unwrap_or_default();
        let json = serde_json::to_string(&pending).unwrap_or_else(|_| "[]".to_string());
        env.new_string(json)
            .map(|s| s.into_raw())
            .unwrap_or(std::ptr::null_mut())
    }

    #[no_mangle]
    pub extern "system" fn Java_com_openless_app_OpenLessNative_nativeResolveVocabularySuggestion(
        mut env: JniEnv,
        _: JClass,
        id: JString,
        accept: jboolean,
    ) -> jboolean {
        let Some(backend) = CORE_BACKEND.get() else {
            return 0;
        };
        let Ok(id) = env.get_string(&id) else {
            return 0;
        };
        let id: String = id.into();
        if accept != 0 {
            backend.accept_pending_correction(&id).is_ok() as jboolean
        } else {
            backend.reject_pending_correction(&id);
            1
        }
    }

    #[no_mangle]
    pub extern "system" fn Java_com_openless_app_OpenLessNative_nativeAddLearnedVocabulary(
        mut env: JniEnv,
        _: JClass,
        phrase: JString,
    ) -> jboolean {
        let Some(backend) = CORE_BACKEND.get() else {
            return 0;
        };
        let Ok(phrase) = env.get_string(&phrase) else {
            return 0;
        };
        let phrase: String = phrase.into();
        if phrase.trim().is_empty() {
            return 0;
        }
        backend.add_learned_vocabulary(phrase).is_ok() as jboolean
    }

    unsafe fn with_jni_context<R>(
        env_ptr: *mut JNIEnv,
        context: JObject,
        f: impl for<'local> FnOnce(&mut JniEnv<'local>, &JObject<'local>) -> Result<R, String>,
    ) -> Result<R, String> {
        let mut env =
            JniEnv::from_raw(env_ptr).map_err(|error| format!("attach JNI env: {error}"))?;
        f(&mut env, &context)
    }

    #[no_mangle]
    pub unsafe extern "system" fn Java_com_openless_app_OpenLessNative_nativePublicDictionary(
        env: *mut JNIEnv,
        _class: JClass,
        base: jstring,
        action: jstring,
    ) -> jstring {
        let Ok(mut env) = JniEnv::from_raw(env) else {
            return std::ptr::null_mut();
        };
        let result = catch_jni_panic("public dictionary", || {
            let base = env
                .get_string(&JString::from_raw(base))
                .map(String::from)
                .map_err(|_| "invalid dictionary path")?;
            let action = env
                .get_string(&JString::from_raw(action))
                .map(String::from)
                .map_err(|_| "invalid dictionary action")?;
            let base = std::path::PathBuf::from(base);
            if base.file_name().and_then(|s| s.to_str())
                != Some(openless_core::ime_dictionary::BUNDLED_DIRECTORY)
            {
                return Err("unexpected dictionary directory".into());
            }
            let status = match action.as_str() {
                "select" => openless_core::ime_dictionary::select(&base),
                "reject" => openless_core::ime_dictionary::reject(&base),
                "update" => tauri::async_runtime::block_on(openless_core::ime_dictionary::update(
                    &base, false,
                ))?,
                _ => return Err("unsupported dictionary action".into()),
            };
            serde_json::to_value(status).map_err(|_| "encode dictionary status".into())
        });
        crate::android::jni::android::export_jstring(
            &mut env,
            &match result {
                Ok(value) => value.to_string(),
                Err(error) => serde_json::json!({"error":error}).to_string(),
            },
        )
    }

    #[no_mangle]
    pub unsafe extern "system" fn Java_com_openless_app_OpenLessNative_nativeCloudPinyin(
        env: *mut JNIEnv,
        _class: JClass,
        pinyin: jstring,
    ) -> jstring {
        let Ok(mut env) = JniEnv::from_raw(env) else {
            return std::ptr::null_mut();
        };
        let result = catch_jni_panic("cloud pinyin", || {
            let input = env.get_string(&JString::from_raw(pinyin)).map(String::from);
            Ok(input
                .map(|query| {
                    tauri::async_runtime::block_on(openless_core::ime_cloud::query(&query))
                })
                .unwrap_or_default())
        })
        .unwrap_or_default();
        crate::android::jni::android::export_jstring(
            &mut env,
            &serde_json::json!(result).to_string(),
        )
    }

    #[no_mangle]
    pub unsafe extern "system" fn Java_com_openless_app_OpenLessNative_nativeImeCommand(
        env: *mut JNIEnv,
        _class: JClass,
        json: jstring,
    ) -> jstring {
        let Ok(mut env) = JniEnv::from_raw(env) else {
            return std::ptr::null_mut();
        };
        let input = env
            .get_string(&JString::from_raw(json))
            .map(|v| String::from(v));
        let result = input
            .map_err(|_| "invalid JNI input".to_string())
            .and_then(|json| ime_command(&json));
        let response = match result {
            Ok(()) => serde_json::json!({"ok":true}),
            Err(error) => serde_json::json!({"ok":false,"error":error}),
        };
        crate::android::jni::android::export_jstring(&mut env, &response.to_string())
    }

    #[no_mangle]
    pub unsafe extern "system" fn Java_com_openless_app_OpenLessNative_nativeStartDictation(
        _env: *mut JNIEnv,
        _class: JClass,
        start_generation: jlong,
    ) {
        spawn_start_dictation(false, start_generation);
    }

    #[no_mangle]
    pub unsafe extern "system" fn Java_com_openless_app_OpenLessNative_nativeCancelDictationStart(
        _env: *mut JNIEnv,
        _class: JClass,
        start_generation: jlong,
    ) {
        request_start_cancel(start_generation);
    }

    #[no_mangle]
    pub unsafe extern "system" fn Java_com_openless_app_OpenLessNative_nativeStartDictationWithTranslation(
        _env: *mut JNIEnv,
        _class: JClass,
        translation: jboolean,
        start_generation: jlong,
    ) {
        spawn_start_dictation(translation != 0, start_generation);
    }

    #[no_mangle]
    pub unsafe extern "system" fn Java_com_openless_app_OpenLessNative_nativeStopDictation(
        _env: *mut JNIEnv,
        _class: JClass,
    ) {
        spawn_stop_dictation();
    }

    #[no_mangle]
    pub unsafe extern "system" fn Java_com_openless_app_OpenLessNative_nativeStopDictationWithTranslation(
        _env: *mut JNIEnv,
        _class: JClass,
        translation: jboolean,
    ) {
        spawn_stop_dictation_with_translation(translation != 0);
    }

    #[no_mangle]
    pub unsafe extern "system" fn Java_com_openless_app_OpenLessNative_nativeStopDictationWithSession(
        env: *mut JNIEnv,
        _class: JClass,
        session_id: jstring,
        translation: jboolean,
        raw: jboolean,
        quick_note: jboolean,
    ) {
        let mut jni_env = match JniEnv::from_raw(env) {
            Ok(env) => env,
            Err(error) => {
                log::warn!("[android-native] attach JNI env for session stop failed: {error}");
                return;
            }
        };
        let session_id = match jni_env.get_string(&JString::from_raw(session_id)) {
            Ok(value) => value.to_string_lossy().into_owned(),
            Err(error) => {
                log::warn!("[android-native] read session id for stop failed: {error}");
                return;
            }
        };
        spawn_stop_dictation_session(session_id, translation != 0, raw != 0, quick_note != 0);
    }

    #[no_mangle]
    pub unsafe extern "system" fn Java_com_openless_app_OpenLessNative_nativeStopDictationAsQuickNote(
        _env: *mut JNIEnv,
        _class: JClass,
    ) {
        spawn_stop_dictation_as_quick_note();
    }

    #[no_mangle]
    pub unsafe extern "system" fn Java_com_openless_app_OpenLessNative_nativeCancelDictation(
        _env: *mut JNIEnv,
        _class: JClass,
    ) {
        spawn_cancel_dictation();
    }

    #[no_mangle]
    pub unsafe extern "system" fn Java_com_openless_app_OpenLessNative_nativeCancelDictationSession(
        env: *mut JNIEnv,
        _class: JClass,
        session_id: jstring,
    ) {
        let mut jni_env = match JniEnv::from_raw(env) {
            Ok(env) => env,
            Err(error) => {
                log::warn!("[android-native] attach JNI env for session cancel failed: {error}");
                return;
            }
        };
        let session_id = match jni_env.get_string(&JString::from_raw(session_id)) {
            Ok(value) => value.to_string_lossy().into_owned(),
            Err(error) => {
                log::warn!("[android-native] read session id for cancel failed: {error}");
                return;
            }
        };
        spawn_cancel_dictation_session(session_id);
    }

    #[no_mangle]
    pub unsafe extern "system" fn Java_com_openless_app_OpenLessNative_nativeAddVocabularyWord(
        env: *mut JNIEnv,
        _class: JClass,
        phrase: jstring,
    ) {
        let mut jni_env = match JniEnv::from_raw(env) {
            Ok(env) => env,
            Err(error) => {
                log::warn!(
                    "[android-native] attach JNI env for add_vocabulary_word failed: {error}"
                );
                return;
            }
        };
        let phrase_str: String = jni_env
            .get_string(&JString::from_raw(phrase))
            .map(|value| value.into())
            .unwrap_or_default();
        spawn_add_vocabulary_word(phrase_str);
    }

    #[no_mangle]
    pub unsafe extern "system" fn Java_com_openless_app_OpenLessNative_nativeAddCorrectionRule(
        env: *mut JNIEnv,
        _class: JClass,
        pattern: jstring,
        replacement: jstring,
    ) {
        let mut jni_env = match JniEnv::from_raw(env) {
            Ok(env) => env,
            Err(error) => {
                log::warn!(
                    "[android-native] attach JNI env for add_correction_rule failed: {error}"
                );
                return;
            }
        };
        let pattern_str: String = jni_env
            .get_string(&JString::from_raw(pattern))
            .map(|value| value.into())
            .unwrap_or_default();
        let replacement_str: String = jni_env
            .get_string(&JString::from_raw(replacement))
            .map(|value| value.into())
            .unwrap_or_default();
        spawn_add_correction_rule(pattern_str, replacement_str);
    }

    #[no_mangle]
    pub unsafe extern "system" fn Java_com_openless_app_OpenLessNative_nativeCorrectionRulePatterns(
        env: *mut JNIEnv,
        _class: JClass,
    ) -> jstring {
        let response = correction_rule_patterns_json();
        match JniEnv::from_raw(env) {
            Ok(mut env) => crate::android::jni::android::export_jstring(&mut env, &response),
            Err(_) => std::ptr::null_mut(),
        }
    }

    #[no_mangle]
    pub unsafe extern "system" fn Java_com_openless_app_OpenLessNative_nativeVocabularyPhrases(
        env: *mut JNIEnv,
        _class: JClass,
    ) -> jstring {
        let response = vocabulary_phrases_json();
        match JniEnv::from_raw(env) {
            Ok(mut env) => crate::android::jni::android::export_jstring(&mut env, &response),
            Err(_) => std::ptr::null_mut(),
        }
    }

    #[no_mangle]
    pub unsafe extern "system" fn Java_com_openless_app_OpenLessNative_nativeRemoveVocabularyWord(
        env: *mut JNIEnv,
        _class: JClass,
        phrase: jstring,
    ) {
        let mut jni_env = match JniEnv::from_raw(env) {
            Ok(env) => env,
            Err(error) => {
                log::warn!(
                    "[android-native] attach JNI env for remove_vocabulary_word failed: {error}"
                );
                return;
            }
        };
        let phrase_str: String = jni_env
            .get_string(&JString::from_raw(phrase))
            .map(|value| value.into())
            .unwrap_or_default();
        spawn_remove_vocabulary_word(phrase_str);
    }

    #[no_mangle]
    pub unsafe extern "system" fn Java_com_openless_app_OpenLessNative_nativeRemoveCorrectionRule(
        env: *mut JNIEnv,
        _class: JClass,
        pattern: jstring,
    ) {
        let mut jni_env = match JniEnv::from_raw(env) {
            Ok(env) => env,
            Err(error) => {
                log::warn!(
                    "[android-native] attach JNI env for remove_correction_rule failed: {error}"
                );
                return;
            }
        };
        let pattern_str: String = jni_env
            .get_string(&JString::from_raw(pattern))
            .map(|value| value.into())
            .unwrap_or_default();
        spawn_remove_correction_rule(pattern_str);
    }

    /// "local", "cloud" or "unavailable": which recognizer the next dictation
    /// uses (OpenLessBackend::asr_route()), for the keyboard's status dot.
    /// Blocks on a credential read — call it off the main thread.
    #[no_mangle]
    pub unsafe extern "system" fn Java_com_openless_app_OpenLessNative_nativeAsrRoute(
        env: *mut JNIEnv,
        _class: JClass,
    ) -> jstring {
        let route = catch_jni_panic("ASR route", || {
            Ok(match CORE_BACKEND.get() {
                Some(backend) => match tauri::async_runtime::block_on(backend.asr_route()) {
                    openless_core::AsrRoute::Local => "local",
                    openless_core::AsrRoute::LocalRaw => "localRaw",
                    openless_core::AsrRoute::Cloud => "cloud",
                    openless_core::AsrRoute::Unavailable => "unavailable",
                },
                None => "unavailable",
            })
        })
        .unwrap_or("unavailable");
        match JniEnv::from_raw(env) {
            Ok(mut env) => crate::android::jni::android::export_jstring(&mut env, route),
            Err(_) => std::ptr::null_mut(),
        }
    }

    /// "<local>,<cloud>,<latest>" from history, latest being "local", "cloud"
    /// or empty; null when the backend is not up.
    #[no_mangle]
    pub unsafe extern "system" fn Java_com_openless_app_OpenLessNative_nativeAsrUsage(
        env: *mut JNIEnv,
        _class: JClass,
    ) -> jstring {
        let Some(usage) = CORE_BACKEND.get().and_then(|backend| backend.asr_usage().ok()) else {
            return std::ptr::null_mut();
        };
        let latest = match usage.last_local {
            Some(true) => "local",
            Some(false) => "cloud",
            None => "",
        };
        let encoded = format!("{},{},{}", usage.local, usage.cloud, latest);
        match JniEnv::from_raw(env) {
            Ok(mut env) => crate::android::jni::android::export_jstring(&mut env, &encoded),
            Err(_) => std::ptr::null_mut(),
        }
    }

    #[no_mangle]
    pub unsafe extern "system" fn Java_com_openless_app_OpenLessNative_nativeBackendSnapshot(
        env: *mut JNIEnv,
        _class: JClass,
    ) -> jstring {
        let response = android_backend_snapshot_response(CORE_BACKEND.get().map(Arc::as_ref));
        match JniEnv::from_raw(env) {
            Ok(mut env) => crate::android::jni::android::export_jstring(&mut env, &response),
            Err(_) => std::ptr::null_mut(),
        }
    }

    #[no_mangle]
    pub unsafe extern "system" fn Java_com_openless_app_OpenLessNative_nativeSwitchStylePack(
        _env: *mut JNIEnv,
        _class: JClass,
    ) {
        spawn_switch_style_pack();
    }

    #[no_mangle]
    pub unsafe extern "system" fn Java_com_openless_app_OpenLessNative_nativeFinalizeVoiceEditFromOverlay(
        _env: jni::JNIEnv,
        _class: jni::objects::JClass,
    ) {
        spawn_finalize_voice_edit_from_overlay();
    }

    // Registered from OpenLessRuntimeService.onCreate()/onDestroy() (a
    // foreground Service that starts/stops in lockstep with the IME being
    // active) so with_android_env() (every Rust->Kotlin JNI call, including
    // the dictation/waveform capsule notifications) has a Context valid for
    // that Service's whole lifecycle. This was previously registered from
    // OpenLessBackendWarmupActivity instead — an Activity that spends
    // nearly all its life backgrounded via moveTaskToBack() and can be
    // reclaimed by the OS at any point during that, which is exactly one of
    // the two failure modes this mechanism was already built to avoid (see
    // android::jni::android::ACTIVE_CONTEXT's doc comment) — it just hadn't
    // been pointed at a registrant stable enough to actually avoid it.
    // register_active_activity()/unregister_active_activity() only ever
    // stored a generic JObject, so this parameter never actually needed to
    // be an Activity specifically.
    #[no_mangle]
    pub unsafe extern "system" fn Java_com_openless_app_OpenLessNative_nativeRegisterActivityContext(
        env: *mut JNIEnv,
        _class: JClass,
        context: JObject,
    ) {
        let result = with_jni_context(env, context, |env, context| {
            crate::android::jni::android::register_active_activity(env, context)
        });
        if let Err(error) = result {
            log::warn!("[android-native] register activity context failed: {error}");
        }
    }

    #[no_mangle]
    pub unsafe extern "system" fn Java_com_openless_app_OpenLessNative_nativeUnregisterActivityContext(
        env: *mut JNIEnv,
        _class: JClass,
        context: JObject,
    ) {
        let _ = with_jni_context(env, context, |env, context| {
            crate::android::jni::android::unregister_active_activity(env, context);
            Ok(())
        });
    }

    /// Lets ensureBackendReady() tell "backend healthy but no Activity
    /// left to notify" apart from "backend actually cold" — see
    /// android::jni::android::has_active_activity()'s doc comment.
    #[no_mangle]
    pub unsafe extern "system" fn Java_com_openless_app_OpenLessNative_nativeHasRegisteredActivityContext(
        _env: *mut JNIEnv,
        _class: JClass,
    ) -> jboolean {
        crate::android::jni::android::has_active_activity() as jboolean
    }

    /// Called by the Kotlin overlay service's onDestroy() to clear
    /// OVERLAY_VISIBLE. Fixes Rust-side state permanently desyncing when the
    /// OS kills the service.
    #[no_mangle]
    pub unsafe extern "system" fn Java_com_openless_app_OpenLessNative_nativeNotifyOverlayDestroyed(
        _env: *mut JNIEnv,
        _class: JClass,
    ) {
        notify_overlay_destroyed();
    }

    /// Called from OpenLessBackendWarmupActivity.onCreate() on every fresh
    /// instance — see ensure_main_webview_window()'s doc comment for why
    /// this is what actually fixes the settings-reopen black screen.
    #[no_mangle]
    pub unsafe extern "system" fn Java_com_openless_app_OpenLessNative_nativeEnsureMainWebviewWindow(
        _env: *mut JNIEnv,
        _class: JClass,
    ) -> jboolean {
        match super::ensure_main_webview_window() {
            Ok(()) => crate::android::jni::android::export_jboolean(true),
            Err(error) => {
                log::warn!("[android-native] ensure_main_webview_window failed: {error}");
                crate::android::jni::android::export_jboolean(false)
            }
        }
    }

    #[no_mangle]
    pub unsafe extern "system" fn Java_com_openless_app_OpenLessNative_nativeExportProviderSettings(
        env: *mut JNIEnv,
        _class: JClass,
        include_credentials: jboolean,
    ) -> jstring {
        let response = export_provider_settings_json(include_credentials != 0);
        match JniEnv::from_raw(env) {
            Ok(mut env) => crate::android::jni::android::export_jstring(&mut env, &response),
            Err(_) => std::ptr::null_mut(),
        }
    }

    #[no_mangle]
    pub unsafe extern "system" fn Java_com_openless_app_OpenLessNative_nativeImportProviderSettings(
        env: *mut JNIEnv,
        _class: JClass,
        json: jstring,
        selection: jboolean,
        credentials: jboolean,
    ) -> jstring {
        let Ok(mut env) = JniEnv::from_raw(env) else {
            return std::ptr::null_mut();
        };
        let json = env
            .get_string(&JString::from_raw(json))
            .map(|value| String::from(value));
        let response = match json {
            Ok(json) => import_provider_settings_json(&json, selection != 0, credentials != 0),
            Err(_) => serde_json::json!({"applied":[],"errors":{"providerSelection":"invalid JNI input","credentials":"invalid JNI input"}}).to_string(),
        };
        crate::android::jni::android::export_jstring(&mut env, &response)
    }

    #[no_mangle]
    pub unsafe extern "system" fn Java_com_openless_app_OpenLessNative_nativeExportLocalMigrationBundle(
        env: *mut JNIEnv,
        _class: JClass,
        mode: jstring,
        include_credentials: jboolean,
        password: jstring,
    ) -> jstring {
        let Ok(mut env) = JniEnv::from_raw(env) else {
            return std::ptr::null_mut();
        };
        let mode = env
            .get_string(&JString::from_raw(mode))
            .map(|value| value.to_string_lossy().into_owned());
        let password = env
            .get_string(&JString::from_raw(password))
            .map(|value| value.to_string_lossy().into_owned());
        let response = match (mode, password) {
            (Ok(mode), Ok(password)) => {
                export_local_migration_bundle_json(&mode, include_credentials != 0, &password)
            }
            _ => local_bundle_error("invalid JNI input"),
        };
        crate::android::jni::android::export_jstring(&mut env, &response)
    }

    #[no_mangle]
    pub unsafe extern "system" fn Java_com_openless_app_OpenLessNative_nativePreviewLocalMigrationBundle(
        env: *mut JNIEnv,
        _class: JClass,
        bundle_base64: jstring,
        password: jstring,
        mode: jstring,
    ) -> jstring {
        let Ok(mut env) = JniEnv::from_raw(env) else {
            return std::ptr::null_mut();
        };
        let bundle_base64 = env
            .get_string(&JString::from_raw(bundle_base64))
            .map(|value| value.to_string_lossy().into_owned());
        let password = env
            .get_string(&JString::from_raw(password))
            .map(|value| value.to_string_lossy().into_owned());
        let mode = env
            .get_string(&JString::from_raw(mode))
            .map(|value| value.to_string_lossy().into_owned());
        let response = match (bundle_base64, password, mode) {
            (Ok(bundle), Ok(password), Ok(mode)) => {
                preview_local_migration_bundle_json(&bundle, &password, &mode)
            }
            _ => local_bundle_error("invalid JNI input"),
        };
        crate::android::jni::android::export_jstring(&mut env, &response)
    }

    #[no_mangle]
    pub unsafe extern "system" fn Java_com_openless_app_OpenLessNative_nativeInspectLocalMigrationBundle(
        env: *mut JNIEnv,
        _class: JClass,
        bundle_base64: jstring,
    ) -> jstring {
        let Ok(mut env) = JniEnv::from_raw(env) else {
            return std::ptr::null_mut();
        };
        let bundle_base64 = env
            .get_string(&JString::from_raw(bundle_base64))
            .map(|value| value.to_string_lossy().into_owned());
        let response = match bundle_base64 {
            Ok(bundle) => inspect_local_migration_bundle_json(&bundle),
            Err(_) => local_bundle_error("invalid JNI input"),
        };
        crate::android::jni::android::export_jstring(&mut env, &response)
    }

    #[no_mangle]
    pub unsafe extern "system" fn Java_com_openless_app_OpenLessNative_nativeImportLocalMigrationBundle(
        env: *mut JNIEnv,
        _class: JClass,
        bundle_base64: jstring,
        password: jstring,
        mode: jstring,
        choices_json: jstring,
        expected_generation: jstring,
        android_revision: jstring,
    ) -> jstring {
        let Ok(mut env) = JniEnv::from_raw(env) else {
            return std::ptr::null_mut();
        };
        let bundle_base64 = env
            .get_string(&JString::from_raw(bundle_base64))
            .map(|value| value.to_string_lossy().into_owned());
        let password = env
            .get_string(&JString::from_raw(password))
            .map(|value| value.to_string_lossy().into_owned());
        let mode = env
            .get_string(&JString::from_raw(mode))
            .map(|value| value.to_string_lossy().into_owned());
        let choices_json = env
            .get_string(&JString::from_raw(choices_json))
            .map(|value| value.to_string_lossy().into_owned());
        let expected_generation = env
            .get_string(&JString::from_raw(expected_generation))
            .map(|value| value.to_string_lossy().into_owned());
        let android_revision = env
            .get_string(&JString::from_raw(android_revision))
            .map(|value| value.to_string_lossy().into_owned());
        let response = match (
            bundle_base64,
            password,
            mode,
            choices_json,
            expected_generation,
            android_revision,
        ) {
            (
                Ok(bundle),
                Ok(password),
                Ok(mode),
                Ok(choices),
                Ok(expected_generation),
                Ok(android_revision),
            ) => import_local_migration_bundle_json(
                &bundle,
                &password,
                &mode,
                &choices,
                &expected_generation,
                &android_revision,
            ),
            _ => local_bundle_error("invalid JNI input"),
        };
        crate::android::jni::android::export_jstring(&mut env, &response)
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use openless_core::testing::{
        FixtureDictationEngine, FixtureEngineAction, FixtureTextInserter, RecordingHostActions,
    };
    use openless_core::{
        BackendConfig, BackendDependencies, BackendServices, DictationPhase,
        InMemoryCredentialStore, InsertOutcome, TokioTaskSpawner,
    };

    #[test]
    fn jni_panic_guard_returns_an_error_for_a_panicking_future() {
        let result: Result<(), String> = catch_jni_panic("test operation", || {
            tauri::async_runtime::block_on(async { panic!("simulated TLS panic") })
        });
        assert_eq!(result.unwrap_err(), "test operation failed unexpectedly");
        assert_eq!(catch_jni_panic("test operation", || Ok(42)), Ok(42));
        assert_eq!(
            catch_jni_panic::<()>("test operation", || Err("network error".into())),
            Err("network error".into())
        );
    }

    #[test]
    fn android_snapshot_envelope_always_carries_contract_version() {
        let value: serde_json::Value =
            serde_json::from_str(&android_backend_snapshot_response(None)).unwrap();
        assert_eq!(
            value["contractVersion"],
            openless_core::BACKEND_CONTRACT_VERSION
        );
        assert_eq!(value["ok"], false);
        assert!(value["payload"].is_null());
        assert_eq!(value["error"], "backend unavailable");
    }

    #[tokio::test]
    async fn android_dictation_bridge_uses_core_and_preserves_stop_time_translation() {
        let data_dir = std::env::temp_dir().join(format!(
            "openless-android-core-bridge-{}",
            uuid::Uuid::new_v4().simple()
        ));
        let engine = FixtureDictationEngine::successful("raw", "translated");
        let backend = OpenLessBackend::new(
            BackendConfig {
                data_dir: data_dir.clone(),
                ..BackendConfig::default()
            },
            BackendDependencies {
                host_actions: Arc::new(RecordingHostActions::default()),
                text_inserter: Arc::new(FixtureTextInserter::with_outcome(InsertOutcome::Inserted)),
                dictation_engine: Arc::new(engine.clone()),
                task_spawner: Arc::new(TokioTaskSpawner),
                credential_store: Arc::new(InMemoryCredentialStore::default()),
                services: BackendServices::unsupported(),
                local_asr_runtime: None,
                voice_activation_runtime: None,
                selection_runtime: None,
                selection_polisher: None,
                qa_runtime: None,
                marketplace_config: None,
            },
        )
        .unwrap();
        let not_ready: serde_json::Value =
            serde_json::from_str(&android_backend_snapshot_response(Some(&backend))).unwrap();
        assert_eq!(not_ready["ok"], false);
        assert_eq!(not_ready["error"], "backend is not running");
        let mut preferences = backend.get_preferences();
        preferences.translation_target_language = "English".to_string();
        preferences.working_languages = vec!["简体中文".to_string()];
        crate::set_backend_preferences_for_test(&backend, preferences);

        start_core_dictation(&backend, false).await.unwrap();
        let ready: serde_json::Value =
            serde_json::from_str(&android_backend_snapshot_response(Some(&backend))).unwrap();
        assert_eq!(ready["ok"], true);
        let translated_session = backend.snapshot().dictation.session_id.unwrap();
        stop_core_dictation(&backend, Some(true), None)
            .await
            .unwrap();
        start_core_dictation(&backend, true).await.unwrap();
        let cancelled_session = backend.snapshot().dictation.session_id.unwrap();
        cancel_core_dictation(&backend).await.unwrap();

        assert_eq!(backend.snapshot().dictation.phase, DictationPhase::Idle);
        assert_eq!(
            engine.actions(),
            vec![
                FixtureEngineAction::Start(translated_session),
                FixtureEngineAction::UpdateContext(translated_session),
                FixtureEngineAction::Finish(translated_session),
                FixtureEngineAction::Start(cancelled_session),
                FixtureEngineAction::Cancel(cancelled_session),
            ]
        );
        let contexts = engine.contexts();
        assert!(!contexts[0].polish.translation_active);
        assert!(contexts[1].polish.translation_active);
        assert!(contexts[2].polish.translation_active);

        backend.shutdown().await.unwrap();
        let _ = std::fs::remove_dir_all(data_dir);
    }
}
