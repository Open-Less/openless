use super::*;

#[derive(Debug, Clone, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct NetworkCheckResult {
    pub online: bool,
    pub latency_ms: Option<u64>,
}

#[tauri::command]
pub async fn check_network() -> NetworkCheckResult {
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

/// Returns whether the splash animation should play once for the current major version.
#[tauri::command]
pub fn take_splash_playback(core: CoreState<'_>) -> bool {
    let major = env!("CARGO_PKG_VERSION")
        .split('.')
        .next()
        .unwrap_or("0")
        .to_string();
    core.take_splash_playback(&major)
}

#[tauri::command]
pub fn get_desktop_onboarding_state() -> Result<crate::persistence::DesktopOnboardingState, String> {
    crate::persistence::desktop_onboarding_state().map_err(|error| error.to_string())
}

#[tauri::command]
pub fn set_desktop_onboarding_finished(finished: bool) -> Result<(), String> {
    crate::persistence::set_desktop_onboarding_finished(finished)
        .map_err(|error| error.to_string())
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
    crate::persistence::mark_tutorial_seen(
        id,
        crate::persistence::TutorialRecord {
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
            adapter: crate::types::HotkeyAdapterKind::Unavailable,
            state: crate::types::HotkeyStatusState::Failed,
            message: Some(error.message.clone()),
            last_error: Some(crate::types::HotkeyInstallError {
                code: format!("{:?}", error.code).to_ascii_lowercase(),
                message: error.message,
            }),
        }))
}

#[tauri::command]
pub fn get_hotkey_capability(coord: CoordinatorState<'_>) -> HotkeyCapability {
    {
        let _ = coord;
        return HotkeyCapability::for_profile(&crate::build_identity::platform_profile());
    }
}

#[tauri::command]
pub fn set_shortcut_recording_active(coord: CoordinatorState<'_>, active: bool) {
    {
        let _ = (coord, active);
        return;
    }
}

#[tauri::command]
pub async fn list_microphone_devices(
    core: CoreState<'_>,
) -> Result<Vec<crate::recorder::MicrophoneDevice>, String> {
    core.services()
        .platform
        .microphone_devices()
        .await
        .map(|devices| {
            devices
                .into_iter()
                .map(|device| crate::recorder::MicrophoneDevice {
                    name: device.name,
                    is_default: device.is_default,
                })
                .collect()
        })
        .map_err(|error| error.message)
}

#[tauri::command]
pub async fn start_microphone_level_monitor(
    _app: AppHandle,
    _device_name: String,
) -> Result<(), String> {
    Ok(())
}

#[tauri::command]
pub async fn stop_microphone_level_monitor(app: AppHandle) {
    {
        let _ = app;
        return;
    }
}

/// Copies `openless.log` to `target_path` (via `ContentResolver` on Android `content://` URIs).
#[tauri::command]
pub fn export_error_log(target_path: String) -> Result<(), String> {
    let src = resolve_openless_log_path()?;

    {
        if target_path.starts_with("content://") {
            let bytes = std::fs::read(&src).map_err(|e| format!("读取日志失败：{e}"))?;
            return crate::android::jni::android::write_content_uri(&target_path, &bytes)
                .map_err(|e| format!("复制日志失败：{e}"));
        }
        let path = target_path
            .strip_prefix("file://")
            .unwrap_or(target_path.as_str());
        return std::fs::copy(&src, std::path::Path::new(path))
            .map(|_| ())
            .map_err(|e| format!("复制日志失败：{e}"));
    }

}

#[tauri::command]
pub fn export_error_log_to_downloads(file_name: String) -> Result<String, String> {
    let src = resolve_openless_log_path()?;
    let bytes = std::fs::read(&src).map_err(|e| format!("读取日志失败：{e}"))?;
    crate::android::jni::android::write_public_download(&file_name, &bytes)
        .map_err(|e| format!("导出日志失败：{e}"))
}

fn resolve_openless_log_path() -> Result<std::path::PathBuf, String> {
    let mut candidates = Vec::new();
    {
        candidates.extend(crate::persistence::android_openless_log_candidates());
    }
    candidates.push(crate::log_dir_path().join("openless.log"));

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

/// Probe "the body text around the host app's cursor" once and hand the result to the caller.
///
/// **Debug only, wired into no product path** (milestone 1 delivered "module works but nobody
/// calls it"). It exists so that, after install, one can click through real apps one by one and
/// visually confirm: the content reads correctly, terminals and password fields are blocked, and
/// a hung app does not freeze the UI.
///
/// `delayMs` is what makes this command usable: when invoked from devtools the foreground app is
/// OpenLess itself, so it would always read our own window. Pass 3000 and there are three seconds
/// to switch to Notes / VS Code / WeChat and click into an input field before the probe actually
/// reads.
///
/// ```js
/// await window.__TAURI_INTERNALS__.invoke('debug_read_cursor_context', { delayMs: 3000 })
/// ```
#[tauri::command]
pub async fn debug_read_cursor_context(
    budget_chars: Option<usize>,
    delay_ms: Option<u64>,
) -> crate::host_document::HostDocumentReadResult {
    if let Some(delay) = delay_ms.filter(|ms| *ms > 0) {
        tokio::time::sleep(std::time::Duration::from_millis(delay.min(30_000))).await;
    }
    let budget = budget_chars
        .filter(|chars| *chars > 0)
        .unwrap_or(crate::host_document::DEFAULT_BUDGET_CHARS)
        .min(crate::host_document::MAX_BUDGET_CHARS);

    let result = crate::host_document::probe_around_cursor(budget).await;
    log::info!(
        "[cursor-context] status={:?} reason={:?} chars={} elapsed={}ms",
        result.status,
        result.reason,
        result
            .window
            .as_ref()
            .map(|w| w.text.chars().count())
            .unwrap_or(0),
        result.elapsed_ms,
    );
    result
}

#[tauri::command]
pub fn debug_asr_hotwords(
    window: Window,
    action: String,
    capture_id: String,
) -> Result<Option<Vec<openless_core::asr::hotword_trace::Request>>, String> {
    ensure_main_window(&window)?;
    openless_core::asr::hotword_trace::control(&action, &capture_id)
}
