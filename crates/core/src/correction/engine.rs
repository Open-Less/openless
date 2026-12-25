//! Correction rule validation and deterministic application engine.

use std::borrow::Cow;

use crate::errors::BackendError;
use crate::types::CorrectionRule;

use super::regex_cache::{self, MAX_PATTERN_BYTES, MAX_REPLACEMENT_BYTES};

const NUM_TOKEN: &str = "{num}";
const MAX_EXPANDED_OUTPUT_BYTES: usize = 4 * 1024 * 1024;

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum RuleSpec<'a> {
    Literal(&'a str),
    NumWildcard { prefix: &'a str, suffix: &'a str },
    Regex(&'a str),
}

fn parse_rule_spec<'a>(
    pattern: &'a str,
    replacement: &str,
    is_regex: bool,
) -> Result<RuleSpec<'a>, BackendError> {
    if is_regex {
        if pattern.trim().is_empty() {
            return Err(regex_cache::syntax_error(
                "empty_regex",
                "regex pattern is empty",
            ));
        }
        if pattern.len() > MAX_PATTERN_BYTES {
            return Err(regex_cache::syntax_error(
                "pattern_too_long",
                format!("regex pattern exceeds {MAX_PATTERN_BYTES} bytes"),
            ));
        }
        if replacement.len() > MAX_REPLACEMENT_BYTES {
            return Err(regex_cache::syntax_error(
                "replacement_too_long",
                format!("regex replacement exceeds {MAX_REPLACEMENT_BYTES} bytes"),
            ));
        }
        return Ok(RuleSpec::Regex(pattern));
    }
    if pattern.is_empty() {
        return Err(regex_cache::syntax_error(
            "empty_pattern",
            "correction rule pattern is empty",
        ));
    }
    match pattern.matches(NUM_TOKEN).count() {
        0 if !replacement.contains(NUM_TOKEN) => Ok(RuleSpec::Literal(pattern)),
        1 => {
            let (prefix, suffix) = pattern
                .split_once(NUM_TOKEN)
                .filter(|(p, s)| !p.is_empty() || !s.is_empty())
                .ok_or_else(|| {
                    regex_cache::syntax_error(
                        "unsupported_num_wildcard",
                        "unsupported correction rule syntax",
                    )
                })?;
            Ok(RuleSpec::NumWildcard { prefix, suffix })
        }
        _ => Err(regex_cache::syntax_error(
            "unsupported_num_wildcard",
            "unsupported correction rule syntax",
        )),
    }
}

/// Validate a non-regex (literal or `{num}` wildcard) correction rule.
pub fn validate_correction_rule_syntax(
    pattern: &str,
    replacement: &str,
) -> Result<(), BackendError> {
    validate_rule_syntax(pattern, replacement, false)
}

/// Validate a correction rule for either literal/`{num}` or regex mode.
pub fn validate_rule_syntax(
    pattern: &str,
    replacement: &str,
    is_regex: bool,
) -> Result<(), BackendError> {
    if let RuleSpec::Regex(expr) = parse_rule_spec(pattern, replacement, is_regex)? {
        regex_cache::get_or_compile(expr, replacement)?;
    }
    Ok(())
}

/// Apply all enabled correction rules sequentially, leaving text untouched for
/// disabled, invalid, or over-budget rules.
pub fn apply_correction_rules(text: &str, rules: &[CorrectionRule]) -> String {
    let mut current = Cow::Borrowed(text);
    for rule in rules {
        if !rule.enabled {
            continue;
        }
        let pattern = rule.pattern.trim();
        if pattern.is_empty() {
            continue;
        }
        if let Some(updated) = apply_one(current.as_ref(), pattern, &rule.replacement, rule.is_regex)
        {
            current = Cow::Owned(updated);
        }
    }
    current.into_owned()
}

/// Apply a single literal or `{num}` wildcard pattern. Never executes regexes so
/// literal callers such as `edit_plan::EditOperation::LiteralReplace` stay safe.
pub fn apply_rule(text: &str, pattern: &str, replacement: &str) -> String {
    apply_one(text, pattern, replacement, false).unwrap_or_else(|| text.to_string())
}

fn apply_one(text: &str, pattern: &str, replacement: &str, is_regex: bool) -> Option<String> {
    match parse_rule_spec(pattern, replacement, is_regex).ok()? {
        RuleSpec::Literal(literal) => apply_literal(text, literal, replacement),
        RuleSpec::NumWildcard { prefix, suffix } => {
            apply_num_rule(text, prefix, suffix, replacement)
        }
        RuleSpec::Regex(expr) => apply_regex_rule(text, expr, replacement),
    }
}

fn max_expanded_bytes(input_len: usize) -> usize {
    input_len
        .saturating_mul(4)
        .max(input_len.saturating_add(64 * 1024))
        .min(input_len.saturating_add(MAX_EXPANDED_OUTPUT_BYTES))
}

fn push_chunk(
    output: &mut Option<String>,
    text: &str,
    cursor: &mut usize,
    start: usize,
    end: usize,
    replacement: &str,
    budget: usize,
) -> bool {
    let prefix_start = if output.is_some() { *cursor } else { 0 };
    let unmatched = &text[prefix_start..start];
    let current_len = output.as_ref().map_or(0, String::len);
    if current_len
        .saturating_add(unmatched.len())
        .saturating_add(replacement.len())
        > budget
    {
        log::warn!("[correction] rule output exceeded {budget} byte budget");
        return false;
    }
    let out = output.get_or_insert_with(|| String::with_capacity(text.len()));
    out.push_str(unmatched);
    out.push_str(replacement);
    *cursor = end;
    true
}

fn finish_output(
    output: Option<String>,
    text: &str,
    cursor: usize,
    budget: usize,
) -> Option<String> {
    let mut out = output?;
    let tail = &text[cursor..];
    if out.len().saturating_add(tail.len()) > budget {
        log::warn!("[correction] rule output exceeded {budget} byte budget");
        return None;
    }
    out.push_str(tail);
    (out != text).then_some(out)
}

fn apply_literal(text: &str, pattern: &str, replacement: &str) -> Option<String> {
    let budget = max_expanded_bytes(text.len());
    let mut output: Option<String> = None;
    let mut cursor = 0usize;
    for (start, matched) in text.match_indices(pattern) {
        if !push_chunk(
            &mut output,
            text,
            &mut cursor,
            start,
            start + matched.len(),
            replacement,
            budget,
        ) {
            return None;
        }
    }
    finish_output(output, text, cursor, budget)
}

fn apply_num_rule(text: &str, prefix: &str, suffix: &str, replacement: &str) -> Option<String> {
    let budget = max_expanded_bytes(text.len());
    // When `prefix` is empty, starts with a non-number char, or is all number chars,
    // a later match inside a failed maximal number run ends at the same `token_end`.
    let can_skip_failed_run = prefix
        .chars()
        .next()
        .is_none_or(|ch| !is_number_char(ch))
        || prefix.chars().all(is_number_char);

    let mut output: Option<String> = None;
    let mut cursor = 0usize;
    let mut expanded = String::new();
    while cursor < text.len() {
        let Some((match_start, token_start)) = next_prefix_match(text, cursor, prefix) else {
            break;
        };
        let Some(token_end) = consume_number_token(text, token_start) else {
            let next = next_char_boundary(text, match_start);
            if let Some(out) = output.as_mut() {
                out.push_str(&text[cursor..next]);
            }
            cursor = next;
            continue;
        };
        if !text[token_end..].starts_with(suffix) {
            let next = if can_skip_failed_run {
                token_end
            } else {
                next_char_boundary(text, match_start)
            };
            if let Some(out) = output.as_mut() {
                out.push_str(&text[cursor..next]);
            }
            cursor = next;
            continue;
        }
        let number = &text[token_start..token_end];
        expanded.clear();
        let mut rest = replacement;
        while let Some(pos) = rest.find(NUM_TOKEN) {
            expanded.push_str(&rest[..pos]);
            expanded.push_str(number);
            rest = &rest[pos + NUM_TOKEN.len()..];
        }
        expanded.push_str(rest);
        if !push_chunk(
            &mut output,
            text,
            &mut cursor,
            match_start,
            token_end + suffix.len(),
            &expanded,
            budget,
        ) {
            return None;
        }
    }
    finish_output(output, text, cursor, budget)
}

fn apply_regex_rule(text: &str, pattern: &str, replacement: &str) -> Option<String> {
    let compiled = regex_cache::get_or_compile(pattern, replacement).ok()?;
    let budget = max_expanded_bytes(text.len());
    let mut output: Option<String> = None;
    let mut cursor = 0usize;

    if !replacement.contains('$') {
        for m in compiled.regex.find_iter(text) {
            if !push_chunk(&mut output, text, &mut cursor, m.start(), m.end(), replacement, budget) {
                return None;
            }
        }
    } else {
        let mut expanded = String::new();
        for caps in compiled.regex.captures_iter(text) {
            let Some(whole) = caps.get(0) else { continue };
            let prefix_start = if output.is_some() { cursor } else { 0 };
            let used = output.as_ref().map_or(0, String::len) + (whole.start() - prefix_start);
            let remaining = budget.saturating_sub(used);
            // Bound worst-case single-match amplification before `caps.expand` allocates.
            if compiled
                .capture_refs
                .saturating_mul(whole.len())
                .saturating_add(replacement.len())
                > remaining
            {
                log::warn!("[correction] regex expansion exceeded {budget} byte budget");
                return None;
            }
            expanded.clear();
            caps.expand(replacement, &mut expanded);
            if !push_chunk(
                &mut output,
                text,
                &mut cursor,
                whole.start(),
                whole.end(),
                &expanded,
                budget,
            ) {
                return None;
            }
        }
    }
    finish_output(output, text, cursor, budget)
}

fn next_prefix_match(text: &str, cursor: usize, prefix: &str) -> Option<(usize, usize)> {
    if prefix.is_empty() {
        let start = text[cursor..]
            .char_indices()
            .find_map(|(offset, ch)| is_number_char(ch).then_some(cursor + offset))?;
        return Some((start, start));
    }
    let start = cursor + text[cursor..].find(prefix)?;
    Some((start, start + prefix.len()))
}

fn consume_number_token(text: &str, start: usize) -> Option<usize> {
    let mut end = start;
    for (offset, ch) in text[start..].char_indices() {
        if !is_number_char(ch) {
            break;
        }
        end = start + offset + ch.len_utf8();
    }
    (end > start).then_some(end)
}

fn is_number_char(ch: char) -> bool {
    ch.is_ascii_digit()
        || matches!(
            ch,
            '零' | '〇'
                | '一'
                | '二'
                | '两'
                | '兩'
                | '三'
                | '四'
                | '五'
                | '六'
                | '七'
                | '八'
                | '九'
                | '十'
                | '百'
                | '千'
                | '万'
                | '萬'
                | '亿'
                | '億'
                | '几'
                | '幾'
        )
}

fn next_char_boundary(text: &str, start: usize) -> usize {
    text[start..]
        .chars()
        .next()
        .map_or(text.len(), |ch| start + ch.len_utf8())
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::errors::BackendErrorCode;
    use crate::types::RuleSource;

    fn literal(pattern: &str, replacement: &str) -> CorrectionRule {
        CorrectionRule {
            id: "rule".into(),
            pattern: pattern.into(),
            replacement: replacement.into(),
            enabled: true,
            created_at: String::new(),
            source: RuleSource::Manual,
            is_regex: false,
        }
    }

    fn regex_rule(pattern: &str, replacement: &str) -> CorrectionRule {
        CorrectionRule {
            is_regex: true,
            ..literal(pattern, replacement)
        }
    }

    #[test]
    fn literal_and_num_rules_keep_legacy_semantics_and_linear_scan() {
        let rules = vec![
            literal("几粒", "几例"),
            literal("regex:(a)", "$1"),
            literal("c++", "C++"),
            literal("{num}粒", "{num}例"),
        ];
        assert_eq!(
            apply_correction_rules("几粒 regex:(a) c++ 2粒 两粒 幾粒", &rules),
            "几例 $1 C++ 2例 两例 幾例"
        );
        assert_eq!(apply_rule("regex:(a)", "regex:(a)", "$1"), "$1");
        assert_eq!(apply_rule("abc", "", "X"), "abc");
        assert_eq!(apply_rule("1a21a3c", "1a{num}c", "X{num}Y"), "1a2X3Y");
        assert_eq!(apply_rule("第x第10粒", "第{num}粒", "第{num}例"), "第x第10例");
        let long_digits = "1".repeat(80_000);
        assert_eq!(apply_rule(&long_digits, "{num}粒", "{num}例"), long_digits);
    }

    #[test]
    fn regex_rules_support_captures_flags_zero_width_and_budgets() {
        let rules = vec![
            regex_rule(r"(\d+)\s*粒", "$1例"),
            regex_rule(r"(?i)(?-u:\b)open\s+less(?-u:\b)", "OpenLess"),
            regex_rule(r"(?<val>\d+)\s*美元", "$$${val} USD"),
            regex_rule(r"\[(.+?)\]", "($01)"),
            regex_rule(r"foo", "{num}"),
        ];
        assert_eq!(
            apply_correction_rules("2 粒 和open LESS记录 50美元 [ok] foo", &rules),
            "2例 和OpenLess记录 $50 USD (ok) {num}"
        );

        for (pattern, replacement, input) in [
            ("^", "> ", "hello"),
            ("(?:)", "|", "ab"),
            (r"(\d+) dollars", "US$ $1", "5 dollars"),
            (r"(\d+) dollars", "$1$", "5 dollars"),
        ] {
            let re = regex::Regex::new(pattern).unwrap();
            let expected = re.replace_all(input, replacement).into_owned();
            assert_eq!(
                apply_correction_rules(input, &[regex_rule(pattern, replacement)]),
                expected
            );
        }

        // Single-match and multi-match amplification budgets fail closed to original text.
        let bomb_input = "a".repeat(2_000);
        assert_eq!(
            apply_correction_rules(&bomb_input, &[regex_rule("a", &"x".repeat(4_000))]),
            bomb_input
        );
        let big = "a".repeat(100_000);
        assert_eq!(
            apply_correction_rules(&big, &[regex_rule("(.*)", &"$1".repeat(20))]),
            big
        );
    }

    #[test]
    fn validates_syntax_and_capture_refs_and_skips_invalid_rules() {
        assert!(validate_rule_syntax("{num}粒", "{num}例", false).is_ok());
        assert!(validate_rule_syntax("regex:(a)", "$1", false).is_ok());

        for (pattern, replacement, is_regex, reason) in [
            ("", "x", false, "empty_pattern"),
            ("{num}", "{num}例", false, "unsupported_num_wildcard"),
            ("{num}到{num}粒", "{num}例", false, "unsupported_num_wildcard"),
            ("几粒", "{num}例", false, "unsupported_num_wildcard"),
            ("   ", "x", true, "empty_regex"),
            ("(unclosed", "$1", true, "invalid_regex"),
            (r"(a)\1", "$1", true, "invalid_regex"),
            ("a{5}{5}{5}{5}{5}{5}", "b", true, "regex_too_complex"),
            (r"(\d+)粒", "$2例", true, "capture_index_out_of_range"),
            (r"(\d+)粒", "$1a", true, "unknown_capture_group"),
            (r"(?<n>\d+)粒", "${missing}例", true, "unknown_capture_group"),
            (r"(\d+)粒", "${1", true, "unclosed_replacement_ref"),
            (r"(\d+)粒", "${}", true, "invalid_replacement_ref"),
        ] {
            let err = validate_rule_syntax(pattern, replacement, is_regex).unwrap_err();
            assert_eq!(err.code, BackendErrorCode::InvalidArgument, "{pattern}");
            assert_eq!(
                err.details.as_ref().and_then(|d| d["reason"].as_str()),
                Some(reason),
                "unexpected error for ({pattern:?}, {replacement:?}, {is_regex}): {err:?}"
            );
        }

        let hint = validate_rule_syntax(r"(\d+)", "$1a", true).unwrap_err();
        assert_eq!(hint.details.as_ref().unwrap()["hint"], "${1}a");

        let mut disabled = regex_rule(r"(\d+)粒", "$1例");
        disabled.enabled = false;
        let rules = vec![
            disabled,
            literal("几粒", "{num}例"),
            regex_rule("(broken", "$1"),
            regex_rule(r"(\d+)", "$9"),
        ];
        assert_eq!(apply_correction_rules("几粒和10粒", &rules), "几粒和10粒");
    }
}
