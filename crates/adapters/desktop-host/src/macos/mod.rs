use super::*;
pub use openless_os_macos::*;
pub fn pick(folder: bool) -> Result<Option<PathBuf>> {
    Ok(openless_os_macos::pick(folder))
}
pub fn save_as(name: &str) -> Result<Option<PathBuf>> {
    Ok(openless_os_macos::save_as(name))
}

pub use openless_os_macos::Accessibility as Editor;
pub const PLATFORM: openless_domain_lifecycle::Platform =
    openless_domain_lifecycle::Platform::MacOs;
pub const VIEW_PLATFORM: openless_desktop_views::Platform = openless_desktop_views::Platform::MacOS;
pub fn shell() -> Result<Arc<Shell>> {
    Ok(Arc::new(Shell::new()))
}
pub fn startup(_: &Profile) -> Result<Arc<dyn StartupRegistration>> {
    Ok(Arc::new(Installation))
}
pub fn directories(home: &Path) -> Directories {
    Directories::under(home)
}
pub fn legacy(_: &Directories, data: &Path) -> Result<PathBuf> {
    Ok(data.with_file_name("OpenLess"))
}
pub fn preferences(
    identity: &str,
    key: &str,
) -> std::result::Result<Option<Vec<u8>>, PlatformError> {
    Defaults::suite(identity)?.read(key)
}
pub fn handle(request: UiRequest) {
    let accepted = match request.effect {
        UiEffect::Tray(state) => tray(tray_status(state)),
        UiEffect::Notify(note) => !isolated() && notify("OpenLess", notification_text(note)),
        UiEffect::Window(..) => unreachable!("windows are owned by the shared renderer"),
    };
    request.finish(accepted.then_some(()).ok_or(PlatformError::Unavailable))
}
