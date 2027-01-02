pub use super::portable::*;
use super::*;
pub use openless_os_linux::{Directories, Fcitx as Editor, open_url, reveal};
pub const PLATFORM: openless_domain_lifecycle::Platform =
    openless_domain_lifecycle::Platform::Linux;
pub const VIEW_PLATFORM: openless_desktop_views::Platform = openless_desktop_views::Platform::Linux;
pub const UPDATE_TARGET: (&str, &str) = ("linux", ".AppImage");
pub fn shell() -> Result<Arc<Shell>> {
    Ok(openless_os_linux::shell().clone())
}
pub fn startup(_: &Profile) -> Result<Arc<dyn StartupRegistration>> {
    let dirs = match std::env::var_os("OPENLESS_PROFILE") {
        Some(home) => directories(Path::new(&home)),
        None => Directories::current().map_err(|_| "home directory")?,
    };
    let exe = std::env::current_exe().map_err(|_| "application path")?;
    Ok(Arc::new(
        openless_os_linux::Autostart::new(&dirs, &exe).map_err(|_| "autostart")?,
    ))
}
pub fn directories(home: &Path) -> Directories {
    Directories::under(home, |_| None)
}
pub fn legacy(_: &Directories, data: &Path) -> Result<PathBuf> {
    Ok(data.with_file_name("OpenLess"))
}
pub fn handle(request: UiRequest) {
    openless_os_linux::handle(request, |_, _| Err(PlatformError::Unsupported))
}
