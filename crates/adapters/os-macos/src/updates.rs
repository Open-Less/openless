use std::{
    ffi::{CString, c_char},
    fs::File,
    io,
    os::unix::ffi::OsStrExt,
    path::{Component, Path},
};

pub const UPDATE_TARGET: (&str, &str) = ("darwin", ".app.tar.gz");

unsafe extern "C" {
    fn ol_replace_application(path: *const c_char) -> bool;
}

fn unpack(archive: &Path, root: &Path) -> io::Result<()> {
    let mut budget = 3_u64 * 1024 * 1024 * 1024;
    let mut package = tar::Archive::new(flate2::read::GzDecoder::new(File::open(archive)?));
    for entry in package.entries()? {
        let mut entry = entry?;
        let kind = entry.header().entry_type();
        let path = entry.path()?;
        if !(kind.is_file() || kind.is_dir())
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
        if !entry.unpack_in(root)? {
            return Err(io::ErrorKind::InvalidData.into());
        }
    }
    Ok(())
}

/// The caller checked the release signature over this private archive. Stage
/// beside the bundle so Foundation can replace it without a cross-volume copy.
pub fn install_update(archive: &Path) -> bool {
    let Ok(executable) = std::env::current_exe() else {
        return false;
    };
    let Some(parent) = executable.ancestors().nth(4) else {
        return false;
    };
    let Ok(stage) = tempfile::tempdir_in(parent) else {
        return false;
    };
    if unpack(archive, stage.path()).is_err() {
        return false;
    }
    let Ok(path) = CString::new(stage.path().join("OpenLess.app").as_os_str().as_bytes()) else {
        return false;
    };
    // The bridge checks the app identity and native code signature synchronously.
    unsafe { ol_replace_application(path.as_ptr()) }
}
