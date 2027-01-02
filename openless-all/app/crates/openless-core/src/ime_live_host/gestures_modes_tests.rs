use super::*;

fn applied(f: &mut Fixture, doc: &str, start: u32, end: u32, revision: u32) -> Value {
    let write = f.take();
    assert!(!write.is_null());
    let claim = json!({"token":write["token"],"state":write["expected"],"grant":write});
    assert_eq!(f.live.call("claim", &f.h, &claim.to_string()), ok());
    f.state(doc, start, end, revision);
    assert!(!rejected(&f.send(
        json!({"command":"ack_host_write","token":write["token"],"outcome":"applied"})
    )));
    write
}
#[test]
fn clear_selection_and_full_suffix_restore_the_exact_original_selection() {
    for selected in [false, true] {
        let mut f = Fixture::new(false);
        let end = if selected { 3 } else { 1 };
        f.state("甲🙂旧乙", 1, end, 2);
        f.refresh(1, end, 2, "");
        assert!(!rejected(&f.send(json!({"command":"clear_field"}))));
        let w = applied(
            &mut f,
            if selected { "甲乙" } else { "" },
            if selected { 1 } else { 0 },
            if selected { 1 } else { 0 },
            3,
        );
        assert_eq!(
            w["replace"],
            if selected {
                json!({"start":1,"end":3})
            } else {
                json!({"start":0,"end":4})
            }
        );
        assert!(!rejected(&f.send(json!({"command":"arm_clear_field"}))));
        assert!(!rejected(&f.send(json!({"command":"restore_clear_field"}))));
        let restore = f.take();
        assert_eq!(restore["text"], if selected { "🙂旧" } else { "甲🙂旧乙" });
        assert_eq!(restore["selection_after"], json!({"start":1,"end":end}));
        assert!(rejected(&f.send(json!({"command":"restore_clear_field"}))));
    }
}
#[test]
fn clear_draft_never_touches_host_and_unknown_never_restores() {
    let mut f = Fixture::new(false);
    f.refresh(5, 5, 1, "nihao");
    assert!(!rejected(&f.send(json!({"command":"clear_field"}))));
    assert!(f.take().is_null());
    let restored = f.send(json!({"command":"restore_clear_field"}));
    assert!(!rejected(&restored));
    assert_eq!(
        event(&restored, "state")["snapshot"]["raw"]["text"],
        "nihao"
    );
    assert!(f.take().is_null());
    f.send(json!({"command":"clear_field"}));
    assert!(!rejected(&f.send(json!({"command":"clear_field"}))));
    let w = f.take();
    let claim = json!({"token":w["token"],"state":w["expected"],"grant":w});
    assert_eq!(f.live.call("claim", &f.h, &claim.to_string()), ok());
    assert!(!rejected(&f.send(
        json!({"command":"ack_host_write","token":w["token"],"outcome":"outcome_unknown"})
    )));
    assert!(rejected(&f.send(json!({"command":"arm_clear_field"}))));
    assert!(rejected(&f.send(json!({"command":"restore_clear_field"}))));
    assert!(f.take().is_null());
}
#[test]
fn symbol_frequency_only_applied_and_learning_and_independent_lanes() {
    for learning in [false, true] {
        let mut f = Fixture::new(learning);
        assert!(!rejected(&f.send(
            json!({"command":"symbol_input","channel":"page","symbol":"@","language":"english"})
        )));
        applied(&mut f, "甲👩🏽‍💻@乙", 6, 6, 2);
        let r = f.send(json!({"command":"symbol_layout","channel":"page"}));
        assert_eq!(
            event(&r, "symbol_layout")["symbols"][4],
            if learning { "@" } else { "、" }
        );
        let r = f.send(json!({"command":"symbol_layout","channel":"sidebar"}));
        assert_eq!(event(&r, "symbol_layout")["symbols"][4], "、");
        f.send(json!({"command":"reset_symbol_frequency"}));
        let r = f.send(json!({"command":"symbol_layout","channel":"page"}));
        assert_eq!(event(&r, "symbol_layout")["symbols"][4], "、");
    }
}
#[test]
fn multi_scalar_symbols_are_one_literal_grant_not_composition() {
    let mut f = Fixture::new(true);
    assert!(!rejected(&f.send(
        json!({"command":"symbol_input","channel":"page","symbol":"……","language":"chinese"})
    )));
    let w = f.take();
    assert_eq!(w["text"], "……");
    assert_eq!(w["consume_end"], 0);
    assert_eq!(w["kind"], "suggestion");
}
#[test]
fn symbol_unknown_and_not_applied_never_learn() {
    for outcome in ["outcome_unknown", "not_applied"] {
        let mut f = Fixture::new(true);
        f.send(
            json!({"command":"symbol_input","channel":"page","symbol":"@","language":"english"}),
        );
        let w = f.take();
        let claim = json!({"token":w["token"],"state":w["expected"],"grant":w});
        assert_eq!(f.live.call("claim", &f.h, &claim.to_string()), ok());
        f.send(json!({"command":"ack_host_write","token":w["token"],"outcome":outcome}));
        let r = f.send(json!({"command":"symbol_layout","channel":"page"}));
        if !rejected(&r) {
            assert_eq!(event(&r, "symbol_layout")["symbols"][4], "、");
        }
        assert!(f.take().is_null());
    }
}
