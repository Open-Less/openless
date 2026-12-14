use super::*;

#[derive(Debug, Clone, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct NetworkCheckResult {
    pub online: bool,
    pub latency_ms: Option<u64>,
}

#[tauri::command]
pub async fn check_network() -> NetworkCheckResult {
    // Probe a real endpoint. The old logic probed `/health` — it actually returns 404, so the
    // status stayed "offline" even with a working link; it also used HEAD while the backend only
    // mounts GET. Now GET `/packs` with any HTTP response counts as online.
    //
    // Single shot, no send_with_retry: this status probe runs every 30s and needs to be fast. Ten
    // backoff retries would stretch the probe to nearly a minute on filtered / black-holed
    // networks, making the status light look stuck. Occasional transient misjudgments are
    // corrected automatically on the next 30s cycle. Still uses net::http()'s shared pool.
    let url = format!("{}/packs?limit=1", openless_core::MARKETPLACE_BASE_URL);
    let start = std::time::Instant::now();
    match net::http()
        .get(&url)
        .timeout(std::time::Duration::from_secs(8))
        .send()
        .await
    {
        Ok(_) => NetworkCheckResult {
            online: true,
            latency_ms: Some(start.elapsed().as_millis() as u64),
        },
        Err(_) => NetworkCheckResult {
            online: false,
            latency_ms: None,
        },
    }
}

/// Splash-video first-launch decision: read the `splashSeenVersion` marker in preferences.json
/// and compare it with the current app major version (first segment of `CARGO_PKG_VERSION`,
/// 2.0.0-Beta.1 → "2"). On mismatch (including never written) core writes the marker back and
/// returns true, so the frontend plays the bundled splash animation once; afterwards it always
/// returns false within the same generation.
#[tauri::command]
pub fn take_splash_playback(core: CoreState<'_>) -> bool {
    let major = crate::hooks::hooks().app_version()
        .split('.')
        .next()
        .unwrap_or("0")
        .to_string();
    core.take_splash_playback(&major)
}

#[tauri::command]
pub fn get_desktop_onboarding_state() -> Result<openless_tauri_shared::persistence::DesktopOnboardingState, String>
{
    openless_tauri_shared::persistence::desktop_onboarding_state().map_err(|error| error.to_string())
}

#[tauri::command]
pub fn set_desktop_onboarding_finished(finished: bool) -> Result<(), String> {
    openless_tauri_shared::persistence::set_desktop_onboarding_finished(finished).map_err(|error| error.to_string())
}

#[tauri::command]
pub fn mark_tutorial_seen(
    id: String,
    revision: u32,
    app_version: String,
    skipped: bool,
    completed_at: String,
) -> Result<(), String> {
    if id.is_empty() || id.len() > 64 {
        return Err("invalid tutorial id".into());
    }
    openless_tauri_shared::persistence::mark_tutorial_seen(
        id,
        openless_tauri_shared::persistence::TutorialRecord {
            revision,
            completed_at,
            app_version,
            skipped,
        },
    )
    .map_err(|error| error.to_string())
}

#[tauri::command]
pub async fn get_hotkey_status(core: CoreState<'_>) -> Result<HotkeyStatus, String> {
    Ok(core
        .services()
        .platform
        .hotkey_status()
        .await
        .unwrap_or_else(|error| HotkeyStatus {
            adapter: openless_core::shared_types::HotkeyAdapterKind::Unavailable,
            state: openless_core::shared_types::HotkeyStatusState::Failed,
            message: Some(error.message.clone()),
            last_error: Some(openless_core::shared_types::HotkeyInstallError {
                code: format!("{:?}", error.code).to_ascii_lowercase(),
                message: error.message,
            }),
        }))
}

#[tauri::command]
pub fn get_hotkey_capability(coord: CoordinatorOpsState<'_>) -> HotkeyCapability {
    coord.hotkey_capability()
}

#[tauri::command]
pub fn set_shortcut_recording_active(coord: CoordinatorOpsState<'_>, active: bool) {
    coord.set_shortcut_recording_active(active);
}

#[tauri::command]
pub fn get_windows_ime_status() -> WindowsImeStatus {
    crate::hooks::hooks().windows_ime_status()
}

#[tauri::command]
pub async fn list_microphone_devices(
    core: CoreState<'_>,
) -> Result<Vec<openless_tauri_shared::recorder::MicrophoneDevice>, String> {
    core.services()
        .platform
        .microphone_devices()
        .await
        .map(|devices| {
            devices
                .into_iter()
                .map(|device| openless_tauri_shared::recorder::MicrophoneDevice {
                    name: device.name,
                    is_default: device.is_default,
                })
                .collect()
        })
        .map_err(|error| error.message)
}

#[tauri::command]

pub async fn start_microphone_level_monitor(
    app: AppHandle,
    device_name: String,
) -> Result<(), String> {
    let warm_hub = openless_tauri_shared::recorder::warm_capture_hub();
    if !warm_hub.begin_preview() {
        return Err("dictation is using the microphone".into());
    }
    if let Some(backend) = app.try_state::<Arc<openless_core::OpenLessBackend>>() {
        if let Err(error) = backend
            .stop_voice_activation(openless_core::VoiceActivationStopReason::Disabled)
            .await
        {
            warm_hub.end_preview();
            return Err(error.to_string());
        }
    }
    let warm_hub_for_error = Arc::clone(&warm_hub);
    let app_for_error = app.clone();
    let backend_for_resume = app
        .try_state::<Arc<openless_core::OpenLessBackend>>()
        .map(|state| Arc::clone(&*state));
    let result = match tauri::async_runtime::spawn_blocking(move || {
        let state = app.state::<MicrophoneMonitorState>();
        let _operation = state.operation.lock();
        if let Some(existing) = state.recorder.lock().take() {
            existing.stop();
        }

        let selected = device_name.trim().to_string();
        let microphone_device_name = if selected.is_empty() {
            None
        } else {
            Some(selected)
        };
        let consumer: Arc<dyn AudioConsumer> = Arc::new(LevelProbeConsumer);
        let level_app = app.clone();
        let level_handler: Arc<dyn Fn(f32) + Send + Sync> = Arc::new(move |level| {
            let _ = level_app.emit("microphone:level", serde_json::json!({ "level": level }));
        });
        let (recorder, _runtime_errors, _archive_active) =
            match Recorder::start(microphone_device_name, consumer, level_handler, None) {
                Ok(started) => started,
                Err(error) => {
                    warm_hub.end_preview();
                    return Err(error.to_string());
                }
            };
        *state.recorder.lock() = Some(recorder);
        Ok(())
    })
    .await
    {
        Ok(result) => result,
        Err(error) => {
            let state = app_for_error.state::<MicrophoneMonitorState>();
            let _operation = state.operation.lock();
            if state.recorder.lock().is_none() {
                warm_hub_for_error.end_preview();
            }
            Err(format!("start microphone monitor task failed: {error}"))
        }
    };
    if result.is_err() {
        if let Some(backend) = backend_for_resume {
            let _ = backend.configure_voice_activation().await;
        }
    }
    result
}

#[tauri::command]
pub async fn stop_microphone_level_monitor(app: AppHandle) {
    let warm_hub = openless_tauri_shared::recorder::warm_capture_hub();

    let warm_hub_for_error = Arc::clone(&warm_hub);

    let app_for_error = app.clone();

    let backend_for_resume = app
        .try_state::<Arc<openless_core::OpenLessBackend>>()
        .map(|state| Arc::clone(&*state));

    let result = tauri::async_runtime::spawn_blocking(move || {
        let state = app.state::<MicrophoneMonitorState>();
        let _operation = state.operation.lock();
        let recorder = state.recorder.lock().take();
        if let Some(recorder) = recorder {
            recorder.stop();
        }
        warm_hub.end_preview();
    })
    .await;

    if result.is_err() {
        let state = app_for_error.state::<MicrophoneMonitorState>();
        let _operation = state.operation.lock();
        if state.recorder.lock().is_none() {
            warm_hub_for_error.end_preview();
        }
    }

    let _ = result;

    if let Some(backend) = backend_for_resume {
        let _ = backend.configure_voice_activation().await;
    }
}

/// Copy the current session's openless.log to a user-chosen location (the frontend obtains
/// target_path via plugin-dialog). The path comes from lib::log_dir_path() —
/// mac: ~/Library/Logs/OpenLess/openless.log,
/// windows: %LOCALAPPDATA%\OpenLess\Logs\openless.log.
///
/// On Android the dialog returns a `content://` URI which `std::fs::copy` cannot handle; write
/// through the JNI ContentResolver instead, avoiding the 0-byte files caused by
/// tauri-plugin-fs's detachFd.
#[tauri::command]
pub fn export_error_log(target_path: String) -> Result<(), String> {
    let src = resolve_openless_log_path()?;

    {
        std::fs::copy(&src, std::path::Path::new(&target_path))
            .map(|_| ())
            .map_err(|e| format!("复制日志失败：{e}"))
    }
}

fn resolve_openless_log_path() -> Result<std::path::PathBuf, String> {
    let mut candidates = Vec::new();

    candidates.push(crate::hooks::hooks().log_dir_path().join("openless.log"));

    if let Some(src) = candidates.iter().find(|path| path.exists()) {
        return Ok(src.clone());
    }
    let tried = candidates
        .iter()
        .map(|p| p.display().to_string())
        .collect::<Vec<_>>()
        .join(", ");
    Err(format!("日志文件不存在（已尝试：{tried}）"))
}

#[tauri::command]
pub fn debug_asr_hotwords(
    window: tauri::Window,
    action: String,
    capture_id: String,
) -> Result<Option<Vec<openless_core::asr::hotword_trace::Request>>, String> {
    crate::commands::ensure_main_window(&window)?;
    openless_core::asr::hotword_trace::control(&action, &capture_id)
}
