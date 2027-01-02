use openless_adapter_providers::{Cloud, WebSearch};
use openless_assist_contract::SearchProvider;
use openless_credentials_contract::*;
use openless_providers_contract::*;
use openless_values::NormalizedPcm;
use std::{
    future::poll_fn,
    io::{Read, Write},
    net::TcpListener,
    sync::{Arc, Mutex},
    thread,
    time::Duration,
};

#[derive(Default)]
struct Vault(Mutex<Vec<CredentialRef>>);
impl CredentialVault for Vault {
    fn belongs_to(&self, purpose: SecretPurpose, reference: &CredentialRef) -> bool {
        purpose == SecretPurpose::SearchProvider
            && reference.slot() == "isolated.vault.v1/web.search"
    }
    fn store(&self, _: SecretPurpose, _: ProtectedInput) -> VaultResult<'_, CredentialRef> {
        unreachable!()
    }
    fn remove(&self, _: CredentialRef) -> VaultResult<'_, ()> {
        unreachable!()
    }
    fn resolve(&self, key: CredentialRef) -> VaultResult<'_, ProtectedValue> {
        self.0.lock().unwrap().push(key);
        Box::pin(async { Ok(ProtectedValue(b"fixture".to_vec().into_boxed_slice())) })
    }
}
fn connection(endpoint: &str) -> ProviderConnection {
    ProviderConnection {
        role: ProviderRole::LanguageModel,
        channel: CloudChannel {
            advanced: Default::default(),
            service: ServiceId("custom".into()),
            endpoint: Some(endpoint.into()),
            model: Some(ProviderModelId("demo".into())),
            credential: Some(CredentialRef("selected".into())),
        },
    }
}

// Each fixture serves a single loopback request and checks its wire behavior.
fn serve(status: u16, body: &'static str, check: fn(&str)) -> (String, thread::JoinHandle<()>) {
    let listener = TcpListener::bind("127.0.0.1:0").unwrap();
    let base = format!("http://{}/v1", listener.local_addr().unwrap());
    let server = thread::spawn(move || {
        let (mut socket, _) = listener.accept().unwrap();
        socket
            .set_read_timeout(Some(Duration::from_secs(5)))
            .unwrap();
        let mut data = Vec::new();
        loop {
            let mut bytes = [0; 4096];
            let n = socket.read(&mut bytes).unwrap();
            assert!(n > 0);
            data.extend_from_slice(&bytes[..n]);
            if let Some(end) = data.windows(4).position(|p| p == b"\r\n\r\n") {
                let header = String::from_utf8_lossy(&data[..end]).to_ascii_lowercase();
                let len = header
                    .lines()
                    .find_map(|s| s.strip_prefix("content-length: "))
                    .unwrap_or("0")
                    .parse::<usize>()
                    .unwrap();
                if data.len() >= end + 4 + len {
                    break;
                }
            }
        }
        check(&String::from_utf8_lossy(&data));
        write!(socket,"HTTP/1.1 {status} Response\r\nContent-Length: {}\r\nConnection: close\r\nRetry-After: 4\r\n\r\n{body}",body.len()).unwrap();
    });
    (base, server)
}

#[tokio::test]
async fn cloud_checks_targets_before_secrets_and_maps_probe_results() {
    let vault = Arc::new(Vault::default());
    let cloud = Cloud::new(vault.clone()).unwrap();
    assert_eq!(
        cloud.probe(connection("http://external.example")).await,
        Err(ProviderError::InvalidConfiguration)
    );
    assert!(vault.0.lock().unwrap().is_empty());
    let (base, t) = serve(429, r#"{"error":{"message":"retry"}}"#, |s| {
        assert!(s.to_lowercase().contains("authorization: bearer fixture"))
    });
    assert_eq!(
        cloud.probe(connection(&base)).await,
        Err(ProviderError::RateLimited {
            retry_after: Some(Duration::from_secs(4))
        })
    );
    t.join().unwrap();
    let (base, t) = serve(200, r#"{"data":[{"id":"voice"}]}"#, |s| {
        assert!(s.starts_with("GET /v1/models "))
    });
    let list = cloud.list_models(connection(&base)).await.unwrap();
    t.join().unwrap();
    assert_eq!(list[0].id, ProviderModelId("voice".into()));
    assert_eq!(
        *vault.0.lock().unwrap(),
        vec![CredentialRef("selected".into()); 2]
    );
}

#[tokio::test]
async fn chat_stream_replaces_provisional_text_then_reports_usage() {
    let cloud = Cloud::new(Arc::new(Vault::default())).unwrap();
    let (base, t) = serve(
        200,
        "data: {\"choices\":[{\"delta\":{\"content\":\"A\"}}]}\n\ndata: {\"choices\":[{\"delta\":{\"content\":\"B\"},\"finish_reason\":\"stop\"}]}\n\ndata: {\"usage\":{\"prompt_tokens\":5,\"completion_tokens\":2}}\n\ndata: [DONE]\n\n",
        |s| {
            assert!(s.starts_with("POST /v1/chat/completions "));
            assert!(s.contains("hello"));
        },
    );
    let mut stream = cloud
        .start(ProviderRequest {
            connection: connection(&base),
            work: ProviderWork::Generate {
                messages: vec![ProviderMessage {
                    role: MessageRole::User,
                    content: vec![ProviderContent::Text("hello".into())],
                }],
                output_language: None,
            },
        })
        .await
        .unwrap();
    let mut updates = vec![];
    let mut usage = None;
    while let Some(event) = poll_fn(|cx| stream.as_mut().poll_next(cx)).await {
        match event.unwrap() {
            ProviderEvent::Text(update) => updates.push(update),
            ProviderEvent::Usage(u) => usage = Some(u),
            _ => panic!(),
        }
    }
    t.join().unwrap();
    assert_eq!(updates.first().unwrap().status, TextStatus::Provisional);
    assert_eq!(updates.last().unwrap().text, "AB");
    assert_eq!(updates.last().unwrap().status, TextStatus::Final);
    assert_eq!(usage.unwrap().output_tokens, Some(2));
}
#[tokio::test]
async fn speech_upload_and_search_preserve_input() {
    let cloud = Cloud::new(Arc::new(Vault::default())).unwrap();
    let (base, t) = serve(200, r#"{"text":"dictation"}"#, |s| {
        assert!(s.starts_with("POST /v1/audio/transcriptions "));
        assert!(s.contains("RIFF") && s.contains("WAVE") && s.contains("vocab"));
    });
    let mut c = connection(&base);
    c.role = ProviderRole::Asr;
    c.channel.service = ServiceId("openai-compatible".into());
    let mut stream = cloud
        .start(ProviderRequest {
            connection: c,
            work: ProviderWork::Recognize(RecognitionRequest {
                audio: RecognitionAudio::Complete(NormalizedPcm(vec![100; 160])),
                language: None,
                vocabulary: vec!["vocab".into()],
            }),
        })
        .await
        .unwrap();
    assert!(
        matches!(poll_fn(|cx|stream.as_mut().poll_next(cx)).await,Some(Ok(ProviderEvent::Text(t))) if t.text=="dictation"&&t.status==TextStatus::Final)
    );
    t.join().unwrap();
    let (base, t) = serve(
        200,
        r#"{"results":[{"url":"https://example.org","title":"Example","content":"Found"}]}"#,
        |s| assert!(s.contains("q=A%26B")),
    );
    let hits = WebSearch::new(base)
        .unwrap()
        .search("A&B".into())
        .await
        .unwrap();
    t.join().unwrap();
    assert_eq!(hits[0].excerpt, "Found");
}

#[tokio::test]
async fn unfinished_output_is_not_committed_and_structured_200_errors_are_terminal() {
    let cloud = Cloud::new(Arc::new(Vault::default())).unwrap();
    for (body, expected) in [
        (
            "data: {\"choices\":[{\"delta\":{\"content\":\"partial\"}}]}\n\n",
            ProviderError::InvalidResponse,
        ),
        (
            r#"{"error":{"code":"insufficient_quota"}}"#,
            ProviderError::QuotaExceeded,
        ),
        (
            r#"{"code":"ServiceNotActivated","message":"activate this service"}"#,
            ProviderError::ServiceNotActivated,
        ),
    ] {
        let (base, t) = serve(200, body, |_| {});
        let mut stream = cloud
            .start(ProviderRequest {
                connection: connection(&base),
                work: ProviderWork::Generate {
                    messages: vec![ProviderMessage {
                        role: MessageRole::User,
                        content: vec![ProviderContent::Text("hello".into())],
                    }],
                    output_language: None,
                },
            })
            .await
            .unwrap();
        let mut failures = Vec::new();
        while let Some(event) = poll_fn(|cx| stream.as_mut().poll_next(cx)).await {
            match event {
                Err(err) => failures.push(err),
                Ok(ProviderEvent::Text(update)) => {
                    assert_eq!(update.status, TextStatus::Provisional)
                }
                _ => panic!(),
            }
        }
        t.join().unwrap();
        assert_eq!(failures, [expected]);
    }
}

#[tokio::test]
async fn audio_chat_and_deepseek_use_their_native_request_shapes() {
    let cloud = Cloud::new(Arc::new(Vault::default())).unwrap();
    type Case = (&'static str, ProviderRole, &'static str, fn(&str));
    let answer = r#"{"choices":[{"message":{"content":"heard"},"finish_reason":"stop"}]}"#;
    let cases: [Case; 4] = [
        ("xiaomi-mimo-asr", ProviderRole::Asr, answer, |s| {
            assert!(
                s.starts_with("POST /v1/chat/completions ")
                    && s.contains("data:audio/wav;base64,")
                    && s.contains("mimo-v2.5-asr")
            )
        }),
        ("custom", ProviderRole::Omni, answer, |s| {
            assert!(s.contains("input_audio") && s.contains("Transcribe"));
            assert!(!s.contains("data:;base64,"));
        }),
        ("dashscope-omni", ProviderRole::Omni, answer, |s| {
            use base64::{Engine, engine::general_purpose::STANDARD};
            let payload: serde_json::Value =
                serde_json::from_str(s.split_once("\r\n\r\n").unwrap().1).unwrap();
            assert_eq!(payload["modalities"], serde_json::json!(["text"]));
            let data = payload["messages"][0]["content"][1]["input_audio"]["data"]
                .as_str()
                .unwrap();
            let bytes = STANDARD
                .decode(data.strip_prefix("data:;base64,").unwrap())
                .unwrap();
            assert_eq!(&bytes[..4], b"RIFF");
        }),
        ("deepseek", ProviderRole::Asr, r#"{"text":"heard"}"#, |s| {
            assert!(
                s.starts_with("POST /v1/tools/asr ")
                    && s.contains("RIFF")
                    && !s.contains("name=\"model\"")
            )
        }),
    ];
    for (service, role, body, check) in cases {
        let (base, t) = serve(200, body, check);
        let mut c = connection(&base);
        c.channel.service = ServiceId(service.into());
        c.role = role;
        if role == ProviderRole::Asr {
            c.channel.model = None;
        }
        let mut events = cloud
            .start(ProviderRequest {
                connection: c,
                work: ProviderWork::Recognize(RecognitionRequest {
                    audio: RecognitionAudio::Complete(NormalizedPcm(vec![1; 160])),
                    language: None,
                    vocabulary: vec![],
                }),
            })
            .await
            .unwrap();
        assert!(
            matches!(poll_fn(|cx|events.as_mut().poll_next(cx)).await,Some(Ok(ProviderEvent::Text(t))) if t.status==TextStatus::Final&&t.text=="heard")
        );
        t.join().unwrap();
    }
}

#[tokio::test]
async fn invalid_suite_voice_and_oversized_requests_never_resolve_the_key() {
    let vault = Arc::new(Vault::default());
    let cloud = Cloud::new(vault.clone()).unwrap();
    for (text, voice) in [("hello".into(), "unknown"), ("声".repeat(5001), "stella")] {
        let mut c = connection("https://api.deepseek.com/v1");
        c.role = ProviderRole::DeepSeekUnified;
        c.channel.service = ServiceId("deepseek".into());
        let start = cloud
            .start(ProviderRequest {
                connection: c,
                work: ProviderWork::Synthesize {
                    text,
                    voice: Some(voice.into()),
                    language: None,
                },
            })
            .await;
        assert!(matches!(start, Err(ProviderError::InvalidConfiguration)));
    }
    assert!(vault.0.lock().unwrap().is_empty());
}

#[tokio::test]
async fn bailian_qwen_batch_accepts_its_native_audio_envelope() {
    let cloud = Cloud::new(Arc::new(Vault::default())).unwrap();
    let (base, t) = serve(
        200,
        r#"{"output":{"choices":[{"message":{"content":[{"text":"Qwen transcript"}]}}]}}"#,
        |s| {
            assert!(s.starts_with("POST /v1 "));
            let data: serde_json::Value =
                serde_json::from_str(s.split_once("\r\n\r\n").unwrap().1).unwrap();
            assert!(
                data["input"]["messages"][0]["content"][0]["audio"]
                    .as_str()
                    .unwrap()
                    .starts_with("data:audio/wav;base64,")
            );
        },
    );
    let mut c = connection(&base);
    c.role = ProviderRole::Asr;
    c.channel.service = ServiceId("bailian".into());
    c.channel.model = Some(ProviderModelId("qwen3-asr-flash".into()));
    let mut response = cloud
        .start(ProviderRequest {
            connection: c,
            work: ProviderWork::Recognize(RecognitionRequest {
                audio: RecognitionAudio::Complete(NormalizedPcm(vec![2; 320])),
                language: None,
                vocabulary: vec![],
            }),
        })
        .await
        .unwrap();
    assert!(
        matches!(poll_fn(|cx|response.as_mut().poll_next(cx)).await,Some(Ok(ProviderEvent::Text(t))) if t.text=="Qwen transcript")
    );
    t.join().unwrap();
}

#[tokio::test]
async fn native_responses_and_messages_stream_complete_content_and_usage() {
    let cloud = Cloud::new(Arc::new(Vault::default())).unwrap();
    for service in ["custom_messages", "custom_responses"] {
        let (endpoint, server) = if service == "custom_messages" {
            serve(
                200,
                concat!(
                    "event: message_start\ndata: {\"type\":\"message_start\",\"message\":{\"usage\":{\"input_tokens\":11}}}\n\n",
                    "event: content_block_delta\ndata: {\"type\":\"content_block_delta\",\"delta\":{\"type\":\"text_delta\",\"text\":\"Hi\"}}\n\n",
                    "event: message_delta\ndata: {\"type\":\"message_delta\",\"usage\":{\"output_tokens\":4},\"delta\":{\"stop_reason\":\"end_turn\"}}\n\n",
                    "event: message_stop\ndata: {\"type\":\"message_stop\"}\n\n"
                ),
                |raw| {
                    assert!(raw.starts_with("POST /v1/messages "));
                    assert!(raw.contains("x-api-key: fixture") && !raw.contains("authorization:"));
                    assert!(raw.contains("anthropic-version: 2023-06-01"));
                    let body: serde_json::Value =
                        serde_json::from_str(raw.split_once("\r\n\r\n").unwrap().1).unwrap();
                    assert!(body["system"].as_str().unwrap().contains("answer"));
                    assert_eq!(body["messages"][0]["role"], "user");
                    assert!(body["max_tokens"].as_u64().unwrap() > 0);
                },
            )
        } else {
            serve(
                200,
                concat!(
                    "data: {\"type\":\"response.output_text.delta\",\"delta\":\"Hi\"}\n\n",
                    "data: {\"type\":\"response.completed\",\"response\":{\"status\":\"completed\",\"usage\":{\"input_tokens\":11,\"output_tokens\":4}}}\n\n"
                ),
                |raw| {
                    assert!(raw.starts_with("POST /v1/responses "));
                    assert!(raw.contains("authorization: Bearer fixture"));
                    let body: serde_json::Value =
                        serde_json::from_str(raw.split_once("\r\n\r\n").unwrap().1).unwrap();
                    assert_eq!(body["store"], false);
                    assert_eq!(body["input"][1]["role"], "user");
                    assert_eq!(body["input"][1]["content"][0]["text"], "hello");
                },
            )
        };
        let mut channel = connection(&endpoint);
        channel.channel.service = ServiceId(service.into());
        let work = ProviderWork::Generate {
            messages: vec![
                ProviderMessage {
                    role: MessageRole::System,
                    content: vec![ProviderContent::Text("answer".into())],
                },
                ProviderMessage {
                    role: MessageRole::User,
                    content: vec![ProviderContent::Text("hello".into())],
                },
            ],
            output_language: None,
        };
        let mut stream = cloud
            .start(ProviderRequest {
                connection: channel,
                work,
            })
            .await
            .unwrap();
        let mut text = vec![];
        let mut tokens = None;
        while let Some(event) = poll_fn(|cx| stream.as_mut().poll_next(cx)).await {
            match event.unwrap() {
                ProviderEvent::Text(update) => text.push((update.status, update.text)),
                ProviderEvent::Usage(usage) => {
                    tokens = Some((usage.input_tokens, usage.output_tokens))
                }
                _ => panic!("unexpected audio"),
            }
        }
        server.join().unwrap();
        assert_eq!(
            text,
            [
                (TextStatus::Provisional, "Hi".into()),
                (TextStatus::Final, "Hi".into())
            ]
        );
        assert_eq!(tokens, Some((Some(11), Some(4))));
    }
}

async fn request_usage(connection: ProviderConnection) -> ProviderUsage {
    let mut stream = Cloud::new(Arc::new(Vault::default()))
        .unwrap()
        .start(ProviderRequest {
            connection,
            work: ProviderWork::Generate {
                messages: vec![ProviderMessage {
                    role: MessageRole::User,
                    content: vec![ProviderContent::Text("hello".into())],
                }],
                output_language: None,
            },
        })
        .await
        .unwrap();
    while let Some(event) = poll_fn(|cx| stream.as_mut().poll_next(cx)).await {
        if let ProviderEvent::Usage(usage) = event.unwrap() {
            return usage;
        }
    }
    panic!("no usage event");
}
#[tokio::test]
async fn advanced_messages_use_the_edited_format_and_keep_separate_cache_counts() {
    let (url, server) = serve(
        200,
        r#"{"type":"message","content":[{"type":"text","text":"hello"}],"stop_reason":"end_turn","usage":{"input_tokens":11,"output_tokens":4,"cache_read_input_tokens":7,"cache_creation_input_tokens":13}}"#,
        |raw| {
            assert!(raw.starts_with("POST /v1/messages "));
            assert!(raw.contains("x-api-key: fixture") && !raw.contains("authorization:"));
            assert!(raw.contains("x-workspace: locale"));
            let body: serde_json::Value =
                serde_json::from_str(raw.split_once("\r\n\r\n").unwrap().1).unwrap();
            assert_eq!(body["max_tokens"], 8192);
            assert_eq!(
                body["thinking"],
                serde_json::json!({"type":"enabled","budget_tokens":2048})
            );
        },
    );
    let mut c = connection(&url);
    c.channel.advanced = ProviderOptions {
        format: RequestFormat::Messages,
        thinking: Thinking::Budget(2048),
        max_tokens: Some(8192),
        headers: vec![("X-Workspace".into(), "locale".into())],
        ..Default::default()
    };
    let usage = request_usage(c).await;
    server.join().unwrap();
    assert_eq!(
        (
            usage.input_tokens,
            usage.cached_input_tokens,
            usage.cache_write_tokens
        ),
        (Some(31), Some(7), Some(13))
    );
}

#[tokio::test]
async fn advanced_responses_and_chat_preserve_tier_effort_and_report_cache_hits() {
    let (url, server) = serve(
        200,
        r#"{"type":"response","status":"completed","output":[{"content":[{"type":"output_text","text":"ok"}]}],"usage":{"input_tokens":50,"input_tokens_details":{"cached_tokens":21}}}"#,
        |raw| {
            assert!(raw.starts_with("POST /v1/responses "));
            let body: serde_json::Value =
                serde_json::from_str(raw.split_once("\r\n\r\n").unwrap().1).unwrap();
            assert_eq!(body["service_tier"], "priority");
            assert_eq!(body["reasoning"]["effort"], "medium");
            assert_eq!(body["max_output_tokens"], 1234);
        },
    );
    let mut c = connection(&url);
    c.channel.service = ServiceId("openai".into());
    c.channel.advanced = ProviderOptions {
        format: RequestFormat::Responses,
        tier: ServiceTier::Priority,
        thinking: Thinking::Medium,
        max_tokens: Some(1234),
        ..Default::default()
    };
    let usage = request_usage(c).await;
    server.join().unwrap();
    assert_eq!(
        (usage.input_tokens, usage.cached_input_tokens),
        (Some(50), Some(21))
    );
    let (url, server) = serve(
        200,
        r#"{"choices":[{"message":{"content":"ok"}}],"usage":{"prompt_tokens":30,"prompt_tokens_details":{"cached_tokens":4},"completion_tokens":3}}"#,
        |raw| {
            let body: serde_json::Value =
                serde_json::from_str(raw.split_once("\r\n\r\n").unwrap().1).unwrap();
            assert_eq!(body["temperature"], 0.25);
            assert_eq!(body["service_tier"], "fast");
            assert_eq!(body["reasoning_effort"], "low");
        },
    );
    let mut c = connection(&url);
    c.channel.service = ServiceId("ark".into());
    c.channel.advanced = ProviderOptions {
        tier: ServiceTier::Fast,
        temperature: Some("0.25".into()),
        thinking: Thinking::Low,
        ..Default::default()
    };
    let usage = request_usage(c).await;
    server.join().unwrap();
    assert_eq!(
        (
            usage.input_tokens,
            usage.cached_input_tokens,
            usage.cache_write_tokens
        ),
        (Some(30), Some(4), None)
    );
}

#[tokio::test]
async fn protected_headers_and_malformed_options_are_rejected_before_credential_access() {
    let vault = Arc::new(Vault::default());
    let cloud = Cloud::new(vault.clone()).unwrap();
    for (name, value) in [
        ("authorization", "other"),
        ("X-API-Key", "other"),
        ("X-Works", "bad\r\nwords"),
        ("Host", "bad.test"),
    ] {
        let mut c = connection("http://127.0.0.1:1/v1");
        c.channel.advanced.headers.push((name.into(), value.into()));
        assert_eq!(
            cloud.probe(c).await,
            Err(ProviderError::InvalidConfiguration)
        );
    }
    let mut c = connection("http://127.0.0.1:1/v1");
    c.channel.advanced = ProviderOptions {
        format: RequestFormat::Messages,
        max_tokens: Some(2048),
        thinking: Thinking::Budget(2048),
        ..Default::default()
    };
    assert_eq!(
        cloud.probe(c).await,
        Err(ProviderError::InvalidConfiguration)
    );
    for thinking in [Thinking::Low, Thinking::Medium, Thinking::High] {
        let mut c = connection("http://127.0.0.1:1/v1");
        c.channel.service = ServiceId("custom_messages".into());
        c.channel.advanced.thinking = thinking;
        assert_eq!(
            cloud.probe(c).await,
            Err(ProviderError::InvalidConfiguration)
        );
    }
    assert!(vault.0.lock().unwrap().is_empty());
}

#[tokio::test]
async fn edited_asr_options_reach_native_uploads() {
    let cloud = Cloud::new(Arc::new(Vault::default())).unwrap();
    let (url, server) = serve(200, r#"{"text":"ok"}"#, |raw| {
        assert!(raw.contains("name=\"response_format\"\r\n\r\nverbose_json"));
    });
    let mut c = connection(&url);
    c.role = ProviderRole::Asr;
    c.channel.service = ServiceId("openai-compatible".into());
    c.channel.advanced.verbose_json = true;
    cloud.probe(c).await.unwrap();
    server.join().unwrap();
    let (url, server) = serve(200, r#"{"text":"ok"}"#, |raw| {
        let body: serde_json::Value =
            serde_json::from_str(raw.split_once("\r\n\r\n").unwrap().1).unwrap();
        assert_eq!(body["enable_itn"], false);
    });
    let mut c = connection(&url);
    c.role = ProviderRole::Asr;
    c.channel.service = ServiceId("zenmux".into());
    c.channel.advanced.enable_itn = Some(false);
    cloud.probe(c).await.unwrap();
    server.join().unwrap();
}

#[tokio::test]
async fn configured_search_honors_privacy_mode_protocol_and_service_specific_credentials() {
    use openless_assist_contract::{SearchService, SearchSettings};
    let vault = Arc::new(Vault::default());
    let search = WebSearch::with_vault(vault.clone()).unwrap();
    let account = CredentialRef("isolated.vault.v1/web.search".into());
    let settings = |service, endpoint, credential| SearchSettings {
        service,
        endpoint,
        credential,
    };
    assert!(
        search
            .search_with(settings(SearchService::Off, None, None), "query".into())
            .await
            .unwrap()
            .is_empty()
    );
    assert!(
        search
            .search_with(
                settings(
                    SearchService::Tavily,
                    Some("http://wrong.test".into()),
                    Some(account.clone())
                ),
                "query".into()
            )
            .await
            .is_err()
    );
    assert!(
        search
            .search_with(
                settings(
                    SearchService::Brave,
                    None,
                    Some(CredentialRef("isolated.vault.v1/sync.account".into()))
                ),
                "query".into()
            )
            .await
            .is_err()
    );
    assert!(vault.0.lock().unwrap().is_empty());
    let (url, server) = serve(
        200,
        r#"{"results":[{"url":"https://example.org","title":"A","content":"Found"},{"url":"javascript:alert()","title":"unsafe"}]}"#,
        |raw| {
            assert!(raw.contains("authorization: Bearer fixture") && raw.starts_with("POST /v1 "));
            assert!(!raw.split_once("\r\n\r\n").unwrap().1.contains("fixture"));
            assert!(raw.contains("\"query\":\"a & b\""));
        },
    );
    let hits = search
        .search_with(
            settings(SearchService::Tavily, Some(url), Some(account.clone())),
            "a & b".into(),
        )
        .await
        .unwrap();
    server.join().unwrap();
    assert_eq!(hits.len(), 1);
    assert_eq!(hits[0].excerpt, "Found");
    let (url, server) = serve(
        200,
        r#"{"web":{"results":[{"url":"https://example.org","title":"B","description":"hit"}]}}"#,
        |raw| {
            assert!(
                raw.starts_with("GET /v1?q=words&count=5 ")
                    && raw.contains("x-subscription-token: fixture")
            );
            assert!(!raw.contains("authorization:"));
        },
    );
    assert_eq!(
        search
            .search_with(
                settings(SearchService::Brave, Some(url), Some(account)),
                "words".into()
            )
            .await
            .unwrap()[0]
            .excerpt,
        "hit"
    );
    server.join().unwrap();
    let (url, server) = serve(
        200,
        r#"<?xml version="1.0"?><rss><channel><item><title>A &amp; B</title><link>https://example.org/</link><description>found</description></item></channel></rss>"#,
        |raw| {
            assert!(raw.contains("q=test&format=rss") && !raw.contains("fixture"));
        },
    );
    assert_eq!(
        search
            .search_with(
                settings(SearchService::Bing, Some(url), None),
                "test".into()
            )
            .await
            .unwrap()[0]
            .title,
        "A & B"
    );
    server.join().unwrap();
    assert_eq!(vault.0.lock().unwrap().len(), 2);
}

#[tokio::test]
async fn dashscope_file_mode_uses_temporary_private_upload_and_binds_the_returned_task() {
    use serde_json::json;
    let listener = TcpListener::bind("127.0.0.1:0").unwrap();
    let origin = format!("http://{}", listener.local_addr().unwrap());
    let endpoint = format!("{origin}/api/v1/services/audio/asr/transcription");
    let server = thread::spawn(move || {
        for i in 0..5 {
            let (mut stream, _) = listener.accept().unwrap();
            stream
                .set_read_timeout(Some(Duration::from_secs(4)))
                .unwrap();
            let mut request = Vec::new();
            loop {
                let mut chunk = [0u8; 8192];
                let len = stream.read(&mut chunk).unwrap();
                assert!(len > 0);
                request.extend_from_slice(&chunk[..len]);
                let Some(end) = request.windows(4).position(|p| p == b"\r\n\r\n") else {
                    continue;
                };
                let headers = String::from_utf8_lossy(&request[..end]).to_ascii_lowercase();
                let content = headers
                    .lines()
                    .find_map(|l| l.strip_prefix("content-length: "))
                    .unwrap_or("0")
                    .parse::<usize>()
                    .unwrap();
                if request.len() >= end + 4 + content {
                    break;
                }
            }
            let raw = String::from_utf8_lossy(&request);
            assert_eq!(
                raw.contains("authorization: Bearer fixture"),
                matches!(i, 0 | 2 | 3)
            );
            let response=match i {
                0=>{
                    assert!(raw.starts_with("GET /api/v1/uploads?action=getPolicy&model=paraformer-v2 "));
                    json!({"data":{"upload_host":format!("{origin}/upload"),"upload_dir":"isolated","oss_access_key_id":"id","signature":"signature","policy":"policy","x_oss_object_acl":"private","x_oss_forbid_overwrite":"true"}})
                }
                1=>{
                    assert!(raw.starts_with("POST /upload ")&&raw.contains("private")&&raw.contains("RIFF")&&raw.contains("name=\"Signature\""));
                    json!({})
                }
                2=>{
                    assert!(raw.starts_with("POST /api/v1/services/audio/asr/transcription ")&&raw.contains("x-dashscope-async: enable"));
                    assert!(raw.contains("x-dashscope-ossresourceresolve: enable")&&raw.contains("oss://isolated/")&&raw.contains("vocab-1"));
                    json!({"output":{"task_id":"abc","task_status":"PENDING"}})
                }
                3=>{
                    assert!(raw.starts_with("GET /api/v1/tasks/abc "));
                    json!({"output":{"task_id":"abc","task_status":"SUCCEEDED","results":[{"subtask_status":"SUCCEEDED","transcription_url":format!("{origin}/result?expires=1")}]}})
                }
                _=>{
                    assert!(raw.starts_with("GET /result?expires=1 "));
                    json!({"transcripts":[{"text":"private test recording"}]})
                }
            }.to_string();
            write!(
                stream,
                "HTTP/1.1 200 OK\r\nContent-Length: {}\r\nConnection: close\r\n\r\n{}",
                response.len(),
                response
            )
            .unwrap();
        }
    });
    let mut c = connection(&endpoint);
    c.role = ProviderRole::Asr;
    c.channel.service = ServiceId("bailian".into());
    c.channel.model = Some(ProviderModelId("paraformer-v2".into()));
    c.channel.advanced.bailian_protocol = BailianProtocol::AsyncTranscription;
    c.channel.advanced.vocabulary_id = Some("vocab-1".into());
    let request = ProviderRequest {
        connection: c,
        work: ProviderWork::Recognize(RecognitionRequest {
            audio: RecognitionAudio::Complete(NormalizedPcm(vec![1; 160])),
            language: None,
            vocabulary: vec![],
        }),
    };
    let mut stream = Cloud::new(Arc::new(Vault::default()))
        .unwrap()
        .start(request)
        .await
        .unwrap();
    assert!(
        matches!(poll_fn(|cx|stream.as_mut().poll_next(cx)).await,Some(Ok(ProviderEvent::Text(t)))if t.status==TextStatus::Final&&t.text=="private test recording")
    );
    server.join().unwrap();
}

#[tokio::test]
async fn truncation_preserves_visible_output_but_does_not_commit_filtered_or_empty_text() {
    let cloud = Cloud::new(Arc::new(Vault::default())).unwrap();
    for (service, body, expected) in [
        (
            "custom",
            r#"data: {"choices":[{"delta":{"content":"Hi"},"finish_reason":"length"}]}"#,
            Some("Hi"),
        ),
        (
            "custom_messages",
            concat!(
                "data: {\"type\":\"content_block_delta\",\"delta\":{\"type\":\"text_delta\",\"text\":\"Hi\"}}\n",
                "data: {\"type\":\"message_delta\",\"delta\":{\"stop_reason\":\"max_tokens\"}}\n",
                "data: {\"type\":\"message_stop\"}\n",
            ),
            Some("Hi"),
        ),
        (
            "custom_responses",
            concat!(
                "data: {\"type\":\"response.output_text.delta\",\"delta\":\"Hi\"}\n",
                "data: {\"type\":\"response.incomplete\",\"response\":{\"status\":\"incomplete\",\"incomplete_details\":{\"reason\":\"max_output_tokens\"}}}\n",
            ),
            Some("Hi"),
        ),
        (
            "custom_responses",
            r#"{"status":"incomplete","output":[{"content":[{"type":"output_text","text":"Hi"}]}],"incomplete_details":{"reason":"max_output_tokens"}}"#,
            Some("Hi"),
        ),
        (
            "custom_responses",
            r#"{"status":"incomplete","output":[{"content":[{"type":"output_text","text":"Hi"}]}],"incomplete_details":{"reason":"content_filter"}}"#,
            None,
        ),
        (
            "custom",
            r#"{"choices":[{"message":{"content":""},"finish_reason":"length"}]}"#,
            None,
        ),
    ] {
        let (url, server) = serve(200, body, |_| {});
        let mut c = connection(&url);
        c.channel.service = ServiceId(service.into());
        let mut stream = cloud
            .start(ProviderRequest {
                connection: c,
                work: ProviderWork::Generate {
                    messages: vec![ProviderMessage {
                        role: MessageRole::User,
                        content: vec![ProviderContent::Text("hello".into())],
                    }],
                    output_language: None,
                },
            })
            .await
            .unwrap();
        let mut finals = Vec::new();
        let mut error = None;
        while let Some(event) = poll_fn(|cx| stream.as_mut().poll_next(cx)).await {
            match event {
                Ok(ProviderEvent::Text(t)) if t.status == TextStatus::Final => finals.push(t.text),
                Err(e) => error = Some(e),
                _ => (),
            }
        }
        server.join().unwrap();
        assert_eq!(
            error,
            expected.is_none().then_some(ProviderError::InvalidResponse),
            "{service}"
        );
        assert_eq!(finals, expected.into_iter().collect::<Vec<_>>());
    }
}

#[tokio::test]
async fn silence_is_accepted_only_for_recognized_probe_responses() {
    let cloud = Cloud::new(Arc::new(Vault::default())).unwrap();
    for (service, status, body, expected) in [
        (
            "stepfun",
            400,
            r#"{"error":{"message":"No speech detected"}}"#,
            Ok(()),
        ),
        (
            "stepfun",
            400,
            r#"{"error":{"message":"Invalid model"}}"#,
            Err(ProviderError::InvalidConfiguration),
        ),
        (
            "stepfun",
            401,
            r#"{"error":{"message":"No speech detected"}}"#,
            Err(ProviderError::Authentication),
        ),
        (
            "whisper",
            400,
            r#"{"error":{"message":"No speech detected"}}"#,
            Err(ProviderError::InvalidConfiguration),
        ),
        ("whisper", 200, r#"{"text":""}"#, Ok(())),
        ("whisper", 200, r#"{"segments":[]}"#, Ok(())),
        (
            "whisper",
            200,
            r#"{"unrelated":true}"#,
            Err(ProviderError::InvalidResponse),
        ),
    ] {
        let (url, server) = serve(status, body, |_| {});
        let mut c = connection(&url);
        c.role = ProviderRole::Asr;
        c.channel.service = ServiceId(service.into());
        assert_eq!(cloud.probe(c).await, expected, "{service} {status}");
        server.join().unwrap();
    }
}
