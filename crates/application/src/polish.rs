//! Shared delivery policy for dictation polish, independent of transport or runtime.

use std::future::Future;
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::Arc;

use openless_domain::polish::history_echo_detected;

#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub enum ReplyProtocol {
    #[default]
    Text,
    Translation,
    TranslationSections,
}

#[derive(Debug, Clone, PartialEq, Eq, Default)]
pub struct CompiledPrompt {
    pub protocol: ReplyProtocol,
    pub system: String,
    pub user: String,
    /// True only when the prompt compiler actually included previous turns.
    pub includes_history: bool,
}

pub type DeltaSink<'a> = Box<dyn Fn(&str) + Send + Sync + 'a>;

/// A transport already assembles the full response. When history is present,
/// defer insertion until that response is checked, without keeping a second
/// copy of every token. A repeated echo after the history-free retry is rejected.
pub async fn deliver<'a, 't, E, Response>(
    raw: &str,
    candidates: impl Iterator<Item = (&'t str, &'t str)>,
    compile: impl Fn(bool) -> Result<CompiledPrompt, E>,
    outputs: impl Fn(ReplyProtocol, &str) -> (Option<String>, String),
    publish: &'a (dyn Fn(&str) + Send + Sync),
    ensure_active: impl Fn() -> Result<(), E>,
    send: impl Fn(CompiledPrompt, DeltaSink<'a>) -> Response,
) -> Result<Option<(ReplyProtocol, String)>, E>
where
    Response: Future<Output = Result<String, E>>,
{
    let mut prompt = compile(true)?;
    let protocol = prompt.protocol;
    if !prompt.includes_history {
        return send(prompt, Box::new(publish))
            .await
            .map(|text| Some((protocol, text)));
    }
    let prior: Vec<_> = candidates.collect();
    let echoes_history = |value: &str| history_echo_detected(raw, value, &prior);
    loop {
        let can_remove_history = prompt.includes_history;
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
        let (source, text) = outputs(protocol, &complete);
        let echo = echoes_history(&text) || source.as_deref().is_some_and(echoes_history);
        ensure_active()?;
        if !echo {
            if streamed.load(Ordering::Acquire) {
                publish(&complete);
            }
            return Ok(Some((protocol, complete)));
        }
        if !can_remove_history {
            return Ok(None);
        }
        prompt = compile(false)?;
        if prompt.includes_history || prompt.protocol != protocol {
            return Ok(None);
        }
    }
}
