use openless_adapter_providers::Cloud;
use openless_credentials_contract::*;
use openless_providers_contract::*;
use openless_values::{AudioFrame, MonotonicTick, SequenceNo, Stream};
use std::{future::poll_fn, net::TcpListener, sync::Arc, thread, time::Duration};
use std::{
    pin::Pin,
    task::{Context, Poll},
};
use tokio_tungstenite::tungstenite::{
    Message, accept_hdr,
    handshake::server::{Request, Response},
};

struct Keys;
impl CredentialVault for Keys {
    fn store(&self, _: SecretPurpose, _: ProtectedInput) -> VaultResult<'_, CredentialRef> {
        unreachable!()
    }
    fn remove(&self, _: CredentialRef) -> VaultResult<'_, ()> {
        unreachable!()
    }
    fn resolve(&self, key: CredentialRef) -> VaultResult<'_, ProtectedValue> {
        Box::pin(async move {
            let bytes = match key.0.as_str() {
                "pair" => {
                    br#"{"appKey":"app","accessKey":"access","resourceId":"custom-resource"}"#
                        .as_slice()
                }
                "token" => b"demo",
                _ => br#"{"appKey":"app"}"#,
            };
            Ok(ProtectedValue(bytes.into()))
        })
    }
}
fn connection(endpoint: String, key: &str) -> ProviderConnection {
    ProviderConnection {
        role: ProviderRole::Asr,
        channel: CloudChannel {
            advanced: ProviderOptions {
                headers: vec![("X-Tenant".into(), "workspace".into())],
                ..Default::default()
            },
            service: ServiceId("volcengine".into()),
            endpoint: Some(endpoint),
            credential: Some(CredentialRef(key.into())),
            model: None,
        },
    }
}
fn frame(kind: u8, sequence: i32, data: &[u8]) -> Message {
    let mut bytes = vec![0x11, kind, 0x10, 0];
    bytes.extend(sequence.to_be_bytes());
    bytes.extend((data.len() as u32).to_be_bytes());
    bytes.extend(data);
    Message::Binary(bytes.into())
}
fn serve(pair: bool) -> (String, thread::JoinHandle<()>) {
    let listener = TcpListener::bind("127.0.0.1:0").unwrap();
    let endpoint = format!("ws://{}/sauc", listener.local_addr().unwrap());
    let server = thread::spawn(move || {
        let (stream, _) = listener.accept().unwrap();
        stream
            .set_read_timeout(Some(Duration::from_secs(5)))
            .unwrap();
        let mut socket = accept_hdr(stream, move |request: &Request, response: Response| {
            let h = request.headers();
            assert_eq!(h["x-tenant"], "workspace");
            assert!(!h.contains_key("authorization"));
            if pair {
                assert_eq!(h["x-api-app-key"], "app");
                assert_eq!(h["x-api-access-key"], "access");
                assert_eq!(h["x-api-resource-id"], "custom-resource");
                assert!(!h.contains_key("x-api-key"));
            } else {
                assert_eq!(h["x-api-key"], "demo");
                assert_eq!(h["x-api-resource-id"], "volc.seedasr.sauc.duration");
                assert!(!h.contains_key("x-api-access-key"));
            }
            assert_ne!(h["x-api-request-id"], h["x-api-connect-id"]);
            Ok(response)
        })
        .unwrap();
        let setup = socket.read().unwrap().into_data();
        assert_eq!(&setup[..8], &[0x11, 0x11, 0x10, 0, 0, 0, 0, 1]);
        let doc: serde_json::Value = serde_json::from_slice(&setup[12..]).unwrap();
        assert_eq!(doc["audio"]["rate"], 16000);
        assert_eq!(doc["request"]["model_name"], "bigmodel");
        if pair {
            assert!(
                doc["request"]["context"]
                    .as_str()
                    .unwrap()
                    .contains("Codex")
            );
        }
        let mut samples = 0;
        let mut seq = 2i32;
        loop {
            let packet = socket.read().unwrap().into_data();
            let id = i32::from_be_bytes(packet[4..8].try_into().unwrap());
            let len = u32::from_be_bytes(packet[8..12].try_into().unwrap()) as usize;
            assert_eq!(packet.len(), 12 + len);
            if packet[1] == 0x23 {
                assert_eq!(id, -seq);
                assert_eq!(len, 0);
                break;
            }
            assert_eq!(packet[1], 0x21);
            assert_eq!(id, seq);
            assert!(len <= 6400);
            if pair {
                assert_eq!(&packet[12..14], &[2, 1]);
            }
            samples += len / 2;
            if pair && seq == 2 {
                socket
                    .send(frame(0x91, 1, br#"{"result":[{"text":"Hi"}]}"#))
                    .unwrap();
            }
            seq += 1;
        }
        if pair {
            assert_eq!(samples, 3300);
            socket
                .send(frame(0x93, -2, br#"{"result":{"text":"Hi Codex"}}"#))
                .unwrap();
        } else {
            assert!(samples > 0);
            socket
                .send(frame(0xf0, 45000081, b"packet timeout"))
                .unwrap();
        }
    });
    (endpoint, server)
}

struct Live(tokio::sync::mpsc::Receiver<AudioFrame>);
impl Stream for Live {
    type Item = Result<AudioFrame, ProviderError>;
    fn poll_next(mut self: Pin<&mut Self>, cx: &mut Context<'_>) -> Poll<Option<Self::Item>> {
        self.0.poll_recv(cx).map(|frame| frame.map(Ok))
    }
}
fn audio(seq: u64, n: usize) -> AudioFrame {
    AudioFrame {
        sequence: SequenceNo(seq),
        timestamp: MonotonicTick(seq * 200_000_000),
        sample_rate: 16000.try_into().unwrap(),
        channels: 1.try_into().unwrap(),
        discontinuity: false,
        samples: vec![258.0 / 32768.0; n],
    }
}

#[tokio::test]
async fn legacy_app_pair_streams_pcm_with_vocabulary_and_replacing_updates() {
    let cloud = Cloud::new(Arc::new(Keys)).unwrap();
    let trace = cloud.hotword_trace(TraceControl::Start).unwrap().unwrap();
    assert!(trace.requests.is_empty());
    let (endpoint, server) = serve(true);
    let (input, rx) = tokio::sync::mpsc::channel(1);
    input.send(audio(0, 3200)).await.unwrap();
    let work = ProviderWork::Recognize(RecognitionRequest {
        audio: RecognitionAudio::Live(Box::pin(Live(rx))),
        language: None,
        vocabulary: vec!["Codex".into(), "codex".into(), "   ".into()],
    });
    let mut events = cloud
        .start(ProviderRequest {
            connection: connection(endpoint, "pair"),
            work,
        })
        .await
        .unwrap();
    let provisional = tokio::time::timeout(
        Duration::from_secs(3),
        poll_fn(|cx| events.as_mut().poll_next(cx)),
    )
    .await
    .unwrap();
    assert!(
        matches!(provisional,Some(Ok(ProviderEvent::Text(t))) if t.status==TextStatus::Provisional && t.text=="Hi")
    );
    let captured = cloud
        .hotword_trace(TraceControl::Read(trace.generation))
        .unwrap()
        .unwrap();
    assert_eq!(captured.requests.len(), 1);
    assert_eq!(captured.requests[0].sent, ["Codex"]);
    assert_eq!(captured.requests[0].candidate_count, 3);
    assert!(
        Cloud::new(Arc::new(Keys))
            .unwrap()
            .hotword_trace(TraceControl::Read(trace.generation))
            .unwrap()
            .is_none()
    );
    cloud
        .hotword_trace(TraceControl::Stop(trace.generation))
        .unwrap();
    assert!(
        cloud
            .hotword_trace(TraceControl::Read(trace.generation))
            .unwrap()
            .is_none()
    );
    input.send(audio(1, 100)).await.unwrap();
    drop(input);
    let mut updates = Vec::new();
    while let Some(event) = poll_fn(|cx| events.as_mut().poll_next(cx)).await {
        if let ProviderEvent::Text(t) = event.unwrap() {
            updates.push((t.status, t.text));
        }
    }
    server.join().unwrap();
    assert_eq!(updates, [(TextStatus::Final, "Hi Codex".into())]);
}
#[tokio::test]
async fn api_key_probe_maps_wire_timeout_and_rejects_incomplete_pairs() {
    let cloud = Cloud::new(Arc::new(Keys)).unwrap();
    let (endpoint, server) = serve(false);
    assert_eq!(
        cloud.probe(connection(endpoint.clone(), "token")).await,
        Err(ProviderError::Timeout)
    );
    server.join().unwrap();
    assert_eq!(
        cloud.probe(connection(endpoint, "incomplete")).await,
        Err(ProviderError::Authentication)
    );
}
