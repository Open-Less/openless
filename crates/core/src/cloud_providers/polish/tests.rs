use std::sync::Arc;
use std::time::Duration;

use parking_lot::Mutex;

use crate::cloud_providers::tests::{
    serve_omni_responses, write_channel_secret, IgnoreTextStreamSink,
};
use crate::credentials::{
    CredentialNamespace, CredentialStore, LLM_API_KEY_ACCOUNT, LLM_ENDPOINT_ACCOUNT,
    LLM_TEMPERATURE_ACCOUNT,
};
use crate::dictation_context::DictationContext;
use crate::errors::{BackendError, BackendErrorCode};
use crate::ports::{TextPolisher, TextStreamChunk, TextStreamSink};
use crate::types::SessionId;
use crate::{InMemoryCredentialStore, ProviderInvocation};

use super::*;

#[tokio::test]
async fn strategy_overrides_reach_dictation_without_leaking_into_ask() {
    let store = InMemoryCredentialStore::default();
    for (account, value) in [
        (LLM_ENDPOINT_ACCOUNT, "http://127.0.0.1:8080/v1"),
        (LLM_TEMPERATURE_ACCOUNT, "1.2"),
        (crate::llm_protocol::REQUEST_FORMAT_ACCOUNT, "responses"),
    ] {
        write_channel_secret(
            &store,
            CredentialNamespace::Llm,
            "strategy-channel",
            account,
            value,
        )
        .await;
    }
    let mut context = DictationContext {
        llm: ProviderInvocation::new("strategy-channel", "custom"),
        ..Default::default()
    };
    context.llm.model = Some("fixture-model".into());
    context.polish.llm_thinking_enabled = true;
    context.polish.polish_request_overrides =
        Some(crate::polish_strategy::PolishRequestOverrides {
            temperature_milli: Some(400),
            max_tokens: Some(321),
            reasoning_effort: Some(crate::polish_strategy::ReasoningEffort::High),
        });
    let CloudPolisherProvider::OpenAi(crate::polish::ActiveLLMProvider::OpenAI(dictation)) =
        build_cloud_polisher_provider(&store, &context)
            .await
            .unwrap()
    else {
        panic!("expected the configured compatible provider");
    };
    let CloudPolisherProvider::OpenAi(crate::polish::ActiveLLMProvider::OpenAI(ask)) =
        build_cloud_channel_provider(&store, &context.llm, false, false, None)
            .await
            .unwrap()
    else {
        panic!("expected the same compatible channel for Ask");
    };
    let messages = vec![serde_json::json!({"role": "user", "content": "fixture"})];
    let dictation_body =
        crate::llm_protocol::request_body(dictation.ask_config(), false, messages.clone());
    let ask_body = crate::llm_protocol::request_body(ask.ask_config(), false, messages);
    assert_eq!(dictation.ask_config().temperature, Some(0.4));
    assert_eq!(dictation_body["max_output_tokens"], 321);
    assert_eq!(dictation_body["reasoning"]["effort"], "high");
    assert_eq!(ask.ask_config().temperature, Some(1.2));
    assert_eq!(ask_body["reasoning"]["effort"], "low");
    assert!(ask_body.get("max_output_tokens").is_none());
    assert!(ask.ask_config().reasoning_effort.is_none());
    assert!(!ask.ask_config().thinking_enabled);
}

struct ObservedTranslationStream {
    chunks: Mutex<Vec<TextStreamChunk>>,
    arrived: tokio::sync::Semaphore,
}
impl ObservedTranslationStream {
    fn new() -> Self {
        Self {
            chunks: Mutex::new(Vec::new()),
            arrived: tokio::sync::Semaphore::new(0),
        }
    }
}
impl TextStreamSink for ObservedTranslationStream {
    fn publish(&self, chunk: TextStreamChunk) -> Result<(), BackendError> {
        self.chunks.lock().push(chunk);
        self.arrived.add_permits(1);
        Ok(())
    }
}
async fn assert_translation_streams_for_protocol(
    gemini: bool,
    format: crate::llm_protocol::LlmRequestFormat,
    preset: &str,
    cancel: bool,
    fallback: bool,
) {
    use crate::llm_protocol::LlmRequestFormat;
    use tokio::io::{AsyncReadExt, AsyncWriteExt};
    async fn check_request(
        socket: &mut tokio::net::TcpStream,
        gemini: bool,
        format: LlmRequestFormat,
        prefix: &str,
    ) {
        let mut request = Vec::new();
        let mut buf = [0_u8; 4096];
        loop {
            let read = socket.read(&mut buf).await.unwrap();
            assert_ne!(read, 0);
            request.extend_from_slice(&buf[..read]);
            if let Some(end) = request.windows(4).position(|bytes| bytes == b"\r\n\r\n") {
                let headers = String::from_utf8_lossy(&request[..end]);
                let length: usize = headers
                    .lines()
                    .find_map(|line| {
                        line.to_ascii_lowercase()
                            .strip_prefix("content-length:")
                            .and_then(|length| length.trim().parse().ok())
                    })
                    .unwrap();
                if request.len() >= end + 4 + length {
                    let body: serde_json::Value =
                        serde_json::from_slice(&request[end + 4..]).unwrap();
                    if gemini {
                        assert!(headers.contains(":streamGenerateContent?alt=sse"));
                    } else {
                        assert_eq!(body["stream"], true);
                        let suffix = match format {
                            LlmRequestFormat::ChatCompletions => "chat/completions",
                            LlmRequestFormat::Responses => "responses",
                            LlmRequestFormat::Messages => "messages",
                        };
                        assert!(headers.starts_with(&format!("POST {prefix}/{suffix}?tenant=1 ")));
                        let lower = headers.to_ascii_lowercase();
                        if format == LlmRequestFormat::Messages {
                            assert!(lower.contains("x-api-key: fixture-key"));
                            assert!(lower.contains("anthropic-version: 2023-06-01"));
                            assert!(!lower.contains("authorization:"));
                            assert!(body["system"].as_str().is_some_and(|text| !text.is_empty()));
                        } else {
                            assert!(lower.contains("authorization: bearer fixture-key"));
                        }
                    }
                    break;
                }
            }
        }
    }
    let listener = tokio::net::TcpListener::bind("127.0.0.1:0").await.unwrap();
    let prefix = if preset == "opencode" {
        "/zen/go/v1"
    } else {
        "/gateway/v1"
    };
    let endpoint = if gemini {
        format!("http://{}", listener.local_addr().unwrap())
    } else {
        format!(
            "http://{}{prefix}/chat/completions?tenant=1",
            listener.local_addr().unwrap()
        )
    };
    let (source_sent, source_ready) = tokio::sync::oneshot::channel();
    let (advance, next) = tokio::sync::oneshot::channel();
    let (finish, finishing) = tokio::sync::oneshot::channel();
    let server = tokio::spawn(async move {
        let (mut socket, _) = listener.accept().await.unwrap();
        check_request(&mut socket, gemini, format, prefix).await;
        socket.write_all(b"HTTP/1.1 200 OK\r\nContent-Type: text/event-stream\r\nTransfer-Encoding: chunked\r\nConnection: close\r\n\r\n").await.unwrap();
        let event = |text: &str| {
            let value = if gemini {
                serde_json::json!({"candidates":[{"content":{"parts":[{"text":text}]}}]})
            } else {
                match format {
                    LlmRequestFormat::ChatCompletions => {
                        serde_json::json!({"choices":[{"delta":{"content":text}}]})
                    }
                    LlmRequestFormat::Responses => {
                        serde_json::json!({"type":"response.output_text.delta","delta":text})
                    }
                    LlmRequestFormat::Messages => {
                        serde_json::json!({"type":"content_block_delta","delta":{"type":"text_delta","text":text}})
                    }
                }
            };
            let data = format!("data: {value}\n\n");
            format!("{:X}\r\n{data}\r\n", data.len())
        };
        let end = if gemini {
            "data: {\"candidates\":[{\"finishReason\":\"STOP\"}]}\n\n"
        } else {
            match format {
                LlmRequestFormat::ChatCompletions => "data: {\"choices\":[{\"delta\":{},\"finish_reason\":\"stop\"}]}\n\ndata: [DONE]\n\n",
                LlmRequestFormat::Responses => "data: {\"type\":\"response.completed\",\"response\":{\"status\":\"completed\"}}\n\n",
                LlmRequestFormat::Messages => "data: {\"type\":\"message_delta\",\"delta\":{\"stop_reason\":\"end_turn\"}}\n\ndata: {\"type\":\"message_stop\"}\n\n",
            }
        };
        let terminal = if end.is_empty() {
            String::new()
        } else {
            format!("{:X}\r\n{end}\r\n", end.len())
        };
        if !gemini {
            let hidden = "[[OPENLESS_TRANSLATION]]do not expose reasoning";
            let value = match format {
                LlmRequestFormat::ChatCompletions => {
                    serde_json::json!({"choices":[{"delta":{"reasoning_content":hidden}}]})
                }
                LlmRequestFormat::Responses => {
                    serde_json::json!({"type":"response.reasoning_summary_text.delta","delta":hidden})
                }
                LlmRequestFormat::Messages => {
                    serde_json::json!({"type":"content_block_delta","delta":{"type":"thinking_delta","thinking":hidden}})
                }
            };
            let frame = format!("data: {value}\n\n");
            socket
                .write_all(format!("{:X}\r\n{frame}\r\n", frame.len()).as_bytes())
                .await
                .unwrap();
        }
        if fallback {
            socket
                .write_all(event("malformed combined output").as_bytes())
                .await
                .unwrap();
            socket.write_all(terminal.as_bytes()).await.unwrap();
            socket.write_all(b"0\r\n\r\n").await.unwrap();
            socket.shutdown().await.unwrap();
            (socket, _) = listener.accept().await.unwrap();
            check_request(&mut socket, gemini, format, prefix).await;
            socket.write_all(b"HTTP/1.1 200 OK\r\nContent-Type: text/event-stream\r\nTransfer-Encoding: chunked\r\nConnection: close\r\n\r\n").await.unwrap();
        } else {
            socket
                .write_all(
                    event("[[OPENLESS_POLISHED_SOURCE]]\n整理后的源文。\n[[OPENLESS_TRANS")
                        .as_bytes(),
                )
                .await
                .unwrap();
        }
        socket.flush().await.unwrap();
        source_sent.send(()).unwrap();
        if next.await.is_err() {
            return;
        }
        socket
            .write_all(event(if fallback { "Hello" } else { "LATION]]\nHello" }).as_bytes())
            .await
            .unwrap();
        socket.flush().await.unwrap();
        if finishing.await.is_err() {
            return;
        }
        let _ = socket.write_all(event(" 🌍\n").as_bytes()).await;
        let _ = socket.write_all(terminal.as_bytes()).await;
        let _ = socket.write_all(b"0\r\n\r\n").await;
    });
    let credentials = Arc::new(InMemoryCredentialStore::default());
    write_channel_secret(
        credentials.as_ref(),
        CredentialNamespace::Llm,
        "translation",
        LLM_ENDPOINT_ACCOUNT,
        &endpoint,
    )
    .await;
    write_channel_secret(
        credentials.as_ref(),
        CredentialNamespace::Llm,
        "translation",
        LLM_API_KEY_ACCOUNT,
        "fixture-key",
    )
    .await;
    if !gemini {
        let request_format = match format {
            LlmRequestFormat::ChatCompletions => "chat_completions",
            LlmRequestFormat::Responses => "responses",
            LlmRequestFormat::Messages => "messages",
        };
        write_channel_secret(
            credentials.as_ref(),
            CredentialNamespace::Llm,
            "translation",
            crate::llm_protocol::REQUEST_FORMAT_ACCOUNT,
            request_format,
        )
        .await;
    }
    let polisher = Arc::new(SharedCloudTextPolisher::new(credentials));
    let mut context = DictationContext {
        llm: ProviderInvocation::new("translation", if gemini { "gemini" } else { preset }),
        ..DictationContext::default()
    };
    context.llm.model = Some("fixture-model".into());
    context.polish.translation_active = true;
    context.polish.translation_target_language = "English".into();
    let sink = Arc::new(ObservedTranslationStream::new());
    let session_id = SessionId::new();
    crate::testing::logging::start();
    let run = polisher.polish(
        session_id,
        Arc::new(context),
        "原始语音".into(),
        sink.clone(),
    );
    let run = tokio::spawn(run);
    tokio::time::timeout(Duration::from_secs(3), source_ready)
        .await
        .unwrap()
        .unwrap();
    assert!(
        sink.chunks.lock().is_empty(),
        "source and partial markers must stay hidden"
    );
    assert!(!run.is_finished());
    advance.send(()).unwrap();
    tokio::time::timeout(Duration::from_secs(3), sink.arrived.acquire())
        .await
        .unwrap()
        .unwrap()
        .forget();
    assert_eq!(
        *sink.chunks.lock(),
        [TextStreamChunk {
            text: "Hello".into(),
            offset: 0
        }]
    );
    assert!(
        !run.is_finished(),
        "the first translation delta must arrive before completion"
    );
    if cancel {
        polisher.cancel(session_id).await.unwrap();
        let error = tokio::time::timeout(Duration::from_secs(3), run)
            .await
            .unwrap()
            .unwrap()
            .unwrap_err();
        assert_eq!(error.code, BackendErrorCode::Cancelled);
        let _ = finish.send(());
        server.await.unwrap();
        assert_eq!(
            sink.chunks.lock().len(),
            1,
            "cancellation must suppress later translation deltas"
        );
    } else {
        finish.send(()).unwrap();
        let output = tokio::time::timeout(Duration::from_secs(3), run)
            .await
            .unwrap()
            .unwrap()
            .unwrap();
        server.await.unwrap();
        assert_eq!(output.text, "Hello 🌍");
        assert_eq!(
            output.source_text.as_deref(),
            if fallback {
                None
            } else {
                Some("整理后的源文。")
            }
        );
        assert_eq!(
            *sink.chunks.lock(),
            [
                TextStreamChunk {
                    text: "Hello".into(),
                    offset: 0
                },
                TextStreamChunk {
                    text: " 🌍".into(),
                    offset: 5
                },
            ]
        );
    }
    if !gemini {
        let logs = crate::testing::logging::matching(&format!("session_id={session_id} "));
        let requests: Vec<_> = logs
            .iter()
            .filter(|line| line.contains("request_id="))
            .collect();
        assert_eq!(requests.len(), if fallback { 2 } else { 1 });
        let request_ids: std::collections::HashSet<_> = requests
            .iter()
            .map(|line| {
                line.split_whitespace()
                    .find(|field| field.starts_with("request_id="))
                    .unwrap()
            })
            .collect();
        assert_eq!(request_ids.len(), requests.len());
        if !cancel {
            for request_id in request_ids {
                let records = crate::testing::logging::matching(request_id);
                assert!(records
                    .iter()
                    .any(|line| line.contains("[llm] stream done")));
                assert!(!records
                    .iter()
                    .any(|line| line.contains("原始语音") || line.contains("Hello 🌍")));
            }
        }
    }
}
async fn assert_translation_streams_before_completion(gemini: bool, cancel: bool, fallback: bool) {
    assert_translation_streams_for_protocol(
        gemini,
        crate::llm_protocol::LlmRequestFormat::ChatCompletions,
        "openai-compatible",
        cancel,
        fallback,
    )
    .await;
}
#[tokio::test]
async fn translation_streams_safely_across_channel_protocols_and_zen() {
    for format in crate::llm_protocol::LlmRequestFormat::ALL {
        for preset in ["custom", "opencode"] {
            for fallback in [false, true] {
                assert_translation_streams_for_protocol(false, format, preset, false, fallback)
                    .await;
            }
        }
        assert_translation_streams_for_protocol(false, format, "custom", true, false).await;
    }
}
#[tokio::test]
async fn openai_translation_streams_target_before_completion() {
    assert_translation_streams_before_completion(false, false, false).await;
}
#[tokio::test]
async fn gemini_translation_streams_target_before_completion() {
    assert_translation_streams_before_completion(true, false, false).await;
}
#[tokio::test]
async fn cancelling_translation_stops_the_provider_before_completion() {
    assert_translation_streams_before_completion(false, true, false).await;
}
#[tokio::test]
async fn translation_without_markers_streams_the_plain_translation_fallback() {
    assert_translation_streams_before_completion(false, false, true).await;
}

#[tokio::test]
async fn ark_polisher_builder_requires_keys_only_for_official_endpoints() {
    for endpoint in [
        "https://ark.cn-beijing.volces.com/api/v3",
        "https://ark.cn-beijing.volces.com/api/plan/v3",
        "https://ark.cn-beijing.volces.com/api/coding/v3",
        "http://127.0.0.1:8080/v1",
    ] {
        for (format, key) in [
            ("chat_completions", None),
            ("chat_completions", Some("")),
            ("chat_completions", Some(" \t\n")),
            ("chat_completions", Some("fixture-key")),
            ("responses", Some("fixture-key")),
            ("messages", Some("fixture-key")),
        ] {
            let store = InMemoryCredentialStore::default();
            write_channel_secret(
                &store,
                CredentialNamespace::Llm,
                "ark-channel",
                LLM_ENDPOINT_ACCOUNT,
                endpoint,
            )
            .await;
            write_channel_secret(
                &store,
                CredentialNamespace::Llm,
                "ark-channel",
                crate::llm_protocol::REQUEST_FORMAT_ACCOUNT,
                format,
            )
            .await;
            if let Some(key) = key {
                write_channel_secret(
                    &store,
                    CredentialNamespace::Llm,
                    "ark-channel",
                    LLM_API_KEY_ACCOUNT,
                    key,
                )
                .await;
            }
            let mut llm = ProviderInvocation::new("ark-channel", "ark");
            llm.model = Some("fixture-model".to_string());
            let context = DictationContext {
                llm,
                ..DictationContext::default()
            };
            let result = build_cloud_polisher_provider(&store, &context).await;
            if !endpoint.starts_with("http://127.0.0.1")
                && key.is_none_or(|value| value.trim().is_empty())
            {
                let error = match result {
                    Err(error) => error,
                    Ok(_) => {
                        panic!("official endpoint must require an API key: {endpoint}")
                    }
                };
                assert_eq!(error.code, BackendErrorCode::Provider);
                assert_eq!(error.message, "LLM API key is not configured");
            } else {
                assert!(result.is_ok(), "{endpoint}");
            }
        }
    }
}

#[tokio::test]
async fn approved_lmstudio_backup_can_receive_polish_after_cloud_failure() {
    let events =
        "data: {\"choices\":[{\"delta\":{\"content\":\"local result\"},\"finish_reason\":\"stop\"}]}\n\ndata: [DONE]\n\n";
    let (endpoint, bodies, server) = serve_omni_responses(vec![("200 OK", events)]).await;
    let store = Arc::new(InMemoryCredentialStore::default());
    write_channel_secret(
        &store,
        CredentialNamespace::Llm,
        "local",
        LLM_ENDPOINT_ACCOUNT,
        &endpoint,
    )
    .await;
    let mut llm = ProviderInvocation::new("local", "lmstudio");
    llm.model = Some("local-model".into());
    let context = DictationContext {
        failover: crate::channel_failover::Plan::for_test(vec![], vec![llm.clone()]),
        llm,
        ..DictationContext::default()
    };
    assert!(
        !context.can_retry_polish(),
        "local primary cannot start failover"
    );
    let result = SharedCloudTextPolisher::new(store)
        .polish(
            SessionId::new(),
            Arc::new(context),
            "raw text".into(),
            Arc::new(IgnoreTextStreamSink),
        )
        .await
        .unwrap();
    server.await.unwrap();
    assert_eq!(bodies.lock()[0]["model"], "local-model");
    assert_eq!(result.text, "local result");
}

#[tokio::test]
async fn lmstudio_generation_still_requires_a_model() {
    let context = DictationContext {
        llm: ProviderInvocation::new("lmstudio-channel", "lmstudio"),
        ..DictationContext::default()
    };
    match build_cloud_polisher_provider(&InMemoryCredentialStore::default(), &context).await {
        Err(error) => assert_eq!(error.message, "LLM model is not configured"),
        Ok(_) => panic!("LM Studio must not generate without a selected model"),
    }
}

#[tokio::test]
async fn cloud_polisher_reports_missing_credentials_without_opening_the_network() {
    let credentials: Arc<dyn CredentialStore> = Arc::new(InMemoryCredentialStore::default());
    let polisher = SharedCloudTextPolisher::new(credentials);
    let context = DictationContext {
        llm: ProviderInvocation::new("llm-channel", "deepseek"),
        ..DictationContext::default()
    };
    let error = polisher
        .polish(
            SessionId::new(),
            Arc::new(context),
            "raw text".to_string(),
            Arc::new(IgnoreTextStreamSink),
        )
        .await
        .unwrap_err();
    assert_eq!(error.code, BackendErrorCode::Provider);
    assert_eq!(error.message, "LLM API key is not configured");
}

#[tokio::test]
async fn cloud_polisher_records_only_provider_reported_tokens() {
    use std::io::{Read, Write};
    let listener = std::net::TcpListener::bind("127.0.0.1:0").unwrap();
    let address = listener.local_addr().unwrap();
    let server = std::thread::spawn(move || {
        let (mut socket, _) = listener.accept().unwrap();
        let mut bytes = Vec::new();
        let mut chunk = [0u8; 4096];
        loop {
            let count = socket.read(&mut chunk).unwrap();
            assert!(count > 0);
            bytes.extend_from_slice(&chunk[..count]);
            if let Some(header_end) = bytes.windows(4).position(|window| window == b"\r\n\r\n") {
                let header_end = header_end + 4;
                let headers = String::from_utf8_lossy(&bytes[..header_end]);
                let length = headers
                    .lines()
                    .find_map(|line| {
                        line.to_ascii_lowercase()
                            .strip_prefix("content-length:")
                            .and_then(|value| value.trim().parse::<usize>().ok())
                    })
                    .unwrap_or(0);
                if bytes.len() >= header_end + length {
                    break;
                }
            }
        }
        let events = b"data: {\"choices\":[{\"delta\":{\"content\":\"hello\"},\"finish_reason\":\"stop\"}]}\n\ndata: {\"choices\":[],\"usage\":{\"prompt_tokens\":30,\"completion_tokens\":4}}\n\ndata: [DONE]\n\n";
        write!(socket, "HTTP/1.1 200 OK\r\nContent-Type: text/event-stream\r\nContent-Length: {}\r\nConnection: close\r\n\r\n", events.len()).unwrap();
        socket.write_all(events).unwrap();
    });
    let directory =
        std::env::temp_dir().join(format!("openless-polish-usage-{}", uuid::Uuid::new_v4()));
    let ledger =
        Arc::new(crate::usage_ledger::UsageLedger::open(directory.join("usage.json")).unwrap());
    let recorder = Arc::new(crate::usage_ledger::UsageRecorder::start(ledger).unwrap());
    let credentials = Arc::new(InMemoryCredentialStore::default());
    write_channel_secret(
        &credentials,
        CredentialNamespace::Llm,
        "llm-channel",
        LLM_API_KEY_ACCOUNT,
        "fixture-key",
    )
    .await;
    write_channel_secret(
        &credentials,
        CredentialNamespace::Llm,
        "llm-channel",
        LLM_ENDPOINT_ACCOUNT,
        &format!("http://{address}"),
    )
    .await;
    let mut llm = ProviderInvocation::new("llm-channel", "deepseek");
    llm.model = Some("fixture-model".into());
    let context = Arc::new(DictationContext {
        llm,
        ..DictationContext::default()
    });
    let polisher = SharedCloudTextPolisher::new(credentials).with_usage_recorder(recorder.clone());
    let result = polisher
        .polish(
            SessionId::new(),
            context,
            "private text".into(),
            Arc::new(IgnoreTextStreamSink),
        )
        .await
        .unwrap();
    assert_eq!(result.text, "hello");
    let (records, failures) = recorder.snapshot().unwrap();
    assert_eq!(failures, 0);
    assert_eq!(records.len(), 1);
    assert_eq!(records[0].input_tokens, Some(30));
    assert_eq!(records[0].output_tokens, Some(4));
    assert_eq!(records[0].channel.as_deref(), Some("llm-channel"));
    assert_eq!(records[0].protocol.as_deref(), Some("chat_completions"));
    assert_eq!(
        records[0].input_accounting,
        Some(crate::usage_ledger::CacheInputAccounting::Inclusive)
    );
    assert!(records[0].service.is_some());
    assert!(!records[0]
        .service
        .as_deref()
        .unwrap()
        .contains(&address.to_string()));
    assert_eq!(
        records[0].purpose,
        crate::usage_ledger::ServicePurpose::DictationPostprocess
    );
    let stored =
        crate::store::debug_file_document_text(&directory.join("usage.json"), "service-usage.json")
            .unwrap();
    assert!(!stored.contains("private text"));
    assert!(!stored.contains("fixture-key"));
    server.join().unwrap();
    drop(polisher);
    drop(recorder);
    crate::fs_ops::remove_dir_all(directory).unwrap();
}

#[tokio::test]
async fn cloud_polisher_gates_history_echo_and_retries_without_leaking_deltas() {
    use std::io::{Read, Write};
    #[derive(Default)]
    struct CaptureSink(Mutex<String>);
    impl TextStreamSink for CaptureSink {
        fn publish(&self, chunk: TextStreamChunk) -> Result<(), BackendError> {
            self.0.lock().push_str(&chunk.text);
            Ok(())
        }
    }
    let listener = std::net::TcpListener::bind("127.0.0.1:0").unwrap();
    let address = listener.local_addr().unwrap();
    let server = std::thread::spawn(move || {
        let mut requests = Vec::new();
        for reply in [
            "去买一张明天飞上海的机票。",
            "今天直播间这款产品现在只要九十九。",
            "去买一张明天飞上海的机票。",
        ] {
            let (mut socket, _) = listener.accept().unwrap();
            let mut bytes = Vec::new();
            let mut chunk = [0u8; 4096];
            let header_end = loop {
                let count = socket.read(&mut chunk).unwrap();
                assert!(count > 0);
                bytes.extend_from_slice(&chunk[..count]);
                if let Some(pos) = bytes.windows(4).position(|window| window == b"\r\n\r\n") {
                    let end = pos + 4;
                    let headers = String::from_utf8_lossy(&bytes[..end]);
                    let length = headers
                        .lines()
                        .find_map(|line| {
                            line.to_ascii_lowercase()
                                .strip_prefix("content-length:")
                                .and_then(|value| value.trim().parse::<usize>().ok())
                        })
                        .unwrap_or(0);
                    if bytes.len() >= end + length {
                        break end;
                    }
                }
            };
            requests
                .push(serde_json::from_slice::<serde_json::Value>(&bytes[header_end..]).unwrap());
            let events = format!(
                "data: {{\"choices\":[{{\"delta\":{{\"content\":\"{reply}\"}},\"finish_reason\":\"stop\"}}]}}\n\ndata: [DONE]\n\n"
            );
            write!(
                socket,
                "HTTP/1.1 200 OK\r\nContent-Type: text/event-stream\r\nContent-Length: {}\r\nConnection: close\r\n\r\n{events}",
                events.len()
            )
            .unwrap();
        }
        requests
    });
    let credentials = Arc::new(InMemoryCredentialStore::default());
    write_channel_secret(
        &credentials,
        CredentialNamespace::Llm,
        "llm-channel",
        LLM_API_KEY_ACCOUNT,
        "fixture-key",
    )
    .await;
    write_channel_secret(
        &credentials,
        CredentialNamespace::Llm,
        "llm-channel",
        LLM_ENDPOINT_ACCOUNT,
        &format!("http://{address}"),
    )
    .await;
    let mut llm = ProviderInvocation::new("llm-channel", "custom");
    llm.model = Some("fixture-model".into());
    let mut context = DictationContext {
        llm,
        ..DictationContext::default()
    };
    context.polish.context_window_minutes = 5;
    context.polish.prior_turns = vec![crate::dictation_context::PolishHistoryTurn {
        raw_text: "帮我买一张明天飞上海的机票".into(),
        polished_text: "去买一张明天飞上海的机票。".into(),
    }];
    let polisher = SharedCloudTextPolisher::new(credentials);
    let echo_sink = Arc::new(CaptureSink::default());
    let retried = polisher
        .polish(
            SessionId::new(),
            Arc::new(context.clone()),
            "今天直播间这款产品原价两百九十九现在只要九十九".into(),
            echo_sink.clone(),
        )
        .await
        .unwrap();
    assert_eq!(retried.text, "今天直播间这款产品现在只要九十九。");
    assert_eq!(*echo_sink.0.lock(), "今天直播间这款产品现在只要九十九。");
    let repeat_sink = Arc::new(CaptureSink::default());
    let repeat = polisher
        .polish(
            SessionId::new(),
            Arc::new(context),
            "去买一张明天飞上海的机票".into(),
            repeat_sink.clone(),
        )
        .await
        .unwrap();
    assert_eq!(repeat.text, "去买一张明天飞上海的机票。");
    assert_eq!(*repeat_sink.0.lock(), "去买一张明天飞上海的机票。");
    let requests = server.join().unwrap();
    assert_eq!(requests.len(), 3);
    assert!(requests[0]["messages"][1]["content"]
        .as_str()
        .unwrap()
        .contains("<recent>"));
    assert!(!requests[1]["messages"][1]["content"]
        .as_str()
        .unwrap()
        .contains("<recent>"));
    assert!(requests[2]["messages"][1]["content"]
        .as_str()
        .unwrap()
        .contains("<recent>"));
}

#[test]
fn usage_purpose_distinguishes_selection_translation_and_tools() {
    use crate::dictation_context::DictationOutputTarget;
    use crate::usage_ledger::ServicePurpose;
    let mut context = DictationContext::default();
    assert_eq!(
        usage_purpose(&context),
        ServicePurpose::DictationPostprocess
    );
    context.polish.translation_active = true;
    assert_eq!(usage_purpose(&context), ServicePurpose::Translation);
    context.polish.input_kind = crate::PromptInputKind::SelectedText;
    assert_eq!(usage_purpose(&context), ServicePurpose::Selection);
    context.polish.input_kind = crate::PromptInputKind::SpeechTranscript;
    context.polish.translation_active = false;
    context.output_target = DictationOutputTarget::QuickNote;
    assert_eq!(usage_purpose(&context), ServicePurpose::QuickNote);
}

#[tokio::test]
async fn duplicate_polish_session_keeps_the_original_cancellation_route() {
    let credentials: Arc<dyn CredentialStore> = Arc::new(InMemoryCredentialStore::default());
    let polisher = SharedCloudTextPolisher::new(credentials);
    let session_id = SessionId::new();
    let original = Arc::new(ProviderCancellation::default());
    polisher
        .active
        .lock()
        .insert(session_id, Arc::clone(&original));
    let error = polisher
        .polish(
            session_id,
            Arc::new(DictationContext::default()),
            "raw".to_string(),
            Arc::new(IgnoreTextStreamSink),
        )
        .await
        .expect_err("duplicate polish session must be rejected");
    assert_eq!(error.code, BackendErrorCode::Busy);
    let active = polisher.active.lock();
    assert!(Arc::ptr_eq(active.get(&session_id).unwrap(), &original));
}

#[tokio::test]
async fn cloud_polisher_records_hit_zero_unreported_and_gemini_with_real_outcomes() {
    use std::io::{Read, Write};
    use crate::usage_ledger::{
        aggregate_usage, CacheCoverageStatus, CacheInputAccounting, ServiceOutcome, UsageFilter,
        UsageLedger, UsageRecorder,
    };

    let listener = std::net::TcpListener::bind("127.0.0.1:0").unwrap();
    let address = listener.local_addr().unwrap();
    let responses: Vec<(&'static str, &'static str)> = vec![
        (
            "text/event-stream",
            "data: {\"choices\":[{\"delta\":{\"content\":\"hit\"},\"finish_reason\":\"stop\"}]}\n\ndata: {\"choices\":[],\"usage\":{\"prompt_tokens\":200,\"completion_tokens\":10,\"prompt_tokens_details\":{\"cached_tokens\":160}}}\n\ndata: [DONE]\n\n",
        ),
        (
            "text/event-stream",
            "data: {\"choices\":[{\"delta\":{\"content\":\"zero\"},\"finish_reason\":\"stop\"}]}\n\ndata: {\"choices\":[],\"usage\":{\"prompt_tokens\":150,\"completion_tokens\":8,\"prompt_tokens_details\":{\"cached_tokens\":0}}}\n\ndata: [DONE]\n\n",
        ),
        (
            "text/event-stream",
            "data: {\"choices\":[{\"delta\":{\"content\":\"unreported\"},\"finish_reason\":\"stop\"}]}\n\ndata: [DONE]\n\n",
        ),
        (
            "application/json",
            "{\"candidates\":[{\"content\":{\"parts\":[{\"text\":\"gemini-hit\"}]},\"finishReason\":\"STOP\"}],\"usageMetadata\":{\"promptTokenCount\":250,\"candidatesTokenCount\":25,\"cachedContentTokenCount\":150,\"thoughtsTokenCount\":10}}",
        ),
    ];
    let server = std::thread::spawn(move || {
        for (content_type, body) in responses {
            let (mut socket, _) = listener.accept().unwrap();
            let mut bytes = Vec::new();
            let mut chunk = [0u8; 4096];
            loop {
                let count = socket.read(&mut chunk).unwrap();
                assert!(count > 0);
                bytes.extend_from_slice(&chunk[..count]);
                if let Some(header_end) = bytes.windows(4).position(|window| window == b"\r\n\r\n")
                {
                    let header_end = header_end + 4;
                    let headers = String::from_utf8_lossy(&bytes[..header_end]);
                    let length = headers
                        .lines()
                        .find_map(|line| {
                            line.to_ascii_lowercase()
                                .strip_prefix("content-length:")
                                .and_then(|value| value.trim().parse::<usize>().ok())
                        })
                        .unwrap_or(0);
                    if bytes.len() >= header_end + length {
                        break;
                    }
                }
            }
            write!(
                socket,
                "HTTP/1.1 200 OK\r\nContent-Type: {content_type}\r\nContent-Length: {}\r\nConnection: close\r\n\r\n{body}",
                body.len()
            )
            .unwrap();
        }
    });

    let directory = std::env::temp_dir().join(format!(
        "openless-polish-usage-matrix-{}",
        uuid::Uuid::new_v4()
    ));
    let ledger = Arc::new(UsageLedger::open(directory.join("usage.json")).unwrap());
    let recorder = Arc::new(UsageRecorder::start(ledger).unwrap());
    let credentials = Arc::new(InMemoryCredentialStore::default());
    for (channel, endpoint) in [
        ("openai-ch", format!("http://{address}/v1")),
        ("gemini-ch", format!("http://{address}/v1beta")),
    ] {
        write_channel_secret(
            &credentials,
            CredentialNamespace::Llm,
            channel,
            LLM_API_KEY_ACCOUNT,
            "fixture-key",
        )
        .await;
        write_channel_secret(
            &credentials,
            CredentialNamespace::Llm,
            channel,
            LLM_ENDPOINT_ACCOUNT,
            &endpoint,
        )
        .await;
    }

    let polisher = SharedCloudTextPolisher::new(credentials).with_usage_recorder(recorder.clone());
    for (channel, provider_type, model, expected) in [
        ("openai-ch", "openai", "gpt-5.4", "hit"),
        ("openai-ch", "openai", "gpt-5.4", "zero"),
        ("openai-ch", "openai", "gpt-5.4", "unreported"),
        ("gemini-ch", "gemini", "gemini-2.5-flash", "gemini-hit"),
    ] {
        let mut llm = ProviderInvocation::new(channel, provider_type);
        llm.model = Some(model.into());
        let context = Arc::new(DictationContext {
            llm,
            ..DictationContext::default()
        });
        let output = polisher
            .polish(
                SessionId::new(),
                context,
                "input".into(),
                Arc::new(IgnoreTextStreamSink),
            )
            .await
            .unwrap();
        assert_eq!(output.text, expected);
    }

    let (records, failures) = recorder.snapshot().unwrap();
    assert_eq!(failures, 0);
    assert_eq!(records.len(), 4);
    assert!(records.iter().all(|r| r.outcome == ServiceOutcome::Succeeded));
    assert!(records
        .iter()
        .any(|r| r.protocol.as_deref() == Some("gemini_generate_content")
            && r.cached_input_tokens == Some(150)
            && r.reasoning_tokens == Some(10)
            && r.input_accounting == Some(CacheInputAccounting::Inclusive)));

    let summary = aggregate_usage(&records, &UsageFilter::default());
    assert_eq!(summary.totals.calls, 4);
    assert_eq!(summary.totals.eligible_calls, 4);
    assert_eq!(summary.totals.comparable_calls, 3);
    assert_eq!(summary.totals.hit_calls, 2);
    assert_eq!(summary.totals.zero_hit_calls, 1);
    assert_eq!(summary.totals.unreported_cache_calls, 1);
    assert_eq!(summary.totals.comparable_cached_tokens, 310);
    assert_eq!(summary.totals.comparable_input_tokens, 600);
    assert_eq!(
        summary.totals.cache_status(),
        CacheCoverageStatus::Hits {
            partial: true,
            has_writes: false
        }
    );

    server.join().unwrap();
    drop(polisher);
    drop(recorder);
    crate::fs_ops::remove_dir_all(directory).unwrap();
}
