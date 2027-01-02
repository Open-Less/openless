use openless_credentials_contract::CredentialRef;
use openless_domain_providers::*;
use openless_providers_contract::{ProviderRole::*, *};
use openless_values::{ChannelId, Revision};
use std::time::Duration;

fn cloud(id: u64, role: ProviderRole, service: &str, priority: u16) -> Channel {
    Channel {
        id: ChannelId(id),
        name: service.into(),
        role,
        enabled: true,
        priority,
        target: ChannelTarget::Cloud(CloudChannel {
            advanced: Default::default(),
            service: ServiceId(service.into()),
            model: None,
            endpoint: None,
            credential: Some(CredentialRef(format!("item-{id}"))),
        }),
    }
}
fn configuration() -> ProviderConfiguration {
    let mut disabled = cloud(1, Asr, "groq", 0);
    disabled.enabled = false;
    let mut local = cloud(4, Asr, "sherpa", 7);
    local.target = ChannelTarget::LocalAsr {
        model: LocalModelId("sense-voice-small-zh".into()),
    };
    ProviderConfiguration {
        revision: Revision(7),
        pipeline: Pipeline::Traditional,
        local_asr_backup: true,
        channels: vec![
            disabled,
            cloud(2, Asr, "whisper", 4),
            cloud(3, Asr, "groq", 1),
            local,
            cloud(5, LanguageModel, "openai", 0),
            cloud(6, LanguageModel, "deepseek", 0),
            cloud(7, Omni, "openai", 2),
            cloud(8, DeepSeekUnified, "deepseek", 1),
            cloud(9, Tts, "deepseek", 1),
        ],
    }
}

#[test]
fn ordered_attempts_stop_on_cancellation_or_edited_settings() {
    let mut cfg = configuration();
    let start = || Route::new(&cfg, Stage::Recognize).unwrap();
    assert_eq!(start().current().id, ChannelId(3));
    assert!(
        start()
            .retry(ProviderError::Cancelled, cfg.revision)
            .is_none()
    );
    assert!(
        start()
            .retry(ProviderError::AudioInterrupted, cfg.revision)
            .is_none()
    );
    assert!(start().retry(ProviderError::Timeout, Revision(8)).is_none());
    let next = start().retry(ProviderError::Timeout, cfg.revision).unwrap();
    assert_eq!(next.current().id, ChannelId(2));
    let last = next.retry(ProviderError::Offline, cfg.revision).unwrap();
    assert!(matches!(
        last.current().target,
        ChannelTarget::LocalAsr { .. }
    ));
    assert!(last.retry(ProviderError::Offline, cfg.revision).is_none());
    let text = Route::new(&cfg, Stage::Generate).unwrap();
    assert_eq!(text.current().id, ChannelId(5));
    assert_eq!(
        text.retry(ProviderError::QuotaExceeded, cfg.revision)
            .unwrap()
            .current()
            .id,
        ChannelId(6)
    );
    cfg.local_asr_backup = false;
    let second = Route::new(&cfg, Stage::Recognize)
        .unwrap()
        .retry(ProviderError::Offline, cfg.revision)
        .unwrap();
    assert!(second.retry(ProviderError::Offline, cfg.revision).is_none());
    cfg.channels[3].priority = 0;
    assert_eq!(
        Route::new(&cfg, Stage::Recognize).unwrap().current().id,
        ChannelId(4)
    );
}
#[test]
fn multimodal_and_suite_cannot_cross_into_traditional_credentials() {
    let mut cfg = configuration();
    for (pipeline, stage, expected) in [
        (Pipeline::Traditional, Stage::Synthesize, 9),
        (Pipeline::Multimodal, Stage::Recognize, 7),
        (Pipeline::Multimodal, Stage::Generate, 7),
        (Pipeline::DeepSeekUnified, Stage::Recognize, 8),
        (Pipeline::DeepSeekUnified, Stage::Generate, 8),
        (Pipeline::DeepSeekUnified, Stage::Synthesize, 8),
    ] {
        cfg.pipeline = pipeline;
        let route = Route::new(&cfg, stage).unwrap();
        assert_eq!(route.current().id, ChannelId(expected));
        assert!(route.retry(ProviderError::Offline, cfg.revision).is_none());
    }
    if let ChannelTarget::Cloud(ref mut suite) = cfg.channels[7].target {
        suite.credential = Some(CredentialRef("item-6".into()));
    }
    assert!(matches!(
        Route::new(&cfg, Stage::Generate),
        Err(ProviderError::InvalidConfiguration)
    ));
}
fn connection(role: ProviderRole, service: &str) -> ProviderConnection {
    let ChannelTarget::Cloud(channel) = cloud(1, role, service, 0).target else {
        unreachable!()
    };
    ProviderConnection { role, channel }
}
#[test]
fn reject_unsafe_endpoints_and_credentials_before_resolving_a_request() {
    let mut c = connection(Asr, "whisper");
    let defaults = resolve(&c).unwrap();
    assert_eq!(defaults.endpoint, "https://api.openai.com/v1");
    assert_eq!(defaults.model.as_deref(), Some("whisper-1"));
    for url in [
        "http://example.org",
        "https://u:p@example.org/",
        "https://@example.org",
        "https://example.org/v1?api_key=x",
        "https://example.org/#k",
        "https://a\\@evil.example",
        "file:///tmp",
        "http://localhost.example.org",
        "https://example.org/../other",
    ] {
        c.channel.endpoint = Some(url.into());
        assert_eq!(
            resolve(&c).unwrap_err(),
            ValidationError::UnsafeEndpoint,
            "{url}"
        );
    }
    c.channel.endpoint = None;
    c.channel.credential = None;
    assert_eq!(resolve(&c).unwrap_err(), ValidationError::MissingCredential);
    c.channel.service = ServiceId("openai-compatible".into());
    c.channel.endpoint = Some("http://[::1]:8000/v1/".into());
    assert_eq!(resolve(&c).unwrap().endpoint, "http://[::1]:8000/v1");
    let mut c = connection(DeepSeekUnified, "deepseek");
    c.channel.endpoint = Some("https://untrusted.example/v1".into());
    assert_eq!(resolve(&c).unwrap_err(), ValidationError::UnsafeEndpoint);
}
#[test]
fn probe_categories_prefer_specific_errors_to_generic_status() {
    use ProviderError::*;
    for (status, detail, expected) in [
        (401, "", Authentication),
        (403, "", Authentication),
        (402, "", InsufficientBalance),
        (403, "ServiceNotActivated", ServiceNotActivated),
        (429, "insufficient_quota", QuotaExceeded),
        (200, "insufficient_balance", InsufficientBalance),
        (408, "", Timeout),
        (504, "", Timeout),
        (503, "", ServiceUnavailable),
        (
            429,
            "",
            RateLimited {
                retry_after: Some(Duration::from_secs(7)),
            },
        ),
    ] {
        let bytes = format!(r#"{{"error":{{"code":"{detail}"}}}}"#);
        assert_eq!(
            evaluate(status, bytes.as_bytes(), Some(Duration::from_secs(7))),
            Err(expected)
        );
    }
    assert!(evaluate(200, br#"{"data":[]}"#, None).is_ok());
}
#[test]
fn models_normalize_supported_envelopes_and_reject_malformed_success() {
    let data = br#"{"data":[{"id":"a","name":"Alpha"},{"id":"a"},{"id":"b"}]}"#;
    let list = models(LanguageModel, data).unwrap();
    assert_eq!(list.len(), 2);
    assert_eq!(
        (&list[0].name, &list[0].roles),
        (&"Alpha".to_string(), &vec![LanguageModel])
    );
    assert_eq!(list[1].name, "b");
    let gemini = models(
        Omni,
        br#"{"models":[{"name":"models/gemini","displayName":"Live"}]}"#,
    )
    .unwrap();
    assert_eq!(gemini[0].id, ProviderModelId("gemini".into()));
    for data in [b"{}".as_slice(), br#"{"data":[{"id":""}]}"#, b"invalid"] {
        assert_eq!(models(Omni, data), Err(ProviderError::InvalidResponse));
    }
}

#[test]
fn unavailable_protocols_and_missing_credentials_do_not_disable_ready_backups() {
    let mut cfg = configuration();
    cfg.channels[2] = cloud(3, Asr, "tencent-cloud", 1);
    assert_eq!(
        Route::new(&cfg, Stage::Recognize).unwrap().current().id,
        ChannelId(3)
    );
    cfg.channels[2] = cloud(3, Asr, "unknown-protocol", 1);
    if let ChannelTarget::Cloud(c) = &mut cfg.channels[1].target {
        c.credential = None;
    }
    let route = Route::new(&cfg, Stage::Recognize).unwrap();
    assert_eq!(route.current().id, ChannelId(4));
    cfg.local_asr_backup = false;
    assert!(matches!(
        Route::new(&cfg, Stage::Recognize),
        Err(ProviderError::Unsupported)
    ));
    cfg.channels[2].enabled = false;
    assert!(matches!(
        Route::new(&cfg, Stage::Recognize),
        Err(ProviderError::Authentication)
    ));
}

#[test]
fn default_volcengine_routes_securely_and_only_explicit_loopback_can_use_plain_ws() {
    let mut cfg = configuration();
    cfg.channels[2] = cloud(3, Asr, "volcengine", 1);
    let route = Route::new(&cfg, Stage::Recognize).unwrap();
    assert_eq!(route.current().id, ChannelId(3));
    let mut c = connection(Asr, "volcengine");
    assert_eq!(
        resolve(&c).unwrap().endpoint,
        "wss://openspeech.bytedance.com/api/v3/sauc/bigmodel_async"
    );
    c.channel.endpoint = Some("ws://unsafe.example/sauc".into());
    assert_eq!(resolve(&c).unwrap_err(), ValidationError::UnsafeEndpoint);
    c.channel.endpoint = Some("wss://user:pass@unsafe.example/sauc".into());
    assert_eq!(resolve(&c).unwrap_err(), ValidationError::UnsafeEndpoint);
}

#[test]
fn migrated_cloud_profiles_are_routable_and_oauth_never_follows_an_endpoint_override() {
    for (role, service) in [
        (Asr, "iflytek"),
        (Asr, "xfyun"),
        (Asr, "tencent-cloud"),
        (Asr, "bailian-qwen3-realtime"),
        (Omni, "openai-realtime"),
        (Omni, "dashscope-realtime"),
        (Omni, "dashscope-realtime-legacy"),
        (LanguageModel, "custom_messages"),
        (LanguageModel, "custom_responses"),
        (LanguageModel, "chatgpt_siwc"),
        (LanguageModel, "codex_oauth"),
    ] {
        let mut c = connection(role, service);
        if service.starts_with("custom_") {
            c.channel.endpoint = Some("https://example.test/v1".into());
            c.channel.model = Some(ProviderModelId("fixture".into()));
        }
        let ready = resolve(&c).unwrap();
        if matches!(service, "codex_oauth" | "chatgpt_siwc") {
            assert_eq!(ready.endpoint, "https://api.openai.com/v1");
            c.channel.endpoint = Some("https://example.test/v1".into());
            assert_eq!(resolve(&c).unwrap_err(), ValidationError::UnsafeEndpoint);
        } else if !service.starts_with("custom_") {
            assert!(ready.endpoint.starts_with("wss://"));
            c.channel.endpoint = Some("ws://public.example.test".into());
            assert_eq!(resolve(&c).unwrap_err(), ValidationError::UnsafeEndpoint);
        }
    }
}
