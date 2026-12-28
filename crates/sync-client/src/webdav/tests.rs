use super::*;
use tokio::{
    io::{AsyncBufReadExt, AsyncReadExt, AsyncWriteExt, BufReader},
    net::{TcpListener, TcpStream},
    time::{timeout, Instant},
};

const XML: &str = r#"<D:multistatus xmlns:D="DAV:"><D:response><D:href>/v/</D:href><D:propstat><D:prop><D:resourcetype><D:collection/></D:resourcetype></D:prop><D:status>HTTP/1.1 200 OK</D:status></D:propstat></D:response></D:multistatus>"#;

#[test]
fn dav_requires_one_same_origin_collection_and_its_success_status() {
    let url = Url::parse("https://host.invalid/v/").unwrap();
    for href in ["/v", "/v/", "https://host.invalid/v/"] {
        assert!(collection::check(XML.replace("/v/", href).as_bytes(), &url).is_ok());
    }
    for xml in [
        XML.replace("/v/", "https://other.invalid/v/"),
        XML.replace("/v/", "/dir/../v/"),
        XML.replace("/v/", "/v//"),
        XML.replace("DAV:", "urn:fake"),
        XML.replace("200 OK", "404 Not Found"),
        XML.replace("<D:collection/>", "<collection/>"),
        XML.replace("</D:href>", "</D:href><D:href>/else/</D:href>"),
        XML.replace("</D:prop>", r#"<D:getetag>W/"oops"</D:getetag></D:prop>"#),
        format!("<!DOCTYPE multistatus>{XML}"),
    ] {
        assert!(collection::check(xml.as_bytes(), &url).is_err(), "{xml}")
    }
}

#[test]
fn urls_credentials_and_validators_cannot_change_the_target() {
    for url in [
        "http://host.invalid",
        "https://user:pass@host.invalid",
        "https://@host.invalid",
        "https://host.invalid/a/../b",
        "https://host.invalid/%2e",
        "https://host.invalid/a//b",
        "https://host.invalid/\\x",
        "https://host.invalid/?x",
        "https://host.invalid/#x",
    ] {
        assert!(collection::endpoint(url, "v").is_err(), "{url}");
    }
    for name in ["..", "a/b", "a?b", "a#b", "%2e", "\\x", "", "https:evil"] {
        assert!(!collection::object_name(name));
    }
    for tag in [
        "",
        "W/\"weak\"",
        "*",
        "\"a\", \"b\"",
        "\"x\r\n\"",
        "\"bad space\"",
    ] {
        assert!(!strong(tag));
    }
    assert!(strong("\"aa+/Z==\""));
    assert!(HttpWebDavDirectory::bearer("https://host.invalid/dav/", "v", "ticket").is_err());
    assert!(HttpWebDavDirectory::basic("https://host.invalid", "v", "bad:user", "pass").is_err());
}

struct Request {
    stream: TcpStream,
    path: String,
    data: Vec<u8>,
}
impl Request {
    async fn receive(listener: &TcpListener, method: &str, header: &str) -> Self {
        let (stream, _) = listener.accept().await.unwrap();
        let mut reader = BufReader::new(stream);
        let mut line = String::new();
        reader.read_line(&mut line).await.unwrap();
        let mut parts = line.split_ascii_whitespace();
        assert_eq!(parts.next(), Some(method));
        let path = parts.next().unwrap().to_owned();
        assert!(path.starts_with("/v/"));
        let mut headers = vec![];
        let mut size = 0;
        loop {
            line.clear();
            reader.read_line(&mut line).await.unwrap();
            if line == "\r\n" {
                break;
            }
            assert!(!line.is_empty());
            if let Some(raw) = line.strip_prefix("content-length: ") {
                size = raw.trim().parse::<usize>().unwrap()
            }
            headers.push(line.trim().to_string());
        }
        assert!(
            header.is_empty() || headers.iter().any(|s| s == header),
            "{headers:?}"
        );
        let auth = if header.starts_with("authorization: ") {
            header
        } else {
            "authorization: Basic dTpw"
        };
        let mut credentials = headers.iter().filter(|s| s.starts_with("authorization: "));
        assert_eq!(credentials.next().map(String::as_str), Some(auth));
        assert!(credentials.next().is_none());
        let mut data = vec![0; size];
        reader.read_exact(&mut data).await.unwrap();
        Self {
            stream: reader.into_inner(),
            path,
            data,
        }
    }
    async fn reply(mut self, code: u16, extra: &str, body: &[u8]) {
        let head = format!(
            "HTTP/1.1 {code} Status\r\nConnection: close\r\nContent-Length: {}\r\n{extra}\r\n",
            body.len()
        );
        self.stream.write_all(head.as_bytes()).await.unwrap();
        self.stream.write_all(body).await.unwrap();
    }
}

async fn loopback() -> (TcpListener, HttpWebDavDirectory) {
    let listener = TcpListener::bind("127.0.0.1:0").await.unwrap();
    let dir = HttpWebDavDirectory::basic(
        &format!("http://{}", listener.local_addr().unwrap()),
        "v",
        "u",
        "p",
    )
    .unwrap();
    (listener, dir)
}

async fn scripted_probe(listener: TcpListener, both_win: bool) {
    let receive = |verb, header| Request::receive(&listener, verb, header);
    receive("MKCOL", "").await.reply(201, "", b"").await;
    receive("PROPFIND", "depth: 0")
        .await
        .reply(207, "", XML.as_bytes())
        .await;
    let create = receive("PUT", "if-none-match: *").await;
    let first = create.data.clone();
    let path = create.path.clone();
    assert_eq!(path.len(), 3 + 22);
    let start = Instant::now();
    create.reply(201, "ETag: W/\"1\"\r\n", b"").await;
    let fresh = receive("GET", "").await;
    assert!(start.elapsed() >= VALIDATOR_DELAY);
    fresh.reply(200, "ETag: \"1\"\r\n", &first).await;
    receive("GET", "")
        .await
        .reply(200, "ETag: \"1\"\r\n", &first)
        .await;
    receive("PUT", "if-none-match: *")
        .await
        .reply(412, "", b"")
        .await;
    // Neither request can complete until both have arrived.
    let left = receive("PUT", "if-match: \"1\"").await;
    let right = receive("PUT", "if-match: \"1\"").await;
    assert_eq!(left.path, path);
    assert_eq!(right.path, path);
    assert_ne!(left.data, right.data);
    let winner = left.data.clone();
    left.reply(204, "ETag: \"2\"\r\n", b"").await;
    if both_win {
        right.reply(204, "ETag: \"3\"\r\n", b"").await;
        return;
    }
    right.reply(412, "", b"").await;
    receive("GET", "")
        .await
        .reply(200, "ETag: \"2\"\r\n", &winner)
        .await;
    receive("PUT", "if-match: \"1\"")
        .await
        .reply(412, "", b"")
        .await;
    receive("DELETE", "if-match: \"1\"")
        .await
        .reply(412, "", b"")
        .await;
    receive("DELETE", "if-match: \"2\"")
        .await
        .reply(204, "", b"")
        .await;
    receive("GET", "").await.reply(404, "", b"").await;
}

#[tokio::test]
async fn weak_put_waits_for_real_validator_and_dual_put_requires_exactly_one_winner() {
    for both_win in [false, true] {
        let (listener, dir) = loopback().await;
        let (result, ()) = timeout(Duration::from_secs(8), async {
            tokio::join!(dir.probe_capabilities(), scripted_probe(listener, both_win))
        })
        .await
        .unwrap();
        if both_win {
            assert!(matches!(result, Err(Fault::Weak)))
        } else {
            result.unwrap()
        }
    }
}

#[tokio::test]
async fn never_reuse_weak_validator_or_follow_redirect() {
    let (listener, dir) = loopback().await;
    let server = async {
        for _ in 0..2 {
            Request::receive(&listener, "GET", "")
                .await
                .reply(200, "ETag: W/\"unstable\"\r\n", b"data")
                .await;
        }
        Request::receive(&listener, "GET", "")
            .await
            .reply(302, "Location: /private\r\n", b"")
            .await;
        Request::receive(&listener, "GET", "if-none-match: \"good\"")
            .await
            .reply(304, "ETag: \"good\"\r\n", b"")
            .await;
    };
    let client = async {
        let peer = dir.clone();
        assert!(matches!(dir.get("file", None).await, Err(Fault::Weak)));
        assert!(matches!(
            peer.put_create_only("file", b"data").await,
            Err(Fault::Weak)
        ));
        assert!(matches!(
            peer.delete_if_match("file", "\"good\"").await,
            Err(Fault::Weak)
        ));
        assert!(matches!(
            dir.put_if_match("file", "W/\"unstable\"", b"x").await,
            Err(Fault::Weak)
        ));
        assert!(matches!(
            dir.get("file", None).await,
            Err(Fault::Status(302))
        ));
        assert!(matches!(
            dir.get("file", Some("\"good\"")).await,
            Ok(Read::Unchanged)
        ));
    };
    timeout(Duration::from_secs(8), async {
        tokio::join!(server, client)
    })
    .await
    .unwrap();
}

#[tokio::test]
async fn fallback_get_must_not_attach_a_concurrent_winners_validator() {
    let (listener, dir) = loopback().await;
    let server = async {
        Request::receive(&listener, "PUT", "if-match: \"old\"")
            .await
            .reply(204, "", b"")
            .await;
        Request::receive(&listener, "GET", "")
            .await
            .reply(200, "ETag: \"new\"\r\n", b"someone else")
            .await;
        Request::receive(&listener, "GET", "")
            .await
            .reply(200, "ETag: \"a\"\r\nETag: \"b\"\r\n", b"ambiguous")
            .await;
    };
    let client = async {
        assert!(matches!(
            dir.put_if_match("file", "\"old\"", b"mine").await,
            Err(Fault::Busy)
        ));
        assert!(matches!(dir.get("file", None).await, Err(Fault::Weak)));
    };
    timeout(Duration::from_secs(8), async {
        tokio::join!(server, client)
    })
    .await
    .unwrap();
}

#[tokio::test]
async fn custom_bearer_stays_on_its_own_directory() {
    let listener = TcpListener::bind("127.0.0.1:0").await.unwrap();
    let base = format!("http://{}", listener.local_addr().unwrap());
    let dir = HttpWebDavDirectory::custom_bearer(&base, "v", "fixture-dav").unwrap();
    let server = async {
        Request::receive(&listener, "GET", "authorization: Bearer fixture-dav")
            .await
            .reply(307, "Location: /other\r\n", b"")
            .await;
    };
    let (response, ()) = tokio::join!(dir.get("file", None), server);
    assert!(matches!(response, Err(Fault::Status(307))));
}

#[test]
fn custom_bearer_and_basic_match_endpoint_policy() {
    for bad in ["", "gho_fixture", "github_pat_example", "x y", "x\r\n"] {
        assert!(HttpWebDavDirectory::custom_bearer("https://example.test", "v", bad).is_err());
    }
    for good in [
        "https://example.test/dav",
        "http://127.0.0.1:8099/dav",
        "http://[::1]:8023/dav",
    ] {
        assert!(HttpWebDavDirectory::custom_bearer(good, "v", "fixture").is_ok());
        assert!(HttpWebDavDirectory::basic(good, "v", "u", "p").is_ok());
    }
    for bad in [
        "https://u:p@example.test",
        "https://example.test/%2e",
        "http://127.1",
        "http://2130706433",
        "http://localhost",
        "http://127.0.0.2",
        "http://[::2]",
        "http://127.0.0.1:80@elsewhere.test",
    ] {
        assert!(HttpWebDavDirectory::custom_bearer(bad, "v", "fixture").is_err());
        assert!(HttpWebDavDirectory::basic(bad, "v", "u", "p").is_err());
    }
}

#[test]
fn encoded_collection_paths_and_partial_propstats_are_interoperable() {
    let base = "https://host.invalid/remote.php/dav/files/alice%20smith/%E8%A9%9E%E5%85%B8/";
    let url = collection::endpoint(base, "v").unwrap();
    assert_eq!(url.as_str(), format!("{base}v/"));
    let optional="<D:propstat><D:prop><D:getetag/></D:prop><D:status>HTTP/1.1 404 Not Found</D:status></D:propstat>";
    for href in [
        url.as_str().to_owned(),
        url.path().to_lowercase(),
        "/remote.php/dav/files/alice%20smith/詞典/v/".to_owned(),
    ] {
        let xml = XML.replace("/v/", &href);
        for response in [
            xml.replace("<D:propstat>", &format!("{optional}<D:propstat>")),
            xml.replace("</D:response>", &format!("{optional}</D:response>")),
        ] {
            collection::check(response.as_bytes(), &url).unwrap();
        }
    }
    for unsafe_segment in [
        "%2f", "%5C", "%2e", "%2E%2e", "%252f", "%00", "%0D", "%C2%80", "%FF", "%C0%AF", "%", "%7",
        "%+0", "%zz",
    ] {
        let path = format!("/remote.php/dav/files/{unsafe_segment}/v/");
        assert!(
            collection::endpoint(&format!("https://host.invalid{path}"), "v").is_err(),
            "{unsafe_segment}"
        );
        assert!(collection::check(XML.replace("/v/", &path).as_bytes(), &url).is_err());
    }
    for href in [
        "https://host.invalid.other/remote.php/dav/files/alice%20smith/詞典/v/",
        "//host.invalid/remote.php/dav/files/alice%20smith/詞典/v/",
    ] {
        assert!(collection::check(XML.replace("/v/", href).as_bytes(), &url).is_err());
    }
    let xml = XML
        .replace("/v/", url.path())
        .replace("200 OK", "404 Not Found")
        .replace("</D:response>", &format!("{optional}</D:response>"));
    assert!(collection::check(xml.as_bytes(), &url).is_err());
}

#[tokio::test]
async fn throttled_put_obeys_retry_after_and_replays_the_identical_condition() {
    let (listener, dir) = loopback().await;
    let server = async {
        let initial = Request::receive(&listener, "PUT", "if-none-match: *").await;
        let frozen = initial.data.clone();
        let start = Instant::now();
        initial.reply(429, "Retry-After: 1\r\n", b"").await;
        let replay = Request::receive(&listener, "PUT", "if-none-match: *").await;
        assert!(start.elapsed() >= Duration::from_secs(1));
        assert_eq!(replay.data, frozen);
        replay.reply(201, "ETag: \"ok\"\r\n", b"").await;
    };
    let (result, ()) = timeout(Duration::from_secs(6), async {
        tokio::join!(dir.put_create_only("file", b"frozen"), server)
    })
    .await
    .unwrap();
    assert_eq!(result.unwrap(), "\"ok\"");
}

#[tokio::test]
async fn repeated_throttling_is_bounded_and_long_delays_gate_clones() {
    let (listener, dir) = loopback().await;
    let server = async {
        let start = Instant::now();
        for after in ["", "", "Retry-After: 3600\r\n"] {
            Request::receive(&listener, "GET", "")
                .await
                .reply(429, after, b"")
                .await;
        }
        assert!(start.elapsed() >= Duration::from_millis(600));
    };
    timeout(Duration::from_secs(6), async {
        let (result, ()) = tokio::join!(dir.get("file", None), server);
        assert!(matches!(result, Err(Fault::Status(429))));
        assert!(matches!(
            dir.clone().get("file", None).await,
            Err(Fault::Status(429))
        ));
    })
    .await
    .unwrap();
}
