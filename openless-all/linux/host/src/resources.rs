use std::path::{Path, PathBuf};

use openless_core::{BackendError, BackendErrorCode, DirectoryResourceResolver, ResourceResolver};

pub const FCITX_PLUGIN_LIBRARY: &str = "linux-fcitx5-plugin/libopenless.so";
pub const FCITX_PLUGIN_CONFIG: &str = "linux-fcitx5-plugin/openless.conf";

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum LinuxPackageKind {
    Development,
    AppImage,
    SystemPackage,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct LinuxResourceLayout {
    pub package_kind: LinuxPackageKind,
    pub resource_root: PathBuf,
}

/// Resolve `path` without letting `bin/../lib`-style hops leak into stored or
/// displayed paths: `std::fs::canonicalize` when the target exists (resolves
/// symlinks too), otherwise lexical normalization (`.` dropped, `name/..`
/// folded). A `..` at the root of an absolute path is dropped; a leading
/// `..` in a relative path is kept.
pub(crate) fn normalize_path(path: &Path) -> PathBuf {
    if let Ok(canonical) = std::fs::canonicalize(path) {
        return canonical;
    }
    use std::path::Component;
    let mut prefix: Option<std::ffi::OsString> = None;
    let mut rooted = false;
    let mut parts: Vec<std::ffi::OsString> = Vec::new();
    for component in path.components() {
        match component {
            Component::Prefix(p) => prefix = Some(p.as_os_str().to_os_string()),
            Component::RootDir => rooted = true,
            Component::CurDir => {}
            Component::ParentDir => {
                if parts.last().is_some_and(|part| part != "..") {
                    parts.pop();
                } else if !rooted && prefix.is_none() {
                    parts.push(component.as_os_str().to_os_string());
                }
            }
            Component::Normal(part) => parts.push(part.to_os_string()),
        }
    }
    let mut out = PathBuf::new();
    if let Some(prefix) = prefix {
        out.push(prefix);
    }
    if rooted {
        out.push("/");
    }
    for part in parts {
        out.push(part);
    }
    if out.as_os_str().is_empty() {
        PathBuf::from(".")
    } else {
        out
    }
}

impl LinuxResourceLayout {
    pub fn from_paths(
        executable: &Path,
        app_dir: Option<&Path>,
        explicit_resource_root: Option<&Path>,
    ) -> Result<Self, BackendError> {
        if let Some(root) = explicit_resource_root {
            return Ok(Self {
                package_kind: LinuxPackageKind::Development,
                resource_root: normalize_path(root),
            });
        }
        if let Some(app_dir) = app_dir {
            return Ok(Self {
                package_kind: LinuxPackageKind::AppImage,
                resource_root: normalize_path(&app_dir.join("usr/lib/openless/resources")),
            });
        }
        let executable = executable.parent().ok_or_else(|| {
            BackendError::new(
                BackendErrorCode::Platform,
                "Linux executable has no parent directory",
            )
        })?;
        // `/usr/bin/openless` -> `/usr/lib/openless/resources`, normalized
        // so the stored/displayed path never carries the `bin/../lib`
        // round-trip.
        let system_root = normalize_path(&executable.join("../lib/openless/resources"));
        Ok(Self {
            package_kind: LinuxPackageKind::SystemPackage,
            resource_root: system_root,
        })
    }

    pub fn detect(explicit_resource_root: Option<PathBuf>) -> Result<Self, BackendError> {
        let executable = std::env::current_exe().map_err(|error| {
            BackendError::new(
                BackendErrorCode::Platform,
                format!("failed to resolve Linux executable: {error}"),
            )
        })?;
        let app_dir = std::env::var_os("APPDIR").map(PathBuf::from);
        Self::from_paths(
            &executable,
            app_dir.as_deref(),
            explicit_resource_root.as_deref(),
        )
    }

    pub fn resolver(&self) -> Result<LinuxResourceResolver, BackendError> {
        LinuxResourceResolver::new(self.resource_root.clone())
    }
}

#[derive(Debug, Clone)]
pub struct LinuxResourceResolver(DirectoryResourceResolver);

impl LinuxResourceResolver {
    pub fn new(root: PathBuf) -> Result<Self, BackendError> {
        // Normalize at this boundary too so no caller can smuggle a
        // `bin/../...` spelling into stored/displayed resource paths.
        DirectoryResourceResolver::new(normalize_path(&root)).map(Self)
    }

    pub fn root(&self) -> &Path {
        self.0.root()
    }
}

impl ResourceResolver for LinuxResourceResolver {
    fn resolve(&self, relative: &Path) -> Result<PathBuf, BackendError> {
        self.0.resolve(relative)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn package_layouts_keep_the_fcitx_contract_stable() {
        let appimage = LinuxResourceLayout::from_paths(
            Path::new("/tmp/.mount-openless/usr/bin/openless"),
            Some(Path::new("/tmp/.mount-openless")),
            None,
        )
        .unwrap();
        assert_eq!(
            appimage
                .resolver()
                .unwrap()
                .resolve(Path::new(FCITX_PLUGIN_LIBRARY))
                .unwrap(),
            PathBuf::from(
                "/tmp/.mount-openless/usr/lib/openless/resources/linux-fcitx5-plugin/libopenless.so"
            )
        );

        let system =
            LinuxResourceLayout::from_paths(Path::new("/usr/bin/openless"), None, None).unwrap();
        assert_eq!(system.package_kind, LinuxPackageKind::SystemPackage);
        assert_eq!(
            system.resource_root,
            PathBuf::from("/usr/lib/openless/resources")
        );
        assert!(!system.resource_root.to_string_lossy().contains("bin/../"));
    }

    #[test]
    fn explicit_and_appimage_roots_are_normalized() {
        let dev = LinuxResourceLayout::from_paths(
            Path::new("/usr/bin/openless"),
            None,
            Some(Path::new("/opt/openless/bin/../resources")),
        )
        .unwrap();
        assert_eq!(dev.resource_root, PathBuf::from("/opt/openless/resources"));
        let appimage = LinuxResourceLayout::from_paths(
            Path::new("/tmp/.mount-x/usr/bin/openless"),
            Some(Path::new("/tmp/.mount-x/bin/..")),
            None,
        )
        .unwrap();
        assert_eq!(
            appimage.resource_root,
            PathBuf::from("/tmp/.mount-x/usr/lib/openless/resources")
        );
        let resolver =
            LinuxResourceResolver::new(PathBuf::from("/usr/bin/../lib/openless/resources")).unwrap();
        assert_eq!(resolver.root(), Path::new("/usr/lib/openless/resources"));
    }

    #[test]
    fn normalize_path_folds_dotdot_hops() {
        assert_eq!(
            normalize_path(Path::new("/usr/bin/../lib/openless/resources")),
            PathBuf::from("/usr/lib/openless/resources")
        );
        assert_eq!(
            normalize_path(Path::new("a/b/../c/./d")),
            PathBuf::from("a/c/d")
        );
        assert_eq!(
            normalize_path(Path::new("../lib/openless")),
            PathBuf::from("../lib/openless")
        );
        assert_eq!(
            normalize_path(Path::new("../../missing-openless-dir/../missing-openless-resource")),
            PathBuf::from("../../missing-openless-resource")
        );
        // Nonexistent prefix => lexical fold (canonicalize would resolve
        // `/lib` -> `usr/lib` on merged-/usr hosts).
        assert_eq!(
            normalize_path(Path::new("/openless-nonexistent/../lib")),
            PathBuf::from("/lib")
        );
    }
}
