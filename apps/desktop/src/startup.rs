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
    let result = openless_core::onboarding::initialize_autostart(root, || {
        if launch_at_login && !enabled()? {
            set_enabled(true)?;
        }
        Ok(())
    });
    if let Err(error) = result {
        log::warn!("[autostart] initialization failed: {error}");
    }
}
