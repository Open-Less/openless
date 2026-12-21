use anyhow::Result;
use std::path::Path;

fn entry() -> Result<auto_launch::AutoLaunch> {
    let path = std::env::current_exe()?.canonicalize()?;
    let mut builder = auto_launch::AutoLaunchBuilder::new();
    builder
        .set_app_name(crate::build_identity::DIRECTORY)
        .set_app_path(&path.to_string_lossy());
    #[cfg(target_os = "macos")]
    builder.set_macos_launch_mode(auto_launch::MacOSLaunchMode::LaunchAgent);
    #[cfg(windows)]
    builder.set_windows_enable_mode(auto_launch::WindowsEnableMode::CurrentUser);
    Ok(builder.build()?)
}

pub fn set_enabled(enabled: bool) -> Result<()> {
    let task = entry()?;
    if enabled {
        task.enable()?;
    } else if task.is_enabled()? {
        task.disable()?;
    }
    Ok(())
}

pub fn enabled() -> Result<bool> {
    Ok(entry()?.is_enabled()?)
}

pub fn init_if_needed(root: &Path, launch_at_login: bool) {
    if crate::build_identity::BUNDLE_ID != "com.openless.app" {
        return;
    }
    let path = root.join("desktop-onboarding.json");
    let mut state: serde_json::Value = std::fs::read(&path)
        .ok()
        .and_then(|bytes| serde_json::from_slice(&bytes).ok())
        .filter(|v: &serde_json::Value| v.is_object())
        .unwrap_or_else(|| serde_json::json!({}));
    if state.get("autostartInitialized").and_then(|v| v.as_bool()) == Some(true) {
        return;
    }
    if launch_at_login && !enabled().unwrap_or(false) {
        if let Err(err) = set_enabled(true) {
            log::warn!("[autostart] default enable failed: {err}");
        }
    }
    if let Some(obj) = state.as_object_mut() {
        obj.insert("autostartInitialized".into(), serde_json::Value::Bool(true));
    }
    if let Ok(bytes) = serde_json::to_vec_pretty(&state) {
        let tmp = root.join(format!(".onboarding-{}.tmp", uuid::Uuid::new_v4()));
        let _ = openless_core::fs_ops::atomic_write(&tmp, &path, &bytes);
    }
}
