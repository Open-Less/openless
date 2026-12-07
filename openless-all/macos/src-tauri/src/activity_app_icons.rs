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

fn macos_png(name: &str, bundle_id: Option<&str>) -> Option<Vec<u8>> {
    use std::ffi::{c_char, CString};
    unsafe extern "C" {
        fn openless_macos_activity_app_icon(
            name: *const c_char,
            bundle_id: *const c_char,
            output: *mut c_void,
            receive: unsafe extern "C" fn(*mut c_void, *const u8, usize),
        );
    }
    let name = CString::new(name).ok()?;
    let bundle_id = bundle_id.and_then(|id| CString::new(id).ok());
    let mut png = Vec::<u8>::new();
    unsafe {
        openless_macos_activity_app_icon(
            name.as_ptr(),
            bundle_id
                .as_ref()
                .map_or(std::ptr::null(), |id| id.as_ptr()),
            (&mut png as *mut Vec<u8>).cast(),
            receive_png,
        );
    }
    (!png.is_empty()).then_some(png)
}

#[derive(Debug, PartialEq, Eq)]
struct MacIconRequest {
    key: String,
    name: String,
    bundle: Option<String>,
}

impl MacIconRequest {
    fn cache_key(&self) -> String {
        match &self.bundle {
            Some(id) => format!("mac:bundle:{id}"),
            None => format!("mac:name:{}", self.name),
        }
    }
}

fn macos_requests(
    names: Vec<String>,
    recorded_apps: impl IntoIterator<Item = (String, String)>,
) -> Vec<MacIconRequest> {
    let mut bundles = BTreeMap::new();
    for (name, id) in recorded_apps {
        if names.contains(&name) && !id.is_empty() {
            let bundle = bundles.entry(name).or_insert_with(|| Some(id.clone()));
            if bundle.as_deref() != Some(id.as_str()) {
                *bundle = None;
            }
        }
    }
    names
        .into_iter()
        .filter_map(|name| {
            let bundle = match bundles.remove(&name) {
                // Ambiguous names must not use a cached icon or a running-app guess.
                Some(None) => return None,
                found => found.flatten(),
            };
            Some(MacIconRequest {
                key: name.clone(),
                name,
                bundle,
            })
        })
        .collect()
}

pub(crate) async fn macos_icons(
    app: &tauri::AppHandle,
    names: Vec<String>,
    recorded_apps: impl IntoIterator<Item = (String, String)>,
) -> BTreeMap<String, String> {
    macos_icons_for_requests(app, macos_requests(names, recorded_apps)).await
}

pub(crate) async fn macos_input_app_icons(
    app: &tauri::AppHandle,
    inputs: Vec<openless_core::app_style_routing::InputApp>,
) -> BTreeMap<String, String> {
    let requests = inputs
        .into_iter()
        .filter_map(|input| {
            let bundle = input.macos_bundle_id()?.to_owned();
            Some(MacIconRequest {
                key: input.id,
                name: input.name,
                bundle: Some(bundle),
            })
        })
        .collect();
    macos_icons_for_requests(app, requests).await
}

async fn macos_icons_for_requests(
    app: &tauri::AppHandle,
    requests: Vec<MacIconRequest>,
) -> BTreeMap<String, String> {
    let cached = tauri::async_runtime::spawn_blocking(move || {
        let mut found = Vec::new();
        let mut missing = Vec::new();
        for request in requests {
            if let Some(png) = read_cached(&request.cache_key()) {
                found.push((request.key, png));
            } else {
                missing.push(request);
            }
        }
        (found, missing)
    })
    .await;
    let Ok((mut found, missing)) = cached else {
        return BTreeMap::new();
    };
    if !missing.is_empty() {
        let (send, receive) = tokio::sync::oneshot::channel();
        // AppKit drawing remains on its owning thread. Disk I/O never runs here.
        if app
            .run_on_main_thread(move || {
                let rows: Vec<_> = missing
                    .into_iter()
                    .filter_map(|request| {
                        macos_png(&request.name, request.bundle.as_deref())
                            .map(|png| (request, png))
                    })
                    .collect();
                let _ = send.send(rows);
            })
            .is_ok()
        {
            if let Ok(rows) = receive.await {
                if let Ok(mut rows) = tauri::async_runtime::spawn_blocking(move || {
                    rows.into_iter()
                        .map(|(request, png)| {
                            let _ = cache(&request.cache_key(), &png);
                            (request.key, png)
                        })
                        .collect()
                })
                .await
                {
                    found.append(&mut rows);
                }
            }
        }
    }
    data_urls(found)
}

#[cfg(test)]
mod macos_tests {
    use super::*;

    #[test]
    fn a_bundle_is_the_cache_identity_and_an_ambiguous_name_is_not_resolved() {
        let requests = macos_requests(
            vec!["Browser".into(), "Editor".into(), "Legacy".into()],
            [
                ("Browser".into(), "com.example.browser".into()),
                ("Editor".into(), "com.example.editor1".into()),
                ("Editor".into(), "com.example.editor2".into()),
                ("Editor".into(), "com.example.editor1".into()),
            ],
        );
        assert_eq!(requests.len(), 2);
        assert_eq!(requests[0].cache_key(), "mac:bundle:com.example.browser");
        assert_eq!(requests[1].cache_key(), "mac:name:Legacy");
    }
}
