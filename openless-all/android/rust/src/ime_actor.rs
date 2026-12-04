//! Opt-in IME actor JNI surface. Never touches the legacy nativeImeCommand path.
use jni::{
    objects::{JClass, JString},
    sys::jstring,
    JNIEnv,
};
use openless_core::ime_actor_registry::NativeImeActors;
use std::sync::OnceLock;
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
#[cfg(test)]
mod tests {
    use super::*;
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
