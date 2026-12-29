//! Provider-reported input counts use two conventions. Infer the convention
//! from the wire format, never the configured model name or an estimated cost.
use serde_json::Value;

use super::{CacheInputAccounting, ReportedTokens};

fn number(value: &Value, paths: &[&str]) -> Option<u64> {
    paths.iter().find_map(|path| value.pointer(path)?.as_u64())
}

fn bucket_sum(object: &Value, fields: &[&str]) -> Option<u64> {
    let mut total = None;
    for key in fields {
        if let Some(value) = object.get(*key).filter(|value| !value.is_null()) {
            total = Some(total.unwrap_or(0u64).checked_add(value.as_u64()?)?);
        }
    }
    total
}

fn creation_tokens(details: &Value) -> Option<u64> {
    number(details, &["/cache_creation_input_tokens"]).or_else(|| {
        bucket_sum(
            details.get("cache_creation")?,
            &["ephemeral_5m_input_tokens", "ephemeral_1h_input_tokens"],
        )
    })
}

fn writes(details: &Value) -> Option<u64> {
    // A total and its breakdown describe the same writes. Prefer the total,
    // including zero, and never add it to the time-to-live buckets.
    number(details, &["/cache_write_tokens"])
        .or_else(|| creation_tokens(details))
        .or_else(|| {
            bucket_sum(
                details.get("cache_write_tokens_details")?,
                &[
                    "ttl_5m_tokens",
                    "ttl_30m_tokens",
                    "ttl_1h_tokens",
                    "ttl_12h_tokens",
                ],
            )
        })
}

impl ReportedTokens {
    pub fn from_response(value: &Value) -> Option<Self> {
        [
            "/usage",
            "/response/usage",
            "/message/usage",
            "/usageMetadata",
            "/usage_metadata",
            "/response/usageMetadata",
            "/x_groq/usage",
        ]
        .into_iter()
        .find_map(|path| Self::parse_usage(value.pointer(path)?))
    }

    fn parse_usage(usage: &Value) -> Option<Self> {
        let input = number(usage, &["/input_tokens"]);
        let prompt = number(usage, &["/prompt_tokens"]);
        let gemini = number(usage, &["/promptTokenCount", "/prompt_token_count"]);
        let detail_objects = [
            "input_tokens_details",
            "input_token_details",
            "prompt_tokens_details",
            "prompt_token_details",
        ];
        let details = || detail_objects.iter().filter_map(|name| usage.get(*name));
        let nested_read =
            details().find_map(|d| number(d, &["/cached_tokens", "/cache_read_tokens"]));
        let nested_write = details().find_map(writes);
        let messages_read = number(usage, &["/cache_read_input_tokens"]);
        let messages_write = creation_tokens(usage).is_some();
        let reported_writes = writes(usage);
        let deepseek_read = number(usage, &["/prompt_cache_hit_tokens"]);
        let deepseek_miss = number(usage, &["/prompt_cache_miss_tokens"]);
        let deepseek_total = deepseek_read.zip(deepseek_miss);
        let deepseek_input = deepseek_total.and_then(|(read, miss)| read.checked_add(miss));
        let compatible_read = number(
            usage,
            &[
                "/cached_tokens",
                "/cachedContentTokenCount",
                "/cached_content_token_count",
            ],
        );
        let input_fields = [input, prompt, gemini].into_iter().flatten().count();
        let total = input.or(prompt).or(gemini).or(deepseek_input);
        let reads = [nested_read, deepseek_read, messages_read, compatible_read];
        let cached_input = reads.into_iter().flatten().next();
        let conflicting = input_fields > 1
            || reads
                .into_iter()
                .flatten()
                .any(|read| Some(read) != cached_input)
            || (deepseek_total.is_some() && deepseek_input != total)
            || nested_write
                .zip(reported_writes)
                .is_some_and(|(a, b)| a != b);
        let additive = messages_read.is_some() || messages_write;
        let inclusive = prompt.is_some()
            || gemini.is_some()
            || nested_read.is_some()
            || nested_write.is_some()
            || deepseek_read.is_some()
            || compatible_read.is_some()
            || (!messages_write && reported_writes.is_some());
        let input_accounting = match (additive, inclusive, conflicting) {
            (true, false, false) => Some(CacheInputAccounting::ExcludesCache),
            (false, true, false) => Some(CacheInputAccounting::Inclusive),
            _ => None,
        };
        let tokens = Self {
            input_accounting,
            input: total,
            output: number(
                usage,
                &[
                    "/output_tokens",
                    "/completion_tokens",
                    "/candidatesTokenCount",
                    "/candidates_token_count",
                ],
            ),
            cached_input,
            cache_write_input: reported_writes.or(nested_write),
            reasoning: number(
                usage,
                &[
                    "/output_tokens_details/reasoning_tokens",
                    "/output_token_details/reasoning_tokens",
                    "/completion_tokens_details/reasoning_tokens",
                    "/thoughtsTokenCount",
                    "/thoughts_token_count",
                ],
            ),
        };
        (tokens != Self::default()).then_some(tokens)
    }
}

impl CacheInputAccounting {
    pub(crate) fn full_input(
        self,
        input: u64,
        read: Option<u64>,
        write: Option<u64>,
    ) -> Option<u128> {
        match self {
            Self::Inclusive => Some(u128::from(input)),
            Self::ExcludesCache => Some(u128::from(input) + u128::from(read?) + u128::from(write?)),
        }
    }

    /// One common denominator for per-turn Ask counters and the durable
    /// ledger. Missing fields and impossible partitions are not cache misses.
    pub(crate) fn comparable(
        self,
        input: u64,
        read: u64,
        write: Option<u64>,
    ) -> Option<(u128, u128)> {
        let total = self.full_input(input, Some(read), write)?;
        let read = u128::from(read);
        (total > 0 && read + u128::from(write.unwrap_or(0)) <= total).then_some((read, total))
    }
}
