//! Local desktop app icons. The webview can ask for ranked apps, not arbitrary paths.

use base64::{engine::general_purpose::STANDARD, Engine};
use sha2::{Digest, Sha256};
use std::collections::BTreeMap;
use std::ffi::c_void;
use std::io::{Read, Write};
use std::path::PathBuf;

const MAX_PNG_BYTES: usize = 128 * 1024;
const PNG_HEADER: &[u8] = b"\x89PNG\r\n\x1a\n";

fn cache_path(name: &str) -> Option<PathBuf> {
    let key = Sha256::digest(name.as_bytes());
    Some(
        crate::persistence::data_dir()
            .ok()?
            .join("activity-app-icons")
            .join(format!("{key:x}.png")),
    )
}

fn read_cached(name: &str) -> Option<Vec<u8>> {
    let mut bytes = Vec::new();
    std::fs::File::open(cache_path(name)?)
        .ok()?
        .take(MAX_PNG_BYTES as u64 + 1)
        .read_to_end(&mut bytes)
        .ok()?;
    (bytes.len() <= MAX_PNG_BYTES && bytes.starts_with(PNG_HEADER)).then_some(bytes)
}

fn cache(name: &str, bytes: &[u8]) -> Option<()> {
    let path = cache_path(name)?;
    let directory = path.parent()?;
    std::fs::create_dir_all(directory).ok()?;
    let mut tmp = tempfile::NamedTempFile::new_in(directory).ok()?;
    tmp.write_all(bytes).ok()?;
    tmp.persist(path).ok()?;
    Some(())
}

unsafe extern "C" fn receive_png(output: *mut c_void, bytes: *const u8, len: usize) {
    if !bytes.is_null() && (PNG_HEADER.len()..=MAX_PNG_BYTES).contains(&len) {
        // The native callback is synchronous, and the caller owns the output Vec.
        let bytes = unsafe { std::slice::from_raw_parts(bytes, len) };
        if bytes.starts_with(PNG_HEADER) {
            unsafe { &mut *output.cast::<Vec<u8>>() }.extend_from_slice(bytes);
        }
    }
}

fn data_urls(rows: Vec<(String, Vec<u8>)>) -> BTreeMap<String, String> {
    rows.into_iter()
        .map(|(name, png)| {
            (
                name,
                format!("data:image/png;base64,{}", STANDARD.encode(png)),
            )
        })
        .collect()
}

mod windows {
    use super::*;
    use std::ffi::OsString;
    use std::os::windows::ffi::{OsStrExt, OsStringExt};
    use std::path::Path;
    use std::sync::{Mutex, OnceLock};

    unsafe extern "C" {
        fn openless_windows_activity_app_path(pid: u32, path: *mut u16, capacity: u32) -> u32;
        fn openless_windows_activity_app_icon(
            path: *const u16,
            output: *mut c_void,
            receive: unsafe extern "C" fn(*mut c_void, *const u8, usize),
        );
    }

    fn sources() -> &'static Mutex<BTreeMap<String, PathBuf>> {
        static SOURCES: OnceLock<Mutex<BTreeMap<String, PathBuf>>> = OnceLock::new();
        SOURCES.get_or_init(Mutex::default)
    }

    fn process_path(pid: u32) -> Option<PathBuf> {
        if pid == 0 {
            return None;
        }
        let mut utf16 = vec![0u16; 32768];
        let len = unsafe {
            openless_windows_activity_app_path(pid, utf16.as_mut_ptr(), utf16.len() as u32)
        };
        (len > 0 && (len as usize) < utf16.len())
            .then(|| PathBuf::from(OsString::from_wide(&utf16[..len as usize])))
    }

    fn png_for(name: &str, path: &Path) -> Option<Vec<u8>> {
        let path: Vec<_> = path.as_os_str().encode_wide().chain([0]).collect();
        let mut png = Vec::<u8>::new();
        unsafe {
            openless_windows_activity_app_icon(
                path.as_ptr(),
                (&mut png as *mut Vec<u8>).cast(),
                receive_png,
            );
        }
        if png.is_empty() {
            return None;
        }
        let _ = cache(name, &png);
        Some(png)
    }

    pub(crate) fn app_for_pid(pid: u32) -> Option<openless_core::app_style_routing::InputApp> {
        let path = process_path(pid)?;
        // The executable stem is for display and classification. Assignments use
        // a distinct key for each executable without persisting the path itself.
        let name = path.file_stem()?.to_str()?.to_string();
        let id = format!("windows:{:x}", Sha256::digest(path.to_string_lossy().to_lowercase().as_bytes()));
        if let Ok(mut sources) = sources().lock() {
            if !sources.contains_key(&id) && sources.len() < 512 {
                sources.entry(name.clone()).or_insert_with(|| path.clone());
                sources.insert(id.clone(), path.clone());
                let name = name.clone();
                let id = id.clone();
                tauri::async_runtime::spawn_blocking(move || {
                    if read_cached(&id).is_none() {
                        if let Some(png) = png_for(&id, &path) {
                            if read_cached(&name).is_none() {
                                let _ = cache(&name, &png);
                            }
                        }
                    }
                });
            }
        }
        Some(openless_core::app_style_routing::InputApp { id, name })
    }

    pub(crate) async fn icons(names: Vec<String>) -> BTreeMap<String, String> {
        tauri::async_runtime::spawn_blocking(move || {
            let rows = names
                .into_iter()
                .filter_map(|name| {
                    let png = read_cached(&name).or_else(|| {
                        let path = sources().lock().ok()?.get(&name)?.clone();
                        png_for(&name, &path)
                    })?;
                    Some((name, png))
                })
                .collect();
            data_urls(rows)
        })
        .await
        .unwrap_or_default()
    }

    #[cfg(test)]
    mod tests {
        use super::*;

        #[test]
        fn current_process_resolves_to_an_executable_not_a_window_title() {
            let path = process_path(std::process::id()).unwrap();
            assert!(path.is_absolute());
            assert!(path.extension().unwrap().eq_ignore_ascii_case("exe"));
            assert!(process_path(0).is_none());
        }
    }
}

pub(crate) use windows::{app_for_pid, icons as windows_icons};
