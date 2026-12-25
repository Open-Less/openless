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
