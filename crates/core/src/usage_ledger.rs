//! Local service-use metadata. Content, credentials and inferred prices are never stored.

use crate::errors::BackendError;
use crate::persistence::persistence_error;
use crate::store::{DocHandle, Scope};
use serde::{Deserialize, Serialize};
use std::collections::{BTreeMap, BTreeSet};
use std::path::PathBuf;
use std::sync::{
    atomic::{AtomicU64, Ordering},
    mpsc, Arc, Mutex,
};
use uuid::Uuid;

mod retention;
use retention::{retention_key, EMPTY_DOCUMENT, MAX_RECORDS};

#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub enum ServiceKind {
    Asr,
    Llm,
    Tts,
    Multimodal,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub enum ServicePurpose {
    Dictation,
    DictationPostprocess,
    Translation,
    Question,
    Selection,
    QuickNote,
    VoiceEdit,
    CloudNote,
    Other,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub enum ServiceOutcome {
    Succeeded,
    Failed,
    Cancelled,
    Unknown,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub enum CacheInputAccounting {
    Inclusive,
    ExcludesCache,
}

#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
pub struct ReportedTokens {
    pub input_accounting: Option<CacheInputAccounting>,
    pub input: Option<u64>,
    pub output: Option<u64>,
    pub cached_input: Option<u64>,
    pub cache_write_input: Option<u64>,
    pub reasoning: Option<u64>,
}

fn cache_creation_bucket_tokens(object: &serde_json::Value) -> Option<u64> {
    let mut found = false;
    let mut total = 0u64;
    for key in ["ephemeral_5m_input_tokens", "ephemeral_1h_input_tokens"] {
        if let Some(value) = object.get(key).and_then(|v| v.as_u64()) {
            found = true;
            total = total.saturating_add(value);
        }
    }
    found.then_some(total)
}

impl ReportedTokens {
    pub fn from_response(value: &serde_json::Value) -> Option<Self> {
        let usage = value
            .get("usage")
            .filter(|usage| usage.is_object())
            .or_else(|| {
                value
                    .pointer("/response/usage")
                    .filter(|usage| usage.is_object())
            })
            .or_else(|| {
                value
                    .pointer("/message/usage")
                    .filter(|usage| usage.is_object())
            })
            .or_else(|| value.get("usageMetadata").filter(|usage| usage.is_object()))?;
        let top_level_cache_creation = usage
            .get("cache_creation")
            .and_then(cache_creation_bucket_tokens);
        let nested_prompt_cache_creation = usage
            .pointer("/prompt_tokens_details/cache_creation")
            .and_then(cache_creation_bucket_tokens);
        let nested_input_cache_creation = usage
            .pointer("/input_tokens_details/cache_creation")
            .and_then(cache_creation_bucket_tokens);
        let additive = usage.get("cache_read_input_tokens").is_some()
            || usage.get("cache_creation_input_tokens").is_some()
            || top_level_cache_creation.is_some();
        let inclusive = usage.get("prompt_tokens").is_some()
            || usage.get("promptTokenCount").is_some()
            || usage
                .pointer("/input_tokens_details/cached_tokens")
                .is_some()
            || usage
                .pointer("/input_token_details/cached_tokens")
                .is_some()
            || usage
                .pointer("/input_tokens_details/cache_write_tokens")
                .is_some()
            || usage
                .pointer("/input_token_details/cache_write_tokens")
                .is_some()
            || usage
                .pointer("/input_tokens_details/cache_creation_input_tokens")
                .is_some()
            || usage
                .pointer("/input_token_details/cache_creation_input_tokens")
                .is_some()
            || usage
                .pointer("/prompt_tokens_details/cache_creation_input_tokens")
                .is_some()
            || usage
                .pointer("/prompt_tokens_details/cache_write_tokens")
                .is_some()
            || usage
                .pointer("/prompt_tokens_details/cached_tokens")
                .is_some()
            || nested_prompt_cache_creation.is_some()
            || nested_input_cache_creation.is_some()
            || usage.get("prompt_cache_hit_tokens").is_some()
            || usage.get("cachedContentTokenCount").is_some();
        let input_fields = ["input_tokens", "prompt_tokens", "promptTokenCount"]
            .iter()
            .filter(|name| usage.get(**name).is_some())
            .count();
        let input_accounting = match (additive, inclusive, input_fields > 1) {
            (true, false, false) => Some(CacheInputAccounting::ExcludesCache),
            (false, true, false) => Some(CacheInputAccounting::Inclusive),
            _ => None,
        };
        let tokens = Self {
            input_accounting,
            input: usage
                .get("input_tokens")
                .or_else(|| usage.get("prompt_tokens"))
                .or_else(|| usage.get("promptTokenCount"))
                .and_then(|value| value.as_u64()),
            output: usage
                .get("output_tokens")
                .or_else(|| usage.get("completion_tokens"))
                .or_else(|| usage.get("candidatesTokenCount"))
                .and_then(|value| value.as_u64()),
            cached_input: usage
                .pointer("/input_tokens_details/cached_tokens")
                .or_else(|| usage.pointer("/input_token_details/cached_tokens"))
                .or_else(|| usage.pointer("/prompt_tokens_details/cached_tokens"))
                .or_else(|| usage.get("prompt_cache_hit_tokens"))
                .or_else(|| usage.get("cache_read_input_tokens"))
                .or_else(|| usage.get("cachedContentTokenCount"))
                .and_then(|value| value.as_u64()),
            cache_write_input: usage
                .get("cache_creation_input_tokens")
                .and_then(|value| value.as_u64())
                .or(top_level_cache_creation)
                .or_else(|| {
                    usage
                        .pointer("/input_tokens_details/cache_write_tokens")
                        .and_then(|value| value.as_u64())
                })
                .or_else(|| {
                    usage
                        .pointer("/input_token_details/cache_write_tokens")
                        .and_then(|value| value.as_u64())
                })
                .or_else(|| {
                    usage
                        .pointer("/input_tokens_details/cache_creation_input_tokens")
                        .and_then(|value| value.as_u64())
                })
                .or_else(|| {
                    usage
                        .pointer("/input_token_details/cache_creation_input_tokens")
                        .and_then(|value| value.as_u64())
                })
                .or_else(|| {
                    usage
                        .pointer("/prompt_tokens_details/cache_creation_input_tokens")
                        .and_then(|value| value.as_u64())
                })
                .or_else(|| {
                    usage
                        .pointer("/prompt_tokens_details/cache_write_tokens")
                        .and_then(|value| value.as_u64())
                })
                .or(nested_input_cache_creation)
                .or(nested_prompt_cache_creation),
            reasoning: usage
                .pointer("/output_tokens_details/reasoning_tokens")
                .or_else(|| usage.pointer("/output_token_details/reasoning_tokens"))
                .or_else(|| usage.pointer("/completion_tokens_details/reasoning_tokens"))
                .or_else(|| usage.get("thoughtsTokenCount"))
                .and_then(|value| value.as_u64()),
        };
        (tokens.input.is_some()
            || tokens.output.is_some()
            || tokens.cached_input.is_some()
            || tokens.cache_write_input.is_some()
            || tokens.reasoning.is_some())
        .then_some(tokens)
    }

    pub fn merge_report(&mut self, newer: Self) {
        // A cache count without a known convention also marks an earlier conflict.
        let ambiguous = |report: &Self| {
            report.input_accounting.is_none()
                && (report.cached_input.is_some() || report.cache_write_input.is_some())
        };
        self.input_accounting = match (self.input_accounting, newer.input_accounting) {
            _ if ambiguous(self) || ambiguous(&newer) => None,
            (Some(a), Some(b)) if a != b => None,
            (previous, next) => next.or(previous),
        };
        if newer.input.is_some() {
            self.input = newer.input;
        }
        if newer.output.is_some() {
            self.output = newer.output;
        }
        if newer.cached_input.is_some() {
            self.cached_input = newer.cached_input;
        }
        if newer.cache_write_input.is_some() {
            self.cache_write_input = newer.cache_write_input;
        }
        if newer.reasoning.is_some() {
            self.reasoning = newer.reasoning;
        }
    }
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
pub struct UsageRecord {
    pub id: Uuid,
    pub occurred_at_ms: i64,
    pub kind: ServiceKind,
    pub purpose: ServicePurpose,
    pub outcome: ServiceOutcome,
    pub provider: Option<String>,
    #[serde(default)]
    pub service: Option<String>,
    #[serde(default)]
    pub protocol: Option<String>,
    #[serde(default)]
    pub input_accounting: Option<CacheInputAccounting>,
    pub channel: Option<String>,
    pub model: Option<String>,
    pub audio_ms: Option<u64>,
    pub input_tokens: Option<u64>,
    pub output_tokens: Option<u64>,
    pub cached_input_tokens: Option<u64>,
    pub cache_write_input_tokens: Option<u64>,
    pub reasoning_tokens: Option<u64>,
    pub synthesized_characters: Option<u64>,
}

fn identifier_valid(value: &str) -> bool {
    let lower = value.to_ascii_lowercase();
    !value.is_empty()
        && value.len() <= 160
        && !value.contains("://")
        && !lower.starts_with("sk-")
        && !lower.starts_with("bearer")
        && value
            .chars()
            .all(|character| character.is_alphanumeric() || "._-/+:".contains(character))
}

pub fn sanitized_identifier(value: &str) -> Option<String> {
    let value = value.trim();
    identifier_valid(value).then(|| value.to_owned())
}

impl UsageRecord {
    pub(crate) fn valid(&self) -> bool {
        !self.id.is_nil()
            && self.occurred_at_ms > 0
            && self.provider.as_deref().is_none_or(identifier_valid)
            && self.service.as_deref().is_none_or(identifier_valid)
            && self.protocol.as_deref().is_none_or(identifier_valid)
            && self.channel.as_deref().is_none_or(identifier_valid)
            && self.model.as_deref().is_none_or(identifier_valid)
    }

    pub fn is_cache_eligible(&self) -> bool {
        matches!(self.kind, ServiceKind::Llm | ServiceKind::Multimodal)
    }

    /// Full prompt input token denominator for cache hit-rate accounting when
    /// the provider's input accounting convention is unambiguous.
    pub fn effective_input_tokens(&self) -> Option<u128> {
        match self.input_accounting {
            Some(CacheInputAccounting::Inclusive) => self.input_tokens.map(u128::from),
            Some(CacheInputAccounting::ExcludesCache) => {
                let input = self.input_tokens?;
                let cached = self.cached_input_tokens?;
                let write = self.cache_write_input_tokens?;
                Some(u128::from(input) + u128::from(cached) + u128::from(write))
            }
            None => None,
        }
    }
}

/// Authoritative prompt-cache telemetry state for an aggregated slice of usage records.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum CacheCoverageStatus {
    /// No LLM or multimodal calls exist in the selected slice (e.g. empty or ASR/TTS only).
    NoEligibleCalls,
    /// Eligible calls exist, but none reported cache read or cache write fields.
    Unreported,
    /// Cache writes were reported, without comparable cache read/denominator samples.
    WriteOnly,
    /// Cache fields were reported, but denominator accounting was absent, zero, or inconsistent
    /// (for example historical records without `inputAccounting`).
    Uncomparable,
    /// Comparable cache samples exist and reported zero cached read tokens (`0.0%`).
    ZeroHits { partial: bool, has_writes: bool },
    /// Comparable cache samples exist with positive cached read tokens.
    Hits { partial: bool, has_writes: bool },
}

#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
pub struct UsageFilter {
    pub from_ms: Option<i64>,
    pub to_ms: Option<i64>,
    pub purpose: Option<ServicePurpose>,
    pub kind: Option<ServiceKind>,
}

impl UsageFilter {
    pub fn matches_window(&self, record: &UsageRecord) -> bool {
        if self
            .from_ms
            .is_some_and(|from_ms| record.occurred_at_ms < from_ms)
        {
            return false;
        }
        if self
            .to_ms
            .is_some_and(|to_ms| record.occurred_at_ms > to_ms)
        {
            return false;
        }
        self.kind.is_none_or(|kind| record.kind == kind)
    }

    pub fn matches(&self, record: &UsageRecord) -> bool {
        self.matches_window(record) && self.purpose.is_none_or(|purpose| record.purpose == purpose)
    }
}

#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct UsageMetrics {
    pub calls: usize,
    pub eligible_calls: usize,
    pub input_tokens: u128,
    pub input_reported_calls: usize,
    pub output_tokens: u128,
    pub output_reported_calls: usize,
    pub cached_input_tokens: u128,
    pub cache_read_reported_calls: usize,
    pub cache_write_input_tokens: u128,
    pub cache_write_reported_calls: usize,
    pub reasoning_tokens: u128,
    pub reasoning_reported_calls: usize,
    pub synthesized_characters: u128,
    pub tts_reported_calls: usize,
    pub comparable_calls: usize,
    pub comparable_cached_tokens: u128,
    pub comparable_input_tokens: u128,
    pub hit_calls: usize,
    pub zero_hit_calls: usize,
    pub write_only_calls: usize,
    pub uncomparable_cache_calls: usize,
    pub unreported_cache_calls: usize,
}

impl UsageMetrics {
    pub fn add(&mut self, record: &UsageRecord) {
        self.calls += 1;
        if let Some(n) = record.input_tokens {
            self.input_reported_calls += 1;
            self.input_tokens += u128::from(n);
        }
        if let Some(n) = record.output_tokens {
            self.output_reported_calls += 1;
            self.output_tokens += u128::from(n);
        }
        if let Some(n) = record.cached_input_tokens {
            self.cache_read_reported_calls += 1;
            self.cached_input_tokens += u128::from(n);
        }
        if let Some(n) = record.cache_write_input_tokens {
            self.cache_write_reported_calls += 1;
            self.cache_write_input_tokens += u128::from(n);
        }
        if let Some(n) = record.reasoning_tokens {
            self.reasoning_reported_calls += 1;
            self.reasoning_tokens += u128::from(n);
        }
        if let Some(n) = record.synthesized_characters {
            self.tts_reported_calls += 1;
            self.synthesized_characters += u128::from(n);
        }

        if !record.is_cache_eligible() {
            return;
        }
        self.eligible_calls += 1;

        if let Some(cached) = record.cached_input_tokens {
            let cached_u128 = u128::from(cached);
            if let Some(full) = record
                .effective_input_tokens()
                .filter(|&full| full > 0 && cached_u128 <= full)
            {
                self.comparable_calls += 1;
                self.comparable_cached_tokens += cached_u128;
                self.comparable_input_tokens += full;
                if cached > 0 {
                    self.hit_calls += 1;
                } else {
                    self.zero_hit_calls += 1;
                }
                return;
            }
            self.uncomparable_cache_calls += 1;
        } else if let Some(write) = record.cache_write_input_tokens {
            if write > 0 {
                self.write_only_calls += 1;
            } else {
                self.uncomparable_cache_calls += 1;
            }
        } else {
            self.unreported_cache_calls += 1;
        }
    }

    pub fn is_partial_coverage(&self) -> bool {
        self.comparable_calls > 0 && self.comparable_calls < self.eligible_calls
    }

    pub fn hit_rate_percent(&self) -> Option<f64> {
        (self.comparable_input_tokens > 0).then(|| {
            self.comparable_cached_tokens as f64 * 100.0 / self.comparable_input_tokens as f64
        })
    }

    pub fn cache_status(&self) -> CacheCoverageStatus {
        if self.eligible_calls == 0 {
            return CacheCoverageStatus::NoEligibleCalls;
        }
        let partial = self.is_partial_coverage();
        let has_writes = self.cache_write_input_tokens > 0;
        if self.comparable_calls > 0 {
            if self.comparable_cached_tokens > 0 {
                CacheCoverageStatus::Hits {
                    partial,
                    has_writes,
                }
            } else {
                CacheCoverageStatus::ZeroHits {
                    partial,
                    has_writes,
                }
            }
        } else if has_writes {
            CacheCoverageStatus::WriteOnly
        } else if self.uncomparable_cache_calls > 0 {
            CacheCoverageStatus::Uncomparable
        } else {
            CacheCoverageStatus::Unreported
        }
    }
}

pub fn usage_model_key(record: &UsageRecord) -> String {
    let mut key = String::new();
    for part in [
        record.service.as_deref().or(record.provider.as_deref()),
        record.channel.as_deref(),
        record.model.as_deref(),
        record.protocol.as_deref(),
    ]
    .into_iter()
    .flatten()
    .filter(|value| !value.is_empty())
    {
        if !key.is_empty() {
            key.push_str(" · ");
        }
        key.push_str(part);
    }
    key
}

#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct UsageSummary {
    pub totals: UsageMetrics,
    pub by_model: BTreeMap<String, UsageMetrics>,
    pub by_purpose: BTreeMap<(ServicePurpose, String), UsageMetrics>,
    pub available_purposes: Vec<ServicePurpose>,
}

pub fn aggregate_usage(records: &[UsageRecord], filter: &UsageFilter) -> UsageSummary {
    let mut summary = UsageSummary::default();
    let mut purposes = BTreeSet::new();
    for record in records {
        if !filter.matches_window(record) {
            continue;
        }
        purposes.insert(record.purpose);
        if !filter.matches(record) {
            continue;
        }
        summary.totals.add(record);
        let key = usage_model_key(record);
        if let Some(metrics) = summary.by_model.get_mut(&key) {
            metrics.add(record);
        } else {
            let mut metrics = UsageMetrics::default();
            metrics.add(record);
            summary.by_model.insert(key.clone(), metrics);
        }
        summary
            .by_purpose
            .entry((record.purpose, key))
            .or_default()
            .add(record);
    }
    summary.available_purposes = purposes.into_iter().collect();
    summary
}

pub struct UsageLedger {
    doc: DocHandle,
    access: Mutex<()>,
    generation: AtomicU64,
}

enum WriterCommand {
    Append(u64, Box<UsageRecord>),
    Flush(mpsc::Sender<()>),
    Clear(mpsc::Sender<Result<(), BackendError>>),
}

pub struct UsageRecorder {
    ledger: Arc<UsageLedger>,
    sender: mpsc::SyncSender<WriterCommand>,
    dropped_or_failed: Arc<AtomicU64>,
    on_change: Arc<dyn Fn() + Send + Sync>,
}

impl UsageRecorder {
    pub fn start(ledger: Arc<UsageLedger>) -> Result<Self, BackendError> {
        Self::start_with_change_listener(ledger, || {})
    }

    pub fn start_with_change_listener(
        ledger: Arc<UsageLedger>,
        on_change: impl Fn() + Send + Sync + 'static,
    ) -> Result<Self, BackendError> {
        let (sender, receiver) = mpsc::sync_channel(256);
        let worker_ledger = Arc::clone(&ledger);
        let dropped_or_failed = Arc::new(AtomicU64::new(0));
        let failures = Arc::clone(&dropped_or_failed);
        let on_change: Arc<dyn Fn() + Send + Sync> = Arc::new(on_change);
        let worker_on_change = Arc::clone(&on_change);
        std::thread::Builder::new()
            .name("openless-usage-ledger".into())
            .spawn(move || {
                while let Ok(command) = receiver.recv() {
                    match command {
                        WriterCommand::Append(generation, record) => {
                            match worker_ledger.append(generation, *record) {
                                Ok(true) => worker_on_change(),
                                Ok(false) => {}
                                Err(_) => {
                                    failures.fetch_add(1, Ordering::Relaxed);
                                    worker_on_change();
                                }
                            }
                        }
                        WriterCommand::Flush(reply) => {
                            let _ = reply.send(());
                        }
                        WriterCommand::Clear(reply) => {
                            let result = worker_ledger.clear();
                            if result.is_ok() {
                                worker_on_change();
                            }
                            let _ = reply.send(result);
                        }
                    }
                }
            })
            .map_err(|_| persistence_error("start service usage worker"))?;
        Ok(Self {
            ledger,
            sender,
            dropped_or_failed,
            on_change,
        })
    }

    pub fn generation(&self) -> u64 {
        self.ledger.generation()
    }

    pub fn submit(&self, generation: u64, record: UsageRecord) -> bool {
        if self
            .sender
            .try_send(WriterCommand::Append(generation, Box::new(record)))
            .is_ok()
        {
            true
        } else {
            self.dropped_or_failed.fetch_add(1, Ordering::Relaxed);
            (self.on_change)();
            false
        }
    }

    pub fn snapshot(&self) -> Result<(Vec<UsageRecord>, u64), BackendError> {
        let (send, receive) = mpsc::channel();
        self.sender
            .try_send(WriterCommand::Flush(send))
            .map_err(|_| persistence_error("flush service usage"))?;
        receive
            .recv_timeout(std::time::Duration::from_secs(5))
            .map_err(|_| persistence_error("flush service usage"))?;
        Ok((
            self.ledger.list()?,
            self.dropped_or_failed.load(Ordering::Relaxed),
        ))
    }

    pub fn clear(&self) -> Result<(), BackendError> {
        let (send, receive) = mpsc::channel();
        self.sender
            .try_send(WriterCommand::Clear(send))
            .map_err(|_| persistence_error("clear service usage"))?;
        receive
            .recv_timeout(std::time::Duration::from_secs(5))
            .map_err(|_| {
                BackendError::new(
                    crate::errors::BackendErrorCode::OutcomeUnknown,
                    "service usage clear outcome is unknown",
                )
            })?
    }
}

impl UsageLedger {
    /// Forces the ledger back to an empty document, which is the only way to
    /// discard a payload written by a newer schema.
    pub fn reset(path: PathBuf) -> Result<Self, BackendError> {
        let scope = Scope::file(path);
        let doc = DocHandle::open(&scope, "service-usage.json");
        if doc.is_readonly_json() {
            return Err(persistence_error("JSON escape backend is read-only"));
        }
        if doc.is_legacy_fallback() {
            crate::fs_ops::write(doc.path(), EMPTY_DOCUMENT)
                .map_err(|_| persistence_error("reset service usage"))?;
        } else {
            doc.store(|tx| crate::store::usage_rows::clear(tx))?;
        }
        Self::at_scope(scope)
    }

    /// Ledger owned by a data directory (production entry point).
    pub fn at_data_dir(data_dir: impl AsRef<std::path::Path>) -> Result<Self, BackendError> {
        Self::at_scope(Scope::data_dir(data_dir.as_ref().to_path_buf()))
    }

    pub fn open(path: PathBuf) -> Result<Self, BackendError> {
        Self::at_scope(Scope::file(path))
    }

    fn at_scope(scope: Scope) -> Result<Self, BackendError> {
        let doc = DocHandle::open(&scope, "service-usage.json");
        let records = doc.load_usage_records()?;
        if records.len() > MAX_RECORDS {
            return Err(persistence_error("invalid service usage"));
        }
        if records.iter().any(|record| !record.valid()) {
            return Err(persistence_error("invalid service usage record"));
        }
        Ok(Self {
            doc,
            access: Mutex::new(()),
            generation: AtomicU64::new(0),
        })
    }

    pub fn generation(&self) -> u64 {
        self.generation.load(Ordering::Acquire)
    }

    pub fn append(
        &self,
        expected_generation: u64,
        record: UsageRecord,
    ) -> Result<bool, BackendError> {
        self.merge_records(expected_generation, [record])
    }

    fn merge_records(
        &self,
        expected_generation: u64,
        records: impl IntoIterator<Item = UsageRecord>,
    ) -> Result<bool, BackendError> {
        let _guard = self.lock_access()?;
        if self.generation() != expected_generation {
            return Ok(false);
        }
        let records: Vec<_> = records.into_iter().collect();
        self.doc
            .store(|tx| crate::store::usage_rows::merge_retained(tx, &records))
    }

    fn lock_access(&self) -> Result<std::sync::MutexGuard<'_, ()>, BackendError> {
        self.access
            .lock()
            .map_err(|_| persistence_error("lock service usage"))
    }

    pub fn list(&self) -> Result<Vec<UsageRecord>, BackendError> {
        let _guard = self.lock_access()?;
        let mut records = self.doc.load_usage_records()?;
        records.sort_unstable_by_key(retention_key);
        Ok(records)
    }

    pub fn clear(&self) -> Result<(), BackendError> {
        let _guard = self.lock_access()?;
        let result = self.doc.store(|tx| crate::store::usage_rows::clear(tx));
        // Only a definite refusal leaves pre-clear writers valid. A later
        // read or merge always observes SQLite's actual committed state.
        if result.is_ok()
            || result
                .as_ref()
                .is_err_and(|e| e.code == crate::BackendErrorCode::OutcomeUnknown)
        {
            self.generation.fetch_add(1, Ordering::AcqRel);
        }
        result
    }
}

#[cfg(test)]
mod tests {
    use super::retention::MAX_BYTES;
    use super::*;

    fn record() -> UsageRecord {
        UsageRecord {
            id: Uuid::new_v4(),
            occurred_at_ms: 1_800_000_000_000,
            kind: ServiceKind::Llm,
            purpose: ServicePurpose::DictationPostprocess,
            outcome: ServiceOutcome::Succeeded,
            provider: Some("provider".into()),
            service: Some("custom".into()),
            protocol: Some("chat_completions".into()),
            input_accounting: Some(CacheInputAccounting::Inclusive),
            channel: Some("channel-1".into()),
            model: Some("model-v1".into()),
            audio_ms: None,
            input_tokens: Some(80),
            output_tokens: Some(20),
            cached_input_tokens: None,
            cache_write_input_tokens: None,
            reasoning_tokens: None,
            synthesized_characters: None,
        }
    }

    #[test]
    fn subprocess_readonly_usage_object() {
        let Some(directory) = std::env::var_os("OPENLESS_TEST_USAGE_READONLY_DIR") else {
            return;
        };
        let directory = PathBuf::from(directory);
        let file_scoped = std::env::var_os("OPENLESS_TEST_USAGE_FILE_SCOPED").is_some();
        let name = if file_scoped {
            "usage-alias.json"
        } else {
            "service-usage.json"
        };
        let path = directory.join(name);
        let source = if path.exists() {
            path.clone()
        } else {
            directory.join(format!("{name}.migrated.bak"))
        };
        let bytes = crate::fs_ops::read(&source).unwrap();
        let expected: serde_json::Value = serde_json::from_slice(&bytes).unwrap();
        let expected: Vec<UsageRecord> =
            serde_json::from_value(expected["records"].clone()).unwrap();
        let open = || {
            if file_scoped {
                UsageLedger::open(path.clone())
            } else {
                UsageLedger::at_data_dir(&directory)
            }
        };
        let ledger = open().expect("versioned usage object must open in JSON escape mode");
        assert_eq!(ledger.list().unwrap(), expected);
        assert!(ledger.append(ledger.generation(), record()).is_err());
        assert_eq!(ledger.list().unwrap(), expected);
        assert!(UsageLedger::reset(path.clone()).is_err());
        assert!(ledger.clear().is_err());
        assert_eq!(open().unwrap().list().unwrap(), expected);
        assert_eq!(crate::fs_ops::read(&source).unwrap(), bytes);
    }

    #[test]
    fn readonly_usage_objects_support_live_and_backup_in_both_scopes() {
        for file_scoped in [false, true] {
            for backup in [false, true] {
                for empty in [false, true] {
                    let directory = std::env::temp_dir()
                        .join(format!("usage-readonly-object-{}", Uuid::new_v4()));
                    crate::fs_ops::create_dir_all(&directory).unwrap();
                    let name = if file_scoped {
                        "usage-alias.json"
                    } else {
                        "service-usage.json"
                    };
                    let source = directory.join(if backup {
                        format!("{name}.migrated.bak")
                    } else {
                        name.to_string()
                    });
                    let records = if empty { Vec::new() } else { vec![record()] };
                    let bytes =
                        serde_json::to_vec(&serde_json::json!({"version":1,"records":records}))
                            .unwrap();
                    crate::fs_ops::write(&source, &bytes).unwrap();
                    let mut child = std::process::Command::new(std::env::current_exe().unwrap());
                    child
                        .args([
                            "--exact",
                            "usage_ledger::tests::subprocess_readonly_usage_object",
                            "--nocapture",
                        ])
                        .env("OPENLESS_STORE_BACKEND", "json")
                        .env("OPENLESS_TEST_USAGE_READONLY_DIR", &directory);
                    if file_scoped {
                        child.env("OPENLESS_TEST_USAGE_FILE_SCOPED", "1");
                    }
                    assert!(
                        child.status().unwrap().success(),
                        "file_scoped={file_scoped} backup={backup} empty={empty}"
                    );
                    assert_eq!(crate::fs_ops::read(&source).unwrap(), bytes);
                    let files: Vec<_> = crate::fs_ops::read_dir(&directory)
                        .unwrap()
                        .map(|entry| entry.unwrap().path())
                        .collect();
                    assert_eq!(
                        files,
                        vec![source],
                        "read-only usage must not create SQLite, live JSON, or lock files"
                    );
                    crate::fs_ops::remove_dir_all(directory).unwrap();
                }
            }
        }
    }

    /// Canonical payload snapshot, used instead of the former JSON file bytes.
    fn snapshot(ledger: &UsageLedger) -> Vec<u8> {
        serde_json::to_vec(&ledger.list().unwrap()).unwrap()
    }

    #[test]
    fn persists_reported_quantities_and_deduplicates_without_text() {
        let dir = std::env::temp_dir().join(format!("openless-usage-{}", Uuid::new_v4()));
        let path = dir.join("usage.json");
        let ledger = UsageLedger::open(path.clone()).unwrap();
        let event = record();
        assert!(ledger.append(ledger.generation(), event.clone()).unwrap());
        assert!(!ledger.append(ledger.generation(), event.clone()).unwrap());
        let content = String::from_utf8(snapshot(&ledger)).unwrap();
        assert!(!content.contains("transcript"));
        assert!(!content.contains("apiKey"));
        drop(ledger);
        assert_eq!(
            UsageLedger::open(path).unwrap().list().unwrap(),
            vec![event]
        );
        crate::fs_ops::remove_dir_all(dir).unwrap();
    }

    #[test]
    fn usage_record_union_is_idempotent_across_reopen_and_reversed_merges() {
        let dir = std::env::temp_dir().join(format!("openless-usage-{}", Uuid::new_v4()));
        let a_path = dir.join("a.json");
        let b_path = dir.join("b.json");
        let a = UsageLedger::open(a_path.clone()).unwrap();
        let b = UsageLedger::open(b_path.clone()).unwrap();
        let usage = |input_tokens| UsageRecord {
            input_tokens: Some(input_tokens),
            ..record()
        };
        let merge = |target: &UsageLedger, source: &UsageLedger| {
            target
                .merge_records(target.generation(), source.list().unwrap())
                .unwrap()
        };
        let total = |ledger: &UsageLedger| {
            ledger
                .list()
                .unwrap()
                .into_iter()
                .map(|event| event.input_tokens.unwrap())
                .sum::<u64>()
        };
        assert!(a.append(a.generation(), usage(10)).unwrap());
        assert!(b.append(b.generation(), usage(7)).unwrap());
        assert!(merge(&a, &b));
        assert!(merge(&b, &a));
        assert_eq!((total(&a), total(&b)), (17, 17));
        let persisted = snapshot(&a);
        drop(a);
        let a = UsageLedger::open(a_path.clone()).unwrap();
        assert!(!merge(&a, &b));
        assert!(!merge(&b, &a));
        assert_eq!(snapshot(&a), persisted);
        assert_eq!((total(&a), total(&b)), (17, 17));

        assert!(a.append(a.generation(), usage(4)).unwrap());
        assert!(b.append(b.generation(), usage(2)).unwrap());
        assert!(merge(&b, &a));
        assert!(!merge(&b, &a));
        assert!(merge(&a, &b));
        assert!(!merge(&a, &b));
        assert_eq!((total(&a), total(&b)), (23, 23));
        assert_eq!(snapshot(&a), snapshot(&b));
        crate::fs_ops::remove_dir_all(dir).unwrap();
    }

    #[test]
    fn conflicting_usage_record_rejects_the_whole_batch() {
        let dir = std::env::temp_dir().join(format!("openless-usage-{}", Uuid::new_v4()));
        let path = dir.join("usage.json");
        let ledger = UsageLedger::open(path.clone()).unwrap();
        let original = record();
        assert!(ledger
            .append(ledger.generation(), original.clone())
            .unwrap());
        let before = snapshot(&ledger);
        let conflict = UsageRecord {
            input_tokens: Some(1),
            ..original.clone()
        };
        assert!(ledger
            .merge_records(ledger.generation(), [record(), conflict])
            .is_err());
        assert_eq!(ledger.list().unwrap(), vec![original]);
        assert_eq!(snapshot(&ledger), before);
        crate::fs_ops::remove_dir_all(dir).unwrap();
    }

    #[test]
    fn byte_retention_is_reopenable_deterministic_and_ignores_evicted_replays() {
        let dir = std::env::temp_dir().join(format!("openless-usage-{}", Uuid::new_v4()));
        let a_path = dir.join("a.json");
        let b_path = dir.join("b.json");
        let a = UsageLedger::open(a_path.clone()).unwrap();
        let b = UsageLedger::open(b_path.clone()).unwrap();
        let label = Some("x".repeat(160));
        let template = UsageRecord {
            provider: label.clone(),
            service: label.clone(),
            protocol: label.clone(),
            channel: label.clone(),
            model: label,
            ..record()
        };
        let records: Vec<_> = (1..=MAX_RECORDS)
            .map(|i| UsageRecord {
                id: Uuid::from_u128(i as u128),
                ..template.clone()
            })
            .collect();
        assert!(a.merge_records(a.generation(), records.clone()).unwrap());
        assert!(b
            .merge_records(b.generation(), records.into_iter().rev())
            .unwrap());
        let bytes = snapshot(&a);
        assert!(bytes.len() <= MAX_BYTES);
        assert_eq!(snapshot(&b), bytes);
        drop(a);
        let a = UsageLedger::open(a_path).unwrap();
        let saved = a.list().unwrap();
        assert!(saved.len() < MAX_RECORDS);
        assert_eq!(
            saved.last().unwrap().id,
            Uuid::from_u128(MAX_RECORDS as u128)
        );
        let evicted = UsageRecord {
            id: Uuid::from_u128(1),
            ..template
        };
        assert!(!a.append(a.generation(), evicted).unwrap());
        assert_eq!(a.list().unwrap(), saved);
        crate::fs_ops::remove_dir_all(dir).unwrap();
    }

    #[test]
    fn failed_clear_and_uncertain_appends_recover_without_reopening() {
        let dir = std::env::temp_dir().join(format!("openless-usage-{}", Uuid::new_v4()));
        let path = dir.join("usage.json");
        let ledger = UsageLedger::open(path.clone()).unwrap();
        let generation = ledger.generation();
        let first = record();
        ledger.append(generation, first.clone()).unwrap();
        crate::store::fail_next_store_write(&path, false);
        assert_eq!(
            ledger.clear().unwrap_err().code,
            crate::BackendErrorCode::Persistence
        );
        assert_eq!(ledger.list().unwrap(), [first]);
        assert!(ledger.append(generation, record()).unwrap());
        crate::store::fail_next_store_write(&path, true);
        assert_eq!(
            ledger.clear().unwrap_err().code,
            crate::BackendErrorCode::OutcomeUnknown
        );
        assert!(!ledger.append(generation, record()).unwrap());
        assert!(ledger.list().unwrap().is_empty());
        let last = record();
        crate::store::fail_next_store_write(&path, true);
        assert!(ledger.append(ledger.generation(), last.clone()).is_err());
        assert_eq!(ledger.list().unwrap(), [last]);
        ledger.clear().unwrap();
        drop(ledger);
        crate::fs_ops::remove_dir_all(dir).unwrap();
    }

    #[test]
    fn clear_invalidates_old_writers_and_unknown_files_are_preserved() {
        let dir = std::env::temp_dir().join(format!("openless-usage-{}", Uuid::new_v4()));
        crate::fs_ops::create_dir_all(&dir).unwrap();
        let path = dir.join("usage.json");
        let ledger = UsageLedger::open(path.clone()).unwrap();
        let generation = ledger.generation();
        assert!(ledger.append(generation, record()).unwrap());
        ledger.clear().unwrap();
        assert!(!ledger.append(generation, record()).unwrap());
        assert!(ledger.list().unwrap().is_empty());
        drop(ledger);
        crate::fs_ops::remove_dir_all(&dir).unwrap();

        // A document written by a newer schema is never migrated silently.
        let dir = std::env::temp_dir().join(format!("openless-usage-{}", Uuid::new_v4()));
        crate::fs_ops::create_dir_all(&dir).unwrap();
        let path = dir.join("usage.json");
        let unknown = br#"{"version":2,"records":[],"newField":true}"#;
        crate::fs_ops::write(&path, unknown).unwrap();
        assert!(UsageLedger::open(path.clone()).is_err());
        assert_eq!(crate::fs_ops::read(&path).unwrap(), unknown);
        assert!(UsageLedger::reset(path).unwrap().list().unwrap().is_empty());
        crate::fs_ops::remove_dir_all(dir).unwrap();
    }

    #[test]
    fn older_records_without_optional_fields_remain_readable() {
        let dir = std::env::temp_dir().join(format!("openless-usage-{}", Uuid::new_v4()));
        crate::fs_ops::create_dir_all(&dir).unwrap();
        let path = dir.join("usage.json");
        let mut value = serde_json::to_value(record()).unwrap();
        value.as_object_mut().unwrap().remove("channel");
        for field in ["service", "protocol", "inputAccounting"] {
            value.as_object_mut().unwrap().remove(field);
        }
        value
            .as_object_mut()
            .unwrap()
            .remove("cacheWriteInputTokens");
        value.as_object_mut().unwrap().remove("reasoningTokens");
        crate::fs_ops::write(
            &path,
            serde_json::to_vec(&serde_json::json!({"version":1,"records":[value]})).unwrap(),
        )
        .unwrap();
        let saved = UsageLedger::open(path).unwrap().list().unwrap();
        assert_eq!(saved[0].channel, None);
        assert_eq!(saved[0].service, None);
        assert_eq!(saved[0].protocol, None);
        assert_eq!(saved[0].input_accounting, None);
        assert_eq!(saved[0].cache_write_input_tokens, None);
        assert_eq!(saved[0].reasoning_tokens, None);
        crate::fs_ops::remove_dir_all(dir).unwrap();
    }

    #[test]
    fn recorder_flushes_and_rejects_inflight_records_after_clear() {
        let dir = std::env::temp_dir().join(format!("openless-usage-{}", Uuid::new_v4()));
        let ledger = Arc::new(UsageLedger::open(dir.join("usage.json")).unwrap());
        let observed_ledger = Arc::clone(&ledger);
        let (changed, changes) = mpsc::channel();
        let recorder = UsageRecorder::start_with_change_listener(ledger, move || {
            changed.send(observed_ledger.list().unwrap().len()).unwrap();
        })
        .unwrap();
        let generation = recorder.generation();
        let original = record();
        assert!(recorder.submit(generation, original.clone()));
        assert_eq!(recorder.snapshot().unwrap().0.len(), 1);
        assert_eq!(changes.try_recv().unwrap(), 1);
        assert!(recorder.submit(generation, original));
        assert_eq!(recorder.snapshot().unwrap().0.len(), 1);
        assert!(changes.try_recv().is_err());
        recorder.clear().unwrap();
        assert_eq!(changes.try_recv().unwrap(), 0);
        assert!(recorder.submit(generation, record()));
        assert!(recorder.snapshot().unwrap().0.is_empty());
        assert!(changes.try_recv().is_err());
        let mut invalid = record();
        invalid.model = Some("sk-secret".into());
        assert!(recorder.submit(recorder.generation(), invalid));
        assert_eq!(recorder.snapshot().unwrap().1, 1);
        assert_eq!(changes.try_recv().unwrap(), 0);
        drop(recorder);
        crate::fs_ops::remove_dir_all(dir).unwrap();
    }

    #[test]
    fn rejects_invalid_identifiers_without_inventing_token_semantics() {
        let dir = crate::testing::TestDataDir::new("usage");
        let ledger = UsageLedger::open(dir.path().join("usage.json")).unwrap();
        let mut event = record();
        event.model = Some("https://example.invalid/?key=secret".into());
        assert!(ledger.append(ledger.generation(), event).is_err());
        let mut event = record();
        event.model = Some("sk-example-secret".into());
        assert!(ledger.append(ledger.generation(), event).is_err());
        assert_eq!(sanitized_identifier("sk-example-secret"), None);
        assert_eq!(sanitized_identifier(" model-v1 "), Some("model-v1".into()));
        let mut event = record();
        event.cached_input_tokens = Some(81);
        assert!(ledger.append(ledger.generation(), event).unwrap());
    }

    #[test]
    fn reads_only_provider_reported_token_fields() {
        use serde_json::json;
        let chat = ReportedTokens::from_response(&json!({"usage":{"prompt_tokens":100,"completion_tokens":8,"prompt_tokens_details":{"cached_tokens":30}}})).unwrap();
        assert_eq!(
            chat,
            ReportedTokens {
                input_accounting: Some(CacheInputAccounting::Inclusive),
                input: Some(100),
                output: Some(8),
                cached_input: Some(30),
                cache_write_input: None,
                reasoning: None,
            }
        );
        let response = ReportedTokens::from_response(
            &json!({"response":{"usage":{"input_tokens":40,"output_tokens":5}}}),
        )
        .unwrap();
        assert_eq!(response.input, Some(40));
        assert_eq!(response.output, Some(5));
        let reasoning = ReportedTokens::from_response(
            &json!({"usage":{"output_tokens":10,"output_tokens_details":{"reasoning_tokens":7}}}),
        )
        .unwrap();
        assert_eq!(reasoning.reasoning, Some(7));
        let nested = ReportedTokens::from_response(
            &json!({"usage":null,"response":{"usage":{"input_tokens":40}}}),
        )
        .unwrap();
        assert_eq!(nested.input, Some(40));
        let mut messages = ReportedTokens::from_response(
            &json!({"message":{"usage":{"input_tokens":10,"cache_read_input_tokens":90,"cache_creation_input_tokens":12}}}),
        )
        .unwrap();
        messages.merge_report(
            ReportedTokens::from_response(&json!({"usage":{"output_tokens":7}})).unwrap(),
        );
        assert_eq!(
            messages,
            ReportedTokens {
                input_accounting: Some(CacheInputAccounting::ExcludesCache),
                input: Some(10),
                output: Some(7),
                cached_input: Some(90),
                cache_write_input: Some(12),
                reasoning: None,
            }
        );
        let gemini = ReportedTokens::from_response(&json!({"usageMetadata":{"promptTokenCount":12,"candidatesTokenCount":3,"cachedContentTokenCount":4}})).unwrap();
        assert_eq!(gemini.cached_input, Some(4));
        assert!(ReportedTokens::from_response(&json!({"usage":{"total_tokens":999}})).is_none());
        assert!(ReportedTokens::from_response(&json!({"text":"never stored"})).is_none());
    }

    #[test]
    fn cache_accounting_follows_report_fields_and_preserves_unknowns() {
        use serde_json::json;
        for value in [
            json!({"usage":{"prompt_tokens":100,"prompt_cache_hit_tokens":80,"prompt_cache_miss_tokens":20}}),
            json!({"usage":{"prompt_tokens":0,"prompt_tokens_details":{"cached_tokens":0}}}),
            json!({"response":{"usage":{"input_tokens":100,"input_tokens_details":{"cached_tokens":80}}}}),
            json!({"usageMetadata":{"promptTokenCount":100,"cachedContentTokenCount":80}}),
        ] {
            let report = ReportedTokens::from_response(&value).unwrap();
            assert_eq!(
                report.input_accounting,
                Some(CacheInputAccounting::Inclusive)
            );
        }
        let zero = ReportedTokens::from_response(&json!({"usage":{"input_tokens":0,"cache_read_input_tokens":0,"cache_creation_input_tokens":0}})).unwrap();
        assert_eq!(zero.input, Some(0));
        assert_eq!(zero.cached_input, Some(0));
        assert_eq!(
            zero.input_accounting,
            Some(CacheInputAccounting::ExcludesCache)
        );
        for value in [
            json!({"usage":{"input_tokens":100}}),
            json!({"usage":{"input_tokens":10,"prompt_tokens":100,"prompt_cache_hit_tokens":80}}),
            json!({"usage":{"prompt_tokens":100,"cache_read_input_tokens":80}}),
        ] {
            assert_eq!(
                ReportedTokens::from_response(&value)
                    .unwrap()
                    .input_accounting,
                None
            );
        }
        let missing = ReportedTokens::from_response(
            &json!({"usage":{"input_tokens":10,"cache_read_input_tokens":80}}),
        )
        .unwrap();
        assert_eq!(missing.cache_write_input, None);
        assert!(
            ReportedTokens::from_response(&json!({"usage":{"prompt_tokens":"invalid"}})).is_none()
        );
        let mut report = ReportedTokens::from_response(
            &json!({"usage":{"prompt_tokens":100,"prompt_tokens_details":{"cached_tokens":30}}}),
        )
        .unwrap();
        report.merge_report(ReportedTokens::from_response(&json!({"usage":{"prompt_tokens_details":{"cached_tokens":40},"cache_read_input_tokens":40}})).unwrap());
        assert_eq!(report.input_accounting, None);
    }

    #[test]
    fn partial_usage_preserves_conventions_and_conflicts_without_adding_snapshots() {
        use serde_json::json;
        let parse = |usage| ReportedTokens::from_response(&json!({"usage": usage})).unwrap();
        let inclusive = parse(json!({"input_tokens_details":{"cached_tokens":12}}));
        let additive = parse(json!({"cache_read_input_tokens":12}));
        for (first, other) in [(inclusive, additive), (additive, inclusive)] {
            let mut report = first;
            report.merge_report(parse(json!({"input_tokens":30})));
            report.merge_report(parse(json!({"output_tokens":5})));
            assert_eq!(report.input_accounting, first.input_accounting);
            report.merge_report(first);
            assert_eq!(report.input_accounting, first.input_accounting);
            assert_eq!(
                (report.input, report.output, report.cached_input),
                (Some(30), Some(5), Some(12))
            );
            report.merge_report(other);
            assert_eq!(report.input_accounting, None);
            report.merge_report(first);
            assert_eq!(report.input_accounting, None);
        }
    }

    #[test]
    fn streaming_messages_preserve_input_accounting_across_output_reports() {
        use crate::llm_protocol::{LlmRequestFormat, TextEventStream};
        let mut events = TextEventStream::new(LlmRequestFormat::Messages);
        events.push(b"data: {\"type\":\"message_start\",\"message\":{\"usage\":{\"input_tokens\":10,\"cache_read_input_tokens\":80,\"cache_creation_input_tokens\":10,\"output_tokens\":0}}}\n\ndata: {\"type\":\"message_delta\",\"delta\":{\"stop_reason\":\"end_turn\"},\"usage\":{\"output_tokens\":7}}\n\ndata: {\"type\":\"message_stop\"}\n\n").unwrap();
        while events.next().unwrap().is_some() {}
        let report = events.reported_tokens();
        assert_eq!(
            report.input_accounting,
            Some(CacheInputAccounting::ExcludesCache)
        );
        assert_eq!(report.input, Some(10));
        assert_eq!(report.cached_input, Some(80));
        assert_eq!(report.cache_write_input, Some(10));
        assert_eq!(report.output, Some(7));
    }

    #[test]
    fn nested_cache_write_fields_do_not_change_inclusive_denominators() {
        use serde_json::json;
        for value in [
            json!({"usage":{"prompt_tokens":100,"prompt_tokens_details":{"cached_tokens":30,"cache_creation_input_tokens":20}}}),
            json!({"usage":{"prompt_tokens":100,"prompt_tokens_details":{"cached_tokens":30,"cache_write_tokens":20}}}),
            json!({"usage":{"input_tokens":100,"input_tokens_details":{"cached_tokens":30,"cache_creation_input_tokens":20}}}),
            json!({"usage":{"prompt_tokens":100,"prompt_tokens_details":{"cached_tokens":30,"cache_creation":{"ephemeral_5m_input_tokens":20}}}}),
            json!({"usage":{"input_tokens":100,"input_tokens_details":{"cached_tokens":30,"cache_creation":{"ephemeral_5m_input_tokens":12,"ephemeral_1h_input_tokens":8}}}}),
        ] {
            let tokens = ReportedTokens::from_response(&value).unwrap();
            assert_eq!(tokens.input, Some(100));
            assert_eq!(tokens.cached_input, Some(30));
            assert_eq!(tokens.cache_write_input, Some(20));
            assert_eq!(
                tokens.input_accounting,
                Some(CacheInputAccounting::Inclusive)
            );
        }
    }

    #[test]
    fn parses_realtime_singular_token_details_and_gemini_thoughts() {
        use serde_json::json;
        let realtime = ReportedTokens::from_response(&json!({
            "type": "response.done",
            "response": {
                "usage": {
                    "total_tokens": 180,
                    "input_tokens": 150,
                    "output_tokens": 30,
                    "input_token_details": {
                        "cached_tokens": 90,
                        "text_tokens": 110,
                        "audio_tokens": 40
                    },
                    "output_token_details": {
                        "text_tokens": 25,
                        "reasoning_tokens": 5
                    }
                }
            }
        }))
        .unwrap();
        assert_eq!(
            realtime,
            ReportedTokens {
                input_accounting: Some(CacheInputAccounting::Inclusive),
                input: Some(150),
                output: Some(30),
                cached_input: Some(90),
                cache_write_input: None,
                reasoning: Some(5),
            }
        );

        let gemini = ReportedTokens::from_response(&json!({
            "usageMetadata": {
                "promptTokenCount": 240,
                "candidatesTokenCount": 42,
                "cachedContentTokenCount": 180,
                "thoughtsTokenCount": 19
            }
        }))
        .unwrap();
        assert_eq!(
            gemini,
            ReportedTokens {
                input_accounting: Some(CacheInputAccounting::Inclusive),
                input: Some(240),
                output: Some(42),
                cached_input: Some(180),
                cache_write_input: None,
                reasoning: Some(19),
            }
        );
    }

    #[test]
    fn aggregation_distinguishes_cache_states_denominators_and_filter_consistency() {
        let mut asr_only = record();
        asr_only.kind = ServiceKind::Asr;
        asr_only.purpose = ServicePurpose::Dictation;
        asr_only.input_tokens = None;
        asr_only.output_tokens = None;
        asr_only.input_accounting = None;

        let mut unreported = record();
        unreported.occurred_at_ms = 1_800_000_001_000;
        unreported.cached_input_tokens = None;
        unreported.cache_write_input_tokens = None;
        unreported.input_accounting = None;

        let mut write_only = record();
        write_only.occurred_at_ms = 1_800_000_002_000;
        write_only.purpose = ServicePurpose::Translation;
        write_only.cached_input_tokens = None;
        write_only.cache_write_input_tokens = Some(120);
        write_only.input_tokens = Some(120);
        write_only.input_accounting = Some(CacheInputAccounting::Inclusive);

        let mut legacy_uncomparable = record();
        legacy_uncomparable.occurred_at_ms = 1_800_000_003_000;
        legacy_uncomparable.purpose = ServicePurpose::Selection;
        legacy_uncomparable.input_accounting = None;
        legacy_uncomparable.input_tokens = Some(100);
        legacy_uncomparable.cached_input_tokens = Some(60);

        let mut corrupt_uncomparable = record();
        corrupt_uncomparable.occurred_at_ms = 1_800_000_003_500;
        corrupt_uncomparable.purpose = ServicePurpose::Selection;
        corrupt_uncomparable.input_accounting = Some(CacheInputAccounting::Inclusive);
        corrupt_uncomparable.input_tokens = Some(50);
        corrupt_uncomparable.cached_input_tokens = Some(60);

        let mut zero_hit_with_write = record();
        zero_hit_with_write.occurred_at_ms = 1_800_000_004_000;
        zero_hit_with_write.purpose = ServicePurpose::Question;
        zero_hit_with_write.input_accounting = Some(CacheInputAccounting::ExcludesCache);
        zero_hit_with_write.input_tokens = Some(20);
        zero_hit_with_write.cached_input_tokens = Some(0);
        zero_hit_with_write.cache_write_input_tokens = Some(180);

        let mut anthropic_hit = record();
        anthropic_hit.occurred_at_ms = 1_800_000_005_000;
        anthropic_hit.purpose = ServicePurpose::DictationPostprocess;
        anthropic_hit.service = Some("anthropic".into());
        anthropic_hit.model = Some("claude-sonnet-4-6".into());
        anthropic_hit.input_accounting = Some(CacheInputAccounting::ExcludesCache);
        anthropic_hit.input_tokens = Some(20);
        anthropic_hit.cached_input_tokens = Some(160);
        anthropic_hit.cache_write_input_tokens = Some(20);

        let mut openai_hit = record();
        openai_hit.occurred_at_ms = 1_800_000_006_000;
        openai_hit.purpose = ServicePurpose::DictationPostprocess;
        openai_hit.service = Some("openai".into());
        openai_hit.model = Some("gpt-5.4".into());
        openai_hit.input_accounting = Some(CacheInputAccounting::Inclusive);
        openai_hit.input_tokens = Some(300);
        openai_hit.cached_input_tokens = Some(240);

        // Single-state checks.
        assert_eq!(
            aggregate_usage(&[asr_only.clone()], &UsageFilter::default())
                .totals
                .cache_status(),
            CacheCoverageStatus::NoEligibleCalls
        );
        assert_eq!(
            aggregate_usage(&[unreported.clone()], &UsageFilter::default())
                .totals
                .cache_status(),
            CacheCoverageStatus::Unreported
        );
        assert_eq!(
            aggregate_usage(&[write_only.clone()], &UsageFilter::default())
                .totals
                .cache_status(),
            CacheCoverageStatus::WriteOnly
        );
        assert_eq!(
            aggregate_usage(
                &[legacy_uncomparable.clone(), corrupt_uncomparable.clone()],
                &UsageFilter::default()
            )
            .totals
            .cache_status(),
            CacheCoverageStatus::Uncomparable
        );
        let zero_summary = aggregate_usage(&[zero_hit_with_write.clone()], &UsageFilter::default());
        assert_eq!(
            zero_summary.totals.cache_status(),
            CacheCoverageStatus::ZeroHits {
                partial: false,
                has_writes: true
            }
        );
        assert_eq!(zero_summary.totals.hit_rate_percent(), Some(0.0));
        assert_eq!(zero_summary.totals.comparable_input_tokens, 200);

        // Combined denominator across Inclusive (300) + ExcludesCache (20+160+20 = 200) + zero_hit (200) = 700,
        // cached = 240 + 160 + 0 = 400. Partial coverage because unreported, write_only, legacy, and corrupt are ineligible for denominator.
        // ASR call is excluded from eligible_calls.
        let all = vec![
            asr_only,
            unreported,
            write_only,
            legacy_uncomparable,
            corrupt_uncomparable,
            zero_hit_with_write,
            anthropic_hit,
            openai_hit,
        ];
        let summary = aggregate_usage(&all, &UsageFilter::default());
        assert_eq!(summary.totals.calls, 8);
        assert_eq!(summary.totals.eligible_calls, 7);
        assert_eq!(summary.totals.comparable_calls, 3);
        assert_eq!(summary.totals.hit_calls, 2);
        assert_eq!(summary.totals.zero_hit_calls, 1);
        assert_eq!(summary.totals.write_only_calls, 1);
        assert_eq!(summary.totals.uncomparable_cache_calls, 2);
        assert_eq!(summary.totals.unreported_cache_calls, 1);
        assert_eq!(
            summary.totals.eligible_calls,
            summary.totals.comparable_calls
                + summary.totals.write_only_calls
                + summary.totals.uncomparable_cache_calls
                + summary.totals.unreported_cache_calls
        );
        assert_eq!(summary.totals.comparable_cached_tokens, 400);
        assert_eq!(summary.totals.comparable_input_tokens, 700);
        assert_eq!(
            summary.totals.cache_status(),
            CacheCoverageStatus::Hits {
                partial: true,
                has_writes: true
            }
        );

        // Consistency: totals == sum(by_model) == sum(by_purpose)
        assert_eq!(
            summary.by_model.values().map(|m| m.calls).sum::<usize>(),
            summary.totals.calls
        );
        assert_eq!(
            summary
                .by_model
                .values()
                .map(|m| m.comparable_cached_tokens)
                .sum::<u128>(),
            summary.totals.comparable_cached_tokens
        );
        assert_eq!(
            summary
                .by_purpose
                .values()
                .map(|m| m.comparable_input_tokens)
                .sum::<u128>(),
            summary.totals.comparable_input_tokens
        );

        // Purpose filter keeps available_purposes from the full window while filtering totals & breakdowns.
        let filtered = aggregate_usage(
            &all,
            &UsageFilter {
                purpose: Some(ServicePurpose::DictationPostprocess),
                ..UsageFilter::default()
            },
        );
        assert!(filtered.available_purposes.len() >= 5);
        assert_eq!(filtered.totals.calls, 3);
        assert_eq!(filtered.totals.eligible_calls, 3);
        assert_eq!(filtered.totals.comparable_calls, 2);
        assert_eq!(filtered.totals.comparable_cached_tokens, 400);
        assert_eq!(filtered.totals.comparable_input_tokens, 500);
        assert_eq!(
            filtered.totals.hit_rate_percent().map(|p| p.round() as u64),
            Some(80)
        );
        assert_eq!(
            filtered.by_model.values().map(|m| m.calls).sum::<usize>(),
            filtered.totals.calls
        );
        assert_eq!(
            filtered.by_purpose.values().map(|m| m.calls).sum::<usize>(),
            filtered.totals.calls
        );
    }
}
