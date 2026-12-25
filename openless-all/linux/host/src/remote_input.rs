use std::path::PathBuf;
use std::sync::Arc;

use futures_util::future::BoxFuture;
use openless_core::{
    BackendError, BackendErrorCode, CredentialKey, CredentialNamespace, CredentialStore,
    DictationStartOptions, RemoteInputRuntimeAdapter, RemoteInputServerBinding,
    RemoteInputServerConfig, SecretValue, SessionId,
};

use crate::qa::LinuxBackendSlot;

const PIN_ACCOUNT: &str = "remote_input_pin";

pub(crate) fn remote_input_locale(locale: &str) -> &'static str {
    let locale = locale
        .split(['.', '@'])
        .next()
        .unwrap_or(locale)
        .replace('_', "-")
        .to_ascii_lowercase();
    if locale.starts_with("zh-tw") || locale.starts_with("zh-hk") || locale.starts_with("zh-mo") {
        "zh-TW"
    } else if locale.starts_with("zh") {
        "zh-CN"
    } else if locale.starts_with("ja") {
        "ja"
    } else if locale.starts_with("ko") {
        "ko"
    } else {
        "en"
    }
}

pub(crate) struct LinuxRemoteInputRuntime {
    backend: LinuxBackendSlot,
    credentials: Arc<dyn CredentialStore>,
    data_dir: PathBuf,
    server: Arc<tokio::sync::Mutex<Option<LinuxRemoteServerHandle>>>,
}

impl LinuxRemoteInputRuntime {
    pub(crate) fn new(
        backend: LinuxBackendSlot,
        credentials: Arc<dyn CredentialStore>,
        data_dir: PathBuf,
    ) -> Self {
        Self {
            backend,
            credentials,
            data_dir,
            server: Arc::new(tokio::sync::Mutex::new(None)),
        }
    }

    fn backend(&self) -> Result<Arc<openless_core::OpenLessBackend>, BackendError> {
        self.backend
            .lock()
            .expect("Linux backend slot lock poisoned")
            .upgrade()
            .ok_or_else(|| {
                BackendError::new(
                    BackendErrorCode::InvalidState,
                    "Linux Core backend is not bound yet",
                )
            })
    }

    fn pin_key() -> CredentialKey {
        CredentialKey::new(CredentialNamespace::Application, None, PIN_ACCOUNT)
            .expect("built-in remote PIN credential key is valid")
    }
}

impl RemoteInputRuntimeAdapter for LinuxRemoteInputRuntime {
    fn load_pairing_pin(&self) -> BoxFuture<'static, Result<Option<SecretValue>, BackendError>> {
        self.credentials.read(Self::pin_key())
    }

    fn persist_pairing_pin(
        &self,
        pin: SecretValue,
    ) -> BoxFuture<'static, Result<(), BackendError>> {
        self.credentials.write(Self::pin_key(), pin)
    }

    fn start_server(
        &self,
        config: RemoteInputServerConfig,
    ) -> BoxFuture<'static, Result<RemoteInputServerBinding, BackendError>> {
        let backend = self.backend();
        let data_dir = self.data_dir.clone();
        let server = Arc::clone(&self.server);
        Box::pin(async move {
            let handle = start_server(config.port, data_dir, backend?).await?;
            let binding = RemoteInputServerBinding {
                port: handle.bound_port,
                urls: access_urls(handle.bound_port, &handle.local_ips),
                urls_stale: false,
                ca_fingerprint_sha256: Some(handle.ca_fingerprint_sha256.clone()),
                mdns_service_type: Some(
                    openless_core::REMOTE_INPUT_MDNS_SERVICE_TYPE.to_string(),
                ),
                mdns_advertised: handle.mdns_advertised,
                local_ips: handle.local_ips.clone(),
            };
            *server.lock().await = Some(handle);
            Ok(binding)
        })
    }

    fn stop_server(&self) -> BoxFuture<'static, Result<(), BackendError>> {
        let server = Arc::clone(&self.server);
        Box::pin(async move {
            if let Some(handle) = server.lock().await.take() {
                handle.shutdown().await;
            }
            Ok(())
        })
    }

    fn list_local_ips(&self) -> BoxFuture<'static, Result<Vec<String>, BackendError>> {
        Box::pin(async { Ok(local_lan_ips()) })
    }

    fn start_audio_session(
        &self,
        insert_text: bool,
    ) -> BoxFuture<'static, Result<SessionId, BackendError>> {
        let backend = self.backend();
        Box::pin(async move {
            backend?
                .start_external_dictation_with_options(DictationStartOptions {
                    insert_text,
                    ..DictationStartOptions::default()
                })
                .await
        })
    }

    fn feed_audio(
        &self,
        session_id: SessionId,
        pcm_s16le: Vec<u8>,
    ) -> BoxFuture<'static, Result<(), BackendError>> {
        let backend = self.backend();
        Box::pin(async move { backend?.feed_external_pcm(session_id, &pcm_s16le) })
    }

    fn stop_audio_session(
        &self,
        session_id: SessionId,
    ) -> BoxFuture<'static, Result<(), BackendError>> {
        let backend = self.backend();
        Box::pin(async move {
            backend?
                .stop_dictation_session(session_id)
                .await
                .map(|_| ())
        })
    }

    fn cancel_audio_session(
        &self,
        session_id: SessionId,
    ) -> BoxFuture<'static, Result<(), BackendError>> {
        let backend = self.backend();
        Box::pin(async move { backend?.cancel_dictation(Some(session_id)).await })
    }

    fn read_audio_history(
        &self,
        session_id: SessionId,
    ) -> BoxFuture<'static, Result<Option<openless_core::DictationSession>, BackendError>> {
        let backend = self.backend();
        Box::pin(async move {
            Ok(backend?
                .list_history()?
                .into_iter()
                .find(|entry| entry.id == session_id.to_string()))
        })
    }
}

#[cfg(target_os = "linux")]
use axum::{
    extract::ws::{Message, WebSocket, WebSocketUpgrade},
    extract::State,
    response::{Html, IntoResponse},
    routing::get,
    Router,
};
#[cfg(target_os = "linux")]
use hyper_util::rt::{TokioExecutor, TokioIo};
#[cfg(target_os = "linux")]
use std::net::{IpAddr, Ipv4Addr, Ipv6Addr, SocketAddr};
#[cfg(target_os = "linux")]
use std::time::{Duration, Instant};
#[cfg(target_os = "linux")]
use tokio::net::TcpListener;
#[cfg(target_os = "linux")]
use tokio_rustls::TlsAcceptor;

#[cfg(target_os = "linux")]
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

#[cfg(target_os = "linux")]
const KEEPALIVE_PING_SECS: u64 = 30;
#[cfg(target_os = "linux")]
const IDLE_TIMEOUT_SECS: u64 = 90;
#[cfg(target_os = "linux")]
const AUDIO_IDLE_TIMEOUT_SECS: u64 = 15;

#[cfg(target_os = "linux")]
struct LinuxRemoteServerHandle {
    shutdown: Option<tokio::sync::oneshot::Sender<()>>,
    mdns_shutdown: Option<MdnsShutdown>,
    connections_shutdown: tokio::sync::watch::Sender<bool>,
    join: tokio::task::JoinHandle<()>,
    bound_port: u16,
    local_ips: Vec<String>,
    ca_fingerprint_sha256: String,
    mdns_advertised: bool,
}

/// How the `_openless-remote._tcp` service is being announced, and how to
/// stop it: signal the UDP responder or Avahi D-Bus worker, or kill
/// the `avahi-publish-service` child process.
#[cfg(target_os = "linux")]
enum MdnsShutdown {
    Watch(tokio::sync::watch::Sender<bool>),
    AvahiDbus(std::sync::mpsc::Sender<()>),
    AvahiChild(tokio::process::Child),
}

#[cfg(target_os = "linux")]
impl MdnsShutdown {
    async fn shutdown(mut self) {
        match &mut self {
            MdnsShutdown::Watch(tx) => {
                let _ = tx.send(true);
            }
            MdnsShutdown::AvahiDbus(tx) => {
                let _ = tx.send(());
            }
            MdnsShutdown::AvahiChild(child) => {
                let _ = child.kill().await;
                let _ = child.wait().await;
            }
        }
    }
}

#[cfg(target_os = "linux")]
impl LinuxRemoteServerHandle {
    async fn shutdown(mut self) {
        if let Some(shutdown) = self.shutdown.take() {
            let _ = shutdown.send(());
        }
        if let Some(mdns) = self.mdns_shutdown.take() {
            mdns.shutdown().await;
        }
        let _ = self.connections_shutdown.send(true);
        let _ = self.join.await;
    }
}

#[cfg(not(target_os = "linux"))]
struct LinuxRemoteServerHandle {
    bound_port: u16,
    local_ips: Vec<String>,
    ca_fingerprint_sha256: String,
    mdns_advertised: bool,
}

#[cfg(not(target_os = "linux"))]
impl LinuxRemoteServerHandle {
    async fn shutdown(self) {}
}

#[cfg(target_os = "linux")]
struct WebState {
    backend: Arc<openless_core::OpenLessBackend>,
    commits: RemoteCommits,
    cert_der: Vec<u8>,
    connections_shutdown: tokio::sync::watch::Receiver<bool>,
}

#[cfg(target_os = "linux")]
#[derive(Clone, Copy)]
struct PeerIp(IpAddr);

#[cfg(target_os = "linux")]
fn local_lan_ips() -> Vec<String> {
    let mut v4: Vec<Ipv4Addr> = Vec::new();
    let mut v6: Vec<Ipv6Addr> = Vec::new();
    for (_, address) in local_ip_address::list_afinet_netifas().unwrap_or_default() {
        match address {
            IpAddr::V4(addr) if is_private_lan(addr) => v4.push(addr),
            IpAddr::V6(addr) if !addr.is_loopback() && !addr.is_unspecified() => v6.push(addr),
            _ => {}
        }
    }
    v4.sort();
    v4.dedup();
    v6.sort();
    v6.dedup();
    v4.into_iter()
        .map(|a| a.to_string())
        .chain(v6.into_iter().map(|a| a.to_string()))
        .collect()
}

#[cfg(not(target_os = "linux"))]
fn local_lan_ips() -> Vec<String> {
    Vec::new()
}

/// Publish `_openless-remote._tcp` borrowing the system mDNS daemon when
/// one is already running, where its API is reachable. The preferred path
/// is the Avahi D-Bus EntryGroup API (needs no helper binary); the fallback
/// is spawning `avahi-publish-service`. Returns the shutdown handle for the
/// chosen mechanism, or `None` when neither is available — the caller then
/// falls back to the self-hosted UDP responder, and if 5353 cannot be bound
/// either, reports "not advertised" honestly (QR/IP pairing still works).
#[cfg(target_os = "linux")]
fn start_avahi_publisher(port: u16) -> Option<MdnsShutdown> {
    if let Some(shutdown) = publish_via_avahi_dbus(port) {
        return Some(shutdown);
    }
    let mut child = tokio::process::Command::new("avahi-publish-service")
        .arg(format!("OpenLess-Remote@{port}"))
        .arg(avahi_service_type())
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

#[cfg(target_os = "linux")]
fn avahi_service_type() -> &'static str {
    // Avahi accepts the domain separately, unlike the raw DNS-SD responder.
    openless_core::REMOTE_INPUT_MDNS_SERVICE_TYPE.trim_end_matches('.').trim_end_matches(".local")
}

#[cfg(target_os = "linux")]
fn avahi_service_args(message: dbus::Message, port: u16) -> dbus::Message {
    // AddService takes nine top-level arguments (iiussssqaay), not structs.
    message.append3(-1i32, -1i32, 0u32)
        .append2(format!("OpenLess-Remote@{port}"), avahi_service_type())
        .append2("", "") // default domain and host
        .append2(port, vec![b"openless=remote1".to_vec()])
}

/// Register the service with a running avahi-daemon over the system D-Bus
/// (`org.freedesktop.Avahi` EntryGroup). The EntryGroup object must stay
/// alive for as long as the service is published, so a detached thread owns
/// the connection, blocks waiting for shutdown, then frees the group — this
/// also unregisters cleanly when avahi-daemon restarts.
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
    connection
        .send_with_reply_and_block(
            avahi_service_args(dbus::Message::new_method_call(
                AVAHI_DEST,
                &group_path,
                AVAHI_GROUP_IFACE,
                "AddService",
            ).expect("static Avahi method call"), port),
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
    let (tx, rx) = std::sync::mpsc::channel();
    std::thread::spawn(move || {
        // Keep the D-Bus registration alive until shutdown or sender drop.
        let _ = rx.recv();
        let free = dbus::Message::new_method_call(
            AVAHI_DEST,
            &group_path,
            AVAHI_GROUP_IFACE,
            "Free",
        );
        if let Ok(msg) = free {
            let _ = connection.send_with_reply_and_block(msg, Duration::from_secs(2));
        }
    });
    Some(MdnsShutdown::AvahiDbus(tx))
}

// Try every eligible interface, even after one succeeds. A bind alone does
// not establish multicast membership and must not signal readiness.
#[cfg(target_os = "linux")]
fn join_mdns_interfaces(
    ips: &[String],
    mut join: impl FnMut(Ipv4Addr) -> std::io::Result<()>,
) -> std::io::Result<()> {
    let mut joined = false;
    let mut error = std::io::Error::from(std::io::ErrorKind::AddrNotAvailable);
    for ip in ips.iter().filter_map(|raw| raw.parse::<Ipv4Addr>().ok()) {
        match join(ip) {
            Ok(()) => joined = true,
            Err(e) => error = e,
        }
    }
    if joined { Ok(()) } else { Err(error) }
}

/// Enable reuse before binding so we can coexist with mDNS daemons
/// that also allow sharing. An exclusive listener still blocks the port.
/// Also joins 224.0.0.251 on every LAN IPv4 interface.
#[cfg(target_os = "linux")]
fn bind_mdns_udp(port: u16, ips: &[String]) -> std::io::Result<std::net::UdpSocket> {
    let socket = socket2::Socket::new(
        socket2::Domain::IPV4,
        socket2::Type::DGRAM,
        Some(socket2::Protocol::UDP),
    )?;
    socket.set_reuse_address(true)?;
    socket.set_reuse_port(true)?;
    socket.bind(&std::net::SocketAddr::from((std::net::Ipv4Addr::UNSPECIFIED, port)).into())?;
    let _ = socket.set_broadcast(true);
    join_mdns_interfaces(ips, |ip| socket.join_multicast_v4(&Ipv4Addr::new(224, 0, 0, 251), &ip))?;
    socket.set_nonblocking(true)?;
    Ok(socket.into())
}

/// Best-effort `_openless-remote._tcp.local.` announcer.
///
/// Order: (1) borrow the system mDNS daemon (Avahi D-Bus, then
/// `avahi-publish-service`); (2) self-hosted responder on a
/// SO_REUSEADDR+SO_REUSEPORT 5353 socket coexisting with avahi/systemd-
/// resolved. Returns the shutdown handle, or `None` when neither works.
#[cfg(target_os = "linux")]
fn start_mdns_responder(port: u16, ips: Vec<String>) -> Option<MdnsShutdown> {
    if let Some(shutdown) = start_avahi_publisher(port) {
        return Some(shutdown);
    }
    let socket = match bind_mdns_udp(5353, &ips) {
        Ok(s) => s,
        Err(error) => {
            log::warn!("[remote-input] mDNS 5353 监听或加组失败（{error}），仅二维码/IP 配对可用");
            return None;
        }
    };
    let socket = tokio::net::UdpSocket::from_std(socket).ok()?;
    let service = openless_core::REMOTE_INPUT_MDNS_SERVICE_TYPE;
    // DNS label: '@' is legal in mDNS instance names, space is not.
    let instance = format!("OpenLess-Remote@{port}.{service}");
    let host = format!("openless-remote-{port}.local.");
    let (tx, mut rx) = tokio::sync::watch::channel(false);
    tokio::spawn(async move {
        let mut buf = vec![0u8; 2048];
        loop {
            tokio::select! {
                _ = rx.changed() => return,
                received = socket.recv_from(&mut buf) => {
                    let Ok((len, peer)) = received else { continue };
                    if let Some(reply) = build_mdns_reply(&buf[..len], service, &instance, &host, port, &ips) {
                        let _ = socket.send_to(&reply, peer).await;
                    }
                }
            }
        }
    });
    Some(MdnsShutdown::Watch(tx))
}

#[cfg(target_os = "linux")]
fn mdns_encode_name(out: &mut Vec<u8>, name: &str) {
    for label in name.trim_end_matches('.').split('.') {
        if label.is_empty() || label.len() > 63 { continue; }
        out.push(label.len() as u8);
        out.extend_from_slice(label.as_bytes());
    }
    out.push(0);
}

#[cfg(target_os = "linux")]
fn mdns_service_requested(packet: &[u8], service: &str) -> Option<bool> {
    let header = packet.get(..12)?;
    if header[2] & 0xf8 != 0 { return Some(false); } // Only standard queries.
    let mut cursor = 12;
    let mut requested = false;
    for _ in 0..u16::from_be_bytes([header[4], header[5]]) {
        let mut labels = service.trim_end_matches('.').split('.');
        let mut matches = true;
        let mut pos = cursor;
        let mut resume = None;
        let mut remaining = 255usize;
        let mut hops = 0;
        loop {
            let len = *packet.get(pos)? as usize;
            if len & 0xc0 == 0xc0 {
                // Compression references a previous name. Resume after the first pointer.
                let target = ((len & 0x3f) << 8) | *packet.get(pos + 1)? as usize;
                hops += 1;
                if target < 12 || target >= pos || hops > 16 { return None; }
                resume.get_or_insert(pos + 2);
                pos = target;
                continue;
            }
            if len > 63 { return None; }
            remaining = remaining.checked_sub(len + 1)?;
            pos += 1;
            if len == 0 { break; }
            let label = packet.get(pos..pos + len)?;
            matches &= labels.next().is_some_and(|s| label.eq_ignore_ascii_case(s.as_bytes()));
            pos += len;
        }
        cursor = resume.unwrap_or(pos);
        let fields = packet.get(cursor..cursor + 4)?;
        let kind = u16::from_be_bytes([fields[0], fields[1]]);
        let class = u16::from_be_bytes([fields[2], fields[3]]) & 0x7fff;
        requested |= matches && labels.next().is_none() && matches!(kind, 12 | 255) && class == 1;
        cursor += 4;
    }
    Some(requested)
}

#[cfg(target_os = "linux")]
fn build_mdns_reply(query: &[u8], service: &str, instance: &str, host: &str, port: u16, ips: &[String]) -> Option<Vec<u8>> {
    use std::net::IpAddr as StdIpAddr;
    if !mdns_service_requested(query, service)? { return None; }
    let mut answers: Vec<Vec<u8>> = Vec::new();
    let mut rr = |name: &str, rtype: u16, rdata: &[u8]| {
        let mut rec = Vec::new();
        mdns_encode_name(&mut rec, name);
        rec.extend_from_slice(&rtype.to_be_bytes());
        rec.extend_from_slice(&1u16.to_be_bytes());
        rec.extend_from_slice(&120u32.to_be_bytes());
        rec.extend_from_slice(&(rdata.len() as u16).to_be_bytes());
        rec.extend_from_slice(rdata);
        answers.push(rec);
    };
    let mut ptr = Vec::new();
    mdns_encode_name(&mut ptr, instance);
    rr(service, 12, &ptr);
    let mut srv = Vec::new();
    srv.extend_from_slice(&0u16.to_be_bytes());
    srv.extend_from_slice(&0u16.to_be_bytes());
    srv.extend_from_slice(&port.to_be_bytes());
    mdns_encode_name(&mut srv, host);
    rr(instance, 33, &srv);
    for raw in ips {
        match raw.parse::<StdIpAddr>() {
            Ok(StdIpAddr::V4(v4)) => rr(host, 1, &v4.octets()),
            Ok(StdIpAddr::V6(v6)) => rr(host, 28, &v6.octets()),
            Err(_) => {}
        }
    }
    let mut out = Vec::new();
    out.extend_from_slice(&query[0..2]);
    out.extend_from_slice(&0x8400u16.to_be_bytes());
    out.extend_from_slice(&0u16.to_be_bytes());
    out.extend_from_slice(&(answers.len() as u16).to_be_bytes());
    out.extend_from_slice(&0u16.to_be_bytes());
    out.extend_from_slice(&0u16.to_be_bytes());
    for a in answers { out.extend_from_slice(&a); }
    Some(out)
}

#[cfg(target_os = "linux")]
fn is_private_lan(address: Ipv4Addr) -> bool {
    let octets = address.octets();
    !address.is_loopback()
        && !address.is_link_local()
        && ((octets[0] == 10)
            || (octets[0] == 172 && (16..=31).contains(&octets[1]))
            || (octets[0] == 192 && octets[1] == 168))
}

fn access_urls(port: u16, ips: &[String]) -> Vec<String> {
    ips.iter()
        .filter_map(|ip| ip.parse::<std::net::Ipv4Addr>().ok())
        .filter(std::net::Ipv4Addr::is_private)
        .map(|address| format!("https://{address}:{port}"))
        .collect()
}

#[cfg(target_os = "linux")]
#[path = "../../../app/shared/remote_tls/tls_identity.rs"]
mod tls_identity;

#[cfg(target_os = "linux")]
fn router(state: Arc<WebState>) -> Router {
    Router::new()
        .route("/", get(index))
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
            get(|State(state): State<Arc<WebState>>| async move {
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
            get(|State(state): State<Arc<WebState>>| async move {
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
            }),
        )
        .route("/ws", get(websocket_upgrade))
        .with_state(state)
}

#[cfg(target_os = "linux")]
fn image(bytes: &'static [u8]) -> ([(axum::http::HeaderName, &'static str); 1], &'static [u8]) {
    ([(axum::http::header::CONTENT_TYPE, "image/png")], bytes)
}

#[cfg(target_os = "linux")]
async fn index(State(state): State<Arc<WebState>>) -> Html<String> {
    let locale = state
        .backend
        .services()
        .remote_input
        .status()
        .map(|status| status.locale)
        .unwrap_or_else(|_| remote_input_locale(crate::LocalePref::System.resolve().tag()).into());
    let default_mode = if state.backend.get_preferences().remote_input_default_mode == "hold" {
        "hold"
    } else {
        "toggle"
    };
    Html(
        assets::INDEX_HTML
            .replace("%%OL_LANG%%", &locale)
            .replace("%%OL_DEFAULT_MODE%%", default_mode),
    )
}

#[cfg(target_os = "linux")]
async fn websocket_upgrade(
    State(state): State<Arc<WebState>>,
    axum::Extension(PeerIp(peer)): axum::Extension<PeerIp>,
    axum::Extension(lease):axum::Extension<Arc<ConnectionLease>>,
    websocket: WebSocketUpgrade,
) -> impl IntoResponse {
    websocket.max_message_size(1024*1024).on_upgrade(move |socket| async move {let _lease=lease;websocket_session(socket,state,peer).await})
}

#[cfg(target_os = "linux")]
struct ConnectionLease { _total:tokio::sync::OwnedSemaphorePermit,_peer:tokio::sync::OwnedSemaphorePermit }
#[cfg(target_os = "linux")]
#[derive(Default)]
struct ConnectionLimits { peers:std::sync::Mutex<std::collections::HashMap<IpAddr,std::sync::Weak<tokio::sync::Semaphore>>> }
#[cfg(target_os = "linux")]
impl ConnectionLimits {
    fn peer(&self,ip:IpAddr)->Arc<tokio::sync::Semaphore>{let mut peers=self.peers.lock().unwrap();peers.retain(|_,peer|peer.strong_count()!=0);if let Some(peer)=peers.get(&ip).and_then(std::sync::Weak::upgrade){return peer;}let peer=Arc::new(tokio::sync::Semaphore::new(4));peers.insert(ip,Arc::downgrade(&peer));peer}
}
#[cfg(target_os = "linux")]
async fn bounded_handshake<T>(work:impl std::future::Future<Output=T>,shutdown:&mut tokio::sync::watch::Receiver<bool>,deadline:Duration)->Option<T>{
    if *shutdown.borrow(){return None;}
    tokio::select!{biased;_=shutdown.changed()=>None,result=tokio::time::timeout(deadline,work)=>result.ok()}
}
#[cfg(target_os = "linux")]
fn server_names(ips: &[String]) -> Vec<String> {
    let mut names = vec!["localhost".to_string(), "127.0.0.1".to_string()];
    names.extend_from_slice(ips);
    names
}

#[cfg(target_os = "linux")]
async fn start_server(
    port: u16,
    data_dir: PathBuf,
    backend: Arc<openless_core::OpenLessBackend>,
) -> Result<LinuxRemoteServerHandle, BackendError> {
    let listener = match TcpListener::bind(SocketAddr::from(([0u8; 16], port))).await {
        Ok(listener) => listener,
        Err(error) if error.kind() == std::io::ErrorKind::AddrInUse => {
            return Err(remote_platform_error("port-in-use".to_string()));
        }
        Err(_) => TcpListener::bind(SocketAddr::from(([0, 0, 0, 0], port)))
            .await
            .map_err(|error| remote_platform_error(format!("remote input bind failed: {error}")))?,
    };
    // Use one interface snapshot for the leaf certificate, discovery and pairing.
    let bound = listener.local_addr().map_err(|error| remote_platform_error(error.to_string()))?;
    let bound_port = bound.port();
    let mut local_ips = local_lan_ips();
    if bound.is_ipv4() {
        local_ips.retain(|ip| ip.parse::<Ipv4Addr>().is_ok());
    }
    let sans = server_names(&local_ips);
    let identity = tls_identity::load_or_create(&data_dir.join("remote-input"), &sans)
        .map_err(remote_platform_error)?;
    let ca_fingerprint_sha256 = identity.ca_fingerprint_sha256;
    let cert_der = identity.trust_cert;
    let acceptor = TlsAcceptor::from(identity.server_config);
    let mdns_shutdown = start_mdns_responder(bound_port, local_ips.clone());
    let mdns_advertised = mdns_shutdown.is_some();
    let (connections_shutdown, receiver) = tokio::sync::watch::channel(false);
    let state = Arc::new(WebState {
        backend,
        commits: RemoteCommits::default(),
        cert_der,
        connections_shutdown: receiver.clone(),
    });
    let app = router(state);
    let (shutdown, mut shutdown_rx) = tokio::sync::oneshot::channel();
    let join = tokio::spawn(async move {
        let total=Arc::new(tokio::sync::Semaphore::new(64));let limits=ConnectionLimits::default();
        let mut connections=tokio::task::JoinSet::new();
        loop {
            tokio::select! {
                _ = &mut shutdown_rx => break,
                _ = connections.join_next(), if !connections.is_empty() => {},
                accepted = listener.accept() => {
                    let Ok((tcp, peer)) = accepted else { continue };
                    let Ok(total_permit)=total.clone().try_acquire_owned() else {continue;};
                    let Ok(peer_permit)=limits.peer(peer.ip()).try_acquire_owned() else {continue;};
                    let acceptor = acceptor.clone();let mut closing=receiver.clone();
                    let lease=Arc::new(ConnectionLease{_total:total_permit,_peer:peer_permit});
                    let service = app.clone().layer(axum::Extension(PeerIp(peer.ip()))).layer(axum::Extension(lease.clone()));
                    connections.spawn(async move {
                        let _lease=lease;
                        let Some(Ok(tls)) = bounded_handshake(acceptor.accept(tcp),&mut closing,Duration::from_secs(5)).await else { return };
                        let io = TokioIo::new(tls);
                        let service = hyper_util::service::TowerToHyperService::new(service);
                        let builder=hyper_util::server::conn::auto::Builder::new(TokioExecutor::new());
                        tokio::select!{biased;_=closing.changed()=>{},_=builder.serve_connection_with_upgrades(io,service)=>{}}

                    });
                }
            }
        }
        connections.abort_all();while connections.join_next().await.is_some(){}
    });
    Ok(LinuxRemoteServerHandle {
        shutdown: Some(shutdown),
        mdns_shutdown,
        connections_shutdown,
        join,
        bound_port,
        local_ips,
        ca_fingerprint_sha256,
        mdns_advertised,
    })
}

#[cfg(not(target_os = "linux"))]
async fn start_server(
    _port: u16,
    _data_dir: PathBuf,
    _backend: Arc<openless_core::OpenLessBackend>,
) -> Result<LinuxRemoteServerHandle, BackendError> {
    Err(BackendError::new(
        BackendErrorCode::Unsupported,
        "Linux remote input transport is only available on Linux",
    ))
}

#[cfg(target_os = "linux")]
async fn websocket_session(mut socket: WebSocket, state: Arc<WebState>, peer: IpAddr) {
    let connection_id = SessionId::new();
    let mut initial_shutdown=state.connections_shutdown.clone();
    let text_requested;
    let clipboard_requested;
    let auth = match bounded_handshake(socket.recv(),&mut initial_shutdown,Duration::from_secs(15)).await {
        Some(Some(Ok(Message::Text(text)))) => {
            text_requested = requests_text(&text);
            clipboard_requested = serde_json::from_str::<serde_json::Value>(&text)
                .is_ok_and(|v| v["type"] == "hello" && v["clipboard_text_v1"] == true);
            state
                .backend
                .services()
                .remote_input
                .authenticate_named(
                    connection_id,
                    peer.to_string(),
                    hello_pin(&text),
                    hello_device_name(&text),
                )
                .await
        }
        _ => return,
    };
    let Ok(auth) = auth else { return };
    let (ok, reason) = match auth {
        openless_core::RemoteAuthResult::Ok => (true, None),
        openless_core::RemoteAuthResult::BadPin => (false, Some("bad-pin")),
        openless_core::RemoteAuthResult::Locked => (false, Some("locked")),
        openless_core::RemoteAuthResult::Revoked => (false, Some("revoked")),
    };
    let clipboard_enabled = ok && clipboard_requested;
    let remote_api = state.backend.services().remote_input.clone();
    if clipboard_enabled { remote_api.register_clipboard_client(connection_id); }
    let text_enabled = ok && text_requested && state.backend.services().remote_input.remote_text_allowed(connection_id);
    let _ = socket
        .send(json_message(serde_json::json!({
            "type": "auth",
            "commit_text": text_enabled,
            "clipboard_text_v1": clipboard_enabled,
            "ok": ok,
            "reason": reason,
        })))
        .await;
    if !ok {
        return;
    }

    let mut events = state.backend.subscribe();
    let mut remote_session = None;
    let mut pending_stop: Option<(SessionId, BoxFuture<'static, Result<(), BackendError>>)> = None;
    let mut shutdown = state.connections_shutdown.clone();
    let mut keepalive = tokio::time::interval(Duration::from_secs(KEEPALIVE_PING_SECS));
    keepalive.set_missed_tick_behavior(tokio::time::MissedTickBehavior::Delay);
    let mut last_received = Instant::now();
    let mut last_audio = Instant::now();
    let mut audio_watchdog = tokio::time::interval(Duration::from_secs(2));
    audio_watchdog.set_missed_tick_behavior(tokio::time::MissedTickBehavior::Delay);
    // Only poll consent, never clipboard content. Baselines contain no payload.
    let mut permission = tokio::time::interval(Duration::from_millis(250));
    permission.set_missed_tick_behavior(tokio::time::MissedTickBehavior::Skip);
    let mut grant = None;
    let mut baseline = None;
    let mut last_clipboard_id = 0;
    let mut preserve_audio = true;
    let mut receiving_audio = false;
    'connection: loop {
        tokio::select! {
            _ = permission.tick(), if clipboard_enabled => {
                let current = remote_api.clipboard_grant(connection_id);
                if grant == current { continue; }
                baseline = if current.is_some() {
                    tokio::task::spawn_blocking(|| crate::clipboard::remote_read(None, || true).map(|v| v.0))
                        .await.ok().flatten()
                } else { None };
                grant = current.filter(|_| remote_api.clipboard_grant(connection_id) == current);
                if socket.send(json_message(serde_json::json!({
                    "type":"clipboard_permission", "enabled":grant.is_some(), "grant":grant.map(|id| id.to_string())
                }))).await.is_err() { break; }
            }
            incoming = socket.recv() => {
                last_received = Instant::now();
                match incoming {
                    Some(Ok(Message::Binary(frame))) => {
                        if !receiving_audio { continue; }
                        if let Ok((session_id, sequence, pcm)) = openless_core::RemoteFrameCodec::decode(&frame) {
                            if state.backend.services().remote_input
                                .feed_pcm(connection_id, session_id, sequence, pcm).await.is_ok() {
                                last_audio = Instant::now();
                            }
                        }
                    }
                    Some(Ok(Message::Text(text))) => {
                        if let Ok(value) = serde_json::from_str::<serde_json::Value>(&text) {
                            if matches!(value["type"].as_str(), Some("clipboard_push" | "clipboard_pull")) {
                                let active = grant.filter(|_| clipboard_enabled && remote_session.is_none()
                                    && pending_stop.is_none() && remote_api.clipboard_grant(connection_id) == grant);
                                let request = clipboard_request(&value, active, &mut last_clipboard_id);
                                let remote = remote_api.clone();
                                let result = match request {
                                    Err(reason) => Err(reason),
                                    Ok(operation) => {
                                        let job = tokio::task::spawn_blocking(move || {
                                            if remote.clipboard_grant(connection_id) != active { return Err("not-authorized"); }
                                            let allowed = move || remote.clipboard_grant(connection_id) == active;
                                            match operation {
                                                ClipboardOperation::Push(body) => crate::clipboard::remote_write(body, allowed)
                                                    .then_some((None, None)).ok_or("write-unconfirmed"),
                                                ClipboardOperation::Pull => {
                                                    let previous = baseline.ok_or("unavailable")?;
                                                    let (revision, body) = crate::clipboard::remote_read(Some(previous), allowed).ok_or("unavailable")?;
                                                    let text = body.filter(|s| shareable_text(s)).ok_or("no-shareable-text")?;
                                                    Ok((Some(revision), Some(text)))
                                                }
                                            }
                                        }).await.unwrap_or(Err("unavailable"));
                                        if remote_api.clipboard_grant(connection_id) != active { Err("not-authorized") }
                                        else { job.map(|(revision, body)| { if revision.is_some() { baseline = revision; } body }) }
                                    }
                                };
                                let reply = clipboard_reply(&value, result);
                                if socket.send(json_message(reply)).await.is_err() { break; }
                                continue;
                            }
                            if value["type"] == "commit_text" {
                                let remote = state.backend.services().remote_input.clone();
                                let allowed = text_enabled && remote_session.is_none() && pending_stop.is_none()
                                    && remote.remote_text_allowed(connection_id);
                                let reply = state.commits.submit(peer, allowed, &value, |body| async move {
                                    tokio::task::spawn_blocking(move || {
                                        crate::fcitx5::commit_remote_text(&body, || remote.remote_text_allowed(connection_id))
                                    }).await.unwrap_or(Err("outcome-unknown"))
                                }).await;
                                if socket.send(json_message(reply)).await.is_err() { break; }
                                continue;
                            }
                        }
                        let previous_session = remote_session;
                        if let Some(reply) = apply_control(
                            &text,
                            state.backend.services().remote_input.as_ref(),
                            connection_id,
                            &mut remote_session,
                            &mut pending_stop,
                        ).await {
                            if socket.send(json_message(reply)).await.is_err() { break; }
                        }
                        if remote_session != previous_session {
                            last_audio = Instant::now();
                            receiving_audio = remote_session.is_some();
                        }
                        if pending_stop.is_some() { receiving_audio = false; }
                    }
                    Some(Ok(Message::Close(_))) | Some(Err(_)) | None => break,
                    _ => {}
                }
            }
            event = events.recv() => {
                let event = match event {
                    Ok(event) => event,
                    Err(openless_core::EventRecvError::Closed) => { preserve_audio = false; break; }
                    Err(_) => continue,
                };
                if !state.backend.services().remote_input.connection_active(connection_id) {
                    preserve_audio = false;
                    break;
                }
                if remote_session.is_none() || event.session_id != remote_session { continue; }
                let terminal = matches!(&event.kind,
                    openless_core::BackendEventKind::DictationCompleted(_)
                    | openless_core::BackendEventKind::DictationStateChanged(openless_core::DictationStateSnapshot {
                        phase: openless_core::DictationPhase::Cancelled | openless_core::DictationPhase::Failed, ..
                    }));
                for reply in remote_event(event.kind) {
                    if socket.send(json_message(reply)).await.is_err() {
                        break 'connection;
                    }
                }
                if terminal { remote_session = None; }
            }
            result = async { pending_stop.as_mut().expect("guarded pending stop").1.as_mut().await }, if pending_stop.is_some() => {
                let (session_id, _) = pending_stop.take().expect("completed pending stop");
                if let Err(error) = result {
                    if remote_session == Some(session_id) {
                        remote_session = None;
                        if socket.send(json_message(serde_json::json!({"type":"status", "kind":"error", "message":error.to_string()}))).await.is_err() { break; }
                    }
                }
            }
            _ = keepalive.tick() => {
                if !state.backend.services().remote_input.connection_active(connection_id)
                    || last_received.elapsed() > Duration::from_secs(IDLE_TIMEOUT_SECS)
                    || socket.send(Message::Ping(Vec::new().into())).await.is_err()
                {
                    break;
                }
            }
            _ = audio_watchdog.tick(), if receiving_audio && pending_stop.is_none() && remote_session.is_some() => {
                if last_audio.elapsed() >= Duration::from_secs(AUDIO_IDLE_TIMEOUT_SECS) {
                    receiving_audio = false;
                    let session_id = remote_session.unwrap();
                    pending_stop = Some((session_id, state.backend.services().remote_input.stop_stream(connection_id, session_id)));
                }
            }
            changed = shutdown.changed() => {
                if changed.is_err() || *shutdown.borrow() { preserve_audio = false; break; }
            }
        }
    }
    drop(socket);
    if preserve_audio && !*shutdown.borrow() {
        let finishing = openless_core::finish_remote_input_connection(
            state.backend.services().remote_input.as_ref(),
            connection_id,
            remote_session,
            pending_stop.take().map(|(_, future)| future),
        );
        tokio::pin!(finishing);
        tokio::select! {
            result = &mut finishing => {
                if let Err(error) = result { log::warn!("[remote-input] 断线录音收尾：{error}"); }
            }
            _ = shutdown.changed() => {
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
}

#[cfg(target_os = "linux")]
fn json_message(value: serde_json::Value) -> Message {
    Message::Text(value.to_string().into())
}

#[cfg(target_os = "linux")]
fn requests_text(text: &str) -> bool {
    serde_json::from_str::<serde_json::Value>(text)
        .is_ok_and(|v| v["type"] == "hello" && v["commit_text"] == true)
}

#[cfg(target_os = "linux")]
enum ClipboardOperation { Push(String), Pull }

#[cfg(target_os = "linux")]
fn shareable_text(text: &str) -> bool {
    if text.len() > 4096 || text.trim().is_empty()
        || text.chars().any(|c| c.is_control() && !matches!(c, '\r' | '\n' | '\t')) { return false; }
    let compact: String = text.to_lowercase().chars().filter(|c| !c.is_whitespace() && !matches!(c, '-' | '_')).collect();
    if ["密码", "驗證碼", "验证码", "密碼", "口令", "密钥", "动态码", "password", "passwd", "passcode",
        "verificationcode", "otp", "token", "secret", "privatekey", "bearer", "apikey", "pin:", "pin="].iter()
        .any(|word| compact.contains(word)) { return false; }
    if compact.split(|c: char| !c.is_numeric()).any(|digits| digits.chars().count() >= 4) { return false; }
    !text.split_whitespace().any(|word| word.chars().any(|c| c.is_ascii_alphabetic()) &&
        (word.chars().any(|c| c.is_numeric() || "@$#%^&*=+_".contains(c)) ||
         (word.len() >= 20 && word.bytes().all(|b| b.is_ascii_alphabetic()))))
}

#[cfg(target_os = "linux")]
fn clipboard_id(value: &serde_json::Value) -> Option<&str> {
    value["id"].as_str().filter(|s| !s.starts_with('0') && s.len() <= 20 && s.bytes().all(|b| b.is_ascii_digit())
        && s.parse::<u64>().is_ok())
}

#[cfg(target_os = "linux")]
fn clipboard_request(value: &serde_json::Value, grant: Option<SessionId>, last: &mut u64)
    -> Result<ClipboardOperation, &'static str> {
    let expected = grant.ok_or("not-authorized")?.to_string();
    if value["grant"].as_str() != Some(expected.as_str()) { return Err("not-authorized"); }
    let id = clipboard_id(value).ok_or("invalid-request")?.parse::<u64>().map_err(|_| "invalid-request")?;
    if id <= *last { return Err("duplicate"); }
    *last = id; // Consume before any native side effect, even when receipt is lost.
    match value["type"].as_str() {
        Some("clipboard_push") if value["sensitive"] == false => value["text"].as_str()
            .filter(|s| shareable_text(s)).map(|s| ClipboardOperation::Push(s.to_owned())).ok_or("no-shareable-text"),
        Some("clipboard_pull") if value.get("text").is_none() && value.get("sensitive").is_none_or(|s| s == false) => Ok(ClipboardOperation::Pull),
        _ => Err("invalid-request"),
    }
}

#[cfg(target_os = "linux")]
fn clipboard_reply(value: &serde_json::Value, result: Result<Option<String>, &'static str>) -> serde_json::Value {
    let mut reply = serde_json::json!({"type":"clipboard_ack", "id":clipboard_id(value), "ok":result.is_ok(), "reason":result.as_ref().err()});
    if let Ok(Some(text)) = result { reply["text"] = text.into(); }
    reply
}

// Remember reservations across reconnects, never bodies or credentials. Reserve before
// the write (including unknown outcomes); fail closed rather than evict recent IDs.
#[cfg(target_os = "linux")]
#[derive(Default)]
struct RemoteCommits(std::sync::Mutex<std::collections::HashMap<(IpAddr, String), Instant>>);

#[cfg(target_os = "linux")]
impl RemoteCommits {
    fn reserve(&self, peer: IpAddr, id: &str) -> Result<(), &'static str> {
        let mut seen = self.0.lock().map_err(|_| "busy")?;
        seen.retain(|_, at| at.elapsed() < Duration::from_secs(600));
        let key = (peer, id.to_owned());
        if seen.contains_key(&key) { return Err("duplicate"); }
        if seen.len() >= 4096 { return Err("busy"); }
        seen.insert(key, Instant::now());
        Ok(())
    }

    async fn submit<F: std::future::Future<Output = Result<(), &'static str>>>(
        &self, peer: IpAddr, allowed: bool, request: &serde_json::Value,
        write: impl FnOnce(String) -> F,
    ) -> serde_json::Value {
        let id = request["id"].as_str().filter(|s| (1..=64).contains(&s.len())
            && s.bytes().all(|b| b.is_ascii_alphanumeric() || matches!(b, b'-' | b'_')));
        let body = request["text"].as_str().filter(|s| s.len() <= 4096 && (*s == " " || !s.trim().is_empty())
            && !s.chars().any(|c| c.is_control() || matches!(c, '\u{2028}' | '\u{2029}')));
        let result = match (allowed, id, body) {
            (false, _, _) => Err("not-authorized"),
            (true, Some(id), Some(body)) => match self.reserve(peer, id) {
                Ok(()) => write(body.to_owned()).await,
                Err(reason) => Err(reason),
            },
            _ => Err("invalid-request"),
        };
        serde_json::json!({"type":"commit_text_ack", "id":id, "ok":result.is_ok(), "reason":result.err()})
    }
}

#[cfg(target_os = "linux")]
fn hello_pin(text: &str) -> SecretValue {
    let pin = serde_json::from_str::<serde_json::Value>(text)
        .ok()
        .filter(|value| value.get("type").and_then(serde_json::Value::as_str) == Some("hello"))
        .and_then(|value| {
            value
                .get("pin")
                .and_then(serde_json::Value::as_str)
                .map(str::to_owned)
        })
        .unwrap_or_default();
    SecretValue::new(pin)
}

fn hello_device_name(text: &str) -> Option<String> {
    serde_json::from_str::<serde_json::Value>(text)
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

#[cfg(target_os = "linux")]
async fn apply_control(
    text: &str,
    remote: &dyn openless_core::RemoteInputApi,
    connection_id: SessionId,
    remote_session: &mut Option<SessionId>,
    pending_stop: &mut Option<(SessionId, BoxFuture<'static, Result<(), BackendError>>)>,
) -> Option<serde_json::Value> {
    let value = serde_json::from_str::<serde_json::Value>(text).ok()?;
    match value.get("type").and_then(serde_json::Value::as_str)? {
        "start" if pending_stop.is_some() => {
            Some(serde_json::json!({"type":"busy", "reason":"previous stream is still finishing"}))
        }
        "start" => match remote.start_stream(connection_id).await {
            Ok(session_id) => {
                *remote_session = Some(session_id);
                Some(
                    serde_json::json!({"type":"started", "sessionId":session_id.to_string(),
                    "recoveryKey":remote.recovery_key(connection_id, session_id).ok().map(|key| key.into_exposed())}),
                )
            }
            Err(error) => Some(serde_json::json!({"type":"busy", "reason":error.to_string()})),
        },
        "stop" => {
            if pending_stop.is_none() {
                if let Some(session_id) = *remote_session {
                    *pending_stop =
                        Some((session_id, remote.stop_stream(connection_id, session_id)));
                }
            }
            None
        }
        "cancel" => {
            if let Some(session_id) = remote_session.take() {
                let _ = remote.cancel_stream(connection_id, session_id).await;
                *pending_stop = None;
                return Some(serde_json::json!({"type":"status", "kind":"done"}));
            }
            None
        }
        "recover" => {
            let session_id = value
                .get("sessionId")
                .and_then(|value| value.as_str())
                .and_then(|value| uuid::Uuid::parse_str(value).ok())
                .map(SessionId::from_uuid);
            let recovery = match session_id {
                Some(session_id) => remote
                    .recover_stream(
                        connection_id,
                        session_id,
                        SecretValue::new(
                            value
                                .get("recoveryKey")
                                .and_then(|value| value.as_str())
                                .unwrap_or_default(),
                        ),
                    )
                    .await
                    .unwrap_or(openless_core::RemoteInputRecovery::Unavailable),
                None => openless_core::RemoteInputRecovery::Unavailable,
            };
            Some(
                serde_json::json!({"type":"recovery", "sessionId":session_id, "recovery":recovery}),
            )
        }
        "set_insert" => {
            let insert = value
                .get("value")
                .and_then(serde_json::Value::as_bool)
                .unwrap_or(true);
            remote
                .set_insert(connection_id, insert)
                .await
                .err()
                .map(|error| serde_json::json!({"type":"busy", "reason":error.to_string()}))
        }
        _ => None,
    }
}

#[cfg(target_os = "linux")]
fn remote_event(kind: openless_core::BackendEventKind) -> Vec<serde_json::Value> {
    match kind {
        openless_core::BackendEventKind::DictationStateChanged(state) => {
            let kind = match state.phase {
                openless_core::DictationPhase::Starting
                | openless_core::DictationPhase::Recording => "recording",
                openless_core::DictationPhase::Transcribing => "transcribing",
                openless_core::DictationPhase::Polishing
                | openless_core::DictationPhase::Inserting => "polishing",
                openless_core::DictationPhase::Cancelled => "done",
                openless_core::DictationPhase::Failed => "error",
                _ => return Vec::new(),
            };
            vec![serde_json::json!({
                "type":"status",
                "kind":kind,
                "level":state.level,
                "message":state.message,
            })]
        }
        openless_core::BackendEventKind::DictationCompleted(result) => vec![
            serde_json::json!({
                "type":"status",
                "kind":"done",
                "insertedChars":result.polished_text.chars().count(),
            }),
            serde_json::json!({"type":"result", "text":result.polished_text}),
        ],
        _ => Vec::new(),
    }
}

#[cfg(target_os = "linux")]
fn remote_platform_error(message: String) -> BackendError {
    BackendError::new(BackendErrorCode::Platform, message)
}

#[cfg(test)]
mod tests {
    #[test]
    fn preauth_connections_are_bounded_and_handshake_shutdown_is_prompt(){
        let limits=super::ConnectionLimits::default();let ip="127.0.0.1".parse().unwrap();let peer=limits.peer(ip);
        let permits:Vec<_>=(0..4).map(|_|peer.clone().try_acquire_owned().unwrap()).collect();assert!(limits.peer(ip).try_acquire_owned().is_err());drop(permits);assert!(peer.try_acquire_owned().is_ok());
        tokio::runtime::Runtime::new().unwrap().block_on(async{
            let (send,mut receive)=tokio::sync::watch::channel(false);
            assert!(super::bounded_handshake(std::future::pending::<()>(),&mut receive,std::time::Duration::from_millis(20)).await.is_none());
            send.send(true).unwrap();assert!(super::bounded_handshake(std::future::pending::<()>(),&mut receive,std::time::Duration::from_secs(5)).await.is_none());
        });
    }
    use super::*;

    #[test]
    fn access_urls_include_only_private_lan_addresses() {
        let ips = ["192.168.1.2", "203.0.113.3", "fd00::1"].map(String::from);
        assert_eq!(access_urls(8443, &ips), ["https://192.168.1.2:8443"]);
    }

    #[cfg(target_os = "linux")]
    #[test]
    fn advertised_ipv6_is_covered_by_the_server_identity() {
        let dir = tempfile::tempdir().unwrap();
        let ips = ["192.168.1.2", "fd00::1", "2001:db8::7"].map(String::from);
        let old = tls_identity::load_or_create(dir.path(), &server_names(&ips[..1])).unwrap();
        let names = server_names(&ips);
        assert_eq!(&names[2..], &ips);
        // load_or_create verifies the leaf against each requested name with rustls.
        let new = tls_identity::load_or_create(dir.path(), &names).unwrap();
        assert_eq!(old.trust_cert, new.trust_cert);
    }

    #[test]
    fn system_locales_map_to_shipped_remote_input_bundles() {
        assert_eq!(remote_input_locale("en_US.UTF-8"), "en");
        assert_eq!(remote_input_locale("zh_HK.UTF-8"), "zh-TW");
        assert_eq!(remote_input_locale("zh_CN.UTF-8"), "zh-CN");
        assert_eq!(remote_input_locale("ja_JP"), "ja");
        assert_eq!(remote_input_locale("ko_KR"), "ko");
        assert_eq!(remote_input_locale("fr_FR.UTF-8"), "en");
    }

    #[cfg(target_os = "linux")]
    #[test]
    fn hello_requires_the_typed_handshake() {
        assert_eq!(
            hello_pin(r#"{"type":"hello","pin":"123456"}"#).expose_secret(),
            "123456"
        );
        assert!(hello_pin(r#"{"type":"other","pin":"123456"}"#)
            .expose_secret()
            .is_empty());
    }

    #[cfg(target_os = "linux")]
    async fn connected_remote_fixture(
        runtime: Arc<dyn RemoteInputRuntimeAdapter>,
    ) -> (openless_core::OpenLessBackend, SessionId, PathBuf) {
        use openless_core::{
            BackendConfig, BackendDependencies, RemoteInputConfig, RemoteInputService,
        };
        let data_dir =
            std::env::temp_dir().join(format!("openless-remote-wire-{}", uuid::Uuid::new_v4()));
        let mut dependencies = BackendDependencies::unsupported();
        dependencies.services.remote_input =
            Arc::new(RemoteInputService::new(runtime, 8443, "en").unwrap());
        let backend = openless_core::OpenLessBackend::new(
            BackendConfig {
                data_dir: data_dir.clone(),
                platform_profile: crate::default_linux_platform_profile(),
                ..Default::default()
            },
            dependencies,
        )
        .unwrap();
        let remote = Arc::clone(&backend.services().remote_input);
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
        (backend, connection, data_dir)
    }

    #[cfg(target_os = "linux")]
    #[tokio::test]
    async fn remote_clipboard_grant_is_bound_to_live_connection() {
        let (backend, connection, _dir) = connected_remote_fixture(Arc::new(
            openless_core::testing::RecordingRemoteInputRuntime::default(),
        )).await;
        let remote = &backend.services().remote_input;
        let device = remote.paired_devices().await.unwrap().remove(0);
        assert!(remote.clipboard_grant(connection).is_none());
        assert!(remote.set_device_clipboard_sync(&device.id, connection, true).await.is_err());
        remote.register_clipboard_client(connection);
        assert!(remote.set_device_clipboard_sync(&device.id, SessionId::new(), true).await.is_err());
        remote.set_device_clipboard_sync(&device.id, connection, true).await.unwrap();
        let grant = remote.clipboard_grant(connection).unwrap();
        assert!(remote.clipboard_grant(SessionId::new()).is_none());
        remote.set_device_clipboard_sync(&device.id, connection, false).await.unwrap();
        assert!(remote.clipboard_grant(connection).is_none());
        remote.set_device_clipboard_sync(&device.id, connection, true).await.unwrap();
        assert_ne!(remote.clipboard_grant(connection), Some(grant));
        remote.disconnect(connection).await.unwrap();
        assert!(remote.clipboard_grant(connection).is_none());
        assert!(!remote.paired_devices().await.unwrap()[0].clipboard_sync);
    }

    #[cfg(target_os = "linux")]
    #[tokio::test]
    async fn remote_clipboard_filters_and_replay_without_native_access() {
        let grant = SessionId::new();
        let mut last = 0;
        let mut push = serde_json::json!({"type":"clipboard_push", "id":"1", "text":"测试", "sensitive":false, "grant":grant.to_string()});
        assert!(clipboard_request(&push, None, &mut last).is_err());
        assert!(clipboard_request(&push, Some(SessionId::new()), &mut last).is_err());
        assert!(matches!(clipboard_request(&push, Some(grant), &mut last), Ok(ClipboardOperation::Push(s)) if s == "测试"));
        assert!(clipboard_request(&push, Some(grant), &mut last).is_err());
        push["id"] = "2".into(); push["sensitive"] = true.into();
        assert!(clipboard_request(&push, Some(grant), &mut last).is_err());
        let pull = serde_json::json!({"type":"clipboard_pull", "id":"3", "grant":grant.to_string()});
        assert!(matches!(clipboard_request(&pull, Some(grant), &mut last), Ok(ClipboardOperation::Pull)));
        assert_eq!(clipboard_reply(&pull, Ok(Some("hello".into())))["text"], "hello");
        assert!(clipboard_reply(&push, Err("blocked")).get("text").is_none());
        for s in ["", "  ", "123-456", "验证码", "Password", "Abc9!xyz", "API_KEY", &"界".repeat(1366)] { assert!(!shareable_text(s)); }
        assert!(shareable_text("普通文本 hello world"));
        let commits = RemoteCommits::default();
        let req = serde_json::json!({"id":"space", "text":" "});
        assert_eq!(commits.submit(IpAddr::V4(Ipv4Addr::LOCALHOST), true, &req, |s| async move {
            assert_eq!(s, " "); Ok(())
        }).await["ok"], true);
    }

    #[cfg(target_os = "linux")]
    #[tokio::test]
    async fn remote_text_requires_opt_in_and_current_authority() {
        assert!(!requests_text(r#"{"type":"hello"}"#));
        assert!(!requests_text(r#"{"type":"hello","commit_text":"true"}"#));
        assert!(requests_text(r#"{"type":"hello","commit_text":true}"#));
        let (backend, connection, _dir) = connected_remote_fixture(Arc::new(
            openless_core::testing::RecordingRemoteInputRuntime::default(),
        )).await;
        let remote = &backend.services().remote_input;
        assert!(!remote.remote_text_allowed(SessionId::new()));
        assert!(remote.remote_text_allowed(connection));
        remote.set_insert(connection, false).await.unwrap();
        assert!(!remote.remote_text_allowed(connection));
        remote.set_insert(connection, true).await.unwrap();
        let stream = remote.start_stream(connection).await.unwrap();
        assert!(!remote.remote_text_allowed(connection));
        remote.cancel_stream(connection, stream).await.unwrap();
        assert!(remote.remote_text_allowed(connection));
        let device = remote.paired_devices().await.unwrap().remove(0);
        remote.revoke_paired_device(&device.id).await.unwrap();
        assert!(!remote.remote_text_allowed(connection));
    }

    #[cfg(target_os = "linux")]
    #[tokio::test]
    async fn remote_text_ack_only_after_commit_and_no_replay() {
        let commits = RemoteCommits::default();
        let peer = IpAddr::V4(Ipv4Addr::LOCALHOST);
        let req = serde_json::json!({"type":"commit_text","id":"a-1","text":"测试"});
        let never = |_: String| async { panic!("unexpected write") };
        assert_eq!(commits.submit(peer, false, &req, never).await["ok"], false);
        for bad in ["", "  ", "x\n", "x\r", "a\t", "x\0", "x\u{2028}", &"界".repeat(1366)] {
            let mut invalid = req.clone();
            invalid["text"] = bad.into();
            assert_eq!(commits.submit(peer, true, &invalid, never).await["reason"], "invalid-request");
        }
        let ack = commits.submit(peer, true, &req, |body| async move {
            assert_eq!(body, "测试");
            Ok(())
        }).await;
        assert_eq!(ack, serde_json::json!({"type":"commit_text_ack","id":"a-1","ok":true,"reason":null}));
        assert_eq!(commits.submit(peer, true, &req, never).await["reason"], "duplicate");
        let mut failed = req.clone();
        failed["id"] = "b".into();
        let ack = commits.submit(peer, true, &failed, |_| async { Err("outcome-unknown") }).await;
        assert_eq!(ack["ok"], false);
        assert_eq!(commits.submit(peer, true, &failed, never).await["reason"], "duplicate");
    }

    #[cfg(target_os = "linux")]
    #[tokio::test]
    async fn stop_keeps_the_session_owner_for_terminal_websocket_events() {
        let (backend, connection, data_dir) = connected_remote_fixture(Arc::new(
            openless_core::testing::RecordingRemoteInputRuntime::default(),
        ))
        .await;
        let remote = &backend.services().remote_input;
        let mut owner = None;
        let mut pending_stop = None;
        apply_control(
            r#"{"type":"start"}"#,
            remote.as_ref(),
            connection,
            &mut owner,
            &mut pending_stop,
        )
        .await
        .unwrap();
        let started = owner.unwrap();
        apply_control(
            r#"{"type":"stop"}"#,
            remote.as_ref(),
            connection,
            &mut owner,
            &mut pending_stop,
        )
        .await;
        pending_stop.take().unwrap().1.await.unwrap();
        assert_eq!(
            owner,
            Some(started),
            "queued done/result must retain their outbound owner after stop"
        );
        remote.disconnect(connection).await.unwrap();
        let _ = std::fs::remove_dir_all(data_dir);
    }

    #[cfg(target_os = "linux")]
    #[derive(Default)]
    struct NeverFinishingRuntime(openless_core::testing::RecordingRemoteInputRuntime);

    #[cfg(target_os = "linux")]
    impl RemoteInputRuntimeAdapter for NeverFinishingRuntime {
        fn load_pairing_pin(
            &self,
        ) -> BoxFuture<'static, Result<Option<SecretValue>, BackendError>> {
            self.0.load_pairing_pin()
        }
        fn persist_pairing_pin(
            &self,
            pin: SecretValue,
        ) -> BoxFuture<'static, Result<(), BackendError>> {
            self.0.persist_pairing_pin(pin)
        }
        fn start_server(
            &self,
            config: RemoteInputServerConfig,
        ) -> BoxFuture<'static, Result<RemoteInputServerBinding, BackendError>> {
            self.0.start_server(config)
        }
        fn stop_server(&self) -> BoxFuture<'static, Result<(), BackendError>> {
            self.0.stop_server()
        }
        fn list_local_ips(&self) -> BoxFuture<'static, Result<Vec<String>, BackendError>> {
            self.0.list_local_ips()
        }
        fn start_audio_session(
            &self,
            insert: bool,
        ) -> BoxFuture<'static, Result<SessionId, BackendError>> {
            self.0.start_audio_session(insert)
        }
        fn feed_audio(
            &self,
            session: SessionId,
            pcm: Vec<u8>,
        ) -> BoxFuture<'static, Result<(), BackendError>> {
            self.0.feed_audio(session, pcm)
        }
        fn stop_audio_session(&self, _: SessionId) -> BoxFuture<'static, Result<(), BackendError>> {
            Box::pin(std::future::pending())
        }
        fn cancel_audio_session(
            &self,
            session: SessionId,
        ) -> BoxFuture<'static, Result<(), BackendError>> {
            self.0.cancel_audio_session(session)
        }
    }

    #[cfg(target_os = "linux")]
    #[tokio::test]
    async fn cancel_releases_a_never_finishing_stop_before_the_next_start() {
        let runtime = Arc::new(NeverFinishingRuntime::default());
        let (backend, connection, data_dir) = connected_remote_fixture(runtime.clone()).await;
        let remote = &backend.services().remote_input;
        let mut owner = None;
        let mut pending_stop = None;
        apply_control(
            r#"{"type":"start"}"#,
            remote.as_ref(),
            connection,
            &mut owner,
            &mut pending_stop,
        )
        .await;
        let first = owner.unwrap();
        apply_control(
            r#"{"type":"stop"}"#,
            remote.as_ref(),
            connection,
            &mut owner,
            &mut pending_stop,
        )
        .await;
        assert!(futures_util::poll!(pending_stop.as_mut().unwrap().1.as_mut()).is_pending());
        assert_eq!(remote.status().unwrap().active_session_id, Some(first));
        apply_control(
            r#"{"type":"cancel"}"#,
            remote.as_ref(),
            connection,
            &mut owner,
            &mut pending_stop,
        )
        .await;
        assert_eq!(runtime.0.audio_cancel_count(), 1);
        let response = apply_control(
            r#"{"type":"start"}"#,
            remote.as_ref(),
            connection,
            &mut owner,
            &mut pending_stop,
        )
        .await
        .unwrap();
        assert_eq!(
            response["type"], "started",
            "cancel must permit a new recording before the old HTTP timeout"
        );
        assert_ne!(owner, Some(first));

        remote.disconnect(connection).await.unwrap();
        owner = None;
        pending_stop = Some((first, Box::pin(async { Ok(()) })));
        apply_control(
            r#"{"type":"cancel"}"#,
            remote.as_ref(),
            connection,
            &mut owner,
            &mut pending_stop,
        )
        .await;
        pending_stop
            .take()
            .expect("a terminal already removed the owner; its cleanup must finish")
            .1
            .await
            .unwrap();
        let _ = std::fs::remove_dir_all(data_dir);
    }
}

#[cfg(all(test, target_os = "linux"))]
mod mdns_bind_tests {
    #[test]
    fn avahi_add_service_has_flat_arguments() {
        let call = dbus::Message::new_method_call("org.freedesktop.Avahi", "/test",
            "org.freedesktop.Avahi.EntryGroup", "AddService").unwrap();
        let msg = super::avahi_service_args(call, 1234);
        let mut args = msg.iter_init();
        assert_eq!(args.read::<i32>().unwrap(), -1);
        assert_eq!(args.read::<i32>().unwrap(), -1);
        assert_eq!(args.read::<u32>().unwrap(), 0);
        for expected in ["OpenLess-Remote@1234", "_openless-remote._tcp", "", ""] {
            assert_eq!(args.read::<String>().unwrap(), expected);
        }
        assert_eq!(args.read::<u16>().unwrap(), 1234);
        assert_eq!(args.read::<Vec<Vec<u8>>>().unwrap(), vec![b"openless=remote1".to_vec()]);
        assert_eq!(args.arg_type(), dbus::arg::ArgType::Invalid);
    }

    #[test]
    fn mdns_membership_requires_one_success_and_attempts_all_ipv4_interfaces() {
        use std::io::ErrorKind;
        let ips = ["::1".into(), "10.0.0.1".into(), "192.168.1.2".into()];
        let none = super::join_mdns_interfaces(&ips[..1], |_| unreachable!());
        assert_eq!(none.unwrap_err().kind(), ErrorKind::AddrNotAvailable);
        let failed = super::join_mdns_interfaces(&ips, |_| Err(ErrorKind::PermissionDenied.into()));
        assert_eq!(failed.unwrap_err().kind(), ErrorKind::PermissionDenied);
        for good in [1, 2] {
            let mut calls = 0;
            super::join_mdns_interfaces(&ips, |_| {
                calls += 1;
                if calls == good { Ok(()) } else { Err(ErrorKind::AddrNotAvailable.into()) }
            }).unwrap();
            assert_eq!(calls, 2);
        }
    }

    #[test]
    fn mdns_service_question_uses_dns_labels() {
        let service = "_openless-remote._tcp.local.";
        let reply = |packet: &[u8]| super::build_mdns_reply(
            packet, service, "Test._openless-remote._tcp.local.", "test.local.", 1234,
            &["192.168.10.2".into()],
        );
        let mut query = vec![0; 12];
        query[5] = 1;
        query.extend_from_slice(b"\x10_OpenLess-Remote\x04_tcp\x05local\0\0\x0c\0\x01");
        let answer = reply(&query).expect("ordinary DNS-SD PTR question");
        assert_eq!(&answer[6..8], &[0, 3]);
        assert!(reply(&answer).is_none());
        assert!(reply(&query[..query.len() - 1]).is_none());
        let mut other = query.clone();
        other[13] = b'x';
        assert!(reply(&other).is_none());
        other[5] = 2;
        other.extend_from_slice(&query[12..29]);
        other.extend_from_slice(b"\xc0\x1d\0\x0c\x80\x01");
        assert!(reply(&other).is_some());
        query[2] = 0x84;
        assert!(reply(&query).is_none());
    }

    #[test]
    fn mdns_bind_coexists_with_a_reusable_listener() {
        let holder = super::bind_mdns_udp(0, &["127.0.0.1".into()]).unwrap();
        let port = holder.local_addr().unwrap().port();
        let bound = super::bind_mdns_udp(port, &["127.0.0.1".into()]).unwrap();
        assert_eq!(bound.local_addr().unwrap().port(), port);
    }

    #[test]
    fn mdns_bind_reports_an_exclusive_listener() {
        let holder = std::net::UdpSocket::bind(("0.0.0.0", 0)).unwrap();
        let port = holder.local_addr().unwrap().port();
        let error = super::bind_mdns_udp(port, &[]).unwrap_err();
        assert_eq!(error.kind(), std::io::ErrorKind::AddrInUse);
    }
}
