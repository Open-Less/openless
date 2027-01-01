use super::*;
use serde_json::{json, Value};

fn sample(value: Value) -> UsageRecord {
    let tokens = ReportedTokens::from_response(&value).unwrap();
    UsageRecord {
        input_accounting: tokens.input_accounting,
        input_tokens: tokens.input,
        cached_input_tokens: tokens.cached_input,
        cache_write_input_tokens: tokens.cache_write_input,
        output_tokens: tokens.output,
        reasoning_tokens: tokens.reasoning,
        ..record()
    }
}

#[test]
fn every_wire_format_uses_the_same_full_input_denominator() {
    for (provider, data, writes) in [
        (
            "OpenAI Chat",
            json!({"usage":{"prompt_tokens":200,"prompt_tokens_details":{"cached_tokens":120}}}),
            None,
        ),
        (
            "OpenAI Responses",
            json!({"response":{"usage":{"input_tokens":200,"input_tokens_details":{
                "cached_tokens":120,"cache_write_tokens_details":{"ttl_30m_tokens":30,"ttl_12h_tokens":10}
            }}}}),
            Some(40),
        ),
        (
            "Realtime Omni",
            json!({"response":{"usage":{"input_tokens":200,"input_token_details":{
                "cached_tokens":120,"audio_tokens":30,"text_tokens":170,"cache_write_tokens":40
            }}}}),
            Some(40),
        ),
        (
            "Anthropic",
            json!({"message":{"usage":{"input_tokens":40,"cache_read_input_tokens":120,
                "cache_creation_input_tokens":40,"cache_creation":{"ephemeral_5m_input_tokens":30,"ephemeral_1h_input_tokens":10}
            }}}),
            Some(40),
        ),
        (
            "Anthropic TTL only",
            json!({"usage":{"input_tokens":40,"cache_read_input_tokens":120,
                "cache_creation":{"ephemeral_5m_input_tokens":30,"ephemeral_1h_input_tokens":10}
            }}),
            Some(40),
        ),
        (
            "DeepSeek",
            json!({"usage":{"prompt_tokens":200,"prompt_cache_hit_tokens":120,"prompt_cache_miss_tokens":80,
            "prompt_tokens_details":{"cached_tokens":120}}}),
            None,
        ),
        (
            "DeepSeek partition only",
            json!({"usage":{"prompt_cache_hit_tokens":120,"prompt_cache_miss_tokens":80}}),
            None,
        ),
        (
            "Gemini generateContent",
            json!({"usageMetadata":{"promptTokenCount":200,"cachedContentTokenCount":120,
            "thoughtsTokenCount":50,"totalTokenCount":330}}),
            None,
        ),
        (
            "Gemini gateway",
            json!({"usage_metadata":{"prompt_token_count":200,"cached_content_token_count":120}}),
            None,
        ),
        (
            "Ark Responses",
            json!({"usage":{},"response":{"usage":{"input_tokens":200,"input_tokens_details":{"cached_tokens":120}}}}),
            None,
        ),
        (
            "Ark Chat",
            json!({"usage":{"prompt_tokens":200,"prompt_tokens_details":{"cached_tokens":120}}}),
            None,
        ),
        (
            "DashScope native",
            json!({"usage":{"input_tokens":200,"prompt_tokens_details":{"cached_tokens":120,
            "cache_creation_input_tokens":40,"cache_creation":{"ephemeral_5m_input_tokens":40}}}}),
            Some(40),
        ),
        (
            "DashScope Qwen4",
            json!({"usage":{"input_tokens":200,"input_tokens_details":{"cached_tokens":120,
            "cache_write_tokens_details":{"ttl_5m_tokens":10,"ttl_1h_tokens":30}}}}),
            Some(40),
        ),
        (
            "OpenAI compatible",
            json!({"usage":{"input_tokens":null,"prompt_tokens":200,
            "prompt_tokens_details":{"cached_tokens":null},"cached_tokens":120,"cache_write_tokens":40}}),
            Some(40),
        ),
        (
            "Groq streaming",
            json!({"x_groq":{"usage":{"prompt_tokens":200,"prompt_tokens_details":{"cached_tokens":120}}}}),
            None,
        ),
    ] {
        let entry = sample(data);
        assert_eq!(entry.cached_input_tokens, Some(120), "{provider}");
        assert_eq!(entry.cache_write_input_tokens, writes, "{provider}");
        assert_eq!(entry.comparable_cache(), Some((120, 200)), "{provider}");
        let total = aggregate_usage(&[entry], &UsageFilter::default()).totals;
        assert_eq!(total.hit_rate_percent(), Some(60.0), "{provider}");
        assert_eq!(total.input_tokens, 200, "{provider}");
    }
}

#[test]
fn conflicting_or_missing_reports_never_turn_into_a_hit_or_zero_percent() {
    for data in [
        json!({"usage":{"input_tokens":70,"cache_read_input_tokens":30}}),
        json!({"usage":{"prompt_tokens":100,"prompt_tokens_details":{"cached_tokens":75,"cache_write_tokens":30}}}),
        json!({"usage":{"prompt_tokens":100,"prompt_cache_hit_tokens":90,"prompt_cache_miss_tokens":20}}),
        json!({"usage":{"prompt_tokens":100,"prompt_cache_hit_tokens":90,"prompt_tokens_details":{"cached_tokens":0}}}),
        json!({"usage":{"input_tokens":0,"cache_read_input_tokens":3,
            "cache_creation":{"ephemeral_5m_input_tokens":u64::MAX,"ephemeral_1h_input_tokens":1}}}),
        json!({"usage":{"prompt_tokens":0,"prompt_tokens_details":{"cached_tokens":0}}}),
        json!({"usage":{"prompt_tokens":100,"prompt_tokens_details":{"cached_tokens":-3}}}),
    ] {
        let entry = sample(data);
        let total = aggregate_usage(&[entry], &UsageFilter::default()).totals;
        assert_eq!(total.hit_rate_percent(), None);
        assert_eq!(total.comparable_calls, 0);
    }
}

#[test]
fn combined_rate_is_token_weighted_and_ignores_unrelated_services() {
    let mut other =
        sample(json!({"usage":{"prompt_tokens":100,"cached_tokens":90,"cache_write_tokens":10}}));
    other.kind = ServiceKind::Asr;
    let mut omni =
        sample(json!({"usage":{"input_tokens":10,"input_token_details":{"cached_tokens":10}}}));
    omni.kind = ServiceKind::Multimodal;
    let messages = sample(
        json!({"usage":{"input_tokens":50,"cache_read_input_tokens":20,"cache_creation_input_tokens":20}}),
    );
    let total = aggregate_usage(&[other, omni, messages], &UsageFilter::default()).totals;
    assert_eq!(total.eligible_calls, 2);
    assert_eq!(total.cache_read_reported_calls, 2);
    assert_eq!(total.cached_input_tokens, 30);
    assert_eq!(total.cache_write_input_tokens, 20);
    assert_eq!(total.hit_rate_percent(), Some(30.0));
    let full = sample(json!({"usage":{"prompt_tokens":u64::MAX,"cached_tokens":u64::MAX}}));
    assert_eq!(
        aggregate_usage(&[full], &UsageFilter::default())
            .totals
            .hit_rate_percent(),
        Some(100.0)
    );
    let large = sample(
        json!({"usage":{"input_tokens":u64::MAX,"cache_read_input_tokens":u64::MAX,"cache_creation_input_tokens":u64::MAX}}),
    );
    let n = u128::from(u64::MAX);
    assert_eq!(large.comparable_cache(), Some((n, n * 3)));
}

#[test]
fn streaming_chat_preserves_fragmented_usage_after_stop_without_double_counting() {
    use crate::llm_protocol::{LlmRequestFormat, TextEventStream};
    let mut stream = TextEventStream::new(LlmRequestFormat::ChatCompletions);
    let wire = concat!(
        "data: {\"choices\":[{\"delta\":{\"content\":\"你好\"},\"finish_reason\":\"stop\"}]}\r\n\r\n",
        "data: {\"choices\":[],\"usage\":{\"prompt_tokens\":200,\"prompt_cache_hit_tokens\":120}}\r\n\r\n",
        "data: {\"choices\":[],\"usage\":{\"prompt_tokens\":200,\"prompt_cache_hit_tokens\":120,\"completion_tokens\":10}}\r\n\r\n",
        "data: [DONE]\r\n\r\n"
    );
    for chunk in wire.as_bytes().chunks(3) {
        stream.push(chunk).unwrap();
        while stream.next().unwrap().is_some() {}
    }
    stream.finish().unwrap();
    let usage = stream.reported_tokens();
    assert_eq!(usage.cached_input, Some(120));
    assert_eq!(usage.input, Some(200));
    assert_eq!(usage.output, Some(10));
}
