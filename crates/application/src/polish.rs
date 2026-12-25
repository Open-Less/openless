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
    candidates: impl Iterator<Item = (&'t str, &'t str)>,
    compile: impl Fn(bool) -> CompiledPrompt,
    outputs: impl FnOnce(&str) -> (Option<String>, String),
    publish: &'a (dyn Fn(&str) + Send + Sync),
    ensure_active: impl Fn() -> Result<(), E>,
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
    ensure_active()?;
    let prior: Vec<_> = candidates.collect();
    let (source, text) = outputs(&complete);
    let echoes_history = |value: &str| history_echo_detected(raw, value, &prior);
    let retry = echoes_history(&text) || source.as_deref().is_some_and(echoes_history);
    ensure_active()?;
    if retry {
        let retry = compile(false);
        debug_assert!(!retry.includes_history);
        return send(retry, Box::new(publish)).await;
    }
    if streamed.load(Ordering::Acquire) {
        publish(&complete);
    }
    Ok(complete)
}
