//! LLM polish output sanitization extracted from `polish.rs`
//! (behavior-preserving move).
//!
//! Strips model `<think>` blocks, markdown fences, and known boilerplate
//! prefixes. `clean_polish_output` stays `pub(crate)` (also used by `llm_gemini`)
//! and is re-exported from `polish`.

use std::borrow::Cow;

pub fn clean_polish_output(content: &str) -> String {
    let without_thinking = strip_thinking_blocks(content);
    let trimmed = without_thinking.trim();
    let stripped = strip_markdown_fence(trimmed);
    let mut output = stripped.to_string();

    loop {
        let before_len = output.len();
        output = strip_leading_boilerplate(&output).to_string();
        output = output.trim_start().to_string();
        if output.len() == before_len {
            break;
        }
    }

    output.trim().to_string()
}

const NEAR_DUPLICATE_MIN_CHARS: usize = 12;
const NEAR_DUPLICATE_MIN_LENGTH_RATIO: f64 = 0.65;
const NEAR_DUPLICATE_MIN_ADJUSTED_SIMILARITY: f64 = 0.90;
const NEAR_DUPLICATE_MAX_SEGMENT_CHARS: usize = 512;

/// Privacy-safe metadata for two adjacent polished segments that look unusually
/// similar. The finding deliberately does not retain either segment's contents.
#[derive(Debug, Clone, PartialEq)]
pub struct AdjacentNearDuplicate {
    pub left_chars: usize,
    pub right_chars: usize,
    pub similarity: f64,
    pub length_adjusted_similarity: f64,
}

/// Finds adjacent sentence-like segments that may be an accidental repetition.
///
/// This is an observation-only detector. It never changes the text because an
/// SSE delta and an intentional repeated sentence are indistinguishable without
/// provider metadata or user intent. Punctuation and whitespace define the
/// candidate boundaries; the comparison itself is Unicode scalar-safe.
pub fn find_adjacent_near_duplicates(content: &str) -> Vec<AdjacentNearDuplicate> {
    let segments = sentence_like_segments(content);
    segments
        .windows(2)
        .filter_map(|pair| near_duplicate_finding(pair[0], pair[1]))
        .collect()
}

fn sentence_like_segments(content: &str) -> Vec<&str> {
    let mut segments = Vec::new();
    let mut start = 0;
    for (index, character) in content.char_indices() {
        let period_boundary = character == '.'
            && content[index + 1..]
                .chars()
                .next()
                .is_none_or(char::is_whitespace)
            && !is_abbreviation(&content[start..index]);
        if matches!(
            character,
            '\n' | '。' | '！' | '？' | '!' | '?' | ';' | '；'
        ) || period_boundary
        {
            let end = index + character.len_utf8();
            let segment = content[start..end].trim();
            if !segment.is_empty() {
                segments.push(segment);
            }
            start = end;
        }
    }
    let tail = content[start..].trim();
    if !tail.is_empty() {
        segments.push(tail);
    }
    segments
}

fn is_abbreviation(before_period: &str) -> bool {
    let word = before_period.split_whitespace().next_back().unwrap_or("");
    // shortcut: recognize common English titles and initials; extend for observed false boundaries.
    (word.len() == 1 && word.bytes().all(|byte| byte.is_ascii_alphabetic()))
        || (word.contains('.')
            && word
                .split('.')
                .all(|part| part.len() == 1 && part.bytes().all(|byte| byte.is_ascii_alphabetic())))
        || matches!(
            word.to_ascii_lowercase().as_str(),
            "mr" | "mrs" | "ms" | "dr" | "prof" | "sr" | "jr" | "st" | "vs" | "etc"
        )
}

fn near_duplicate_finding(left: &str, right: &str) -> Option<AdjacentNearDuplicate> {
    let left = normalized_segment(left);
    let right = normalized_segment(right);
    if left.len() < NEAR_DUPLICATE_MIN_CHARS
        || right.len() < NEAR_DUPLICATE_MIN_CHARS
        || (left.len().min(right.len()) as f64 / left.len().max(right.len()) as f64)
            < NEAR_DUPLICATE_MIN_LENGTH_RATIO
        || left.len() > NEAR_DUPLICATE_MAX_SEGMENT_CHARS
        || right.len() > NEAR_DUPLICATE_MAX_SEGMENT_CHARS
    {
        return None;
    }

    let distance = levenshtein_distance(&left, &right);
    let longest = left.len().max(right.len());
    let shortest = left.len().min(right.len());
    let length_difference = left.len().abs_diff(right.len());
    let similarity = 1.0 - distance as f64 / longest as f64;
    let adjusted_distance = distance.saturating_sub(length_difference);
    let length_adjusted_similarity = 1.0 - adjusted_distance as f64 / shortest as f64;
    (length_adjusted_similarity >= NEAR_DUPLICATE_MIN_ADJUSTED_SIMILARITY).then_some(
        AdjacentNearDuplicate {
            left_chars: left.len(),
            right_chars: right.len(),
            similarity,
            length_adjusted_similarity,
        },
    )
}

fn normalized_segment(segment: &str) -> Vec<char> {
    use unicode_normalization::UnicodeNormalization;

    segment
        .nfkc()
        .flat_map(char::to_lowercase)
        .filter(|character| character.is_alphanumeric())
        .collect()
}

fn levenshtein_distance(left: &[char], right: &[char]) -> usize {
    let mut previous: Vec<usize> = (0..=right.len()).collect();
    let mut current = vec![0; right.len() + 1];
    for (left_index, left_character) in left.iter().enumerate() {
        current[0] = left_index + 1;
        for (right_index, right_character) in right.iter().enumerate() {
            let substitution =
                previous[right_index] + usize::from(left_character != right_character);
            current[right_index + 1] =
                (substitution.min(previous[right_index + 1] + 1)).min(current[right_index] + 1);
        }
        std::mem::swap(&mut previous, &mut current);
    }
    previous[right.len()]
}

/// Hashes text without exposing it in logs. The short digest is only intended
/// to correlate stages within a diagnostic record, not to authenticate content.
pub(crate) fn privacy_text_hash(text: &str) -> String {
    use sha2::{Digest, Sha256};

    let digest = Sha256::digest(text.as_bytes());
    digest[..8]
        .iter()
        .map(|byte| format!("{byte:02x}"))
        .collect()
}

/// XML structured-output cleaning: strips thinking blocks, keeps the edit_plan
/// envelope.
pub fn clean_xml_llm_output(content: &str) -> String {
    let without_thinking = strip_thinking_blocks(content);
    let trimmed = without_thinking.trim();
    if let Some(start) = find_ci_tag_open(trimmed, "edit_plan") {
        let close = "</edit_plan>";
        if let Some(close_rel) = find_ci_substr(&trimmed[start..], close) {
            let end = start + close_rel + close.len();
            return trimmed[start..end].trim().to_string();
        }
    }
    trimmed.to_string()
}

fn find_ci_tag_open(content: &str, tag: &str) -> Option<usize> {
    find_ci_substr(content, &format!("<{tag}"))
}

fn find_ci_substr(haystack: &str, needle: &str) -> Option<usize> {
    if needle.is_empty() {
        return Some(0);
    }
    let hb = haystack.as_bytes();
    let nb = needle.as_bytes();
    if hb.len() < nb.len() {
        return None;
    }
    for i in 0..=hb.len() - nb.len() {
        if hb[i..]
            .iter()
            .zip(nb.iter())
            .all(|(left, right)| left.eq_ignore_ascii_case(right))
        {
            return Some(i);
        }
    }
    None
}

/// JSON structured-output cleaning: strips only thinking blocks and markdown fences,
/// leaving boilerplate prefixes alone.
pub fn clean_json_llm_output(content: &str) -> String {
    let without_thinking = strip_thinking_blocks(content);
    let trimmed = without_thinking.trim();
    strip_markdown_fence(trimmed).trim().to_string()
}

/// JSON keys audio models used when they wrapped a reply despite the plain-text
/// format (issue #1304), in priority order. Compared case-insensitively after
/// trimming `[`/`]`, so the reply markers count as keys. The `STRICT` keys are
/// distinctive enough to unwrap even inside the requested format, where any other
/// JSON was dictated; the generic ones only count when the whole reply is JSON.
const STRICT_TEXT_KEYS: &[&str] = &[
    "final_text",
    "polished_text",
    "openless_text",
    "raw_transcript",
    "audio_transcript",
    "asr_text",
];
const TEXT_KEYS: &[&str] = &[
    "final_text",
    "polished_text",
    "openless_text",
    "final",
    "output",
    "result",
    "text",
    "transcription",
    "transcript",
    "raw_transcript",
    "audio_transcript",
    "asr_text",
];
const STRICT_TRANSLATION_KEYS: &[&str] = &[
    "translated_text",
    "final_translation",
    "openless_translation",
];
const TRANSLATION_KEYS: &[&str] = &[
    "translated_text",
    "final_translation",
    "openless_translation",
    "translation",
    "translated",
];
/// Where a JSON-wrapped translation kept the polished source.
const SOURCE_KEYS: &[&str] = &[
    "openless_polished_source",
    "final_source",
    "polished_source",
    "source_text",
    "source",
    "original_text",
    "final_text",
    "polished_text",
    "raw_transcript",
    "text",
];

/// Parses content that is entirely one JSON value, tolerating the raw line breaks
/// models write inside strings.
pub(crate) fn parse_json_reply(content: &str) -> Option<serde_json::Value> {
    let trimmed = content.trim();
    if !(trimmed.starts_with('{') || trimmed.starts_with('[')) {
        return None;
    }
    serde_json::from_str(&escape_json_string_controls(trimmed)).ok()
}

fn envelope_field<'a>(
    object: &'a serde_json::Map<String, serde_json::Value>,
    keys: &[&str],
) -> Option<&'a str> {
    let mut matched_empty: Option<&'a str> = None;
    for wanted in keys {
        let Some((_, value)) = object
            .iter()
            .find(|(key, _)| key.trim_matches(['[', ']']).eq_ignore_ascii_case(wanted))
        else {
            continue;
        };
        let Some(text) = value.as_str() else {
            continue;
        };
        if !text.trim().is_empty() {
            return Some(text);
        }
        if matched_empty.is_none() {
            matched_empty = Some(text);
        }
    }
    matched_empty
}

/// Plain text that a model returned as a JSON object (`{"final_text": "…"}`)
/// although it was asked for plain text (issue #1304). Returns `None` unless the
/// whole content is such an envelope, so ordinary text, including text that merely
/// contains braces, is left alone; `Some("")` means an envelope without text.
///
/// Strict callers (content inside the requested format) only take the distinctive
/// keys. `lenient` also takes generic keys, an object whose only field is a string
/// and one quoted string in braces (`{"…"}`, not valid JSON): shapes seen when the
/// whole reply is the wrapper, but also what dictated JSON looks like.
pub(crate) fn unwrap_json_text_envelope(content: &str, lenient: bool) -> Option<String> {
    let trimmed = content.trim();
    let inner = trimmed.strip_prefix('{')?.strip_suffix('}')?;
    let text = match parse_json_reply(trimmed) {
        Some(serde_json::Value::Object(object)) => {
            let keys = if lenient { TEXT_KEYS } else { STRICT_TEXT_KEYS };
            let only = match object.values().collect::<Vec<_>>().as_slice() {
                [value] if lenient => value.as_str(),
                _ => None,
            };
            envelope_field(&object, keys).or(only)?.to_string()
        }
        Some(_) => return None,
        None if lenient => {
            serde_json::from_str::<String>(&escape_json_string_controls(inner.trim())).ok()?
        }
        None => return None,
    };
    Some(text.trim().to_string())
}

/// Translation and polished source from a reply wrapped in a JSON object
/// (`{"final_text": "你好", "translated_text": "Hello"}`). Returns `None` unless
/// the whole content is a JSON object; an object without a translation field
/// yields an empty translation, so the source is never taken for it.
pub(crate) fn unwrap_json_translation_envelope(
    content: &str,
    lenient: bool,
) -> Option<(String, Option<String>)> {
    let Some(serde_json::Value::Object(object)) = parse_json_reply(content) else {
        return None;
    };
    let keys = if lenient {
        TRANSLATION_KEYS
    } else {
        STRICT_TRANSLATION_KEYS
    };
    let translation = envelope_field(&object, keys).unwrap_or_default();
    let source = envelope_field(&object, SOURCE_KEYS)
        .map(str::trim)
        .filter(|source| !source.is_empty())
        .map(str::to_string);
    Some((translation.trim().to_string(), source))
}

/// Models write real line breaks and tabs inside JSON strings, which JSON forbids.
fn escape_json_string_controls(json: &str) -> Cow<'_, str> {
    if !json.contains(['\n', '\r', '\t']) {
        return Cow::Borrowed(json);
    }
    let mut escaped = String::with_capacity(json.len());
    let (mut in_string, mut after_backslash) = (false, false);
    for character in json.chars() {
        if in_string {
            match character {
                _ if after_backslash => after_backslash = false,
                '\\' => after_backslash = true,
                '"' => in_string = false,
                '\n' => {
                    escaped.push_str("\\n");
                    continue;
                }
                '\r' => {
                    escaped.push_str("\\r");
                    continue;
                }
                '\t' => {
                    escaped.push_str("\\t");
                    continue;
                }
                _ => {}
            }
        } else if character == '"' {
            in_string = true;
        }
        escaped.push(character);
    }
    Cow::Owned(escaped)
}

const REASONING_XML_TAGS: &[&str] = &["think", "thinking", "thought", "reasoning", "analysis"];
const STRICT_XML_TEXT_TAGS: &[&str] = &[
    "final_text",
    "polished_text",
    "openless_text",
    "raw_transcript",
    "audio_transcript",
    "asr_text",
];
const XML_TEXT_TAGS: &[&str] = &[
    "final_text",
    "polished_text",
    "openless_text",
    "raw_transcript",
    "audio_transcript",
    "asr_text",
    "transcript",
    "transcription",
    "output",
    "result",
    "text",
    "response",
    "final",
];
const STRICT_XML_TRANSLATION_TAGS: &[&str] = &[
    "translated_text",
    "final_translation",
    "openless_translation",
];
const XML_TRANSLATION_TAGS: &[&str] = &[
    "translated_text",
    "final_translation",
    "openless_translation",
    "translation",
    "translated",
];
const XML_SOURCE_TAGS: &[&str] = &[
    "openless_polished_source",
    "final_source",
    "polished_source",
    "source_text",
    "source",
    "original_text",
    "final_text",
    "polished_text",
    "raw_transcript",
];

/// Strip model reasoning/analysis XML blocks (`<think>`, `<thinking>`, `<thought>`,
/// `<reasoning>`, `<analysis>`) with optional attributes and case variants.
pub(crate) fn strip_reasoning_xml_blocks(text: &str) -> Cow<'_, str> {
    let mut current: Cow<'_, str> = Cow::Borrowed(text);
    for tag in REASONING_XML_TAGS {
        let stripped = strip_named_xml_blocks(current.as_ref(), tag);
        if let Cow::Owned(owned) = stripped {
            current = Cow::Owned(owned);
        }
    }
    current
}

fn strip_named_xml_blocks<'a>(text: &'a str, tag: &str) -> Cow<'a, str> {
    let mut cursor = 0;
    let mut output: Option<String> = None;

    while let Some((open_start, open_end)) = find_named_tag_open(&text[cursor..], tag) {
        let open_start = cursor + open_start;
        let open_end = cursor + open_end;
        let Some((_, close_end)) = find_named_tag_close(&text[open_end..], tag) else {
            break;
        };
        let close_end = open_end + close_end;

        output
            .get_or_insert_with(|| String::with_capacity(text.len()))
            .push_str(&text[cursor..open_start]);
        cursor = close_end;
    }

    match output {
        Some(mut output) => {
            output.push_str(&text[cursor..]);
            Cow::Owned(output)
        }
        None => Cow::Borrowed(text),
    }
}

fn find_named_tag_open(text: &str, tag: &str) -> Option<(usize, usize)> {
    let mut cursor = 0;
    while let Some(offset) = text[cursor..].find('<') {
        let start = cursor + offset;
        if let Some(end) = parse_named_tag_open_at(text, start, tag) {
            return Some((start, end));
        }
        cursor = start + '<'.len_utf8();
    }
    None
}

fn find_named_tag_close(text: &str, tag: &str) -> Option<(usize, usize)> {
    let mut cursor = 0;
    while let Some(offset) = text[cursor..].find('<') {
        let start = cursor + offset;
        if let Some(end) = parse_named_tag_close_at(text, start, tag) {
            return Some((start, end));
        }
        cursor = start + '<'.len_utf8();
    }
    None
}

fn parse_named_tag_open_at(text: &str, start: usize, tag: &str) -> Option<usize> {
    if text.as_bytes().get(start) != Some(&b'<') {
        return None;
    }
    let tag_start = start + '<'.len_utf8();
    if text.as_bytes().get(tag_start) == Some(&b'/') {
        return None;
    }
    parse_named_tag_end(text, tag_start, tag, true)
}

fn parse_named_tag_close_at(text: &str, start: usize, tag: &str) -> Option<usize> {
    if text.as_bytes().get(start) != Some(&b'<') {
        return None;
    }
    let slash = start + '<'.len_utf8();
    if text.as_bytes().get(slash) != Some(&b'/') {
        return None;
    }
    parse_named_tag_end(text, slash + '/'.len_utf8(), tag, false)
}

fn parse_named_tag_end(
    text: &str,
    tag_start: usize,
    tag: &str,
    allow_attributes: bool,
) -> Option<usize> {
    let tag_end = tag_start.checked_add(tag.len())?;
    if tag_end > text.len()
        || !text.is_char_boundary(tag_end)
        || !text[tag_start..tag_end].eq_ignore_ascii_case(tag)
    {
        return None;
    }

    let next = text.as_bytes().get(tag_end).copied()?;
    if next == b'>' {
        return Some(tag_end + 1);
    }
    if !next.is_ascii_whitespace() {
        return None;
    }

    if allow_attributes {
        let close = text[tag_end..].find('>')?;
        if text[tag_end..tag_end + close].contains('<') {
            return None;
        }
        return Some(tag_end + close + 1);
    }

    let suffix = &text[tag_end..];
    let trimmed = suffix.trim_start_matches(|c: char| c.is_ascii_whitespace());
    if trimmed.starts_with('>') {
        Some(text.len() - trimmed.len() + 1)
    } else {
        None
    }
}

/// Strip leading/trailing special audio tokens emitted by multimodal/ASR models
/// such as `<|zh|><|NEUTRAL|><|Speech|><|withitn|>` or `language Chinese<asr_text>`.
pub(crate) fn strip_special_audio_tokens(text: &str) -> &str {
    let mut current = text.trim();
    loop {
        let before = current;
        while let Some(after) = strip_leading_pipe_token(current) {
            current = after.trim_start();
        }
        while let Some(before_token) = strip_trailing_pipe_token(current) {
            current = before_token.trim_end();
        }
        if let Some(after_lang) = strip_qwen_language_asr_prefix(current) {
            current = after_lang.trim_start();
        }
        if current.len() == before.len() {
            break;
        }
    }
    current
}

fn strip_leading_pipe_token(text: &str) -> Option<&str> {
    let rest = text.strip_prefix("<|")?;
    let end = rest.find("|>")?;
    let token = &rest[..end];
    if token.is_empty()
        || token.len() > 32
        || !token
            .bytes()
            .all(|b| b.is_ascii_alphanumeric() || matches!(b, b'_' | b'-' | b'/' | b' '))
    {
        return None;
    }
    Some(&rest[end + 2..])
}

fn strip_trailing_pipe_token(text: &str) -> Option<&str> {
    let prefix = text.strip_suffix("|>")?;
    let start = prefix.rfind("<|")?;
    let token = &prefix[start + 2..];
    if token.is_empty()
        || token.len() > 32
        || !token
            .bytes()
            .all(|b| b.is_ascii_alphanumeric() || matches!(b, b'_' | b'-' | b'/' | b' '))
    {
        return None;
    }
    Some(&prefix[..start])
}

fn strip_qwen_language_asr_prefix(text: &str) -> Option<&str> {
    let mut lower_limit = text.len().min(64);
    while lower_limit > 0 && !text.is_char_boundary(lower_limit) {
        lower_limit -= 1;
    }
    let prefix_window = &text[..lower_limit];
    let asr_pos = find_ci_substr(prefix_window, "<asr_text>")?;
    let before = text[..asr_pos].trim();
    if before.is_empty() {
        return None;
    }
    // Match `language <Name>` (e.g. `language Chinese<asr_text>`).
    let mut parts = before.split_whitespace();
    let first = parts.next()?;
    if !first.eq_ignore_ascii_case("language") {
        return None;
    }
    let rest_valid = parts.all(|part| {
        !part.is_empty()
            && part
                .bytes()
                .all(|b| b.is_ascii_alphanumeric() || matches!(b, b'_' | b'-' | b':'))
    });
    if !rest_valid {
        return None;
    }
    Some(&text[asr_pos + "<asr_text>".len()..])
}

fn match_whole_xml_tag<'a>(
    text: &'a str,
    allowed: &[&'static str],
) -> Option<(&'static str, &'a str)> {
    let trimmed = text.trim();
    if !trimmed.starts_with('<') || !trimmed.ends_with('>') {
        return None;
    }
    for &tag in allowed {
        let Some(open_end) = parse_named_tag_open_at(trimmed, 0, tag) else {
            continue;
        };
        let Some((close_rel, close_end_rel)) = find_named_tag_close(&trimmed[open_end..], tag)
        else {
            continue;
        };
        let close_start = open_end + close_rel;
        let close_end = open_end + close_end_rel;
        if close_end == trimmed.len() {
            return Some((tag, trimmed[open_end..close_start].trim()));
        }
    }
    None
}

fn strip_boundary_strict_xml_tags(text: &str) -> &str {
    let mut current = text.trim();
    for _ in 0..3 {
        let before = current;
        for &tag in STRICT_XML_TEXT_TAGS {
            if let Some(open_end) = parse_named_tag_open_at(current, 0, tag) {
                current = current[open_end..].trim();
            }
            if let Some(last_lt) = current.rfind('<') {
                if let Some(close_end) = parse_named_tag_close_at(current, last_lt, tag) {
                    if close_end == current.len() {
                        current = current[..last_lt].trim();
                    }
                }
            }
        }
        if current.len() == before.len() {
            break;
        }
    }
    current
}

/// Unwrap multimodal dictation output wrapped in known XML envelope tags
/// (`<raw_transcript>...</raw_transcript>`, `<final_text>...</final_text>`, etc.),
/// reasoning blocks (`<think>`, `<analysis>`, ...), or special audio tokens
/// (`<|zh|><|Speech|>`). Returns `None` if no known envelope/tag was present so
/// ordinary text and dictated HTML/XML (`<div>...</div>`) stay untouched.
pub(crate) fn unwrap_xml_text_envelope(content: &str, lenient: bool) -> Option<String> {
    let original = content.trim();
    let without_reasoning = strip_reasoning_xml_blocks(original);
    let mut current = strip_special_audio_tokens(without_reasoning.as_ref());
    let allowed = if lenient {
        XML_TEXT_TAGS
    } else {
        STRICT_XML_TEXT_TAGS
    };
    let mut changed = without_reasoning.as_ref().trim() != original || current != without_reasoning.as_ref().trim();

    for _ in 0..3 {
        if let Some((_, inner)) = match_whole_xml_tag(current, allowed) {
            current = strip_special_audio_tokens(inner);
            changed = true;
        } else {
            break;
        }
    }

    let after_boundary = strip_boundary_strict_xml_tags(current);
    if after_boundary.len() != current.len() {
        current = strip_special_audio_tokens(after_boundary);
        changed = true;
    }

    changed.then(|| current.trim().to_string())
}

/// Parse a sequence of top-level XML tag blocks (`<source>...</source><translation>...</translation>`).
fn parse_xml_tag_blocks<'a>(
    text: &'a str,
    allowed: &[&'static str],
) -> Option<Vec<(&'static str, &'a str)>> {
    let mut rest = text.trim();
    if !rest.starts_with('<') {
        return None;
    }
    let mut blocks = Vec::new();
    while !rest.is_empty() {
        let mut matched = None;
        for &tag in allowed {
            let Some(open_end) = parse_named_tag_open_at(rest, 0, tag) else {
                continue;
            };
            let Some((close_rel, close_end_rel)) = find_named_tag_close(&rest[open_end..], tag)
            else {
                continue;
            };
            let inner = rest[open_end..open_end + close_rel].trim();
            matched = Some((tag, inner, open_end + close_end_rel));
            break;
        }
        let (tag, inner, end) = matched?;
        blocks.push((tag, inner));
        rest = rest[end..].trim_start();
    }
    (!blocks.is_empty()).then_some(blocks)
}

/// Extract translation and optional polished source when a model wraps a
/// translation reply in known XML tags (e.g.
/// `<polished_source>你好</polished_source><translated_text>Hello</translated_text>`).
pub(crate) fn unwrap_xml_translation_envelope(
    content: &str,
    lenient: bool,
) -> Option<(String, Option<String>)> {
    let without_reasoning = strip_reasoning_xml_blocks(content.trim());
    let cleaned = strip_special_audio_tokens(without_reasoning.as_ref());
    let translation_tags = if lenient {
        XML_TRANSLATION_TAGS
    } else {
        STRICT_XML_TRANSLATION_TAGS
    };
    let mut all_tags: Vec<&'static str> = Vec::with_capacity(
        translation_tags.len() + XML_SOURCE_TAGS.len() + REASONING_XML_TAGS.len(),
    );
    all_tags.extend_from_slice(translation_tags);
    if lenient {
        all_tags.extend_from_slice(XML_SOURCE_TAGS);
    }
    all_tags.extend_from_slice(REASONING_XML_TAGS);
    let blocks = parse_xml_tag_blocks(cleaned, &all_tags)?;

    let find_first = |wanted: &[&str]| -> Option<String> {
        let mut empty_match = false;
        for key in wanted {
            for (tag, inner) in &blocks {
                if tag.eq_ignore_ascii_case(key) {
                    let trimmed = strip_special_audio_tokens(inner).trim();
                    if !trimmed.is_empty() {
                        return Some(trimmed.to_string());
                    }
                    empty_match = true;
                }
            }
        }
        empty_match.then(String::new)
    };

    let translation = find_first(translation_tags).unwrap_or_default();
    let source = find_first(XML_SOURCE_TAGS).filter(|s| !s.is_empty());
    Some((translation, source))
}

/// Strip model reasoning blocks so only the final polished text is inserted.
///
/// Thinking-capable OpenAI-compatible models commonly return their reasoning in
/// `<think>...</think>` before the final answer. Match only explicit `think`
/// tags, with optional attributes and ASCII casing variants, so normal prose is
/// left untouched.
fn strip_thinking_blocks(text: &str) -> Cow<'_, str> {
    let mut cursor = 0;
    let mut output: Option<String> = None;

    while let Some((open_start, open_end)) = find_think_open(&text[cursor..]) {
        let open_start = cursor + open_start;
        let open_end = cursor + open_end;
        let Some((_, close_end)) = find_think_close(&text[open_end..]) else {
            break;
        };
        let close_end = open_end + close_end;

        output
            .get_or_insert_with(|| String::with_capacity(text.len()))
            .push_str(&text[cursor..open_start]);
        cursor = close_end;
    }

    match output {
        Some(mut output) => {
            output.push_str(&text[cursor..]);
            Cow::Owned(output)
        }
        None => Cow::Borrowed(text),
    }
}

fn find_think_open(text: &str) -> Option<(usize, usize)> {
    let mut cursor = 0;
    while let Some(offset) = text[cursor..].find('<') {
        let start = cursor + offset;
        if let Some(end) = parse_think_open_at(text, start) {
            return Some((start, end));
        }
        cursor = start + '<'.len_utf8();
    }
    None
}

fn find_think_close(text: &str) -> Option<(usize, usize)> {
    let mut cursor = 0;
    while let Some(offset) = text[cursor..].find('<') {
        let start = cursor + offset;
        if let Some(end) = parse_think_close_at(text, start) {
            return Some((start, end));
        }
        cursor = start + '<'.len_utf8();
    }
    None
}

fn parse_think_open_at(text: &str, start: usize) -> Option<usize> {
    let tag_start = start + '<'.len_utf8();
    if text.as_bytes().get(tag_start) == Some(&b'/') {
        return None;
    }
    parse_think_tag_end(text, tag_start, true)
}

fn parse_think_close_at(text: &str, start: usize) -> Option<usize> {
    let slash = start + '<'.len_utf8();
    if text.as_bytes().get(slash) != Some(&b'/') {
        return None;
    }
    parse_think_tag_end(text, slash + '/'.len_utf8(), false)
}

fn parse_think_tag_end(text: &str, tag_start: usize, allow_attributes: bool) -> Option<usize> {
    let tag_end = tag_start.checked_add("think".len())?;
    if tag_end > text.len() || !text[tag_start..tag_end].eq_ignore_ascii_case("think") {
        return None;
    }

    let next = text.as_bytes().get(tag_end).copied()?;
    if next == b'>' {
        return Some(tag_end + 1);
    }
    if !next.is_ascii_whitespace() {
        return None;
    }

    if allow_attributes {
        return text[tag_end..].find('>').map(|offset| tag_end + offset + 1);
    }

    let suffix = &text[tag_end..];
    let trimmed = suffix.trim_start_matches(|c: char| c.is_ascii_whitespace());
    if trimmed.starts_with('>') {
        Some(text.len() - trimmed.len() + 1)
    } else {
        None
    }
}

fn strip_markdown_fence(text: &str) -> &str {
    if !(text.starts_with("```") && text.ends_with("```")) {
        return text;
    }
    let mut lines: Vec<&str> = text.lines().collect();
    if lines.len() < 2 {
        return text;
    }
    lines.remove(0);
    lines.pop();
    // Re-borrow as &str by stitching is impossible without alloc; fallback to
    // returning the original slice if the cheap path can't strip.
    // Find the byte offsets of the first newline and the last fence to slice in place.
    let after_first_line = match text.find('\n') {
        Some(i) => i + 1,
        None => return text,
    };
    let before_last_fence = match text.rfind("```") {
        Some(i) => i,
        None => return text,
    };
    if before_last_fence <= after_first_line {
        return text;
    }
    text[after_first_line..before_last_fence].trim_matches(['\n', ' ', '\t', '\r'].as_ref())
}

/// Known introduction phrases that some models prepend even when prompted not to.
const LEADING_BOILERPLATE_PREFIXES: &[&str] = &[
    "根据您给的内容",
    "根据您提供的内容",
    "根据你给的内容",
    "根据你提供的内容",
    "以下是整理后的内容",
    "以下是优化后的内容",
    "以下为整理后的内容",
    "以下是结构化整理后的内容",
    "我整理如下",
    "我已整理如下",
    "整理如下",
    "优化如下",
    "结构化整理如下",
];

const BOILERPLATE_END_CHARS: &[char] = &['。', '：', ':', '，', ',', '\n'];

fn strip_leading_boilerplate(text: &str) -> &str {
    for prefix in LEADING_BOILERPLATE_PREFIXES {
        if let Some(after_prefix) = text.strip_prefix(prefix) {
            // Trim characters after the prefix up to (and including) the first
            // sentence-ending punctuation or newline.
            for (idx, c) in after_prefix.char_indices() {
                if BOILERPLATE_END_CHARS.contains(&c) {
                    let cut = prefix.len() + idx + c.len_utf8();
                    return &text[cut..];
                }
            }
            // No terminator: drop the prefix only.
            return after_prefix;
        }
    }
    text
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn clean_polish_output_strips_think_tag_block() {
        let content =
            "<think>先分析用户意图。\n这里可能很长。</think>\n\n请明天上午十点提醒我开会。";

        assert_eq!(clean_polish_output(content), "请明天上午十点提醒我开会。");
    }

    #[test]
    fn clean_polish_output_strips_think_tag_with_attributes_and_case() {
        let content = r#"<THINK reason="true">hidden</THINK>
最终文本。"#;

        assert_eq!(clean_polish_output(content), "最终文本。");
    }

    #[test]
    fn clean_polish_output_strips_multiple_think_blocks() {
        let content = "<think>one</think>第一句。<think>two</think>第二句。";

        assert_eq!(clean_polish_output(content), "第一句。第二句。");
    }

    #[test]
    fn strip_thinking_blocks_ignores_non_think_and_unclosed_tags() {
        assert!(matches!(
            strip_thinking_blocks("普通文本"),
            Cow::Borrowed(_)
        ));
        assert_eq!(
            strip_thinking_blocks("<thinking>保留</thinking>正文"),
            "<thinking>保留</thinking>正文"
        );
        assert_eq!(
            strip_thinking_blocks("<think>未闭合正文"),
            "<think>未闭合正文"
        );
    }

    #[test]
    fn adjacent_near_duplicate_detector_reports_only_metadata() {
        let findings = find_adjacent_near_duplicates(
            "这个问题需要及时处理，避免重复内容。这个问题需要及时处理，避免出现重复内容。",
        );

        assert_eq!(findings.len(), 1);
        assert!(findings[0].left_chars >= NEAR_DUPLICATE_MIN_CHARS);
        assert!(findings[0].right_chars > findings[0].left_chars);
        assert!(findings[0].length_adjusted_similarity >= 0.9);
    }

    #[test]
    fn adjacent_near_duplicate_detector_does_not_treat_short_or_distinct_text_as_duplicate() {
        assert!(find_adjacent_near_duplicates("非常非常重要。").is_empty());
        assert!(
            find_adjacent_near_duplicates("第一段内容完全不同。第二段也完全不一样。").is_empty()
        );
    }

    #[test]
    fn near_duplicate_observation_never_changes_cleaned_text() {
        let content = "这个问题需要及时处理，避免重复内容。这个问题需要及时处理，避免重复内容。";
        assert_eq!(find_adjacent_near_duplicates(content).len(), 1);
        assert_eq!(clean_polish_output(content), content);
    }

    #[test]
    fn adjacent_near_duplicates_support_english_sentence_endings() {
        for separator in [". ", "! ", "? ", "\n"] {
            let text = format!(
                "Please submit the final report today{separator}Please submit the final report today."
            );
            assert_eq!(
                find_adjacent_near_duplicates(&text).len(),
                1,
                "{separator:?}"
            );
        }
        assert_eq!(
            find_adjacent_near_duplicates(
                "Please submit the final report today. Please submit the revised final report today."
            ).len(),
            1
        );
    }

    #[test]
    fn sentence_boundaries_preserve_decimals_and_abbreviations() {
        assert_eq!(
            sentence_like_segments("Dr. A. Smith paid 3.14 dollars, e.g. in cash. Next sentence."),
            [
                "Dr. A. Smith paid 3.14 dollars, e.g. in cash.",
                "Next sentence."
            ]
        );
        assert_eq!(
            sentence_like_segments("The price is 3.14. Next sentence."),
            ["The price is 3.14.", "Next sentence."]
        );
    }

    #[test]
    fn json_text_envelope_unwraps_shapes_returned_by_audio_models() {
        let unwrap = |content: &str| unwrap_json_text_envelope(content, true);
        assert_eq!(
            unwrap(r#"{"final_text": "你好。"}"#).as_deref(),
            Some("你好。")
        );
        assert_eq!(
            unwrap("{\"final_text\":\"标题：\\n\\n1. 第一项\"}").as_deref(),
            Some("标题：\n\n1. 第一项")
        );
        // Real line breaks inside the string are not valid JSON but still a wrapper.
        assert_eq!(
            unwrap("{\n  \"final_text\": \"第一行\n第二行\"\n}").as_deref(),
            Some("第一行\n第二行")
        );
        assert_eq!(
            unwrap(r#" {"raw_transcript": "原话"} "#).as_deref(),
            Some("原话")
        );
        assert_eq!(
            unwrap(r#"{"original_text": "原文", "final_text": "整理后"}"#).as_deref(),
            Some("整理后")
        );
        // Empty higher-priority key falls back to the next non-empty text key.
        assert_eq!(
            unwrap(r#"{"final_text": " ", "raw_transcript": "你好"}"#).as_deref(),
            Some("你好")
        );
        // Known keys win regardless of key order or other metadata keys.
        assert_eq!(
            unwrap(r#"{"final_output_language": "简体中文", "final_text": "你好"}"#).as_deref(),
            Some("你好")
        );
        assert_eq!(
            unwrap(r#"{"final": "整理后", "confidence": 0.55}"#).as_deref(),
            Some("整理后")
        );
        assert_eq!(
            unwrap(r#"{"项目启动请求": "请再次启动项目。"}"#).as_deref(),
            Some("请再次启动项目。")
        );
        // Braces around one quoted string are not valid JSON but are still a wrapper.
        assert_eq!(
            unwrap(r#"{"现在 .env 文件已经完整了。"}"#).as_deref(),
            Some("现在 .env 文件已经完整了。")
        );
        // A recognized envelope without text is reported as empty, not left as JSON.
        assert_eq!(unwrap(r#"{"final_text": "  "}"#).as_deref(), Some(""));
        // Inside the requested format only distinctive keys count.
        let strict = |content: &str| unwrap_json_text_envelope(content, false);
        assert_eq!(strict(r#"{"final_text": "你好"}"#).as_deref(), Some("你好"));
    }

    #[test]
    fn json_text_envelope_leaves_other_text_alone() {
        for content in [
            "普通文本",
            r#"{"env"} 文件就是环境配置文件。"#,
            "{\"这里面\"这部分不太通顺，整理如下：}\n\n正文",
            r#"{"steps": ["a", "b"]}"#,
            r#"{"final_text": 1}"#,
            r#"{"a": "一", "b": "二"}"#,
            "{}",
        ] {
            assert_eq!(unwrap_json_text_envelope(content, true), None, "{content}");
        }
        // Strict mode keeps dictated JSON, including generic or suffixed keys.
        for content in [
            r#"{"name": "Alice"}"#,
            r#"{"apple"}"#,
            r#"{"text": "hello"}"#,
            r#"{"display_text": "hello"}"#,
        ] {
            assert_eq!(unwrap_json_text_envelope(content, false), None, "{content}");
        }
    }

    #[test]
    fn json_translation_envelope_keeps_the_source_and_never_substitutes_it() {
        let unwrap = |content: &str| unwrap_json_translation_envelope(content, true);
        let pair = |translation: &str, source: Option<&str>| {
            Some((translation.to_string(), source.map(str::to_string)))
        };
        assert_eq!(
            unwrap(r#"{"final_text": "你好", "translated_text": "Hello"}"#),
            pair("Hello", Some("你好"))
        );
        assert_eq!(
            unwrap(r#"{"final_source": "你好", "final_translation": "Hello"}"#),
            pair("Hello", Some("你好"))
        );
        assert_eq!(
            unwrap(
                r#"{"[[OPENLESS_POLISHED_SOURCE]]": "你好", "[[OPENLESS_TRANSLATION]]": "Hello"}"#
            ),
            pair("Hello", Some("你好"))
        );
        assert_eq!(
            unwrap(r#"{"translated_from": "zh", "translation": "Hello"}"#),
            pair("Hello", None)
        );
        // Without a translation field the source is not used as the translation.
        assert_eq!(unwrap(r#"{"raw_transcript": "你好"}"#), pair("", Some("你好")));
        assert_eq!(unwrap(r#"{"final_text": "你好"}"#), pair("", Some("你好")));
        assert_eq!(
            unwrap_json_translation_envelope(r#"{"translation": "Hello"}"#, false),
            pair("", None)
        );
        assert_eq!(unwrap("Hello"), None);
    }

    #[test]
    fn xml_text_envelope_unwraps_tags_and_preserves_dictated_html() {
        assert_eq!(
            unwrap_xml_text_envelope("<raw_transcript>\n你好，世界。\n</raw_transcript>", true)
                .as_deref(),
            Some("你好，世界。")
        );
        assert_eq!(
            unwrap_xml_text_envelope(
                "<analysis>check audio</analysis>\n<final_text>明天十点开会。</final_text>",
                true
            )
            .as_deref(),
            Some("明天十点开会。")
        );
        assert_eq!(
            unwrap_xml_text_envelope(
                "<|zh|><|NEUTRAL|><|Speech|><|withitn|>你好，世界。",
                true
            )
            .as_deref(),
            Some("你好，世界。")
        );
        assert_eq!(
            unwrap_xml_text_envelope("language Chinese<asr_text>你好，世界。", true).as_deref(),
            Some("你好，世界。")
        );
        assert_eq!(
            unwrap_xml_text_envelope("<raw_transcript>\n只有开标签，流断了。", false).as_deref(),
            Some("只有开标签，流断了。")
        );
        // Dictated HTML/XML tags and ordinary prose stay untouched.
        for kept in [
            "普通文本",
            "<div>hello</div>",
            "<span class=\"x\">hello</span>",
            "Afinal_text>不是标签",
        ] {
            assert_eq!(unwrap_xml_text_envelope(kept, true), None, "{kept}");
        }
        // Generic <output>/<text> tags are preserved in strict mode.
        assert_eq!(
            unwrap_xml_text_envelope("<text>hello</text>", false),
            None
        );
        assert_eq!(
            unwrap_xml_text_envelope("<text>hello</text>", true).as_deref(),
            Some("hello")
        );
    }

    #[test]
    fn xml_translation_envelope_extracts_target_and_source() {
        assert_eq!(
            unwrap_xml_translation_envelope(
                "<polished_source>你好。</polished_source>\n<translated_text>Hello.</translated_text>",
                true
            ),
            Some(("Hello.".to_string(), Some("你好。".to_string())))
        );
        assert_eq!(
            unwrap_xml_translation_envelope("<raw_transcript>你好。</raw_transcript>", true),
            Some((String::new(), Some("你好。".to_string())))
        );
        assert_eq!(
            unwrap_xml_translation_envelope("<div>Hello.</div>", true),
            None
        );
    }
}
