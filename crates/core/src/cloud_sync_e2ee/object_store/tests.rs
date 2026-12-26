use super::*;
use tokio::{
    io::{AsyncReadExt, AsyncWriteExt},
    net::TcpListener,
    task::JoinHandle,
};

// A test composition root, kept outside the shipping store. Only ephemeral
// loopback ports are allowed to use plaintext for independent emulators.
pub(in crate::cloud_sync_e2ee) fn open_loopback(
    config: &Config,
) -> Result<Box<dyn Objects>, StoreError> {
    let mut store = Store::new(config, false)?;
    if store.target.host_str() != Some("127.0.0.1")
        || store.target.port().is_none_or(|port| port < 1024)
    {
        return Err(Unsafe);
    }
    store.target.set_scheme("http").map_err(|_| Invalid)?;
    Ok(Box::new(store))
}

fn config(provider: Provider) -> Config {
    Config {
        provider,
        endpoint: if provider == Provider::GitHub {
            "owner/repo/path/sync.bin"
        } else {
            "https://store.example/container/sync.bin"
        }
        .into(),
        username: "testuser".into(),
        secret: if provider == Provider::Azure {
            "?sv=2023-11-03&sr=b&sp=rw&sig=fake%2Btoken"
        } else {
            "testpassword"
        }
        .into(),
        region: "us-west-2".into(),
        branch: "main".into(),
        session_token: "testsession".into(),
    }
}

fn reply(code: u16, headers: &str, body: &str) -> String {
    format!(
        "HTTP/1.1 {code} Test\r\nConnection: close\r\nContent-Length: {}\r\n{headers}\r\n{body}",
        body.len()
    )
}

async fn server(provider: Provider, replies: Vec<String>) -> (Store, JoinHandle<Vec<String>>) {
    server_observing(provider, replies, |_| {}).await
}

async fn server_observing(
    provider: Provider,
    replies: Vec<String>,
    observe: impl Fn(&str) + Send + 'static,
) -> (Store, JoinHandle<Vec<String>>) {
    let mut store = Store::new(&config(provider), false).unwrap();
    let listener = TcpListener::bind("127.0.0.1:0").await.unwrap();
    store.target = Url::parse(&format!(
        "http://{}{}",
        listener.local_addr().unwrap(),
        store.target.path()
    ))
    .unwrap();
    let handle = tokio::spawn(async move {
        let mut requests = Vec::new();
        for response in replies {
            let (mut stream, _) = tokio::time::timeout(Duration::from_secs(5), listener.accept())
                .await
                .unwrap()
                .unwrap();
            let mut buf = Vec::new();
            loop {
                let mut part = [0; 2048];
                let n = stream.read(&mut part).await.unwrap();
                assert!(n > 0 && buf.len() < 65536);
                buf.extend_from_slice(&part[..n]);
                if let Some(end) = buf.windows(4).position(|s| s == b"\r\n\r\n") {
                    let head = String::from_utf8_lossy(&buf[..end]).to_ascii_lowercase();
                    let length = head
                        .lines()
                        .find_map(|l| l.strip_prefix("content-length: "))
                        .map(|s| s.parse::<usize>().unwrap())
                        .unwrap_or(0);
                    if buf.len() >= end + 4 + length {
                        break;
                    }
                }
            }
            let request = String::from_utf8(buf).unwrap();
            observe(&request);
            requests.push(request);
            stream.write_all(response.as_bytes()).await.unwrap();
        }
        requests
    });
    (store, handle)
}

#[tokio::test]
async fn conditional_object_round_trips() {
    for provider in [Provider::WebDav, Provider::S3, Provider::Azure] {
        let (store, requests) = server(
            provider,
            vec![
                reply(200, "ETag: \"v1\"\r\n", "cipher"),
                reply(304, "", ""),
                reply(412, "", ""),
                reply(201, "", ""),
            ],
        )
        .await;
        let Read::Found { version, bytes } = store.read(None).await.unwrap() else {
            panic!()
        };
        assert_eq!(bytes, b"cipher");
        assert!(matches!(
            store.read(Some(&version)).await,
            Ok(Read::Unchanged)
        ));
        assert_eq!(
            store.write(Some(&version), &bytes, &|| true).await,
            Err(Conflict)
        );
        store.write(None, &bytes, &|| true).await.unwrap();
        let wire = requests.await.unwrap();
        assert!(wire[1].contains("if-none-match: \"v1\""));
        assert!(wire[2].contains("if-match: \"v1\""));
        assert!(wire[3].contains("if-none-match: *"));
        assert!(wire[3].ends_with("\r\n\r\ncipher"));
        assert!(wire.iter().all(|s| !s.contains("testpassword")));
        match provider {
            Provider::WebDav => assert!(wire[0].contains("authorization: Basic ")),
            Provider::S3 => {
                assert!(wire[2].contains("authorization: AWS4-HMAC-SHA256 Credential=testuser/"));
                assert!(wire[2].contains("/us-west-2/s3/aws4_request, SignedHeaders=host;if-match;x-amz-content-sha256;x-amz-date;x-amz-security-token, Signature="));
                assert!(wire[2].contains("x-amz-security-token: testsession"));
            }
            Provider::Azure => {
                assert!(wire[0].contains("sig=fake%2Btoken HTTP/1.1"));
                assert!(wire[2].contains("x-ms-blob-type: BlockBlob"));
            }
            _ => unreachable!(),
        }
    }
}

#[tokio::test]
async fn pausing_during_github_private_probe_prevents_dispatch() {
    use std::sync::{
        atomic::{AtomicBool, Ordering},
        Arc,
    };
    let enabled = Arc::new(AtomicBool::new(true));
    let observed = Arc::clone(&enabled);
    let (store, requests) = server_observing(
        Provider::GitHub,
        vec![reply(200, "", r#"{"private":true,"visibility":"private"}"#)],
        move |request| {
            assert!(request.starts_with("GET /repos/owner/repo HTTP/"));
            // Pause after receiving the preflight and before replying to it.
            observed.store(false, Ordering::Release);
        },
    )
    .await;
    let allowed = || enabled.load(Ordering::Acquire);
    assert!(allowed());
    assert_eq!(store.write(None, b"cipher", &allowed).await, Err(Cancelled));
    assert_eq!(requests.await.unwrap().len(), 1);
    assert!(!allowed());
}

#[tokio::test]
async fn github_private_only_and_blob_cas() {
    let private = reply(200, "", r#"{"private":true,"visibility":"private"}"#);
    let head = reply(
        200,
        "",
        r#"{"commit":{"sha":"aaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaa"}}"#,
    );
    let file = reply(
        200,
        "",
        r#"{"type":"file","sha":"bbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbb","size":6,"content":"Y2lwaGVy","encoding":"base64"}"#,
    );
    let (store, requests) = server(
        Provider::GitHub,
        vec![
            private.clone(),
            head.clone(),
            file.clone(),
            private.clone(),
            head,
            file,
            private.clone(),
            reply(409, "", ""),
            private,
            reply(201, "", ""),
            reply(200, "", r#"{"private":false,"visibility":"public"}"#),
        ],
    )
    .await;
    let Read::Found { version, bytes } = store.read(None).await.unwrap() else {
        panic!()
    };
    assert_eq!(bytes, b"cipher");
    assert!(matches!(
        store.read(Some(&version)).await,
        Ok(Read::Unchanged)
    ));
    assert_eq!(
        store.write(Some(&version), &bytes, &|| true).await,
        Err(Conflict)
    );
    store.write(None, &bytes, &|| true).await.unwrap();
    assert_eq!(store.write(None, &bytes, &|| true).await, Err(Unsafe));
    let wire = requests.await.unwrap();
    assert!(wire
        .iter()
        .all(|s| s.contains("authorization: Bearer testpassword")
            && !s.lines().next().unwrap().contains("testpassword")));
    assert!(wire[1].starts_with("GET /repos/owner/repo/branches/main "));
    assert!(wire[2].starts_with("GET /repos/owner/repo/contents/path/sync.bin?ref=aaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaa "));
    assert!(wire[7].contains(&format!("\"sha\":\"{version}\"")));
    assert!(!wire[9].contains("\"sha\""));
    assert!(wire[9].contains("\"content\":\"Y2lwaGVy\""));
}

#[tokio::test]
async fn dav_weak_etag_refreshes_both_body_and_validator_before_conditional_write() {
    let (store, requests) = server(
        Provider::WebDav,
        vec![
            reply(200, "ETag: W/\"old\"\r\n", "first"),
            reply(200, "ETag: \"new\"\r\n", "second"),
            reply(204, "", ""),
        ],
    )
    .await;
    let Read::Found { version, bytes } = store.read(Some("\"previous\"")).await.unwrap() else {
        panic!("expected a strong read-back")
    };
    assert_eq!(version, "\"new\"");
    assert_eq!(bytes, b"second");
    store
        .write(Some(&version), b"next", &|| true)
        .await
        .unwrap();
    let wire = requests.await.unwrap();
    assert!(wire[0].contains("if-none-match: \"previous\""));
    assert!(!wire[1].to_ascii_lowercase().contains("if-none-match"));
    assert!(wire[2].contains("if-match: \"new\""));
}

#[tokio::test]
async fn dav_persistently_weak_etag_never_authorizes_a_write() {
    let (store, requests) = server(
        Provider::WebDav,
        vec![
            reply(304, "ETag: W/\"old\"\r\n", ""),
            reply(200, "ETag: W/\"old\"\r\n", "unverified"),
        ],
    )
    .await;
    assert!(matches!(store.read(Some("\"old\"")).await, Err(Unsafe)));
    let wire = requests.await.unwrap();
    assert_eq!(wire.len(), 2);
    assert!(wire.iter().all(|req| req.starts_with("GET ")));
}

#[tokio::test]
async fn a_put_redirect_is_not_a_refusal_or_permission_to_follow_a_location() {
    let (store, requests) = server(
        Provider::WebDav,
        vec![
            reply(303, "Location: /receipt\r\n", ""),
            reply(307, "Location: /other\r\n", ""),
            reply(408, "", ""),
        ],
    )
    .await;
    for _ in 0..3 {
        assert_eq!(
            store.write(None, b"cipher", &|| true).await,
            Err(OutcomeUnknown)
        );
    }
    let wire = requests.await.unwrap();
    assert_eq!(wire.len(), 3);
    assert!(wire
        .iter()
        .all(|request| request.starts_with("PUT /container/sync.bin ")));
}

#[tokio::test]
async fn reject_ambiguous_missing_redirect_weak_tag_and_lost_ack() {
    let (store, requests) = server(
        Provider::Azure,
        vec![
            reply(404, "", ""),
            reply(404, "x-ms-error-code: BlobNotFound\r\n", ""),
            reply(302, "Location: /other\r\n", ""),
            reply(200, "ETag: W/\"weak\"\r\n", "cipher"),
            reply(403, "", ""),
            String::new(),
        ],
    )
    .await;
    assert!(matches!(store.read(None).await, Err(Unavailable)));
    assert!(matches!(store.read(None).await, Ok(Read::Missing)));
    assert!(matches!(store.read(None).await, Err(Unsafe)));
    assert!(matches!(store.read(None).await, Err(Unsafe)));
    assert!(matches!(store.read(None).await, Err(Unauthorized)));
    assert_eq!(
        store.write(None, b"cipher", &|| true).await,
        Err(OutcomeUnknown)
    );
    assert_eq!(requests.await.unwrap().len(), 6);
}

#[test]
fn reject_unsafe_targets_and_untrusted_conditions() {
    for tag in ["*", "W/\"v\"", "\"a\",\"b\"", "\"a\r\nb\"", "plain"] {
        assert_eq!(validate_tag(tag), Err(Invalid));
    }
    for endpoint in [
        "http://example.com/file",
        "https://user:secret@example.com/file",
        "https://example.com/file?sig=x",
        "https://example.com/file#token",
        "https://example.com/",
    ] {
        let mut cfg = config(Provider::WebDav);
        cfg.endpoint = endpoint.into();
        assert!(Store::new(&cfg, false).is_err());
    }
    for provider in [
        Provider::S3,
        Provider::Azure,
        Provider::GitHub,
        Provider::WebDav,
    ] {
        let mut cfg = config(provider);
        let before = Store::new(&cfg, false).unwrap();
        cfg.secret = if provider == Provider::Azure {
            "sig=rotated"
        } else {
            "rotated"
        }
        .into();
        cfg.session_token = "changed".into();
        assert_eq!(
            before.identity(),
            Store::new(&cfg, false).unwrap().identity()
        );
        cfg.username = "changed".into();
        let switched = Store::new(&cfg, false).unwrap();
        if provider == Provider::WebDav {
            assert_ne!(before.identity(), switched.identity());
        } else {
            assert_eq!(before.identity(), switched.identity());
        }
    }
}

#[tokio::test]
async fn github_fetches_large_object_by_immutable_sha_and_checks_branch_before_missing() {
    let private = reply(200, "", r#"{"private":true,"visibility":"private"}"#);
    let head = reply(
        200,
        "",
        r#"{"commit":{"sha":"aaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaa"}}"#,
    );
    let meta = reply(
        200,
        "",
        r#"{"type":"file","sha":"bbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbb","size":6,"content":"","encoding":"none"}"#,
    );
    let missing = reply(404, "", r#"{"message":"Not Found"}"#);
    let (store, requests) = server(
        Provider::GitHub,
        vec![
            private.clone(),
            head.clone(),
            meta,
            reply(200, "", "cipher"),
            private.clone(),
            head,
            missing.clone(),
            private,
            missing,
        ],
    )
    .await;
    let Read::Found { bytes, .. } = store.read(None).await.unwrap() else {
        panic!()
    };
    assert_eq!(bytes, b"cipher");
    assert!(matches!(store.read(None).await, Ok(Read::Missing)));
    assert!(matches!(store.read(None).await, Err(Unavailable)));
    let wire = requests.await.unwrap();
    assert!(wire[3]
        .starts_with("GET /repos/owner/repo/git/blobs/bbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbb "));
}

#[tokio::test]
async fn missing_requires_provider_evidence_and_response_limits_apply() {
    let (store, requests) = server(
        Provider::S3,
        vec![
            reply(404, "", "<Error><Code>NoSuchBucket</Code></Error>"),
            reply(404, "", "<Error><Code>NoSuchKey</Code></Error>"),
            format!(
                "HTTP/1.1 200 OK\r\nETag: \"v\"\r\nContent-Length: {}\r\n\r\n",
                LIMIT + 1
            ),
        ],
    )
    .await;
    assert!(matches!(store.read(None).await, Err(Unavailable)));
    assert!(matches!(store.read(None).await, Ok(Read::Missing)));
    assert!(matches!(store.read(None).await, Err(TooLarge)));
    requests.await.unwrap();
    let (store, requests) = server(
        Provider::WebDav,
        vec![
            reply(404, "", ""),
            reply(403, "", ""),
            reply(404, "", ""),
            reply(207, "", ""),
        ],
    )
    .await;
    assert!(matches!(store.read(None).await, Err(Unauthorized)));
    assert!(matches!(store.read(None).await, Ok(Read::Missing)));
    assert!(requests.await.unwrap()[1].starts_with("PROPFIND /container/ "));
}
