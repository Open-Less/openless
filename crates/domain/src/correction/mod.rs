//! Deterministic correction rules supporting literal, `{num}`, and regex modes.

mod engine;
mod regex_cache;

use std::fmt;

use serde::{Deserialize, Serialize};

pub use engine::{
    apply_correction_rules, apply_rule, validate_correction_rule_syntax, validate_rule_syntax,
    CorrectionStream,
};

fn default_true() -> bool {
    true
}

/// Origin of a deterministic correction rule.
#[derive(Debug, Clone, Copy, Serialize, Deserialize, PartialEq, Eq, Default)]
#[serde(rename_all = "camelCase")]
pub enum RuleSource {
    #[default]
    Manual,
    Learned,
}

/// One deterministic text correction shared by dictation and selection flows.
#[derive(Debug, Clone, Serialize, Deserialize, PartialEq, Eq)]
#[serde(rename_all = "camelCase")]
pub struct CorrectionRule {
    pub id: String,
    pub pattern: String,
    pub replacement: String,
    #[serde(default = "default_true")]
    pub enabled: bool,
    #[serde(default)]
    pub created_at: String,
    #[serde(default)]
    pub source: RuleSource,
    #[serde(default, skip_serializing_if = "std::ops::Not::not")]
    pub is_regex: bool,
}

/// Static, machine-readable reason why a correction rule failed validation.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub enum CorrectionRuleErrorReason {
    EmptyPattern,
    EmptyRegex,
    PatternTooLong,
    ReplacementTooLong,
    UnsupportedNumWildcard,
    RegexTooComplex,
    InvalidRegex,
    UnclosedReplacementRef,
    InvalidReplacementRef,
    CaptureIndexOutOfRange,
    UnknownCaptureGroup,
}

impl CorrectionRuleErrorReason {
    pub const fn as_str(self) -> &'static str {
        match self {
            Self::EmptyPattern => "empty_pattern",
            Self::EmptyRegex => "empty_regex",
            Self::PatternTooLong => "pattern_too_long",
            Self::ReplacementTooLong => "replacement_too_long",
            Self::UnsupportedNumWildcard => "unsupported_num_wildcard",
            Self::RegexTooComplex => "regex_too_complex",
            Self::InvalidRegex => "invalid_regex",
            Self::UnclosedReplacementRef => "unclosed_replacement_ref",
            Self::InvalidReplacementRef => "invalid_replacement_ref",
            Self::CaptureIndexOutOfRange => "capture_index_out_of_range",
            Self::UnknownCaptureGroup => "unknown_capture_group",
        }
    }
}

/// Failure-specific context carried by [`CorrectionRuleError`].
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum CorrectionRuleErrorContext {
    Limit {
        limit: usize,
        detail: Option<String>,
    },
    Syntax {
        detail: String,
    },
    CaptureOutOfRange {
        reference: String,
        capture_count: usize,
    },
    UnknownGroup {
        reference: String,
        hint: Option<String>,
    },
}

/// Structured validation error for a correction rule.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct CorrectionRuleError {
    pub reason: CorrectionRuleErrorReason,
    /// Optional byte offset in the validated pattern or replacement string.
    pub position: Option<usize>,
    /// Optional failure-specific detail for diagnostics and UI hints.
    pub context: Option<CorrectionRuleErrorContext>,
}

impl CorrectionRuleError {
    pub(crate) fn simple(reason: CorrectionRuleErrorReason, position: Option<usize>) -> Self {
        Self {
            reason,
            position,
            context: None,
        }
    }

    pub(crate) fn limit(
        reason: CorrectionRuleErrorReason,
        position: Option<usize>,
        limit: usize,
        detail: Option<String>,
    ) -> Self {
        Self {
            reason,
            position,
            context: Some(CorrectionRuleErrorContext::Limit { limit, detail }),
        }
    }

    pub(crate) fn syntax(reason: CorrectionRuleErrorReason, detail: String) -> Self {
        Self {
            reason,
            position: None,
            context: Some(CorrectionRuleErrorContext::Syntax { detail }),
        }
    }

    pub(crate) fn capture_out_of_range(
        position: usize,
        reference: String,
        capture_count: usize,
    ) -> Self {
        Self {
            reason: CorrectionRuleErrorReason::CaptureIndexOutOfRange,
            position: Some(position),
            context: Some(CorrectionRuleErrorContext::CaptureOutOfRange {
                reference,
                capture_count,
            }),
        }
    }

    pub(crate) fn unknown_group(position: usize, reference: String, hint: Option<String>) -> Self {
        Self {
            reason: CorrectionRuleErrorReason::UnknownCaptureGroup,
            position: Some(position),
            context: Some(CorrectionRuleErrorContext::UnknownGroup { reference, hint }),
        }
    }
}

impl fmt::Display for CorrectionRuleError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self.reason {
            CorrectionRuleErrorReason::EmptyPattern => {
                f.write_str("correction rule pattern is empty")
            }
            CorrectionRuleErrorReason::EmptyRegex => f.write_str("regex pattern is empty"),
            CorrectionRuleErrorReason::PatternTooLong => match self.context.as_ref() {
                Some(CorrectionRuleErrorContext::Limit { limit, .. }) => {
                    write!(f, "regex pattern exceeds {limit} bytes")
                }
                _ => f.write_str("regex pattern is too long"),
            },
            CorrectionRuleErrorReason::ReplacementTooLong => match self.context.as_ref() {
                Some(CorrectionRuleErrorContext::Limit { limit, .. }) => {
                    write!(f, "regex replacement exceeds {limit} bytes")
                }
                _ => f.write_str("regex replacement is too long"),
            },
            CorrectionRuleErrorReason::UnsupportedNumWildcard => {
                f.write_str("unsupported correction rule syntax")
            }
            CorrectionRuleErrorReason::RegexTooComplex => match self.context.as_ref() {
                Some(CorrectionRuleErrorContext::Limit { limit, .. }) => {
                    write!(f, "regex exceeds complexity limit ({limit} bytes)")
                }
                Some(CorrectionRuleErrorContext::Syntax { detail }) => {
                    write!(f, "invalid regex pattern: {detail}")
                }
                _ => f.write_str("regex exceeds complexity limit"),
            },
            CorrectionRuleErrorReason::InvalidRegex => match self.context.as_ref() {
                Some(CorrectionRuleErrorContext::Syntax { detail }) => {
                    write!(f, "invalid regex pattern: {detail}")
                }
                _ => f.write_str("invalid regex pattern"),
            },
            CorrectionRuleErrorReason::UnclosedReplacementRef => f.write_str(
                "replacement contains an unclosed '${...}' reference; use '$$' for a literal '$'",
            ),
            CorrectionRuleErrorReason::InvalidReplacementRef => f.write_str(
                "replacement contains an empty '${}' reference; use '$$' for a literal '$'",
            ),
            CorrectionRuleErrorReason::CaptureIndexOutOfRange => match self.context.as_ref() {
                Some(CorrectionRuleErrorContext::CaptureOutOfRange {
                    reference,
                    capture_count,
                }) => write!(
                    f,
                    "replacement references {reference}, but the regex defines {capture_count} capture group(s) ($0 matches all; use '$$' for literal '$')"
                ),
                _ => f.write_str("replacement capture index is out of range"),
            },
            CorrectionRuleErrorReason::UnknownCaptureGroup => match self.context.as_ref() {
                Some(CorrectionRuleErrorContext::UnknownGroup {
                    reference,
                    hint: Some(hint),
                }) => write!(
                    f,
                    "replacement references unknown group {reference}; did you mean {hint}?"
                ),
                Some(CorrectionRuleErrorContext::UnknownGroup {
                    reference,
                    hint: None,
                }) => write!(
                    f,
                    "replacement references unknown group {reference}; use '$$' for literal '$'"
                ),
                _ => f.write_str("replacement references an unknown capture group"),
            },
        }
    }
}

impl std::error::Error for CorrectionRuleError {}
