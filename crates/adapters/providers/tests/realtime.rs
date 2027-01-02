use base64::{Engine, engine::general_purpose::STANDARD};
use hmac::{Hmac, Mac};
use md5::{Digest, Md5};
use openless_adapter_providers::Cloud;
use openless_credentials_contract::*;
use openless_providers_contract::*;
use openless_values::{LanguageTag, NormalizedPcm};
use serde_json::{Value, json};
use sha1::Sha1;
use std::{future::poll_fn, net::TcpListener, sync::Arc, thread, time::Duration};
use tokio_tungstenite::tungstenite::{
    Message, accept_hdr,
    handshake::server::{Request, Response},
};
use url::Url;

fn verify_signature(payload: &str, signature: &str) {
    let mut verifier = Hmac::<Sha1>::new_from_slice(b"synthetic").unwrap();
    verifier.update(payload.as_bytes());
    verifier
        .verify_slice(&STANDARD.decode(signature).unwrap())
        .unwrap();
}

struct Vault;
impl CredentialVault for Vault {
    fn store(&self, _: SecretPurpose, _: ProtectedInput) -> VaultResult<'_, CredentialRef> {
        unreachable!()
    }
    fn remove(&self, _: CredentialRef) -> VaultResult<'_, ()> {
        unreachable!()
    }
    fn resolve(&self, key: CredentialRef) -> VaultResult<'_, ProtectedValue> {
        Box::pin(async move {
            let bytes=match key.0.as_str(){
                "iflytek"=>br#"{"xfyunAppId":"demo","xfyunApiKey":"synthetic"}"#.as_slice(),
                "tencent-cloud"=>br#"{"tencentCloudAppId":"12345","tencentCloudSecretId":"demo","tencentCloudSecretKey":"synthetic"}"#,
                "private"=>br#"{"X-Tenant":"tenant key"}"#,
                _=>b"fixture",
            };
            Ok(ProtectedValue(bytes.into()))
        })
    }
}

fn endpoint(
    service: &'static str,
    fatal: bool,
    generate: bool,
) -> (String, thread::JoinHandle<()>) {
    let listener = TcpListener::bind("127.0.0.1:0").unwrap();
    let url = format!("ws://{}/realtime", listener.local_addr().unwrap());
    let server = thread::spawn(move || {
        let (connection, _) = listener.accept().unwrap();
        connection
            .set_read_timeout(Some(Duration::from_secs(5)))
            .unwrap();
        let mut ws = accept_hdr(connection, move |req: &Request, res: Response| {
            let raw = req.uri().to_string();
            let url = Url::parse(&format!("http://localhost{raw}")).unwrap();
            let query = url
                .query_pairs()
                .collect::<std::collections::HashMap<_, _>>();
            assert!(!raw.contains("synthetic"));
            if service == "iflytek" {
                assert_eq!(query["appid"], "demo");
                let md5 = Md5::digest(format!("demo{}", query["ts"]));
                verify_signature(&format!("{md5:x}"), &query["signa"]);
                assert!(!req.headers().contains_key("authorization"));
            } else if service == "tencent-cloud" {
                assert!(url.path().ends_with("/12345"));
                assert_eq!(query["secretid"], "demo");
                assert_eq!(query["voice_format"], "1");
                let mut params = query
                    .iter()
                    .filter(|(key, _)| *key != "signature")
                    .map(|(k, v)| format!("{k}={v}"))
                    .collect::<Vec<_>>();
                params.sort();
                let host = req.headers()["host"].to_str().unwrap();
                let payload = format!("{host}/realtime/12345?{}", params.join("&"));
                verify_signature(&payload, &query["signature"]);
                assert!(!req.headers().contains_key("authorization"));
            } else {
                assert!(!query["model"].is_empty());
                assert_eq!(req.headers()["authorization"], "Bearer fixture");
            }
            Ok(res)
        })
        .unwrap();
        let send =
            |ws: &mut tokio_tungstenite::tungstenite::WebSocket<std::net::TcpStream>,
             value: Value| ws.send(Message::text(value.to_string())).unwrap();
        if service == "iflytek" {
            send(&mut ws, json!({"action":"started","code":"0"}));
            assert_eq!(ws.read().unwrap().into_data().len(), 1280);
            let end: Value = serde_json::from_slice(&ws.read().unwrap().into_data()).unwrap();
            assert_eq!(end["end"], true);
            let data =
                json!({"seg_id":0,"cn":{"st":{"type":"0","rt":[{"ws":[{"cw":[{"w":"Hello"}]}]}]}}});
            send(
                &mut ws,
                json!({"action":"result","code":"0","data":data.to_string()}),
            );
            ws.close(None).unwrap();
        } else if service == "tencent-cloud" {
            send(&mut ws, json!({"code":0,"message":"success"}));
            assert_eq!(ws.read().unwrap().into_data().len(), 1280);
            let end: Value = serde_json::from_slice(&ws.read().unwrap().into_data()).unwrap();
            assert_eq!(end["type"], "end");
            send(
                &mut ws,
                json!({"code":0,"final":0,"result":{"index":0,"slice_type":1,"voice_text_str":"H"}}),
            );
            send(
                &mut ws,
                json!({"code":0,"final":1,"result":{"index":0,"slice_type":2,"voice_text_str":"Hello"}}),
            );
        } else {
            send(&mut ws, json!({"type":"session.created"}));
            let setup: Value = serde_json::from_slice(&ws.read().unwrap().into_data()).unwrap();
            assert_eq!(setup["type"], "session.update");
            let session = &setup["session"];
            if generate && service.starts_with("dashscope-") {
                assert!(
                    session["instructions"]
                        .as_str()
                        .unwrap()
                        .contains("sample context")
                );
            }
            match service {
                "openai-realtime" => assert_eq!(session["audio"]["input"]["format"]["rate"], 24000),
                "dashscope-realtime" => {
                    assert_eq!(session["audio"]["input"]["format"]["sample_rate"], 16000)
                }
                "dashscope-realtime-legacy" | "bailian-qwen3-realtime" => {
                    assert_eq!(session["input_audio_format"], "pcm")
                }
                _ => unreachable!(),
            }
            send(&mut ws, json!({"type":"session.updated"}));
            let mut bytes = 0;
            let mut committed = false;
            loop {
                let event: Value = serde_json::from_slice(&ws.read().unwrap().into_data()).unwrap();
                match event["type"].as_str().unwrap() {
                    "conversation.item.create" => assert_eq!(service, "openai-realtime"),
                    "input_audio_buffer.append" => {
                        bytes += STANDARD
                            .decode(event["audio"].as_str().unwrap())
                            .unwrap()
                            .len()
                    }
                    "input_audio_buffer.commit" => committed = true,
                    "session.finish" | "response.create" => break,
                    other => panic!("unexpected event {other}"),
                }
            }
            assert!(committed);
            assert_eq!(
                bytes,
                if service == "openai-realtime" {
                    1920
                } else {
                    1280
                }
            );
            if service == "bailian-qwen3-realtime" {
                send(
                    &mut ws,
                    json!({"type":"conversation.item.input_audio_transcription.completed","item_id":"one","transcript":"Hello"}),
                );
                send(
                    &mut ws,
                    json!({"type":"conversation.item.input_audio_transcription.text","item_id":"two","text":" wor","stash":"ld"}),
                );
                send(&mut ws, json!({"type":"session.finished"}));
            } else {
                send(
                    &mut ws,
                    json!({"type":"response.output_text.delta","delta":"Hello"}),
                );
                send(
                    &mut ws,
                    json!({"type":"response.done","response":{"status":if fatal {"failed"}else{"completed"},"usage":{"input_tokens":8,"output_tokens":2}}}),
                );
            }
        }
    });
    (url, server)
}

#[tokio::test]
async fn each_realtime_profile_uses_its_own_wire_audio_and_finality() {
    let cloud = Cloud::new(Arc::new(Vault)).unwrap();
    for (role, service, fatal) in [
        (ProviderRole::Omni, "openai-realtime", false),
        (ProviderRole::Omni, "dashscope-realtime", false),
        (ProviderRole::Omni, "dashscope-realtime-legacy", false),
        (ProviderRole::Asr, "bailian-qwen3-realtime", false),
        (ProviderRole::Asr, "iflytek", false),
        (ProviderRole::Asr, "tencent-cloud", false),
        (ProviderRole::Omni, "openai-realtime", true),
    ] {
        let (url, server) = endpoint(service, fatal, false);
        let mut stream = cloud
            .start(ProviderRequest {
                connection: ProviderConnection {
                    role,
                    channel: CloudChannel {
                        advanced: Default::default(),
                        service: ServiceId(service.into()),
                        model: None,
                        credential: Some(CredentialRef(service.into())),
                        endpoint: Some(url),
                    },
                },
                work: ProviderWork::Recognize(RecognitionRequest {
                    audio: RecognitionAudio::Complete(NormalizedPcm(vec![16384; 640])),
                    language: Some(LanguageTag("en".into())),
                    vocabulary: vec![],
                }),
            })
            .await
            .unwrap();
        let mut final_text = vec![];
        let mut failure = None;
        let mut audio = None;
        while let Some(item) = poll_fn(|cx| stream.as_mut().poll_next(cx)).await {
            match item {
                Ok(ProviderEvent::Text(t)) if t.status == TextStatus::Final => {
                    final_text.push(t.text)
                }
                Ok(ProviderEvent::Usage(u)) => audio = u.input_audio,
                Err(e) => failure = Some(e),
                _ => (),
            }
        }
        assert_eq!(failure.is_some(), fatal, "{service} {failure:?}");
        if fatal {
            assert!(final_text.is_empty())
        } else {
            assert_eq!(
                final_text,
                [if service == "bailian-qwen3-realtime" {
                    "Hello world"
                } else {
                    "Hello"
                }],
                "{service}"
            );
            assert_eq!(audio, Some(Duration::from_millis(40)));
        }
        server.join().unwrap();
    }
}

#[tokio::test]
async fn protected_realtime_auth_and_reasoning_retry_only_precede_audio() {
    for auth in [RealtimeAuthMode::ApiKey, RealtimeAuthMode::Headers] {
        let listener = TcpListener::bind("127.0.0.1:0").unwrap();
        let url = format!("ws://{}/realtime", listener.local_addr().unwrap());
        let server = thread::spawn(move || {
            let (stream, _) = listener.accept().unwrap();
            stream
                .set_read_timeout(Some(Duration::from_secs(4)))
                .unwrap();
            let mut ws = accept_hdr(stream, move |req: &Request, res: Response| {
                assert!(!req.headers().contains_key("authorization"));
                if auth == RealtimeAuthMode::ApiKey {
                    assert_eq!(req.headers()["api-key"], "fixture");
                } else {
                    assert_eq!(req.headers()["x-tenant"], "tenant key");
                }
                Ok(res)
            })
            .unwrap();
            ws.send(Message::text(r#"{"type":"session.created"}"#))
                .unwrap();
            let first: Value = serde_json::from_slice(&ws.read().unwrap().into_data()).unwrap();
            assert_eq!(first["session"]["reasoning"]["effort"], "medium");
            ws.send(Message::text(r#"{"type":"error","error":{"type":"invalid_request_error","code":"unknown_parameter","param":"session.reasoning.effort"}}"#)).unwrap();
            let retry: Value = serde_json::from_slice(&ws.read().unwrap().into_data()).unwrap();
            assert_eq!(retry["type"], "session.update");
            assert!(retry["session"].get("reasoning").is_none());
            ws.send(Message::text(r#"{"type":"session.updated"}"#))
                .unwrap();
        });
        let mut options = ProviderOptions::default();
        options.realtime.auth_mode = auth;
        options.realtime.reasoning_effort = RealtimeEffort::Medium;
        let c = ProviderConnection {
            role: ProviderRole::Omni,
            channel: CloudChannel {
                advanced: options,
                service: ServiceId("openai-realtime".into()),
                endpoint: Some(url),
                model: None,
                credential: Some(CredentialRef(
                    if auth == RealtimeAuthMode::Headers {
                        "private"
                    } else {
                        "selected"
                    }
                    .into(),
                )),
            },
        };
        Cloud::new(Arc::new(Vault)).unwrap().probe(c).await.unwrap();
        server.join().unwrap();
    }
}
#[tokio::test]
async fn manual_dashscope_protocol_honors_the_model_name_and_hotword_vocabulary() {
    let listener = TcpListener::bind("127.0.0.1:0").unwrap();
    let url = format!("ws://{}/inference/", listener.local_addr().unwrap());
    let server = thread::spawn(move || {
        let (stream, _) = listener.accept().unwrap();
        stream
            .set_read_timeout(Some(Duration::from_secs(4)))
            .unwrap();
        let mut ws = accept_hdr(stream, move |req: &Request, res: Response| {
            assert_eq!(req.headers()["authorization"], "Bearer fixture");
            Ok(res)
        })
        .unwrap();
        let setup: Value = serde_json::from_slice(&ws.read().unwrap().into_data()).unwrap();
        assert_eq!(setup["header"]["action"], "run-task");
        let id = &setup["header"]["task_id"];
        assert_eq!(setup["payload"]["model"], "custom-speech-1");
        assert_eq!(setup["payload"]["parameters"]["vocabulary_id"], "vocab-1");
        let event = |event, sentence: Value| {
            Message::text(json!({"header":{"event":event,"task_id":id},"payload":{"output":{"sentence":sentence}}}).to_string())
        };
        ws.send(event("task-started", Value::Null)).unwrap();
        let audio = ws.read().unwrap();
        assert!(audio.is_binary());
        assert_eq!(audio.len(), 3200);
        ws.send(event(
            "result-generated",
            json!({"sentence_end":false,"text":"He"}),
        ))
        .unwrap();
        let end: Value = serde_json::from_slice(&ws.read().unwrap().into_data()).unwrap();
        assert_eq!(end["header"]["action"], "finish-task");
        assert_eq!(&end["header"]["task_id"], id);
        ws.send(event(
            "result-generated",
            json!({"sentence_end":true,"text":"Hello"}),
        ))
        .unwrap();
        ws.send(event("task-finished", Value::Null)).unwrap();
    });
    let c = ProviderConnection {
        role: ProviderRole::Asr,
        channel: CloudChannel {
            advanced: ProviderOptions {
                bailian_protocol: BailianProtocol::DashscopeRealtime,
                vocabulary_id: Some("vocab-1".into()),
                ..Default::default()
            },
            service: ServiceId("bailian".into()),
            model: Some(ProviderModelId("custom-speech-1".into())),
            endpoint: Some(url),
            credential: Some(CredentialRef("selected".into())),
        },
    };
    let mut stream = Cloud::new(Arc::new(Vault))
        .unwrap()
        .start(ProviderRequest {
            connection: c,
            work: ProviderWork::Recognize(RecognitionRequest {
                audio: RecognitionAudio::Complete(NormalizedPcm(vec![42; 1600])),
                language: None,
                vocabulary: vec![],
            }),
        })
        .await
        .unwrap();
    let mut texts = vec![];
    while let Some(item) = poll_fn(|cx| stream.as_mut().poll_next(cx)).await {
        if let ProviderEvent::Text(t) = item.unwrap() {
            texts.push((t.status, t.text));
        }
    }
    server.join().unwrap();
    assert_eq!(
        texts.first().unwrap(),
        &(TextStatus::Provisional, "He".into())
    );
    assert_eq!(
        texts
            .iter()
            .filter(|(s, _)| *s == TextStatus::Final)
            .count(),
        1
    );
    assert_eq!(texts.last().unwrap(), &(TextStatus::Final, "Hello".into()));
}

#[tokio::test]
async fn realtime_omni_delivers_context_and_audio_without_unsupported_text_events() {
    for service in [
        "dashscope-realtime",
        "dashscope-realtime-legacy",
        "openai-realtime",
    ] {
        let (url, server) = endpoint(service, false, true);
        let mut stream = Cloud::new(Arc::new(Vault))
            .unwrap()
            .start(ProviderRequest {
                connection: ProviderConnection {
                    role: ProviderRole::Omni,
                    channel: CloudChannel {
                        advanced: Default::default(),
                        service: ServiceId(service.into()),
                        model: None,
                        endpoint: Some(url),
                        credential: Some(CredentialRef(service.into())),
                    },
                },
                work: ProviderWork::Generate {
                    messages: vec![ProviderMessage {
                        role: MessageRole::User,
                        content: vec![
                            ProviderContent::Text("sample context".into()),
                            ProviderContent::Audio(NormalizedPcm(vec![42; 640])),
                        ],
                    }],
                    output_language: None,
                },
            })
            .await
            .unwrap();
        let mut finals = Vec::new();
        while let Some(event) = poll_fn(|cx| stream.as_mut().poll_next(cx)).await {
            if let ProviderEvent::Text(t) = event.unwrap()
                && t.status == TextStatus::Final
            {
                finals.push(t.text);
            }
        }
        server.join().unwrap();
        assert_eq!(finals, ["Hello"]);
    }
}
