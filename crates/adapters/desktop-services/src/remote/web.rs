use super::*;
use base64::{Engine, engine::general_purpose::STANDARD};
use http_body_util::Full;
use hyper::{
    Request, Response,
    body::{Bytes, Incoming},
    server::conn::http1,
    service::service_fn,
};
use hyper_util::rt::TokioIo;
use std::{convert::Infallible, time::Duration};
use tokio::{
    net::TcpListener,
    sync::{OwnedSemaphorePermit, Semaphore},
    time::timeout,
};
use tokio_tungstenite::tungstenite::handshake::server::create_response_with_body;
use uuid::Uuid;

struct Server {
    state: Arc<Mutex<State>>,
    clock: Option<Arc<dyn Clock>>,
    urls: Vec<String>,
    shutdown: watch::Receiver<bool>,
    der: Bytes,
    profile: Bytes,
}

fn profile(der: &[u8]) -> Bytes {
    let cert = STANDARD.encode(der);
    let payload = Uuid::new_v4();
    let uuid = Uuid::new_v4();
    format!(
        r#"<?xml version="1.0" encoding="UTF-8"?>
<plist version="1.0"><dict>
<key>PayloadType</key><string>Configuration</string>
<key>PayloadVersion</key><integer>1</integer>
<key>PayloadDisplayName</key><string>OpenLess Remote Input</string>
<key>PayloadIdentifier</key><string>com.openless.remote.{uuid}</string>
<key>PayloadUUID</key><string>{uuid}</string>
<key>PayloadContent</key><array><dict>
<key>PayloadType</key><string>com.apple.security.root</string>
<key>PayloadVersion</key><integer>1</integer>
<key>PayloadDisplayName</key><string>OpenLess Remote Input</string>
<key>PayloadIdentifier</key><string>com.openless.remote.cert.{payload}</string>
<key>PayloadUUID</key><string>{payload}</string>
<key>PayloadContent</key><data>{cert}</data>
</dict></array></dict></plist>"#
    )
    .into()
}

pub(super) async fn serve(
    socket: TcpListener,
    tls: identity::Tls,
    state: Arc<Mutex<State>>,
    clock: Option<Arc<dyn Clock>>,
    urls: Vec<String>,
    shutdown: watch::Receiver<bool>,
) {
    let server = Arc::new(Server {
        state,
        clock,
        urls: urls.into_iter().map(|url| origin(&url)).collect(),
        shutdown,
        profile: profile(&tls.certificate),
        der: tls.certificate.into(),
    });
    let budget = Arc::new(Semaphore::new(16));
    loop {
        let Ok((client, peer)) = socket.accept().await else {
            break;
        };
        let std::net::IpAddr::V4(addr) = peer.ip() else {
            continue;
        };
        if !addr.is_private() && !addr.is_loopback() {
            continue;
        }
        let Ok(permit) = budget.clone().try_acquire_owned() else {
            continue;
        };
        let accept = tls.acceptor.clone();
        let server = server.clone();
        let mut cancel = server.shutdown.clone();
        tokio::spawn(async move {
            let permit = Arc::new(permit);
            let connection = async move {
                let Ok(client) = accept.accept(client).await else {
                    return;
                };
                let handler = service_fn(move |req| {
                    let server = server.clone();
                    let permit = permit.clone();
                    async move { Ok::<_, Infallible>(server.respond(req, addr, permit)) }
                });
                let _ = http1::Builder::new()
                    .keep_alive(false)
                    .serve_connection(TokioIo::new(client), handler)
                    .with_upgrades()
                    .await;
            };
            tokio::select! {
                _=cancel.changed()=>{},
                _=timeout(Duration::from_secs(15),connection)=>{}
            }
        });
    }
}

type Reply = Response<Full<Bytes>>;
fn error(status: u16) -> Reply {
    Response::builder()
        .status(status)
        .body(Full::default())
        .unwrap()
}
macro_rules! asset {
    ($name:literal) => {
        Bytes::from_static(include_bytes!(concat!(
            "../../../../../shared/assets/remote-input/",
            $name
        )))
    };
}

fn origin(url: &str) -> String {
    url.strip_suffix(":443")
        .filter(|url| !url.trim_start_matches("https://").contains(':'))
        .unwrap_or(url)
        .to_owned()
}

impl Server {
    fn respond(
        &self,
        mut req: Request<Incoming>,
        addr: Ipv4Addr,
        permit: Arc<OwnedSemaphorePermit>,
    ) -> Reply {
        let Some(host) = req.headers().get("host").and_then(|v| v.to_str().ok()) else {
            return error(400);
        };
        let expected = origin(&format!("https://{host}"));
        if req.method() != "GET" || !self.urls.contains(&expected) || *self.shutdown.borrow() {
            return error(403);
        }
        let (mime, data) = match req.uri().path() {
            "/" | "/index.html" => ("text/html; charset=utf-8", asset!("index.html")),
            "/style.css" => ("text/css; charset=utf-8", asset!("style.css")),
            "/app.js" => ("text/javascript; charset=utf-8", asset!("app.js")),
            "/icon.png" => ("image/png", asset!("icon.png")),
            "/done.png" => ("image/png", asset!("done.png")),
            "/mic.png" => ("image/png", asset!("mic.png")),
            "/cert.cer" => ("application/x-x509-ca-cert", self.der.clone()),
            "/cert.mobileconfig" => ("application/x-apple-aspen-config", self.profile.clone()),
            "/ws" => {
                if req
                    .headers()
                    .get("origin")
                    .and_then(|v| v.to_str().ok())
                    .map(origin)
                    != Some(expected)
                {
                    return error(403);
                }
                let Ok(mut response) = create_response_with_body(&req, Full::<Bytes>::default)
                else {
                    return error(400);
                };
                let (browser, cookie) = match self.state.lock() {
                    Ok(state) => Browser::handshake(req.headers(), &state.browsers),
                    Err(_) => return error(503),
                };
                if let Some(cookie) = cookie {
                    response.headers_mut().insert("set-cookie", cookie);
                }
                let upgrade = hyper::upgrade::on(&mut req);
                let state = self.state.clone();
                let clock = self.clock.clone();
                let mut cancel = self.shutdown.clone();
                tokio::spawn(async move {
                    let _permit = permit;
                    if *cancel.borrow() {
                        return;
                    }
                    tokio::select! {
                        _=cancel.changed()=>{},
                        _=socket::connect(upgrade,state,clock,addr,browser)=>{},
                    }
                });
                return response;
            }
            _ => return error(404),
        };
        Response::builder()
            .header("content-type", mime)
            .header("cache-control", "no-store")
            .header("x-content-type-options", "nosniff")
            .header("x-frame-options", "DENY")
            .body(Full::new(data))
            .unwrap()
    }
}
