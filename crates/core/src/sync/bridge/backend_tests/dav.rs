//! A loopback DAV collection with exact HTTP preconditions and opaque object bytes.
use parking_lot::Mutex;
use std::collections::{BTreeMap, BTreeSet};
use std::sync::{
    atomic::{AtomicBool, AtomicUsize, Ordering},
    Arc,
};
use tokio::{
    io::{AsyncBufReadExt, AsyncReadExt, AsyncWriteExt, BufReader},
    net::{TcpListener, TcpStream},
};

#[derive(Default)]
pub(super) struct Broker {
    pub(super) grants: AtomicUsize,
    pub(super) wrong_tenant: AtomicBool,
    pub(super) deny_through: AtomicUsize,
    pub(super) reject_github: AtomicBool,
}

pub(super) struct Dav {
    pub(super) broker: Arc<Broker>,
    pub(super) url: String,
    pub(super) revoked: Arc<AtomicBool>,
    pub(super) uploads: Arc<Mutex<Vec<Vec<u8>>>>,
    server: tokio::task::JoinHandle<()>,
}

impl Drop for Dav {
    fn drop(&mut self) {
        self.server.abort();
    }
}

impl Dav {
    pub(super) async fn start() -> Self {
        let listener = TcpListener::bind("127.0.0.1:0").await.unwrap();
        let url = format!("http://{}/fixture/", listener.local_addr().unwrap());
        let uploads = Arc::new(Mutex::new(Vec::new()));
        let bodies = Arc::clone(&uploads);
        let origin = url.trim_end_matches("/fixture/").to_owned();
        let revoked = Arc::new(AtomicBool::new(false));
        let broker = Arc::new(Broker::default());
        let auth = broker.clone();
        let logout = revoked.clone();
        let server = tokio::spawn(async move {
            let mut objects = Objects::default();
            loop {
                let (stream, _) = listener.accept().await.unwrap();
                let request = Request::read(stream).await;
                let ok = |value: serde_json::Value| (200, None, value.to_string().into_bytes());
                let (status, tag, body) = match (request.method.as_str(), request.path.as_str()) {
                    ("GET", "/auth/sync/capabilities") => ok(serde_json::json!({
                        "protocol": "openless-webdav-e2ee-v1",
                        "davBasePath": "/dav/",
                        "authMethods": ["github_token"],
                        "githubClientId": "fixture",
                        "maxObjectBytes": 9_000_000,
                        "tokenTtlSeconds": 900
                    })),
                    ("POST", "/auth/sync/github") if auth.reject_github.load(Ordering::Acquire) => {
                        (401, None, Vec::new())
                    }
                    ("POST", "/auth/sync/github") => {
                        let body: serde_json::Value =
                            serde_json::from_slice(&request.body).unwrap();
                        assert!(body["githubAccessToken"] == "fixture-github");
                        let n = auth.grants.fetch_add(1, Ordering::AcqRel) + 1;
                        let tenant = if auth.wrong_tenant.load(Ordering::Acquire) {
                            "other"
                        } else {
                            "tenant"
                        };
                        ok(serde_json::json!({
                            "session_id": format!("session-{n}"),
                            "accessToken": format!("fixture-ticket-{n}"),
                            "expiresAt": crate::store::now_ms()/1000+900,
                            "tenantId": tenant,
                            "davRootUrl": format!("{origin}/dav/{tenant}/")
                        }))
                    }
                    ("DELETE", "/auth/sync/session") => {
                        assert!(
                            request.headers["authorization"].starts_with("Bearer fixture-ticket-")
                        );
                        let latest = auth.grants.load(Ordering::Acquire);
                        if request.headers["authorization"]
                            == format!("Bearer fixture-ticket-{latest}")
                        {
                            logout.store(true, Ordering::Release);
                        }
                        (204, None, Vec::new())
                    }
                    (_, path) if path.starts_with("/dav/tenant/") => {
                        let ticket = request.headers["authorization"]
                            .strip_prefix("Bearer fixture-ticket-")
                            .unwrap()
                            .parse::<usize>()
                            .unwrap();
                        if ticket <= auth.deny_through.load(Ordering::Acquire) {
                            (401, None, Vec::new())
                        } else {
                            assert_eq!(ticket, auth.grants.load(Ordering::Acquire));
                            objects.handle(&request)
                        }
                    }
                    _ => objects.handle(&request),
                };
                if request.method == "PUT" {
                    bodies.lock().push(request.body);
                }
                let mut stream = request.stream;
                let tag = tag.map(|t| format!("ETag: {t}\r\n")).unwrap_or_default();
                let header = format!("HTTP/1.1 {status} Test\r\nConnection: close\r\n{tag}Content-Length: {}\r\n\r\n", body.len());
                stream.write_all(header.as_bytes()).await.unwrap();
                stream.write_all(&body).await.unwrap();
                stream.shutdown().await.unwrap();
            }
        });
        Self {
            url,
            uploads,
            revoked,
            broker,
            server,
        }
    }
}

struct Request {
    stream: TcpStream,
    method: String,
    path: String,
    headers: BTreeMap<String, String>,
    body: Vec<u8>,
}

impl Request {
    async fn read(stream: TcpStream) -> Self {
        let mut input = BufReader::new(stream);
        let mut line = String::new();
        input.read_line(&mut line).await.unwrap();
        let mut parts = line.split_ascii_whitespace();
        let method = parts.next().unwrap().to_owned();
        let path = parts.next().unwrap().to_owned();

        let mut headers = BTreeMap::new();
        loop {
            line.clear();
            assert_ne!(input.read_line(&mut line).await.unwrap(), 0);
            if line == "\r\n" {
                break;
            }
            let (key, value) = line.trim().split_once(':').unwrap();
            assert!(headers
                .insert(key.to_ascii_lowercase(), value.trim().to_owned())
                .is_none());
        }
        if path.starts_with("/fixture/") {
            assert!(matches!(
                headers["authorization"].as_str(),
                "Basic dTpw" | "Bearer custom-token"
            ));
        } else if path.starts_with("/dav/tenant/") {
            assert!(headers["authorization"].starts_with("Bearer fixture-ticket-"));
        } else {
            assert!(path.starts_with("/auth/sync/"));
        }
        let size = headers
            .get("content-length")
            .map_or(0, |n| n.parse::<usize>().unwrap());
        assert!(size <= 9 * 1024 * 1024);
        let mut body = vec![0; size];
        input.read_exact(&mut body).await.unwrap();
        Self {
            stream: input.into_inner(),
            method,
            path,
            headers,
            body,
        }
    }
}

#[derive(Default)]
struct Objects {
    collections: BTreeSet<String>,
    files: BTreeMap<String, (String, Vec<u8>)>,
    sequence: u64,
}

impl Objects {
    fn handle(&mut self, request: &Request) -> (u16, Option<String>, Vec<u8>) {
        let path = &request.path;
        let headers = &request.headers;
        let empty = |status| (status, None, Vec::new());
        match request.method.as_str() {
            "MKCOL" => empty(if self.collections.insert(path.clone()) {
                201
            } else {
                405
            }),
            "PROPFIND" => {
                assert_eq!(headers["depth"], "0");
                assert!(self.collections.contains(path));
                let xml = format!(
                    r#"<D:multistatus xmlns:D="DAV:"><D:response><D:href>{path}</D:href><D:propstat><D:prop><D:resourcetype><D:collection/></D:resourcetype></D:prop><D:status>HTTP/1.1 200 OK</D:status></D:propstat></D:response></D:multistatus>"#
                );
                (207, None, xml.into_bytes())
            }
            "GET" => match self.files.get(path) {
                Some((tag, _)) if headers.get("if-none-match") == Some(tag) => {
                    (304, Some(tag.clone()), Vec::new())
                }
                Some((tag, data)) => (200, Some(tag.clone()), data.clone()),
                None => empty(404),
            },
            "PUT" | "DELETE" => {
                let current = self.files.get(path).map(|(tag, _)| tag);
                if let Some(tag) = headers.get("if-match") {
                    if Some(tag) != current {
                        return empty(412);
                    }
                } else {
                    assert_eq!(headers["if-none-match"], "*");
                    if current.is_some() {
                        return empty(412);
                    }
                }
                if request.method == "DELETE" {
                    self.files.remove(path);
                    return empty(204);
                }
                self.sequence += 1;
                let tag = format!("\"{}\"", self.sequence);
                let status = if current.is_some() { 204 } else { 201 };
                self.files
                    .insert(path.clone(), (tag.clone(), request.body.clone()));
                (status, Some(tag), Vec::new())
            }
            _ => panic!("unsupported DAV operation"),
        }
    }
}
