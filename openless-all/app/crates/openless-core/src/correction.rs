//! Deterministic user correction rules shared by every UI host.
//!
//! Correction rules are separate from vocabulary hints. They support legacy
//! literal / `{num}` rules plus opt-in bounded regular expressions.

use std::collections::BTreeMap;
use std::path::{Path, PathBuf};
use std::sync::Mutex;

use chrono::Utc;
use regex::{Regex, RegexBuilder};

use crate::errors::{BackendError, BackendErrorCode};
use crate::persistence::{atomic_write, persistence_error};
use crate::types::{CorrectionRule, CorrectionRuleMode, RuleSource};

const NUM_TOKEN: &str = "{num}";
const MAX_REGEX_SIZE: usize = 1 << 20;
const MAX_REGEX_PATTERN_BYTES: usize = 4 * 1024;
const MAX_REGEX_REPLACEMENT_BYTES: usize = 16 * 1024;
const MAX_REGEX_OUTPUT_BYTES: usize = 4 * 1024 * 1024;
const MAX_REGEX_MATCHES_PER_RULE: usize = 100_000;
const MAX_REGEX_MATCHES_TOTAL: usize = 100_000;
const MAX_REGEX_RULES_TOTAL: usize = 64;
const MAX_REGEX_COMPILE_ATTEMPTS_TOTAL: usize = 256;
const MAX_REGEX_CANDIDATE_REPLACEMENT_BYTES: usize = MAX_REGEX_OUTPUT_BYTES;
const MAX_REGEX_SCAN_BYTES: usize = 64 * 1024 * 1024;
const REGEX_OUTPUT_INITIAL_CAPACITY: usize = 64 * 1024;

/// Persistent correction-rule repository with framework-independent paths.
pub struct CorrectionRuleStore {
    path: PathBuf,
    lock: Mutex<()>,
}

impl CorrectionRuleStore {
    pub fn at_data_dir(data_dir: impl AsRef<Path>) -> Self {
        Self::at_path(data_dir.as_ref().join("correction-rules.json"))
    }

    pub fn at_path(path: PathBuf) -> Self {
        Self {
            path,
            lock: Mutex::new(()),
        }
    }

    pub fn list(&self) -> Result<Vec<CorrectionRule>, BackendError> {
        let _guard = self.lock_store()?;
        self.read_locked()
    }

    pub(crate) fn sync_snapshot(
        &self,
        permit: &crate::cloud_sync_e2ee_store::gate::ExclusivePermit,
    ) -> Result<Vec<CorrectionRule>, BackendError> {
        crate::cloud_sync_e2ee_store::gate::require_exclusive(&self.path, permit)?;
        let _guard = self.lock_store()?;
        crate::persistence::read_lossless_rows(&self.path, &["mode"])
    }

    pub(crate) fn sync_replace_all(
        &self,
        records: &[CorrectionRule],
        permit: &crate::cloud_sync_e2ee_store::gate::ExclusivePermit,
    ) -> Result<(), BackendError> {
        crate::cloud_sync_e2ee_store::gate::require_exclusive(&self.path, permit)?;
        let _guard = self.lock_store()?;
        let bytes = serde_json::to_vec_pretty(records)
            .map_err(|_| persistence_error("encode restored corrections"))?;
        crate::persistence::atomic_write_for_sync(&self.path, &bytes, permit)
    }

    pub(crate) fn cloud_sync_access(
        &self,
    ) -> Result<(std::sync::MutexGuard<'_, ()>, &Path), BackendError> {
        Ok((self.lock_store()?, &self.path))
    }

    pub fn add(
        &self,
        pattern: String,
        replacement: String,
    ) -> Result<CorrectionRule, BackendError> {
        self.add_with_mode(pattern, replacement, CorrectionRuleMode::Literal)
    }

    pub fn add_with_mode(
        &self,
        pattern: String,
        replacement: String,
        mode: CorrectionRuleMode,
    ) -> Result<CorrectionRule, BackendError> {
        self.add_with_source_and_mode(pattern, replacement, RuleSource::Manual, mode)
    }

    pub fn add_with_source(
        &self,
        pattern: String,
        replacement: String,
        source: RuleSource,
    ) -> Result<CorrectionRule, BackendError> {
        self.add_with_source_and_mode(pattern, replacement, source, CorrectionRuleMode::Literal)
    }

    pub fn add_with_source_and_mode(
        &self,
        pattern: String,
        replacement: String,
        source: RuleSource,
        mode: CorrectionRuleMode,
    ) -> Result<CorrectionRule, BackendError> {
        crate::cloud_sync_e2ee_store::gate::with_registered_mutation(
            &self.path,
            crate::cloud_sync_e2ee_store::gate::ChangeOrigin::User,
            || {
                let pattern = if matches!(mode, CorrectionRuleMode::Regex) {
                    pattern
                } else {
                    pattern.trim().to_string()
                };
                let replacement = if matches!(mode, CorrectionRuleMode::Regex) {
                    replacement
                } else {
                    replacement.trim().to_string()
                };
                validate_correction_rule_syntax_with_mode(&mode, &pattern, &replacement)?;
                let _guard = self.lock_store()?;
                let mut rules = self.read_locked()?;
                let rule = CorrectionRule {
                    id: uuid::Uuid::new_v4().to_string(),
                    pattern,
                    replacement,
                    enabled: true,
                    created_at: Utc::now().to_rfc3339(),
                    source,
                    mode,
                };
                rules.insert(0, rule.clone());
                self.write_locked(&rules)?;
                Ok(rule)
            },
        )
    }

    /// Removing an unknown id is deliberately idempotent.
    pub fn remove(&self, id: &str) -> Result<(), BackendError> {
        crate::cloud_sync_e2ee_store::gate::with_registered_mutation(
            &self.path,
            crate::cloud_sync_e2ee_store::gate::ChangeOrigin::User,
            || {
                let _guard = self.lock_store()?;
                let mut rules = self.read_locked()?;
                let before = rules.len();
                rules.retain(|rule| rule.id != id);
                if rules.len() != before {
                    self.write_locked(&rules)?;
                }
                Ok(())
            },
        )
    }

    pub fn set_enabled(&self, id: &str, enabled: bool) -> Result<(), BackendError> {
        crate::cloud_sync_e2ee_store::gate::with_registered_mutation(
            &self.path,
            crate::cloud_sync_e2ee_store::gate::ChangeOrigin::User,
            || {
                let _guard = self.lock_store()?;
                let mut rules = self.read_locked()?;
                let rule = rules.iter_mut().find(|rule| rule.id == id).ok_or_else(|| {
                    BackendError::new(
                        BackendErrorCode::InvalidArgument,
                        "correction rule not found",
                    )
                })?;
                if rule.enabled != enabled {
                    rule.enabled = enabled;
                    self.write_locked(&rules)?;
                }
                Ok(())
            },
        )
    }

    fn lock_store(&self) -> Result<std::sync::MutexGuard<'_, ()>, BackendError> {
        self.lock.lock().map_err(|_| {
            BackendError::new(
                BackendErrorCode::Internal,
                "correction rule store lock poisoned",
            )
        })
    }

    fn read_locked(&self) -> Result<Vec<CorrectionRule>, BackendError> {
        crate::persistence::read_lossless_rows(&self.path, &["mode"])
    }

    fn write_locked(&self, rules: &[CorrectionRule]) -> Result<(), BackendError> {
        let json = serde_json::to_vec_pretty(rules)
            .map_err(|_| persistence_error("encode correction rules"))?;
        atomic_write(&self.path, &json)
    }
}

pub fn validate_correction_rule_syntax(
    pattern: &str,
    replacement: &str,
) -> Result<(), BackendError> {
    validate_correction_rule_syntax_with_mode(&CorrectionRuleMode::Literal, pattern, replacement)
}

pub fn validate_correction_rule_syntax_with_mode(
    mode: &CorrectionRuleMode,
    pattern: &str,
    replacement: &str,
) -> Result<(), BackendError> {
    if pattern.is_empty() {
        return Err(BackendError::new(
            BackendErrorCode::InvalidArgument,
            "correction rule pattern is empty",
        ));
    }

    match mode {
        CorrectionRuleMode::Literal => validate_literal_rule_syntax(pattern, replacement),
        CorrectionRuleMode::Regex => build_validated_regex(pattern, replacement).map(|_| ()),
    }
}

pub(crate) fn validate_correction_rule_syntax_with_mode_budget(
    mode: &CorrectionRuleMode,
    pattern: &str,
    replacement: &str,
    compile_attempts: &mut usize,
) -> Result<(), BackendError> {
    if matches!(mode, CorrectionRuleMode::Regex) {
        if *compile_attempts >= MAX_REGEX_COMPILE_ATTEMPTS_TOTAL {
            return Err(BackendError::new(
                BackendErrorCode::InvalidArgument,
                "too many regex correction rules",
            ));
        }
        *compile_attempts += 1;
    }
    validate_correction_rule_syntax_with_mode(mode, pattern, replacement)
}

fn build_validated_regex(pattern: &str, replacement: &str) -> Result<Regex, BackendError> {
    if pattern.is_empty() {
        return Err(BackendError::new(
            BackendErrorCode::InvalidArgument,
            "correction rule pattern is empty",
        ));
    }
    if pattern.len() > MAX_REGEX_PATTERN_BYTES
        || replacement.len() > MAX_REGEX_REPLACEMENT_BYTES
        || pattern.contains('\0')
        || replacement.contains('\0')
    {
        return Err(BackendError::new(
            BackendErrorCode::InvalidArgument,
            "correction rule expression or replacement exceeds its safety limit",
        ));
    }
    let regex = build_regex(pattern).map_err(|error| {
        BackendError::new(
            BackendErrorCode::InvalidArgument,
            format!("invalid correction rule expression: {error}"),
        )
    })?;
    if regex_can_match_zero_width(&regex) {
        return Err(BackendError::new(
            BackendErrorCode::InvalidArgument,
            "correction rule expression must not produce zero-width matches",
        ));
    }
    validate_regex_replacement(&regex, replacement)?;
    Ok(regex)
}

fn regex_can_match_zero_width(regex: &Regex) -> bool {
    const PROBES: &[&str] = &["", "a", "0", "a0", "a 0", "a\n0", "中 1"];
    PROBES.iter().any(|probe| {
        regex
            .find_iter(probe)
            .any(|matched| matched.start() == matched.end())
    })
}

fn validate_literal_rule_syntax(
    pattern: &str,
    replacement: &str,
) -> Result<(), BackendError> {
    let pattern_token_count = pattern.matches(NUM_TOKEN).count();
    let invalid = pattern_token_count > 1
        || (replacement.contains(NUM_TOKEN) && pattern_token_count == 0)
        || (pattern_token_count == 1
            && pattern
                .split_once(NUM_TOKEN)
                .is_none_or(|(prefix, suffix)| prefix.is_empty() && suffix.is_empty()));
    if invalid {
        return Err(BackendError::new(
            BackendErrorCode::InvalidArgument,
            "unsupported correction rule syntax",
        ));
    }
    Ok(())
}

fn build_regex(pattern: &str) -> Result<Regex, regex::Error> {
    RegexBuilder::new(pattern)
        .size_limit(MAX_REGEX_SIZE)
        .build()
}

#[derive(Debug, Clone, Copy)]
enum CaptureReference<'a> {
    Index(usize),
    Name(&'a str),
}

fn validate_regex_replacement(regex: &Regex, replacement: &str) -> Result<(), BackendError> {
    let bytes = replacement.as_bytes();
    let mut index = 0;
    while index < bytes.len() {
        if bytes[index] != b'$' {
            index += 1;
            continue;
        }
        index += 1;
        if index >= bytes.len() {
            break;
        }
        match bytes[index] {
            b'$' | b'&' => index += 1,
            b'0'..=b'9' => {
                let start = index;
                while index < bytes.len() && is_capture_name_continue(bytes[index]) {
                    index += 1;
                }
                parse_capture_reference(regex, &replacement[start..index])?;
            }
            b'{' => {
                let start = index + 1;
                let Some(relative_end) = replacement[start..].find('}') else {
                    return Err(BackendError::new(
                        BackendErrorCode::InvalidArgument,
                        "correction rule replacement has an unterminated capture reference",
                    ));
                };
                let end = start + relative_end;
                parse_capture_reference(regex, &replacement[start..end])?;
                index = end + 1;
            }
            byte if is_capture_name_start(byte) => {
                let start = index;
                index += 1;
                while index < bytes.len() && is_capture_name_continue(bytes[index]) {
                    index += 1;
                }
                parse_capture_reference(regex, &replacement[start..index])?;
            }
            _ => {
                let Some(character) = replacement[index..].chars().next() else {
                    return Err(BackendError::new(
                        BackendErrorCode::InvalidArgument,
                        "correction rule replacement contains invalid UTF-8",
                    ));
                };
                index += character.len_utf8();
            }
        }
    }
    Ok(())
}

fn parse_capture_reference<'a>(
    regex: &Regex,
    reference: &'a str,
) -> Result<CaptureReference<'a>, BackendError> {
    if reference.bytes().all(|byte| byte.is_ascii_digit()) {
        if let Some(index) = reference
            .parse::<usize>()
            .ok()
            .filter(|index| *index < regex.captures_len())
        {
            return Ok(CaptureReference::Index(index));
        }
    } else if !reference.is_empty()
        && regex
            .capture_names()
            .flatten()
            .any(|name| name == reference)
    {
        return Ok(CaptureReference::Name(reference));
    }
    Err(BackendError::new(
        BackendErrorCode::InvalidArgument,
        format!("correction rule replacement references missing capture group: ${reference}"),
    ))
}

fn is_capture_name_start(byte: u8) -> bool {
    byte == b'_' || byte.is_ascii_alphabetic()
}

fn is_capture_name_continue(byte: u8) -> bool {
    byte == b'_' || byte.is_ascii_alphanumeric()
}

/// Apply enabled correction rules sequentially.
///
/// Consecutive regex rules are treated as one matching set. When their matches
/// overlap, the longest match wins; equal-length matches retain the persisted
/// rule order. This prevents a broad rule such as `月...号` from consuming the
/// tail of a more specific `年...月...号` rule.
pub fn apply_correction_rules(text: &str, rules: &[CorrectionRule]) -> String {
    let mut current = text.to_string();
    let mut regex_budget = RegexApplicationBudget::default();
    let mut index = 0;
    while index < rules.len() {
        if !rules[index].enabled {
            index += 1;
            continue;
        }
        if matches!(rules[index].mode, CorrectionRuleMode::Regex) {
            let start = index;
            index += 1;
            while index < rules.len() {
                if !rules[index].enabled {
                    index += 1;
                    continue;
                }
                if !matches!(rules[index].mode, CorrectionRuleMode::Regex) {
                    break;
                }
                index += 1;
            }
            if regex_budget.exhausted {
                continue;
            }
            current = apply_regex_rules_longest_match_wins(
                current,
                &rules[start..index],
                &mut regex_budget,
                false,
            );
            continue;
        }

        let rule = &rules[index];
        if rule.enabled {
            let pattern = rule.pattern.trim();
            if !pattern.is_empty() {
                current = apply_literal_rule(&current, pattern, &rule.replacement);
            }
        }
        index += 1;
    }
    current
}

/// Apply one legacy literal correction pattern.
///
/// This lower-level operation remains public for the selection edit-plan
/// compatibility adapter. UI hosts should normally use
/// [`apply_correction_rules`].
pub fn apply_rule(text: &str, pattern: &str, replacement: &str) -> String {
    apply_rule_with_mode(text, pattern, replacement, CorrectionRuleMode::Literal)
}

pub fn apply_rule_with_mode(
    text: &str,
    pattern: &str,
    replacement: &str,
    mode: CorrectionRuleMode,
) -> String {
    match mode {
        CorrectionRuleMode::Literal => apply_literal_rule(text, pattern, replacement),
        CorrectionRuleMode::Regex => {
            let rule = CorrectionRule {
                id: "direct-application".to_string(),
                pattern: pattern.to_string(),
                replacement: replacement.to_string(),
                enabled: true,
                created_at: String::new(),
                source: RuleSource::Manual,
                mode: CorrectionRuleMode::Regex,
            };
            let mut budget = RegexApplicationBudget::default();
            apply_regex_rules_longest_match_wins(text.to_string(), &[rule], &mut budget, false)
        }
    }
}

fn apply_literal_rule(text: &str, pattern: &str, replacement: &str) -> String {
    let token_count = pattern.matches(NUM_TOKEN).count();
    if token_count == 0 {
        if replacement.contains(NUM_TOKEN) {
            return text.to_string();
        }
        return text.replace(pattern, replacement);
    }
    if token_count != 1 {
        return text.to_string();
    }
    apply_num_rule(text, pattern, replacement)
}

struct RegexMatchCandidate {
    start: usize,
    end: usize,
    prepared_rule: usize,
    replacement: String,
}

struct PreparedRegexRule<'a> {
    regex: Regex,
    replacement: &'a str,
    rule_order: usize,
}

#[derive(Default)]
struct RegexApplicationBudget {
    rules: usize,
    compile_attempts: usize,
    matches: usize,
    candidate_replacement_bytes: usize,
    scan_bytes: usize,
    exhausted: bool,
}

impl RegexApplicationBudget {
    fn reserve_scan(&mut self, bytes: usize) -> bool {
        let Some(new_scan_bytes) = self.scan_bytes.checked_add(bytes) else {
            self.exhausted = true;
            return false;
        };
        if new_scan_bytes > MAX_REGEX_SCAN_BYTES {
            self.exhausted = true;
            return false;
        }
        self.scan_bytes = new_scan_bytes;
        true
    }
}

fn apply_regex_rules_longest_match_wins(
    text: String,
    rules: &[CorrectionRule],
    budget: &mut RegexApplicationBudget,
    trim_patterns: bool,
) -> String {
    let mut prepared_rules = Vec::new();
    for (rule_order, rule) in rules.iter().enumerate() {
        if !rule.enabled || !matches!(rule.mode, CorrectionRuleMode::Regex) {
            continue;
        }
        let pattern = if trim_patterns {
            rule.pattern.trim()
        } else {
            rule.pattern.as_str()
        };
        if pattern.is_empty() {
            continue;
        }
        if budget.compile_attempts >= MAX_REGEX_COMPILE_ATTEMPTS_TOTAL {
            budget.exhausted = true;
            break;
        }
        budget.compile_attempts += 1;
        let Ok(regex) = build_validated_regex(pattern, &rule.replacement) else {
            continue;
        };
        if budget.rules >= MAX_REGEX_RULES_TOTAL {
            budget.exhausted = true;
            break;
        }
        budget.rules += 1;
        prepared_rules.push(PreparedRegexRule {
            regex,
            replacement: &rule.replacement,
            rule_order,
        });
    }

    if prepared_rules.is_empty() {
        return text;
    }

    let mut candidates = Vec::new();
    for (prepared_rule, rule) in prepared_rules.iter().enumerate() {
        if !budget.reserve_scan(text.len()) {
            return text;
        }

        let rule_candidate_start = candidates.len();
        let rule_replacement_start = budget.candidate_replacement_bytes;
        let mut rule_aborted = false;
        let mut invalid_zero_width_rule = false;
        let mut match_count = 0;
        for captures in rule.regex.captures_iter(&text) {
            let Some(whole) = captures.get(0) else {
                rule_aborted = true;
                break;
            };
            if whole.start() == whole.end() {
                invalid_zero_width_rule = true;
                break;
            }
            if !budget.reserve_scan(text.len()) {
                rule_aborted = true;
                break;
            }
            match_count += 1;
            if match_count > MAX_REGEX_MATCHES_PER_RULE {
                rule_aborted = true;
                break;
            }
            if budget.matches >= MAX_REGEX_MATCHES_TOTAL {
                rule_aborted = true;
                break;
            }
            budget.matches += 1;
            let mut replacement = BoundedRegexOutput::with_capacity(whole.as_str().len());
            if !expand_replacement(&rule.regex, &captures, rule.replacement, &mut replacement) {
                rule_aborted = true;
                break;
            }
            let replacement = replacement.finish();
            let Some(new_replacement_bytes) = budget
                .candidate_replacement_bytes
                .checked_add(replacement.len())
            else {
                rule_aborted = true;
                break;
            };
            if new_replacement_bytes > MAX_REGEX_CANDIDATE_REPLACEMENT_BYTES {
                rule_aborted = true;
                break;
            }
            budget.candidate_replacement_bytes = new_replacement_bytes;
            candidates.push(RegexMatchCandidate {
                start: whole.start(),
                end: whole.end(),
                prepared_rule,
                replacement,
            });
        }
        if invalid_zero_width_rule {
            candidates.truncate(rule_candidate_start);
            budget.candidate_replacement_bytes = rule_replacement_start;
            continue;
        }
        if rule_aborted {
            budget.exhausted = true;
            return text;
        }
    }

    if candidates.is_empty() {
        return text;
    }

    candidates.sort_unstable_by(|left, right| {
        let left_length = left.end - left.start;
        let right_length = right.end - right.start;
        right_length
            .cmp(&left_length)
            .then_with(|| {
                prepared_rules[left.prepared_rule]
                    .rule_order
                    .cmp(&prepared_rules[right.prepared_rule].rule_order)
            })
            .then_with(|| left.start.cmp(&right.start))
    });

    let mut selected: BTreeMap<usize, RegexMatchCandidate> = BTreeMap::new();
    for candidate in candidates {
        let overlaps_previous = selected
            .range(..=candidate.start)
            .next_back()
            .is_some_and(|(_, selected)| selected.end > candidate.start);
        let overlaps_next = selected
            .range(candidate.start..)
            .next()
            .is_some_and(|(start, _)| *start < candidate.end);
        if overlaps_previous || overlaps_next {
            continue;
        }
        selected.insert(candidate.start, candidate);
    }

    let mut output = BoundedRegexOutput::with_capacity(text.len());
    let mut cursor = 0;
    for candidate in selected.into_values() {
        if !output.append(&text[cursor..candidate.start]) || !output.append(&candidate.replacement)
        {
            return text;
        }
        cursor = candidate.end;
    }
    if !output.append(&text[cursor..]) {
        return text;
    }
    output.finish()
}

fn expand_replacement(
    regex: &Regex,
    captures: &regex::Captures<'_>,
    replacement: &str,
    output: &mut BoundedRegexOutput,
) -> bool {
    let bytes = replacement.as_bytes();
    let mut index = 0;
    while index < bytes.len() {
        if bytes[index] != b'$' {
            let Some(character) = replacement[index..].chars().next() else {
                return false;
            };
            let end = index + character.len_utf8();
            if !output.append(&replacement[index..end]) {
                return false;
            }
            index = end;
            continue;
        }
        index += 1;
        if index >= bytes.len() {
            return output.append("$");
        }
        match bytes[index] {
            b'$' => {
                if !output.append("$") {
                    return false;
                }
                index += 1;
            }
            b'&' => {
                if !output.append(captures.get(0).map_or("", |m| m.as_str())) {
                    return false;
                }
                index += 1;
            }
            b'{' => {
                let start = index + 1;
                let Some(relative_end) = replacement[start..].find('}') else {
                    return false;
                };
                let end = start + relative_end;
                let Ok(reference) = parse_capture_reference(regex, &replacement[start..end])
                else {
                    return false;
                };
                if !append_capture(output, captures, reference) {
                    return false;
                }
                index = end + 1;
            }
            b'0'..=b'9' => {
                let start = index;
                while index < bytes.len() && is_capture_name_continue(bytes[index]) {
                    index += 1;
                }
                let Ok(reference) = parse_capture_reference(regex, &replacement[start..index])
                else {
                    return false;
                };
                if !append_capture(output, captures, reference) {
                    return false;
                }
            }
            byte if is_capture_name_start(byte) => {
                let start = index;
                index += 1;
                while index < bytes.len() && is_capture_name_continue(bytes[index]) {
                    index += 1;
                }
                let Ok(reference) = parse_capture_reference(regex, &replacement[start..index])
                else {
                    return false;
                };
                if !append_capture(output, captures, reference) {
                    return false;
                }
            }
            _ => {
                if !output.append("$") {
                    return false;
                }
                let Some(character) = replacement[index..].chars().next() else {
                    return false;
                };
                let end = index + character.len_utf8();
                if !output.append(&replacement[index..end]) {
                    return false;
                }
                index = end;
            }
        }
    }
    true
}

fn append_capture(
    output: &mut BoundedRegexOutput,
    captures: &regex::Captures<'_>,
    reference: CaptureReference<'_>,
) -> bool {
    let value = match reference {
        CaptureReference::Index(index) => captures.get(index).map(|m| m.as_str()),
        CaptureReference::Name(name) => captures.name(name).map(|m| m.as_str()),
    };
    output.append(value.unwrap_or(""))
}

struct BoundedRegexOutput {
    bytes: Vec<u8>,
}

impl BoundedRegexOutput {
    fn with_capacity(input_len: usize) -> Self {
        Self {
            bytes: Vec::with_capacity(input_len.min(REGEX_OUTPUT_INITIAL_CAPACITY)),
        }
    }

    fn append(&mut self, value: &str) -> bool {
        let Some(new_len) = self.bytes.len().checked_add(value.len()) else {
            return false;
        };
        if new_len > MAX_REGEX_OUTPUT_BYTES {
            return false;
        }
        if new_len > self.bytes.capacity()
            && self
                .bytes
                .try_reserve_exact(new_len - self.bytes.len())
                .is_err()
        {
            return false;
        }
        self.bytes.extend_from_slice(value.as_bytes());
        true
    }

    fn finish(self) -> String {
        String::from_utf8(self.bytes).expect("regex output must remain valid UTF-8")
    }
}

fn apply_num_rule(text: &str, pattern: &str, replacement: &str) -> String {
    let Some((prefix, suffix)) = pattern.split_once(NUM_TOKEN) else {
        return text.to_string();
    };
    if prefix.is_empty() && suffix.is_empty() {
        return text.to_string();
    }

    let mut output = String::with_capacity(text.len());
    let mut cursor = 0usize;
    while cursor < text.len() {
        let Some((match_start, token_start)) = next_prefix_match(text, cursor, prefix) else {
            break;
        };
        let Some(token_end) = consume_number_token(text, token_start) else {
            output.push_str(&text[cursor..next_char_boundary(text, match_start)]);
            cursor = next_char_boundary(text, match_start);
            continue;
        };
        let after_number = &text[token_end..];
        if !after_number.starts_with(suffix) {
            output.push_str(&text[cursor..next_char_boundary(text, match_start)]);
            cursor = next_char_boundary(text, match_start);
            continue;
        }

        let match_end = token_end + suffix.len();
        output.push_str(&text[cursor..match_start]);
        output.push_str(&replacement.replace(NUM_TOKEN, &text[token_start..token_end]));
        cursor = match_end;
    }
    output.push_str(&text[cursor..]);
    output
}

fn next_prefix_match(text: &str, cursor: usize, prefix: &str) -> Option<(usize, usize)> {
    if prefix.is_empty() {
        let match_start = next_number_start(text, cursor)?;
        return Some((match_start, match_start));
    }
    let relative = text[cursor..].find(prefix)?;
    let match_start = cursor + relative;
    Some((match_start, match_start + prefix.len()))
}

fn next_number_start(text: &str, cursor: usize) -> Option<usize> {
    text[cursor..]
        .char_indices()
        .find_map(|(offset, ch)| is_number_char(ch).then_some(cursor + offset))
}

fn consume_number_token(text: &str, start: usize) -> Option<usize> {
    let mut end = start;
    let mut consumed = false;
    for (offset, ch) in text[start..].char_indices() {
        if !is_number_char(ch) {
            break;
        }
        consumed = true;
        end = start + offset + ch.len_utf8();
    }
    consumed.then_some(end)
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
        .map(|ch| start + ch.len_utf8())
        .unwrap_or(text.len())
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::types::{CorrectionRuleMode, RuleSource};

    fn rule(pattern: &str, replacement: &str) -> CorrectionRule {
        rule_with_mode(pattern, replacement, CorrectionRuleMode::Literal)
    }

    fn rule_with_mode(
        pattern: &str,
        replacement: &str,
        mode: CorrectionRuleMode,
    ) -> CorrectionRule {
        CorrectionRule {
            id: "rule".into(),
            pattern: pattern.into(),
            replacement: replacement.into(),
            enabled: true,
            created_at: String::new(),
            source: RuleSource::Manual,
            mode,
        }
    }

    #[test]
    fn applies_regex_replacement_with_numbered_capture_groups() {
        let rules = vec![rule_with_mode(
            r"(\d+)粒",
            "$1例",
            CorrectionRuleMode::Regex,
        )];
        assert_eq!(
            apply_correction_rules("2粒样品和20粒对照", &rules),
            "2例样品和20例对照"
        );
    }

    #[test]
    fn overlapping_regex_rules_choose_longest_match_before_shorter_rule() {
        let rules = vec![
            rule_with_mode(
                r"([0-9]+)月([0-9]+)(?:号|日)",
                "$1-$2",
                CorrectionRuleMode::Regex,
            ),
            rule_with_mode(
                r"([0-9]+)年([0-9]+)月([0-9]+)(?:号|日)",
                "$1-$2-$3",
                CorrectionRuleMode::Regex,
            ),
        ];
        assert_eq!(apply_correction_rules("26年11月25号", &rules), "26-11-25");
        assert_eq!(apply_correction_rules("11月25日", &rules), "11-25");

        let later_start_longer = vec![
            rule_with_mode(r"abc", "X", CorrectionRuleMode::Regex),
            rule_with_mode(r"bcde", "Y", CorrectionRuleMode::Regex),
        ];
        assert_eq!(apply_correction_rules("abcde", &later_start_longer), "aY");

        let context_sensitive = vec![rule_with_mode(r"\Bfoo", "X", CorrectionRuleMode::Regex)];
        assert_eq!(apply_correction_rules("afoo", &context_sensitive), "aX");

        let mut disabled_literal = rule("never", "x");
        disabled_literal.enabled = false;
        let separated_by_disabled_literal = vec![
            rule_with_mode(r"abc", "X", CorrectionRuleMode::Regex),
            disabled_literal,
            rule_with_mode(r"bcde", "Y", CorrectionRuleMode::Regex),
        ];
        assert_eq!(
            apply_correction_rules("abcde", &separated_by_disabled_literal),
            "aY"
        );
    }

    #[test]
    fn regex_rules_preserve_literal_rule_metacharacters() {
        assert_eq!(apply_rule("a+b", "a+b", "literal"), "literal");
        assert_eq!(
            apply_rule_with_mode(
                "a+b",
                r"a\+b",
                "expression",
                CorrectionRuleMode::Regex,
            ),
            "expression"
        );
        assert_eq!(
            apply_rule_with_mode("a b", " ", "_", CorrectionRuleMode::Regex),
            "a_b"
        );
        let spaced = vec![rule_with_mode(
            r"(foo) ",
            "X",
            CorrectionRuleMode::Regex,
        )];
        assert_eq!(apply_correction_rules("foobar", &spaced), "foobar");
        assert_eq!(apply_correction_rules("foo ", &spaced), "X");
    }

    #[test]
    fn regex_validation_rejects_invalid_patterns_and_capture_references() {
        let invalid_pattern = validate_correction_rule_syntax_with_mode(
            &CorrectionRuleMode::Regex,
            "[",
            "x",
        );
        assert_eq!(invalid_pattern.unwrap_err().code, BackendErrorCode::InvalidArgument);

        let missing_capture = validate_correction_rule_syntax_with_mode(
            &CorrectionRuleMode::Regex,
            r"(foo)",
            "$2",
        );
        assert_eq!(missing_capture.unwrap_err().code, BackendErrorCode::InvalidArgument);
    }

    #[test]
    fn regex_validation_rejects_patterns_that_match_empty_text() {
        assert!(
            validate_correction_rule_syntax_with_mode(&CorrectionRuleMode::Regex, r".*", "x",)
                .is_err()
        );
        assert!(
            validate_correction_rule_syntax_with_mode(&CorrectionRuleMode::Regex, r"\b", "x",)
                .is_err()
        );
        assert!(
            validate_correction_rule_syntax_with_mode(&CorrectionRuleMode::Regex, r"\B", "x",)
                .is_err()
        );
    }

    #[test]
    fn regex_validation_accepts_named_capture_references() {
        assert!(validate_correction_rule_syntax_with_mode(
            &CorrectionRuleMode::Regex,
            r"(?P<quantity>\d+)粒",
            "${quantity}例",
        )
        .is_ok());
    }

    #[test]
    fn regex_validation_rejects_references_that_run_into_literal_text() {
        assert!(validate_correction_rule_syntax_with_mode(
            &CorrectionRuleMode::Regex,
            r"(\d+)",
            "$1foo",
        )
        .is_err());
    }

    #[test]
    fn regex_validation_accepts_unicode_named_capture_references() {
        assert!(validate_correction_rule_syntax_with_mode(
            &CorrectionRuleMode::Regex,
            r"(?P<数量>\d+)",
            "${数量}",
        )
        .is_ok());
    }

    #[test]
    fn bounded_regex_application_rejects_unbounded_expansion() {
        let input = "x".repeat(300);
        let replacement = "y".repeat(MAX_REGEX_REPLACEMENT_BYTES);
        let result = apply_rule_with_mode(
            &input,
            ".",
            &replacement,
            CorrectionRuleMode::Regex,
        );
        assert_eq!(result, input);
    }

    #[test]
    fn regex_replacement_preserves_literal_dollar_sequences() {
        for replacement in ["$?", "$-", "$例"] {
            assert_eq!(
                apply_rule_with_mode("x", "x", replacement, CorrectionRuleMode::Regex),
                replacement
            );
            assert!(validate_correction_rule_syntax_with_mode(
                &CorrectionRuleMode::Regex,
                "x",
                replacement,
            )
            .is_ok());
        }
    }

    #[test]
    fn applies_literal_replacement() {
        let rules = vec![rule("几粒", "几例")];
        assert_eq!(
            apply_correction_rules("这里有几粒样品", &rules),
            "这里有几例样品"
        );
    }

    #[test]
    fn applies_num_wildcard_for_arabic_digits() {
        let rules = vec![rule("{num}粒", "{num}例")];
        assert_eq!(
            apply_correction_rules("2粒样品和10粒对照", &rules),
            "2例样品和10例对照"
        );
    }

    #[test]
    fn applies_num_wildcard_for_chinese_numbers() {
        let rules = vec![rule("{num}粒", "{num}例")];
        assert_eq!(
            apply_correction_rules("两粒样品和幾粒对照", &rules),
            "两例样品和幾例对照"
        );
    }

    #[test]
    fn disabled_rules_are_ignored() {
        let mut disabled = rule("{num}粒", "{num}例");
        disabled.enabled = false;
        assert_eq!(apply_correction_rules("10粒样品", &[disabled]), "10粒样品");
    }

    #[test]
    fn malformed_rules_are_inert() {
        let rules = vec![
            rule("{num}到{num}粒", "{num}例"),
            rule("几粒", "{num}例"),
            rule("{num}", "{num}例"),
        ];
        assert_eq!(apply_correction_rules("几粒和10粒", &rules), "几粒和10粒");
    }

    #[test]
    fn malformed_regex_rules_are_inert() {
        let long_replacement = "x".repeat(MAX_REGEX_REPLACEMENT_BYTES + 1);
        let rules = vec![
            rule_with_mode("[", "x", CorrectionRuleMode::Regex),
            rule_with_mode("(foo)", "$2", CorrectionRuleMode::Regex),
            rule_with_mode("foo", &long_replacement, CorrectionRuleMode::Regex),
        ];
        assert_eq!(apply_correction_rules("foo", &rules), "foo");
    }

    #[test]
    fn applies_rules_sequentially() {
        let rules = vec![rule("{num}粒", "{num}例"), rule("样本", "样品")];
        assert_eq!(apply_correction_rules("10粒样本", &rules), "10例样品");
    }

    #[test]
    fn syntax_validation_rejects_silent_noops() {
        assert!(validate_correction_rule_syntax("{num}粒", "{num}例").is_ok());
        assert!(validate_correction_rule_syntax("几粒", "几例").is_ok());
        for (pattern, replacement) in [
            ("", "几例"),
            ("{num}", "{num}例"),
            ("{num}到{num}粒", "{num}例"),
            ("几粒", "{num}例"),
        ] {
            assert_eq!(
                validate_correction_rule_syntax(pattern, replacement)
                    .unwrap_err()
                    .code,
                BackendErrorCode::InvalidArgument
            );
        }
    }

    #[test]
    fn legacy_source_defaults_and_round_trips() {
        let json = r#"{"id":"1","pattern":"甲","replacement":"乙","enabled":true,"createdAt":""}"#;
        let rule: CorrectionRule = serde_json::from_str(json).unwrap();
        assert_eq!(rule.source, RuleSource::Manual);
        assert_eq!(rule.mode, CorrectionRuleMode::Literal);
        assert_eq!(
            serde_json::to_string(&RuleSource::Learned).unwrap(),
            "\"learned\""
        );
    }

    #[test]
    fn legacy_rules_omit_literal_mode_while_regex_rules_serialize_mode() {
        let literal = serde_json::to_value(rule("甲", "乙")).unwrap();
        assert!(literal.get("mode").is_none());
        let regex = serde_json::to_value(rule_with_mode(
            r"(\d+)",
            "$1",
            CorrectionRuleMode::Regex,
        ))
        .unwrap();
        assert_eq!(regex["mode"], "regex");
    }

    #[test]
    fn store_accepts_explicit_literal_mode_records() {
        let path = std::env::temp_dir().join(format!(
            "openless-core-explicit-literal-{}.json",
            uuid::Uuid::new_v4().simple()
        ));
        std::fs::write(
            &path,
            serde_json::to_vec(&serde_json::json!([{
                "id": "1",
                "pattern": "甲",
                "replacement": "乙",
                "enabled": true,
                "createdAt": "",
                "source": "manual",
                "mode": "literal"
            }]))
            .unwrap(),
        )
        .unwrap();
        let store = CorrectionRuleStore::at_path(path.clone());
        let rules = store.list().unwrap();
        assert_eq!(rules.len(), 1);
        assert_eq!(rules[0].mode, CorrectionRuleMode::Literal);
        let _ = std::fs::remove_file(path);
    }

    #[test]
    fn store_round_trips_mutations_and_keeps_remove_idempotent() {
        let path = std::env::temp_dir().join(format!(
            "openless-core-correction-{}.json",
            uuid::Uuid::new_v4().simple()
        ));
        let store = CorrectionRuleStore::at_path(path.clone());
        let rule = store.add(" {num}粒 ".into(), " {num}例 ".into()).unwrap();
        assert_eq!(rule.pattern, "{num}粒");
        assert_eq!(store.list().unwrap(), vec![rule.clone()]);

        store.set_enabled(&rule.id, false).unwrap();
        assert!(!store.list().unwrap()[0].enabled);
        store.remove(&rule.id).unwrap();
        store.remove(&rule.id).unwrap();
        assert!(store.list().unwrap().is_empty());

        let _ = std::fs::remove_file(path);
    }
}
