use crate::ReplyProtocol;
use std::collections::HashSet;
use std::sync::Arc;

/// Reply markers of multimodal dictation; never part of the inserted text.
const OMNI_REPLY_MARKERS: [&str; 4] = [
    crate::prompts::OMNI_TEXT_MARKER,
    "[[/OPENLESS_TEXT]]",
    crate::prompt_compose::POLISH_TRANSLATE_SRC_MARKER,
    crate::prompt_compose::POLISH_TRANSLATE_TGT_MARKER,
];

/// Trigram index of the request prompt used to detect prompt-echo replies.
pub(super) struct PromptEcho {
    trigrams: HashSet<[char; 3]>,
}

const ECHO_MIN_CHARS: usize = 8;
/// Plain text is held back until this much of it shows whether it repeats the prompt.
const ECHO_PREFIX_CHARS: usize = 12;

impl PromptEcho {
    pub(super) fn new(prompts: &[&str]) -> Self {
        let trigrams = prompts
            .iter()
            .flat_map(|prompt| {
                echo_chars(prompt)
                    .windows(3)
                    .map(|window| [window[0], window[1], window[2]])
                    .collect::<Vec<_>>()
            })
            .collect();
        Self { trigrams }
    }

    /// Whether `text` repeats the prompt: at least 80% of its letter and digit
    /// trigrams (punctuation and spacing aside) occur in the prompt.
    fn repeats(&self, text: &str) -> bool {
        let chars = echo_chars(text);
        if chars.len() < ECHO_MIN_CHARS || self.trigrams.is_empty() {
            return false;
        }
        let windows = chars.len() - 2;
        let found = chars
            .windows(3)
            .filter(|window| self.trigrams.contains(&[window[0], window[1], window[2]]))
            .count();
        found * 5 >= windows * 4
    }
}

fn echo_chars(text: &str) -> Vec<char> {
    text.chars()
        .filter(|character| character.is_alphanumeric())
        .flat_map(char::to_lowercase)
        .collect()
}

fn looks_like_json_array_start(text: &str) -> bool {
    text.trim_start()
        .strip_prefix('[')
        .map(str::trim_start)
        .is_some_and(|rest| rest.starts_with(['"', '{', '[']))
}

/// Stateful live stream filter for multimodal dictation, stripping wrappers and prompt echoes.
pub(super) struct OmniDictationStream {
    markers: Option<MarkerFilter>,
    sections: crate::prompt_compose::PolishTranslationStream,
    echo: Arc<PromptEcho>,
    translation_active: bool,
    opened: bool,
    raw_head: String,
    state: OmniStreamState,
    /// Translation: the reply so far, to judge its source section.
    raw: String,
    /// Plain dictation text held until it shows whether it repeats the prompt.
    pending: String,
    published: String,
}

#[derive(Clone, Copy, PartialEq, Eq)]
enum OmniStreamState {
    Undecided,
    Passing,
    Holding,
}

impl OmniDictationStream {
    pub(super) fn new(translation_active: bool, echo: Arc<PromptEcho>) -> Self {
        Self {
            markers: (!translation_active).then(|| MarkerFilter::new(&OMNI_REPLY_MARKERS)),
            sections: if translation_active {
                crate::prompt_compose::PolishTranslationStream::default()
            } else {
                crate::prompt_compose::PolishTranslationStream::plain()
            },
            echo,
            translation_active,
            opened: false,
            raw_head: String::new(),
            state: OmniStreamState::Undecided,
            raw: String::new(),
            pending: String::new(),
            published: String::new(),
        }
    }

    fn inspect_opening(&mut self, delta: &str) {
        if self.opened {
            return;
        }
        self.raw_head.push_str(delta);
        let trimmed = self.raw_head.trim_start();
        let Some(first) = trimmed.chars().next() else {
            return;
        };
        if matches!(first, '{' | '`' | '<') {
            self.opened = true;
            self.state = OmniStreamState::Holding;
            return;
        }
        if first == '[' {
            let after = trimmed[1..].trim_start();
            if after.is_empty() {
                return;
            }
            if after.starts_with(['"', '{']) {
                self.opened = true;
                self.state = OmniStreamState::Holding;
                return;
            }
            if after.starts_with('[') {
                let matches_marker_prefix = OMNI_REPLY_MARKERS
                    .iter()
                    .any(|marker| marker.starts_with(trimmed) || trimmed.starts_with(marker));
                if !matches_marker_prefix {
                    self.opened = true;
                    self.state = OmniStreamState::Holding;
                    return;
                }
                if trimmed.len() >= "[[OPENLESS_".len() {
                    self.opened = true;
                }
                return;
            }
            self.opened = true;
            return;
        }
        self.opened = true;
    }

    pub(super) fn push(&mut self, delta: &str) -> String {
        self.inspect_opening(delta);
        if self.state == OmniStreamState::Holding {
            return String::new();
        }
        if self.translation_active {
            self.raw.push_str(delta);
        }
        let text = match self.markers.as_mut() {
            Some(markers) => markers.push(delta),
            None => delta.to_owned(),
        };
        if !self.opened {
            return String::new();
        }
        self.publish(&text, false)
    }

    /// Text still held back when the reply ended.
    pub(super) fn finish(&mut self) -> String {
        if self.state == OmniStreamState::Holding {
            return String::new();
        }
        let tail = self
            .markers
            .as_mut()
            .map(MarkerFilter::finish)
            .unwrap_or_default();
        self.publish(&tail, true)
    }

    /// The final text when the reply was streamed live.
    pub(super) fn live_text(&self) -> Option<String> {
        (self.state == OmniStreamState::Passing).then(|| self.published.clone())
    }

    fn publish(&mut self, text: &str, ended: bool) -> String {
        let mut text = self.sections.push(text);
        if ended {
            text.push_str(&self.sections.finish());
        }
        let text = match self.state {
            OmniStreamState::Passing => text,
            OmniStreamState::Holding => return String::new(),
            OmniStreamState::Undecided => {
                self.pending.push_str(&text);
                if self.pending.is_empty()
                    || (!self.translation_active
                        && !ended
                        && echo_chars(&self.pending).len() < ECHO_PREFIX_CHARS)
                {
                    return String::new();
                }
                let judged = if self.translation_active {
                    source_section(&self.raw)
                } else {
                    self.pending.clone()
                };
                let held = self.pending.starts_with(['{', '`', '<'])
                    || looks_like_json_array_start(&self.pending)
                    || self.pending.to_ascii_lowercase().contains("<asr_text>")
                    || self.echo.repeats(&judged);
                let text = std::mem::take(&mut self.pending);
                if held {
                    self.state = OmniStreamState::Holding;
                    return String::new();
                }
                self.state = OmniStreamState::Passing;
                text
            }
        };
        self.published.push_str(&text);
        text
    }
}

/// Drops `markers` from streamed text, holding back a tail that may still complete one.
struct MarkerFilter {
    markers: &'static [&'static str],
    tail: String,
}

impl MarkerFilter {
    fn new(markers: &'static [&'static str]) -> Self {
        Self {
            markers,
            tail: String::new(),
        }
    }

    fn push(&mut self, delta: &str) -> String {
        self.tail.push_str(delta);
        let mut text = String::new();
        while let Some((index, length)) = self
            .markers
            .iter()
            .filter_map(|marker| self.tail.find(marker).map(|index| (index, marker.len())))
            .min()
        {
            text.push_str(&self.tail[..index]);
            self.tail.drain(..index + length);
        }
        let keep = self
            .markers
            .iter()
            .filter_map(|marker| {
                (1..marker.len())
                    .rev()
                    .find(|length| self.tail.ends_with(&marker[..*length]))
            })
            .max()
            .unwrap_or(0);
        let ready = self.tail.len() - keep;
        text.push_str(&self.tail[..ready]);
        self.tail.drain(..ready);
        text
    }

    fn finish(&mut self) -> String {
        std::mem::take(&mut self.tail)
    }
}

/// The live preview can hide an incomplete wrapper. Validate the raw
/// translation against the format requested from this provider.
pub(super) fn finalize_omni_output(
    raw: &str,
    protocol: ReplyProtocol,
    live_text: Option<String>,
    echo: &PromptEcho,
) -> Result<(String, Option<String>), crate::BackendError> {
    let invalid =
        || crate::BackendError::new(crate::BackendErrorCode::Provider, "llmResponseIncomplete");
    let cleaned = crate::polish::clean_polish_output(raw);
    let cleaned = marked_reply_in_json(&cleaned).unwrap_or(cleaned);
    let (text, source) = if protocol == ReplyProtocol::TranslationSections {
        use crate::prompt_compose::{
            POLISH_TRANSLATE_SRC_MARKER as SRC, POLISH_TRANSLATE_TGT_MARKER as TGT,
        };
        if cleaned
            .trim()
            .strip_prefix(SRC)
            .is_some_and(|rest| rest.trim() == TGT)
        {
            return Ok((String::new(), None));
        }
        let (target, source) = translation_output(&cleaned).ok_or_else(invalid)?;
        if target.is_empty() {
            return Err(invalid());
        }
        (target, source)
    } else if protocol == ReplyProtocol::Translation {
        if crate::prompt_compose::contains_translation_marker(&cleaned) {
            return Err(invalid());
        }
        (omni_section(&cleaned, true), None)
    } else if let Some(text) = live_text {
        (text.trim().to_owned(), None)
    } else if let Some(unwrapped) =
        crate::output_cleaning::unwrap_json_text_envelope(&cleaned, true)
    {
        let text = strip_omni_markers(&unwrapped);
        let text = crate::output_cleaning::unwrap_xml_text_envelope(&text, true).unwrap_or(text);
        (text, None)
    } else if let Some(unwrapped) = crate::output_cleaning::unwrap_xml_text_envelope(&cleaned, true)
    {
        let text = strip_omni_markers(&unwrapped);
        let text = crate::output_cleaning::unwrap_json_text_envelope(&text, true).unwrap_or(text);
        (text, None)
    } else {
        (omni_section(&cleaned, false), None)
    };
    if crate::prompt_compose::contains_translation_marker(&text)
        || source
            .as_deref()
            .is_some_and(crate::prompt_compose::contains_translation_marker)
    {
        return Err(invalid());
    }
    if echo.repeats(&text) || source.as_deref().is_some_and(|source| echo.repeats(source)) {
        log::warn!("[omni] reply repeats the prompt; nothing is inserted");
        return Ok((String::new(), None));
    }
    Ok((text, source))
}

fn translation_output(reply: &str) -> Option<(String, Option<String>)> {
    if let Some((target, source)) =
        crate::output_cleaning::unwrap_json_translation_envelope(reply, true)
    {
        let section = |text: String| {
            crate::output_cleaning::unwrap_xml_text_envelope(&text, true).unwrap_or(text)
        };
        return Some((
            section(target),
            source.map(section).filter(|source| !source.is_empty()),
        ));
    }
    if let Some(parts) = crate::output_cleaning::unwrap_xml_translation_envelope(reply, true) {
        return Some(parts);
    }
    let (source, target) = crate::split_polish_translate_output(reply)?;
    Some((
        omni_section(&target, true),
        source
            .map(|source| omni_section(&source, false))
            .filter(|source| !source.is_empty()),
    ))
}

/// Unwrap known wrapper keys/tags from an Omni reply section.
fn omni_section(text: &str, translation: bool) -> String {
    use crate::output_cleaning::{
        unwrap_json_text_envelope, unwrap_json_translation_envelope, unwrap_xml_text_envelope,
        unwrap_xml_translation_envelope,
    };
    let text = crate::polish::clean_polish_output(&strip_omni_markers(text));
    let text = unwrap_xml_text_envelope(&text, false).unwrap_or(text);
    translation
        .then(|| {
            unwrap_json_translation_envelope(&text, false)
                .or_else(|| unwrap_xml_translation_envelope(&text, false))
                .map(|(translation, _)| translation)
        })
        .flatten()
        .filter(|translation| !translation.is_empty())
        .or_else(|| unwrap_json_text_envelope(&text, false))
        .unwrap_or(text)
}

/// A marked reply inside a JSON wrapper, e.g. one imitating an API response.
fn marked_reply_in_json(reply: &str) -> Option<String> {
    fn find(value: &serde_json::Value) -> Option<&str> {
        match value {
            serde_json::Value::String(text) => OMNI_REPLY_MARKERS
                .iter()
                .any(|marker| text.contains(marker))
                .then_some(text.as_str()),
            serde_json::Value::Array(items) => items.iter().find_map(find),
            serde_json::Value::Object(object) => object.values().find_map(find),
            _ => None,
        }
    }
    let value = crate::output_cleaning::parse_json_reply(reply)?;
    find(&value).map(str::to_owned)
}

/// The polished source of a translation reply: the text before its translation marker.
fn source_section(reply: &str) -> String {
    let before = reply
        .split(crate::prompt_compose::POLISH_TRANSLATE_TGT_MARKER)
        .next()
        .unwrap_or_default();
    strip_omni_markers(before)
}

fn strip_omni_markers(text: &str) -> String {
    OMNI_REPLY_MARKERS
        .iter()
        .fold(text.to_owned(), |text, marker| text.replace(marker, ""))
        .trim()
        .to_owned()
}

#[cfg(test)]
mod tests;
