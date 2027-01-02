//! Explicitly enabled HTTPS listener. A peer owns one reply channel and one
//! opaque session token. The application validates pairing and sequencing.
mod identity;
mod socket;
mod web;

use RemoteError::*;
use openless_credentials_contract::{ProtectedInput, SecureItems};
use openless_lifecycle_contract::Clock;
use openless_remote_contract::*;
use openless_values::*;
use std::{
    net::Ipv4Addr,
    pin::Pin,
    sync::{Arc, Mutex},
    task::{Context, Poll},
};
use tokio::sync::{mpsc, watch};

struct Events(mpsc::Receiver<Result<RemoteInput, RemoteError>>);
impl Stream for Events {
    type Item = Result<RemoteInput, RemoteError>;
    fn poll_next(mut self: Pin<&mut Self>, cx: &mut Context<'_>) -> Poll<Option<Self::Item>> {
        self.0.poll_recv(cx)
    }
}

type Sink = mpsc::Sender<Result<RemoteInput, RemoteError>>;
type Identity = (Arc<dyn SecureItems>, String);

struct Link {
    device: RemoteDevice,
    pairing: OperationId,
    paired: bool,
    session: Option<SessionId>,
    insert: bool,
    messages: mpsc::Sender<RemoteReply>,
}

#[derive(Default)]
struct State {
    incoming: Option<Sink>,
    link: Option<Link>,
    revoked: Vec<DeviceId>,
}

struct Listener {
    service: RemoteService,
    stop: watch::Sender<bool>,
    handle: tokio::task::JoinHandle<()>,
}
impl Drop for Listener {
    fn drop(&mut self) {
        self.stop.send_replace(true);
        self.handle.abort();
    }
}

pub struct Remote {
    isolated: bool,
    identity: Option<Identity>,
    clock: Option<Arc<dyn Clock>>,
    state: Arc<Mutex<State>>,
    listener: tokio::sync::Mutex<Option<Listener>>,
}

impl Remote {
    pub fn new(isolated: bool) -> Self {
        Self {
            isolated,
            identity: None,
            clock: None,
            state: Default::default(),
            listener: Default::default(),
        }
    }
    pub fn with_identity(mut self, items: Arc<dyn SecureItems>, namespace: String) -> Self {
        self.identity = Some((items, namespace));
        self
    }
    pub fn with_clock(mut self, clock: Arc<dyn Clock>) -> Self {
        self.clock = Some(clock);
        self
    }
    async fn start(&self, config: RemoteConfig) -> Result<(), RemoteError> {
        let mut listener = self.listener.lock().await;
        if let Some(old) = listener.take() {
            old.stop.send_replace(true);
            old.handle.abort();
            drop(old);
            tokio::task::yield_now().await;
        }
        {
            let mut state = self.state.lock().map_err(|_| TransportUnavailable)?;
            state.link = None;
            state.revoked = config.revoked;
        }
        if !config.enabled {
            return Ok(());
        }
        let ips = if self.isolated {
            vec![Ipv4Addr::LOCALHOST]
        } else {
            if_addrs::get_if_addrs()
                .map_err(|_| TransportUnavailable)?
                .into_iter()
                .filter_map(|interface| match interface.ip() {
                    std::net::IpAddr::V4(ip) if ip.is_private() => Some(ip),
                    _ => None,
                })
                .collect()
        };
        if ips.is_empty() {
            return Err(TransportUnavailable);
        }
        let tls = identity::prepare(self.identity.as_ref(), &ips).await?;
        let bind = if self.isolated {
            Ipv4Addr::LOCALHOST
        } else {
            Ipv4Addr::UNSPECIFIED
        };
        let socket = tokio::net::TcpListener::bind((bind, config.port))
            .await
            .map_err(|_| TransportUnavailable)?;
        let port = socket
            .local_addr()
            .map_err(|_| TransportUnavailable)?
            .port();
        let urls = ips
            .iter()
            .map(|ip| format!("https://{ip}:{port}"))
            .collect::<Vec<_>>();
        let service = RemoteService {
            running: true,
            urls: urls.clone(),
            fingerprint: Some(tls.fingerprint.clone()),
            devices: vec![],
        };
        let (stop, shutdown) = watch::channel(false);
        let handle = tokio::spawn(web::serve(
            socket,
            tls,
            self.state.clone(),
            self.clock.clone(),
            urls,
            shutdown,
        ));
        *listener = Some(Listener {
            service,
            stop,
            handle,
        });
        Ok(())
    }
}

impl RemoteTransport for Remote {
    fn pairing_pin(&self) -> Result<ProtectedInput, RemoteError> {
        let digits = format!("{:06}", rand::random_range(0_u32..1_000_000));
        Ok(ProtectedInput(digits.into_bytes().into_boxed_slice()))
    }
    fn configure(&self, config: RemoteConfig) -> BoxFuture<'_, Result<(), RemoteError>> {
        Box::pin(self.start(config))
    }
    fn status(&self) -> BoxFuture<'_, Result<RemoteService, RemoteError>> {
        Box::pin(async move {
            let listener = self.listener.lock().await;
            let Some(listener) = listener.as_ref().filter(|s| !s.handle.is_finished()) else {
                return Ok(RemoteService::default());
            };
            let mut status = listener.service.clone();
            if let Some(link) = self
                .state
                .lock()
                .map_err(|_| TransportUnavailable)?
                .link
                .as_ref()
                .filter(|l| l.paired)
            {
                status.devices.push(link.device.clone());
            }
            Ok(status)
        })
    }
    fn revoke(&self, peer: DeviceId) -> BoxFuture<'_, Result<(), RemoteError>> {
        Box::pin(async move {
            let mut state = self.state.lock().map_err(|_| TransportUnavailable)?;
            if !state.revoked.contains(&peer) {
                state.revoked.push(peer);
            }
            if state.link.as_ref().is_some_and(|l| l.device.id == peer) {
                state.link = None;
            }
            Ok(())
        })
    }
    fn incoming(&self) -> BoxStream<'static, Result<RemoteInput, RemoteError>> {
        let (tx, rx) = mpsc::channel(32);
        if let Ok(mut state) = self.state.lock() {
            state.incoming = Some(tx);
        }
        Box::pin(Events(rx))
    }
    fn insert_on_host(&self, source: RemoteSession) -> Result<bool, RemoteError> {
        let state = self.state.lock().map_err(|_| TransportUnavailable)?;
        state
            .link
            .as_ref()
            .filter(|link| {
                link.device.id == source.peer && link.paired && link.session == Some(source.session)
            })
            .map(|link| link.insert)
            .ok_or(SessionExpired)
    }
    fn send(&self, reply: RemoteReply) -> BoxFuture<'_, Result<(), RemoteError>> {
        Box::pin(async move {
            let mut state = self.state.lock().map_err(|_| TransportUnavailable)?;
            if let RemoteReply::Disconnect(peer) = reply {
                if state.link.as_ref().is_some_and(|l| l.device.id == peer) {
                    state.link = None;
                }
                return Ok(());
            }
            let link = state.link.as_mut().ok_or(SessionExpired)?;
            match &reply {
                RemoteReply::Pairing {
                    operation,
                    decision,
                } if *operation == link.pairing => {
                    link.paired = *decision == PairingDecision::Accepted;
                }
                RemoteReply::Completed { source, .. }
                | RemoteReply::Failed(source)
                | RemoteReply::Acknowledge { source, .. }
                    if link.paired
                        && source.peer == link.device.id
                        && Some(source.session) == link.session => {}
                _ => return Err(SessionExpired),
            }
            link.messages
                .try_send(reply)
                .map_err(|_| TransportUnavailable)
        })
    }
}
