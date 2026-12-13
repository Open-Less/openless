use sha2::{Digest, Sha256};
use std::{ffi::OsString, os::windows::ffi::OsStringExt, path::PathBuf};

unsafe extern "C" {
    fn openless_windows_activity_app_path(pid: u32, path: *mut u16, capacity: u32) -> u32;
}
fn process_path(pid: u32) -> Option<PathBuf> {
    if pid == 0 {
        return None;
    }
    let mut utf16 = vec![0u16; 32768];
    let len =
        unsafe { openless_windows_activity_app_path(pid, utf16.as_mut_ptr(), utf16.len() as u32) };
    (len > 0 && (len as usize) < utf16.len())
        .then(|| PathBuf::from(OsString::from_wide(&utf16[..len as usize])))
}

pub(crate) fn app_for_pid(pid: u32) -> Option<openless_core::app_style_routing::InputApp> {
    let path = process_path(pid)?;
    // The executable stem is for display and classification. Assignments use
    // a distinct key for each executable without persisting the path itself.
    let name = path.file_stem()?.to_str()?.to_string();
    let id = format!(
        "windows:{:x}",
        Sha256::digest(path.to_string_lossy().to_lowercase().as_bytes())
    );
    Some(openless_core::app_style_routing::InputApp { id, name })
}
