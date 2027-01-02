use openless_lifecycle_contract::{CaptureSettings, VocabularyLearningSettings, strategy_prompt};

#[test]
fn released_learning_intervals_and_local_defaults_are_preserved() {
    let capture = CaptureSettings::default();
    assert!(capture.vocabulary_learning && capture.expression_learning_enabled);
    assert!(!capture.polish_strategy_enabled && capture.polish_strategy_script.is_empty());
    let tuning = capture.vocabulary_learning_settings;
    assert!(tuning.valid());
    assert_eq!(
        (
            tuning.observation_seconds,
            tuning.suggestion_seconds,
            tuning.max_phrase_chars
        ),
        (60, 10, 12)
    );
    let out_of_range = VocabularyLearningSettings {
        observation_seconds: 0,
        suggestion_seconds: 300,
        max_phrase_chars: 500,
        ..tuning
    };
    assert!(!out_of_range.valid());
    let clamped = out_of_range.normalized();
    assert_eq!(
        (
            clamped.observation_seconds,
            clamped.suggestion_seconds,
            clamped.max_phrase_chars
        ),
        (10, 60, 32)
    );
}

#[test]
fn strategy_guidance_quotes_the_exact_draft_even_if_it_contains_markdown_fences() {
    let draft = "// ~~~~\nfn strategy(input) { #{ action: \"skip\" } }";
    let prompt = strategy_prompt(draft);
    assert!(prompt.contains("Rhai") && prompt.contains("charCount"));
    let (before, after) = prompt.split_once(draft).unwrap();
    assert!(before.lines().last().unwrap().starts_with("~~~~~"));
    assert!(after.trim_start().starts_with("~~~~~"));
    assert!(strategy_prompt(" \t").contains("write the strategy from scratch"));
}
