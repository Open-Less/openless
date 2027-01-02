//! Opt-in IME actor JNI surface. Never touches the legacy nativeImeCommand path.
use jni::{
    objects::{JClass, JString},
    sys::jstring,
    JNIEnv,
};
use openless_core::ime_actor_registry::NativeImeActors;
// Resolved by libopenless_rime only after this Rust host has been loaded.
/// # Safety
/// Native engine supplies a live NUL-terminated JSON identity for this call.
#[no_mangle]
pub unsafe extern "C" fn openless_ime_rime_identity(value: *const std::ffi::c_char) {
    if !value.is_null() {
        if let Ok(text) = unsafe { std::ffi::CStr::from_ptr(value) }.to_str() {
            openless_core::ime_live_host::observe_native_rime(text);
        }
    }
}
#[no_mangle]
pub extern "C" fn openless_ime_rime_acquire(
    generation: u64,
    bytes: usize,
    retire: extern "C" fn(u64),
) -> *const openless_core::ime_resources::ResourceOwner {
    openless_core::ime_resources::acquire_native_rime(generation, bytes, retire)
}
/// # Safety
/// Token must be a live token returned by openless_ime_rime_acquire in this host.
#[no_mangle]
pub unsafe extern "C" fn openless_ime_rime_release(
    token: *const openless_core::ime_resources::ResourceOwner,
) {
    unsafe { openless_core::ime_resources::release_native_rime(token) }
}
use std::sync::OnceLock;
fn actors() -> &'static NativeImeActors {
    crate::filesystem::install();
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
fn output(env: &mut JNIEnv<'_>, value: String) -> jstring {
    env.new_string(value)
        .map(|s| s.into_raw())
        .unwrap_or(std::ptr::null_mut())
}
fn input(env: &mut JNIEnv<'_>, s: &JString<'_>) -> Option<String> {
    env.get_string(s).ok().map(Into::into)
}
#[no_mangle]
pub extern "system" fn Java_com_openless_app_OpenLessNative_nativeImeActorCreate(
    mut env: JNIEnv,
    _: JClass,
    config: JString,
) -> jstring {
    let Some(config) = input(&mut env, &config) else {
        return output(
            &mut env,
            "{\"ok\":false,\"error\":\"invalid_string\"}".into(),
        );
    };
    output(&mut env, ime_actor_create(&config))
}
#[no_mangle]
pub extern "system" fn Java_com_openless_app_OpenLessNative_nativeImeActorDispatchJson(
    mut env: JNIEnv,
    _: JClass,
    handle: JString,
    frame: JString,
) -> jstring {
    let (Some(handle), Some(frame)) = (input(&mut env, &handle), input(&mut env, &frame)) else {
        return output(
            &mut env,
            "{\"ok\":false,\"error\":\"invalid_string\"}".into(),
        );
    };
    output(&mut env, ime_actor_dispatch_json(&handle, &frame))
}
#[no_mangle]
pub extern "system" fn Java_com_openless_app_OpenLessNative_nativeImeActorDestroy(
    mut env: JNIEnv,
    _: JClass,
    handle: JString,
) -> jstring {
    let Some(handle) = input(&mut env, &handle) else {
        return output(
            &mut env,
            "{\"ok\":false,\"error\":\"invalid_string\"}".into(),
        );
    };
    output(&mut env, ime_actor_destroy(&handle))
}
#[no_mangle]
pub extern "system" fn Java_com_openless_app_OpenLessNative_nativeImeActorLiveCall(
    mut env: JNIEnv,
    _: JClass,
    operation: JString,
    handle: JString,
    payload: JString,
) -> jstring {
    // The IME actor may start before the general backend. Install the real host
    // filesystem here too; never rely on dev-dependency feature unification.
    crate::filesystem::install();
    let (Some(operation), Some(handle), Some(payload)) = (
        input(&mut env, &operation),
        input(&mut env, &handle),
        input(&mut env, &payload),
    ) else {
        return output(
            &mut env,
            "{\"ok\":false,\"error\":\"invalid_string\"}".into(),
        );
    };
    let reply = openless_core::ime_live_host::native_live_call(&operation, &handle, &payload);
    if operation == "capabilities" {
        // Both Core variants use wire version 1. Probe only the linked serde
        // schema, never dispatch an unknown field into a live writer session.
        let probe = r#"{"version":1,"request":"1","command":{"command":"publish_pro","ticket":"1","results":[],"clock":{"year":2026,"month":1,"day":1,"hour":0,"minute":0},"android_full":true,"prefix":{"consume_end":1,"characters":["中"]}}}"#;
        if let Ok(mut caps) = serde_json::from_str::<serde_json::Value>(&reply) {
            if caps["ok"] == true {
                caps["android_full_pinyin_v1"] = serde_json::Value::Bool(
                    serde_json::from_str::<openless_core::ime_host_bridge::Envelope>(probe).is_ok(),
                );
                return output(&mut env, caps.to_string());
            }
        }
    }
    output(&mut env, reply)
}
#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn batch1_rank32_and_correction_shadow_protocol_keeps_native_input_readonly() {
        let created: serde_json::Value =
            serde_json::from_str(&ime_actor_create(r#"{"dataset":"401","replica":"402"}"#))
                .unwrap();
        let h = created["handle"].as_str().unwrap();
        let commands = vec![
            serde_json::json!({"command":"enter_editor","editor":"1","field":"normal","allow_learning":true,"target":"uncertain"}),
            serde_json::json!({"command":"refresh_context","document_revision":"1","selection":{"start":0,"end":0},"composition":"nihao","before":"","after":""}),
            serde_json::json!({"command":"configure_rank32","enabled":true}),
            serde_json::json!({"command":"configure_correction","layout_gen":"1","schema_gen":"1","syllables":["ni","hao"],"keys":[{"letter":97,"center":[0.0,0.0],"min":[-0.5,-0.5],"max":[0.5,0.5],"cluster":0}],"clusters":[{"min":[-0.5,-0.5],"max":[0.5,0.5]}]}),
            serde_json::json!({"command":"correction_shadow","scope":{"session":h,"generation":"1","revision":"1"},"layout_gen":"1","schema_gen":"1","model_gen":"0","observations":[]}),
            serde_json::json!({"command":"rank32_learning_stats"}),
            serde_json::json!({"command":"reject_rank32","reading":"nihao","word":"你好"}),
            serde_json::json!({"command":"clear_rank32_learning"}),
            serde_json::json!({"command":"rank32_learning_stats"}),
        ];
        for (i, command) in commands.into_iter().enumerate() {
            let frame =
                serde_json::json!({"version":1,"request":(i+1).to_string(),"command":command});
            let outer: serde_json::Value =
                serde_json::from_str(&ime_actor_dispatch_json(h, &frame.to_string())).unwrap();
            let response = outer["response"].as_str().unwrap();
            assert!(!response.contains("rejected"), "{response}");
            assert!(!response.contains("write_dispatched"), "{response}");
            if i == 4 {
                assert!(response.contains("correction_shadow_ready"));
            }
            if i == 5 || i == 8 {
                assert!(response.contains("\"events\":0"), "{response}");
            }
        }
        assert_eq!(ime_actor_destroy(h), "{\"ok\":true}");
    }

    #[test]
    fn batch1_sensitive_native_fields_deny_personal_reads_and_rejection_writes() {
        let created: serde_json::Value =
            serde_json::from_str(&ime_actor_create(r#"{"dataset":"403","replica":"404"}"#))
                .unwrap();
        let h = created["handle"].as_str().unwrap();
        for (i,command) in [
            serde_json::json!({"command":"enter_editor","editor":"1","field":"password","allow_learning":true,"target":"uncertain"}),
            serde_json::json!({"command":"rank32_learning_stats"}),
            serde_json::json!({"command":"reject_rank32","reading":"nihao","word":"你好"}),
        ].into_iter().enumerate() {
            let frame=serde_json::json!({"version":1,"request":(i+1).to_string(),"command":command});
            let response=ime_actor_dispatch_json(h,&frame.to_string());
            if i>0 {assert!(response.contains("privacy_denied"),"{response}");}
        }
        assert_eq!(ime_actor_destroy(h), "{\"ok\":true}");
    }
    #[test]
    fn native_concurrent_instances_keep_distinct_sessions_and_reject_bad_configs() {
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
                    h
                })
            })
            .collect();
        let ids: std::collections::BTreeSet<_> =
            workers.into_iter().map(|t| t.join().unwrap()).collect();
        assert_eq!(ids.len(), 4);
        assert!(ime_actor_create(r#"{"dataset":"0","replica":"1"}"#).contains("invalid_config"));
    }
    // Uses the preview host executor. This does not exercise an Android JNI VM
    // or Harmony NAPI on a device.
    #[test]
    fn query_native_candidates_json_roundtrip_rejects_stale_revision() {
        use std::io::Write;
        let directory = std::env::temp_dir().join(format!(
            "openless-ime-actor-olx-{}-{}",
            std::process::id(),
            std::thread::current().name().unwrap_or("test")
        ));
        std::fs::create_dir_all(&directory).unwrap();
        std::fs::write(&directory.join("zh.tsv"), "nihao\t你好\t1\nni\t你\t1\n").unwrap();
        std::fs::write(&directory.join("en.tsv"), "hello\t1\n").unwrap();
        // Current OLX1 format: magic, kind, row count, offsets, pool length, sorted rows.
        // Keys must be lowercase ASCII pinyin, including the unspaced nihao entry.
        let rows = [("ni", "你", 300u32), ("nihao", "你好", 900u32)];
        let mut pack = b"OLX1".to_vec();
        pack.push(0); // Pinyin
        pack.extend((rows.len() as u32).to_le_bytes());
        let mut pool = Vec::new();
        let mut offsets = Vec::with_capacity(rows.len() + 1);
        for (key, word, frequency) in rows {
            offsets.push(pool.len() as u32);
            pool.extend(key.as_bytes());
            pool.push(0);
            pool.extend(frequency.to_le_bytes());
            pool.extend(word.as_bytes());
        }
        for offset in offsets {
            pack.extend(offset.to_le_bytes());
        }
        pack.extend((pool.len() as u32).to_le_bytes());
        pack.extend(pool);
        std::fs::File::create(directory.join("base.olx"))
            .unwrap()
            .write_all(&pack)
            .unwrap();
        let config = serde_json::json!({"dataset":"93","replica":"94","asset_dir":&directory});
        let actors = NativeImeActors::new(1).unwrap();
        let created: serde_json::Value =
            serde_json::from_str(&actors.create(&config.to_string())).unwrap();
        assert_eq!(created["ok"], true, "{created}");
        let h = created["handle"].as_str().unwrap();
        let dispatch = |request: u64, command: serde_json::Value| {
            let frame =
                serde_json::json!({"version":1,"request":request.to_string(),"command":command});
            let outer: serde_json::Value =
                serde_json::from_str(&actors.dispatch(h, &frame.to_string())).unwrap();
            assert_eq!(outer["ok"], true, "{outer}");
            let response: serde_json::Value =
                serde_json::from_str(outer["response"].as_str().unwrap()).unwrap();
            assert_eq!(response["request"], request.to_string());
            response
        };
        let state = |response: &serde_json::Value| {
            response["events"]
                .as_array()
                .unwrap()
                .iter()
                .find(|event| event["event"] == "state")
                .unwrap()
                .clone()
        };
        let entered = dispatch(
            1,
            serde_json::json!({"command":"enter_editor","editor":"1","field":"normal","allow_learning":true,"target":"uncertain"}),
        );
        let entered_state = state(&entered);
        assert_eq!(entered_state["scope"]["session"], h);
        let refreshed = dispatch(
            2,
            serde_json::json!({"command":"refresh_context","document_revision":"1","selection":{"start":0,"end":0},"composition":"nihao","before":"","after":""}),
        );
        let refreshed_state = state(&refreshed);
        let scope = refreshed_state["scope"].clone();
        let revision = refreshed_state["snapshot"]["revision"].as_str().unwrap();
        assert_eq!(scope["session"], entered_state["scope"]["session"]);
        let queried = dispatch(
            3,
            serde_json::json!({"command":"query_native_candidates","scope":scope,"revision":revision}),
        );
        assert!(
            queried["events"]
                .as_array()
                .unwrap()
                .iter()
                .all(|event| event["event"] != "rejected"),
            "{queried}"
        );
        let queried_state = state(&queried);
        assert_eq!(queried_state["scope"], scope);
        assert_eq!(queried_state["snapshot"]["raw"]["text"], "nihao");
        assert_eq!(queried_state["snapshot"]["raw"]["consume_end"], 5);
        let candidates = queried_state["snapshot"]["candidates"].as_array().unwrap();
        assert_eq!(
            candidates.iter().map(|candidate| candidate["text"].as_str().unwrap()).collect::<Vec<_>>(),
            ["你好", "你"],
            "{queried}"
        );
        assert_eq!(queried_state["snapshot"]["preferred"], candidates[0]["id"]);
        let refreshed = dispatch(
            4,
            serde_json::json!({"command":"refresh_context","document_revision":"2","selection":{"start":0,"end":0},"composition":"nihao","before":"","after":""}),
        );
        let current_state = state(&refreshed);
        assert_ne!(current_state["snapshot"]["revision"], revision);
        let rejected = dispatch(
            5,
            serde_json::json!({"command":"query_native_candidates","scope":current_state["scope"],"revision":revision}),
        );
        assert!(
            rejected["events"]
                .as_array()
                .unwrap()
                .iter()
                .any(|event| event["event"] == "rejected" && event["code"] == "stale_revision"),
            "{rejected}"
        );
        assert_eq!(state(&rejected), current_state);
        let destroyed: serde_json::Value = serde_json::from_str(&actors.destroy(h)).unwrap();
        assert_eq!(destroyed["ok"], true);
        std::fs::remove_dir_all(directory).unwrap();
    }
    #[test]
    fn advanced_backend_protocol_is_forwarded_without_new_jni_entrypoints() {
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
    fn native_entry_lifecycle_json_and_privacy() {
        let value: serde_json::Value =
            serde_json::from_str(&ime_actor_create(r#"{"dataset":"71","replica":"72"}"#)).unwrap();
        let h = value["handle"].as_str().unwrap();
        let response = ime_actor_dispatch_json(
            h,
            r#"{"version":1,"request":"1","command":{"command":"enter_editor","editor":"1","field":"unknown","allow_learning":true,"target":"uncertain"}}"#,
        );
        assert!(response.contains("state"));
        assert!(ime_actor_dispatch_json(
            h,
            r#"{"version":1,"request":"2","command":{"command":"rejection_stats"}}"#
        )
        .contains("privacy_denied"));
        assert_eq!(ime_actor_destroy(h), "{\"ok\":true}");
        assert!(ime_actor_dispatch_json(h, "{}").contains("destroyed"));
    }
}
