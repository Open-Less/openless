//! Shared delivery policy for dictation polish, independent of transport or runtime.

use std::future::Future;
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::Arc;

use openless_domain::polish::history_echo_detected;

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct CompiledPrompt {
    pub system: String,
    pub user: String,
    /// True only when the prompt compiler actually included previous turns.
    pub includes_history: bool,
}

pub type DeltaSink<'a> = Box<dyn Fn(&str) + Send + Sync + 'a>;

/// A transport already assembles the full response. When history is present,
/// defer insertion until that response is checked, without keeping a second
/// copy of every token. An unrelated echo gets exactly one history-free retry.
pub async fn deliver<'a, 't, E, Response>(
    raw: &str,
    candidates: impl Iterator<Item = &'t str>,
    compile: impl Fn(bool) -> CompiledPrompt,
    clean: fn(&str) -> String,
    publish: &'a (dyn Fn(&str) + Send + Sync),
    cancelled: impl Fn() -> bool,
    send: impl Fn(CompiledPrompt, DeltaSink<'a>) -> Response,
) -> Result<String, E>
where
    Response: Future<Output = Result<String, E>>,
{
    let prompt = compile(true);
    if !prompt.includes_history {
        return send(prompt, Box::new(publish)).await;
    }
    let streamed = Arc::new(AtomicBool::new(false));
    let observed = Arc::clone(&streamed);
    let complete = send(
        prompt,
        Box::new(move |delta| {
            if !delta.is_empty() {
                observed.store(true, Ordering::Release);
            }
        }),
    )
    .await?;
    if cancelled() {
        return Ok(complete);
    }
    let prior: Vec<_> = candidates.filter(|s| !s.trim().is_empty()).collect();
    if history_echo_detected(raw, &clean(&complete), &prior) {
        if !cancelled() {
            let retry = compile(false);
            debug_assert!(!retry.includes_history);
            return send(retry, Box::new(publish)).await;
        }
    } else if streamed.load(Ordering::Acquire) && !cancelled() {
        publish(&complete);
    }
    Ok(complete)
}
