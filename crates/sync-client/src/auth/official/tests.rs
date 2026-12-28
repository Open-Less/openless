use super::*;
use tokio::{
    io::{AsyncReadExt, AsyncWriteExt},
    net::TcpListener,
    task::JoinHandle,
};

const GRANT: &str = r#"{"session_id":"s-1","tenantId":"t-1","expiresAt":4102444800,"davRootUrl":"https://apic.openless.top/dav/t-1/","accessToken":"dav_secret"}"#;

async fn serve(responses: Vec<String>) -> (OfficialAuthBrokerClient, JoinHandle<Vec<String>>) {
    let listener = TcpListener::bind("127.0.0.1:0").await.unwrap();
    let base = format!("http://{}", listener.local_addr().unwrap());
    let client = OfficialAuthBrokerClient::with_loopback_origin(&base).unwrap();
    let handle = tokio::spawn(async move {
        let mut requests = Vec::new();
        for response in responses {
            let (mut conn, _) = listener.accept().await.unwrap();
            let mut buf = Vec::new();
            loop {
                assert!(buf.len() < 8192);
                assert_ne!(conn.read_buf(&mut buf).await.unwrap(), 0);
                let Some(end) = buf.windows(4).position(|w| w == b"\r\n\r\n") else {
                    continue;
                };
                let header = std::str::from_utf8(&buf[..end]).unwrap().to_lowercase();
                let length = header
                    .lines()
                    .find_map(|l| l.strip_prefix("content-length: "))
                    .map(|s| s.parse::<usize>().unwrap())
                    .unwrap_or_default();
                if buf.len() >= end + 4 + length {
                    break;
                }
            }
            requests.push(String::from_utf8(buf).unwrap());
            let response = if response == ok(GRANT) {
                ok(&GRANT.replace("https://apic.openless.top", &base))
            } else {
                response
            };
            conn.write_all(response.as_bytes()).await.unwrap();
        }
        requests
    });
    (client, handle)
}

fn ok(body: &str) -> String {
    format!("HTTP/1.1 200 OK\r\nContent-Length: {}\r\nConnection: close\r\nContent-Type: application/json\r\n\r\n{body}", body.len())
}

#[tokio::test]
async fn credentials_only_go_to_their_expected_routes() {
    let (broker, server) = serve(vec![
        ok(r#"{"protocol":"openless-webdav-e2ee-v1","davBasePath":"/dav/","authMethods":["github_token","github_pkce"],"githubClientId":"app","maxObjectBytes":8388608,"tokenTtlSeconds":900}"#),
        ok(GRANT),
        ok(r#"{"sessions":[{"session_id":"s-1","created_at":2000000000,"expires_at":4102444800}]}"#),
        ok(r#"[{"sessionId":"s-2","expiresAt":4102444800}]"#),
        ok("{}"),
        "HTTP/1.1 204 No Content\r\nConnection: close\r\n\r\n".to_owned(),
    ]).await;
    assert_eq!(broker.capabilities().await.unwrap().token_ttl_seconds, 900);
    let session = broker
        .github(Zeroizing::new("github_secret".into()), Some("abc"))
        .await
        .unwrap();
    assert_eq!(session.session_id(), "s-1");
    assert_eq!(session.tenant_id(), "t-1");
    assert!(session.directory("abcdefghijklmnopqrstuv").is_ok());
    assert!(session.directory("../other").is_err());
    assert_eq!(
        broker.sessions(&session).await.unwrap()[0].session_id,
        "s-1"
    );
    assert_eq!(
        broker.sessions(&session).await.unwrap()[0].session_id,
        "s-2"
    );
    for id in ["../session", "%2e", "foo?x", "/path", ""] {
        assert!(matches!(
            broker.revoke(&session, id).await,
            Err(Fault::Format)
        ));
    }
    broker.revoke(&session, "s-2").await.unwrap();
    broker.logout(&session).await.unwrap();
    let requests = server.await.unwrap();
    for (request, route) in requests.iter().zip([
        "GET /auth/sync/capabilities",
        "POST /auth/sync/github",
        "GET /auth/sync/sessions",
        "GET /auth/sync/sessions",
        "DELETE /auth/sync/sessions/s-2",
        "DELETE /auth/sync/session",
    ]) {
        assert!(request.starts_with(&format!("{route} HTTP/1.1")));
        assert_eq!(
            request.contains("github_secret"),
            route.ends_with("/github")
        );
        assert_eq!(
            request.contains("Bearer dav_secret"),
            route.contains("/session")
        );
    }
    assert!(
        requests[1].ends_with(r#"{"githubAccessToken":"github_secret","deviceLabelHash":"abc"}"#)
    );
}

#[tokio::test]
async fn redirects_oversize_and_echoed_credentials_are_rejected() {
    let (broker, server) = serve(vec![
        "HTTP/1.1 307 Temporary Redirect\r\nLocation: /dav/\r\nConnection: close\r\nContent-Length: 0\r\n\r\n".into(),
        ok(&"X".repeat(MAX_RESPONSE+1)),
        ok(GRANT),
    ]).await;
    assert!(matches!(
        broker.github(Zeroizing::new("one".into()), None).await,
        Err(Fault::Status(307))
    ));
    assert!(matches!(broker.capabilities().await, Err(Fault::Limit)));
    assert!(matches!(
        broker
            .github(Zeroizing::new("dav_secret".into()), None)
            .await,
        Err(Fault::Integrity)
    ));
    let requests = server.await.unwrap();
    assert!(requests.iter().all(|r| !r.contains("deviceLabelHash")));
}

#[test]
fn grant_requires_valid_session_and_exact_official_origin() {
    assert_eq!(
        OfficialAuthBrokerClient::new().unwrap().endpoint("github"),
        "https://apic.openless.top/auth/sync/github"
    );
    let camel = GRANT
        .replace("session_id", "sessionId")
        .replace("/t-1/", "/");
    assert!(AuthSession::from_broker_response(camel.as_bytes()).is_ok());
    for bad in [
        GRANT.replace("https:", "http:"),
        GRANT.replace(".top/", ".top@elsewhere.invalid/"),
        GRANT.replace("/t-1/", "/other/"),
        GRANT.replace("/t-1/", "/t-1/?secret"),
        GRANT.replace("4102444800", "1"),
        GRANT.replace("dav_secret", "x y"),
        GRANT.replace("s-1", "../"),
    ] {
        assert!(AuthSession::from_broker_response(bad.as_bytes()).is_err());
    }
}

#[test]
fn protected_export_round_trips_live_session_and_preserves_dav_root() {
    for root in [
        "https://apic.openless.top",
        "http://127.0.0.1:8712",
        "http://[::1]:8823",
    ] {
        for path in ["/dav/", "/dav/t-1/"] {
            let grant = GRANT
                .replace("https://apic.openless.top", root)
                .replace("/dav/t-1/", path);
            let session = AuthSession::from_broker_response(grant.as_bytes()).unwrap();
            let stored = session.protected_export().unwrap();
            assert_eq!(stored.as_str(), grant);
            let restored = AuthSession::from_broker_response(stored.as_bytes()).unwrap();
            assert_eq!(restored.protected_export().unwrap().as_str(), grant);
            assert!(restored.directory("testvault").is_ok());
        }
    }
}

#[tokio::test]
async fn loopback_session_cannot_cross_ports_or_escape_to_official_server() {
    use crate::{Directory, Read};
    let (broker, server) = serve(vec![
        ok(GRANT),
        ok("data").replace("200 OK", "200 OK\r\nETag: \"one\""),
    ])
    .await;
    let session = broker
        .github(Zeroizing::new("fixture-oauth".into()), None)
        .await
        .unwrap();
    let payload = session.protected_export().unwrap();
    let restored = AuthSession::from_broker_response(payload.as_bytes()).unwrap();
    let dir = restored.directory("vault").unwrap();
    assert!(matches!(dir.get("file",None).await,Ok(Read::Found{bytes,..}) if bytes==b"data"));
    let requests = server.await.unwrap();
    assert!(requests[1].starts_with("GET /dav/t-1/vault/file "));
    assert!(requests[1].contains("Bearer dav_secret") && !requests[1].contains("fixture-oauth"));
    let other = OfficialAuthBrokerClient::with_loopback_origin("http://[::1]:1234").unwrap();
    assert!(matches!(
        other.sessions(&restored).await,
        Err(Fault::Integrity)
    ));
    assert!(matches!(
        OfficialAuthBrokerClient::new()
            .unwrap()
            .logout(&restored)
            .await,
        Err(Fault::Integrity)
    ));
    let official = AuthSession::from_broker_response(GRANT.as_bytes()).unwrap();
    assert!(matches!(
        broker.logout(&official).await,
        Err(Fault::Integrity)
    ));
}

#[test]
fn loopback_origin_requires_a_literal_local_host() {
    for origin in ["http://[::1]:8060/", "http://127.0.0.1:8010"] {
        assert!(OfficialAuthBrokerClient::with_loopback_origin(origin).is_ok());
    }
    for origin in [
        "http://localhost",
        "http://127.1",
        "http://2130706433",
        "http://127.0.0.2",
        "http://127.0.0.1@evil.test",
        "http://[::1]:99999",
        "http://127.0.0.1:0",
        "http://127.0.0.1:80/path",
        "https://apic.openless.top",
        "http://127.0.0.1?other",
    ] {
        assert!(
            OfficialAuthBrokerClient::with_loopback_origin(origin).is_err(),
            "{origin}"
        );
    }
}
