use openless_credentials_contract::*;
use openless_desktop_services::*;

#[derive(Default)]
struct Items(std::sync::Mutex<std::collections::HashMap<String, Box<[u8]>>>);

impl SecureItems for Items {
    fn read(&self, key: ItemKey) -> VaultResult<'_, ProtectedValue> {
        Box::pin(async move {
            self.0
                .lock()
                .unwrap()
                .get(&key.account)
                .cloned()
                .map(ProtectedValue)
                .ok_or(CredentialError::Missing)
        })
    }
    fn write(&self, key: ItemKey, value: ProtectedValue) -> VaultResult<'_, ()> {
        Box::pin(async move {
            self.0.lock().unwrap().insert(key.account, value.0);
            Ok(())
        })
    }
    fn remove(&self, key: ItemKey) -> VaultResult<'_, ()> {
        Box::pin(async move {
            self.0.lock().unwrap().remove(&key.account);
            Ok(())
        })
    }
}
use openless_lifecycle_contract::*;
use openless_remote_contract::*;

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
    let items = Arc::new(Items::default());
    let remote = Remote::new(true).with_identity(items.clone(), "fixture".into());
    let config = RemoteConfig {
        enabled: true,
        port: 0,
        ..Default::default()
    };
    remote.configure(config.clone()).await.unwrap();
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
    let tls = Arc::new(tls);
    let connect = |url: &str, cookie: Option<&str>| {
        let mut request = format!("{}/ws", url.replace("https://", "wss://"))
            .into_client_request()
            .unwrap();
        request.headers_mut().insert("origin", url.parse().unwrap());
        if let Some(cookie) = cookie {
            request
                .headers_mut()
                .insert("cookie", cookie.parse().unwrap());
        }
        connect_async_tls_with_config(request, None, true, Some(Connector::Rustls(tls.clone())))
    };
    let mut incoming = remote.incoming();
    let (mut phone, handshake) = connect(url, None).await.unwrap();
    assert!(
        handshake.headers().contains_key("set-cookie"),
        "browser must receive a reconnect credential"
    );
    let header = handshake.headers()["set-cookie"].to_str().unwrap();
    for flag in ["HttpOnly", "Secure", "SameSite=Strict", "Path=/"] {
        assert!(header.split("; ").any(|v| v == flag));
    }
    let cookie = header.split(';').next().unwrap();
    let read = |m: Message| serde_json::from_str::<Value>(m.to_text().unwrap()).unwrap();
    let write = |data: Value| Message::text(data.to_string());
    async fn event(
        incoming: &mut openless_values::BoxStream<'static, Result<RemoteInput, RemoteError>>,
    ) -> RemoteInput {
        poll_fn(|cx| incoming.as_mut().poll_next(cx))
            .await
            .unwrap()
            .unwrap()
    }
    tokio::time::timeout(Duration::from_secs(10),async {
        phone.send(write(json!({"type":"hello","pin":"061234"}))).await.unwrap();
        let RemoteInput::Pair(pair)=event(&mut incoming).await else {panic!()};
        assert_eq!(pair.pin.0.as_ref(),b"061234");
        assert_eq!(pair.origin,Some(std::net::Ipv4Addr::LOCALHOST.into()));
        remote.send(RemoteReply::Pairing{operation:pair.operation,decision:PairingDecision::Accepted}).await.unwrap();
        assert_eq!(read(phone.next().await.unwrap().unwrap())["ok"],true);

        phone.send(write(json!({"type":"start"}))).await.unwrap();
        let RemoteInput::Start(first)=event(&mut incoming).await else {panic!()};
        remote.send(RemoteReply::Acknowledge{source:first,next_sequence:SequenceNo(0)}).await.unwrap();
        assert_eq!(read(phone.next().await.unwrap().unwrap())["type"],"started");
        phone.send(write(json!({"type":"cancel"}))).await.unwrap();
        assert!(matches!(event(&mut incoming).await,RemoteInput::Cancel(s) if s==first));
        assert_eq!(remote.insert_on_host(first),Err(RemoteError::SessionExpired));

        phone.send(write(json!({"type":"set_insert","value":false}))).await.unwrap();
        phone.send(write(json!({"type":"start"}))).await.unwrap();
        let RemoteInput::Start(source)=event(&mut incoming).await else {panic!()};
        assert!(!remote.insert_on_host(source).unwrap());
        remote.send(RemoteReply::Acknowledge{source,next_sequence:SequenceNo(0)}).await.unwrap();
        let started=read(phone.next().await.unwrap().unwrap());
        let token=uuid::Uuid::parse_str(started["sessionId"].as_str().unwrap()).unwrap();
        let packet=FrameCodec::new(source,*token.as_bytes()).encode(SequenceNo(0),&NormalizedPcm(vec![122,43])).unwrap();
        phone.send(Message::Binary(packet.into())).await.unwrap();
        assert!(matches!(event(&mut incoming).await,RemoteInput::Audio{frame,..} if frame.samples.len()==2));
        phone.send(write(json!({"type":"stop"}))).await.unwrap();
        assert!(matches!(event(&mut incoming).await,RemoteInput::End{next_sequence:SequenceNo(1),..}));
        assert_eq!(read(phone.next().await.unwrap().unwrap())["kind"],"transcribing");
        let recover = json!({"type":"recover","sessionId":started["sessionId"],"recoveryKey":started["recoveryKey"]});
        phone.send(write(recover.clone())).await.unwrap();
        assert_eq!(read(phone.next().await.unwrap().unwrap())["recovery"]["kind"],"pending");
        remote.send(RemoteReply::Completed{source,text:"synthetic".into(),inserted:false}).await.unwrap();
        assert_eq!(read(phone.next().await.unwrap().unwrap())["text"],"synthetic");
        assert_eq!(read(phone.next().await.unwrap().unwrap())["insertedChars"],0);
        phone.close(None).await.unwrap();
        assert!(matches!(event(&mut incoming).await,RemoteInput::Disconnected(peer) if peer==source.peer));

        let (mut phone,_) = connect(url,Some(cookie)).await.unwrap();
        let hello = || write(json!({"type":"hello","pin":""}));
        phone.send(hello()).await.unwrap();
        let RemoteInput::Resume{operation,peer} = event(&mut incoming).await else {panic!()};
        assert_eq!(peer,source.peer);
        remote.send(RemoteReply::Pairing{operation,decision:PairingDecision::Accepted}).await.unwrap();
        assert_eq!(read(phone.next().await.unwrap().unwrap())["ok"],true);
        phone.send(write(json!({"type":"recover","sessionId":started["sessionId"]}))).await.unwrap();
        assert_eq!(read(phone.next().await.unwrap().unwrap())["recovery"]["kind"],"unavailable");
        phone.send(write(recover)).await.unwrap();
        assert_eq!(read(phone.next().await.unwrap().unwrap())["recovery"],json!({"kind":"completed","text":"synthetic"}));
        remote.configure(RemoteConfig::default()).await.unwrap();
        assert!(!remote.status().await.unwrap().running);

        let remote = Remote::new(true).with_identity(items,"fixture".into());
        remote.configure(config).await.unwrap();
        let restored = remote.status().await.unwrap();
        assert_eq!(restored.fingerprint,state.fingerprint);
        assert_eq!(restored.devices[0].id,peer);
        let mut incoming = remote.incoming();
        let (mut phone,_) = connect(&restored.urls[0],Some(cookie)).await.unwrap();
        phone.send(hello()).await.unwrap();
        let RemoteInput::Resume{operation,peer:remembered} = event(&mut incoming).await else {panic!()};
        assert_eq!(remembered,peer);
        remote.send(RemoteReply::Pairing{operation,decision:PairingDecision::Accepted}).await.unwrap();
        assert_eq!(read(phone.next().await.unwrap().unwrap())["ok"],true);
        remote.revoke(source.peer).await.unwrap();
        assert!(remote.status().await.unwrap().devices.is_empty());
        assert_eq!(remote.insert_on_host(source),Err(RemoteError::SessionExpired));
        let (mut phone,_) = connect(&restored.urls[0],Some(cookie)).await.unwrap();
        phone.send(hello()).await.unwrap();
        assert_eq!(read(phone.next().await.unwrap().unwrap())["ok"],false);

        let (mut phone,_) = connect(&restored.urls[0],None).await.unwrap();
        phone.send(write(json!({"type":"hello","pin":"061234"}))).await.unwrap();
        let RemoteInput::Pair(pair)=event(&mut incoming).await else {panic!()};
        remote.send(RemoteReply::Pairing{operation:pair.operation,decision:PairingDecision::Locked}).await.unwrap();
        assert_eq!(read(phone.next().await.unwrap().unwrap()),json!({"type":"auth","ok":false,"reason":"locked"}));
    }).await.unwrap();
}
