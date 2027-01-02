//! Explicit Linux /ws text channel, independent of /native/v1 microphone pairing.
use futures_util::{SinkExt, StreamExt};
use rustls::{
    client::danger::{HandshakeSignatureValid, ServerCertVerified, ServerCertVerifier},
    pki_types::{CertificateDer, ServerName, UnixTime},
    DigitallySignedStruct, SignatureScheme,
};
use serde_json::{json, Value};
use sha2::{Digest, Sha256};
use std::{
    net::SocketAddrV4,
    sync::{Arc, OnceLock},
    time::Duration,
};
use tokio::{
    net::TcpStream,
    sync::{mpsc, oneshot, Mutex},
    time::timeout,
};
use tokio_tungstenite::{
    tungstenite::{protocol::WebSocketConfig, Message},
    WebSocketStream,
};

#[derive(Debug)]
struct PinnedCa([u8; 32]);
impl ServerCertVerifier for PinnedCa {
    fn verify_server_cert(
        &self,
        leaf: &CertificateDer<'_>,
        chain: &[CertificateDer<'_>],
        name: &ServerName<'_>,
        ocsp: &[u8],
        now: UnixTime,
    ) -> Result<ServerCertVerified, rustls::Error> {
        // Only the QR-authenticated root is trusted. Still require a valid leaf for this IP.
        let [ca] = chain else {
            return Err(rustls::Error::General("missing pairing CA".into()));
        };
        if <[u8; 32]>::from(Sha256::digest(ca.as_ref())) != self.0 {
            return Err(rustls::Error::General("wrong pairing CA".into()));
        }
        let mut roots = rustls::RootCertStore::empty();
        roots.add(ca.clone())?;
        rustls::client::WebPkiServerVerifier::builder_with_provider(
            Arc::new(roots),
            Arc::new(rustls::crypto::ring::default_provider()),
        )
        .build()
        .map_err(|_| rustls::Error::General("invalid pairing CA".into()))?
        .verify_server_cert(leaf, &[], name, ocsp, now)
    }
    fn verify_tls12_signature(
        &self,
        msg: &[u8],
        cert: &CertificateDer<'_>,
        sig: &DigitallySignedStruct,
    ) -> Result<HandshakeSignatureValid, rustls::Error> {
        rustls::crypto::verify_tls12_signature(
            msg,
            cert,
            sig,
            &rustls::crypto::ring::default_provider().signature_verification_algorithms,
        )
    }
    fn verify_tls13_signature(
        &self,
        msg: &[u8],
        cert: &CertificateDer<'_>,
        sig: &DigitallySignedStruct,
    ) -> Result<HandshakeSignatureValid, rustls::Error> {
        rustls::crypto::verify_tls13_signature(
            msg,
            cert,
            sig,
            &rustls::crypto::ring::default_provider().signature_verification_algorithms,
        )
    }
    fn supported_verify_schemes(&self) -> Vec<SignatureScheme> {
        rustls::crypto::ring::default_provider()
            .signature_verification_algorithms
            .supported_schemes()
    }
}

type Socket = WebSocketStream<tokio_rustls::client::TlsStream<TcpStream>>;
type ResultOf<T> = Result<T, &'static str>;
type Request = (String, oneshot::Sender<ResultOf<()>>);
const LIMIT: Duration = Duration::from_secs(10);

fn pairing(args: &Value) -> ResultOf<(SocketAddrV4, PinnedCa, &str)> {
    let addr: SocketAddrV4 = args["endpoint"]
        .as_str()
        .unwrap_or_default()
        .parse()
        .map_err(|_| "invalid endpoint")?;
    if !addr.ip().is_private() || addr.port() == 0 {
        return Err("invalid endpoint");
    }
    let mut fingerprint = [0; 32];
    hex::decode_to_slice(
        args["fingerprint"].as_str().unwrap_or_default(),
        &mut fingerprint,
    )
    .map_err(|_| "invalid fingerprint")?;
    let pin = args["pin"].as_str().unwrap_or_default();
    if pin.len() != 6 || !pin.bytes().all(|b| b.is_ascii_digit()) {
        return Err("invalid PIN");
    }
    Ok((addr, PinnedCa(fingerprint), pin))
}
async fn connect(args: &Value) -> ResultOf<Socket> {
    let (addr, ca, pin) = pairing(args)?;
    authenticate(addr, ca, pin, args).await
}
async fn authenticate(
    addr: SocketAddrV4,
    ca: PinnedCa,
    pin: &str,
    args: &Value,
) -> ResultOf<Socket> {
    let config = rustls::ClientConfig::builder_with_provider(Arc::new(
        rustls::crypto::ring::default_provider(),
    ))
    .with_safe_default_protocol_versions()
    .map_err(|_| "TLS unavailable")?
    .dangerous()
    .with_custom_certificate_verifier(Arc::new(ca))
    .with_no_client_auth();
    let tcp = TcpStream::connect(addr)
        .await
        .map_err(|_| "computer unavailable")?;
    let tls = tokio_rustls::TlsConnector::from(Arc::new(config))
        .connect(ServerName::IpAddress((*addr.ip()).into()), tcp)
        .await
        .map_err(|_| "certificate verification failed")?;
    let config = WebSocketConfig::default()
        .max_message_size(Some(16384))
        .max_frame_size(Some(16384));
    let (mut socket, _) =
        tokio_tungstenite::client_async_with_config(format!("wss://{addr}/ws"), tls, Some(config))
            .await
            .map_err(|_| "upgrade failed")?;
    let name = args["deviceName"]
        .as_str()
        .filter(|s| s.len() <= 64 && !s.chars().any(char::is_control))
        .unwrap_or("HarmonyOS");
    let auth = exchange(
        &mut socket,
        json!({"type":"hello","pin":pin,"deviceName":name,"commit_text":true}),
    )
    .await?;
    check_auth(&auth)?;
    Ok(socket)
}
fn check_auth(auth: &Value) -> ResultOf<()> {
    if auth["type"] != "auth" || auth["ok"] != true {
        return Err("pairing rejected");
    }
    if auth["commit_text"] != true {
        return Err("text unsupported");
    }
    Ok(())
}
async fn exchange(socket: &mut Socket, request: Value) -> ResultOf<Value> {
    socket
        .send(Message::Text(request.to_string().into()))
        .await
        .map_err(|_| "send failed")?;
    loop {
        match socket.next().await {
            Some(Ok(Message::Text(text))) => {
                return serde_json::from_str(text.as_str()).map_err(|_| "invalid response")
            }
            Some(Ok(Message::Ping(_) | Message::Pong(_))) => continue,
            _ => return Err("connection lost"),
        }
    }
}
fn check_ack(reply: &Value, id: &str) -> ResultOf<()> {
    if reply["type"] != "commit_text_ack" || reply["id"] != id {
        return Err("text not confirmed");
    }
    if reply["ok"] == false && matches!(reply["reason"].as_str(),
        Some("target-unavailable" | "not-authorized" | "busy" | "invalid-request")) {
        return Err("text rejected");
    }
    if reply["ok"] != true || !reply["reason"].is_null() {
        return Err("text not confirmed");
    }
    Ok(())
}
// Read while idle to answer Linux keepalives and notice revocations. No retry:
// if the ACK is lost the desktop may already have inserted the text.
async fn serve(mut socket: Socket, mut requests: mpsc::Receiver<Request>) {
    // Linux deduplicates by client IP across reconnects and app restarts.
    let random = rustls::crypto::ring::default_provider().secure_random;
    loop {
        tokio::select! {
            frame = socket.next() => match frame {
                Some(Ok(Message::Ping(_) | Message::Pong(_))) => continue,
                _ => return,
            },
            request = requests.recv() => {
                let Some((text, reply)) = request else { return };
                let mut bytes = [0; 16];
                if random.fill(&mut bytes).is_err() { return }
                let id = hex::encode(bytes);
                let message = json!({"type":"commit_text","id":id,"text":text});
                let result = timeout(LIMIT, exchange(&mut socket, message))
                    .await.unwrap_or(Err("ACK timeout")).and_then(|ack| check_ack(&ack, &id));
                if reply.send(result).is_err() || result.is_err() { return }
            }
        }
    }
}
fn valid_text(s: &str) -> bool {
    s.len() <= 4096
        && (s == " " || !s.trim().is_empty())
        && !s
            .chars()
            .any(|c| c.is_control() || matches!(c, '\u{2028}' | '\u{2029}'))
}
struct Session {
    endpoint: String,
    fingerprint: String,
    tx: mpsc::Sender<Request>,
}
impl Session {
    fn matches(&self, args: &Value) -> bool {
        args["endpoint"] == self.endpoint && args["fingerprint"] == self.fingerprint
    }
}
fn operation_payload(args: &Value) -> ResultOf<&str> {
    match args["action"].as_str() {
        Some("backspace") if args.get("text").is_none() => Ok("\u{8}"),
        Some("send") => args["text"]
            .as_str()
            .filter(|s| valid_text(s))
            .ok_or("invalid text"),
        _ => Err("invalid remote text action"),
    }
}
async fn invoke(args: Value) -> ResultOf<Value> {
    static SESSION: Mutex<Option<Session>> = Mutex::const_new(None);
    let mut session = SESSION.lock().await;
    match args["action"].as_str() {
        Some("connect") => {
            *session = None;
            let socket = timeout(LIMIT, connect(&args))
                .await
                .map_err(|_| "pairing timeout")??;
            let (tx, rx) = mpsc::channel(1);
            tokio::spawn(serve(socket, rx));
            *session = Some(Session {
                endpoint: args["endpoint"].as_str().unwrap_or_default().into(),
                fingerprint: args["fingerprint"].as_str().unwrap_or_default().into(),
                tx,
            });
        }
        Some("disconnect") => *session = None,
        Some("status") => {}
        Some("send" | "backspace") => {
            let text = operation_payload(&args)?;
            if !session.as_ref().is_some_and(|s| s.matches(&args)) {
                return Err("not connected to target");
            }
            let current = session.take().ok_or("not connected")?;
            let (reply, ack) = oneshot::channel();
            current
                .tx
                .try_send((text.to_owned(), reply))
                .map_err(|_| "not connected")?;
            let result = timeout(LIMIT + Duration::from_secs(1), ack)
                .await
                .map_err(|_| "ACK timeout")?
                .map_err(|_| "connection lost")?;
            if result == Err("text rejected") {
                return Ok(json!({"ack":false,"rejected":true}));
            }
            result?;
            *session = Some(current);
            return Ok(json!({"ack":true}));
        }
        _ => return Err("invalid remote text action"),
    }
    let any = args.get("endpoint").is_none() && args.get("fingerprint").is_none();
    let connected = session
        .as_ref()
        .is_some_and(|s| !s.tx.is_closed() && (any || s.matches(&args)));
    Ok(json!({"connected":connected}))
}
pub fn call(args: Value) -> Result<Value, String> {
    static EXECUTOR: OnceLock<std::io::Result<tokio::runtime::Runtime>> = OnceLock::new();
    EXECUTOR
        .get_or_init(|| {
            tokio::runtime::Builder::new_multi_thread()
                .worker_threads(1)
                .enable_all()
                .build()
        })
        .as_ref()
        .map_err(|_| "executor unavailable")?
        .block_on(invoke(args))
        .map_err(String::from)
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn backspace_is_a_separate_operation() {
        let op = json!({"action":"backspace"});
        assert_eq!(operation_payload(&op), Ok("\u{8}"));
        for text in [json!(null), json!(""), json!("abc"), json!("\u{8}")] {
            assert!(operation_payload(&json!({"action":"backspace","text":text})).is_err());
        }
        for text in ["\u{8}", "a\u{8}", "\n"] {
            assert!(operation_payload(&json!({"action":"send","text":text})).is_err());
        }
    }
    #[test]
    fn pairing_and_target_are_mandatory() {
        let mut args = json!({"endpoint":"192.168.1.2:1234","pin":"012345"});
        assert!(pairing(&args).is_err());
        args["fingerprint"] = json!("ab".repeat(32));
        assert!(pairing(&args).is_ok());
        let session = Session {
            endpoint: "192.168.1.2:1234".into(),
            fingerprint: "ab".repeat(32),
            tx: mpsc::channel(1).0,
        };
        assert!(session.matches(&args));
        args["endpoint"] = json!("8.8.8.8:1234");
        assert!(!session.matches(&args));
        assert!(pairing(&args).is_err());
        args["endpoint"] = json!("192.168.1.2:1234");
        args["fingerprint"] = json!("cd".repeat(32));
        assert!(!session.matches(&args));
    }
    #[test]
    fn fail_closed_without_capability_or_positive_matching_ack() {
        assert!(check_auth(&json!({"type":"auth","ok":true})).is_err());
        assert!(check_auth(&json!({"type":"auth","ok":false,"commit_text":true})).is_err());
        for value in [
            json!({"type":"commit_text_ack","ok":false,"id":"1"}),
            json!({"type":"commit_text_ack","ok":true,"id":"2"}),
            json!({"type":"auth","ok":true,"id":"1"}),
        ] {
            assert!(check_ack(&value, "1").is_err());
        }
        let mut success = json!({"type":"commit_text_ack","ok":true,"id":"1"});
        assert_eq!(check_ack(&success, "1"), Ok(()));
        success["reason"] = Value::Null;
        assert_eq!(check_ack(&success, "1"), Ok(()));
        for reason in [json!("target-unavailable"), json!("duplicate"), json!("outcome-unknown"), json!(false)] {
            success["reason"] = reason;
            assert_eq!(check_ack(&success, "1"), Err("text not confirmed"));
        }
        let mut ack = json!({"type":"commit_text_ack","ok":false,"id":"1","reason":"target-unavailable"});
        assert_eq!(check_ack(&ack, "1"), Err("text rejected"));
        assert_eq!(check_ack(&ack, "2"), Err("text not confirmed"));
        for reason in ["duplicate", "outcome-unknown", "other"] {
            ack["reason"] = json!(reason);
            assert_eq!(check_ack(&ack, "1"), Err("text not confirmed"));
        }
        assert!(valid_text(&"字".repeat(1365)));
        assert!(!valid_text(&"字".repeat(1366)));
        assert!(valid_text(" "));
        assert!(valid_text(&"😀".repeat(1024)));
        assert!(!valid_text(&format!("{}a", "😀".repeat(1024))));
        for text in ["", "  ", "\t", "\u{3000}", "a\nb", "a\0b", "a\u{2028}b"] {
            assert!(!valid_text(text));
        }
    }
    #[tokio::test]
    async fn pinned_loopback_websocket_auth_and_explicit_commit() {
        run_loopback(false).await;
    }

    #[tokio::test]
    async fn lost_ack_after_edited_commit() {
        run_loopback(true).await;
    }

    async fn run_loopback(drop_ack: bool) {
        const COMMITS: [&str; 5] = ["你", " ", "A", "🙂", "  你 A"];
        let key = rcgen::KeyPair::generate().unwrap();
        let mut params = rcgen::CertificateParams::default();
        params.is_ca = rcgen::IsCa::Ca(rcgen::BasicConstraints::Constrained(0));
        let ca = params.self_signed(&key).unwrap();
        let fingerprint = Sha256::digest(ca.der().as_ref()).into();
        let issuer = rcgen::Issuer::new(params, key);
        let key = rcgen::KeyPair::generate().unwrap();
        let leaf = rcgen::CertificateParams::new(vec!["127.0.0.1".into()])
            .unwrap()
            .signed_by(&key, &issuer)
            .unwrap();
        let config = rustls::ServerConfig::builder_with_provider(Arc::new(
            rustls::crypto::ring::default_provider(),
        ))
        .with_safe_default_protocol_versions()
        .unwrap()
        .with_no_client_auth()
        .with_single_cert(
            vec![leaf.der().clone(), ca.der().clone()],
            rustls::pki_types::PrivatePkcs8KeyDer::from(key.serialize_der()).into(),
        )
        .unwrap();
        let listener = tokio::net::TcpListener::bind("127.0.0.1:0").await.unwrap();
        let addr = SocketAddrV4::new(
            std::net::Ipv4Addr::LOCALHOST,
            listener.local_addr().unwrap().port(),
        );
        let server = tokio::spawn(async move {
            let accept = tokio_rustls::TlsAcceptor::from(Arc::new(config));
            assert!(accept
                .accept(listener.accept().await.unwrap().0)
                .await
                .is_err());
            let tls = accept
                .accept(listener.accept().await.unwrap().0)
                .await
                .unwrap();
            let mut peer = tokio_tungstenite::accept_async(tls).await.unwrap();
            let hello: Value =
                serde_json::from_str(peer.next().await.unwrap().unwrap().to_text().unwrap())
                    .unwrap();
            assert_eq!(
                hello,
                json!({"type":"hello","pin":"012345","deviceName":"HarmonyOS","commit_text":true})
            );
            peer.send(Message::Text(
                json!({"type":"auth","ok":true,"commit_text":true})
                    .to_string()
                    .into(),
            ))
            .await
            .unwrap();
            peer.send(Message::Ping(vec![1].into())).await.unwrap();
            let mut pong = false;
            let mut id = Value::Null;
            while !pong || id.is_null() {
                match peer.next().await.unwrap().unwrap() {
                    Message::Pong(_) => pong = true,
                    Message::Text(s) => {
                        let message: Value = serde_json::from_str(&s).unwrap();
                        assert!(id.is_null());
                        assert_eq!(message["type"], "commit_text");
                        assert_eq!(message["text"], "文本");
                        id = message["id"].clone();
                    }
                    _ => panic!("unexpected frame"),
                }
            }
            peer.send(Message::Text(
                json!({"type":"commit_text_ack","id":id,"ok":true})
                    .to_string()
                    .into(),
            ))
            .await
            .unwrap();
            let mut seen = std::collections::HashSet::new();
            for expected in COMMITS.into_iter().chain(["旧输入框"]) {
                let Message::Text(frame) = peer.next().await.unwrap().unwrap() else {
                    panic!("expected a text commit");
                };
                let message: Value = serde_json::from_str(&frame).unwrap();
                assert_eq!(message["type"], "commit_text");
                assert_eq!(message["text"], expected);
                let id = message["id"].as_str().unwrap();
                assert_eq!(id.len(), 32);
                assert!(seen.insert(id.to_owned()));
                let mut ack = if expected == "旧输入框" {
                    json!({"type":"commit_text_ack","id":id,"ok":false,"reason":"target-unavailable"})
                } else {
                    json!({"type":"commit_text_ack","id":id,"ok":true})
                };
                #[cfg(target_os = "linux")]
                if let Some(path) = std::env::var_os("OPENLESS_TEST_COMMIT_SOCKET") {
                    use std::io::{BufRead, BufReader, Write};
                    let mut pipe = std::os::unix::net::UnixStream::connect(path).unwrap();
                    pipe.set_read_timeout(Some(LIMIT)).unwrap();
                    writeln!(pipe, "{message}").unwrap();
                    let mut line = String::new();
                    BufReader::new(pipe).read_line(&mut line).unwrap();
                    ack = serde_json::from_str(&line).unwrap();
                }
                if drop_ack && expected == COMMITS[4] {
                    assert_eq!(check_ack(&ack, id), Ok(()));
                    return; // Drop the socket after successful delivery, before forwarding the ACK.
                }
                peer.send(Message::Text(ack.to_string().into())).await.unwrap();
            }
        });
        timeout(LIMIT, async {
            assert!(
                authenticate(addr, PinnedCa([0; 32]), "012345", &Value::Null)
                    .await
                    .is_err()
            );
            let socket = authenticate(addr, PinnedCa(fingerprint), "012345", &Value::Null)
                .await
                .unwrap();
            let (tx, rx) = mpsc::channel(1);
            let client = tokio::spawn(serve(socket, rx));
            for text in ["文本"].into_iter().chain(COMMITS) {
                let (reply, ack) = oneshot::channel();
                tx.send((text.into(), reply)).await.unwrap();
                if drop_ack && text == COMMITS[4] {
                    assert_eq!(ack.await.unwrap(), Err("connection lost"));
                    client.await.unwrap();
                    assert!(tx.is_closed());
                    server.await.unwrap();
                    return;
                }
                assert_eq!(ack.await.unwrap(), Ok(()));
            }
            let (reply, ack) = oneshot::channel();
            tx.send(("旧输入框".into(), reply)).await.unwrap();
            assert_eq!(ack.await.unwrap(), Err("text rejected"));
            client.await.unwrap();
            assert!(tx.is_closed(), "a rejected session must not accept more text");
            server.await.unwrap();
        })
        .await
        .unwrap();
    }
}
