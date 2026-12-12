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
fn draft_only_rejects_hidden_legacy_nbest_even_after_provider_completion() {
    let h = create(704);
    invoke(
        "speech_final",
        &h,
        json!({"text":"北京北京","words":[{
            "start":2,"end":4,"original":"北京","alternatives":["背景","北平市"]
        }]}),
    );
    assert_eq!(invoke("speech_claim", &h, json!({}))["ok"], true);
    let frame = invoke("speech_result", &h, json!({"text":null}));
    assert_eq!(frame["words"], json!([]));
    assert_eq!(frame["settled"], true);
    // Null polish settles legacy revision 1 at revision 2. Try both, plus the public
    // revision: rejection must be policy, not an incidental stale-revision failure.
    for revision in [json!("1"), json!("2"), frame["revision"].clone()] {
        assert_eq!(
            invoke(
                "speech_nbest_choose",
                &h,
                json!({"revision":revision,"word":0,"alternative":2,"preview_only":true}),
            )["error"],
            "draft_only"
        );
    }
    assert_eq!(
        invoke("speech_nbest_finish", &h, json!({}))["error"],
        "draft_only"
    );
    let after = invoke("speech_poll", &h, json!({}));
    assert_eq!(after["text"], "北京北京");
    assert_eq!(after["revision"], frame["revision"]);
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
fn provider_segments_keep_internal_gaps_and_bound_pcm_recovery() {
    let h = create(705);
    let session = crate::SessionId::new();
    invoke("speech_bind", &h, json!({"session":session}));
    capture_pcm(session, &vec![7; 256004]);
    assert!(replay_pcm(session, 1, 0..2).is_none());
    assert!(replay_pcm(session, 2, 2..3).is_none());
    assert_eq!(replay_pcm(session, 1, 2..3), Some(vec![7, 7]));
    provider_coverage(
        session,
        crate::ports::TranscriptCoverage {
            source: "test".into(),
            ranges: vec![2..10, 15..128002],
        },
    );
    let frame = invoke("speech_final", &h, json!({"text":"test"}));
    assert_eq!(frame["coverage_known"], true);
    assert_eq!(
        frame["gaps"],
        json!([{"start":0,"end":2},{"start":10,"end":15}])
    );
    invoke("speech_destroy", &h, json!({}));
    assert!(replay_pcm(session, 1, 2..3).is_none());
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
