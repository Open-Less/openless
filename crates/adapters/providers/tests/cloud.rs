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
    let cases: [Case; 3] = [
        ("xiaomi-mimo-asr", ProviderRole::Asr, answer, |s| {
            assert!(
                s.starts_with("POST /v1/chat/completions ")
                    && s.contains("data:audio/wav;base64,")
                    && s.contains("mimo-v2.5-asr")
            )
        }),
        ("custom", ProviderRole::Omni, answer, |s| {
            assert!(s.contains("input_audio") && s.contains("Transcribe"))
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
