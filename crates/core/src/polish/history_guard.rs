//! Bridges captured session prompts and direct provider calls to the same delivery policy.

use std::future::Future;
use openless_application::polish::{deliver, DeltaSink};

use crate::dictation_context::DictationContext;
use crate::output_cleaning::clean_polish_output;
use crate::prompt_compose::CompiledPrompt;
use crate::shared_types::{ChineseScriptPreference, OutputLanguagePreference};

pub(crate) async fn for_context<'a, Response>(
    context: &DictationContext,
    raw: &str,
    publish: &'a (dyn Fn(&str) + Send + Sync),
    cancelled: impl Fn() -> bool,
    send: impl Fn(CompiledPrompt, DeltaSink<'a>) -> Response,
) -> Result<String, crate::BackendError>
where
    Response: Future<Output = Result<String, crate::BackendError>>,
{
    let candidates = context
        .active_prior_turns()
        .iter()
        .map(|turn| (turn.raw_text.as_str(), turn.polished_text.as_str()));
    deliver(
        raw,
        candidates,
        |include| context.compile_polish(raw, include),
        |value| {
            let cleaned = clean_polish_output(value);
            if context.polish.translation_active {
                if let Some(parts) = crate::split_polish_translate_output(&cleaned) {
                    return parts;
                }
            }
            (None, cleaned)
        },
        publish,
        || ensure_active(&cancelled),
        send,
    )
    .await
    .and_then(|text| {
        ensure_active(&cancelled)?;
        Ok(text)
    })
}

fn ensure_active(cancelled: &impl Fn() -> bool) -> Result<(), crate::BackendError> {
    if cancelled() {
        Err(crate::BackendError::new(
            crate::BackendErrorCode::Cancelled,
            "polish cancelled",
        ))
    } else {
        Ok(())
    }
}

#[allow(clippy::too_many_arguments)]
pub(crate) async fn direct<'a, Response>(
    raw: &str,
    hotwords: &[String],
    style_system_prompt: &str,
    working_languages: &[String],
    chinese_script_preference: ChineseScriptPreference,
    output_language_preference: OutputLanguagePreference,
    front_app: Option<&str>,
    cursor_context: Option<&str>,
    prior_turns: &[(String, String)],
    edit_plan_input: bool,
    publish: &'a (dyn Fn(&str) + Send + Sync),
    cancelled: impl Fn() -> bool,
    send: impl Fn(CompiledPrompt, DeltaSink<'a>) -> Response,
) -> Result<String, super::LLMError>
where
    Response: Future<Output = Result<String, super::LLMError>>,
{
    let candidates = prior_turns
        .iter()
        .map(|(input, output)| (input.as_str(), output.as_str()));
    deliver(
        raw,
        candidates,
        |include| {
            compile_polish_with_history(
                raw,
                hotwords,
                style_system_prompt,
                working_languages,
                chinese_script_preference,
                output_language_preference,
                front_app,
                cursor_context,
                if include { prior_turns } else { &[] },
                edit_plan_input,
            )
        },
        |value| (None, clean_polish_output(value)),
        publish,
        || {
            if cancelled() {
                Err(super::LLMError::Network("cancelled".into()))
            } else {
                Ok(())
            }
        },
        send,
    )
    .await
}

#[allow(clippy::too_many_arguments)]
pub(crate) fn compile_polish_with_history(
    raw_text: &str,
    hotwords: &[String],
    style_system_prompt: &str,
    working_languages: &[String],
    chinese_script_preference: ChineseScriptPreference,
    output_language_preference: OutputLanguagePreference,
    front_app: Option<&str>,
    cursor_context: Option<&str>,
    prior_turns: &[(String, String)],
    edit_plan_input: bool,
) -> CompiledPrompt {
    let recent: Vec<String> = if edit_plan_input {
        Vec::new()
    } else {
        prior_turns
            .iter()
            .map(|(_, polished)| polished.clone())
            .collect()
    };
    crate::prompt_compose::compile_dictation_prompt(&crate::prompt_compose::PromptCompileRequest {
        input_kind: if edit_plan_input {
            crate::prompt_compose::PromptInputKind::EditPlan
        } else {
            crate::prompt_compose::PromptInputKind::SpeechTranscript
        },
        input_text: raw_text,
        style_system_prompt,
        hotwords,
        working_languages,
        chinese_script_preference,
        output_language_preference,
        front_app,
        input_scene: None,
        cursor_context,
        recent_polished_turns: &recent,
        expression_instructions: None,
        has_materials: false,
        translation_target_language: None,
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn compile_polish_with_history_uses_recent_envelope_only_without_document_context() {
        let prior = [
            ("raw-newest".to_string(), "polish-newest".to_string()),
            ("raw-oldest".to_string(), "polish-oldest".to_string()),
        ];
        let compiled = compile_polish_with_history(
            "当前转写",
            &[],
            "STYLE",
            &[],
            ChineseScriptPreference::Auto,
            OutputLanguagePreference::Auto,
            None,
            None,
            &prior,
            false,
        );
        assert!(compiled.includes_history);
        assert!(compiled
            .user
            .contains("<recent>\npolish-oldest\npolish-newest\n</recent>"));
        assert!(compiled.user.contains("<speech>\n当前转写\n</speech>"));

        let cursor = crate::prompts::cursor_context_input("前文", "后文");
        let with_doc = compile_polish_with_history(
            "补录",
            &[],
            "STYLE",
            &[],
            ChineseScriptPreference::Auto,
            OutputLanguagePreference::Auto,
            None,
            Some(&cursor),
            &prior,
            false,
        );
        assert!(!with_doc.includes_history);
        assert!(!with_doc.user.contains("<recent>"));
        assert!(with_doc.user.contains("<document>"));
    }

    #[tokio::test]
    async fn delivered_content_is_the_single_checked_response_and_is_never_released_on_error_or_cancel(
    ) {
        use std::sync::Mutex;
        for (has_history, cancelled, fails) in [
            (false, false, false),
            (true, false, false),
            (true, true, false),
            (true, false, true),
        ] {
            let mut context = DictationContext::default();
            context.polish.context_window_minutes = if has_history { 5 } else { 0 };
            context.polish.prior_turns = vec![crate::dictation_context::PolishHistoryTurn {
                raw_text: "帮我买机票".into(),
                polished_text: "帮我买一张飞往上海的机票。".into(),
            }];
            let emitted = Mutex::new(String::new());
            let result = for_context(
                &context,
                "现在讨论发布计划",
                &|delta| emitted.lock().unwrap().push_str(delta),
                || cancelled,
                |prompt, send| {
                    assert_eq!(prompt.includes_history, has_history);
                    send("现在讨论");
                    assert_eq!(emitted.lock().unwrap().is_empty(), has_history);
                    send("发布计划。");
                    std::future::ready(if fails {
                        Err(crate::BackendError::new(
                            crate::BackendErrorCode::Provider,
                            "test",
                        ))
                    } else {
                        Ok("现在讨论发布计划。".to_string())
                    })
                },
            )
            .await;
            assert_eq!(result.is_err(), fails || cancelled);
            assert_eq!(
                *emitted.lock().unwrap(),
                if cancelled || fails {
                    ""
                } else {
                    "现在讨论发布计划。"
                }
            );
        }
    }

    #[tokio::test]
    async fn ten_consecutive_raw_and_polished_echoes_each_get_only_one_isolated_retry() {
        use std::sync::Mutex;
        let mut context = DictationContext::default();
        context.polish.context_window_minutes = 5;
        let raw = "我们要买明天早上去上海的飞机票";
        let polished = "请订一张明早飞往上海的机票。";
        context.polish.prior_turns = vec![crate::dictation_context::PolishHistoryTurn {
            raw_text: raw.into(),
            polished_text: polished.into(),
        }];
        for echo in [raw, polished].into_iter().cycle().take(10) {
            let attempts = Mutex::new(Vec::new());
            let emitted = Mutex::new(String::new());
            let current = "这个函数的返回类型应该是布尔值。";
            let result = for_context(
                &context,
                current,
                &|delta| emitted.lock().unwrap().push_str(delta),
                || false,
                |prompt, send| {
                    attempts.lock().unwrap().push(prompt.includes_history);
                    let text = if prompt.includes_history {
                        echo
                    } else {
                        current
                    };
                    send(text);
                    std::future::ready(Ok(text.to_string()))
                },
            )
            .await
            .unwrap();
            assert_eq!(*attempts.lock().unwrap(), [true, false]);
            assert_eq!(result, current);
            assert_eq!(*emitted.lock().unwrap(), current);
        }
    }

    #[tokio::test]
    async fn translated_turns_compare_visible_sections_and_respect_repeated_sources() {
        use std::sync::atomic::{AtomicUsize, Ordering};
        let mut context = DictationContext::default();
        context.polish.context_window_minutes = 5;
        context.polish.translation_active = true;
        context.polish.translation_target_language = "English".into();
        let raw = "明天早上七点";
        let translated = "Seven";
        context.polish.prior_turns = vec![crate::dictation_context::PolishHistoryTurn {
            raw_text: raw.into(),
            polished_text: translated.into(),
        }];
        for (input, count) in [(raw, 1), ("切换到深色主题", 2)] {
            let attempts = AtomicUsize::new(0);
            let result = for_context(
                &context,
                input,
                &|_| {},
                || false,
                |prompt, _| {
                    attempts.fetch_add(1, Ordering::Relaxed);
                    let answer = if prompt.includes_history {
                        translated
                    } else {
                        "Dark theme"
                    };
                    std::future::ready(Ok(format!(
                        "[[OPENLESS_POLISHED_SOURCE]]\n{input}\n[[OPENLESS_TRANSLATION]]\n{answer}"
                    )))
                },
            )
            .await
            .unwrap();
            assert_eq!(attempts.load(Ordering::Relaxed), count);
            assert!(result.ends_with(if count == 1 { translated } else { "Dark theme" }));
        }
    }

    #[tokio::test]
    async fn cancellation_after_transport_never_returns_unchecked_text() {
        use std::sync::atomic::{AtomicBool, Ordering};
        let mut context = DictationContext::default();
        context.polish.context_window_minutes = 5;
        context.polish.prior_turns = vec![crate::dictation_context::PolishHistoryTurn {
            raw_text: "old".into(),
            polished_text: "An unrelated earlier answer".into(),
        }];
        let cancelled = AtomicBool::new(false);
        let error = for_context(
            &context,
            "新问题",
            &|_| panic!("cancelled output leaked"),
            || cancelled.load(Ordering::Acquire),
            |_, send| {
                send("An unrelated earlier answer");
                cancelled.store(true, Ordering::Release);
                std::future::ready(Ok("An unrelated earlier answer".into()))
            },
        )
        .await
        .unwrap_err();
        assert_eq!(error.code, crate::BackendErrorCode::Cancelled);
    }
}
