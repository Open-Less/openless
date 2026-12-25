use std::net::{IpAddr, Ipv4Addr, Ipv6Addr, SocketAddr};
use std::sync::Arc;
use std::time::{Duration, Instant};

use crate::desktop_host::{self, AppHandle};
use axum::{
    extract::ws::{Message, WebSocket, WebSocketUpgrade},
    extract::State,
    response::{Html, IntoResponse},
    routing::get,
    Router,
};
use hyper_util::rt::{TokioExecutor, TokioIo};
use serde::Serialize;
use tokio::net::TcpListener;
use tokio_rustls::TlsAcceptor;

mod assets {
    pub const INDEX_HTML: &str = include_str!("../../../app/assets/remote-input/index.html");
    pub const APP_JS: &str = include_str!("../../../app/assets/remote-input/app.js");
    pub const STYLE_CSS: &str = concat!(
        include_str!("../../../app/shared/motion.css"),
        "\n",
        include_str!("../../../app/assets/remote-input/style.css"),
    );
    pub const ICON_PNG: &[u8] = include_bytes!("../../../app/assets/remote-input/icon.png");
    pub const MIC_PNG: &[u8] = include_bytes!("../../../app/assets/remote-input/mic.png");
    pub const DONE_PNG: &[u8] = include_bytes!("../../../app/assets/remote-input/done.png");
}

const HEADER_HTML: &str = "text/html; charset=utf-8";
const HEADER_JS: &str = "application/javascript; charset=utf-8";
const HEADER_CSS: &str = "text/css; charset=utf-8";

const KEEPALIVE_PING_SECS: u64 = 30;
const IDLE_TIMEOUT_SECS: u64 = 90;
const AUDIO_IDLE_TIMEOUT_SECS: u64 = 15;

pub struct RemoteServerConfig {
    pub port: u16,
    pub backend: Arc<openless_core::OpenLessBackend>,
    pub app: AppHandle,
}

/// How `_openless-remote._tcp` is being announced and how to stop it:
/// our own UDP 5353 responder (watch channel), or — Linux only — the
/// system Avahi daemon reached over D-Bus / via `avahi-publish-service`.
/// Mirrors `MdnsShutdown` in `linux/host/src/remote_input.rs`.
enum MdnsShutdown {
    Watch(tokio::sync::watch::Sender<bool>),
    #[cfg(target_os = "linux")]
    AvahiChild(tokio::process::Child),
}

impl MdnsShutdown {
    async fn shutdown(mut self) {
        match &mut self {
            MdnsShutdown::Watch(tx) => {
                let _ = tx.send(true);
            }
            #[cfg(target_os = "linux")]
            MdnsShutdown::AvahiChild(child) => {
                let _ = child.kill().await;
                let _ = child.wait().await;
            }
        }
    }
}

pub struct RemoteServerHandle {
    shutdown_tx: Option<tokio::sync::oneshot::Sender<()>>,
    mdns_shutdown_tx: Option<MdnsShutdown>,
    conn_shutdown_tx: tokio::sync::watch::Sender<bool>,
    join: crate::desktop_host::runtime::JoinHandle<()>,
    pub bound_port: u16,
    pub ca_fingerprint_sha256: String,
    /// Whether the mDNS responder bound 5353 and is announcing the service.
    pub mdns_advertised: bool,
}

impl RemoteServerHandle {
    pub async fn shutdown(mut self) {
        if let Some(tx) = self.shutdown_tx.take() {
            let _ = tx.send(());
        }
        if let Some(mdns) = self.mdns_shutdown_tx.take() {
            mdns.shutdown().await;
        }
        let _ = self.conn_shutdown_tx.send(true);
        let _ = self.join.await;
    }
}

pub fn generate_pin() -> String {
    const LIMIT: u32 = u32::MAX - (u32::MAX % 1_000_000);
    loop {
        let b = uuid::Uuid::new_v4().into_bytes();
        let n = u32::from_le_bytes([b[0], b[1], b[2], b[3]]);
        if n < LIMIT {
            return format!("{:06}", n % 1_000_000);
        }
    }
}

fn pin_path(app: &AppHandle) -> Option<std::path::PathBuf> {
    desktop_host::config_dir(app)
        .ok()
        .map(|d| d.join("remote-input-pin.txt"))
}

#[cfg_attr(
    target_os = "macos",
    path = "../../../macos/host/src/remote_server/pin_persistence.rs"
)]
#[cfg_attr(
    windows,
    path = "../../../windows/host/src/remote_server/pin_persistence.rs"
)]
mod pin_persistence;

pub fn load_or_create_pin(app: &AppHandle) -> std::io::Result<String> {
    let path = pin_path(app).ok_or_else(|| {
        std::io::Error::new(
            std::io::ErrorKind::NotFound,
            "OpenLess config directory is unavailable",
        )
    })?;
    pin_persistence::load_or_create_pin_at_path(&path, generate_pin)
}

pub fn save_pin(app: &AppHandle, pin: &str) -> std::io::Result<()> {
    let path = pin_path(app).ok_or_else(|| {
        std::io::Error::new(
            std::io::ErrorKind::NotFound,
            "OpenLess config directory is unavailable",
        )
    })?;
    pin_persistence::persist_pin_atomically(&path, pin)
}

fn is_private_lan(ip: &Ipv4Addr) -> bool {
    let o = ip.octets();
    !ip.is_loopback()
        && !ip.is_link_local()
        && ((o[0] == 192 && o[1] == 168)
            || o[0] == 10
            || (o[0] == 172 && (16..=31).contains(&o[1])))
}

pub fn local_lan_ipv4s() -> Vec<Ipv4Addr> {
    let mut out: Vec<Ipv4Addr> = Vec::new();
    if let Ok(ifaces) = local_ip_address::list_afinet_netifas() {
        for (_name, ip) in ifaces {
            if let IpAddr::V4(v4) = ip {
                if is_private_lan(&v4) {
                    out.push(v4);
                }
            }
        }
    }
    out.sort();
    out.dedup();
    out
}

pub fn access_urls(port: u16) -> Vec<String> {
    local_lan_ipv4s()
        .iter()
        .map(|ip| format!("https://{ip}:{port}"))
        .collect()
}

/// Every LAN address of this machine across all NICs (private IPv4 plus
/// global/link-local IPv6, loopback excluded), sorted v4-first. Used for
/// the pairing QR payload, the settings IP list and TLS SANs.
pub fn local_lan_ips() -> Vec<IpAddr> {
    let mut v4: Vec<Ipv4Addr> = Vec::new();
    let mut v6: Vec<Ipv6Addr> = Vec::new();
    if let Ok(ifaces) = local_ip_address::list_afinet_netifas() {
        for (_name, ip) in ifaces {
            match ip {
                IpAddr::V4(addr) if is_private_lan(&addr) => v4.push(addr),
                IpAddr::V6(addr) if !addr.is_loopback() && !addr.is_unspecified() => {
                    v6.push(addr)
                }
                _ => {}
            }
        }
    }
    v4.sort();
    v4.dedup();
    v6.sort();
    v6.dedup();
    v4.into_iter().map(IpAddr::V4).chain(v6.into_iter().map(IpAddr::V6)).collect()
}

/// Best-effort mDNS responder for `_openless-remote._tcp.local.`: answers
/// PTR/SRV/TXT queries on 224.0.0.251:5353 (and ff02::fb) with this host's
/// port and LAN addresses. Returns `false` when the socket cannot be bound
/// (e.g. another responder owns mDNS) — callers must surface that honestly
/// instead of claiming discovery works.
///
/// Bind UDP 5353 the way every system mDNS responder does: `SO_REUSEADDR`
/// plus `SO_REUSEPORT` (Linux/macOS) set *before* `bind`, so this socket can
/// coexist with avahi-daemon / systemd-resolved (Linux) or mDNSResponder
/// (macOS) instead of failing with AddrInUse. Windows has no SO_REUSEPORT in
/// socket2 — SO_REUSEADDR alone is what a Windows mDNS socket can offer, and
/// where even that fails the caller honestly reports "not advertised" while
/// the QR/IP pairing path keeps working. Also joins 224.0.0.251 on every
/// LAN IPv4 so multicast queries reach us even when a system responder did
/// not hand unicast delivery to this socket.
#[cfg(any(target_os = "linux", target_os = "macos", windows))]
fn bind_mdns_udp5353(lan_v4: &[Ipv4Addr]) -> std::io::Result<std::net::UdpSocket> {
    let socket = socket2::Socket::new(
        socket2::Domain::IPV4,
        socket2::Type::DGRAM,
        Some(socket2::Protocol::UDP),
    )?;
    socket.set_reuse_address(true)?;
    #[cfg(any(target_os = "linux", target_os = "macos"))]
    socket.set_reuse_port(true)?;
    socket.bind(&std::net::SocketAddr::from((Ipv4Addr::UNSPECIFIED, 5353)).into())?;
    let _ = socket.set_broadcast(true);
    for ip in lan_v4 {
        let _ = socket.join_multicast_v4(&Ipv4Addr::new(224, 0, 0, 251), ip);
    }
    Ok(socket.into())
}

#[cfg(target_os = "linux")]
fn start_avahi_publisher(port: u16) -> Option<MdnsShutdown> {
    if let Some(shutdown) = publish_via_avahi_dbus(port) {
        return Some(shutdown);
    }
    let mut child = tokio::process::Command::new("avahi-publish-service")
        .arg(format!("OpenLess-Remote@{port}"))
        .arg(openless_core::REMOTE_INPUT_MDNS_SERVICE_TYPE.trim_end_matches('.'))
        .arg(port.to_string())
        .arg("openless=remote1")
        .stdin(std::process::Stdio::null())
        .stdout(std::process::Stdio::null())
        .stderr(std::process::Stdio::null())
        .kill_on_drop(true)
        .spawn()
        .ok()?;
    match child.try_wait() {
        Ok(None) => {
            log::info!(
                "[remote-input] mDNS: publishing _openless-remote._tcp via avahi-publish-service on {port}"
            );
            Some(MdnsShutdown::AvahiChild(child))
        }
        _ => None,
    }
}

/// Register the service with a running avahi-daemon over the system D-Bus
/// (`org.freedesktop.Avahi` EntryGroup). The EntryGroup must stay alive
/// while published, so a detached thread owns the connection, blocks on
/// the shutdown watch channel, then frees the group.
#[cfg(target_os = "linux")]
fn publish_via_avahi_dbus(port: u16) -> Option<MdnsShutdown> {
    use dbus::blocking::BlockingSender;
    use std::time::Duration;

    const AVAHI_DEST: &str = "org.freedesktop.Avahi";
    const AVAHI_SERVER: &str = "/";
    const AVAHI_IFACE: &str = "org.freedesktop.Avahi.Server";
    const AVAHI_GROUP_IFACE: &str = "org.freedesktop.Avahi.EntryGroup";

    let connection = dbus::blocking::Connection::new_system().ok()?;
    let group_path: dbus::strings::Path = connection
        .send_with_reply_and_block(
            dbus::Message::new_method_call(AVAHI_DEST, AVAHI_SERVER, AVAHI_IFACE, "EntryGroupNew")
                .expect("static Avahi method call"),
            Duration::from_secs(5),
        )
        .ok()?
        .read1()
        .ok()?;
    let service = openless_core::REMOTE_INPUT_MDNS_SERVICE_TYPE.trim_end_matches('.');
    let txt: Vec<Vec<u8>> = vec![b"openless=remote1".to_vec()];
    connection
        .send_with_reply_and_block(
            dbus::Message::new_method_call(
                AVAHI_DEST,
                &group_path,
                AVAHI_GROUP_IFACE,
                "AddService",
            )
            .expect("static Avahi method call")
            .append1((-1i32, -1i32, 0u32, format!("OpenLess-Remote@{port}")))
            .append1((service.to_string(), String::new(), String::new()))
            .append1((port, txt)),
            Duration::from_secs(5),
        )
        .ok()?;
    connection
        .send_with_reply_and_block(
            dbus::Message::new_method_call(AVAHI_DEST, &group_path, AVAHI_GROUP_IFACE, "Commit")
                .expect("static Avahi method call"),
            Duration::from_secs(5),
        )
        .ok()?;
    log::info!(
        "[remote-input] mDNS: publishing _openless-remote._tcp via Avahi D-Bus on {port}"
    );
    let (tx, mut rx) = tokio::sync::watch::channel(false);
    std::thread::spawn(move || {
        let _ = rx.wait_for(|done| *done);
        if let Ok(msg) = dbus::Message::new_method_call(
            AVAHI_DEST,
            &group_path,
            AVAHI_GROUP_IFACE,
            "Free",
        ) {
            let _ = connection.send_with_reply_and_block(msg, Duration::from_secs(2));
        }
    });
    Some(MdnsShutdown::Watch(tx))
}

fn start_mdns_responder(port: u16, ips: Vec<IpAddr>) -> Option<MdnsShutdown> {
    #[cfg(target_os = "linux")]
    if let Some(shutdown) = start_avahi_publisher(port) {
        return Some(shutdown);
    }
    #[cfg(any(target_os = "linux", target_os = "macos", windows))]
    let lan_v4: Vec<Ipv4Addr> = ips
        .iter()
        .filter_map(|ip| match ip {
            IpAddr::V4(v4) => Some(*v4),
            _ => None,
        })
        .collect();
    #[cfg(any(target_os = "linux", target_os = "macos", windows))]
    let socket = match bind_mdns_udp5353(&lan_v4) {
        Ok(s) => s,
        Err(error) => {
            log::warn!("[remote-input] mDNS 5353 无法绑定（{error}），仅二维码/IP 配对可用");
            return None;
        }
    };
    #[cfg(not(any(target_os = "linux", target_os = "macos", windows)))]
    let socket = std::net::UdpSocket::bind(("0.0.0.0", 5353))
        .or_else(|_| std::net::UdpSocket::bind(("127.0.0.1", 5353)))
        .ok()?;
    let _ = socket.set_nonblocking(true);
    let service = openless_core::REMOTE_INPUT_MDNS_SERVICE_TYPE;
    // DNS label: the '@' separator is legal in mDNS instance names and
    // must NOT be a space (spaces are invalid in DNS labels).
    let instance = format!("OpenLess-Remote@{port}.{service}");
    let host = format!("openless-remote-{port}.local.");
    let (shutdown_tx, mut shutdown_rx) = tokio::sync::watch::channel(false);
    tokio::spawn(async move {
        let socket = match tokio::net::UdpSocket::from_std(socket) {
            Ok(s) => s,
            Err(_) => return,
        };
        let mut buf = vec![0u8; 2048];
        loop {
            tokio::select! {
                _ = shutdown_rx.changed() => return,
                received = socket.recv_from(&mut buf) => {
            let Ok((len, peer)) = received else {
                tokio::time::sleep(Duration::from_millis(200)).await;
                continue;
            };
            let query = &buf[..len];
            if !query_mentions_service(query, service) {
                continue;
            }
            if let Some(reply) = build_mdns_reply(query, &instance, &host, port, &ips) {
                let _ = socket.send_to(&reply, peer).await;
            }
                }
            }
        }
    });
    Some(MdnsShutdown::Watch(shutdown_tx))
}

fn query_mentions_service(query: &[u8], service: &str) -> bool {
    // DNS names are case-insensitive length-prefixed labels; a substring
    // scan on the dotted form is sufficient for a best-effort responder.
    let mut decoded = String::with_capacity(query.len());
    for chunk in query.windows(2) {
        if chunk[0] == 0 && chunk[1].is_ascii_graphic() {
            decoded.push('.');
        }
        if chunk[1].is_ascii_graphic() || chunk[1] == b'-' || chunk[1] == b'_' {
            decoded.push(chunk[1] as char);
        }
    }
    decoded.to_ascii_lowercase().contains(&service.trim_end_matches('.').to_ascii_lowercase())
}

fn dns_encode_name(out: &mut Vec<u8>, name: &str) {
    for label in name.trim_end_matches('.').split('.') {
        if label.is_empty() || label.len() > 63 {
            continue;
        }
        out.push(label.len() as u8);
        out.extend_from_slice(label.as_bytes());
    }
    out.push(0);
}

fn build_mdns_reply(query: &[u8], instance: &str, host: &str, port: u16, ips: &[IpAddr]) -> Option<Vec<u8>> {
    if query.len() < 12 {
        return None;
    }
    let id = u16::from_be_bytes([query[0], query[1]]);
    let mut out = Vec::with_capacity(256);
    out.extend_from_slice(&id.to_be_bytes());
    out.extend_from_slice(&0x8400u16.to_be_bytes()); // response + authoritative
    out.extend_from_slice(&0u16.to_be_bytes()); // qdcount
    let mut answers: Vec<Vec<u8>> = Vec::new();
    let mut push_rr = |name: &str, rtype: u16, rdata: &[u8]| {
        let mut rr = Vec::new();
        dns_encode_name(&mut rr, name);
        rr.extend_from_slice(&rtype.to_be_bytes());
        rr.extend_from_slice(&1u16.to_be_bytes()); // class IN (mDNS cache-flush bit omitted)
        rr.extend_from_slice(&120u32.to_be_bytes()); // TTL
        rr.extend_from_slice(&(rdata.len() as u16).to_be_bytes());
        rr.extend_from_slice(rdata);
        answers.push(rr);
    };
    // PTR: service -> instance
    let mut ptr_rdata = Vec::new();
    dns_encode_name(&mut ptr_rdata, instance);
    push_rr(openless_core::REMOTE_INPUT_MDNS_SERVICE_TYPE, 12, &ptr_rdata);
    // SRV: instance -> host:port
    let mut srv_rdata = Vec::new();
    srv_rdata.extend_from_slice(&0u16.to_be_bytes());
    srv_rdata.extend_from_slice(&0u16.to_be_bytes());
    srv_rdata.extend_from_slice(&port.to_be_bytes());
    dns_encode_name(&mut srv_rdata, host);
    push_rr(instance, 33, &srv_rdata);
    // TXT: version marker
    let txt_body = b"openless=remote1";
    let mut txt = vec![txt_body.len() as u8];
    txt.extend_from_slice(txt_body);
    push_rr(instance, 16, &txt);
    // A / AAAA: host -> each LAN address
    for ip in ips {
        match ip {
            IpAddr::V4(v4) => push_rr(host, 1, &v4.octets()),
            IpAddr::V6(v6) => push_rr(host, 28, &v6.octets()),
        }
    }
    out.extend_from_slice(&(answers.len() as u16).to_be_bytes());
    out.extend_from_slice(&0u16.to_be_bytes()); // authority
    out.extend_from_slice(&0u16.to_be_bytes()); // additional
    for answer in answers {
        out.extend_from_slice(&answer);
    }
    Some(out)
}

use openless_desktop_host::remote_server::tls_identity;

struct WsState {
    backend: Arc<openless_core::OpenLessBackend>,
    cert_der: Vec<u8>,
    conn_shutdown_rx: tokio::sync::watch::Receiver<bool>,
}

#[derive(Clone, Copy)]
struct PeerIp(IpAddr);

fn build_router(state: Arc<WsState>) -> Router {
    Router::new()
        .route("/", get(index_handler))
        .route(
            "/app.js",
            get(|| async {
                (
                    [(axum::http::header::CONTENT_TYPE, HEADER_JS)],
                    assets::APP_JS,
                )
            }),
        )
        .route(
            "/style.css",
            get(|| async {
                (
                    [(axum::http::header::CONTENT_TYPE, HEADER_CSS)],
                    assets::STYLE_CSS,
                )
            }),
        )
        .route(
            "/icon.png",
            get(|| async {
                (
                    [(axum::http::header::CONTENT_TYPE, "image/png")],
                    assets::ICON_PNG,
                )
            }),
        )
        .route(
            "/mic.png",
            get(|| async {
                (
                    [(axum::http::header::CONTENT_TYPE, "image/png")],
                    assets::MIC_PNG,
                )
            }),
        )
        .route(
            "/done.png",
            get(|| async {
                (
                    [(axum::http::header::CONTENT_TYPE, "image/png")],
                    assets::DONE_PNG,
                )
            }),
        )
        .route(
            "/cert.cer",
            get(|State(state): State<Arc<WsState>>| async move {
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
        .route("/cert.mobileconfig", get(mobileconfig_handler))
        .route("/ws", get(ws_upgrade))
        .with_state(state)
}

async fn index_handler(State(state): State<Arc<WsState>>) -> impl IntoResponse {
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
    Html(
        assets::INDEX_HTML
            .replace("%%OL_LANG%%", &lang)
            .replace("%%OL_DEFAULT_MODE%%", default_mode),
    )
}

async fn mobileconfig_handler(State(state): State<Arc<WsState>>) -> impl IntoResponse {
    (
        [
            (
                axum::http::header::CONTENT_TYPE,
                "application/x-apple-aspen-config",
            ),
            (axum::http::header::CACHE_CONTROL, "no-store"),
        ],
        tls_identity::mobileconfig(&state.cert_der),
    )
}

pub async fn start(cfg: RemoteServerConfig) -> Result<RemoteServerHandle, String> {
    let _ = HEADER_HTML;
    let mut sans = vec!["localhost".to_string(), "127.0.0.1".to_string()];
    for ip in local_lan_ips() {
        sans.push(ip.to_string());
    }
    let cert_dir = desktop_host::config_dir(&cfg.app)
        .map_err(|error| format!("remote TLS config directory: {error}"))?;
    let identity = tls_identity::load_or_create(&cert_dir, &sans)?;
    let ca_fingerprint_sha256 = identity.ca_fingerprint_sha256;
    let cert_der = identity.trust_cert;
    let acceptor = TlsAcceptor::from(identity.server_config);

    // Dual-stack first ([::] also accepts IPv4 on Linux/macOS/Windows);
    // fall back to IPv4-only where IPv6 is unavailable. A v6 AddrInUse is a
    // real port conflict and must not be masked by the fallback.
    let listener = match TcpListener::bind(SocketAddr::from(([0u8; 16], cfg.port))).await {
        Ok(listener) => listener,
        Err(e) if e.kind() == std::io::ErrorKind::AddrInUse => {
            return Err("port-in-use".to_string());
        }
        Err(_) => {
            TcpListener::bind(SocketAddr::from(([0, 0, 0, 0], cfg.port)))
                .await
                .map_err(|e| {
                    if e.kind() == std::io::ErrorKind::AddrInUse {
                        "port-in-use".to_string()
                    } else {
                        format!("bind: {e}")
                    }
                })?
        }
    };
    let bound_port = listener.local_addr().map(|a| a.port()).unwrap_or(cfg.port);
    let mdns_shutdown_tx = start_mdns_responder(bound_port, local_lan_ips());
    let mdns_advertised = mdns_shutdown_tx.is_some();

    let (conn_shutdown_tx, conn_shutdown_rx) = tokio::sync::watch::channel(false);
    let state = Arc::new(WsState {
        backend: cfg.backend,
        cert_der,
        conn_shutdown_rx,
    });
    let router = build_router(state);

    let (shutdown_tx, mut shutdown_rx) = tokio::sync::oneshot::channel::<()>();
    let join = crate::desktop_host::runtime::spawn(async move {
        loop {
            tokio::select! {
                _ = &mut shutdown_rx => {
                    log::info!("[remote-input] accept loop shutting down");
                    break;
                }
                accepted = listener.accept() => {
                    let (tcp, peer) = match accepted {
                        Ok(x) => x,
                        Err(e) => {
                            log::warn!("[remote-input] accept error: {e}");
                            continue;
                        }
                    };
                    log::info!("[remote-input] 收到 TCP 连接，来自 {peer}");
                    let acceptor = acceptor.clone();
                    let router = router.clone().layer(axum::Extension(PeerIp(peer.ip())));
                    tokio::spawn(async move {
                        let tls = match acceptor.accept(tcp).await {
                            Ok(t) => t,
                            Err(e) => {
                                log::warn!("[remote-input] 来自 {peer} 的 TLS 握手失败（证书没被接受）：{e}");
                                return;
                            }
                        };
                        let io = TokioIo::new(tls);
                        let svc = hyper_util::service::TowerToHyperService::new(router);
                        let _ = hyper_util::server::conn::auto::Builder::new(TokioExecutor::new())
                            .serve_connection_with_upgrades(io, svc)
                            .await;
                    });
                }
            }
        }
    });

    Ok(RemoteServerHandle {
        shutdown_tx: Some(shutdown_tx),
        mdns_shutdown_tx,
        conn_shutdown_tx,
        join,
        bound_port,
        ca_fingerprint_sha256,
        mdns_advertised,
    })
}

async fn ws_upgrade(
    State(state): State<Arc<WsState>>,
    axum::Extension(PeerIp(peer_ip)): axum::Extension<PeerIp>,
    ws: WebSocketUpgrade,
) -> impl IntoResponse {
    log::info!("[remote-input] WS 已升级：手机已通过 wss 接入（TLS/证书 OK）");
    ws.on_upgrade(move |socket| handle_ws(socket, state, peer_ip))
}

fn send_json<T: Serialize>(value: &T) -> Message {
    Message::Text(serde_json::to_string(value).unwrap_or_else(|_| "{}".into()))
}

fn backend_event_to_phone(
    event: &openless_core::BackendEvent,
    remote_session_id: &mut Option<openless_core::SessionId>,
    wants_partials: bool,
) -> Vec<String> {
    use openless_core::{BackendEventKind, DictationPhase};
    if remote_session_id.is_none() || event.session_id != *remote_session_id {
        return Vec::new();
    }
    match &event.kind {
        BackendEventKind::DictationCompleted(result) => {
            *remote_session_id = None;
            vec![
                serde_json::json!({"type":"status", "kind":"done",
                    "insertedChars":result.polished_text.chars().count(), "message":null})
                .to_string(),
                serde_json::json!({"type":"result", "text":result.polished_text}).to_string(),
            ]
        }
        BackendEventKind::DictationStateChanged(snapshot) => {
            let kind = match snapshot.phase {
                DictationPhase::Starting | DictationPhase::Recording => "recording",
                DictationPhase::Transcribing => "transcribing",
                DictationPhase::Polishing | DictationPhase::Inserting => "polishing",
                DictationPhase::Failed => "error",
                DictationPhase::Cancelled => "done",
                DictationPhase::Idle | DictationPhase::Completed => return Vec::new(),
            };
            if matches!(
                snapshot.phase,
                DictationPhase::Failed | DictationPhase::Cancelled
            ) {
                *remote_session_id = None;
            }
            let mut messages = vec![serde_json::json!({
                "type":"status", "kind":kind, "insertedChars":null,
                "message":snapshot.message,
            })
            .to_string()];
            if snapshot.phase == DictationPhase::Recording {
                messages
                    .push(serde_json::json!({"type":"level", "value":snapshot.level}).to_string());
            }
            messages
        }
        BackendEventKind::TranscriptDelta(delta) if wants_partials => {
            vec![serde_json::json!({
                "type":"partial", "text":delta.text, "offset":delta.offset, "final":delta.is_final,
            })
            .to_string()]
        }
        _ => Vec::new(),
    }
}

type PendingRemoteStop =
    futures_util::future::BoxFuture<'static, Result<(), openless_core::BackendError>>;

async fn handle_ws(mut socket: WebSocket, state: Arc<WsState>, peer_ip: IpAddr) {
    let connection_id = openless_core::SessionId::new();
    let wants_partials;
    let authed = match tokio::time::timeout(Duration::from_secs(15), socket.recv()).await {
        Ok(Some(Ok(Message::Text(txt)))) => {
            let candidate = parse_hello_pin(&txt);
            wants_partials = parse_hello_partials(&txt);
            match state
                .backend
                .services()
                .remote_input
                .authenticate_named(
                    connection_id,
                    peer_ip.to_string(),
                    candidate,
                    parse_hello_device_name(&txt),
                )
                .await
            {
                Ok(result) => result,
                Err(error) => {
                    log::warn!("[remote-input] authentication failed: {error}");
                    return;
                }
            }
        }
        _ => return,
    };
    match authed {
        openless_core::RemoteAuthResult::Ok => {
            log::info!("[remote-input] 配对成功，进入录音会话");
            let _ = socket
                .send(send_json(&serde_json::json!({"type":"auth","ok":true})))
                .await;
        }
        openless_core::RemoteAuthResult::BadPin => {
            log::warn!("[remote-input] 配对码错误，已拒绝");
            let _ = socket
                .send(send_json(
                    &serde_json::json!({"type":"auth","ok":false,"reason":"bad-pin"}),
                ))
                .await;
            return;
        }
        openless_core::RemoteAuthResult::Revoked => {
            log::warn!("[remote-input] 设备权限已被撤销，已拒绝接入");
            let _ = socket
                .send(send_json(
                    &serde_json::json!({"type":"auth","ok":false,"reason":"revoked"}),
                ))
                .await;
            return;
        }
        openless_core::RemoteAuthResult::Locked => {
            log::warn!("[remote-input] 配对已锁定（连续错误过多），已拒绝");
            let _ = socket
                .send(send_json(
                    &serde_json::json!({"type":"auth","ok":false,"reason":"locked"}),
                ))
                .await;
            return;
        }
    }

    let mut events = state.backend.subscribe();
    let mut last_event_sequence = 0;

    let mut conn_shutdown_rx = state.conn_shutdown_rx.clone();
    let mut keepalive = tokio::time::interval(Duration::from_secs(KEEPALIVE_PING_SECS));
    keepalive.set_missed_tick_behavior(tokio::time::MissedTickBehavior::Delay);
    let mut last_rx = Instant::now();
    let mut remote_session_id = None;
    let mut pending_stop: Option<PendingRemoteStop> = None;
    let mut preserve_audio = true;
    let mut receiving_audio = false;
    let mut last_audio = Instant::now();
    let mut audio_watchdog = tokio::time::interval(Duration::from_secs(2));
    audio_watchdog.set_missed_tick_behavior(tokio::time::MissedTickBehavior::Delay);
    'connection: loop {
        tokio::select! {
            incoming = socket.recv() => {
                last_rx = Instant::now();
                match incoming {
                    Some(Ok(Message::Binary(pcm))) => {
                        if !receiving_audio { continue; }
                        match parse_audio_frame(&pcm) {
                            Ok((session_id, sequence, pcm)) => {
                                if let Err(error) = state
                                    .backend
                                    .services()
                                    .remote_input
                                    .feed_pcm(connection_id, session_id, sequence, pcm)
                                    .await
                                {
                                    log::warn!("[remote-input] PCM frame rejected: {error}");
                                } else {
                                    last_audio = Instant::now();
                                }
                            }
                            Err(error) => {
                                log::warn!("[remote-input] invalid binary frame: {error}")
                            }
                        }
                    }
                    Some(Ok(Message::Text(txt))) => {
                        let previous_session = remote_session_id;
                        if !handle_control(
                            &txt,
                            &state,
                            connection_id,
                            &mut socket,
                            &mut remote_session_id,
                            &mut pending_stop,
                        )
                        .await
                        {
                            break;
                        }
                        if remote_session_id != previous_session {
                            last_audio = Instant::now();
                            receiving_audio = remote_session_id.is_some();
                        }
                        if pending_stop.is_some() { receiving_audio = false; }
                    }
                    Some(Ok(Message::Close(_))) | None | Some(Err(_)) => break,
                    _ => {}
                }
            }
            received = events.recv() => {
                let received = match received {
                    Ok(event) => vec![event],
                    Err(openless_core::EventRecvError::Lagged(_)) => {
                        state.backend.replay_events_after(last_event_sequence).events
                    }
                    Err(openless_core::EventRecvError::Closed) => { preserve_audio = false; break; },
                    Err(openless_core::EventRecvError::Empty) => continue,
                };
                for event in received {
                    if event.sequence <= last_event_sequence {
                        continue;
                    }
                    if !state.backend.services().remote_input.connection_active(connection_id) {
                        preserve_audio = false;
                        break 'connection;
                    }
                    last_event_sequence = event.sequence;
                    let messages =
                        backend_event_to_phone(&event, &mut remote_session_id, wants_partials);
                    for msg in messages {
                        if socket.send(Message::Text(msg)).await.is_err() {
                            break 'connection;
                        }
                    }
                }
            }
            stopped = async { pending_stop.as_mut().expect("guarded stop future").await }, if pending_stop.is_some() => {
                pending_stop = None;
                if let Err(error) = stopped {
                    log::warn!("[remote-input] stop stream failed: {error}");
                }
            }
            _ = keepalive.tick() => {
                if !state.backend.services().remote_input.connection_active(connection_id) {
                    preserve_audio = false;
                    break;
                }
                if last_rx.elapsed() > Duration::from_secs(IDLE_TIMEOUT_SECS) {
                    log::info!("[remote-input] 连接 {}s 无上行（含 Pong），按半开死链断开", IDLE_TIMEOUT_SECS);
                    break;
                }
                if socket.send(Message::Ping(Vec::new())).await.is_err() {
                    break;
                }
            }
            _ = audio_watchdog.tick(), if receiving_audio && pending_stop.is_none() && remote_session_id.is_some() => {
                if last_audio.elapsed() >= Duration::from_secs(AUDIO_IDLE_TIMEOUT_SECS) {
                    receiving_audio = false;
                    pending_stop = Some(state.backend.services().remote_input
                        .stop_stream(connection_id, remote_session_id.unwrap()));
                }
            }
            changed = conn_shutdown_rx.changed() => {
                if changed.is_err() || *conn_shutdown_rx.borrow() {
                    preserve_audio = false;
                    log::info!("[remote-input] 服务关停，断开存量手机连接");
                    break;
                }
            }
        }
    }

    log::info!("[remote-input] WS 连接已关闭");
    drop(socket);
    if preserve_audio && !*conn_shutdown_rx.borrow() {
        let finishing = openless_core::finish_remote_input_connection(
            state.backend.services().remote_input.as_ref(),
            connection_id,
            remote_session_id,
            pending_stop.take(),
        );
        tokio::pin!(finishing);
        tokio::select! {
            result = &mut finishing => {
                if let Err(error) = result { log::warn!("[remote-input] 断线录音收尾：{error}"); }
            }
            _ = conn_shutdown_rx.changed() => {
                let _ = state.backend.services().remote_input.disconnect(connection_id).await;
            }
        }
        return;
    }
    let _ = state
        .backend
        .services()
        .remote_input
        .disconnect(connection_id)
        .await;
    drop(pending_stop);
}

async fn handle_control(
    txt: &str,
    state: &Arc<WsState>,
    connection_id: openless_core::SessionId,
    socket: &mut WebSocket,
    remote_session_id: &mut Option<openless_core::SessionId>,
    pending_stop: &mut Option<PendingRemoteStop>,
) -> bool {
    if let Some(reply) = apply_remote_control(
        txt,
        state.backend.services().remote_input.as_ref(),
        connection_id,
        remote_session_id,
        pending_stop,
    )
    .await
    {
        if socket.send(send_json(&reply)).await.is_err() {
            return false;
        }
    }
    true
}

async fn apply_remote_control(
    txt: &str,
    remote_input: &dyn openless_core::RemoteInputApi,
    connection_id: openless_core::SessionId,
    remote_session_id: &mut Option<openless_core::SessionId>,
    pending_stop: &mut Option<PendingRemoteStop>,
) -> Option<serde_json::Value> {
    let v: serde_json::Value = match serde_json::from_str(txt) {
        Ok(v) => v,
        Err(_) => return None,
    };
    match v.get("type").and_then(|t| t.as_str()).unwrap_or("") {
        "start" => {
            log::info!("[remote-input] 收到「开始录音」");
            match remote_input.start_stream(connection_id).await {
                Ok(session_id) => {
                    *remote_session_id = Some(session_id);
                    return Some(serde_json::json!({
                        "type": "started",
                        "sessionId": session_id.to_string(),
                        "recoveryKey": remote_input.recovery_key(connection_id, session_id).ok().map(|key| key.into_exposed()),
                    }));
                }
                Err(error) => {
                    if error.code == openless_core::BackendErrorCode::Cancelled {
                        *remote_session_id = None;
                    }
                    let reason = error.to_string();
                    log::warn!("[remote-input] 开始录音被拒：{reason}");
                    return Some(serde_json::json!({"type":"busy","reason":reason}));
                }
            }
        }
        "stop" => {
            log::info!("[remote-input] 收到「结束录音」");
            if pending_stop.is_none() {
                if let Some(session_id) = *remote_session_id {
                    *pending_stop = Some(remote_input.stop_stream(connection_id, session_id));
                }
            }
        }
        "cancel" => {
            if let Some(session_id) = remote_session_id.take() {
                let _ = remote_input.cancel_stream(connection_id, session_id).await;
                *pending_stop = None;
            }
        }
        "recover" => {
            let session_id = v
                .get("sessionId")
                .and_then(|value| value.as_str())
                .and_then(|value| uuid::Uuid::parse_str(value).ok())
                .map(openless_core::SessionId::from_uuid);
            let recovery = match session_id {
                Some(session_id) => remote_input
                    .recover_stream(
                        connection_id,
                        session_id,
                        openless_core::SecretValue::new(
                            v.get("recoveryKey")
                                .and_then(|value| value.as_str())
                                .unwrap_or_default(),
                        ),
                    )
                    .await
                    .unwrap_or(openless_core::RemoteInputRecovery::Unavailable),
                None => openless_core::RemoteInputRecovery::Unavailable,
            };
            return Some(
                serde_json::json!({"type":"recovery", "sessionId":session_id, "recovery":recovery}),
            );
        }
        "set_insert" => {
            let insert = v.get("value").and_then(|b| b.as_bool()).unwrap_or(true);
            log::info!("[remote-input] 电脑落字开关 = {insert}");
            if let Err(error) = remote_input.set_insert(connection_id, insert).await {
                return Some(serde_json::json!({"type":"busy","reason":error.to_string()}));
            }
        }
        _ => {}
    }
    None
}

fn parse_hello_pin(txt: &str) -> openless_core::SecretValue {
    let pin = serde_json::from_str::<serde_json::Value>(txt)
        .ok()
        .filter(|value| value.get("type").and_then(serde_json::Value::as_str) == Some("hello"))
        .and_then(|value| {
            value
                .get("pin")
                .and_then(serde_json::Value::as_str)
                .map(str::to_owned)
        })
        .unwrap_or_default();
    openless_core::SecretValue::new(pin)
}

fn parse_hello_device_name(txt: &str) -> Option<String> {
    serde_json::from_str::<serde_json::Value>(txt)
        .ok()
        .filter(|value| value.get("type").and_then(serde_json::Value::as_str) == Some("hello"))
        .and_then(|value| {
            value
                .get("deviceName")
                .and_then(serde_json::Value::as_str)
                .map(str::to_owned)
        })
        .map(|name| name.chars().take(64).collect())
        .filter(|name: &String| !name.trim().is_empty())
}

fn parse_hello_partials(txt: &str) -> bool {
    serde_json::from_str::<serde_json::Value>(txt)
        .ok()
        .filter(|value| value.get("type").and_then(serde_json::Value::as_str) == Some("hello"))
        .and_then(|value| value.get("partials").and_then(serde_json::Value::as_bool))
        .unwrap_or(false)
}

fn parse_audio_frame(
    frame: &[u8],
) -> Result<(openless_core::SessionId, u64, Vec<u8>), openless_core::BackendError> {
    openless_core::RemoteFrameCodec::decode(frame)
}

#[cfg(test)]
mod tests {
    use std::sync::Arc;

    use openless_core::{
        BackendConfig, BackendDependencies, BackendErrorCode, OpenLessBackend, RemoteAuthResult,
        RemoteInputConfig, RemoteInputService, SessionId,
    };

    use super::{
        apply_remote_control, backend_event_to_phone, parse_audio_frame,
        parse_hello_device_name, parse_hello_partials, parse_hello_pin,
    };

    fn backend() -> (
        OpenLessBackend,
        Arc<openless_core::testing::RecordingRemoteInputRuntime>,
        std::path::PathBuf,
    ) {
        let data_dir = std::env::temp_dir().join(format!(
            "openless-remote-ws-contract-{}",
            uuid::Uuid::new_v4().simple()
        ));
        let runtime = Arc::new(openless_core::testing::RecordingRemoteInputRuntime::default());
        let mut dependencies = BackendDependencies::unsupported();
        dependencies.services.remote_input = Arc::new(
            RemoteInputService::new(runtime.clone(), 8443, "zh-CN")
                .expect("fixture remote config is valid"),
        );
        let backend = OpenLessBackend::new(
            BackendConfig {
                data_dir: data_dir.clone(),
                ..BackendConfig::for_profile(
                    crate::build_identity::platform_profile().with_capabilities(Default::default()),
                )
            },
            dependencies,
        )
        .expect("fixture backend is valid");
        (backend, runtime, data_dir)
    }

    #[tokio::test]
    async fn websocket_control_owns_one_stream_and_drops_a_stale_restart_lease() {
        let (backend, runtime, data_dir) = backend();
        let remote = &backend.services().remote_input;
        remote
            .configure(RemoteInputConfig {
                enabled: true,
                port: 8443,
            })
            .await
            .unwrap();
        let connection_id = SessionId::new();
        let pin = remote.read_pairing_pin().await.unwrap();
        assert_eq!(
            remote
                .authenticate(connection_id, "127.0.0.1".to_string(), pin)
                .await
                .unwrap(),
            RemoteAuthResult::Ok
        );
        let mut session_id = None;
        let mut pending_stop = None;

        let started = apply_remote_control(
            r#"{"type":"start"}"#,
            remote.as_ref(),
            connection_id,
            &mut session_id,
            &mut pending_stop,
        )
        .await
        .expect("start must return its typed session identity");
        assert_eq!(started["type"], "started");
        let first_session = session_id.expect("start must establish a session lease");
        let duplicate = apply_remote_control(
            r#"{"type":"start"}"#,
            remote.as_ref(),
            connection_id,
            &mut session_id,
            &mut pending_stop,
        )
        .await
        .expect("duplicate start must return a busy response");
        assert_eq!(duplicate["type"], "busy");
        assert_eq!(session_id, Some(first_session));
        assert_eq!(runtime.audio_start_count(), 1);

        assert!(apply_remote_control(
            r#"{"type":"stop"}"#,
            remote.as_ref(),
            connection_id,
            &mut session_id,
            &mut pending_stop,
        )
        .await
        .is_none());
        assert_eq!(
            session_id,
            Some(first_session),
            "stop 必须保留可取消的会话，直到终态"
        );
        pending_stop.take().unwrap().await.unwrap();
        assert_eq!(runtime.audio_stop_count(), 1);

        apply_remote_control(
            r#"{"type":"start"}"#,
            remote.as_ref(),
            connection_id,
            &mut session_id,
            &mut pending_stop,
        )
        .await;
        remote
            .configure(RemoteInputConfig {
                enabled: true,
                port: 9443,
            })
            .await
            .unwrap();
        let stale = apply_remote_control(
            r#"{"type":"start"}"#,
            remote.as_ref(),
            connection_id,
            &mut session_id,
            &mut pending_stop,
        )
        .await
        .expect("stale connection must be rejected");
        assert_eq!(stale["type"], "busy");
        assert_eq!(session_id, None, "cancelled core lease must be forgotten");
        assert_eq!(runtime.audio_cancel_count(), 1);
        assert_eq!(
            remote.start_stream(connection_id).await.unwrap_err().code,
            BackendErrorCode::Cancelled
        );
        let _ = std::fs::remove_dir_all(data_dir);
    }

    #[tokio::test]
    async fn websocket_stop_returns_to_the_control_loop_and_remains_cancellable() {
        let (backend, runtime, data_dir) = backend();
        let remote = &backend.services().remote_input;
        remote
            .configure(RemoteInputConfig {
                enabled: true,
                port: 8443,
            })
            .await
            .unwrap();
        let connection = SessionId::new();
        remote
            .authenticate(
                connection,
                "127.0.0.1".into(),
                remote.read_pairing_pin().await.unwrap(),
            )
            .await
            .unwrap();
        let mut owner = None;
        let mut pending_stop = None;
        apply_remote_control(
            r#"{"type":"start"}"#,
            remote.as_ref(),
            connection,
            &mut owner,
            &mut pending_stop,
        )
        .await;
        let session = owner.unwrap();
        apply_remote_control(
            r#"{"type":"stop"}"#,
            remote.as_ref(),
            connection,
            &mut owner,
            &mut pending_stop,
        )
        .await;
        assert_eq!(owner, Some(session));
        assert!(pending_stop.is_some(), "ASR stop 交由 socket select 轮询");
        apply_remote_control(
            r#"{"type":"cancel"}"#,
            remote.as_ref(),
            connection,
            &mut owner,
            &mut pending_stop,
        )
        .await;
        assert_eq!(owner, None);
        assert!(pending_stop.is_none());
        assert_eq!(runtime.audio_cancel_count(), 1);

        pending_stop = Some(Box::pin(async { Ok(()) }));
        apply_remote_control(
            r#"{"type":"cancel"}"#,
            remote.as_ref(),
            connection,
            &mut owner,
            &mut pending_stop,
        )
        .await;
        pending_stop
            .take()
            .expect("已完成会话的清理仍须被轮询")
            .await
            .unwrap();
        let _ = std::fs::remove_dir_all(data_dir);
    }

    #[test]
    fn websocket_events_only_reveal_the_owned_session_and_keep_its_final_result() {
        use openless_core::{
            BackendEvent, BackendEventKind, DictationInsertStatus, DictationResult,
        };
        let session = SessionId::new();
        let mut owner = Some(session);
        let result = |id| BackendEvent {
            sequence: 1,
            session_id: Some(id),
            kind: BackendEventKind::DictationCompleted(DictationResult {
                session_id: id,
                raw_text: "private".into(),
                polished_text: "自己的结果".into(),
                polish_source: None,
                duration_ms: 1,
                inserted: DictationInsertStatus::NotRequested,
            }),
        };
        assert!(
            backend_event_to_phone(&result(SessionId::new()), &mut owner, false).is_empty(),
            "其他手机/本机结果不可转发"
        );
        assert_eq!(owner, Some(session));
        let messages = backend_event_to_phone(&result(session), &mut owner, false);
        assert_eq!(messages.len(), 2);
        assert_eq!(
            serde_json::from_str::<serde_json::Value>(&messages[1]).unwrap(),
            serde_json::json!({"type":"result", "text":"自己的结果"})
        );
        assert_eq!(owner, None);
        assert!(
            backend_event_to_phone(&result(session), &mut owner, false).is_empty(),
            "取消/终态之后的迟到结果不可转发"
        );
    }

    #[test]
    fn websocket_forwards_live_transcript_only_when_asked_and_only_for_the_owned_session() {
        use openless_core::{BackendEvent, BackendEventKind, TranscriptDelta};
        let session = SessionId::new();
        let mut owner = Some(session);
        let delta = |id, text: &str, offset| BackendEvent {
            sequence: 1,
            session_id: Some(id),
            kind: BackendEventKind::TranscriptDelta(TranscriptDelta {
                text: text.into(),
                offset,
                is_final: false,
            }),
        };
        assert!(
            backend_event_to_phone(&delta(session, "你好", 0), &mut owner, false).is_empty(),
            "未在 hello 中请求实时文字的客户端保持原有消息集"
        );
        assert!(
            backend_event_to_phone(&delta(SessionId::new(), "别人的", 0), &mut owner, true)
                .is_empty(),
            "其他会话的实时文字不可转发"
        );
        let messages = backend_event_to_phone(&delta(session, "您好", 1), &mut owner, true);
        assert_eq!(messages.len(), 1);
        assert_eq!(
            serde_json::from_str::<serde_json::Value>(&messages[0]).unwrap(),
            serde_json::json!({"type":"partial", "text":"您好", "offset":1, "final":false})
        );
        assert_eq!(owner, Some(session), "实时文字不结束会话所有权");

        assert_eq!(
            parse_hello_device_name(r#"{"type":"hello","pin":"123456","deviceName":"Pixel 9"}"#)
                .as_deref(),
            Some("Pixel 9")
        );
        assert_eq!(
            parse_hello_device_name(r#"{"type":"other","deviceName":"Pixel 9"}"#),
            None
        );
        assert!(parse_hello_partials(
            r#"{"type":"hello","pin":"123456","partials":true}"#
        ));
        assert!(!parse_hello_partials(r#"{"type":"hello","pin":"123456"}"#));
        assert!(!parse_hello_partials(r#"{"type":"other","partials":true}"#));
    }

    #[cfg(any(target_os = "linux", target_os = "macos", windows))]
    #[test]
    fn mdns_5353_bind_coexists_with_a_plain_5353_holder() {
        use std::net::UdpSocket as StdUdpSocket;
        // Simulate avahi/systemd-resolved already owning 5353 without
        // SO_REUSEPORT: our socket2 bind (REUSEADDR+REUSEPORT where
        // available) must still succeed and join the multicast group.
        let holder = StdUdpSocket::bind(("0.0.0.0", 5353)).ok();
        let lan = vec![std::net::Ipv4Addr::new(127, 0, 0, 1)];
        let bound = super::bind_mdns_udp5353(&lan);
        match (&holder, &bound) {
            (Some(_), Ok(_)) => {}
            (None, Ok(_)) => {}
            (Some(_), Err(e)) => panic!("5353 held but bind_mdns_udp5353 failed: {e}"),
            (None, Err(e)) => {
                // Nothing else holds 5353 yet binding failed: a real error.
                panic!("5353 free but bind_mdns_udp5353 failed: {e}");
            }
        }
    }

    #[test]
    fn websocket_wire_parser_requires_contract_2_frames() {
        let session = SessionId::new();
        let mut frame = Vec::from(*b"OL20");
        frame.extend_from_slice(session.as_uuid().as_bytes());
        frame.extend_from_slice(&7_u64.to_be_bytes());
        frame.extend_from_slice(&[1, 0, 2, 0]);

        let parsed = parse_audio_frame(&frame).unwrap();
        assert_eq!(parsed.0, session);
        assert_eq!(parsed.1, 7);
        assert_eq!(parsed.2, vec![1, 0, 2, 0]);

        frame[0] = b'X';
        assert_eq!(
            parse_audio_frame(&frame).unwrap_err().code,
            BackendErrorCode::InvalidArgument
        );
        assert!(parse_hello_pin(r#"{"type":"other","pin":"123456"}"#)
            .expose_secret()
            .is_empty());
    }
}
