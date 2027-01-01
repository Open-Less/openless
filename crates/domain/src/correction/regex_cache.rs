//! Bounded LRU cache for compiled regex correction rules.
//!
//! Cache keys contain only the regex pattern (never the replacement string), so
//! varying replacement text reuses the same compiled automaton and cannot bloat
//! the cache.

use std::collections::HashMap;
use std::sync::{Arc, Mutex, MutexGuard, OnceLock};

use regex::{Regex, RegexBuilder};

use super::{CorrectionRuleError, CorrectionRuleErrorReason};

pub(crate) const MAX_PATTERN_BYTES: usize = 512;
pub(crate) const MAX_REPLACEMENT_BYTES: usize = 16 * 1024;
const MAX_COMPILED_BYTES: usize = 256 * 1024;
const MAX_DFA_BYTES: usize = 256 * 1024;
const MAX_NEST_LIMIT: u32 = 64;
const MAX_CACHE_ENTRIES: usize = 128;

struct CacheEntry {
    value: Result<Arc<Regex>, CorrectionRuleError>,
    last_used: u64,
}

struct RegexCache {
    entries: HashMap<String, CacheEntry>,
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

    fn get(&mut self, pattern: &str) -> Option<Result<Arc<Regex>, CorrectionRuleError>> {
        let entry = self.entries.get_mut(pattern)?;
        self.clock = self.clock.wrapping_add(1);
        entry.last_used = self.clock;
        #[cfg(test)]
        {
            self.hits += 1;
        }
        Some(entry.value.clone())
    }

    fn insert(
        &mut self,
        pattern: String,
        value: Result<Arc<Regex>, CorrectionRuleError>,
    ) -> Result<Arc<Regex>, CorrectionRuleError> {
        // If another thread compiled the same pattern concurrently, reuse its entry.
        if let Some(existing) = self.entries.get_mut(&pattern) {
            self.clock = self.clock.wrapping_add(1);
            existing.last_used = self.clock;
            return existing.value.clone();
        }
        if self.entries.len() >= self.capacity {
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
            pattern,
            CacheEntry {
                value: value.clone(),
                last_used: self.clock,
            },
        );
        value
    }
}

fn lock_cache(cache: &Mutex<RegexCache>) -> MutexGuard<'_, RegexCache> {
    cache
        .lock()
        .unwrap_or_else(|poisoned| poisoned.into_inner())
}

fn shared_cache() -> &'static Mutex<RegexCache> {
    static CACHE: OnceLock<Mutex<RegexCache>> = OnceLock::new();
    CACHE.get_or_init(|| Mutex::new(RegexCache::new(MAX_CACHE_ENTRIES)))
}

pub(super) fn get_or_compile(pattern: &str) -> Result<Arc<Regex>, CorrectionRuleError> {
    get_or_compile_in(shared_cache(), pattern)
}

fn get_or_compile_in(
    cache: &Mutex<RegexCache>,
    pattern: &str,
) -> Result<Arc<Regex>, CorrectionRuleError> {
    if let Some(cached) = lock_cache(cache).get(pattern) {
        return cached;
    }
    let result = compile(pattern).map(Arc::new);
    lock_cache(cache).insert(pattern.to_owned(), result)
}

fn compile(pattern: &str) -> Result<Regex, CorrectionRuleError> {
    RegexBuilder::new(pattern)
        .size_limit(MAX_COMPILED_BYTES)
        .dfa_size_limit(MAX_DFA_BYTES)
        .nest_limit(MAX_NEST_LIMIT)
        .build()
        .map_err(|error| match error {
            regex::Error::CompiledTooBig(limit) => CorrectionRuleError::limit(
                CorrectionRuleErrorReason::RegexTooComplex,
                None,
                limit,
                Some(format!("compiled automaton exceeded {limit} bytes")),
            ),
            regex::Error::Syntax(detail) => {
                let reason = if detail.contains("nesting limit")
                    || detail.contains("exceeds the maximum allowed")
                    || detail.contains("exceed the maximum number of nested")
                {
                    CorrectionRuleErrorReason::RegexTooComplex
                } else {
                    CorrectionRuleErrorReason::InvalidRegex
                };
                CorrectionRuleError::syntax(reason, detail)
            }
            other => CorrectionRuleError::syntax(
                CorrectionRuleErrorReason::InvalidRegex,
                other.to_string(),
            ),
        })
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn caches_by_pattern_and_evicts_lru_entries() {
        let cache = Mutex::new(RegexCache::new(2));
        let first = get_or_compile_in(&cache, r"(\d+)粒").unwrap();
        let second = get_or_compile_in(&cache, r"(\d+)粒").unwrap();
        assert!(Arc::ptr_eq(&first, &second));
        assert_eq!(lock_cache(&cache).compiles, 1);
        assert_eq!(lock_cache(&cache).hits, 1);

        let _ = get_or_compile_in(&cache, "foo").unwrap();
        let _ = get_or_compile_in(&cache, r"(\d+)粒").unwrap();
        let _ = get_or_compile_in(&cache, "baz").unwrap();
        let guard = lock_cache(&cache);
        assert_eq!(guard.entries.len(), 2);
        assert!(guard.entries.contains_key(r"(\d+)粒"));
        assert!(guard.entries.contains_key("baz"));
    }

    #[test]
    fn caches_compile_errors_and_recovers_from_poisoned_mutex() {
        let cache = Arc::new(Mutex::new(RegexCache::new(2)));
        let poisoned_cache = Arc::clone(&cache);
        let _ = std::thread::spawn(move || {
            let _guard = poisoned_cache.lock().unwrap();
            panic!("simulate panic while holding cache lock");
        })
        .join();
        assert!(cache.is_poisoned());

        let err1 = get_or_compile_in(&cache, "(unclosed").unwrap_err();
        let err2 = get_or_compile_in(&cache, "(unclosed").unwrap_err();
        assert_eq!(err1, err2);
        assert_eq!(lock_cache(&cache).compiles, 1);
        assert_eq!(lock_cache(&cache).hits, 1);
    }
}
