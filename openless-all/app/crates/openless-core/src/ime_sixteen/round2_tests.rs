use super::runtime::*;
use serde_json::{json, Value};
fn invoke(op: &str, h: &str, p: Value) -> Value {
    serde_json::from_str(&call(op, h, &p.to_string())).unwrap()
}
fn create(generation: u64) -> String {
    invoke(
        "speech_create",
        "",
        json!({"enabled":true,"generation":generation}),
    )["handle"]
        .as_str()
        .unwrap()
        .into()
}
#[test]
fn draft_admission_never_grants_old_writer_or_new_effect() {
    let h = create(701);
    for op in [
        "speech_lease_acquire",
        "speech_lease_plan",
        "speech_lease_ack",
    ] {
        assert_eq!(invoke(op, &h, json!({}))["error"], "draft_only");
    }
    let frame = invoke("speech_final", &h, json!({"text":"draft"}));
    assert_eq!(frame["writer"], "draft_only");
    assert!(frame.get("effect").is_none());
    invoke("speech_claim", &h, json!({}));
    assert_eq!(invoke("speech_claim", &h, json!({}))["ok"], false);
    invoke("speech_revoke", &h, json!({}));
    let late = invoke("speech_result", &h, json!({"text":"late"}));
    assert_eq!(late["text"], "draft");
    assert_eq!(late["revoked"], true);
    assert_eq!(invoke("speech_claim", &h, json!({}))["ok"], false);
    invoke("speech_destroy", &h, json!({}));
}
#[test]
fn wrong_stamp_and_unknown_retry_commands_do_not_publish() {
    let h = create(702);
    invoke("speech_partial", &h, json!({"text":"original"}));
    let stale = invoke(
        "speech_create",
        "",
        json!({"enabled":true,"generation":702}),
    );
    let stamp = stale["stamp"].clone();
    assert!(stamp["session"].as_u64().unwrap() < (1u64 << 53));
    assert!(stamp["capture_epoch"].as_u64().unwrap() < (1u64 << 53));
    // Even a different recording in the SAME editor generation cannot publish here.
    invoke(
        "speech_destroy",
        stale["handle"].as_str().unwrap(),
        json!({}),
    );
    let frame = invoke(
        "speech_event",
        &h,
        json!({"stamp":stamp,"event":{"event":"user_edit","data":"wrong editor"}}),
    );
    assert_eq!(frame["text"], "original");
    for op in ["speech_confirm", "speech_begin_effect", "speech_retry"] {
        assert_eq!(invoke(op, &h, json!({}))["ok"], false);
    }
    invoke("speech_destroy", &h, json!({}));
}
#[test]
fn accepted_pcm_is_scoped_and_unaligned_provider_keeps_explicit_gap() {
    let h = create(703);
    let session = crate::SessionId::new();
    invoke("speech_bind", &h, json!({"session":session}));
    accepted_pcm(crate::SessionId::new(), 32000);
    assert!(invoke("speech_poll", &h, json!({}))["gaps"]
        .as_array()
        .unwrap()
        .is_empty());
    accepted_pcm(session, 32000);
    let frame = invoke("speech_final", &h, json!({"text":"no timestamps"}));
    assert_eq!(frame["coverage_known"], false);
    assert_eq!(frame["gaps"], json!([{"start":0,"end":16000}]));
    assert!(!frame["cleanup"].as_array().unwrap().is_empty());
    invoke("speech_destroy", &h, json!({}));
}
