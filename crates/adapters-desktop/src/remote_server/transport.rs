//! Shared HTTPS/WebSocket transport, embedded browser assets, and connection
//! bounds for the desktop remote-input servers (macOS, Windows, Linux).

use std::collections::HashMap;
use std::future::Future;
use std::net::{IpAddr, Ipv4Addr, SocketAddr};
use std::path::PathBuf;
use std::sync::{Arc, Mutex, Weak};
use std::time::Duration;

use axum::{
    extract::ws::WebSocketUpgrade,
    extract::State,
    response::{Html, IntoResponse},
    routing::get,
    Router,
};
use futures_util::future::BoxFuture;
use hyper_util::rt::{TokioExecutor, TokioIo};
use openless_core::RemoteInputServerBinding;
use tokio::net::TcpListener;
use tokio::sync::{oneshot, watch, OwnedSemaphorePermit, Semaphore};
use tokio::task::JoinSet;
use tokio_rustls::TlsAcceptor;

pub use axum::extract::ws::{Message, WebSocket};

use super::browser;

mod assets {
    pub const INDEX_HTML: &str = include_str!("../../../../shared/assets/remote-input/index.html");
    pub const APP_JS: &str = include_str!("../../../../shared/assets/remote-input/app.js");
    pub const STYLE_CSS: &str = concat!(
        include_str!("../../../../shared/motion.css"),
        "\n",
        include_str!("../../../../shared/assets/remote-input/style.css"),
    );
    pub const ICON_PNG: &[u8] = include_bytes!("../../../../shared/assets/remote-input/icon.png");
    pub const MIC_PNG: &[u8] = include_bytes!("../../../../shared/assets/remote-input/mic.png");
    pub const DONE_PNG: &[u8] = include_bytes!("../../../../shared/assets/remote-input/done.png");
}

const MAX_TOTAL_CONNECTIONS: usize = 64;
// Page assets can keep several HTTP/1 connections while a phone opens its socket.
const MAX_WEBSOCKETS_PER_PEER: usize = 4;
const MAX_CONNECTIONS_PER_PEER: usize = MAX_WEBSOCKETS_PER_PEER + 8;
const HTTP_CONNECTION_LIFETIME: Duration = Duration::from_secs(30);
const MAX_WS_MESSAGE_BYTES: usize = 1024 * 1024;
const TLS_HANDSHAKE_TIMEOUT: Duration = Duration::from_secs(5);

pub const WS_AUTH_TIMEOUT: Duration = Duration::from_secs(15);
pub const KEEPALIVE_PING_SECS: u64 = 30;
pub const IDLE_TIMEOUT_SECS: u64 = 90;
pub const AUDIO_IDLE_TIMEOUT_SECS: u64 = 15;

pub struct RemoteServerConfig {
    pub port: u16,
    pub cert_dir: PathBuf,
    pub backend: Arc<openless_core::OpenLessBackend>,
    pub runtime: tokio::runtime::Handle,
}

pub enum RemoteServerError {
    Tls(String),
    Bind(std::io::Error),
}

pub struct RemoteServerHandle {
    shutdown_tx: Option<oneshot::Sender<()>>,
    conn_shutdown_tx: watch::Sender<bool>,
    join: tokio::task::JoinHandle<()>,
    pub binding: RemoteInputServerBinding,
}

impl RemoteServerHandle {
    pub async fn shutdown(mut self) {
        if let Some(tx) = self.shutdown_tx.take() {
            let _ = tx.send(());
        }
        let _ = self.conn_shutdown_tx.send(true);
        let _ = self.join.await;
    }
}

pub struct WsSession {
    pub socket: WebSocket,
    pub peer_ip: IpAddr,
    pub browser_cookie: Option<openless_core::SecretValue>,
    pub backend: Arc<openless_core::OpenLessBackend>,
    pub shutdown: watch::Receiver<bool>,
}

type SessionCallback = Arc<dyn Fn(WsSession) -> BoxFuture<'static, ()> + Send + Sync>;

struct TransportState {
    backend: Arc<openless_core::OpenLessBackend>,
    cert_der: Vec<u8>,
    conn_shutdown_rx: watch::Receiver<bool>,
    on_session: SessionCallback,
}

struct PeerLimits {
    connections: Arc<Semaphore>,
    websockets: Arc<Semaphore>,
}

struct ConnectionLease {
    ip: IpAddr,
    peer: Arc<PeerLimits>,
    _total: OwnedSemaphorePermit,
    _peer: OwnedSemaphorePermit,
}

struct ConnectionLimits {
    total: Arc<Semaphore>,
    peers: Mutex<HashMap<IpAddr, Weak<PeerLimits>>>,
}

impl ConnectionLimits {
    fn new() -> Self {
        Self {
            total: Arc::new(Semaphore::new(MAX_TOTAL_CONNECTIONS)),
            peers: Mutex::default(),
        }
    }

    fn try_acquire(&self, ip: IpAddr) -> Option<Arc<ConnectionLease>> {
        let total = self.total.clone().try_acquire_owned().ok()?;
        let peer = self.peer(ip);
        Some(Arc::new(ConnectionLease {
            ip,
            _total: total,
            _peer: peer.connections.clone().try_acquire_owned().ok()?,
            peer,
        }))
    }

    fn peer(&self, ip: IpAddr) -> Arc<PeerLimits> {
        let mut peers = self.peers.lock().unwrap_or_else(|e| e.into_inner());
        peers.retain(|_, peer| peer.strong_count() != 0);
        if let Some(peer) = peers.get(&ip).and_then(Weak::upgrade) {
            return peer;
        }
        let peer = Arc::new(PeerLimits {
            connections: Arc::new(Semaphore::new(MAX_CONNECTIONS_PER_PEER)),
            websockets: Arc::new(Semaphore::new(MAX_WEBSOCKETS_PER_PEER)),
        });
        peers.insert(ip, Arc::downgrade(&peer));
        peer
    }
}

pub async fn bounded_handshake<T>(
    work: impl Future<Output = T>,
    shutdown: &mut watch::Receiver<bool>,
    deadline: Duration,
) -> Option<T> {
    if *shutdown.borrow() {
        return None;
    }
    tokio::select! {
        biased;
        _ = shutdown.changed() => None,
        result = tokio::time::timeout(deadline, work) => result.ok(),
    }
}

fn is_private_lan(ip: &Ipv4Addr) -> bool {
    let o = ip.octets();
    !ip.is_loopback()
        && !ip.is_link_local()
        && ((o[0] == 192 && o[1] == 168)
            || o[0] == 10
            || (o[0] == 172 && (16..=31).contains(&o[1])))
}

pub fn local_lan_ipv4s() -> Vec<String> {
    let mut out = local_ip_address::list_afinet_netifas()
        .unwrap_or_default()
        .into_iter()
        .filter_map(|(_, ip)| match ip {
            IpAddr::V4(v4) if is_private_lan(&v4) => Some(v4),
            _ => None,
        })
        .collect::<Vec<_>>();
    out.sort();
    out.dedup();
    out.iter().map(ToString::to_string).collect()
}

fn access_urls(ips: Vec<String>, port: u16) -> Vec<String> {
    ips.into_iter()
        .map(|ip| format!("https://{ip}:{port}"))
        .collect()
}

fn image(bytes: &'static [u8]) -> ([(axum::http::HeaderName, &'static str); 1], &'static [u8]) {
    ([(axum::http::header::CONTENT_TYPE, "image/png")], bytes)
}

fn build_router(state: Arc<TransportState>) -> Router {
    Router::new()
        .route("/", get(index_handler))
        .route(
            "/app.js",
            get(|| async {
                (
                    [(
                        axum::http::header::CONTENT_TYPE,
                        "application/javascript; charset=utf-8",
                    )],
                    assets::APP_JS,
                )
            }),
        )
        .route(
            "/style.css",
            get(|| async {
                (
                    [(axum::http::header::CONTENT_TYPE, "text/css; charset=utf-8")],
                    assets::STYLE_CSS,
                )
            }),
        )
        .route("/icon.png", get(|| async { image(assets::ICON_PNG) }))
        .route("/mic.png", get(|| async { image(assets::MIC_PNG) }))
        .route("/done.png", get(|| async { image(assets::DONE_PNG) }))
        .route(
            "/cert.cer",
            get(|State(state): State<Arc<TransportState>>| async move {
                (
                    [
                        (
                            axum::http::header::CONTENT_TYPE,
                            "application/x-x509-ca-cert",
                        ),
                        (axum::http::header::CACHE_CONTROL, "no-store"),
                    ],
                    state.cert_der.clone(),
                )
            }),
        )
        .route(
            "/cert.mobileconfig",
            get(|State(state): State<Arc<TransportState>>| async move {
                (
                    [
                        (
                            axum::http::header::CONTENT_TYPE,
                            "application/x-apple-aspen-config",
                        ),
                        (axum::http::header::CACHE_CONTROL, "no-store"),
                    ],
                    openless_remote_tls::mobileconfig(&state.cert_der),
                )
            }),
        )
        .route("/ws", get(ws_upgrade))
        .with_state(state)
}

async fn index_handler(
    headers: axum::http::HeaderMap,
    State(state): State<Arc<TransportState>>,
) -> impl IntoResponse {
    let lang = state
        .backend
        .services()
        .remote_input
        .status()
        .map(|status| status.locale)
        .unwrap_or_else(|_| "zh-CN".to_string());
    let default_mode = if state.backend.get_preferences().remote_input_default_mode == "hold" {
        "hold"
    } else {
        "toggle"
    };
    let response_headers = browser::page_headers(&headers);
    (
        response_headers,
        Html(
            assets::INDEX_HTML
                .replace("%%OL_LANG%%", &lang)
                .replace("%%OL_DEFAULT_MODE%%", default_mode),
        ),
    )
}

async fn ws_upgrade(
    headers: axum::http::HeaderMap,
    State(state): State<Arc<TransportState>>,
    axum::Extension(lease): axum::Extension<Arc<ConnectionLease>>,
    ws: WebSocketUpgrade,
) -> impl IntoResponse {
    let (browser_cookie, set_cookie) = match browser::websocket_cookie(&headers) {
        Ok(pair) => pair,
        Err(status) => return status.into_response(),
    };
    let Ok(upgrade) = lease.peer.websockets.clone().try_acquire_owned() else {
        return axum::http::StatusCode::TOO_MANY_REQUESTS.into_response();
    };
    let on_session = Arc::clone(&state.on_session);
    let backend = Arc::clone(&state.backend);
    let shutdown = state.conn_shutdown_rx.clone();
    let mut response = ws
        .max_frame_size(MAX_WS_MESSAGE_BYTES)
        .max_message_size(MAX_WS_MESSAGE_BYTES)
        .on_upgrade(move |socket| async move {
            // Keep both total and per-peer permits held through the upgraded WS lifetime.
            let peer_ip = lease.ip;
            let _permits = (lease, upgrade);
            on_session(WsSession {
                socket,
                peer_ip,
                browser_cookie,
                backend,
                shutdown,
            })
            .await;
        });
    if let Some(cookie) = set_cookie {
        response
            .headers_mut()
            .append(axum::http::header::SET_COOKIE, cookie);
    }
    response
}

pub async fn start<F, Fut>(
    cfg: RemoteServerConfig,
    on_session: F,
) -> Result<RemoteServerHandle, RemoteServerError>
where
    F: Fn(WsSession) -> Fut + Send + Sync + 'static,
    Fut: Future<Output = ()> + Send + 'static,
{
    let mut sans = vec!["localhost".to_string(), "127.0.0.1".to_string()];
    // Advertise the exact addresses used for the certificate, even during a network change.
    let ips = local_lan_ipv4s();
    sans.extend(ips.iter().cloned());
    let identity = openless_remote_tls::load_or_create(&cfg.cert_dir, &sans)
        .map_err(RemoteServerError::Tls)?;
    let ca_fingerprint_sha256 = identity.ca_fingerprint_sha256;
    let cert_der = identity.trust_cert;
    let acceptor = TlsAcceptor::from(identity.server_config);

    let addr = SocketAddr::from(([0, 0, 0, 0], cfg.port));
    let listener = TcpListener::bind(addr)
        .await
        .map_err(RemoteServerError::Bind)?;
    let port = listener
        .local_addr()
        .map_err(RemoteServerError::Bind)?
        .port();

    let (conn_shutdown_tx, conn_shutdown_rx) = watch::channel(false);
    let state = Arc::new(TransportState {
        backend: cfg.backend,
        cert_der,
        conn_shutdown_rx: conn_shutdown_rx.clone(),
        on_session: Arc::new(move |session| Box::pin(on_session(session))),
    });
    let router = build_router(state);

    let (shutdown_tx, mut shutdown_rx) = oneshot::channel();
    let join = cfg.runtime.spawn(async move {
        let limits = ConnectionLimits::new();
        let mut connections = JoinSet::new();
        loop {
            tokio::select! {
                _ = &mut shutdown_rx => {
                    log::info!("[remote-input] accept loop shutting down");
                    break;
                }
                _ = connections.join_next(), if !connections.is_empty() => {},
                accepted = listener.accept() => {
                    let (tcp, peer) = match accepted {
                        Ok(pair) => pair,
                        Err(e) => {
                            log::warn!("[remote-input] accept error: {e}");
                            continue;
                        }
                    };
                    let Some(lease) = limits.try_acquire(peer.ip()) else { continue };
                    log::info!("[remote-input] 收到 TCP 连接，来自 {peer}");
                    let acceptor = acceptor.clone();
                    let mut closing = conn_shutdown_rx.clone();
                    let service = router
                        .clone()
                        .layer(axum::Extension(lease.clone()));
                    connections.spawn(async move {
                        let _lease = lease;
                        let Some(Ok(tls)) =
                            bounded_handshake(acceptor.accept(tcp), &mut closing, TLS_HANDSHAKE_TIMEOUT)
                                .await
                        else {
                            return;
                        };
                        if *closing.borrow() {
                            return;
                        }
                        let io = TokioIo::new(tls);
                        let service = hyper_util::service::TowerToHyperService::new(service);
                        let builder = hyper_util::server::conn::auto::Builder::new(TokioExecutor::new());
                        tokio::select! {
                            biased;
                            _ = closing.changed() => {},
                            _ = tokio::time::timeout(HTTP_CONNECTION_LIFETIME,
                                builder.serve_connection_with_upgrades(io, service)) => {},
                        }
                    });
                }
            }
        }
        connections.abort_all();
        while connections.join_next().await.is_some() {}
    });

    Ok(RemoteServerHandle {
        shutdown_tx: Some(shutdown_tx),
        conn_shutdown_tx,
        join,
        binding: RemoteInputServerBinding {
            port,
            urls: access_urls(ips, port),
            urls_stale: false,
            ca_fingerprint_sha256: Some(ca_fingerprint_sha256),
        },
    })
}

#[cfg(test)]
mod tests {
    use super::*;
    use openless_core::{
        BackendConfig, BackendError, BackendErrorCode, OpenLessBackend, PlatformProfile,
    };
    use tokio::io::{AsyncReadExt, AsyncWriteExt};

    fn fixture_backend() -> Arc<OpenLessBackend> {
        Arc::new(OpenLessBackend::blocked_startup(
            BackendConfig::for_profile(
                PlatformProfile::portable().with_capabilities(Default::default()),
            ),
            BackendError::new(BackendErrorCode::Platform, "fixture"),
        ))
    }

    use tokio::io::{AsyncBufReadExt, BufReader};
    use tokio_rustls::{client::TlsStream, rustls, TlsConnector};

    struct Browser {
        port: u16,
        tls: TlsConnector,
        ca: Vec<u8>,
        released: tokio::sync::mpsc::UnboundedReceiver<()>,
    }

    impl Browser {
        async fn start() -> (Self, RemoteServerHandle) {
            openless_remote_tls::install_tls_crypto_provider();
            let dir = tempfile::tempdir().unwrap();
            let identity =
                openless_remote_tls::load_or_create(dir.path(), &["localhost".into()]).unwrap();
            let ca = identity.trust_cert;
            let mut roots = rustls::RootCertStore::empty();
            roots.add(ca.clone().into()).unwrap();
            let config = rustls::ClientConfig::builder_with_provider(Arc::clone(
                identity.server_config.crypto_provider(),
            ))
            .with_safe_default_protocol_versions()
            .unwrap()
            .with_root_certificates(roots)
            .with_no_client_auth();
            let (release, released) = tokio::sync::mpsc::unbounded_channel();
            let handle = start(
                RemoteServerConfig {
                    port: 0,
                    cert_dir: dir.path().into(),
                    backend: fixture_backend(),
                    runtime: tokio::runtime::Handle::current(),
                },
                move |mut session| {
                    let release = release.clone();
                    async move {
                        tokio::select! {
                            _ = session.socket.recv() => return,
                            _ = session.shutdown.changed() => {}
                        }
                        drop(session);
                        let _ = release.send(());
                    }
                },
            )
            .await
            .ok()
            .expect("remote input must start");
            let client = Self {
                port: handle.binding.port,
                tls: TlsConnector::from(Arc::new(config)),
                ca,
                released,
            };
            (client, handle)
        }

        async fn request(
            &self,
            path: &str,
            origin: Option<&str>,
        ) -> (String, Vec<u8>, TlsStream<tokio::net::TcpStream>) {
            tokio::time::timeout(Duration::from_secs(5), async {
                let tcp = tokio::net::TcpStream::connect(("127.0.0.1", self.port))
                    .await
                    .unwrap();
                let mut tls = self
                    .tls
                    .connect("localhost".try_into().unwrap(), tcp)
                    .await
                    .unwrap();
                let extra = match origin {
                    None => "Connection: keep-alive\r\n".to_owned(),
                    Some(origin) => format!(
                        "Connection: Upgrade\r\nUpgrade: websocket\r\nSec-WebSocket-Version: 13\r\n\
                         Sec-WebSocket-Key: {{SECRET_r17dg424}}==\r\nOrigin: {origin}\r\n"
                    ),
                };
                let request = format!(
                    "GET {path} HTTP/1.1\r\nHost: localhost:{}\r\n{extra}\r\n",
                    self.port
                );
                tls.write_all(request.as_bytes()).await.unwrap();
                tls.flush().await.unwrap();
                let mut reader = BufReader::new(tls);
                let mut headers = String::new();
                while !headers.ends_with("\r\n\r\n") {
                    assert_ne!(reader.read_line(&mut headers).await.unwrap(), 0, "{path}");
                }
                let headers = headers.to_ascii_lowercase();
                let length = headers
                    .lines()
                    .find_map(|line| line.strip_prefix("content-length: "))
                    .map_or(0, |size| size.parse().unwrap());
                let mut body = vec![0; length];
                reader.read_exact(&mut body).await.unwrap();
                (headers, body, reader.into_inner())
            })
            .await
            .expect("browser request timed out")
        }
    }

    #[test]
    fn private_lan_filter_accepts_only_rfc1918_addresses() {
        for ok in ["10.0.0.1", "172.16.0.1", "172.31.255.254", "192.168.1.5"] {
            assert!(is_private_lan(&ok.parse().unwrap()), "{ok} should match");
        }
        for bad in [
            "127.0.0.1",
            "169.254.1.1",
            "172.15.0.1",
            "172.32.0.1",
            "8.8.8.8",
        ] {
            assert!(
                !is_private_lan(&bad.parse().unwrap()),
                "{bad} should not match"
            );
        }
    }

    #[test]
    fn access_urls_use_the_bound_port_and_certificate_addresses() {
        assert_eq!(
            access_urls(vec!["10.0.0.1".into(), "192.168.1.5".into()], 8443),
            ["https://10.0.0.1:8443", "https://192.168.1.5:8443"]
        );
        assert!(access_urls(Vec::new(), 8443).is_empty());
    }

    #[tokio::test]
    async fn preauth_connections_are_bounded_and_handshake_shutdown_is_prompt() {
        let limits = ConnectionLimits::new();
        let ip: IpAddr = "127.0.0.1".parse().unwrap();
        let mut leases: Vec<_> = (0..MAX_CONNECTIONS_PER_PEER)
            .map(|_| limits.try_acquire(ip).unwrap())
            .collect();
        assert!(limits.try_acquire(ip).is_none());

        // The other connections stay open while one is upgraded.
        let lease = leases.pop().unwrap();
        let upgraded = Arc::clone(&lease);
        drop(lease);
        assert!(limits.try_acquire(ip).is_none());
        drop(upgraded);
        assert!(limits.try_acquire(ip).is_some());
        drop(leases);
        assert_eq!(limits.total.available_permits(), MAX_TOTAL_CONNECTIONS);

        let (send, mut receive) = watch::channel(false);
        assert!(bounded_handshake(
            std::future::pending::<()>(),
            &mut receive,
            Duration::from_millis(20)
        )
        .await
        .is_none());
        send.send(true).unwrap();
        assert!(bounded_handshake(
            std::future::pending::<()>(),
            &mut receive,
            Duration::from_secs(5)
        )
        .await
        .is_none());
    }

    #[tokio::test]
    async fn browser_assets_and_websockets_share_a_peer_without_starvation() {
        let (mut browser, handle) = Browser::start().await;
        let paths = [
            "/",
            "/style.css",
            "/app.js",
            "/icon.png",
            "/mic.png",
            "/done.png",
        ];
        let assets =
            futures_util::future::join_all(paths.map(|path| browser.request(path, None))).await;
        for (headers, body, _) in &assets {
            assert!(headers.starts_with("http/1.1 200 ok") && !body.is_empty());
        }
        let (headers, index, _) = &assets[0];
        assert!(headers.contains("cache-control: no-store"));
        assert!(headers.contains("__host-ol_remote_device="));
        let index = std::str::from_utf8(index).unwrap();
        assert!(!index.contains("%%OL_LANG%%") && !index.contains("%%OL_DEFAULT_MODE%%"));
        assert!(assets[1]
            .0
            .contains("content-type: text/css; charset=utf-8"));
        assert!(std::str::from_utf8(&assets[1].1)
            .unwrap()
            .contains(include_str!("../../../../shared/motion.css")));

        let origin = format!("https://localhost:{}", browser.port);
        let mut sessions = Vec::new();
        for _ in 0..MAX_WEBSOCKETS_PER_PEER {
            let (response, _, socket) = browser.request("/ws", Some(&origin)).await;
            assert!(response.starts_with("http/1.1 101 "), "{response}");
            sessions.push(socket);
        }
        let (response, _, _) = browser.request("/ws", Some(&origin)).await;
        assert!(response.starts_with("http/1.1 429 "), "{response}");
        // Keep every client open. Only server shutdown should release the upgrades.
        tokio::time::timeout(Duration::from_secs(2), async {
            handle.shutdown().await;
            for _ in &sessions {
                browser.released.recv().await.expect("session shutdown");
            }
        })
        .await
        .expect("all upgraded sockets must observe shutdown");
        drop((assets, sessions));
    }

    #[tokio::test]
    async fn certificate_routes_match_presented_authority_and_reject_cross_origin_ws() {
        let (browser, handle) = Browser::start().await;
        let (headers, body, _) = browser.request("/cert.cer", None).await;
        assert!(headers.contains("application/x-x509-ca-cert"));
        assert_eq!(body, browser.ca);
        let (headers, body, _) = browser.request("/cert.mobileconfig", None).await;
        assert!(headers.contains("application/x-apple-aspen-config"));
        assert!(std::str::from_utf8(&body).unwrap().contains("<plist"));
        let (headers, _, _) = browser.request("/ws", Some("https://evil.example")).await;
        assert!(headers.starts_with("http/1.1 403 forbidden"), "{headers}");
        handle.shutdown().await;
    }

    #[tokio::test]
    async fn shutdown_cancels_stalled_tls_handshake_and_releases_listener() {
        openless_remote_tls::install_tls_crypto_provider();
        let cert_dir = tempfile::tempdir().unwrap();
        let handle = start(
            RemoteServerConfig {
                port: 0,
                cert_dir: cert_dir.path().to_path_buf(),
                backend: fixture_backend(),
                runtime: tokio::runtime::Handle::current(),
            },
            |_| async {},
        )
        .await
        .ok()
        .expect("remote server must start on ephemeral port");
        let port = handle.binding.port;
        assert_ne!(port, 0);
        assert!(handle
            .binding
            .ca_fingerprint_sha256
            .as_ref()
            .is_some_and(|s| !s.is_empty()));

        let _stalled = tokio::net::TcpStream::connect(("127.0.0.1", port))
            .await
            .unwrap();
        tokio::time::timeout(Duration::from_secs(2), handle.shutdown())
            .await
            .expect("shutdown must abort stalled TLS handshake promptly");

        let rebound = TcpListener::bind(SocketAddr::from(([0, 0, 0, 0], port))).await;
        assert!(
            rebound.is_ok(),
            "bound port must be released after shutdown"
        );
    }
}
