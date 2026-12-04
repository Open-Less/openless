//! Opt-in C ABI for the Harmony N-API adapter. No legacy invoke/inputSession wiring.
use openless_core::ime_actor_registry::NativeImeActors;
use std::{
    ffi::{c_char, CStr, CString},
    sync::OnceLock,
};
fn actors() -> &'static NativeImeActors {
    static ACTORS: OnceLock<NativeImeActors> = OnceLock::new();
    ACTORS.get_or_init(|| NativeImeActors::new(16).expect("fixed bounded registry"))
}
pub fn ime_actor_create(config: &str) -> String {
    actors().create(config)
}
pub fn ime_actor_dispatch_json(handle: &str, frame: &str) -> String {
    actors().dispatch(handle, frame)
}
pub fn ime_actor_destroy(handle: &str) -> String {
    actors().destroy(handle)
}
fn output(value: String) -> *mut c_char {
    CString::new(value)
        .expect("JSON escapes interior NUL")
        .into_raw()
}
/// # Safety
/// config must point to a valid NUL-terminated UTF-8 string for the duration of the call.
/// Free the returned string using openless_free, exactly once.
#[no_mangle]
pub unsafe extern "C" fn openless_ime_actor_create(config: *const c_char) -> *mut c_char {
    if config.is_null() {
        return output("{\"ok\":false,\"error\":\"invalid_string\"}".into());
    }
    match unsafe { CStr::from_ptr(config) }.to_str() {
        Ok(config) => output(ime_actor_create(config)),
        Err(_) => output("{\"ok\":false,\"error\":\"invalid_string\"}".into()),
    }
}
/// # Safety
/// Both inputs must be valid NUL-terminated UTF-8; free result once with openless_free.
#[no_mangle]
pub unsafe extern "C" fn openless_ime_actor_dispatch_json(
    handle: *const c_char,
    frame: *const c_char,
) -> *mut c_char {
    if handle.is_null() || frame.is_null() {
        return output("{\"ok\":false,\"error\":\"invalid_string\"}".into());
    }
    match (
        unsafe { CStr::from_ptr(handle) }.to_str(),
        unsafe { CStr::from_ptr(frame) }.to_str(),
    ) {
        (Ok(handle), Ok(frame)) => output(ime_actor_dispatch_json(handle, frame)),
        _ => output("{\"ok\":false,\"error\":\"invalid_string\"}".into()),
    }
}
/// # Safety
/// handle must be valid NUL-terminated UTF-8; free result once with openless_free.
#[no_mangle]
pub unsafe extern "C" fn openless_ime_actor_destroy(handle: *const c_char) -> *mut c_char {
    if handle.is_null() {
        return output("{\"ok\":false,\"error\":\"invalid_string\"}".into());
    }
    match unsafe { CStr::from_ptr(handle) }.to_str() {
        Ok(handle) => output(ime_actor_destroy(handle)),
        Err(_) => output("{\"ok\":false,\"error\":\"invalid_string\"}".into()),
    }
}
#[cfg(test)]
mod tests {
    use super::*;
    unsafe fn take(ptr: *mut c_char) -> String {
        unsafe { CString::from_raw(ptr) }.into_string().unwrap()
    }
    #[test]
    fn native_concurrent_instances_are_isolated_and_destroy_is_final() {
        let workers: Vec<_> = (1..=4)
            .map(|n| {
                std::thread::spawn(move || {
                    let c: serde_json::Value = serde_json::from_str(&ime_actor_create(&format!(
                        r#"{{"dataset":"81","replica":"{n}"}}"#
                    )))
                    .unwrap();
                    let h = c["handle"].as_str().unwrap().to_owned();
                    let outer: serde_json::Value = serde_json::from_str(&ime_actor_dispatch_json(
                        &h,
                        r#"{"version":1,"request":"1","command":{"command":"clear_rejections"}}"#,
                    ))
                    .unwrap();
                    let response: serde_json::Value =
                        serde_json::from_str(outer["response"].as_str().unwrap()).unwrap();
                    assert_eq!(response["events"][1]["scope"]["session"], h);
                    assert_eq!(ime_actor_destroy(&h), "{\"ok\":true}");
                    assert!(ime_actor_dispatch_json(&h, "{}").contains("destroyed"));
                    h
                })
            })
            .collect();
        let ids: std::collections::BTreeSet<_> =
            workers.into_iter().map(|t| t.join().unwrap()).collect();
        assert_eq!(ids.len(), 4);
    }
    #[test]
    fn c_abi_roundtrip_privacy_destroy_and_null() {
        unsafe {
            let config = CString::new(r#"{"dataset":"71","replica":"72"}"#).unwrap();
            let created: serde_json::Value =
                serde_json::from_str(&take(openless_ime_actor_create(config.as_ptr()))).unwrap();
            let h = CString::new(created["handle"].as_str().unwrap()).unwrap();
            let frame = CString::new(r#"{"version":1,"request":"1","command":{"command":"enter_editor","editor":"1","field":"password","allow_learning":true,"target":"uncertain"}}"#).unwrap();
            assert!(
                take(openless_ime_actor_dispatch_json(h.as_ptr(), frame.as_ptr()))
                    .contains("state")
            );
            let frame = CString::new(
                r#"{"version":1,"request":"2","command":{"command":"rejection_stats"}}"#,
            )
            .unwrap();
            assert!(
                take(openless_ime_actor_dispatch_json(h.as_ptr(), frame.as_ptr()))
                    .contains("privacy_denied")
            );
            assert_eq!(
                take(openless_ime_actor_destroy(h.as_ptr())),
                "{\"ok\":true}"
            );
            assert!(
                take(openless_ime_actor_dispatch_json(h.as_ptr(), frame.as_ptr()))
                    .contains("destroyed")
            );
            assert!(take(openless_ime_actor_create(std::ptr::null())).contains("invalid_string"));
        }
    }
}
