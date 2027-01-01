//! Exercise model retries through a real engine and loopback HTTP.

use super::channel_failover_tests::context;
use super::*;
use crate::{channel_failover::Plan, ports::PolishOutput, ProviderInvocation as Route};

#[derive(Clone, Copy, Debug)]
enum Reply {
    Complete(&'static str),
    Rejected,
    MissingStop,
    Disconnected,
}

const PRIOR: &str = "This is an unrelated earlier answer.";
const CURRENT: &str = "切换到浅色主题";

async fn model_requests(
    replies: Vec<Reply>,
    translation: bool,
) -> (EngineResult, Vec<serde_json::Value>) {
    use crate::{
        CredentialKey, CredentialNamespace, CredentialStore, InMemoryCredentialStore, SecretValue,
    };
    use tokio::io::AsyncWriteExt;
    let listener = tokio::net::TcpListener::bind("127.0.0.1:0").await.unwrap();
    let endpoint = format!("http://{}/v1", listener.local_addr().unwrap());
    let requests = Arc::new(Mutex::new(Vec::new()));
    let seen = requests.clone();
    let server = tokio::spawn(async move {
        loop {
            let (socket, _) = listener.accept().await.unwrap();
            let (mut socket, request) = crate::testing::read_stream_post(socket).await;
            let reply = {
                let mut seen = seen.lock().unwrap();
                let reply = replies.get(seen.len()).copied().unwrap_or(Reply::Rejected);
                seen.push(request);
                reply
            };
            let response = match reply {
                Reply::Disconnected => continue,
                Reply::Rejected => "HTTP/1.1 503 Service Unavailable\r\nContent-Length: 0\r\nConnection: close\r\n\r\n".into(),
                reply => {
                    let (text, stop) = match reply {
                        Reply::Complete(text) => (text, Some("stop")),
                        Reply::MissingStop => ("unverified prefix", None),
                        _ => unreachable!(),
                    };
                    let delta = serde_json::json!({"choices":[{"delta":{"content":text},"finish_reason":stop}]});
                    let body = format!("data: {delta}\n\ndata: [DONE]\n\n");
                    format!("HTTP/1.1 200 OK\r\nContent-Type: text/event-stream\r\nContent-Length: {}\r\nConnection: close\r\n\r\n{body}", body.len())
                }
            };
            socket.write_all(response.as_bytes()).await.unwrap();
        }
    });
    let credentials = Arc::new(InMemoryCredentialStore::default());
    for route in ["primary", "spare", "third"] {
        for (account, value) in [
            (crate::credentials::LLM_API_KEY_ACCOUNT, "fixture"),
            (crate::credentials::LLM_ENDPOINT_ACCOUNT, endpoint.as_str()),
        ] {
            credentials
                .write(
                    CredentialKey::new(CredentialNamespace::Llm, Some(route.to_string()), account)
                        .unwrap(),
                    SecretValue::new(value.to_string()),
                )
                .await
                .unwrap();
        }
    }
    let route = |name: &str| {
        let mut route = Route::new(name, "openai");
        route.model = Some(name.to_owned());
        route
    };
    let mut ctx = (*context()).clone();
    ctx.llm = route("primary");
    ctx.failover = Plan::for_test(vec![], vec![route("spare"), route("third")]);
    ctx.polish.translation_active = translation;
    ctx.polish.translation_target_language = "English".into();
    ctx.polish.context_window_minutes = 5;
    ctx.polish.prior_turns = vec![crate::PolishHistoryTurn {
        raw_text: "上一项任务".into(),
        polished_text: PRIOR.into(),
    }];
    assert!(ctx.can_retry_polish());
    let (mut engine, progress, _) = fallback_test_engine(vec![transcript(CURRENT)], vec![]);
    engine.polisher = Arc::new(crate::SharedCloudTextPolisher::new(credentials));
    let id = SessionId::new();
    engine
        .start(id, Arc::new(ctx), progress.clone())
        .await
        .unwrap();
    let result = tokio::time::timeout(
        std::time::Duration::from_secs(10),
        engine.finish(id, progress.clone()),
    )
    .await
    .expect("dictation timed out")
    .unwrap();
    let published = progress
        .events
        .lock()
        .unwrap()
        .iter()
        .filter_map(|event| match event {
            EngineProgress::PolishDelta(delta) => Some((delta.text.clone(), delta.is_final)),
            _ => None,
        })
        .collect::<Vec<_>>();
    assert_eq!(published, [(result.polished_text.clone(), true)]);
    server.abort();
    if let Err(error) = server.await {
        assert!(error.is_cancelled(), "{error}");
    }
    let posts = requests.lock().unwrap().clone();
    for post in &posts {
        assert!(post["messages"].to_string().contains(CURRENT));
    }
    (result, posts)
}

#[tokio::test]
async fn dictation_spends_only_one_recovery_across_history_translation_and_routes() {
    use Reply::*;
    for (replies, translation, models, success) in [
        (
            vec![Complete(PRIOR), Complete("missing both markers")],
            true,
            vec!["primary", "primary"],
            false,
        ),
        (
            vec![Complete(PRIOR), Complete(PRIOR)],
            false,
            vec!["primary", "primary"],
            false,
        ),
        (
            vec![Complete("missing both markers"), Complete("Light mode.")],
            true,
            vec!["primary", "primary"],
            true,
        ),
        (
            vec![Complete("missing both markers"), Rejected],
            true,
            vec!["primary", "primary"],
            false,
        ),
        (
            vec![Rejected, Complete(PRIOR)],
            false,
            vec!["primary", "spare"],
            false,
        ),
        (
            vec![Rejected, Rejected],
            false,
            vec!["primary", "spare"],
            false,
        ),
        (
            vec![Rejected, Complete("Light mode.")],
            false,
            vec!["primary", "spare"],
            true,
        ),
        (vec![Disconnected], false, vec!["primary"], false),
        (vec![MissingStop], false, vec!["primary"], false),
        (
            vec![Complete("[[OPENLESS_TRANSLATION]]Light.[[OPENLESS_TRANSL")],
            true,
            vec!["primary"],
            false,
        ),
    ] {
        let (result, posts) = model_requests(replies.clone(), translation).await;
        let actual = posts
            .iter()
            .map(|post| post["model"].as_str().unwrap())
            .collect::<Vec<_>>();
        println!("replies={replies:?} translation={translation} received_posts={actual:?} polish_failed={}", result.polish_failed);
        assert_eq!(actual, models, "{replies:?}");
        assert!(posts[0]["messages"].to_string().contains(PRIOR));
        if models == ["primary", "primary"] {
            assert!(!posts[1]["messages"].to_string().contains(PRIOR));
        }
        assert_eq!(result.polish_failed, !success, "{replies:?}");
        assert_eq!(
            result.polished_text,
            if success { "Light mode." } else { CURRENT },
            "{replies:?}"
        );
    }
}

#[tokio::test]
async fn long_recording_switches_only_once_without_resubmitting_finished_chunks() {
    #[derive(Default)]
    struct ChunkPolisher(Mutex<Vec<(String, String)>>);
    impl TextPolisher for ChunkPolisher {
        fn polish(
            &self,
            _: SessionId,
            context: Arc<DictationContext>,
            input: String,
            _: Arc<dyn TextStreamSink>,
        ) -> BoxFuture<'static, Result<PolishOutput, BackendError>> {
            let channel = context.llm.provider_id.clone();
            self.0
                .lock()
                .unwrap()
                .push((channel.clone(), input.clone()));
            Box::pin(async move {
                if (input == "第二段。" && channel == "primary") || input == "第四段。" {
                    return Err(BackendError::provider_http(503, None));
                }
                Ok(PolishOutput::text(input))
            })
        }

        fn cancel(&self, _: SessionId) -> BoxFuture<'static, Result<(), BackendError>> {
            Box::pin(async { Ok(()) })
        }
    }
    let polisher = Arc::new(ChunkPolisher::default());
    let chunks = ["第一段。", "第二段。", "第三段。", "第四段。"]
        .map(String::from)
        .into();
    let error = polish_recording_chunks(
        polisher.clone(),
        SessionId::new(),
        context(),
        chunks,
        &AtomicBool::new(false),
    )
    .await
    .unwrap_err();
    assert_eq!(error.http_status(), Some(503));
    assert_eq!(
        *polisher.0.lock().unwrap(),
        [
            ("primary".into(), "第一段。".into()),
            ("primary".into(), "第二段。".into()),
            ("spare".into(), "第二段。".into()),
            ("spare".into(), "第三段。".into()),
            ("spare".into(), "第四段。".into()),
        ]
    );
}
