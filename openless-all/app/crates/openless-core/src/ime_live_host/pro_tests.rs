use super::*;
use serde_json::{json, Value};
struct Fixture {
    live: LiveActors,
    h: String,
    r: u64,
}
impl Fixture {
    fn new(config: Value) -> Self {
        let live = LiveActors::new();
        let created: Value =
            serde_json::from_str(&live.call("create", "", r#"{"dataset":"1","replica":"auto"}"#))
                .unwrap();
        let mut f = Self {
            live,
            h: created["handle"].as_str().unwrap().into(),
            r: 0,
        };
        f.state("", 0, 1);
        f.send(json!({"command":"enter_editor","editor":"1","field":"normal","allow_learning":true,"target":"verified"}));
        f.refresh("", 0, 1);
        assert!(!rejected(
            &f.send(json!({"command":"configure_pro","config":config}))
        ));
        f
    }
    fn state(&self, doc: &str, caret: u32, revision: u32) {
        let state = json!({"editor":"1","document_revision":revision.to_string(),"selection":{"start":caret,"end":caret},"field":"normal","verified":true,"composing_region":false,"document":doc});
        assert!(self
            .live
            .call("state", &self.h, &state.to_string())
            .contains("true"));
    }
    fn send(&mut self, command: Value) -> Value {
        self.send_operation("dispatch", command)
    }
    fn send_operation(&mut self, operation: &str, command: Value) -> Value {
        self.r += 1;
        let out: Value = serde_json::from_str(&self.live.call(
            operation,
            &self.h,
            &json!({"version":1,"request":self.r.to_string(),"command":command}).to_string(),
        ))
        .unwrap();
        serde_json::from_str(out["response"].as_str().unwrap()).unwrap()
    }
    fn refresh(&mut self, raw: &str, caret: u32, rev: u32) -> Value {
        self.send(json!({"command":"refresh_context","document_revision":rev.to_string(),"selection":{"start":caret,"end":caret},"composition":raw,"before":"","after":""}))
    }
    fn plan(&mut self, raw: &str) -> Value {
        let state = self.refresh(raw, 0, 1);
        let scope = event(&state, "state")["scope"].clone();
        let r = self.send(json!({"command":"plan_host_candidates","scope":scope,"input":raw,"english":false}));
        assert!(!rejected(&r));
        {
            let mut plan = event(&r, "pro_planned").clone();
            plan["scope"] = event(&r, "state")["scope"].clone();
            plan
        }
    }
    fn publish(&mut self, plan: &Value, results: Value) -> Value {
        self.send(json!({"command":"publish_pro","ticket":plan["ticket"],"results":results,"clock":{"year":2026,"month":12,"day":5,"hour":9,"minute":7}}))
    }
    fn grant(&self) -> Value {
        serde_json::from_str::<Value>(&self.live.call("take", &self.h, "")).unwrap()["write"]
            .clone()
    }
}
fn event<'a>(r: &'a Value, name: &str) -> &'a Value {
    r["events"]
        .as_array()
        .unwrap()
        .iter()
        .find(|e| e["event"] == name)
        .unwrap()
}
fn rejected(r: &Value) -> bool {
    r["events"]
        .as_array()
        .unwrap()
        .iter()
        .any(|e| e["event"] == "rejected")
}
#[test]
fn context_lexicon_native_routes_rerank_then_revoke_existing_press() {
    let mut f = Fixture::new(json!({}));
    assert!(!rejected(&f.send_operation(
        "update_context_dictionary",
        json!({
            "command":"update_context_dictionary", "entries":[{"id":"x","phrase":"欧阳"}]
        })
    )));
    assert!(!rejected(&f.send_operation(
        "update_contacts_context",
        json!({
            "command":"update_contacts_context", "entries":[
                {"name":{"text":"欧阳","readings":["ou'yang"]}},
                {"name":{"text":"区阳","readings":["ou'yang"]}}
            ]
        })
    )));
    let current = std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .unwrap()
        .as_secs();
    assert!(!rejected(&f.send_operation("update_calendar_context", json!({
        "command":"update_calendar_context", "entries":[{"title":{"text":"欧阳","readings":["ou'yang"]},"starts_at_unix_secs":current}]
    }))));
    let plan = f.plan("ouyang");
    let mut results = vec![json!([]); plan["queries"].as_array().unwrap().len()];
    results[0] = json!(["偶样", "欧阳"]);
    let result = f.publish(&plan, json!(results));
    let snapshot = &event(&result, "state")["snapshot"];
    assert_eq!(
        snapshot["candidates"]
            .as_array()
            .unwrap()
            .iter()
            .map(|r| r["text"].as_str().unwrap())
            .collect::<Vec<_>>(),
        ["欧阳", "区阳", "偶样"]
    );
    let matched = &event(&result, "lexicon_matches")["matches"];
    assert_eq!(
        matched[0]["sources"],
        json!(["dictionary", "contacts", "calendar"])
    );
    let exported = f.send_operation(
        "export_voice_hotwords",
        json!({"command":"export_voice_hotwords","budget":{"max_words":1,"max_bytes":6}}),
    );
    assert_eq!(exported["events"].as_array().unwrap().len(), 1);
    let words = &event(&exported, "voice_hotwords")["hotwords"];
    assert_eq!(words.as_array().unwrap().len(), 1);
    assert_eq!(words[0]["text"], "欧阳");
    let pressed = f.send(json!({"command":"press","revision":snapshot["revision"],"candidate":snapshot["candidates"][1]["id"]}));
    assert!(!rejected(&pressed));
    let cleared = f.send_operation(
        "clear_external_context",
        json!({"command":"clear_external_context"}),
    );
    let state = &event(&cleared, "state")["snapshot"];
    assert_eq!(state["raw"]["text"], "ouyang");
    assert_eq!(state["candidates"], json!([]));
    assert!(rejected(&f.send(json!({"command":"lock_and_commit","revision":snapshot["revision"],"candidate":snapshot["candidates"][1]["id"],"learning":null}))));
    assert!(f.grant().is_null());
    let exported = f.send_operation(
        "export_voice_hotwords",
        json!({"command":"export_voice_hotwords","budget":{"max_words":10,"max_bytes":1024}}),
    );
    assert_eq!(
        event(&exported, "voice_hotwords")["hotwords"][0]["sources"],
        json!(["dictionary"])
    );
}

#[test]
fn context_lexicon_sensitive_native_scenes_export_no_names() {
    let mut f = Fixture::new(json!({}));
    f.send(json!({"command":"update_contacts_context","entries":[{"name":{"text":"欧阳","readings":["ou'yang"]}}]}));
    // The physical field can change before the actor receives EnterEditor. Do not rely
    // solely on the last actor-owned field for the native voice export route.
    f.live.call("state", &f.h, &json!({"editor":"1","document_revision":"1","selection":{"start":0,"end":0},"field":"password","verified":true,"composing_region":false,"document":""}).to_string());
    let export =
        json!({"command":"export_voice_hotwords","budget":{"max_words":10,"max_bytes":1024}});
    let denied = f.send(export.clone());
    assert!(rejected(&denied));
    assert!(!denied.to_string().contains("欧阳"));
    f.state("", 0, 1);
    for scene in ["password", "otp", "payment"] {
        f.send(json!({"command":"enter_editor","editor":"1","field":"normal","allow_learning":true,"target":"verified"}));
        f.send(json!({"command":"configure_scene","scene":scene}));
        let state = f.refresh("oy", 0, 1);
        let plan = f.send(json!({"command":"plan_pro","scope":event(&state, "state")["scope"],"input":"oy","english":false}));
        assert!(rejected(&plan));
        assert_eq!(
            event(&f.send(export.clone()), "voice_hotwords")["hotwords"],
            json!([])
        );
    }
}

#[test]
fn wubi_table_codes_are_opaque_and_require_explicit_transaction() {
    for scheme in ["wubi86", "wubi98"] {
        let mut f = Fixture::new(json!({"scheme":scheme,"fuzzy":1023,"t9":true}));
        let plan = f.plan("wqiy");
        assert_eq!(plan["queries"], json!(["wqiy"]));
        assert_eq!(plan["syllables"], json!([]));
        let result = f.publish(&plan, json!([["你"]]));
        let snapshot = &event(&result, "state")["snapshot"];
        let row = &snapshot["candidates"][0];
        assert_eq!(row["text"], "你");
        assert!(f.grant().is_null(), "four keys may only preview");
        assert!(!rejected(&f.send(json!({"command":"lock_and_commit","revision":snapshot["revision"],"candidate":row["id"],"learning":null}))));
        let grant = f.grant();
        assert_eq!(grant["text"], "你");
        assert_eq!(grant["consume_end"], 4);
        for raw in ["1234", "ni'", ";", "你"] {
            let mut invalid = Fixture::new(json!({"scheme":scheme}));
            assert_eq!(invalid.plan(raw)["queries"], json!([]));
            assert!(invalid.grant().is_null());
        }
        // A continuous multi-word run stays one opaque query; Core never
        // truncates the composition at the first four keys.
        let mut run = Fixture::new(json!({"scheme":scheme,"t9":true}));
        assert_eq!(run.plan("wqiykhlg")["queries"], json!(["wqiykhlg"]));
        assert!(run.grant().is_null());
    }
}
fn translation_plan(f: &mut Fixture, raw: &str) -> Value {
    let state = f.refresh(raw, 0, 1);
    let scope = event(&state, "state")["scope"].clone();
    let result =
        f.send(json!({"command":"plan_translation","scope":scope,"source":"zh","target":"en"}));
    event(&result, "translation_queued")["ticket"].clone()
}
#[test]
fn fifteen_translation_debounce_versions_failure_cancel_privacy_and_real_write_undo() {
    let mut f = Fixture::new(json!({"translation":true}));
    let old = translation_plan(&mut f, "你好");
    assert!(rejected(
        &f.send(json!({"command":"claim_translation","ticket":old}))
    ));
    let current = translation_plan(&mut f, "谢谢");
    std::thread::sleep(std::time::Duration::from_millis(365));
    assert!(rejected(
        &f.send(json!({"command":"claim_translation","ticket":old}))
    ));
    let claimed = f.send(json!({"command":"claim_translation","ticket":current}));
    assert_eq!(
        event(&claimed, "translation_work")["request"]["text"],
        "谢谢"
    );
    assert!(rejected(
        &f.send(json!({"command":"claim_translation","ticket":current}))
    ));
    f.send(json!({"command":"publish_translation","ticket":current,"text":null}));
    assert!(f.grant().is_null());
    assert_eq!(
        event(&f.send(json!({"command":"cancel_translation"})), "state")["snapshot"]["raw"]["text"],
        "谢谢"
    );
    let ticket = translation_plan(&mut f, "你好");
    std::thread::sleep(std::time::Duration::from_millis(365));
    f.send(json!({"command":"claim_translation","ticket":ticket}));
    let preview = f.send(json!({"command":"publish_translation","ticket":ticket,"text":"hello"}));
    assert_eq!(event(&preview, "translation_preview")["text"], "hello");
    assert!(f.grant().is_null());
    f.send(json!({"command":"commit_translation","ticket":ticket}));
    let g = f.grant();
    assert_eq!(g["text"], "hello");
    assert_eq!(g["consume_end"], 2);
    assert!(rejected(
        &f.send(json!({"command":"commit_translation","ticket":ticket}))
    ));
    assert_eq!(
        f.live.call(
            "claim",
            &f.h,
            &json!({"token":g["token"],"state":g["expected"],"grant":g}).to_string()
        ),
        ok()
    );
    f.state("hello", 5, 2);
    f.send(json!({"command":"ack_host_write","token":g["token"],"outcome":"applied"}));
    f.send(json!({"command":"arm_undo_commit","token":g["token"],"document_revision":"2","selection":{"start":5,"end":5},"replaced_text":""}));
    f.send(json!({"command":"smart_backspace"}));
    let u = f.grant();
    assert_eq!(u["kind"], "undo");
    f.state("", 0, 3);
    f.send(json!({"command":"ack_host_write","token":u["token"],"outcome":"applied"}));
    let restored=f.send(json!({"command":"restore_undo_editing","document_revision":"3","selection":{"start":0,"end":0},"before":"","after":""}));
    assert_eq!(event(&restored, "state")["snapshot"]["raw"]["text"], "你好");
    let mut f = Fixture::new(json!({"translation":true}));
    let ticket = translation_plan(&mut f, "你好");
    f.refresh("新", 0, 1);
    assert!(rejected(&f.send(
        json!({"command":"publish_translation","ticket":ticket,"text":"late"})
    )));
    let private = json!({"editor":"1","document_revision":"2","selection":{"start":0,"end":0},"field":"password","verified":true,"composing_region":false,"document":"secret"});
    f.live.call("state", &f.h, &private.to_string());
    assert!(rejected(
        &f.send(json!({"command":"claim_translation","ticket":ticket}))
    ));
    assert!(f.grant().is_null());
}
#[test]
fn fifteen_local_provider_route_claim_is_one_shot_and_cannot_run_arbitrary_commands() {
    let mut f = Fixture::new(json!({"translation":true}));
    let ticket = translation_plan(&mut f, "你好");
    std::thread::sleep(std::time::Duration::from_millis(365));
    f.r += 1;
    let frame=json!({"version":1,"request":f.r.to_string(),"command":{"command":"claim_translation","ticket":ticket}}).to_string();
    let r: Value = serde_json::from_str(&f.live.call("translate_local", &f.h, &frame)).unwrap();
    assert_eq!(r["text"], "hello");
    assert!(f.live.translation_work(&f.h, &frame).is_err());
    f.r += 1;
    let malicious =
        json!({"version":1,"request":f.r.to_string(),"command":{"command":"cancel"}}).to_string();
    assert!(f.live.translation_work(&f.h, &malicious).is_err());
    assert_eq!(
        event(&f.send(json!({"command":"cancel_translation"})), "state")["snapshot"]["raw"]["text"],
        "你好"
    );
}
#[test]
fn fifteen_handwriting_geometry_external_ticket_budget_stale_and_transaction_undo() {
    let mut f = Fixture::new(json!({"handwriting":true}));
    let state = f.refresh("", 0, 1);
    let scope = event(&state, "state")["scope"].clone();
    let ink = json!({"strokes":[[{"x":0.1,"y":0.5},{"x":0.9,"y":0.5}]]});
    let r =
        f.send(json!({"command":"recognize_handwriting","scope":scope,"ink":ink,"external":false}));
    assert!(!rejected(&r));
    let s = &event(&r, "state")["snapshot"];
    assert_eq!(s["candidates"][0]["text"], "一");
    f.send(json!({"command":"lock_and_commit","revision":s["revision"],"candidate":"1","learning":null}));
    let g = f.grant();
    assert_eq!(g["text"], "一");
    assert_eq!(
        f.live.call(
            "claim",
            &f.h,
            &json!({"token":g["token"],"state":g["expected"],"grant":g}).to_string()
        ),
        ok()
    );
    f.state("一", 1, 2);
    f.send(json!({"command":"ack_host_write","token":g["token"],"outcome":"applied"}));
    f.send(json!({"command":"arm_undo_commit","token":g["token"],"document_revision":"2","selection":{"start":1,"end":1},"replaced_text":""}));
    f.send(json!({"command":"smart_backspace"}));
    assert_eq!(f.grant()["kind"], "undo");
    let mut f = Fixture::new(json!({"handwriting":true}));
    let state = f.refresh("", 0, 1);
    let scope = event(&state, "state")["scope"].clone();
    let r =
        f.send(json!({"command":"recognize_handwriting","scope":scope,"ink":ink,"external":true}));
    let p = event(&r, "handwriting_planned");
    assert_eq!(p["request"]["protocol"], 1);
    assert_eq!(
        p["request"]["ink"]["strokes"][0].as_array().unwrap().len(),
        16
    );
    let ticket = p["ticket"].clone();
    assert!(rejected(&f.send(json!({"command":"publish_handwriting","ticket":ticket,"candidates":[{"text":"坏","confidence":2.0}]}))));
    let r=f.send(json!({"command":"publish_handwriting","ticket":ticket,"candidates":[{"text":"好","confidence":0.9}]}));
    assert_eq!(
        event(&r, "state")["snapshot"]["candidates"][0]["text"],
        "好"
    );
    f.send(json!({"command":"clear_handwriting"}));
    assert!(rejected(&f.send(json!({"command":"publish_handwriting","ticket":ticket,"candidates":[{"text":"迟","confidence":0.9}]}))));
    assert!(f.grant().is_null());
    let state = f.refresh("pinyin", 0, 1);
    let scope = event(&state, "state")["scope"].clone();
    assert!(rejected(&f.send(
        json!({"command":"recognize_handwriting","scope":scope,"ink":ink,"external":false})
    )));
    assert_eq!(
        event(&f.send(json!({"command":"cancel_translation"})), "state")["snapshot"]["raw"]["text"],
        "pinyin"
    );
}
#[test]
fn fourteen_t9_lock_script_and_original_learning() {
    let mut f = Fixture::new(json!({"t9":true,"traditional":true}));
    let p = f.plan("64426");
    assert!(p["syllables"].as_array().unwrap().contains(&json!("ni")));
    assert!(!rejected(&f.send(
        json!({"command":"select_t9","scope":p["scope"],"input":"64426","prefix":"ni"})
    )));
    let p = f.plan("64426");
    assert!(p["queries"].as_array().unwrap().contains(&json!("ni'hao")));
    assert!(p["queries"]
        .as_array()
        .unwrap()
        .iter()
        .all(|q| q.as_str().unwrap().starts_with("ni'")));
    f.send(json!({"command":"cancel"}));
    let unlocked = f.plan("64426");
    assert!(unlocked["queries"]
        .as_array()
        .unwrap()
        .iter()
        .any(|q| q.as_str().unwrap().starts_with("mi'")));
    f.send(json!({"command":"select_t9","scope":unlocked["scope"],"input":"64426","prefix":"ni"}));
    let p = f.plan("64426");
    let rows: Vec<_> = p["queries"]
        .as_array()
        .unwrap()
        .iter()
        .map(|_| json!(["汉语"]))
        .collect();
    let out = f.publish(&p, json!(rows));
    let s = &event(&out, "state")["snapshot"];
    assert_eq!(s["candidates"][0]["text"], "漢語");
    assert_eq!(s["candidates"][0]["consume_end"], 5);
    f.send(json!({"command":"lock_and_commit","revision":s["revision"],"candidate":"1","learning":{"kind":"frequent_word"}}));
    let g = f.grant();
    assert_eq!(g["text"], "漢語");
    f.state("漢語", 2, 2);
    let ack = f.send(json!({"command":"ack_host_write","token":g["token"],"outcome":"applied"}));
    assert!(!rejected(&ack));
    let exported = f.send(json!({"command":"export_learning"})).to_string();
    assert!(exported.contains("汉语"));
    assert!(!exported.contains("漢語"));
    let mut f = Fixture::new(json!({}));
    let p = f.plan("hanyu");
    f.send(json!({"command":"set_script","traditional":true}));
    assert!(rejected(&f.publish(&p, json!([["汉语"]]))));
    let p = f.plan("hanyu");
    let out = f.publish(&p, json!([["汉语"]]));
    assert_eq!(
        event(&out, "state")["snapshot"]["candidates"][0]["text"],
        "漢語"
    );
    f.send(json!({"command":"set_script","traditional":false}));
    let p = f.plan("hanyu");
    let out = f.publish(&p, json!([["漢語"]]));
    assert_eq!(
        event(&out, "state")["snapshot"]["candidates"][0]["text"],
        "汉语"
    );
}
#[test]
fn fourteen_clipboard_management_transaction_and_privacy() {
    let mut f = Fixture::new(json!({"clipboard":true}));
    assert!(rejected(&f.send(
        json!({"command":"clipboard_add","text":"secret","sensitive":true})
    )));
    let a = f.send(json!({"command":"clipboard_add","text":"hello🙂","sensitive":false}));
    let id = event(&a, "clipboard_history")["rows"][0]["id"]
        .as_u64()
        .unwrap()
        .to_string();
    let a = f.send(json!({"command":"clipboard_add","text":"hello🙂","sensitive":false}));
    assert_eq!(
        event(&a, "clipboard_history")["rows"]
            .as_array()
            .unwrap()
            .len(),
        1
    );
    let a = f.send(json!({"command":"clipboard_pin","id":id,"pinned":true}));
    assert_eq!(event(&a, "clipboard_history")["rows"][0]["pinned"], true);
    assert!(!rejected(
        &f.send(json!({"command":"clipboard_paste","id":id}))
    ));
    let g = f.grant();
    assert_eq!(g["kind"], "suggestion");
    assert_eq!(g["text"], "hello🙂");
    assert!(rejected(
        &f.send(json!({"command":"clipboard_paste","id":id}))
    ));
    f.state("hello🙂", 6, 2);
    f.send(json!({"command":"ack_host_write","token":g["token"],"outcome":"applied"}));
    f.refresh("", 6, 2);
    assert!(!rejected(
        &f.send(json!({"command":"clipboard_delete","id":id}))
    ));
    assert!(rejected(
        &f.send(json!({"command":"clipboard_paste","id":id}))
    ));
    let a = f.send(json!({"command":"clipboard_clear"}));
    assert!(event(&a, "clipboard_history")["rows"]
        .as_array()
        .unwrap()
        .is_empty());
    let private = json!({"editor":"1","document_revision":"3","selection":{"start":0,"end":0},"field":"password","verified":true,"composing_region":false,"document":"secret"});
    f.live.call("state", &f.h, &private.to_string());
    assert!(rejected(&f.send(json!({"command":"clipboard_list"}))));
    assert!(rejected(&f.send(
        json!({"command":"clipboard_add","text":"secret","sensitive":false})
    )));
    let mut disabled = Fixture::new(json!({}));
    assert!(rejected(
        &disabled.send(json!({"command":"clipboard_list"}))
    ));
}
#[test]
fn dual_code_consumes_original_keys_learns_and_undo_restores_original_draft() {
    for (scheme, raw) in [
        ("flypy", "nihc"),
        ("natural", "nihk"),
        ("microsoft", "nihk"),
        ("sogou", "nihk"),
    ] {
        let mut f = Fixture::new(json!({"scheme":scheme,"emoji":true}));
        let plan = f.plan(raw);
        let results: Vec<Value> = plan["queries"]
            .as_array()
            .unwrap()
            .iter()
            .map(|q| {
                if q == "ni'hao" {
                    json!(["你好"])
                } else {
                    json!([])
                }
            })
            .collect();
        let out = f.publish(&plan, json!(results));
        assert!(!rejected(&out));
        let snapshot = &event(&out, "state")["snapshot"];
        assert_eq!(snapshot["candidates"][0]["text"], "你好");
        assert_eq!(snapshot["candidates"][1]["text"], "👋");
        assert_eq!(snapshot["candidates"][0]["consume_end"], 4);
        let revision = snapshot["revision"].clone();
        f.send(json!({"command":"lock_and_commit","revision":revision,"candidate":"1","learning":{"kind":"frequent_word"}}));
        let grant = f.grant();
        assert_eq!(grant["text"], "你好");
        assert_eq!(grant["consume_end"], 4);
        assert_eq!(
            f.live.call(
                "claim",
                &f.h,
                &json!({"token":grant["token"],"state":grant["expected"],"grant":grant})
                    .to_string()
            ),
            ok()
        );
        f.state("你好", 2, 2);
        let ack =
            f.send(json!({"command":"ack_host_write","token":grant["token"],"outcome":"applied"}));
        assert_eq!(event(&ack, "acked")["consumed"], json!({"start":0,"end":4}));
        assert!(ack["events"]
            .as_array()
            .unwrap()
            .iter()
            .any(|e| e["event"] == "learned"));
        let arm=f.send(json!({"command":"arm_undo_commit","token":grant["token"],"document_revision":"2","selection":{"start":2,"end":2},"replaced_text":""}));
        assert!(!rejected(&arm));
        let undo = f.send(json!({"command":"smart_backspace"}));
        assert!(!rejected(&undo));
        let u = f.grant();
        assert_eq!(u["kind"], "undo");
        assert_eq!(u["expected_inserted"], "你好");
        f.state("", 0, 3);
        f.send(json!({"command":"ack_host_write","token":u["token"],"outcome":"applied"}));
        let restored=f.send(json!({"command":"restore_undo_editing","document_revision":"3","selection":{"start":0,"end":0},"before":"","after":""}));
        assert_eq!(event(&restored, "state")["snapshot"]["raw"]["text"], raw);
    }
}
#[test]
fn primary_exposure_is_stable_when_optional_recall_arrives() {
    let mut f = Fixture::new(json!({"fuzzy":1,"penalty":800}));
    let plan = f.plan("zong");
    let primary = f.send(json!({"command":"publish_primary","ticket":plan["ticket"],"results":[["总","宗"]],"clock":{"year":2026,"month":12,"day":5,"hour":9,"minute":7}}));
    let before = event(&primary, "state")["snapshot"]["candidates"]
        .as_array()
        .unwrap();
    assert_eq!(before.len(), 2);
    let out = f.publish(&plan, json!([["总", "宗"], ["中"]]));
    let after = event(&out, "state")["snapshot"]["candidates"]
        .as_array()
        .unwrap();
    assert_eq!(&after[..2], before);
    assert_eq!(after[2]["text"], "中");
    let revision = &event(&primary, "state")["snapshot"]["revision"];
    assert_eq!(&event(&out, "state")["snapshot"]["revision"], revision);
    assert!(rejected(&f.publish(&plan, json!([[], []]))));
    let tap = f.send(json!({"command":"lock_and_commit","revision":revision,"candidate":before[1]["id"],"learning":null}));
    assert!(!rejected(&tap));
    assert_eq!(f.grant()["text"], before[1]["text"]);
}
#[test]
fn fuzzy_penalty_exact_priority_and_config_gate() {
    for (penalty, fuzzy_present) in [(800, true), (5000, false)] {
        let mut f = Fixture::new(json!({"fuzzy":1,"penalty":penalty,"emoji":true}));
        let plan = f.plan("zong");
        assert_eq!(plan["queries"], json!(["zong", "zhong"]));
        let out = f.publish(&plan, json!([["总"], ["中"]]));
        let s = &event(&out, "state")["snapshot"];
        assert_eq!(s["candidates"][0]["text"], "总");
        assert_eq!(
            s["candidates"]
                .as_array()
                .unwrap()
                .iter()
                .any(|c| c["text"] == "中"),
            fuzzy_present
        );
        assert!(rejected(&f.send(
            json!({"command":"configure_pro","config":{"scheme":"flypy"}})
        )));
    }
}
#[test]
fn snippets_and_dates_are_real_candidates_and_emoji_does_not_displace_raw() {
    let mut f = Fixture::new(
        json!({"templates":true,"emoji":true,"snippets":[{"trigger":"addr","template":"地址 {date} {time}"}]}),
    );
    for (raw, label) in [
        ("rq", "2026-12-05"),
        ("sj", "09:07"),
        ("addr", "地址 2026-12-05 09:07"),
    ] {
        let p = f.plan(raw);
        let rows: Vec<Value> = p["queries"]
            .as_array()
            .unwrap()
            .iter()
            .map(|_| json!([]))
            .collect();
        let r = f.publish(&p, json!(rows));
        let s = &event(&r, "state")["snapshot"];
        assert_eq!(s["candidates"][0]["text"], label);
        assert_eq!(s["preferred"], "1");
    }
    let p = f.plan("hello");
    let r = f.publish(&p, json!([[]]));
    let s = &event(&r, "state")["snapshot"];
    assert_eq!(s["preferred"], "0");
    assert_eq!(s["candidates"][0]["text"], "👋");
}
fn ai_plan(f: &mut Fixture, raw: &str, operation: &str) -> Value {
    let state = f.refresh(raw, 0, 1);
    let scope = event(&state, "state")["scope"].clone();
    let r = f.send(json!({"command":"plan_ai","scope":scope,"operation":operation}));
    assert!(!rejected(&r));
    event(&r, "ai_queued")["ticket"].clone()
}
#[test]
fn local_slm_requires_opt_in_and_a_distinct_one_shot_claim() {
    let mut f = Fixture::new(json!({"ai_panel":true}));
    let ticket = ai_plan(&mut f, "draft", "polish");
    assert!(rejected(
        &f.send(json!({"command":"claim_local_slm","ticket":ticket}))
    ));
    assert!(!rejected(&f.send(
        json!({"command":"configure_model_layers","layers":{"l3_slm":true}})
    )));
    let ticket = ai_plan(&mut f, "draft", "polish");
    f.r += 1;
    let frame = json!({"version":1,"request":f.r.to_string(),"command":{"command":"claim_local_slm","ticket":ticket}}).to_string();
    assert!(f.live.ai_work(&f.h, &frame).is_err());
    assert_eq!(f.live.local_slm_work(&f.h, &frame).unwrap().text, "draft");
    assert!(f.live.local_slm_work(&f.h, &frame).is_err());
    assert!(f.grant().is_null());
    assert!(!rejected(
        &f.send(json!({"command":"configure_model_layers","layers":{}}))
    ));
    assert!(rejected(&f.send(
        json!({"command":"publish_ai","ticket":ticket,"text":"late"})
    )));
}
#[test]
fn toggling_local_slm_preserves_an_existing_provider_claim() {
    let mut f = Fixture::new(json!({"ai_panel":true}));
    let ticket = ai_plan(&mut f, "draft", "polish");
    assert!(!rejected(
        &f.send(json!({"command":"claim_ai","ticket":ticket}))
    ));
    for enabled in [true, false] {
        assert!(!rejected(&f.send(
            json!({"command":"configure_model_layers","layers":{"l3_slm":enabled}})
        )));
    }
    assert!(!rejected(&f.send(
        json!({"command":"publish_ai","ticket":ticket,"text":"preview"})
    )));
    assert!(f.grant().is_null());
}
#[test]
fn ai_generation_is_not_write_authority_and_draft_replace_is_denied() {
    for operation in ["ask", "polish", "expand", "outline"] {
        let mut f = Fixture::new(json!({"ai_panel":true}));
        let ticket = ai_plan(&mut f, "本机草稿", operation);
        assert!(f.grant().is_null());
        assert!(rejected(&f.send(
            json!({"command":"apply_ai","ticket":ticket,"action":"insert"})
        )));
        let claim = f.send(json!({"command":"claim_ai","ticket":ticket}));
        assert_eq!(event(&claim, "ai_work")["request"]["text"], "本机草稿");
        assert!(rejected(
            &f.send(json!({"command":"claim_ai","ticket":ticket}))
        ));
        assert!(!rejected(&f.send(
            json!({"command":"publish_ai","ticket":ticket,"text":"生成结果"})
        )));
        assert!(f.grant().is_null());
        assert!(rejected(&f.send(
            json!({"command":"apply_ai","ticket":ticket,"action":"replace"})
        )));
        assert!(!rejected(&f.send(
            json!({"command":"apply_ai","ticket":ticket,"action":"insert"})
        )));
        assert_eq!(f.grant()["text"], "生成结果");
        assert!(rejected(&f.send(
            json!({"command":"apply_ai","ticket":ticket,"action":"insert"})
        )));
    }
}
#[test]
fn ai_selection_insert_preserves_source_replace_overwrites_exact_unicode_span() {
    for (action, text) in [("insert", "源文结果"), ("replace", "结果")] {
        let mut f = Fixture::new(json!({"ai_panel":true}));
        let native = json!({"editor":"1","document_revision":"1","selection":{"start":2,"end":4},"field":"normal","verified":true,"composing_region":false,"document":"前😀源文后"});
        f.live.call("state", &f.h, &native.to_string());
        let state=f.send(json!({"command":"refresh_context","document_revision":"1","selection":{"start":2,"end":4},"composition":"","before":"前😀","after":"后"}));
        let r=f.send(json!({"command":"plan_ai","scope":event(&state,"state")["scope"],"operation":"polish"}));
        let ticket = event(&r, "ai_queued")["ticket"].clone();
        assert_eq!(event(&r, "ai_queued")["source"], "源文");
        f.send(json!({"command":"claim_ai","ticket":ticket}));
        f.send(json!({"command":"publish_ai","ticket":ticket,"text":"结果"}));
        assert!(f.grant().is_null());
        assert!(!rejected(&f.send(
            json!({"command":"apply_ai","ticket":ticket,"action":action})
        )));
        let grant = f.grant();
        assert_eq!(grant["text"], text);
        assert_eq!(grant["replace"], json!({"start":2,"end":4}));
        assert_eq!(
            f.live.call(
                "claim",
                &f.h,
                &json!({"token":grant["token"],"state":native,"grant":grant}).to_string()
            ),
            ok()
        );
        f.state(&format!("前😀{text}后"), 2 + text.chars().count() as u32, 2);
        assert!(!rejected(&f.send(
            json!({"command":"ack_host_write","token":grant["token"],"outcome":"applied"})
        )));
        assert!(rejected(&f.send(
            json!({"command":"apply_ai","ticket":ticket,"action":action})
        )));
        assert!(f.grant().is_null());
    }
}
#[test]
fn ai_disabled_private_stale_cancel_failure_and_provider_route_replay_are_denied() {
    let mut disabled = Fixture::new(json!({}));
    let state = disabled.refresh("draft", 0, 1);
    assert!(rejected(&disabled.send(
        json!({"command":"plan_ai","scope":event(&state,"state")["scope"],"operation":"ask"})
    )));
    for mode in ["revision", "cancel", "failure", "private", "edited"] {
        let mut f = Fixture::new(json!({"ai_panel":true}));
        let ticket = ai_plan(&mut f, "draft", "ask");
        f.r += 1;
        let frame=json!({"version":1,"request":f.r.to_string(),"command":{"command":"claim_ai","ticket":ticket}}).to_string();
        assert_eq!(f.live.ai_work(&f.h, &frame).unwrap().text, "draft");
        assert!(f.live.ai_work(&f.h, &frame).is_err());
        match mode {
            "revision" => f.state("", 0, 2),
            "cancel" => {
                f.send(json!({"command":"cancel_ai"}));
            }
            "failure" => {
                f.send(json!({"command":"publish_ai","ticket":ticket,"text":null}));
            }
            "private" => {
                let state = json!({"editor":"1","document_revision":"2","selection":{"start":0,"end":0},"field":"password","verified":true,"composing_region":false,"document":"secret"});
                f.live.call("state", &f.h, &state.to_string());
            }
            _ => {
                f.refresh("edited", 0, 1);
            }
        }
        assert!(rejected(&f.send(
            json!({"command":"publish_ai","ticket":ticket,"text":"late"})
        )));
        assert!(rejected(&f.send(
            json!({"command":"apply_ai","ticket":ticket,"action":"insert"})
        )));
        assert!(f.grant().is_null());
    }
}
#[test]
fn clipboard_auto_merges_session_and_persistent_with_default_off_ttl_and_no_repeat() {
    let mut f = Fixture::new(json!({"clipboard":true,"clipboard_auto":true}));
    f.send(json!({"command":"clipboard_add","text":"会话条目","sensitive":false}));
    let response=f.send(json!({"command":"recommend_clipboard","persistent":[
        {"text":"会话条目","pinned":false,"age_ms":1},{"text":"持久条目","pinned":true,"age_ms":4_000_000},
        {"text":"过期条目","pinned":false,"age_ms":3_600_000},{"text":"password secret","pinned":true,"age_ms":1}]}));
    let suggestions = &event(&response, "suggestions")["suggestions"];
    assert_eq!(suggestions.as_array().unwrap().len(), 2);
    assert_eq!(suggestions[0]["text"], "持久条目");
    assert_eq!(suggestions[1]["text"], "会话条目");
    assert!(f.grant().is_null());
    let offer = event(&response, "suggestions")["offer"].clone();
    f.send(json!({"command":"consume_suggestion","offer":offer,"index":0}));
    assert_eq!(f.grant()["text"], "持久条目");
    assert!(rejected(&f.send(
        json!({"command":"consume_suggestion","offer":offer,"index":0})
    )));
    let mut off = Fixture::new(json!({"clipboard":true}));
    assert!(rejected(
        &off.send(json!({"command":"recommend_clipboard","persistent":[]}))
    ));
    let mut repeat = Fixture::new(json!({"clipboard":true,"clipboard_auto":true}));
    let rows = json!([{"text":"推荐一次","pinned":false,"age_ms":1}]);
    repeat.send(json!({"command":"recommend_clipboard","persistent":rows}));
    let r = repeat.send(json!({"command":"recommend_clipboard","persistent":rows}));
    assert!(event(&r, "suggestions")["suggestions"]
        .as_array()
        .unwrap()
        .is_empty());
}
#[test]
fn stale_plan_does_not_consume_new_plan_and_private_native_state_blocks_every_pro_operation() {
    let mut f = Fixture::new(json!({}));
    let old = f.plan("nihao");
    let scope = old["scope"].clone();
    let p = f.send(json!({"command":"plan_host_candidates","scope":scope,"input":"nihao","english":false}));
    let new = event(&p, "pro_planned").clone();
    assert!(rejected(&f.publish(&old, json!([["旧"]]))));
    assert!(!rejected(&f.publish(&new, json!([["你好"]]))));
    let p = f.plan("nihao");
    let private = json!({"editor":"1","document_revision":"2","selection":{"start":0,"end":0},"field":"password","verified":true,"composing_region":false,"document":"secret"});
    assert!(f
        .live
        .call("state", &f.h, &private.to_string())
        .contains("unsupported_editor"));
    assert!(rejected(&f.publish(&p, json!([["不应出现"]]))));
    assert!(f.grant().is_null());
}
