//! Wave 1 systems-hardening verification & reproducible hot-path benchmarks.
//!
//! Covers:
//! 1. UTF-8 multi-byte boundary safety in `output_cleaning::clean_polish_output`.
//! 2. `EventBus` coalescing so 5,000+ audio level ticks never evict durable state events.
//! 3. `net::credential_http_with_timeout` no-redirect isolation vs custom timeout cache keys.
//! 4. Streaming cancellation never commits truncated `Ok(...)` output.
//! 5. Cached hot-path benchmarks (`OpenCC`, `strip_echoed_scaffolding`, Rhai AST cache,
//!    `builtin_style_packs`, `builtin_vocab_presets`) with printed timing telemetry.
//! 6. `model_store::extract_archive_safely` actual decompressed-byte ZIP-bomb protection.

use std::io::Write;
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::Arc;
use std::time::{Duration, Instant};

use openless_core::events::{BackendEventKind, EventBus};
use openless_core::net::{
    cached_client, credential_http_for_url, credential_http_with_timeout, jittered_backoff_ms,
};
use openless_core::output_cleaning::{clean_json_llm_output, clean_polish_output, clean_xml_llm_output};
use openless_core::polish::{OpenAICompatibleConfig, OpenAICompatibleLLMProvider};
use openless_core::polish_strategy::{
    evaluate, PolishStrategyConfig, PolishStrategyDecision, PolishStrategyInput,
};
use openless_core::shared_types::ChineseScriptPreference;
use openless_core::streaming_insert::{apply_chinese_script_preference, strip_echoed_scaffolding};
use openless_core::style_packs::builtin_style_packs;
use openless_core::types::{DictationStateSnapshot, HistoryChange, SessionId};
use openless_core::vocabulary::builtin_vocab_presets;
use tokio::io::{AsyncReadExt, AsyncWriteExt};
use tokio::net::TcpListener;

#[test]
fn clean_polish_output_never_panics_on_cjk_or_multibyte_after_angle_bracket() {
    let tricky_inputs = [
        "<你好>",
        "</待办>",
        "价格 < 10元，折扣 > 5折",
        "x < 中文测试内容",
        "<🚀✨🎉> 正常文本",
        "<th你好>abc</th世界>",
        "<think>内部思考</think>最终结论：<核心>",
        "a<中",
        "</中",
        "<",
        "</",
        "<t",
        "<thi中",
    ];
    for sample in tricky_inputs {
        let cleaned = clean_polish_output(sample);
        assert!(
            !cleaned.contains("<think>"),
            "clean_polish_output failed to strip think block on {sample:?}: {cleaned:?}"
        );
        let _ = clean_xml_llm_output(sample);
        let _ = clean_json_llm_output(sample);
    }
    assert_eq!(clean_polish_output("<你好>"), "<你好>");
    assert_eq!(clean_polish_output("价格 < 10元"), "价格 < 10元");
    assert_eq!(
        clean_polish_output("<think>思考过程</think>最终结论：<核心>"),
        "最终结论：<核心>"
    );
}

#[test]
fn event_bus_coalesces_level_flood_without_evicting_durable_events() {
    let bus = EventBus::new(1024);
    let session = SessionId::new();

    bus.publish(None, BackendEventKind::BackendStarted);
    bus.publish(
        None,
        BackendEventKind::HistoryChanged(HistoryChange { revision: 1 }),
    );

    // Simulate >2x replay backlog capacity of high-frequency audio level ticks.
    for tick in 0..5_000u64 {
        let snapshot = DictationStateSnapshot {
            session_id: Some(session),
            recording_ready: true,
            elapsed_ms: tick * 20,
            level: ((tick % 100) as f32) / 100.0,
            ..Default::default()
        };
        bus.publish_coalesced_dictation_level(
            Some(session),
            BackendEventKind::DictationStateChanged(snapshot),
        );
    }

    bus.publish(
        None,
        BackendEventKind::HistoryChanged(HistoryChange { revision: 2 }),
    );

    let replay = bus.replay_after(0);
    assert!(
        !replay.truncated,
        "durable events must not be marked truncated after coalesced level flood"
    );
    assert!(
        replay
            .events
            .iter()
            .any(|event| matches!(event.kind, BackendEventKind::BackendStarted)),
        "BackendStarted was evicted by audio level ticks"
    );
    assert!(
        replay.events.iter().any(|event| matches!(
            event.kind,
            BackendEventKind::HistoryChanged(HistoryChange { revision: 1 })
        )),
        "HistoryChanged(1) was evicted by audio level ticks"
    );
    assert!(
        replay.events.iter().any(|event| matches!(
            event.kind,
            BackendEventKind::HistoryChanged(HistoryChange { revision: 2 })
        )),
        "HistoryChanged(2) missing from replay"
    );
    let level_entries = replay
        .events
        .iter()
        .filter(|event| matches!(event.kind, BackendEventKind::DictationStateChanged(_)))
        .count();
    assert_eq!(
        level_entries, 1,
        "5,000 audio level ticks should coalesce to a single backlog slot"
    );
    // Strict sequence monotonicity preserved across all replayed events.
    assert!(replay
        .events
        .windows(2)
        .all(|pair| pair[0].sequence < pair[1].sequence));
}

#[tokio::test]
async fn net_cache_profiles_never_collide_with_timeout_keys_and_refuse_redirects() {
    // Populate legacy custom cached_client with key 1 (previously collided with credential_http_for_url).
    let _custom = cached_client((1, true), || {
        reqwest::Client::builder()
            .redirect(reqwest::redirect::Policy::limited(5))
            .timeout(Duration::from_secs(1))
            .no_proxy()
            .build()
            .unwrap()
    });

    let redirect_target = TcpListener::bind("127.0.0.1:0").await.unwrap();
    let target_url = format!("http://{}", redirect_target.local_addr().unwrap());
    let source = TcpListener::bind("127.0.0.1:0").await.unwrap();
    let source_url = format!("http://{}", source.local_addr().unwrap());

    let server_task = tokio::spawn(async move {
        for _ in 0..2 {
            let (mut stream, _) = source.accept().await.unwrap();
            let mut buf = [0u8; 2048];
            let _ = stream.read(&mut buf).await.unwrap();
            let reply = format!(
                "HTTP/1.1 302 Found\r\nLocation: {target_url}\r\nContent-Length: 0\r\nConnection: close\r\n\r\n"
            );
            stream.write_all(reply.as_bytes()).await.unwrap();
        }
    });

    let resp_a = credential_http_for_url(&source_url)
        .get(&source_url)
        .header("x-api-key", "secret-key-a")
        .send()
        .await
        .unwrap();
    assert_eq!(resp_a.status(), reqwest::StatusCode::FOUND);

    let resp_b = credential_http_with_timeout(&source_url, 15)
        .get(&source_url)
        .header("x-goog-api-key", "secret-key-b")
        .send()
        .await
        .unwrap();
    assert_eq!(resp_b.status(), reqwest::StatusCode::FOUND);

    assert!(
        tokio::time::timeout(Duration::from_millis(120), redirect_target.accept())
            .await
            .is_err(),
        "credential HTTP client followed redirect and could leak custom API key headers"
    );
    server_task.await.unwrap();
}

#[tokio::test]
async fn streaming_polish_cancellation_wakes_hung_stream_and_unterminated_stream_errors() {
    // 1) User cancellation wakes a silent stalled stream promptly and preserves emitted partial.
    let listener = TcpListener::bind("127.0.0.1:0").await.unwrap();
    let base_url = format!("http://{}/v1", listener.local_addr().unwrap());

    let server = tokio::spawn(async move {
        let (mut stream, _) = listener.accept().await.unwrap();
        let mut req_buf = [0u8; 4096];
        let _ = stream.read(&mut req_buf).await;
        let headers = "HTTP/1.1 200 OK\r\nContent-Type: text/event-stream\r\nTransfer-Encoding: chunked\r\nConnection: close\r\n\r\n";
        let _ = stream.write_all(headers.as_bytes()).await;
        let first_sse = "data: {\"choices\":[{\"delta\":{\"content\":\"半截\"}}]}\n\n";
        let chunk = format!("{:x}\r\n{}\r\n", first_sse.len(), first_sse);
        let _ = stream.write_all(chunk.as_bytes()).await;
        let _ = stream.flush().await;
        tokio::time::sleep(Duration::from_secs(5)).await;
    });

    let provider = OpenAICompatibleLLMProvider::new(OpenAICompatibleConfig::new(
        "test",
        "Test",
        base_url,
        "sk-test",
        "gpt-4o-mini",
    ));
    let cancelled = Arc::new(AtomicBool::new(false));
    let cancel_on_delta = Arc::clone(&cancelled);
    let cancel_check = Arc::clone(&cancelled);

    let started = Instant::now();
    let result = provider
        .polish_streaming(
            "测试语音输入",
            openless_core::types::PolishMode::Light,
            &[],
            "",
            &["zh".into()],
            ChineseScriptPreference::Auto,
            openless_core::shared_types::OutputLanguagePreference::Auto,
            None,
            None,
            &[],
            false,
            move |_delta| {
                cancel_on_delta.store(true, Ordering::Release);
            },
            move || cancel_check.load(Ordering::Acquire),
        )
        .await;
    server.abort();
    assert!(
        started.elapsed() < Duration::from_secs(2),
        "cancellation must interrupt silent stream promptly"
    );
    assert_eq!(result.unwrap(), "半截");

    // 2) An unterminated stream error (no cancellation, broken mid-UTF-8/SSE frame) returns Err.
    let err_listener = TcpListener::bind("127.0.0.1:0").await.unwrap();
    let err_url = format!("http://{}/v1", err_listener.local_addr().unwrap());
    let err_server = tokio::spawn(async move {
        let (mut stream, _) = err_listener.accept().await.unwrap();
        let mut req_buf = [0u8; 4096];
        let _ = stream.read(&mut req_buf).await;
        let headers = "HTTP/1.1 200 OK\r\nContent-Type: text/event-stream\r\nTransfer-Encoding: chunked\r\nConnection: close\r\n\r\n";
        let _ = stream.write_all(headers.as_bytes()).await;
        let truncated = "data: {\"choices\":[{\"delta\":{\"content\":\"半截\"},\"finish_reason\":\"length\"}]}\n\n";
        let chunk = format!("{:x}\r\n{}\r\n0\r\n\r\n", truncated.len(), truncated);
        let _ = stream.write_all(chunk.as_bytes()).await;
        let _ = stream.flush().await;
    });
    let err_provider = OpenAICompatibleLLMProvider::new(OpenAICompatibleConfig::new(
        "test",
        "Test",
        err_url,
        "sk-test",
        "gpt-4o-mini",
    ));
    let err_result = err_provider
        .polish_streaming(
            "测试语音输入",
            openless_core::types::PolishMode::Light,
            &[],
            "",
            &["zh".into()],
            ChineseScriptPreference::Auto,
            openless_core::shared_types::OutputLanguagePreference::Auto,
            None,
            None,
            &[],
            false,
            |_| {},
            || false,
        )
        .await;
    err_server.await.unwrap();
    assert!(
        err_result.is_err(),
        "non-cancelled length-truncated polish stream must return Err: {err_result:?}"
    );
}

#[test]
fn hot_path_caches_and_jitter_benchmark_telemetry() {
    // Warm one-time caches first, then measure steady-state hot-path throughput.
    let _ = apply_chinese_script_preference("開放中文轉換", ChineseScriptPreference::Simplified);
    let _ = strip_echoed_scaffolding("普通润色结果");
    let _ = builtin_style_packs();
    let _ = builtin_vocab_presets();

    let opencc_start = Instant::now();
    for _ in 0..1_000 {
        let out =
            apply_chinese_script_preference("開放中文轉換效率測試", ChineseScriptPreference::Simplified);
        assert_eq!(out, "开放中文转换效率测试");
    }
    let opencc_ms = opencc_start.elapsed().as_secs_f64() * 1000.0;

    let scaffold_start = Instant::now();
    for _ in 0..1_000 {
        let out = strip_echoed_scaffolding("今天下午三点在会议室讨论系统架构优化方案。");
        assert!(!out.is_empty());
    }
    let scaffold_ms = scaffold_start.elapsed().as_secs_f64() * 1000.0;

    let strategy_cfg = PolishStrategyConfig {
        enabled: true,
        script: r#"
fn strategy(input) {
    if input.charCount < 4 {
        return #{ action: "skip" };
    }
    #{ action: "request", temperature: 0.2, maxTokens: 512, reasoningEffort: "low" }
}
"#
        .into(),
    };
    let strategy_input = PolishStrategyInput {
        text: "请帮我整理一下今天会议纪要".into(),
        char_count: 13,
        audio_duration_ms: 2_800,
        language: Some("zh".into()),
        confidence: Some(0.95),
        asr_provider: "volcengine".into(),
        asr_model: Some("bigmodel".into()),
    };
    let _ = evaluate(&strategy_cfg, &strategy_input);
    let rhai_start = Instant::now();
    for _ in 0..500 {
        let decision = evaluate(&strategy_cfg, &strategy_input);
        assert!(matches!(decision, Some(PolishStrategyDecision::Request(_))));
    }
    let rhai_ms = rhai_start.elapsed().as_secs_f64() * 1000.0;

    let styles_start = Instant::now();
    for _ in 0..1_000 {
        assert!(!builtin_style_packs().is_empty());
        assert!(!builtin_vocab_presets().is_empty());
    }
    let styles_ms = styles_start.elapsed().as_secs_f64() * 1000.0;

    // Verify jitter stays in [base/2, base) and varies across samples.
    let mut jitter_samples = std::collections::HashSet::new();
    for _ in 0..64 {
        let sample = jittered_backoff_ms(1_000);
        assert!((500..1_000).contains(&sample));
        jitter_samples.insert(sample);
    }
    assert!(
        jitter_samples.len() > 8,
        "jittered_backoff_ms should spread retry delays across fleet"
    );

    eprintln!(
        "[WAVE1-BENCH] opencc_1000={opencc_ms:.2}ms scaffold_1000={scaffold_ms:.2}ms rhai_500={rhai_ms:.2}ms styles_presets_1000={styles_ms:.2}ms"
    );
}

#[test]
fn model_store_zip_extraction_enforces_actual_decompressed_limit() {
    let mut cursor = std::io::Cursor::new(Vec::<u8>::new());
    {
        let mut writer = zip::ZipWriter::new(&mut cursor);
        let options = zip::write::SimpleFileOptions::default()
            .compression_method(zip::CompressionMethod::Deflated);
        writer.start_file("weights.bin", options).unwrap();
        let payload = vec![0u8; 64 * 1024];
        writer.write_all(&payload).unwrap();
        writer.finish().unwrap();
    }
    let zip_bytes = cursor.into_inner();
    let temp = std::env::temp_dir().join(format!(
        "openless-wave1-zip-test-{}",
        uuid::Uuid::new_v4().simple()
    ));
    let dest = temp.join("model");
    let result = openless_core::model_store::extract_archive_safely(&zip_bytes, &dest, 1024);
    let _ = std::fs::remove_dir_all(&temp);
    assert!(
        result.is_err(),
        "extract_archive_safely must reject entries exceeding max_file_bytes"
    );
}
