use super::*;

fn server() -> RemoteInputProtocol {
    let key = Identity::generate().unwrap();
    RemoteInputProtocol::new(
        &Identity::from_pkcs8(key.pkcs8()).unwrap(),
        Arc::new(PairingStore::open(":memory:").unwrap()),
    )
    .unwrap()
}
fn phone(id: &str) -> Phone {
    Phone {
        device_id: id.into(),
        device_name: format!("手机 {id}"),
        identity: Identity::generate().unwrap(),
    }
}
fn qr(server: &RemoteInputProtocol) -> PairingPayload {
    server
        .invite(
            "pc",
            "电脑",
            4177,
            Some("eth0".into()),
            [
                "127.0.0.1",
                "::1",
                "::ffff:127.0.0.1",
                "::",
                "0.0.0.0",
                "ff02::1",
                "192.168.0.8",
                "10.1.2.3",
                "fe80::8",
                "fd00::4",
                "2001:db8::5",
                "10.1.2.3",
            ]
            .map(|ip| ip.parse().unwrap())
            .to_vec(),
        )
        .unwrap()
}
async fn connect(
    server: &RemoteInputProtocol,
    phone: &Phone,
    pin: &str,
    token: Option<&str>,
) -> Result<(Session, Session)> {
    let listener = RemoteInputProtocol::listen("127.0.0.1:0".parse()?).await?;
    let addr = listener.local_addr()?;
    let (desktop, mobile) = tokio::join!(
        async { server.handshake(listener.accept().await?.0).await },
        phone.connect(addr, pin, token)
    );
    assert_eq!(
        desktop.is_ok(),
        mobile.is_ok(),
        "desktop {:?}, mobile {:?}",
        desktop.as_ref().err(),
        mobile.as_ref().err()
    );
    Ok((desktop?, mobile?))
}
async fn pair(server: &RemoteInputProtocol, phone: &Phone) -> (Session, Session) {
    let payload = qr(server);
    connect(
        server,
        phone,
        &payload.server_public_key,
        Some(&payload.token),
    )
    .await
    .unwrap()
}
#[test]
fn qr_roundtrip_all_interfaces() {
    let mut payload = qr(&server());
    let encoded = payload.encode().unwrap();
    let decoded = PairingPayload::decode(&encoded).unwrap();
    assert_eq!(decoded.encode().unwrap(), encoded);
    assert_eq!(
        decoded
            .ips
            .iter()
            .map(ToString::to_string)
            .collect::<Vec<_>>(),
        [
            "10.1.2.3",
            "192.168.0.8",
            "2001:db8::5",
            "fd00::4",
            "fe80::8"
        ]
    );
    payload.expires_at = now().unwrap();
    assert!(PairingPayload::decode(&serde_json::to_string(&payload).unwrap()).is_err());
    assert!(PairingPayload::decode(&encoded.replace("4177,", "0,")).is_err());
}
#[test]
fn persistence_and_unique_keys() {
    let path = std::env::temp_dir().join(format!("{}.sqlite", uuid::Uuid::new_v4()));
    let store = PairingStore::open(&path).unwrap();
    store.pair("id", "phone", "key").unwrap();
    assert!(store.pair("second", "phone", "key").is_err());
    assert!(store.pair("id", "phone", "other").is_err());
    store.set_clipboard_sync_enabled("id", true).unwrap();
    let rows = store.list().unwrap();
    drop(store);
    let store = PairingStore::open(&path).unwrap();
    assert_eq!(store.list().unwrap(), rows);
    assert!(store.revoke("id").unwrap());
    drop(store);
    assert!(PairingStore::open(&path)
        .unwrap()
        .list()
        .unwrap()
        .is_empty());
    std::fs::remove_file(path).unwrap();
}
#[tokio::test]
async fn pin_expiry_rotation_and_one_time_enrollment() {
    let s = server();
    let a = phone("a");
    let b = phone("b");
    let old = qr(&s);
    let p = qr(&s);
    assert!(connect(&s, &a, &s.pin, Some(&old.token)).await.is_err());
    s.invitation.lock().as_mut().unwrap().deadline = Instant::now();
    assert!(connect(&s, &a, &s.pin, Some(&p.token)).await.is_err());
    let p = qr(&s);
    assert!(connect(&s, &a, &server().pin, Some(&p.token))
        .await
        .is_err());
    assert!(s.store.list().unwrap().is_empty());
    let (first, second) = tokio::join!(
        connect(&s, &a, &s.pin, Some(&p.token)),
        connect(&s, &b, &s.pin, Some(&p.token))
    );
    assert_ne!(first.is_ok(), second.is_ok());
    let id = s.store.list().unwrap().pop().unwrap().device_id;
    assert!(connect(&s, &phone(&id), &s.pin, None).await.is_err());
}
#[tokio::test]
async fn revoke_is_independent_and_repair_does_not_revive_old_session() {
    let s = server();
    let a = phone("a");
    let b = phone("b");
    let (mut old, mut mobile) = pair(&s, &a).await;
    let (mut live, mut sender) = pair(&s, &b).await;
    mobile.send(&Frame::Heartbeat).await.unwrap();
    assert!(s.store.revoke("a").unwrap());
    assert!(connect(&s, &a, &s.pin, None).await.is_err());
    pair(&s, &a).await;
    assert!(old.receive().await.is_err());
    sender.send(&Frame::Heartbeat).await.unwrap();
    assert_eq!(live.receive().await.unwrap(), Frame::Heartbeat);
    connect(&s, &b, &s.pin, None).await.unwrap();
}
#[tokio::test]
async fn encrypted_text_and_live_clipboard_permissions() {
    let s = server();
    let a = phone("a");
    let (mut d, mut m) = pair(&s, &a).await;
    assert_eq!(
        d.stream.as_ref().unwrap().get_ref().1.protocol_version(),
        Some(rustls::ProtocolVersion::TLSv1_3)
    );
    for frame in [
        Frame::Preedit("ni".into()),
        Frame::CommitText("你🙂".into()),
        Frame::Heartbeat,
    ] {
        m.send(&frame).await.unwrap();
        assert_eq!(d.receive().await.unwrap(), frame);
    }
    let clip = Frame::ClipboardSync("private".into());
    assert!(!s.store.list().unwrap()[0].clipboard_sync_enabled);
    m.send(&clip).await.unwrap();
    assert!(d.receive().await.is_err());
    let (mut d, mut m) = connect(&s, &a, &s.pin, None).await.unwrap();
    s.store.set_clipboard_sync_enabled("a", true).unwrap();
    m.send(&clip).await.unwrap();
    assert_eq!(d.receive().await.unwrap(), clip);
    d.send(&clip).await.unwrap();
    assert_eq!(m.receive().await.unwrap(), clip);
    let (mut other, _) = pair(&s, &phone("b")).await;
    assert!(other.send(&clip).await.is_err());
    s.store.set_clipboard_sync_enabled("a", false).unwrap();
    assert!(d.send(&clip).await.is_err());
}
#[tokio::test]
async fn tls_ciphertext_hides_text_and_rejects_tampering() {
    use std::io::Write;
    let s = server();
    let (mut desktop, mut mobile) = pair(&s, &phone("a")).await;
    let Stream::Client(client) = mobile.stream.as_mut().unwrap() else {
        unreachable!()
    };
    let (socket, tls) = client.get_mut();
    let secret = "confidential text";
    let body = serde_json::to_vec(&Packet {
        seq: 0,
        frame: Frame::CommitText(secret.into()),
    })
    .unwrap();
    let mut plaintext = (body.len() as u32).to_be_bytes().to_vec();
    plaintext.extend(body);
    tls.writer().write_all(&plaintext).unwrap();
    let mut wire = Vec::new();
    while tls.wants_write() {
        tls.write_tls(&mut wire).unwrap();
    }
    assert!(!wire.windows(secret.len()).any(|w| w == secret.as_bytes()));
    *wire.last_mut().unwrap() ^= 1;
    socket.write_all(&wire).await.unwrap();
    let error = desktop.receive().await.unwrap_err();
    assert_eq!(
        error.downcast_ref::<std::io::Error>().unwrap().kind(),
        std::io::ErrorKind::InvalidData
    );
}

#[tokio::test]
async fn rejects_replay_gaps_and_oversized_records() {
    let s = server();
    let a = phone("a");
    pair(&s, &a).await;
    for seq in [0, 2] {
        let (mut d, mut m) = connect(&s, &a, &s.pin, None).await.unwrap();
        m.send(&Frame::Heartbeat).await.unwrap();
        d.receive().await.unwrap();
        m.tx = seq;
        m.send(&Frame::Heartbeat).await.unwrap();
        assert!(d
            .receive()
            .await
            .unwrap_err()
            .to_string()
            .contains("sequence"));
        assert!(d.receive().await.is_err());
    }
    let (mut d, mut m) = connect(&s, &a, &s.pin, None).await.unwrap();
    let stream = m.stream.as_mut().unwrap();
    stream.write_u32(u32::MAX).await.unwrap();
    stream.flush().await.unwrap();
    assert!(d.receive().await.unwrap_err().to_string().contains("size"));
}
