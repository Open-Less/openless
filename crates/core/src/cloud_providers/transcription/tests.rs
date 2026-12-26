use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::Arc;

use crate::cloud_providers::tests::{write_channel_secret, IgnoreTextStreamSink};
use crate::credentials::{CredentialKey, CredentialNamespace, CredentialStore};
use crate::dictation_context::DictationContext;
use crate::errors::BackendErrorCode;
use crate::ports::TranscriptionEngine;
use crate::types::SessionId;
use crate::{InMemoryCredentialStore, ProviderInvocation};

use super::*;

#[tokio::test]
async fn manual_bailian_protocol_is_snapshotted_for_recording() {
    use super::*;
    use crate::provider_rules::BailianProtocol;
    let credentials = crate::InMemoryCredentialStore::default();
    for (name, expected) in [
        ("dashscope-realtime", "bailian"),
        ("qwen-realtime", "bailian-qwen3-realtime"),
        ("multimodal", "bailian-fun-asr-flash"),
        ("qwen-multimodal", "bailian-fun-asr-flash"),
        ("async-transcription", "bailian-fun-asr-flash"),
    ] {
        let raw = format!(r#"{{"bailianProtocol":"{name}"}}"#);
        for (account, value) in [
            (ASR_API_KEY_ACCOUNT, "fixture-key"),
            (ASR_ADVANCED_CONFIG_ACCOUNT, raw.as_str()),
        ] {
            credentials
                .write(
                    CredentialKey::new(CredentialNamespace::Asr, Some(name.to_string()), account)
                        .unwrap(),
                    crate::SecretValue::new(value),
                )
                .await
                .unwrap();
        }
        let mut context = DictationContext::default();
        context.asr.provider_id = name.to_string();
        context.asr.provider_type = "bailian".into();
        context.asr.model = Some("unknown-model".into());
        let prepared = prepare_cloud_transcription(&credentials, Arc::new(context))
            .await
            .unwrap();
        assert_eq!(prepared.effective_provider, expected);
        assert_eq!(prepared.model, "unknown-model");
        credentials
            .write(
                CredentialKey::new(
                    CredentialNamespace::Asr,
                    Some(name.to_string()),
                    ASR_ADVANCED_CONFIG_ACCOUNT,
                )
                .unwrap(),
                crate::SecretValue::new("{}"),
            )
            .await
            .unwrap();
        assert_eq!(
            prepared.bailian_protocol,
            BailianProtocol::from_config("bailian", Some(&raw)).unwrap()
        );
    }
}

#[test]
fn tencent_cloud_errors_keep_retryability_and_stable_public_messages() {
    use crate::asr::tencent_cloud::TencentCloudASRError;
    for error in [
        TencentCloudASRError::ConnectionFailed,
        TencentCloudASRError::RateLimited,
        TencentCloudASRError::NoFinalResult,
        TencentCloudASRError::FinalResultTimeout,
        TencentCloudASRError::ServiceUnavailable(5000),
    ] {
        let error = map_tencent_asr_error(error);
        assert_eq!(error.code, BackendErrorCode::Provider);
        assert!(error.retryable, "{error:?}");
        assert!(error.details.is_none());
    }
    for error in [
        TencentCloudASRError::CredentialsMissing,
        TencentCloudASRError::AuthRejected(4002),
        TencentCloudASRError::AccountUnavailable(4004),
        TencentCloudASRError::TaskFailed(4001),
    ] {
        let error = map_tencent_asr_error(error);
        assert_eq!(error.code, BackendErrorCode::Provider);
        assert!(!error.retryable, "{error:?}");
        assert!(error.details.is_none());
    }
}

#[tokio::test]
async fn asr_channel_configured_matches_provider_credential_requirements() {
    for (provider, accounts) in [
        ("whisper", vec![ASR_API_KEY_ACCOUNT]),
        ("bailian", vec![ASR_API_KEY_ACCOUNT]),
        (
            "volcengine",
            vec![VOLCENGINE_APP_KEY_ACCOUNT, VOLCENGINE_ACCESS_KEY_ACCOUNT],
        ),
        ("iflytek", vec![XFYUN_APP_ID_ACCOUNT, XFYUN_API_KEY_ACCOUNT]),
        (
            "tencent-cloud",
            vec![
                TENCENT_CLOUD_APP_ID_ACCOUNT,
                TENCENT_CLOUD_SECRET_ID_ACCOUNT,
                TENCENT_CLOUD_SECRET_KEY_ACCOUNT,
            ],
        ),
    ] {
        let store = InMemoryCredentialStore::default();
        let invocation = ProviderInvocation::new("cloud-channel", provider);
        assert!(
            !asr_channel_configured(&store, &invocation).await.unwrap(),
            "{provider}"
        );
        for account in accounts {
            assert!(!asr_channel_configured(&store, &invocation).await.unwrap());
            write_channel_secret(
                &store,
                CredentialNamespace::Asr,
                "cloud-channel",
                account,
                "fixture-key",
            )
            .await;
        }
        assert!(
            asr_channel_configured(&store, &invocation).await.unwrap(),
            "{provider}"
        );
        let context = Arc::new(DictationContext {
            asr: invocation,
            ..Default::default()
        });
        assert!(
            prepare_cloud_transcription(&store, context).await.is_ok(),
            "{provider}"
        );
    }
}

#[tokio::test]
async fn asr_configuration_does_not_hide_credential_read_errors() {
    let invocation = ProviderInvocation::new("channel", "whisper");
    let error = asr_channel_configured(&crate::UnsupportedCredentialStore, &invocation)
        .await
        .unwrap_err();
    assert_eq!(error.code, BackendErrorCode::Unsupported);
}

#[tokio::test]
async fn cloud_asr_rejects_unknown_protocol_instead_of_falling_back_to_volcengine() {
    let credentials: Arc<dyn CredentialStore> = Arc::new(InMemoryCredentialStore::default());
    let engine = SharedCloudTranscriptionEngine::new(credentials);
    let context = DictationContext {
        asr: ProviderInvocation::new("channel", "unknown-provider"),
        ..DictationContext::default()
    };
    let error = match engine
        .start(
            SessionId::new(),
            Arc::new(context),
            Arc::new(IgnoreTextStreamSink),
        )
        .await
    {
        Ok(_) => panic!("unknown provider must not enter a production builder"),
        Err(error) => error,
    };
    assert_eq!(error.code, BackendErrorCode::Unsupported);
}

#[tokio::test]
async fn cloud_asr_reads_only_the_channel_frozen_in_the_context() {
    let store = Arc::new(InMemoryCredentialStore::default());
    write_channel_secret(
        store.as_ref(),
        CredentialNamespace::Asr,
        "other-channel",
        ASR_API_KEY_ACCOUNT,
        "must-not-be-used",
    )
    .await;
    let credentials: Arc<dyn CredentialStore> = store.clone();
    let engine = SharedCloudTranscriptionEngine::new(credentials);
    let context = DictationContext {
        asr: ProviderInvocation::new("selected-channel", "xiaomi-mimo-asr"),
        ..DictationContext::default()
    };
    let error = match engine
        .start(
            SessionId::new(),
            Arc::new(context.clone()),
            Arc::new(IgnoreTextStreamSink),
        )
        .await
    {
        Ok(_) => panic!("credentials from another channel must not be used"),
        Err(error) => error,
    };
    assert_eq!(error.code, BackendErrorCode::Provider);
    assert!(!error.to_string().contains("must-not-be-used"));
    write_channel_secret(
        store.as_ref(),
        CredentialNamespace::Asr,
        "selected-channel",
        ASR_API_KEY_ACCOUNT,
        "selected-secret",
    )
    .await;
    let session = engine
        .start(
            SessionId::new(),
            Arc::new(context),
            Arc::new(IgnoreTextStreamSink),
        )
        .await
        .unwrap();
    assert_eq!(
        session.asr_call_label().unwrap().provider,
        "xiaomi-mimo-asr"
    );
    session.cancel().await.unwrap();
}

#[tokio::test]
async fn cloud_asr_preparation_freezes_channel_credentials_before_network_start() {
    use tokio::io::{AsyncReadExt, AsyncWriteExt};
    let listener = tokio::net::TcpListener::bind("127.0.0.1:0").await.unwrap();
    let endpoint = format!("http://{}/v1", listener.local_addr().unwrap());
    let server = tokio::spawn(async move {
        let (mut socket, _) = listener.accept().await.unwrap();
        let mut request = Vec::new();
        let mut chunk = [0_u8; 4096];
        let header_end;
        loop {
            let count = socket.read(&mut chunk).await.unwrap();
            assert!(count > 0, "client closed before sending its request");
            request.extend_from_slice(&chunk[..count]);
            if let Some(end) = request.windows(4).position(|window| window == b"\r\n\r\n") {
                header_end = end + 4;
                break;
            }
        }
        let headers = String::from_utf8_lossy(&request[..header_end]);
        let content_length = headers
            .lines()
            .find_map(|line| line.strip_prefix("Content-Length: "))
            .and_then(|value| value.trim().parse::<usize>().ok())
            .unwrap_or(0);
        while request.len() < header_end + content_length {
            let count = socket.read(&mut chunk).await.unwrap();
            assert!(count > 0, "client closed before sending its body");
            request.extend_from_slice(&chunk[..count]);
        }
        let body = br#"{"choices":[{"message":{"content":"frozen"}}]}"#;
        let response = format!(
            "HTTP/1.1 200 OK\r\nContent-Type: application/json\r\nContent-Length: {}\r\nConnection: close\r\n\r\n",
            body.len()
        );
        socket.write_all(response.as_bytes()).await.unwrap();
        socket.write_all(body).await.unwrap();
        request
    });
    let store = Arc::new(InMemoryCredentialStore::default());
    write_channel_secret(
        store.as_ref(),
        CredentialNamespace::Asr,
        "frozen-channel",
        ASR_API_KEY_ACCOUNT,
        "frozen-key",
    )
    .await;
    write_channel_secret(
        store.as_ref(),
        CredentialNamespace::Asr,
        "frozen-channel",
        ASR_ENDPOINT_ACCOUNT,
        &endpoint,
    )
    .await;
    let engine = Arc::new(SharedCloudTranscriptionEngine::new(store.clone()));
    let context = Arc::new(DictationContext {
        asr: ProviderInvocation::new("frozen-channel", "xiaomi-mimo-asr"),
        ..DictationContext::default()
    });
    let prepared = Arc::clone(&engine)
        .prepare(SessionId::new(), context)
        .await
        .unwrap();
    write_channel_secret(
        store.as_ref(),
        CredentialNamespace::Asr,
        "frozen-channel",
        ASR_API_KEY_ACCOUNT,
        "changed-key",
    )
    .await;
    let session = prepared
        .start(Arc::new(IgnoreTextStreamSink))
        .await
        .unwrap();
    session.consume_pcm_chunk(&[0, 0]);
    assert_eq!(session.finish().await.unwrap().text, "frozen");
    let request = String::from_utf8(server.await.unwrap())
        .unwrap()
        .to_ascii_lowercase();
    assert!(request.contains("authorization: bearer frozen-key"));
    assert!(!request.contains("changed-key"));
}

#[tokio::test]
async fn stream_sender_failure_respects_the_providers_retry_decision() {
    use crate::asr::volcengine::VolcengineASRError;
    for (code, retryable) in [(45000001, false), (45000081, true)] {
        for long in [false, true] {
            let result = finalize_streaming_transcript(
                "volcengine-asr",
                StreamCoverage {
                    long_recording: long,
                    stream_complete: false,
                    bytes: (3200, 3200),
                },
                Err(VolcengineASRError::ServerError { code }),
                || {},
                async { Err(VolcengineASRError::NoFinalResult) },
                map_volcengine_asr_error,
            )
            .await
            .unwrap_err();
            assert_eq!(result.retryable, retryable, "code={code} long={long}");
        }
    }
}

#[tokio::test]
async fn finalize_streaming_transcript_enforces_coverage_and_short_salvage_policy() {
    let canceled = Arc::new(AtomicBool::new(false));
    let mark_cancel = || {
        canceled.store(true, Ordering::Release);
    };
    let err = finalize_streaming_transcript(
        "test-asr",
        StreamCoverage {
            long_recording: true,
            stream_complete: false,
            bytes: (32_000, 32_000),
        },
        Err("mid-stream disconnect"),
        mark_cancel,
        async {
            Ok(crate::asr::RawTranscript {
                text: "partial".into(),
                duration_ms: 1000,
            })
        },
        |error| map_asr_error(error).retryable(true),
    )
    .await
    .unwrap_err();
    assert!(canceled.load(Ordering::Acquire));
    assert!(err.message.contains("mid-stream disconnect"));
    let canceled_short_gap = Arc::new(AtomicBool::new(false));
    let err = finalize_streaming_transcript(
        "test-asr",
        StreamCoverage {
            long_recording: false,
            stream_complete: false,
            bytes: (3_200, 64_000),
        },
        Err("tail write failed"),
        || canceled_short_gap.store(true, Ordering::Release),
        async {
            Ok(crate::asr::RawTranscript {
                text: "truncated partial".into(),
                duration_ms: 2000,
            })
        },
        |error| map_asr_error(error).retryable(true),
    )
    .await
    .unwrap_err();
    assert!(canceled_short_gap.load(Ordering::Acquire));
    assert!(err.retryable);
    assert!(err.message.contains("tail write failed"));
    let salvaged = finalize_streaming_transcript(
        "test-asr",
        StreamCoverage {
            long_recording: false,
            stream_complete: false,
            bytes: (32_000, 32_000),
        },
        Err("finish ack dropped"),
        || {},
        async {
            Ok(crate::asr::RawTranscript {
                text: "salvaged short text".into(),
                duration_ms: 1000,
            })
        },
        |error| map_asr_error(error).retryable(true),
    )
    .await
    .unwrap();
    assert_eq!(salvaged.text, "salvaged short text");
    let empty_failed = finalize_streaming_transcript(
        "test-asr",
        StreamCoverage {
            long_recording: false,
            stream_complete: false,
            bytes: (32_000, 32_000),
        },
        Err("finish ack dropped"),
        || {},
        async {
            Ok(crate::asr::RawTranscript {
                text: "   ".into(),
                duration_ms: 1000,
            })
        },
        |error| map_asr_error(error).retryable(true),
    )
    .await
    .unwrap_err();
    assert!(empty_failed.message.contains("finish ack dropped"));
    assert!(empty_failed.retryable);
    let await_failed = finalize_streaming_transcript(
        "test-asr",
        StreamCoverage {
            long_recording: false,
            stream_complete: false,
            bytes: (32_000, 32_000),
        },
        Err("finish ack dropped"),
        || {},
        async { Err::<crate::asr::RawTranscript, _>("no final result") },
        |error| map_asr_error(error).retryable(true),
    )
    .await
    .unwrap_err();
    assert!(await_failed.message.contains("finish ack dropped"));
    assert!(await_failed.retryable);
    let silent_ok = finalize_streaming_transcript::<&str, _>(
        "test-asr",
        StreamCoverage {
            long_recording: false,
            stream_complete: true,
            bytes: (16_000, 16_000),
        },
        Ok(()),
        || {},
        async {
            Ok(crate::asr::RawTranscript {
                text: "".into(),
                duration_ms: 500,
            })
        },
        |error| map_asr_error(error).retryable(true),
    )
    .await
    .unwrap();
    assert_eq!(silent_ok.text, "");
    let empty_incomplete = finalize_streaming_transcript::<&str, _>(
        "test-asr",
        StreamCoverage {
            long_recording: false,
            stream_complete: false,
            bytes: (16_000, 16_000),
        },
        Ok(()),
        || {},
        async {
            Ok(crate::asr::RawTranscript {
                text: "".into(),
                duration_ms: 500,
            })
        },
        |error| map_asr_error(error).retryable(true),
    )
    .await
    .unwrap_err();
    assert!(empty_incomplete.retryable);
    let timeout_45000081 = finalize_streaming_transcript(
        "volcengine-asr",
        StreamCoverage {
            long_recording: false,
            stream_complete: false,
            bytes: (64_000, 64_000),
        },
        Ok(()),
        || {},
        async {
            Err::<crate::asr::RawTranscript, _>(
                crate::asr::volcengine::VolcengineASRError::ServerError { code: 45000081 },
            )
        },
        map_volcengine_asr_error,
    )
    .await
    .unwrap_err();
    assert_eq!(timeout_45000081.code, BackendErrorCode::Provider);
    assert!(timeout_45000081.retryable);
    assert!(timeout_45000081.message.contains("45000081"));
    let client_45000001 = finalize_streaming_transcript(
        "volcengine-asr",
        StreamCoverage {
            long_recording: false,
            stream_complete: false,
            bytes: (64_000, 64_000),
        },
        Ok(()),
        || {},
        async {
            Err::<crate::asr::RawTranscript, _>(
                crate::asr::volcengine::VolcengineASRError::ServerError { code: 45000001 },
            )
        },
        map_volcengine_asr_error,
    )
    .await
    .unwrap_err();
    assert_eq!(client_45000001.code, BackendErrorCode::Provider);
    assert!(!client_45000001.retryable);
}
