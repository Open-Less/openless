use super::*;
use crate::types::android_types::{
    AndroidAccessibilityDiagnosis, AndroidAccessibilityState, AndroidShizukuState,
};

#[tauri::command]
pub async fn get_platform_capabilities(
    core: CoreState<'_>,
) -> Result<crate::types::PlatformCapabilities, String> {
    Ok(core
        .services()
        .platform
        .capabilities()
        .await
        .unwrap_or_default())
}

#[derive(Debug, Clone, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct AndroidOverlayPermissionResult {
    pub launched: bool,
    pub message: String,
}

#[tauri::command]
pub fn get_android_overlay_status() -> AndroidOverlayStatus {
    use crate::types::android_types::AndroidOverlayPermissionState;

    AndroidOverlayStatus {
        permission: AndroidOverlayPermissionState::NotAndroid,
        overlay_visible: false,
        message: "Android overlay is only available on Android".to_string(),
    }
}

#[tauri::command]
pub fn request_android_overlay_permission() -> AndroidOverlayPermissionResult {
    AndroidOverlayPermissionResult {
        launched: false,
        message: "Android overlay permission is only available on Android".to_string(),
    }
}

#[tauri::command]
pub fn show_android_overlay() -> Result<(), String> {
    Err("Android overlay is only available on Android".to_string())
}

#[tauri::command]
pub fn hide_android_overlay() -> Result<(), String> {
    Err("Android overlay is only available on Android".to_string())
}

#[derive(Debug, Clone, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct AndroidAccessibilityPermissionResult {
    pub launched: bool,
    pub message: String,
}

#[tauri::command]
pub fn get_android_accessibility_status() -> AndroidAccessibilityStatus {
    AndroidAccessibilityStatus {
        state: AndroidAccessibilityState::NotAndroid,
        enabled: false,
        operational: false,
        message: String::new(),
        message_key: "not_android".to_string(),
    }
}

#[tauri::command]
pub fn request_android_accessibility_permission() -> AndroidAccessibilityPermissionResult {
    AndroidAccessibilityPermissionResult {
        launched: false,
        message: "Android accessibility settings are only available on Android".to_string(),
    }
}

#[derive(Debug, Clone, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct AndroidShizukuPermissionResult {
    pub launched: bool,
    #[serde(default)]
    pub message: String,
    pub message_key: String,
}

#[derive(Debug, Clone, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct AndroidShizukuOpenResult {
    pub launched: bool,
    #[serde(default)]
    pub message: String,
    pub message_key: String,
}

#[tauri::command]
pub fn get_android_shizuku_status() -> AndroidShizukuStatus {
    AndroidShizukuStatus {
        state: AndroidShizukuState::NotAndroid,
        message: String::new(),
        message_key: "not_android".to_string(),
        accessibility: AndroidAccessibilityDiagnosis {
            registered: false,
            operational: false,
            message: String::new(),
            message_key: "not_android".to_string(),
        },
        last_permission_message_key: None,
    }
}

#[tauri::command]
pub fn request_android_shizuku_permission() -> AndroidShizukuPermissionResult {
    AndroidShizukuPermissionResult {
        launched: false,
        message: String::new(),
        message_key: "not_android".to_string(),
    }
}

#[tauri::command]
pub fn open_shizuku_app() -> AndroidShizukuOpenResult {
    AndroidShizukuOpenResult {
        launched: false,
        message: String::new(),
        message_key: "not_android".to_string(),
    }
}

#[tauri::command]
pub async fn recover_android_accessibility(confirmed: bool) -> AndroidAccessibilityRecoveryResult {
    let _ = confirmed;
    AndroidAccessibilityRecoveryResult {
        outcome: AndroidAccessibilityRecoveryOutcome::ShizukuUnavailable,
        message: String::new(),
        message_key: "not_android".to_string(),
    }
}

#[tauri::command]
pub fn open_external_url(url: String) -> Result<(), String> {
    crate::external_url::open_external_url(&url, |url| {
        let status = std::process::Command::new("/usr/bin/open")
            .arg(url)
            .status()
            .map_err(|err| err.to_string())?;
        if status.success() {
            Ok(())
        } else {
            Err(format!("open returned {status}"))
        }
    })
}

#[tauri::command]
pub async fn check_accessibility_permission(
    core: CoreState<'_>,
) -> Result<PermissionStatus, String> {
    Ok(core
        .services()
        .platform
        .accessibility_permission()
        .await
        .map(|snapshot| map_core_permission(snapshot.accessibility))
        .unwrap_or(PermissionStatus::NotApplicable))
}

#[tauri::command]
pub async fn request_accessibility_permission(
    core: CoreState<'_>,
) -> Result<PermissionStatus, String> {
    // Ad-hoc beta updates can leave an old code-signing identity checked in
    // System Settings while AXIsProcessTrusted still returns false. Reset only
    // when the user explicitly retries this authorization step, then issue the
    // normal system request against the current app identity.

    crate::reset_tcc_service_for_restart("Accessibility", "guided authorization retry");
    if let Err(error) = core
        .services()
        .platform
        .request_accessibility_permission()
        .await
    {
        log::warn!("request accessibility permission through core failed: {error}");
        return Ok(PermissionStatus::NotApplicable);
    }
    check_accessibility_permission(core).await
}

#[tauri::command]
pub async fn check_microphone_permission(core: CoreState<'_>) -> Result<PermissionStatus, String> {
    Ok(core
        .services()
        .platform
        .microphone_permission()
        .await
        .map(|snapshot| map_core_permission(snapshot.microphone))
        .unwrap_or(PermissionStatus::NotApplicable))
}

#[tauri::command]
pub async fn request_microphone_permission(
    core: CoreState<'_>,
) -> Result<PermissionStatus, String> {
    if let Err(error) = core
        .services()
        .platform
        .request_microphone_permission()
        .await
    {
        log::warn!("request microphone permission through core failed: {error}");
        return Ok(PermissionStatus::NotApplicable);
    }
    check_microphone_permission(core).await
}

fn map_core_permission(state: openless_core::PermissionState) -> PermissionStatus {
    match state {
        openless_core::PermissionState::Unknown => PermissionStatus::NotDetermined,
        openless_core::PermissionState::Granted => PermissionStatus::Granted,
        openless_core::PermissionState::Denied => PermissionStatus::Denied,
        openless_core::PermissionState::Restricted => PermissionStatus::Restricted,
        openless_core::PermissionState::NoDevice => PermissionStatus::NoDevice,
        openless_core::PermissionState::Unsupported => PermissionStatus::NotApplicable,
    }
}

/// Jumps to the given privacy pane in macOS System Settings. pane: "accessibility" | "microphone".
#[tauri::command]
pub fn open_system_settings(pane: String) -> Result<(), String> {
    {
        let url = match pane.as_str() {
            "accessibility" => {
                "x-apple.systempreferences:com.apple.preference.security?Privacy_Accessibility"
            }
            "microphone" => {
                "x-apple.systempreferences:com.apple.preference.security?Privacy_Microphone"
            }
            _ => "x-apple.systempreferences:com.apple.preference.security?Privacy",
        };
        std::process::Command::new("open")
            .arg(url)
            .spawn()
            .map_err(|e| e.to_string())?;
        if pane == "accessibility" {
            extern "C" {
                fn openless_show_accessibility_guide();
            }
            // The AppKit helper schedules its work on the main thread.
            unsafe { openless_show_accessibility_guide() };
        }
        Ok(())
    }
}

/// Triggers macOS's "allow OpenLess to access the microphone" system dialog.
/// Same semantics as Swift `MicrophonePermission.request()`: trust only the system
/// permission callback, never fake the grant state from cpal stream success.
#[tauri::command]
pub async fn trigger_microphone_prompt(core: CoreState<'_>) -> Result<(), String> {
    let status = request_microphone_permission(core).await?;
    if matches!(
        status,
        PermissionStatus::Granted | PermissionStatus::NotApplicable
    ) {
        Ok(())
    } else {
        Err(format!("microphone permission is {status:?}"))
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn core_permission_states_preserve_the_legacy_ipc_contract() {
        let cases = [
            (
                openless_core::PermissionState::Unknown,
                PermissionStatus::NotDetermined,
            ),
            (
                openless_core::PermissionState::Granted,
                PermissionStatus::Granted,
            ),
            (
                openless_core::PermissionState::Denied,
                PermissionStatus::Denied,
            ),
            (
                openless_core::PermissionState::Restricted,
                PermissionStatus::Restricted,
            ),
            (
                openless_core::PermissionState::NoDevice,
                PermissionStatus::NoDevice,
            ),
            (
                openless_core::PermissionState::Unsupported,
                PermissionStatus::NotApplicable,
            ),
        ];

        for (core, legacy) in cases {
            assert_eq!(map_core_permission(core), legacy);
        }
    }
}
