use anyhow::{Context, Result};
use openless_core::desktop_paths::DesktopPaths;
use std::path::PathBuf;

#[cfg(test)]
pub(crate) fn directories() -> Result<DesktopPaths> {
    use std::sync::LazyLock;
    static ROOT: LazyLock<tempfile::TempDir> =
        LazyLock::new(|| tempfile::tempdir().expect("private test home"));
    DesktopPaths::isolated(ROOT.path().join(crate::build_identity::DIRECTORY))
        .context("Invalid test home")
}

#[cfg(all(target_os = "macos", not(test)))]
pub(crate) fn directories() -> Result<DesktopPaths> {
    use objc2_foundation::{
        NSFileManager, NSSearchPathDirectory as Directory, NSSearchPathDomainMask,
    };
    objc2::rc::autoreleasepool(|_| {
        let manager = unsafe { NSFileManager::defaultManager() };
        let user_dir = |kind| -> Result<PathBuf> {
            let path = unsafe {
                manager
                    .URLsForDirectory_inDomains(kind, NSSearchPathDomainMask::NSUserDomainMask)
                    .firstObject()
                    .and_then(|url| url.path())
            }
            .context("FileManager could not resolve user storage")?;
            Ok(PathBuf::from(path.to_string()))
        };
        DesktopPaths::macos(
            &user_dir(Directory::NSApplicationSupportDirectory)?,
            &user_dir(Directory::NSCachesDirectory)?,
            crate::build_identity::DIRECTORY,
        )
        .context("Invalid user storage directories")
    })
}

#[cfg(all(windows, not(test)))]
pub(super) fn known_folder(id: &windows::core::GUID) -> Result<PathBuf> {
    use std::{ffi::OsString, os::windows::ffi::OsStringExt};
    use windows::Win32::{
        System::Com::CoTaskMemFree,
        UI::Shell::{SHGetKnownFolderPath, KF_FLAG_DEFAULT},
    };
    let path = unsafe { SHGetKnownFolderPath(id, KF_FLAG_DEFAULT, None)? };
    let value = unsafe { OsString::from_wide(path.as_wide()) };
    unsafe { CoTaskMemFree(Some(path.0.cast())) };
    Ok(value.into())
}

#[cfg(all(windows, not(test)))]
pub(crate) fn directories() -> Result<DesktopPaths> {
    use windows::Win32::UI::Shell::FOLDERID_LocalAppData;
    let local = if crate::build_identity::is_verification() {
        PathBuf::from(std::env::var_os("LOCALAPPDATA").context("Missing isolated LocalAppData")?)
    } else {
        known_folder(&FOLDERID_LocalAppData)?
    };
    DesktopPaths::windows(&local, crate::build_identity::DIRECTORY).context("Invalid LocalAppData")
}

pub(crate) fn data_dir() -> Result<PathBuf> {
    Ok(directories()?.data)
}

pub(crate) fn config_dir() -> Result<PathBuf> {
    let dirs = directories()?;
    let root = dirs
        .data
        .parent()
        .context("Missing installation directory")?;
    Ok(root.join(crate::build_identity::BUNDLE_ID))
}
