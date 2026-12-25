//! Bounded LRU cache and validation for compiled regex correction rules.

use std::collections::HashMap;
use std::sync::{Arc, OnceLock};

use parking_lot::Mutex;
use regex::{Regex, RegexBuilder};
use serde_json::{json, Value};

use crate::errors::{BackendError, BackendErrorCode};

pub(super) const MAX_PATTERN_BYTES: usize = 512;
pub(super) const MAX_REPLACEMENT_BYTES: usize = 16 * 1024;
const MAX_COMPILED_BYTES: usize = 256 * 1024;
const MAX_DFA_BYTES: usize = 256 * 1024;
const MAX_NEST_LIMIT: u32 = 64;
const MAX_CACHE_ENTRIES: usize = 128;

pub(super) struct CompiledRegex {
    pub(super) regex: Regex,
    /// Number of `$ref` / `${ref}` capture expansions validated in `replacement`.
    pub(super) capture_refs: usize,
}

#[derive(Hash, PartialEq, Eq, Clone)]
struct CacheKey {
    pattern: String,
    replacement: String,
}

struct CacheEntry {
    value: Result<Arc<CompiledRegex>, BackendError>,
    last_used: u64,
}

struct RegexCache {
    entries: HashMap<CacheKey, CacheEntry>,
    clock: u64,
    capacity: usize,
    #[cfg(test)]
    compiles: usize,
    #[cfg(test)]
    hits: usize,
}

impl RegexCache {
    fn new(capacity: usize) -> Self {
        Self {
            entries: HashMap::with_capacity(capacity.min(MAX_CACHE_ENTRIES)),
            clock: 0,
            capacity: capacity.max(1),
            #[cfg(test)]
            compiles: 0,
            #[cfg(test)]
            hits: 0,
        }
    }

    fn get(&mut self, key: &CacheKey) -> Option<Result<Arc<CompiledRegex>, BackendError>> {
        let entry = self.entries.get_mut(key)?;
        self.clock = self.clock.wrapping_add(1);
        entry.last_used = self.clock;
        #[cfg(test)]
        {
            self.hits += 1;
        }
        Some(entry.value.clone())
    }

    fn insert(&mut self, key: CacheKey, value: Result<Arc<CompiledRegex>, BackendError>) {
        if !self.entries.contains_key(&key) && self.entries.len() >= self.capacity {
            if let Some(evict) = self
                .entries
                .iter()
                .min_by_key(|(_, entry)| entry.last_used)
                .map(|(k, _)| k.clone())
            {
                self.entries.remove(&evict);
            }
        }
        self.clock = self.clock.wrapping_add(1);
        #[cfg(test)]
        {
            self.compiles += 1;
        }
        self.entries.insert(
            key,
            CacheEntry {
                value,
                last_used: self.clock,
            },
        );
    }
}

fn shared_cache() -> &'static Mutex<RegexCache> {
    static CACHE: OnceLock<Mutex<RegexCache>> = OnceLock::new();
    CACHE.get_or_init(|| Mutex::new(RegexCache::new(MAX_CACHE_ENTRIES)))
}

pub(super) fn get_or_compile(
    pattern: &str,
    replacement: &str,
) -> Result<Arc<CompiledRegex>, BackendError> {
    get_or_compile_in(shared_cache(), pattern, replacement)
}

fn get_or_compile_in(
    cache: &Mutex<RegexCache>,
    pattern: &str,
    replacement: &str,
) -> Result<Arc<CompiledRegex>, BackendError> {
    let key = CacheKey {
        pattern: pattern.to_owned(),
        replacement: replacement.to_owned(),
    };
    if let Some(cached) = cache.lock().get(&key) {
        return cached;
    }
    let result = compile(pattern, replacement).map(Arc::new);
    cache.lock().insert(key, result.clone());
    result
}

fn compile(pattern: &str, replacement: &str) -> Result<CompiledRegex, BackendError> {
    let regex = RegexBuilder::new(pattern)
        .size_limit(MAX_COMPILED_BYTES)
        .dfa_size_limit(MAX_DFA_BYTES)
        .nest_limit(MAX_NEST_LIMIT)
        .build()
        .map_err(|error| match error {
            regex::Error::CompiledTooBig(limit) => regex_error(
                "regex_too_complex",
                format!("regex exceeds complexity limit ({limit} bytes)"),
                json!({ "detail": format!("compiled automaton exceeded {limit} bytes") }),
            ),
            regex::Error::Syntax(detail) => {
                let reason = if detail.contains("nesting limit")
                    || detail.contains("exceeds the maximum allowed")
                {
                    "regex_too_complex"
                } else {
                    "invalid_regex"
                };
                regex_error(
                    reason,
                    format!("invalid regex pattern: {detail}"),
                    json!({ "detail": detail }),
                )
            }
            other => regex_error(
                "invalid_regex",
                format!("invalid regex pattern: {other}"),
                json!({ "detail": other.to_string() }),
            ),
        })?;
    let capture_refs = validate_replacement_refs(replacement, &regex)?;
    Ok(CompiledRegex {
        regex,
        capture_refs,
    })
}

/// Validates `$ref` / `${ref}` capture syntax against `regex` so invalid references
/// fail loudly instead of silently expanding to `""` in `Captures::expand`.
fn validate_replacement_refs(replacement: &str, regex: &Regex) -> Result<usize, BackendError> {
    let bytes = replacement.as_bytes();
    let mut refs = 0usize;
    let mut i = 0usize;

    while i < bytes.len() {
        if bytes[i] != b'$' {
            i += 1;
            continue;
        }
        match bytes.get(i + 1) {
            Some(b'$') => i += 2,
            Some(b'{') => {
                let start = i + 2;
                let Some(rel_end) = bytes[start..].iter().position(|&b| b == b'}') else {
                    return Err(regex_error(
                        "unclosed_replacement_ref",
                        "replacement contains an unclosed '${...}' reference; use '$$' for a literal '$'",
                        Value::Null,
                    ));
                };
                let name = &replacement[start..start + rel_end];
                if name.is_empty() {
                    return Err(regex_error(
                        "invalid_replacement_ref",
                        "replacement contains an empty '${}' reference; use '$$' for a literal '$'",
                        Value::Null,
                    ));
                }
                check_capture_ref(regex, name, true)?;
                refs += 1;
                i = start + rel_end + 1;
            }
            Some(&next) if next.is_ascii_alphanumeric() || next == b'_' => {
                let start = i + 1;
                let mut end = start + 1;
                while end < bytes.len() && (bytes[end].is_ascii_alphanumeric() || bytes[end] == b'_')
                {
                    end += 1;
                }
                check_capture_ref(regex, &replacement[start..end], false)?;
                refs += 1;
                i = end;
            }
            _ => i += 1,
        }
    }
    Ok(refs)
}

fn check_capture_ref(regex: &Regex, name: &str, braced: bool) -> Result<(), BackendError> {
    let reference = if braced {
        format!("${{{name}}}")
    } else {
        format!("${name}")
    };
    let captures_len = regex.captures_len();
    if name.bytes().all(|b| b.is_ascii_digit()) {
        if name.parse::<usize>().is_ok_and(|idx| idx < captures_len) {
            return Ok(());
        }
        let count = captures_len.saturating_sub(1);
        return Err(regex_error(
            "capture_index_out_of_range",
            format!(
                "replacement references {reference}, but the regex defines {count} capture group(s) ($0 matches all; use '$$' for literal '$')"
            ),
            json!({ "reference": reference, "captureCount": count }),
        ));
    }
    if regex.capture_names().any(|candidate| candidate == Some(name)) {
        return Ok(());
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
    let message = match &hint {
        Some(h) => format!("replacement references unknown group {reference}; did you mean {h}?"),
        None => format!("replacement references unknown group {reference}; use '$$' for literal '$'"),
    };
    Err(regex_error(
        "unknown_capture_group",
        message,
        json!({ "reference": reference, "hint": hint }),
    ))
}

pub(super) fn syntax_error(reason: &str, message: impl Into<String>) -> BackendError {
    regex_error(reason, message, Value::Null)
}

fn regex_error(reason: &str, message: impl Into<String>, extra: Value) -> BackendError {
    let mut details = serde_json::Map::new();
    details.insert("kind".into(), json!("correction_rule"));
    details.insert("reason".into(), json!(reason));
    if let Value::Object(map) = extra {
        details.extend(map);
    }
    let mut error = BackendError::new(BackendErrorCode::InvalidArgument, message);
    error.details = Some(Value::Object(details));
    error
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn caches_and_evicts_lru_entries() {
        let cache = Mutex::new(RegexCache::new(2));
        let first = get_or_compile_in(&cache, r"(\d+)粒", "$1例").unwrap();
        let second = get_or_compile_in(&cache, r"(\d+)粒", "$1例").unwrap();
        assert!(Arc::ptr_eq(&first, &second));
        assert_eq!(cache.lock().compiles, 1);
        assert_eq!(cache.lock().hits, 1);

        let _ = get_or_compile_in(&cache, "foo", "bar").unwrap();
        let _ = get_or_compile_in(&cache, r"(\d+)粒", "$1例").unwrap();
        let _ = get_or_compile_in(&cache, "baz", "qux").unwrap();
        let guard = cache.lock();
        assert_eq!(guard.entries.len(), 2);
        assert!(guard.entries.contains_key(&CacheKey {
            pattern: r"(\d+)粒".into(),
            replacement: "$1例".into(),
        }));
        assert!(guard.entries.contains_key(&CacheKey {
            pattern: "baz".into(),
            replacement: "qux".into(),
        }));
    }
}
