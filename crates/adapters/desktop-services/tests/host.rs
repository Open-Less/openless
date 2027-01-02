use openless_assist_contract::*;
use openless_desktop_services::*;
use openless_lifecycle_contract::*;
use openless_remote_contract::*;
use openless_values::{LocationId, OperationId};

#[tokio::test]
async fn coding_actions_are_bound_to_picked_workspaces_and_mcp_requires_an_endpoint() {
    let actions = Actions::default();
    let request = |workspace| AuthorizedAction {
        proposal: ActionProposal {
            operation: OperationId(3),
            action: Action::CodingAgent {
                instruction: "pwd".into(),
                workspace,
            },
            risk: Risk::ReadOnly,
        },
        authorization: Authorization::Policy,
    };
    assert_eq!(
        actions.execute(request(LocationId(0))).await,
        Err(AssistError::Unauthorized)
    );
    let dir = tempfile::tempdir().unwrap();
    let approved = actions.grant(dir.path()).unwrap();
    assert_eq!(
        actions.execute(request(approved)).await.unwrap().trim(),
        dir.path().canonicalize().unwrap().to_str().unwrap()
    );
    assert_eq!(
        actions.check("file:///invalid".into(), "tool".into()).await,
        Ok(ServerHealth::Unreachable)
    );
}

#[tokio::test]
async fn isolated_mode_keeps_updates_offline_and_remote_disabled_by_default() {
    let updates = Updates::new(env!("CARGO_PKG_VERSION"), true, ("test", ".test"), |_| {
        panic!("offline installation")
    });
    updates.policy().unwrap();
    assert!(matches!(
        updates.latest(UpdateChannel::Beta).await,
        Err(UpdateError::Offline)
    ));
    let remote = Remote::new(true);
    assert!(!remote.status().await.unwrap().running);
    let pin = remote.pairing_pin().unwrap();
    assert_eq!(pin.0.len(), 6);
    assert!(pin.0.iter().all(u8::is_ascii_digit));
}

#[tokio::test]
async fn remote_https_certificate_and_websocket_cover_one_revocable_phone_session() {
    use futures_util::{SinkExt, StreamExt};
    use openless_domain_remote::FrameCodec;
    use openless_values::{NormalizedPcm, SequenceNo};
    use serde_json::{Value, json};
    use sha2::{Digest, Sha256};
    use std::{future::poll_fn, sync::Arc, time::Duration};
    use tokio_rustls::rustls::{ClientConfig, RootCertStore};
    use tokio_tungstenite::{
        Connector, connect_async_tls_with_config,
        tungstenite::{Message, client::IntoClientRequest},
    };
    let remote = Remote::new(true);
    remote
        .configure(RemoteConfig {
            enabled: true,
            port: 0,
            ..Default::default()
        })
        .await
        .unwrap();
    let state = remote.status().await.unwrap();
    let url = &state.urls[0];
    let untrusted = reqwest::Client::builder()
        .no_proxy()
        .danger_accept_invalid_certs(true)
        .build()
        .unwrap();
    let ca = untrusted
        .get(format!("{url}/cert.cer"))
        .send()
        .await
        .unwrap()
        .error_for_status()
        .unwrap()
        .bytes()
        .await
        .unwrap();
    assert_eq!(
        Some(format!("{:X}", Sha256::digest(&ca))),
        state.fingerprint
    );
    let mut roots = RootCertStore::empty();
    roots.add(ca.to_vec().into()).unwrap();
    let trusted = reqwest::Client::builder()
        .no_proxy()
        .add_root_certificate(reqwest::Certificate::from_der(&ca).unwrap())
        .build()
        .unwrap();
    for file in ["/", "/app.js", "/icon.png", "/cert.mobileconfig"] {
        let response = trusted
            .get(format!("{url}{file}"))
            .send()
            .await
            .unwrap()
            .error_for_status()
            .unwrap();
        assert!(!response.bytes().await.unwrap().is_empty());
    }
    #[allow(deprecated)]
    let tls = ClientConfig::builder_with_provider(Arc::new(
        tokio_rustls::rustls::crypto::ring::default_provider(),
    ))
    .with_safe_default_protocol_versions()
    .unwrap()
    .with_root_certificates(roots)
    .with_no_client_auth();
    let mut request = format!("{}/ws", url.replace("https://", "wss://"))
        .into_client_request()
        .unwrap();
    request.headers_mut().insert("origin", url.parse().unwrap());
    let mut incoming = remote.incoming();
    let (mut phone, _) =
        connect_async_tls_with_config(request, None, true, Some(Connector::Rustls(Arc::new(tls))))
            .await
            .unwrap();
    let read = |m: Message| serde_json::from_str::<Value>(m.to_text().unwrap()).unwrap();
    tokio::time::timeout(Duration::from_secs(10),async {
        phone.send(Message::text(json!({"type":"hello","pin":"061234"}).to_string())).await.unwrap();
        let RemoteInput::Pair(pair)=poll_fn(|cx|incoming.as_mut().poll_next(cx)).await.unwrap().unwrap() else {panic!()};
        assert_eq!(pair.pin.0.as_ref(),b"061234");
        remote.send(RemoteReply::Pairing{operation:pair.operation,decision:PairingDecision::Accepted}).await.unwrap();
        assert_eq!(read(phone.next().await.unwrap().unwrap())["ok"],true);
        phone.send(Message::text(r#"{"type":"set_insert","value":false}"#)).await.unwrap();
        phone.send(Message::text(r#"{"type":"start"}"#)).await.unwrap();
        let RemoteInput::Start(source)=poll_fn(|cx|incoming.as_mut().poll_next(cx)).await.unwrap().unwrap() else {panic!()};
        assert!(!remote.insert_on_host(source).unwrap());
        remote.send(RemoteReply::Acknowledge{source,next_sequence:SequenceNo(0)}).await.unwrap();
        let started=read(phone.next().await.unwrap().unwrap());
        let token=uuid::Uuid::parse_str(started["sessionId"].as_str().unwrap()).unwrap();
        let packet=FrameCodec::new(source,*token.as_bytes()).encode(SequenceNo(0),&NormalizedPcm(vec![122,43])).unwrap();
        phone.send(Message::Binary(packet.into())).await.unwrap();
        assert!(matches!(poll_fn(|cx|incoming.as_mut().poll_next(cx)).await.unwrap(),Ok(RemoteInput::Audio{frame,..}) if frame.samples.len()==2));
        phone.send(Message::text(r#"{"type":"stop"}"#)).await.unwrap();
        assert!(matches!(poll_fn(|cx|incoming.as_mut().poll_next(cx)).await.unwrap(),Ok(RemoteInput::End{next_sequence:SequenceNo(1),..})));
        assert_eq!(read(phone.next().await.unwrap().unwrap())["kind"],"transcribing");
        remote.send(RemoteReply::Completed{source,text:"synthetic".into(),inserted:false}).await.unwrap();
        assert_eq!(read(phone.next().await.unwrap().unwrap())["text"],"synthetic");
        assert_eq!(read(phone.next().await.unwrap().unwrap())["insertedChars"],0);
        remote.revoke(source.peer).await.unwrap();
        assert!(remote.status().await.unwrap().devices.is_empty());
        assert_eq!(remote.insert_on_host(source),Err(RemoteError::SessionExpired));
        remote.configure(RemoteConfig::default()).await.unwrap();
        assert!(!remote.status().await.unwrap().running);
    }).await.unwrap();
}
