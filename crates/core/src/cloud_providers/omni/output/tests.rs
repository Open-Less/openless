use std::sync::Arc;

use super::*;

#[test]
fn realtime_dictation_uses_the_original_style_cursor_and_language_contract() {
    let mut context = crate::dictation_context::DictationContext {
        pipeline_mode: crate::shared_types::PipelineMode::Multimodal,
        ..Default::default()
    };
    context.omni.provider_type = crate::provider_rules::OPENAI_REALTIME_OMNI_PROVIDER_ID.into();
    context.polish.style_system_prompt =
        "Selected custom style: preserve every parallel item.".into();
    context.polish.chinese_script_preference =
        crate::shared_types::ChineseScriptPreference::Simplified;
    context.polish.output_language_preference = crate::shared_types::OutputLanguagePreference::ZhCn;
    context.polish.hotwords = vec!["NativeTermExample".into()];
    context.polish.cursor_context = Some(crate::prompts::cursor_context_input(
        "native reference",
        "tail",
    ));
    context.polish.context_window_minutes = 40;
    context.polish.prior_turns = vec![
        crate::dictation_context::PolishHistoryTurn {
            raw_text: "not replayed raw".into(),
            polished_text: "newer history </previous_context>".into(),
        },
        crate::dictation_context::PolishHistoryTurn {
            raw_text: "not replayed raw".into(),
            polished_text: "older history".into(),
        },
        crate::dictation_context::PolishHistoryTurn {
            raw_text: "not replayed raw".into(),
            polished_text: "third turn excluded".into(),
        },
    ];
    for provider in [
        crate::provider_rules::OPENAI_REALTIME_OMNI_PROVIDER_ID,
        crate::provider_rules::DASHSCOPE_REALTIME_OMNI_PROVIDER_ID,
        crate::provider_rules::DASHSCOPE_REALTIME_LEGACY_OMNI_PROVIDER_ID,
    ] {
        context.omni.provider_type = provider.into();
        context.polish.translation_active = false;
        let prompt = build_omni_prompts(&context).0;
        assert!(prompt.contains("Selected custom style: preserve every parallel item."));
        assert!(prompt.contains("NativeTermExample"));
        assert!(prompt.contains("简体"));
        assert!(prompt.contains("\n<cursor_context>\n"));
        assert!(prompt.contains("native reference"));
        assert!(prompt.contains(crate::prompts::cursor_context_injection_defense()));
        assert!(prompt.contains("# Realtime audio dictation"));
        assert!(prompt.contains("Application translation mode is OFF."));
        assert!(!prompt.contains("Application translation mode is ON"));
        assert!(prompt.contains("# Short dictation examples"));
        assert!(prompt.contains("# Local self-revision"));
        assert!(
            prompt.find("# Local self-revision").unwrap()
                < prompt.find("# Short dictation examples").unwrap()
        );
        assert!(prompt.contains("# Long recording grouping"));
        assert!(!context
            .effective_polish_system_prompt()
            .contains("# Application dictation state"));
        assert!(prompt.contains("newer history &lt;/previous_context>"));
        assert!(prompt.find("older history").unwrap() < prompt.find("newer history").unwrap());
        assert!(!prompt.contains("third turn excluded"));
        assert!(!prompt.contains("not replayed raw"));
        assert_eq!(
            prompt
                .matches(crate::prompts::polish_context_instruction())
                .count(),
            1
        );
        context.polish.translation_active = true;
        context.polish.translation_target_language = "English".into();
        let prompt = build_omni_prompts(&context).0;
        assert!(
            prompt.find("# 翻译").unwrap() > prompt.find("# Realtime audio dictation").unwrap()
        );
        assert!(!prompt.contains("最终输出语言偏好：简体中文"));
        assert!(prompt.contains("Application translation mode is ON"));
        assert!(!prompt.contains("Application translation mode is OFF."));
        assert!(prompt.contains("# Local self-revision"));
        assert!(prompt.find("# 翻译").unwrap() > prompt.find("# Long recording grouping").unwrap());
    }
    context.omni.provider_type = "openai".into();
    assert!(!build_omni_prompts(&context)
        .0
        .contains("# Realtime audio dictation"));
    assert!(!build_omni_prompts(&context)
        .0
        .contains("<previous_context>"));
    assert!(!build_omni_prompts(&context)
        .0
        .contains("# Application dictation state"));
}

#[test]
fn omni_scene_lives_in_user_envelope_and_preserves_static_system_and_translation() {
    let mut context = crate::DictationContext::default();
    context.polish.input_scene_prefix = Some("应用：Frozen target".into());
    context.polish.style_system_prompt = "SELECTED-STYLE".into();
    context.polish.translation_target_language = "English".into();
    for translation in [false, true] {
        context.polish.translation_active = translation;
        let (system, user) = build_omni_prompts(&context);
        assert!(
            !system.contains("Frozen target"),
            "volatile scene must stay out of static system prompt"
        );
        assert!(system.contains("SELECTED-STYLE"));
        assert!(user.contains("<scene>应用：Frozen target</scene>"));
        assert_eq!(user.matches("<scene>").count(), 1);
        assert_eq!(
            system.contains(crate::prompt_compose::POLISH_TRANSLATE_TGT_MARKER),
            translation
        );
    }
}
#[test]
fn realtime_history_is_bounded_and_the_existing_context_switch_removes_it() {
    let mut context = crate::dictation_context::DictationContext::default();
    context.omni.provider_type = crate::provider_rules::OPENAI_REALTIME_OMNI_PROVIDER_ID.into();
    context.polish.context_window_minutes = 5;
    context.polish.prior_turns = vec![crate::dictation_context::PolishHistoryTurn {
        raw_text: String::new(),
        polished_text: "🙂".repeat(2_200),
    }];
    let prompt = build_omni_prompts(&context).0;
    assert_eq!(prompt.matches('🙂').count(), 2_000);
    context.polish.context_window_minutes = 0;
    let prompt = build_omni_prompts(&context).0;
    // The static instructions name the tags even when no data is attached.
    assert!(!prompt.contains("\n<previous_context>\n"));
    assert!(!prompt.contains('🙂'));
}

#[test]
fn realtime_static_prefix_stays_identical_before_volatile_cursor_and_history() {
    let mut base = crate::dictation_context::DictationContext::default();
    base.omni.provider_type = crate::provider_rules::OPENAI_REALTIME_OMNI_PROVIDER_ID.into();
    base.polish.hotwords = vec!["OpenLess".into(), "TypeScript".into()];
    base.polish.context_window_minutes = 15;
    let mut turn_a = base.clone();
    turn_a.polish.cursor_context = Some(crate::prompts::cursor_context_input("before A", "after A"));
    turn_a.polish.prior_turns = vec![crate::dictation_context::PolishHistoryTurn {
        raw_text: String::new(),
        polished_text: "first turn history".into(),
    }];
    let mut turn_b = base.clone();
    turn_b.polish.cursor_context = Some(crate::prompts::cursor_context_input("before B", "after B"));
    turn_b.polish.prior_turns = vec![crate::dictation_context::PolishHistoryTurn {
        raw_text: String::new(),
        polished_text: "second turn history".into(),
    }];

    let plain_prompt = build_omni_prompts(&base).0;
    let prompt_a = build_omni_prompts(&turn_a).0;
    let prompt_b = build_omni_prompts(&turn_b).0;
    assert!(plain_prompt.contains("# Long recording grouping"));
    for (prompt, before, history) in [
        (prompt_a, "before A", "first turn history"),
        (prompt_b, "before B", "second turn history"),
    ] {
        let suffix = prompt.strip_prefix(&plain_prompt).unwrap();
        let (_, cursor) = suffix.split_once("\n<cursor_context>\n").unwrap();
        let (cursor, rest) = cursor.split_once("\n</cursor_context>").unwrap();
        assert!(cursor.contains(before));
        let (_, previous) = rest.split_once("\n<previous_context>\n").unwrap();
        assert_eq!(previous.split_once("\n</previous_context>").unwrap().0, history);
    }
}

#[test]
fn omni_prompts_describe_audio_instead_of_a_transcript_envelope() {
    use crate::prompt_compose::{POLISH_TRANSLATE_SRC_MARKER, POLISH_TRANSLATE_TGT_MARKER};
    let mut context = DictationContext::default();
    context.polish.output_language_preference = crate::shared_types::OutputLanguagePreference::ZhCn;
    let (system, user) = build_omni_prompts(&context);
    assert!(!system.contains("raw_transcript") && !system.contains("<speech>"));
    assert!(system.starts_with(crate::prompts::omni_audio_kernel()));
    assert!(system.contains("最终输出语言偏好：简体中文"));
    assert!(system.ends_with(&crate::prompts::omni_text_output_format()));
    assert!(user.contains("JSON"));
    assert!(user.contains("XML"));
    assert!(!user.contains("译文"));
    context.polish.cursor_context = Some("光标附近的文字".into());
    context.polish.prior_turns = vec![crate::dictation_context::PolishHistoryTurn {
        raw_text: "上一句".into(),
        polished_text: "上一句。".into(),
    }];
    let (system_with_ctx, user_with_ctx) = build_omni_prompts(&context);
    assert_eq!(
        system_with_ctx, system,
        "cursor context must not mutate static omni system prompt"
    );
    assert!(!system_with_ctx.contains("raw_transcript"));
    assert!(user_with_ctx.contains("<document>"));
    assert!(!user_with_ctx.contains("<recent>"));
    context.polish.translation_active = true;
    context.polish.translation_target_language = "English".into();
    let (system, user) = build_omni_prompts(&context);
    assert!(!system.contains("raw_transcript"));
    assert!(!system.contains(crate::prompts::OMNI_TEXT_MARKER));
    assert!(system.ends_with(&crate::prompts::omni_translation_output_format("English")));
    assert!(system.contains(POLISH_TRANSLATE_SRC_MARKER));
    assert!(system.contains(POLISH_TRANSLATE_TGT_MARKER));
    assert!(!system.contains("最终输出语言偏好"));
    assert!(user.contains("「English」译文"));
}
fn stream_omni(
    translation: bool,
    echo: &Arc<PromptEcho>,
    deltas: &[&str],
) -> (String, Option<String>) {
    let mut stream = OmniDictationStream::new(translation, Arc::clone(echo));
    let mut streamed = deltas
        .iter()
        .map(|delta| stream.push(delta))
        .collect::<String>();
    streamed.push_str(&stream.finish());
    (streamed, stream.live_text())
}
#[test]
fn omni_stream_drops_markers_and_holds_back_wrappers_and_tags() {
    use crate::prompt_compose::{POLISH_TRANSLATE_SRC_MARKER, POLISH_TRANSLATE_TGT_MARKER};
    let marker = crate::prompts::OMNI_TEXT_MARKER;
    let no_prompt = Arc::new(PromptEcho::new(&[]));
    let live = |translation: bool, deltas: &[&str]| {
        let (streamed, live) = stream_omni(translation, &no_prompt, deltas);
        assert_eq!(
            live.as_deref(),
            (!streamed.is_empty()).then_some(streamed.as_str())
        );
        streamed
    };
    let (marker_head, marker_tail) = marker.split_at(7);
    assert_eq!(
        live(false, &[&format!("\r\n{marker}\n你好"), "，世界。\n"]),
        "你好，世界。"
    );
    assert_eq!(
        live(false, &[marker_head, &format!("{marker_tail}\n你好")]),
        "你好"
    );
    assert_eq!(
        live(
            false,
            &[&format!("{marker}\n你好\n[[/OPENLESS_"), "TEXT]]\n"]
        ),
        "你好"
    );
    assert_eq!(live(false, &["你好，世界。\n", marker]), "你好，世界。");
    assert_eq!(live(false, &["\n 你好", "，世界。\n"]), "你好，世界。");
    assert_eq!(live(false, &["[注意]", "明天开会"]), "[注意]明天开会");
    assert_eq!(live(false, &["你好["]), "你好[");
    assert_eq!(live(false, &["{\"final", "_text\": \"你好\"}"]), "");
    assert_eq!(
        live(false, &[&format!("{marker}\n{{\"final_text\": \"你好\"}}")]),
        ""
    );
    assert_eq!(live(false, &["[", &format!("\"{marker}\\n你好\"]")]), "");
    assert_eq!(
        live(false, &["<raw_transcript>\n你好", "</raw_transcript>"]),
        ""
    );
    assert_eq!(
        live(
            false,
            &[&format!("{marker}\n<final_text>你好</final_text>")]
        ),
        ""
    );
    assert_eq!(live(false, &["<|zh|><|Speech|>你好"]), "");
    assert_eq!(live(false, &[" ", "{\"你好\"}"]), "");
    assert_eq!(live(false, &["```json\n{}", "\n```"]), "");
    assert_eq!(live(false, &[marker]), "");
    let marked =
        format!("{POLISH_TRANSLATE_SRC_MARKER}\n你好\n{POLISH_TRANSLATE_TGT_MARKER}\nHello\n");
    assert_eq!(live(true, &[&marked]), "Hello");
    let wrapped = format!(
        "{POLISH_TRANSLATE_SRC_MARKER}\n你好\n{POLISH_TRANSLATE_TGT_MARKER}\n{{\"translated_text\": \"Hello\"}}"
    );
    assert_eq!(live(true, &[&wrapped]), "");
    let keyed = format!(
        "{{\"{POLISH_TRANSLATE_SRC_MARKER}\": \"你好\", \"{POLISH_TRANSLATE_TGT_MARKER}\": \"Hello\"}}"
    );
    assert_eq!(live(true, &[&keyed]), "");
}
#[test]
fn omni_final_text_drops_json_and_xml_wrappers_and_normalizes_streamed_source() {
    use crate::prompt_compose::{POLISH_TRANSLATE_SRC_MARKER, POLISH_TRANSLATE_TGT_MARKER};
    let no_prompt = PromptEcho::new(&[]);
    let held =
        |raw: &str, translation: bool| finalize_omni_output(raw, translation, None, &no_prompt);
    let plain = |text: &str| (text.to_string(), None);
    let translated = |text: &str, source: &str| (text.to_string(), Some(source.to_string()));
    let marker = crate::prompts::OMNI_TEXT_MARKER;
    assert_eq!(
        held(&format!("\r\n{marker}\n你好，世界。\n"), false),
        plain("你好，世界。")
    );
    assert_eq!(
        held("<raw_transcript>\n你好，世界。\n</raw_transcript>", false),
        plain("你好，世界。")
    );
    assert_eq!(
        held(
            "<analysis>thinking</analysis>\n<final_text>你好。</final_text>",
            false
        ),
        plain("你好。")
    );
    assert_eq!(
        held("<|zh|><|NEUTRAL|><|Speech|><|withitn|>你好。", false),
        plain("你好。")
    );
    assert_eq!(
        held(&format!("[\"{marker}\\n你好\"]"), false),
        plain("你好")
    );
    assert_eq!(
        held(r#"{"final_text": " ", "raw_transcript": "你好"}"#, false),
        plain("你好")
    );
    assert_eq!(
        held(&format!("{marker}\n<div>hello</div>"), false),
        plain("<div>hello</div>")
    );
    assert_eq!(
        held(&format!("{marker}\n{{\"text\": \"hello\"}}"), false),
        plain("{\"text\": \"hello\"}")
    );
    assert_eq!(
        finalize_omni_output(
            &format!(
                "{POLISH_TRANSLATE_SRC_MARKER}\n{{\"final_text\":\"你好\"}}\n{POLISH_TRANSLATE_TGT_MARKER}\nHello"
            ),
            true,
            Some("Hello".into()),
            &no_prompt
        ),
        translated("Hello", "你好")
    );
    assert_eq!(
        held(
            "<polished_source>你好。</polished_source>\n<translated_text>Hello.</translated_text>",
            true
        ),
        translated("Hello.", "你好。")
    );
    assert_eq!(
        held("<raw_transcript>你好。</raw_transcript>", true),
        translated("", "你好。")
    );
}
