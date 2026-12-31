//! OS-standard application directory layout (Part 2 worker 2A implements resolution).
use std::path::{Path, PathBuf};
use std::sync::OnceLock;

/// Which platform rule set composes the storage layout.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) enum PathPlatform {
    // Each native platform() constructs only its own variant; both variants are
    // constructed by cross-platform composition tests.
    #[cfg_attr(windows, allow(dead_code))]
    Mac,
    #[cfg_attr(not(windows), allow(dead_code))]
    Windows,
}

/// `NSSearchPathDirectory` values from Foundation's `NSPathUtilities.h`
/// (SDK header check: `NSCachesDirectory = 13`, `NSApplicationSupportDirectory
/// = 14`, `NSUserDomainMask = 1`).
#[cfg(target_os = "macos")]
mod macos_search_paths {
    pub(crate) const CACHES: usize = 13;
    pub(crate) const APPLICATION_SUPPORT: usize = 14;
    pub(crate) const USER_DOMAIN_MASK: usize = 1;
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub(crate) struct AppPaths {
    pub data_dir: PathBuf,
    pub cache_dir: PathBuf,
    pub references_dir: PathBuf,
    pub models_dir: PathBuf,
    pub remote_input_dir: PathBuf,
    pub home_dir: PathBuf,
}

impl AppPaths {
    #[cfg(test)]
    pub(crate) fn for_test(root: &Path) -> Self {
        let data = root.join("data");
        let cache = root.join("cache");
        Self {
            models_dir: data.join("models"),
            remote_input_dir: data.join("remote-input"),
            references_dir: cache.join("References"),
            data_dir: data,
            cache_dir: cache,
            home_dir: root.to_path_buf(),
        }
    }

    fn compose(home: &Path, data_dir: PathBuf, cache_dir: PathBuf) -> Self {
        Self {
            references_dir: cache_dir.join("References"),
            models_dir: data_dir.join("models"),
            remote_input_dir: data_dir.join("remote-input"),
            data_dir,
            cache_dir,
            home_dir: home.to_path_buf(),
        }
    }
}

/// Pure composition of the desktop storage layout from injected platform base
/// directories. This never touches the filesystem or the environment, so both
/// platform rule sets stay testable on any host.
///
/// Per platform only two base directories are read (`app_support`/`caches` on
/// macOS, `local_app_data`/`roaming_app_data` on Windows); callers pass `home`
/// as a placeholder for the unused arguments.
pub(crate) fn compose_paths(
    platform: PathPlatform,
    home: &Path,
    app_support: &Path,
    caches: &Path,
    local_app_data: &Path,
    _roaming_app_data: &Path,
) -> AppPaths {
    match platform {
        PathPlatform::Mac => AppPaths::compose(
            home,
            app_support.join(crate::build_identity::DIRECTORY),
            caches.join(crate::build_identity::DIRECTORY),
        ),
        PathPlatform::Windows => {
            let data_dir = local_app_data.join(crate::build_identity::DIRECTORY);
            AppPaths::compose(home, data_dir.clone(), data_dir.join("Cache"))
        }
    }
}

/// Legacy roots from earlier releases that migration and cleanup may need.
#[derive(Debug, Clone, PartialEq, Eq)]
pub(crate) struct LegacyRoots {
    /// Long-term data root of previous releases. macOS already used the same
    /// directory as the new `data_dir`; Windows previously lived in the
    /// roaming profile and moves to the local one.
    pub data_root: PathBuf,
    /// Previous `config_dir` root holding remote-input pairings and TLS files.
    pub config_root: PathBuf,
    /// Previous dictation-reference copy roots that are safe-clean candidates.
    pub reference_roots: Vec<PathBuf>,
    /// Rebuildable cache directories of previous releases (contents deleted,
    /// never copied).
    pub cache_dirs: Vec<PathBuf>,
}

/// Pure composition of the legacy root candidates from the same injected base
/// directories as [`compose_paths`] (`caches` is not needed here).
pub(crate) fn compose_legacy_roots(
    platform: PathPlatform,
    home: &Path,
    app_support: &Path,
    local_app_data: &Path,
    roaming_app_data: &Path,
) -> LegacyRoots {
    let directory = crate::build_identity::DIRECTORY;
    let (data_root, config_root) = match platform {
        PathPlatform::Mac => (
            app_support.join(directory),
            app_support.join(crate::build_identity::BUNDLE_ID),
        ),
        PathPlatform::Windows => (
            roaming_app_data.join(directory),
            roaming_app_data.join(crate::build_identity::BUNDLE_ID),
        ),
    };
    let reference_roots = match platform {
        // The desktop releases kept dictation references under `~/.openless/copy`.
        PathPlatform::Mac => vec![home.join(".openless").join("copy")],
        // Windows kept them inside the profile's local references tree; other
        // profiles (e.g. a production `OpenLess` tree) are never touched.
        PathPlatform::Windows => vec![
            local_app_data
                .join(directory)
                .join("References")
                .join("copy"),
        ],
    };
    let cache_dirs = vec![
        data_root.join("cache"),
        data_root.join("activity-app-icons"),
    ];
    LegacyRoots {
        data_root,
        config_root,
        reference_roots,
        cache_dirs,
    }
}

/// Legacy Windows Roaming `AppData` base directory. Compiles on all platforms
/// so cross-platform `legacy_roots` composition type-checks on macOS too.
pub(crate) fn roaming_app_data_base(home: &Path) -> PathBuf {
    #[cfg(windows)]
    {
        windows_known_folders(home).1
    }
    #[cfg(not(windows))]
    {
        home.join("AppData").join("Roaming")
    }
}

static PATHS: OnceLock<AppPaths> = OnceLock::new();

/// Process-wide resolved paths. Resolved once and never re-resolved, so a
/// later change to the process environment cannot move live storage.
pub(crate) fn app_paths() -> &'static AppPaths {
    PATHS.get_or_init(native_paths)
}

#[cfg(target_os = "macos")]
fn native_paths() -> AppPaths {
    let home = macos_home();
    let (app_support, caches) = macos_user_dirs(&home);
    compose_paths(
        PathPlatform::Mac,
        &home,
        &app_support,
        &caches,
        &home,
        &home,
    )
}

/// The process home directory: `HOME` first, then `NSHomeDirectory()`
/// (identical outside the sandbox).
#[cfg(target_os = "macos")]
fn macos_home() -> PathBuf {
    if let Some(home) = std::env::var_os("HOME") {
        return PathBuf::from(home);
    }
    unsafe extern "C" {
        fn NSHomeDirectory() -> *mut objc2::runtime::AnyObject;
    }
    let home = unsafe { NSHomeDirectory() };
    if home.is_null() {
        return PathBuf::new();
    }
    let utf8: *const std::os::raw::c_char = unsafe { objc2::msg_send![home, UTF8String] };
    if utf8.is_null() {
        return PathBuf::new();
    }
    PathBuf::from(
        unsafe { std::ffi::CStr::from_ptr(utf8) }
            .to_string_lossy()
            .into_owned(),
    )
}

/// The Application Support and Caches user directories from
/// `-[NSFileManager URLsForDirectory:inDomains:]` with `NSUserDomainMask`,
/// falling back to the conventional `~/Library` subpaths.
#[cfg(target_os = "macos")]
fn macos_user_dirs(home: &Path) -> (PathBuf, PathBuf) {
    use objc2::{
        msg_send,
        rc::autoreleasepool,
        runtime::{AnyClass, AnyObject},
    };
    let application_support_id = macos_search_paths::APPLICATION_SUPPORT;
    let caches_id = macos_search_paths::CACHES;
    let user_domain_mask = macos_search_paths::USER_DOMAIN_MASK;
    let fallback_app_support = home.join("Library/Application Support");
    let fallback_caches = home.join("Library/Caches");
    autoreleasepool(|_| unsafe {
        let manager: *mut AnyObject = match AnyClass::get("NSFileManager") {
            Some(class) => msg_send![class, defaultManager],
            None => std::ptr::null_mut(),
        };
        (
            first_directory_url(
                manager,
                application_support_id,
                user_domain_mask,
                fallback_app_support,
            ),
            first_directory_url(manager, caches_id, user_domain_mask, fallback_caches),
        )
    })
}

/// The first `NSUserDomainMask` result of
/// `-[NSFileManager URLsForDirectory:inDomains:]` as a `PathBuf`.
#[cfg(target_os = "macos")]
fn first_directory_url(
    manager: *mut objc2::runtime::AnyObject,
    directory: usize,
    domain_mask: usize,
    fallback: PathBuf,
) -> PathBuf {
    use objc2::msg_send;
    use objc2::runtime::AnyObject;
    use objc2_foundation::NSString;
    unsafe {
        if manager.is_null() {
            return fallback;
        }
        let urls: *mut AnyObject =
            msg_send![manager, URLsForDirectory: directory inDomains: domain_mask];
        if urls.is_null() {
            return fallback;
        }
        let count: usize = msg_send![urls, count];
        if count == 0 {
            return fallback;
        }
        let url: *mut AnyObject = msg_send![urls, objectAtIndex: 0usize];
        if url.is_null() {
            return fallback;
        }
        let path: *mut NSString = msg_send![url, path];
        if path.is_null() {
            return fallback;
        }
        PathBuf::from((&*path).to_string())
    }
}

#[cfg(windows)]
fn native_paths() -> AppPaths {
    let home = std::env::var_os("USERPROFILE")
        .map(PathBuf::from)
        .unwrap_or_default();
    let (local, roaming) = windows_known_folders(&home);
    compose_paths(PathPlatform::Windows, &home, &home, &home, &local, &roaming)
}

/// The local and roaming application-data folders via
/// `SHGetKnownFolderPath` (`FOLDERID_LocalAppData`, `FOLDERID_RoamingAppData`),
/// falling back to the conventional `%LOCALAPPDATA%` / `%APPDATA%` values.
#[cfg(windows)]
fn windows_known_folders(home: &Path) -> (PathBuf, PathBuf) {
    use windows::Win32::UI::Shell::{FOLDERID_LocalAppData, FOLDERID_RoamingAppData};
    let fallback_local = || {
        std::env::var_os("LOCALAPPDATA")
            .map(PathBuf::from)
            .unwrap_or_else(|| home.join("AppData").join("Local"))
    };
    let fallback_roaming = || {
        std::env::var_os("APPDATA")
            .map(PathBuf::from)
            .unwrap_or_else(|| home.join("AppData").join("Roaming"))
    };
    (
        known_folder(&FOLDERID_LocalAppData).unwrap_or_else(fallback_local),
        known_folder(&FOLDERID_RoamingAppData).unwrap_or_else(fallback_roaming),
    )
}

/// `SHGetKnownFolderPath` for one user folder. COM is initialized
/// apartment-threaded because the API requires an initialized apartment; an
/// apartment that is already initialized (either mode, `S_FALSE` or
/// `RPC_E_CHANGED_MODE`) is left untouched and only a successful
/// `CoInitializeEx` is balanced with `CoUninitialize`. The returned `PWSTR`
/// is always released with `CoTaskMemFree`.
#[cfg(windows)]
fn known_folder(id: &windows::core::GUID) -> Option<PathBuf> {
    use windows::Win32::Foundation::HANDLE;
    use windows::Win32::System::Com::{
        COINIT_APARTMENTTHREADED, CoInitializeEx, CoTaskMemFree, CoUninitialize,
    };
    use windows::Win32::UI::Shell::{KNOWN_FOLDER_FLAG, SHGetKnownFolderPath};
    unsafe {
        let initialized = CoInitializeEx(None, COINIT_APARTMENTTHREADED);
        // S_OK (0) means this call created the apartment on this thread.
        let owns_apartment = initialized == windows::core::HRESULT(0);
        let folder = SHGetKnownFolderPath(id, KNOWN_FOLDER_FLAG(0), HANDLE::default())
            .ok()
            .and_then(|path| {
                let parsed = path.to_string().ok().map(PathBuf::from);
                CoTaskMemFree(Some(path.as_ptr() as *const core::ffi::c_void));
                parsed
            });
        if owns_apartment {
            CoUninitialize();
        }
        folder
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    /// Absolute fake bases, never the real user home.
    struct Bases {
        home: PathBuf,
        app_support: PathBuf,
        caches: PathBuf,
        local_app_data: PathBuf,
        roaming_app_data: PathBuf,
    }

    fn fake_bases() -> Bases {
        let root = PathBuf::from("/fake/openless-paths");
        Bases {
            home: root.join("home"),
            app_support: root.join("app-support"),
            caches: root.join("caches"),
            local_app_data: root.join("local"),
            roaming_app_data: root.join("roaming"),
        }
    }

    #[test]
    fn mac_paths_live_in_application_support_and_caches() {
        let bases = fake_bases();
        let paths = compose_paths(
            PathPlatform::Mac,
            &bases.home,
            &bases.app_support,
            &bases.caches,
            &bases.local_app_data,
            &bases.roaming_app_data,
        );
        assert_eq!(
            paths.data_dir,
            bases.app_support.join(crate::build_identity::DIRECTORY)
        );
        assert_eq!(
            paths.cache_dir,
            bases.caches.join(crate::build_identity::DIRECTORY)
        );
        assert_eq!(paths.references_dir, paths.cache_dir.join("References"));
        assert_eq!(paths.models_dir, paths.data_dir.join("models"));
        assert_eq!(paths.remote_input_dir, paths.data_dir.join("remote-input"));
        assert_eq!(paths.home_dir, bases.home);
    }

    #[test]
    fn windows_paths_live_in_local_app_data_with_a_cache_tree() {
        let bases = fake_bases();
        let paths = compose_paths(
            PathPlatform::Windows,
            &bases.home,
            &bases.app_support,
            &bases.caches,
            &bases.local_app_data,
            &bases.roaming_app_data,
        );
        let data_dir = bases.local_app_data.join(crate::build_identity::DIRECTORY);
        assert_eq!(paths.data_dir, data_dir);
        assert_eq!(paths.cache_dir, data_dir.join("Cache"));
        assert_eq!(paths.references_dir, paths.cache_dir.join("References"));
        assert_eq!(paths.models_dir, data_dir.join("models"));
        assert_eq!(paths.remote_input_dir, data_dir.join("remote-input"));
        assert_eq!(paths.home_dir, bases.home);
    }

    #[test]
    fn mac_legacy_roots_cover_the_previous_release_locations() {
        let bases = fake_bases();
        let legacy = compose_legacy_roots(
            PathPlatform::Mac,
            &bases.home,
            &bases.app_support,
            &bases.local_app_data,
            &bases.roaming_app_data,
        );
        let data_root = bases.app_support.join(crate::build_identity::DIRECTORY);
        assert_eq!(legacy.data_root, data_root);
        assert_eq!(
            legacy.config_root,
            bases.app_support.join(crate::build_identity::BUNDLE_ID)
        );
        assert_eq!(
            legacy.reference_roots,
            vec![bases.home.join(".openless").join("copy")]
        );
        assert_eq!(
            legacy.cache_dirs,
            vec![
                data_root.join("cache"),
                data_root.join("activity-app-icons")
            ]
        );
    }

    #[test]
    fn windows_legacy_roots_cover_the_previous_release_locations() {
        let bases = fake_bases();
        let legacy = compose_legacy_roots(
            PathPlatform::Windows,
            &bases.home,
            &bases.app_support,
            &bases.local_app_data,
            &bases.roaming_app_data,
        );
        let data_root = bases
            .roaming_app_data
            .join(crate::build_identity::DIRECTORY);
        assert_eq!(legacy.data_root, data_root);
        assert_eq!(
            legacy.config_root,
            bases
                .roaming_app_data
                .join(crate::build_identity::BUNDLE_ID)
        );
        let references_copy = bases
            .local_app_data
            .join(crate::build_identity::DIRECTORY)
            .join("References")
            .join("copy");
        assert_eq!(legacy.reference_roots, vec![references_copy]);
        assert_eq!(
            legacy.cache_dirs,
            vec![
                data_root.join("cache"),
                data_root.join("activity-app-icons")
            ]
        );
    }

    #[test]
    fn for_test_layout_matches_the_composed_rules() {
        let root = PathBuf::from("/fake/test-root");
        let paths = AppPaths::for_test(&root);
        assert_eq!(paths.data_dir, root.join("data"));
        assert_eq!(paths.cache_dir, root.join("cache"));
        assert_eq!(paths.references_dir, root.join("cache").join("References"));
        assert_eq!(paths.models_dir, root.join("data").join("models"));
        assert_eq!(
            paths.remote_input_dir,
            root.join("data").join("remote-input")
        );
        assert_eq!(paths.home_dir, root);
    }
}
