use std::{
    ffi::{CString, c_char},
    fs::{self, File},
    io,
    os::unix::{ffi::OsStrExt, fs::symlink},
    path::{Component, Path},
};

pub const UPDATE_TARGET: (&str, &str) = ("darwin", ".app.tar.gz");

unsafe extern "C" {
    fn ol_replace_application(path: *const c_char) -> bool;
}

fn unpack(archive: File, root: &Path) -> io::Result<()> {
    let mut budget = 3_u64 * 1024 * 1024 * 1024;
    let mut links = Vec::new();
    let mut package = tar::Archive::new(flate2::read::GzDecoder::new(archive));
    for entry in package.entries()? {
        let mut entry = entry?;
        let kind = entry.header().entry_type();
        let path = entry.path()?;
        if !(kind.is_file() || kind.is_dir() || kind.is_symlink())
            || !path.starts_with("OpenLess.app")
            || path
                .components()
                .any(|part| !matches!(part, Component::Normal(_) | Component::CurDir))
        {
            return Err(io::ErrorKind::InvalidData.into());
        }
        budget = budget
            .checked_sub(entry.size())
            .ok_or(io::ErrorKind::InvalidData)?;
        if kind.is_symlink() {
            let target = entry.link_name()?.ok_or(io::ErrorKind::InvalidData)?;
            let parent = path
                .strip_prefix("OpenLess.app")
                .ok()
                .and_then(Path::parent)
                .ok_or(io::ErrorKind::InvalidData)?;
            let mut depth = parent.components().count();
            for component in target.components() {
                match component {
                    Component::Normal(_) => depth += 1,
                    Component::ParentDir if depth > 0 => depth -= 1,
                    Component::CurDir => (),
                    _ => return Err(io::ErrorKind::InvalidData.into()),
                }
            }
            // No archive write may follow a link, including a later link's parent.
            let link = root.join(path);
            fs::create_dir_all(link.parent().unwrap())?;
            links.push((link, target.into_owned()));
        } else if !entry.unpack_in(root)? {
            return Err(io::ErrorKind::InvalidData.into());
        }
    }
    let bundle = root.join("OpenLess.app").canonicalize()?;
    for (path, target) in &links {
        symlink(target, path)?;
    }
    // Resolve complete chains (including framework Versions/Current aliases).
    for (path, _) in links {
        if !path.canonicalize()?.starts_with(&bundle) {
            return Err(io::ErrorKind::InvalidData.into());
        }
    }
    Ok(())
}

fn stage_update(archive: File, parent: &Path, cache: &Path) -> io::Result<tempfile::TempDir> {
    let stage = tempfile::tempdir_in(parent).or_else(|_| {
        fs::create_dir_all(cache)?;
        tempfile::tempdir_in(cache)
    })?;
    unpack(archive, stage.path())?;
    Ok(stage)
}

/// Prefer staging beside the bundle. Foundation still owns replacement and
/// can refuse it if the installed bundle cannot be changed.
pub fn install_update(archive: File, cache: &Path) -> bool {
    let Ok(executable) = std::env::current_exe() else {
        return false;
    };
    let Some(parent) = executable.ancestors().nth(4) else {
        return false;
    };
    let Ok(stage) = stage_update(archive, parent, cache) else {
        return false;
    };
    let Ok(path) = CString::new(stage.path().join("OpenLess.app").as_os_str().as_bytes()) else {
        return false;
    };
    // The bridge checks the app identity and native code signature synchronously.
    unsafe { ol_replace_application(path.as_ptr()) }
}

#[cfg(test)]
mod tests {
    use super::*;
    use flate2::{Compression, write::GzEncoder};

    fn archive(links: &[(&str, &str)]) -> tempfile::NamedTempFile {
        let file = tempfile::NamedTempFile::new().unwrap();
        let mut tar = tar::Builder::new(GzEncoder::new(file, Compression::fast()));
        for (name, target) in links {
            let mut link = tar::Header::new_gnu();
            link.set_entry_type(tar::EntryType::Symlink);
            link.set_size(0);
            link.set_mode(0o777);
            tar.append_link(&mut link, format!("OpenLess.app/{name}"), target)
                .unwrap();
        }
        let mut header = tar::Header::new_gnu();
        header.set_mode(0o755);
        header.set_size(4);
        tar.append_data(&mut header, "OpenLess.app/Versions/A/lib", &b"code"[..])
            .unwrap();
        tar.into_inner().unwrap().finish().unwrap()
    }

    #[test]
    fn signed_update_preserves_internal_framework_links_and_rejects_escaping_links() {
        let cache = tempfile::tempdir().unwrap();
        let good = archive(&[
            ("lib", "Versions/Current/lib"),
            ("Versions/Current", "A"),
            ("Other/lib", "../lib"),
        ]);
        // A regular file cannot accept a sibling stage, even under a privileged test runner.
        let stage = stage_update(good.reopen().unwrap(), good.path(), cache.path()).unwrap();
        assert_eq!(
            std::fs::read(stage.path().join("OpenLess.app/Other/lib")).unwrap(),
            b"code"
        );
        for bad in [
            vec![("lib", "../outside")],
            vec![("lib", "/absolute")],
            vec![("lib", "lib")],
            vec![("Versions", "Other")],
        ] {
            let stage = tempfile::tempdir().unwrap();
            assert!(unpack(archive(&bad).reopen().unwrap(), stage.path()).is_err());
        }
    }
}
