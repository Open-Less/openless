//! Opt-in C ABI for the Harmony N-API adapter. No legacy invoke/inputSession wiring.
use native_candidate_core::ime_actor_registry::NativeImeActors as NativeCandidateActors;
use openless_core::ime_actor_registry::NativeImeActors;
use std::{
    ffi::{c_char, CStr, CString},
    sync::OnceLock,
};
fn actors() -> &'static NativeImeActors {
    crate::filesystem::install();
    static ACTORS: OnceLock<NativeImeActors> = OnceLock::new();
    ACTORS.get_or_init(|| NativeImeActors::new(16).expect("fixed bounded registry"))
}
fn candidate_actors() -> &'static NativeCandidateActors {
    crate::native_candidate_filesystem::install();
    static ACTORS: OnceLock<NativeCandidateActors> = OnceLock::new();
    ACTORS.get_or_init(|| NativeCandidateActors::new(16).expect("fixed bounded registry"))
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
pub fn ime_candidate_create(config: &str) -> String {
    candidate_actors().create(config)
}
pub fn ime_candidate_dispatch_json(handle: &str, frame: &str) -> String {
    candidate_actors().dispatch(handle, frame)
}
pub fn ime_candidate_destroy(handle: &str) -> String {
    candidate_actors().destroy(handle)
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
/// config must point to a valid NUL-terminated UTF-8 string for the duration of this call.
/// Free the returned string using openless_free, exactly once.
#[no_mangle]
pub unsafe extern "C" fn openless_ime_candidate_create(config: *const c_char) -> *mut c_char {
    if config.is_null() {
        return output("{\"ok\":false,\"error\":\"invalid_string\"}".into());
    }
    match unsafe { CStr::from_ptr(config) }.to_str() {
        Ok(config) => output(ime_candidate_create(config)),
        Err(_) => output("{\"ok\":false,\"error\":\"invalid_string\"}".into()),
    }
}
/// # Safety
/// Both inputs must be valid NUL-terminated UTF-8; free result once with openless_free.
#[no_mangle]
pub unsafe extern "C" fn openless_ime_candidate_dispatch_json(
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
        (Ok(handle), Ok(frame)) => output(ime_candidate_dispatch_json(handle, frame)),
        _ => output("{\"ok\":false,\"error\":\"invalid_string\"}".into()),
    }
}
/// # Safety
/// handle must be valid NUL-terminated UTF-8; free result once with openless_free.
#[no_mangle]
pub unsafe extern "C" fn openless_ime_candidate_destroy(handle: *const c_char) -> *mut c_char {
    if handle.is_null() {
        return output("{\"ok\":false,\"error\":\"invalid_string\"}".into());
    }
    match unsafe { CStr::from_ptr(handle) }.to_str() {
        Ok(handle) => output(ime_candidate_destroy(handle)),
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
/// # Safety
/// All three arguments must be valid NUL-terminated UTF-8; release result with openless_free.
#[no_mangle]
pub unsafe extern "C" fn openless_ime_actor_live_call(
    operation: *const c_char,
    handle: *const c_char,
    payload: *const c_char,
) -> *mut c_char {
    // Standalone IME entry can precede backend init and must install its own
    // real host filesystem, including in production (non-test) cdylibs.
    crate::filesystem::install();
    if operation.is_null() || handle.is_null() || payload.is_null() {
        return output("{\"ok\":false,\"error\":\"invalid_string\"}".into());
    }
    match (
        unsafe { CStr::from_ptr(operation) }.to_str(),
        unsafe { CStr::from_ptr(handle) }.to_str(),
        unsafe { CStr::from_ptr(payload) }.to_str(),
    ) {
        // Ordinary Harmony editors cannot provide the rich-text evidence required
        // by the live actor. These local decoders never receive editor contents.
        (Ok("ink_candidates"), Ok(""), Ok(payload)) if payload.len() <= 262144 => {
            use openless_core::ime_fifteen::{normalize, GeometryEngine, HandwritingEngine, Ink};
            let choices: Vec<String> = serde_json::from_str::<Ink>(payload)
                .ok()
                .and_then(|ink| normalize(&ink))
                .map(|request| {
                    GeometryEngine
                        .recognize(&request)
                        .into_iter()
                        .map(|candidate| candidate.text)
                        .collect()
                })
                .unwrap_or_default();
            output(serde_json::json!(choices).to_string())
        }
        (Ok("t9_queries"), Ok(lock), Ok(digits)) if lock.len() <= 8 => {
            let queries = openless_core::ime_fourteen::t9(digits, lock)
                .map(|plan| plan.queries)
                .unwrap_or_default();
            output(serde_json::json!(queries).to_string())
        }
        (Ok(op), Ok(h), Ok(p)) => output(openless_core::ime_live_host::native_live_call(op, h, p)),
        _ => output("{\"ok\":false,\"error\":\"invalid_string\"}".into()),
    }
}
#[cfg(test)]
mod tests {
    use super::*;
    unsafe fn take(ptr: *mut c_char) -> String {
        unsafe { CString::from_raw(ptr) }.into_string().unwrap()
    }
    #[test]
    #[ignore = "requires a staged native OLX directory"]
    fn native_candidate_with_assets() {
        let dir = std::env::var("OPENLESS_HARMONY_NATIVE_IME").unwrap();
        let config = serde_json::json!({"dataset":"11","replica":"92","native_asset_dir":dir});
        let created: serde_json::Value =
            serde_json::from_str(&ime_candidate_create(&config.to_string())).unwrap();
        let handle = created["handle"].as_str().expect("create native actor");
        let enter = serde_json::json!({"version":1,"request":"1","command":{
            "command":"enter_editor","editor":"1","field":"normal",
            "allow_learning":false,"target":"uncertain"}});
        let entered = ime_candidate_dispatch_json(handle, &enter.to_string());
        assert!(!entered.contains("rejected"), "{entered}");
        let frame = serde_json::json!({
            "version":1,"request":"2","command":{"command":"text_candidates",
                "request":{"raw":"nihao","context":"","scheme":"full"}}
        });
        let outer: serde_json::Value =
            serde_json::from_str(&ime_candidate_dispatch_json(handle, &frame.to_string())).unwrap();
        let response: serde_json::Value =
            serde_json::from_str(outer["response"].as_str().unwrap()).unwrap();
        assert_eq!(response["request"], "2");
        let reply = &response["events"][0]["reply"];
        assert_eq!(reply["status"], serde_json::Value::Null);
        assert!(reply["candidates"].as_array().unwrap().iter().any(|row| {
            row["text"] == "你好" && row["consume_end"] == 5 && row["id"].is_string()
        }));
        assert_eq!(ime_candidate_destroy(handle), r#"{"ok":true}"#);
    }

    #[test]
    fn native_candidate_text_candidates_dispatch_is_read_only_and_fails_closed() {
        let created: serde_json::Value =
            serde_json::from_str(&ime_candidate_create(r#"{"dataset":"91","replica":"92"}"#))
                .unwrap();
        assert_eq!(created["ok"], true);
        let handle = created["handle"].as_str().unwrap();
        let frame = serde_json::json!({
            "version": 1,
            "request": "1",
            "command": {
                "command": "text_candidates",
                "request": {"raw":"nihao", "context":"", "scheme":"full"}
            }
        })
        .to_string();
        let outer: serde_json::Value =
            serde_json::from_str(&ime_candidate_dispatch_json(handle, &frame)).unwrap();
        assert_eq!(outer["ok"], true);
        let response: serde_json::Value =
            serde_json::from_str(outer["response"].as_str().unwrap()).unwrap();
        let event = response["events"]
            .as_array()
            .unwrap()
            .iter()
            .find(|event| event["event"] == "text_candidates")
            .unwrap();
        assert_eq!(event["reply"]["status"], "native_unavailable");
        assert_eq!(event["reply"]["candidates"], serde_json::json!([]));
        assert_eq!(ime_candidate_destroy(handle), "{\"ok\":true}");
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
    fn advanced_backend_protocol_is_forwarded_without_new_napi_entrypoints() {
        let created: serde_json::Value =
            serde_json::from_str(&ime_actor_create(r#"{"dataset":"91","replica":"92"}"#)).unwrap();
        let h = created["handle"].as_str().unwrap();
        let cmds = vec![
            serde_json::json!({"command":"enter_editor","editor":"1","field":"normal","allow_learning":true,"target":"uncertain"}),
            serde_json::json!({"command":"refresh_context","document_revision":"1","selection":{"start":0,"end":0},"composition":"nihao","before":"","after":""}),
            serde_json::json!({"command":"spatial_decode","scope":{"session":h,"generation":"1","revision":"1"},"point":{"x":0.1,"y":0.5},"priors":[{"key":"a","probability":1.0}],"limit":1}),
        ];
        for (i, command) in cmds.into_iter().enumerate() {
            let frame =
                serde_json::json!({"version":1,"request":(i+1).to_string(),"command":command})
                    .to_string();
            let response = ime_actor_dispatch_json(h, &frame);
            assert!(!response.contains("rejected"), "{response}");
            if i == 2 {
                assert!(response.contains("spatial_decoded"));
            }
        }
        assert_eq!(ime_actor_destroy(h), "{\"ok\":true}");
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
