//! Native Android/Harmony sender. No ASR, polishing, editor, or local dictation
//! service is reachable from this module. Pairing secrets live only in memory.
use crate::remote_native::{NativePairing, NativePake, NativeResult, NATIVE_TLS_EXPORTER};
use crate::{RemoteFrameCodec, SessionId};
use futures_util::{SinkExt, StreamExt};
use rustls::{
    client::danger::{HandshakeSignatureValid, ServerCertVerified, ServerCertVerifier},
    pki_types::{CertificateDer, ServerName, UnixTime},
    DigitallySignedStruct, SignatureScheme,
};
use serde_json::{json, Value};
use sha2::{Digest, Sha256};
use std::{sync::Arc, time::Duration};
use tokio::{net::TcpStream, sync::Mutex};
use tokio_tungstenite::{tungstenite::Message, WebSocketStream};
type Socket = WebSocketStream<tokio_rustls::client::TlsStream<TcpStream>>;

#[derive(Debug)]
struct PairingVerifier {
    pinned_ca: Option<Vec<u8>>,
}
impl ServerCertVerifier for PairingVerifier {
    fn verify_server_cert(
        &self,
        end: &CertificateDer<'_>,
        intermediates: &[CertificateDer<'_>],
        name: &ServerName<'_>,
        ocsp: &[u8],
        now: UnixTime,
    ) -> Result<ServerCertVerified, rustls::Error> {
        if let Some(ca) = &self.pinned_ca {
            let mut roots = rustls::RootCertStore::empty();
            roots.add(CertificateDer::from(ca.clone()))?;
            let verifier = rustls::client::WebPkiServerVerifier::builder_with_provider(
                Arc::new(roots),
                Arc::new(rustls::crypto::ring::default_provider()),
            )
            .build()
            .map_err(|_| rustls::Error::General("native pinned CA invalid".into()))?;
            return verifier.verify_server_cert(end, intermediates, name, ocsp, now);
        }
        // Bootstrap only. TLS possession signatures below are still verified.
        // This connection is NOT authenticated until PAKE + exporter confirmation.
        Ok(ServerCertVerified::assertion())
    }
    fn verify_tls12_signature(
        &self,
        msg: &[u8],
        cert: &CertificateDer<'_>,
        dss: &DigitallySignedStruct,
    ) -> Result<HandshakeSignatureValid, rustls::Error> {
        rustls::crypto::verify_tls12_signature(
            msg,
            cert,
            dss,
            &rustls::crypto::ring::default_provider().signature_verification_algorithms,
        )
    }
    fn verify_tls13_signature(
        &self,
        msg: &[u8],
        cert: &CertificateDer<'_>,
        dss: &DigitallySignedStruct,
    ) -> Result<HandshakeSignatureValid, rustls::Error> {
        rustls::crypto::verify_tls13_signature(
            msg,
            cert,
            dss,
            &rustls::crypto::ring::default_provider().signature_verification_algorithms,
        )
    }
    fn supported_verify_schemes(&self) -> Vec<SignatureScheme> {
        rustls::crypto::ring::default_provider()
            .signature_verification_algorithms
            .supported_schemes()
    }
}
async fn receive(socket: &mut Socket) -> NativeResult<Vec<u8>> {
    loop {
        let message = tokio::time::timeout(Duration::from_secs(10), socket.next())
            .await
            .map_err(|_| "native response timeout")?
            .ok_or("native connection closed")?
            .map_err(|_| "native receive failed")?;
        match message {
            Message::Binary(data) if data.len() <= 65564 => return Ok(data.to_vec()),
            Message::Ping(_) | Message::Pong(_) => continue,
            _ => return Err("unexpected native message".into()),
        }
    }
}
async fn send(socket: &mut Socket, frame: Vec<u8>) -> NativeResult<()> {
    tokio::time::timeout(
        Duration::from_secs(3),
        socket.send(Message::Binary(frame.into())),
    )
    .await
    .map_err(|_| "native send timeout")?
    .map_err(|_| "native send failed".into())
}
async fn control(socket: &mut Socket, kind: &str) -> NativeResult<Value> {
    send(socket, serde_json::to_vec(&json!({"type":kind})).unwrap()).await?;
    serde_json::from_slice(&receive(socket).await?).map_err(|_| "invalid native response".into())
}
async fn connect(pairing: &NativePairing) -> NativeResult<Socket> {
    let address = pairing.validate()?;
    // The unchanged browser TLS server sends only its leaf. Fetch the public
    // CA with a strict size cap, authenticate its DER hash against the QR, then
    // verify the actual leaf chain/name/time using that pinned root. No OS trust
    // changes and no trust in this bootstrap HTTP response without the QR hash.
    let pinned_ca = if let Some(pin) = &pairing.cert_sha256 {
        let client = reqwest::Client::builder()
            .no_proxy()
            .danger_accept_invalid_certs(true)
            .redirect(reqwest::redirect::Policy::none())
            .timeout(Duration::from_secs(5))
            .build()
            .map_err(|_| "certificate bootstrap failed")?;
        let mut response = client
            .get(format!("https://{}/cert.cer", pairing.endpoint))
            .send()
            .await
            .map_err(|_| "certificate unavailable")?;
        if !response.status().is_success() {
            return Err("certificate unavailable".into());
        }
        let mut der = Vec::new();
        while let Some(chunk) = response
            .chunk()
            .await
            .map_err(|_| "certificate read failed")?
        {
            if der.len() + chunk.len() > 65536 {
                return Err("certificate too large".into());
            }
            der.extend_from_slice(&chunk);
        }
        if !hex::encode(Sha256::digest(&der)).eq_ignore_ascii_case(pin) {
            return Err("native certificate pin mismatch".into());
        }
        Some(der)
    } else {
        None
    };
    let config = rustls::ClientConfig::builder_with_provider(Arc::new(
        rustls::crypto::ring::default_provider(),
    ))
    .with_safe_default_protocol_versions()
    .map_err(|_| "TLS configuration failed")?
    .dangerous()
    .with_custom_certificate_verifier(Arc::new(PairingVerifier { pinned_ca }))
    .with_no_client_auth();
    let tcp = TcpStream::connect(address)
        .await
        .map_err(|_| "computer unavailable")?;
    let name = ServerName::IpAddress(address.ip().into());
    let tls = tokio_rustls::TlsConnector::from(Arc::new(config))
        .connect(name, tcp)
        .await
        .map_err(|_| "native TLS or pin verification failed")?;
    let binding = tls
        .get_ref()
        .1
        .export_keying_material([0u8; 32], NATIVE_TLS_EXPORTER, None)
        .map_err(|_| "TLS binding failed")?;
    let websocket_config = tokio_tungstenite::tungstenite::protocol::WebSocketConfig::default()
        .max_message_size(Some(65564))
        .max_frame_size(Some(65564));
    let (mut socket, _) = tokio_tungstenite::client_async_with_config(
        format!("wss://{}/native/v1", pairing.endpoint),
        tls,
        Some(websocket_config),
    )
    .await
    .map_err(|_| "native upgrade failed")?;
    let (pake, offer) = NativePake::start(&pairing.pair_code, false)?;
    send(&mut socket, offer).await?;
    let confirmation = pake.finish(&receive(&mut socket).await?, binding)?;
    confirmation.verify(&receive(&mut socket).await?, true)?;
    send(&mut socket, confirmation.proof(false)).await?;
    let reply: Value = serde_json::from_slice(&receive(&mut socket).await?)
        .map_err(|_| "invalid native authentication")?;
    if reply["type"] != "auth" || reply["ok"] != true {
        return Err("native pairing rejected".into());
    }
    Ok(socket)
}

#[derive(Clone, Copy, serde::Serialize, Debug, PartialEq, Eq)]
#[allow(non_camel_case_types)]
pub enum MicrophoneDeviceState {
    WAIT_PEER,
    BOUND,
    CONNECTED,
    DISCONNECTED,
    UNBOUND,
}
struct SenderState {
    phase: MicrophoneDeviceState,
    pairing: Option<NativePairing>,
    socket: Option<Socket>,
    session: Option<(SessionId, u64)>,
    epoch: u64,
}
/// All actions serialized, including frame admission and unbind. Platform capture
/// owners must stop/release the microphone before calling unbind. Reconnect never
/// restarts recording and never reuses a UUID or sequence.
pub struct NativeMicrophone {
    state: Mutex<SenderState>,
    revoke: tokio::sync::watch::Sender<u64>,
}
impl Default for NativeMicrophone {
    fn default() -> Self {
        Self {
            state: Mutex::new(SenderState {
                phase: MicrophoneDeviceState::WAIT_PEER,
                pairing: None,
                socket: None,
                session: None,
                epoch: 0,
            }),
            revoke: tokio::sync::watch::channel(0).0,
        }
    }
}
impl NativeMicrophone {
    pub async fn call(&self, args: Value) -> NativeResult<Value> {
        if args["action"] == "unbind" {
            // Interrupt network I/O BEFORE waiting for the serialized state lock.
            // In particular, an ASR finalization response must not delay revoke.
            self.revoke
                .send_modify(|epoch| *epoch = epoch.wrapping_add(1));
            return self.call_inner(args).await;
        }
        let mut revoked = self.revoke.subscribe();
        tokio::select! {
            result = self.call_inner(args) => result,
            _ = revoked.changed() => {
                self.call_inner(json!({"action":"unbind"})).await?;
                Err("microphone operation revoked".into())
            }
        }
    }
    async fn call_inner(&self, args: Value) -> NativeResult<Value> {
        let mut state = self.state.lock().await;
        let action = args["action"].as_str().unwrap_or("");
        if action == "status" {
            return Ok(
                json!({"state":state.phase, "recording":state.session.is_some(), "epoch":state.epoch}),
            );
        }
        if action == "unbind" {
            // Remove credentials and session before any I/O, then close the exact
            // socket. There is no bearer/recovery key on disk to resurrect it.
            state.epoch = state.epoch.wrapping_add(1);
            state.pairing = None;
            state.session = None;
            state.phase = MicrophoneDeviceState::UNBOUND;
            if let Some(mut socket) = state.socket.take() {
                let _ = send(&mut socket, br#"{"type":"unbind"}"#.to_vec()).await;
                let _ = tokio::time::timeout(Duration::from_secs(1), socket.close(None)).await;
            }
            return Ok(json!({"state":state.phase, "epoch":state.epoch}));
        }
        if action == "pair" {
            if state.pairing.is_some() {
                return Err("unbind the current computer first".into());
            }
            let pairing = NativePairing {
                endpoint: args["endpoint"]
                    .as_str()
                    .ok_or("missing endpoint")?
                    .to_string(),
                pair_code: crate::SecretValue::new(
                    args["pair_code"].as_str().ok_or("missing pairing code")?,
                ),
                cert_sha256: args
                    .get("cert_sha256")
                    .map(|value| {
                        value
                            .as_str()
                            .map(str::to_string)
                            .ok_or("certificate fingerprint must be a string")
                    })
                    .transpose()?,
            };
            pairing.validate()?;
            // BOUND is only reached after server proof, never merely on entering IP.
            let socket = tokio::time::timeout(Duration::from_secs(15), connect(&pairing))
                .await
                .map_err(|_| "pairing timeout")??;
            state.epoch = state.epoch.wrapping_add(1);
            state.pairing = Some(pairing);
            state.socket = Some(socket);
            state.phase = MicrophoneDeviceState::BOUND;
            return Ok(json!({"state":state.phase, "epoch":state.epoch}));
        }
        if action == "disconnect" {
            // Cancellation, never finalization. Retain pairing only for a fresh
            // authenticated connection; revoke every callback from this recording.
            state.epoch = state.epoch.wrapping_add(1);
            state.session = None;
            state.phase = MicrophoneDeviceState::DISCONNECTED;
            if let Some(mut socket) = state.socket.take() {
                let _ = send(&mut socket, br#"{"type":"unbind"}"#.to_vec()).await;
                let _ = tokio::time::timeout(Duration::from_secs(1), socket.close(None)).await;
            }
            return Ok(json!({"state":state.phase, "epoch":state.epoch}));
        }
        if action == "connect" {
            if state.socket.is_none() {
                let pairing = state.pairing.as_ref().ok_or("no paired computer")?;
                state.socket = Some(
                    tokio::time::timeout(Duration::from_secs(15), connect(pairing))
                        .await
                        .map_err(|_| "reconnect timeout")??,
                );
            }
            state.phase = MicrophoneDeviceState::CONNECTED;
            return Ok(json!({"state":state.phase, "epoch":state.epoch}));
        }
        if args["epoch"].as_u64() != Some(state.epoch) {
            return Err("revoked microphone producer".into());
        }
        let result = async {
            match action {
                "start" => {
                    if state.session.is_some() {
                        return Err("already recording".into());
                    }
                    let socket = state.socket.as_mut().ok_or("computer disconnected")?;
                    let reply = control(socket, "start").await?;
                    let id: SessionId = serde_json::from_value(reply["session_id"].clone())
                        .map_err(|_| "invalid remote session UUID")?;
                    if reply["type"] != "started" {
                        return Err("start rejected".into());
                    }
                    state.session = Some((id, 0));
                    state.phase = MicrophoneDeviceState::CONNECTED;
                    Ok(json!({"session_id":id, "epoch":state.epoch}))
                }
                "pcm" => {
                    use base64::Engine;
                    let bytes = args["pcm"].as_str().ok_or("missing PCM")?;
                    if bytes.len() > 87384 {
                        return Err("PCM too large".into());
                    }
                    let pcm = base64::engine::general_purpose::STANDARD
                        .decode(bytes)
                        .map_err(|_| "invalid PCM encoding")?;
                    let (id, sequence) = state.session.ok_or("not recording")?;
                    let frame =
                        RemoteFrameCodec::encode(id, sequence, &pcm).map_err(|e| e.message)?;
                    send(state.socket.as_mut().ok_or("computer disconnected")?, frame).await?;
                    state.session =
                        Some((id, sequence.checked_add(1).ok_or("sequence exhausted")?));
                    Ok(json!({"sequence":sequence}))
                }
                "stop" => {
                    if state.session.is_none() {
                        return Err("not recording".into());
                    }
                    let reply = control(
                        state.socket.as_mut().ok_or("computer disconnected")?,
                        "stop",
                    )
                    .await?;
                    if reply["type"] != "stopped" {
                        return Err("stop rejected".into());
                    }
                    state.session = None;
                    Ok(json!({"state":state.phase}))
                }
                "heartbeat" => {
                    let reply = control(
                        state.socket.as_mut().ok_or("computer disconnected")?,
                        "ping",
                    )
                    .await?;
                    if reply["type"] != "pong" {
                        return Err("heartbeat rejected".into());
                    }
                    Ok(json!({"state":state.phase}))
                }
                _ => Err("unknown native microphone action".into()),
            }
        }
        .await;
        if result.is_err() {
            state.socket = None;
            state.session = None;
            state.phase = MicrophoneDeviceState::DISCONNECTED;
            // Revoke callbacks belonging to the failed recording immediately.
            state.epoch = state.epoch.wrapping_add(1);
        }
        result
    }
}
