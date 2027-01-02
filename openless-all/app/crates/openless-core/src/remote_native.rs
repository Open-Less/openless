//! Versioned native-only LAN microphone protocol. The browser protocol is unchanged.
//! SPAKE2 prevents offline guessing of six-digit codes. Explicit, directional key
//! confirmation includes the TLS exporter: a TLS-terminating relay cannot forward
//! a valid proof from another connection. No microphone bytes precede confirmation.
use crate::{RemoteAuthResult, RemoteInputApi, SecretValue, SessionId};
use futures_util::{Sink, SinkExt, Stream, StreamExt};
use hmac::{Hmac, KeyInit, Mac};
use sha2::Sha256;
use spake2::{Ed25519Group, Identity, Password, Spake2};
use std::{sync::Arc, time::Duration};
use zeroize::Zeroizing;

pub const NATIVE_TLS_EXPORTER: &[u8] = b"EXPORTER-OpenLess-native-microphone-v1";
const CLIENT: &[u8] = b"openless-native-microphone-v1/client";
const SERVER: &[u8] = b"openless-native-microphone-v1/server";
pub type NativeResult<T> = Result<T, String>;

pub struct NativePake(Spake2<Ed25519Group>);
pub struct NativeConfirmation {
    key: Zeroizing<Vec<u8>>,
    binding: [u8; 32],
}
impl NativePake {
    pub fn start(pin: &SecretValue, server: bool) -> NativeResult<(Self, Vec<u8>)> {
        if !crate::remote_input_service::validate_pairing_pin(pin.expose_secret()) {
            return Err("invalid pairing code".into());
        }
        let password = Password::new(pin.expose_secret().as_bytes());
        let (state, message) = if server {
            Spake2::start_b(&password, &Identity::new(CLIENT), &Identity::new(SERVER))
        } else {
            Spake2::start_a(&password, &Identity::new(CLIENT), &Identity::new(SERVER))
        };
        Ok((Self(state), message))
    }
    pub fn finish(self, peer: &[u8], binding: [u8; 32]) -> NativeResult<NativeConfirmation> {
        if peer.len() != 33 {
            return Err("invalid PAKE message size".into());
        }
        let key = self.0.finish(peer).map_err(|_| "invalid PAKE message")?;
        Ok(NativeConfirmation {
            key: Zeroizing::new(key),
            binding,
        })
    }
}
impl NativeConfirmation {
    pub fn proof(&self, server: bool) -> Vec<u8> {
        let mut mac = Hmac::<Sha256>::new_from_slice(&self.key).expect("HMAC key");
        mac.update(if server { SERVER } else { CLIENT });
        mac.update(&self.binding);
        mac.finalize().into_bytes().to_vec()
    }
    pub fn verify(&self, proof: &[u8], server: bool) -> NativeResult<()> {
        if !crate::remote_input_service::constant_time_eq(&self.proof(server), proof) {
            return Err("pairing proof or TLS channel binding mismatch".into());
        }
        Ok(())
    }
}

/// QR carries the existing installation CA fingerprint, not a mutable profile label.
#[derive(Clone)]
pub struct NativePairing {
    pub endpoint: String,
    pub pair_code: SecretValue,
    pub cert_sha256: Option<String>,
}
impl NativePairing {
    pub fn validate(&self) -> NativeResult<std::net::SocketAddr> {
        let address: std::net::SocketAddr =
            self.endpoint.parse().map_err(|_| "use LAN IPv4:port")?;
        let std::net::IpAddr::V4(ip) = address.ip() else {
            return Err("only LAN IPv4 is supported".into());
        };
        if !(ip.is_private() || ip.is_loopback()) || address.port() == 0 {
            return Err("not a LAN endpoint".into());
        }
        if !crate::remote_input_service::validate_pairing_pin(self.pair_code.expose_secret()) {
            return Err("invalid pairing code".into());
        }
        if self
            .cert_sha256
            .as_ref()
            .is_some_and(|hash| hash.len() != 64 || hex::decode(hash).is_err())
        {
            return Err("invalid certificate fingerprint".into());
        }
        Ok(address)
    }
}

async fn receive<S: Stream<Item = Result<Vec<u8>, ()>> + Unpin>(
    stream: &mut S,
) -> NativeResult<Vec<u8>> {
    tokio::time::timeout(Duration::from_secs(15), stream.next())
        .await
        .map_err(|_| "native microphone timeout")?
        .ok_or("native microphone closed")?
        .map_err(|_| "native microphone transport failed".into())
}
async fn send<T: Sink<Vec<u8>, Error = ()> + Unpin>(
    sink: &mut T,
    data: Vec<u8>,
) -> NativeResult<()> {
    tokio::time::timeout(Duration::from_secs(5), sink.send(data))
        .await
        .map_err(|_| "native microphone send timeout")?
        .map_err(|_| "native microphone send failed".into())
}

/// One connection, one PAKE attempt, and no recovery credential reusable after unbind.
/// Disconnect always cancels unfinished audio; only explicit stop may finalize it.
pub async fn serve_native_microphone<S, T>(
    remote: Arc<dyn RemoteInputApi>,
    peer: String,
    binding: [u8; 32],
    mut stream: S,
    mut sink: T,
) -> NativeResult<()>
where
    S: Stream<Item = Result<Vec<u8>, ()>> + Unpin,
    T: Sink<Vec<u8>, Error = ()> + Unpin,
{
    let connection = SessionId::new();
    // Reserve the independent bounded per-IP/global PAKE budget BEFORE curve
    // work. Successful legacy logins cannot erase an attacker's native budget.
    remote
        .begin_native_pairing(peer.clone())
        .await
        .map_err(|e| e.message)?;
    let pin = remote.read_pairing_pin().await.map_err(|e| e.message)?;
    let (pake, offer) = NativePake::start(&pin, true)?;
    let hello = receive(&mut stream).await?;
    let confirmation = pake.finish(&hello, binding)?;
    send(&mut sink, offer).await?;
    send(&mut sink, confirmation.proof(true)).await?;
    confirmation.verify(&receive(&mut stream).await?, false)?;
    if remote
        .authenticate(connection, peer, pin)
        .await
        .map_err(|e| e.message)?
        != RemoteAuthResult::Ok
    {
        return Err("pairing revoked during handshake".into());
    }
    let mut active = None;
    let mut pending_stop: Option<
        futures_util::future::BoxFuture<'static, Result<(), crate::BackendError>>,
    > = None;
    let result = async {
        send(&mut sink, br#"{"type":"auth","ok":true}"#.to_vec()).await?;
        loop {
            let frame = tokio::select! {
                frame = receive(&mut stream) => frame?,
                result = async { pending_stop.as_mut().expect("guarded native stop").await }, if pending_stop.is_some() => {
                    pending_stop = None;
                    result.map_err(|e: crate::BackendError| e.message)?;
                    active = None;
                    send(&mut sink, br#"{"type":"stopped"}"#.to_vec()).await?;
                    continue;
                }
            };
            if frame.starts_with(b"OL20") {
                let (id, sequence, pcm) = crate::RemoteFrameCodec::decode(&frame).map_err(|e| e.message)?;
                if active != Some(id) || pending_stop.is_some() { return Err("stale native audio session".into()); }
                remote.feed_pcm(connection, id, sequence, pcm).await.map_err(|e| e.message)?;
                continue;
            }
            if frame.len() > 1024 { return Err("native control too large".into()); }
            let control: serde_json::Value = serde_json::from_slice(&frame).map_err(|_| "invalid native control")?;
            match control["type"].as_str().unwrap_or("") {
                "start" if active.is_none() => {
                    let id = remote.start_stream(connection).await.map_err(|e| e.message)?;
                    active = Some(id);
                    send(&mut sink, serde_json::to_vec(&serde_json::json!({"type":"started", "session_id":id})).unwrap()).await?;
                }
                "stop" if pending_stop.is_none() => {
                    let id = active.ok_or("no active session")?;
                    // Poll finalization alongside incoming unbind/close. Never let
                    // cloud ASR/polish block revocation of the active session.
                    pending_stop = Some(remote.stop_stream(connection, id));
                }
                "ping" => send(&mut sink, br#"{"type":"pong"}"#.to_vec()).await?,
                "unbind" => break Ok(()),
                _ => return Err("invalid native control state".into()),
            }
        }
    }.await;
    // Release any host stop future/guards before asking the host to cancel.
    drop(pending_stop.take());
    if let Some(id) = active {
        let _ = remote.cancel_stream(connection, id).await;
    }
    let cleanup = remote.disconnect(connection).await.map_err(|e| e.message);
    result.and(cleanup)
}
