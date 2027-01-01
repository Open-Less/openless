//! Reject history echoes and validate the translation protocol chosen by Core.

use openless_application::polish::{deliver, DeltaSink};
use super::{ModelRecovery, RecoveryReason};
use std::future::Future;

use crate::dictation_context::DictationContext;
use crate::output_cleaning::clean_polish_output;
use crate::ports::PolishOutput;
use crate::prompt_compose::{CompiledPrompt, ReplyProtocol};

pub(crate) async fn for_context<'a, Response>(
    context: &DictationContext,
    recovery: &ModelRecovery,
    raw: &str,
    publish: &'a (dyn Fn(&str) + Send + Sync),
    cancelled: impl Fn() -> bool,
    send: impl Fn(CompiledPrompt, DeltaSink<'a>) -> Response,
) -> Result<PolishOutput, crate::BackendError>
where
    Response: Future<Output = Result<String, crate::BackendError>>,
{
    ensure_active(&cancelled)?;
    let candidates = crate::prompt_compose::recent_history(context.active_prior_turns())
        .map(|turn| (turn.raw, turn.polished));
    let (protocol, reply) = deliver(
        raw,
        candidates,
        |include| {
            if !include && !recovery.claim(RecoveryReason::RemoveHistory) {
                return Err(incomplete());
            }
            Ok(context.compile_polish(raw, include))
        },
        |protocol, value| {
            let cleaned = clean_polish_output(value);
            if protocol == ReplyProtocol::TranslationSections {
                if let Some(parts) = crate::split_polish_translate_output(&cleaned) {
                    return parts;
                }
            }
            (None, cleaned)
        },
        publish,
        || ensure_active(&cancelled),
        &send,
    )
    .await?
    .ok_or_else(incomplete)?;
    ensure_active(&cancelled)?;
    if protocol != ReplyProtocol::TranslationSections {
        return Ok(PolishOutput::text(reply));
    }
    let reply = clean_polish_output(&reply);
    if let Some((source_text, text)) = crate::split_polish_translate_output(&reply) {
        return Ok(PolishOutput {
            text,
            source_text,
            llm_call_label: None,
        });
    }
    // A missing format can be retried only after a completed response.
    // A damaged format is ambiguous and must never be resent.
    if context.polish.input_kind.is_selection()
        || context.pipeline_mode == crate::shared_types::PipelineMode::Multimodal
        || reply.trim().is_empty()
        || crate::prompt_compose::contains_translation_marker(&reply)
        || !recovery.claim(RecoveryReason::PlainTranslation)
    {
        recovery.claim(RecoveryReason::Uncertain);
        return Err(incomplete());
    }
    let (system, user) = crate::prompt_compose::compose_translate_prompts(
        raw,
        &context.polish.translation_target_language,
        &context.polish.working_languages,
        context.polish.chinese_script_preference,
        context.polish.front_app.as_deref(),
    );
    let prompt = CompiledPrompt {
        system,
        user,
        protocol: ReplyProtocol::Translation,
        includes_history: false,
    };
    ensure_active(&cancelled)?;
    let target = send(prompt, Box::new(publish)).await?;
    ensure_active(&cancelled)?;
    if target.trim().is_empty() || crate::prompt_compose::contains_translation_marker(&target) {
        return Err(incomplete());
    }
    Ok(PolishOutput::text(target.trim()))
}

fn incomplete() -> crate::BackendError {
    crate::BackendError::new(crate::BackendErrorCode::Provider, "llmResponseIncomplete")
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

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn only_polished_turns_are_quoted_when_there_is_no_document() {
        let mut context = DictationContext::default();
        context.polish.context_window_minutes = 5;
        context.polish.prior_turns = ["newest", "oldest"]
            .map(|name| crate::PolishHistoryTurn {
                raw_text: format!("raw-{name}"),
                polished_text: format!("polish-{name}"),
            })
            .into();
        let compiled = context.compile_polish("当前转写", true);
        assert!(!compiled.user.contains("raw-newest"));
        assert!(compiled.includes_history);
        assert!(compiled
            .user
            .contains("<recent>\npolish-oldest\npolish-newest\n</recent>"));
        assert!(compiled.user.contains("<speech>\n当前转写\n</speech>"));

        let cursor = crate::prompts::cursor_context_input("前文", "后文");
        context.polish.cursor_context = Some(cursor);
        let with_doc = context.compile_polish("补录", true);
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
                &ModelRecovery::default(),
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
                &ModelRecovery::default(),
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
            assert_eq!(result, PolishOutput::text(current));
            assert_eq!(*emitted.lock().unwrap(), current);
        }
    }

    #[tokio::test]
    async fn echo_check_uses_the_actual_history_suffix_and_ignores_hidden_turns() {
        let mut context = DictationContext::default();
        context.polish.context_window_minutes = 5;
        let visible = "上海航班信息".repeat(50);
        let hidden = "讨论办公室改造方案";
        context.polish.prior_turns = [visible.as_str(), hidden]
            .map(|text| crate::PolishHistoryTurn {
                raw_text: "其他历史输入".into(),
                polished_text: text.to_owned(),
            })
            .into();
        let compiled = context.compile_polish("请查看账单", true);
        let suffix = compiled
            .user
            .split_once("<recent>\n…")
            .unwrap()
            .1
            .split_once("\n</recent>")
            .unwrap()
            .0;
        assert_eq!(suffix.chars().count(), 239);
        assert!(!compiled.user.contains(hidden));
        for (reply, count) in [(hidden, 1), (suffix, 2)] {
            let requests = std::sync::Mutex::new(Vec::new());
            let result = for_context(
                &context,
                &ModelRecovery::default(),
                "请查看账单",
                &|_| {},
                || false,
                |prompt, _| {
                    requests.lock().unwrap().push(prompt.includes_history);
                    let text = if prompt.includes_history {
                        reply
                    } else {
                        "请查看账单。"
                    };
                    std::future::ready(Ok(text.to_owned()))
                },
            )
            .await
            .unwrap();
            assert_eq!(requests.lock().unwrap().len(), count);
            assert_eq!(
                result.text,
                if count == 1 {
                    hidden
                } else {
                    "请查看账单。"
                }
            );
        }
    }

    #[tokio::test]
    async fn a_repeated_echo_is_never_published_or_requested_a_third_time() {
        let mut context = DictationContext::default();
        context.polish.context_window_minutes = 5;
        let prior = "帮我买一张飞往上海的机票。";
        context.polish.prior_turns = vec![crate::PolishHistoryTurn {
            raw_text: prior.into(),
            polished_text: prior.into(),
        }];
        let requests = std::sync::Mutex::new(Vec::new());
        let error = for_context(
            &context,
            &ModelRecovery::default(),
            "今晚我们讨论发布计划。",
            &|_| panic!("history leaked to the editor"),
            || false,
            |prompt, send| {
                requests.lock().unwrap().push(prompt.includes_history);
                send(prior);
                std::future::ready(Ok(prior.into()))
            },
        )
        .await
        .unwrap_err();
        assert_eq!(error.message, "llmResponseIncomplete");
        assert_eq!(*requests.lock().unwrap(), [true, false]);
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
                &ModelRecovery::default(),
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
            assert_eq!(result.source_text.as_deref(), Some(input));
            assert_eq!(
                result.text,
                if count == 1 { translated } else { "Dark theme" }
            );
        }
    }

    #[tokio::test]
    async fn history_retry_cannot_trigger_a_second_translation_fallback() {
        let mut context = DictationContext::default();
        context.polish.context_window_minutes = 5;
        context.polish.translation_active = true;
        context.polish.translation_target_language = "English".into();
        let prior = "This is an unrelated earlier answer.";
        context.polish.prior_turns = vec![crate::PolishHistoryTurn {
            raw_text: "原来的任务".into(),
            polished_text: prior.into(),
        }];
        let attempts = std::sync::Mutex::new(Vec::new());
        let error = for_context(
            &context,
            &ModelRecovery::default(),
            "切换到浅色主题",
            &|_| {},
            || false,
            |prompt, _| {
                attempts.lock().unwrap().push(prompt.includes_history);
                let text = if prompt.includes_history {
                    prior
                } else {
                    "Missing both markers."
                };
                std::future::ready(Ok(text.into()))
            },
        )
        .await
        .unwrap_err();
        assert_eq!(*attempts.lock().unwrap(), [true, false]);
        assert_eq!(error.code, crate::BackendErrorCode::Provider);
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
            &ModelRecovery::default(),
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
