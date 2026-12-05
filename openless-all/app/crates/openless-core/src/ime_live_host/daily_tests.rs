use super::*;
use serde_json::{json, Value};
struct Fixture {
    live: LiveActors,
    h: String,
    request: u64,
}
impl Fixture {
    fn new(learning: bool) -> Self {
        let live = LiveActors::new();
        let out: Value =
            serde_json::from_str(&live.call("create", "", r#"{"dataset":"1","replica":"auto"}"#))
                .unwrap();
        let mut f = Self {
            live,
            h: out["handle"].as_str().unwrap().into(),
            request: 0,
        };
        f.state("甲👩🏽‍💻乙", 5, 5, 1);
        f.send(json!({"command":"enter_editor","editor":"1","field":"normal","allow_learning":learning,"target":"verified"}));
        f.refresh(5, 5, 1, "");
        f
    }
    fn state(&self, doc: &str, start: u32, end: u32, revision: u32) {
        assert!(self.live.call("state",&self.h,&json!({"editor":"1","document_revision":revision.to_string(),"selection":{"start":start,"end":end},"field":"normal","verified":true,"composing_region":false,"document":doc}).to_string()).contains("true"));
    }
    fn send(&mut self, c: Value) -> Value {
        self.request += 1;
        let outer: Value = serde_json::from_str(&self.live.call(
            "dispatch",
            &self.h,
            &json!({"version":1,"request":self.request.to_string(),"command":c}).to_string(),
        ))
        .unwrap();
        serde_json::from_str(outer["response"].as_str().unwrap()).unwrap()
    }
    fn refresh(&mut self, start: u32, end: u32, revision: u32, raw: &str) -> Value {
        self.send(json!({"command":"refresh_context","document_revision":revision.to_string(),"selection":{"start":start,"end":end},"composition":raw,"before":"","after":""}))
    }
    fn take(&self) -> Value {
        serde_json::from_str::<Value>(&self.live.call("take", &self.h, "")).unwrap()["write"]
            .clone()
    }
}
fn rejected(r: &Value) -> bool {
    r["events"]
        .as_array()
        .unwrap()
        .iter()
        .any(|e| e["event"] == "rejected")
}
fn event<'a>(r: &'a Value, name: &str) -> &'a Value {
    r["events"]
        .as_array()
        .unwrap()
        .iter()
        .find(|e| e["event"] == name)
        .unwrap()
}
#[test]
fn punctuation_and_grapheme_cursor_share_mailbox_and_caret_is_immutable() {
    let mut f = Fixture::new(false);
    assert!(!rejected(
        &f.send(json!({"command":"move_cursor","delta":-1}))
    ));
    let action = f.take();
    assert_eq!(action["kind"], "cursor");
    assert_eq!(action["text"], "");
    assert_eq!(action["selection_after"]["start"], 1);
    let mut tampered = action.clone();
    tampered["selection_after"]["start"] = json!(0);
    let claim = json!({"token":action["token"],"state":action["expected"],"grant":tampered});
    assert!(f
        .live
        .call("claim", &f.h, &claim.to_string())
        .contains("grant_mismatch"));
    let claim = json!({"token":action["token"],"state":action["expected"],"grant":action});
    assert_eq!(f.live.call("claim", &f.h, &claim.to_string()), ok());
    let result =
        f.send(json!({"command":"ack_host_write","token":action["token"],"outcome":"applied"}));
    assert!(event(&result, "acked")["consumed"].is_null());
    assert!(!result.to_string().contains("learned"));
    f.state("甲👩🏽‍💻乙", 1, 1, 2);
    f.refresh(1, 1, 2, "");
    assert!(!rejected(&f.send(
        json!({"command":"punctuation","symbol":"(","language":"chinese"})
    )));
    let p = f.take();
    assert_eq!(p["text"], "（）");
    assert_eq!(p["selection_after"]["start"], 2);
}
#[test]
fn suggestions_are_consumed_before_not_applied_and_scope_changes_invalidate() {
    let mut f = Fixture::new(false);
    let r=f.send(json!({"command":"offer_suggestions","text":"验证码 123456 x@example.com https://example.com"}));
    let offer = event(&r, "suggestions")["offer"].clone();
    assert_eq!(
        event(&r, "suggestions")["suggestions"]
            .as_array()
            .unwrap()
            .len(),
        3
    );
    assert!(!rejected(&f.send(
        json!({"command":"consume_suggestion","offer":offer,"index":0})
    )));
    let a = f.take();
    assert_eq!(a["kind"], "suggestion");
    assert_eq!(a["text"], "123456");
    f.send(json!({"command":"ack_host_write","token":a["token"],"outcome":"not_applied"}));
    f.refresh(5, 5, 1, "");
    assert!(rejected(&f.send(
        json!({"command":"consume_suggestion","offer":offer,"index":0})
    )));
    assert!(f.take().is_null());
    let r = f.send(json!({"command":"offer_suggestions","text":"123456"}));
    let offer = event(&r, "suggestions")["offer"].clone();
    f.refresh(5, 5, 1, "");
    assert!(rejected(&f.send(
        json!({"command":"consume_suggestion","offer":offer,"index":0})
    )));
}
#[test]
fn candidate_pages_pin_block_and_personalization_gate() {
    for learning in [false, true] {
        let mut f = Fixture::new(learning);
        f.refresh(5, 5, 1, "page");
        let r = f.send(json!({"command":"reserve_candidates","source":"local"}));
        let ticket = event(&r, "ticket")["ticket"].clone();
        let list: Vec<_> = (1..=12)
            .map(|n| json!({"id":n.to_string(),"text":format!("候选{n}"),"consume_end":4}))
            .collect();
        let r=f.send(json!({"command":"publish_candidates","ticket":ticket,"candidates":list,"raw_preferred":false}));
        let rev = event(&r, "state")["snapshot"]["revision"].clone();
        let p = f.send(json!({"command":"candidate_page","revision":rev,"page":1}));
        assert_eq!(event(&p, "candidate_page")["pages"], 2);
        assert_eq!(event(&p, "candidate_page")["candidates"][0]["id"], "7");
        let r = f.send(
            json!({"command":"candidate_action","revision":rev,"candidate":"7","action":"pin"}),
        );
        if !learning {
            assert!(rejected(&r));
            continue;
        }
        assert!(!rejected(&r));
        let s = &event(&r, "state")["snapshot"];
        assert_eq!(s["candidates"][0]["id"], "7");
        let new_rev = s["revision"].clone();
        assert!(rejected(&f.send(
            json!({"command":"lock_and_commit","revision":rev,"candidate":"7","learning":null})
        )));
        let r=f.send(json!({"command":"candidate_action","revision":new_rev,"candidate":"7","action":"block"}));
        assert!(!rejected(&r));
        assert!(event(&r, "state")["snapshot"]["candidates"]
            .as_array()
            .unwrap()
            .iter()
            .all(|c| c["id"] != "7"));
        let stats = f.send(json!({"command":"rejection_stats"}));
        assert_eq!(event(&stats, "rejection_stats")["pairs"], 1);
    }
}
#[test]
fn private_native_state_revokes_all_daily_document_access() {
    let mut f = Fixture::new(true);
    let private = json!({"editor":"1","document_revision":"2","selection":{"start":0,"end":0},"field":"password","verified":true,"composing_region":false,"document":"secret"});
    assert!(f
        .live
        .call("state", &f.h, &private.to_string())
        .contains("unsupported_editor"));
    for command in [
        json!({"command":"offer_suggestions","text":"验证码123456"}),
        json!({"command":"move_cursor","delta":1}),
        json!({"command":"punctuation","symbol":"(","language":"english"}),
    ] {
        assert!(rejected(&f.send(command)));
        assert!(f.take().is_null());
    }
}
