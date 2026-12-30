use super::*;
use anyhow::anyhow;
use parking_lot::Mutex;
use ring::signature::{Ed25519KeyPair, KeyPair, UnparsedPublicKey, ED25519};
use rustls::{
    client::danger::{HandshakeSignatureValid, ServerCertVerified, ServerCertVerifier},
    crypto::ring::default_provider,
    pki_types::{CertificateDer, ServerName, UnixTime},
    DigitallySignedStruct, Error, SignatureScheme,
};
use std::{
    net::SocketAddr,
    sync::Arc,
    time::{Duration, Instant},
};
use tokio::{
    io::{AsyncReadExt, AsyncWriteExt},
    net::{TcpListener, TcpStream},
    time::timeout,
};
use tokio_rustls::{TlsAcceptor, TlsConnector, TlsStream};
use zeroize::Zeroizing;

const HANDSHAKE: Duration = Duration::from_secs(10);
const IDLE: Duration = Duration::from_secs(60);
const TTL: Duration = Duration::from_secs(120);
const LIMIT: usize = 64 * 1024;
const LABEL: &[u8] = b"EXPORTER-openless-remote-input-v1";
type Stream = TlsStream<TcpStream>;

#[cfg(test)]
#[path = "tests.rs"]
mod tests;

pub struct Identity(Zeroizing<Vec<u8>>);
impl Identity {
    pub fn generate() -> Result<Self> {
        let doc = Ed25519KeyPair::generate_pkcs8(&ring::rand::SystemRandom::new())
            .map_err(|_| anyhow!("key generation failed"))?;
        Ok(Self(Zeroizing::new(doc.as_ref().to_vec())))
    }
    pub fn pkcs8(&self) -> &[u8] {
        &self.0
    }
    pub fn from_pkcs8(bytes: &[u8]) -> Result<Self> {
        let identity = Self(Zeroizing::new(bytes.to_vec()));
        identity.key()?;
        Ok(identity)
    }
    fn key(&self) -> Result<Ed25519KeyPair> {
        Ed25519KeyPair::from_pkcs8(&self.0).map_err(|_| anyhow!("invalid Ed25519 private key"))
    }
}

/// RFC 7250 pin from the QR replaces DNS/CA validation. CertificateVerify
/// must still prove possession over the fresh TLS transcript.
#[derive(Debug)]
struct Pin(Vec<u8>);
impl ServerCertVerifier for Pin {
    fn requires_raw_public_keys(&self) -> bool {
        true
    }
    fn supported_verify_schemes(&self) -> Vec<SignatureScheme> {
        vec![SignatureScheme::ED25519]
    }
    fn verify_server_cert(
        &self,
        key: &CertificateDer<'_>,
        chain: &[CertificateDer<'_>],
        _: &ServerName<'_>,
        _: &[u8],
        _: UnixTime,
    ) -> Result<ServerCertVerified, Error> {
        if chain.is_empty() && key.as_ref() == self.0 {
            Ok(ServerCertVerified::assertion())
        } else {
            Err(Error::General("server pin mismatch".into()))
        }
    }
    fn verify_tls12_signature(
        &self,
        _: &[u8],
        _: &CertificateDer<'_>,
        _: &DigitallySignedStruct,
    ) -> Result<HandshakeSignatureValid, Error> {
        Err(Error::General("TLS 1.3 required".into()))
    }
    fn verify_tls13_signature(
        &self,
        msg: &[u8],
        key: &CertificateDer<'_>,
        sig: &DigitallySignedStruct,
    ) -> Result<HandshakeSignatureValid, Error> {
        rustls::crypto::verify_tls13_signature_with_raw_key(
            msg,
            &key.as_ref().into(),
            sig,
            &default_provider().signature_verification_algorithms,
        )
    }
}

// TLS 1.3 supplies directional AEAD and HKDF. First record: u32 BE length,
// exact UTF-8 Hello JSON, then 64-byte Ed25519 signature over 32 exporter
// bytes with that JSON as context. Server confirms with byte 1. Subsequent
// records are length-prefixed JSON, per-direction sequence starting at 0.
#[derive(Serialize, Deserialize)]
struct Hello {
    device_id: String,
    device_name: String,
    public_key: String,
    token: Option<String>,
}
struct Invitation {
    token: String,
    expires_at: u64,
    deadline: Instant,
}

pub struct RemoteInputProtocol {
    acceptor: TlsAcceptor,
    pin: String,
    store: Arc<PairingStore>,
    invitation: Mutex<Option<Invitation>>,
}
impl RemoteInputProtocol {
    pub fn new(identity: &Identity, store: Arc<PairingStore>) -> Result<Self> {
        let key = rustls::crypto::ring::sign::any_eddsa_type(&identity.pkcs8().into())?;
        let der = key
            .public_key()
            .ok_or_else(|| anyhow!("missing public key"))?
            .to_vec();
        let pin = hex::encode(&der);
        let cert = rustls::sign::CertifiedKey::new(vec![der.into()], key);
        let resolver = rustls::server::AlwaysResolvesServerRawPublicKeys::new(Arc::new(cert));
        let mut config = rustls::ServerConfig::builder_with_provider(Arc::new(default_provider()))
            .with_protocol_versions(&[&rustls::version::TLS13])?
            .with_no_client_auth()
            .with_cert_resolver(Arc::new(resolver));
        config.send_tls13_tickets = 0;
        Ok(Self {
            acceptor: TlsAcceptor::from(Arc::new(config)),
            pin,
            store,
            invitation: Mutex::new(None),
        })
    }
    /// Hosts can bind separate v4/v6 sockets on the same port. Accept TCP
    /// in a loop and run `handshake` separately for each accepted socket.
    pub async fn listen(addr: SocketAddr) -> Result<TcpListener> {
        Ok(TcpListener::bind(addr).await?)
    }
    /// Issuing another invitation invalidates the previous QR immediately.
    pub fn issue_qr(
        &self,
        id: &str,
        name: &str,
        port: u16,
        fingerprint: Option<String>,
    ) -> Result<PairingPayload> {
        let ips = local_ip_address::list_afinet_netifas()?
            .into_iter()
            .map(|(_, ip)| ip)
            .collect();
        self.invite(id, name, port, fingerprint, ips)
    }
    pub(super) fn invite(
        &self,
        id: &str,
        name: &str,
        port: u16,
        fingerprint: Option<String>,
        mut ips: Vec<IpAddr>,
    ) -> Result<PairingPayload> {
        ips.retain(usable);
        ips.sort_unstable();
        ips.dedup();
        let mut secret = [0; 32];
        getrandom::fill(&mut secret).map_err(|_| anyhow!("token generation failed"))?;
        let token = hex::encode(secret);
        let expires_at = now()? + TTL.as_secs();
        let payload = PairingPayload {
            version: 1,
            device_id: id.into(),
            device_name: name.into(),
            port,
            ips,
            interface_fingerprint: fingerprint,
            mdns_service: MDNS_SERVICE.into(),
            server_public_key: self.pin.clone(),
            token: token.clone(),
            expires_at,
        };
        payload.validate()?;
        *self.invitation.lock() = Some(Invitation {
            token,
            expires_at,
            deadline: Instant::now() + TTL,
        });
        Ok(payload)
    }
    pub async fn handshake(&self, tcp: TcpStream) -> Result<Session> {
        timeout(HANDSHAKE, async {
            let mut stream = Stream::from(self.acceptor.accept(tcp).await?);
            let bytes = read_record(&mut stream, 4096).await?;
            let hello: Hello = serde_json::from_slice(&bytes)?;
            check_device(&hello.device_id, &hello.device_name)?;
            let mut sig = [0; 64];
            stream.read_exact(&mut sig).await?;
            let proof = channel_proof(&stream, &bytes)?;
            let key = hex::decode(&hello.public_key)?;
            UnparsedPublicKey::new(&ED25519, &key)
                .verify(&proof, &sig)
                .map_err(|_| anyhow!("invalid client proof"))?;
            let id = hello.device_id;
            let key = hex::encode(key);
            let generation = if let Some(token) = hello.token {
                let mut guard = self.invitation.lock();
                let invitation = guard
                    .as_ref()
                    .ok_or_else(|| anyhow!("no pending pairing"))?;
                ensure!(
                    now()? < invitation.expires_at
                        && Instant::now() < invitation.deadline
                        && crate::constant_time_eq(token.as_bytes(), invitation.token.as_bytes()),
                    "invalid invitation"
                );
                let generation = self.store.pair(&id, &hello.device_name, &key)?;
                *guard = None;
                generation
            } else {
                self.store.authenticate(&id, &key)?
            };
            stream.write_u8(1).await?;
            stream.flush().await?;
            Ok(Session::new(
                stream,
                id,
                Some((self.store.clone(), generation)),
            ))
        })
        .await?
    }
}

pub struct Phone {
    pub device_id: String,
    pub device_name: String,
    pub identity: Identity,
}
impl Phone {
    /// Pass the token only for enrollment. Persist the verified pin for reconnects.
    pub async fn connect(
        &self,
        addr: SocketAddr,
        pin: &str,
        token: Option<&str>,
    ) -> Result<Session> {
        timeout(HANDSHAKE, async {
            check_device(&self.device_id, &self.device_name)?;
            let config = rustls::ClientConfig::builder_with_provider(Arc::new(default_provider()))
                .with_protocol_versions(&[&rustls::version::TLS13])?
                .dangerous()
                .with_custom_certificate_verifier(Arc::new(Pin(hex::decode(pin)?)))
                .with_no_client_auth();
            let tcp = TcpStream::connect(addr).await?;
            let mut stream = Stream::from(
                TlsConnector::from(Arc::new(config))
                    .connect(addr.ip().into(), tcp)
                    .await?,
            );
            let key = self.identity.key()?;
            let bytes = serde_json::to_vec(&Hello {
                device_id: self.device_id.clone(),
                device_name: self.device_name.clone(),
                public_key: hex::encode(key.public_key()),
                token: token.map(String::from),
            })?;
            let proof = channel_proof(&stream, &bytes)?;
            write_record(&mut stream, &bytes).await?;
            stream.write_all(key.sign(&proof).as_ref()).await?;
            stream.flush().await?;
            ensure!(stream.read_u8().await? == 1, "authentication failed");
            Ok(Session::new(stream, self.device_id.clone(), None))
        })
        .await?
    }
}

fn channel_proof(stream: &Stream, bytes: &[u8]) -> Result<[u8; 32], Error> {
    match stream {
        Stream::Client(s) => s
            .get_ref()
            .1
            .export_keying_material([0; 32], LABEL, Some(bytes)),
        Stream::Server(s) => s
            .get_ref()
            .1
            .export_keying_material([0; 32], LABEL, Some(bytes)),
    }
}

async fn read_record(stream: &mut Stream, max: usize) -> Result<Vec<u8>> {
    let n = stream.read_u32().await? as usize;
    ensure!((1..=max).contains(&n), "invalid record size");
    let mut data = vec![0; n];
    stream.read_exact(&mut data).await?;
    Ok(data)
}
async fn write_record(stream: &mut Stream, data: &[u8]) -> Result<()> {
    ensure!(data.len() <= LIMIT, "record too large");
    stream.write_u32(data.len() as u32).await?;
    stream.write_all(data).await?;
    Ok(())
}

#[derive(Serialize, Deserialize)]
struct Packet<T> {
    seq: u64,
    frame: T,
}
/// Errors or cancelled I/O invalidate the session. Send a heartbeat during
/// idle periods and echo it on the desktop before the 60 second read timeout.
pub struct Session {
    stream: Option<Stream>,
    id: String,
    access: Option<(Arc<PairingStore>, String)>,
    tx: u64,
    rx: u64,
}
impl Session {
    fn new(stream: Stream, id: String, access: Option<(Arc<PairingStore>, String)>) -> Self {
        Self {
            stream: Some(stream),
            id,
            access,
            tx: 0,
            rx: 0,
        }
    }
    pub fn device_id(&self) -> &str {
        &self.id
    }
    fn authorize(&self, frame: &Frame, sending: bool) -> Result<()> {
        if sending == self.access.is_some() {
            ensure!(
                !matches!(frame, Frame::CommitText(_) | Frame::Preedit(_)),
                "input is phone to desktop only"
            );
        }
        if let Some((store, generation)) = &self.access {
            store.authorize(
                &self.id,
                generation,
                matches!(frame, Frame::ClipboardSync(_)),
            )?;
        }
        Ok(())
    }
    pub async fn send(&mut self, frame: &Frame) -> Result<()> {
        let mut stream = self
            .stream
            .take()
            .ok_or_else(|| anyhow!("closed session"))?;
        let bytes = serde_json::to_vec(&Packet {
            seq: self.tx,
            frame,
        })?;
        self.authorize(frame, true)?;
        timeout(IDLE, async {
            write_record(&mut stream, &bytes).await?;
            stream.flush().await?;
            Ok::<_, anyhow::Error>(())
        })
        .await??;
        self.tx = self
            .tx
            .checked_add(1)
            .ok_or_else(|| anyhow!("sequence exhausted"))?;
        self.stream = Some(stream);
        Ok(())
    }
    pub async fn receive(&mut self) -> Result<Frame> {
        let mut stream = self
            .stream
            .take()
            .ok_or_else(|| anyhow!("closed session"))?;
        let bytes = timeout(IDLE, read_record(&mut stream, LIMIT)).await??;
        let packet: Packet<Frame> = serde_json::from_slice(&bytes)?;
        ensure!(packet.seq == self.rx, "unexpected sequence");
        self.authorize(&packet.frame, false)?;
        self.rx = self
            .rx
            .checked_add(1)
            .ok_or_else(|| anyhow!("sequence exhausted"))?;
        self.stream = Some(stream);
        Ok(packet.frame)
    }
}
