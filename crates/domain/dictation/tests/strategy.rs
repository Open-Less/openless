use openless_domain_dictation::{
    PolishRequestOverrides,
    StrategyDecision::{Polish, Request, Skip},
    StrategyInput, evaluate_strategy,
};
use openless_providers_contract::Thinking;

fn speech(text: &str) -> StrategyInput<'_> {
    StrategyInput {
        text,
        audio_duration_ms: 1300,
        language: None,
        confidence: None,
        asr_provider: "Synthetic ASR",
        asr_model: None,
    }
}

#[test]
fn decisions_use_corrected_non_space_characters_and_optional_asr_context() {
    let by_length = r#"fn strategy(input) {
        if input.charCount == 4 && input.language == () && input.asrModel == ()
            && input.confidence == () && input.audioDurationMs == 1300 {
            #{ action: "skip" }
        } else { #{ action: "polish" } }
    }"#;
    assert_eq!(
        evaluate_strategy(by_length, speech("你　好 \n🌻！")),
        Some(Skip)
    );
    assert_eq!(evaluate_strategy(by_length, speech("longer")), Some(Polish));
    let mut sample = speech("abc");
    sample.confidence = Some(0.75);
    sample.language = Some("en");
    sample.asr_model = Some("Local");
    let request = r#"fn strategy(i) {
        if i["language"] == "en" && i.text == "abc" && i.asrModel == "Local"
            && i.confidence > 0.7 && i.asrProvider == "Synthetic ASR" {
            #{ action: "request", temperature: 0.4315, maxTokens: 42, reasoningEffort: "low" }
        }
    }"#;
    assert_eq!(
        evaluate_strategy(request, sample),
        Some(Request(PolishRequestOverrides {
            temperature_milli: Some(432),
            max_tokens: Some(42),
            reasoning_effort: Some(Thinking::Low),
        }))
    );
}

#[test]
fn incompatible_or_unrecognized_returns_cannot_modify_provider_requests() {
    for value in [
        "()",
        "true",
        "#{action:\"skip\",maxTokens:3}",
        "#{action:\"request\",maxTokens:1.0}",
        "#{action:\"request\",maxTokens:1000001}",
        "#{action:\"request\",maxTokens:0}",
        "#{action:\"request\",temperature:2.1}",
        "#{action:\"request\",temperature:-0.1}",
        "#{action:\"request\",reasoningEffort:\"automatic\"}",
        "#{action:\"skip\",text:\"replace\"}",
        "#{action:\"polish\",temperature:1}",
        "#{action:\"open\"}",
        "#{action:\"request\",model:\"other\"}",
    ] {
        let script = format!("fn strategy(input) {{ {value} }}");
        assert_eq!(evaluate_strategy(&script, speech("hello")), None);
    }
    let ceiling = r#"fn strategy(i) {
        #{ action:"request", temperature:2, maxTokens:1000000, reasoningEffort:"none" }
    }"#;
    assert_eq!(
        evaluate_strategy(ceiling, speech("hello")),
        Some(Request(PolishRequestOverrides {
            temperature_milli: Some(2000),
            max_tokens: Some(1_000_000),
            reasoning_effort: Some(Thinking::Off),
        }))
    );
}

#[test]
fn policy_is_local_and_bounded_even_for_valid_syntax() {
    let ordinary = r#"fn strategy(i) { #{action:"skip"} }"#;
    let text = "a".repeat(128 * 1024);
    assert_eq!(evaluate_strategy(ordinary, speech(&text)), Some(Skip));
    assert_eq!(evaluate_strategy(ordinary, speech(&(text + "a"))), None);
    let exact = format!("{ordinary}{}", " ".repeat(32 * 1024 - ordinary.len()));
    assert_eq!(evaluate_strategy(&exact, speech("a")), Some(Skip));
    assert_eq!(evaluate_strategy(&(exact + "a"), speech("a")), None);
    for script in [
        "",
        "fn strategy(",
        "fn strategy(i){ loop { } }",
        "fn strategy(i){ strategy(i) }",
        r#"fn strategy(i){ throw "no"; }"#,
        r#"fn strategy(i){ eval("42"); #{action:"skip"} }"#,
        r#"fn strategy(i){ let a=[]; for n in 0..257 { a.push(n) } #{action:"skip"} }"#,
        r#"fn strategy(i){ let s="1234567890"; for n in 0..16 { s+=s } #{action:"skip"} }"#,
    ] {
        assert_eq!(evaluate_strategy(script, speech("a")), None);
    }
}
