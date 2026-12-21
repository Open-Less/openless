// This presentation contract runs without opening a GPUI window or desktop session.
const CARDS: &str = include_str!("../src/capsule/cards.rs");
const CORE: &str = include_str!("../../../app/crates/openless-core/src/api.rs");

#[test]
fn linux_insert_fallback_returns_before_storing_text_or_showing_copy_card() {
    let handler = CARDS
        .split("Event::InsertFallback(payload) => {")
        .nth(1)
        .unwrap()
        .split("Event::VocabularySuggestionsChanged")
        .next()
        .unwrap();
    let guard = handler
        .find("if cfg!(target_os = \"linux\") {\n                    return;\n                }")
        .unwrap();
    assert!(
        guard
            < handler
                .find("self.overlay.cards.fallback = Some(text.clone())")
                .unwrap()
    );
    assert!(guard < handler.find("self.show_feedback(cx)").unwrap());
    assert_eq!(
        CARDS.matches("cards.fallback = Some(").count(),
        1,
        "fallback events must have a single guarded copy-card entry point"
    );
}

#[test]
fn silent_presentation_preserves_backend_fallback_event_and_truthful_outcomes() {
    assert!(CORE.contains("Some(InsertOutcome::Inserted) => \"inserted\".to_string()"));
    assert!(CORE.contains("Some(InsertOutcome::PasteSent) => \"paste_sent\".to_string()"));
    assert!(
        CORE.contains("Some(InsertOutcome::CopiedFallback) => \"copied_fallback\".to_string()")
    );
    assert!(CORE.contains("if matches!(insert_outcome, Some(InsertOutcome::CopiedFallback))"));
    assert!(CORE.contains("BackendEventKind::InsertFallback(crate::types::InsertFallbackPayload"));
    assert!(CORE.contains("copied_text: Some(engine_result.polished_text.clone())"));
}
