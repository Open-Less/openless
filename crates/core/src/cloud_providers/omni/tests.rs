use std::sync::Arc;

use crate::cloud_providers::tests::{serve_omni_responses, write_channel_secret};
use crate::cloud_providers::SHARED_OMNI_PROVIDER_TYPES;
use crate::credentials::{CredentialNamespace, CredentialStore};
use crate::dictation_context::DictationContext;
use crate::{InMemoryCredentialStore, ProviderInvocation};

use super::*;

#[test]
fn shared_omni_provider_coverage_includes_native_realtime_without_changing_chat() {
    assert!(SHARED_OMNI_PROVIDER_TYPES
        .contains(&crate::provider_rules::OPENAI_REALTIME_OMNI_PROVIDER_ID));
    let mut config = crate::omni::OmniConfig {
        provider_id: crate::provider_rules::OPENAI_REALTIME_OMNI_PROVIDER_ID.into(),
        base_url: "https://api.openai.com/v1".into(),
        api_key: "synthetic-only".into(),
        model: "gpt-realtime-2.1".into(),
        extra_headers: Default::default(),
        temperature: None,
        thinking_enabled: false,
        max_tokens_override: None,
        reasoning_effort: None,
        realtime_options: Default::default(),
    };
    for provider in [
        crate::provider_rules::OPENAI_REALTIME_OMNI_PROVIDER_ID,
        crate::provider_rules::DASHSCOPE_REALTIME_OMNI_PROVIDER_ID,
        crate::provider_rules::DASHSCOPE_REALTIME_LEGACY_OMNI_PROVIDER_ID,
    ] {
        config.provider_id = provider.into();
        assert!(SHARED_OMNI_PROVIDER_TYPES.contains(&provider));
        assert!(crate::omni::OmniProvider::new(config.clone()).is_realtime());
    }
    config.provider_id = "openai".into();
    assert!(matches!(
        crate::omni::OmniProvider::new(config),
        crate::omni::OmniProvider::OpenAI(_)
    ));
}

#[test]
fn strategy_temperature_overrides_configured_omni_temperature() {
    let mut context = DictationContext::default();
    context.polish.polish_request_overrides =
        Some(crate::polish_strategy::PolishRequestOverrides {
            temperature_milli: Some(400),
            max_tokens: None,
            reasoning_effort: None,
        });
    assert_eq!(omni_temperature(&context, "openai", Some(1.2)), Some(0.4));
    assert_eq!(
        omni_temperature(&DictationContext::default(), "custom", Some(1.2)),
        Some(1.2)
    );
}

async fn openai_omni_fixture(
    endpoint: &str,
    model: &str,
) -> (Arc<dyn CredentialStore>, Arc<DictationContext>) {
    let store = Arc::new(InMemoryCredentialStore::default());
    for (account, value) in [
        (OMNI_API_KEY_ACCOUNT, "omni-secret"),
        (OMNI_ENDPOINT_ACCOUNT, endpoint),
    ] {
        write_channel_secret(
            store.as_ref(),
            CredentialNamespace::Omni,
            "openai",
            account,
            value,
        )
        .await;
    }
    let mut omni = ProviderInvocation::new("openai", "openai");
    omni.model = Some(model.to_string());
    let context = DictationContext {
        omni,
        ..DictationContext::default()
    };
    (store, Arc::new(context))
}
#[tokio::test]
async fn omni_and_auxiliary_reject_broken_reply_wrappers() {
    use crate::cloud_providers::{tests::IgnoreTextStreamSink, SharedAuxiliaryTextPolisher};
    use crate::ports::TextPolisher;
    for body in [
        r#"{"choices":[{"finish_reason":"stop","message":{"content":"[[OPENLESS_TRANSLATION]]a[[OPENLESS_TRANSLATION]]b"}}]}"#,
        r#"{"choices":[{"finish_reason":"stop","message":{"content":"[[OPENLESS_TEXT]]a[[OPENLESS_TEXT]]b[[/OPENLESS_TEXT]]"}}]}"#,
        r#"{"choices":[{"finish_reason":"stop","message":{"content":"[OPENLESS_TRANSLATION]]translated"}}]}"#,
        r#"{"choices":[{"finish_reason":"stop","message":{"content":"[OPENLESS_TEXT]]body"}}]}"#,
        r#"{"choices":[{"finish_reason":"stop","message":{"content":"only source text"}}]}"#,
        r#"{"choices":[{"finish_reason":"stop","message":{"content":"[[OPENLESS_TRANSLATION]]OK [[OPENLESS_TRANSL"}}]}"#,
    ] {
        let (url, _, server) = serve_omni_responses(vec![("200 OK", body); 2]).await;
        let (store, mut context) = openai_omni_fixture(&url, "relay-voice-model").await;
        let ctx = Arc::make_mut(&mut context);
        ctx.pipeline_mode = crate::shared_types::PipelineMode::Multimodal;
        ctx.polish.translation_active = true;
        ctx.polish.translation_target_language = "English".into();
        let direct = polish_with_omni_text(store.as_ref(), &context, "hello").await;
        let auxiliary = SharedAuxiliaryTextPolisher::new(
            store, Arc::new(crate::testing::FixtureTextPolisher::successful("unexpected")),
        ).polish(crate::SessionId::new(), context, "hello".into(), Arc::new(IgnoreTextStreamSink)).await;
        for result in [direct, auxiliary] {
            let error = result.unwrap_err();
            assert_eq!(error.code, BackendErrorCode::Provider);
            assert_eq!(error.message, "llmResponseIncomplete");
        }
        server.await.unwrap();
    }
    for reply in ["ok", "[[OPENLESS_TEXT]]ok[[/OPENLESS_TEXT]]"] {
        assert_eq!(
            parse_omni_text(PolishOutput::text(reply)).unwrap().text,
            "ok"
        );
    }
    let body = r#"{"choices":[{"finish_reason":"stop","message":{"content":"[[OPENLESS_TRANSLATION]]ok"}}]}"#;
    let (url, _, server) = serve_omni_responses(vec![("200 OK", body)]).await;
    let (store, mut context) = openai_omni_fixture(&url, "relay-voice-model").await;
    let ctx = Arc::make_mut(&mut context);
    ctx.pipeline_mode = crate::shared_types::PipelineMode::Multimodal;
    ctx.polish.translation_active = true;
    ctx.polish.translation_target_language = "English".into();
    let direct = polish_with_omni_text(store.as_ref(), &context, "你好")
        .await
        .unwrap();
    assert_eq!(direct.text, "ok");
    server.await.unwrap();
}

const AUDIO_REQUIRED: &str = r#"{"error":{"message":"This model requires that either input content or output modality contain audio.","type":"invalid_request_error","param":"model","code":"invalid_value"}}"#;
const EMPTY_REPLY: &str = r#"{"choices":[{"finish_reason":"stop","message":{"content":""}}]}"#;
#[tokio::test]
async fn omni_verify_probes_openai_audio_models_with_silence() {
    let (endpoint, bodies, server) = serve_omni_responses(vec![("200 OK", EMPTY_REPLY)]).await;
    let (credentials, context) = openai_omni_fixture(&endpoint, "gpt-audio-1.5").await;
    validate_shared_omni_provider(credentials, context, Arc::new(TokioTaskSpawner))
        .await
        .unwrap();
    server.await.unwrap();
    let bodies = bodies.lock();
    assert_eq!(bodies.len(), 1);
    let parts = bodies[0]["messages"][1]["content"].as_array().unwrap();
    assert_eq!(parts[0]["type"], "input_audio");
    assert_eq!(parts[1]["text"], "ping");
}
#[tokio::test]
async fn omni_verify_probes_with_silence_when_text_is_refused_for_audio() {
    let (endpoint, bodies, server) = serve_omni_responses(vec![
        ("400 Bad Request", AUDIO_REQUIRED),
        ("200 OK", EMPTY_REPLY),
    ])
    .await;
    let (credentials, context) = openai_omni_fixture(&endpoint, "relay-voice-model").await;
    validate_shared_omni_provider(credentials, context, Arc::new(TokioTaskSpawner))
        .await
        .unwrap();
    server.await.unwrap();
    let bodies = bodies.lock();
    assert_eq!(bodies[0]["messages"][1]["content"], "ping");
    let parts = bodies[1]["messages"][1]["content"].as_array().unwrap();
    assert_eq!(parts[0]["type"], "input_audio");
}
#[tokio::test]
async fn omni_verify_reports_other_bad_requests_without_retrying() {
    for (status, body, code) in [
        (
            "400 Bad Request",
            r#"{"error":{"message":"Unsupported value: 'temperature'"}}"#,
            400,
        ),
        (
            "400 Bad Request",
            r#"{"error":{"message":"Invalid audio codec"}}"#,
            400,
        ),
        (
            "402 Payment Required",
            r#"{"error":{"message":"Insufficient credit for audio services"}}"#,
            402,
        ),
    ] {
        // If a retry happens the second reply would hide the real provider error.
        let (endpoint, bodies, server) =
            serve_omni_responses(vec![(status, body), ("200 OK", EMPTY_REPLY)]).await;
        let (credentials, context) = openai_omni_fixture(&endpoint, "gpt-4o").await;
        let error = validate_shared_omni_provider(credentials, context, Arc::new(TokioTaskSpawner))
            .await
            .unwrap_err();
        assert_eq!(error.http_status(), Some(code));
        assert_eq!(bodies.lock().len(), 1);
        server.abort();
    }
}

#[tokio::test]
async fn realtime_readiness_matches_provider_setup_for_restored_options() {
    use crate::omni::realtime_options::RealtimeOptions;
    use crate::provider_rules::{omni_configured, CredentialConfiguration};

    let channel = "restored";
    let protocol = crate::provider_rules::OPENAI_REALTIME_OMNI_PROVIDER_ID;
    let context = DictationContext {
        omni: ProviderInvocation::new(channel, protocol),
        ..DictationContext::default()
    };
    for (options, with_key, expected) in [
        ("", true, true),
        ("{}", false, false),
        (r#"{"authMode":"headers"}"#, false, true),
        (r#"{"authMode":"api-key"}"#, false, false),
        (r#"{"authMode":"future"}"#, true, false),
        (r#"{"authMode":"headers","unknown":1}"#, true, false),
    ] {
        let store = InMemoryCredentialStore::default();
        if with_key {
            write_channel_secret(
                &store,
                CredentialNamespace::Omni,
                channel,
                OMNI_API_KEY_ACCOUNT,
                "fixture",
            )
            .await;
        }
        if !options.is_empty() {
            write_channel_secret(
                &store,
                CredentialNamespace::Omni,
                channel,
                OMNI_REALTIME_OPTIONS_ACCOUNT,
                options,
            )
            .await;
        }
        let facts = CredentialConfiguration {
            omni_api_key: with_key,
            omni_realtime_auth_mode: RealtimeOptions::stored_auth_mode(options),
            ..Default::default()
        };
        let runtime = build_omni_provider(&store, &context).await.is_ok();
        assert_eq!(runtime, expected, "provider setup: {options}");
        assert_eq!(
            omni_configured(protocol, &facts),
            runtime,
            "status: {options}"
        );
    }
}

#[tokio::test]
async fn omni_provider_reads_only_the_provider_frozen_in_the_context() {
    let store = InMemoryCredentialStore::default();
    for (account, frozen, other) in [
        (OMNI_API_KEY_ACCOUNT, "frozen-secret", "other-secret"),
        (
            OMNI_ENDPOINT_ACCOUNT,
            "https://frozen.example.com/v1",
            "https://other.example.com/v1",
        ),
        (OMNI_MODEL_ACCOUNT, "frozen-model", "other-model"),
        (
            OMNI_EXTRA_HEADERS_ACCOUNT,
            r#"{"x-tenant":"frozen"}"#,
            r#"{"x-tenant":"other"}"#,
        ),
        (OMNI_TEMPERATURE_ACCOUNT, "0.4", "1.2"),
    ] {
        write_channel_secret(
            &store,
            CredentialNamespace::Omni,
            "frozen-provider",
            account,
            frozen,
        )
        .await;
        write_channel_secret(
            &store,
            CredentialNamespace::Omni,
            "other-provider",
            account,
            other,
        )
        .await;
    }
    let context = DictationContext {
        omni: ProviderInvocation::new("frozen-provider", "custom-omni"),
        ..DictationContext::default()
    };
    let provider = build_omni_provider(&store, &context).await.unwrap();
    assert_eq!(provider.call_label().provider, "custom-omni");
    assert_eq!(provider.call_label().model, "frozen-model");
    write_channel_secret(
        &store,
        CredentialNamespace::Omni,
        "frozen-provider",
        OMNI_EXTRA_HEADERS_ACCOUNT,
        r#"{"Authorization":"frozen-secret"}"#,
    )
    .await;
    let error = match build_omni_provider(&store, &context).await {
        Ok(_) => panic!("reserved Omni headers must be rejected"),
        Err(error) => error,
    };
    let message = error.to_string();
    assert!(!message.contains("frozen-secret"));
    assert!(!message.contains("other-secret"));
}
