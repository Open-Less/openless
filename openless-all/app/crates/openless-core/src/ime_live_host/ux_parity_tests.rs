use super::*;

#[test]
fn formula_result_requires_explicit_transaction_and_is_exact() {
    let mut f = Fixture::new(false);
    f.refresh(5, 5, 1, "125*8=");
    let result = f.send(json!({"command":"calculate"}));
    assert!(!rejected(&result));
    assert!(f.take().is_null());
    let snapshot = &event(&result, "state")["snapshot"];
    assert_eq!(snapshot["candidates"][0]["text"], "1000");
    assert!(!rejected(&f.send(json!({"command":"lock_and_commit","revision":snapshot["revision"],"candidate":"1","learning":null}))));
    let write = f.take();
    assert_eq!(write["text"], "1000");
    assert_eq!(write["consume_end"], 6);
    let claim = json!({"token":write["token"],"state":write["expected"],"grant":write});
    assert_eq!(f.live.call("claim", &f.h, &claim.to_string()), ok());
}
#[test]
fn invalid_formula_never_produces_a_write_or_result() {
    for raw in ["1/0=", "1/(2-2)=", "1..2=", "1+2==", "fetch(1)="] {
        let mut f = Fixture::new(false);
        f.refresh(5, 5, 1, raw);
        assert!(rejected(&f.send(json!({"command":"calculate"}))));
        assert!(f.take().is_null());
    }
}
#[test]
fn middle_edit_revisions_reject_old_candidates_and_unicode_indices_are_scalar() {
    let mut f = Fixture::new(false);
    let old = f.refresh(5, 5, 1, "nihao");
    let old_revision = event(&old, "state")["snapshot"]["revision"].clone();
    let result =
        f.send(json!({"command":"edit_composition","position":2,"delete_before":0,"text":"x"}));
    assert_eq!(event(&result, "state")["snapshot"]["raw"]["text"], "nixhao");
    assert!(rejected(&f.send(
        json!({"command":"lock_and_commit","revision":old_revision,"candidate":"0","learning":null})
    )));
    let result =
        f.send(json!({"command":"edit_composition","position":3,"delete_before":1,"text":""}));
    assert_eq!(event(&result, "state")["snapshot"]["raw"]["text"], "nihao");
    assert!(rejected(&f.send(
        json!({"command":"edit_composition","position":99,"delete_before":0,"text":"a"})
    )));
    f.refresh(5, 5, 1, "a😀b");
    let r = f.send(json!({"command":"edit_composition","position":2,"delete_before":1,"text":"x"}));
    assert_eq!(event(&r, "state")["snapshot"]["raw"]["text"], "axb");
    assert!(f.take().is_null());
}
#[test]
fn double_space_claim_uses_real_caret_and_replaces_only_prior_space() {
    let mut f = Fixture::new(false);
    f.state("hello ", 6, 6, 2);
    f.refresh(6, 6, 2, "");
    assert!(!rejected(
        &f.send(json!({"command":"double_space","language":"english"}))
    ));
    let write = f.take();
    assert_eq!(write["replace"], json!({"start":5,"end":6}));
    assert_eq!(write["text"], ". ");
    assert_eq!(write["expected"]["selection"], json!({"start":6,"end":6}));
    let claim = json!({"token":write["token"],"state":write["expected"],"grant":write});
    assert_eq!(f.live.call("claim", &f.h, &claim.to_string()), ok());
}
#[test]
fn double_space_avoids_numbers_urls_emails_and_noncollapsed_selection() {
    for value in [
        "1 ",
        "1.2 ",
        "https://example.com ",
        "a@b.com ",
        "hello. ",
        "  ",
    ] {
        let mut f = Fixture::new(false);
        let len = value.chars().count() as u32;
        f.state(value, len, len, 2);
        f.refresh(len, len, 2, "");
        assert!(rejected(
            &f.send(json!({"command":"double_space","language":"english"}))
        ));
        assert!(f.take().is_null());
    }
}
#[test]
fn optional_spacing_is_transactional_and_independent_for_letters_and_digits() {
    for (letters, digits, raw, expected) in [
        (false, false, "中文abc123", "中文abc123"),
        (true, false, "中文abc123", "中文 abc123"),
        (false, true, "中文123", "中文 123"),
        (true, false, "中文123", "中文123"),
        (true, true, "中文abc中文123", "中文 abc 中文 123"),
    ] {
        let mut f = Fixture::new(false);
        f.send(json!({"command":"configure_ux","auto_space_letters":letters,"auto_space_digits":digits}));
        let r = f.refresh(5, 5, 1, raw);
        let rev = event(&r, "state")["snapshot"]["revision"].clone();
        assert!(!rejected(&f.send(
            json!({"command":"lock_and_commit","revision":rev,"candidate":"0","learning":null})
        )));
        assert_eq!(f.take()["text"], expected);
    }
}
