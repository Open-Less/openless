pub use super::portable::*;
use super::*;
pub use openless_os_windows::{Directories, Win32 as Editor, open_url, reveal};
pub const PLATFORM: openless_domain_lifecycle::Platform =
    openless_domain_lifecycle::Platform::Windows;
pub const VIEW_PLATFORM: openless_desktop_views::Platform =
    openless_desktop_views::Platform::Windows;
pub const UPDATE_TARGET: (&str, &str) = ("windows", ".exe");
pub fn shell() -> Result<Arc<Shell>> {
    openless_os_windows::enable_per_monitor_dpi().map_err(|_| "per-monitor DPI")?;
    Ok(openless_os_windows::shell().clone())
}
pub fn startup(_: &Profile) -> Result<Arc<dyn StartupRegistration>> {
    Ok(Arc::new(openless_os_windows::Installation))
}
pub fn directories(home: &Path) -> Directories {
    Directories::under(&home.join("Local"), &home.join("Roaming"))
}
pub fn legacy(dirs: &Directories, data: &Path) -> Result<PathBuf> {
    if data.join("openless.sqlite3").exists() {
        return Ok(data.to_owned());
    }
    Ok(dirs.legacy().to_owned())
}
pub fn handle(request: UiRequest) {
    openless_os_windows::handle(request, |_| None)
}
