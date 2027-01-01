//! Storage lifetimes. Hosts supply OS directories and the validated installation name.
use std::path::{Component, Path, PathBuf};

#[derive(Debug, PartialEq, Eq)]
pub struct DesktopPaths {
    pub data: PathBuf,
    pub cache: PathBuf,
}

pub(crate) fn usable(path: &Path) -> bool {
    path.is_absolute()
        && path.parent().is_some()
        && !path.components().any(|c| c == Component::ParentDir)
}

impl DesktopPaths {
    pub fn macos(support: &Path, caches: &Path, app: &str) -> Option<Self> {
        (usable(support) && usable(caches)).then(|| Self {
            data: support.join(app),
            cache: caches.join(app),
        })
    }

    pub fn windows(local: &Path, app: &str) -> Option<Self> {
        // Previous releases already used Local/<app> for logs and references.
        // Keep the destination of the atomic Roaming move separate from both.
        usable(local).then(|| Self {
            data: local.join(app).join("Data"),
            cache: local.join(app).join("Cache"),
        })
    }

    pub fn linux(
        home: Option<&Path>,
        xdg_data: Option<&Path>,
        xdg_cache: Option<&Path>,
        app: &str,
    ) -> Option<Self> {
        let base = |xdg: Option<&Path>, default: &str| {
            xdg.filter(|p| usable(p))
                .map(Path::to_owned)
                .or_else(|| home.filter(|p| usable(p)).map(|p| p.join(default)))
        };
        let data = base(xdg_data, ".local/share")?.join(app);
        let cache = base(xdg_cache, ".cache")?.join(app);
        // XDG permits both base variables to point at the same directory.
        let cache = if cache == data {
            cache.join("Cache")
        } else {
            cache
        };
        Some(Self { data, cache })
    }

    pub fn isolated(data: PathBuf) -> Option<Self> {
        usable(&data).then(|| Self {
            cache: data.join("cache"),
            data,
        })
    }
}

pub fn credential_import_notice(locale: &str) -> &'static str {
    if locale.starts_with("zh") {
        "未能安全迁移旧登录信息，原文件已保留。请先备份，再解锁系统凭据库并重启 OpenLess，或在服务设置中重新登录。"
    } else {
        "OpenLess kept the original sign-in file because migration could not be verified. Back it up, then unlock the system credential store and restart OpenLess, or sign in again in Services."
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn storage_lifetimes_follow_each_desktop_contract() {
        let base = std::env::temp_dir().join("user");
        let mac = DesktopPaths::macos(
            &base.join("Library/Application Support"),
            &base.join("Library/Caches"),
            "OpenLess",
        )
        .unwrap();
        assert_eq!(mac.data, base.join("Library/Application Support/OpenLess"));
        assert_eq!(mac.cache, base.join("Library/Caches/OpenLess"));
        let win = DesktopPaths::windows(&base.join("Local"), "OpenLess Local").unwrap();
        assert_eq!(win.data, base.join("Local/OpenLess Local/Data"));
        assert_eq!(win.cache, base.join("Local/OpenLess Local/Cache"));
        let linux = DesktopPaths::linux(
            None,
            Some(&base.join("data")),
            Some(&base.join("temp")),
            "OpenLess",
        )
        .unwrap();
        assert_eq!(linux.data, base.join("data/OpenLess"));
        assert_eq!(linux.cache, base.join("temp/OpenLess"));
        let shared = DesktopPaths::linux(None, Some(&base), Some(&base), "OpenLess").unwrap();
        assert_eq!(shared.data, base.join("OpenLess"));
        assert_eq!(shared.cache, base.join("OpenLess/Cache"));
        for bad in [
            Path::new(""),
            Path::new("relative"),
            &base.join(".."),
            base.ancestors().last().unwrap(),
        ] {
            let dirs = DesktopPaths::linux(Some(&base), Some(bad), Some(bad), "OpenLess").unwrap();
            assert_eq!(dirs.data, base.join(".local/share/OpenLess"));
            assert_eq!(dirs.cache, base.join(".cache/OpenLess"));
            assert!(DesktopPaths::linux(None, Some(bad), Some(&base), "OpenLess").is_none());
            assert!(DesktopPaths::macos(bad, &base, "OpenLess").is_none());
            assert!(DesktopPaths::windows(bad, "OpenLess").is_none());
            assert!(DesktopPaths::isolated(bad.to_owned()).is_none());
        }
        let isolated = DesktopPaths::isolated(base.clone()).unwrap();
        assert_eq!(isolated.cache, base.join("cache"));
        assert_eq!(isolated.data, base);
    }
}
