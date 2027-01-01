//! Correction rule syntax validation and deterministic application engine.

use std::borrow::Cow;

use regex::Regex;

use super::regex_cache::{self, MAX_PATTERN_BYTES, MAX_REPLACEMENT_BYTES};
use super::{CorrectionRule, CorrectionRuleError, CorrectionRuleErrorReason};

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
) -> Result<RuleSpec<'a>, CorrectionRuleError> {
    if is_regex {
        if pattern.trim().is_empty() {
            return Err(CorrectionRuleError::simple(
                CorrectionRuleErrorReason::EmptyRegex,
                Some(0),
            ));
        }
        if pattern.len() > MAX_PATTERN_BYTES {
            return Err(CorrectionRuleError::limit(
                CorrectionRuleErrorReason::PatternTooLong,
                Some(MAX_PATTERN_BYTES),
                MAX_PATTERN_BYTES,
                None,
            ));
        }
        if replacement.len() > MAX_REPLACEMENT_BYTES {
            return Err(CorrectionRuleError::limit(
                CorrectionRuleErrorReason::ReplacementTooLong,
                Some(MAX_REPLACEMENT_BYTES),
                MAX_REPLACEMENT_BYTES,
                None,
            ));
        }
        return Ok(RuleSpec::Regex(pattern));
    }
    if pattern.is_empty() {
        return Err(CorrectionRuleError::simple(
            CorrectionRuleErrorReason::EmptyPattern,
            Some(0),
        ));
    }
    let Some(first_pos) = pattern.find(NUM_TOKEN) else {
        if let Some(rep_pos) = replacement.find(NUM_TOKEN) {
            return Err(CorrectionRuleError::simple(
                CorrectionRuleErrorReason::UnsupportedNumWildcard,
                Some(rep_pos),
            ));
        }
        return Ok(RuleSpec::Literal(pattern));
    };
    let rest_offset = first_pos + NUM_TOKEN.len();
    if let Some(rel_second) = pattern[rest_offset..].find(NUM_TOKEN) {
        return Err(CorrectionRuleError::simple(
            CorrectionRuleErrorReason::UnsupportedNumWildcard,
            Some(rest_offset + rel_second),
        ));
    }
    let prefix = &pattern[..first_pos];
    let suffix = &pattern[rest_offset..];
    if prefix.is_empty() && suffix.is_empty() {
        return Err(CorrectionRuleError::simple(
            CorrectionRuleErrorReason::UnsupportedNumWildcard,
            Some(0),
        ));
    }
    Ok(RuleSpec::NumWildcard { prefix, suffix })
}

/// Validate a non-regex (literal or `{num}` wildcard) correction rule.
pub fn validate_correction_rule_syntax(
    pattern: &str,
    replacement: &str,
) -> Result<(), CorrectionRuleError> {
    validate_rule_syntax(pattern, replacement, false)
}

/// Validate a correction rule for either literal/`{num}` or regex mode.
pub fn validate_rule_syntax(
    pattern: &str,
    replacement: &str,
    is_regex: bool,
) -> Result<(), CorrectionRuleError> {
    if let RuleSpec::Regex(expr) = parse_rule_spec(pattern, replacement, is_regex)? {
        let regex = regex_cache::get_or_compile(expr)?;
        validate_replacement_refs(replacement, &regex)?;
    }
    Ok(())
}

/// A native text stream cannot retract a prefix safely. A regex or number token may
/// depend on the entire utterance. For literals, allow output until the first possible
/// match, including one that could be created by a preceding rule's replacement.
#[derive(Default)]
pub struct CorrectionStream {
    literals: Vec<String>,
    wait_for_final: bool,
}

impl CorrectionStream {
    pub fn new(rules: &[CorrectionRule]) -> Self {
        let mut stream = Self::default();
        for rule in rules.iter().filter(|rule| rule.enabled) {
            let pattern = rule.pattern.trim();
            match parse_rule_spec(pattern, &rule.replacement, rule.is_regex) {
                Ok(RuleSpec::Literal(literal)) => stream.literals.push(literal.to_owned()),
                Ok(_) => {
                    stream.wait_for_final = true;
                    break;
                }
                Err(_) => {}
            }
        }
        stream
    }

    pub fn waits_for_final(&self) -> bool {
        self.wait_for_final
    }

    /// Returns a UTF-8 byte offset. The caller retains the suffix for the next chunk.
    pub fn stable_prefix_len(&mut self, mut text: &str) -> usize {
        if self.wait_for_final {
            return 0;
        }
        for pattern in &self.literals {
            if let Some(start) = text.find(pattern) {
                text = &text[..start];
                self.wait_for_final = true;
            } else if let Some((size, _)) = pattern
                .char_indices()
                .rev()
                .find(|&(size, _)| size > 0 && text.ends_with(&pattern[..size]))
            {
                text = &text[..text.len() - size];
            }
            if text.is_empty() {
                break;
            }
        }
        text.len()
    }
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
        if let Some(updated) =
            apply_one(current.as_ref(), pattern, &rule.replacement, rule.is_regex)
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

struct ReplacementSize {
    literal_bytes: usize,
    captures: Vec<usize>,
}

/// Validates `$ref` / `${ref}` capture syntax against `regex` so invalid references
/// fail loudly instead of silently expanding to `""` in `Captures::expand`.
fn validate_replacement_refs(
    replacement: &str,
    regex: &Regex,
) -> Result<ReplacementSize, CorrectionRuleError> {
    let bytes = replacement.as_bytes();
    let mut size = ReplacementSize {
        literal_bytes: bytes.len(),
        captures: Vec::new(),
    };
    let mut i = 0usize;

    while i < bytes.len() {
        if bytes[i] != b'$' {
            i += 1;
            continue;
        }
        match bytes.get(i + 1) {
            Some(b'$') => {
                size.literal_bytes -= 1;
                i += 2;
            }
            Some(b'{') => {
                let start = i + 2;
                let Some(rel_end) = bytes[start..].iter().position(|&b| b == b'}') else {
                    return Err(CorrectionRuleError::simple(
                        CorrectionRuleErrorReason::UnclosedReplacementRef,
                        Some(i),
                    ));
                };
                let name = &replacement[start..start + rel_end];
                if name.is_empty() {
                    return Err(CorrectionRuleError::simple(
                        CorrectionRuleErrorReason::InvalidReplacementRef,
                        Some(i),
                    ));
                }
                size.captures.push(check_capture_ref(regex, name, true, i)?);
                let end = start + rel_end + 1;
                size.literal_bytes -= end - i;
                i = end;
            }
            Some(&next) if next.is_ascii_alphanumeric() || next == b'_' => {
                let start = i + 1;
                let mut end = start + 1;
                while end < bytes.len()
                    && (bytes[end].is_ascii_alphanumeric() || bytes[end] == b'_')
                {
                    end += 1;
                }
                size.captures.push(check_capture_ref(
                    regex,
                    &replacement[start..end],
                    false,
                    i,
                )?);
                size.literal_bytes -= end - i;
                i = end;
            }
            _ => i += 1,
        }
    }
    Ok(size)
}

fn check_capture_ref(
    regex: &Regex,
    name: &str,
    braced: bool,
    position: usize,
) -> Result<usize, CorrectionRuleError> {
    let reference = if braced {
        format!("${{{name}}}")
    } else {
        format!("${name}")
    };
    let captures_len = regex.captures_len();
    if name.bytes().all(|b| b.is_ascii_digit()) {
        if let Some(index) = name
            .parse::<usize>()
            .ok()
            .filter(|index| *index < captures_len)
        {
            return Ok(index);
        }
        let count = captures_len.saturating_sub(1);
        return Err(CorrectionRuleError::capture_out_of_range(
            position, reference, count,
        ));
    }
    if let Some(index) = regex
        .capture_names()
        .position(|candidate| candidate == Some(name))
    {
        return Ok(index);
    }
    let hint = (!braced)
        .then(|| {
            let digits = name.bytes().take_while(|b| b.is_ascii_digit()).count();
            (digits > 0 && digits < name.len())
                .then(|| &name[..digits])
                .filter(|d| d.parse::<usize>().is_ok_and(|idx| idx < captures_len))
                .map(|d| format!("${{{d}}}{}", &name[digits..]))
        })
        .flatten();
    Err(CorrectionRuleError::unknown_group(
        position, reference, hint,
    ))
}

fn max_expanded_bytes(input_len: usize) -> usize {
    input_len
        .saturating_mul(4)
        .max(input_len.saturating_add(64 * 1024))
        .min(input_len.saturating_add(MAX_EXPANDED_OUTPUT_BYTES))
}

fn remaining_budget(
    output: Option<&String>,
    text_cursor: usize,
    match_start: usize,
    budget: usize,
) -> usize {
    let prefix_start = if output.is_some() { text_cursor } else { 0 };
    let used = output
        .map_or(0, String::len)
        .saturating_add(match_start.saturating_sub(prefix_start));
    budget.saturating_sub(used)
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
    let can_skip_failed_run = prefix.chars().next().is_none_or(|ch| !is_number_char(ch))
        || prefix.chars().all(is_number_char);

    let mut output: Option<String> = None;
    let mut emit_cursor = 0usize;
    let mut scan = 0usize;
    let mut expanded = String::new();
    while scan < text.len() {
        let Some((match_start, token_start)) = next_prefix_match(text, scan, prefix) else {
            break;
        };
        let Some(token_end) = consume_number_token(text, token_start) else {
            scan = next_char_boundary(text, match_start);
            continue;
        };
        if !text[token_end..].starts_with(suffix) {
            scan = if can_skip_failed_run {
                token_end
            } else {
                next_char_boundary(text, match_start)
            };
            continue;
        }
        let number = &text[token_start..token_end];
        let remaining = remaining_budget(output.as_ref(), emit_cursor, match_start, budget);
        expanded.clear();
        let mut rest = replacement;
        while let Some(pos) = rest.find(NUM_TOKEN) {
            let literal_part = &rest[..pos];
            if expanded
                .len()
                .saturating_add(literal_part.len())
                .saturating_add(number.len())
                > remaining
            {
                return None;
            }
            expanded.push_str(literal_part);
            expanded.push_str(number);
            rest = &rest[pos + NUM_TOKEN.len()..];
        }
        if expanded.len().saturating_add(rest.len()) > remaining {
            return None;
        }
        expanded.push_str(rest);
        if !push_chunk(
            &mut output,
            text,
            &mut emit_cursor,
            match_start,
            token_end + suffix.len(),
            &expanded,
            budget,
        ) {
            return None;
        }
        scan = emit_cursor;
    }
    finish_output(output, text, emit_cursor, budget)
}

fn apply_regex_rule(text: &str, pattern: &str, replacement: &str) -> Option<String> {
    let regex = regex_cache::get_or_compile(pattern).ok()?;
    let budget = max_expanded_bytes(text.len());
    let mut output: Option<String> = None;
    let mut cursor = 0usize;

    if !replacement.contains('$') {
        for m in regex.find_iter(text) {
            if !push_chunk(
                &mut output,
                text,
                &mut cursor,
                m.start(),
                m.end(),
                replacement,
                budget,
            ) {
                return None;
            }
        }
    } else {
        let size = validate_replacement_refs(replacement, &regex).ok()?;
        let mut expanded = String::new();
        for caps in regex.captures_iter(text) {
            let Some(whole) = caps.get(0) else { continue };
            let remaining = remaining_budget(output.as_ref(), cursor, whole.start(), budget);
            // Account for repeated, optional and empty captures before allocating output.
            let expanded_bytes = size
                .captures
                .iter()
                .fold(size.literal_bytes, |len, &index| {
                    len.saturating_add(caps.get(index).map_or(0, |capture| capture.len()))
                });
            if expanded_bytes > remaining {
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
    use crate::correction::RuleSource;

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
        assert_eq!(
            apply_rule("第x第10粒", "第{num}粒", "第{num}例"),
            "第x第10例"
        );
        let long_digits = "1".repeat(80_000);
        assert_eq!(apply_rule(&long_digits, "{num}粒", "{num}例"), long_digits);

        // Multi-token `{num}` replacement amplification fails closed without allocating past budget.
        let num_bomb_input = format!("{}粒", "1".repeat(20_000));
        let num_bomb_replacement = "{num}".repeat(20);
        assert_eq!(
            apply_rule(&num_bomb_input, "{num}粒", &num_bomb_replacement),
            num_bomb_input
        );
    }

    #[test]
    fn regex_rules_support_captures_flags_zero_width_utf8_and_budgets() {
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
            ("(?:)", "|", "你好"),
            (r"(\d+) dollars", "US$ $1", "5 dollars"),
            (r"(\d+) dollars", "$1$", "5 dollars"),
            (r"(\d+)", "$$$1", "5"),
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
    fn streaming_only_releases_text_that_cannot_change_across_rule_or_chunk_boundaries() {
        let mut literal_guard = CorrectionStream::new(&[literal("OpenLess", "Open Less")]);
        assert_eq!(literal_guard.stable_prefix_len("你好 Open"), "你好 ".len());
        assert_eq!(literal_guard.stable_prefix_len("OpenAI"), "OpenAI".len());
        assert_eq!(literal_guard.stable_prefix_len("aOpenLess"), 1);
        assert!(literal_guard.waits_for_final());
        let mut chain = CorrectionStream::new(&[literal("b", "c"), literal("ac", "X")]);
        assert_eq!(chain.stable_prefix_len("前缀ab"), "前缀".len());
        for rule in [regex_rule(".+$", "x"), literal("{num}个", "{num}条")] {
            assert!(CorrectionStream::new(&[rule]).waits_for_final());
        }
    }

    #[test]
    fn expansion_budget_counts_only_the_referenced_capture_bytes() {
        let text = "a".repeat(100_000);
        let rule = regex_rule("^(?<a>a+)(b)?()()()$", "${a}!$2$3$4$5$$");
        assert_eq!(apply_correction_rules(&text, &[rule]), format!("{text}!$"));
    }

    #[test]
    fn reuses_compiled_regex_across_different_replacements() {
        let pattern = r"(?P<unit>\d+)\s*cache_reuse_probe";
        let first = regex_cache::get_or_compile(pattern).unwrap();
        assert_eq!(
            apply_correction_rules("3 cache_reuse_probe", &[regex_rule(pattern, "$unit例")]),
            "3例"
        );
        assert_eq!(
            apply_correction_rules("3 cache_reuse_probe", &[regex_rule(pattern, "${unit}件")]),
            "3件"
        );
        let second = regex_cache::get_or_compile(pattern).unwrap();
        assert!(std::sync::Arc::ptr_eq(&first, &second));
    }

    #[test]
    fn validates_syntax_locations_capture_refs_and_skips_invalid_rules() {
        assert!(validate_rule_syntax("{num}粒", "{num}例", false).is_ok());
        assert!(validate_rule_syntax("regex:(a)", "$1", false).is_ok());

        let nested = format!("{}a{}", "(".repeat(70), ")".repeat(70));
        let overlong_pattern = "a".repeat(MAX_PATTERN_BYTES + 1);
        let overlong_replacement = "b".repeat(MAX_REPLACEMENT_BYTES + 1);

        for (pattern, replacement, is_regex, reason, position) in [
            (
                "",
                "x",
                false,
                CorrectionRuleErrorReason::EmptyPattern,
                Some(0),
            ),
            (
                "{num}",
                "{num}例",
                false,
                CorrectionRuleErrorReason::UnsupportedNumWildcard,
                Some(0),
            ),
            (
                "{num}到{num}粒",
                "{num}例",
                false,
                CorrectionRuleErrorReason::UnsupportedNumWildcard,
                Some(8),
            ),
            (
                "几粒",
                "x{num}例",
                false,
                CorrectionRuleErrorReason::UnsupportedNumWildcard,
                Some(1),
            ),
            (
                "   ",
                "x",
                true,
                CorrectionRuleErrorReason::EmptyRegex,
                Some(0),
            ),
            (
                overlong_pattern.as_str(),
                "x",
                true,
                CorrectionRuleErrorReason::PatternTooLong,
                Some(MAX_PATTERN_BYTES),
            ),
            (
                "a",
                overlong_replacement.as_str(),
                true,
                CorrectionRuleErrorReason::ReplacementTooLong,
                Some(MAX_REPLACEMENT_BYTES),
            ),
            (
                "(unclosed",
                "$1",
                true,
                CorrectionRuleErrorReason::InvalidRegex,
                None,
            ),
            (
                r"(a)\1",
                "$1",
                true,
                CorrectionRuleErrorReason::InvalidRegex,
                None,
            ),
            (
                "a{5}{5}{5}{5}{5}{5}",
                "b",
                true,
                CorrectionRuleErrorReason::RegexTooComplex,
                None,
            ),
            (
                nested.as_str(),
                "b",
                true,
                CorrectionRuleErrorReason::RegexTooComplex,
                None,
            ),
            (
                r"(\d+)粒",
                "x$2例",
                true,
                CorrectionRuleErrorReason::CaptureIndexOutOfRange,
                Some(1),
            ),
            (
                r"(\d+)粒",
                "$99999999999999999999999999",
                true,
                CorrectionRuleErrorReason::CaptureIndexOutOfRange,
                Some(0),
            ),
            (
                r"(\d+)粒",
                "$1a",
                true,
                CorrectionRuleErrorReason::UnknownCaptureGroup,
                Some(0),
            ),
            (
                r"(\d+)粒",
                "${+1}",
                true,
                CorrectionRuleErrorReason::UnknownCaptureGroup,
                Some(0),
            ),
            (
                r"(?<n>\d+)粒",
                "prefix ${missing}例",
                true,
                CorrectionRuleErrorReason::UnknownCaptureGroup,
                Some(7),
            ),
            (
                r"(?<n>\d+)粒",
                "${中文}",
                true,
                CorrectionRuleErrorReason::UnknownCaptureGroup,
                Some(0),
            ),
            (
                r"(\d+)粒",
                "ok ${1",
                true,
                CorrectionRuleErrorReason::UnclosedReplacementRef,
                Some(3),
            ),
            (
                r"(\d+)粒",
                "ok ${}",
                true,
                CorrectionRuleErrorReason::InvalidReplacementRef,
                Some(3),
            ),
        ] {
            let err = validate_rule_syntax(pattern, replacement, is_regex).unwrap_err();
            assert_eq!(
                err.reason, reason,
                "unexpected error for ({pattern:?}, {replacement:?})"
            );
            assert_eq!(
                err.position, position,
                "unexpected position for ({pattern:?}, {replacement:?})"
            );
        }

        let hint = validate_rule_syntax(r"(\d+)", "$1a", true).unwrap_err();
        assert_eq!(
            hint.context,
            Some(
                crate::correction::CorrectionRuleErrorContext::UnknownGroup {
                    reference: "$1a".into(),
                    hint: Some("${1}a".into()),
                }
            )
        );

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
