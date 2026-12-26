use crate::cloud_providers::tests::IgnoreTextStreamSink;

#[tokio::test]
async fn qwen_realtime_auxiliary_text_uses_the_configured_text_polisher() {
    use super::*;
    for provider in [
        crate::provider_rules::DASHSCOPE_REALTIME_OMNI_PROVIDER_ID,
        crate::provider_rules::DASHSCOPE_REALTIME_LEGACY_OMNI_PROVIDER_ID,
    ] {
        let traditional = Arc::new(crate::testing::FixtureTextPolisher::successful(
            "edited text",
        ));
        let polisher = SharedAuxiliaryTextPolisher::new(
            Arc::new(crate::InMemoryCredentialStore::default()),
            traditional.clone(),
        );
        let mut context = DictationContext {
            pipeline_mode: crate::shared_types::PipelineMode::Multimodal,
            ..Default::default()
        };
        context.omni.provider_type = provider.into();
        let output = polisher
            .polish(
                SessionId::new(),
                Arc::new(context),
                "selected text".into(),
                Arc::new(IgnoreTextStreamSink),
            )
            .await
            .unwrap();
        assert_eq!(output.text, "edited text");
        assert_eq!(traditional.inputs(), vec!["selected text"]);
    }
}

#[test]
fn native_search_is_exclusive_to_the_deepseek_pipeline() {
    use super::*;
    use crate::shared_types::PipelineMode;
    let config = crate::polish::OpenAICompatibleConfig::new(
        "deepseek",
        "DeepSeek",
        crate::deepseek_suite::ENDPOINT,
        "key",
        crate::deepseek_suite::MODEL,
    );
    let mut provider = CloudPolisherProvider::OpenAi(crate::polish::ActiveLLMProvider::OpenAI(
        crate::polish::OpenAICompatibleLLMProvider::new(config),
    ));
    assert!(!configure_qa_search(
        &mut provider,
        PipelineMode::Traditional
    ));
    assert!(!configure_qa_search(
        &mut provider,
        PipelineMode::Multimodal
    ));
    assert!(configure_qa_search(&mut provider, PipelineMode::Deepseek));
    assert!(!configure_qa_search(
        &mut provider,
        PipelineMode::Traditional
    ));
    let search = crate::web_search::WebSearchConfig::default();
    assert!(crate::web_search::backend_prompt(&search, false).contains("FreeSerp"));
    assert!(crate::web_search::backend_prompt(&search, true).contains("DeepSeek 原生"));
}

#[tokio::test]
async fn qa_search_cancels_while_waiting_for_a_response() {
    use super::*;
    use tokio::io::AsyncReadExt;
    let listener = tokio::net::TcpListener::bind("127.0.0.1:0").await.unwrap();
    let config = crate::web_search::WebSearchConfig {
        provider: crate::web_search::SearchProvider::Searxng,
        endpoint: format!("http://{}/search", listener.local_addr().unwrap()),
        ..Default::default()
    };
    let cancelled = Arc::new(AtomicBool::new(false));
    let signal = Arc::clone(&cancelled);
    let server = tokio::spawn(async move {
        let (mut socket, _) = listener.accept().await.unwrap();
        let mut bytes = [0; 4096];
        assert!(socket.read(&mut bytes).await.unwrap() > 0);
        signal.store(true, Ordering::Release);
        loop {
            if socket.read(&mut bytes).await.unwrap_or(0) == 0 {
                break;
            }
        }
    });
    let error = tokio::time::timeout(
        Duration::from_secs(3),
        qa_search_context(&config, "weather", || cancelled.load(Ordering::Acquire)),
    )
    .await
    .expect("cancellation must not wait for the 15-second search timeout")
    .unwrap_err();
    assert_eq!(error.code, BackendErrorCode::Cancelled);
    server.abort();
}

#[tokio::test]
async fn answer_qa_with_context_records_anthropic_cache_reads_and_writes() {
    use super::*;
    use crate::cloud_providers::tests::write_channel_secret;
    use crate::credentials::{CredentialNamespace, LLM_API_KEY_ACCOUNT, LLM_ENDPOINT_ACCOUNT};
    use crate::llm_protocol::REQUEST_FORMAT_ACCOUNT;
    use crate::usage_ledger::{
        aggregate_usage, CacheCoverageStatus, CacheInputAccounting, ServiceKind, ServiceOutcome,
        ServicePurpose, UsageFilter, UsageLedger, UsageRecorder,
    };
    use tokio::io::{AsyncReadExt, AsyncWriteExt};

    struct IgnoreQaProgress;
    impl crate::QaProgressSink for IgnoreQaProgress {
        fn publish(&self, _: SessionId, _: crate::QaProgress) -> Result<(), BackendError> {
            Ok(())
        }
    }

    let listener = tokio::net::TcpListener::bind("127.0.0.1:0").await.unwrap();
    let address = listener.local_addr().unwrap();
    let sse = concat!(
        "event: message_start\n",
        "data: {\"type\":\"message_start\",\"message\":{\"usage\":{\"input_tokens\":20,\"cache_read_input_tokens\":160,\"cache_creation_input_tokens\":20,\"output_tokens\":0}}}\n\n",
        "event: content_block_delta\n",
        "data: {\"type\":\"content_block_delta\",\"delta\":{\"type\":\"text_delta\",\"text\":\"缓存命中正常。\"}}\n\n",
        "event: message_delta\n",
        "data: {\"type\":\"message_delta\",\"delta\":{\"stop_reason\":\"end_turn\"},\"usage\":{\"output_tokens\":12}}\n\n",
        "event: message_stop\n",
        "data: {\"type\":\"message_stop\"}\n\n"
    );
    let server = tokio::spawn(async move {
        let (mut socket, _) = listener.accept().await.unwrap();
        let mut buf = [0u8; 4096];
        let _ = socket.read(&mut buf).await.unwrap();
        let response = format!(
            "HTTP/1.1 200 OK\r\nContent-Type: text/event-stream\r\nContent-Length: {}\r\nConnection: close\r\n\r\n{sse}",
            sse.len()
        );
        socket.write_all(response.as_bytes()).await.unwrap();
    });

    let dir = std::env::temp_dir().join(format!("openless-qa-usage-{}", uuid::Uuid::new_v4()));
    let ledger = Arc::new(UsageLedger::open(dir.join("usage.json")).unwrap());
    let recorder = Arc::new(UsageRecorder::start(ledger).unwrap());
    let credentials = Arc::new(crate::InMemoryCredentialStore::default());
    // Disable web search planner so only the single QA call runs.
    let search_key = crate::CredentialKey::new(
        CredentialNamespace::Application,
        None,
        crate::web_search::CONFIG_ACCOUNT,
    )
    .unwrap();
    credentials
        .write(
            search_key,
            crate::SecretValue::new("{\"provider\":\"off\"}"),
        )
        .await
        .unwrap();
    for (account, value) in [
        (LLM_API_KEY_ACCOUNT, "fixture-anthropic-key"),
        (LLM_ENDPOINT_ACCOUNT, &format!("http://{address}/v1")),
        (REQUEST_FORMAT_ACCOUNT, "messages"),
    ] {
        write_channel_secret(
            &credentials,
            CredentialNamespace::Llm,
            "anthropic-qa",
            account,
            value,
        )
        .await;
    }

    let mut llm = crate::ProviderInvocation::new("anthropic-qa", "anthropic");
    llm.model = Some("claude-sonnet-4-6".into());
    let mut context = DictationContext {
        llm,
        ..DictationContext::default()
    };
    context.attach_usage_recorder(Arc::clone(&recorder));

    let answer = answer_qa_with_context(
        credentials,
        Arc::new(context),
        vec![crate::QaMessage {
            id: "qa-cache-fixture".into(),
            role: "user".into(),
            content: "缓存状态如何？".into(),
            selection_text: None,
        }],
        None,
        SessionId::new(),
        Arc::new(IgnoreQaProgress),
        Arc::new(AtomicBool::new(false)),
    )
    .await
    .unwrap();
    assert_eq!(answer, "缓存命中正常。");
    server.await.unwrap();

    let (records, failures) = recorder.snapshot().unwrap();
    assert_eq!(failures, 0);
    assert_eq!(records.len(), 1);
    assert_eq!(records[0].kind, ServiceKind::Llm);
    assert_eq!(records[0].purpose, ServicePurpose::Question);
    assert_eq!(records[0].outcome, ServiceOutcome::Succeeded);
    assert_eq!(records[0].protocol.as_deref(), Some("messages"));
    assert_eq!(
        records[0].input_accounting,
        Some(CacheInputAccounting::ExcludesCache)
    );
    assert_eq!(records[0].input_tokens, Some(20));
    assert_eq!(records[0].cached_input_tokens, Some(160));
    assert_eq!(records[0].cache_write_input_tokens, Some(20));
    assert_eq!(records[0].output_tokens, Some(12));

    let summary = aggregate_usage(&records, &UsageFilter::default());
    assert_eq!(summary.totals.comparable_cached_tokens, 160);
    assert_eq!(summary.totals.comparable_input_tokens, 200);
    assert_eq!(
        summary.totals.cache_status(),
        CacheCoverageStatus::Hits {
            partial: false,
            has_writes: true
        }
    );

    drop(recorder);
    crate::fs_ops::remove_dir_all(dir).unwrap();
}
